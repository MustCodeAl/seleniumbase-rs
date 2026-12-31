use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

#[cfg(feature = "plugins")]
use seleniumbase_rs_plugin::{BrowserFamily, LaunchSettings, ProfileView};
use serde_json::{Map, Value};

use super::super::Rule;
use super::super::policy::BrowserPolicy;
use super::super::types::ColorScheme;
use super::layers::{AssembledOptions, Layer, Layers, ProxySpec, SwitchState};
use super::types::{BrowserSource, ProfileMode, Proxy, Redacted, WorkerOverrides};
use crate::base::config::BrowserConfig;
use crate::base::options::{
    DeviceMetrics, ExtensionArchive, LaunchSwitch, PacUrl, ProxyBypassList, ProxyPreset,
    TlsSettings, VirtualDisplay, WebRtcPolicy,
};
#[cfg(feature = "plugins")]
use crate::base::plugin_convert as convert;
#[cfg(feature = "plugins")]
use crate::error::ErrorKind;
use crate::error::SeleniumBaseError;
use crate::undetected::patcher::find_system_chrome;

/// How to launch a Pure CDP browser.
///
/// Build one with [`LaunchOptions::builder`]; the default launches a visible
/// browser on macOS and Windows and a headless one on Linux.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::sb_cdp::LaunchOptions;
///
/// let options = LaunchOptions::builder()
///     .headless(true)
///     .incognito(true)
///     .window_size(1280, 800)
///     .build()?;
/// assert!(options.is_headless());
/// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
/// ```
#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the options mirror the independent on/off switches of the builder"
)]
pub struct LaunchOptions {
    pub(crate) url: Option<String>,
    pub(crate) cdp_url: Option<Redacted>,
    /// The window to drive when attaching: a target id, or part of its URL.
    pub(crate) cdp_target: Option<String>,

    pub(crate) headless: Option<bool>,
    pub(crate) source: BrowserSource,
    pub(crate) mode: ProfileMode,
    pub(crate) ad_block: bool,
    pub(crate) proxy: Option<Proxy>,
    pub(crate) user_data_dir: Option<PathBuf>,
    pub(crate) user_agent: Option<String>,
    pub(crate) lang: Option<String>,
    pub(crate) timezone: Option<String>,
    pub(crate) geolocation: Option<(f64, f64, Option<f64>)>,
    pub(crate) platform: Option<String>,
    pub(crate) window_size: Option<(u32, u32)>,
    pub(crate) window_position: Option<(i32, i32)>,
    pub(crate) no_sandbox: bool,
    pub(crate) webrtc: Option<WebRtcPolicy>,
    pub(crate) shield_webrtc: bool,
    /// The settings these options were made from, kept so that one of them can change and the
    /// options be made again (`into_builder`). The fields above are
    /// what they came to.
    pub(super) given: Arc<Layers>,
    pub(crate) extra_args: Vec<String>,
    /// Unpacked extension folders, loaded over the protocol once the browser runs.
    pub(crate) extensions: Vec<PathBuf>,
    /// Packed `.zip`/`.crx` extension archives unpacked into the launch profile
    /// if missing and loaded via `Extensions.loadUnpacked`.
    pub(crate) extension_archives: Vec<ExtensionArchive>,
    /// Preferences written into the profile before the browser starts.
    pub(crate) prefs: Map<String, Value>,
    /// `--host-resolver-rules` entries, joined into the one switch Chrome reads.
    /// Only plugins set these.
    pub(crate) host_resolver_rules: Vec<String>,
    pub(crate) worker_init_scripts: Vec<String>,
    pub(crate) worker_overrides: Option<WorkerOverrides>,
    pub(crate) intercept_rules: Vec<Rule>,
    pub(crate) fallback_intercept_rules: Vec<Rule>,
    pub(crate) intercept_new_tabs: bool,
    pub(crate) init_scripts: Vec<String>,
    pub(crate) color_scheme: Option<ColorScheme>,
    /// Features to turn off, merged with the library's own into one
    /// `--disable-features` switch. Only plugins set these.
    pub(crate) disable_features: Vec<String>,
    /// Features to turn on, as one `--enable-features` switch. Only plugins
    /// set these.
    pub(crate) enable_features: Vec<String>,
    /// Whether to pass `--disable-quic`. Only plugins set it.
    pub(crate) disable_quic: bool,
    /// The on/off settings that are on (block images, dark mode, devtools, ...).
    pub(crate) switches: BTreeSet<LaunchSwitch>,
    /// The phone every tab is made, and the user agent it reports.
    pub(crate) device: Option<(DeviceMetrics, Option<String>)>,
    /// Hosts that skip the proxy.
    pub(crate) proxy_bypass_list: ProxyBypassList,
    /// The proxy auto-config file; a login it asks for is answered over the
    /// protocol.
    pub(crate) proxy_pac_url: Option<PacUrl>,
    /// Validated Base64-encoded SHA-256 SPKI pins for `--ignore-certificate-errors-spki-list`.
    pub(crate) trusted_ca_spkis: Vec<String>,
    /// Standalone certificate-error bypass (`--ignore-certificate-errors` + CDP
    /// `Security.setIgnoreCertificateErrors`) without disabling CORS/SOP.
    pub(crate) accept_insecure_certs: bool,
    /// The virtual screen a headed browser opens its window on (Linux).
    pub(crate) virtual_display: Option<VirtualDisplay>,

    /// The plugins whose hooks run at launch, for every tab and at close.
    #[cfg(feature = "plugins")]
    pub(crate) plugins: seleniumbase_rs_plugin::PluginSet,
    pub(crate) startup_timeout: Duration,
    /// The DevTools port on `127.0.0.1`; `0` lets Chrome pick a free one.
    pub(crate) debugging_port: u16,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self::from_assembled(AssembledOptions::default_assembled())
    }
}

impl LaunchOptions {
    pub(super) fn from_assembled(a: AssembledOptions) -> Self {
        Self {
            url: a.url,
            cdp_url: a.cdp_url,
            cdp_target: a.cdp_target,
            headless: a.headless,
            source: a.source,
            mode: a.mode,
            ad_block: a.flags.ad_block(),
            proxy: a.proxy,
            user_data_dir: a.user_data_dir,
            user_agent: a.user_agent,
            lang: a.lang,
            timezone: a.timezone,
            geolocation: a.geolocation,
            platform: a.platform,
            window_size: a.window_size,
            window_position: a.window_position,
            no_sandbox: a.flags.no_sandbox(),
            webrtc: a.webrtc,
            shield_webrtc: a.flags.shield_webrtc(),
            extra_args: a.extra_args,
            extensions: a.extensions,
            extension_archives: a.extension_archives,
            prefs: a.prefs,
            host_resolver_rules: a.host_resolver_rules,
            worker_init_scripts: a.worker_init_scripts,
            worker_overrides: a.worker_overrides,
            intercept_rules: a.intercept_rules,
            fallback_intercept_rules: a.fallback_intercept_rules,
            intercept_new_tabs: a.flags.intercept_new_tabs(),
            init_scripts: a.init_scripts,
            color_scheme: a.color_scheme,
            disable_features: a.disable_features,
            enable_features: a.enable_features,
            disable_quic: a.flags.disable_quic(),
            switches: a.switches,
            device: a.device,
            proxy_bypass_list: a.proxy_bypass_list,
            proxy_pac_url: a.proxy_pac_url,
            trusted_ca_spkis: a.trusted_ca_spkis,
            accept_insecure_certs: a.flags.accept_insecure_certs(),
            virtual_display: a.virtual_display,
            #[cfg(feature = "plugins")]
            plugins: a.plugins,
            startup_timeout: a.startup_timeout,
            debugging_port: a.debugging_port,
            given: a.given,
        }
    }
}

impl LaunchOptions {
    /// The external debugger or authenticated Tauri discovery URL, if set.
    #[must_use]
    pub fn cdp_url(&self) -> Option<&str> {
        self.cdp_url.as_ref().map(|url| url.0.as_str())
    }

    /// The window an attached browser is asked to drive, if one was named with
    /// [`cdp_target`](LaunchOptionsBuilder::cdp_target): a target id, or part
    /// of the window's URL.
    #[must_use]
    pub fn cdp_target(&self) -> Option<&str> {
        self.cdp_target.as_deref()
    }

    /// Whether the browser will run headless once defaults are applied.
    #[must_use]
    pub fn is_headless(&self) -> bool {
        self.headless.unwrap_or(cfg!(target_os = "linux"))
    }

    /// The proxy the browser will use, if any.
    #[must_use]
    pub fn proxy(&self) -> Option<&Proxy> {
        self.proxy.as_ref()
    }

    /// The page the browser opens once it has started, if one was set.
    #[must_use]
    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    /// The user agent the browser will be started with (`--user-agent`), if one was set.
    #[must_use]
    pub fn user_agent(&self) -> Option<&str> {
        self.user_agent.as_deref()
    }

    /// The language the browser will be started with (`--lang`), if one was set.
    #[must_use]
    pub fn lang(&self) -> Option<&str> {
        self.lang.as_deref()
    }

    /// JavaScript bootstrap scripts evaluated inside attached worker targets
    /// (`worker`, `shared_worker`, `service_worker`) before resuming execution.
    #[must_use]
    pub fn worker_init_scripts(&self) -> &[String] {
        &self.worker_init_scripts
    }

    /// Emulation overrides applied to attached worker targets before resuming.
    #[must_use]
    pub fn worker_overrides(&self) -> Option<&WorkerOverrides> {
        self.worker_overrides.as_ref()
    }

    /// Browser-wide request interception rules installed before the first navigation.
    #[must_use]
    pub fn intercept_rules(&self) -> &[Rule] {
        &self.intercept_rules
    }

    /// Fallback browser-wide request interception rules evaluated after
    /// [`intercept_rules`](Self::intercept_rules), runtime `Browser::intercept`,
    /// and per-tab `Page::intercept` rules.
    #[must_use]
    pub fn fallback_intercept_rules(&self) -> &[Rule] {
        &self.fallback_intercept_rules
    }

    /// Whether browser-wide interception rules apply automatically to newly
    /// opened / `target="_blank"` popup tabs before their first request leaves Chrome.
    #[must_use]
    pub fn intercept_new_tabs(&self) -> bool {
        self.intercept_new_tabs
    }

    /// Document init scripts installed in every prepared tab (and popup) before page scripts run.
    #[must_use]
    pub fn init_scripts(&self) -> &[String] {
        &self.init_scripts
    }

    /// Emulated `prefers-color-scheme` applied to every prepared tab (and popup).
    #[must_use]
    pub fn color_scheme(&self) -> Option<ColorScheme> {
        self.color_scheme
    }

    /// Whether these options configure any per-tab protocol override that must
    /// be applied before a newly opened popup tab resumes navigation.
    pub(crate) fn has_base_session_overrides(&self) -> bool {
        self.device.is_some()
            || self.timezone.is_some()
            || self.geolocation.is_some()
            || self.user_agent.is_some()
            || self.platform.is_some()
            || self.lang.is_some()
            || self.shield_webrtc
            || self.ad_block
            || self.disables_csp()
            || self.headless == Some(true)
            || !self.init_scripts.is_empty()
            || self.color_scheme.is_some()
    }

    /// The timezone for emulation (`Emulation.setTimezoneOverride`), if set.
    #[must_use]
    pub fn timezone(&self) -> Option<&str> {
        self.timezone.as_deref()
    }

    /// The geolocation coordinates for emulation (`Emulation.setGeolocationOverride`), if set.
    #[must_use]
    pub fn geolocation(&self) -> Option<(f64, f64, Option<f64>)> {
        self.geolocation
    }

    /// The platform for emulation (`Emulation.setUserAgentOverride`), if set.
    #[must_use]
    pub fn platform(&self) -> Option<&str> {
        self.platform.as_deref()
    }

    /// The plugins whose hooks run at launch, for every tab, and at close (feature `plugins`).
    #[cfg(feature = "plugins")]
    #[must_use]
    pub fn plugins(&self) -> &seleniumbase_rs_plugin::PluginSet {
        &self.plugins
    }

    /// Baseline Chromium startup, stealth, compositor, and screenshot flags
    /// passed on every launch.
    const BASELINE_CHROME_ARGS: [&str; 28] = [
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-search-engine-choice-screen",
        "--disable-blink-features=AutomationControlled",
        "--disable-infobars",
        "--disable-background-timer-throttling",
        "--disable-backgrounding-occluded-windows",
        "--disable-renderer-backgrounding",
        "--disable-ipc-flooding-protection",
        "--disable-component-update",
        "--disable-component-extensions-with-background-pages",
        "--disable-client-side-phishing-detection",
        "--disable-default-apps",
        "--disable-sync",
        "--disable-hang-monitor",
        "--disable-field-trial-config",
        "--disable-breakpad",
        "--disable-crash-reporter",
        "--disable-stack-profiler",
        "--disable-popup-blocking",
        "--disable-prompt-on-repost",
        "--allow-pre-commit-input",
        "--force-color-profile=srgb",
        "--optimization-guide-performance-class=8",
        "--metrics-recording-only",
        "--no-service-autorun",
        "--password-store=basic",
        "--use-mock-keychain",
    ];

    /// Additional flags applied when running headless.
    const HEADLESS_CHROME_ARGS: [&str; 3] = ["--headless=new", "--hide-scrollbars", "--mute-audio"];

    /// Chromium features disabled by default (matching Playwright and Puppeteer
    /// defaults to eliminate paint holding, startup background services, and
    /// headed Omnibox/Lens/Cast initialization overhead).
    const DEFAULT_DISABLED_FEATURES: [&str; 15] = [
        "Translate",
        "AcceptCHFrame",
        "AvoidUnnecessaryBeforeUnloadCheckSync",
        "CalculateNativeWinOcclusion",
        "DestroyProfileOnBrowserClose",
        "LensOverlay",
        "MediaRouter",
        "OptimizationHints",
        "PaintHolding",
        "NetworkTimeServiceQuerying",
        "AimEnabled",
        "PreconnectToSearch",
        "WebUIReloadButton",
        "WebUIOmniboxPopup",
        "WebUIOmniboxAimPopup",
    ];

    /// Chromium features enabled by default (`CDPScreenshotNewSurface` for fast
    /// CDP screenshot capture and `SkipListAccountsWithoutGaiaCookies` to skip
    /// startup Gaia requests).
    const DEFAULT_ENABLED_FEATURES: [&str; 2] = [
        "CDPScreenshotNewSurface",
        "SkipListAccountsWithoutGaiaCookies",
    ];

    /// The command-line arguments Chrome will be started with.
    ///
    /// `profile_dir` is the profile directory in use, which may be a
    /// throwaway temporary one.
    #[must_use]
    pub fn browser_args(&self, profile_dir: &Path) -> Vec<String> {
        let headless = self.is_headless();
        // A maximized window takes the screen, so no size is asked for.
        let maximized = !headless && self.switches.contains(&LaunchSwitch::Maximize);

        // Chrome keeps only the last of a switch, so the four that plugins set
        // are folded together with the same switch in `extra_args` (a list
        // switch is joined; the WebRTC policy of the options wins) and left out
        // of what follows.
        let mut extra_args = self.extra_args.clone();
        let disable_features =
            with_switch_values(&mut extra_args, "disable-features", &self.disable_features);
        let enable_features =
            with_switch_values(&mut extra_args, "enable-features", &self.enable_features);
        let host_resolver_rules = with_switch_values(
            &mut extra_args,
            "host-resolver-rules",
            &self.host_resolver_rules,
        );
        if self.webrtc.is_some() {
            take_switch_values(&mut extra_args, "force-webrtc-ip-handling-policy");
        }
        let mut args = Vec::with_capacity(Self::BASELINE_CHROME_ARGS.len() + 12);
        args.push(format!("--remote-debugging-port={}", self.debugging_port));
        args.push(format!("--user-data-dir={}", profile_dir.display()));
        let enable_popup_blocking = self.switches.contains(&LaunchSwitch::EnablePopupBlocking);
        args.extend(
            Self::BASELINE_CHROME_ARGS
                .iter()
                .filter(|flag| !(enable_popup_blocking && **flag == "--disable-popup-blocking"))
                .map(|flag| (*flag).to_owned()),
        );
        // Chrome keeps only the last `--disable-features`, so there is one:
        // the library's own entries and the ones plugins/callers ask for.
        args.push(format!(
            "--disable-features={}",
            feature_list(&Self::DEFAULT_DISABLED_FEATURES, &disable_features)
        ));
        if headless {
            args.extend(
                Self::HEADLESS_CHROME_ARGS
                    .iter()
                    .map(|flag| (*flag).to_owned()),
            );
        }
        match self.mode {
            ProfileMode::Standard => {}
            ProfileMode::Incognito => args.push("--incognito".to_owned()),
            ProfileMode::Guest => args.push("--guest".to_owned()),
        }
        if self.no_sandbox {
            args.push("--no-sandbox".to_owned());
        }
        if cfg!(target_os = "linux") {
            args.push("--disable-dev-shm-usage".to_owned());
        }
        if !self.switches.contains(&LaunchSwitch::NoTestType) {
            args.push("--test-type".to_owned());
        }
        if let Some(policy) = self.webrtc {
            args.push(crate::base::options::webrtc_chrome_flag(policy).to_owned());
        }
        args.push(format!(
            "--enable-features={}",
            feature_list(&Self::DEFAULT_ENABLED_FEATURES, &enable_features)
        ));
        if !host_resolver_rules.is_empty() {
            args.push(format!(
                "--host-resolver-rules={}",
                feature_list(&[], &host_resolver_rules)
            ));
        }
        self.push_network_and_tls_args(&mut args);
        let window_mode = if maximized {
            WindowMode::Maximized
        } else {
            WindowMode::Normal
        };
        self.push_window_and_locale_args(&mut args, window_mode);
        args.extend(super::switches::switch_arguments(&self.switches, headless));

        if !self.extensions.is_empty() || !self.extension_archives.is_empty() {
            // Branded Chrome ignores `--load-extension` since version 137; this
            // switch lets `Extensions.loadUnpacked` load them instead.
            args.push("--enable-unsafe-extension-debugging".to_owned());
        } else if !extra_args
            .iter()
            .any(|arg| arg.starts_with("--load-extension"))
        {
            args.push("--disable-extensions".to_owned());
        }
        args.extend(extra_args);
        // The first page the browser opens.
        args.push("about:blank".to_owned());
        args
    }

    fn push_network_and_tls_args(&self, args: &mut Vec<String>) {
        if self.disable_quic {
            args.push("--disable-quic".to_owned());
        }
        if let Some(proxy) = &self.proxy {
            // Chrome ignores credentials here; they are supplied over the
            // protocol when the proxy asks for them.
            args.push(format!("--proxy-server={}", proxy.server()));
        }
        if let Some(hosts) = self.proxy_bypass_list.to_chrome_value() {
            args.push(format!("--proxy-bypass-list={hosts}"));
        }
        if let Some(pac) = &self.proxy_pac_url {
            // Chrome is never given the login; the protocol answers it.
            args.push(format!("--proxy-pac-url={}", pac.url()));
        }
        if !self.trusted_ca_spkis.is_empty() {
            args.push(format!(
                "--ignore-certificate-errors-spki-list={}",
                self.trusted_ca_spkis.join(",")
            ));
        }
        if self.accept_insecure_certs && !self.switches.contains(&LaunchSwitch::DisableWebSecurity)
        {
            args.push("--ignore-certificate-errors".to_owned());
        }
    }

    fn push_window_and_locale_args(&self, args: &mut Vec<String>, window_mode: WindowMode) {
        if let Some(user_agent) = &self.user_agent {
            args.push(format!("--user-agent={user_agent}"));
        }
        if let Some(lang) = &self.lang {
            args.push(format!("--lang={lang}"));
        }
        if let Some((width, height)) = self
            .window_size
            .filter(|_| window_mode == WindowMode::Normal)
        {
            args.push(format!("--window-size={width},{height}"));
        }
        if let Some((x, y)) = self.window_position {
            args.push(format!("--window-position={x},{y}"));
        }
    }

    /// Finds a browser binary according to these launch options.
    #[cfg(test)]
    pub(super) fn resolve_binary(&self) -> Result<PathBuf, SeleniumBaseError> {
        self.source.resolve_binary()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowMode {
    Normal,
    Maximized,
}

impl BrowserSource {
    /// Finds a browser binary on disk for this launch source (blocking filesystem probe).
    pub(super) fn resolve_binary(&self) -> Result<PathBuf, SeleniumBaseError> {
        match self {
            Self::Path(path) => {
                if path.exists() {
                    Ok(path.clone())
                } else {
                    Err(SeleniumBaseError::browser_launch(
                        path.display().to_string(),
                        "the executable does not exist",
                    ))
                }
            }
            Self::Chromium => {
                let on_path = ["chromium", "chromium-browser", "chrome-headless-shell"]
                    .into_iter()
                    .find_map(|name| which::which(name).ok());
                let app_bundle = Path::new("/Applications/Chromium.app/Contents/MacOS/Chromium");
                on_path
                    .or_else(|| app_bundle.exists().then(|| app_bundle.to_path_buf()))
                    .ok_or_else(|| {
                        SeleniumBaseError::browser_launch(
                            "chromium",
                            "no Chromium was found; install it or set executable_path",
                        )
                    })
            }
            Self::Kind(kind) => crate::base::binaries::locate(*kind).ok_or_else(|| {
                SeleniumBaseError::browser_launch(
                    kind.as_str(),
                    format!("no {kind} binary was found; install it or set executable_path"),
                )
            }),
            Self::Chrome => find_system_chrome().ok_or_else(|| {
                SeleniumBaseError::browser_launch(
                    "google-chrome",
                    "no Chrome was found; install it, enable use_chromium, or set executable_path",
                )
            }),
        }
    }
}

impl LaunchOptions {
    /// Returns proxy credentials configured via the proxy or PAC URL, if any.
    pub(crate) fn proxy_credentials(&self) -> Option<(String, String)> {
        self.proxy
            .as_ref()
            .and_then(Proxy::credentials)
            .map(|(user, pass)| (user.to_owned(), pass.to_owned()))
            .or_else(|| {
                self.proxy_pac_url
                    .as_ref()
                    .and_then(PacUrl::credentials)
                    .map(|(user, pass)| (user.to_owned(), pass.to_owned()))
            })
    }

    /// Returns device-emulation CDP commands when a mobile device preset is active.
    pub(crate) fn device_emulation_commands(&self) -> Vec<(&'static str, Value)> {
        match &self.device {
            Some((metrics, user_agent)) => metrics.emulation_commands(user_agent.as_deref()),
            None => Vec::new(),
        }
    }

    /// Returns `(user_agent, platform, lang)` when non-device emulation overrides are set.
    pub(crate) fn fallback_user_agent_override(
        &self,
    ) -> Option<(Option<&str>, Option<&str>, Option<&str>)> {
        if self.device.is_none()
            && (self.platform.is_some() || self.user_agent.is_some() || self.lang.is_some())
        {
            Some((
                self.user_agent.as_deref(),
                self.platform.as_deref(),
                self.lang.as_deref(),
            ))
        } else {
            None
        }
    }

    /// Reports whether CSP bypass should be enabled on attached tabs.
    pub(crate) fn disables_csp(&self) -> bool {
        self.switches.contains(&LaunchSwitch::DisableCsp)
    }

    /// The `--proxy-bypass-list` and `--proxy-pac-url` switches these options
    /// give Chrome; the PAC file's login is never included.
    #[cfg(feature = "plugins")]
    fn proxy_switches(&self) -> Vec<String> {
        let mut switches = Vec::new();
        if let Some(hosts) = self.proxy_bypass_list.to_chrome_value() {
            switches.push(format!("--proxy-bypass-list={hosts}"));
        }
        if let Some(pac) = &self.proxy_pac_url {
            switches.push(format!("--proxy-pac-url={}", pac.url()));
        }
        switches
    }

    /// Builds the start-up settings a plugin may inspect and adjust from these options.
    #[cfg(feature = "plugins")]
    pub(crate) fn to_launch_settings(&self) -> LaunchSettings {
        let mut settings = LaunchSettings::default();
        settings.set_family(BrowserFamily::Chromium);
        settings.args.clone_from(&self.extra_args);
        settings.args.extend(self.proxy_switches());
        settings.prefs.clone_from(&self.prefs);
        settings.extensions.clone_from(&self.extensions);
        settings.proxy = self.proxy.as_ref().map(|proxy| proxy.server().to_owned());
        settings.trusted_ca_spkis.clone_from(&self.trusted_ca_spkis);
        settings.headless = self.is_headless();
        settings
            .host_resolver_rules
            .clone_from(&self.host_resolver_rules);
        settings.disable_features.clone_from(&self.disable_features);
        settings.enable_features.clone_from(&self.enable_features);
        settings.disable_quic = self.disable_quic;
        settings.webrtc_policy = self.webrtc.map(convert::webrtc_to_api);
        settings.set_profile(match &self.user_data_dir {
            Some(folder) => ProfileView::Persistent(folder.clone()),
            None => ProfileView::Ephemeral,
        });
        settings
    }

    /// Applies launch settings updated by plugins back into these options.
    #[cfg(feature = "plugins")]
    pub(crate) fn apply_launch_settings(
        &mut self,
        settings: LaunchSettings,
    ) -> Result<(), SeleniumBaseError> {
        let LaunchSettings {
            mut args,
            prefs,
            extensions,
            proxy,
            trusted_ca_spkis,
            headless,
            host_resolver_rules,
            webrtc_policy,
            disable_features,
            enable_features,
            disable_quic,
            ..
        } = settings;
        // The switches `to_launch_settings` added for the PAC file and the bypass list come back out:
        // the options give them to Chrome. One a plugin removed is a setting it removed.
        for switch in self.proxy_switches() {
            match args.iter().position(|arg| *arg == switch) {
                Some(at) => {
                    args.remove(at);
                }
                None if switch.starts_with("--proxy-pac-url=") => self.proxy_pac_url = None,
                None => self.proxy_bypass_list = ProxyBypassList::default(),
            }
        }
        self.extra_args = args;
        self.prefs = prefs;
        self.extensions = extensions;
        self.trusted_ca_spkis = trusted_ca_spkis;
        self.host_resolver_rules = host_resolver_rules;
        self.disable_features = disable_features;
        self.enable_features = enable_features;
        self.disable_quic = disable_quic;
        self.webrtc = webrtc_policy
            .map(convert::webrtc_from_api)
            .transpose()?
            .flatten();
        if proxy.as_deref() != self.proxy.as_ref().map(Proxy::server) {
            self.proxy = proxy
                .as_deref()
                .map(Proxy::parse)
                .transpose()
                .map_err(|error| {
                    // The proxy itself is not shown: it may carry a password.
                    SeleniumBaseError::new(
                        ErrorKind::InvalidConfig(format!(
                            "the proxy a plugin set is not valid ({error:#})"
                        )),
                        error,
                    )
                })?;
        }
        // Left alone, an unset choice stays unset rather than becoming this
        // platform's default.
        if headless != self.is_headless() {
            self.headless = Some(headless);
        }
        Ok(())
    }
}

/// The value of the switch called `name` in `arg`, however it is spelled
/// (`--name=v`, `-name=v` or `name=v`).
fn switch_value<'a>(arg: &'a str, name: &str) -> Option<&'a str> {
    arg.trim_start_matches('-')
        .strip_prefix(name)?
        .strip_prefix('=')
}

/// Removes every `--name=...` switch from `args` and returns the comma-separated
/// entries of their values, in order.
fn take_switch_values(args: &mut Vec<String>, name: &str) -> Vec<String> {
    let mut values = Vec::new();
    args.retain(|arg| match switch_value(arg, name) {
        Some(value) => {
            values.extend(value.split(',').map(str::to_owned));
            false
        }
        None => true,
    });
    values
}

/// `own`, then the entries of the switch `name` found in `args` (which are
/// removed from it), as one list.
fn with_switch_values(args: &mut Vec<String>, name: &str, own: &[String]) -> Vec<String> {
    let mut values = own.to_vec();
    values.extend(take_switch_values(args, name));
    values
}

/// The entries of `own` and then those of `extra`, each once, joined with the
/// comma Chrome separates the values of one switch with.
fn feature_list(own: &[&str], extra: &[String]) -> String {
    let mut items: Vec<&str> = Vec::new();
    for item in own.iter().copied().chain(extra.iter().map(String::as_str)) {
        let item = item.trim();
        if !item.is_empty() && !items.contains(&item) {
            items.push(item);
        }
    }
    items.join(",")
}

/// Builds [`LaunchOptions`]. Setters never fail and never read each other, so the
/// order of the calls does not matter; [`build`](Self::build) checks the combination.
///
/// A setting made here wins over the same setting of a [`BrowserConfig`](crate::BrowserConfig) given to
/// [`browser_config`](Self::browser_config); a setting nothing sets has its default.
#[derive(Debug, Clone, Default)]
pub struct LaunchOptionsBuilder {
    given: Box<Layers>,
}

impl LaunchOptions {
    /// Starts building launch options.
    #[must_use]
    pub fn builder() -> LaunchOptionsBuilder {
        LaunchOptionsBuilder::default()
    }

    /// Returns launch options configured for headless execution.
    #[must_use]
    pub fn headless() -> Self {
        let base = Self::default();
        let mut given = (*base.given).clone();
        given.set.headless = Some(true);
        Self {
            headless: Some(true),
            given: Arc::new(given),
            ..base
        }
    }

    /// Returns launch options configured for headed (visible window) execution.
    #[must_use]
    pub fn headed() -> Self {
        let base = Self::default();
        let mut given = (*base.given).clone();
        given.set.headless = Some(false);
        Self {
            headless: Some(false),
            given: Arc::new(given),
            ..base
        }
    }

    /// Returns launch options configured for incognito mode.
    #[must_use]
    pub fn incognito() -> Self {
        let base = Self::default();
        let mut given = (*base.given).clone();
        given.set.switches.insert(LaunchSwitch::Incognito, true);
        Self {
            mode: ProfileMode::Incognito,
            given: Arc::new(given),
            ..base
        }
    }

    /// Returns launch options configured to attach to an existing DevTools endpoint.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if `cdp_url` is empty
    /// or conflicts with default environment/launch layers.
    pub fn connect_to(cdp_url: impl AsRef<str>) -> Result<Self, SeleniumBaseError> {
        let url = cdp_url.as_ref().trim();
        if url.is_empty() {
            return Err(SeleniumBaseError::invalid_config("cdp_url cannot be empty"));
        }
        Self::builder().cdp_url(url).build()
    }

    /// A builder holding the settings these options were made from, to change
    /// some of them and [`build`](LaunchOptionsBuilder::build) the options
    /// again.
    #[must_use]
    pub fn into_builder(self) -> LaunchOptionsBuilder {
        LaunchOptionsBuilder {
            given: Box::new(Arc::unwrap_or_clone(self.given)),
        }
    }
}

impl LaunchOptionsBuilder {
    /// Attaches instead of launching, reusing the existing connection pipeline.
    /// Accepts an HTTP debugger, a browser WebSocket, or an authenticated Tauri
    /// plugin URL. Launch-only settings cannot change an already-running app.
    /// The fingerprint and attach-compatible plugins apply to the windows the
    /// automation opens or picks, and to no other window of the app (see
    /// [`cdp_target`](Self::cdp_target)).
    ///
    /// The browser belongs to the app, so what cannot be applied to it is
    /// refused by [`build`](Self::build) with
    /// [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig): a proxy or PAC file (a
    /// fingerprint's proxy too), and a user agent or locale without a
    /// fingerprint, which applies both to the windows it prepares.
    ///
    /// ```no_run
    /// use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions};
    /// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let options = LaunchOptions::builder().cdp_url("http://127.0.0.1:9222").build()?;
    /// let browser = Browser::launch(options).await?;
    /// browser.close().await?; // The external app keeps running.
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn cdp_url(mut self, url: impl Into<String>) -> Self {
        self.given.set.cdp_url = Some(Redacted(url.into()));
        self
    }

    /// Names the window to drive when attaching with
    /// [`cdp_url`](Self::cdp_url): a target id, or part of the window's URL.
    ///
    /// An app can own several windows, and only the one that is picked gets
    /// the fingerprint and the plugins. Without a target the first window is
    /// the one. Has no effect on a browser the library launches.
    ///
    /// ```no_run
    /// use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions};
    /// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let options = LaunchOptions::builder()
    ///     .cdp_url("http://127.0.0.1:9222")
    ///     .cdp_target("/settings")
    ///     .build()?;
    /// let browser = Browser::launch(options).await?;
    /// let settings = browser.select_page("/settings").await?; // The other windows are left alone.
    /// # drop(settings);
    /// browser.close().await?;
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn cdp_target(mut self, target: impl Into<String>) -> Self {
        self.given.set.cdp_target = Some(target.into());
        self
    }

    /// Sets Chrome's WebRTC IP-handling policy, the same flag a `Fingerprint`
    /// applies. Chrome's own behaviour is kept unless this is called. A policy
    /// set here wins over the one a fingerprint applies via `seleniumbase-rs-stealth`.
    ///
    /// The flag limits which addresses are offered but does not stop a page
    /// seeing `.local` host candidates; for that, use
    /// [`shield_webrtc`](Self::shield_webrtc).
    #[must_use]
    pub fn webrtc_policy(mut self, policy: WebRtcPolicy) -> Self {
        self.given.set.webrtc = Some(policy);
        self
    }

    /// Makes WebRTC relay-only in every tab, so none gathers a candidate or
    /// contacts a STUN server. Pages that need a WebRTC call to connect will
    /// not. See `Page::shield_webrtc`.
    #[must_use]
    pub fn shield_webrtc(mut self, shield: bool) -> Self {
        self.given.set.shield_webrtc = Some(shield);
        self
    }

    /// Navigates to `url` as soon as the browser is up.
    #[must_use]
    pub fn url(mut self, url: impl Into<String>) -> Self {
        self.given.set.url = Some(url.into());
        self
    }

    /// Forces headless (`true`) or headed (`false`) mode.
    ///
    /// Unset, the browser is headless on Linux, where there is usually no
    /// display, and headed elsewhere; a [`virtual_display`](Self::virtual_display)
    /// makes it headed.
    #[must_use]
    pub fn headless(mut self, headless: bool) -> Self {
        self.given.set.headless = Some(headless);
        self
    }

    /// Selects which Chromium-based browser kind (`Chrome`, `Chromium`, `Edge`,
    /// `Brave`, `Opera`, `Vivaldi`, `Comet`, `ChromeForTesting`,
    /// `ChromeHeadlessShell`) to locate via [`crate::base::binaries::locate`].
    ///
    /// Non-Chromium kinds (`Firefox`, `Safari`, `InternetExplorer`, `Remote`)
    /// are rejected by [`build`](Self::build).
    #[must_use]
    pub fn browser(mut self, browser: crate::base::kind::Browser) -> Self {
        self.given.set.browser = Some(browser);
        self
    }

    /// Prefers Chromium over Google Chrome when locating the browser.
    /// `use_chromium(false)` keeps Chrome even when a
    /// [`browser_config`](Self::browser_config) names Chromium.
    #[must_use]
    pub fn use_chromium(mut self, use_chromium: bool) -> Self {
        self.given.set.use_chromium = Some(use_chromium);
        self
    }

    /// Uses the browser at `path` instead of searching for one.
    #[must_use]
    pub fn executable_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.given.set.executable_path = Some(path.into());
        self
    }

    /// Launches in incognito mode.
    #[must_use]
    pub fn incognito(self, incognito: bool) -> Self {
        self.switch(LaunchSwitch::Incognito, incognito)
    }

    /// Launches in guest mode.
    #[must_use]
    pub fn guest(self, guest: bool) -> Self {
        self.switch(LaunchSwitch::Guest, guest)
    }

    /// Blocks requests to common advertising and tracking hosts.
    ///
    /// A basic block list applied through the protocol, not a full content
    /// blocker.
    #[must_use]
    pub fn ad_block(mut self, ad_block: bool) -> Self {
        self.given.set.ad_block = Some(ad_block);
        self
    }

    /// Routes traffic through a proxy: `SERVER:PORT` or
    /// `USER:PASS@SERVER:PORT`.
    #[must_use]
    pub fn proxy(mut self, proxy: impl Into<String>) -> Self {
        self.given.set.proxy = Some(ProxySpec {
            text: Redacted(proxy.into()),
            checked: false,
        });
        self
    }

    /// Keeps the browser profile in `dir` instead of a throwaway directory.
    #[must_use]
    pub fn user_data_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.given.set.user_data_dir = Some(dir.into());
        self
    }

    /// Overrides the `User-Agent` header.
    #[must_use]
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.given.set.user_agent = Some(user_agent.into());
        self
    }

    /// Sets the browser UI and `Accept-Language` locale, such as `en-US`.
    #[must_use]
    pub fn lang(mut self, lang: impl Into<String>) -> Self {
        self.given.set.lang = Some(lang.into());
        self
    }

    /// Sets the emulation timezone ID, such as `"America/New_York"`.
    #[must_use]
    pub fn timezone(mut self, timezone: impl Into<String>) -> Self {
        self.given.set.timezone = Some(timezone.into());
        self
    }

    /// Sets the emulation geolocation coordinates (latitude, longitude, and optional accuracy in meters).
    #[must_use]
    pub fn geolocation(mut self, latitude: f64, longitude: f64, accuracy: Option<f64>) -> Self {
        self.given.set.geolocation = Some((latitude, longitude, accuracy));
        self
    }

    /// Sets the emulation platform, such as `"Win32"` or `"MacIntel"`.
    #[must_use]
    pub fn platform(mut self, platform: impl Into<String>) -> Self {
        self.given.set.platform = Some(platform.into());
        self
    }

    /// Sets the initial window size in pixels.
    #[must_use]
    pub fn window_size(mut self, width: u32, height: u32) -> Self {
        self.given.set.window_size = Some((width, height));
        self
    }

    /// Sets the initial window position in pixels.
    #[must_use]
    pub fn window_position(mut self, x: i32, y: i32) -> Self {
        self.given.set.window_position = Some((x, y));
        self
    }

    /// Passes `--no-sandbox`, which Chrome needs when run as root in a
    /// container. Also enabled by `SB_NO_SANDBOX=true` (or `1`, `yes`, `on`; `false`, `0`, `no`,
    /// `off` and an empty value keep the sandbox; any other value makes `build` fail). This
    /// setting overrides the variable either way.
    #[must_use]
    pub fn no_sandbox(self, no_sandbox: bool) -> Self {
        self.switch(LaunchSwitch::NoSandbox, no_sandbox)
    }

    /// Skips `--test-type` when launching Chromium (`--no-tt`).
    #[must_use]
    pub fn omit_test_type(self, omit: bool) -> Self {
        self.switch(LaunchSwitch::NoTestType, omit)
    }

    /// Keeps Chromium popup blocking enabled by omitting `--disable-popup-blocking`
    /// (`--enable-popup-blocking`, `--epb`).
    #[must_use]
    pub fn enable_popup_blocking(self, enable_popup_blocking: bool) -> Self {
        self.switch(LaunchSwitch::EnablePopupBlocking, enable_popup_blocking)
    }

    /// Appends a raw Chrome command-line argument. The arguments of a
    /// [`browser_config`](Self::browser_config) come first, so Chrome, which keeps
    /// the last of a switch, takes the ones given here.
    #[must_use]
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.given.set.extra_args.push(arg.into());
        self
    }

    /// Loads the unpacked extension in `dir` once the browser runs.
    ///
    /// Branded Chrome ignores `--load-extension` since version 137, so the
    /// extension is loaded over the protocol (`Extensions.loadUnpacked`), which
    /// needs `--enable-unsafe-extension-debugging`; the launch adds that switch.
    /// A browser attached with `Browser::connect`
    /// loads none.
    #[must_use]
    pub fn extension(mut self, dir: impl Into<PathBuf>) -> Self {
        self.given.set.extensions.push(dir.into());
        self
    }

    /// Loads a packed `.zip` or `.crx` extension archive once the browser runs.
    ///
    /// Unpacks the archive into the launch profile directory if not already
    /// extracted, then loads it over `Extensions.loadUnpacked`.
    #[must_use]
    pub fn extension_archive(mut self, archive: ExtensionArchive) -> Self {
        if !self.given.set.extension_archives.contains(&archive) {
            self.given.set.extension_archives.push(archive);
        }
        self
    }

    /// Sets a browser preference, as in Chrome's `Preferences` file, before
    /// the browser starts.
    ///
    /// A dotted `name` is a path, so `"intl.accept_languages"` and
    /// `"intl"` with `{"accept_languages": ...}` mean the same; dots inside the
    /// keys of an object `value` are kept. The preferences are merged into the
    /// profile's `Default/Preferences`, the one in
    /// [`user_data_dir`](Self::user_data_dir) included.
    #[must_use]
    pub fn preference(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.given.set.prefs.insert(name.into(), value.into());
        self
    }

    /// The plugins whose hooks run when the browser starts, for every tab it
    /// opens and when it closes (feature `plugins`, ADR 004).
    ///
    /// `Browser::launch` checks the set, lets each
    /// plugin change the start-up settings (arguments, preferences, extensions,
    /// proxy, headless), starts the browser and calls `on_browser`; every tab
    /// the library attaches to gets the plugins' packages and `on_page_created`;
    /// `Browser::close` calls `on_close`. An error from
    /// any hook but `on_close` stops the launch or the tab.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::plugin_api::{async_trait, PageHandle, Plugin, PluginSet, Result};
    /// use seleniumbase_rs::sb_cdp::LaunchOptions;
    ///
    /// struct Hello;
    ///
    /// #[async_trait]
    /// impl Plugin for Hello {
    ///     fn name(&self) -> &str {
    ///         "hello"
    ///     }
    ///
    ///     async fn on_page_created(&self, page: &dyn PageHandle) -> Result<()> {
    ///         page.add_init_script("console.log('hello from a plugin')").await
    ///     }
    /// }
    ///
    /// let plugins = PluginSet::new().with(Hello)?;
    /// let options = LaunchOptions::builder().headless(true).plugins(plugins).build()?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[cfg(feature = "plugins")]
    #[must_use]
    pub fn plugins(mut self, plugins: seleniumbase_rs_plugin::PluginSet) -> Self {
        self.given.set.plugins = Some(plugins);
        self
    }

    /// Adds the built-in plugins called `names` (feature `plugins`), after the
    /// ones given to [`plugins`](Self::plugins).
    ///
    /// The names are the cargo features `plugin-shield`,
    /// `plugin-block-resources` and `plugin-crx` (`plugins-builtin` for all),
    /// resolved by [`plugin_host::builtin_registry`](crate::plugin_host::builtin_registry)
    /// when [`build`](Self::build) runs. Each plugin gets its default options;
    /// use [`plugin_selection`](Self::plugin_selection) to give options.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::sb_cdp::LaunchOptions;
    ///
    /// // A name this build does not have is an error, and says which it has.
    /// let error = LaunchOptions::builder()
    ///     .plugins_named(["no-such-plugin"])
    ///     .build()
    ///     .unwrap_err();
    /// assert!(error.to_string().contains("no-such-plugin"));
    /// ```
    #[cfg(feature = "plugins")]
    #[must_use]
    pub fn plugins_named<I, S>(mut self, names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for name in names {
            self.given.set.selection = std::mem::take(&mut self.given.set.selection).enable(name);
        }
        self
    }

    /// Adds the plugins a [`PluginSelection`](crate::config::plugins::PluginSelection)
    /// names, with their options (feature `plugins`): the `[plugins]` table of
    /// the settings file and `SB_PLUGINS`, as `Settings::plugins` holds them.
    ///
    /// [`build`](Self::build) reports an unknown name, options a plugin
    /// refuses and a plugin named twice as [`ErrorKind::Plugin`](crate::ErrorKind::Plugin).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::config::settings::Settings;
    /// use seleniumbase_rs::sb_cdp::LaunchOptions;
    ///
    /// # fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let settings = Settings::load()?;
    /// let options = LaunchOptions::builder()
    ///     .plugin_selection(&settings.plugins)
    ///     .build()?;
    /// # Ok(())
    /// # }
    /// ```
    #[cfg(feature = "plugins")]
    #[must_use]
    pub fn plugin_selection(mut self, selection: &crate::base::plugins::PluginSelection) -> Self {
        self.given.set.selection.extend(selection);
        self
    }

    /// Sets how long to wait for the browser to become reachable.
    #[must_use]
    pub fn startup_timeout(mut self, timeout: Duration) -> Self {
        self.given.set.startup_timeout = Some(timeout);
        self
    }

    /// Makes Chrome listen for the DevTools Protocol on `port` of `127.0.0.1`
    /// instead of a free port it picks (`0`, the default).
    ///
    /// A fixed port lets other DevTools clients, such as `chrome-devtools-mcp
    /// --browserUrl http://127.0.0.1:9222`, find the browser. A port something
    /// already listens on is refused before Chrome starts. Chrome publishes the
    /// `DevToolsActivePort` file only for a port it picks, so on a fixed port
    /// the launch reads the endpoint from `/json/version`. Chrome refuses the
    /// endpoint on its default profile directory, so keep
    /// [`user_data_dir`](Self::user_data_dir) unset or pointed at a profile of
    /// its own.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::path::Path;
    /// use seleniumbase_rs::sb_cdp::LaunchOptions;
    ///
    /// let options = LaunchOptions::builder().debugging_port(9222).build()?;
    /// let args = options.browser_args(Path::new("/tmp/profile"));
    /// assert!(args.contains(&"--remote-debugging-port=9222".to_owned()));
    /// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
    /// ```
    #[must_use]
    pub fn debugging_port(mut self, port: u16) -> Self {
        self.given.set.debugging_port = Some(port);
        self
    }

    /// Makes the browser a phone: every tab gets Chrome's mobile emulation
    /// (a 390 by 715 screen at a pixel ratio of 3, touch input, and the
    /// `Android` user agent with matching client hints), as the WebDriver
    /// engine does with `mobile`.
    ///
    /// A [`user_agent`](Self::user_agent) set by the caller is reported
    /// instead of the phone's. `mobile(false)` turns the phone off whatever
    /// else asks for one, [`device_metrics`](Self::device_metrics) and a
    /// config's `mobile` included, in whatever order the calls are made.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::sb_cdp::LaunchOptions;
    ///
    /// let options = LaunchOptions::builder().mobile(true).build()?;
    /// assert!(options.user_agent().is_some_and(|agent| agent.contains("Android")));
    /// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
    /// ```
    #[must_use]
    pub fn mobile(mut self, on: bool) -> Self {
        self.given.set.mobile = Some(on);
        self
    }

    /// Sets the phone screen that [`mobile`](Self::mobile) emulates, and turns
    /// mobile emulation on (Python's `--metrics`, `d_width`, `d_height` and
    /// `d_p_r`) unless `mobile(false)` was given.
    #[must_use]
    pub fn device_metrics(mut self, metrics: DeviceMetrics) -> Self {
        self.given.set.device_metrics = Some(metrics);
        self
    }

    /// Forces Chrome's dark theme on web pages (`--enable-features=WebContentsForceDark`).
    ///
    /// To change only what `prefers-color-scheme` reports, use
    /// `Emulation::color_scheme`.
    #[must_use]
    pub fn dark_mode(self, on: bool) -> Self {
        self.switch(LaunchSwitch::DarkMode, on)
    }

    /// Opens the developer tools with each tab (`--auto-open-devtools-for-tabs`).
    /// A headless browser has no window to show them in, and gets nothing.
    #[must_use]
    pub fn devtools(self, on: bool) -> Self {
        self.switch(LaunchSwitch::Devtools, on)
    }

    /// Switches web security off (`--disable-web-security`, and certificate
    /// errors are ignored): cross-origin requests and bad certificates are
    /// allowed.
    #[must_use]
    pub fn disable_web_security(self, on: bool) -> Self {
        self.switch(LaunchSwitch::DisableWebSecurity, on)
    }

    /// Renders with `SwiftShader`, a software WebGL renderer, for a machine with
    /// no GPU.
    #[must_use]
    pub fn swiftshader(self, on: bool) -> Self {
        self.switch(LaunchSwitch::Swiftshader, on)
    }

    /// Opens the window maximized (`--start-maximized`) and sends no
    /// [`window_size`](Self::window_size). A headless browser has no window,
    /// and gets neither.
    #[must_use]
    pub fn maximize(self, on: bool) -> Self {
        self.switch(LaunchSwitch::Maximize, on)
    }

    /// Chromium features to switch off, joined with the library's own and the
    /// plugins' into the one `--disable-features` switch Chrome reads.
    #[must_use]
    pub fn disable_features<I, S>(mut self, features: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.given
            .set
            .disable_features
            .extend(features.into_iter().map(Into::into));
        self
    }

    /// Chromium features to switch on, joined into the one `--enable-features`
    /// switch Chrome reads.
    #[must_use]
    pub fn enable_features<I, S>(mut self, features: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.given
            .set
            .enable_features
            .extend(features.into_iter().map(Into::into));
        self
    }

    /// Adds a rule that maps host names to addresses, such as
    /// `MAP example.com 127.0.0.1`. The rules of every call are joined into
    /// the one `--host-resolver-rules` switch Chrome reads.
    #[must_use]
    pub fn host_resolver_rules(mut self, rules: impl Into<String>) -> Self {
        self.given.set.host_resolver_rules.push(rules.into());
        self
    }

    /// The hosts that skip the [`proxy`](Self::proxy) (`--proxy-bypass-list`).
    #[must_use]
    pub fn proxy_bypass_list(mut self, list: ProxyBypassList) -> Self {
        self.given.set.proxy_bypass_list = Some(list);
        self
    }

    /// Configures a local intercepting proxy preset (`Burp`, `Zap`, `Mitmproxy`, `Charles`,
    /// `Proxyman`), defaulting the proxy server and Chromium's `<-loopback>` bypass override.
    #[must_use]
    pub fn proxy_preset(mut self, preset: ProxyPreset) -> Self {
        self.given.set.proxy_preset = Some(preset);
        self
    }

    /// Applies a [`TlsSettings`] bundle (CA certificate file, explicit SPKI pins, and
    /// standalone insecure certificate acceptance).
    #[must_use]
    pub fn tls(mut self, tls: TlsSettings) -> Self {
        if let Some(ca_cert) = tls.ca_cert {
            self.given.set.ca_cert = Some(ca_cert);
        }
        self.given.set.trusted_ca_spkis.extend(tls.trusted_ca_spkis);
        if tls.accept_insecure_certs {
            self.given.set.accept_insecure_certs = Some(true);
        }
        self
    }

    /// Trusts a PEM- or DER-encoded CA certificate via its SPKI SHA-256 pin
    /// (`--ignore-certificate-errors-spki-list`), keeping CORS and Same-Origin Policy intact.
    #[must_use]
    pub fn ca_cert(mut self, path: impl Into<PathBuf>) -> Self {
        self.given.set.ca_cert = Some(path.into());
        self
    }

    /// Appends a Base64-encoded SHA-256 SPKI pin to trust (`--ignore-certificate-errors-spki-list`).
    #[must_use]
    pub fn trusted_ca_spki(mut self, pin: impl Into<String>) -> Self {
        self.given.set.trusted_ca_spkis.push(pin.into());
        self
    }

    /// Appends multiple Base64-encoded SHA-256 SPKI pins to trust.
    #[must_use]
    pub fn trusted_ca_spkis(mut self, pins: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.given
            .set
            .trusted_ca_spkis
            .extend(pins.into_iter().map(Into::into));
        self
    }

    /// Accepts untrusted TLS certificates (`--ignore-certificate-errors` and CDP
    /// `Security.setIgnoreCertificateErrors`) without disabling CORS or Same-Origin Policy.
    #[must_use]
    pub fn allow_insecure_certs(mut self) -> Self {
        self.given.set.accept_insecure_certs = Some(true);
        self
    }

    /// The proxy auto-config (PAC) file to use (`--proxy-pac-url`), written
    /// `[user:password@]URL`; the URL must end in `.pac`.
    ///
    /// Chrome is never given the login. A PAC file that asks for one is
    /// answered over the protocol, as a proxy is. [`build`](Self::build)
    /// refuses a URL that is not a PAC file address.
    #[must_use]
    pub fn proxy_pac_url(mut self, url: impl Into<String>) -> Self {
        self.given.set.proxy_pac_url = Some(Redacted(url.into()));
        self
    }

    /// Runs a headed browser on a virtual screen (`Xvfb`), for a Linux
    /// machine with no display. Other systems, and a headless browser, start
    /// none.
    ///
    /// Unless [`headless`](Self::headless) is set, here or by a
    /// [`browser_config`](Self::browser_config), the browser is headed.
    /// Screens smaller than 1024 by 768 are raised to that.
    #[must_use]
    pub fn virtual_display(mut self, display: VirtualDisplay) -> Self {
        self.given.set.virtual_display = Some(display);
        self
    }

    /// Turns one of the library's on/off launch settings on or off, as the
    /// WebDriver engine reads it from a `BrowserConfig`. A switch turned on or
    /// off here is decided by this call, whatever a
    /// [`browser_config`](Self::browser_config) says of it.
    ///
    /// The engine uses `BlockImages`, `DisableJavaScript`, `DisableCookies`,
    /// `DoNotTrack` and `ExternalPdf` (profile preferences), `DisableCsp`
    /// (`Page.setBypassCSP` in every tab), `DarkMode`, `Incognito`, `Guest`,
    /// `Devtools`, `DisableWebSecurity`, `Swiftshader`, `Maximize`,
    /// `DisableGpu` and `NoSandbox`. `Enable3dApis` changes nothing, since this
    /// engine never switches the GPU off by itself. The others belong to the
    /// WebDriver engine and are logged at debug level and left out.
    #[must_use]
    pub fn switch(mut self, switch: LaunchSwitch, on: bool) -> Self {
        let state = if on {
            SwitchState::On
        } else {
            SwitchState::Off
        };
        self.given.set.set_switch_state(switch, state);
        self
    }

    /// Everything of `config` that the pure CDP engine can use, as Python's
    /// `sb_cdp.Chrome(**kwargs)` reads the same options.
    ///
    /// Headless or headed, the browser (a binary path, or Chromium), the user
    /// agent, the locale (`--lang` and `intl.accept_languages`), the proxy and
    /// its bypass list, a PAC file, the profile folder, unpacked extension
    /// folders, the start page, extra arguments, mobile emulation and its
    /// screen, the window size and position, the virtual display, the
    /// remote debugging port, `ad_block`, a fingerprint, the on/off switches
    /// (see [`switch`](Self::switch)), the disabled features and the host
    /// resolver rules.
    ///
    /// What only the WebDriver engine can use (the page load strategy,
    /// capabilities, the driver version, Firefox options, the DevTools event
    /// log, extension archives, a custom ad block list, a WebDriver URL) is
    /// listed at debug level and left out. A proxy or PAC address that is not
    /// well formed makes [`build`](Self::build) fail, as it makes the WebDriver
    /// engine fail.
    ///
    /// The config is one layer under the settings of the builder: a setting
    /// made on the builder wins over the config's, then the config's wins
    /// over the fingerprint's, whatever the order of the calls. The lists
    /// (arguments, extensions, preferences, features) are added together, the
    /// config's first. A second call replaces the config of the first.
    ///
    /// With a `cdp_url` the browser is attached to, not launched, and only
    /// what can reach a running app is taken: a proxy, a PAC file, and a user
    /// agent or locale without a fingerprint make [`build`](Self::build) fail
    /// with [`InvalidConfig`](crate::ErrorKind::InvalidConfig), instead of
    /// being dropped without a word.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::path::Path;
    /// use seleniumbase_rs::sb_cdp::LaunchOptions;
    /// use seleniumbase_rs::BrowserConfig;
    ///
    /// let config = BrowserConfig::builder().headless(true).mobile(true).build()?;
    /// let options = LaunchOptions::builder().browser_config(&config).build()?;
    /// assert!(options.is_headless());
    /// assert!(options
    ///     .browser_args(Path::new("/tmp/profile"))
    ///     .iter()
    ///     .any(|arg| arg.starts_with("--user-agent=") && arg.contains("Android")));
    ///
    /// // A setting of the builder wins over the config's, before or after it.
    /// let headed = LaunchOptions::builder()
    ///     .headless(false)
    ///     .browser_config(&config)
    ///     .build()?;
    /// assert!(!headed.is_headless());
    /// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
    /// ```
    #[must_use]
    pub fn browser_config(mut self, config: &BrowserConfig) -> Self {
        self.given.config = Layer::from_config(config.clone());
        self
    }

    /// Adds a JavaScript bootstrap script evaluated inside every newly attached
    /// `worker`, `shared_worker`, and `service_worker` target before it resumes
    /// from `waitForDebuggerOnStart`.
    #[must_use]
    pub fn worker_init_script(mut self, script: impl Into<String>) -> Self {
        self.given.set.worker_init_scripts.push(script.into());
        self
    }

    /// Sets emulation overrides (`Emulation.setUserAgentOverride`,
    /// `setHardwareConcurrencyOverride`, `setLocaleOverride`,
    /// `setTimezoneOverride`) applied to attached worker targets before they resume.
    #[must_use]
    pub fn worker_overrides(mut self, overrides: WorkerOverrides) -> Self {
        self.given.set.worker_overrides = Some(overrides);
        self
    }

    /// Replaces the browser-wide request interception rules applied to every tab
    /// (and, while [`intercept_new_tabs`](Self::intercept_new_tabs) is `true`,
    /// to newly opened / `target="_blank"` popup tabs) before the first navigation.
    ///
    /// Rules are tried in order and the first match wins. Per-tab
    /// `Page::intercept` rules and runtime `Browser::intercept` rules layer on top.
    #[must_use]
    pub fn intercept(mut self, rules: impl IntoIterator<Item = Rule>) -> Self {
        self.given.set.intercept_rules = rules.into_iter().collect();
        self
    }

    /// Appends one browser-wide request interception rule (see [`intercept`](Self::intercept)).
    #[must_use]
    pub fn intercept_rule(mut self, rule: Rule) -> Self {
        self.given.set.intercept_rules.push(rule);
        self
    }

    /// Appends a fallback browser-wide request interception rule evaluated after
    /// per-tab `Page::intercept`, runtime `Browser::intercept`, and
    /// [`intercept`](Self::intercept) rules.
    ///
    /// `modify` rules compose with higher-priority `modify` rules (higher-priority
    /// `set_header` overrides a fallback `remove_header` / `remove_header_prefix`),
    /// so library integrations (such as stealth Client Hints stripping) never
    /// shadow user rules.
    #[must_use]
    pub fn fallback_intercept_rule(mut self, rule: Rule) -> Self {
        self.given.set.fallback_intercept_rules.push(rule);
        self
    }

    /// Controls whether browser-wide interception rules automatically apply to
    /// newly opened / `target="_blank"` popup tabs before they resume navigation.
    ///
    /// Defaults to `true`. Set to `false` to restrict browser-wide rules to
    /// explicitly opened or attached tabs while still allowing per-tab
    /// `Page::intercept`.
    #[must_use]
    pub fn intercept_new_tabs(mut self, enabled: bool) -> Self {
        self.given.set.intercept_new_tabs = Some(enabled);
        self
    }

    /// Adds a JavaScript init script evaluated before page scripts in every
    /// document of every tab (including newly opened / `target="_blank"` popups).
    #[must_use]
    pub fn init_script(mut self, script: impl Into<String>) -> Self {
        self.given.set.init_scripts.push(script.into());
        self
    }

    /// Adds a JavaScript init script that runs only on documents whose hostname
    /// equals `host` or is a subdomain of `host`.
    #[must_use]
    pub fn init_script_for_site(
        mut self,
        host: impl Into<String>,
        script: impl Into<String>,
    ) -> Self {
        self.given
            .set
            .init_scripts
            .push(super::super::intercept_types::wrap_site_init_script(
                &host.into(),
                &script.into(),
            ));
        self
    }

    /// Adds a JavaScript init script that runs only on documents matching
    /// `origin` exactly (scheme, host, and effective port).
    #[must_use]
    pub fn init_script_for_origin(
        mut self,
        origin: impl Into<String>,
        script: impl Into<String>,
    ) -> Self {
        self.given
            .set
            .init_scripts
            .push(super::super::intercept_types::wrap_origin_init_script(
                &origin.into(),
                &script.into(),
            ));
        self
    }

    /// Sets `prefers-color-scheme` emulation (`Emulation.setEmulatedMedia`)
    /// across every prepared tab (including newly opened / `target="_blank"` popups).
    #[must_use]
    pub fn color_scheme(mut self, scheme: ColorScheme) -> Self {
        self.given.set.color_scheme = Some(scheme);
        self
    }

    /// Applies a reusable, serializable [`BrowserPolicy`] (interception rules,
    /// fallback rules, `intercept_new_tabs`, init scripts, `color_scheme`,
    /// `shield_webrtc`, and `ad_block`) to this launch configuration.
    #[must_use]
    pub fn policy(mut self, policy: &BrowserPolicy) -> Self {
        self.given
            .set
            .intercept_rules
            .clone_from(&policy.intercept_rules);
        self.given
            .set
            .fallback_intercept_rules
            .clone_from(&policy.fallback_intercept_rules);
        self.given.set.intercept_new_tabs = Some(policy.intercept_new_tabs);
        self.given.set.init_scripts.clone_from(&policy.init_scripts);
        self.given.set.color_scheme = policy.color_scheme;
        self.given.set.shield_webrtc = Some(policy.shield_webrtc);
        self.given.set.ad_block = Some(policy.ad_block);
        self
    }

    /// Checks the combination and produces the options.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) when `incognito` and
    /// `guest` are both set, when `use_chromium` is combined with an explicit
    /// executable path, when a fingerprint is combined with mobile emulation,
    /// when the proxy or the PAC address cannot be parsed, or when an
    /// attached browser ([`cdp_url`](Self::cdp_url)) is given what only a
    /// launch can use, and [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) when a plugin named
    /// with `plugins_named` or `plugin_selection` (feature `plugins`) is
    /// unknown, refuses its options or is named twice.
    pub fn build(self) -> Result<LaunchOptions, SeleniumBaseError> {
        AssembledOptions::resolve(*self.given).map(LaunchOptions::from_assembled)
    }
}

#[cfg(test)]
mod shortcut_tests {
    use super::{LaunchOptions, ProfileMode};
    use crate::error::ErrorKind;

    #[test]
    fn launch_options_shortcuts_set_expected_fields_and_preserve_into_builder() {
        let hl = LaunchOptions::headless();
        assert!(hl.is_headless());
        let hl_rebuilt = hl
            .into_builder()
            .url("https://example.com")
            .build()
            .expect("rebuild headless");
        assert!(hl_rebuilt.is_headless());
        assert_eq!(hl_rebuilt.url(), Some("https://example.com"));

        let hd = LaunchOptions::headed();
        assert!(!hd.is_headless());

        let inc = LaunchOptions::incognito();
        assert_eq!(inc.mode, ProfileMode::Incognito);

        let conn = LaunchOptions::connect_to("http://127.0.0.1:9222").expect("connect_to");
        assert_eq!(conn.cdp_url(), Some("http://127.0.0.1:9222"));

        let empty = LaunchOptions::connect_to("   ").expect_err("empty cdp_url fails");
        assert!(matches!(empty.kind(), ErrorKind::InvalidConfig(_)));
    }
}
