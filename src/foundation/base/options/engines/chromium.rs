//! Chrome / Edge option helpers for undetected-chrome (UC) stealth profiles.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::base::options::{
    BrowserSettings, Bundled, LaunchSwitch, LocaleCode, MobileEmulation, SessionSettings,
    chrome_preferences, emulated_phone_for, mobile_user_agent_for_browser, switch_args,
    without_credentials,
};
use crate::error::SeleniumBaseError;
use thirtyfour::LoggingPrefsLogLevel;
use thirtyfour::common::capabilities::chromium::ChromiumLikeCapabilities;

/// The offline fallback mobile user agent and dynamic major-version builders.
pub use crate::base::options::{
    MOBILE_USER_AGENT, default_mobile_user_agent, mobile_user_agent_for_binary,
    mobile_user_agent_for_major,
};

/// Chrome's port for its remote debugger when none is named.
pub use crate::base::options::DEFAULT_REMOTE_DEBUG_PORT;

/// Collection of browser launch options that reduce automation fingerprints.
#[derive(Clone, Default)]
pub struct StealthOptions {
    /// Launches Chromium with `--headless=new` and suppresses visible window chrome.
    pub headless: bool,
    /// Initial viewport dimensions as `WIDTH,HEIGHT` in pixels for `--window-size`.
    pub window_size: Option<String>,
    /// `X,Y` of the window's top-left corner, for `--window-position`.
    pub window_position: Option<String>,
    /// Custom `User-Agent` string passed via `--user-agent`.
    pub user_agent: Option<String>,
    /// BCP 47 locale tag passed to `--lang` and `intl.accept_languages`.
    pub locale: Option<String>,
    /// Proxy server specification (`[scheme://][user:pass@]host:port`) for `--proxy-server`.
    pub proxy: Option<String>,
    /// Proxy auto-configuration script URL passed via `--proxy-pac-url`.
    pub proxy_pac_url: Option<String>,
    /// Filesystem path to the persistent Chromium profile directory (`--user-data-dir`).
    pub user_data_dir: Option<String>,
    /// Comma-separated paths to unpacked browser extensions (`--load-extension`).
    pub extension_dir: Option<String>,
    /// Enables mobile viewport defaults (`390,844`) and phone user-agent emulation.
    pub mobile: bool,
    /// Whether the session blocks ad hosts. It adds no launch argument; see
    /// `BrowserSession::apply_ad_block`.
    pub ad_block: bool,
    /// Applies undetected-chrome flags (`--disable-blink-features=AutomationControlled`, etc.).
    pub uc: bool,
    /// Headers supplied to the CDP network reactor when intercepting requests.
    pub extra_headers: HashMap<String, String>,
    /// Extra Chromium/Edge command-line arguments supplied by integrations.
    pub extra_args: Vec<String>,
    /// Optional explicit path to a patched or custom browser binary.
    pub binary_path: Option<PathBuf>,
    /// The browser settings of the configuration these options came from:
    /// preferences, page load strategy, mobile emulation, extensions and so on.
    pub browser: BrowserSettings,
    /// The session settings of the configuration these options came from.
    pub session: SessionSettings,
}

// Written by hand: the proxy URL may carry a password and the extra headers
// may carry credentials, and neither should reach a log.
impl std::fmt::Debug for StealthOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut header_names: Vec<&String> = self.extra_headers.keys().collect();
        header_names.sort();
        f.debug_struct("StealthOptions")
            .field("headless", &self.headless)
            .field("window_size", &self.window_size)
            .field("window_position", &self.window_position)
            .field("user_agent", &self.user_agent)
            .field("locale", &self.locale)
            .field("proxy", &self.proxy.as_deref().map(without_credentials))
            .field(
                "proxy_pac_url",
                &self.proxy_pac_url.as_deref().map(without_credentials),
            )
            .field("user_data_dir", &self.user_data_dir)
            .field("extension_dir", &self.extension_dir)
            .field("mobile", &self.mobile)
            .field("ad_block", &self.ad_block)
            .field("uc", &self.uc)
            .field("extra_header_names", &header_names)
            .field("extra_args", &self.extra_args)
            .field("binary_path", &self.binary_path)
            .field("browser", &self.browser)
            .field("session", &self.session)
            .finish()
    }
}

impl StealthOptions {
    /// Applies the options to a Chromium-like capabilities object.
    pub(crate) fn apply_to<C: ChromiumLikeCapabilities>(
        &self,
        caps: &mut C,
    ) -> Result<(), SeleniumBaseError> {
        // Baseline stability flags. The sandbox is only turned off where it
        // commonly cannot start (containers and root shells on Linux), and the
        // GPU only where there is no screen to draw on, because a browser with
        // no GPU reports a software renderer that pages can tell apart.
        caps.add_arg("--disable-dev-shm-usage")?;
        if cfg!(target_os = "linux") {
            caps.add_arg("--no-sandbox")?;
        }
        // Baseline startup, compositor, and screenshot flags matching
        // Puppeteer/Playwright defaults so fresh Chromium profiles skip
        // first-run, component-update, field-trial, and ICC work.
        for arg in BASELINE_CHROME_ARGS {
            caps.add_arg(arg)?;
        }
        caps.add_arg(DEFAULT_DISABLED_FEATURES_ARG)?;
        caps.add_arg(DEFAULT_ENABLED_FEATURES_ARG)?;
        if !self.uc && self.session.driver_mode() != crate::base::kind::DriverMode::Cdp {
            for arg in NON_UC_STARTUP_ARGS {
                caps.add_arg(arg)?;
            }
        }
        if self.headless {
            // `--disable-gpu` comes from `switch_args`: a test that needs WebGL
            // (`enable_3d_apis`, `swiftshader`) keeps the GPU.
            for arg in ["--headless=new", "--hide-scrollbars", "--mute-audio"] {
                caps.add_arg(arg)?;
            }
        }

        // Maximized, a headed window takes the screen and no size is asked for.
        let maximize = !self.headless && self.browser.has(LaunchSwitch::Maximize);
        let size =
            self.window_size
                .as_deref()
                .unwrap_or(if self.mobile { "390,844" } else { "1280,720" });
        if !maximize {
            caps.add_arg(&format!("--window-size={size}"))?;
        }
        if let Some(position) = self.window_position.as_deref() {
            caps.add_arg(&format!("--window-position={position}"))?;
        }

        // `ad_block` adds no argument: the hosts are refused over the DevTools
        // channel once the session is connected (`BrowserSession::apply_ad_block`).
        // It used to turn images off here, which blocked no ad.

        if let Some(locale) = self.locale.as_deref() {
            caps.add_arg(&format!("--lang={}", LocaleCode::normalise(locale)))?;
        }

        if let Some(user_agent) = self.user_agent.as_deref() {
            caps.add_arg(&format!("--user-agent={user_agent}"))?;
        }

        if let Some(proxy) = self.proxy.as_deref() {
            // Chrome reads no login here and a process list would show it.
            let server = proxy
                .parse::<crate::base::options::ProxyAddress>()?
                .chrome_server();
            caps.add_arg(&format!("--proxy-server={server}"))?;
        }

        if let Some(hosts) = self.browser.proxy.effective_bypass_chrome_value() {
            caps.add_arg(&format!("--proxy-bypass-list={hosts}"))?;
        }

        if let Some(spki_arg) = self.browser.tls.chromium_spki_arg()? {
            caps.add_arg(&spki_arg)?;
        }
        if self.browser.tls.accept_insecure_certs
            && !self.browser.has(LaunchSwitch::DisableWebSecurity)
        {
            caps.add_arg("--ignore-certificate-errors")?;
        }

        if let Some(pac_url) = self.proxy_pac_url.as_deref() {
            let pac = pac_url.parse::<crate::base::options::PacUrl>()?;
            caps.add_arg(&format!("--proxy-pac-url={}", pac.url()))?;
        }

        if let Some(user_data_dir) = self.user_data_dir.as_deref() {
            caps.add_arg(&format!("--user-data-dir={user_data_dir}"))?;
        }

        if let Some(extension_dir) = self.extension_dir.as_deref() {
            caps.add_arg(&format!("--load-extension={extension_dir}"))?;
        }

        // A phone user agent only where the caller named none, dynamically
        // matching the selected/installed Chromium major version.
        if self.mobile && self.user_agent.is_none() {
            let effective_binary = self
                .binary_path
                .as_deref()
                .or(self.browser.executable_path.as_deref());
            let mobile_ua = mobile_user_agent_for_browser(self.browser.kind, effective_binary);
            caps.add_arg(&format!("--user-agent={mobile_ua}"))?;
        }

        if let Some(binary) = self.binary_path.as_deref() {
            let binary_str = binary.display().to_string();
            caps.set_binary(&binary_str).map_err(|e| {
                SeleniumBaseError::invalid_config(format!(
                    "failed to set chrome binary to {binary_str}: {e:#}"
                ))
                .with_source(e)
            })?;
        }

        if self.uc || self.session.driver_mode() == crate::base::kind::DriverMode::Cdp {
            let test_type = if self.browser.has(LaunchSwitch::NoTestType) {
                TestTypeFlag::Omit
            } else {
                TestTypeFlag::Include
            };
            apply_undetected_args(caps, test_type)?;
        }

        self.apply_launch_settings(caps)?;

        for arg in &self.extra_args {
            if arg.starts_with('-') {
                caps.add_arg(arg)?;
            } else {
                caps.add_arg(&format!("--{arg}"))?;
            }
        }

        // Chrome reads only the last `--disable-features=`, and several of the
        // arguments above carry one.
        merge_feature_switch(caps, "disable-features")?;
        merge_feature_switch(caps, "enable-features")?;

        Ok(())
    }

    /// The part of [`apply_to`](Self::apply_to) that comes from
    /// [`BrowserSettings`]: preferences, page load strategy, mobile emulation,
    /// extensions, sync, the remote debugger and the DevTools event log.
    fn apply_launch_settings<C: ChromiumLikeCapabilities>(
        &self,
        caps: &mut C,
    ) -> Result<(), SeleniumBaseError> {
        let launch = &self.browser;

        if let Some(strategy) = self.session.page_load_strategy {
            caps.set_page_load_strategy(strategy.into())?;
        }

        let mut preferences = chrome_preferences(launch.switches_on());
        // Python sets the language preference as well as `--lang`, so the
        // `Accept-Language` header follows the locale.
        if let Some(locale) = self.locale.as_deref() {
            preferences.insert(
                "intl.accept_languages".into(),
                serde_json::json!(LocaleCode::normalise(locale)),
            );
        }

        if !preferences.is_empty() {
            caps.add_experimental_option("prefs", preferences)?;
        }

        // The phone screen: the one that was asked for, or the default one when
        // only `mobile` is on. The undetected mode would show the capability, so
        // it is sent the same phone over DevTools instead
        // (`BrowserSession::apply_mobile_emulation`).
        let mobile = if self.mobile {
            MobileEmulation::Enabled
        } else {
            MobileEmulation::Disabled
        };
        if !self.uc
            && let Some((metrics, user_agent)) = emulated_phone_for(
                mobile,
                launch.device_metrics,
                self.user_agent.as_deref(),
                launch.kind,
                self.binary_path
                    .as_deref()
                    .or(launch.executable_path.as_deref()),
            )
        {
            caps.add_experimental_option(
                "mobileEmulation",
                metrics.mobile_emulation(user_agent.as_deref()),
            )?;
        }

        // Chrome Sync is off unless it was asked for. The undetected-mode
        // arguments already carry the switch, so it is taken out for the one
        // case that wants sync.
        if launch.has(LaunchSwitch::EnableSync) {
            caps.remove_arg("--disable-sync")?;
        } else {
            caps.add_arg("--disable-sync")?;
        }

        // UC Mode adds `--disable-popup-blocking` by default so tab-opening
        // helpers work; `EnablePopupBlocking` omits it for tighter stealth
        // (upstream SeleniumBase 4.60.3 `--enable-popup-blocking` / `--epb`).
        if self.uc && launch.has(LaunchSwitch::EnablePopupBlocking) {
            caps.remove_arg("--disable-popup-blocking")?;
        }

        if launch.has(LaunchSwitch::AutomationExtension) {
            caps.add_experimental_option("useAutomationExtension", true)?;
        }

        let mut loads_extensions = self.extension_dir.is_some();
        for archive in &self.session.extension_archives {
            caps.add_encoded_extension(&archive.encoded()?)?;
            loads_extensions = true;
        }
        for (switch, bundled) in [
            (LaunchSwitch::DisableCsp, Bundled::DisableCsp),
            (LaunchSwitch::RecorderExtension, Bundled::Recorder),
        ] {
            if launch.has(switch) {
                caps.add_encoded_extension(&bundled.encoded())?;
                loads_extensions = true;
            }
        }
        if loads_extensions {
            // Chrome 137 and later ignore `--load-extension` unless this
            // feature is off.
            caps.add_arg("--disable-features=DisableLoadExtensionCommandLineSwitch")?;
        } else if !self.uc
            && self.session.driver_mode() != crate::base::kind::DriverMode::Cdp
            && !self
                .extra_args
                .iter()
                .any(|arg| arg.contains("load-extension"))
        {
            caps.add_arg("--disable-extensions")?;
        }

        // The on/off switches that are Chromium arguments (dark mode, incognito,
        // guest, devtools, web security, GPU, `--disable-features`, ...), in one
        // place and a fixed order.
        for arg in switch_args(launch, self.headless, loads_extensions) {
            caps.add_arg(&arg)?;
        }

        if let Some(port) = launch.debugging_port {
            caps.add_arg(&format!("--remote-debugging-port={port}"))?;
        }

        if self.session.cdp_events.captures(self.uc) {
            caps.set_logging_prefs("performance", LoggingPrefsLogLevel::All)?;
            caps.set_logging_prefs("browser", LoggingPrefsLogLevel::All)?;
        }

        Ok(())
    }

    /// Returns the full list of Chrome/Edge launch arguments that these options
    /// would produce.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if
    /// applying the capabilities or launch flags fails.
    pub fn args(&self) -> Result<Vec<String>, SeleniumBaseError> {
        use thirtyfour::BrowserCapabilitiesHelper;
        use thirtyfour::DesiredCapabilities;
        let mut caps = DesiredCapabilities::chrome();
        self.apply_to(&mut caps)?;
        Ok(caps.args())
    }
}

/// Joins every `--<switch>=a,b` argument into the first one, keeping each
/// feature once.
///
/// Chrome keeps only the last occurrence of a switch, so two
/// `--disable-features=` arguments would silently drop the earlier list.
fn merge_feature_switch<C: ChromiumLikeCapabilities>(
    caps: &mut C,
    switch: &str,
) -> Result<(), SeleniumBaseError> {
    let prefix = format!("--{switch}=");
    let args = caps.args();
    if args.iter().filter(|arg| arg.starts_with(&prefix)).count() < 2 {
        return Ok(());
    }
    let mut features: Vec<&str> = Vec::new();
    for list in args.iter().filter_map(|arg| arg.strip_prefix(&prefix)) {
        for feature in list.split(',').map(str::trim).filter(|f| !f.is_empty()) {
            if !features.contains(&feature) {
                features.push(feature);
            }
        }
    }
    let merged_arg = format!("{prefix}{}", features.join(","));
    let mut merged = Vec::with_capacity(args.len());
    let mut placed = false;
    for arg in &args {
        if arg.starts_with(&prefix) {
            if !placed {
                merged.push(merged_arg.clone());
                placed = true;
            }
        } else {
            merged.push(arg.clone());
        }
    }
    caps.set_browser_option("args", merged)?;
    Ok(())
}

/// Chromium features disabled by default on every Chromium WebDriver launch
/// (merged with caller/plugin `--disable-features` via `merge_feature_switch`).
const DEFAULT_DISABLED_FEATURES_ARG: &str = "--disable-features=Translate,AcceptCHFrame,\
    AvoidUnnecessaryBeforeUnloadCheckSync,CalculateNativeWinOcclusion,\
    DestroyProfileOnBrowserClose,LensOverlay,MediaRouter,OptimizationHints,PaintHolding,\
    NetworkTimeServiceQuerying,AimEnabled,PreconnectToSearch,WebUIReloadButton,\
    WebUIOmniboxPopup,WebUIOmniboxAimPopup";

/// Chromium features enabled by default on every Chromium WebDriver launch
/// (merged with `--dark` and caller/plugin `--enable-features` via `merge_feature_switch`).
const DEFAULT_ENABLED_FEATURES_ARG: &str =
    "--enable-features=CDPScreenshotNewSurface,SkipListAccountsWithoutGaiaCookies";

/// Baseline startup, compositor, and screenshot flags shared across all
/// Chromium sessions (disjoint from [`UC_ARGS`]).
const BASELINE_CHROME_ARGS: [&str; 15] = [
    "--disable-background-timer-throttling",
    "--disable-backgrounding-occluded-windows",
    "--disable-renderer-backgrounding",
    "--disable-ipc-flooding-protection",
    "--disable-component-update",
    "--disable-component-extensions-with-background-pages",
    "--disable-hang-monitor",
    "--disable-field-trial-config",
    "--disable-breakpad",
    "--disable-crash-reporter",
    "--disable-stack-profiler",
    "--allow-pre-commit-input",
    "--force-color-profile=srgb",
    "--optimization-guide-performance-class=8",
    "--no-service-autorun",
];

/// Startup flags added for non-UC WebDriver Chromium sessions (already included
/// in [`UC_ARGS`] for undetected/CDP sessions; `--disable-sync` is handled in
/// `apply_launch_settings` so `LaunchSwitch::EnableSync` can keep sync on).
const NON_UC_STARTUP_ARGS: [&str; 10] = [
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-search-engine-choice-screen",
    "--disable-default-apps",
    "--disable-client-side-phishing-detection",
    "--disable-popup-blocking",
    "--disable-prompt-on-repost",
    "--metrics-recording-only",
    "--password-store=basic",
    "--use-mock-keychain",
];

/// The standard undetected-chrome launch arguments.
const UC_ARGS: [&str; 18] = [
    "--disable-blink-features=AutomationControlled",
    "--disable-infobars",
    "--test-type",
    "--disable-popup-blocking",
    "--no-first-run",
    "--disable-notifications",
    "--disable-background-networking",
    "--disable-client-side-phishing-detection",
    "--disable-default-apps",
    "--disable-prompt-on-repost",
    "--disable-sync",
    "--disable-translate",
    "--metrics-recording-only",
    "--no-default-browser-check",
    "--password-store=basic",
    "--use-mock-keychain",
    "--disable-search-engine-choice-screen",
    "--safebrowsing-disable-download-protection",
];

/// Whether `--test-type` is passed among undetected-chrome launch arguments.
#[derive(Clone, Copy, Eq, PartialEq)]
enum TestTypeFlag {
    Include,
    Omit,
}

/// Adds the standard undetected-chrome launch arguments.
fn apply_undetected_args<C: ChromiumLikeCapabilities>(
    caps: &mut C,
    test_type: TestTypeFlag,
) -> Result<(), SeleniumBaseError> {
    for arg in UC_ARGS {
        if test_type == TestTypeFlag::Omit && arg == "--test-type" {
            continue;
        }
        caps.add_arg(arg)?;
    }
    caps.add_exclude_switch("enable-automation")?;
    caps.add_experimental_option("useAutomationExtension", false)?;
    Ok(())
}

/// Returns the default list of undetected-chrome launch arguments.
#[must_use]
pub fn default_uc_args() -> Vec<String> {
    UC_ARGS.iter().map(|s| (*s).to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use thirtyfour::BrowserCapabilitiesHelper;
    use thirtyfour::DesiredCapabilities;

    #[test]
    fn uc_args_contain_automation_switch() {
        let args = default_uc_args();
        assert!(args.contains(&"--disable-blink-features=AutomationControlled".to_owned()));
    }

    #[test]
    fn apply_to_adds_stealth_args() {
        let mut caps = DesiredCapabilities::chrome();
        let opts = StealthOptions {
            uc: true,
            window_size: Some("1920,1080".to_owned()),
            ..Default::default()
        };
        opts.apply_to(&mut caps).expect("apply to should succeed");
        let args = caps.args();
        assert!(args.contains(&"--disable-blink-features=AutomationControlled".to_owned()));
        assert!(args.contains(&"--window-size=1920,1080".to_owned()));
        assert!(!args.iter().any(|a| a.contains("enable-automation")));
    }

    #[test]
    fn enable_popup_blocking_omits_disable_popup_blocking_in_uc_mode() {
        let mut default_caps = DesiredCapabilities::chrome();
        let default_opts = StealthOptions {
            uc: true,
            ..Default::default()
        };
        default_opts
            .apply_to(&mut default_caps)
            .expect("apply to should succeed");
        assert!(
            default_caps
                .args()
                .contains(&"--disable-popup-blocking".to_owned())
        );

        let mut blocking_caps = DesiredCapabilities::chrome();
        let mut browser = BrowserSettings::default();
        browser.set(LaunchSwitch::EnablePopupBlocking, true);
        let blocking_opts = StealthOptions {
            uc: true,
            browser,
            ..Default::default()
        };
        blocking_opts
            .apply_to(&mut blocking_caps)
            .expect("apply to should succeed");
        assert!(
            !blocking_caps
                .args()
                .contains(&"--disable-popup-blocking".to_owned())
        );
    }

    #[test]
    fn ad_blocking_does_not_turn_images_off() {
        // The hosts are refused over the DevTools channel once the session is
        // connected (`BrowserSession::apply_ad_block`); a launch argument that
        // turned images off would also stop the images of every other site.
        // `--block-images` is the setting for that.
        let blocking = StealthOptions {
            ad_block: true,
            ..Default::default()
        };
        let args = blocking.args().expect("args should succeed");
        assert!(
            !args.iter().any(|a| a.contains("imagesEnabled")),
            "{args:?}"
        );
    }

    #[test]
    fn mobile_defaults_do_not_override_what_the_caller_set() {
        let own = StealthOptions {
            mobile: true,
            user_agent: Some("MyAgent/1.0".to_owned()),
            window_size: Some("500,900".to_owned()),
            ..Default::default()
        };
        let args = own.args().expect("args should succeed");
        assert_eq!(
            args.iter()
                .filter(|a| a.starts_with("--user-agent="))
                .count(),
            1,
            "{args:?}"
        );
        assert!(args.contains(&"--user-agent=MyAgent/1.0".to_owned()));
        assert_eq!(
            args.iter()
                .filter(|a| a.starts_with("--window-size="))
                .count(),
            1
        );
        assert!(args.contains(&"--window-size=500,900".to_owned()));

        let bare = StealthOptions {
            mobile: true,
            ..Default::default()
        };
        let args = bare.args().expect("args should succeed");
        assert!(args.contains(&"--window-size=390,844".to_owned()));
        assert!(args.iter().any(|a| a.contains("Android")));

        // Dynamically adopts the installed browser major from binary_path.
        let dir = tempfile::tempdir().expect("create temp directory");
        let contents = dir.path().join("Google Chrome.app/Contents");
        std::fs::create_dir_all(contents.join("MacOS")).expect("create directory");
        std::fs::write(
            contents.join("Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>165.0.9100.42</string></dict>",
        )
        .expect("write test file");
        let bin = contents.join("MacOS/Google Chrome");
        std::fs::write(&bin, b"").expect("write test file");
        let dynamic = StealthOptions {
            mobile: true,
            binary_path: Some(bin),
            ..Default::default()
        };
        let dynamic_args = dynamic.args().expect("args should succeed");
        assert!(
            dynamic_args.contains(&format!(
                "--user-agent={}",
                mobile_user_agent_for_major(165)
            )),
            "{dynamic_args:?}"
        );
    }

    #[test]
    fn gpu_stays_on_unless_headless() {
        let shown = StealthOptions::default()
            .args()
            .expect("args should succeed");
        assert!(!shown.contains(&"--disable-gpu".to_owned()));
        let headless = StealthOptions {
            headless: true,
            ..Default::default()
        };
        assert!(
            headless
                .args()
                .expect("args should succeed")
                .contains(&"--disable-gpu".to_owned())
        );
    }

    #[test]
    fn debug_output_hides_proxy_passwords_and_header_values() {
        let opts = StealthOptions {
            proxy: Some("http://user:hunter2@proxy.example:8080".to_owned()),
            extra_headers: [("Authorization".to_owned(), "Bearer s3cret".to_owned())].into(),
            ..Default::default()
        };
        let shown = format!("{opts:?}");
        assert!(
            !shown.contains("hunter2") && !shown.contains("user:"),
            "{shown}"
        );
        assert!(!shown.contains("s3cret"), "{shown}");
        assert!(shown.contains("http://proxy.example:8080"), "{shown}");
        assert!(shown.contains("Authorization"), "{shown}");
    }
}
