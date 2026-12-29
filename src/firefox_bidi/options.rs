//! Launch and connection options for driverless Firefox WebDriver BiDi.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};

use crate::base::ad_block_list::AdBlockList;
use crate::base::config::BrowserConfig;
use crate::base::options::{
    DeviceMetrics, ExtensionArchive, LaunchSwitch, PacUrl, ProxyAddress, VirtualDisplay,
    WindowPosition, firefox_preferences,
};
use crate::error::SeleniumBaseError;
use crate::sb_cdp::DEFAULT_STARTUP_TIMEOUT;

const DEFAULT_COMMAND_TIMEOUT: Duration = Duration::from_secs(30);

/// Configuration for [`FirefoxBidiBrowser`](super::FirefoxBidiBrowser).
#[derive(Debug, Clone)]
pub struct FirefoxBidiOptions {
    pub(crate) executable_path: Option<PathBuf>,
    pub(crate) ws_url: Option<String>,
    pub(crate) headless: bool,
    pub(crate) user_data_dir: Option<PathBuf>,
    pub(crate) debugging_port: u16,
    pub(crate) extra_args: Vec<String>,
    pub(crate) prefs: BTreeMap<String, Value>,
    pub(crate) startup_timeout: Duration,
    pub(crate) command_timeout: Duration,
    pub(crate) accept_insecure_certs: bool,
    pub(crate) url: Option<String>,
    pub(crate) timezone: Option<String>,
    pub(crate) geolocation: Option<(f64, f64, Option<f64>)>,
    pub(crate) window_position: Option<WindowPosition>,
    pub(crate) mobile: bool,
    pub(crate) device_metrics: Option<DeviceMetrics>,
    pub(crate) ad_block: bool,
    pub(crate) ad_block_list: Option<AdBlockList>,
    pub(crate) extensions: Vec<PathBuf>,
    pub(crate) extension_archives: Vec<ExtensionArchive>,
    pub(crate) virtual_display: Option<VirtualDisplay>,
}

impl Default for FirefoxBidiOptions {
    fn default() -> Self {
        Self {
            executable_path: None,
            ws_url: None,
            headless: cfg!(target_os = "linux"),
            user_data_dir: None,
            debugging_port: 0,
            extra_args: Vec::new(),
            prefs: BTreeMap::new(),
            startup_timeout: DEFAULT_STARTUP_TIMEOUT,
            command_timeout: DEFAULT_COMMAND_TIMEOUT,
            accept_insecure_certs: false,
            url: None,
            timezone: None,
            geolocation: None,
            window_position: None,
            mobile: false,
            device_metrics: None,
            ad_block: false,
            ad_block_list: None,
            extensions: Vec::new(),
            extension_archives: Vec::new(),
            virtual_display: None,
        }
    }
}

impl FirefoxBidiOptions {
    /// Builds [`FirefoxBidiOptions`] from a shared [`BrowserConfig`], translating
    /// headless mode, executable path, profile directory, debugging port, window size,
    /// switches, proxy/PAC settings, user agent, locale, and explicit Firefox options.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if a
    /// configured proxy or PAC URL fails to parse or carries credentials that Firefox
    /// preferences cannot represent.
    pub fn browser_config(config: &BrowserConfig) -> Result<Self, SeleniumBaseError> {
        Self::builder()
            .browser_config(config)
            .map(FirefoxBidiOptionsBuilder::build)
    }

    /// Starts building [`FirefoxBidiOptions`].
    #[must_use]
    pub fn builder() -> FirefoxBidiOptionsBuilder {
        FirefoxBidiOptionsBuilder::default()
    }

    /// Configured Firefox executable path override, if any.
    #[must_use]
    pub fn executable_path(&self) -> Option<&PathBuf> {
        self.executable_path.as_ref()
    }

    /// Existing WebDriver BiDi WebSocket URL to attach to, if set.
    #[must_use]
    pub fn ws_url(&self) -> Option<&str> {
        self.ws_url.as_deref()
    }

    /// Whether Firefox will launch in `--headless` mode.
    #[must_use]
    pub fn is_headless(&self) -> bool {
        self.headless
    }

    /// Configured profile directory override, if any.
    #[must_use]
    pub fn user_data_dir(&self) -> Option<&PathBuf> {
        self.user_data_dir.as_ref()
    }

    /// Configured remote debugging port (`0` selects an ephemeral port).
    #[must_use]
    pub fn debugging_port(&self) -> u16 {
        self.debugging_port
    }

    /// Extra command-line arguments passed to Firefox at launch.
    #[must_use]
    pub fn extra_args(&self) -> &[String] {
        &self.extra_args
    }

    /// Preferences written into `user.js` before launching Firefox.
    #[must_use]
    pub fn prefs(&self) -> &BTreeMap<String, Value> {
        &self.prefs
    }

    /// Whether `session.new` requests `acceptInsecureCerts: true`.
    #[must_use]
    pub const fn accept_insecure_certs(&self) -> bool {
        self.accept_insecure_certs
    }

    /// Initial URL opened after the BiDi session connects, if set.
    #[must_use]
    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    /// Timezone override applied via `emulation.setTimezoneOverride`, if set.
    #[must_use]
    pub fn timezone(&self) -> Option<&str> {
        self.timezone.as_deref()
    }

    /// Geolocation coordinates `(latitude, longitude, accuracy)` applied via
    /// `emulation.setGeolocationOverride`, if set.
    #[must_use]
    pub const fn geolocation(&self) -> Option<(f64, f64, Option<f64>)> {
        self.geolocation
    }

    /// Requested initial window position, if set.
    #[must_use]
    pub const fn window_position(&self) -> Option<WindowPosition> {
        self.window_position
    }

    /// Whether mobile viewport/touch emulation is enabled.
    #[must_use]
    pub const fn is_mobile(&self) -> bool {
        self.mobile
    }

    /// Explicit viewport metrics applied via `browsingContext.setViewport`, if set.
    #[must_use]
    pub const fn device_metrics(&self) -> Option<DeviceMetrics> {
        self.device_metrics
    }

    /// Whether request-level ad blocking is enabled.
    #[must_use]
    pub const fn is_ad_block(&self) -> bool {
        self.ad_block
    }

    /// Custom ad-block host list used when [`is_ad_block`](Self::is_ad_block) is enabled.
    #[must_use]
    pub const fn ad_block_list(&self) -> Option<&AdBlockList> {
        self.ad_block_list.as_ref()
    }

    /// Unpacked extension directories to install via `webExtension.install`.
    #[must_use]
    pub fn extensions(&self) -> &[PathBuf] {
        &self.extensions
    }

    /// Packed extension archives to install via `webExtension.install`.
    #[must_use]
    pub fn extension_archives(&self) -> &[ExtensionArchive] {
        &self.extension_archives
    }

    /// Configured virtual display (`Xvfb`) geometry for headed Linux runs, if set.
    #[must_use]
    pub const fn virtual_display(&self) -> Option<VirtualDisplay> {
        self.virtual_display
    }
}

/// Fluent configuration builder that customizes Firefox binary discovery,
/// headless mode, `user.js` preferences, and startup/command timeouts.
#[derive(Debug, Clone, Default)]
pub struct FirefoxBidiOptionsBuilder {
    inner: FirefoxBidiOptions,
}

impl FirefoxBidiOptionsBuilder {
    /// Applies settings from a shared [`BrowserConfig`] onto this builder.
    ///
    /// Translates headless mode, binary path, profile directory, remote debugging
    /// port, window size, Firefox launch switches (`Incognito`, `Devtools`),
    /// proxy/PAC preferences, user agent, locale, and explicit `session.firefox`
    /// arguments and preferences.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if a
    /// configured proxy or PAC URL fails to parse.
    pub fn browser_config(mut self, config: &BrowserConfig) -> Result<Self, SeleniumBaseError> {
        let launch = &config.browser;
        self.inner.headless = launch.headless;
        if let Some(path) = &launch.executable_path {
            self.inner.executable_path = Some(path.clone());
        }
        if let Some(dir) = &launch.user_data_dir {
            self.inner.user_data_dir = Some(dir.clone());
        }
        if let Some(port) = launch.debugging_port {
            self.inner.debugging_port = port;
        }
        self.inner.accept_insecure_certs = launch.tls.accepts_insecure_certs_capability();
        self.inner.url.clone_from(&launch.url);
        self.inner.timezone.clone_from(&launch.timezone);
        self.inner.geolocation = launch.geolocation;
        self.inner.window_position = launch.window_position;
        self.inner.mobile = launch.mobile;
        self.inner.device_metrics = launch.device_metrics;
        self.inner.ad_block = launch.ad_block;
        self.inner.ad_block_list.clone_from(&launch.ad_block_list);
        self.inner.extensions.clone_from(&launch.extensions);
        self.inner
            .extension_archives
            .clone_from(&config.session.extension_archives);
        self.inner.virtual_display = launch.virtual_display;

        if let Some(size) = launch.window_size {
            push_unique(
                &mut self.inner.extra_args,
                format!("--width={}", size.width),
            );
            push_unique(
                &mut self.inner.extra_args,
                format!("--height={}", size.height),
            );
        }
        if launch.has(LaunchSwitch::Incognito) {
            push_unique(&mut self.inner.extra_args, "-private".to_owned());
        }
        if launch.has(LaunchSwitch::Devtools) && !launch.headless {
            push_unique(&mut self.inner.extra_args, "-devtools".to_owned());
        }
        for arg in config.session.firefox.args() {
            push_unique(&mut self.inner.extra_args, arg.clone());
        }

        let mut base_prefs = firefox_preferences(launch.switches_on());
        if let Some(proxy) = launch.proxy.effective_server() {
            let proxy: ProxyAddress = proxy.parse()?;
            let bypass = launch.proxy.effective_bypass_list();
            base_prefs.extend(proxy.firefox_preferences(&bypass));
            if launch.proxy.preset.is_some() {
                base_prefs.insert(
                    "network.proxy.allow_hijacking_localhost".to_owned(),
                    json!(true),
                );
            }
        }
        if launch.tls.accepts_insecure_certs_capability() {
            base_prefs.insert("security.enterprise_roots.enabled".to_owned(), json!(true));
        }
        if let Some(pac) = &launch.proxy.pac_url {
            let pac: PacUrl = pac.parse()?;
            base_prefs.extend(pac.firefox_preferences());
        }
        if let Some(agent) = &launch.user_agent {
            base_prefs.insert("general.useragent.override".to_owned(), json!(agent));
        }
        if let Some(locale) = &launch.lang {
            base_prefs.insert("intl.accept_languages".to_owned(), json!(locale));
        }
        if let Some(platform) = &launch.platform {
            base_prefs.insert("general.platform.override".to_owned(), json!(platform));
        }
        if let Some((lat, lon, accuracy)) = launch.geolocation {
            let acc = accuracy.unwrap_or(100.0);
            base_prefs.insert("geo.enabled".to_owned(), json!(true));
            base_prefs.insert("geo.prompt.testing".to_owned(), json!(true));
            base_prefs.insert("geo.prompt.testing.allow".to_owned(), json!(true));
            base_prefs.insert(
                "geo.provider.network.url".to_owned(),
                json!(format!(
                    "data:application/json,{{\"location\":{{\"lat\":{lat},\"lng\":{lon}}},\"accuracy\":{acc}}}"
                )),
            );
        }
        if launch.mobile || launch.device_metrics.is_some() {
            base_prefs.insert("dom.w3c_touch_events.enabled".to_owned(), json!(1));
        }
        for (key, value) in config.session.firefox.preferences_over(base_prefs) {
            self.inner.prefs.insert(key, value);
        }
        Ok(self)
    }

    /// Overrides the Firefox binary path instead of discovering it automatically.
    #[must_use]
    pub fn executable_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.inner.executable_path = Some(path.into());
        self
    }

    /// Connects to an already-running Firefox WebDriver BiDi WebSocket endpoint
    /// (`ws://127.0.0.1:<port>/session`) instead of spawning Firefox.
    #[must_use]
    pub fn ws_url(mut self, url: impl Into<String>) -> Self {
        self.inner.ws_url = Some(url.into());
        self
    }

    /// Enables or disables `--headless`.
    #[must_use]
    pub fn headless(mut self, headless: bool) -> Self {
        self.inner.headless = headless;
        self
    }

    /// Uses `dir` as the Firefox `--profile` directory instead of a temporary directory.
    #[must_use]
    pub fn user_data_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.inner.user_data_dir = Some(dir.into());
        self
    }

    /// Sets the `--remote-debugging-port` (`0` picks a free ephemeral port).
    #[must_use]
    pub fn debugging_port(mut self, port: u16) -> Self {
        self.inner.debugging_port = port;
        self
    }

    /// Appends an extra command-line argument passed to Firefox.
    #[must_use]
    pub fn extra_arg(mut self, arg: impl Into<String>) -> Self {
        self.inner.extra_args.push(arg.into());
        self
    }

    /// Sets a Firefox preference written into `user.js` before launch.
    #[must_use]
    pub fn pref(mut self, key: impl Into<String>, value: Value) -> Self {
        self.inner.prefs.insert(key.into(), value);
        self
    }

    /// Sets how long launch waits for Firefox's BiDi port to accept connections.
    #[must_use]
    pub fn startup_timeout(mut self, timeout: Duration) -> Self {
        self.inner.startup_timeout = timeout;
        self
    }

    /// Sets the per-command WebDriver BiDi response timeout.
    #[must_use]
    pub fn command_timeout(mut self, timeout: Duration) -> Self {
        self.inner.command_timeout = timeout;
        self
    }

    /// Requests `acceptInsecureCerts: true` in `session.new` capabilities.
    #[must_use]
    pub const fn accept_insecure_certs(mut self) -> Self {
        self.inner.accept_insecure_certs = true;
        self
    }

    /// Sets an initial URL to open after the BiDi session connects.
    #[must_use]
    pub fn url(mut self, url: impl Into<String>) -> Self {
        self.inner.url = Some(url.into());
        self
    }

    /// Sets a timezone override applied via `emulation.setTimezoneOverride`.
    #[must_use]
    pub fn timezone(mut self, timezone: impl Into<String>) -> Self {
        self.inner.timezone = Some(timezone.into());
        self
    }

    /// Sets geolocation coordinates applied via `emulation.setGeolocationOverride`.
    #[must_use]
    pub const fn geolocation(
        mut self,
        latitude: f64,
        longitude: f64,
        accuracy: Option<f64>,
    ) -> Self {
        self.inner.geolocation = Some((latitude, longitude, accuracy));
        self
    }

    /// Sets the initial window position applied where supported.
    #[must_use]
    pub const fn window_position(mut self, position: WindowPosition) -> Self {
        self.inner.window_position = Some(position);
        self
    }

    /// Enables mobile viewport and touch emulation.
    #[must_use]
    pub const fn mobile(mut self) -> Self {
        self.inner.mobile = true;
        self
    }

    /// Sets explicit viewport metrics applied via `browsingContext.setViewport`.
    #[must_use]
    pub const fn device_metrics(mut self, metrics: DeviceMetrics) -> Self {
        self.inner.device_metrics = Some(metrics);
        self
    }

    /// Enables request-level ad blocking.
    #[must_use]
    pub const fn ad_block(mut self) -> Self {
        self.inner.ad_block = true;
        self
    }

    /// Sets a custom ad-block host list and turns ad blocking on.
    #[must_use]
    pub fn ad_block_list(mut self, list: AdBlockList) -> Self {
        self.inner.ad_block = true;
        self.inner.ad_block_list = Some(list);
        self
    }

    /// Appends an unpacked extension directory to install via `webExtension.install`.
    #[must_use]
    pub fn extension(mut self, dir: impl Into<PathBuf>) -> Self {
        self.inner.extensions.push(dir.into());
        self
    }

    /// Appends a packed extension archive to install via `webExtension.install`.
    #[must_use]
    pub fn extension_archive(mut self, archive: ExtensionArchive) -> Self {
        self.inner.extension_archives.push(archive);
        self
    }

    /// Configures a virtual X display (`Xvfb`) for headed Linux runs.
    #[must_use]
    pub const fn virtual_display(mut self, display: VirtualDisplay) -> Self {
        self.inner.virtual_display = Some(display);
        self
    }

    /// Finalizes the configured options, keeping default timeouts and ephemeral
    /// port selection for any fields left unset.
    #[must_use]
    pub fn build(self) -> FirefoxBidiOptions {
        self.inner
    }
}

fn push_unique(args: &mut Vec<String>, arg: String) {
    if !args.contains(&arg) {
        args.push(arg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::kind::Browser;
    use crate::base::options::{FirefoxOptions, WindowSize};

    #[test]
    fn browser_config_bridges_launch_settings_proxy_and_firefox_options() {
        let mut ff = FirefoxOptions::default();
        ff.add_args("private-window").expect("valid firefox arg");
        ff.add_preferences("javascript.enabled:true,intl.accept_languages:fr")
            .expect("valid firefox prefs");

        let config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .headless(true)
            .browser_binary_path("/usr/bin/firefox")
            .user_data_dir("/tmp/ff-profile")
            .remote_debug_port(9229)
            .window_size(WindowSize::new(1280, 720))
            .incognito(true)
            .block_images(true)
            .disable_js(true)
            .user_agent("CustomFirefox/140")
            .locale("de-DE")
            .proxy("http://proxy.internal:8080")
            .firefox_options(ff)
            .build()
            .expect("valid config");

        let opts = FirefoxBidiOptions::browser_config(&config).expect("bridge succeeds");
        assert!(opts.is_headless());
        assert_eq!(
            opts.executable_path().map(PathBuf::as_path),
            Some(std::path::Path::new("/usr/bin/firefox"))
        );
        assert_eq!(
            opts.user_data_dir().map(PathBuf::as_path),
            Some(std::path::Path::new("/tmp/ff-profile"))
        );
        assert_eq!(opts.debugging_port(), 9229);
        assert!(opts.extra_args().contains(&"--width=1280".to_owned()));
        assert!(opts.extra_args().contains(&"--height=720".to_owned()));
        assert!(opts.extra_args().contains(&"-private".to_owned()));
        assert!(opts.extra_args().contains(&"--private-window".to_owned()));
        assert_eq!(opts.prefs()["permissions.default.image"], json!(2));
        assert_eq!(opts.prefs()["javascript.enabled"], json!(true));
        assert_eq!(opts.prefs()["intl.accept_languages"], json!("fr"));
        assert_eq!(
            opts.prefs()["general.useragent.override"],
            json!("CustomFirefox/140")
        );
        assert_eq!(opts.prefs()["network.proxy.type"], json!(1));
        assert_eq!(opts.prefs()["network.proxy.http"], json!("proxy.internal"));
        assert_eq!(opts.prefs()["network.proxy.http_port"], json!(8080));
    }

    #[test]
    fn browser_config_strips_credentials_from_firefox_proxy_prefs() {
        let config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .proxy("user:hunter2@proxy.internal:8080")
            .build()
            .expect("valid config");

        let opts = FirefoxBidiOptions::browser_config(&config)
            .expect("authenticated proxy is allowed for BiDi auth");
        assert_eq!(opts.prefs()["network.proxy.type"], json!(1));
        assert_eq!(opts.prefs()["network.proxy.http"], json!("proxy.internal"));
        assert_eq!(opts.prefs()["network.proxy.http_port"], json!(8080));
        let rendered = serde_json::to_string(opts.prefs()).expect("serializes");
        assert!(!rendered.contains("hunter2"), "{rendered}");
    }

    #[test]
    fn browser_config_preserves_tls_emulation_ad_block_proxy_preset_and_extensions() {
        let ad_list = AdBlockList::from_hosts(["ads.example.com"]).expect("valid host");
        let archive = ExtensionArchive::try_new("/tmp/helper.zip").expect("valid archive");
        let config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .allow_insecure_certs()
            .start_page("https://example.com/start")
            .timezone("America/New_York")
            .geolocation(37.7749, -122.4194, Some(15.0))
            .platform("Linux x86_64")
            .window_position(WindowPosition::new(24, 48))
            .mobile(true)
            .device_metrics(DeviceMetrics::new(412, 915, 2.625))
            .ad_block_list(ad_list.clone())
            .proxy_preset(crate::base::options::ProxyPreset::Burp)
            .extension_dir("/tmp/ff-unpacked-ext")
            .extension_archive(archive.clone())
            .virtual_display(VirtualDisplay::new(1440, 900))
            .build()
            .expect("valid config");

        let opts = FirefoxBidiOptions::browser_config(&config).expect("bridge succeeds");
        assert!(opts.accept_insecure_certs());
        assert_eq!(opts.url(), Some("https://example.com/start"));
        assert_eq!(opts.timezone(), Some("America/New_York"));
        assert_eq!(opts.geolocation(), Some((37.7749, -122.4194, Some(15.0))));
        assert_eq!(opts.window_position(), Some(WindowPosition::new(24, 48)));
        assert!(opts.is_mobile());
        assert_eq!(
            opts.device_metrics(),
            Some(DeviceMetrics::new(412, 915, 2.625))
        );
        assert!(opts.is_ad_block());
        assert_eq!(opts.ad_block_list(), Some(&ad_list));
        assert_eq!(opts.extensions(), &[PathBuf::from("/tmp/ff-unpacked-ext")]);
        assert_eq!(opts.extension_archives(), &[archive]);
        assert_eq!(opts.virtual_display(), Some(VirtualDisplay::new(1440, 900)));

        assert_eq!(
            opts.prefs()["security.enterprise_roots.enabled"],
            json!(true)
        );
        assert_eq!(
            opts.prefs()["general.platform.override"],
            json!("Linux x86_64")
        );
        assert_eq!(opts.prefs()["dom.w3c_touch_events.enabled"], json!(1));
        assert_eq!(opts.prefs()["geo.enabled"], json!(true));
        assert_eq!(opts.prefs()["network.proxy.type"], json!(1));
        assert_eq!(opts.prefs()["network.proxy.http"], json!("127.0.0.1"));
        assert_eq!(opts.prefs()["network.proxy.http_port"], json!(8080));
        assert_eq!(
            opts.prefs()["network.proxy.allow_hijacking_localhost"],
            json!(true)
        );
    }
}
