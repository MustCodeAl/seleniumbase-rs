//! Leaf protocol and handle state shared across `sb_cdp` modules without mutual coupling.
//!
//! [`BrowserCore`], [`ContextCore`], and [`TabCore`] hold the protocol client,
//! tab/frame session tables, and low-level DevTools operations while knowing
//! nothing about the higher-level handles (`Browser`, `BrowserContext`, `Page`,
//! `Locator`, `HarRecorder`, `TraceRecorder`, etc.).

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tempfile::TempDir;
use tokio::process::Child;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use super::channel::{CHANNEL_SESSION, CHANNEL_TARGET, CdpInbox, CdpTransport};
use super::client::{Client, Events};
use super::context_options::ContextRoute;
use super::endpoint::DevToolsEndpoint;
#[cfg(feature = "plugins")]
use super::intercept_types::FetchRouter;
use super::launch::LaunchOptions;
use super::proxy_auth::{Credentials, ProxyAuth};
use super::sync::locked;
use super::types::{
    HELPER_JS, MAX_TEXT_CHARS, PageInfo, PendingDialog, Permission, RELAY_ONLY_SHIM, ScreenRect,
    Scroll, cut, is_navigation_race, plain_path, redact_credentials,
};
use crate::base::virtual_display::XvfbProcess;
use crate::common::orphan_guard::OrphanGuard;
use crate::error::{ErrorKind, SeleniumBaseError};
use crate::utilities::retry::{RetryPolicy, poll_until};

/// How long to wait for `Browser.close` to end the process before killing it.
pub(crate) const GRACEFUL_CLOSE: Duration = Duration::from_secs(3);

#[derive(Clone, Copy)]
enum ReloadCache {
    UseCache,
    BypassCache,
}

/// Where the DevTools endpoint of a browser this process launched listens.
pub(crate) const LOCAL_HOST: &str = "127.0.0.1";

/// The DevTools address a browser over a caller's channel reports: it has
/// none, so the address names a host that never resolves.
pub(crate) const CHANNEL_WS_URL: &str = "ws://channel.invalid/devtools/page/channel";

/// The DevTools address a mocked browser reports.
#[cfg(any(test, feature = "test-util"))]
pub(crate) const MOCK_WS_URL: &str = "ws://mock.invalid/devtools/browser/mock";

/// Where downloads are expected until [`BrowserCore::start_downloads_in`] says
/// otherwise: the folder SeleniumBase's CDP Mode uses, in the working directory.
pub(crate) const DEFAULT_DOWNLOAD_DIR: &str = crate::base::downloads::DOWNLOADS_DIR;

/// What stands in the trace for the text a caller typed.
pub(crate) const MASKED_TEXT: &str = "[text not recorded]";

/// What stands in the HAR for the body of a request.
pub(crate) const MASKED_BODY: &str = "[request body not recorded]";

/// What stands in the HAR for the value of a credential header.
pub(crate) const REMOVED: &str = "[removed]";

/// How long a navigation may take before it is reported as failed.
const NAVIGATION_TIMEOUT: Duration = Duration::from_secs(60);

/// How long to keep checking `document.readyState` after a load event was missed.
const LOAD_FALLBACK: Duration = Duration::from_secs(2);

/// How often waits re-check their condition.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// How long [`TabCore::close`] waits for the browser to drop the tab from its target list.
const CLOSE_WAIT: Duration = Duration::from_secs(2);

/// How often [`TabCore::close`] looks at the target list while it waits.
const CLOSE_POLL: Duration = Duration::from_millis(20);

/// Hosts blocked by `LaunchOptionsBuilder::ad_block`.
const AD_BLOCK_PATTERNS: [&str; 14] = [
    "*://*.doubleclick.net/*",
    "*://*.googlesyndication.com/*",
    "*://*.googleadservices.com/*",
    "*://*.google-analytics.com/*",
    "*://*.googletagmanager.com/*",
    "*://*.adnxs.com/*",
    "*://*.adsrvr.org/*",
    "*://*.advertising.com/*",
    "*://*.amazon-adsystem.com/*",
    "*://*.criteo.com/*",
    "*://*.outbrain.com/*",
    "*://*.taboola.com/*",
    "*://*.scorecardresearch.com/*",
    "*://*.facebook.net/*",
];

/// `host:port` for a URL, with an IPv6 address in the brackets a URL needs.
pub(crate) fn devtools_authority(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Adds the `urls` of a `Network.setBlockedURLs` command to `blocked`, each
/// pattern once and in the order it first arrived.
pub(crate) fn add_blocked(blocked: &mut Vec<String>, params: &Value) {
    let listed = params.get("urls").and_then(Value::as_array);
    for url in listed.into_iter().flatten().filter_map(Value::as_str) {
        if !blocked.iter().any(|seen| seen == url) {
            blocked.push(url.to_owned());
        }
    }
}

/// An error description with credentials stripped and length bounded.
pub(crate) fn error_text(error: &SeleniumBaseError) -> String {
    cut(&redact_credentials(&error.to_string()), MAX_TEXT_CHARS)
}

/// Detail closure for traced actions with no detail text.
pub(crate) fn trace_no_detail() -> Option<String> {
    None
}

/// Detail closure for traced actions whose typed text is never recorded.
#[expect(
    clippy::unnecessary_wraps,
    reason = "passed directly as detail callback matching trace_no_detail for TabCore::traced"
)]
pub(crate) fn trace_masked() -> Option<String> {
    Some(MASKED_TEXT.to_owned())
}

/// Whether a target open request creates a tab or a window.
#[derive(Debug, Clone, Copy)]
pub(crate) enum TargetKind {
    Tab,
    Window,
}

/// Where a new tab opens when it is not in the default context.
#[derive(Clone, Copy)]
pub(crate) struct ContextTarget<'a> {
    pub(crate) id: &'a str,
    /// The password of the proxy the context routes through, if it has one.
    pub(crate) credentials: Option<&'a Credentials>,
}

impl fmt::Debug for ContextTarget<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContextTarget")
            .field("id", &self.id)
            .field(
                "credentials",
                &self.credentials.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// One finished action handed to a running [`TraceSink`].
#[derive(Debug)]
pub(crate) struct TracedAction {
    pub(crate) id: usize,
    pub(crate) name: &'static str,
    pub(crate) selector: String,
    pub(crate) detail: Option<String>,
    pub(crate) start_ms: u64,
    pub(crate) end_ms: u64,
    pub(crate) ok: bool,
    pub(crate) error: Option<String>,
}

/// Leaf interface implemented by `TraceState` so [`TabCore`] can record actions
/// without depending on the `trace` module.
pub(crate) trait TraceSink: fmt::Debug + Send + Sync {
    /// Monotonic identifier distinguishing active trace instances on a tab.
    fn uid(&self) -> u64;
    /// Reserves the next action slot, or returns `None` once the trace limit is reached.
    fn begin(&self) -> Option<usize>;
    /// Milliseconds elapsed since the trace started.
    fn now_ms(&self) -> u64;
    /// Completes recording for `action` against `tab`.
    fn finish<'a>(
        &'a self,
        tab: &'a TabCore,
        action: TracedAction,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
}

/// Shared state of an open Chrome connection and process.
#[derive(Debug)]
pub(super) struct Inner {
    pub(super) client: Arc<Client>,
    pub(super) process: Mutex<Option<Child>>,
    pub(super) _profile: Option<TempDir>,
    /// The virtual screen the window is on, kept until the browser is dropped.
    pub(super) display: StdMutex<Option<XvfbProcess>>,
    /// Ends the launched browser if this program ends without closing it.
    pub(super) _guard: Option<OrphanGuard>,
    /// The DevTools endpoint host.
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) ws_url: String,
    pub(super) options: LaunchOptions,
    /// Tab id to the protocol session attached to it.
    pub(super) sessions: StdMutex<HashMap<String, Arc<str>>>,
    /// Tab ids in opening / discovery order.
    pub(super) known_pages: StdMutex<Vec<String>>,
    /// Out-of-process frame id to the protocol session attached to it.
    pub(super) frame_sessions: StdMutex<HashMap<String, Arc<str>>>,
    /// Whether this handle attached to an existing browser rather than launching it.
    pub(super) attached: AtomicBool,
    /// Browser contexts granted permissions through this handle.
    pub(super) granted_contexts: StdMutex<Vec<Option<String>>>,
    pub(super) tasks: StdMutex<Vec<JoinHandle<()>>>,
    /// Who answers which proxy's password prompts.
    pub(super) auth: Arc<ProxyAuth>,
    /// The folder the browser was last told to save downloads in.
    pub(super) download_dir: StdMutex<Option<PathBuf>>,
    /// The proxy of every context created with its own, by context id.
    pub(super) context_routes: StdMutex<HashMap<String, ContextRoute>>,
    /// The ids Chrome gave the extensions the launch loaded, in load order.
    pub(super) extension_ids: StdMutex<Vec<String>>,
    /// Running trace sinks by tab id.
    pub(super) traces: StdMutex<HashMap<String, Arc<dyn TraceSink>>>,
    /// Open JavaScript dialogs observed while dispatching input on a tab, keyed by tab id.
    pub(super) open_dialogs: StdMutex<HashMap<String, PendingDialog>>,
    /// The blocklist of each tab session.
    #[cfg(feature = "plugins")]
    pub(super) plugin_blocked: super::plugin_hooks::BlockedUrls,
    /// Whether the plugins' `on_close` hook is still owed.
    #[cfg(feature = "plugins")]
    pub(super) plugins_open: AtomicBool,
    /// The browser context each tab was opened in, by tab id.
    #[cfg(feature = "plugins")]
    pub(super) tab_contexts: StdMutex<HashMap<String, String>>,
    /// The extensions the launch loaded, as `(id, folder)`, in load order.
    #[cfg(feature = "plugins")]
    pub(super) loaded_extensions: StdMutex<Vec<(String, PathBuf)>>,
    /// The network router of each tab session.
    #[cfg(feature = "plugins")]
    pub(super) routers: StdMutex<HashMap<String, Arc<dyn FetchRouter>>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Ok(tasks) = self.tasks.get_mut() {
            for task in tasks.drain(..) {
                task.abort();
            }
        }
        #[cfg(feature = "plugins")]
        self.close_plugins_in_background();
    }
}

#[cfg(feature = "plugins")]
impl Inner {
    fn close_plugins_in_background(&mut self) {
        let plugins = &self.options.plugins;
        if !std::mem::replace(self.plugins_open.get_mut(), false) || plugins.is_empty() {
            return;
        }
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                let plugins = plugins.clone();
                runtime.spawn(async move { super::plugin_hooks::on_close(&plugins).await });
            }
            _ => {
                tracing::event!(
                    name: "cdp.plugin.close.skipped",
                    tracing::Level::WARN,
                    "the browser was dropped outside an async runtime, so its plugins' on_close did not run",
                );
            }
        }
    }
}

/// Low-level shared browser handle used by tabs, contexts, and internal helpers.
#[derive(Debug, Clone)]
pub(crate) struct BrowserCore {
    inner: Arc<Inner>,
}

impl BrowserCore {
    /// Creates a [`BrowserCore`] from an already built [`Inner`].
    #[cfg(feature = "plugins")]
    pub(super) fn from_inner(inner: Arc<Inner>) -> Self {
        Self { inner }
    }

    /// Creates a [`BrowserCore`] over an explicit protocol client and process parts.
    pub(crate) fn from_parts(
        client: Arc<Client>,
        process: Option<Child>,
        profile: Option<TempDir>,
        guard: Option<OrphanGuard>,
        (host, port): (String, u16),
        ws_url: String,
        options: LaunchOptions,
    ) -> Self {
        let launch_credentials = options.proxy_credentials();
        Self {
            inner: Arc::new(Inner {
                auth: Arc::new(ProxyAuth::new(launch_credentials)),
                client,
                process: Mutex::new(process),
                _profile: profile,
                display: StdMutex::new(None),
                _guard: guard,
                host,
                port,
                ws_url,
                options,
                sessions: StdMutex::new(HashMap::new()),
                known_pages: StdMutex::new(Vec::new()),
                frame_sessions: StdMutex::new(HashMap::new()),
                attached: AtomicBool::new(false),
                granted_contexts: StdMutex::new(Vec::new()),
                tasks: StdMutex::new(Vec::new()),
                download_dir: StdMutex::new(None),
                context_routes: StdMutex::new(HashMap::new()),
                extension_ids: StdMutex::new(Vec::new()),
                traces: StdMutex::new(HashMap::new()),
                open_dialogs: StdMutex::new(HashMap::new()),
                #[cfg(feature = "plugins")]
                plugin_blocked: super::plugin_hooks::BlockedUrls::default(),
                #[cfg(feature = "plugins")]
                plugins_open: AtomicBool::new(false),
                #[cfg(feature = "plugins")]
                tab_contexts: StdMutex::new(HashMap::new()),
                #[cfg(feature = "plugins")]
                loaded_extensions: StdMutex::new(Vec::new()),
                #[cfg(feature = "plugins")]
                routers: StdMutex::new(HashMap::new()),
            }),
        }
    }

    /// Creates a mocked browser core with no Chrome process.
    #[cfg(any(test, feature = "test-util"))]
    pub(crate) fn new_mocked() -> (Self, super::mock::MockCtrl) {
        let ctrl = super::mock::MockCtrl::new();
        let client = Arc::new(Client::mocked(ctrl.clone()));
        let browser = Self::from_parts(
            client,
            None,
            None,
            None,
            (LOCAL_HOST.to_owned(), 0),
            MOCK_WS_URL.to_owned(),
            LaunchOptions::default(),
        );
        (browser, ctrl)
    }

    /// Creates a browser core driving a single page over a caller's channel.
    pub(crate) fn over_channel(transport: impl CdpTransport) -> (Self, CdpInbox) {
        let (client, inbox) = Client::over_channel(transport);
        let browser = Self::from_parts(
            Arc::new(client),
            None,
            None,
            None,
            (LOCAL_HOST.to_owned(), 0),
            CHANNEL_WS_URL.to_owned(),
            LaunchOptions::default(),
        );
        browser.inner.attached.store(true, Ordering::SeqCst);
        (browser, inbox)
    }

    /// Underlying shared browser state.
    pub(super) fn inner(&self) -> &Inner {
        &self.inner
    }

    /// Plugin set active on this browser.
    #[cfg(all(feature = "plugins", feature = "testing"))]
    pub(crate) fn plugins(&self) -> &seleniumbase_rs_plugin::PluginSet {
        &self.inner.options.plugins
    }

    /// Replaces the browser's proxy credentials while it has only a single handle.
    #[cfg(any(feature = "webdriver", test))]
    pub(crate) fn set_proxy_credentials(
        &mut self,
        credentials: Credentials,
    ) -> Result<(), SeleniumBaseError> {
        let inner = Arc::get_mut(&mut self.inner).ok_or_else(|| {
            SeleniumBaseError::cdp_driver("the browser was shared before its proxy login was set")
        })?;
        inner.auth = Arc::new(ProxyAuth::new(Some(credentials)));
        Ok(())
    }

    /// Weak reference to [`Inner`] for tasks that must not keep the browser alive.
    #[cfg(feature = "plugins")]
    pub(super) fn downgrade(&self) -> std::sync::Weak<Inner> {
        Arc::downgrade(&self.inner)
    }

    /// The port the browser's DevTools endpoint listens on.
    pub(crate) fn debugging_port(&self) -> u16 {
        self.inner.port
    }

    /// The machine the DevTools endpoint is on.
    pub(crate) fn debugging_host(&self) -> &str {
        &self.inner.host
    }

    /// The HTTP address of the DevTools endpoint.
    pub(crate) fn http_url(&self) -> String {
        format!(
            "http://{}",
            devtools_authority(&self.inner.host, self.inner.port)
        )
    }

    /// The browser-level DevTools WebSocket address.
    pub(crate) fn websocket_url(&self) -> &str {
        &self.inner.ws_url
    }

    /// The ids Chrome gave unpacked extensions loaded at launch.
    pub(crate) fn extension_ids(&self) -> Vec<String> {
        locked(&self.inner.extension_ids).clone()
    }

    /// The DevTools endpoint descriptor for this browser.
    pub(crate) fn devtools_endpoint(&self) -> DevToolsEndpoint {
        DevToolsEndpoint::new(self.http_url(), self.websocket_url())
    }

    /// Who answers this browser's proxy password prompts.
    pub(super) fn proxy_auth(&self) -> &ProxyAuth {
        &self.inner.auth
    }

    /// Whether the connection to the browser is still open.
    pub(crate) fn is_connected(&self) -> bool {
        self.inner.client.is_open()
    }

    /// Subscribes to protocol events from every tab.
    pub(crate) fn events(&self) -> Events {
        self.inner.client.events()
    }

    /// Sends a raw protocol command to the browser target itself.
    pub(crate) async fn execute(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Value, SeleniumBaseError> {
        self.inner.client.send(method, params, None).await
    }

    /// Lists open tabs without attaching to them.
    pub(crate) async fn list_pages(&self) -> Result<Vec<PageInfo>, SeleniumBaseError> {
        if self.inner.client.is_channel() {
            return Ok(vec![self.channel_page_info().await?]);
        }
        let response = self.execute("Target.getTargets", json!({})).await?;
        let pages: Vec<PageInfo> = response["targetInfos"].as_array().map_or_default(|infos| {
            infos
                .iter()
                .filter(|info| info["type"] == "page")
                .map(|info| PageInfo {
                    id: info["targetId"].as_str().unwrap_or_default().to_owned(),
                    url: info["url"].as_str().unwrap_or_default().to_owned(),
                    title: info["title"].as_str().unwrap_or_default().to_owned(),
                })
                .collect()
        });
        Ok(self.order_pages(pages))
    }

    /// Records `id` in `known_pages` if not already tracked.
    pub(crate) fn note_page(&self, id: &str) {
        let mut known = locked(&self.inner.known_pages);
        if !known.iter().any(|seen| seen == id) {
            known.push(id.to_owned());
        }
    }

    /// Preserves stable opening order for `pages`.
    pub(crate) fn order_pages(&self, pages: Vec<PageInfo>) -> Vec<PageInfo> {
        let mut known = locked(&self.inner.known_pages);
        known.retain(|id| pages.iter().any(|page| &page.id == id));
        for page in &pages {
            if !known.iter().any(|id| id == &page.id) {
                known.push(page.id.clone());
            }
        }
        let mut remaining = pages;
        let mut ordered = Vec::with_capacity(remaining.len());
        for id in known.iter() {
            if let Some(pos) = remaining.iter().position(|page| &page.id == id) {
                ordered.push(remaining.swap_remove(pos));
            }
        }
        ordered.extend(remaining);
        ordered
    }

    /// Best-effort close of a target rejected during initialization.
    pub(crate) async fn close_rejected_target(&self, id: &str) {
        if let Err(error) = self
            .execute("Target.closeTarget", json!({ "targetId": id }))
            .await
        {
            tracing::debug!(target_id = id, %error, "failed to close rejected target");
        }
    }

    /// Returns the attached session id for an out-of-process frame, attaching on first use.
    pub(crate) async fn frame_session(
        &self,
        frame_id: &str,
    ) -> Result<Option<Arc<str>>, SeleniumBaseError> {
        if self.inner.client.is_channel() {
            return Ok(None);
        }
        let known = locked(&self.inner.frame_sessions).get(frame_id).cloned();
        if known.is_some() {
            return Ok(known);
        }
        for listed in [false, true] {
            if listed {
                self.execute("Target.getTargets", json!({})).await?;
            }
            let attached = self
                .execute(
                    "Target.attachToTarget",
                    json!({ "targetId": frame_id, "flatten": true }),
                )
                .await;
            match attached {
                Ok(attached) => {
                    let session: Arc<str> = attached["sessionId"]
                        .as_str()
                        .ok_or_else(|| {
                            SeleniumBaseError::cdp_driver("attach returned no sessionId")
                        })?
                        .into();
                    locked(&self.inner.frame_sessions)
                        .insert(frame_id.to_owned(), Arc::clone(&session));
                    return Ok(Some(session));
                }
                Err(error) if matches!(error.kind(), ErrorKind::CdpDriver(message) if message.contains("No target with given id")) =>
                    {}
                Err(other) => return Err(other),
            }
        }
        Ok(None)
    }

    /// Drops the cached session for an out-of-process frame.
    pub(crate) fn forget_frame_session(&self, frame_id: &str) {
        locked(&self.inner.frame_sessions).remove(frame_id);
    }

    /// Reads the single target description for a channel-backed browser.
    pub(crate) async fn channel_page_info(&self) -> Result<PageInfo, SeleniumBaseError> {
        let answer = self
            .inner
            .client
            .send(
                "Runtime.evaluate",
                json!({
                    "expression": "({ url: location.href, title: document.title })",
                    "returnByValue": true,
                }),
                Some(CHANNEL_SESSION),
            )
            .await?;
        let page = &answer["result"]["value"];
        Ok(PageInfo {
            id: CHANNEL_TARGET.to_owned(),
            url: page["url"].as_str().unwrap_or_default().to_owned(),
            title: page["title"].as_str().unwrap_or_default().to_owned(),
        })
    }

    /// Returns the context id a tab was opened in, if created inside a non-default context.
    #[cfg(feature = "plugins")]
    pub(crate) fn tab_context(&self, tab: &str) -> Option<String> {
        locked(&self.inner.tab_contexts).get(tab).cloned()
    }

    /// Returns unpacked extensions loaded at launch as `(id, folder)`.
    #[cfg(feature = "plugins")]
    pub(crate) fn loaded_extensions(&self) -> Vec<(String, PathBuf)> {
        locked(&self.inner.loaded_extensions).clone()
    }

    /// Returns the network router of `session` when plugins watch the network.
    #[cfg(feature = "plugins")]
    pub(super) fn plugin_router(&self, session: &str) -> Option<Arc<dyn FetchRouter>> {
        locked(&self.inner.routers).get(session).cloned()
    }

    /// Enables `Fetch` for proxy auth prompts on a tab, deferring to an active plugin router.
    pub(crate) async fn enable_tab_proxy_login(
        &self,
        session: &str,
    ) -> Result<(), SeleniumBaseError> {
        #[cfg(feature = "plugins")]
        if let Some(router) = self.plugin_router(session) {
            return router.apply_box().await;
        }
        Self::enable_proxy_login(&self.inner.client, session).await
    }

    /// Forgets a closed tab's session and associated router/auth state.
    pub(crate) fn forget_page(&self, id: &str) {
        let removed = locked(&self.inner.sessions).remove(id);
        locked(&self.inner.known_pages).retain(|seen| seen != id);
        #[cfg(feature = "plugins")]
        locked(&self.inner.tab_contexts).remove(id);

        if let Some(session) = removed {
            self.inner.auth.forget(&session);
            #[cfg(feature = "plugins")]
            self.inner.plugin_blocked.forget(&session);
            #[cfg(feature = "plugins")]
            {
                let router = locked(&self.inner.routers).remove(&*session);
                if let Some(router) = router {
                    router.shutdown_router();
                }
            }
        }
    }

    /// Starts the proxy auth responder task once for the browser.
    pub(crate) fn ensure_proxy_auth(&self) {
        if !self.inner.auth.claim_start() {
            return;
        }
        let auth = Arc::clone(&self.inner.auth);
        let client = Arc::clone(&self.inner.client);
        let mut events = client.events();
        let task = tokio::spawn(async move {
            while let Some(event) = events.next().await {
                let Some(session) = event.session_id.as_deref() else {
                    continue;
                };
                if let Some((method, params)) = auth.reply(session, &event.method, &event.params) {
                    let _ = client.send(method, params, Some(session)).await;
                }
            }
        });
        locked(&self.inner.tasks).push(task);
    }

    /// Installs proxy authentication across existing and future targets.
    #[cfg(any(feature = "webdriver", test))]
    pub(crate) async fn answer_proxy_in_every_tab(&self) -> Result<(), SeleniumBaseError> {
        let client = Arc::clone(&self.inner.client);
        let auth = Arc::clone(&self.inner.auth);
        let mut events = client.events();
        self.ensure_proxy_auth();
        for info in self.list_pages().await? {
            if auth.claim_target(&info.id) {
                let attached = client
                    .send(
                        "Target.attachToTarget",
                        json!({ "targetId": info.id, "flatten": true }),
                        None,
                    )
                    .await?;
                let session = attached["sessionId"]
                    .as_str()
                    .ok_or_else(|| SeleniumBaseError::cdp_driver("attach returned no sessionId"))?;
                Self::enable_proxy_login(&client, session).await?;
            }
        }
        let (task_client, task_auth) = (Arc::clone(&client), auth);
        let task = tokio::spawn(async move {
            while let Some(event) = events.next().await {
                if event.method == "Target.attachedToTarget" {
                    Self::guard_reported_target(&task_client, &task_auth, &event.params).await;
                }
            }
        });
        locked(&self.inner.tasks).push(task);
        client
            .send(
                "Target.setAutoAttach",
                json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true }),
                None,
            )
            .await?;
        Ok(())
    }

    /// Enables `Fetch` with auth prompt handling on `session`.
    pub(crate) async fn enable_proxy_login(
        client: &Client,
        session: &str,
    ) -> Result<(), SeleniumBaseError> {
        client
            .send(
                "Fetch.enable",
                json!({ "handleAuthRequests": true, "patterns": [{ "urlPattern": "*" }] }),
                Some(session),
            )
            .await
            .map(drop)
    }

    /// Handles a newly auto-attached target by enabling proxy login and releasing debugger pause.
    #[cfg(any(feature = "webdriver", test))]
    pub(super) async fn guard_reported_target(client: &Client, auth: &ProxyAuth, params: &Value) {
        let Some(session) = params["sessionId"].as_str() else {
            return;
        };
        let info = &params["targetInfo"];
        let is_new_tab = info["type"] == "page"
            && info["targetId"]
                .as_str()
                .is_some_and(|target| auth.claim_target(target));
        if is_new_tab && let Err(error) = Self::enable_proxy_login(client, session).await {
            tracing::event!(
                name: "cdp.browser.proxy_login.tab",
                tracing::Level::WARN,
                error = %error,
                "a tab's proxy login could not be turned on: {{error}}",
            );
        }
        if params["waitingForDebugger"].as_bool() == Some(true)
            && let Err(error) = client
                .send("Runtime.runIfWaitingForDebugger", json!({}), Some(session))
                .await
        {
            tracing::debug!(session, %error, "could not resume waiting debugger target");
        }
    }

    /// Grants permissions without a prompt across all origins.
    pub(crate) async fn grant_permissions(
        &self,
        permissions: &[Permission],
    ) -> Result<(), SeleniumBaseError> {
        let names: Vec<_> = permissions.iter().map(|p| p.name()).collect();
        self.execute("Browser.grantPermissions", json!({ "permissions": names }))
            .await?;
        self.note_grant(None);
        Ok(())
    }

    /// Grants permissions without a prompt to one origin.
    pub(crate) async fn grant_permissions_for(
        &self,
        origin: &str,
        permissions: &[Permission],
    ) -> Result<(), SeleniumBaseError> {
        let names: Vec<_> = permissions.iter().map(|p| p.name()).collect();
        self.execute(
            "Browser.grantPermissions",
            json!({ "permissions": names, "origin": origin }),
        )
        .await?;
        self.note_grant(None);
        Ok(())
    }

    /// Grants all known permissions across all origins.
    pub(crate) async fn grant_all_permissions(&self) -> Result<(), SeleniumBaseError> {
        self.grant_permissions(&Permission::ALL).await
    }

    /// Resets every permission to default.
    pub(crate) async fn reset_permissions(&self) -> Result<(), SeleniumBaseError> {
        self.execute("Browser.resetPermissions", json!({})).await?;
        Ok(())
    }

    /// Sets the directory for subsequent browser downloads.
    pub(crate) async fn set_download_dir(&self, dir: &Path) -> Result<(), SeleniumBaseError> {
        self.start_downloads_in(dir).await?;
        Ok(())
    }

    /// Configures `Browser.setDownloadBehavior` for `dir` and returns its canonical path.
    pub(crate) async fn start_downloads_in(
        &self,
        dir: &Path,
    ) -> Result<PathBuf, SeleniumBaseError> {
        tokio::fs::create_dir_all(dir).await?;
        let absolute = plain_path(tokio::fs::canonicalize(dir).await?);
        self.execute(
            "Browser.setDownloadBehavior",
            json!({ "behavior": "allow", "downloadPath": absolute, "eventsEnabled": true }),
        )
        .await?;
        *locked(&self.inner.download_dir) = Some(absolute.clone());
        Ok(absolute)
    }

    /// Attempts to configure the default downloads folder at launch, logging failures.
    pub(crate) async fn use_default_download_dir(&self, dir: &Path) {
        if let Err(error) = self.start_downloads_in(dir).await {
            tracing::event!(
                name: "cdp.browser.downloads.default_dir",
                tracing::Level::WARN,
                folder = %dir.display(),
                error = %error,
                "downloads are not saved in {{folder}}: {{error}}",
            );
        }
    }

    /// Returns the configured download directory, defaulting to `./downloaded_files`.
    pub(crate) fn download_dir(&self) -> PathBuf {
        locked(&self.inner.download_dir)
            .clone()
            .unwrap_or_else(|| PathBuf::from(DEFAULT_DOWNLOAD_DIR))
    }

    /// Records that permissions were granted in `context`.
    pub(crate) fn note_grant(&self, context: Option<&str>) {
        let mut granted = locked(&self.inner.granted_contexts);
        if !granted.iter().any(|known| known.as_deref() == context) {
            granted.push(context.map(str::to_owned));
        }
    }

    /// Returns the proxy route of `id` if the context was created with its own proxy.
    pub(crate) fn context_route(&self, id: &str) -> Option<ContextRoute> {
        locked(&self.inner.context_routes).get(id).cloned()
    }

    /// Detaches attached sessions and resets browser-wide grants on an attached close.
    pub(crate) async fn release_attached(&self) {
        let client = &self.inner.client;
        let sessions: Vec<(String, Arc<str>)> = locked(&self.inner.sessions)
            .iter()
            .map(|(target, session)| (target.clone(), Arc::clone(session)))
            .collect();
        for (tab, session) in sessions {
            if client.is_channel() && &*session == CHANNEL_SESSION {
                self.forget_page(&tab);
                continue;
            }
            let detach = client.send(
                "Target.detachFromTarget",
                json!({ "sessionId": &*session }),
                None,
            );
            if let Ok(Err(error)) = tokio::time::timeout(GRACEFUL_CLOSE, detach).await {
                tracing::debug!(%tab, %error, "a session could not be detached");
            }
            self.forget_page(&tab);
        }
        let contexts = std::mem::take(&mut *locked(&self.inner.granted_contexts));
        for context in contexts {
            let params = context
                .as_deref()
                .map_or_else(|| json!({}), |id| json!({ "browserContextId": id }));
            let reset = self.execute("Browser.resetPermissions", params);
            let _ = tokio::time::timeout(GRACEFUL_CLOSE, reset).await;
        }
        if locked(&self.inner.download_dir).take().is_some() {
            let default = self.execute(
                "Browser.setDownloadBehavior",
                json!({ "behavior": "default" }),
            );
            let _ = tokio::time::timeout(GRACEFUL_CLOSE, default).await;
        }
    }

    /// Enables base page domains, injects helpers, and applies emulation/ad-block/proxy settings.
    pub(crate) async fn prepare_base_session(
        &self,
        session: &str,
    ) -> Result<(), SeleniumBaseError> {
        let client = &self.inner.client;
        let send = |method: &'static str, params: Value| client.send(method, params, Some(session));
        send("Page.enable", json!({})).await?;
        send(
            "Emulation.setFocusEmulationEnabled",
            json!({ "enabled": true }),
        )
        .await?;
        send(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": HELPER_JS }),
        )
        .await?;
        send("Runtime.evaluate", json!({ "expression": HELPER_JS })).await?;
        if self.inner.options.shield_webrtc {
            send(
                "Page.addScriptToEvaluateOnNewDocument",
                json!({ "source": RELAY_ONLY_SHIM }),
            )
            .await?;
            send("Runtime.evaluate", json!({ "expression": RELAY_ONLY_SHIM })).await?;
        }
        self.apply_emulation_overrides(session).await?;
        self.apply_network_policies_base(session).await
    }

    async fn apply_emulation_overrides(&self, session: &str) -> Result<(), SeleniumBaseError> {
        let client = &self.inner.client;
        let send = |method: &'static str, params: Value| client.send(method, params, Some(session));
        for (method, params) in self.inner.options.device_emulation_commands() {
            send(method, params).await?;
        }
        if let Some(tz) = self.inner.options.timezone() {
            send("Emulation.setTimezoneOverride", json!({ "timezoneId": tz })).await?;
        }
        if let Some((lat, lon, accuracy)) = self.inner.options.geolocation() {
            let accuracy = accuracy.unwrap_or(100.0);
            send(
                "Emulation.setGeolocationOverride",
                json!({ "latitude": lat, "longitude": lon, "accuracy": accuracy }),
            )
            .await?;
        }
        let headless = self.inner.options.is_headless() && self.inner.options.device.is_none();
        if let Some((configured_ua, platform, lang)) =
            self.inner.options.fallback_user_agent_override()
        {
            self.apply_user_agent_override(session, configured_ua, platform, lang, headless)
                .await?;
        } else if headless {
            self.apply_user_agent_override(session, None, None, None, headless)
                .await?;
        }
        if headless {
            self.apply_headless_stealth(session).await;
        }
        Ok(())
    }

    async fn apply_user_agent_override(
        &self,
        session: &str,
        configured_ua: Option<&str>,
        platform: Option<&str>,
        lang: Option<&str>,
        headless: bool,
    ) -> Result<(), SeleniumBaseError> {
        let client = &self.inner.client;
        let mut ua = match configured_ua {
            Some(ua) => ua.to_owned(),
            None => match client
                .send(
                    "Runtime.evaluate",
                    json!({ "expression": "navigator.userAgent", "returnByValue": true }),
                    Some(session),
                )
                .await
            {
                Ok(res) => res
                    .pointer("/result/value")
                    .and_then(Value::as_str)
                    .map_or_else(String::new, ToOwned::to_owned),
                Err(error) => {
                    tracing::debug!(%error, "could not read navigator.userAgent");
                    String::new()
                }
            },
        };
        if headless && ua.contains("Headless") {
            ua = ua.replace("Headless", "");
        }
        let mut params = Map::new();
        params.insert("userAgent".to_owned(), json!(ua));
        if let Some(platform) = platform {
            params.insert("platform".to_owned(), json!(platform));
        }
        if let Some(lang) = lang {
            let (accept_lang, _) = super::types::normalize_locale(lang);
            let value = if accept_lang.is_empty() {
                lang
            } else {
                &accept_lang
            };
            params.insert("acceptLanguage".to_owned(), json!(value));
        }
        if let Some(metadata) = super::types::build_user_agent_metadata(&ua, platform) {
            let mut with_meta = params.clone();
            with_meta.insert("userAgentMetadata".to_owned(), metadata);
            if client
                .send(
                    "Emulation.setUserAgentOverride",
                    Value::Object(with_meta),
                    Some(session),
                )
                .await
                .is_ok()
            {
                return Ok(());
            }
        }
        client
            .send(
                "Emulation.setUserAgentOverride",
                Value::Object(params),
                Some(session),
            )
            .await?;
        Ok(())
    }

    async fn apply_headless_stealth(&self, session: &str) {
        let screen_updated = async {
            let infos = self.execute("Emulation.getScreenInfos", json!({})).await?;
            let id = infos
                .pointer("/screenInfos/0/id")
                .and_then(Value::as_str)
                .ok_or_else(|| SeleniumBaseError::cdp_driver("no virtual screens available"))?;
            self.execute(
                "Emulation.updateScreen",
                json!({
                    "screenId": id,
                    "width": 1920,
                    "height": 1080,
                    "workAreaInsets": { "bottom": 16 },
                }),
            )
            .await
        }
        .await
        .is_ok();
        if !screen_updated {
            let _ = self
                .inner
                .client
                .send(
                    "Emulation.setDeviceMetricsOverride",
                    json!({
                        "width": 1440,
                        "height": 1056,
                        "deviceScaleFactor": 1,
                        "mobile": false,
                    }),
                    Some(session),
                )
                .await;
        }
        if let Err(error) = self
            .execute(
                "Browser.setPermission",
                json!({
                    "permission": { "name": "notifications" },
                    "setting": "prompt",
                }),
            )
            .await
        {
            tracing::debug!(%error, "could not set headless notifications permission");
        }
    }

    async fn apply_network_policies_base(&self, session: &str) -> Result<(), SeleniumBaseError> {
        let client = &self.inner.client;
        let send = |method: &'static str, params: Value| client.send(method, params, Some(session));
        let mut blocked: Vec<String> = Vec::new();
        if self.inner.options.disables_csp() {
            send("Page.setBypassCSP", json!({ "enabled": true })).await?;
        }
        if self.inner.options.ad_block {
            send("Network.enable", json!({})).await?;
            add_blocked(&mut blocked, &json!({ "urls": AD_BLOCK_PATTERNS }));
            send("Network.setBlockedURLs", json!({ "urls": blocked })).await?;
        }
        #[cfg(feature = "plugins")]
        if !blocked.is_empty() {
            let known: Vec<&str> = blocked.iter().map(String::as_str).collect();
            self.inner.plugin_blocked.seed(session, &known);
        }
        if self.inner.auth.has_launch_credentials() {
            send(
                "Fetch.enable",
                json!({ "handleAuthRequests": true, "patterns": [{ "urlPattern": "*" }] }),
            )
            .await?;
        }
        Ok(())
    }
}

/// Low-level shared state of an isolated browser context.
/// Shared state of an isolated browser context.
#[derive(Clone)]
pub(crate) struct ContextData {
    pub(crate) browser: BrowserCore,
    pub(crate) id: Arc<str>,
    pub(crate) credentials: Option<Credentials>,
    pub(crate) pages: Arc<StdMutex<Vec<String>>>,
    #[cfg(feature = "plugins")]
    pub(crate) gone: Arc<AtomicBool>,
}

impl fmt::Debug for ContextData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContextData")
            .field("id", &self.id)
            .field(
                "proxy_credentials",
                &self.credentials.as_ref().map(|_| "<redacted>"),
            )
            .finish_non_exhaustive()
    }
}

/// Low-level isolated context handle, independent of high-level feature modules.
#[derive(Debug, Clone)]
pub(crate) struct ContextCore {
    data: ContextData,
}

impl ContextCore {
    /// Creates a new isolated context core handle.
    pub(crate) fn new(
        browser: BrowserCore,
        id: Arc<str>,
        credentials: Option<Credentials>,
    ) -> Self {
        Self {
            data: ContextData {
                browser,
                id,
                credentials,
                pages: Arc::new(StdMutex::new(Vec::new())),
                #[cfg(feature = "plugins")]
                gone: Arc::new(AtomicBool::new(false)),
            },
        }
    }

    /// Underlying shared context data.
    pub(crate) fn data(&self) -> &ContextData {
        &self.data
    }

    /// Whether any tab has been opened through this context.
    pub(crate) fn has_pages(&self) -> bool {
        !locked(&self.data.pages).is_empty()
    }

    /// Notes a tab id created inside this context.
    pub(crate) fn record_page(&self, id: &str) {
        locked(&self.data.pages).push(id.to_owned());
    }

    /// Drains and returns all recorded tab ids.
    pub(crate) fn drain_pages(&self) -> Vec<String> {
        locked(&self.data.pages).drain(..).collect()
    }

    /// Disposes the DevTools context and cleans up tracked tabs and proxy routes.
    pub(crate) async fn dispose_base(&self) -> Result<(), SeleniumBaseError> {
        let outcome = self
            .data
            .browser
            .execute(
                "Target.disposeBrowserContext",
                json!({ "browserContextId": &*self.data.id }),
            )
            .await
            .map(drop);
        for id in self.drain_pages() {
            self.data.browser.forget_page(&id);
        }
        locked(&self.data.browser.inner().context_routes).remove(&*self.data.id);
        outcome
    }
}

/// Shared data for a browser tab handle.
#[derive(Debug, Clone)]
pub(crate) struct TabData {
    pub(crate) browser: BrowserCore,
    pub(crate) id: Arc<str>,
    pub(crate) session: Arc<str>,
    pub(crate) timeout: Duration,
    pub(crate) skip_reason: Arc<StdMutex<Option<String>>>,
}

/// Low-level handle to a single browser tab, independent of high-level feature modules.
#[derive(Debug, Clone)]
pub(crate) struct TabCore {
    data: TabData,
}

impl TabCore {
    /// Creates a new tab core handle.
    pub(crate) fn new(
        browser: BrowserCore,
        id: Arc<str>,
        session: Arc<str>,
        timeout: Duration,
    ) -> Self {
        Self {
            data: TabData {
                browser,
                id,
                session,
                timeout,
                skip_reason: Arc::new(StdMutex::new(None)),
            },
        }
    }

    /// Underlying shared tab data.
    pub(crate) fn data(&self) -> &TabData {
        &self.data
    }

    /// Marks the current test as skipped with `reason`.
    pub(crate) fn skip_test(&self, reason: &str) -> Result<(), SeleniumBaseError> {
        *locked(&self.data.skip_reason) = Some(reason.to_owned());
        Err(SeleniumBaseError::test_lifecycle(format!(
            "test skipped: {reason}"
        )))
    }

    /// Whether [`skip_test`](Self::skip_test) marked this page's test skipped.
    pub(crate) fn is_skipped(&self) -> bool {
        locked(&self.data.skip_reason).is_some()
    }

    /// The reason recorded by [`skip_test`](Self::skip_test), if any.
    pub(crate) fn skip_reason(&self) -> Option<String> {
        locked(&self.data.skip_reason).clone()
    }

    /// Takes and clears any skip reason recorded on this tab.
    pub(crate) fn take_skip_reason(&self) -> Option<String> {
        locked(&self.data.skip_reason).take()
    }

    /// Default action/wait timeout for this tab handle.
    pub(crate) fn timeout(&self) -> Duration {
        self.data.timeout
    }

    /// Returns a cloned handle with `timeout`.
    pub(crate) fn with_timeout(&self, timeout: Duration) -> Self {
        let mut data = self.data.clone();
        data.timeout = timeout;
        Self { data }
    }

    /// Sends a raw protocol command to this tab's session.
    pub(crate) async fn execute(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Value, SeleniumBaseError> {
        self.data
            .browser
            .inner()
            .client
            .send(method, params, Some(&self.data.session))
            .await
    }

    /// Sends multiple commands to this tab in order.
    pub(crate) async fn execute_ordered(
        &self,
        commands: Vec<(&str, Value)>,
    ) -> Result<Vec<Value>, SeleniumBaseError> {
        self.data
            .browser
            .inner()
            .client
            .send_ordered(commands, Some(&self.data.session))
            .await
    }

    /// Subscribes to protocol events from this tab.
    pub(crate) fn events(&self) -> Events {
        self.data
            .browser
            .events()
            .for_session_arc(Arc::clone(&self.data.session))
    }

    /// Sends a command to an explicit session (the tab's own or an out-of-process frame's).
    pub(crate) async fn send_to(
        &self,
        session: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, SeleniumBaseError> {
        self.data
            .browser
            .inner()
            .client
            .send(method, params, Some(session))
            .await
    }

    /// Evaluates a JavaScript expression on this tab.
    pub(crate) async fn evaluate(&self, expression: &str) -> Result<Value, SeleniumBaseError> {
        let stripped = without_final_return_cow(expression);
        self.eval_in_target_with(&self.data.session, None, String::new, || {
            Ok(stripped.as_ref().to_owned())
        })
        .await
    }

    /// Evaluates a JavaScript expression and deserialises the result as `T`.
    pub(crate) async fn evaluate_as<T: DeserializeOwned>(
        &self,
        expression: &str,
    ) -> Result<T, SeleniumBaseError> {
        Ok(serde_json::from_value(self.evaluate(expression).await?)?)
    }

    /// Evaluates `expression` with locator error labelling in the main document.
    pub(crate) async fn eval_labelled(
        &self,
        label: &str,
        expression: &str,
    ) -> Result<Value, SeleniumBaseError> {
        self.eval_in_target(&self.data.session, None, label, expression)
            .await
    }

    /// Evaluates a lazily built script in the main document, building `label` only on error.
    pub(crate) async fn eval_lazy_with(
        &self,
        label: impl Fn() -> String,
        build: impl Fn() -> Result<String, SeleniumBaseError>,
    ) -> Result<Value, SeleniumBaseError> {
        self.eval_in_target_with(&self.data.session, None, label, build)
            .await
    }

    /// Evaluates `expression` in `session` and optional isolated `context`, installing `__sbcdp` on demand.
    pub(crate) async fn eval_in_target(
        &self,
        session: &str,
        context: Option<i64>,
        label: &str,
        expression: &str,
    ) -> Result<Value, SeleniumBaseError> {
        self.eval_in_target_with(
            session,
            context,
            || label.to_owned(),
            || Ok(expression.to_owned()),
        )
        .await
    }

    async fn eval_in_target_with(
        &self,
        session: &str,
        context: Option<i64>,
        label: impl Fn() -> String,
        build: impl Fn() -> Result<String, SeleniumBaseError>,
    ) -> Result<Value, SeleniumBaseError> {
        let expression = build()?;
        match self
            .eval_once_in_owned(session, context, &label, expression)
            .await
        {
            Err(error)
                if error
                    .cdp_driver_message()
                    .is_some_and(|message| message.contains("__sbcdp is not defined")) =>
            {
                let mut params = Map::with_capacity(1 + usize::from(context.is_some()));
                params.insert("expression".to_owned(), Value::String(HELPER_JS.to_owned()));
                if let Some(id) = context {
                    params.insert("contextId".to_owned(), Value::from(id));
                }
                self.send_to(session, "Runtime.evaluate", Value::Object(params))
                    .await?;
                let retry_expression = build()?;
                self.eval_once_in_owned(session, context, &label, retry_expression)
                    .await
            }
            other => other,
        }
    }

    async fn eval_once_in_owned(
        &self,
        session: &str,
        context: Option<i64>,
        label: &impl Fn() -> String,
        expression: String,
    ) -> Result<Value, SeleniumBaseError> {
        let mut params = Map::with_capacity(4 + usize::from(context.is_some()));
        params.insert("expression".to_owned(), Value::String(expression));
        params.insert("returnByValue".to_owned(), Value::Bool(true));
        params.insert("awaitPromise".to_owned(), Value::Bool(true));
        params.insert("userGesture".to_owned(), Value::Bool(true));
        if let Some(id) = context {
            params.insert("contextId".to_owned(), Value::from(id));
        }
        let mut response = self
            .send_to(session, "Runtime.evaluate", Value::Object(params))
            .await?;
        if let Some(details) = response.get("exceptionDetails") {
            let description = details["exception"]["description"]
                .as_str()
                .or_else(|| details["text"].as_str())
                .unwrap_or("script error");
            let label_text = label();
            return Err(map_script_error(&label_text, description));
        }
        Ok(response
            .get_mut("result")
            .and_then(|result| result.get_mut("value"))
            .map_or(Value::Null, Value::take))
    }

    async fn string_of(&self, expression: &str) -> Result<String, SeleniumBaseError> {
        Ok(match self.evaluate(expression).await? {
            Value::String(text) => text,
            Value::Null => String::new(),
            other => other.to_string(),
        })
    }

    /// Repeats `check` until it returns `true` or `timeout` elapses, ignoring navigation races.
    pub(crate) async fn poll<F, Fut>(
        &self,
        timeout: Duration,
        mut check: F,
    ) -> Result<bool, SeleniumBaseError>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<bool, SeleniumBaseError>>,
    {
        let deadline = Instant::now() + timeout;
        loop {
            match check().await {
                Ok(true) => return Ok(true),
                Ok(false) => {}
                Err(error) if error.cdp_driver_message().is_some_and(is_navigation_race) => {}
                Err(error) => return Err(error),
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }

    /// Sends `Page.navigate` to `url` and waits for completion.
    pub(crate) async fn load(&self, url: String) -> Result<(), SeleniumBaseError> {
        let mut events = self.events();
        let response = self.execute("Page.navigate", json!({ "url": url })).await?;
        if let Some(error) = response["errorText"].as_str() {
            return if error == "net::ERR_ABORTED" {
                Ok(())
            } else {
                Err(SeleniumBaseError::navigation(url, error))
            };
        }
        if response.get("loaderId").is_none() {
            return Ok(());
        }
        self.await_load_event(&mut events).await
    }

    /// Reloads the tab while keeping the browser cache.
    pub(crate) async fn reload(&self) -> Result<(), SeleniumBaseError> {
        self.reload_with(ReloadCache::UseCache).await
    }

    /// Reloads the tab while bypassing the browser cache.
    pub(crate) async fn hard_reload(&self) -> Result<(), SeleniumBaseError> {
        self.reload_with(ReloadCache::BypassCache).await
    }

    async fn reload_with(&self, cache: ReloadCache) -> Result<(), SeleniumBaseError> {
        let mut events = self.events();
        let ignore_cache = matches!(cache, ReloadCache::BypassCache);
        self.execute("Page.reload", json!({ "ignoreCache": ignore_cache }))
            .await?;
        self.await_load_event(&mut events).await
    }

    /// Steps browser history back or forward by `delta`.
    pub(crate) async fn step_history(&self, delta: i64) -> Result<(), SeleniumBaseError> {
        let history = self.execute("Page.getNavigationHistory", json!({})).await?;
        let target = history["currentIndex"].as_i64().unwrap_or(0) + delta;
        let Some(entry) = usize::try_from(target)
            .ok()
            .and_then(|index| history["entries"].as_array()?.get(index))
        else {
            return Ok(());
        };
        let expected = entry["url"].as_str().unwrap_or_default().to_owned();
        let before = self.url().await?;
        self.execute(
            "Page.navigateToHistoryEntry",
            json!({ "entryId": entry["id"] }),
        )
        .await?;
        let arrived = self
            .poll(NAVIGATION_TIMEOUT, || async {
                let url = self.url().await?;
                let complete = self.evaluate("document.readyState").await? == "complete";
                Ok(complete && (url == expected || url != before))
            })
            .await?;
        if arrived {
            Ok(())
        } else {
            Err(SeleniumBaseError::navigation(
                expected,
                "the page did not finish loading",
            ))
        }
    }

    async fn await_load_event(&self, events: &mut Events) -> Result<(), SeleniumBaseError> {
        match events
            .wait_for("Page.loadEventFired", NAVIGATION_TIMEOUT)
            .await
        {
            Ok(_) => Ok(()),
            Err(error) if error.is_wait_timeout() => self.wait_for_ready_state(LOAD_FALLBACK).await,
            Err(other) => Err(other),
        }
    }

    /// Waits until `document.readyState == "complete"`.
    pub(crate) async fn wait_for_load(&self) -> Result<(), SeleniumBaseError> {
        self.wait_for_ready_state(NAVIGATION_TIMEOUT).await
    }

    async fn wait_for_ready_state(&self, timeout: Duration) -> Result<(), SeleniumBaseError> {
        let ready = self
            .poll(timeout, || async {
                Ok(self.evaluate("document.readyState").await? == "complete")
            })
            .await?;
        if ready {
            Ok(())
        } else {
            Err(SeleniumBaseError::wait_timeout(
                "document.readyState to be complete",
                Some(timeout),
            ))
        }
    }

    /// Waits until `expression` evaluates to truthy within `self.data.timeout`.
    pub(crate) async fn wait_for_function(
        &self,
        expression: &str,
    ) -> Result<(), SeleniumBaseError> {
        let wrapped = format!("!!({expression})");
        let satisfied = self
            .poll(self.data.timeout, || async {
                Ok(self.evaluate(&wrapped).await? == Value::Bool(true))
            })
            .await?;
        if satisfied {
            Ok(())
        } else {
            Err(SeleniumBaseError::wait_timeout(
                format!("`{expression}` to be truthy"),
                Some(self.data.timeout),
            ))
        }
    }

    /// The tab's current URL.
    pub(crate) async fn url(&self) -> Result<String, SeleniumBaseError> {
        self.string_of("window.location.href").await
    }

    /// The tab's title.
    pub(crate) async fn title(&self) -> Result<String, SeleniumBaseError> {
        self.string_of("document.title").await
    }

    /// The document's current outer HTML.
    pub(crate) async fn content(&self) -> Result<String, SeleniumBaseError> {
        self.string_of("document.documentElement.outerHTML").await
    }

    /// CSS selector for the active element.
    pub(crate) async fn active_element_css(&self) -> Result<String, SeleniumBaseError> {
        let script = format!(
            "(function () {{\n{}\n}})()",
            crate::js_code::active_css_js::ACTIVE_CSS_JS
        );
        self.string_of(&script).await
    }

    /// The browser's `User-Agent`.
    pub(crate) async fn user_agent(&self) -> Result<String, SeleniumBaseError> {
        self.string_of("navigator.userAgent").await
    }

    /// The current document origin.
    pub(crate) async fn origin(&self) -> Result<String, SeleniumBaseError> {
        self.string_of("window.location.origin").await
    }

    /// The browser language.
    pub(crate) async fn locale_code(&self) -> Result<String, SeleniumBaseError> {
        self.string_of("navigator.language || navigator.languages[0]")
            .await
    }

    /// Screen rectangle for this tab's display.
    pub(crate) async fn screen_rect(&self) -> Result<ScreenRect, SeleniumBaseError> {
        self.evaluate_as(
            "({ width: screen.width, height: screen.height, \
             availWidth: screen.availWidth, availHeight: screen.availHeight, \
             availLeft: screen.availLeft || 0, availTop: screen.availTop || 0, \
             colorDepth: screen.colorDepth, pixelDepth: screen.pixelDepth })",
        )
        .await
    }

    /// Clicks `document.activeElement` via DOM `.click()`.
    pub(crate) async fn click_active_element(&self) -> Result<(), SeleniumBaseError> {
        self.evaluate("document.activeElement.click()").await?;
        Ok(())
    }

    /// Returns uncaught script errors collected on the current document.
    pub(crate) async fn js_errors(&self) -> Result<Vec<String>, SeleniumBaseError> {
        self.evaluate_as("__sbcdp.errors.slice()").await
    }

    /// Fails if the document has recorded any uncaught script errors.
    pub(crate) async fn assert_no_js_errors(&self) -> Result<(), SeleniumBaseError> {
        let errors = self.js_errors().await?;
        match errors.as_slice() {
            [] => Ok(()),
            [only] => Err(SeleniumBaseError::assertion_failed(format!(
                "JS error detected: {only}"
            ))),
            [first, rest @ ..] => Err(SeleniumBaseError::assertion_failed(format!(
                "JS error detected: {first} (and {} more)",
                rest.len()
            ))),
        }
    }

    /// Whether `navigator.onLine` is `true`.
    pub(crate) async fn is_online(&self) -> Result<bool, SeleniumBaseError> {
        Ok(self.evaluate("navigator.onLine").await? == Value::Bool(true))
    }

    /// Describes this tab: id, URL, and title.
    pub(crate) async fn info(&self) -> Result<PageInfo, SeleniumBaseError> {
        Ok(PageInfo {
            id: self.data.id.to_string(),
            url: self.url().await?,
            title: self.title().await?,
        })
    }

    /// Brings the tab to the foreground.
    pub(crate) async fn bring_to_front(&self) -> Result<(), SeleniumBaseError> {
        self.execute("Page.bringToFront", json!({})).await?;
        Ok(())
    }

    /// Closes this tab and waits until the target list drops it.
    pub(crate) async fn close(&self) -> Result<(), SeleniumBaseError> {
        self.data
            .browser
            .execute("Target.closeTarget", json!({ "targetId": &*self.data.id }))
            .await?;
        self.data.browser.forget_page(&self.data.id);
        poll_until(CLOSE_WAIT, RetryPolicy::every(CLOSE_POLL), || async {
            match self.data.browser.list_pages().await {
                Ok(pages) if pages.iter().any(|page| page.id == *self.data.id) => None,
                _ => Some(()),
            }
        })
        .await;
        Ok(())
    }

    /// Scrolls the page.
    pub(crate) async fn scroll(&self, to: Scroll) -> Result<(), SeleniumBaseError> {
        let script = match to {
            Scroll::Top => "window.scrollTo(0, 0)".to_owned(),
            Scroll::Bottom => {
                "window.scrollTo(0, document.documentElement.scrollHeight)".to_owned()
            }
            Scroll::To(y) => format!("window.scrollTo(0, {y})"),
            Scroll::By(dy) => format!("window.scrollBy(0, {dy})"),
            Scroll::PageDown(percent) => {
                format!("window.scrollBy(0, window.innerHeight * {percent} / 100)")
            }
            Scroll::PageUp(percent) => {
                format!("window.scrollBy(0, -window.innerHeight * {percent} / 100)")
            }
        };
        self.evaluate(&script).await?;
        Ok(())
    }

    /// Captures the viewport as PNG bytes.
    pub(crate) async fn screenshot(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        let response = self
            .execute("Page.captureScreenshot", json!({ "format": "png" }))
            .await?;
        decode_payload(&response, CaptureKind::Screenshot)
    }

    /// Renders the page to PDF bytes.
    pub(crate) async fn pdf(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        let response = self
            .execute("Page.printToPDF", json!({ "printBackground": true }))
            .await?;
        decode_payload(&response, CaptureKind::Pdf)
    }

    /// DevTools endpoint of the owning browser.
    pub(crate) fn devtools_endpoint(&self) -> DevToolsEndpoint {
        self.data.browser.devtools_endpoint()
    }

    /// DevTools endpoint and target id tuple.
    pub(crate) fn devtools_target(&self) -> (DevToolsEndpoint, String) {
        (
            self.data.browser.devtools_endpoint(),
            self.data.id.to_string(),
        )
    }

    /// Returns whether another tab shares this target id.
    #[cfg(feature = "mcp-server")]
    pub(crate) fn is_same_target(&self, other: &TabCore) -> bool {
        self.data.id == other.data.id
    }

    /// Registers an active trace sink on this tab.
    pub(crate) fn register_trace(&self, sink: Arc<dyn TraceSink>) {
        locked(&self.data.browser.inner().traces).insert(self.data.id.to_string(), sink);
    }

    /// Removes the trace sink from this tab if its `uid` matches.
    pub(crate) fn unregister_trace(&self, uid: u64) {
        let mut traces = locked(&self.data.browser.inner().traces);
        if traces
            .get(&*self.data.id)
            .is_some_and(|sink| sink.uid() == uid)
        {
            traces.remove(&*self.data.id);
        }
    }

    /// Returns the running trace sink for this tab, if any.
    pub(crate) fn running_trace(&self) -> Option<Arc<dyn TraceSink>> {
        locked(&self.data.browser.inner().traces)
            .get(&*self.data.id)
            .map(Arc::clone)
    }

    /// Runs `body` as one traced action if a trace is active on this tab.
    pub(crate) async fn traced<T, F>(
        &self,
        name: &'static str,
        selector: impl FnOnce() -> String,
        detail: impl FnOnce() -> Option<String>,
        body: F,
    ) -> Result<T, SeleniumBaseError>
    where
        F: Future<Output = Result<T, SeleniumBaseError>>,
    {
        let Some(state) = self.running_trace() else {
            return body.await;
        };
        let Some(id) = state.begin() else {
            return body.await;
        };
        let start_ms = state.now_ms();
        let result = body.await;
        let action = TracedAction {
            id,
            name,
            selector: cut(&selector(), MAX_TEXT_CHARS),
            detail: detail().map(|text| cut(&text, MAX_TEXT_CHARS)),
            start_ms,
            end_ms: state.now_ms(),
            ok: result.is_ok(),
            error: result.as_ref().err().map(error_text),
        };
        state.finish(self, action).await;
        result
    }

    /// Records an open JavaScript dialog for this tab.
    pub(super) fn record_open_dialog(&self, dialog: PendingDialog) {
        locked(&self.data.browser.inner().open_dialogs).insert(self.data.id.to_string(), dialog);
    }

    /// Takes any open JavaScript dialog recorded for this tab.
    pub(super) fn take_open_dialog(&self) -> Option<PendingDialog> {
        locked(&self.data.browser.inner().open_dialogs).remove(&*self.data.id)
    }

    /// Appends typed text to a recorded open prompt dialog on this tab.
    pub(crate) fn append_dialog_text(&self, text: &str) -> bool {
        let mut guard = locked(&self.data.browser.inner().open_dialogs);
        if let Some(dialog) = guard.get_mut(&*self.data.id)
            && dialog.kind == "prompt"
        {
            dialog.typed.get_or_insert_with(String::new).push_str(text);
            return true;
        }
        false
    }

    /// Disables Fetch interception while restoring proxy auth Fetch handling if needed.
    pub(crate) async fn end_interception(&self) -> Result<(), SeleniumBaseError> {
        let auth = self.data.browser.proxy_auth();
        auth.clear_intercepted(&self.data.session);
        self.execute("Fetch.disable", json!({})).await?;
        if auth.handles_auth(&self.data.session) {
            self.execute(
                "Fetch.enable",
                json!({ "handleAuthRequests": true, "patterns": [{ "urlPattern": "*" }] }),
            )
            .await?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum CaptureKind {
    Screenshot,
    Pdf,
}

impl CaptureKind {
    fn label(self) -> &'static str {
        match self {
            Self::Screenshot => "screenshot",
            Self::Pdf => "PDF",
        }
    }

    fn error_kind(self, message: String) -> ErrorKind {
        match self {
            Self::Screenshot => ErrorKind::Screenshot(message),
            Self::Pdf => ErrorKind::Pdf(message),
        }
    }
}

fn decode_payload(response: &Value, kind: CaptureKind) -> Result<Vec<u8>, SeleniumBaseError> {
    let what = kind.label();
    let data = response["data"].as_str().ok_or_else(|| {
        SeleniumBaseError::from(kind.error_kind(format!("the browser returned no {what} data")))
    })?;
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|e| {
            SeleniumBaseError::new(
                kind.error_kind(format!("the {what} data was not valid base64: {e:#}")),
                e,
            )
        })
}

fn map_script_error(label: &str, description: &str) -> SeleniumBaseError {
    let first_line = |rest: &str| rest.lines().next().unwrap_or_default().to_owned();
    if description.contains("sbcdp:not-found") {
        return SeleniumBaseError::element_not_found(label);
    }
    if let Some(rest) = description.split("sbcdp:not-interactable:").nth(1) {
        return SeleniumBaseError::element_not_interactable(label, first_line(rest));
    }
    if let Some(rest) = description.split("sbcdp:no-option:").nth(1) {
        return SeleniumBaseError::invalid_selector(format!(
            "no such option in {label}: {}",
            first_line(rest)
        ));
    }
    if description.contains("is not a valid selector")
        || description.contains("is not a valid XPath expression")
        || description.contains("sbcdp:bad-selector:")
    {
        let reason = first_line(description);
        return SeleniumBaseError::invalid_selector(if label.is_empty() {
            reason
        } else {
            format!("{label}: {reason}")
        });
    }
    SeleniumBaseError::cdp_driver(description.lines().next().unwrap_or(description))
}

fn without_final_return_cow(expression: &str) -> Cow<'_, str> {
    let expression = expression.trim();
    let (head, last) = match expression.rsplit_once('\n') {
        Some((head, last)) => (Some(head), last),
        None => (None, expression),
    };
    let Some(rest) = last.trim().strip_prefix("return ") else {
        return Cow::Borrowed(expression);
    };
    match head {
        Some(head) => Cow::Owned(format!("{head}\n{rest}").trim().to_owned()),
        None => Cow::Borrowed(rest.trim()),
    }
}

/// `expression` without the `return ` that starts its last line.
pub(crate) fn without_final_return(expression: &str) -> String {
    without_final_return_cow(expression).into_owned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::sb_cdp::core::*;

    #[test]
    fn element_problems_in_scripts_become_typed_errors() {
        assert!(
            matches!(map_script_error("#login", "Error: sbcdp:not-found\n    at one").into_kind(), ErrorKind::ElementNotFound{ ref selector, .. } if selector == "#login")
        );
        assert!(
            matches!(map_script_error("#hidden", "Error: sbcdp:not-interactable:the element has no size").into_kind(), ErrorKind::ElementNotInteractable{ ref selector, ref reason }
            if selector == "#hidden" && reason == "the element has no size")
        );
        assert!(matches!(
            map_script_error("select", "Error: sbcdp:no-option:text=Mars").into_kind(),
            ErrorKind::InvalidSelector(_)
        ));
    }

    #[test]
    fn invalid_selectors_become_selector_errors() {
        for description in [
            "SyntaxError: Failed to execute 'querySelectorAll' on 'Document': 'div[' is not a valid selector.\n    at query",
            "SyntaxError: Failed to execute 'evaluate' on 'Document': The string '//[' is not a valid XPath expression.",
            "Error: sbcdp:bad-selector:regex",
        ] {
            assert!(
                matches!(map_script_error("div[", description).into_kind(), ErrorKind::InvalidSelector(ref m) if m.starts_with("div[: ")),
                "{description}"
            );
        }
    }

    #[test]
    fn ordinary_script_errors_keep_only_their_first_line() {
        let error = map_script_error(
            "",
            "ReferenceError: nope is not defined\n    at <anonymous>:1:1",
        );
        assert!(
            matches!(error.kind(), ErrorKind::CdpDriver(m) if m == "ReferenceError: nope is not defined")
        );
    }

    #[test]
    fn a_leading_return_on_the_last_line_is_dropped_like_python_does() {
        assert_eq!(without_final_return("return 1"), "1");
        assert_eq!(without_final_return("  return  1 + 1;  "), "1 + 1;");
        assert_eq!(
            without_final_return("const a = 1;\n  return a;\n"),
            "const a = 1;\na;"
        );
    }

    #[test]
    fn other_scripts_are_left_as_they_are() {
        for script in [
            "document.title",
            "returned",
            "return;",
            "(() => {\n  return 5;\n})()",
        ] {
            assert_eq!(without_final_return(script), script.trim());
        }
    }

    #[test]
    fn only_page_teardown_errors_count_as_navigation_races() {
        assert!(is_navigation_race(
            "Runtime.evaluate: Execution context was destroyed."
        ));
        assert!(is_navigation_race("Target closed"));
        assert!(!is_navigation_race("TypeError: x is not a function"));
    }

    #[test]
    fn capture_payloads_are_decoded_and_bad_ones_rejected() {
        assert_eq!(
            decode_payload(&json!({ "data": "aGk=" }), CaptureKind::Screenshot).unwrap(),
            b"hi"
        );
        assert!(decode_payload(&json!({}), CaptureKind::Screenshot).is_err());
        assert!(
            decode_payload(
                &json!({ "data": "!!not base64!!" }),
                CaptureKind::Screenshot
            )
            .is_err()
        );
    }
}
