//! How the options of [`Settings`] become a browser start-up: the launch options
//! that [`Settings::to_browser_config`] adds for the WebDriver engine, and
//! [`Settings::to_launch_options`] for the pure CDP engine.
//!
//! The browser settings are typed fields of [`Settings`] (the groups `browser` and `session`),
//! read by the readers of `config::text` when a variable or a file gives their text, so
//! a value that does not parse is refused where it is read, naming its source, and not at
//! launch. `BrowserConfig` and `Settings` hold the same two types, which `to_browser_config`
//! clones.

use crate::base::config::{Browser, BrowserConfig};
use crate::base::options::LaunchSwitch;
use crate::base::test_settings::TestData;

use crate::config::settings::Settings;

use crate::error::SeleniumBaseError;
use crate::sb_cdp::LaunchOptions;

#[cfg(test)]
mod tests;

impl Settings {
    /// Converts these settings into a `BrowserConfig` used by `BaseCase`.
    ///
    /// Settings that came from a file or the environment are checked already.
    /// For one built by hand, call [`validate`](Self::validate) first: a
    /// window with one side only is dropped here.
    #[must_use]
    pub fn to_browser_config(&self) -> BrowserConfig {
        self.apply_process_wide();
        let mut config = BrowserConfig {
            browser: self.browser.clone(),
            session: self.session.clone(),
            ..BrowserConfig::default()
        };

        // A multiplier below the minimum is raised to it, as `RunSettingsBuilder::timeout_multiplier` does.
        let mut run = self.run.clone();
        if let Some(multiplier) = run.timeout_multiplier {
            run = run.into_builder().timeout_multiplier(multiplier).build();
        }
        config.run = run;

        // What the settings mean beyond their values: `--headless1` is headless, a size with a
        // side of zero (a lone `SB_WINDOW_WIDTH`) is no size, and sharing a browser per module
        // is sharing browsers.
        if config.browser.has(LaunchSwitch::Headless1) {
            config.browser.headless = true;
        }
        if config
            .browser
            .window_size
            .is_some_and(|size| size.width == 0 || size.height == 0)
        {
            config.browser.window_size = None;
        }
        // A phone screen is a phone: `BrowserConfigBuilder::device_metrics` turns mobile
        // emulation on too.
        if config.browser.device_metrics.is_some() {
            config.browser.mobile = true;
        }

        config.session.reuse = self.session.reuse || self.session.reuse_class.is_some();

        // A file can hold any string for `env`; the variable is checked as it is read.
        config.test_data = self.test.data.clone();
        if let Some(env) = &self.test.data.env {
            match TestData::parse_env(env) {
                Ok(env) => config.test_data.env = Some(env),
                Err(error) => {
                    // A `Settings` that was read is checked already; this is one made by hand.
                    tracing::warn!(%error, "the test data of the settings is ignored");
                    config.test_data = TestData::default();
                }
            }
        }
        config
    }
}

impl Settings {
    /// Turns on what only the whole process can switch: `crumbs` keeps no cookies of a reused
    /// browser, as `browser::reuse::set_crumbs(true)` does.
    pub(super) fn apply_process_wide(&self) {
        #[cfg(feature = "webdriver")]
        if self.session.crumbs {
            crate::base::env_read::set_crumbs(/* on = */ true);
        }
    }

    /// These settings as the launch options of the pure CDP engine
    /// ([`Browser`](crate::sb_cdp::Browser) in `sb_cdp`).
    ///
    /// The browser is Chrome, Chromium (`browser = "chromium"`) or the binary `chrome_bin`
    /// names; another browser needs `chrome_bin`. The options are the ones a `BaseCase` gets from
    /// [`to_browser_config`](Self::to_browser_config), read by
    /// `LaunchOptionsBuilder::browser_config`: the headless setting (`headless` off starts a
    /// window), the phone (`mobile`, `device_metrics`), the proxy PAC file and bypass list,
    /// `block_images` and the other preferences, and the Chromium switches (`dark_mode`, ...).
    /// Settings that only a WebDriver server reads (`server`, `driver_version`, `firefox_arg`,
    /// ...) are ignored.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for a browser the engine cannot start, for
    /// `incognito` together with `guest_mode`, and for a value that does not parse; and the
    /// error of a fingerprint file that cannot be read.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::browser::options::LaunchSwitch;
    /// use seleniumbase_rs::Settings;
    ///
    /// let mut settings = Settings::default();
    /// settings.browser.headless = true;
    /// settings.browser.set(LaunchSwitch::DarkMode, true);
    /// settings.browser.user_agent = Some("tests/1.0".to_owned());
    /// let options = settings.to_launch_options()?;
    /// assert!(options.is_headless());
    /// assert_eq!(options.user_agent(), Some("tests/1.0"));
    /// let args = options.browser_args(std::path::Path::new("/tmp/profile"));
    /// assert!(args.iter().any(|arg| {
    ///     arg.strip_prefix("--enable-features=")
    ///         .is_some_and(|list| list.split(',').any(|f| f == "WebContentsForceDark"))
    /// }));
    /// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
    /// ```
    pub fn to_launch_options(&self) -> Result<LaunchOptions, SeleniumBaseError> {
        let browser = &self.browser.kind;
        // The pure CDP engine starts Chrome, Chromium or the program `chrome_bin` names.
        if self.browser.executable_path.is_none()
            && !matches!(browser, Browser::Chrome | Browser::Chromium)
        {
            return Err(SeleniumBaseError::invalid_config(format!(
                "the pure CDP engine starts Chrome or Chromium; set chrome_bin to run {browser}"
            )));
        }
        #[cfg_attr(
            not(feature = "plugins"),
            expect(unused_mut, reason = "only the plugins feature changes the config")
        )]
        let mut config = self.to_browser_config();
        #[cfg(feature = "plugins")]
        {
            config = config
                .into_builder()
                .plugin_selection(&self.plugins)
                .build()?;
        }
        LaunchOptions::builder().browser_config(&config).build()
    }
}
