//! The DevTools Protocol side of a session: the CDP client, the commands sent
//! through it, the undetected mode, and the pure CDP page of an external
//! attachment.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use futures_util::StreamExt;
use serde_json::{Value, json};
use thirtyfour::bidi::events::BeforeRequestSent;
use tokio::task::JoinHandle;

use crate::base::config::BrowserConfig;
use crate::base::devtools::CdpClient;
use crate::base::options::{CdpEvent, NetworkThrottle};
use crate::browser::proxy_auth::{self, ProxyAuthSidecar};
use crate::cookie::Cookie;
use crate::error::SeleniumBaseError;
use crate::sb_cdp::DevToolsEndpoint;
use crate::undetected::uc;

use super::bidi::{GeolocationCoordinates, InterceptGuard, InterceptPhase};
use super::browser_session::BrowserSession;

#[derive(Clone, Copy)]
enum BidiNetworkMode {
    Online,
    Offline,
}

struct BidiOfflineHandle {
    guard: InterceptGuard,
    task: JoinHandle<()>,
}

fn bidi_offline_registry() -> &'static Mutex<BTreeMap<String, BidiOfflineHandle>> {
    static REGISTRY: OnceLock<Mutex<BTreeMap<String, BidiOfflineHandle>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// How long [`BrowserSession::devtools_endpoint`] waits for a driver's browser
/// to answer its `/json/version` probe.
const DEVTOOLS_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// What the drivers of the browsers that have no DevTools channel report as their
/// `browserName`, compared as lower-case prefixes (Safari Technology Preview is a Safari).
const BROWSERS_WITHOUT_DEVTOOLS: [&str; 3] = ["firefox", "safari", "internet explorer"];

/// Replaces headless Chromium product tokens (`HeadlessChrome`, `HeadlessEdg`)
/// with their headed counterparts (`Chrome`, `Edg`). Returns `None` if neither
/// headless token is present.
fn scrub_headless_user_agent(ua: &str) -> Option<String> {
    if !ua.contains("HeadlessChrome") && !ua.contains("HeadlessEdg") {
        return None;
    }
    Some(
        ua.replace("HeadlessChrome", "Chrome")
            .replace("HeadlessEdg", "Edg"),
    )
}

impl BrowserSession {
    /// A DevTools Protocol client for this session, whatever its
    /// [`DriverMode`](crate::browser::config::DriverMode): the commands go
    /// through the driver's `/goog/cdp/execute` passthrough, so no mode has to
    /// be switched on. Chromium sessions only; the driver of another browser
    /// answers the commands with an error.
    ///
    /// [`execute_cdp_with_params`](Self::execute_cdp_with_params) needs the
    /// `cdp` or `uc` mode; this is what Recorder Mode uses instead.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) for a session that is not
    /// connected. A command the browser refuses through the client is
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver).
    pub fn devtools(&self) -> Result<CdpClient, SeleniumBaseError> {
        let driver = self.driver.as_ref().ok_or_else(|| {
            SeleniumBaseError::unsupported("the session has no browser driver".to_owned())
        })?;
        Ok(CdpClient::new(driver))
    }

    /// The DevTools endpoint of the browser this session drives: the addresses
    /// another DevTools client attaches to (Python's `get_endpoint_url()`),
    /// such as a Playwright client (`PlaywrightSidecar::connect`).
    ///
    /// A direct CDP attachment answers the endpoint of its browser. A
    /// WebDriver Chromium session reads the `debuggerAddress` its driver
    /// reported and asks that address for the browser's WebSocket address
    /// (`/json/version`).
    ///
    /// # Errors
    ///
    /// [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) after [`quit`](Self::quit).
    /// [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) when the driver reported no
    /// `debuggerAddress` (Firefox, Safari, a grid that hides it), as
    /// [`devtools`](Self::devtools) does for a session that is not connected.
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) when that address does not answer or
    /// advertises no WebSocket.
    pub async fn devtools_endpoint(&self) -> Result<DevToolsEndpoint, SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return Ok(page.devtools_endpoint());
        }
        let capabilities =
            serde_json::to_value(self.webdriver()?.handle().capabilities()).unwrap_or(Value::Null);
        let address = proxy_auth::debugger_address(&capabilities).ok_or_else(|| {
            SeleniumBaseError::unsupported(
                "the driver reported no DevTools address (debuggerAddress): only a Chromium \
             session has an endpoint to share"
                    .to_owned(),
            )
        })?;
        let address = if address.contains("://") {
            address
        } else {
            format!("http://{address}")
        };
        let (endpoint, _version) =
            crate::sb_cdp::endpoint::resolve(&address, DEVTOOLS_PROBE_TIMEOUT).await?;
        Ok(endpoint)
    }

    /// The pure CDP tab of an external attachment, or `None` for WebDriver.
    /// Provides the full page/browser API, including attach-compatible plugins.
    ///
    /// ```no_run
    /// use seleniumbase_rs::{BrowserConfig, BrowserSession};
    /// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let mut session = BrowserSession::connect(
    ///     BrowserConfig::builder().cdp_url("http://127.0.0.1:9222").build()?
    /// ).await?;
    /// if let Some(page) = session.pure_cdp_page() {
    ///     page.locator("#save").click().await?;
    /// }
    /// session.quit().await?;
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn pure_cdp_page(&self) -> Option<crate::sb_cdp::Page> {
        self.external_page.get()
    }

    /// Enables the Page and Network CDP domains.
    ///
    /// The Runtime domain stays off on purpose: enabling it is a well-known
    /// bot-detection tell. See [`CdpClient::enable_default_domains`].
    ///
    /// [`CdpClient::enable_default_domains`]: crate::browser::devtools::CdpClient::enable_default_domains
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) when CDP or UC mode is not
    /// enabled, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling the domains
    /// fails.
    pub async fn activate_cdp_mode(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            for method in crate::base::devtools::DEFAULT_DOMAIN_COMMANDS {
                page.execute(method, json!({})).await?;
            }
            return Ok(());
        }
        let cdp = self.cdp_client()?;
        cdp.enable_default_domains().await?;
        Ok(())
    }

    /// Executes a CDP command without parameters.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) when CDP or UC mode is not
    /// enabled, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects
    /// the command.
    pub async fn execute_cdp(&self, method: &str) -> Result<Value, SeleniumBaseError> {
        if self.external_page.is_some() {
            return self.execute_cdp_with_params(method, json!({})).await;
        }
        let cdp = self.cdp_client()?;
        cdp.execute(method, json!({})).await
    }

    /// Executes a CDP command with JSON parameters.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) when CDP or UC mode is not
    /// enabled, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects
    /// the command.
    pub async fn execute_cdp_with_params(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Value, SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.execute(method, params).await;
        }
        let cdp = self.cdp_client()?;
        cdp.execute(method, params).await
    }

    /// Clears the browser cache via CDP.
    ///
    /// Works in every [`DriverMode`](crate::browser::config::DriverMode) on Chromium
    /// (falling back to [`devtools`](Self::devtools) `/goog/cdp/execute` in plain
    /// WebDriver mode) and on direct CDP attachments.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) when no
    /// session is active, [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) on browsers
    /// without a DevTools channel (Firefox, Safari, IE), or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if clearing the cache fails.
    pub async fn clear_browser_cache(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            page.execute("Network.clearBrowserCache", json!({})).await?;
            return Ok(());
        }
        if let Some(cdp) = self.cdp.as_ref() {
            return cdp.clear_cache().await;
        }
        self.chromium_devtools("clearing the browser cache")?
            .clear_cache()
            .await
    }

    /// Clears all browser cookies via CDP.
    ///
    /// A session without a DevTools connection (plain WebDriver mode) clears the
    /// cookies of the current domain through WebDriver instead.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if clearing cookies fails.
    pub async fn clear_browser_cookies(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.cookies().clear().await;
        }
        match self.cdp_client() {
            Ok(cdp) => return cdp.clear_cookies().await,
            Err(error) => {
                tracing::debug!(%error, "CDP client unavailable for clear_browser_cookies; using WebDriver");
            }
        }
        self.webdriver()?
            .delete_all_cookies()
            .await
            .map_err(SeleniumBaseError::from)
    }

    /// Returns the cookies of the current page, the same [`Cookie`] in both modes.
    ///
    /// A session with a DevTools connection reads them with `Network.getCookies` for the
    /// current URL, as chromedriver does, so a frame of another origin adds none; a session
    /// without one (plain WebDriver mode) reads them through WebDriver. Either way these are
    /// the cookies the browser would send to the current URL, not every cookie it holds. A
    /// session cookie has no `expires`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) if DevTools refuses the command,
    /// [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) if the driver refuses to list the cookies, and
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if DevTools answers without a list of cookies.
    pub async fn cookies(&self) -> Result<Vec<Cookie>, SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            let url = page.url().await?;
            let response = page
                .execute("Network.getCookies", json!({ "urls": [url] }))
                .await?;
            let cookies = response["cookies"].as_array().ok_or_else(|| {
                SeleniumBaseError::cdp_driver(
                    "Network.getCookies answered no list of cookies".to_owned(),
                )
            })?;
            return Ok(cookies.iter().map(Cookie::from_protocol).collect());
        }
        match self.cdp_client() {
            Ok(cdp) => {
                let url = self.webdriver()?.current_url().await?;
                let response = cdp.cookies(url.as_str()).await?;
                let cookies = response["cookies"].as_array().ok_or_else(|| {
                    SeleniumBaseError::cdp_driver(
                        "Network.getCookies answered no list of cookies".to_owned(),
                    )
                })?;
                return Ok(cookies.iter().map(Cookie::from_protocol).collect());
            }
            Err(error) => {
                tracing::debug!(%error, "CDP client unavailable for cookies; using WebDriver");
            }
        }
        let cookies = self.webdriver()?.get_all_cookies().await?;
        Ok(cookies.iter().map(Cookie::from_webdriver).collect())
    }

    /// Drains the DevTools Protocol events logged since the last call, oldest
    /// first (Python's `driver.get_log("performance")`).
    ///
    /// The log exists only when the session was started with
    /// [`cdp_events`](crate::BrowserConfigBuilder::cdp_events) (`--log-cdp-events`,
    /// `--uc-cdp-events`); chromedriver keeps nothing otherwise and the result
    /// is an error from the driver. Entries that are not events are skipped.
    ///
    /// # Errors
    ///
    /// Returns the driver's error when it keeps no `performance` log.
    pub async fn cdp_events(&self) -> Result<Vec<CdpEvent>, SeleniumBaseError> {
        if self.external_page.is_some() {
            return Err(SeleniumBaseError::unsupported(
                "cdp_events reads the performance log of a driver, which a direct CDP attachment \
             has none of: subscribe to the tab's protocol events with `Page::events()` \
             (`BaseCase::devtools_endpoint()` reaches the browser)"
                    .to_owned(),
            ));
        }

        let entries = self.webdriver()?.get_log("performance").await?;
        Ok(entries
            .iter()
            .filter_map(|entry| CdpEvent::from_log_message(&entry.message, entry.timestamp))
            .collect())
    }

    /// Dispatches a CDP mouse click at `(x, y)`.
    ///
    /// Works in every [`DriverMode`](crate::browser::config::DriverMode) on Chromium
    /// (falling back to [`devtools`](Self::devtools) `/goog/cdp/execute` in plain
    /// WebDriver mode) and on direct CDP attachments.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) when no
    /// session is active, [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) on browsers
    /// without a DevTools channel, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if
    /// dispatching the mouse events fails.
    pub async fn cdp_mouse_click(&self, x: f64, y: f64) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.mouse().click(crate::sb_cdp::Point { x, y }).await;
        }
        if let Some(cdp) = self.cdp.as_ref() {
            return cdp.mouse_click(x, y).await;
        }
        self.chromium_devtools("dispatching a CDP mouse click")?
            .mouse_click(x, y)
            .await
    }

    /// Inserts `text` via CDP without element focus.
    ///
    /// Works in every [`DriverMode`](crate::browser::config::DriverMode) on Chromium
    /// (falling back to [`devtools`](Self::devtools) `/goog/cdp/execute` in plain
    /// WebDriver mode) and on direct CDP attachments.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) when no
    /// session is active, [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) on browsers
    /// without a DevTools channel, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if
    /// dispatching keyboard input fails.
    pub async fn cdp_type_text(&self, text: &str) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.keyboard().insert_text(text).await;
        }
        if let Some(cdp) = self.cdp.as_ref() {
            return cdp.keyboard_insert_text(text).await;
        }
        self.chromium_devtools("inserting text via CDP")?
            .keyboard_insert_text(text)
            .await
    }

    /// Slows the network of the window the session is on, cuts it off, or puts it back, as
    /// `throttle` says. The default [`NetworkThrottle`] changes nothing, so it ends a throttle.
    ///
    /// It works in every [`DriverMode`](crate::browser::config::DriverMode), the plain WebDriver
    /// mode included, on a Chromium browser: `Network.enable` and then
    /// `Network.emulateNetworkConditions` go through the driver's `/goog/cdp/execute`
    /// passthrough ([`devtools`](Self::devtools)), so no mode has to be switched on. A session
    /// attached over CDP sends them to its own tab. The throttle belongs to the window it was
    /// set on, as the rest of the DevTools emulation does: the session does not repeat it for a
    /// window it switches to.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported), naming the browser, for Firefox, Safari and Internet
    /// Explorer, whose drivers have no DevTools channel.
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses a command.
    /// [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) after [`quit`](Self::quit).
    pub async fn set_network_throttle(
        &self,
        throttle: &NetworkThrottle,
    ) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.emulation().network_throttle(throttle).await;
        }
        if self.has_bidi_endpoint()
            && throttle.latency.is_zero()
            && throttle.download.is_none()
            && throttle.upload.is_none()
        {
            let mode = if throttle.offline {
                BidiNetworkMode::Offline
            } else {
                BidiNetworkMode::Online
            };
            return self.bidi_set_network_mode(mode).await;
        }
        self.require_devtools_channel()?;
        let cdp = self.devtools()?;
        for (method, params) in throttle.commands() {
            cdp.execute(method, params).await?;
        }
        Ok(())
    }

    async fn bidi_set_network_mode(&self, mode: BidiNetworkMode) -> Result<(), SeleniumBaseError> {
        let session_key = self.session_id().unwrap_or_default();
        if matches!(mode, BidiNetworkMode::Online) {
            let handle =
                crate::common::poison::locked(bidi_offline_registry()).remove(&session_key);
            if let Some(handle) = handle {
                handle.task.abort();
                handle.guard.remove().await?;
            }
            return Ok(());
        }
        if crate::common::poison::locked(bidi_offline_registry()).contains_key(&session_key) {
            return Ok(());
        }
        let bidi = self.bidi().await?;
        let mut events = bidi.subscribe::<BeforeRequestSent>().await?;
        let guard = bidi
            .network()
            .add_intercept(vec![InterceptPhase::BeforeRequestSent], None)
            .await?;
        let worker_bidi = bidi.clone();
        let task = tokio::spawn(async move {
            while let Some(event) = events.next().await {
                if event.is_blocked
                    && let Err(error) = worker_bidi.network().fail_request(event.request.id).await
                {
                    tracing::debug!(%error, "WebDriver BiDi offline failRequest failed");
                }
            }
        });
        crate::common::poison::locked(bidi_offline_registry())
            .insert(session_key, BidiOfflineHandle { guard, task });
        Ok(())
    }

    /// Returns the non-DevTools `browserName` if the active WebDriver session belongs
    /// to Firefox, Safari, or Internet Explorer; `Ok(None)` for Chromium or unknown drivers.
    fn non_devtools_browser_name(&self) -> Result<Option<String>, SeleniumBaseError> {
        let capabilities =
            serde_json::to_value(self.webdriver()?.handle().capabilities()).unwrap_or(Value::Null);
        let name = capabilities["browserName"].as_str().unwrap_or_default();
        let lowered = name.to_ascii_lowercase();
        if BROWSERS_WITHOUT_DEVTOOLS
            .iter()
            .any(|prefix| lowered.starts_with(prefix))
        {
            return Ok(Some(name.to_owned()));
        }
        Ok(None)
    }

    /// Whether the active WebDriver session has a Chromium DevTools passthrough channel.
    pub(crate) fn has_devtools_channel(&self) -> bool {
        matches!(self.non_devtools_browser_name(), Ok(None))
    }

    /// Whether the connected WebDriver reported a Firefox `browserName`.
    pub(crate) fn is_firefox_driver(&self) -> bool {
        let Ok(driver) = self.webdriver() else {
            return false;
        };
        let capabilities =
            serde_json::to_value(driver.handle().capabilities()).unwrap_or(Value::Null);
        capabilities["browserName"]
            .as_str()
            .is_some_and(|name| name.to_ascii_lowercase().starts_with("firefox"))
    }

    /// Refuses a session whose driver has no DevTools channel (Firefox, Safari, Internet
    /// Explorer), naming the browser the driver reported.
    fn require_devtools_channel(&self) -> Result<(), SeleniumBaseError> {
        self.require_devtools_channel_for("the network of its window cannot be throttled")
    }

    fn require_devtools_channel_for(&self, action: &str) -> Result<(), SeleniumBaseError> {
        if let Some(name) = self.non_devtools_browser_name()? {
            return Err(SeleniumBaseError::unsupported(format!(
                "{name} has no DevTools channel through WebDriver, so {action}; \
                 use a Chromium browser"
            )));
        }
        Ok(())
    }

    /// Returns a [`CdpClient`] for a Chromium WebDriver session in any driver mode,
    /// refusing browsers without a DevTools channel before sending anything.
    pub(crate) fn chromium_devtools(&self, action: &str) -> Result<CdpClient, SeleniumBaseError> {
        self.require_devtools_channel_for(&format!("{action} is unavailable"))?;
        self.devtools()
    }

    /// Sets the browser geolocation via CDP (all Chromium modes, including plain WebDriver)
    /// or WebDriver BiDi (`emulation.setGeolocationOverride`, e.g. Firefox BiDi).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) when no
    /// session is active, [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) on browsers
    /// without DevTools or BiDi (Safari, non-BiDi Firefox), or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) /
    /// [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) if the override fails.
    pub async fn set_geolocation(
        &self,
        latitude: f64,
        longitude: f64,
        accuracy: f64,
    ) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page
                .emulation()
                .geolocation(latitude, longitude, accuracy)
                .await;
        }
        if let Some(cdp) = self.cdp.as_ref() {
            return uc::override_geolocation(cdp, latitude, longitude, Some(accuracy)).await;
        }
        if self.non_devtools_browser_name()?.is_none() {
            let cdp = self.devtools()?;
            return uc::override_geolocation(&cdp, latitude, longitude, Some(accuracy)).await;
        }
        if self.has_bidi_endpoint() {
            return self
                .bidi_set_geolocation_override(Some(GeolocationCoordinates {
                    latitude,
                    longitude,
                    accuracy: Some(accuracy),
                    altitude: None,
                    altitude_accuracy: None,
                    heading: None,
                    speed: None,
                }))
                .await;
        }
        self.require_devtools_channel_for("geolocation cannot be overridden without BiDi")
    }

    /// Sets the browser timezone via CDP (all Chromium modes, including plain WebDriver)
    /// or WebDriver BiDi (`emulation.setTimezoneOverride`, e.g. Firefox BiDi).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) when no
    /// session is active, [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) on browsers
    /// without DevTools or BiDi (Safari, non-BiDi Firefox), or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) /
    /// [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) if the override fails.
    pub async fn set_timezone(&self, timezone_id: &str) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.emulation().timezone(timezone_id).await;
        }
        if let Some(cdp) = self.cdp.as_ref() {
            return uc::override_timezone(cdp, timezone_id).await;
        }
        if self.non_devtools_browser_name()?.is_none() {
            let cdp = self.devtools()?;
            return uc::override_timezone(&cdp, timezone_id).await;
        }
        if self.has_bidi_endpoint() {
            return self.bidi_set_timezone_override(Some(timezone_id)).await;
        }
        self.require_devtools_channel_for("timezone cannot be overridden without BiDi")
    }

    /// Applies UC stealth patches and user-agent overrides.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) when CDP or UC mode is not
    /// enabled, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling domains,
    /// injecting stealth scripts, or overriding the user agent fails.
    pub async fn enable_uc_mode(&self, config: &BrowserConfig) -> Result<(), SeleniumBaseError> {
        let cdp = self.cdp_client()?;
        cdp.enable_default_domains().await?;
        uc::apply_uc_stealth(cdp).await?;
        if let Some(user_agent) = config.browser.user_agent.as_deref() {
            uc::override_user_agent(cdp, user_agent, None, config.browser.lang.as_deref()).await?;
        } else if let Ok(version_info) = cdp.execute("Browser.getVersion", json!({})).await
            && let Some(ua) = version_info["userAgent"].as_str()
            && let Some(stealth_ua) = scrub_headless_user_agent(ua)
            && let Err(error) =
                uc::override_user_agent(cdp, &stealth_ua, None, config.browser.lang.as_deref())
                    .await
        {
            tracing::debug!(%error, "failed to override headless Chromium user agent");
        }
        // Also scrub any WebDriver markers from the current document for pages already loaded.
        match self.webdriver() {
            Ok(driver) => {
                if let Err(error) = driver
                    .execute(
                        "try { delete navigator.webdriver; } catch(e) {}",
                        Vec::new(),
                    )
                    .await
                {
                    tracing::debug!(%error, "failed to scrub navigator.webdriver from page");
                }
                if let Err(error) = driver
                    .execute(crate::undetected::uc::CLEAR_CDC_SCRIPT, Vec::new())
                    .await
                {
                    tracing::debug!(%error, "failed to clear cdc markers from page");
                }
            }
            Err(error) => {
                tracing::debug!(%error, "WebDriver client unavailable for document scrub");
            }
        }
        Ok(())
    }

    /// Sets up the modes `config` asks for on a session that has just
    /// connected: the CDP domains, the undetected-mode patches or the
    /// fingerprint, and the ad block and phone emulation of its first window.
    pub(super) async fn initialize_mode(
        &self,
        config: &BrowserConfig,
    ) -> Result<(), SeleniumBaseError> {
        if config.is_cdp_enabled() {
            self.activate_cdp_mode().await?;
        }
        if config.is_uc_enabled() || config.is_cdp_enabled() {
            self.enable_uc_mode(config).await?;
        }
        self.apply_ad_block().await?;
        self.apply_mobile_emulation().await?;
        self.apply_launch_emulation().await?;
        Ok(())
    }

    /// The session's DevTools client, kept for the CDP and UC modes.
    pub(super) fn cdp_client(&self) -> Result<&CdpClient, SeleniumBaseError> {
        self.cdp.as_ref().ok_or_else(|| {
            SeleniumBaseError::unsupported(
                "CDP is unavailable for this session. Enable mode cdp or uc.".to_owned(),
            )
        })
    }

    /// Starts answering the proxy's password prompts when `config` has a proxy
    /// with a login, reading the browser's DevTools address from the session's
    /// capabilities.
    pub(super) async fn begin_proxy_login(
        &mut self,
        config: &BrowserConfig,
    ) -> Result<(), SeleniumBaseError> {
        let capabilities = self.driver.as_ref().map_or(Value::Null, |driver| {
            serde_json::to_value(driver.handle().capabilities()).unwrap_or(Value::Null)
        });
        self.begin_proxy_login_with(config, &capabilities).await
    }

    /// [`begin_proxy_login`](Self::begin_proxy_login) with the capabilities
    /// given.
    pub(super) async fn begin_proxy_login_with(
        &mut self,
        config: &BrowserConfig,
        capabilities: &Value,
    ) -> Result<(), SeleniumBaseError> {
        let Some(credentials) = proxy_auth::login_for(config)? else {
            return Ok(());
        };
        if config.browser.kind == crate::base::kind::Browser::Firefox {
            let bidi = self.bidi().await.map_err(|error| {
                SeleniumBaseError::cdp_driver(format!(
                    "Firefox proxy authentication requires WebDriver BiDi (webSocketUrl): {error:#}"
                ))
                .with_source(error)
            })?;
            self.proxy_login = Some(ProxyAuthSidecar::attach_bidi(bidi, credentials).await?);
            return Ok(());
        }
        let address = proxy_auth::debugger_address(capabilities).ok_or_else(|| {
            SeleniumBaseError::cdp_driver(
                "the browser did not report a DevTools address (debuggerAddress), so its proxy \
                 cannot be logged in to",
            )
        })?;
        self.proxy_login = Some(ProxyAuthSidecar::attach(&address, credentials).await?);
        Ok(())
    }
}

#[cfg(test)]
mod endpoint_tests {
    use super::*;
    use crate::error::ErrorKind;
    use crate::sb_cdp::Browser;

    #[tokio::test]
    async fn a_direct_attachment_answers_the_endpoint_of_its_browser() {
        let (browser, _mock) = Browser::new_mocked();
        let page = browser.default_page().await.expect("a page on the mock");
        let session = BrowserSession::disconnected();
        session.external_page.set(Some(page));

        let endpoint = session
            .devtools_endpoint()
            .await
            .expect("an attachment has its browser's endpoint");
        // What `Browser::http_url` says of the mock (`tests/offline/sb_cdp_parity_mock.rs`).
        assert_eq!(endpoint.http_url(), "http://127.0.0.1:0");
        assert_eq!(endpoint, browser.devtools_endpoint());
    }

    #[tokio::test]
    async fn a_session_that_is_not_connected_has_no_endpoint() {
        let session = BrowserSession::disconnected();

        let error = session.devtools_endpoint().await.expect_err("no session");

        assert!(
            matches!(error.kind(), ErrorKind::SessionNotStarted),
            "{error:?}"
        );
    }
}

/// `set_network_throttle` against the mock WebDriver in `webdriver_support` (no
/// browser): which DevTools commands a session sends, in which modes, and what
/// it answers when it cannot send them.
#[cfg(test)]
mod network_throttle_tests {
    use crate::error::ErrorKind;
    use std::time::Duration;

    use super::*;
    use crate::base::config::DriverMode;
    use crate::base::options::NetworkThrottle;
    use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};
    use crate::sb_cdp::Browser;

    fn slow() -> NetworkThrottle {
        NetworkThrottle {
            offline: false,
            latency: Duration::from_millis(400),
            download: Some(200_000),
            upload: Some(94_000),
        }
    }

    fn slow_params() -> Value {
        json!({
            "offline": false,
            "latency": 400,
            "downloadThroughput": 200_000,
            "uploadThroughput": 94_000,
        })
    }

    /// A driver of the browser called `browser_name` that answers every command.
    fn driver_of(browser_name: &str) -> MockWebDriver {
        MockWebDriver::start(json!({ "browserName": browser_name }), |_| {
            Reply::Value(json!({}))
        })
    }

    /// A session on `driver` that starts no driver of its own.
    fn config_for(driver: &MockWebDriver) -> BrowserConfig {
        let mut config = BrowserConfig::builder()
            .webdriver_url(driver.url())
            .build()
            .expect("a valid config");
        config.session.auto_start_driver = false;
        config
    }

    /// The bodies of the commands the driver's DevTools channel was sent.
    fn devtools_commands(driver: &MockWebDriver) -> Vec<Value> {
        driver
            .requests("/goog/cdp/execute")
            .into_iter()
            .map(|request| request.body)
            .collect()
    }

    #[tokio::test]
    async fn plain_webdriver_mode_throttles_through_the_drivers_devtools_channel() {
        let driver = driver_of("chrome");
        let config = config_for(&driver)
            .into_builder()
            .mode(DriverMode::WebDriver)
            .build()
            .expect("a valid config");
        let mut session = BrowserSession::connect(config).await.expect("connects");

        session
            .set_network_throttle(&slow())
            .await
            .expect("the commands are sent without CDP mode");

        assert_eq!(
            devtools_commands(&driver),
            [
                json!({ "cmd": "Network.enable", "params": {} }),
                json!({ "cmd": "Network.emulateNetworkConditions", "params": slow_params() }),
            ]
        );
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn the_cdp_mode_sends_the_same_command() {
        let driver = driver_of("chrome");
        let config = config_for(&driver)
            .into_builder()
            .mode(DriverMode::Cdp)
            .build()
            .expect("a valid config");
        let mut session = BrowserSession::connect(config).await.expect("connects");

        session
            .set_network_throttle(&slow())
            .await
            .expect("the commands are sent");

        let emulated: Vec<_> = devtools_commands(&driver)
            .into_iter()
            .filter(|command| command["cmd"] == "Network.emulateNetworkConditions")
            .collect();
        assert_eq!(
            emulated,
            [json!({ "cmd": "Network.emulateNetworkConditions", "params": slow_params() })]
        );
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn every_chromium_driver_is_sent_the_commands() {
        for browser_name in ["chrome", "msedge", "chromium"] {
            let driver = driver_of(browser_name);
            let mut session = BrowserSession::connect(config_for(&driver))
                .await
                .expect("connects");

            session
                .set_network_throttle(&NetworkThrottle::default())
                .await
                .unwrap_or_else(|error| panic!("{browser_name}: {error:?}"));

            assert_eq!(devtools_commands(&driver).len(), 2, "{browser_name}");
            session.quit().await.expect("quits");
        }
    }

    #[tokio::test]
    async fn a_command_the_browser_refuses_is_a_cdp_driver_error() {
        let driver = MockWebDriver::start(json!({ "browserName": "chrome" }), |request| {
            if request.path == "/goog/cdp/execute"
                && request.body["cmd"] == "Network.emulateNetworkConditions"
            {
                Reply::Error(500, "unknown error")
            } else {
                Reply::Value(json!({}))
            }
        });
        let mut session = BrowserSession::connect(config_for(&driver))
            .await
            .expect("connects");

        let error = session
            .set_network_throttle(&slow())
            .await
            .expect_err("the browser refuses");

        assert!(matches!(error.kind(), ErrorKind::CdpDriver(_)), "{error:?}");
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn a_browser_without_a_devtools_channel_is_refused_by_name_and_sent_nothing() {
        for browser_name in ["firefox", "Safari", "internet explorer"] {
            let driver = driver_of(browser_name);
            let mut session = BrowserSession::connect(config_for(&driver))
                .await
                .expect("connects");

            let error = session
                .set_network_throttle(&slow())
                .await
                .expect_err("no DevTools channel");

            assert!(
                matches!(error.kind(), ErrorKind::Unsupported(reason) if reason.contains(browser_name)),
                "{browser_name}: {error:?}"
            );
            assert!(devtools_commands(&driver).is_empty(), "{browser_name}");
            session.quit().await.expect("quits");
        }
    }

    #[tokio::test]
    async fn a_direct_attachment_throttles_its_own_tab() {
        let (browser, mock) = Browser::new_mocked();
        let page = browser.default_page().await.expect("a page on the mock");
        let session = BrowserSession::disconnected();
        session.external_page.set(Some(page));

        session
            .set_network_throttle(&slow())
            .await
            .expect("the tab takes it");

        let sent: Vec<_> = mock
            .calls()
            .into_iter()
            .filter(|call| call.method.starts_with("Network."))
            .map(|call| (call.method, call.params))
            .collect();
        assert_eq!(
            sent,
            [
                ("Network.enable".to_owned(), json!({})),
                ("Network.emulateNetworkConditions".to_owned(), slow_params()),
            ]
        );
    }

    #[test]
    fn scrub_headless_user_agent_handles_chrome_and_edge() {
        assert_eq!(
            scrub_headless_user_agent("Mozilla/5.0 HeadlessChrome/139.0.0.0 Safari/537.36")
                .as_deref(),
            Some("Mozilla/5.0 Chrome/139.0.0.0 Safari/537.36")
        );
        assert_eq!(
            scrub_headless_user_agent(
                "Mozilla/5.0 Chrome/139.0.0.0 Safari/537.36 HeadlessEdg/139.0.3405.86"
            )
            .as_deref(),
            Some("Mozilla/5.0 Chrome/139.0.0.0 Safari/537.36 Edg/139.0.3405.86")
        );
        assert_eq!(
            scrub_headless_user_agent(
                "Mozilla/5.0 HeadlessChrome/139.0.0.0 Safari/537.36 HeadlessEdg/139.0.3405.86"
            )
            .as_deref(),
            Some("Mozilla/5.0 Chrome/139.0.0.0 Safari/537.36 Edg/139.0.3405.86")
        );
        assert_eq!(
            scrub_headless_user_agent(
                "Mozilla/5.0 Chrome/139.0.0.0 Safari/537.36 Edg/139.0.3405.86"
            ),
            None
        );
    }

    #[tokio::test]
    async fn plain_webdriver_chromium_falls_back_to_devtools_for_cdp_helpers() {
        let driver = driver_of("chrome");
        let config = config_for(&driver)
            .into_builder()
            .mode(DriverMode::WebDriver)
            .build()
            .expect("valid config");
        let mut session = BrowserSession::connect(config).await.expect("connects");

        session
            .clear_browser_cache()
            .await
            .expect("clear_browser_cache via devtools");
        session
            .cdp_mouse_click(12.0, 34.0)
            .await
            .expect("cdp_mouse_click via devtools");
        session
            .cdp_type_text("hello")
            .await
            .expect("cdp_type_text via devtools");
        session
            .set_geolocation(37.77, -122.42, 15.0)
            .await
            .expect("set_geolocation via devtools");
        session
            .set_timezone("America/Los_Angeles")
            .await
            .expect("set_timezone via devtools");

        let cmds: Vec<String> = devtools_commands(&driver)
            .into_iter()
            .filter_map(|body| body["cmd"].as_str().map(str::to_owned))
            .collect();
        assert!(
            cmds.contains(&"Network.clearBrowserCache".to_owned()),
            "{cmds:?}"
        );
        assert!(
            cmds.contains(&"Input.dispatchMouseEvent".to_owned()),
            "{cmds:?}"
        );
        assert!(cmds.contains(&"Input.insertText".to_owned()), "{cmds:?}");
        assert!(
            cmds.contains(&"Emulation.setGeolocationOverride".to_owned()),
            "{cmds:?}"
        );
        assert!(
            cmds.contains(&"Emulation.setTimezoneOverride".to_owned()),
            "{cmds:?}"
        );
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn firefox_bidi_falls_back_for_geolocation_and_timezone() {
        use crate::common::webdriver_mock::MockBidiServer;

        let bidi = MockBidiServer::start(|_| Ok(json!({}))).await;
        let driver = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi.url() }),
            |_| Reply::Value(Value::Null),
        );
        let mut config = BrowserConfig::builder()
            .browser(crate::base::config::Browser::Firefox)
            .webdriver_url(driver.url())
            .bidi(true)
            .build()
            .expect("valid firefox bidi config");
        config.session.auto_start_driver = false;
        let mut session = BrowserSession::connect(config).await.expect("connects");

        session
            .set_geolocation(51.5, -0.12, 20.0)
            .await
            .expect("geolocation via Firefox BiDi");
        session
            .set_timezone("Europe/London")
            .await
            .expect("timezone via Firefox BiDi");

        assert!(devtools_commands(&driver).is_empty());
        let commands = bidi.commands();
        let methods: Vec<&str> = commands.iter().map(|c| c.method.as_str()).collect();
        assert_eq!(
            methods,
            [
                "emulation.setGeolocationOverride",
                "emulation.setTimezoneOverride",
            ]
        );
        assert_eq!(
            commands[0].params,
            json!({ "coordinates": { "latitude": 51.5, "longitude": -0.12, "accuracy": 20.0 } })
        );
        assert_eq!(commands[1].params, json!({ "timezone": "Europe/London" }));
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn non_bidi_firefox_and_safari_refuse_cdp_helpers_without_sending_devtools() {
        for browser_name in ["firefox", "Safari"] {
            let driver = driver_of(browser_name);
            let mut session = BrowserSession::connect(config_for(&driver))
                .await
                .expect("connects");

            for err in [
                session.clear_browser_cache().await.unwrap_err(),
                session.cdp_mouse_click(1.0, 2.0).await.unwrap_err(),
                session.cdp_type_text("x").await.unwrap_err(),
                session.set_geolocation(1.0, 2.0, 3.0).await.unwrap_err(),
                session.set_timezone("UTC").await.unwrap_err(),
            ] {
                assert!(
                    matches!(err.kind(), ErrorKind::Unsupported(msg) if msg.contains(browser_name)),
                    "{browser_name}: {err:?}"
                );
            }
            assert!(devtools_commands(&driver).is_empty(), "{browser_name}");
            session.quit().await.expect("quits");
        }
    }

    #[tokio::test]
    async fn enable_uc_mode_scrubs_headless_edge_user_agent() {
        let driver = MockWebDriver::start(json!({ "browserName": "msedge" }), |request| {
            if request.path.ends_with("/goog/cdp/execute")
                && request.body["cmd"] == "Browser.getVersion"
            {
                Reply::Value(json!({
                    "userAgent": "Mozilla/5.0 (Windows NT 10.0) AppleWebKit/537.36 HeadlessChrome/139.0.0.0 Safari/537.36 HeadlessEdg/139.0.3405.86"
                }))
            } else {
                Reply::Value(json!({}))
            }
        });
        let config = config_for(&driver)
            .into_builder()
            .mode(DriverMode::Uc)
            .build()
            .expect("valid uc config");
        let mut session = BrowserSession::connect(config).await.expect("connects");

        let override_cmd = devtools_commands(&driver)
            .into_iter()
            .find(|body| body["cmd"] == "Network.setUserAgentOverride")
            .expect("UA override sent");
        assert_eq!(
            override_cmd["params"]["userAgent"],
            "Mozilla/5.0 (Windows NT 10.0) AppleWebKit/537.36 Chrome/139.0.0.0 Safari/537.36 Edg/139.0.3405.86"
        );
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn firefox_proxy_login_attaches_bidi_auth_sidecar() {
        use crate::common::webdriver_mock::MockBidiServer;

        let (auth_tx, mut auth_rx) = tokio::sync::mpsc::channel(4);
        let bidi = MockBidiServer::start(move |cmd| match cmd.method.as_str() {
            "network.addIntercept" => Ok(json!({ "intercept": "auth-1" })),
            "network.continueWithAuth" => {
                let _ = auth_tx.try_send(cmd.params.clone());
                Ok(json!({}))
            }
            _ => Ok(json!({})),
        })
        .await;
        let driver = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi.url() }),
            |_| Reply::Value(Value::Null),
        );
        let mut config = BrowserConfig::builder()
            .browser(crate::base::config::Browser::Firefox)
            .webdriver_url(driver.url())
            .proxy("alice:secretpw@proxy.test:8080")
            .build()
            .expect("valid firefox proxy config");
        config.session.auto_start_driver = false;
        let mut session = BrowserSession::connect(config).await.expect("connects");

        assert!(session.proxy_login.is_some());
        let cmds = bidi.commands();
        assert!(
            cmds.iter().any(|c| c.method == "session.subscribe"),
            "{cmds:?}"
        );
        let intercept = cmds
            .iter()
            .find(|c| c.method == "network.addIntercept")
            .expect("auth intercept registered");
        assert_eq!(intercept.params["phases"], json!(["authRequired"]));

        bidi.send_event(
            "network.authRequired",
            json!({
                "context": "ctx-1",
                "request": { "request": "req-401", "method": "GET", "url": "https://origin.test/" },
                "response": { "url": "https://origin.test/", "status": 401, "statusText": "Unauthorized" },
                "timestamp": 1,
                "isBlocked": true
            }),
        );
        bidi.send_event(
            "network.authRequired",
            json!({
                "context": "ctx-1",
                "request": { "request": "req-407", "method": "GET", "url": "https://origin.test/" },
                "response": { "url": "https://origin.test/", "status": 407, "statusText": "Proxy Auth Required" },
                "timestamp": 2,
                "isBlocked": true
            }),
        );
        let first = auth_rx.recv().await.expect("first continueWithAuth");
        let second = auth_rx.recv().await.expect("second continueWithAuth");
        session.quit().await.expect("quits");

        assert_eq!(first["request"], "req-401");
        assert_eq!(first["action"], "default");
        assert_eq!(second["request"], "req-407");
        assert_eq!(second["action"], "provideCredentials");
        assert_eq!(second["credentials"]["username"], "alice");
        assert_eq!(second["credentials"]["password"], "secretpw");
    }

    #[tokio::test]
    async fn firefox_bidi_offline_toggle_registers_and_removes_intercept() {
        let (fail_tx, mut fail_rx) = tokio::sync::mpsc::channel::<Value>(4);
        let bidi = MockBidiServer::start(move |cmd| match cmd.method.as_str() {
            "network.addIntercept" => Ok(json!({ "intercept": "offline-1" })),
            "network.failRequest" => {
                let _ = fail_tx.try_send(cmd.params.clone());
                Ok(json!({}))
            }
            _ => Ok(json!({})),
        })
        .await;
        let driver = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi.url() }),
            |_| Reply::Value(Value::Null),
        );
        let mut config = BrowserConfig::builder()
            .browser(crate::base::config::Browser::Firefox)
            .webdriver_url(driver.url())
            .bidi(true)
            .build()
            .expect("valid firefox bidi config");
        config.session.auto_start_driver = false;
        let mut session = BrowserSession::connect(config).await.expect("connects");

        session
            .set_network_throttle(&NetworkThrottle {
                offline: true,
                ..NetworkThrottle::default()
            })
            .await
            .expect("offline succeeds on bidi");
        bidi.send_event(
            "network.beforeRequestSent",
            json!({
                "context": "ctx-1",
                "request": { "request": "req-off-1", "method": "GET", "url": "https://example.test/" },
                "timestamp": 1,
                "isBlocked": true,
                "intercepts": ["offline-1"]
            }),
        );
        let failed = fail_rx.recv().await.expect("failRequest emitted");
        assert_eq!(failed["request"], "req-off-1");

        session
            .set_network_throttle(&NetworkThrottle::default())
            .await
            .expect("online restores cleanly on bidi");
        session.quit().await.expect("quits");

        let cmds = bidi.commands();
        assert!(cmds.iter().any(|c| {
            c.method == "network.addIntercept" && c.params["phases"] == json!(["beforeRequestSent"])
        }));
        assert!(cmds.iter().any(|c| {
            c.method == "network.removeIntercept" && c.params["intercept"] == "offline-1"
        }));
    }
}
