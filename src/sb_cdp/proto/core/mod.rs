//! Leaf protocol and handle state shared across `sb_cdp` modules without mutual coupling.
//!
//! [`BrowserCore`], [`ContextCore`], and [`TabCore`] hold the protocol client,
//! tab/frame session tables, and low-level DevTools operations while knowing
//! nothing about the higher-level handles (`Browser`, `BrowserContext`, `Page`,
//! `Locator`, `HarRecorder`, `TraceRecorder`, etc.).

use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tempfile::TempDir;
use tokio::process::Child;
use tokio::sync::{Mutex, Notify};
use tokio::task::JoinHandle;

mod browser_controls;

use super::channel::{CHANNEL_SESSION, CHANNEL_TARGET, CdpInbox, CdpTransport};
use super::client::{Client, Events};
use super::context_options::ContextRoute;
use super::endpoint::DevToolsEndpoint;
use super::intercept::TabIntercept;
#[cfg(feature = "plugins")]
use super::intercept_types::FetchRouter;
use super::intercept_types::{InterceptScope, InterceptState, normalize_origin, normalize_site};
use super::launch::{LaunchOptions, WorkerOverrides};
use super::proxy_auth::{Credentials, ProxyAuth};
#[cfg(test)]
use super::sync::decode_base64_value;
use super::sync::{Base64Payload, locked};
use super::types::DEFAULT_TIMEOUT;
use super::types::{
    ColorScheme, HELPER_JS, MAX_TEXT_CHARS, PageInfo, PendingDialog, Permission, RELAY_ONLY_SHIM,
    ScreenRect, Scroll, cut, is_navigation_race, plain_path, redact_credentials,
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

/// Fast poll cadence during the initial [`POLL_FAST_WINDOW`] of [`TabCore::poll`].
///
/// Sub-500 ms DOM transitions (modals, SPA renders, hydration) are detected
/// within ~5–10 ms without waiting a full 50 ms tick; longer waits settle onto
/// [`POLL_INTERVAL_STEADY`] so multi-second waits stay light on Chromium.
const POLL_INTERVAL_FAST: Duration = Duration::from_millis(10);

/// Duration of the initial fast-polling phase in [`TabCore::poll`].
const POLL_FAST_WINDOW: Duration = Duration::from_millis(500);

/// Steady-state poll cadence in [`TabCore::poll`] after [`POLL_FAST_WINDOW`].
const POLL_INTERVAL_STEADY: Duration = Duration::from_millis(50);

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

/// Returns `true` when `host` resolves strictly to the local loopback interface.
pub(crate) fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]")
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
    /// Dedicated per-tab direct page `WebSocket` connections keyed by target id,
    /// used for fast `Page.captureScreenshot` without browser-level session
    /// multiplexing.
    pub(super) page_clients: StdMutex<HashMap<String, Arc<Client>>>,
    /// Set once connecting directly to `/devtools/page/{id}` is known to fail
    /// on this endpoint so later screenshots skip the extra handshake.
    pub(super) direct_page_ws_disabled: AtomicBool,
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
    /// Cached browser-level `User-Agent` from `Browser.getVersion`, avoiding a
    /// renderer `Runtime.evaluate("navigator.userAgent")` round trip per tab.
    pub(super) browser_user_agent: StdMutex<Option<String>>,
    /// One-shot cached initial target id set during `start_core` so the
    /// immediate `browser.default_page()` skips a duplicate `Target.getTargets`.
    pub(super) initial_target_id: StdMutex<Option<String>>,
    /// Resolved local Chrome binary path for locally launched browsers, used to
    /// reuse `Browser.getVersion` across launches of the same binary.
    pub(super) binary_path: StdMutex<Option<PathBuf>>,
    /// Whether browser-wide headless stealth (`Emulation.updateScreen` +
    /// `Browser.setPermission`) has already been applied on this browser.
    pub(super) headless_stealth_applied: AtomicBool,
    /// Open JavaScript dialogs observed while dispatching input on a tab, keyed by tab id.
    pub(super) open_dialogs: StdMutex<HashMap<String, PendingDialog>>,
    /// Whether `Target.setAutoAttach` and its `Target.attachedToTarget` listener are running.
    pub(super) auto_attach_started: AtomicBool,
    /// Bootstrap scripts evaluated in newly attached worker targets before resuming.
    pub(super) worker_init_scripts: StdMutex<Vec<String>>,
    /// Emulation overrides applied to newly attached worker targets before resuming.
    pub(super) worker_overrides: StdMutex<Option<WorkerOverrides>>,
    /// Shared browser-wide request interception state (launch, runtime, fallback).
    pub(super) intercept: Arc<InterceptState>,
    /// Shared per-tab `Fetch` hubs when no plugin `NetRouter` owns the tab.
    pub(super) tab_intercepts: StdMutex<HashMap<String, Arc<TabIntercept>>>,
    /// Popup target ids opened while `intercept_new_tabs` was `false`.
    pub(super) opted_out_intercept: StdMutex<HashSet<String>>,
    /// Browser-wide document init scripts (`(id, source)`), replayed on prepared tabs/popups.
    pub(super) user_init_scripts: StdMutex<Vec<(u64, String)>>,
    /// Per-session CDP `Page.addScriptToEvaluateOnNewDocument` identifiers for browser scripts.
    pub(super) init_script_handles: StdMutex<HashMap<u64, Vec<(String, String)>>>,
    /// Monotonic identifier source for browser-wide init scripts.
    pub(super) next_init_script_id: AtomicU64,
    /// Runtime browser-wide WebRTC relay-only shield flag (set by `Browser::shield_webrtc`).
    pub(super) shield_webrtc_runtime: AtomicBool,
    /// Browser-wide `prefers-color-scheme` override, replayed on prepared tabs/popups.
    pub(super) color_scheme: StdMutex<Option<ColorScheme>>,
    /// Targets currently inside `prepare_session` so auto-attach and explicit attaches serialize.
    pub(super) preparing_pages: StdMutex<HashSet<String>>,
    /// Notifies waiters when a target leaves `preparing_pages`.
    pub(super) page_prepare_notify: Arc<Notify>,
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

/// Wraps a JavaScript init script so it runs only on documents matching `host` or its subdomains.
pub(super) fn wrap_site_init_script(host: &str, source: &str) -> String {
    let normalized = normalize_site(host);
    let host_json = serde_json::to_string(&normalized).unwrap_or_else(|_| "\"\"".to_owned());
    format!(
        "(() => {{ const __sb_h = (location.hostname || \"\").toLowerCase(); const __sb_t = {host_json}; if (__sb_h === __sb_t || __sb_h.endsWith(\".\" + __sb_t)) {{\n{source}\n}} }})();"
    )
}

/// Wraps a JavaScript init script so it runs only on documents matching `origin` exactly.
pub(super) fn wrap_origin_init_script(origin: &str, source: &str) -> String {
    let normalized = normalize_origin(origin);
    let origin_json = serde_json::to_string(&normalized).unwrap_or_else(|_| "\"\"".to_owned());
    format!("(() => {{ if (location.origin === {origin_json}) {{\n{source}\n}} }})();")
}

/// Low-level shared browser handle used by tabs, contexts, and internal helpers.
#[derive(Debug, Clone)]
pub(crate) struct BrowserCore {
    inner: Arc<Inner>,
}

/// Whether `HELPER_JS` (and the WebRTC shim) should be evaluated immediately on
/// the current document during session setup or deferred until navigation /
/// first helper-requiring evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HelperInjection {
    /// Register on new documents and evaluate on the current document right away.
    Eager,
    /// Register on new documents only (used for freshly launched `about:blank`
    /// tabs so cold V8 bootstrap is skipped before the caller navigates).
    Deferred,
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
        let initial_scripts: Vec<(u64, String)> = options
            .init_scripts
            .iter()
            .enumerate()
            .map(|(idx, source)| (idx as u64 + 1, source.clone()))
            .collect();
        let next_script_id = initial_scripts.len() as u64 + 1;
        let initial_color_scheme = options.color_scheme;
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
                worker_init_scripts: StdMutex::new(options.worker_init_scripts.clone()),
                worker_overrides: StdMutex::new(options.worker_overrides.clone()),
                intercept: Arc::new(InterceptState::new(
                    options.intercept_rules.clone(),
                    options.fallback_intercept_rules.clone(),
                    options.intercept_new_tabs,
                )),
                tab_intercepts: StdMutex::new(HashMap::new()),
                opted_out_intercept: StdMutex::new(HashSet::new()),
                user_init_scripts: StdMutex::new(initial_scripts),
                init_script_handles: StdMutex::new(HashMap::new()),
                next_init_script_id: AtomicU64::new(next_script_id),
                shield_webrtc_runtime: AtomicBool::new(false),
                color_scheme: StdMutex::new(initial_color_scheme),
                preparing_pages: StdMutex::new(HashSet::new()),
                page_prepare_notify: Arc::new(Notify::new()),
                options,
                sessions: StdMutex::new(HashMap::new()),
                known_pages: StdMutex::new(Vec::new()),
                frame_sessions: StdMutex::new(HashMap::new()),
                page_clients: StdMutex::new(HashMap::new()),
                direct_page_ws_disabled: AtomicBool::new(false),
                attached: AtomicBool::new(false),
                granted_contexts: StdMutex::new(Vec::new()),
                tasks: StdMutex::new(Vec::new()),
                download_dir: StdMutex::new(None),
                context_routes: StdMutex::new(HashMap::new()),
                extension_ids: StdMutex::new(Vec::new()),
                traces: StdMutex::new(HashMap::new()),
                open_dialogs: StdMutex::new(HashMap::new()),
                browser_user_agent: StdMutex::new(None),
                initial_target_id: StdMutex::new(None),
                binary_path: StdMutex::new(None),
                headless_stealth_applied: AtomicBool::new(false),
                auto_attach_started: AtomicBool::new(false),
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

    /// Closes and removes a cached per-tab direct page WebSocket if present.
    pub(crate) async fn close_page_client(&self, id: &str) {
        let client = locked(&self.inner.page_clients).remove(id);
        if let Some(client) = client {
            client.close().await;
        }
    }

    /// Closes and drains all cached per-tab direct page `WebSocket` connections.
    pub(crate) async fn close_all_page_clients(&self) {
        let clients: Vec<_> = locked(&self.inner.page_clients)
            .drain()
            .map(|(_, client)| client)
            .collect();
        for client in clients {
            client.close().await;
        }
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
        locked(&self.inner.page_clients).remove(id);
        locked(&self.inner.known_pages).retain(|seen| seen != id);
        let mut initial = locked(&self.inner.initial_target_id);
        if initial.as_deref() == Some(id) {
            *initial = None;
        }
        drop(initial);
        #[cfg(feature = "plugins")]
        locked(&self.inner.tab_contexts).remove(id);
        locked(&self.inner.opted_out_intercept).remove(id);

        if let Some(session) = removed {
            self.inner.auth.forget(&session);
            for handles in locked(&self.inner.init_script_handles).values_mut() {
                handles.retain(|(seen, _)| seen != &*session);
            }
            if let Some(hub) = locked(&self.inner.tab_intercepts).remove(&*session) {
                hub.shutdown();
            }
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
                if let Some((method, params)) = auth.reply(session, &event.method, &event.params)
                    && let Err(error) = client.send(method, params, Some(session)).await
                {
                    tracing::debug!(%error, method, "proxy auth reply failed");
                }
            }
        });
        locked(&self.inner.tasks).push(task);
    }

    /// Installs proxy authentication across existing and future targets.
    #[cfg(any(feature = "webdriver", test))]
    pub(crate) async fn answer_proxy_in_every_tab(&self) -> Result<(), SeleniumBaseError> {
        self.ensure_proxy_auth();
        for info in self.list_pages().await? {
            if self.inner.auth.claim_target(&info.id) {
                let attached = self
                    .inner
                    .client
                    .send(
                        "Target.attachToTarget",
                        json!({ "targetId": info.id, "flatten": true }),
                        None,
                    )
                    .await?;
                let session = attached["sessionId"]
                    .as_str()
                    .ok_or_else(|| SeleniumBaseError::cdp_driver("attach returned no sessionId"))?;
                Self::enable_proxy_login(&self.inner.client, session).await?;
            }
        }
        self.ensure_target_auto_attach().await
    }

    /// Turns on `Target.setAutoAttach` (idempotently) with `waitForDebuggerOnStart: true`
    /// so new tabs get proxy auth and new workers (`worker` / `shared_worker` /
    /// `service_worker`) get worker emulation overrides and init scripts before resuming.
    pub(crate) async fn ensure_target_auto_attach(&self) -> Result<(), SeleniumBaseError> {
        if self.inner.auto_attach_started.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let client = Arc::clone(&self.inner.client);
        let mut events = client.events();
        let inner = Arc::clone(&self.inner);
        let task = tokio::spawn(async move {
            while let Some(event) = events.next().await {
                if event.method == "Target.attachedToTarget" && event.session_id.is_none() {
                    Self::handle_attached_target(&inner, &event.params).await;
                }
            }
        });
        locked(&self.inner.tasks).push(task);
        if let Err(error) = self
            .inner
            .client
            .send(
                "Target.setAutoAttach",
                json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true }),
                None,
            )
            .await
        {
            self.inner
                .auto_attach_started
                .store(false, Ordering::SeqCst);
            return Err(error);
        }
        Ok(())
    }

    /// Adds a worker bootstrap script and ensures worker auto-attach is active.
    pub(crate) async fn add_worker_init_script(
        &self,
        script: &str,
    ) -> Result<(), SeleniumBaseError> {
        locked(&self.inner.worker_init_scripts).push(script.to_owned());
        self.ensure_target_auto_attach().await
    }

    /// Sets worker emulation overrides and ensures worker auto-attach is active.
    pub(crate) async fn set_worker_overrides(
        &self,
        overrides: WorkerOverrides,
    ) -> Result<(), SeleniumBaseError> {
        *locked(&self.inner.worker_overrides) = Some(overrides);
        self.ensure_target_auto_attach().await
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

    fn wants_auto_prepare_page(inner: &Inner) -> bool {
        if inner.attached.load(Ordering::Relaxed) || inner.options.cdp_url.is_some() {
            return false;
        }
        #[cfg(feature = "plugins")]
        let has_plugins = !inner.options.plugins.is_empty();
        #[cfg(not(feature = "plugins"))]
        let has_plugins = false;
        has_plugins
            || inner.intercept.has_rules_for_new_tab()
            || inner.options.has_base_session_overrides()
            || !locked(&inner.user_init_scripts).is_empty()
            || inner.shield_webrtc_runtime.load(Ordering::Relaxed)
            || locked(&inner.color_scheme).is_some()
    }

    async fn handle_attached_target(inner: &Arc<Inner>, params: &Value) {
        let Some(session) = params["sessionId"].as_str() else {
            return;
        };
        let info = &params["targetInfo"];
        let target_type = info["type"].as_str().unwrap_or("");
        if target_type == "page"
            && let Some(target_id) = info["targetId"].as_str()
        {
            let is_popup = info["openerId"].as_str().is_some();
            if Self::wants_auto_prepare_page(inner) {
                let core = Self {
                    inner: Arc::clone(inner),
                };
                let target = target_id.to_owned();
                let session_owned = session.to_owned();
                let browser_context_id = info["browserContextId"].as_str().map(str::to_owned);
                let waiting = params["waitingForDebugger"].as_bool() == Some(true);
                let include_browser = !is_popup || inner.intercept.new_tabs();
                if is_popup && !include_browser {
                    core.opt_out_intercept(&target);
                }
                tokio::spawn(async move {
                    if let Err(error) = super::tab_ops::prepare_auto_attached_page(
                        &core,
                        &target,
                        &session_owned,
                        include_browser,
                        browser_context_id.as_deref(),
                    )
                    .await
                    {
                        tracing::warn!(
                            target = %target,
                            session = %session_owned,
                            %error,
                            "could not prepare new tab before resuming",
                        );
                    }
                    if waiting
                        && let Err(error) = core
                            .inner
                            .client
                            .send(
                                "Runtime.runIfWaitingForDebugger",
                                json!({}),
                                Some(&session_owned),
                            )
                            .await
                    {
                        tracing::debug!(
                            session = %session_owned,
                            %error,
                            "could not resume waiting debugger target",
                        );
                    }
                });
                return;
            }
            if is_popup && !inner.intercept.new_tabs() {
                locked(&inner.opted_out_intercept).insert(target_id.to_owned());
            }
        }
        #[cfg(any(feature = "webdriver", test))]
        if target_type == "page"
            && inner.auth.has_launch_credentials()
            && info["targetId"]
                .as_str()
                .is_some_and(|target| inner.auth.claim_target(target))
            && let Err(error) = Self::enable_proxy_login(&inner.client, session).await
        {
            tracing::event!(
                name: "cdp.browser.proxy_login.tab",
                tracing::Level::WARN,
                error = %error,
                "a tab's proxy login could not be turned on: {error}",
            );
        }
        if matches!(target_type, "worker" | "shared_worker" | "service_worker") {
            let overrides = locked(&inner.worker_overrides).clone();
            let scripts = locked(&inner.worker_init_scripts).clone();
            Self::apply_worker_scope(&inner.client, session, overrides.as_ref(), &scripts).await;
        }
        if params["waitingForDebugger"].as_bool() == Some(true)
            && let Err(error) = inner
                .client
                .send("Runtime.runIfWaitingForDebugger", json!({}), Some(session))
                .await
        {
            tracing::debug!(session, %error, "could not resume waiting debugger target");
        }
    }

    async fn send_worker_step(client: &Client, session: &str, method: &str, params: Value) {
        let step = tokio::time::timeout(
            Duration::from_secs(5),
            client.send(method, params, Some(session)),
        )
        .await;
        match step {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                tracing::debug!(session, method, %error, "worker scope step failed");
            }
            Err(elapsed) => {
                tracing::debug!(session, method, error = %elapsed, "worker scope step timed out");
            }
        }
    }

    async fn apply_worker_scope(
        client: &Client,
        session: &str,
        overrides: Option<&WorkerOverrides>,
        scripts: &[String],
    ) {
        if let Some(ov) = overrides {
            if ov.user_agent_value().is_some()
                || ov.accept_language_value().is_some()
                || ov.platform_value().is_some()
            {
                let mut params = Map::new();
                if let Some(ua) = ov.user_agent_value() {
                    params.insert("userAgent".to_owned(), Value::String(ua.to_owned()));
                }
                if let Some(lang) = ov.accept_language_value() {
                    params.insert("acceptLanguage".to_owned(), Value::String(lang.to_owned()));
                }
                if let Some(plat) = ov.platform_value() {
                    params.insert("platform".to_owned(), Value::String(plat.to_owned()));
                }
                Self::send_worker_step(
                    client,
                    session,
                    "Emulation.setUserAgentOverride",
                    Value::Object(params),
                )
                .await;
            }
            if let Some(cores) = ov.hardware_concurrency_value() {
                Self::send_worker_step(
                    client,
                    session,
                    "Emulation.setHardwareConcurrencyOverride",
                    json!({ "hardwareConcurrency": cores }),
                )
                .await;
            }
            if let Some(locale) = ov.locale_value() {
                Self::send_worker_step(
                    client,
                    session,
                    "Emulation.setLocaleOverride",
                    json!({ "locale": locale }),
                )
                .await;
            }
            if let Some(tz) = ov.timezone_id_value() {
                Self::send_worker_step(
                    client,
                    session,
                    "Emulation.setTimezoneOverride",
                    json!({ "timezoneId": tz }),
                )
                .await;
            }
        }
        for script in scripts {
            Self::send_worker_step(
                client,
                session,
                "Runtime.evaluate",
                json!({
                    "expression": script,
                    "allowUnsafeEvalBlockedByCSP": true,
                }),
            )
            .await;
        }
    }

    /// Grants permissions without a prompt across all origins in an optional context.
    pub(crate) async fn grant_permissions_in_context(
        &self,
        context_id: Option<&str>,
        permissions: &[Permission],
    ) -> Result<(), SeleniumBaseError> {
        let names: Vec<_> = permissions.iter().map(|p| p.name()).collect();
        let mut params = json!({ "permissions": names });
        if let Some(id) = context_id {
            params["browserContextId"] = json!(id);
        }
        self.execute("Browser.grantPermissions", params).await?;
        self.note_grant(context_id);
        Ok(())
    }

    /// Grants permissions without a prompt to one origin in an optional context.
    pub(crate) async fn grant_permissions_for_in_context(
        &self,
        context_id: Option<&str>,
        origin: &str,
        permissions: &[Permission],
    ) -> Result<(), SeleniumBaseError> {
        let names: Vec<_> = permissions.iter().map(|p| p.name()).collect();
        let mut params = json!({ "permissions": names, "origin": origin });
        if let Some(id) = context_id {
            params["browserContextId"] = json!(id);
        }
        self.execute("Browser.grantPermissions", params).await?;
        self.note_grant(context_id);
        Ok(())
    }

    /// Grants permissions without a prompt across all origins.
    pub(crate) async fn grant_permissions(
        &self,
        permissions: &[Permission],
    ) -> Result<(), SeleniumBaseError> {
        self.grant_permissions_in_context(None, permissions).await
    }

    /// Grants permissions without a prompt to one origin.
    pub(crate) async fn grant_permissions_for(
        &self,
        origin: &str,
        permissions: &[Permission],
    ) -> Result<(), SeleniumBaseError> {
        self.grant_permissions_for_in_context(None, origin, permissions)
            .await
    }

    /// Grants all known permissions across all origins.
    pub(crate) async fn grant_all_permissions(&self) -> Result<(), SeleniumBaseError> {
        self.grant_permissions(&Permission::ALL).await
    }

    /// Resets every permission to default in an optional context.
    pub(crate) async fn reset_permissions_in_context(
        &self,
        context_id: Option<&str>,
    ) -> Result<(), SeleniumBaseError> {
        let params = match context_id {
            Some(id) => json!({ "browserContextId": id }),
            None => json!({}),
        };
        self.execute("Browser.resetPermissions", params).await?;
        Ok(())
    }

    /// Resets every permission to default.
    pub(crate) async fn reset_permissions(&self) -> Result<(), SeleniumBaseError> {
        self.reset_permissions_in_context(None).await
    }

    /// Sets the directory for subsequent downloads in an optional context.
    pub(crate) async fn set_download_dir_in_context(
        &self,
        context_id: Option<&str>,
        dir: &Path,
    ) -> Result<PathBuf, SeleniumBaseError> {
        let absolute = resolve_download_dir(dir).await?;
        let mut params =
            json!({ "behavior": "allow", "downloadPath": absolute, "eventsEnabled": true });
        if let Some(id) = context_id {
            params["browserContextId"] = json!(id);
        }
        self.execute("Browser.setDownloadBehavior", params).await?;
        if context_id.is_none() {
            *locked(&self.inner.download_dir) = Some(absolute.clone());
        }
        Ok(absolute)
    }

    /// Sets the directory for subsequent browser downloads.
    pub(crate) async fn set_download_dir(&self, dir: &Path) -> Result<(), SeleniumBaseError> {
        self.set_download_dir_in_context(None, dir).await?;
        Ok(())
    }

    /// Configures `Browser.setDownloadBehavior` for `dir` and returns its canonical path.
    pub(crate) async fn start_downloads_in(
        &self,
        dir: &Path,
    ) -> Result<PathBuf, SeleniumBaseError> {
        self.set_download_dir_in_context(None, dir).await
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
            if tokio::time::timeout(GRACEFUL_CLOSE, reset).await.is_err() {
                tracing::debug!("Browser.resetPermissions timed out during close");
            }
        }
        if locked(&self.inner.download_dir).take().is_some() {
            let default = self.execute(
                "Browser.setDownloadBehavior",
                json!({ "behavior": "default" }),
            );
            if tokio::time::timeout(GRACEFUL_CLOSE, default).await.is_err() {
                tracing::debug!("Browser.setDownloadBehavior timed out during close");
            }
        }
    }

    /// Enables base page domains, injects helpers, and applies emulation/ad-block/proxy settings.
    ///
    /// With [`HelperInjection::Deferred`] (a freshly launched browser's initial
    /// `about:blank` tab before the caller navigates), `HELPER_JS` is still
    /// registered via `Page.addScriptToEvaluateOnNewDocument` so every
    /// navigation has it immediately, and `eval_in_target_with` injects it on
    /// demand if the caller evaluates directly on `about:blank`, avoiding a
    /// cold V8 bootstrap on the throwaway blank document.
    pub(crate) async fn prepare_base_session(
        &self,
        session: &str,
        injection: HelperInjection,
    ) -> Result<(), SeleniumBaseError> {
        let (commands, blocked) = self.base_session_commands(injection);
        let headless = self.inner.options.is_headless() && self.inner.options.device.is_none();
        let ua_override = self.inner.options.fallback_user_agent_override();

        let base = self.inner.client.send_ordered(commands, Some(session));
        let ua = async {
            if let Some((configured_ua, platform, lang)) = ua_override {
                self.apply_user_agent_override(session, configured_ua, platform, lang, headless)
                    .await
            } else if headless {
                self.apply_user_agent_override(session, None, None, None, headless)
                    .await
            } else {
                Ok(())
            }
        };
        let stealth = async {
            if headless {
                self.apply_headless_stealth(session).await;
            }
            Ok::<(), SeleniumBaseError>(())
        };
        tokio::try_join!(base, ua, stealth)?;

        let init_scripts = locked(&self.inner.user_init_scripts).clone();
        for (id, source) in init_scripts {
            let reply = self
                .inner
                .client
                .send(
                    "Page.addScriptToEvaluateOnNewDocument",
                    json!({ "source": source }),
                    Some(session),
                )
                .await?;
            if let Some(identifier) = reply["identifier"].as_str().filter(|id| !id.is_empty()) {
                locked(&self.inner.init_script_handles)
                    .entry(id)
                    .or_default()
                    .push((session.to_owned(), identifier.to_owned()));
            }
        }

        #[cfg(feature = "plugins")]
        if !blocked.is_empty() {
            let known: Vec<&str> = blocked.iter().map(String::as_str).collect();
            self.inner.plugin_blocked.seed(session, &known);
        }
        #[cfg(not(feature = "plugins"))]
        let _ = blocked;
        Ok(())
    }

    fn base_session_commands(
        &self,
        injection: HelperInjection,
    ) -> (Vec<(&'static str, Value)>, Vec<String>) {
        let eager = injection == HelperInjection::Eager;
        let mut commands = Vec::with_capacity(8);
        commands.push(("Page.enable", json!({})));
        commands.push((
            "Emulation.setFocusEmulationEnabled",
            json!({ "enabled": true }),
        ));
        commands.push((
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": HELPER_JS }),
        ));
        if eager {
            commands.push(("Runtime.evaluate", json!({ "expression": HELPER_JS })));
        }
        if self.inner.options.shield_webrtc
            || self.inner.shield_webrtc_runtime.load(Ordering::Relaxed)
        {
            commands.push((
                "Page.addScriptToEvaluateOnNewDocument",
                json!({ "source": RELAY_ONLY_SHIM }),
            ));
            if eager {
                commands.push(("Runtime.evaluate", json!({ "expression": RELAY_ONLY_SHIM })));
            }
        }
        commands.extend(self.inner.options.device_emulation_commands());
        if let Some(lang) = self.inner.options.lang() {
            commands.push(("Emulation.setLocaleOverride", json!({ "locale": lang })));
        }
        if let Some(scheme) = *locked(&self.inner.color_scheme) {
            commands.push((
                "Emulation.setEmulatedMedia",
                json!({
                    "features": [{ "name": "prefers-color-scheme", "value": scheme.media_value() }]
                }),
            ));
        }
        if let Some(tz) = self.inner.options.timezone() {
            commands.push(("Emulation.setTimezoneOverride", json!({ "timezoneId": tz })));
        }
        if let Some((lat, lon, accuracy)) = self.inner.options.geolocation() {
            let accuracy = accuracy.unwrap_or(100.0);
            commands.push((
                "Emulation.setGeolocationOverride",
                json!({ "latitude": lat, "longitude": lon, "accuracy": accuracy }),
            ));
        }
        let mut blocked = Vec::new();
        if self.inner.options.disables_csp() {
            commands.push(("Page.setBypassCSP", json!({ "enabled": true })));
        }
        if self.inner.options.ad_block {
            commands.push(("Network.enable", json!({})));
            add_blocked(&mut blocked, &json!({ "urls": AD_BLOCK_PATTERNS }));
            commands.push(("Network.setBlockedURLs", json!({ "urls": blocked })));
        }
        if self.inner.auth.has_launch_credentials() {
            commands.push((
                "Fetch.enable",
                json!({ "handleAuthRequests": true, "patterns": [{ "urlPattern": "*" }] }),
            ));
        }
        (commands, blocked)
    }

    async fn resolve_browser_user_agent(&self, session: &str) -> String {
        if let Some(cached) = locked(&self.inner.browser_user_agent).clone() {
            return cached;
        }
        let local_binary = (!self.inner.attached.load(Ordering::Relaxed))
            .then(|| locked(&self.inner.binary_path).clone())
            .flatten();
        let binary_key = match local_binary.as_deref() {
            Some(path) => binary_ua_key(path).await,
            None => None,
        };
        if let Some(key) = binary_key.as_ref()
            && let Some(cached) = locked(binary_ua_cache()).get(key).cloned()
        {
            *locked(&self.inner.browser_user_agent) = Some(cached.clone());
            return cached;
        }
        if let Ok(ver) = self.execute("Browser.getVersion", json!({})).await
            && let Some(ua) = ver.get("userAgent").and_then(Value::as_str)
            && !ua.is_empty()
        {
            let owned = ua.to_owned();
            *locked(&self.inner.browser_user_agent) = Some(owned.clone());
            if let Some(key) = binary_key {
                store_binary_user_agent(key, &owned);
            }
            return owned;
        }
        match self
            .inner
            .client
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
        }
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
            None => self.resolve_browser_user_agent(session).await,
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
        if self.inner.headless_stealth_applied.load(Ordering::Relaxed) {
            return;
        }
        let display = async {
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
            if screen_updated {
                self.inner
                    .headless_stealth_applied
                    .store(true, Ordering::Relaxed);
            } else if let Err(error) = self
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
                .await
            {
                tracing::debug!(%error, "fallback device metrics override failed");
            }
        };
        let permission = async {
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
        };
        tokio::join!(display, permission);
    }
}

/// Resolves and creates the downloads directory, caching the canonical path for
/// the default `./downloaded_files` folder per working directory to avoid
/// repeated `create_dir_all` + `canonicalize` blocking-pool hops on launch.
async fn resolve_download_dir(dir: &Path) -> Result<PathBuf, SeleniumBaseError> {
    if dir == Path::new(DEFAULT_DOWNLOAD_DIR)
        && let Ok(cwd) = std::env::current_dir()
    {
        static DEFAULT_DIR_CACHE: OnceLock<StdMutex<Option<(PathBuf, PathBuf)>>> = OnceLock::new();
        let cache = DEFAULT_DIR_CACHE.get_or_init(|| StdMutex::new(None));
        let cached = locked(cache).clone();
        if let Some((cached_cwd, cached_abs)) = cached
            && cached_cwd == cwd
            && matches!(tokio::fs::try_exists(&cached_abs).await, Ok(true))
        {
            return Ok(cached_abs);
        }
        tokio::fs::create_dir_all(dir).await?;
        let absolute = plain_path(tokio::fs::canonicalize(dir).await?);
        *locked(cache) = Some((cwd, absolute.clone()));
        return Ok(absolute);
    }
    tokio::fs::create_dir_all(dir).await?;
    Ok(plain_path(tokio::fs::canonicalize(dir).await?))
}

type BinaryUaKey = (PathBuf, u64, Option<SystemTime>);

fn binary_ua_cache() -> &'static StdMutex<HashMap<BinaryUaKey, String>> {
    static CACHE: OnceLock<StdMutex<HashMap<BinaryUaKey, String>>> = OnceLock::new();
    CACHE.get_or_init(|| StdMutex::new(HashMap::new()))
}

async fn binary_ua_key(path: &Path) -> Option<BinaryUaKey> {
    match tokio::fs::metadata(path).await {
        Ok(meta) => Some((path.to_path_buf(), meta.len(), meta.modified().ok())),
        Err(error) => {
            tracing::debug!(%error, path = %path.display(), "could not stat Chrome binary for UA cache");
            None
        }
    }
}

fn store_binary_user_agent(key: BinaryUaKey, user_agent: &str) {
    let mut cache = locked(binary_ua_cache());
    if cache.len() >= 16 {
        cache.clear();
    }
    cache.insert(key, user_agent.to_owned());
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

include!("tab_core.rs");
