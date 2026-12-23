//! Launch and connection options for driverless Firefox WebDriver BiDi.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};

use crate::base::config::BrowserConfig;
use crate::base::options::{LaunchSwitch, PacUrl, ProxyAddress, firefox_preferences};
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
    /// configured proxy or PAC URL fails to parse or carries credentials that
    /// Firefox preferences cannot represent.
    pub fn browser_config(
        mut self,
        config: &BrowserConfig,
    ) -> Result<Self, SeleniumBaseError> {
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
        if let Some(size) = launch.window_size {
            push_unique(&mut self.inner.extra_args, format!("--width={}", size.width));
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
        if let Some(proxy) = &launch.proxy.server {
            let proxy: ProxyAddress = proxy.parse()?;
            if proxy.credentials().is_some() {
                return Err(SeleniumBaseError::invalid_config(
                    crate::base::config::FIREFOX_PROXY_LOGIN,
                ));
            }
            base_prefs.extend(proxy.firefox_preferences(&launch.proxy.bypass_list));
        }
        if let Some(pac) = &launch.proxy.pac_url {
            let pac: PacUrl = pac.parse()?;
            if pac.credentials().is_some() {
                return Err(SeleniumBaseError::invalid_config(
                    crate::base::config::FIREFOX_PROXY_LOGIN,
                ));
            }
            base_prefs.extend(pac.firefox_preferences());
        }
        if let Some(agent) = &launch.user_agent {
            base_prefs.insert("general.useragent.override".to_owned(), json!(agent));
        }
        if let Some(locale) = &launch.lang {
            base_prefs.insert("intl.accept_languages".to_owned(), json!(locale));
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
            .executable_path("/usr/bin/firefox")
            .user_data_dir("/tmp/ff-profile")
            .remote_debug_port(9229)
            .window_size(WindowSize::try_new(1280, 720).expect("valid window size"))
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
    fn browser_config_rejects_authenticated_proxy_for_firefox() {
        let config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .proxy("user:pass@proxy.internal:8080")
            .build()
            .expect("valid config");

        let error = FirefoxBidiOptions::browser_config(&config)
            .expect_err("authenticated proxy rejected for Firefox prefs");
        assert!(error.to_string().contains("Chrome or Edge"), "{error}");
    }
}
