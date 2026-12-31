//! Driverless Firefox WebDriver BiDi launcher and session backend.
//!
//! Launches Firefox directly with `--remote-debugging-port` and speaks W3C
//! WebDriver BiDi over WebSocket (`ws://127.0.0.1:<port>/session`) with zero
//! `geckodriver` binary required.

mod client;
mod helpers;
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

use crate::base::ad_block_list::AdBlockList;
use crate::base::binaries::{self, Platform};
use crate::base::kind::Browser;
use crate::base::options::{ExtensionArchive, WindowPosition};
use crate::base::virtual_display::{self, BrowserWindow, XvfbProcess};
use crate::common::orphan_guard::OrphanGuard;
use crate::error::{ErrorKind, SeleniumBaseError};
use crate::sb_cdp::intercept_types::{
    BidiRuleAction, Request, ResourceType, bidi_headers, resolve_bidi_request,
};
use crate::sb_cdp::types::{ColorScheme, RELAY_ONLY_SHIM};
use crate::sb_cdp::{BrowserPolicy, Rule};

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
    /// Returns [`ErrorKind::CdpDriver`] if BiDi rejects removal.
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

/// Maps W3C WebDriver BiDi `network.RequestData` `destination` and
/// `initiatorType` fields (plus WebSocket URL schemes) to [`ResourceType`].
pub(crate) fn resource_type_from_bidi(
    destination: Option<&str>,
    initiator_type: Option<&str>,
    url: &str,
) -> ResourceType {
    if url.starts_with("ws://") || url.starts_with("wss://") {
        return ResourceType::WebSocket;
    }
    match destination
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "document" | "iframe" | "frame" | "fencedframe" => ResourceType::Document,
        "style" | "stylesheet" => ResourceType::Stylesheet,
        "image" => ResourceType::Image,
        "audio" | "video" | "track" | "media" => ResourceType::Media,
        "font" => ResourceType::Font,
        "script" | "worker" | "sharedworker" | "serviceworker" => ResourceType::Script,
        "fetch" => ResourceType::Fetch,
        "xhr" | "xmlhttprequest" => ResourceType::Xhr,
        "websocket" => ResourceType::WebSocket,
        "" => match initiator_type
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "xmlhttprequest" | "xhr" => ResourceType::Xhr,
            "fetch" => ResourceType::Fetch,
            "script" => ResourceType::Script,
            "img" | "image" => ResourceType::Image,
            "css" => ResourceType::Stylesheet,
            "iframe" | "frame" | "document" => ResourceType::Document,
            "audio" | "video" => ResourceType::Media,
            "websocket" => ResourceType::WebSocket,
            _ => ResourceType::Other,
        },
        _ => ResourceType::Other,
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
    let url = req["url"].as_str().unwrap_or_default().to_owned();
    let resource_type = resource_type_from_bidi(
        req["destination"].as_str(),
        req["initiatorType"].as_str(),
        &url,
    );
    Request {
        url,
        method: req["method"].as_str().unwrap_or("GET").to_owned(),
        resource_type,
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

/// Target permission state for WebDriver BiDi `permissions.setPermission`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BidiPermissionState {
    /// Grant the permission without prompting.
    Granted,
    /// Deny the permission without prompting.
    Denied,
    /// Restore the browser's default prompt behavior.
    Prompt,
}

impl BidiPermissionState {
    /// Wire representation expected by `permissions.setPermission`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Granted => "granted",
            Self::Denied => "denied",
            Self::Prompt => "prompt",
        }
    }
}

/// Geolocation coordinates for WebDriver BiDi `emulation.setGeolocationOverride`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BidiGeolocation {
    /// Latitude in decimal degrees (`-90.0..=90.0`).
    pub latitude: f64,
    /// Longitude in decimal degrees (`-180.0..=180.0`).
    pub longitude: f64,
    /// Optional accuracy radius in meters.
    pub accuracy: Option<f64>,
}

impl BidiGeolocation {
    /// Creates geolocation coordinates with optional accuracy in meters.
    #[must_use]
    pub const fn new(latitude: f64, longitude: f64, accuracy: Option<f64>) -> Self {
        Self {
            latitude,
            longitude,
            accuracy,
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

/// BiDi preload script hiding `navigator.webdriver` when Firefox exposes `true`
/// under `--remote-debugging-port` despite `dom.webdriver.enabled = false`.
const FIREFOX_WEBDRIVER_PRELOAD: &str = r"() => {
  try {
    const proto =
      typeof Navigator !== 'undefined' && Navigator.prototype
        ? Navigator.prototype
        : typeof WorkerNavigator !== 'undefined' && WorkerNavigator.prototype
          ? WorkerNavigator.prototype
          : null;
    if (!proto || typeof navigator === 'undefined' || navigator.webdriver !== true) {
      return;
    }
    const nativeToString = Function.prototype.toString;
    const getter = Object.getOwnPropertyDescriptor(
      { get webdriver() { return false; } },
      'webdriver',
    ).get;
    const masked = new WeakMap();
    masked.set(getter, 'function get webdriver() {\n    [native code]\n}');
    const wrappedToString = {
      toString() {
        if (masked.has(this)) return masked.get(this);
        return nativeToString.call(this);
      },
    }.toString;
    masked.set(wrappedToString, nativeToString.call(nativeToString));
    Object.defineProperty(Function.prototype, 'toString', {
      value: wrappedToString,
      writable: true,
      enumerable: false,
      configurable: true,
    });
    if (Object.prototype.hasOwnProperty.call(navigator, 'webdriver')) {
      delete navigator.webdriver;
    }
    Object.defineProperty(proto, 'webdriver', {
      get: getter,
      set: undefined,
      enumerable: true,
      configurable: true,
    });
  } catch (_) {}
}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CertVerification {
    Strict,
    AcceptInsecure,
}

/// Driverless Firefox WebDriver BiDi browser session.
#[derive(Debug)]
pub struct FirefoxBidiBrowser {
    transport: Arc<BidiTransport>,
    ws_url: String,
    session_id: Option<String>,
    default_context: Option<String>,
    process: Option<Child>,
    policy_handle: Option<BidiPolicyHandle>,
    color_scheme_preload: tokio::sync::Mutex<Option<String>>,
    _virtual_display: Option<XvfbProcess>,
    _profile: Option<TempDir>,
    _guard: Option<OrphanGuard>,
}

impl FirefoxBidiBrowser {
    /// Launches Firefox directly (without `geckodriver`) or connects to
    /// [`FirefoxBidiOptions::ws_url`] when provided.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if no Firefox
    /// executable can be found, or if the BiDi WebSocket handshake, `session.new`,
    /// or initial session setup fails.
    pub async fn launch(options: FirefoxBidiOptions) -> Result<Self, SeleniumBaseError> {
        if let Some(ws_url) = options.ws_url.as_deref() {
            let cert_verification = if options.accept_insecure_certs {
                CertVerification::AcceptInsecure
            } else {
                CertVerification::Strict
            };
            let mut browser =
                Self::connect_with_timeout(ws_url, options.command_timeout, cert_verification)
                    .await?;
            browser.apply_launch_options(&options).await?;
            return Ok(browser);
        }

        let binary = match &options.executable_path {
            Some(path) => path.clone(),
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
        let (profile_temp, profile_dir) = match &options.user_data_dir {
            Some(dir) => (None, dir.clone()),
            None => {
                let temp = TempDir::new()?;
                let path = temp.path().to_path_buf();
                (Some(temp), path)
            }
        };
        write_user_js(&profile_dir, &options.prefs).await?;

        let virtual_display = start_virtual_display(&options).await?;
        let mut cmd = Command::new(&binary);
        cmd.arg("--no-remote")
            .arg("--profile")
            .arg(&profile_dir)
            .arg("--remote-debugging-port")
            .arg(port.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(xvfb) = virtual_display.as_ref() {
            cmd.env("DISPLAY", xvfb.display());
        }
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
        let cert_verification = if options.accept_insecure_certs {
            CertVerification::AcceptInsecure
        } else {
            CertVerification::Strict
        };
        let mut browser =
            Self::connect_with_timeout(&ws_url, options.command_timeout, cert_verification).await?;
        browser.process = Some(child);
        browser._virtual_display = virtual_display;
        browser._profile = profile_temp;
        browser._guard = guard;
        if let Err(error) = browser.apply_launch_options(&options).await {
            drop(browser.close().await);
            return Err(error);
        }
        Ok(browser)
    }

    /// Connects to an existing WebDriver BiDi WebSocket endpoint (`ws://...`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if the WebSocket
    /// connection or `session.new` fails.
    pub async fn connect(ws_url: impl AsRef<str>) -> Result<Self, SeleniumBaseError> {
        Self::connect_with_timeout(
            ws_url.as_ref(),
            Duration::from_secs(30),
            CertVerification::Strict,
        )
        .await
    }

    async fn connect_with_timeout(
        ws_url: &str,
        command_timeout: Duration,
        cert_verification: CertVerification,
    ) -> Result<Self, SeleniumBaseError> {
        let transport = Arc::new(BidiTransport::connect(ws_url, command_timeout).await?);
        let capabilities = match cert_verification {
            CertVerification::AcceptInsecure => {
                json!({ "alwaysMatch": { "acceptInsecureCerts": true } })
            }
            CertVerification::Strict => json!({}),
        };
        let session = transport
            .send("session.new", json!({ "capabilities": capabilities }))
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
            policy_handle: None,
            color_scheme_preload: tokio::sync::Mutex::new(None),
            _virtual_display: None,
            _profile: None,
            _guard: None,
        })
    }

    async fn apply_launch_options(
        &mut self,
        options: &FirefoxBidiOptions,
    ) -> Result<(), SeleniumBaseError> {
        if options.prefs.get("dom.webdriver.enabled") != Some(&Value::Bool(true)) {
            self.add_preload_script(FIREFOX_WEBDRIVER_PRELOAD).await?;
        }
        if let Some(timezone) = options.timezone.as_deref() {
            self.set_timezone_override(Some(timezone)).await?;
        }
        if let Some((latitude, longitude, accuracy)) = options.geolocation {
            self.set_geolocation_override(Some(BidiGeolocation::new(
                latitude, longitude, accuracy,
            )))
            .await?;
        }
        if options.ad_block {
            let policy = match &options.ad_block_list {
                Some(list) => list.hosts().fold(BrowserPolicy::new(), |acc, host| {
                    acc.intercept_rule(Rule::block().site(host))
                }),
                None => BrowserPolicy::new().ad_block(true),
            };
            if policy.ad_block || !policy.intercept_rules.is_empty() {
                self.policy_handle = Some(self.apply_policy(&policy).await?);
            }
        }
        if (options.mobile || options.device_metrics.is_some())
            && let Some(ctx) = self.default_context.as_deref()
        {
            let metrics = options.device_metrics.unwrap_or_default();
            self.set_viewport(
                ctx,
                metrics.width,
                metrics.height,
                Some(metrics.pixel_ratio),
            )
            .await?;
        }
        if let Some(position) = options.window_position {
            self.apply_window_position(position).await;
        }
        self.install_extensions(&options.extensions, &options.extension_archives)
            .await?;
        if let Some(url) = options.url.as_deref()
            && let Some(ctx) = self.default_context.as_deref()
        {
            self.navigate(ctx, url).await?;
        }
        Ok(())
    }

    async fn apply_window_position(&self, position: WindowPosition) {
        let client_window = match self.execute("browser.getClientWindows", json!({})).await {
            Ok(res) => res["clientWindows"]
                .as_array()
                .and_then(|windows| windows.first())
                .and_then(|win| win["clientWindow"].as_str())
                .map(str::to_owned),
            Err(error) => {
                tracing::debug!(%error, "Firefox BiDi browser.getClientWindows unsupported");
                return;
            }
        };
        let Some(client_window) = client_window else {
            return;
        };
        if let Err(error) = self
            .execute(
                "browser.setClientWindowState",
                json!({
                    "clientWindow": client_window,
                    "state": "normal",
                    "x": position.x,
                    "y": position.y,
                }),
            )
            .await
        {
            tracing::debug!(%error, "Firefox BiDi browser.setClientWindowState unsupported");
        }
    }

    async fn install_extensions(
        &self,
        extensions: &[std::path::PathBuf],
        archives: &[ExtensionArchive],
    ) -> Result<(), SeleniumBaseError> {
        for dir in extensions {
            self.execute(
                "webExtension.install",
                json!({
                    "extensionData": {
                        "type": "path",
                        "path": dir.display().to_string(),
                    }
                }),
            )
            .await?;
        }
        for archive in archives {
            let is_crx = archive
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("crx"));
            if is_crx {
                return Err(SeleniumBaseError::invalid_config(format!(
                    "Firefox BiDi cannot install Chromium .crx extension archive {}",
                    archive.path().display()
                )));
            }
            self.execute(
                "webExtension.install",
                json!({
                    "extensionData": {
                        "type": "archivePath",
                        "path": archive.path().display().to_string(),
                    }
                }),
            )
            .await?;
        }
        Ok(())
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
    /// Returns [`ErrorKind::CdpDriver`] if the transport
    /// fails or Firefox returns a BiDi error.
    pub async fn execute(&self, method: &str, params: Value) -> Result<Value, SeleniumBaseError> {
        self.transport.send(method, params).await
    }

    /// Queries `browsingContext.getTree`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] on BiDi failure.
    pub async fn tree(&self) -> Result<Value, SeleniumBaseError> {
        self.execute("browsingContext.getTree", json!({})).await
    }

    /// Creates a new tab or window (`"tab"` or `"window"`) via `browsingContext.create`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if creation fails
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
    /// Returns [`ErrorKind::CdpDriver`] on navigation failure.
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
    /// Returns [`ErrorKind::CdpDriver`] on script or protocol error.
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
    /// Returns [`ErrorKind::CdpDriver`] if registration fails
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
    /// Returns [`ErrorKind::CdpDriver`] if registration fails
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
    /// Returns [`ErrorKind::CdpDriver`] on BiDi failure.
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
    /// Returns [`ErrorKind::CdpDriver`] if registration fails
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
    /// Returns [`ErrorKind::CdpDriver`] if registration fails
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
    /// Returns [`ErrorKind::CdpDriver`] on BiDi failure.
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
    /// Returns [`ErrorKind::CdpDriver`] on BiDi failure.
    pub async fn fail_request(&self, request_id: &str) -> Result<(), SeleniumBaseError> {
        self.execute("network.failRequest", json!({ "request": request_id }))
            .await
            .map(drop)
    }

    /// Answers a paused request via `network.provideResponse`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] on BiDi failure.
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
    /// installs `init_scripts`, optional `shield_webrtc`, and optional
    /// `color_scheme` via `script.addPreloadScript`, and (when intercept rules
    /// or `ad_block` are enabled) installs a `beforeRequestSent` intercept
    /// backed by a background responder task.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if BiDi rejects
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
        let ad_block_list = policy.ad_block.then(|| Arc::new(AdBlockList::builtin()));
        let mut intercept_id = None;
        let mut responder = None;
        if !policy.intercept_rules.is_empty()
            || !policy.fallback_intercept_rules.is_empty()
            || ad_block_list.is_some()
        {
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
                    let action = if ad_block_list
                        .as_deref()
                        .is_some_and(|list| list.is_blocked(&req.url))
                    {
                        BidiRuleAction::Fail
                    } else {
                        resolve_bidi_request(&rules, &fallback, &req)
                    };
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

    /// Overrides or clears the browser timezone via `emulation.setTimezoneOverride`.
    ///
    /// Pass `Some("America/New_York")` (or a UTC offset like `"+09:00"`) to set,
    /// or `None` to clear the override.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] on BiDi failure.
    pub async fn set_timezone_override(
        &self,
        timezone: Option<&str>,
    ) -> Result<(), SeleniumBaseError> {
        self.execute(
            "emulation.setTimezoneOverride",
            json!({ "timezone": timezone }),
        )
        .await
        .map(drop)
    }

    /// Overrides or clears the browser geolocation via `emulation.setGeolocationOverride`.
    ///
    /// Pass `Some(coordinates)` to set the override globally, or `None` to clear it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] on BiDi failure.
    pub async fn set_geolocation_override(
        &self,
        coordinates: Option<BidiGeolocation>,
    ) -> Result<(), SeleniumBaseError> {
        let params = match coordinates {
            Some(coords) => {
                let mut obj = json!({
                    "latitude": coords.latitude,
                    "longitude": coords.longitude,
                });
                if let Some(accuracy) = coords.accuracy {
                    obj["accuracy"] = json!(accuracy);
                }
                json!({ "coordinates": obj })
            }
            None => json!({ "coordinates": null }),
        };
        self.execute("emulation.setGeolocationOverride", params)
            .await
            .map(drop)
    }

    /// Overrides or clears the navigator locale via `emulation.setLocaleOverride`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] on BiDi failure.
    pub async fn set_locale_override(&self, locale: Option<&str>) -> Result<(), SeleniumBaseError> {
        self.execute("emulation.setLocaleOverride", json!({ "locale": locale }))
            .await
            .map(drop)
    }

    /// Sets the viewport size and optional device pixel ratio of `context` via
    /// `browsingContext.setViewport`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] on BiDi failure.
    pub async fn set_viewport(
        &self,
        context: &str,
        width: u32,
        height: u32,
        device_pixel_ratio: Option<f64>,
    ) -> Result<(), SeleniumBaseError> {
        let mut params = json!({
            "context": context,
            "viewport": { "width": width, "height": height },
        });
        if let Some(dpr) = device_pixel_ratio {
            params["devicePixelRatio"] = json!(dpr);
        }
        self.execute("browsingContext.setViewport", params)
            .await
            .map(drop)
    }

    /// Renders `context` as a PDF via `browsingContext.print` and returns the raw PDF bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if BiDi fails,
    /// omits `data`, or returns invalid base64.
    pub async fn print(&self, context: &str) -> Result<Vec<u8>, SeleniumBaseError> {
        let res = self
            .execute(
                "browsingContext.print",
                json!({
                    "context": context,
                    "background": true,
                    "shrinkToFit": true,
                }),
            )
            .await?;
        decode_bidi_base64(&res, "browsingContext.print")
    }

    /// Captures a full-document PNG screenshot of `context` via
    /// `browsingContext.captureScreenshot` with `origin: "document"`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if BiDi fails,
    /// omits `data`, or returns invalid base64.
    pub async fn capture_full_screenshot(
        &self,
        context: &str,
    ) -> Result<Vec<u8>, SeleniumBaseError> {
        let res = self
            .execute(
                "browsingContext.captureScreenshot",
                json!({
                    "context": context,
                    "origin": "document",
                }),
            )
            .await?;
        decode_bidi_base64(&res, "browsingContext.captureScreenshot")
    }

    /// Sets a browser permission state for `origin` via `permissions.setPermission`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] on BiDi failure.
    pub async fn set_permission(
        &self,
        name: &str,
        state: BidiPermissionState,
        origin: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.execute(
            "permissions.setPermission",
            json!({
                "descriptor": { "name": name },
                "state": state.as_str(),
                "origin": origin,
            }),
        )
        .await
        .map(drop)
    }

    /// Creates an isolated user context (separate cookie/storage partition) via
    /// `browser.createUserContext` and returns its user context id.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if creation fails
    /// or the response omits `userContext`.
    pub async fn create_user_context(&self) -> Result<String, SeleniumBaseError> {
        let res = self.execute("browser.createUserContext", json!({})).await?;
        res["userContext"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| {
                SeleniumBaseError::cdp_driver("browser.createUserContext returned no userContext")
            })
    }

    /// Removes a network intercept via `network.removeIntercept`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] on BiDi failure.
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
    /// Returns [`ErrorKind::CdpDriver`] on BiDi failure.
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
    /// Returns [`ErrorKind::Io`] if waiting on the child process fails.
    pub async fn close(mut self) -> Result<(), SeleniumBaseError> {
        if let Some(handle) = self.policy_handle.take()
            && let Err(error) = handle.stop(&self).await
        {
            tracing::debug!(%error, "Firefox BiDi policy cleanup failed during close");
        }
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

fn decode_bidi_base64(res: &Value, command: &str) -> Result<Vec<u8>, SeleniumBaseError> {
    let data = res["data"].as_str().ok_or_else(|| {
        SeleniumBaseError::cdp_driver(format!("{command} returned no base64 data"))
    })?;
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|error| {
            SeleniumBaseError::cdp_driver(format!("{command} returned invalid base64: {error:#}"))
                .with_source(error)
        })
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
    if !prefs.contains_key("dom.webdriver.enabled") {
        out.push_str("user_pref(\"dom.webdriver.enabled\", false);\n");
    }
    for (key, value) in prefs {
        let _ = writeln!(out, "user_pref({key:?}, {value});");
    }
    tokio::fs::write(profile_dir.join("user.js"), out).await?;
    Ok(())
}

async fn start_virtual_display(
    options: &FirefoxBidiOptions,
) -> Result<Option<XvfbProcess>, SeleniumBaseError> {
    let Some(screen) = options.virtual_display else {
        return Ok(None);
    };
    if !virtual_display::wanted(
        Some(screen),
        BrowserWindow::from_headless(options.headless),
        Platform::current(),
    ) {
        tracing::debug!("no virtual display is started: it needs a headed browser on Linux");
        return Ok(None);
    }
    tokio::task::spawn_blocking(move || XvfbProcess::start(screen))
        .await
        .map_err(|error| {
            SeleniumBaseError::new(
                ErrorKind::BrowserLaunch {
                    binary: "Xvfb".to_owned(),
                    reason: format!("Xvfb launcher task failed: {error:#}"),
                },
                error,
            )
        })?
        .map(Some)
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
        let browser = FirefoxBidiBrowser::launch(opts)
            .await
            .expect("launch instance");
        assert_eq!(browser.session_id(), Some("bidi-sess-1"));
        assert_eq!(browser.default_context(), Some("ctx-1"));
        assert_eq!(
            browser.tree().await.expect("tree should succeed")["contexts"][0]["context"],
            "ctx-1"
        );

        let ctx2 = browser
            .create_context("tab")
            .await
            .expect("create context should succeed");
        assert_eq!(ctx2, "ctx-2");
        let nav = browser
            .navigate("ctx-1", "https://example.com")
            .await
            .expect("navigate page");
        assert_eq!(nav["url"], "https://example.com");

        let eval = browser
            .evaluate("ctx-1", "21 * 2", false)
            .await
            .expect("evaluate script on page");
        assert_eq!(eval["result"]["value"], 42);

        let preload_id = browser
            .add_preload_script("() => { window.__x = 1; }")
            .await
            .expect("add preload script should succeed");
        assert_eq!(preload_id, "preload-1");
        browser
            .remove_preload_script(&preload_id)
            .await
            .expect("remove preload script should succeed");

        let intercept_id = browser
            .add_intercept(
                &["authRequired"],
                &[json!({ "type": "string", "pattern": "https://example.com/*" })],
            )
            .await
            .expect("add intercept should succeed");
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
            .expect("continue with auth should succeed");
        browser
            .remove_intercept(&intercept_id)
            .await
            .expect("remove intercept should succeed");

        browser.close().await.expect("close handle");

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

        let browser = FirefoxBidiBrowser::connect(server.url())
            .await
            .expect("connect to endpoint");
        let err = browser
            .navigate("ctx-1", "not-a-url")
            .await
            .expect_err("navigate should fail");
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

        let browser = FirefoxBidiBrowser::connect(server.url())
            .await
            .expect("connect to endpoint");
        let policy = BrowserPolicy::new()
            .init_script("window.__ff = true;")
            .shield_webrtc(true)
            .color_scheme(ColorScheme::Dark)
            .intercept_rule(
                crate::sb_cdp::Rule::modify()
                    .site("example.com")
                    .remove_header_prefix("sec-ch-"),
            );

        let handle = browser
            .apply_policy(&policy)
            .await
            .expect("apply policy should succeed");
        assert_eq!(handle.preload_script_count(), 3);
        handle
            .stop(&browser)
            .await
            .expect("stop session or service");
        browser.close().await.expect("close handle");

        let methods: Vec<String> = server.commands().into_iter().map(|c| c.method).collect();
        assert!(methods.contains(&"script.addPreloadScript".to_owned()));
        assert!(methods.contains(&"network.addIntercept".to_owned()));
        assert!(methods.contains(&"network.removeIntercept".to_owned()));
        assert!(methods.contains(&"script.removePreloadScript".to_owned()));
    }

    #[tokio::test]
    async fn write_user_js_disables_webdriver_by_default_and_respects_override() {
        let dir = TempDir::new().expect("tempdir");
        let empty = std::collections::BTreeMap::new();
        write_user_js(dir.path(), &empty)
            .await
            .expect("write default user.js");
        let default_js = tokio::fs::read_to_string(dir.path().join("user.js"))
            .await
            .expect("read default user.js");
        assert!(default_js.contains("user_pref(\"dom.webdriver.enabled\", false);"));

        let mut overridden = std::collections::BTreeMap::new();
        overridden.insert("dom.webdriver.enabled".to_owned(), json!(true));
        write_user_js(dir.path(), &overridden)
            .await
            .expect("write overridden user.js");
        let custom_js = tokio::fs::read_to_string(dir.path().join("user.js"))
            .await
            .expect("read custom user.js");
        assert!(custom_js.contains("user_pref(\"dom.webdriver.enabled\", true);"));
        assert!(!custom_js.contains("user_pref(\"dom.webdriver.enabled\", false);"));
    }

    #[test]
    fn parse_bidi_request_maps_destination_and_initiator_to_resource_type() {
        for (destination, initiator, url, expected) in [
            (
                Some("document"),
                None,
                "https://a.test/",
                ResourceType::Document,
            ),
            (
                Some("iframe"),
                None,
                "https://a.test/frame",
                ResourceType::Document,
            ),
            (
                Some("style"),
                None,
                "https://a.test/app.css",
                ResourceType::Stylesheet,
            ),
            (
                Some("stylesheet"),
                None,
                "https://a.test/app.css",
                ResourceType::Stylesheet,
            ),
            (
                Some("image"),
                None,
                "https://a.test/logo.png",
                ResourceType::Image,
            ),
            (
                Some("audio"),
                None,
                "https://a.test/a.mp3",
                ResourceType::Media,
            ),
            (
                Some("video"),
                None,
                "https://a.test/v.mp4",
                ResourceType::Media,
            ),
            (
                Some("font"),
                None,
                "https://a.test/f.woff2",
                ResourceType::Font,
            ),
            (
                Some("script"),
                None,
                "https://a.test/app.js",
                ResourceType::Script,
            ),
            (
                Some("worker"),
                None,
                "https://a.test/sw.js",
                ResourceType::Script,
            ),
            (
                Some("fetch"),
                None,
                "https://a.test/api",
                ResourceType::Fetch,
            ),
            (
                Some(""),
                Some("xmlhttprequest"),
                "https://a.test/xhr",
                ResourceType::Xhr,
            ),
            (
                Some(""),
                Some("fetch"),
                "https://a.test/api",
                ResourceType::Fetch,
            ),
            (Some(""), None, "wss://a.test/ws", ResourceType::WebSocket),
            (None, None, "https://a.test/unknown", ResourceType::Other),
        ] {
            let mut raw = json!({
                "request": "r1",
                "url": url,
                "method": "GET",
                "headers": [],
            });
            if let Some(dest) = destination {
                raw["destination"] = json!(dest);
            }
            if let Some(init) = initiator {
                raw["initiatorType"] = json!(init);
            }
            let parsed = parse_bidi_request(&raw);
            assert_eq!(
                parsed.resource_type, expected,
                "dest={destination:?} init={initiator:?} url={url}"
            );
        }
    }

    #[tokio::test]
    async fn driverless_firefox_bidi_typed_helpers_send_expected_wire_commands() {
        let server = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "session.new" => Ok(json!({ "sessionId": "bidi-helpers", "capabilities": {} })),
            "browsingContext.getTree" => Ok(json!({ "contexts": [{ "context": "ctx-1" }] })),
            "browsingContext.print" => Ok(json!({ "data": "JVBERi0xLjQ=" })),
            "browsingContext.captureScreenshot" => Ok(json!({ "data": "iVBORw==" })),
            "browser.createUserContext" => Ok(json!({ "userContext": "uc-99" })),
            _ => Ok(json!({})),
        })
        .await;

        let browser = FirefoxBidiBrowser::connect(server.url())
            .await
            .expect("connect to endpoint");
        browser
            .set_timezone_override(Some("Europe/Berlin"))
            .await
            .expect("set timezone override should succeed");
        browser
            .set_timezone_override(None)
            .await
            .expect("set timezone override should succeed");
        browser
            .set_geolocation_override(Some(BidiGeolocation::new(48.85, 2.35, Some(10.0))))
            .await
            .expect("set geolocation override should succeed");
        browser
            .set_locale_override(Some("fr-FR"))
            .await
            .expect("set locale override should succeed");
        browser
            .set_viewport("ctx-1", 1280, 800, Some(2.0))
            .await
            .expect("set viewport should succeed");
        let pdf = browser.print("ctx-1").await.expect("print should succeed");
        assert_eq!(pdf, b"%PDF-1.4");
        let png = browser
            .capture_full_screenshot("ctx-1")
            .await
            .expect("capture full screenshot should succeed");
        assert_eq!(png, b"\x89PNG");
        browser
            .set_permission(
                "geolocation",
                BidiPermissionState::Granted,
                "https://example.com",
            )
            .await
            .expect("set permission should succeed");
        let uc = browser
            .create_user_context()
            .await
            .expect("create user context should succeed");
        assert_eq!(uc, "uc-99");
        browser.close().await.expect("close handle");

        let cmds = server.commands();
        let find = |method: &str| {
            cmds.iter()
                .find(|c| c.method == method)
                .unwrap_or_else(|| panic!("missing command {method}"))
        };
        assert_eq!(
            find("emulation.setTimezoneOverride").params,
            json!({ "timezone": "Europe/Berlin" })
        );
        assert_eq!(
            find("browsingContext.setViewport").params,
            json!({
                "context": "ctx-1",
                "viewport": { "width": 1280, "height": 800 },
                "devicePixelRatio": 2.0,
            })
        );
        assert_eq!(
            find("browsingContext.captureScreenshot").params,
            json!({ "context": "ctx-1", "origin": "document" })
        );
        assert_eq!(
            find("permissions.setPermission").params,
            json!({
                "descriptor": { "name": "geolocation" },
                "state": "granted",
                "origin": "https://example.com",
            })
        );
    }

    #[tokio::test]
    async fn driverless_firefox_bidi_policy_blocks_ad_hosts_and_matches_resource_types() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(String, Value)>();
        let server = MockBidiServer::start(move |cmd| {
            if matches!(
                cmd.method.as_str(),
                "network.failRequest" | "network.continueRequest"
            ) {
                let _ = tx.send((cmd.method.clone(), cmd.params.clone()));
            }
            match cmd.method.as_str() {
                "session.new" => Ok(json!({ "sessionId": "bidi-ad", "capabilities": {} })),
                "browsingContext.getTree" => Ok(json!({ "contexts": [{ "context": "ctx-1" }] })),
                "network.addIntercept" => Ok(json!({ "intercept": "int-ad" })),
                _ => Ok(json!({})),
            }
        })
        .await;

        let browser = FirefoxBidiBrowser::connect(server.url())
            .await
            .expect("connect to endpoint");
        let policy = BrowserPolicy::new()
            .ad_block(true)
            .intercept_rule(crate::sb_cdp::Rule::block().resource_type(ResourceType::Image));
        let handle = browser
            .apply_policy(&policy)
            .await
            .expect("apply policy should succeed");

        for (id, url, dest) in [
            (
                "req-ad",
                "https://pagead2.googlesyndication.com/ad.js",
                "script",
            ),
            ("req-img", "https://example.com/hero.png", "image"),
            ("req-doc", "https://example.com/index.html", "document"),
        ] {
            server.send_event(
                "network.beforeRequestSent",
                json!({
                    "context": "ctx-1",
                    "request": {
                        "request": id,
                        "url": url,
                        "method": "GET",
                        "destination": dest,
                        "headers": [],
                        "cookies": [],
                    },
                    "timestamp": 1_700_000_000_000_u64,
                    "isBlocked": true,
                    "intercepts": ["int-ad"],
                }),
            );
        }

        let mut seen = Vec::new();
        for _ in 0..3 {
            seen.push(rx.recv().await.expect("responder answered"));
        }
        assert_eq!(seen[0].0, "network.failRequest");
        assert_eq!(seen[0].1["request"], "req-ad");
        assert_eq!(seen[1].0, "network.failRequest");
        assert_eq!(seen[1].1["request"], "req-img");
        assert_eq!(seen[2].0, "network.continueRequest");
        assert_eq!(seen[2].1["request"], "req-doc");

        handle
            .stop(&browser)
            .await
            .expect("stop session or service");
        browser.close().await.expect("close handle");
    }

    #[tokio::test]
    async fn launch_applies_tls_emulation_ad_block_viewport_extensions_and_start_url() {
        let server = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "session.new" => Ok(json!({ "sessionId": "bidi-full", "capabilities": {} })),
            "browsingContext.getTree" => Ok(json!({ "contexts": [{ "context": "ctx-1" }] })),
            "script.addPreloadScript" => Ok(json!({ "script": "preload-1" })),
            "network.addIntercept" => Ok(json!({ "intercept": "int-1" })),
            "browser.getClientWindows" => Ok(json!({
                "clientWindows": [{ "clientWindow": "win-1" }]
            })),
            "browsingContext.navigate" => {
                Ok(json!({ "navigation": "nav-1", "url": cmd.params["url"] }))
            }
            "webExtension.install" => Ok(json!({ "extension": "ext-1" })),
            _ => Ok(json!({})),
        })
        .await;

        let opts = FirefoxBidiOptions::builder()
            .ws_url(server.url())
            .accept_insecure_certs()
            .timezone("Europe/Berlin")
            .geolocation(52.52, 13.405, Some(10.0))
            .ad_block_list(
                AdBlockList::from_hosts(["ads.example.com"])
                    .expect("AdBlockList::from_hosts should succeed"),
            )
            .device_metrics(crate::base::options::DeviceMetrics::new(390, 844, 3.0))
            .window_position(WindowPosition::new(10, 20))
            .extension("/tmp/ff-ext")
            .extension_archive(
                ExtensionArchive::try_new("/tmp/ff-ext.zip").expect("construct instance"),
            )
            .url("https://example.com/landing")
            .build();

        let browser = FirefoxBidiBrowser::launch(opts)
            .await
            .expect("launch instance");
        browser.close().await.expect("close handle");

        let commands = server.commands();
        let session_new = commands
            .iter()
            .find(|c| c.method == "session.new")
            .expect("session.new sent");
        assert_eq!(
            session_new.params["capabilities"]["alwaysMatch"]["acceptInsecureCerts"],
            json!(true)
        );
        assert!(commands.iter().any(|c| {
            c.method == "emulation.setTimezoneOverride" && c.params["timezone"] == "Europe/Berlin"
        }));
        assert!(commands.iter().any(|c| {
            c.method == "emulation.setGeolocationOverride"
                && c.params["coordinates"]["latitude"] == 52.52
        }));
        assert!(commands.iter().any(|c| {
            c.method == "browsingContext.setViewport"
                && c.params["viewport"]["width"] == 390
                && c.params["devicePixelRatio"] == 3.0
        }));
        assert!(commands.iter().any(|c| {
            c.method == "browser.setClientWindowState" && c.params["x"] == 10 && c.params["y"] == 20
        }));
        assert_eq!(
            commands
                .iter()
                .filter(|c| c.method == "webExtension.install")
                .count(),
            2
        );
        assert!(commands.iter().any(|c| {
            c.method == "browsingContext.navigate"
                && c.params["url"] == "https://example.com/landing"
        }));
        assert!(commands.iter().any(|c| c.method == "network.addIntercept"));
    }

    #[tokio::test]
    async fn launch_rejects_chromium_crx_extension_archive_for_firefox_bidi() {
        let server = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "session.new" => Ok(json!({ "sessionId": "bidi-crx", "capabilities": {} })),
            "browsingContext.getTree" => Ok(json!({ "contexts": [{ "context": "ctx-1" }] })),
            "script.addPreloadScript" => Ok(json!({ "script": "preload-1" })),
            _ => Ok(json!({})),
        })
        .await;

        let opts = FirefoxBidiOptions::builder()
            .ws_url(server.url())
            .extension_archive(
                ExtensionArchive::try_new("/tmp/chrome-only.crx").expect("construct instance"),
            )
            .build();

        let err = FirefoxBidiBrowser::launch(opts)
            .await
            .expect_err("FirefoxBidiBrowser::launch should fail");
        assert!(err.to_string().contains(".crx"), "{err}");
    }

    #[tokio::test]
    async fn launch_registers_webdriver_preload_by_default_and_skips_when_enabled() {
        let server_default = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "session.new" => Ok(json!({ "sessionId": "bidi-wd-default", "capabilities": {} })),
            "browsingContext.getTree" => Ok(json!({ "contexts": [{ "context": "ctx-1" }] })),
            "script.addPreloadScript" => Ok(json!({ "script": "wd-preload-1" })),
            _ => Ok(json!({})),
        })
        .await;

        let browser = FirefoxBidiBrowser::launch(
            FirefoxBidiOptions::builder()
                .ws_url(server_default.url())
                .build(),
        )
        .await
        .expect("default launch should succeed");
        browser.close().await.expect("close default handle");

        let preloads: Vec<_> = server_default
            .commands()
            .into_iter()
            .filter(|cmd| cmd.method == "script.addPreloadScript")
            .collect();
        assert_eq!(
            preloads.len(),
            1,
            "default launch must register webdriver preload script"
        );
        let decl = preloads[0].params["functionDeclaration"]
            .as_str()
            .expect("preload command should include functionDeclaration");
        assert_eq!(decl, FIREFOX_WEBDRIVER_PRELOAD);
        assert!(
            decl.contains("function get webdriver() {\\n    [native code]\\n}"),
            "preload script must mask getter toString with Gecko native format"
        );

        let server_enabled = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "session.new" => Ok(json!({ "sessionId": "bidi-wd-enabled", "capabilities": {} })),
            "browsingContext.getTree" => Ok(json!({ "contexts": [{ "context": "ctx-1" }] })),
            "script.addPreloadScript" => Ok(json!({ "script": "unexpected" })),
            _ => Ok(json!({})),
        })
        .await;

        let browser_enabled = FirefoxBidiBrowser::launch(
            FirefoxBidiOptions::builder()
                .ws_url(server_enabled.url())
                .pref("dom.webdriver.enabled", json!(true))
                .build(),
        )
        .await
        .expect("launch with dom.webdriver.enabled=true should succeed");
        browser_enabled.close().await.expect("close enabled handle");

        let enabled_preloads: Vec<_> = server_enabled
            .commands()
            .into_iter()
            .filter(|cmd| cmd.method == "script.addPreloadScript")
            .collect();
        assert!(
            enabled_preloads.is_empty(),
            "webdriver preload must be skipped when dom.webdriver.enabled is true"
        );
    }
}
