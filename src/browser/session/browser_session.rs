//! `BrowserSession`: a WebDriver session, its optional CDP client and its
//! optional auto-started driver process.

use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{Value, json};
use thirtyfour::prelude::WebDriver;
use tracing::{info, instrument};

use crate::base::devtools::CdpClient;
use crate::base::virtual_display::XvfbProcess;
use crate::browser::dialogs::{DialogWatch, PureDialogs};
use crate::browser::launcher::DriverProcess;
#[cfg(feature = "plugins")]
use crate::browser::plugin_hooks::SessionPlugins;
use crate::browser::proxy_auth::ProxyAuthSidecar;
use crate::browser::reuse::Lease;
use crate::error::SeleniumBaseError;
use crate::sb_cdp::Page;

/// The tab a direct CDP attachment drives.
///
/// It changes when the session switches tabs, which WebDriver's window switch
/// does through `&self`, so it sits behind a lock: handed out as a clone and
/// never held across an `.await`.
#[derive(Default)]
pub(crate) struct PageSlot(Mutex<Option<Tab>>);

/// Active CDP page target paired with its background dialog-dismissal task.
#[derive(Clone)]
struct Tab {
    page: Page,
    dialogs: Arc<DialogWatch>,
}

impl PageSlot {
    fn locked(&self) -> MutexGuard<'_, Option<Tab>> {
        // The slot is only read and replaced, so a panic while it was held
        // cannot have left it half-written.
        crate::common::poison::locked(&self.0)
    }

    /// The tab, if the session is a direct CDP attachment.
    pub(super) fn get(&self) -> Option<Page> {
        self.locked().as_ref().map(|tab| tab.page.clone())
    }

    /// The dialogs of the tab, and the tab to answer them on.
    pub(super) fn dialogs(&self) -> Option<PureDialogs> {
        self.locked()
            .as_ref()
            .map(|tab| PureDialogs::new(tab.page.clone(), Arc::clone(&tab.dialogs)))
    }

    /// The watch of the dialogs of the tab.
    pub(super) fn watch(&self) -> Option<Arc<DialogWatch>> {
        self.locked().as_ref().map(|tab| Arc::clone(&tab.dialogs))
    }

    /// Makes `page` the tab the session drives.
    pub(super) fn set(&self, page: Option<Page>) {
        *self.locked() = page.map(|page| Tab {
            dialogs: DialogWatch::start(&page),
            page,
        });
    }

    /// Takes the tab away, leaving the session with none.
    pub(super) fn take(&self) -> Option<Page> {
        self.locked().take().map(|tab| tab.page)
    }

    /// Whether the session is a direct CDP attachment.
    pub(super) fn is_some(&self) -> bool {
        self.locked().is_some()
    }
}

/// Owns a WebDriver session, optional CDP client, and optional auto-started driver process.
pub struct BrowserSession {
    pub(super) driver: Option<WebDriver>,
    pub(super) cdp: Option<CdpClient>,
    /// A tab of an external Chromium app, reached without WebDriver.
    pub(super) external_page: PageSlot,
    /// The frames a direct CDP attachment has entered, outermost first, each the
    /// locator of its `<iframe>` or `<frame>`: WebDriver keeps the current frame
    /// in the browser, the DevTools engine in the session. Empty at the top
    /// document, and always empty for a WebDriver session.
    pub(super) frames: Mutex<Vec<crate::sb_cdp::Locator>>,

    pub(super) driver_process: Option<DriverProcess>,
    /// The virtual screen of a headed Linux session; dropped, and so stopped,
    /// after the driver.
    pub(super) virtual_display: Option<XvfbProcess>,
    /// The DevTools commands that make a window refuse the ad hosts of the
    /// configuration, or none if it blocks nothing. They are sent to the first
    /// window and to each window the session switches to.
    pub(super) ad_block: Vec<(&'static str, Value)>,
    /// The DevTools commands that make a window of an undetected-mode session a
    /// phone, or none: the other modes ask for it with the `mobileEmulation`
    /// capability. Sent like the ad-block commands, because the emulation
    /// belongs to a window.
    pub(super) mobile: Vec<(&'static str, Value)>,
    /// The DevTools commands that set up session emulation (timezone, geolocation, user agent override).
    /// Sent like the ad-block and mobile commands, because emulation belongs to a window.
    pub(super) emulation: Vec<(&'static str, Value)>,
    /// The hold on a browser kept for reuse (`--reuse-session`). With one,
    /// quitting or dropping the session gives the browser back instead of
    /// closing it, and the reuse registry owns the driver process and the
    /// virtual display.
    pub(super) reuse: Option<Lease>,
    /// The port of Chrome's remote debugger, when the configuration asked for
    /// one: the port that was asked for, or the free one taken in its place.
    pub(super) remote_debug: Option<u16>,
    /// The DevTools client that answers the proxy's password prompts, when the
    /// proxy has a login (see `browser::proxy_auth`); closed with the session.
    pub(super) proxy_login: Option<ProxyAuthSidecar>,
    /// Whether the current WebDriver session was re-attached to an already
    /// running Chromium browser via `debuggerAddress` (UC reconnect).
    pub(super) attached_debugger: bool,
    /// Whether the WebDriver server executes our single-round-trip JS element
    /// probes (true on real browsers; flips to false on scripted mock drivers
    /// that return `null` for `POST /execute/sync`).
    pub(super) js_probe_supported: std::sync::atomic::AtomicBool,
    /// Whether this Chromium WebDriver session supports ChromeDriver's
    /// `/goog/cdp/execute` fast lossless PNG screenshot (`optimizeForSpeed: true`);
    /// flips to `false` automatically on non-Chromium or mock drivers.
    pub(super) fast_cdp_screenshot: std::sync::atomic::AtomicBool,
    /// Whether this Chromium WebDriver session can attach directly to the page's
    /// DevTools WebSocket (`debuggerAddress`) for zero-proxy lossless PNG
    /// screenshots; flips to `false` cleanly on non-Chromium or remote grids.
    pub(super) direct_ws_supported: std::sync::atomic::AtomicBool,
    /// Cached direct CDP page WebSocket client targeting the active tab.
    pub(super) direct_page_ws: Mutex<Option<Arc<crate::sb_cdp::client::Client>>>,
    /// The browser plugins of the session (feature `plugins`), and the scripts
    /// they added; none without plugins.
    #[cfg(feature = "plugins")]
    pub(super) plugins: Option<SessionPlugins>,
}

impl std::fmt::Debug for BrowserSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrowserSession")
            .field("has_driver", &self.driver.is_some())
            .field("has_cdp", &self.cdp.is_some())
            .field("external_page", &self.external_page.is_some())
            .field("remote_debug", &self.remote_debug)
            .field("reused", &self.reuse.is_some())
            .finish_non_exhaustive()
    }
}

impl BrowserSession {
    /// The session's [`WebDriver`], the raw type of the WebDriver
    /// engine for a call that the session has no method for (Python's `self.driver`), or an
    /// error when the session has none; it never panics.
    /// A failed call on it is a [`WebDriverError`](crate::drivers::WebDriverError), which `?`
    /// turns into a [`SeleniumBaseError`].
    ///
    /// Every WebDriver-backed method of the session, and of `BaseCase`, goes
    /// through this, so a session without a driver answers them with an error.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported), naming the engine, on a direct CDP
    /// attachment (`cdp_url` or `cdp_discovery`): the driver does not exist
    /// there, so use the `cdp_*` methods or
    /// [`pure_cdp_page`](Self::pure_cdp_page).
    /// [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) after [`quit`](Self::quit), or
    /// after a [`reconnect`](Self::reconnect) that could not start the new
    /// browser.
    pub fn webdriver(&self) -> Result<&WebDriver, SeleniumBaseError> {
        match self.driver.as_ref() {
            Some(driver) => Ok(driver),
            None if self.external_page.is_some() => Err(SeleniumBaseError::unsupported(
                "this needs the WebDriver engine, but the session is a direct CDP attachment \
                 (cdp_url): use the cdp_* methods or pure_cdp_page()"
                    .to_owned(),
            )),
            None => Err(SeleniumBaseError::session_not_started()),
        }
    }

    /// Returns the WebDriver BiDi handle for bidirectional browser interaction.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if the WebDriver session is not active or BiDi connection fails.
    pub async fn bidi(&self) -> Result<thirtyfour::bidi::BiDi, SeleniumBaseError> {
        let driver = self.webdriver()?;
        driver.bidi().await.map_err(Into::into)
    }

    /// The WebDriver session id (Python's `driver.session_id`), or `None` for
    /// a session that is not connected.
    #[must_use]
    pub fn session_id(&self) -> Option<String> {
        self.driver
            .as_ref()
            .map(|driver| driver.handle().session_id().to_string())
    }

    /// Where Chrome's remote debugger listens (`localhost:9222`), when the
    /// configuration opened one (`--remote-debug`); open `chrome://inspect` in
    /// another Chrome to see the session. With
    /// [`remote_debug`](crate::BrowserConfigBuilder::remote_debug) the port is
    /// the free one taken in place of a busy 9222.
    #[must_use]
    pub fn remote_debug_address(&self) -> Option<String> {
        self.remote_debug.map(|port| format!("localhost:{port}"))
    }

    /// Creates a disconnected session for test-only use. Any WebDriver call will
    /// panic, so this must only be used when the caller never touches the driver.
    #[must_use]
    pub fn disconnected() -> Self {
        Self {
            driver: None,
            cdp: None,
            external_page: PageSlot::default(),
            frames: Mutex::new(Vec::new()),

            driver_process: None,
            virtual_display: None,
            ad_block: Vec::new(),
            mobile: Vec::new(),
            emulation: Vec::new(),
            remote_debug: None,
            proxy_login: None,
            reuse: None,
            attached_debugger: false,
            js_probe_supported: std::sync::atomic::AtomicBool::new(false),
            fast_cdp_screenshot: std::sync::atomic::AtomicBool::new(false),
            direct_ws_supported: std::sync::atomic::AtomicBool::new(false),
            direct_page_ws: Mutex::new(None),
            #[cfg(feature = "plugins")]
            plugins: None,
        }
    }

    /// Drops any cached direct page DevTools socket (for example after tab/window switch).
    pub(super) fn invalidate_direct_ws(&self) {
        if let Ok(mut guard) = self.direct_page_ws.lock() {
            *guard = None;
        }
    }

    /// Back at the top document.
    pub(super) fn leave_frames(&self) {
        crate::common::poison::locked(&self.frames).clear();
    }

    /// Gives the window the session is on the packages and `on_page_created`
    /// of its browser plugins (feature `plugins`).
    ///
    /// The session does this itself for its first window and for each window
    /// it opens with [`switch_to_new_window`](Self::switch_to_new_window).
    /// Call it after reaching a window some other way, such as a pop-up the
    /// page opened. It does nothing for a session without plugins.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) for the first package or hook that
    /// fails.
    #[cfg(feature = "plugins")]
    pub async fn apply_plugins_to_window(&self) -> Result<(), SeleniumBaseError> {
        match &self.plugins {
            Some(plugins) => plugins.prepare_window(self.webdriver()?).await,
            None => Ok(()),
        }
    }

    #[cfg(all(feature = "plugins", feature = "testing"))]
    pub(crate) fn test_plugin_parts(
        &self,
    ) -> Option<(
        &seleniumbase_rs_plugin::PluginSet,
        Option<Box<dyn seleniumbase_rs_plugin::PageHandle + Send + Sync + '_>>,
    )> {
        self.plugins
            .as_ref()
            .map(|plugins| plugins.test_parts(self.driver.as_ref()))
    }

    /// Lets go of the driver without ending its session: the browser stays
    /// open for the next test.
    pub(super) fn keep_browser_open(&mut self) {
        // The next lease starts a login client of its own.
        self.invalidate_direct_ws();
        self.proxy_login = None;
        self.cdp = None;
        if let Some(driver) = self.driver.take() {
            let _ = driver.leak();
        }
    }

    /// Closes the browser session and any auto-started driver process.
    ///
    /// A session on a browser kept for reuse gives the browser back instead,
    /// open, for the next test.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if closing the active driver session or
    /// CDP browser fails.
    #[instrument(skip(self))]
    pub async fn quit(&mut self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.take() {
            return page.close_browser().await;
        }
        if let Some(lease) = self.reuse.take() {
            info!("giving the browser back for reuse");
            self.keep_browser_open();
            drop(lease);
            return Ok(());
        }
        info!("quitting browser session");
        self.invalidate_direct_ws();
        if let Some(sidecar) = self.proxy_login.take() {
            sidecar.close().await;
        }
        // The plugins hear it while the browser still runs.
        #[cfg(feature = "plugins")]
        if let Some(plugins) = self.plugins.take() {
            plugins.close().await;
        }
        let attached_debugger = std::mem::replace(&mut self.attached_debugger, false);
        if let Some(driver) = self.driver.take() {
            if attached_debugger
                && let Err(error) = CdpClient::new(&driver)
                    .execute("Browser.close", json!({}))
                    .await
            {
                tracing::debug!(%error, "failed to close attached CDP browser on quit");
            }
            driver.quit().await?;
        }
        if let Some(mut process) = self.driver_process.take() {
            process.kill();
        }
        // The browser is gone, so its screen can be too.
        self.virtual_display = None;
        Ok(())
    }
}

impl Drop for BrowserSession {
    /// Best-effort cleanup when a session is dropped without an explicit
    /// `quit()` call. This improves disposability (Twelve-Factor IX) by
    /// reducing leaked browser/driver processes in short-lived scripts.
    fn drop(&mut self) {
        if self.reuse.is_some() {
            // The browser stays open; the lease, dropped with the session,
            // gives it back.
            self.keep_browser_open();
            return;
        }
        if self.driver.is_none() {
            return;
        }
        self.invalidate_direct_ws();
        let attached_debugger = std::mem::replace(&mut self.attached_debugger, false);
        let driver = self.driver.take();
        let process = self.driver_process.take();
        let virtual_display = self.virtual_display.take();
        #[cfg(feature = "plugins")]
        let plugins = self.plugins.take();
        // `drop` cannot await, so the cleanup runs in the background. It is
        // registered so a program that exits next can wait for it with
        // `common::shutdown::drain_cleanups`.
        crate::common::shutdown::spawn_cleanup(async move {
            #[cfg(feature = "plugins")]
            if let Some(plugins) = plugins {
                plugins.close().await;
            }
            if let Some(driver) = driver {
                if attached_debugger
                    && let Err(error) = CdpClient::new(&driver)
                        .execute("Browser.close", json!({}))
                        .await
                {
                    tracing::debug!(%error, "failed to close attached CDP browser during drop");
                }
                if let Err(error) = driver.quit().await {
                    tracing::debug!(%error, "failed to quit WebDriver session during drop");
                }
            }
            if let Some(mut process) = process {
                process.kill();
            }
            drop(virtual_display);
        });
    }
}
