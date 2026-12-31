//! High-level Pure CDP handle types unified in one module to avoid cross-module cycles.

use std::fmt;
use std::sync::Mutex;
use std::time::Duration;

#[cfg(feature = "plugins")]
use seleniumbase_rs_plugin::PluginSet;

use super::context_options::ContextOptions;
use super::core::{BrowserCore, ContextCore, TabCore, TargetKind};
use super::launch::LaunchOptions;
use super::locator_core::LocatorCore;
#[cfg(feature = "webdriver")]
use super::proxy_auth::Credentials;
use super::tab_ops;
use super::types::{Permission, RoleOptions, State, TextMatch};
use crate::base::selectors::Selector;
use crate::error::SeleniumBaseError;

/// A Chrome browser driven over the DevTools Protocol, with no WebDriver.
///
/// A `Browser` owns the process and is cheap to clone; every clone refers to
/// the same browser. Open tabs are `Page`s. The process is stopped by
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
    core: BrowserCore,
}

impl Browser {
    /// Underlying leaf protocol handle for this browser.
    pub(crate) fn core(&self) -> &BrowserCore {
        &self.core
    }

    #[cfg(all(feature = "plugins", feature = "testing"))]
    pub(crate) fn plugins(&self) -> &PluginSet {
        self.core.plugins()
    }

    pub(crate) fn from_core(core: BrowserCore) -> Self {
        Self { core }
    }

    /// Launches Chrome, or attaches when `options.cdp_url` is set.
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
    /// Returns [`ErrorKind::BrowserLaunch`](crate::ErrorKind::BrowserLaunch) when no browser can be
    /// started, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) when it starts but cannot
    /// be controlled. A plugin that refuses, or whose hook fails, stops the
    /// launch with [`ErrorKind::Plugin`](crate::ErrorKind::Plugin), and the launch is not
    /// retried.
    pub async fn launch(options: LaunchOptions) -> Result<Self, SeleniumBaseError> {
        Ok(Self::from_core(tab_ops::launch_core(options).await?))
    }

    /// Attaches to a browser that is already running with remote debugging on.
    ///
    /// For example one started with `--remote-debugging-port=9222`. The
    /// browser keeps running after [`close`](Self::close).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the endpoint cannot be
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
    /// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) when a plugin refuses or `on_browser`
    /// fails.
    #[cfg(feature = "plugins")]
    pub async fn connect_with_plugins(
        host: &str,
        port: u16,
        plugins: PluginSet,
    ) -> Result<Self, SeleniumBaseError> {
        Self::attach(
            host,
            port,
            LaunchOptions::builder().plugins(plugins).build()?,
        )
        .await
    }

    pub(crate) async fn attach(
        host: &str,
        port: u16,
        options: LaunchOptions,
    ) -> Result<Self, SeleniumBaseError> {
        Ok(Self::from_core(
            tab_ops::attach_core(host, port, options).await?,
        ))
    }

    /// Attaches to a browser another program launched, such as the one a
    /// chromedriver session drives, and answers its proxy's password prompts
    /// with `credentials` in every tab.
    #[cfg(feature = "webdriver")]
    pub(crate) async fn connect_answering_proxy(
        host: &str,
        port: u16,
        credentials: Credentials,
    ) -> Result<Self, SeleniumBaseError> {
        Ok(Self::from_core(
            tab_ops::connect_answering_proxy_core(host, port, credentials).await?,
        ))
    }

    #[cfg(test)]
    pub(crate) async fn answering_proxy(
        self,
        credentials: super::proxy_auth::Credentials,
    ) -> Result<Self, SeleniumBaseError> {
        Ok(Self::from_core(
            tab_ops::answering_proxy_core(self.core, credentials).await?,
        ))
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
    /// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) when a plugin refuses or a hook fails.
    #[cfg(any(test, feature = "test-util"))]
    pub async fn launch_mocked(
        options: LaunchOptions,
        mock: &super::mock::MockCtrl,
    ) -> Result<Self, SeleniumBaseError> {
        Ok(Self::from_core(
            tab_ops::launch_mocked_core(options, mock).await?,
        ))
    }

    /// Closes the browser if this handle launched it.
    ///
    /// A browser attached with [`connect`](Self::connect) (or a `cdp_url`) is
    /// left running and nothing of it is closed: `Browser.close` is never
    /// sent. Every session this handle attached is detached
    /// (`Target.detachFromTarget`), which ends the emulation, injected scripts
    /// and request interception those sessions set, and the permissions and
    /// download behaviour this handle set are reset. Afterwards every handle of
    /// this browser fails with [`ErrorKind::BrowserDisconnected`](crate::ErrorKind::BrowserDisconnected). A
    /// script that already ran in a page stays until the page navigates.
    /// The plugins' `before_close` and `on_close` hooks run first, once; their errors are logged,
    /// not returned.
    ///
    /// # Errors
    ///
    /// Never fails in practice; the `Result` leaves room for cleanup errors.
    pub async fn close(&self) -> Result<(), SeleniumBaseError> {
        tab_ops::close_core(self.core()).await
    }

    /// Detaches from this browser without sending `Browser.close` or killing the browser process.
    ///
    /// Works for both externally attached and locally launched browsers: for locally launched
    /// instances this disarms the orphan guard and preserves any throwaway profile directory so
    /// Chrome keeps running and another session or tool can re-attach via its DevTools endpoint.
    ///
    /// # Errors
    ///
    /// Never fails in practice; the `Result` leaves room for cleanup errors.
    pub async fn detach(&self) -> Result<(), SeleniumBaseError> {
        tab_ops::close_core_with_mode(self.core(), tab_ops::CloseMode::Detach).await
    }

    /// Sends `Browser.close` and closes the browser even if this handle attached externally.
    ///
    /// # Errors
    ///
    /// Never fails in practice; the `Result` leaves room for cleanup errors.
    pub async fn close_force(&self) -> Result<(), SeleniumBaseError> {
        tab_ops::close_core_with_mode(self.core(), tab_ops::CloseMode::ForceClose).await
    }

    /// Returns a handle to every open tab, attaching to and preparing each.
    ///
    /// On a browser that belongs to an app, this reaches all of the app's
    /// windows; [`select_page`](Self::select_page) picks one instead.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser cannot be queried
    /// or a tab cannot be attached to.
    pub async fn pages(&self) -> Result<Vec<Page>, SeleniumBaseError> {
        let infos = self.core().list_pages().await?;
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
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if no tab can be attached to.
    pub async fn default_page(&self) -> Result<Page, SeleniumBaseError> {
        let tab = tab_ops::default_tab_core(self.core()).await?;
        Ok(Page::from_core(self.clone(), tab))
    }

    /// Returns the most recently opened tab.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no tab is open.
    pub async fn newest_page(&self) -> Result<Page, SeleniumBaseError> {
        let tab = tab_ops::newest_tab_core(self.core()).await?;
        Ok(Page::from_core(self.clone(), tab))
    }

    /// Opens a new, blank tab.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the tab cannot be created.
    pub async fn new_page(&self) -> Result<Page, SeleniumBaseError> {
        let tab = tab_ops::open_tab_core(self.core(), None, TargetKind::Tab, None).await?;
        Ok(Page::from_core(self.clone(), tab))
    }

    /// Opens a new tab and navigates it to `url`.
    ///
    /// A URL without a scheme is opened over HTTPS.
    ///
    /// # Errors
    ///
    /// As [`new_page`](Self::new_page), and [`ErrorKind::Navigation`](crate::ErrorKind::Navigation)
    /// if the page cannot be loaded.
    pub async fn new_page_at(&self, url: impl AsRef<str>) -> Result<Page, SeleniumBaseError> {
        let tab =
            tab_ops::open_tab_core(self.core(), Some(url.as_ref()), TargetKind::Tab, None).await?;
        Ok(Page::from_core(self.clone(), tab))
    }

    /// Opens a new, blank window.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the window cannot be created.
    pub async fn new_window(&self) -> Result<Page, SeleniumBaseError> {
        let tab = tab_ops::open_tab_core(self.core(), None, TargetKind::Window, None).await?;
        Ok(Page::from_core(self.clone(), tab))
    }

    /// Opens a new window and navigates it to `url`.
    ///
    /// A URL without a scheme is opened over HTTPS.
    ///
    /// # Errors
    ///
    /// As [`new_window`](Self::new_window), and
    /// [`ErrorKind::Navigation`](crate::ErrorKind::Navigation) if the page cannot be loaded.
    pub async fn new_window_at(&self, url: impl AsRef<str>) -> Result<Page, SeleniumBaseError> {
        let tab = tab_ops::open_tab_core(self.core(), Some(url.as_ref()), TargetKind::Window, None)
            .await?;
        Ok(Page::from_core(self.clone(), tab))
    }

    /// Returns the tab with this id, attaching to it if needed.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if there is no such tab.
    pub async fn page(&self, id: &str) -> Result<Page, SeleniumBaseError> {
        let tab = tab_ops::attach_tab_core(self.core(), id).await?;
        Ok(Page::from_core(self.clone(), tab))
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
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for an empty selector, and
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if no tab matches or the tab cannot be
    /// attached to.
    pub async fn select_page(&self, selector: &str) -> Result<Page, SeleniumBaseError> {
        let tab = tab_ops::select_tab_core(self.core(), selector).await?;
        Ok(Page::from_core(self.clone(), tab))
    }

    /// Creates an isolated [`BrowserContext`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses.
    pub async fn new_context(&self) -> Result<BrowserContext, SeleniumBaseError> {
        self.new_context_with(ContextOptions::default()).await
    }

    /// Creates an isolated [`BrowserContext`] set up as `options` describe,
    /// for example one whose tabs all go through their own proxy.
    ///
    /// With plugins (feature `plugins`), each plugin that holds the `contexts`
    /// capability may change the proxy first (`before_context`) and is told
    /// when the context exists (`on_context_created`); when one of them
    /// stops it, the context is disposed of and the error is returned.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses, and
    /// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) when a plugin refuses.
    pub async fn new_context_with(
        &self,
        options: ContextOptions,
    ) -> Result<BrowserContext, SeleniumBaseError> {
        let context = tab_ops::new_context_core(self.core(), options).await?;
        Ok(BrowserContext::from_core(self.clone(), context))
    }
}

/// A set of tabs with their own cookies, storage and cache.
///
/// Cloning gives another handle to the same context. Dropping every handle
/// does not dispose the context; call [`dispose`](Self::dispose).
#[derive(Clone)]
pub struct BrowserContext {
    browser: Browser,
    core: ContextCore,
}

impl fmt::Debug for BrowserContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never the proxy password.
        f.debug_struct("BrowserContext")
            .field("id", &self.core.data().id)
            .field(
                "proxy_credentials",
                &self.core.data().credentials.as_ref().map(|_| "<redacted>"),
            )
            .finish_non_exhaustive()
    }
}

impl fmt::Display for BrowserContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.core.data().id)
    }
}

impl BrowserContext {
    pub(crate) fn from_core(browser: Browser, core: ContextCore) -> Self {
        Self { browser, core }
    }

    pub(crate) fn core(&self) -> &ContextCore {
        &self.core
    }

    /// The DevTools id of the context.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.core.data().id
    }

    /// The browser the context lives in.
    #[must_use]
    pub fn browser(&self) -> &Browser {
        &self.browser
    }

    /// Opens a blank tab in this context.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the tab cannot be created,
    /// for example because the context was disposed.
    pub async fn new_page(&self) -> Result<Page, SeleniumBaseError> {
        let tab = tab_ops::open_context_page(self.core(), None).await?;
        Ok(Page::from_core(self.browser().clone(), tab))
    }

    /// Opens a tab in this context and navigates it to `url`, which is opened
    /// over HTTPS if it has no scheme.
    ///
    /// # Errors
    ///
    /// As [`new_page`](Self::new_page), and [`ErrorKind::Navigation`](crate::ErrorKind::Navigation)
    /// if the page cannot be loaded.
    pub async fn new_page_at(&self, url: impl AsRef<str>) -> Result<Page, SeleniumBaseError> {
        let tab = tab_ops::open_context_page(self.core(), Some(url.as_ref())).await?;
        Ok(Page::from_core(self.browser().clone(), tab))
    }

    /// Grants permissions without a prompt across all origins in this context.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses.
    pub async fn grant_permissions(
        &self,
        permissions: &[Permission],
    ) -> Result<(), SeleniumBaseError> {
        self.browser()
            .core()
            .grant_permissions_in_context(Some(self.id()), permissions)
            .await
    }

    /// Grants permissions without a prompt to `origin` inside this context.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses.
    pub async fn grant_permissions_for(
        &self,
        origin: &str,
        permissions: &[Permission],
    ) -> Result<(), SeleniumBaseError> {
        self.browser()
            .core()
            .grant_permissions_for_in_context(Some(self.id()), origin, permissions)
            .await
    }

    /// Resets every permission to default inside this context.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses.
    pub async fn reset_permissions(&self) -> Result<(), SeleniumBaseError> {
        self.browser()
            .core()
            .reset_permissions_in_context(Some(self.id()))
            .await
    }

    /// Sets the download directory for tabs inside this context.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) or [`ErrorKind::Io`](crate::ErrorKind::Io)
    /// if the directory cannot be created or the browser refuses.
    pub async fn set_download_dir(
        &self,
        dir: impl AsRef<std::path::Path>,
    ) -> Result<(), SeleniumBaseError> {
        self.browser()
            .core()
            .set_download_dir_in_context(Some(self.id()), dir.as_ref())
            .await?;
        Ok(())
    }

    /// Closes every tab in the context and discards its cookies and storage.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses, for
    /// example because the context is already gone.
    pub async fn dispose(&self) -> Result<(), SeleniumBaseError> {
        tab_ops::dispose_context(self.core()).await
    }
}

/// One browser tab.
///
/// A `Page` is a cheap handle: cloning it gives another handle to the same
/// tab, and several can be used at once, from different tasks. Get one from a
/// [`Browser`].
///
/// # Examples
///
/// ```no_run
/// use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions};
///
/// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
/// let browser = Browser::launch(LaunchOptions::default()).await?;
/// let page = browser.default_page().await?;
/// page.goto("https://seleniumbase.io").await?;
/// println!("{}", page.title().await?);
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct Page {
    browser: Browser,
    core: TabCore,
}

impl fmt::Display for Page {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.core.data().id)
    }
}

impl Page {
    #[cfg(test)]
    pub(crate) fn new(
        browser: Browser,
        id: std::sync::Arc<str>,
        session: std::sync::Arc<str>,
        timeout: Duration,
    ) -> Self {
        let core = TabCore::new(browser.core().clone(), id, session, timeout);
        Self { browser, core }
    }

    pub(crate) fn from_core(browser: Browser, core: TabCore) -> Self {
        Self { browser, core }
    }

    pub(crate) fn core(&self) -> &TabCore {
        &self.core
    }

    /// The browser this tab belongs to.
    #[must_use]
    pub fn browser(&self) -> &Browser {
        &self.browser
    }

    /// Returns a handle to the same tab that waits `timeout` by default.
    ///
    /// Locators created from the new handle inherit the timeout.
    #[must_use]
    pub fn with_timeout(&self, timeout: Duration) -> Self {
        Self {
            browser: self.browser.clone(),
            core: self.core.with_timeout(timeout),
        }
    }

    /// Closes the browser that owns this page.
    #[cfg(feature = "webdriver")]
    pub(crate) async fn close_browser(&self) -> Result<(), SeleniumBaseError> {
        self.browser().close().await
    }

    /// Opens a new tab in this page's browser.
    #[cfg(feature = "webdriver")]
    pub(crate) async fn new_tab(&self) -> Result<Page, SeleniumBaseError> {
        self.browser().new_page().await
    }

    /// Looks up a tab in this page's browser by target handle.
    #[cfg(feature = "webdriver")]
    pub(crate) async fn tab_for_handle(&self, handle: &str) -> Result<Page, SeleniumBaseError> {
        self.browser().page(handle).await
    }

    /// Finds elements by `selector`, lazily.
    ///
    /// Nothing is looked up until the locator is used, and every use looks
    /// again, so it keeps working when the page re-renders. See [`Locator`].
    /// Strings are classified like SeleniumBase does: `"#id"` is CSS,
    /// `"//div"` is XPath, `"link=Home"` is a link.
    #[must_use]
    pub fn locator(&self, selector: impl Into<Selector>) -> Locator {
        Locator::new(self.clone(), selector.into())
    }

    /// A [`Locator`] for the element that has keyboard focus.
    ///
    /// Corresponds to Python's `get_active_element`. The locator keeps the
    /// selector of the element that was focused when this was called; it does
    /// not follow focus as it moves.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be queried.
    pub async fn active_element(&self) -> Result<Locator, SeleniumBaseError> {
        Ok(self.locator(self.core().active_element_css().await?))
    }

    /// Waits until any one of `locators` reaches `state`, and returns which.
    ///
    /// The result is an index into `locators`; earlier entries win when
    /// several are ready at once.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if none does in time.
    pub async fn wait_for_any<I, L>(
        &self,
        locators: I,
        state: State,
    ) -> Result<usize, SeleniumBaseError>
    where
        I: IntoIterator<Item = L>,
        L: std::borrow::Borrow<Locator>,
    {
        let items: Vec<L> = locators.into_iter().collect();
        let refs: Vec<&Locator> = items.iter().map(std::borrow::Borrow::borrow).collect();
        self.wait_for_any_inner(&refs, state).await
    }

    async fn wait_for_any_inner(
        &self,
        locators: &[&Locator],
        state: State,
    ) -> Result<usize, SeleniumBaseError> {
        let timeout = self.core().timeout();
        // A mutex rather than a `RefCell`, so the future stays `Send`.
        let winner = Mutex::new(None);
        let found = self
            .core()
            .poll(timeout, || {
                let winner = &winner;
                async move {
                    for (index, locator) in locators.iter().enumerate() {
                        if locator.core().is_in_state(state).await? {
                            *super::sync::locked(winner) = Some(index);
                            return Ok(true);
                        }
                    }
                    Ok(false)
                }
            })
            .await?;
        let winner = crate::common::poison::into_inner(winner);
        match (found, winner) {
            (true, Some(index)) => Ok(index),
            _ => Err(SeleniumBaseError::wait_timeout(
                format!("any of {} locators {}", locators.len(), state.describe()),
                Some(timeout),
            )),
        }
    }

    /// Starts answering this page's requests according to `rules`.
    ///
    /// Rules are tried in order and the first match wins. A page can have one
    /// interception at a time; starting another replaces the first.
    ///
    /// When browser-wide rules (`LaunchOptionsBuilder::intercept`,
    /// `Browser::intercept`, or `LaunchOptionsBuilder::fallback_intercept_rule`)
    /// are active on this tab, per-tab rules layer on top: a per-tab `block` or
    /// `fulfill` wins, and a per-tab `modify` composes over a matching
    /// browser-wide `modify` (with per-tab `set_header` overriding browser-wide
    /// `remove_header` / `remove_header_prefix`). Stopping this handle restores
    /// the browser-wide rules.
    ///
    /// When the browser was launched with plugins that watch the network, the
    /// rules run in front of them. A rule that blocks or answers a request
    /// settles it, and the plugins are not asked. A request the rules let go
    /// reaches the plugins: a block by any of them fails it, and the headers
    /// their rules add go under the ones a [`modify`](super::intercept::Rule::modify)
    /// rule sets.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses.
    pub async fn intercept(
        &self,
        rules: impl IntoIterator<Item = super::intercept::Rule>,
    ) -> Result<super::intercept::Interception, SeleniumBaseError> {
        super::intercept::intercept_page(self.core().clone(), rules.into_iter().collect()).await
    }

    /// Attaches a stateful per-URL [`NetworkMock`](super::network_mock::NetworkMock) to this tab.
    ///
    /// Starts in observe-only mode recording every matching request; configure queued `*_once`
    /// or sticky responses, aborts, or redirects directly on the returned handle. Multiple
    /// mocks can coexist on the same tab over one shared `Fetch` session.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) when `url_glob` is
    /// empty, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling `Fetch` fails.
    pub async fn mock_network(
        &self,
        url_glob: impl Into<String>,
    ) -> Result<super::network_mock::NetworkMock, SeleniumBaseError> {
        super::network_mock::mock_page_network(self.core().clone(), url_glob.into(), None).await
    }

    /// Attaches a stateful per-URL [`NetworkMock`](super::network_mock::NetworkMock) with an
    /// optional HTTP method filter applied before registration in `TabIntercept`.
    #[cfg(feature = "mcp-server")]
    pub(crate) async fn mock_network_with_method(
        &self,
        url_glob: impl Into<String>,
        method_filter: Option<&str>,
    ) -> Result<super::network_mock::NetworkMock, SeleniumBaseError> {
        super::network_mock::mock_page_network(self.core().clone(), url_glob.into(), method_filter)
            .await
    }

    /// Finds elements with the given ARIA `role` and optional [`RoleOptions`] filters.
    #[must_use]
    pub fn by_role(&self, role: &str, options: RoleOptions<'_>) -> Locator {
        self.locator(role_selector(role, options))
    }

    /// Finds elements whose visible text matches `text`.
    #[must_use]
    pub fn by_text(&self, text: &str, match_mode: TextMatch) -> Locator {
        self.locator(text_selector(text, match_mode))
    }

    /// Finds form controls associated with a `<label>` or `aria-label` matching `text`.
    #[must_use]
    pub fn by_label(&self, text: &str, match_mode: TextMatch) -> Locator {
        self.locator(label_selector(text, match_mode))
    }

    /// Finds elements whose `placeholder` attribute matches `text`.
    #[must_use]
    pub fn by_placeholder(&self, text: &str, match_mode: TextMatch) -> Locator {
        self.locator(attr_selector("placeholder", text, match_mode))
    }

    /// Finds elements with `[data-testid="..."]`.
    #[must_use]
    pub fn by_test_id(&self, test_id: &str) -> Locator {
        self.locator(test_id_selector(test_id))
    }

    /// Finds elements whose `alt` attribute matches `text`.
    #[must_use]
    pub fn by_alt_text(&self, text: &str, match_mode: TextMatch) -> Locator {
        self.locator(attr_selector("alt", text, match_mode))
    }

    /// Finds elements whose `title` attribute matches `text`.
    #[must_use]
    pub fn by_title(&self, text: &str, match_mode: TextMatch) -> Locator {
        self.locator(attr_selector("title", text, match_mode))
    }
}

pub(crate) fn role_selector(role: &str, options: RoleOptions<'_>) -> Selector {
    let base = Selector::role(
        role,
        options.name,
        options.match_mode.to_selector_matching(),
    );
    if options.checked.is_none() && options.disabled.is_none() {
        return base;
    }
    let Selector::XPath(mut xpath) = base else {
        return base;
    };
    match options.checked {
        Some(true) => xpath.push_str("[@aria-checked='true' or (not(@aria-checked) and @checked)]"),
        Some(false) => {
            xpath.push_str("[@aria-checked='false' or (not(@aria-checked) and not(@checked))]");
        }
        None => {}
    }
    match options.disabled {
        Some(true) => xpath.push_str("[@disabled or @aria-disabled='true']"),
        Some(false) => xpath.push_str("[not(@disabled) and not(@aria-disabled='true')]"),
        None => {}
    }
    Selector::XPath(xpath)
}

pub(crate) fn text_selector(text: &str, match_mode: TextMatch) -> Selector {
    Selector::text(text, match_mode.to_selector_matching())
}

pub(crate) fn label_selector(text: &str, match_mode: TextMatch) -> Selector {
    Selector::label(text, match_mode.to_selector_matching())
}

pub(crate) fn test_id_selector(test_id: &str) -> Selector {
    attr_selector("data-testid", test_id, TextMatch::Exact)
}

pub(crate) fn attr_selector(attr: &str, value: &str, match_mode: TextMatch) -> Selector {
    let op = match match_mode {
        TextMatch::Exact => "=",
        TextMatch::Substring => "*=",
    };
    Selector::css(format!("[{attr}{op}{}]", css_attr_quoted(value)))
}

fn css_attr_quoted(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '\n' => quoted.push_str("\\a "),
            '\r' => quoted.push_str("\\d "),
            '\u{c}' => quoted.push_str("\\c "),
            '\0' => quoted.push('\u{fffd}'),
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

/// Finds elements on a page, lazily, and acts on them.
///
/// A locator remembers *how* to find elements, not which element it found.
/// Every use looks again, so it keeps working when the page re-renders, and
/// actions wait for the element to be ready instead of failing at once.
///
/// Narrowing a locator returns a new one, so `page.locator("li").visible().nth(2)`
/// reads left to right. This replaces the many near-duplicate methods other
/// frameworks offer (click the nth visible element, click a child of a parent,
/// and so on): compose them instead.
///
/// # Examples
///
/// ```no_run
/// use seleniumbase_rs::sb_cdp::Page;
///
/// # async fn demo(page: Page) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
/// // Fill a form and submit it.
/// page.locator("#username").fill("demo_user").await?;
/// page.locator("#password").fill("secret_pass").await?;
/// page.locator("button[type=submit]").click().await?;
///
/// // The third visible item of a list.
/// let third = page.locator("ul.results > li").visible().nth(2);
/// println!("{}", third.text().await?);
///
/// // Click a button only when the banner is showing.
/// let dismiss = page.locator(".cookie-banner button");
/// if dismiss.is_visible().await? {
///     dismiss.click().await?;
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct Locator {
    page: Page,
    core: LocatorCore,
}

impl fmt::Display for Locator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.core, f)
    }
}

impl Locator {
    pub(crate) fn new(page: Page, selector: Selector) -> Self {
        let core = LocatorCore::new(page.core().clone(), selector);
        Self { page, core }
    }

    pub(crate) fn core(&self) -> &LocatorCore {
        &self.core
    }

    pub(crate) fn wrap(&self, core: LocatorCore) -> Self {
        Self {
            page: self.page.clone(),
            core,
        }
    }

    /// The page this locator searches.
    #[must_use]
    pub fn page(&self) -> &Page {
        &self.page
    }
}

#[cfg(test)]
mod semantic_locator_tests {
    use super::*;

    #[tokio::test]
    async fn page_and_locator_semantic_builders_generate_expected_selectors() {
        let (browser, _mock) = Browser::new_mocked();
        let page = browser.default_page().await.expect("page");

        assert_eq!(
            page.by_test_id("submit-btn").to_string(),
            "[data-testid=\"submit-btn\"]"
        );
        assert_eq!(
            page.by_placeholder("Email", TextMatch::Exact).to_string(),
            "[placeholder=\"Email\"]"
        );
        assert_eq!(
            page.by_placeholder("Email", TextMatch::Substring)
                .to_string(),
            "[placeholder*=\"Email\"]"
        );
        assert_eq!(
            page.by_alt_text("Logo", TextMatch::Exact).to_string(),
            "[alt=\"Logo\"]"
        );
        assert_eq!(
            page.by_title("Help \"tip\"", TextMatch::Substring)
                .to_string(),
            "[title*=\"Help \\\"tip\\\"\"]"
        );

        let text_exact = page.by_text("Sign in", TextMatch::Exact).to_string();
        assert!(text_exact.contains("normalize-space(.)='Sign in'"));
        let text_sub = page.by_text("Sign", TextMatch::Substring).to_string();
        assert!(text_sub.contains("contains(translate(normalize-space(.)"));

        let label_exact = page.by_label("Username", TextMatch::Exact).to_string();
        assert!(label_exact.contains("//label["));
        assert!(label_exact.contains("'Username'"));

        let role = page
            .by_role(
                "checkbox",
                RoleOptions::new()
                    .name("Accept")
                    .match_mode(TextMatch::Exact)
                    .checked()
                    .enabled(),
            )
            .to_string();
        assert!(role.contains("@role='checkbox'"));
        assert!(role.contains("self::input and @type='checkbox'"));
        assert!(role.contains("@aria-checked='true'"));
        assert!(role.contains("not(@disabled)"));
    }
}
