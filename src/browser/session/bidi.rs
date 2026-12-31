//! WebDriver BiDi event subscriptions and log/network forwarding for [`BrowserSession`].

use std::collections::BTreeMap;
use std::sync::Arc;

use base64::Engine as _;
use futures_util::StreamExt;
use serde_json::{Value, json};
use thirtyfour::bidi::BiDi;
use thirtyfour::bidi::BrowsingContextId;
use thirtyfour::bidi::events::{
    AuthRequired, BeforeRequestSent, FetchError, LogEntryAdded, ResponseCompleted, ResponseStarted,
};
use thirtyfour::bidi::modules::browsing_context::{
    CaptureScreenshot, Print, ScreenshotOrigin, SetViewport, Viewport,
};
pub use thirtyfour::bidi::modules::emulation::{ForcedColorsModeTheme, GeolocationCoordinates};
use thirtyfour::bidi::modules::log::LogLevel;
pub use thirtyfour::bidi::modules::network::{
    AuthAction, AuthCredentials, InterceptGuard, InterceptPhase,
};
use thirtyfour::bidi::modules::network::{
    ContinueRequest, FailRequest, ProvideResponse, RequestData,
};
use thirtyfour::bidi::modules::permissions::PermissionState;
pub use thirtyfour::bidi::{BidiEvent, PreloadScriptId, RequestId};
use tokio::sync::mpsc::{Receiver, channel};
use tokio::task::JoinHandle;

use super::browser_session::BrowserSession;
use crate::base::ad_block_list::AdBlockList;
use crate::error::SeleniumBaseError;
use crate::firefox_bidi::{BidiPermissionState, resource_type_from_bidi};
use crate::sb_cdp::BrowserPolicy;
use crate::sb_cdp::intercept_types::{BidiRuleAction, Request, bidi_headers, resolve_bidi_request};
use crate::sb_cdp::types::{ColorScheme, RELAY_ONLY_SHIM};

/// Maximum number of BiDi `log.entryAdded` error entries buffered per session.
const MAX_BIDI_JS_ERRORS: usize = 500;

/// Per-session background BiDi `log.entryAdded` error collector.
struct BidiJsErrorCollector {
    errors: Arc<std::sync::Mutex<Vec<String>>>,
    task: JoinHandle<()>,
}

fn bidi_js_error_registry() -> &'static std::sync::Mutex<BTreeMap<String, BidiJsErrorCollector>> {
    static REGISTRY: std::sync::OnceLock<std::sync::Mutex<BTreeMap<String, BidiJsErrorCollector>>> =
        std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| std::sync::Mutex::new(BTreeMap::new()))
}

fn format_bidi_log_error(entry: &LogEntryAdded) -> Option<String> {
    if let Some(text) = entry.text.as_deref()
        && !text.is_empty()
    {
        return Some(text.to_owned());
    }
    if let Some(args) = entry.extra.get("args").and_then(Value::as_array) {
        let joined: Vec<String> = args
            .iter()
            .filter_map(|arg| {
                arg.get("value").and_then(|v| {
                    v.as_str()
                        .map(str::to_owned)
                        .or_else(|| Some(v.to_string()))
                })
            })
            .collect();
        if !joined.is_empty() {
            return Some(joined.join(" "));
        }
    }
    (!entry.entry_type.is_empty()).then(|| format!("JavaScript error ({})", entry.entry_type))
}

/// Default capacity for asynchronous BiDi event streaming channels.
pub const DEFAULT_BIDI_BUFFER_SIZE: usize = 256;

/// Typed URL matching rule for WebDriver BiDi network interception (`network.UrlPattern`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum BidiUrlPattern {
    /// Exact URL string match (`{ "type": "string", "pattern": ... }`).
    String(String),
    /// Component-level URL pattern (`{ "type": "pattern", ... }`).
    Pattern {
        /// Optional URL scheme without `:` (for example `"https"`).
        protocol: Option<String>,
        /// Optional host name (for example `"example.com"`).
        hostname: Option<String>,
        /// Optional port string (for example `"8443"`).
        port: Option<String>,
        /// Optional path pattern (for example `"/api/*"`).
        pathname: Option<String>,
        /// Optional query string without leading `?`.
        search: Option<String>,
    },
}

impl BidiUrlPattern {
    /// Creates an exact URL string pattern.
    #[must_use]
    pub fn string(pattern: impl Into<String>) -> Self {
        Self::String(pattern.into())
    }

    /// Creates an empty component-level URL pattern that matches any URL until
    /// narrowed with [`with_protocol`](Self::with_protocol),
    /// [`with_hostname`](Self::with_hostname), [`with_port`](Self::with_port),
    /// [`with_pathname`](Self::with_pathname), or [`with_search`](Self::with_search).
    #[must_use]
    pub const fn pattern() -> Self {
        Self::Pattern {
            protocol: None,
            hostname: None,
            port: None,
            pathname: None,
            search: None,
        }
    }

    /// Sets the `protocol` component on a [`Self::Pattern`] (converting `String` if needed).
    #[must_use]
    pub fn with_protocol(self, protocol: impl Into<String>) -> Self {
        let mut pat = self.into_pattern();
        if let Self::Pattern { protocol: slot, .. } = &mut pat {
            *slot = Some(protocol.into());
        }
        pat
    }

    /// Sets the `hostname` component on a [`Self::Pattern`] (converting `String` if needed).
    #[must_use]
    pub fn with_hostname(self, hostname: impl Into<String>) -> Self {
        let mut pat = self.into_pattern();
        if let Self::Pattern { hostname: slot, .. } = &mut pat {
            *slot = Some(hostname.into());
        }
        pat
    }

    /// Sets the `port` component on a [`Self::Pattern`] (converting `String` if needed).
    #[must_use]
    pub fn with_port(self, port: impl Into<String>) -> Self {
        let mut pat = self.into_pattern();
        if let Self::Pattern { port: slot, .. } = &mut pat {
            *slot = Some(port.into());
        }
        pat
    }

    /// Sets the `pathname` component on a [`Self::Pattern`] (converting `String` if needed).
    #[must_use]
    pub fn with_pathname(self, pathname: impl Into<String>) -> Self {
        let mut pat = self.into_pattern();
        if let Self::Pattern { pathname: slot, .. } = &mut pat {
            *slot = Some(pathname.into());
        }
        pat
    }

    /// Sets the `search` component on a [`Self::Pattern`] (converting `String` if needed).
    #[must_use]
    pub fn with_search(self, search: impl Into<String>) -> Self {
        let mut pat = self.into_pattern();
        if let Self::Pattern { search: slot, .. } = &mut pat {
            *slot = Some(search.into());
        }
        pat
    }

    fn into_pattern(self) -> Self {
        match self {
            pattern @ Self::Pattern { .. } => pattern,
            Self::String(_) => Self::pattern(),
        }
    }

    /// Encodes this rule into the W3C WebDriver BiDi `network.UrlPattern` JSON shape.
    #[must_use]
    pub(crate) fn to_bidi_value(&self) -> Value {
        match self {
            Self::String(pattern) => json!({ "type": "string", "pattern": pattern }),
            Self::Pattern {
                protocol,
                hostname,
                port,
                pathname,
                search,
            } => {
                let mut map = serde_json::Map::new();
                map.insert("type".to_owned(), Value::String("pattern".to_owned()));
                if let Some(value) = protocol {
                    map.insert("protocol".to_owned(), Value::String(value.clone()));
                }
                if let Some(value) = hostname {
                    map.insert("hostname".to_owned(), Value::String(value.clone()));
                }
                if let Some(value) = port {
                    map.insert("port".to_owned(), Value::String(value.clone()));
                }
                if let Some(value) = pathname {
                    map.insert("pathname".to_owned(), Value::String(value.clone()));
                }
                if let Some(value) = search {
                    map.insert("search".to_owned(), Value::String(value.clone()));
                }
                Value::Object(map)
            }
        }
    }
}

impl From<String> for BidiUrlPattern {
    fn from(pattern: String) -> Self {
        Self::String(pattern)
    }
}

impl From<&str> for BidiUrlPattern {
    fn from(pattern: &str) -> Self {
        Self::String(pattern.to_owned())
    }
}

/// A network lifecycle event received over WebDriver BiDi.
///
/// Encapsulates the various network lifecycle stages defined by the W3C WebDriver BiDi
/// specification (`network.beforeRequestSent`, `network.responseStarted`,
/// `network.responseCompleted`, `network.fetchError`, and `network.authRequired`).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum BidiNetworkEvent {
    /// Request is about to be sent (`network.beforeRequestSent`).
    BeforeRequestSent(BeforeRequestSent),
    /// Response headers have arrived (`network.responseStarted`).
    ResponseStarted(ResponseStarted),
    /// Response body has completed loading or request was cancelled (`network.responseCompleted`).
    ResponseCompleted(ResponseCompleted),
    /// Request failed before completing (`network.fetchError`).
    FetchError(FetchError),
    /// HTTP 401 or 407 authentication challenge received (`network.authRequired`).
    AuthRequired(AuthRequired),
}

impl BidiNetworkEvent {
    /// Returns the target URL of the request or response.
    #[must_use]
    pub fn url(&self) -> &str {
        match self {
            Self::BeforeRequestSent(event) => &event.request.url,
            Self::ResponseStarted(event) => &event.response.url,
            Self::ResponseCompleted(event) => &event.response.url,
            Self::FetchError(event) => &event.request.url,
            Self::AuthRequired(event) => &event.request.url,
        }
    }

    /// Returns the HTTP method of the request (`"GET"`, `"POST"`, etc.).
    #[must_use]
    pub fn method(&self) -> Option<&str> {
        match self {
            Self::BeforeRequestSent(event) => Some(&event.request.method),
            Self::ResponseStarted(event) => Some(&event.request.method),
            Self::ResponseCompleted(event) => Some(&event.request.method),
            Self::FetchError(event) => Some(&event.request.method),
            Self::AuthRequired(event) => Some(&event.request.method),
        }
    }

    /// Returns whether this network event indicates a blocked request paused by an intercept.
    #[must_use]
    pub fn is_blocked(&self) -> bool {
        match self {
            Self::BeforeRequestSent(event) => event.is_blocked,
            Self::ResponseStarted(event) => event.is_blocked,
            Self::AuthRequired(_) => true,
            Self::ResponseCompleted(_) | Self::FetchError(_) => false,
        }
    }

    /// Returns the HTTP status code for response events, or `None` for request/error events.
    #[must_use]
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::ResponseStarted(event) => Some(event.response.status),
            Self::ResponseCompleted(event) => Some(event.response.status),
            Self::BeforeRequestSent(_) | Self::FetchError(_) | Self::AuthRequired(_) => None,
        }
    }

    /// Returns the request id associated with this event.
    #[must_use]
    pub fn request_id(&self) -> &RequestId {
        match self {
            Self::BeforeRequestSent(event) => &event.request.id,
            Self::ResponseStarted(event) => &event.request.id,
            Self::ResponseCompleted(event) => &event.request.id,
            Self::FetchError(event) => &event.request.id,
            Self::AuthRequired(event) => &event.request.id,
        }
    }

    /// Returns the driver timestamp in milliseconds since the Unix epoch.
    #[must_use]
    pub fn timestamp(&self) -> u64 {
        match self {
            Self::BeforeRequestSent(event) => event.timestamp,
            Self::ResponseStarted(event) => event.timestamp,
            Self::ResponseCompleted(event) => event.timestamp,
            Self::FetchError(event) => event.timestamp,
            Self::AuthRequired(event) => event.timestamp,
        }
    }
}

impl From<BeforeRequestSent> for BidiNetworkEvent {
    fn from(event: BeforeRequestSent) -> Self {
        Self::BeforeRequestSent(event)
    }
}

impl From<ResponseStarted> for BidiNetworkEvent {
    fn from(event: ResponseStarted) -> Self {
        Self::ResponseStarted(event)
    }
}

impl From<ResponseCompleted> for BidiNetworkEvent {
    fn from(event: ResponseCompleted) -> Self {
        Self::ResponseCompleted(event)
    }
}

impl From<FetchError> for BidiNetworkEvent {
    fn from(event: FetchError) -> Self {
        Self::FetchError(event)
    }
}

impl From<AuthRequired> for BidiNetworkEvent {
    fn from(event: AuthRequired) -> Self {
        Self::AuthRequired(event)
    }
}

/// Handle returned by [`BrowserSession::bidi_apply_policy`] and
/// [`BaseCase::bidi_apply_policy`](crate::BaseCase::bidi_apply_policy) to
/// manage installed preload scripts, network intercepts, and the responder task.
#[derive(Debug)]
pub struct WebDriverBidiPolicyHandle {
    bidi: BiDi,
    preload_ids: Vec<PreloadScriptId>,
    intercept: Option<InterceptGuard>,
    responder: Option<JoinHandle<()>>,
}

impl WebDriverBidiPolicyHandle {
    /// Number of preload scripts installed by this policy.
    #[must_use]
    pub fn preload_script_count(&self) -> usize {
        self.preload_ids.len()
    }

    /// Whether this policy installed a `beforeRequestSent` network intercept.
    #[must_use]
    pub const fn has_intercept(&self) -> bool {
        self.intercept.is_some()
    }

    /// Stops the responder task and removes the intercept and preload scripts.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if BiDi rejects intercept or preload script removal.
    pub async fn stop(mut self) -> Result<(), SeleniumBaseError> {
        if let Some(task) = self.responder.take() {
            task.abort();
        }
        if let Some(guard) = self.intercept.take() {
            guard.remove().await?;
        }
        for id in self.preload_ids.drain(..) {
            self.bidi.script().remove_preload_script(id).await?;
        }
        Ok(())
    }
}

impl Drop for WebDriverBidiPolicyHandle {
    fn drop(&mut self) {
        if let Some(task) = self.responder.take() {
            task.abort();
        }
    }
}

async fn rollback_preload_scripts(bidi: &BiDi, preload_ids: &mut Vec<PreloadScriptId>) {
    for id in preload_ids.drain(..) {
        if let Err(error) = bidi.script().remove_preload_script(id).await {
            tracing::debug!(%error, "could not roll back BiDi preload script");
        }
    }
}

fn request_from_bidi(req: &RequestData) -> Request {
    let headers: BTreeMap<String, String> = req
        .headers
        .iter()
        .filter_map(|entry| {
            let name = entry["name"].as_str()?;
            let value = entry["value"]["value"].as_str()?;
            Some((name.to_owned(), value.to_owned()))
        })
        .collect();
    let resource_type = resource_type_from_bidi(
        req.extra.get("destination").and_then(Value::as_str),
        req.extra.get("initiatorType").and_then(Value::as_str),
        &req.url,
    );
    Request {
        url: req.url.clone(),
        method: req.method.clone(),
        resource_type,
        headers,
    }
}

async fn apply_bidi_rule_action(
    bidi: &BiDi,
    request: RequestId,
    action: BidiRuleAction,
) -> Result<(), thirtyfour::bidi::BidiError> {
    match action {
        BidiRuleAction::Fail => {
            bidi.send(FailRequest { request }).await?;
        }
        BidiRuleAction::Fulfill {
            status,
            headers,
            body,
        } => {
            let encoded = base64::engine::general_purpose::STANDARD.encode(body);
            bidi.send(ProvideResponse {
                request,
                body: Some(json!({ "type": "base64", "value": encoded })),
                cookies: None,
                headers: Some(bidi_headers(&headers)),
                reason_phrase: None,
                status_code: Some(status),
            })
            .await?;
        }
        BidiRuleAction::Continue {
            headers,
            url,
            method,
        } => {
            bidi.send(ContinueRequest {
                request,
                body: None,
                cookies: None,
                headers: headers.as_deref().map(bidi_headers),
                method,
                url,
            })
            .await?;
        }
    }
    Ok(())
}

impl BrowserSession {
    /// Whether the connected WebDriver session advertised a WebDriver BiDi
    /// `webSocketUrl` capability.
    pub(crate) fn has_bidi_endpoint(&self) -> bool {
        self.driver.as_ref().is_some_and(|driver| {
            driver
                .handle()
                .capabilities()
                .get("webSocketUrl")
                .and_then(Value::as_str)
                .is_some_and(|url| !url.is_empty())
        })
    }

    fn bidi_session_key(&self) -> Result<String, SeleniumBaseError> {
        let handle = self.webdriver()?.handle();
        Ok(format!("{}::{}", handle.server_url(), handle.session_id()))
    }

    async fn ensure_bidi_js_error_collector(
        &self,
    ) -> Result<Arc<std::sync::Mutex<Vec<String>>>, SeleniumBaseError> {
        let key = self.bidi_session_key()?;
        {
            let mut reg = crate::common::poison::locked(bidi_js_error_registry());
            reg.retain(|_, collector| !collector.task.is_finished());
            if let Some(existing) = reg.get(&key) {
                return Ok(Arc::clone(&existing.errors));
            }
        }
        let bidi = self.bidi().await?;
        let mut stream = bidi.subscribe::<LogEntryAdded>().await?;
        let errors = Arc::new(std::sync::Mutex::new(Vec::new()));
        let buf = Arc::clone(&errors);
        let cleanup_key = key.clone();
        let task = tokio::spawn(async move {
            while let Some(entry) = stream.next().await {
                if matches!(entry.level, LogLevel::Error)
                    && let Some(message) = format_bidi_log_error(&entry)
                {
                    let mut guard = crate::common::poison::locked(&buf);
                    if guard.len() < MAX_BIDI_JS_ERRORS {
                        guard.push(message);
                    }
                }
            }
            crate::common::poison::locked(bidi_js_error_registry()).remove(&cleanup_key);
        });

        let mut reg = crate::common::poison::locked(bidi_js_error_registry());
        if let Some(existing) = reg.get(&key)
            && !existing.task.is_finished()
        {
            task.abort();
            return Ok(Arc::clone(&existing.errors));
        }
        reg.insert(
            key,
            BidiJsErrorCollector {
                errors: Arc::clone(&errors),
                task,
            },
        );
        Ok(errors)
    }

    /// Starts collecting `log.entryAdded` (`level == "error"`) events in the
    /// background for this BiDi session so subsequent `assert_no_js_errors`
    /// checks report JavaScript errors even on browsers without Chrome's
    /// legacy `/log` endpoint (such as Firefox).
    ///
    /// Idempotent: calling it more than once reuses the active subscription.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    pub async fn bidi_start_js_error_collection(&self) -> Result<(), SeleniumBaseError> {
        let _ = self.ensure_bidi_js_error_collector().await?;
        Ok(())
    }

    /// Ensures BiDi `log.entryAdded` collection is active and drains all
    /// `error`-level entries received so far.
    pub(crate) async fn bidi_drain_js_errors(&self) -> Result<Vec<String>, SeleniumBaseError> {
        let errors = self.ensure_bidi_js_error_collector().await?;
        tokio::task::yield_now().await;
        let drained = std::mem::take(&mut *crate::common::poison::locked(&errors));
        Ok(drained)
    }

    async fn active_bidi_context(
        &self,
        bidi: &BiDi,
    ) -> Result<BrowsingContextId, SeleniumBaseError> {
        let tree = bidi.browsing_context().get_tree(None).await?;
        if let Ok(driver) = self.webdriver()
            && let Ok(handle) = driver.window().await
        {
            let current = handle.to_string();
            if let Some(found) = tree.contexts.iter().find(|ctx| ctx.context.0 == current) {
                return Ok(found.context.clone());
            }
        }
        tree.contexts
            .into_iter()
            .next()
            .map(|ctx| ctx.context)
            .ok_or_else(|| {
                SeleniumBaseError::cdp_driver(
                    "browsingContext.getTree returned no top-level contexts",
                )
            })
    }

    /// Subscribes to WebDriver BiDi `log.entryAdded` events with default buffer capacity (256)
    /// and forwards all console logs and JavaScript errors to an async mpsc channel.
    ///
    /// Dropping the receiver closes the channel, which automatically terminates the background
    /// listener task and releases the BiDi wire subscription.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::BrowserSession;
    /// # async fn test(session: BrowserSession) -> Result<(), seleniumbase_rs::error::SeleniumBaseError> {
    /// let mut logs = session.bidi_listen_logs().await?;
    /// while let Ok(entry) = logs.try_recv() {
    ///     println!("[{}] {:?}", entry.level, entry.text);
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn bidi_listen_logs(&self) -> Result<Receiver<LogEntryAdded>, SeleniumBaseError> {
        self.bidi_listen_logs_with_buffer(DEFAULT_BIDI_BUFFER_SIZE)
            .await
    }

    /// Subscribes to WebDriver BiDi `log.entryAdded` events with a custom channel buffer capacity.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::BrowserSession;
    /// # async fn test(session: BrowserSession) -> Result<(), seleniumbase_rs::error::SeleniumBaseError> {
    /// let mut logs = session.bidi_listen_logs_with_buffer(512).await?;
    /// # Ok(()) }
    /// ```
    pub async fn bidi_listen_logs_with_buffer(
        &self,
        buffer: usize,
    ) -> Result<Receiver<LogEntryAdded>, SeleniumBaseError> {
        self.bidi_listen_event::<LogEntryAdded>(buffer).await
    }

    /// Subscribes to WebDriver BiDi network events with default buffer capacity (256)
    /// and forwards all request and response lifecycle events to an async mpsc channel.
    ///
    /// Subscribes to `network.beforeRequestSent`, `network.responseStarted`,
    /// `network.responseCompleted`, `network.fetchError`, and `network.authRequired`.
    /// Dropping the receiver closes the channel, which automatically terminates the
    /// background forwarder task and unsubscribes from BiDi wire events.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::BrowserSession;
    /// # async fn test(session: BrowserSession) -> Result<(), seleniumbase_rs::error::SeleniumBaseError> {
    /// let mut net = session.bidi_listen_network().await?;
    /// while let Ok(event) = net.try_recv() {
    ///     println!("{} {}", event.method().unwrap_or(""), event.url());
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn bidi_listen_network(
        &self,
    ) -> Result<Receiver<BidiNetworkEvent>, SeleniumBaseError> {
        self.bidi_listen_network_with_buffer(DEFAULT_BIDI_BUFFER_SIZE)
            .await
    }

    /// Subscribes to WebDriver BiDi network events with a custom channel buffer capacity.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    pub async fn bidi_listen_network_with_buffer(
        &self,
        buffer: usize,
    ) -> Result<Receiver<BidiNetworkEvent>, SeleniumBaseError> {
        let bidi = self.bidi().await?;

        let mut before_req = bidi.subscribe::<BeforeRequestSent>().await?;
        let mut resp_start = bidi.subscribe::<ResponseStarted>().await?;
        let mut resp_comp = bidi.subscribe::<ResponseCompleted>().await?;
        let mut fetch_err = bidi.subscribe::<FetchError>().await?;
        let mut auth_req = bidi.subscribe::<AuthRequired>().await?;

        let (tx, rx) = channel(buffer);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = tx.closed() => break,
                    Some(ev) = before_req.next() => {
                        if tx.send(BidiNetworkEvent::BeforeRequestSent(ev)).await.is_err() {
                            break;
                        }
                    }
                    Some(ev) = resp_start.next() => {
                        if tx.send(BidiNetworkEvent::ResponseStarted(ev)).await.is_err() {
                            break;
                        }
                    }
                    Some(ev) = resp_comp.next() => {
                        if tx.send(BidiNetworkEvent::ResponseCompleted(ev)).await.is_err() {
                            break;
                        }
                    }
                    Some(ev) = fetch_err.next() => {
                        if tx.send(BidiNetworkEvent::FetchError(ev)).await.is_err() {
                            break;
                        }
                    }
                    Some(ev) = auth_req.next() => {
                        if tx.send(BidiNetworkEvent::AuthRequired(ev)).await.is_err() {
                            break;
                        }
                    }
                    else => break,
                }
            }
        });

        Ok(rx)
    }

    /// Subscribes to WebDriver BiDi events of type `E` over a bounded channel.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    async fn bidi_listen_event<E>(&self, buffer: usize) -> Result<Receiver<E>, SeleniumBaseError>
    where
        E: BidiEvent + Send + 'static,
    {
        let bidi = self.bidi().await?;
        let mut stream = bidi.subscribe::<E>().await?;

        let (tx, rx) = channel(buffer);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = tx.closed() => break,
                    entry = stream.next() => {
                        match entry {
                            Some(entry) => {
                                if tx.send(entry).await.is_err() {
                                    break;
                                }
                            }
                            None => break,
                        }
                    }
                }
            }
        });

        Ok(rx)
    }

    /// Subscribes exclusively to outgoing request events (`network.beforeRequestSent`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    pub async fn bidi_listen_requests(
        &self,
    ) -> Result<Receiver<BeforeRequestSent>, SeleniumBaseError> {
        self.bidi_listen_event::<BeforeRequestSent>(DEFAULT_BIDI_BUFFER_SIZE)
            .await
    }

    /// Subscribes exclusively to completed response events (`network.responseCompleted`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    pub async fn bidi_listen_responses(
        &self,
    ) -> Result<Receiver<ResponseCompleted>, SeleniumBaseError> {
        self.bidi_listen_event::<ResponseCompleted>(DEFAULT_BIDI_BUFFER_SIZE)
            .await
    }

    /// Adds a WebDriver BiDi network interception rule to pause requests matching
    /// `phases` and optional `url_patterns`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if registering the intercept fails.
    pub async fn bidi_add_intercept(
        &self,
        phases: impl IntoIterator<Item = InterceptPhase>,
        url_patterns: Option<Vec<BidiUrlPattern>>,
    ) -> Result<InterceptGuard, SeleniumBaseError> {
        let bidi = self.bidi().await?;
        let raw_patterns = url_patterns.map(|patterns| {
            patterns
                .iter()
                .map(BidiUrlPattern::to_bidi_value)
                .collect::<Vec<_>>()
        });
        bidi.network()
            .add_intercept(phases.into_iter().collect(), raw_patterns)
            .await
            .map_err(Into::into)
    }

    /// Continues an intercepted network request unmodified via BiDi `network.continueRequest`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if the BiDi command fails.
    pub async fn bidi_continue_request(&self, request: RequestId) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.network()
            .continue_request(request)
            .await
            .map_err(Into::into)
    }

    /// Continues an intercepted response unmodified via BiDi `network.continueResponse`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if the BiDi command fails.
    pub async fn bidi_continue_response(
        &self,
        request: RequestId,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.network()
            .continue_response(request)
            .await
            .map_err(Into::into)
    }

    /// Fails an intercepted network request via BiDi `network.failRequest`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if the BiDi command fails.
    pub async fn bidi_fail_request(&self, request: RequestId) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.network()
            .fail_request(request)
            .await
            .map_err(Into::into)
    }

    /// Installs a global BiDi preload script via `script.addPreloadScript`.
    ///
    /// `function_declaration` must be a JavaScript function expression (such as
    /// `"() => { window.__flag = true; }"`), which runs before page scripts on
    /// every subsequent document navigation across frames.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or registering the preload script fails.
    pub async fn bidi_add_preload_script(
        &self,
        function_declaration: &str,
    ) -> Result<PreloadScriptId, SeleniumBaseError> {
        let bidi = self.bidi().await?;
        let added = bidi
            .script()
            .add_preload_script(function_declaration)
            .await?;
        Ok(added.script)
    }

    /// Removes a previously installed BiDi preload script via `script.removePreloadScript`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or removing the preload script fails.
    pub async fn bidi_remove_preload_script(
        &self,
        script: PreloadScriptId,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.script()
            .remove_preload_script(script)
            .await
            .map_err(Into::into)
    }

    /// Overrides or clears the browser geolocation via BiDi `emulation.setGeolocationOverride`.
    ///
    /// Pass `Some(coordinates)` to set the override globally, or `None` to clear it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or applying the override fails.
    pub async fn bidi_set_geolocation_override(
        &self,
        coordinates: Option<GeolocationCoordinates>,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.emulation()
            .set_geolocation_override(coordinates)
            .await
            .map_err(Into::into)
    }

    /// Overrides or clears the navigator locale via BiDi `emulation.setLocaleOverride`.
    ///
    /// Pass `Some(tag)` with a BCP-47 language tag (such as `"en-GB"` or `"ja-JP"`),
    /// or `None` to clear the override.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or applying the override fails.
    pub async fn bidi_set_locale_override(
        &self,
        locale: Option<&str>,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.emulation()
            .set_locale_override(locale.map(str::to_owned))
            .await
            .map_err(Into::into)
    }

    /// Overrides or clears the CSS forced-colors theme via BiDi
    /// `emulation.setForcedColorsModeThemeOverride`.
    ///
    /// Pass `Some(theme)` (`Light` or `Dark`) to set the override globally, or `None` to clear it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or applying the override fails.
    pub async fn bidi_set_forced_colors_mode_theme_override(
        &self,
        theme: Option<ForcedColorsModeTheme>,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.emulation()
            .set_forced_colors_mode_theme_override(theme)
            .await
            .map_err(Into::into)
    }

    /// Overrides or clears the system timezone via BiDi `emulation.setTimezoneOverride`.
    ///
    /// Pass `Some(tz)` with an IANA timezone name (such as `"America/New_York"`) or
    /// UTC offset (such as `"+09:00"`), or `None` to clear the override.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or applying the override fails.
    pub async fn bidi_set_timezone_override(
        &self,
        timezone: Option<&str>,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.emulation()
            .set_timezone_override(timezone.map(str::to_owned))
            .await
            .map_err(Into::into)
    }

    /// Sets the viewport dimensions and optional device pixel ratio of the active
    /// top-level browsing context via BiDi `browsingContext.setViewport`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi, finding the active context,
    /// or resizing the viewport fails.
    pub async fn bidi_set_viewport(
        &self,
        width: u32,
        height: u32,
        device_pixel_ratio: Option<f64>,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        let context = self.active_bidi_context(&bidi).await?;
        bidi.send(SetViewport {
            context,
            viewport: Some(Viewport { width, height }),
            device_pixel_ratio,
        })
        .await?;
        Ok(())
    }

    /// Renders the active top-level browsing context as a PDF via BiDi
    /// `browsingContext.print` and returns the decoded PDF bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi, printing, or base64 decoding fails.
    pub async fn bidi_print(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        let bidi = self.bidi().await?;
        let context = self.active_bidi_context(&bidi).await?;
        let printed = bidi
            .send(Print {
                context,
                background: Some(true),
                margin: None,
                orientation: None,
                page: None,
                page_ranges: None,
                scale: None,
                shrink_to_fit: Some(true),
            })
            .await?;
        base64::engine::general_purpose::STANDARD
            .decode(&printed.data)
            .map_err(|error| {
                SeleniumBaseError::cdp_driver(format!(
                    "browsingContext.print returned invalid base64: {error:#}"
                ))
                .with_source(error)
            })
    }

    /// Captures a full-document PNG screenshot of the active top-level browsing
    /// context via BiDi `browsingContext.captureScreenshot` (`origin: "document"`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi, capturing, or base64 decoding fails.
    pub async fn bidi_capture_full_screenshot(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        let bidi = self.bidi().await?;
        let context = self.active_bidi_context(&bidi).await?;
        let shot = bidi
            .send(CaptureScreenshot {
                context,
                origin: Some(ScreenshotOrigin::Document),
                format: None,
            })
            .await?;
        base64::engine::general_purpose::STANDARD
            .decode(&shot.data)
            .map_err(|error| {
                SeleniumBaseError::cdp_driver(format!(
                    "browsingContext.captureScreenshot returned invalid base64: {error:#}"
                ))
                .with_source(error)
            })
    }

    /// Sets a browser permission for `origin` via BiDi `permissions.setPermission`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or setting the permission fails.
    pub async fn bidi_set_permission(
        &self,
        name: &str,
        state: BidiPermissionState,
        origin: &str,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        let mapped = match state {
            BidiPermissionState::Granted => PermissionState::Granted,
            BidiPermissionState::Denied => PermissionState::Denied,
            BidiPermissionState::Prompt => PermissionState::Prompt,
        };
        bidi.permissions()
            .set_permission(json!({ "name": name }), mapped, origin)
            .await
            .map_err(Into::into)
    }

    /// Creates an isolated user context (separate cookies and storage) via BiDi
    /// `browser.createUserContext` and returns its user context identifier.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or creating the user context fails.
    pub async fn bidi_create_user_context(&self) -> Result<String, SeleniumBaseError> {
        let bidi = self.bidi().await?;
        let info = bidi.browser().create_user_context().await?;
        Ok(info.user_context.0)
    }

    /// Answers an intercepted network request with a synthetic response via BiDi
    /// `network.provideResponse`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or sending the response fails.
    pub async fn bidi_provide_response(
        &self,
        request: RequestId,
        status: u16,
        headers: &[(String, String)],
        body: &[u8],
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        let encoded = base64::engine::general_purpose::STANDARD.encode(body);
        bidi.send(ProvideResponse {
            request,
            body: Some(json!({ "type": "base64", "value": encoded })),
            cookies: None,
            headers: Some(bidi_headers(headers)),
            reason_phrase: None,
            status_code: Some(status),
        })
        .await?;
        Ok(())
    }

    /// Continues an authentication-blocked request (`network.authRequired`) via BiDi
    /// `network.continueWithAuth`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or sending the auth response fails.
    pub async fn bidi_continue_with_auth(
        &self,
        request: RequestId,
        action: AuthAction,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.send(crate::browser::proxy_auth::ContinueWithAuthWire {
            request,
            action: action.into(),
        })
        .await?;
        Ok(())
    }

    /// Applies a reusable [`BrowserPolicy`] over WebDriver BiDi: installs
    /// `init_scripts`, optional `shield_webrtc`, and optional `color_scheme`
    /// preload scripts via `script.addPreloadScript`, and (when intercept rules
    /// or `ad_block` are enabled) registers a `beforeRequestSent` intercept
    /// backed by a background responder task.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or registering scripts or intercepts fails.
    pub async fn bidi_apply_policy(
        &self,
        policy: &BrowserPolicy,
    ) -> Result<WebDriverBidiPolicyHandle, SeleniumBaseError> {
        let bidi = self.bidi().await?;
        let mut preload_ids = Vec::new();
        for script in &policy.init_scripts {
            let wrapped = format!("() => {{\n{script}\n}}");
            preload_ids.push(bidi.script().add_preload_script(&wrapped).await?.script);
        }
        if policy.shield_webrtc {
            let wrapped = format!("() => {{\n{RELAY_ONLY_SHIM}\n}}");
            preload_ids.push(bidi.script().add_preload_script(&wrapped).await?.script);
        }
        if let Some(script) = policy.color_scheme.and_then(ColorScheme::preload_script) {
            let wrapped = format!("() => {{\n{script}\n}}");
            preload_ids.push(bidi.script().add_preload_script(&wrapped).await?.script);
        }

        let ad_block_list = policy.ad_block.then(|| Arc::new(AdBlockList::builtin()));
        let mut intercept = None;
        let mut responder = None;
        if !policy.intercept_rules.is_empty()
            || !policy.fallback_intercept_rules.is_empty()
            || ad_block_list.is_some()
        {
            // Subscribe before registering the intercept so blocked requests are never missed.
            let mut events = match bidi.subscribe::<BeforeRequestSent>().await {
                Ok(events) => events,
                Err(error) => {
                    rollback_preload_scripts(&bidi, &mut preload_ids).await;
                    return Err(error.into());
                }
            };
            let guard = match bidi
                .network()
                .add_intercept(vec![InterceptPhase::BeforeRequestSent], None)
                .await
            {
                Ok(guard) => guard,
                Err(error) => {
                    rollback_preload_scripts(&bidi, &mut preload_ids).await;
                    return Err(error.into());
                }
            };
            let worker_bidi = bidi.clone();
            let rules = Arc::new(policy.intercept_rules.clone());
            let fallback = Arc::new(policy.fallback_intercept_rules.clone());
            responder = Some(tokio::spawn(async move {
                while let Some(event) = events.next().await {
                    if !event.is_blocked {
                        continue;
                    }
                    let req = request_from_bidi(&event.request);
                    let action = if ad_block_list
                        .as_deref()
                        .is_some_and(|list| list.is_blocked(&req.url))
                    {
                        BidiRuleAction::Fail
                    } else {
                        resolve_bidi_request(&rules, &fallback, &req)
                    };
                    let request_id = event.request.id;
                    if let Err(error) =
                        apply_bidi_rule_action(&worker_bidi, request_id, action).await
                    {
                        tracing::debug!(%error, "WebDriver BiDi policy answer failed");
                    }
                }
            }));
            intercept = Some(guard);
        }

        Ok(WebDriverBidiPolicyHandle {
            bidi,
            preload_ids,
            intercept,
            responder,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;
    use serde_json::json;
    use thirtyfour::bidi::modules::log::LogLevel;

    #[test]
    fn bidi_log_entry_deserialization() {
        let raw = json!({
            "type": "console",
            "level": "info",
            "source": { "realm": "r-1" },
            "text": "BiDi log message",
            "timestamp": 1_700_000_000_123_u64,
        });

        let entry: LogEntryAdded = serde_json::from_value(raw).expect("deserializes log entry");
        assert_eq!(entry.entry_type, "console");
        assert!(matches!(entry.level, LogLevel::Info));
        assert_eq!(entry.text.as_deref(), Some("BiDi log message"));
        assert_eq!(entry.timestamp, 1_700_000_000_123);
    }

    #[test]
    fn bidi_network_event_accessors_and_conversions() {
        let raw_req = json!({
            "context": "ctx-1",
            "request": {
                "request": "req-101",
                "url": "https://example.com/api/data",
                "method": "POST",
                "headers": [],
                "cookies": [],
            },
            "timestamp": 1_700_000_000_500_u64,
            "isBlocked": true,
            "intercepts": ["int-1"],
        });
        let req: BeforeRequestSent =
            serde_json::from_value(raw_req).expect("deserializes BeforeRequestSent");
        let ev: BidiNetworkEvent = req.into();
        assert_eq!(ev.url(), "https://example.com/api/data");
        assert_eq!(ev.method(), Some("POST"));
        assert!(ev.is_blocked());
        assert_eq!(ev.status(), None);
        assert_eq!(&ev.request_id().0, "req-101");
        assert_eq!(ev.timestamp(), 1_700_000_000_500);

        let raw_resp = json!({
            "context": "ctx-1",
            "request": {
                "request": "req-102",
                "url": "https://example.com/home",
                "method": "GET",
                "headers": [],
                "cookies": [],
            },
            "response": {
                "url": "https://example.com/home",
                "status": 200,
                "statusText": "OK",
                "headers": [],
            },
            "timestamp": 1_700_000_000_600_u64,
        });
        let resp: ResponseCompleted =
            serde_json::from_value(raw_resp).expect("deserializes ResponseCompleted");
        let ev: BidiNetworkEvent = resp.into();
        assert_eq!(ev.url(), "https://example.com/home");
        assert_eq!(ev.method(), Some("GET"));
        assert!(!ev.is_blocked());
        assert_eq!(ev.status(), Some(200));
        assert_eq!(&ev.request_id().0, "req-102");
        assert_eq!(ev.timestamp(), 1_700_000_000_600);

        let raw_err = json!({
            "context": "ctx-1",
            "request": {
                "request": "req-103",
                "url": "https://example.com/fail",
                "method": "GET",
                "headers": [],
                "cookies": [],
            },
            "timestamp": 1_700_000_000_700_u64,
            "errorText": "net::ERR_CONNECTION_REFUSED",
        });
        let err: FetchError = serde_json::from_value(raw_err).expect("deserializes FetchError");
        let ev: BidiNetworkEvent = err.into();
        assert_eq!(ev.url(), "https://example.com/fail");
        assert_eq!(ev.method(), Some("GET"));
        assert!(!ev.is_blocked());
        assert_eq!(ev.status(), None);
        assert_eq!(&ev.request_id().0, "req-103");
        assert_eq!(ev.timestamp(), 1_700_000_000_700);
    }

    #[tokio::test]
    async fn channel_dispatch_and_receiver_lifecycle() {
        let (tx, mut rx) = channel::<BidiNetworkEvent>(DEFAULT_BIDI_BUFFER_SIZE);

        let raw_resp = json!({
            "context": "ctx-1",
            "request": {
                "request": "req-1",
                "url": "https://example.com/test",
                "method": "GET",
                "headers": [],
                "cookies": [],
            },
            "response": {
                "url": "https://example.com/test",
                "status": 204,
                "statusText": "No Content",
                "headers": [],
            },
            "timestamp": 1_700_000_000_800_u64,
        });
        let resp: ResponseCompleted =
            serde_json::from_value(raw_resp).expect("deserialize JSON value");
        tx.send(resp.into()).await.expect("channel send succeeds");

        let received = rx.recv().await.expect("receives event");
        assert_eq!(received.url(), "https://example.com/test");
        assert_eq!(received.status(), Some(204));

        // Dropping receiver signals closed to sender
        drop(rx);
        tx.closed().await;
        assert!(tx.is_closed());
    }

    #[tokio::test]
    async fn disconnected_session_returns_session_not_started() {
        let session = BrowserSession::disconnected();

        assert!(matches!(
            session
                .bidi_listen_logs()
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_listen_network()
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_listen_requests()
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_listen_responses()
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_add_intercept(vec![], None)
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_continue_request(RequestId::from("r1".to_string()))
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_continue_response(RequestId::from("r1".to_string()))
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_fail_request(RequestId::from("r1".to_string()))
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_add_preload_script("() => {}")
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_remove_preload_script(PreloadScriptId::from("preload-1".to_string()))
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_set_geolocation_override(None)
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_set_locale_override(Some("en-US"))
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_set_forced_colors_mode_theme_override(Some(ForcedColorsModeTheme::Dark))
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_continue_with_auth(RequestId::from("r1".to_string()), AuthAction::Cancel,)
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_apply_policy(&BrowserPolicy::new())
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
    }

    #[tokio::test]
    async fn bidi_preload_emulation_and_auth_commands_send_expected_wire_frames() {
        use crate::base::config::{Browser, BrowserConfig};
        use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};

        let bidi_server = MockBidiServer::start(|command| match command.method.as_str() {
            "script.addPreloadScript" => Ok(json!({ "script": "preload-42" })),
            _ => Ok(json!({})),
        })
        .await;
        let driver = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
            |_| Reply::Value(Value::Null),
        );
        let mut config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(driver.url())
            .bidi(true)
            .build()
            .expect("valid firefox config");
        config.session.auto_start_driver = false;

        let mut session = BrowserSession::connect(config)
            .await
            .expect("connects to mock WebDriver");

        let script_id = session
            .bidi_add_preload_script("() => { window.__sbrs = 1; }")
            .await
            .expect("add preload script");
        assert_eq!(script_id.as_str(), "preload-42");

        session
            .bidi_remove_preload_script(script_id)
            .await
            .expect("remove preload script");

        session
            .bidi_set_geolocation_override(Some(GeolocationCoordinates {
                latitude: 35.68,
                longitude: 139.76,
                accuracy: Some(25.0),
                altitude: None,
                altitude_accuracy: None,
                heading: None,
                speed: None,
            }))
            .await
            .expect("set geolocation override");
        session
            .bidi_set_geolocation_override(None)
            .await
            .expect("clear geolocation override");

        session
            .bidi_set_locale_override(Some("ja-JP"))
            .await
            .expect("set locale override");
        session
            .bidi_set_locale_override(None)
            .await
            .expect("clear locale override");

        session
            .bidi_set_forced_colors_mode_theme_override(Some(ForcedColorsModeTheme::Dark))
            .await
            .expect("set forced colors override");
        session
            .bidi_set_forced_colors_mode_theme_override(None)
            .await
            .expect("clear forced colors override");

        session
            .bidi_continue_with_auth(
                RequestId::from("req-407".to_string()),
                AuthAction::ProvideCredentials {
                    credentials: AuthCredentials::basic("proxy-user", "proxy-token"),
                },
            )
            .await
            .expect("continue with auth credentials");
        session
            .bidi_continue_with_auth(RequestId::from("req-408".to_string()), AuthAction::Cancel)
            .await
            .expect("continue with auth cancel");

        let commands = bidi_server.commands();
        assert!(commands[0].id >= 1 && commands[1].id > commands[0].id);
        let methods: Vec<&str> = commands.iter().map(|cmd| cmd.method.as_str()).collect();
        assert_eq!(
            methods,
            [
                "script.addPreloadScript",
                "script.removePreloadScript",
                "emulation.setGeolocationOverride",
                "emulation.setGeolocationOverride",
                "emulation.setLocaleOverride",
                "emulation.setLocaleOverride",
                "emulation.setForcedColorsModeThemeOverride",
                "emulation.setForcedColorsModeThemeOverride",
                "network.continueWithAuth",
                "network.continueWithAuth",
            ]
        );
        assert_eq!(
            commands[0].params,
            json!({ "functionDeclaration": "() => { window.__sbrs = 1; }" })
        );
        assert_eq!(commands[1].params, json!({ "script": "preload-42" }));
        assert_eq!(
            commands[2].params,
            json!({ "coordinates": { "latitude": 35.68, "longitude": 139.76, "accuracy": 25.0 } })
        );
        assert_eq!(commands[3].params, json!({}));
        assert_eq!(commands[4].params, json!({ "locale": "ja-JP" }));
        assert_eq!(commands[5].params, json!({ "locale": null }));
        assert_eq!(commands[6].params, json!({ "theme": "dark" }));
        assert_eq!(commands[7].params, json!({ "theme": null }));
        assert_eq!(
            commands[8].params,
            json!({
                "request": "req-407",
                "action": "provideCredentials",
                "credentials": {
                    "type": "password",
                    "username": "proxy-user",
                    "password": "proxy-token",
                }
            })
        );
        assert_eq!(
            commands[9].params,
            json!({ "request": "req-408", "action": "cancel" })
        );

        session.quit().await.expect("quits mock session");
    }

    #[tokio::test]
    async fn bidi_command_error_surfaces_as_typed_webdriver_error() {
        use crate::base::config::{Browser, BrowserConfig};
        use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};

        let bidi_server = MockBidiServer::start(|_| {
            Err((
                "unsupported operation",
                "forced colors override unsupported",
            ))
        })
        .await;
        let driver = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
            |_| Reply::Value(Value::Null),
        );
        let mut config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(driver.url())
            .bidi(true)
            .build()
            .expect("valid firefox config");
        config.session.auto_start_driver = false;

        let mut session = BrowserSession::connect(config)
            .await
            .expect("connects to mock WebDriver");

        let error = session
            .bidi_set_forced_colors_mode_theme_override(Some(ForcedColorsModeTheme::Light))
            .await
            .expect_err("server error must propagate");
        assert!(
            matches!(error.kind(), ErrorKind::WebDriver(_)),
            "expected typed WebDriver error, got {error:?}"
        );

        session.quit().await.expect("quits mock session");
    }

    #[tokio::test]
    async fn bidi_apply_policy_installs_scripts_answers_intercepts_and_cleans_up() {
        use crate::base::config::{Browser, BrowserConfig};
        use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};
        use crate::sb_cdp::{Response, Rule};

        let (answered_tx, mut answered_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let next_script = Arc::new(std::sync::atomic::AtomicUsize::new(1));
        let bidi_server = MockBidiServer::start(move |command| match command.method.as_str() {
            "script.addPreloadScript" => {
                let n = next_script.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Ok(json!({ "script": format!("preload-{n}") }))
            }
            "network.addIntercept" => Ok(json!({ "intercept": "int-policy-1" })),
            "network.failRequest" | "network.provideResponse" | "network.continueRequest" => {
                let _ = answered_tx.send(command.method.clone());
                Ok(json!({}))
            }
            _ => Ok(json!({})),
        })
        .await;
        let driver = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
            |_| Reply::Value(Value::Null),
        );
        let mut config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(driver.url())
            .bidi(true)
            .build()
            .expect("valid firefox config");
        config.session.auto_start_driver = false;

        let mut session = BrowserSession::connect(config)
            .await
            .expect("connects to mock WebDriver");

        let policy = BrowserPolicy::new()
            .init_script("window.__wd = true;")
            .shield_webrtc(true)
            .color_scheme(ColorScheme::Dark)
            .intercept_rule(Rule::block().url("https://blocked.example/*"))
            .intercept_rule(
                Rule::fulfill(Response::new(200, b"mock-ok".to_vec()))
                    .url("https://stub.example/*"),
            )
            .intercept_rule(
                Rule::modify()
                    .site("example.com")
                    .remove_header_prefix("sec-ch-"),
            );

        let handle = session
            .bidi_apply_policy(&policy)
            .await
            .expect("applies policy");
        assert_eq!(handle.preload_script_count(), 3);
        assert!(handle.has_intercept());

        for (id, url, headers) in [
            ("req-block", "https://blocked.example/ad.js", json!([])),
            ("req-stub", "https://stub.example/data", json!([])),
            (
                "req-mod",
                "https://example.com/page",
                json!([
                    { "name": "sec-ch-ua", "value": { "type": "string", "value": "x" } },
                    { "name": "accept", "value": { "type": "string", "value": "*/*" } }
                ]),
            ),
        ] {
            bidi_server.send_event(
                "network.beforeRequestSent",
                json!({
                    "context": "ctx-1",
                    "request": {
                        "request": id,
                        "url": url,
                        "method": "GET",
                        "headers": headers,
                        "cookies": [],
                    },
                    "timestamp": 1_700_000_000_000_u64,
                    "isBlocked": true,
                    "intercepts": ["int-policy-1"],
                }),
            );
        }

        let mut answered = Vec::new();
        for _ in 0..3 {
            answered.push(answered_rx.recv().await.expect("responder answered"));
        }
        assert_eq!(
            answered,
            [
                "network.failRequest",
                "network.provideResponse",
                "network.continueRequest",
            ]
        );

        handle.stop().await.expect("stops policy handle");

        let commands = bidi_server.commands();
        let continue_cmd = commands
            .iter()
            .find(|cmd| cmd.method == "network.continueRequest")
            .expect("continueRequest sent");
        assert_eq!(continue_cmd.params["request"], "req-mod");
        let sent_headers = continue_cmd.params["headers"]
            .as_array()
            .expect("modified headers sent");
        assert_eq!(sent_headers.len(), 1);
        assert_eq!(sent_headers[0]["name"], "accept");

        let fail_cmd = commands
            .iter()
            .find(|cmd| cmd.method == "network.failRequest")
            .expect("failRequest sent");
        assert_eq!(fail_cmd.params["request"], "req-block");

        let fulfill_cmd = commands
            .iter()
            .find(|cmd| cmd.method == "network.provideResponse")
            .expect("provideResponse sent");
        assert_eq!(fulfill_cmd.params["request"], "req-stub");
        assert_eq!(fulfill_cmd.params["statusCode"], 200);

        let methods: Vec<&str> = commands.iter().map(|cmd| cmd.method.as_str()).collect();
        assert!(methods.contains(&"network.addIntercept"));
        assert!(methods.contains(&"network.removeIntercept"));
        assert_eq!(
            methods
                .iter()
                .filter(|m| **m == "script.removePreloadScript")
                .count(),
            3
        );
        session.quit().await.expect("quits mock session");
    }

    #[test]
    fn bidi_url_pattern_serializes_string_and_pattern_variants() {
        let exact: BidiUrlPattern = "https://example.com/api".into();
        assert_eq!(
            exact.to_bidi_value(),
            json!({ "type": "string", "pattern": "https://example.com/api" })
        );

        let structured = BidiUrlPattern::pattern()
            .with_protocol("https")
            .with_hostname("api.example.com")
            .with_port("443")
            .with_pathname("/v1/*")
            .with_search("token=1");
        assert_eq!(
            structured.to_bidi_value(),
            json!({
                "type": "pattern",
                "protocol": "https",
                "hostname": "api.example.com",
                "port": "443",
                "pathname": "/v1/*",
                "search": "token=1"
            })
        );
    }

    #[test]
    fn request_from_bidi_maps_destination_and_initiator_to_resource_type() {
        use crate::sb_cdp::intercept_types::ResourceType;

        for (destination, initiator, url, expected) in [
            (
                Some("document"),
                None,
                "https://example.com/",
                ResourceType::Document,
            ),
            (
                Some("style"),
                None,
                "https://example.com/a.css",
                ResourceType::Stylesheet,
            ),
            (
                Some("stylesheet"),
                None,
                "https://example.com/b.css",
                ResourceType::Stylesheet,
            ),
            (
                Some("image"),
                None,
                "https://example.com/a.png",
                ResourceType::Image,
            ),
            (
                Some("font"),
                None,
                "https://example.com/a.woff2",
                ResourceType::Font,
            ),
            (
                Some("script"),
                None,
                "https://example.com/a.js",
                ResourceType::Script,
            ),
            (
                Some("fetch"),
                None,
                "https://example.com/api",
                ResourceType::Fetch,
            ),
            (
                Some(""),
                Some("xmlhttprequest"),
                "https://example.com/xhr",
                ResourceType::Xhr,
            ),
            (
                Some(""),
                None,
                "wss://example.com/socket",
                ResourceType::WebSocket,
            ),
            (None, None, "https://example.com/other", ResourceType::Other),
        ] {
            let mut raw = json!({
                "request": "req-rt",
                "url": url,
                "method": "GET",
                "headers": [],
                "cookies": [],
            });
            if let Some(dest) = destination {
                raw["destination"] = json!(dest);
            }
            if let Some(init) = initiator {
                raw["initiatorType"] = json!(init);
            }
            let data: RequestData = serde_json::from_value(raw).expect("valid RequestData");
            assert_eq!(
                request_from_bidi(&data).resource_type,
                expected,
                "dest={destination:?} init={initiator:?} url={url}"
            );
        }
    }

    #[tokio::test]
    async fn bidi_new_helpers_send_expected_wire_frames() {
        use crate::base::config::{Browser, BrowserConfig};
        use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};

        let bidi_server = MockBidiServer::start(|command| match command.method.as_str() {
            "browsingContext.getTree" => Ok(json!({
                "contexts": [{ "context": "ctx-tab-1", "url": "https://example.com", "children": [] }]
            })),
            "browsingContext.print" => Ok(json!({ "data": "JVBERi0xLjQ=" })),
            "browsingContext.captureScreenshot" => Ok(json!({ "data": "iVBORw==" })),
            "browser.createUserContext" => Ok(json!({ "userContext": "user-ctx-7" })),
            _ => Ok(json!({})),
        })
        .await;
        let driver = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
            |req| match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/window") => Reply::Value(json!("ctx-tab-1")),
                _ => Reply::Value(Value::Null),
            },
        );
        let mut config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(driver.url())
            .bidi(true)
            .build()
            .expect("valid firefox config");
        config.session.auto_start_driver = false;
        let mut session = BrowserSession::connect(config).await.expect("connects");

        session
            .bidi_set_timezone_override(Some("America/New_York"))
            .await
            .expect("set timezone");
        session
            .bidi_set_timezone_override(None)
            .await
            .expect("clear timezone");
        session
            .bidi_set_viewport(1440, 900, Some(2.0))
            .await
            .expect("set viewport");
        let pdf = session.bidi_print().await.expect("print pdf");
        assert_eq!(pdf, b"%PDF-1.4");
        let png = session
            .bidi_capture_full_screenshot()
            .await
            .expect("capture full screenshot");
        assert_eq!(png, b"\x89PNG");
        session
            .bidi_set_permission(
                "notifications",
                BidiPermissionState::Denied,
                "https://example.com",
            )
            .await
            .expect("set permission");
        let user_ctx = session
            .bidi_create_user_context()
            .await
            .expect("create user context");
        assert_eq!(user_ctx, "user-ctx-7");
        session
            .bidi_provide_response(
                RequestId::from("req-55".to_owned()),
                201,
                &[("content-type".to_owned(), "text/plain".to_owned())],
                b"created",
            )
            .await
            .expect("provide response");

        let commands = bidi_server.commands();
        let find = |method: &str| {
            commands
                .iter()
                .find(|cmd| cmd.method == method)
                .unwrap_or_else(|| panic!("missing BiDi command {method}"))
        };
        assert_eq!(
            find("emulation.setTimezoneOverride").params,
            json!({ "timezone": "America/New_York" })
        );
        assert_eq!(
            find("browsingContext.setViewport").params,
            json!({
                "context": "ctx-tab-1",
                "viewport": { "width": 1440, "height": 900 },
                "devicePixelRatio": 2.0,
            })
        );
        assert_eq!(
            find("browsingContext.captureScreenshot").params,
            json!({ "context": "ctx-tab-1", "origin": "document" })
        );
        assert_eq!(
            find("permissions.setPermission").params,
            json!({
                "descriptor": { "name": "notifications" },
                "state": "denied",
                "origin": "https://example.com",
            })
        );
        let provide = find("network.provideResponse");
        assert_eq!(provide.params["request"], "req-55");
        assert_eq!(provide.params["statusCode"], 201);
        assert_eq!(provide.params["body"]["type"], "base64");

        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn bidi_apply_policy_enforces_ad_block_and_resource_type_rules() {
        use crate::base::config::{Browser, BrowserConfig};
        use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};
        use crate::sb_cdp::Rule;
        use crate::sb_cdp::intercept_types::ResourceType;

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(String, String)>();
        let bidi_server = MockBidiServer::start(move |command| {
            if matches!(
                command.method.as_str(),
                "network.failRequest" | "network.continueRequest"
            ) {
                let req_id = command.params["request"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let _ = tx.send((command.method.clone(), req_id));
            }
            match command.method.as_str() {
                "network.addIntercept" => Ok(json!({ "intercept": "int-ad" })),
                _ => Ok(json!({})),
            }
        })
        .await;
        let driver = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
            |_| Reply::Value(Value::Null),
        );
        let mut config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(driver.url())
            .bidi(true)
            .build()
            .expect("valid firefox config");
        config.session.auto_start_driver = false;
        let mut session = BrowserSession::connect(config).await.expect("connects");

        let policy = BrowserPolicy::new()
            .ad_block(true)
            .intercept_rule(Rule::block().resource_type(ResourceType::Font));
        let handle = session.bidi_apply_policy(&policy).await.expect("applies");
        assert!(handle.has_intercept());

        for (id, url, dest) in [
            ("r-ad", "https://doubleclick.net/pixel.js", "script"),
            ("r-font", "https://example.com/a.woff2", "font"),
            ("r-ok", "https://example.com/app.js", "script"),
        ] {
            bidi_server.send_event(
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
        assert_eq!(
            seen,
            [
                ("network.failRequest".to_owned(), "r-ad".to_owned()),
                ("network.failRequest".to_owned(), "r-font".to_owned()),
                ("network.continueRequest".to_owned(), "r-ok".to_owned()),
            ]
        );

        handle.stop().await.expect("stops");
        session.quit().await.expect("quits");
    }
}
