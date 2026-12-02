//! The [`Browser`]: a Chrome process, its tabs, and browser-wide settings.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use serde_json::{Map, Value, json};
use tempfile::TempDir;
use tokio::process::Child;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use super::channel::{CHANNEL_SESSION, CHANNEL_TARGET, CdpInbox, CdpTransport};
use super::client::{Client, Events};
use super::launch::{LaunchOptions, launch};
use super::page::{DEFAULT_TIMEOUT, Page};
use super::proxy_auth::{Credentials, ProxyAuth};
use super::sync::locked;
use super::types::{PageInfo, Permission};
use crate::browser::options::{LaunchSwitch, PacUrl};
use crate::browser::virtual_display::XvfbProcess;
use crate::common::orphan_guard::OrphanGuard;

use crate::error::{ErrorKind, SeleniumBaseError};

/// How long to wait for `Browser.close` to end the process before killing it.
const GRACEFUL_CLOSE: Duration = Duration::from_secs(3);

/// Where the DevTools endpoint of a browser this process launched listens.
const LOCAL_HOST: &str = "127.0.0.1";

/// The DevTools address a browser over a caller's channel reports: it has
/// none, so the address names a host that never resolves.
const CHANNEL_WS_URL: &str = "ws://channel.invalid/devtools/page/channel";

/// The DevTools address a mocked browser reports.
#[cfg(any(test, feature = "test-util"))]
const MOCK_WS_URL: &str = "ws://mock.invalid/devtools/browser/mock";

/// Where downloads are expected until [`Browser::set_download_dir`] says
/// otherwise: the folder SeleniumBase's CDP Mode uses, in the working directory.
pub(super) const DEFAULT_DOWNLOAD_DIR: &str = crate::browser::downloads::DOWNLOADS_DIR;

/// `host:port` for a URL, with an IPv6 address in the brackets a URL needs.
fn devtools_authority(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

#[cfg(test)]
mod host_tests {
    use super::*;
    use crate::sb_cdp::mock::MockCtrl;

    fn attached_to(host: &str, port: u16) -> Browser {
        Browser::from_parts(
            Arc::new(Client::mocked(MockCtrl::new())),
            None,
            None,
            None,
            (host.to_owned(), port),
            format!("ws://{host}:{port}/devtools/browser/x"),
            LaunchOptions::default(),
        )
    }

    #[test]
    fn a_browser_attached_on_another_machine_reports_that_machine() {
        let browser = attached_to("10.0.0.5", 9222);

        assert_eq!(browser.debugging_host(), "10.0.0.5");
        assert_eq!(browser.debugging_port(), 9222);
        assert_eq!(browser.devtools_port(), 9222);
        assert_eq!(browser.http_url(), "http://10.0.0.5:9222");
    }

    #[test]
    fn an_ipv6_host_is_bracketed_in_the_url() {
        assert_eq!(devtools_authority("::1", 9222), "[::1]:9222");
        assert_eq!(devtools_authority("[::1]", 9222), "[::1]:9222");
        assert_eq!(devtools_authority("localhost", 9222), "localhost:9222");
        assert_eq!(attached_to("::1", 9222).http_url(), "http://[::1]:9222");
    }

    #[test]
    fn the_devtools_endpoint_names_the_browsers_own_addresses() {
        let endpoint = attached_to("127.0.0.1", 9333).devtools_endpoint();

        assert_eq!(endpoint.http_url(), "http://127.0.0.1:9333");
        assert_eq!(
            endpoint.websocket_url(),
            "ws://127.0.0.1:9333/devtools/browser/x"
        );
        assert_eq!(
            endpoint.chrome_devtools_mcp_args()[2],
            "--browserUrl=http://127.0.0.1:9333"
        );
    }

    #[test]
    fn a_mocked_browser_is_local() {
        let (browser, _mock) = Browser::new_mocked();

        assert_eq!(browser.debugging_host(), LOCAL_HOST);
    }
}

/// Hosts blocked by [`LaunchOptionsBuilder::ad_block`](super::LaunchOptionsBuilder::ad_block).
///
/// Deliberately short: well-known advertising and tracking endpoints only.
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

/// Adds the `urls` of a `Network.setBlockedURLs` command to `blocked`, each
/// pattern once and in the order it first arrived.
fn add_blocked(blocked: &mut Vec<String>, params: &Value) {
    let listed = params.get("urls").and_then(Value::as_array);
    for url in listed.into_iter().flatten().filter_map(Value::as_str) {
        if !blocked.iter().any(|seen| seen == url) {
            blocked.push(url.to_owned());
        }
    }
}

#[cfg(test)]
mod blocked_tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn blocklists_add_up_without_repeats() {
        let mut blocked = Vec::new();
        add_blocked(&mut blocked, &json!({ "urls": ["a", "b"] }));
        add_blocked(&mut blocked, &json!({ "urls": ["b", "c", 3] }));
        add_blocked(&mut blocked, &json!({}));
        assert_eq!(blocked, ["a", "b", "c"]);
    }
}

/// Where a new tab opens when it is not in the default context.
#[derive(Debug, Clone, Copy)]
pub(super) struct ContextTarget<'a> {
    pub(super) id: &'a str,
    /// The password of the proxy the context routes through, if it has one.
    pub(super) credentials: Option<&'a Credentials>,
}

/// A Chrome browser driven over the DevTools Protocol, with no WebDriver.
///
/// A `Browser` owns the process and is cheap to clone; every clone refers to
/// the same browser. Open tabs are [`Page`]s. The process is stopped by
/// [`close`](Self::close), or killed when the last clone is dropped.
///
/// # Examples
///
/// ```no_run
/// use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions};
///
/// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
/// let browser = Browser::launch(LaunchOptions::builder().headless(true).build()?).await?;
/// let page = browser.default_page().await?;
/// page.goto("https://seleniumbase.io/simple/login").await?;
/// page.locator("#username").fill("demo_user").await?;
/// page.locator("#log-in").click().await?;
/// browser.close().await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct Browser {
    inner: Arc<Inner>,
}

#[derive(Debug)]
pub(crate) struct Inner {
    pub(crate) client: Arc<Client>,
    process: Mutex<Option<Child>>,
    _profile: Option<TempDir>,
    /// The virtual screen the window is on, kept until the browser is dropped.
    display: StdMutex<Option<XvfbProcess>>,

    /// Ends the launched browser if this program ends without closing it.
    _guard: Option<OrphanGuard>,
    /// The machine the DevTools endpoint is on: this one for a launched
    /// browser, the given one for a browser attached with `connect`.
    host: String,
    port: u16,
    ws_url: String,
    pub(crate) options: LaunchOptions,
    /// Tab id to the protocol session attached to it.
    sessions: StdMutex<HashMap<String, Arc<str>>>,
    /// Tab ids in opening / discovery order, kept stable when Chrome reorders `Target.getTargets`.
    known_pages: StdMutex<Vec<String>>,
    /// Out-of-process frame id to the protocol session attached to it, for
    /// the frames a locator entered (a frame's id is its target's id).
    frame_sessions: StdMutex<HashMap<String, Arc<str>>>,

    /// Whether this handle only attached to a browser it did not start (the
    /// host app's, for `connect` and `cdp_url`): closing it detaches and
    /// restores instead of ending the process.
    attached: AtomicBool,
    /// The browser contexts this handle granted permissions in (`None` is the
    /// default context), which closing an attached browser resets.
    granted_contexts: StdMutex<Vec<Option<String>>>,

    tasks: StdMutex<Vec<JoinHandle<()>>>,
    /// Who answers which proxy's password prompts.
    pub(super) auth: Arc<ProxyAuth>,
    /// The folder the browser was last told to save downloads in.
    download_dir: StdMutex<Option<PathBuf>>,
    /// The proxy of every context created with its own, by context id, so a
    /// handoff to plain HTTP can follow the route a tab's traffic takes.
    pub(super) context_routes: StdMutex<HashMap<String, super::context::ContextRoute>>,
    /// The ids Chrome gave the extensions the launch loaded, in load order.
    extension_ids: StdMutex<Vec<String>>,
    /// The traces being recorded, by tab id (see `Page::start_trace`): what a
    /// `Locator` action looks up to know whether to note itself. Empty, and so
    /// free of cost, when no trace runs.
    pub(super) traces: StdMutex<HashMap<String, Arc<super::trace::TraceState>>>,
    /// Open JavaScript dialogs (`alert`, `confirm`, `prompt`) observed while
    /// dispatching input on a tab, keyed by tab id.
    pub(super) open_dialogs: StdMutex<HashMap<String, super::input::PendingDialog>>,
    /// The blocklist of each tab session, which the library's ad-block list and
    /// the plugins' raw `Network.setBlockedURLs` commands all add to.
    #[cfg(feature = "plugins")]
    pub(super) plugin_blocked: super::plugin_hooks::BlockedUrls,
    /// Whether the plugins' `on_close` is still owed: set when the browser is
    /// handed out, cleared when `close` or the last drop runs the hooks. A
    /// launch attempt that fails is never set, so a retry does not find its
    /// plugins already told the browser closed.
    #[cfg(feature = "plugins")]
    plugins_open: AtomicBool,
    /// The browser context each tab was opened in, by tab id, for the tabs
    /// opened in a context of their own: what a plugin's `PageHandle::context`
    /// answers.
    #[cfg(feature = "plugins")]
    tab_contexts: StdMutex<HashMap<String, String>>,
    /// The extensions the launch loaded, as (id, folder), in load order: what a
    /// plugin's `BrowserHandle::extensions` answers.
    #[cfg(feature = "plugins")]
    loaded_extensions: StdMutex<Vec<(String, PathBuf)>>,
    /// The network router of each tab session, started when the plugins
    /// declare network interest (see `plugin_network`).
    #[cfg(feature = "plugins")]
    pub(super) routers: StdMutex<HashMap<String, Arc<super::plugin_network::NetRouter>>>,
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
    /// Runs the plugins' `on_close` on the current runtime when the last handle
    /// goes without [`Browser::close`]. A drop cannot wait, so the hooks run
    /// after it, while the process is being killed.
    /// The browser no longer answers then, so `before_close` runs only in
    /// [`Browser::close`].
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

impl Browser {
    /// Launches a browser.
    ///
    /// A failed launch is retried once, because Chrome occasionally loses a
    /// race with a leftover profile lock on the first attempt.
    ///
    /// With plugins (feature `plugins`), the set is checked and each plugin's
    /// `before_launch` may change the start-up settings first; `on_browser`
    /// runs once the browser answers, and the first tab gets the plugins'
    /// packages and `on_page_created`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::BrowserLaunch`] when no browser can be
    /// started, or [`ErrorKind::CdpDriver`] when it starts but cannot
    /// be controlled. A plugin that refuses, or whose hook fails, stops the
    /// launch with [`ErrorKind::Plugin`], and the launch is not
    /// retried.
    pub async fn launch(options: LaunchOptions) -> Result<Self, SeleniumBaseError> {
        if let Some(address) = options.cdp_url().map(str::to_owned) {
            // The browser is the app's, so attaching prepares none of its
            // windows. A window is prepared when the automation opens it
            // (`new_page`) or picks it (`default_page`, `page`, `select_page`).
            return Self::attach_endpoint(&address, options).await;
        }
        #[cfg(feature = "plugins")]
        let options = super::plugin_hooks::before_launch(options).await?;
        let launched = Self::launch_retrying(&options).await;
        #[cfg(feature = "plugins")]
        Self::settle_plugins(&launched, &options.plugins).await;
        launched
    }

    /// Launches, retrying once when the browser itself failed.
    async fn launch_retrying(options: &LaunchOptions) -> Result<Self, SeleniumBaseError> {
        let mut attempt = 0_u8;
        loop {
            attempt += 1;
            match Self::launch_once(options).await {
                Ok(browser) => return Ok(browser),
                // A plugin that refused would refuse again, and its hooks may
                // already have acted: only a browser that failed is retried.
                Err(error) if attempt < 2 && !matches!(error.kind(), ErrorKind::Plugin { .. }) => {
                    tracing::event!(
                        name: "cdp.browser.launch.retry",
                        tracing::Level::WARN,
                        attempt,
                        error = %error,
                        "launch attempt {{attempt}} failed, retrying: {{error}}",
                    );
                }
                Err(error) => return Err(error),
            }
        }
    }

    async fn launch_once(options: &LaunchOptions) -> Result<Self, SeleniumBaseError> {
        let launched = launch(options).await?;
        let client = Arc::new(Client::connect(&launched.ws_url).await?);
        let browser = Self::from_parts(
            client,
            Some(launched.child),
            launched.profile,
            Some(launched.guard),
            (LOCAL_HOST.to_owned(), launched.port),
            launched.ws_url,
            options.clone(),
        );
        *locked(&browser.inner.display) = launched.display;

        browser.start().await?;
        Ok(browser)
    }

    /// Ends a launch for its plugins: a browser that is handed out owes them
    /// `on_close` when it closes, and a launch that failed after
    /// `before_launch` runs it now, once.
    #[cfg(feature = "plugins")]
    async fn settle_plugins(
        launched: &Result<Self, SeleniumBaseError>,
        plugins: &seleniumbase_rs_plugin::PluginSet,
    ) {
        match launched {
            Ok(browser) => browser.inner.plugins_open.store(true, Ordering::SeqCst),
            Err(_) => super::plugin_hooks::on_close(plugins).await,
        }
    }

    /// What a launch does once the browser answers: proxy passwords, the
    /// extensions, the plugins' `on_browser`, the first tab and the start URL.
    async fn start(&self) -> Result<(), SeleniumBaseError> {
        if self.inner.auth.has_launch_credentials() {
            self.ensure_proxy_auth();
        }
        for dir in &self.inner.options.extensions {
            let loaded = self
                .execute(
                    "Extensions.loadUnpacked",
                    json!({ "path": dir.to_string_lossy() }),
                )
                .await
                .map_err(|error| {
                    SeleniumBaseError::invalid_config(format!(
                        "the extension in {} could not be loaded: {error}",
                        dir.display()
                    ))
                })?;
            // Chrome names the extension it loaded; the id is what tells the
            // extensions of a launch apart.
            if let Some(id) = loaded["id"].as_str() {
                locked(&self.inner.extension_ids).push(id.to_owned());
                #[cfg(feature = "plugins")]
                locked(&self.inner.loaded_extensions).push((id.to_owned(), dir.clone()));
            }
        }
        #[cfg(feature = "plugins")]
        super::plugin_hooks::on_browser(&self.inner.options.plugins, self).await?;
        #[cfg(feature = "plugins")]
        self.forward_protocol_events();
        // Downloads go to ./downloaded_files until a folder is chosen, as in
        // SeleniumBase; done before the first page loads, which may be a file.
        let page = self.default_page().await?;
        self.use_default_download_dir(Path::new(DEFAULT_DOWNLOAD_DIR))
            .await;
        if let Some(url) = &self.inner.options.url {
            page.goto(url).await?;
        }
        Ok(())
    }

    /// Attaches to a browser that is already running with remote debugging on.
    ///
    /// For example one started with `--remote-debugging-port=9222`. The
    /// browser keeps running after [`close`](Self::close).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if the endpoint cannot be
    /// reached or does not describe a DevTools browser.
    pub async fn connect(host: &str, port: u16) -> Result<Self, SeleniumBaseError> {
        Self::attach(host, port, LaunchOptions::default()).await
    }

    /// Attaches to a running browser, as [`connect`](Self::connect) does, and
    /// runs these plugins' hooks (feature `plugins`).
    ///
    /// The set is checked as attaching (a `LAUNCH_ONLY` plugin refuses) and
    /// against the browser's headless state, read from its user agent; then
    /// `on_browser` runs, and every tab the library attaches to gets the
    /// plugins' packages and `on_page_created`. Nothing is launched, so
    /// `before_launch` does not run.
    ///
    /// # Errors
    ///
    /// What [`connect`](Self::connect) returns, and
    /// [`ErrorKind::Plugin`] when a plugin refuses or `on_browser`
    /// fails.
    #[cfg(feature = "plugins")]
    pub async fn connect_with_plugins(
        host: &str,
        port: u16,
        plugins: seleniumbase_rs_plugin::PluginSet,
    ) -> Result<Self, SeleniumBaseError> {
        Self::attach(
            host,
            port,
            LaunchOptions::builder().plugins(plugins).build()?,
        )
        .await
    }

    async fn attach(
        host: &str,
        port: u16,
        options: LaunchOptions,
    ) -> Result<Self, SeleniumBaseError> {
        Self::attach_endpoint(
            &format!("http://{}", devtools_authority(host, port)),
            options,
        )
        .await
    }

    /// The common attachment path for host/port, HTTP and WebSocket clients.
    async fn attach_endpoint(
        address: &str,
        options: LaunchOptions,
    ) -> Result<Self, SeleniumBaseError> {
        let (endpoint, version) =
            super::endpoint::resolve(address, options.startup_timeout).await?;
        let http = url::Url::parse(endpoint.http_url())
            .map_err(|_error| SeleniumBaseError::cdp_driver("invalid resolved DevTools address"))?;
        let host = http
            .host_str()
            .ok_or_else(|| SeleniumBaseError::cdp_driver("missing DevTools host"))?;
        let port = http
            .port_or_known_default()
            .ok_or_else(|| SeleniumBaseError::cdp_driver("missing DevTools port"))?;
        let ws_url = endpoint.websocket_url().to_owned();
        let client = Arc::new(Client::connect(&ws_url).await.map_err(|_error| {
            SeleniumBaseError::cdp_driver("cannot connect to debugger WebSocket")
        })?);
        #[cfg(feature = "plugins")]
        let version = if version.get("User-Agent").is_none() {
            let actual = client.send("Browser.getVersion", json!({}), None).await?;
            json!({ "User-Agent": actual["userAgent"] })
        } else {
            version
        };
        #[cfg(not(feature = "plugins"))]
        let _ = version;
        // Each attach is a launch of its own for the plugins: a set shared by
        // several browsers gets fresh instances of the per-launch ones.
        #[cfg(feature = "plugins")]
        let options = {
            let mut options = options;
            options.plugins = super::plugin_hooks::for_attach(&options.plugins, &version)?;
            options
        };
        let browser = Self::from_parts(
            client,
            None,
            None,
            None,
            (host.to_owned(), port),
            ws_url,
            options,
        );
        browser.inner.attached.store(true, Ordering::SeqCst);
        #[cfg(feature = "plugins")]
        super::plugin_hooks::on_browser(&browser.inner.options.plugins, &browser).await?;
        #[cfg(feature = "plugins")]
        browser.inner.plugins_open.store(true, Ordering::SeqCst);
        #[cfg(feature = "plugins")]
        browser.forward_protocol_events();

        Ok(browser)
    }

    /// Attaches to a browser another program launched, such as the one a
    /// chromedriver session drives, and answers its proxy's password prompts
    /// with `credentials` in every tab: the ones it has and the ones it opens
    /// later. Nothing else about the tabs is changed. This is what lets a
    /// WebDriver session log in to a proxy (`browser::proxy_auth`).
    ///
    /// The browser keeps running after [`close`](Self::close).
    #[cfg(feature = "webdriver")]
    pub(crate) async fn connect_answering_proxy(
        host: &str,
        port: u16,
        credentials: Credentials,
    ) -> Result<Self, SeleniumBaseError> {
        Self::attach(host, port, LaunchOptions::default())
            .await?
            .answering_proxy(credentials)
            .await
    }

    /// Makes this browser answer its proxy's prompts with `credentials`.
    #[cfg(any(feature = "webdriver", test))]
    async fn answering_proxy(
        mut self,
        credentials: Credentials,
    ) -> Result<Self, SeleniumBaseError> {
        // The handle was just made, so nothing else holds the browser yet.
        let inner = Arc::get_mut(&mut self.inner).ok_or_else(|| {
            SeleniumBaseError::cdp_driver("the browser was shared before its proxy login was set")
        })?;
        inner.auth = Arc::new(ProxyAuth::new(Some(credentials)));
        self.answer_proxy_in_every_tab().await?;
        Ok(self)
    }

    /// Drives a page over a DevTools channel the caller carries, such as the
    /// in-process one of a webview an app embeds; see [`CdpTransport`].
    ///
    /// Commands leave through `transport`; the browser's answers and events
    /// must be given to the returned [`CdpInbox`]. Nothing is sent until the
    /// browser is used, so wire the inbox first. The channel is page-scoped:
    /// [`default_page`](Self::default_page) is its page, prepared the way the
    /// library prepares every tab it drives, and its commands go out with no
    /// `sessionId`. [`execute`](Self::execute) also reaches that page's agent.
    ///
    /// Such a browser opens no tabs and no browser contexts (those need the
    /// browser target), has no DevTools endpoint (the port is `0`), and
    /// [`close`](Self::close) only ends the channel: the page is the app's,
    /// and what was set in it stays.
    ///
    /// # Examples
    ///
    /// A transport that hands every command to a task standing in for the
    /// embedder's channel (CEF's DevTools message observer, WebView2's
    /// completion handlers), which answers through the inbox:
    ///
    /// ```
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// use seleniumbase_rs::sb_cdp::{Browser, CdpRequest, TransportError};
    /// use serde_json::json;
    /// use tokio::sync::mpsc;
    ///
    /// let (outgoing, mut agent) = mpsc::unbounded_channel::<CdpRequest>();
    /// let (browser, inbox) =
    ///     Browser::over_channel(move |request: CdpRequest| -> Result<(), TransportError> {
    ///         outgoing.send(request).map_err(|_| "the webview is gone".into())
    ///     });
    /// tokio::spawn(async move {
    ///     while let Some(request) = agent.recv().await {
    ///         // A real channel hands `request.to_json()` to the browser and
    ///         // gives what comes back to `inbox.deliver` or `inbox.respond`.
    ///         inbox.respond(request.id, Ok(json!({ "result": { "value": 2 } })));
    ///     }
    /// });
    ///
    /// let answer = browser
    ///     .execute("Runtime.evaluate", json!({ "expression": "1 + 1" }))
    ///     .await?;
    /// assert_eq!(answer["result"]["value"], 2);
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// [`CdpTransport`]: super::CdpTransport
    /// [`CdpInbox`]: super::CdpInbox
    #[must_use]
    pub fn over_channel(transport: impl CdpTransport) -> (Self, CdpInbox) {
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
        // The page is the app's: closing gives it back instead of ending it.
        browser.inner.attached.store(true, Ordering::SeqCst);
        (browser, inbox)
    }

    /// Creates a browser that talks to a scripted mock instead of Chrome.
    ///
    /// For testing code that drives pages. The returned [`MockCtrl`] scripts
    /// the browser's answers and records what it was asked.
    ///
    /// [`MockCtrl`]: super::MockCtrl
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn new_mocked() -> (Self, super::mock::MockCtrl) {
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

    /// Runs the steps of [`launch`](Self::launch) against `mock` instead of
    /// Chrome.
    ///
    /// No process starts, but everything after it happens as in a real launch:
    /// the plugins are checked and their hooks run (feature `plugins`), the
    /// extensions are loaded, and the first tab is prepared and opened at the
    /// start URL. Script `mock` first for the answers the launch needs.
    ///
    /// # Errors
    ///
    /// What [`launch`](Self::launch) returns for the same steps, such as
    /// [`ErrorKind::Plugin`] when a plugin refuses or a hook fails.
    #[cfg(any(test, feature = "test-util"))]
    pub async fn launch_mocked(
        options: LaunchOptions,
        mock: &super::mock::MockCtrl,
    ) -> Result<Self, SeleniumBaseError> {
        #[cfg(feature = "plugins")]
        let options = super::plugin_hooks::before_launch(options).await?;
        #[cfg(feature = "plugins")]
        let plugins = options.plugins.clone();
        let browser = Self::from_parts(
            Arc::new(Client::mocked(mock.clone())),
            None,
            None,
            None,
            (LOCAL_HOST.to_owned(), 0),
            MOCK_WS_URL.to_owned(),
            options,
        );
        let launched = browser.start().await.map(|()| browser);
        #[cfg(feature = "plugins")]
        Self::settle_plugins(&launched, &plugins).await;
        launched
    }

    fn from_parts(
        client: Arc<Client>,
        process: Option<Child>,
        profile: Option<TempDir>,
        guard: Option<OrphanGuard>,
        (host, port): (String, u16),
        ws_url: String,
        options: LaunchOptions,
    ) -> Self {
        let launch_credentials = options
            .proxy()
            .and_then(super::launch::Proxy::credentials)
            .map(|(user, pass)| (user.to_owned(), pass.to_owned()));
        // A PAC file that asks for a login is answered as a proxy that does.
        let launch_credentials = launch_credentials.or_else(|| {
            options
                .proxy_pac_url
                .as_ref()
                .and_then(PacUrl::credentials)
                .map(|(user, pass)| (user.to_owned(), pass.to_owned()))
        });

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

    pub(crate) fn inner(&self) -> &Inner {
        &self.inner
    }

    /// The port the browser's DevTools endpoint listens on.
    #[must_use]
    pub fn debugging_port(&self) -> u16 {
        self.inner.port
    }

    /// Alias for [`debugging_port`](Self::debugging_port): the DevTools HTTP/WebSocket port.
    #[must_use]
    pub fn devtools_port(&self) -> u16 {
        self.debugging_port()
    }

    /// The machine the DevTools endpoint is on: `127.0.0.1` for a browser this
    /// handle launched, and the host given to [`connect`](Self::connect) for one
    /// that was attached.
    #[must_use]
    pub fn debugging_host(&self) -> &str {
        &self.inner.host
    }

    /// The HTTP address of the DevTools endpoint, such as `http://127.0.0.1:9222`.
    ///
    /// For a browser attached with [`connect`](Self::connect) the host is the
    /// one that was given, not `127.0.0.1`.
    #[must_use]
    pub fn http_url(&self) -> String {
        format!(
            "http://{}",
            devtools_authority(&self.inner.host, self.inner.port)
        )
    }

    /// The browser-level DevTools WebSocket address.
    #[must_use]
    pub fn websocket_url(&self) -> &str {
        &self.inner.ws_url
    }

    /// The ids Chrome gave the unpacked extensions this launch loaded
    /// ([`LaunchOptionsBuilder::extension`](super::LaunchOptionsBuilder::extension),
    /// or a plugin's `LaunchSettings::extensions`), in the order they were
    /// loaded.
    ///
    /// Empty for a browser attached with [`connect`](Self::connect), which
    /// loads none, and for an extension Chrome loaded without naming it.
    #[must_use]
    pub fn extension_ids(&self) -> Vec<String> {
        locked(&self.inner.extension_ids).clone()
    }

    /// The DevTools endpoint, with the configs other clients (Google's
    /// `chrome-devtools-mcp`, Microsoft's Playwright MCP) need to attach to
    /// this browser while this handle drives it.
    #[must_use]
    pub fn devtools_endpoint(&self) -> super::DevToolsEndpoint {
        super::DevToolsEndpoint::new(self.http_url(), self.websocket_url())
    }

    /// Who answers this browser's proxy password prompts.
    pub(super) fn proxy_auth(&self) -> &ProxyAuth {
        &self.inner.auth
    }

    /// Whether the connection to the browser is still open.
    ///
    /// Turns `false` once the browser exits or the connection drops.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.inner.client.is_open()
    }

    /// Subscribes to protocol events from every tab.
    #[must_use]
    pub fn events(&self) -> Events {
        self.inner.client.events()
    }

    /// Sends a raw protocol command to the browser itself.
    ///
    /// An escape hatch for commands this API does not wrap. Use
    /// [`Page::execute`] to address a tab.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if the browser rejects it.
    pub async fn execute(&self, method: &str, params: Value) -> Result<Value, SeleniumBaseError> {
        self.inner.client.send(method, params, None).await
    }

    // ------------------------------------------------------------------
    // Pages
    // ------------------------------------------------------------------

    /// Lists the open tabs without attaching to them.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if the browser cannot be queried.
    pub async fn list_pages(&self) -> Result<Vec<PageInfo>, SeleniumBaseError> {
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

    fn note_page(&self, id: &str) {
        let mut known = locked(&self.inner.known_pages);
        if !known.iter().any(|seen| seen == id) {
            known.push(id.to_owned());
        }
    }

    fn order_pages(&self, pages: Vec<PageInfo>) -> Vec<PageInfo> {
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

    /// Returns a handle to every open tab, attaching to and preparing each.
    ///
    /// On a browser that belongs to an app, this reaches all of the app's
    /// windows; [`select_page`](Self::select_page) picks one instead.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if the browser cannot be queried
    /// or a tab cannot be attached to.
    pub async fn pages(&self) -> Result<Vec<Page>, SeleniumBaseError> {
        let infos = self.list_pages().await?;
        let mut pages = Vec::with_capacity(infos.len());
        for info in infos {
            pages.push(self.page(&info.id).await?);
        }
        Ok(pages)
    }

    /// Returns the first tab, creating a blank one if the browser has none.
    ///
    /// Only that tab is prepared: on a browser attached with a `cdp_url`, the
    /// app's other windows are left alone.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if no tab can be attached to.
    pub async fn default_page(&self) -> Result<Page, SeleniumBaseError> {
        match self.list_pages().await?.into_iter().next() {
            Some(info) => self.page(&info.id).await,
            None => self.new_page().await,
        }
    }

    /// Returns the most recently opened tab.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no tab is open.
    pub async fn newest_page(&self) -> Result<Page, SeleniumBaseError> {
        let infos = self.list_pages().await?;
        let newest = infos
            .last()
            .ok_or_else(SeleniumBaseError::session_not_started)?;
        self.page(&newest.id).await
    }

    /// Opens a new, blank tab.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if the tab cannot be created.
    pub async fn new_page(&self) -> Result<Page, SeleniumBaseError> {
        self.open_target(None, false, None).await
    }

    /// Opens a new tab and navigates it to `url`.
    ///
    /// A URL without a scheme is opened over HTTPS.
    ///
    /// # Errors
    ///
    /// As [`new_page`](Self::new_page), and [`ErrorKind::Navigation`]
    /// if the page cannot be loaded.
    pub async fn new_page_at(&self, url: impl AsRef<str>) -> Result<Page, SeleniumBaseError> {
        self.open_target(Some(url.as_ref()), false, None).await
    }

    /// Opens a new, blank window.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if the window cannot be created.
    pub async fn new_window(&self) -> Result<Page, SeleniumBaseError> {
        self.open_target(None, true, None).await
    }

    /// Opens a new window and navigates it to `url`.
    ///
    /// A URL without a scheme is opened over HTTPS.
    ///
    /// # Errors
    ///
    /// As [`new_window`](Self::new_window), and
    /// [`ErrorKind::Navigation`] if the page cannot be loaded.
    pub async fn new_window_at(&self, url: impl AsRef<str>) -> Result<Page, SeleniumBaseError> {
        self.open_target(Some(url.as_ref()), true, None).await
    }

    pub(super) async fn open_target(
        &self,
        url: Option<&str>,
        window: bool,
        context: Option<ContextTarget<'_>>,
    ) -> Result<Page, SeleniumBaseError> {
        if self.inner.client.is_channel() {
            return Err(SeleniumBaseError::cdp_driver(
                "a browser over a DevTools channel drives the one page the channel reaches; \
                 it cannot open tabs or windows",
            ));
        }
        // Open blank and navigate once attached. Creating the tab at the URL
        // would start loading before anything is listening, and a fresh tab's
        // blank document already reports "complete", so waiting on it can
        // return before the real navigation has begun.
        let mut params = json!({ "url": "about:blank", "newWindow": window });
        if let Some(context) = &context {
            params["browserContextId"] = json!(context.id);
        }
        let response = self.execute("Target.createTarget", params).await?;
        let id = response["targetId"].as_str().ok_or_else(|| {
            SeleniumBaseError::cdp_driver("Target.createTarget returned no targetId")
        })?;
        self.note_page(id);
        // Known before the plugins see the tab, so their handle names its context.
        #[cfg(feature = "plugins")]
        if let Some(context) = &context {
            locked(&self.inner.tab_contexts).insert(id.to_owned(), context.id.to_owned());
        }

        let session = match self.session_for(id).await {
            Ok(session) => session,
            Err(error) => {
                if matches!(error.kind(), ErrorKind::Plugin { .. }) {
                    self.forget_page(id);

                    // A tab its plugins did not prepare is neither handed out
                    // nor left open.
                    let _ = self
                        .execute("Target.closeTarget", json!({ "targetId": id }))
                        .await;
                }
                return Err(error);
            }
        };
        // A tab behind its own password-protected proxy needs its prompts
        // answered from its very first request.
        if let Some(credentials) = context.and_then(|context| context.credentials) {
            self.inner.auth.register(&session, credentials.clone());
            self.enable_tab_proxy_login(&session).await?;
            self.ensure_proxy_auth();
        }
        let page = Page::new(self.clone(), id.into(), session, DEFAULT_TIMEOUT);
        if let Some(url) = url
            && let Err(error) = page.goto(url).await
        {
            if matches!(error.kind(), ErrorKind::Plugin { .. }) {
                // A tab a plugin stopped on its way to its first page is
                // neither handed out nor left open.
                let _ = self
                    .execute("Target.closeTarget", json!({ "targetId": id }))
                    .await;
                self.forget_page(id);
            }
            return Err(error);
        }
        Ok(page)
    }

    /// Returns the tab with this id, attaching to it if needed.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if there is no such tab.
    pub async fn page(&self, id: &str) -> Result<Page, SeleniumBaseError> {
        let session = self.session_for(id).await?;
        Ok(Page::new(self.clone(), id.into(), session, DEFAULT_TIMEOUT))
    }

    /// Picks one of the open tabs and attaches to that one only.
    ///
    /// `selector` is a target id, as [`list_pages`](Self::list_pages) reports
    /// it, or else part of a tab's URL: the first tab whose URL contains it is
    /// taken. This is how to choose a window of an app that owns several,
    /// leaving the others as they are.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] for an empty selector, and
    /// [`ErrorKind::CdpDriver`] if no tab matches or the tab cannot be
    /// attached to.
    pub async fn select_page(&self, selector: &str) -> Result<Page, SeleniumBaseError> {
        if selector.is_empty() {
            return Err(SeleniumBaseError::invalid_config(
                "a tab selector (a target id or part of a URL) cannot be empty",
            ));
        }
        let tabs = self.list_pages().await?;
        let chosen = tabs
            .iter()
            .find(|tab| tab.id == selector)
            .or_else(|| tabs.iter().find(|tab| tab.url.contains(selector)))
            .ok_or_else(|| {
                SeleniumBaseError::cdp_driver(format!(
                    "no open tab has the target id or URL text {selector:?}"
                ))
            })?;
        self.page(&chosen.id).await
    }

    /// The protocol session attached to the out-of-process frame `frame_id`,
    /// attaching on first use, or `None` if there is no such target: the frame
    /// is in the tab's own process, is gone, or the browser is a channel that
    /// reaches one page only.
    pub(super) async fn frame_session(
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
                // Chrome makes the DevTools host of an out-of-process frame when
                // something asks for the list of targets, and a frame it has no
                // host for yet cannot be attached to.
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

    /// Drops the session remembered for the out-of-process frame `frame_id`,
    /// so the next use attaches again.
    pub(super) fn forget_frame_session(&self, frame_id: &str) {
        locked(&self.inner.frame_sessions).remove(frame_id);
    }

    /// The protocol session attached to a tab, attaching if needed.
    async fn session_for(&self, id: &str) -> Result<Arc<str>, SeleniumBaseError> {
        let known = locked(&self.inner.sessions).get(id).cloned();
        if let Some(session) = known {
            return Ok(session);
        }
        let session: Arc<str> = if self.inner.client.is_channel() {
            // The channel reaches its page directly: there is nothing to
            // attach to, only the page to prepare.
            if id != CHANNEL_TARGET {
                return Err(SeleniumBaseError::cdp_driver(format!(
                    "a browser over a DevTools channel has the one page {CHANNEL_TARGET:?}, not {id:?}"
                )));
            }
            CHANNEL_SESSION.into()
        } else {
            let response = self
                .execute(
                    "Target.attachToTarget",
                    json!({ "targetId": id, "flatten": true }),
                )
                .await?;
            response["sessionId"]
                .as_str()
                .ok_or_else(|| SeleniumBaseError::cdp_driver("attach returned no sessionId"))?
                .into()
        };
        self.prepare_session(id, &session).await?;
        self.note_page(id);
        locked(&self.inner.sessions).insert(id.to_owned(), Arc::clone(&session));
        Ok(session)
    }

    /// The one page a channel reaches, as [`list_pages`](Self::list_pages)
    /// reports it. Its address and title come from the page itself.
    async fn channel_page_info(&self) -> Result<PageInfo, SeleniumBaseError> {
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

    /// The id of the browser context a tab was opened in, when it was opened
    /// in a context of its own.
    #[cfg(feature = "plugins")]
    pub(super) fn tab_context(&self, tab: &str) -> Option<String> {
        locked(&self.inner.tab_contexts).get(tab).cloned()
    }

    /// The unpacked extensions the launch loaded, as (id, folder), in load order.
    #[cfg(feature = "plugins")]
    pub(super) fn loaded_extensions(&self) -> Vec<(String, PathBuf)> {
        locked(&self.inner.loaded_extensions).clone()
    }

    /// The network router of a tab, when the plugins declare network interest.
    #[cfg(feature = "plugins")]
    pub(super) fn plugin_router(
        &self,
        session: &str,
    ) -> Option<Arc<super::plugin_network::NetRouter>> {
        locked(&self.inner.routers).get(session).cloned()
    }

    /// Turns `Fetch` on for a tab behind a proxy of its own, so its password
    /// prompts reach the responder of [`ensure_proxy_auth`](Self::ensure_proxy_auth).
    /// A tab with a plugin router gets its patterns from the router.
    async fn enable_tab_proxy_login(&self, session: &str) -> Result<(), SeleniumBaseError> {
        #[cfg(feature = "plugins")]
        if let Some(router) = self.plugin_router(session) {
            return router.apply().await;
        }
        Self::enable_proxy_login(&self.inner.client, session).await
    }

    /// Hands the protocol events the plugins named to their
    /// `on_protocol_event`, until the browser closes or goes away.
    ///
    /// The task holds the browser weakly: a program that drops its last handle
    /// still ends the browser.
    #[cfg(feature = "plugins")]
    fn forward_protocol_events(&self) {
        let names = self.inner.options.plugins.protocol_events();
        if names.is_empty() {
            return;
        }
        let mut events = self.inner.client.events();
        let inner = Arc::downgrade(&self.inner);
        let task = tokio::spawn(async move {
            while let Some(event) = events.next().await {
                if !names.contains(&event.method) {
                    continue;
                }
                let Some(inner) = inner.upgrade() else {
                    break;
                };
                super::plugin_hooks::deliver_event(&Browser { inner }, event).await;
            }
        });
        locked(&self.inner.tasks).push(task);
    }

    /// Forgets a closed tab's session.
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
                    router.shutdown();
                }
            }
        }
    }

    /// Enables the domains a tab needs and injects the page helpers, then
    /// gives the tab the plugins' packages and `on_page_created`.
    async fn prepare_session(&self, target: &str, session: &str) -> Result<(), SeleniumBaseError> {
        let client = &self.inner.client;
        let send = |method: &'static str, params: Value| client.send(method, params, Some(session));
        send("Page.enable", json!({})).await?;
        // Chrome only acknowledges input for the tab that has focus, so a click
        // on any other tab waits until the command times out. Telling every tab
        // it is focused lets several tabs be driven at once.
        send(
            "Emulation.setFocusEmulationEnabled",
            json!({ "enabled": true }),
        )
        .await?;
        send(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": super::page::HELPER_JS }),
        )
        .await?;
        send(
            "Runtime.evaluate",
            json!({ "expression": super::page::HELPER_JS }),
        )
        .await?;
        if self.inner.options.shield_webrtc {
            let shim = super::webrtc::RELAY_ONLY_SHIM;
            send(
                "Page.addScriptToEvaluateOnNewDocument",
                json!({ "source": shim }),
            )
            .await?;
            send("Runtime.evaluate", json!({ "expression": shim })).await?;
        }
        self.apply_emulation_overrides(session).await?;
        self.apply_network_policies(target, session).await
    }

    async fn apply_emulation_overrides(&self, session: &str) -> Result<(), SeleniumBaseError> {
        let client = &self.inner.client;
        let send = |method: &'static str, params: Value| client.send(method, params, Some(session));
        // The phone, in this tab: its screen, its touch input and its agent.
        if let Some((metrics, user_agent)) = &self.inner.options.device {
            for (method, params) in metrics.emulation_commands(user_agent.as_deref()) {
                send(method, params).await?;
            }
        }
        // Launch emulation in Python's order: timezone, geolocation, user agent override with platform.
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
        if self.inner.options.device.is_none()
            && (self.inner.options.platform().is_some()
                || self.inner.options.user_agent().is_some()
                || self.inner.options.lang().is_some())
        {
            // Chromium treats an empty `userAgent` in `Emulation.setUserAgentOverride`
            // as "disable override", ignoring `platform` and `acceptLanguage`.
            let ua = match self.inner.options.user_agent() {
                Some(ua) => ua.to_owned(),
                None => send(
                    "Runtime.evaluate",
                    json!({ "expression": "navigator.userAgent", "returnByValue": true }),
                )
                .await
                .ok()
                .and_then(|res| {
                    res.pointer("/result/value")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
                })
                .unwrap_or_default(),
            };
            let mut params = Map::new();
            params.insert("userAgent".to_owned(), json!(ua));
            if let Some(platform) = self.inner.options.platform() {
                params.insert("platform".to_owned(), json!(platform));
            }
            if let Some(lang) = self.inner.options.lang() {
                params.insert("acceptLanguage".to_owned(), json!(lang));
            }
            send("Emulation.setUserAgentOverride", Value::Object(params)).await?;
        }
        Ok(())
    }

    async fn apply_network_policies(
        &self,
        target: &str,
        session: &str,
    ) -> Result<(), SeleniumBaseError> {
        let _ = target;
        let client = &self.inner.client;
        let send = |method: &'static str, params: Value| client.send(method, params, Some(session));
        // What this tab blocks so far: `Network.setBlockedURLs` replaces the
        // list, so each source adds to it and the whole is what gets sent.
        let mut blocked: Vec<String> = Vec::new();
        if self
            .inner
            .options
            .switches
            .contains(&LaunchSwitch::DisableCsp)
        {
            send("Page.setBypassCSP", json!({ "enabled": true })).await?;
        }

        if self.inner.options.ad_block {
            send("Network.enable", json!({})).await?;
            add_blocked(&mut blocked, &json!({ "urls": AD_BLOCK_PATTERNS }));
            send("Network.setBlockedURLs", json!({ "urls": blocked })).await?;
        }
        // A plugin's own blocklist is added to these, not put in their place.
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
        // After the library's own use of `Fetch`, so the router's patterns are
        // the ones that stay (see `plugin_network`).
        #[cfg(feature = "plugins")]
        super::plugin_network::start_router(self, target, session).await?;

        // Last, so a plugin sees the tab as the library left it and may
        // change any of it.
        #[cfg(feature = "plugins")]
        super::plugin_hooks::on_page_created(
            &self.inner.options.plugins,
            &Page::new(self.clone(), target.into(), session.into(), DEFAULT_TIMEOUT),
        )
        .await?;
        Ok(())
    }

    /// Answers proxy authentication challenges with the configured credentials.
    ///
    /// Chrome ignores credentials placed in `--proxy-server`, so they have to
    /// be supplied when the proxy asks. Requests paused by `Fetch.enable` are
    /// released unchanged.
    fn ensure_proxy_auth(&self) {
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
                    // A request that already finished has nothing to answer.
                    let _ = client.send(method, params, Some(session)).await;
                }
            }
        });
        locked(&self.inner.tasks).push(task);
    }

    /// Answers the proxy's password prompts in every tab of this browser, the
    /// tabs it has now and the tabs it opens later, and changes nothing else
    /// in them.
    ///
    /// It is for a browser another program drives (chromedriver's), where the
    /// page scripts and protocol domains this crate sets up in its own tabs
    /// must not be added: each tab is attached to for `Fetch` alone. A tab
    /// that opens later (a pop-up, a link that opens a tab, a WebDriver new
    /// window) is attached by the browser itself and held until `Fetch` is on,
    /// so its very first request already finds the login.
    #[cfg(any(feature = "webdriver", test))]
    async fn answer_proxy_in_every_tab(&self) -> Result<(), SeleniumBaseError> {
        let client = Arc::clone(&self.inner.client);
        let auth = Arc::clone(&self.inner.auth);
        // Subscribed before anything is attached, so no report is missed.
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

    /// Turns `Fetch` on for `session`, with proxy prompts handed to the
    /// responder of [`ensure_proxy_auth`](Self::ensure_proxy_auth).
    async fn enable_proxy_login(client: &Client, session: &str) -> Result<(), SeleniumBaseError> {
        client
            .send(
                "Fetch.enable",
                json!({ "handleAuthRequests": true, "patterns": [{ "urlPattern": "*" }] }),
                Some(session),
            )
            .await
            .map(drop)
    }

    /// What is done for a target the browser attached this client to: a tab
    /// gets its password handling, and whatever the browser holds for a
    /// debugger, a tab or not, is let go, so nothing waits on this client.
    #[cfg(any(feature = "webdriver", test))]
    async fn guard_reported_target(client: &Client, auth: &ProxyAuth, params: &Value) {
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
        if params["waitingForDebugger"].as_bool() == Some(true) {
            // A tab that has gone already has nothing to resume.
            let _ = client
                .send("Runtime.runIfWaitingForDebugger", json!({}), Some(session))
                .await;
        }
    }

    // ------------------------------------------------------------------
    // Browser-wide settings
    // ------------------------------------------------------------------

    /// Grants permissions without a prompt.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if the browser rejects them.
    pub async fn grant_permissions(
        &self,
        permissions: &[Permission],
    ) -> Result<(), SeleniumBaseError> {
        let names: Vec<_> = permissions.iter().map(|p| p.name()).collect();
        self.execute("Browser.grantPermissions", json!({ "permissions": names }))
            .await?;
        self.note_grant(None);
        Ok(())
    }

    /// Grants permissions without a prompt, to one origin only.
    ///
    /// Python's `grant_permissions(permissions, origin)`; without an origin the
    /// grant applies to all of them, as [`grant_permissions`](Self::grant_permissions)
    /// does.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if the browser rejects them.
    pub async fn grant_permissions_for(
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

    /// Grants every permission in [`Permission::ALL`] for all origins, which is
    /// the list Python's `grant_all_permissions` grants.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] if the browser rejects them.
    pub async fn grant_all_permissions(&self) -> Result<(), SeleniumBaseError> {
        self.grant_permissions(&Permission::ALL).await
    }

    /// Restores every permission to its default, prompting again.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`] on a protocol error.
    pub async fn reset_permissions(&self) -> Result<(), SeleniumBaseError> {
        self.execute("Browser.resetPermissions", json!({})).await?;
        Ok(())
    }

    /// Saves downloads into `dir` instead of asking.
    ///
    /// The browser also reports each download as it begins and ends, which
    /// [`Page::download_file`](super::Page::download_file) and its relatives
    /// wait for. [`download_dir`](Self::download_dir) says where downloads go
    /// from now on.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`] if `dir` cannot be created, or
    /// [`ErrorKind::CdpDriver`] if the browser rejects it.
    pub async fn set_download_dir(&self, dir: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        self.start_downloads_in(dir.as_ref()).await?;
        Ok(())
    }

    /// [`set_download_dir`](Self::set_download_dir), returning the absolute path
    /// of the folder.
    pub(super) async fn start_downloads_in(
        &self,
        dir: &Path,
    ) -> Result<PathBuf, SeleniumBaseError> {
        std::fs::create_dir_all(dir)?;
        // Chrome requires an absolute path, and on Windows a plain `C:\...` one.
        let absolute = super::download::plain_path(std::fs::canonicalize(dir)?);
        self.execute(
            "Browser.setDownloadBehavior",
            json!({ "behavior": "allow", "downloadPath": absolute, "eventsEnabled": true }),
        )
        .await?;
        *locked(&self.inner.download_dir) = Some(absolute.clone());
        Ok(absolute)
    }

    /// What a launch does about downloads: tells the browser to save them in
    /// `dir`, so that [`download_dir`](Self::download_dir) is true from the
    /// start. A folder that cannot be made, or a browser that refuses, is
    /// logged and not an error: downloads then go where the browser puts them
    /// by default.
    pub(super) async fn use_default_download_dir(&self, dir: &Path) {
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

    /// The folder downloads are saved in: the last one given to
    /// [`set_download_dir`](Self::set_download_dir) or to one of the `Page`
    /// download methods, as an absolute path.
    ///
    /// Until one is given this is `downloaded_files`, relative to the working
    /// directory, the folder SeleniumBase's CDP Mode uses. That is only where
    /// [`Page::assert_downloaded_file`](super::Page::assert_downloaded_file)
    /// looks: the browser saves wherever it would by default until it is told
    /// otherwise.
    #[must_use]
    pub fn download_dir(&self) -> PathBuf {
        locked(&self.inner.download_dir)
            .clone()
            .unwrap_or_else(|| PathBuf::from(DEFAULT_DOWNLOAD_DIR))
    }

    /// Gives an attached browser back as it was found: detaches every session
    /// this handle attached, and resets what it set browser-wide. Best effort,
    /// because a window the app already closed has nothing left to detach.
    async fn release_attached(&self) {
        let client = &self.inner.client;
        let sessions: Vec<(String, Arc<str>)> = locked(&self.inner.sessions)
            .iter()
            .map(|(target, session)| (target.clone(), Arc::clone(session)))
            .collect();
        for (tab, session) in sessions {
            if client.is_channel() && &*session == CHANNEL_SESSION {
                // The channel's page was never attached through a session, so
                // there is nothing to detach.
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

    /// Remembers that permissions were granted in `context` (`None` is the
    /// default context), so that closing an attached browser resets them.
    fn note_grant(&self, context: Option<&str>) {
        let mut granted = locked(&self.inner.granted_contexts);
        if !granted.iter().any(|known| known.as_deref() == context) {
            granted.push(context.map(str::to_owned));
        }
    }

    /// Closes the browser if this handle launched it.
    ///
    /// A browser attached with [`connect`](Self::connect) (or a `cdp_url`) is
    /// left running and nothing of it is closed: `Browser.close` is never
    /// sent. Every session this handle attached is detached
    /// (`Target.detachFromTarget`), which ends the emulation, injected scripts
    /// and request interception those sessions set, and the permissions and
    /// download behaviour this handle set are reset. Afterwards every handle of
    /// this browser fails with [`ErrorKind::BrowserDisconnected`]. A
    /// script that already ran in a page stays until the page navigates.
    /// The plugins' `before_close` and `on_close` hooks run first, once; their errors are logged,
    /// not returned.
    ///
    /// # Errors
    ///
    /// Never fails in practice; the `Result` leaves room for cleanup errors.
    pub async fn close(&self) -> Result<(), SeleniumBaseError> {
        #[cfg(feature = "plugins")]
        if self.inner.plugins_open.swap(false, Ordering::SeqCst) {
            // While the browser still answers, so a plugin can save state.
            super::plugin_hooks::before_close(self).await;

            super::plugin_hooks::on_close(&self.inner.options.plugins).await;
        }
        let tasks: Vec<_> = locked(&self.inner.tasks).drain(..).collect();
        for task in tasks {
            task.abort();
        }
        if self.inner.attached.load(Ordering::SeqCst) {
            self.release_attached().await;
        }

        if let Some(mut child) = self.inner.process.lock().await.take() {
            // Ask politely first so the profile is flushed, then insist.
            let _ = tokio::time::timeout(GRACEFUL_CLOSE, self.execute("Browser.close", json!({})))
                .await;
            if tokio::time::timeout(GRACEFUL_CLOSE, child.wait())
                .await
                .is_err()
            {
                let _ = child.kill().await;
            }
        }
        self.inner.client.close().await;
        Ok(())
    }
}

#[cfg(test)]
mod attach_tests {
    use super::*;

    /// A DevTools port that takes the connection but never answers ends the
    /// attach with an error naming the address once the startup timeout
    /// passes, instead of hanging.
    #[tokio::test]
    async fn an_endpoint_that_never_answers_is_given_up() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let silent = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(30)).await;
            drop(stream);
        });
        let options = LaunchOptions::builder()
            .startup_timeout(Duration::from_millis(300))
            .build()
            .unwrap();
        let attached = tokio::time::timeout(
            Duration::from_secs(10),
            Browser::attach("127.0.0.1", port, options),
        )
        .await
        .expect("the startup timeout ends the attach");
        let error = attached
            .expect_err("no browser without an answer")
            .to_string();
        assert!(error.contains(&format!("127.0.0.1:{port}")), "{error}");
        silent.abort();
    }
}

#[cfg(test)]
mod proxy_login_tests {
    use super::*;
    use crate::sb_cdp::mock::{Call, MockCtrl};

    const PASSWORD: &str = "s3cret-proxy-password";

    async fn answering() -> (Browser, MockCtrl) {
        let (browser, mock) = Browser::new_mocked();
        let browser = browser
            .answering_proxy(("alice".to_owned(), PASSWORD.to_owned()))
            .await
            .expect("the mocked browser takes the login");
        (browser, mock)
    }

    async fn settle() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    fn reported(mock: &MockCtrl, target: &str, kind: &str, session: &str, waiting: bool) {
        mock.emit(
            "Target.attachedToTarget",
            json!({
                "sessionId": session,
                "targetInfo": { "targetId": target, "type": kind, "url": "about:blank" },
                "waitingForDebugger": waiting,
            }),
            None,
        );
    }

    fn sent(calls: &[Call], method: &str, session: &str) -> Vec<usize> {
        calls
            .iter()
            .enumerate()
            .filter(|(_, call)| {
                call.method == method && call.session_id.as_deref() == Some(session)
            })
            .map(|(index, _)| index)
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn the_tabs_the_browser_has_get_password_handling_and_nothing_else() {
        let (_browser, mock) = answering().await;

        let attach = &mock.calls_to("Target.attachToTarget")[0].params;
        assert_eq!(attach["targetId"], "T1");
        assert_eq!(attach["flatten"], true);
        let enable = &mock.calls_to("Fetch.enable")[0];
        assert_eq!(enable.params["handleAuthRequests"], true);
        assert_eq!(enable.session_id.as_deref(), Some("S1"));
        // A tab that chromedriver drives is not given the library's helpers.
        for method in [
            "Page.enable",
            "Runtime.evaluate",
            "Page.addScriptToEvaluateOnNewDocument",
            "Emulation.setFocusEmulationEnabled",
            "Network.enable",
        ] {
            assert!(mock.calls_to(method).is_empty(), "{method} was sent");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_browser_is_asked_to_hold_new_tabs_until_the_login_is_on() {
        let (_browser, mock) = answering().await;

        let auto_attach = mock.calls_to("Target.setAutoAttach");
        assert_eq!(auto_attach.len(), 1);
        assert_eq!(auto_attach[0].session_id, None, "the browser's own session");
        assert_eq!(auto_attach[0].params["autoAttach"], true);
        assert_eq!(auto_attach[0].params["waitForDebuggerOnStart"], true);
        assert_eq!(auto_attach[0].params["flatten"], true);
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_tab_gets_the_login_before_it_is_let_go() {
        let (_browser, mock) = answering().await;

        reported(&mock, "T9", "page", "S9", true);
        settle().await;

        let calls = mock.calls();
        let enable = sent(&calls, "Fetch.enable", "S9");
        let resume = sent(&calls, "Runtime.runIfWaitingForDebugger", "S9");
        assert_eq!(enable.len(), 1, "{calls:?}");
        assert_eq!(resume.len(), 1, "{calls:?}");
        assert!(enable[0] < resume[0], "the tab ran before its login was on");
        assert_eq!(calls[enable[0]].params["handleAuthRequests"], true);
    }

    #[tokio::test(start_paused = true)]
    async fn a_tab_reported_twice_is_set_up_once() {
        let (_browser, mock) = answering().await;

        // T1 has been set up already; T9 is reported twice.
        reported(&mock, "T1", "page", "S5", false);
        reported(&mock, "T9", "page", "S9", true);
        reported(&mock, "T9", "page", "S10", false);
        settle().await;

        let calls = mock.calls();
        assert_eq!(sent(&calls, "Fetch.enable", "S5"), Vec::<usize>::new());
        assert_eq!(sent(&calls, "Fetch.enable", "S9").len(), 1);
        assert_eq!(sent(&calls, "Fetch.enable", "S10"), Vec::<usize>::new());
        assert_eq!(
            sent(&calls, "Runtime.runIfWaitingForDebugger", "S5"),
            Vec::<usize>::new()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_worker_is_let_go_and_given_no_fetch() {
        let (_browser, mock) = answering().await;

        reported(&mock, "W1", "service_worker", "S7", true);
        settle().await;

        let calls = mock.calls();
        assert_eq!(sent(&calls, "Fetch.enable", "S7"), Vec::<usize>::new());
        assert_eq!(
            sent(&calls, "Runtime.runIfWaitingForDebugger", "S7").len(),
            1
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_proxy_prompt_of_a_later_tab_is_answered_and_a_websites_is_not() {
        let (_browser, mock) = answering().await;
        reported(&mock, "T9", "page", "S9", true);
        settle().await;

        mock.emit(
            "Fetch.authRequired",
            json!({ "requestId": "A1", "authChallenge": { "source": "Proxy" } }),
            Some("S9"),
        );
        mock.emit(
            "Fetch.authRequired",
            json!({ "requestId": "A2", "authChallenge": { "source": "Server" } }),
            Some("S9"),
        );
        settle().await;

        let answers = mock.calls_to("Fetch.continueWithAuth");
        assert_eq!(answers.len(), 2);
        let proxy = &answers[0].params["authChallengeResponse"];
        assert_eq!(proxy["username"], "alice");
        assert_eq!(proxy["password"], PASSWORD);
        let website = &answers[1].params["authChallengeResponse"];
        assert_eq!(website["response"], "Default");
        assert!(website.get("password").is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn the_password_goes_nowhere_but_the_answer_to_the_proxy() {
        let (browser, mock) = answering().await;
        reported(&mock, "T9", "page", "S9", true);
        mock.emit(
            "Fetch.authRequired",
            json!({ "requestId": "A1", "authChallenge": { "source": "Proxy" } }),
            Some("S9"),
        );
        settle().await;

        for call in mock.calls() {
            if call.method != "Fetch.continueWithAuth" {
                assert!(
                    !call.params.to_string().contains(PASSWORD),
                    "{} carries the password",
                    call.method
                );
            }
        }
        assert!(!format!("{browser:?}").contains(PASSWORD));
    }

    #[tokio::test]
    async fn list_pages_preserves_opening_order_when_targets_reorder() {
        let (browser, mock) = Browser::new_mocked();
        let reordered = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&reordered);
        mock.on("Target.getTargets", move |_| {
            let infos = if flag.load(Ordering::SeqCst) {
                json!([
                    { "targetId": "tab-2", "type": "page", "url": "about:blank", "title": "Second" },
                    { "targetId": "tab-1", "type": "page", "url": "about:blank", "title": "First" },
                ])
            } else {
                json!([
                    { "targetId": "tab-1", "type": "page", "url": "about:blank", "title": "First" },
                    { "targetId": "tab-2", "type": "page", "url": "about:blank", "title": "Second" },
                ])
            };
            Ok(json!({ "targetInfos": infos }))
        });

        let initial = browser.list_pages().await.unwrap();
        assert_eq!(initial[0].id, "tab-1");
        assert_eq!(initial[1].id, "tab-2");

        reordered.store(true, Ordering::SeqCst);
        let after = browser.list_pages().await.unwrap();
        assert_eq!(after[0].id, "tab-1");
        assert_eq!(after[1].id, "tab-2");
        assert_eq!(browser.newest_page().await.unwrap().id(), "tab-2");
    }
}
