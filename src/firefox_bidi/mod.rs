//! Driverless Firefox WebDriver BiDi launcher and session backend.
//!
//! Launches Firefox directly with `--remote-debugging-port` and speaks W3C
//! WebDriver BiDi over WebSocket (`ws://127.0.0.1:<port>/session`) with zero
//! `geckodriver` binary required.

mod client;
mod options;

use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::sync::broadcast;

use crate::base::binaries;
use crate::base::kind::Browser;
use crate::common::orphan_guard::OrphanGuard;
use crate::error::SeleniumBaseError;

pub use client::BidiEvent;
use client::BidiTransport;
pub use options::{FirefoxBidiOptions, FirefoxBidiOptionsBuilder};

/// Action to take on a WebDriver BiDi `network.continueWithAuth` prompt.
#[derive(Clone, PartialEq, Eq)]
pub enum BidiAuthAction {
    /// Supply `username` and `password` credentials.
    ProvideCredentials {
        /// Account username.
        username: String,
        /// Account password.
        password: String,
    },
    /// Fall back to the browser's default auth handling.
    Default,
    /// Cancel authentication.
    Cancel,
}

impl std::fmt::Debug for BidiAuthAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ProvideCredentials { username, .. } => f
                .debug_struct("ProvideCredentials")
                .field("username", username)
                .field("password", &"<redacted>")
                .finish(),
            Self::Default => f.write_str("Default"),
            Self::Cancel => f.write_str("Cancel"),
        }
    }
}

/// Driverless Firefox WebDriver BiDi browser session.
#[derive(Debug)]
pub struct FirefoxBidiBrowser {
    transport: BidiTransport,
    ws_url: String,
    session_id: Option<String>,
    default_context: Option<String>,
    process: Option<Child>,
    _profile: Option<TempDir>,
    _guard: Option<OrphanGuard>,
}

impl FirefoxBidiBrowser {
    /// Launches Firefox directly (without `geckodriver`) or connects to
    /// [`FirefoxBidiOptions::ws_url`] when provided.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if no Firefox
    /// executable can be found, or if the BiDi WebSocket handshake or `session.new` fails.
    pub async fn launch(options: FirefoxBidiOptions) -> Result<Self, SeleniumBaseError> {
        if let Some(ws_url) = options.ws_url.as_deref() {
            return Self::connect_with_timeout(ws_url, options.command_timeout).await;
        }

        let binary = match options.executable_path {
            Some(path) => path,
            None => tokio::task::spawn_blocking(|| binaries::locate(Browser::Firefox))
                .await
                .ok()
                .flatten()
                .ok_or_else(|| {
                    SeleniumBaseError::cdp_driver(
                        "could not locate a Firefox binary for driverless BiDi",
                    )
                })?,
        };

        let port = resolve_port(options.debugging_port)?;
        let (profile_temp, profile_dir) = match options.user_data_dir {
            Some(dir) => (None, dir),
            None => {
                let temp = TempDir::new()?;
                let path = temp.path().to_path_buf();
                (Some(temp), path)
            }
        };
        write_user_js(&profile_dir, &options.prefs).await?;

        let mut cmd = Command::new(&binary);
        cmd.arg("--no-remote")
            .arg("--profile")
            .arg(&profile_dir)
            .arg("--remote-debugging-port")
            .arg(port.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if options.headless {
            cmd.arg("--headless");
        }
        for arg in &options.extra_args {
            cmd.arg(arg);
        }
        let guard = OrphanGuard::start();
        guard.enroll_tokio(&mut cmd);
        let child = cmd.spawn()?;
        let guard = Some(guard);
        let ws_url = format!("ws://127.0.0.1:{port}/session");

        wait_for_port(port, options.startup_timeout).await?;
        let mut browser = Self::connect_with_timeout(&ws_url, options.command_timeout).await?;
        browser.process = Some(child);
        browser._profile = profile_temp;
        browser._guard = guard;
        Ok(browser)
    }

    /// Connects to an existing WebDriver BiDi WebSocket endpoint (`ws://...`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the WebSocket
    /// connection or `session.new` fails.
    pub async fn connect(ws_url: impl AsRef<str>) -> Result<Self, SeleniumBaseError> {
        Self::connect_with_timeout(ws_url.as_ref(), Duration::from_secs(30)).await
    }

    async fn connect_with_timeout(
        ws_url: &str,
        command_timeout: Duration,
    ) -> Result<Self, SeleniumBaseError> {
        let transport = BidiTransport::connect(ws_url, command_timeout).await?;
        let session = transport
            .send("session.new", json!({ "capabilities": {} }))
            .await?;
        let session_id = session["sessionId"].as_str().map(str::to_owned);
        let tree = transport.send("browsingContext.getTree", json!({})).await?;
        let default_context = tree["contexts"]
            .as_array()
            .and_then(|list| list.first())
            .and_then(|ctx| ctx["context"].as_str())
            .map(str::to_owned);

        Ok(Self {
            transport,
            ws_url: ws_url.to_owned(),
            session_id,
            default_context,
            process: None,
            _profile: None,
            _guard: None,
        })
    }

    /// The WebDriver BiDi WebSocket URL for this session.
    #[must_use]
    pub fn ws_url(&self) -> &str {
        &self.ws_url
    }

    /// The BiDi `sessionId` returned by `session.new`, if any.
    #[must_use]
    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    /// The initial top-level browsing context id, if discovered.
    #[must_use]
    pub fn default_context(&self) -> Option<&str> {
        self.default_context.as_deref()
    }

    /// Subscribes to WebDriver BiDi event frames.
    #[must_use]
    pub fn events(&self) -> broadcast::Receiver<BidiEvent> {
        self.transport.subscribe()
    }

    /// Sends a raw WebDriver BiDi JSON-RPC command.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the transport
    /// fails or Firefox returns a BiDi error.
    pub async fn execute(&self, method: &str, params: Value) -> Result<Value, SeleniumBaseError> {
        self.transport.send(method, params).await
    }

    /// Queries `browsingContext.getTree`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) on BiDi failure.
    pub async fn tree(&self) -> Result<Value, SeleniumBaseError> {
        self.execute("browsingContext.getTree", json!({})).await
    }

    /// Creates a new tab or window (`"tab"` or `"window"`) via `browsingContext.create`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if creation fails
    /// or the response omits `context`.
    pub async fn create_context(&self, kind: &str) -> Result<String, SeleniumBaseError> {
        let res = self
            .execute("browsingContext.create", json!({ "type": kind }))
            .await?;
        res["context"].as_str().map(str::to_owned).ok_or_else(|| {
            SeleniumBaseError::cdp_driver("browsingContext.create returned no context")
        })
    }

    /// Navigates `context` to `url` (`browsingContext.navigate`, `wait: "complete"`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) on navigation failure.
    pub async fn navigate(&self, context: &str, url: &str) -> Result<Value, SeleniumBaseError> {
        self.execute(
            "browsingContext.navigate",
            json!({
                "context": context,
                "url": url,
                "wait": "complete",
            }),
        )
        .await
    }

    /// Evaluates a script in `context` via `script.evaluate`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) on script or protocol error.
    pub async fn evaluate(
        &self,
        context: &str,
        expression: &str,
        await_promise: bool,
    ) -> Result<Value, SeleniumBaseError> {
        self.execute(
            "script.evaluate",
            json!({
                "expression": expression,
                "target": { "context": context },
                "awaitPromise": await_promise,
            }),
        )
        .await
    }

    /// Registers a preload script via `script.addPreloadScript` and returns its script id.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if registration fails
    /// or omits `script`.
    pub async fn add_preload_script(
        &self,
        function_declaration: &str,
    ) -> Result<String, SeleniumBaseError> {
        let res = self
            .execute(
                "script.addPreloadScript",
                json!({ "functionDeclaration": function_declaration }),
            )
            .await?;
        res["script"].as_str().map(str::to_owned).ok_or_else(|| {
            SeleniumBaseError::cdp_driver("script.addPreloadScript returned no script")
        })
    }

    /// Removes a preload script via `script.removePreloadScript`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) on BiDi failure.
    pub async fn remove_preload_script(&self, script_id: &str) -> Result<(), SeleniumBaseError> {
        self.execute("script.removePreloadScript", json!({ "script": script_id }))
            .await
            .map(drop)
    }

    /// Registers a network intercept via `network.addIntercept`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if registration fails
    /// or omits `intercept`.
    pub async fn add_intercept(
        &self,
        phases: &[&str],
        url_patterns: &[Value],
    ) -> Result<String, SeleniumBaseError> {
        let res = self
            .execute(
                "network.addIntercept",
                json!({
                    "phases": phases,
                    "urlPatterns": url_patterns,
                }),
            )
            .await?;
        res["intercept"].as_str().map(str::to_owned).ok_or_else(|| {
            SeleniumBaseError::cdp_driver("network.addIntercept returned no intercept")
        })
    }

    /// Removes a network intercept via `network.removeIntercept`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) on BiDi failure.
    pub async fn remove_intercept(&self, intercept_id: &str) -> Result<(), SeleniumBaseError> {
        self.execute(
            "network.removeIntercept",
            json!({ "intercept": intercept_id }),
        )
        .await
        .map(drop)
    }

    /// Responds to an auth challenge via `network.continueWithAuth`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) on BiDi failure.
    pub async fn continue_with_auth(
        &self,
        request_id: &str,
        action: BidiAuthAction,
    ) -> Result<(), SeleniumBaseError> {
        let params = match action {
            BidiAuthAction::ProvideCredentials { username, password } => json!({
                "request": request_id,
                "action": "provideCredentials",
                "credentials": {
                    "type": "password",
                    "username": username,
                    "password": password,
                },
            }),
            BidiAuthAction::Default => json!({
                "request": request_id,
                "action": "default",
            }),
            BidiAuthAction::Cancel => json!({
                "request": request_id,
                "action": "cancel",
            }),
        };
        self.execute("network.continueWithAuth", params)
            .await
            .map(drop)
    }

    /// Ends the BiDi session (`session.end`), closes the WebSocket, and stops
    /// any launched Firefox process.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if waiting on the child process fails.
    pub async fn close(mut self) -> Result<(), SeleniumBaseError> {
        let _ = self.transport.send("session.end", json!({})).await;
        self.transport.close_ws().await;
        if let Some(mut child) = self.process.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        Ok(())
    }
}

fn resolve_port(port: u16) -> Result<u16, SeleniumBaseError> {
    if port != 0 {
        return Ok(port);
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    Ok(listener.local_addr()?.port())
}

async fn write_user_js(
    profile_dir: &Path,
    prefs: &std::collections::BTreeMap<String, Value>,
) -> Result<(), SeleniumBaseError> {
    use std::fmt::Write as _;

    tokio::fs::create_dir_all(profile_dir).await?;
    let mut out = String::from("user_pref(\"remote.active-protocols\", 1);\n");
    for (key, value) in prefs {
        let _ = writeln!(out, "user_pref({key:?}, {value});");
    }
    tokio::fs::write(profile_dir.join("user.js"), out).await?;
    Ok(())
}

async fn wait_for_port(port: u16, timeout: Duration) -> Result<(), SeleniumBaseError> {
    let deadline = Instant::now() + timeout;
    loop {
        if TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .is_ok()
        {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(SeleniumBaseError::cdp_driver(format!(
                "timed out after {timeout:?} waiting for Firefox BiDi port {port}"
            )));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::webdriver_mock::MockBidiServer;

    #[tokio::test]
    async fn driverless_firefox_bidi_session_lifecycle_and_commands() {
        let server = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "session.new" => Ok(json!({ "sessionId": "bidi-sess-1", "capabilities": {} })),
            "browsingContext.getTree" => Ok(json!({
                "contexts": [{ "context": "ctx-1", "url": "about:blank" }]
            })),
            "browsingContext.create" => Ok(json!({ "context": "ctx-2" })),
            "browsingContext.navigate" => {
                Ok(json!({ "navigation": "nav-1", "url": cmd.params["url"] }))
            }
            "script.evaluate" => Ok(json!({ "result": { "type": "number", "value": 42 } })),
            "script.addPreloadScript" => Ok(json!({ "script": "preload-1" })),
            "script.removePreloadScript" => Ok(json!({})),
            "network.addIntercept" => Ok(json!({ "intercept": "int-1" })),
            "network.removeIntercept" => Ok(json!({})),
            "network.continueWithAuth" => Ok(json!({})),
            "session.end" => Ok(json!({})),
            other => Err((
                "unknown command",
                if other.is_empty() {
                    "empty"
                } else {
                    "unhandled"
                },
            )),
        })
        .await;

        let opts = FirefoxBidiOptions::builder()
            .ws_url(server.url())
            .headless(true)
            .build();
        let browser = FirefoxBidiBrowser::launch(opts).await.unwrap();
        assert_eq!(browser.session_id(), Some("bidi-sess-1"));
        assert_eq!(browser.default_context(), Some("ctx-1"));
        assert_eq!(
            browser.tree().await.unwrap()["contexts"][0]["context"],
            "ctx-1"
        );

        let ctx2 = browser.create_context("tab").await.unwrap();
        assert_eq!(ctx2, "ctx-2");
        let nav = browser
            .navigate("ctx-1", "https://example.com")
            .await
            .unwrap();
        assert_eq!(nav["url"], "https://example.com");

        let eval = browser.evaluate("ctx-1", "21 * 2", false).await.unwrap();
        assert_eq!(eval["result"]["value"], 42);

        let preload_id = browser
            .add_preload_script("() => { window.__x = 1; }")
            .await
            .unwrap();
        assert_eq!(preload_id, "preload-1");
        browser.remove_preload_script(&preload_id).await.unwrap();

        let intercept_id = browser
            .add_intercept(
                &["authRequired"],
                &[json!({ "type": "string", "pattern": "https://example.com/*" })],
            )
            .await
            .unwrap();
        assert_eq!(intercept_id, "int-1");
        browser
            .continue_with_auth(
                "req-9",
                BidiAuthAction::ProvideCredentials {
                    username: "alice".to_owned(),
                    password: "secret".to_owned(),
                },
            )
            .await
            .unwrap();
        browser.remove_intercept(&intercept_id).await.unwrap();

        browser.close().await.unwrap();

        let methods: Vec<String> = server.commands().into_iter().map(|c| c.method).collect();
        assert!(methods.contains(&"session.new".to_owned()));
        assert!(methods.contains(&"browsingContext.navigate".to_owned()));
        assert!(methods.contains(&"script.addPreloadScript".to_owned()));
        assert!(methods.contains(&"network.continueWithAuth".to_owned()));
        assert!(methods.contains(&"session.end".to_owned()));
    }

    #[tokio::test]
    async fn driverless_firefox_bidi_surfaces_protocol_errors() {
        let server = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "session.new" => Ok(json!({ "sessionId": "bidi-err", "capabilities": {} })),
            "browsingContext.getTree" => Ok(json!({ "contexts": [{ "context": "ctx-1" }] })),
            "browsingContext.navigate" => Err(("invalid argument", "bad url")),
            _ => Ok(json!({})),
        })
        .await;

        let browser = FirefoxBidiBrowser::connect(server.url()).await.unwrap();
        let err = browser.navigate("ctx-1", "not-a-url").await.unwrap_err();
        assert!(err.to_string().contains("invalid argument"));
    }
}
