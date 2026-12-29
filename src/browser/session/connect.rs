//! Starting a session: `connect`, a new browser, a leased one, and a direct
//! CDP attachment, with the proxy login that goes with them.

use std::sync::Mutex;

use serde_json::Value;
use thirtyfour::prelude::WebDriver;
use tracing::{debug, info, warn};

use crate::base::config::BrowserConfig;
use crate::base::devtools::CdpClient;
use crate::base::options::LaunchSwitch;
use crate::base::virtual_display::XvfbProcess;
use crate::browser::proxy_auth;
use crate::browser::reuse::{self, Lease, ReuseKey, SessionAddress};
use crate::error::SeleniumBaseError;

use super::browser_session::{BrowserSession, PageSlot};
use super::emulation::{ad_block_commands, launch_emulation_commands, mobile_commands};
use super::launch::{
    apply_window_rect, connect_driver, resolve_remote_debug, start_virtual_display,
    validate_mode_support,
};

/// Enables WebDriver BiDi on Firefox configurations that require it (authenticated proxy
/// or ad-block).
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) when proxy or
/// PAC URL settings are invalid or request proxy credentials against a remote grid.
pub(super) fn normalize_firefox_bidi(config: &mut BrowserConfig) -> Result<(), SeleniumBaseError> {
    if config.browser.kind != crate::base::kind::Browser::Firefox {
        return Ok(());
    }
    if config.browser.ad_block || proxy_auth::login_for(config)?.is_some() {
        config.session.bidi = true;
    }
    Ok(())
}

impl BrowserSession {
    /// Starts a browser for `config` on a reused browser, or on a new one that is then kept
    /// for reuse.
    pub(super) async fn connect_reused(
        mut config: BrowserConfig,
    ) -> Result<Self, SeleniumBaseError> {
        normalize_firefox_bidi(&mut config)?;
        let key = ReuseKey::of(&config);
        while let Some((lease, address)) = reuse::lease_idle(&key) {
            match reuse::attach(&config, &address).await {
                Ok(driver) => {
                    debug!(session = %address.session_id, "reusing a browser");
                    return Self::attached_with_login(
                        &config,
                        driver,
                        lease,
                        &address.capabilities,
                    )
                    .await;
                }
                Err(error) => {
                    warn!(
                        %error,
                        session = %address.session_id,
                        "a browser kept for reuse cannot be used again; closing it"
                    );
                    lease.discard();
                }
            }
        }
        let mut session = Self::connect_new(config).await?;
        session.share(key);
        Ok(session)
    }

    /// Starts a browser for `config` and connects to it, whatever its reuse
    /// setting says.
    pub(crate) async fn connect_new(mut config: BrowserConfig) -> Result<Self, SeleniumBaseError> {
        if config.cdp_url.is_some() || config.cdp_discovery {
            return Self::connect_cdp(&config).await;
        }
        info!(browser = ?config.browser.kind, headless = config.browser.headless, "connecting browser session");
        let (remote_debug, ad_block) = refuse_what_cannot_work(&mut config)?;
        let virtual_display = start_virtual_display(&config).await?;
        let (driver, driver_process) =
            connect_driver(&config, virtual_display.as_ref().map(XvfbProcess::display)).await?;
        place_window(&driver, &config).await?;
        let cdp = if config.is_cdp_enabled() {
            Some(CdpClient::new(&driver))
        } else {
            None
        };
        let real_webdriver = reuse::is_real_webdriver(&driver);
        if real_webdriver
            && let Some(wait) = crate::config::RuntimeConfig::configured_implicit_wait_from_env()
        {
            driver.set_implicit_wait_timeout(wait).await?;
        }

        let mut session = Self {
            driver: Some(driver),
            cdp,
            external_page: PageSlot::default(),
            frames: Mutex::new(Vec::new()),

            driver_process,
            virtual_display,
            mobile: mobile_commands(&config),
            emulation: launch_emulation_commands(&config),
            remote_debug,
            proxy_login: None,
            ad_block,
            reuse: None,
            attached_debugger: false,
            js_probe_supported: std::sync::atomic::AtomicBool::new(real_webdriver),
            fast_cdp_screenshot: std::sync::atomic::AtomicBool::new(
                real_webdriver && config.browser.kind.is_chromium_based(),
            ),
            direct_ws_supported: std::sync::atomic::AtomicBool::new(
                real_webdriver && config.browser.kind.is_chromium_based(),
            ),
            direct_page_ws: Mutex::new(None),
            #[cfg(feature = "plugins")]
            plugins: None,
        };
        // The proxy must be answerable before the first page loads.
        if let Err(error) = session.begin_proxy_login(&config).await {
            if let Err(quit_error) = session.quit().await {
                tracing::warn!(%quit_error, "failed to quit session after proxy login error");
            }
            return Err(error);
        }
        session.initialize_mode(&config).await?;
        info!("browser session connected");
        Ok(session)
    }

    /// A session on a browser leased for reuse, which was set up when it
    /// started and has just been cleaned: its mode is not set up again.
    pub(crate) fn attached(
        config: &BrowserConfig,
        driver: WebDriver,
        lease: Lease,
    ) -> Result<Self, SeleniumBaseError> {
        let ad_block = match ad_block_commands(config) {
            Ok(commands) => commands,
            Err(error) => {
                // The browser stays open for the next test.
                let _ = driver.leak();
                return Err(error);
            }
        };
        let cdp = config.is_cdp_enabled().then(|| CdpClient::new(&driver));
        let real_webdriver = reuse::is_real_webdriver(&driver);
        Ok(Self {
            driver: Some(driver),
            cdp,
            external_page: PageSlot::default(),
            frames: Mutex::new(Vec::new()),

            driver_process: None,
            virtual_display: None,
            ad_block,
            reuse: Some(lease),
            mobile: mobile_commands(config),
            emulation: launch_emulation_commands(config),
            remote_debug: config.browser.debugging_port,
            proxy_login: None,
            attached_debugger: false,
            js_probe_supported: std::sync::atomic::AtomicBool::new(real_webdriver),
            fast_cdp_screenshot: std::sync::atomic::AtomicBool::new(
                real_webdriver && config.browser.kind.is_chromium_based(),
            ),
            direct_ws_supported: std::sync::atomic::AtomicBool::new(
                real_webdriver && config.browser.kind.is_chromium_based(),
            ),
            direct_page_ws: Mutex::new(None),
            #[cfg(feature = "plugins")]
            plugins: None,
        })
    }

    /// Keeps the browser of this new session for reuse under `key`, held by
    /// this session. The registry takes the driver process and the virtual
    /// display, which live as long as the browser.
    pub(crate) fn share(&mut self, key: ReuseKey) {
        let Some(driver) = self.driver.as_ref() else {
            return;
        };
        let handle = driver.handle();
        let address = SessionAddress {
            server_url: handle.server_url().to_string(),
            session_id: handle.session_id().to_string(),
            capabilities: serde_json::to_value(handle.capabilities()).unwrap_or(Value::Null),
        };
        self.reuse = Some(reuse::register(
            key,
            address,
            self.driver_process.take(),
            self.virtual_display.take(),
        ));
    }

    /// [`attached`](Self::attached), then the proxy login of `config`, if it has
    /// one, read from the `capabilities` the browser was created with.
    ///
    /// A browser kept for reuse was set up by the session that started it, but
    /// the client that answers a proxy's password prompts lives as long as one
    /// session, so each lease starts its own.
    pub(crate) async fn attached_with_login(
        config: &BrowserConfig,
        driver: WebDriver,
        lease: Lease,
        capabilities: &Value,
    ) -> Result<Self, SeleniumBaseError> {
        let mut session = Self::attached(config, driver, lease)?;
        session.begin_proxy_login_with(config, capabilities).await?;
        Ok(session)
    }

    /// Connects through the pure engine's existing config, identity and plugin bridge.
    pub(super) async fn connect_cdp(config: &BrowserConfig) -> Result<Self, SeleniumBaseError> {
        config.validate()?;
        if config.session.reuse || config.recorder_mode() {
            return Err(SeleniumBaseError::invalid_config(
                "direct CDP attachment does not support WebDriver session reuse or Recorder Mode: the recorder reads the browser through a driver, so record on a WebDriver session",
            ));
        }
        let options = crate::sb_cdp::LaunchOptions::builder()
            .browser_config(config)
            .build()?;
        let target = options.cdp_target().map(str::to_owned);

        let browser = crate::sb_cdp::Browser::launch(options).await?;
        // Only the window that is picked is prepared: the app's others are
        // left as they are.
        let picked = match &target {
            Some(target) => browser.select_page(target).await,
            None => browser.default_page().await,
        };
        let page = match picked {
            Ok(page) => page,
            Err(error) => {
                browser.close().await?;
                return Err(error);
            }
        };
        let session = Self::disconnected();
        session.external_page.set(Some(page));
        Ok(session)
    }
}

/// DevTools commands, each with its parameters, sent to a window.
type DevtoolsCommands = Vec<(&'static str, Value)>;

/// Everything that can be refused is, before a browser starts: the settings,
/// the mode, a proxy login a remote grid cannot be given, the remote debugging
/// port, and an ad-block list the browser cannot be given.
///
/// Returns the port the session will have for Chrome's remote debugger and the
/// DevTools commands of its ad block.
fn refuse_what_cannot_work(
    config: &mut BrowserConfig,
) -> Result<(Option<u16>, DevtoolsCommands), SeleniumBaseError> {
    config.validate()?;
    validate_mode_support(config)?;
    // A remote grid cannot be given a proxy login: refused before a browser starts.
    let _ = proxy_auth::login_for(config)?;
    normalize_firefox_bidi(config)?;
    let remote_debug = resolve_remote_debug(config)?;
    // Worked out first, so a list the browser cannot be given is refused
    // before a browser starts.
    let ad_block = ad_block_commands(config)?;
    Ok((remote_debug, ad_block))
}

/// Gives the window of a running session the geometry the settings ask for,
/// where the browser cannot be given it at launch.
async fn place_window(driver: &WebDriver, config: &BrowserConfig) -> Result<(), SeleniumBaseError> {
    // Chromium takes its window geometry as launch arguments; the
    // others have to be told once they are running.
    if config.browser.kind.is_chromium_based() {
        return Ok(());
    }
    apply_window_rect(driver, &config.browser).await?;
    // Chromium is given `--start-maximized`; the others are asked once
    // they are running, and only when they have a window.
    if config.browser.has(LaunchSwitch::Maximize) && !config.browser.headless {
        driver.maximize_window().await?;
    }
    Ok(())
}
