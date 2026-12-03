//! Public session connection and reconnection entrypoints.

use tracing::instrument;

use crate::base::config::BrowserConfig;
use crate::error::SeleniumBaseError;

use super::browser_session::BrowserSession;

impl BrowserSession {
    /// Starts a browser for `config` and connects to it, or, with
    /// [`SessionSettings::reuse`](crate::browser::options::SessionSettings::reuse) on, attaches to a browser kept for
    /// reuse (see [`crate::browser::reuse`]).
    ///
    /// With browser plugins (feature `plugins`,
    /// `BrowserConfigBuilder::plugins`) the set is checked and `before_launch`
    /// runs before the browser is asked for; once it runs, `on_browser` and,
    /// for its window, the packages and `on_page_created`. A refusal or a hook
    /// that fails stops the session with [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) and
    /// closes a browser that was started.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for invalid settings,
    /// [`ErrorKind::BrowserLaunch`](crate::ErrorKind::BrowserLaunch) if the browser or driver cannot
    /// be started, [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if connecting to the session or proxy
    /// fails, and [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) if a plugin (feature `plugins`)
    /// refuses or fails during launch.
    #[instrument(skip(config))]
    pub async fn connect(config: BrowserConfig) -> Result<Self, SeleniumBaseError> {
        if config.cdp_url.is_some() || config.cdp_discovery {
            return Self::connect_cdp(&config).await;
        }
        #[cfg(feature = "plugins")]
        if !config.plugins().is_empty() {
            return Self::connect_with_plugins(config).await;
        }
        if config.session.reuse {
            return Self::connect_reused(config).await;
        }
        Self::connect_new(config).await
    }

    /// Disconnects the current WebDriver session and creates a fresh one.
    ///
    /// This is useful in undetected (UC) mode to obtain a clean session handle.
    /// When the new session started its own chromedriver, the previous
    /// chromedriver process is stopped, so reconnecting does not leak one each time.
    ///
    /// With browser plugins (feature `plugins`), the old browser's plugins
    /// hear it close, and the new browser goes through the hooks as
    /// [`connect`](Self::connect) describes, `before_launch` starting again
    /// from `config`.
    ///
    /// A direct CDP attachment (`cdp_url` or `cdp_discovery`) is attached to
    /// again, at the same endpoint: the old attachment is detached, the app
    /// keeps running, and no browser or driver is ever started.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for invalid configuration or
    /// missing CDP endpoints, [`ErrorKind::BrowserLaunch`](crate::ErrorKind::BrowserLaunch) if
    /// restarting the browser or driver fails, [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if detaching or reconnecting fails, and
    /// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) if a plugin hook (feature `plugins`) fails.
    pub async fn reconnect(&mut self, config: &BrowserConfig) -> Result<(), SeleniumBaseError> {
        if self.external_page.is_some() {
            return self.reconnect_cdp(config).await;
        }
        #[cfg(feature = "plugins")]
        if self.plugins.is_some() || !config.plugins().is_empty() {
            return self.reconnect_with_plugins(config).await;
        }
        self.reconnect_plain(config).await
    }
}
