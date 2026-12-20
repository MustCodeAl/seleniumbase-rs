//! Driverless Firefox WebDriver BiDi launcher and session backend.
//!
//! Launches Firefox directly with `--remote-debugging-port` and speaks W3C
//! WebDriver BiDi over WebSocket (`ws://127.0.0.1:<port>/session`) with zero
//! `geckodriver` binary required.

mod client;
mod options;

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::base::binaries;
use crate::base::kind::Browser;
use crate::common::orphan_guard::OrphanGuard;
use crate::error::SeleniumBaseError;
use crate::sb_cdp::BrowserPolicy;
use crate::sb_cdp::intercept_types::{
    BidiRuleAction, Request, ResourceType, bidi_headers, resolve_bidi_request,
};
use crate::sb_cdp::types::{ColorScheme, RELAY_ONLY_SHIM};

pub use client::BidiEvent;
use client::BidiTransport;
pub use options::{FirefoxBidiOptions, FirefoxBidiOptionsBuilder};

/// Handle returned by [`FirefoxBidiBrowser::apply_policy`] to remove installed
/// preload scripts, intercept rules, and the responder task.
#[derive(Debug)]
pub struct BidiPolicyHandle {
    preload_ids: Vec<String>,
    intercept_id: Option<String>,
    responder: Option<JoinHandle<()>>,
}

impl BidiPolicyHandle {
    /// Number of preload scripts installed by this policy.
    #[must_use]
    pub fn preload_script_count(&self) -> usize {
        self.preload_ids.len()
    }

    /// Removes all installed preload scripts and any network intercept from `browser`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if BiDi rejects removal.
    pub async fn stop(mut self, browser: &FirefoxBidiBrowser) -> Result<(), SeleniumBaseError> {
        if let Some(task) = self.responder.take() {
            task.abort();
        }
        if let Some(id) = self.intercept_id.take() {
            browser.remove_intercept(&id).await?;
        }
        for id in self.preload_ids.drain(..) {
            browser.remove_preload_script(&id).await?;
        }
        Ok(())
    }
}

impl Drop for BidiPolicyHandle {
    fn drop(&mut self) {
        if let Some(task) = self.responder.take() {
            task.abort();
        }
    }
}

fn parse_bidi_request(req: &Value) -> Request {
    let headers: BTreeMap<String, String> = req["headers"].as_array().map_or_default(|entries| {
        entries
            .iter()
            .filter_map(|entry| {
                let name = entry["name"].as_str()?;
                let value = entry["value"]["value"].as_str()?;
                Some((name.to_owned(), value.to_owned()))
            })
            .collect()
    });
    Request {
        url: req["url"].as_str().unwrap_or_default().to_owned(),
        method: req["method"].as_str().unwrap_or("GET").to_owned(),
        resource_type: ResourceType::Other,
        headers,
    }
}

fn bidi_answer(request_id: &str, action: BidiRuleAction) -> (&'static str, Value) {
    match action {
        BidiRuleAction::Fail => ("network.failRequest", json!({ "request": request_id })),
        BidiRuleAction::Fulfill {
            status,
            headers,
            body,
        } => {
            let encoded = base64::engine::general_purpose::STANDARD.encode(body);
            (
                "network.provideResponse",
                json!({
                    "request": request_id,
                    "statusCode": status,
                    "headers": bidi_headers(&headers),
                    "body": { "type": "base64", "value": encoded },
                }),
            )
        }
        BidiRuleAction::Continue {
            headers,
            url,
            method,
        } => {
            let mut params = json!({ "request": request_id });
            if let Some(url) = url {
                params["url"] = json!(url);
            }
            if let Some(method) = method {
                params["method"] = json!(method);
            }
            if let Some(headers) = headers {
                params["headers"] = json!(bidi_headers(&headers));
            }
            ("network.continueRequest", params)
        }
    }
}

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
    transport: Arc<BidiTransport>,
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
        let transport = Arc::new(BidiTransport::connect(ws_url, command_timeout).await?);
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

    /// Registers a preload script via `script.addPreloadScript` scoped to the
    /// whole browser (`contexts: None`) or specific browsing contexts/tabs.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if registration fails
    /// or omits `script`.
    pub async fn add_preload_script_for_contexts(
        &self,
        function_declaration: &str,
        contexts: Option<&[&str]>,
    ) -> Result<String, SeleniumBaseError> {
        let mut params = json!({ "functionDeclaration": function_declaration });
        if let Some(contexts) = contexts {
            params["contexts"] = json!(contexts);
        }
        let res = self.execute("script.addPreloadScript", params).await?;
        res["script"].as_str().map(str::to_owned).ok_or_else(|| {
            SeleniumBaseError::cdp_driver("script.addPreloadScript returned no script")
        })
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
        self.add_preload_script_for_contexts(function_declaration, None)
            .await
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

    /// Registers a network intercept via `network.addIntercept` scoped to the
    /// whole browser (`contexts: None`) or specific browsing contexts/tabs.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if registration fails
    /// or omits `intercept`.
    pub async fn add_intercept_for_contexts(
        &self,
        phases: &[&str],
        url_patterns: &[Value],
        contexts: Option<&[&str]>,
    ) -> Result<String, SeleniumBaseError> {
        let mut params = json!({
            "phases": phases,
            "urlPatterns": url_patterns,
        });
        if let Some(contexts) = contexts {
            params["contexts"] = json!(contexts);
        }
        let res = self.execute("network.addIntercept", params).await?;
        res["intercept"].as_str().map(str::to_owned).ok_or_else(|| {
            SeleniumBaseError::cdp_driver("network.addIntercept returned no intercept")
        })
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
        self.add_intercept_for_contexts(phases, url_patterns, None)
            .await
    }

    /// Continues a paused request via `network.continueRequest`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) on BiDi failure.
    pub async fn continue_request(
        &self,
        request_id: &str,
        url: Option<&str>,
        method: Option<&str>,
        headers: Option<&[(String, String)]>,
    ) -> Result<(), SeleniumBaseError> {
        let mut params = json!({ "request": request_id });
        if let Some(url) = url {
            params["url"] = json!(url);
        }
        if let Some(method) = method {
            params["method"] = json!(method);
        }
        if let Some(headers) = headers {
            params["headers"] = json!(bidi_headers(headers));
        }
        self.execute("network.continueRequest", params)
            .await
            .map(drop)
    }

    /// Fails a paused request via `network.failRequest`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) on BiDi failure.
    pub async fn fail_request(&self, request_id: &str) -> Result<(), SeleniumBaseError> {
        self.execute("network.failRequest", json!({ "request": request_id }))
            .await
            .map(drop)
    }

    /// Answers a paused request via `network.provideResponse`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) on BiDi failure.
    pub async fn provide_response(
        &self,
        request_id: &str,
        status: u16,
        headers: &[(String, String)],
        body: &[u8],
    ) -> Result<(), SeleniumBaseError> {
        let encoded = base64::engine::general_purpose::STANDARD.encode(body);
        self.execute(
            "network.provideResponse",
            json!({
                "request": request_id,
                "statusCode": status,
                "headers": bidi_headers(headers),
                "body": { "type": "base64", "value": encoded },
            }),
        )
        .await
        .map(drop)
    }

    /// Applies a reusable [`BrowserPolicy`] to this Firefox BiDi session:
    /// installs `init_scripts` and optional `shield_webrtc` via
    /// `script.addPreloadScript`, and (when rules are present) installs a
    /// `beforeRequestSent` intercept backed by a background responder task.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if BiDi rejects
    /// preload script or intercept registration.
    pub async fn apply_policy(
        &self,
        policy: &BrowserPolicy,
    ) -> Result<BidiPolicyHandle, SeleniumBaseError> {
        let mut preload_ids = Vec::new();
        for script in &policy.init_scripts {
            let wrapped = format!("() => {{\n{script}\n}}");
            preload_ids.push(self.add_preload_script(&wrapped).await?);
        }
        if policy.shield_webrtc {
            let wrapped = format!("() => {{\n{RELAY_ONLY_SHIM}\n}}");
            preload_ids.push(self.add_preload_script(&wrapped).await?);
        }
        if let Some(script) = policy.color_scheme.and_then(ColorScheme::preload_script) {
            let wrapped = format!("() => {{\n{script}\n}}");
            preload_ids.push(self.add_preload_script(&wrapped).await?);
        }
        let mut intercept_id = None;
        let mut responder = None;
        if !policy.intercept_rules.is_empty() || !policy.fallback_intercept_rules.is_empty() {
            let id = self.add_intercept(&["beforeRequestSent"], &[]).await?;
            self.execute(
                "session.subscribe",
                json!({ "events": ["network.beforeRequestSent"] }),
            )
            .await?;
            let mut events = self.events();
            let transport = Arc::clone(&self.transport);
            let rules = Arc::new(policy.intercept_rules.clone());
            let fallback = Arc::new(policy.fallback_intercept_rules.clone());
            responder = Some(tokio::spawn(async move {
                while let Ok(event) = events.recv().await {
                    if event.method != "network.beforeRequestSent" {
                        continue;
                    }
                    if event.params["isBlocked"].as_bool() != Some(true) {
                        continue;
                    }
                    let req = parse_bidi_request(&event.params["request"]);
                    let Some(request_id) = event.params["request"]["request"].as_str() else {
                        continue;
                    };
                    let action = resolve_bidi_request(&rules, &fallback, &req);
                    let (method, params) = bidi_answer(request_id, action);
                    if let Err(error) = transport.send(method, params).await {
                        tracing::debug!(request_id, method, %error, "BiDi policy answer failed");
                    }
                }
            }));
            intercept_id = Some(id);
        }
        Ok(BidiPolicyHandle {
            preload_ids,
            intercept_id,
            responder,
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
        if let Err(error) = self.transport.send("session.end", json!({})).await {
            tracing::debug!(%error, "Firefox BiDi session.end failed during close");
        }
        self.transport.close_ws().await;
        if let Some(mut child) = self.process.take() {
            if let Err(error) = child.kill().await {
                tracing::debug!(%error, "Firefox BiDi process kill failed during close");
            }
            child.wait().await?;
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
        tokio::time::sleep(Duration::from_millis(5)).await;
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

    #[tokio::test]
    async fn driverless_firefox_bidi_applies_and_stops_browser_policy() {
        let server = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "session.new" => Ok(json!({ "sessionId": "bidi-pol", "capabilities": {} })),
            "browsingContext.getTree" => Ok(json!({ "contexts": [{ "context": "ctx-1" }] })),
            "script.addPreloadScript" => Ok(json!({ "script": "pre-1" })),
            "network.addIntercept" => Ok(json!({ "intercept": "int-1" })),
            _ => Ok(json!({})),
        })
        .await;

        let browser = FirefoxBidiBrowser::connect(server.url()).await.unwrap();
        let policy = BrowserPolicy::new()
            .init_script("window.__ff = true;")
            .shield_webrtc(true)
            .color_scheme(ColorScheme::Dark)
            .intercept_rule(
                crate::sb_cdp::Rule::modify()
                    .site("example.com")
                    .remove_header_prefix("sec-ch-"),
            );

        let handle = browser.apply_policy(&policy).await.unwrap();
        assert_eq!(handle.preload_script_count(), 3);
        handle.stop(&browser).await.unwrap();
        browser.close().await.unwrap();

        let methods: Vec<String> = server.commands().into_iter().map(|c| c.method).collect();
        assert!(methods.contains(&"script.addPreloadScript".to_owned()));
        assert!(methods.contains(&"network.addIntercept".to_owned()));
        assert!(methods.contains(&"network.removeIntercept".to_owned()));
        assert!(methods.contains(&"script.removePreloadScript".to_owned()));
    }
}
