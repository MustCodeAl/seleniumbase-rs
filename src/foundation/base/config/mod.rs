use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::base::options::{
    BrowserPlugins, BrowserSettings, DEFAULT_WEBDRIVER_URL, LaunchSwitch, SessionSettings,
};
use crate::base::run_settings::RunSettings;
use crate::base::test_settings::TestData;

/// The folders of a comma-separated list, as Chrome takes them (`--load-extension`,
/// `SB_EXTENSION_DIR`): trimmed, without the empty items.
pub(crate) fn split_extension_dirs(text: &str) -> Vec<PathBuf> {
    text.split(',')
        .map(str::trim)
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// The browser settings of a default [`BrowserConfig`]: matches [`BrowserSettings::default`]
/// (`headless = cfg!(target_os = "linux")`, aligned with `LaunchOptions` and `FirefoxBidiOptions`).
fn default_browser_settings() -> BrowserSettings {
    BrowserSettings::default()
}

use crate::error::SeleniumBaseError;

pub use crate::base::kind::{Browser, DriverMode};

/// Configuration for a browser session.
#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[non_exhaustive]
#[serde(deny_unknown_fields)]
pub struct BrowserConfig {
    /// What both engines start: the browser and its window, proxy, profile and switches.
    /// Set it with the [`BrowserConfigBuilder`] setters; a default configuration is headed on
    /// macOS/Windows and headless on Linux (`cfg!(target_os = "linux")`).
    #[serde(default = "default_browser_settings")]
    pub browser: BrowserSettings,
    /// What only a WebDriver session reads: the driver mode, the WebDriver server, reuse,
    /// capabilities, the driver version and more.
    #[serde(default)]
    pub session: SessionSettings,
    /// The run-wide demo, slow, message and timeout settings a test starts with; see
    /// [`run_settings`](BrowserConfigBuilder::run_settings). They do not change the browser, so they
    /// are not part of a reuse key, and they are not written to, or read from, a configuration
    /// file.
    #[serde(skip)]
    pub run: RunSettings,
    /// The data a run hands to its tests (`--env`, `--account`, `--data`, `--var1..3`,
    /// `--variables`); see [`TestData`]. A `BaseCase` made from the configuration reads it.
    /// It does not change the browser and is not written to, or read from, a configuration
    /// file.
    #[serde(skip)]
    pub test_data: TestData,
    /// Attach the pure CDP engine to this HTTP or browser WebSocket URL.
    /// An authenticated Tauri plugin URL discovers its debugger via `/cdp`.
    /// `BaseCase` uses its `cdp_*` methods; no local browser or driver is started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cdp_url: Option<String>,
    /// Discover CDP through the session's WebDriver URL (the authenticated Tauri plugin URL).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cdp_discovery: bool,
    /// The window `BaseCase` drives on a direct CDP attachment: a target id,
    /// or part of the window's URL. An app can own several windows and only
    /// the one that is picked is prepared (fingerprint, plugins); without a
    /// target it is the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cdp_target: Option<String>,
    /// The browser plugins whose hooks run when a session starts (ADR 004);
    /// see `BrowserConfigBuilder::plugins` (feature `plugins`). They are not
    /// written to, or read from, a configuration file.
    #[serde(skip)]
    pub plugins: BrowserPlugins,
}

/// `timeout` in whole seconds, rounded up: the WebDriver client and
/// `BaseCase` take seconds.
pub(crate) fn whole_seconds(timeout: std::time::Duration) -> u64 {
    timeout.as_secs() + u64::from(timeout.subsec_nanos() > 0)
}

// Written by hand: the proxy, the PAC URL and the WebDriver server URL may carry
// a password or a cloud provider's access key, and `{config:?}` must not print
// them.
impl std::fmt::Debug for BrowserConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The discovery URL holds a token in its path, which `without_credentials` keeps.
        let mut session = self.session.clone();
        if self.cdp_discovery && session.webdriver_url.is_some() {
            session.webdriver_url = Some("<configured>".to_owned());
        }
        f.debug_struct("BrowserConfig")
            .field("browser", &self.browser)
            .field("session", &session)
            .field("run", &self.run)
            .field("test_data", &self.test_data)
            .field("cdp_url", &self.cdp_url.as_ref().map(|_| "<configured>"))
            .field("cdp_discovery", &self.cdp_discovery)
            .field("cdp_target", &self.cdp_target)
            .field("plugins", &self.plugins)
            .finish()
    }
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self::base()
    }
}

impl BrowserConfig {
    /// A builder that starts from the default configuration (headed on macOS/Windows, headless on
    /// Linux, every other setting at its default); [`BrowserConfigBuilder::build`] returns the
    /// configuration.
    ///
    /// ```
    /// use seleniumbase_rs::BrowserConfig;
    ///
    /// let config = BrowserConfig::builder().headless(false).build()?;
    /// assert!(!config.browser.headless);
    /// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
    /// ```
    pub fn builder() -> BrowserConfigBuilder {
        BrowserConfigBuilder::new(Self::default())
    }

    /// A builder that starts from this configuration, such as one that
    /// `Settings::to_browser_config` or
    /// [`from_env`](Self::from_env) returned: only what a setter is called for changes.
    ///
    /// ```
    /// use seleniumbase_rs::{BrowserConfig, DriverMode};
    ///
    /// let loaded = BrowserConfig::from_env()?;
    /// let config = loaded.into_builder().mode(DriverMode::Uc).build()?;
    /// assert_eq!(config.session.mode, Some(DriverMode::Uc));
    /// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
    /// ```
    pub fn into_builder(self) -> BrowserConfigBuilder {
        BrowserConfigBuilder::new(self)
    }

    /// Build a `BrowserConfig` from the current process environment.
    ///
    /// This is the preferred constructor for deployable applications because
    /// it honors `SB_WEBDRIVER_URL`, `SB_CHROME_BIN` and `SB_REMOTE_WEBDRIVER_TIMEOUT`, which it
    /// reads as `Settings` reads them (a blank value is unset), without code changes per environment.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`from_vars`](Self::from_vars).
    pub fn from_env() -> Result<Self, SeleniumBaseError> {
        Self::from_vars(|name| std::env::var(name).ok())
    }

    /// [`from_env`](Self::from_env) reading the variables from `var`, which looks one up by
    /// name, instead of the process environment.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for an `SB_REMOTE_WEBDRIVER_TIMEOUT` that is not a
    /// number of seconds.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Self, SeleniumBaseError> {
        let mut built = Self::base();
        built.session.webdriver_url =
            crate::base::env_read::read_trimmed_with(&var, "SB_WEBDRIVER_URL")
                .filter(|url| url != DEFAULT_WEBDRIVER_URL);
        built.browser.executable_path =
            crate::base::env_read::read_trimmed_with(&var, "SB_CHROME_BIN")
                .map(std::path::PathBuf::from);
        built.session.remote_webdriver_timeout_seconds =
            crate::base::env_read::parse_with::<u64>(&var, "SB_REMOTE_WEBDRIVER_TIMEOUT")?;
        Ok(built)
    }

    fn base() -> Self {
        Self {
            browser: default_browser_settings(),
            session: SessionSettings::default(),
            run: RunSettings::default(),
            test_data: TestData::default(),
            cdp_url: None,
            cdp_discovery: false,
            cdp_target: None,
            plugins: BrowserPlugins::default(),
        }
    }

    /// Returns a headed Chrome configuration (`browser = Chrome`, `headless = false`).
    #[must_use]
    pub fn chrome() -> Self {
        let mut config = Self::base();
        config.browser.kind = Browser::Chrome;
        config.browser.headless = false;
        config
    }

    /// Returns a headless Chrome configuration (`browser = Chrome`, `headless = true`).
    #[must_use]
    pub fn chrome_headless() -> Self {
        let mut config = Self::base();
        config.browser.kind = Browser::Chrome;
        config.browser.headless = true;
        config
    }

    /// Returns a headed Firefox configuration (`browser = Firefox`, `headless = false`).
    #[must_use]
    pub fn firefox() -> Self {
        let mut config = Self::base();
        config.browser.kind = Browser::Firefox;
        config.browser.headless = false;
        config
    }

    /// Returns a headless Firefox configuration (`browser = Firefox`, `headless = true`).
    #[must_use]
    pub fn firefox_headless() -> Self {
        let mut config = Self::base();
        config.browser.kind = Browser::Firefox;
        config.browser.headless = true;
        config
    }

    /// Returns an undetected (UC) Chrome configuration (`browser = Chrome`, `mode = DriverMode::Uc`).
    #[must_use]
    pub fn uc() -> Self {
        let mut config = Self::base();
        config.browser.kind = Browser::Chrome;
        config.session.mode = Some(DriverMode::Uc);
        config
    }
}

impl BrowserConfig {
    /// Checks the settings that can be refused before anything starts: the
    /// proxy and the PAC URL, a login on a Firefox proxy, and `--browser=remote`
    /// without capabilities or a server. A session checks them itself when it
    /// connects; call this to fail early. [`BrowserConfigBuilder::build`] does not
    /// call it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) naming the setting. The
    /// message hides a proxy's password.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::BrowserConfig;
    ///
    /// let signed_in = BrowserConfig::builder().proxy("user:pw@proxy.test:8080").build()?;
    /// assert!(signed_in.validate().is_ok());
    /// let no_port = BrowserConfig::builder().proxy("user:pw@proxy.test").build()?;
    /// assert!(no_port.validate().is_err());
    /// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
    /// ```
    /// Validates the proxy, PAC URL, and remote WebDriver settings.
    ///
    /// Authenticated proxies on Firefox are allowed and answered over
    /// WebDriver BiDi (`network.authRequired` -> `network.continueWithAuth`).
    pub fn validate(&self) -> Result<(), SeleniumBaseError> {
        use crate::base::options::{PacUrl, ProxyAddress};
        let _proxy = self
            .browser
            .proxy
            .server
            .as_deref()
            .map(str::parse::<ProxyAddress>)
            .transpose()?;
        let _pac = self
            .browser
            .proxy
            .pac_url
            .as_deref()
            .map(str::parse::<PacUrl>)
            .transpose()?;
        if self.browser.kind == Browser::Remote {
            if self.session.capabilities.is_empty() {
                return Err(SeleniumBaseError::invalid_config(
                    "--browser=remote needs --cap-file or --cap-string",
                ));
            }
            if self.is_default_webdriver_url() {
                return Err(SeleniumBaseError::invalid_config(
                    "--browser=remote needs a WebDriver server: --server, --webdriver or \
                     SB_WEBDRIVER_URL",
                ));
            }
        }
        Ok(())
    }

    /// Whether a DevTools connection is configured or implied by the driver mode.
    #[must_use]
    pub fn is_cdp_enabled(&self) -> bool {
        self.cdp_url.is_some()
            || self.cdp_discovery
            || self.session.driver_mode() == DriverMode::Cdp
            || self.session.driver_mode() == DriverMode::Uc
    }

    /// Whether the session uses undetected (`UC`) mode.
    #[must_use]
    pub fn is_uc_enabled(&self) -> bool {
        self.session.driver_mode() == DriverMode::Uc
    }

    /// Whether the WebDriver server URL is still the local default.
    #[must_use]
    pub fn is_default_webdriver_url(&self) -> bool {
        self.session.is_default_webdriver_url()
    }

    /// Whether pressing ESC in the browser ends the test
    /// ([`BrowserConfigBuilder::esc_end`]).
    #[must_use]
    pub fn esc_end(&self) -> bool {
        self.browser.has(LaunchSwitch::EscEnd)
    }

    /// Whether recordings are written as pure CDP code
    /// ([`BrowserConfigBuilder::recording_sb_cdp`]).
    #[must_use]
    pub fn recording_sb_cdp(&self) -> bool {
        self.browser.has(LaunchSwitch::RecSbCdp)
    }

    /// Whether Recorder Mode is on: `recorder_mode`, or any option that
    /// implies it (`rec_print`, `rec_gherkin`, `rec_script`, `rec_sb_cdp`).
    #[must_use]
    pub fn recorder_mode(&self) -> bool {
        [
            LaunchSwitch::RecorderMode,
            LaunchSwitch::RecPrint,
            LaunchSwitch::RecGherkin,
            LaunchSwitch::RecScript,
            LaunchSwitch::RecSbCdp,
        ]
        .into_iter()
        .any(|switch| self.browser.has(switch))
    }

    /// Whether the recording is printed ([`BrowserConfigBuilder::recording_print`]).
    #[must_use]
    pub fn rec_print(&self) -> bool {
        self.browser.has(LaunchSwitch::RecPrint)
    }

    /// Whether the recording is also written as a Gherkin feature
    /// ([`BrowserConfigBuilder::recording_gherkin`]).
    #[must_use]
    pub fn rec_gherkin(&self) -> bool {
        self.browser.has(LaunchSwitch::RecGherkin)
    }

    /// Whether the recording is written as a standalone script
    /// ([`BrowserConfigBuilder::recording_script`]).
    #[must_use]
    pub fn rec_script(&self) -> bool {
        self.browser.has(LaunchSwitch::RecScript)
    }

    /// The run-wide settings; see [`BrowserConfigBuilder::run_settings`].
    #[must_use]
    pub fn run_settings(&self) -> &RunSettings {
        &self.run
    }

    /// The browser plugins set with [`BrowserConfigBuilder::plugins`].
    #[cfg(feature = "plugins")]
    #[must_use]
    pub fn plugins(&self) -> &seleniumbase_rs_plugin::PluginSet {
        self.plugins.set()
    }

    /// The emulation timezone ID, if set.
    #[must_use]
    pub fn timezone(&self) -> Option<&str> {
        self.browser.timezone.as_deref()
    }

    /// The emulation geolocation coordinates (`latitude`, `longitude`, `accuracy`), if set.
    #[must_use]
    pub fn geolocation(&self) -> Option<(f64, f64, Option<f64>)> {
        self.browser.geolocation
    }

    /// The emulation platform, if set.
    #[must_use]
    pub fn platform(&self) -> Option<&str> {
        self.browser.platform.as_deref()
    }
}

/// `url` with a trailing slash on its path, the form a WebDriver client needs.
///
/// thirtyfour joins each command path (`session`, `session/{id}/url`, ...) onto
/// the server URL as a relative URL, so a last path segment without a slash is
/// replaced: `http://hub:4444/wd/hub` would send `POST /wd/session`, and a
/// server behind a path prefix (such as tauri-plugin-sbrs-automation's token)
/// would never be reached.
#[cfg(feature = "webdriver")]
pub(crate) fn server_url_for_joins(url: &str) -> String {
    if url.ends_with('/') {
        url.to_owned()
    } else {
        format!("{url}/")
    }
}

impl BrowserConfig {
    /// The list this config asks to block, otherwise `None`: the list set with
    /// `BrowserConfigBuilder::ad_block_list` if there is one, else the built-in
    /// list, when `self.browser.ad_block` is on.
    ///
    /// A list that is set but not asked for (`ad_block` is `false`) blocks
    /// nothing. A list of one's own that is empty blocks nothing either; it is
    /// not replaced by the built-in one.
    #[must_use]
    pub fn resolved_ad_block_list(&self) -> Option<crate::base::ad_block_list::AdBlockList> {
        self.browser.ad_block.then(|| {
            self.browser
                .ad_block_list
                .clone()
                .unwrap_or_else(crate::base::ad_block_list::AdBlockList::builtin)
        })
    }
}

#[cfg(test)]
mod tests;

use crate::base::ad_block_list::AdBlockList;
use crate::base::options::{
    CapabilityOverrides, CdpEventCapture, DeviceMetrics, DriverVersion, ExtensionArchive,
    FirefoxOptions, GridProtocol, PageLoadStrategy, ProxyBypassList, ProxyPreset, ReuseClass,
    TlsSettings, VirtualDisplay, WindowPosition, WindowSize, grid_url,
};

/// A setting whose check can fail, kept by the builder until [`BrowserConfigBuilder::build`]
/// runs it, in the order the setters were called.
#[derive(Clone)]
enum Deferred {
    /// [`BrowserConfigBuilder::grid`]: the Selenium Grid address, which is built (and refused
    /// when the server name is empty) when the configuration is.
    Grid {
        protocol: GridProtocol,
        servername: String,
        port: u16,
    },
    /// [`BrowserConfigBuilder::plugins_named`] and [`BrowserConfigBuilder::plugin_selection`].
    #[cfg(feature = "plugins")]
    Plugins(crate::base::plugins::PluginSelection),
}

// Written by hand: a Grid server name may carry `USER:KEY@`, and a plugin's options may carry
// a token; `{builder:?}` must not print either.
impl std::fmt::Debug for Deferred {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Grid { protocol, port, .. } => f
                .debug_struct("Grid")
                .field("protocol", protocol)
                .field("servername", &"<configured>")
                .field("port", port)
                .finish(),
            #[cfg(feature = "plugins")]
            Self::Plugins(selection) => f
                .debug_struct("Plugins")
                .field("enabled", &selection.enabled())
                .finish_non_exhaustive(),
        }
    }
}

impl Deferred {
    fn apply(&self, config: &mut BrowserConfig) -> Result<(), SeleniumBaseError> {
        match self {
            Self::Grid {
                protocol,
                servername,
                port,
            } => {
                config.session.webdriver_url = Some(grid_url(*protocol, servername, *port)?);
            }
            #[cfg(feature = "plugins")]
            Self::Plugins(selection) => {
                let set = crate::base::plugin_host_runtime::add_selection(
                    config.plugins.set().clone(),
                    &crate::base::plugin_host_runtime::builtin_registry(),
                    selection,
                )?;
                config.plugins = set.into();
            }
        }
        Ok(())
    }
}

/// Builds a [`BrowserConfig`]: [`BrowserConfig::builder`] starts from the default
/// configuration, [`BrowserConfig::into_builder`] from one you already hold (what
/// `Settings::to_browser_config` or
/// [`BrowserConfig::from_env`] returned). A setter takes the builder and gives it back;
/// [`build`](Self::build) returns the configuration.
///
/// A setter that cannot be checked on its own (the Selenium Grid address, the plugin names)
/// is checked by `build`, which is where the error is returned.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::{BrowserConfig, DriverMode};
///
/// let config = BrowserConfig::builder()
///     .headless(false)
///     .mode(DriverMode::Uc)
///     .start_page("https://example.com/")
///     .build()?;
/// assert!(!config.browser.headless);
/// assert_eq!(config.session.mode, Some(DriverMode::Uc));
///
/// let again = config.into_builder().headless(true).build()?;
/// assert!(again.browser.headless);
/// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
/// ```
#[derive(Debug, Clone)]
#[must_use = "a builder does nothing until `build` is called"]
pub struct BrowserConfigBuilder {
    config: BrowserConfig,
    deferred: Vec<Deferred>,
}

impl BrowserConfigBuilder {
    pub(super) fn new(config: BrowserConfig) -> Self {
        Self {
            config,
            deferred: Vec::new(),
        }
    }

    /// The configuration, after the checks the setters left for it.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) when [`grid`](Self::grid) was given an empty server
    /// name; [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) for a name `plugins_named` or
    /// `plugin_selection` (feature `plugins`) was given that this build does not have,
    /// options a plugin refuses, or a plugin that is in the set already. The first setting that
    /// fails, in the order the setters were called, is the error.
    ///
    /// A configuration is not [validated](BrowserConfig::validate) here: a session checks
    /// the proxy and the remote browser itself when it connects.
    pub fn build(mut self) -> Result<BrowserConfig, SeleniumBaseError> {
        for step in &self.deferred {
            step.apply(&mut self.config)?;
        }
        Ok(self.config)
    }

    /// How the browser is driven: WebDriver, DevTools without a driver
    /// binary, or the undetected mode (`--cdp`, `--uc`).
    pub fn mode(mut self, mode: DriverMode) -> Self {
        self.config.session.mode = Some(mode);
        self
    }

    /// Which browser to start (`--browser`).
    pub fn browser(mut self, browser: Browser) -> Self {
        self.config.browser.kind = browser;
        self
    }

    /// Runs the browser without a window (`--headless`); `false` opens one
    /// (`--headed`). A default configuration is headless.
    pub fn headless(mut self, headless: bool) -> Self {
        self.config.browser.headless = headless;
        self
    }

    /// The WebDriver server to connect to, such as a Selenium Grid
    /// (`--server`, `--port`). The default is `http://localhost:4444`, or
    /// `SB_WEBDRIVER_URL` for [`BrowserConfig::from_env`].
    ///
    /// It replaces the address an earlier [`grid`](Self::grid) gave.
    pub fn webdriver_url(mut self, url: impl Into<String>) -> Self {
        self.deferred
            .retain(|step| !matches!(step, Deferred::Grid { .. }));
        self.config.session.webdriver_url = Some(url.into());
        self
    }

    /// Attaches directly to an existing Chromium debugger, without WebDriver.
    /// Use `BaseCase::cdp_*` methods, or `LaunchOptionsBuilder::browser_config`.
    ///
    /// ```
    /// use seleniumbase_rs::BrowserConfig;
    /// let config = BrowserConfig::builder()
    ///     .cdp_url("http://127.0.0.1:9222")
    ///     .build()?;
    /// assert!(config.cdp_url.is_some());
    /// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
    /// ```
    pub fn cdp_url(mut self, url: impl Into<String>) -> Self {
        self.config.cdp_url = Some(url.into());
        self
    }

    /// Opts into the Tauri plugin's authenticated `GET <webdriver_url>/cdp`.
    /// An explicit `cdp_url` takes precedence. No WebDriver session is created.
    ///
    /// ```
    /// use seleniumbase_rs::BrowserConfig;
    /// let config = BrowserConfig::builder()
    ///     .webdriver_url("http://127.0.0.1:4445/example-token/")
    ///     .cdp_discovery(true)
    ///     .build()?;
    /// assert!(config.cdp_discovery);
    /// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
    /// ```
    pub fn cdp_discovery(mut self, enabled: bool) -> Self {
        self.config.cdp_discovery = enabled;
        self
    }

    /// Picks the window `BaseCase` drives on a direct CDP attachment
    /// ([`cdp_url`](Self::cdp_url), [`cdp_discovery`](Self::cdp_discovery)):
    /// a target id, or part of the window's URL. The app's other windows are
    /// left as they are. Without it the first window is driven.
    ///
    /// ```
    /// use seleniumbase_rs::BrowserConfig;
    /// let config = BrowserConfig::builder()
    ///     .cdp_url("http://127.0.0.1:9222")
    ///     .cdp_target("/settings")
    ///     .build()?;
    /// assert_eq!(config.cdp_target.as_deref(), Some("/settings"));
    /// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
    /// ```
    pub fn cdp_target(mut self, target: impl Into<String>) -> Self {
        self.config.cdp_target = Some(target.into());
        self
    }

    /// The user-agent string the browser sends (`--agent`, `--user-agent`).
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.config.browser.user_agent = Some(user_agent.into());
        self
    }

    /// The browser's language, such as `fr-FR` (`--locale`).
    pub fn locale(mut self, locale: impl Into<String>) -> Self {
        self.config.browser.lang = Some(locale.into());
        self
    }

    /// Sets the emulation timezone ID, such as `"America/New_York"` (`--timezone`, `SB_TIMEZONE`).
    pub fn timezone(mut self, timezone: impl Into<String>) -> Self {
        self.config.browser.timezone = Some(timezone.into());
        self
    }

    /// Sets the emulation geolocation coordinates (latitude, longitude, and optional accuracy in meters).
    pub fn geolocation(mut self, latitude: f64, longitude: f64, accuracy: Option<f64>) -> Self {
        self.config.browser.geolocation = Some((latitude, longitude, accuracy));
        self
    }

    /// Sets the emulation platform, such as `"Win32"` or `"MacIntel"`.
    pub fn platform(mut self, platform: impl Into<String>) -> Self {
        self.config.browser.platform = Some(platform.into());
        self
    }

    /// Routes traffic through a proxy written
    /// `[scheme://][user:password@]host:port` (`--proxy`).
    ///
    /// Chrome is given `--proxy-server=host:port` and never the login. A
    /// Chrome or Edge session on a WebDriver server this machine runs logs in
    /// to a proxy that asks for a password through a DevTools client beside the
    /// driver, in every tab (also one the page opens), and gives the login to
    /// the proxy only, never to a website that asks for its own. A remote
    /// WebDriver server cannot share its browser's DevTools endpoint, so a
    /// proxy with a login is refused there when the session connects; Firefox
    /// refuses a login too.
    pub fn proxy(mut self, proxy: impl Into<String>) -> Self {
        self.config.browser.proxy.server = Some(proxy.into());
        self
    }

    /// A proxy auto-config script the browser fetches to choose its proxy
    /// (`--proxy-pac-url`).
    pub fn proxy_pac_url(mut self, url: impl Into<String>) -> Self {
        self.config.browser.proxy.pac_url = Some(url.into());
        self
    }

    /// A browser profile folder that keeps cookies and settings between runs
    /// (`--user-data-dir`).
    pub fn user_data_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.config.browser.user_data_dir = Some(dir.into());
        self
    }

    /// An unpacked browser extension to load (`--extension-dir`).
    pub fn extension_dir(mut self, dir: impl Into<String>) -> Self {
        self.config.browser.extensions = split_extension_dirs(&dir.into());
        self
    }

    /// A page the browser opens as soon as it starts (`--start-page`).
    pub fn start_page(mut self, page: impl Into<String>) -> Self {
        self.config.browser.url = Some(page.into());
        self
    }

    /// Shares browsers among the tests of the run (`--reuse-session`, `--rs`).
    /// See [`session.reuse`](crate::browser::options::SessionSettings::reuse).
    pub fn reuse_session(mut self, reuse: bool) -> Self {
        self.config.session.reuse = reuse;
        self
    }

    /// Shares a browser only among the tests that pass the same `class`
    /// (Python's `--reuse-class-session` for the tests of one class). It turns
    /// [`session.reuse`](crate::browser::options::SessionSettings::reuse) on.
    pub fn reuse_class_session(mut self, class: impl Into<String>) -> Self {
        self.config.session.reuse = true;
        self.config.session.reuse_class = Some(ReuseClass::Named(class.into()));
        self
    }

    /// Shares a browser among the tests of one Rust module (`--rcs`,
    /// `--reuse-class-session`, `SB_REUSE_CLASS_SESSION`): the module plays the
    /// part of Python's test class, and is read from the name of the thread
    /// the test runs on ([`ReuseClass::TestModule`]).
    ///
    /// On, it turns [`session.reuse`](crate::browser::options::SessionSettings::reuse) on as well. Off, it
    /// removes a per-module setting and leaves `reuse_session` as it is.
    pub fn reuse_module_session(mut self, on: bool) -> Self {
        if on {
            self.config.session.reuse = true;
            self.config.session.reuse_class = Some(ReuseClass::TestModule);
        } else if self.config.session.reuse_class == Some(ReuseClass::TestModule) {
            self.config.session.reuse_class = None;
        }
        self
    }

    /// Turns [`browser.ad_block`](crate::browser::options::BrowserSettings::ad_block) on or off (`--ad-block`).
    pub fn ad_block(mut self, on: bool) -> Self {
        self.config.browser.ad_block = on;
        self
    }

    /// Blocks the hosts of `list` instead of the built-in list, and turns
    /// [`browser.ad_block`](crate::browser::options::BrowserSettings::ad_block) on. Set `ad_block` to `false` afterwards to
    /// keep the list but block nothing.
    pub fn ad_block_list(mut self, list: AdBlockList) -> Self {
        self.config.browser.ad_block_list = Some(list);
        self.config.browser.ad_block = true;
        self
    }

    /// Emulates a phone (`--mobile`); see [`device_metrics`](Self::device_metrics) for its screen.
    pub fn mobile(mut self, mobile: bool) -> Self {
        self.config.browser.mobile = mobile;
        self
    }

    /// The program of the browser (`--binary-location`); the same as
    /// [`binary_location`](Self::binary_location).
    pub fn browser_binary_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.config.browser.executable_path = Some(path.into());
        self
    }

    /// Names the program of the browser (Python's `binary_location`,
    /// `--binary-location`). The same as
    /// [`browser_binary_path`](Self::browser_binary_path).
    pub fn binary_location(self, path: impl Into<PathBuf>) -> Self {
        self.browser_binary_path(path)
    }

    /// Sends the session to a Selenium Grid: the WebDriver URL Python
    /// SeleniumBase builds from `--protocol`, `--server` and `--port`
    /// (see [`grid_url`](crate::browser::options::grid_url)).
    ///
    /// A `servername` of `localhost` leaves the configuration as it is, so the
    /// local driver runs, as in Python. The address is built by
    /// [`build`](Self::build), which returns the error for an empty `servername`; a
    /// later [`webdriver_url`](Self::webdriver_url) replaces it.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::browser::options::GridProtocol;
    /// use seleniumbase_rs::BrowserConfig;
    ///
    /// let config = BrowserConfig::builder()
    ///     .grid(GridProtocol::Http, "USER:KEY@hub.browserstack.com", 80)
    ///     .build()?;
    /// assert_eq!(
    ///     config.session.webdriver_url(),
    ///     "http://USER:KEY@hub.browserstack.com/wd/hub"
    /// );
    ///
    /// let refused = BrowserConfig::builder()
    ///     .grid(GridProtocol::Http, " ", 80)
    ///     .build();
    /// assert!(refused.is_err());
    /// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
    /// ```
    pub fn grid(mut self, protocol: GridProtocol, servername: &str, port: u16) -> Self {
        if servername.trim() != "localhost" {
            self.deferred.push(Deferred::Grid {
                protocol,
                servername: servername.to_owned(),
                port,
            });
        }
        self
    }

    /// Replaces all the Chromium arguments (`--chromium-arg`).
    pub fn extra_args(mut self, args: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.config.browser.chromium.args = args.into_iter().map(Into::into).collect();
        self
    }

    /// Adds one Chromium argument after those already set.
    pub fn extra_arg(mut self, arg: impl Into<String>) -> Self {
        self.config.browser.chromium.args.push(arg.into());
        self
    }

    /// Replaces all the [`BrowserSettings`] at once.
    pub fn browser_settings(mut self, browser: BrowserSettings) -> Self {
        self.config.browser = browser;
        self
    }

    /// Replaces all the [`SessionSettings`] at once, the address a
    /// [`grid`](Self::grid) gave included.
    pub fn session_settings(mut self, session: SessionSettings) -> Self {
        self.deferred
            .retain(|step| !matches!(step, Deferred::Grid { .. }));
        self.config.session = session;
        self
    }

    /// Turns one of the on/off launch settings on or off.
    pub fn switch(mut self, switch: LaunchSwitch, on: bool) -> Self {
        self.config.browser.set(switch, on);
        self
    }

    /// Do not load images (`--block-images`).
    ///
    /// Sets the browser's own content-setting preference, so it also holds for
    /// images that a page requests later.
    pub fn block_images(self, on: bool) -> Self {
        self.switch(LaunchSwitch::BlockImages, on)
    }

    /// Turn JavaScript off (`--disable-js`). Most pages break without it.
    pub fn disable_js(self, on: bool) -> Self {
        self.switch(LaunchSwitch::DisableJavaScript, on)
    }

    /// Refuse every cookie (`--disable-cookies`).
    pub fn disable_cookies(self, on: bool) -> Self {
        self.switch(LaunchSwitch::DisableCookies, on)
    }

    /// Send the `DNT: 1` header (`--do-not-track`).
    pub fn do_not_track(self, on: bool) -> Self {
        self.switch(LaunchSwitch::DoNotTrack, on)
    }

    /// Download PDF files instead of showing them in the browser
    /// (`--external-pdf`).
    pub fn external_pdf(self, on: bool) -> Self {
        self.switch(LaunchSwitch::ExternalPdf, on)
    }

    /// Leave Chrome Sync on (`--enable-sync`); sessions switch it off
    /// otherwise.
    pub fn enable_sync(self, on: bool) -> Self {
        self.switch(LaunchSwitch::EnableSync, on)
    }

    /// Keep Chromium popup blocking enabled in UC/CDP mode by omitting
    /// `--disable-popup-blocking` (`--enable-popup-blocking`, `--epb`).
    pub fn enable_popup_blocking(self, on: bool) -> Self {
        self.switch(LaunchSwitch::EnablePopupBlocking, on)
    }

    /// Strip the Content Security Policy from every response
    /// (`--disable-csp`, `--dcsp`, `--no-csp`). Chromium only.
    pub fn disable_csp(self, on: bool) -> Self {
        self.switch(LaunchSwitch::DisableCsp, on)
    }

    /// Keep Chrome's automation extension (`--use-auto-ext`, `--auto-ext`).
    /// Upstream marks it deprecated. Chromium only.
    pub fn automation_extension(self, on: bool) -> Self {
        self.switch(LaunchSwitch::AutomationExtension, on)
    }

    /// Load the SeleniumBase Recorder extension (`recorder_ext`). Chromium
    /// only.
    pub fn recorder_extension(self, on: bool) -> Self {
        self.switch(LaunchSwitch::RecorderExtension, on)
    }

    /// Fetch a driver, or a Chrome build, that has to be downloaded through
    /// [`browser.proxy.server`](crate::browser::options::ProxySettings::server) (`--proxy-driver`).
    pub fn proxy_for_driver_download(self, on: bool) -> Self {
        self.switch(LaunchSwitch::ProxyForDriverDownload, on)
    }

    /// Let the person end the current test by pressing ESC in the browser
    /// (`--esc-end`, `--esc_end`, `--ee`).
    ///
    /// `BaseCase` puts a key listener in the page and, before it clicks,
    /// highlights, waits for a page to be ready or waits for an element to be
    /// visible, looks whether ESC was pressed; if so the call skips the test
    /// via `BaseCase::skip_test` and returns an
    /// [`ErrorKind::TestLifecycle`](crate::ErrorKind::TestLifecycle) error,
    /// which `run_browser_test` treats as a skipped test and not a failure.
    pub fn esc_end(self, on: bool) -> Self {
        self.switch(LaunchSwitch::EscEnd, on)
    }

    /// Write the recording as a program for the pure CDP engine instead of one
    /// for `BaseCase` (`--rec-sb-cdp`, `rec_sb_cdp`).
    ///
    /// With it on, `BaseCase::export_recording_as_rust`
    /// (and so `save_recording_to_logs` and `sbrs run-scenario`)
    /// returns
    /// `ActionRecorder::to_cdp_script`.
    /// The session itself still runs on WebDriver; only the generated code
    /// changes.
    pub fn recording_sb_cdp(self, on: bool) -> Self {
        self.switch(LaunchSwitch::RecSbCdp, on)
    }

    /// Turn Recorder Mode on or off (`--rec`, `--record`, `--recorder`,
    /// `--codegen`, `recorder_mode`).
    ///
    /// With it on, `BaseCase` puts the recorder script into every page, keeps
    /// what the person does, and writes it as a test under `recordings/` when
    /// the case ends (`BaseCase::quit`). Chromium only: another browser makes
    /// `BaseCase::new` fail.
    pub fn recorder_mode(self, on: bool) -> Self {
        self.switch(LaunchSwitch::RecorderMode, on)
    }

    /// Print the recording when it is written (`--rec-print`). Turns Recorder
    /// Mode on.
    pub fn recording_print(self, on: bool) -> Self {
        self.switch(LaunchSwitch::RecPrint, on)
    }

    /// Also write the recording as a Gherkin feature (`--rec-gherkin`). Turns
    /// Recorder Mode on.
    pub fn recording_gherkin(self, on: bool) -> Self {
        self.switch(LaunchSwitch::RecGherkin, on)
    }

    /// Write the recording as a standalone script instead of a test
    /// (`--rec-script`). Turns Recorder Mode on.
    pub fn recording_script(self, on: bool) -> Self {
        self.switch(LaunchSwitch::RecScript, on)
    }

    /// The client-side timeout of each request sent to a Remote WebDriver
    /// server such as a Selenium Grid (`SB_REMOTE_WEBDRIVER_TIMEOUT`). A part of
    /// a second rounds up to a whole second. See
    /// [`session.remote_webdriver_timeout_seconds`](crate::browser::options::SessionSettings::remote_webdriver_timeout_seconds).
    pub fn remote_webdriver_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.config.session.remote_webdriver_timeout_seconds = Some(whole_seconds(timeout));
        self
    }

    /// The run-wide settings the test starts with (Python's `SB(demo=, slow=,
    /// demo_sleep=, message_duration=)`).
    ///
    /// They cover demo and slow mode, how long messages last, the default wait
    /// and the like. A `BaseCase` (feature `webdriver`) made from this
    /// configuration (`BaseCase::new`, and so
    /// `run_browser_test` and the plugin runner)
    /// starts with them, and with the default wait as its timeout;
    /// `BaseCase::set_run_settings`
    /// changes them later. They are not part of a configuration file.
    ///
    /// This replaces the whole [`RunSettings`], default wait included. A
    /// configuration from `Settings::to_browser_config`
    /// already carries the `SB_TIMEOUT` default wait there, so build on
    /// [`BrowserConfig::run_settings`] (clone it, change what you need)
    /// instead of starting from `RunSettings::default()`, or that wait is lost.
    pub fn run_settings(mut self, settings: RunSettings) -> Self {
        self.config.run = settings;
        self
    }

    /// How long a navigation waits (`--page-load-strategy`, `--pls`).
    pub fn page_load_strategy(mut self, strategy: PageLoadStrategy) -> Self {
        self.config.session.page_load_strategy = Some(strategy);
        self
    }

    /// Whether to enable the W3C WebDriver BiDi bidirectional protocol (`webSocketUrl: true`).
    pub fn bidi(mut self, enabled: bool) -> Self {
        self.config.session.bidi = enabled;
        self
    }

    /// The size of the browser window (`--window-size`, `size`).
    pub fn window_size(mut self, size: WindowSize) -> Self {
        self.config.browser.window_size = Some(size);
        self
    }

    /// The position of the browser window (`--window-position`, `position`).
    pub fn window_position(mut self, position: WindowPosition) -> Self {
        self.config.browser.window_position = Some(position);
        self
    }

    /// Emulate a phone with this screen (`--metrics`, `d_width`, `d_height`,
    /// `d_p_r`). It turns mobile emulation on, with the user agent from
    /// [`browser.user_agent`](crate::browser::options::BrowserSettings::user_agent) or, without one, an Android one.
    pub fn device_metrics(mut self, metrics: DeviceMetrics) -> Self {
        self.config.browser.device_metrics = Some(metrics);
        self.config.browser.mobile = true;
        self
    }

    /// Force Chrome's dark theme on web pages (`--dark`, `dark_mode`).
    /// Chromium only.
    pub fn dark_mode(self, on: bool) -> Self {
        self.switch(LaunchSwitch::DarkMode, on)
    }

    /// Open the browser as a guest (`--guest`, `guest_mode`). Left out when the
    /// session loads an extension. Chromium only.
    pub fn guest_mode(self, on: bool) -> Self {
        self.switch(LaunchSwitch::Guest, on)
    }

    /// Open the browser in an incognito or private window (`--incognito`,
    /// `incognito_mode`). Left out for Chromium when the session loads an
    /// extension.
    pub fn incognito(self, on: bool) -> Self {
        self.switch(LaunchSwitch::Incognito, on)
    }

    /// Open the developer tools with each tab (`--devtools`). A headed session
    /// only.
    pub fn devtools(self, on: bool) -> Self {
        self.switch(LaunchSwitch::Devtools, on)
    }

    /// Switch web security off (`--disable-ws`, `--dws`): cross-origin
    /// requests and certificate errors are allowed. Chromium only.
    pub fn disable_web_security(self, on: bool) -> Self {
        self.switch(LaunchSwitch::DisableWebSecurity, on)
    }

    /// Keep web security on (`--enable-ws`), which is the default; the
    /// opposite of [`disable_web_security`](Self::disable_web_security).
    pub fn enable_web_security(self, on: bool) -> Self {
        self.disable_web_security(!on)
    }

    /// Render with SwiftShader, a software WebGL renderer (`--swiftshader`).
    /// Chromium only.
    pub fn swiftshader(self, on: bool) -> Self {
        self.switch(LaunchSwitch::Swiftshader, on)
    }

    /// Keep the GPU on in a headless session, for pages that need WebGL
    /// (`--enable-3d-apis`). Chromium only.
    pub fn enable_3d_apis(self, on: bool) -> Self {
        self.switch(LaunchSwitch::Enable3dApis, on)
    }

    /// Open the window maximized (`--maximize`). A headed session only.
    pub fn maximize(self, on: bool) -> Self {
        self.switch(LaunchSwitch::Maximize, on)
    }

    /// Start Chromium without its sandbox (`--no-sandbox`). Sessions on Linux
    /// already do.
    pub fn no_sandbox(self, on: bool) -> Self {
        self.switch(LaunchSwitch::NoSandbox, on)
    }

    /// Skip `--test-type` when launching Chromium (`--no-tt`, `no_tt`).
    pub fn no_tt(self, on: bool) -> Self {
        self.switch(LaunchSwitch::NoTestType, on)
    }

    /// Switch the GPU off, headed sessions too (`--disable-gpu`). Chromium
    /// only.
    pub fn disable_gpu(self, on: bool) -> Self {
        self.switch(LaunchSwitch::DisableGpu, on)
    }

    /// Run headless with `chrome-headless-shell`, Chrome's old headless
    /// implementation (`--headless1`). On, it also makes the session
    /// [headless](crate::browser::options::BrowserSettings::headless).
    ///
    /// Chrome runs as [`Browser::ChromeHeadlessShell`], which is downloaded
    /// when it is missing; another Chromium browser, which has no such
    /// program, runs in its new headless mode; Firefox runs headless. The
    /// undetected mode cannot use it.
    pub fn headless1(mut self, on: bool) -> Self {
        if on {
            self.config.browser.headless = true;
        }
        self.switch(LaunchSwitch::Headless1, on)
    }

    /// Runs headless in Chrome's new mode (`--headless2`), which is what
    /// [`headless`](Self::headless) already does.
    pub fn headless2(self, on: bool) -> Self {
        self.headless(on)
    }

    /// Opens a virtual display for a headed browser on Linux (`--xvfb`), of
    /// the default size (`--xvfb-metrics` sets another through
    /// [`VirtualDisplay`]). Off removes it.
    pub fn xvfb(mut self, on: bool) -> Self {
        self.config.browser.virtual_display = on.then(VirtualDisplay::default);
        self
    }

    /// Adds Chromium switches written as Python's `--chromium-arg` takes them:
    /// comma-separated, each made a `--` switch, and `disable-features=` items
    /// joined with the other features to disable. May be called more than
    /// once.
    ///
    /// See [`parse_chromium_args`](crate::browser::options::parse_chromium_args).
    pub fn chromium_arg(mut self, text: &str) -> Self {
        let (args, features) = crate::base::options::parse_chromium_args(text);
        self.config.browser.chromium.args.extend(args);
        self.disable_features(features)
    }

    /// Chromium features to switch off (`--disable-features`), joined with the
    /// session's own into the one switch Chrome reads. Each feature is kept
    /// once; may be called more than once.
    pub fn disable_features<I, S>(mut self, features: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for feature in features {
            let feature = feature.into();
            if !self
                .config
                .browser
                .chromium
                .disable_features
                .contains(&feature)
            {
                self.config.browser.chromium.disable_features.push(feature);
            }
        }
        self
    }

    /// Rules that map host names to addresses in Chromium
    /// (`--host-resolver-rules`), such as `MAP example.com 127.0.0.1`.
    pub fn host_resolver_rules(mut self, rules: impl Into<String>) -> Self {
        self.config.browser.chromium.host_resolver_rules = Some(rules.into());
        self
    }

    /// Hosts that skip the proxy (`--proxy-bypass-list`).
    pub fn proxy_bypass_list(mut self, hosts: ProxyBypassList) -> Self {
        self.config.browser.proxy.bypass_list = hosts;
        self
    }

    /// Configures an intercepting proxy preset (`--proxy-preset`, `SB_PROXY_PRESET`),
    /// supplying its default listener address (when no explicit proxy is set) and
    /// Chromium's `<-loopback>` bypass override.
    pub fn proxy_preset(mut self, preset: ProxyPreset) -> Self {
        self.config.browser.proxy.preset = Some(preset);
        self
    }

    /// Replaces the scoped TLS certificate trust settings (`[browser.tls]`).
    pub fn tls(mut self, tls: TlsSettings) -> Self {
        self.config.browser.tls = tls;
        self
    }

    /// Trusts a PEM- or DER-encoded CA certificate via its SPKI SHA-256 pin (`--ca-cert`)
    /// without disabling CORS or the Same-Origin Policy.
    pub fn ca_cert(mut self, path: impl Into<PathBuf>) -> Self {
        self.config.browser.tls.ca_cert = Some(path.into());
        self
    }

    /// Appends a Base64-encoded SHA-256 SPKI pin to trust (`--ignore-certificate-errors-spki-list`).
    pub fn trusted_ca_spki(mut self, pin: impl Into<String>) -> Self {
        self.config.browser.tls.trusted_ca_spkis.push(pin.into());
        self
    }

    /// Appends multiple Base64-encoded SHA-256 SPKI pins to trust.
    pub fn trusted_ca_spkis(mut self, pins: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.config
            .browser
            .tls
            .trusted_ca_spkis
            .extend(pins.into_iter().map(Into::into));
        self
    }

    /// Accepts untrusted TLS certificates (`--accept-insecure-certs`) without disabling
    /// CORS or Same-Origin Policy (`--disable-web-security` is NOT added).
    pub fn allow_insecure_certs(mut self) -> Self {
        self.config.browser.tls.accept_insecure_certs = true;
        self
    }

    /// Load a Chromium extension from a `.zip` or `.crx` file
    /// (`--extension-zip`, `--crx`). May be called more than once.
    pub fn extension_archive(mut self, archive: ExtensionArchive) -> Self {
        if !self.config.session.extension_archives.contains(&archive) {
            self.config.session.extension_archives.push(archive);
        }
        self
    }

    /// Firefox arguments and preferences (`--firefox-arg`, `--firefox-pref`).
    pub fn firefox_options(mut self, firefox: FirefoxOptions) -> Self {
        self.config.session.firefox = firefox;
        self
    }

    /// Capabilities to add to the session's (`--cap-string`, `--cap-file`).
    pub fn capabilities(mut self, capabilities: CapabilityOverrides) -> Self {
        self.config.session.capabilities = capabilities;
        self
    }

    /// Enables `safari:automaticInspection` for Safari WebDriver sessions.
    pub fn safari_automatic_inspection(mut self) -> Self {
        self.config
            .session
            .capabilities
            .set("safari:automaticInspection", serde_json::json!(true));
        self
    }

    /// Enables `safari:automaticProfiling` for Safari WebDriver sessions.
    pub fn safari_automatic_profiling(mut self) -> Self {
        self.config
            .session
            .capabilities
            .set("safari:automaticProfiling", serde_json::json!(true));
        self
    }

    /// Enables `safari:useSimulator` to target the iOS Simulator in Safari WebDriver sessions.
    pub fn safari_use_simulator(mut self) -> Self {
        self.config
            .session
            .capabilities
            .set("safari:useSimulator", serde_json::json!(true));
        self
    }

    /// Enables `safari:diagnose` diagnostic logging for Safari WebDriver sessions.
    pub fn safari_diagnose(mut self) -> Self {
        self.config
            .session
            .capabilities
            .set("safari:diagnose", serde_json::json!(true));
        self
    }

    /// Which chromedriver to run (`--driver-version`).
    pub fn driver_version(mut self, version: DriverVersion) -> Self {
        self.config.session.driver_version = Some(version);
        self
    }

    /// Open a headed browser on a virtual screen on Linux (`--xvfb`,
    /// `--xvfb-metrics`).
    pub fn virtual_display(mut self, display: VirtualDisplay) -> Self {
        self.config.browser.virtual_display = Some(display);
        self
    }

    /// Open Chrome's remote debugger on `port`. Anyone on the machine who can
    /// reach the port can drive the browser, so use it for debugging only.
    pub fn remote_debug_port(mut self, port: u16) -> Self {
        self.config.browser.debugging_port = Some(port);
        self.config.browser.debugging_any_port = false;
        self
    }

    /// Open Chrome's remote debugger on port 9222, or close it again
    /// (`--remote-debug`, `--remote-debugger`). Debugger at
    /// `http://localhost:9222`. When 9222 is in use by something else, a free
    /// port is taken instead and logged; see `BrowserSession::remote_debug_address`.
    pub fn remote_debug(mut self, on: bool) -> Self {
        self.config.browser.debugging_port =
            on.then_some(crate::base::options::DEFAULT_REMOTE_DEBUG_PORT);
        self.config.browser.debugging_any_port = on;
        self
    }

    /// Log the DevTools Protocol events of Chromium sessions
    /// (`--log-cdp-events`, `--uc-cdp-events`).
    pub fn cdp_events(mut self, capture: CdpEventCapture) -> Self {
        self.config.session.cdp_events = capture;
        self
    }

    /// The browser plugins (feature `plugins`, ADR 004) whose hooks run for
    /// every session started with this configuration.
    ///
    /// [`BrowserSession::connect`](crate::BrowserSession::connect), and so
    /// `BaseCase::new`, checks the set against the browser, lets
    /// `before_launch` change the start-up settings (arguments, preferences,
    /// extensions, proxy, headless) before the browser starts, then calls
    /// `on_browser` and gives the first window the packages and
    /// `on_page_created`; quitting calls `on_close`. A refusal or a failing
    /// hook stops the session with [`ErrorKind::Plugin`](crate::ErrorKind::Plugin). What each
    /// browser can do is in the Browser Plugins guide: Chromium browsers get
    /// the DevTools Protocol, Firefox and Safari do not.
    ///
    /// It replaces the set, and the names [`plugins_named`](Self::plugins_named) and
    /// [`plugin_selection`](Self::plugin_selection) added before it.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::plugin_api::PluginSet;
    /// use seleniumbase_rs::{BaseCase, BrowserConfig};
    ///
    /// # async fn demo(plugins: PluginSet) -> Result<(), Box<dyn std::error::Error>> {
    /// let config = BrowserConfig::builder().plugins(plugins).build()?;
    /// let mut sb = BaseCase::new(config).await?;
    /// sb.open("https://example.com").await?;
    /// sb.quit().await?;
    /// # Ok(())
    /// # }
    /// ```
    #[cfg(feature = "plugins")]
    pub fn plugins(mut self, plugins: seleniumbase_rs_plugin::PluginSet) -> Self {
        self.deferred
            .retain(|step| !matches!(step, Deferred::Plugins(_)));
        self.config.plugins = plugins.into();
        self
    }

    /// Adds the built-in plugins called `names` (feature `plugins`) to those
    /// of [`plugins`](Self::plugins).
    ///
    /// The names are the cargo features `plugin-shield`,
    /// `plugin-block-resources` and `plugin-crx` (`plugins-builtin` for all);
    /// each plugin gets its default options. Use
    /// [`plugin_selection`](Self::plugin_selection) to give options.
    ///
    /// [`build`](Self::build) returns [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) for a name this build does
    /// not have (the message lists the ones it has), or a plugin that is in the set already.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::BrowserConfig;
    ///
    /// let error = BrowserConfig::builder()
    ///     .plugins_named(["no-such-plugin"])
    ///     .build()
    ///     .unwrap_err();
    /// assert!(error.to_string().contains("no-such-plugin"));
    /// ```
    #[cfg(feature = "plugins")]
    pub fn plugins_named<I, S>(self, names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let selection = names.into_iter().fold(
            crate::base::plugins::PluginSelection::new(),
            |selection, name| selection.enable(name),
        );
        self.plugin_selection(&selection)
    }

    /// Adds the plugins a [`PluginSelection`](crate::config::plugins::PluginSelection)
    /// names, with their options (feature `plugins`), to those of
    /// [`plugins`](Self::plugins): the `[plugins]` table of the
    /// settings file and `SB_PLUGINS`, as `Settings::plugins` holds them.
    ///
    /// [`build`](Self::build) returns [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) for an unknown name,
    /// options a plugin refuses, or a plugin that is in the set already.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::config::settings::Settings;
    /// use seleniumbase_rs::BrowserConfig;
    ///
    /// # fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let settings = Settings::load()?;
    /// let config = settings
    ///     .to_browser_config()
    ///     .into_builder()
    ///     .plugin_selection(&settings.plugins)
    ///     .build()?;
    /// # Ok(())
    /// # }
    /// ```
    #[cfg(feature = "plugins")]
    pub fn plugin_selection(mut self, selection: &crate::base::plugins::PluginSelection) -> Self {
        self.deferred.push(Deferred::Plugins(selection.clone()));
        self
    }
}

#[cfg(feature = "webdriver")]
mod stealth_conv {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use super::{Browser, BrowserConfig};
    use crate::base::options::chromium::StealthOptions;

    /// The folders of `extensions` as Chrome takes them in `--load-extension`: comma-separated.
    fn join_extension_dirs(extensions: &[PathBuf]) -> Option<String> {
        (!extensions.is_empty()).then(|| {
            extensions
                .iter()
                .map(|dir| dir.to_string_lossy())
                .collect::<Vec<_>>()
                .join(",")
        })
    }

    impl From<&BrowserConfig> for StealthOptions {
        fn from(config: &BrowserConfig) -> Self {
            Self {
                headless: config.browser.headless
                    || config.browser.kind == Browser::ChromeHeadlessShell,
                window_size: config.browser.window_size.map(|size| size.to_string()),
                window_position: config
                    .browser
                    .window_position
                    .map(|position| position.to_string()),
                user_agent: config.browser.user_agent.clone(),
                locale: config.browser.lang.clone(),
                proxy: config.browser.proxy.effective_server().map(str::to_owned),
                proxy_pac_url: config.browser.proxy.pac_url.clone(),
                user_data_dir: config
                    .browser
                    .user_data_dir
                    .as_ref()
                    .map(|dir| dir.to_string_lossy().into_owned()),
                extension_dir: join_extension_dirs(&config.browser.extensions),
                mobile: config.browser.mobile,
                ad_block: config.browser.ad_block,
                uc: config.is_uc_enabled(),
                extra_headers: HashMap::new(),
                extra_args: config.browser.chromium.args.clone(),
                binary_path: config.browser.executable_path.clone(),
                browser: config.browser.clone(),
                session: config.session.clone(),
            }
        }
    }
}

#[cfg(test)]
mod shortcut_tests {
    use super::{Browser, BrowserConfig, DriverMode};

    #[test]
    fn infallible_browser_config_shortcuts_set_expected_defaults() {
        let chrome = BrowserConfig::chrome();
        assert_eq!(chrome.browser.kind, Browser::Chrome);
        assert!(!chrome.browser.headless);

        let chrome_hl = BrowserConfig::chrome_headless();
        assert_eq!(chrome_hl.browser.kind, Browser::Chrome);
        assert!(chrome_hl.browser.headless);

        let ff = BrowserConfig::firefox();
        assert_eq!(ff.browser.kind, Browser::Firefox);
        assert!(!ff.browser.headless);

        let ff_hl = BrowserConfig::firefox_headless();
        assert_eq!(ff_hl.browser.kind, Browser::Firefox);
        assert!(ff_hl.browser.headless);

        let uc = BrowserConfig::uc();
        assert_eq!(uc.browser.kind, Browser::Chrome);
        assert_eq!(uc.session.mode, Some(DriverMode::Uc));
    }
}
