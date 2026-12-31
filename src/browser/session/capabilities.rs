//! The capabilities a session asks the WebDriver server for, one builder per
//! browser family.

use serde_json::{Value, json};
use thirtyfour::CapabilitiesHelper as _;
use thirtyfour::common::capabilities::chromium::ChromiumLikeCapabilities;
use thirtyfour::prelude::DesiredCapabilities;

use crate::base::config::{Browser, BrowserConfig};
use crate::base::options::{BrowserSettings, LaunchSwitch, firefox_preferences};
use crate::error::SeleniumBaseError;

/// The capabilities a session for `config` asks the WebDriver server for: what
/// the settings produce, with [`BrowserSettings::capabilities`] merged over it.
pub(super) fn session_capabilities(
    config: &BrowserConfig,
) -> Result<thirtyfour::Capabilities, SeleniumBaseError> {
    let mut caps = browser_capabilities(config)?;
    // Downloads go to ./downloaded_files, as in Python; what the capabilities
    // the caller gave name for themselves (merged next) wins.
    crate::base::downloads::ask_for_downloads_in(
        &mut caps,
        config.browser.kind,
        &crate::base::downloads::downloads_dir(),
    );
    // Chrome's password prompts take the keyboard from the page, so they stay
    // off, as in Python; what the capabilities the caller gave name wins.
    crate::base::password_prompts::ask_for_quiet_passwords_in(&mut caps, config.browser.kind);
    keep_recorder_dialogs_open(&mut caps, config);

    config.session.capabilities.apply_to(&mut caps);
    Ok(caps)
}

/// The capabilities the settings alone produce for the browser `config` names.
fn browser_capabilities(
    config: &BrowserConfig,
) -> Result<thirtyfour::Capabilities, SeleniumBaseError> {
    let caps: thirtyfour::Capabilities = match config.browser.kind {
        // Brave, Comet, Opera, Vivaldi and the two Chrome builds are driven as
        // Chrome is, with their own program set as the binary.
        Browser::Chrome
        | Browser::Chromium
        | Browser::Brave
        | Browser::Comet
        | Browser::Opera
        | Browser::Vivaldi
        | Browser::ChromeForTesting
        | Browser::ChromeHeadlessShell => {
            let mut caps = DesiredCapabilities::chrome();
            apply_chromium_capabilities(&mut caps, config)?;
            caps.into()
        }
        Browser::Edge => {
            let mut caps = DesiredCapabilities::edge();
            apply_chromium_capabilities(&mut caps, config)?;
            caps.into()
        }
        Browser::Firefox => {
            let mut caps = DesiredCapabilities::firefox();
            apply_firefox_capabilities(&mut caps, config)?;
            caps.into()
        }
        // The server's own browser: only the capabilities the caller gave.
        Browser::Remote => thirtyfour::Capabilities::new(),
        Browser::Safari => {
            let mut caps = DesiredCapabilities::safari();
            apply_safari_capabilities(&mut caps, config)?;
            caps.into()
        }
        Browser::InternetExplorer => {
            let mut caps = DesiredCapabilities::internet_explorer();
            apply_generic_capabilities(&mut caps, config)?;
            caps.into()
        }
    };
    Ok(caps)
}

/// Recorder Mode polls the page while a person works in it: a dialog the
/// person has not answered must stay open, not be dismissed by the next
/// command (chromedriver's default is to dismiss it and fail the command).
fn keep_recorder_dialogs_open(caps: &mut thirtyfour::Capabilities, config: &BrowserConfig) {
    if config.recorder_mode() && caps.get_mut("unhandledPromptBehavior").is_none() {
        // `Capabilities::set` only fails when serialising, which text cannot.
        let _ = caps.set("unhandledPromptBehavior", "ignore");
    }
}

/// What every browser's capabilities take from the settings: the page load
/// strategy, `acceptInsecureCerts` (when configured), and WebDriver BiDi (`webSocketUrl`).
fn apply_generic_capabilities(
    caps: &mut impl thirtyfour::CapabilitiesHelper,
    config: &BrowserConfig,
) -> Result<(), SeleniumBaseError> {
    if let Some(strategy) = config.session.page_load_strategy {
        caps.set_page_load_strategy(strategy.into())?;
    }
    if config.browser.tls.accepts_insecure_certs_capability() {
        caps.accept_insecure_certs(true)?;
    }
    if config.session.bidi {
        caps.enable_bidi()?;
    }
    Ok(())
}

/// Known Safari WebDriver extension capability keys forwarded to `safaridriver`.
#[cfg(test)]
pub(super) const SAFARI_CAPABILITY_KEYS: [&str; 4] = [
    "safari:automaticInspection",
    "safari:automaticProfiling",
    "safari:useSimulator",
    "safari:diagnose",
];

/// Configures Safari capabilities and warns on launch options `safaridriver` ignores.
fn apply_safari_capabilities(
    caps: &mut thirtyfour::SafariCapabilities,
    config: &BrowserConfig,
) -> Result<(), SeleniumBaseError> {
    apply_generic_capabilities(caps, config)?;
    let launch = &config.browser;
    if launch.headless {
        tracing::warn!("Safari WebDriver has no headless mode; ignoring headless=true");
    }
    if launch.executable_path.is_some() {
        tracing::warn!("Safari WebDriver ignores executable_path");
    }
    if launch.user_data_dir.is_some() {
        tracing::warn!("Safari WebDriver ignores user_data_dir");
    }
    if launch.user_agent.is_some() {
        tracing::warn!("Safari WebDriver ignores user_agent");
    }
    if launch.lang.is_some() {
        tracing::warn!("Safari WebDriver ignores lang");
    }
    if launch.proxy.server.is_some() || launch.proxy.pac_url.is_some() {
        tracing::warn!("Safari WebDriver ignores proxy/PAC settings");
    }
    if !launch.extensions.is_empty() || !config.session.extension_archives.is_empty() {
        tracing::warn!("Safari WebDriver ignores browser extensions");
    }
    if launch.ad_block {
        tracing::warn!("Safari WebDriver ignores ad_block");
    }
    if launch.mobile || launch.device_metrics.is_some() {
        tracing::warn!(
            "Safari WebDriver ignores mobile/device_metrics; use safari_use_simulator() to target iOS Simulator"
        );
    }
    for switch in launch.switches_on() {
        tracing::warn!(?switch, "Safari WebDriver ignores launch switch");
    }
    Ok(())
}

fn has_proxy_login(config: &BrowserConfig) -> bool {
    let proxy_login = config
        .browser
        .proxy
        .server
        .as_deref()
        .and_then(|s| s.parse::<crate::base::options::ProxyAddress>().ok())
        .is_some_and(|p| p.credentials().is_some());
    let pac_login = config
        .browser
        .proxy
        .pac_url
        .as_deref()
        .and_then(|s| s.parse::<crate::base::options::PacUrl>().ok())
        .is_some_and(|p| p.credentials().is_some());
    proxy_login || pac_login
}

/// Firefox's `moz:firefoxOptions` and page load strategy from the settings: the
/// headless flag, the browser program, the profile folder (`-profile`, from
/// `user_data_dir`), the arguments, and the preferences, among them the user
/// agent and the language as Python SeleniumBase sets them.
///
/// Automatically enables WebDriver BiDi (`webSocketUrl: true`) when a proxy or
/// PAC URL carries credentials so `ProxyAuthSidecar` can answer `407` challenges
/// via `network.continueWithAuth`.
fn apply_firefox_capabilities(
    caps: &mut thirtyfour::FirefoxCapabilities,
    config: &BrowserConfig,
) -> Result<(), SeleniumBaseError> {
    add_firefox_arguments(caps, config)?;
    if let Some(binary) = &config.browser.executable_path {
        caps.set_firefox_binary(&binary.to_string_lossy())?;
    }
    apply_generic_capabilities(caps, config)?;
    if !config.session.bidi && has_proxy_login(config) {
        caps.enable_bidi()?;
    }
    let preferences = firefox_preferences_for(config)?;
    if !preferences.is_empty() {
        let preferences: thirtyfour::common::capabilities::firefox::FirefoxPreferences =
            serde_json::from_value(Value::Object(preferences))?;
        caps.set_preferences(preferences)?;
    }
    Ok(())
}

/// The command-line arguments Firefox is started with: headless, private
/// window, developer tools, the arguments of the Firefox settings, and the
/// profile folder.
fn add_firefox_arguments(
    caps: &mut thirtyfour::FirefoxCapabilities,
    config: &BrowserConfig,
) -> Result<(), SeleniumBaseError> {
    let launch = &config.browser;
    if config.browser.headless {
        caps.add_arg("-headless")?;
    }
    if launch.has(LaunchSwitch::Incognito) {
        caps.add_arg("-private")?;
    }
    if launch.has(LaunchSwitch::Devtools) && !config.browser.headless {
        caps.add_arg("-devtools")?;
    }
    warn_about_chromium_only_switches(launch);
    for arg in config.session.firefox.args() {
        caps.add_arg(arg)?;
    }
    if let Some(profile) = &config.browser.user_data_dir {
        caps.add_arg("-profile")?;
        caps.add_arg(&profile.to_string_lossy())?;
    }
    Ok(())
}

/// Says, for each switch that only a Chromium browser understands, that
/// Firefox ignores it.
fn warn_about_chromium_only_switches(launch: &BrowserSettings) {
    for switch in [
        LaunchSwitch::Guest,
        LaunchSwitch::DisableWebSecurity,
        LaunchSwitch::Swiftshader,
    ] {
        if launch.has(switch) {
            tracing::warn!("{switch:?} needs a Chromium browser; Firefox ignores it");
        }
    }
}

/// The preferences Firefox is asked for: the ones the switches set, the proxy,
/// the user agent, the language, platform, geolocation, and touch events, with
/// the preferences named outright in the Firefox settings over them.
///
/// Proxy/PAC credentials are stripped from Firefox preferences and answered
/// over WebDriver BiDi (`network.authRequired` -> `network.continueWithAuth`).
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for a proxy or PAC address that
/// does not parse.
fn firefox_preferences_for(
    config: &BrowserConfig,
) -> Result<serde_json::Map<String, Value>, SeleniumBaseError> {
    let launch = &config.browser;
    let mut from_settings = firefox_preferences(launch.switches_on());
    if let Some(proxy) = config.browser.proxy.effective_server() {
        let proxy: crate::base::options::ProxyAddress = proxy.parse()?;
        let bypass = launch.proxy.effective_bypass_list();
        from_settings.extend(proxy.firefox_preferences(&bypass));
        if launch.proxy.preset.is_some() {
            // Allow proxying localhost/127.0.0.1 in Firefox when an intercepting proxy preset is active.
            from_settings.insert(
                "network.proxy.allow_hijacking_localhost".into(),
                json!(true),
            );
        }
    }
    if launch.tls.accepts_insecure_certs_capability() {
        from_settings.insert("security.enterprise_roots.enabled".into(), json!(true));
    }
    if let Some(pac) = &config.browser.proxy.pac_url {
        let pac: crate::base::options::PacUrl = pac.parse()?;
        from_settings.extend(pac.firefox_preferences());
    }
    if let Some(agent) = &config.browser.user_agent {
        from_settings.insert("general.useragent.override".into(), json!(agent));
    }
    if let Some(locale) = &config.browser.lang {
        from_settings.insert("intl.accept_languages".into(), json!(locale));
    }
    if let Some(platform) = config.platform() {
        from_settings.insert("general.platform.override".into(), json!(platform));
    }
    if let Some((lat, lon, accuracy)) = config.geolocation() {
        let acc = accuracy.unwrap_or(100.0);
        from_settings.insert("geo.enabled".into(), json!(true));
        from_settings.insert("geo.prompt.testing".into(), json!(true));
        from_settings.insert("geo.prompt.testing.allow".into(), json!(true));
        from_settings.insert(
            "geo.provider.network.url".into(),
            json!(format!(
                "data:application/json,{{\"location\":{{\"lat\":{lat},\"lng\":{lon}}},\"accuracy\":{acc}}}"
            )),
        );
    }
    if launch.mobile || launch.device_metrics.is_some() {
        from_settings.insert("dom.w3c_touch_events.enabled".into(), json!(1));
    }
    Ok(config.session.firefox.preferences_over(from_settings))
}

fn apply_chromium_capabilities<C: ChromiumLikeCapabilities>(
    caps: &mut C,
    config: &BrowserConfig,
) -> Result<(), SeleniumBaseError> {
    crate::base::options::chromium::StealthOptions::from(config).apply_to(caps)?;
    if config.browser.tls.accepts_insecure_certs_capability() {
        caps.accept_insecure_certs(true)?;
    }
    if config.session.bidi {
        caps.enable_bidi()?;
    }
    Ok(())
}

/// Capabilities that attach a new WebDriver session to an already-running
/// Chromium browser listening on `debugger_address` (`host:port`), leaving its
/// open tabs, cookies, and current page intact.
pub(super) fn debugger_attach_capabilities(
    browser: Browser,
    debugger_address: &str,
) -> Result<thirtyfour::Capabilities, SeleniumBaseError> {
    match browser {
        Browser::Edge => {
            let mut caps = DesiredCapabilities::edge();
            caps.add_experimental_option("debuggerAddress", debugger_address)?;
            Ok(caps.into())
        }
        _ => {
            let mut caps = DesiredCapabilities::chrome();
            caps.add_experimental_option("debuggerAddress", debugger_address)?;
            Ok(caps.into())
        }
    }
}

#[cfg(test)]
mod capability_tests {
    use serde_json::json;

    use super::*;
    use crate::base::options::{CapabilityOverrides, FirefoxOptions, PageLoadStrategy, WindowSize};

    /// `prefs` without the default Firefox preferences applied to every session
    /// (downloads folder, helper-app silent save, and signon/breach-alert suppression).
    fn without_downloads(prefs: &Value) -> Value {
        let mut rest = prefs.clone();
        if let Some(map) = rest.as_object_mut() {
            map.retain(|name, _| {
                !name.starts_with("browser.download.")
                    && !name.starts_with("browser.helperApps.")
                    && !name.starts_with("signon.")
            });
        }
        rest
    }

    #[test]
    fn chrome_is_asked_to_save_downloads_in_downloaded_files() {
        let caps = caps_json(&BrowserConfig::default());
        let prefs = &caps["goog:chromeOptions"]["prefs"];
        let folder = crate::base::downloads::downloads_dir();
        assert_eq!(
            prefs["download.default_directory"],
            folder.to_string_lossy().as_ref()
        );
        assert_eq!(prefs["download.prompt_for_download"], false);
    }

    #[test]
    fn a_preference_the_caller_names_wins_over_the_downloads_folder() {
        let mut config = BrowserConfig::default();
        config.session.capabilities = CapabilityOverrides::from_text(
            r#"{"goog:chromeOptions": {"prefs": {"download.default_directory": "/elsewhere"}}}"#,
        )
        .expect("CapabilityOverrides::from_text should succeed");
        let prefs = &caps_json(&config)["goog:chromeOptions"]["prefs"];
        assert_eq!(prefs["download.default_directory"], "/elsewhere");
        assert_eq!(prefs["download.prompt_for_download"], false);
    }

    fn caps_json(config: &BrowserConfig) -> Value {
        serde_json::to_value(
            session_capabilities(config).expect("session capabilities should succeed"),
        )
        .expect("serialize to JSON value")
    }

    #[test]
    fn stealth_options_args_are_the_arguments_the_session_asks_chrome_for() {
        // `StealthOptions::args()` is the public view of a Chromium launch now that `apply_to`
        // is the crate's own (docs/design/capability_types.md), so it must say what the session
        // really asks for.
        for config in [
            BrowserConfig::default(),
            BrowserConfig::builder()
                .mode(crate::base::config::DriverMode::Uc)
                .build()
                .expect("a valid config"),
            BrowserConfig::builder()
                .headless(true)
                .build()
                .expect("a valid config"),
        ] {
            let expected = crate::base::options::chromium::StealthOptions::from(&config)
                .args()
                .expect("args should succeed");
            let caps = caps_json(&config);
            let asked: Vec<String> = caps["goog:chromeOptions"]["args"]
                .as_array()
                .expect("JSON value should be an array")
                .iter()
                .map(|arg| {
                    arg.as_str()
                        .expect("JSON value should be a string")
                        .to_owned()
                })
                .collect();
            assert_eq!(asked, expected);
        }
    }

    #[test]
    fn firefox_gets_its_arguments_preferences_and_page_load_strategy() {
        let mut firefox = FirefoxOptions::default();
        firefox
            .add_args("private-window")
            .expect("add args should succeed");
        firefox
            .add_preferences("javascript.enabled:true,intl.accept_languages:fr")
            .expect("add preferences should succeed");
        let config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .headless(true)
            .block_images(true)
            .disable_js(true)
            .do_not_track(true)
            .page_load_strategy(PageLoadStrategy::Eager)
            .firefox_options(firefox)
            .build()
            .expect("a valid config");
        let caps = caps_json(&config);

        assert_eq!(caps["browserName"], "firefox");
        assert_eq!(caps["pageLoadStrategy"], "eager");
        let options = &caps["moz:firefoxOptions"];
        assert_eq!(options["args"], json!(["-headless", "--private-window"]));
        // An explicit preference wins over the one a switch sets.
        assert_eq!(
            without_downloads(&options["prefs"]),
            json!({
                "permissions.default.image": 2,
                "javascript.enabled": true,
                "privacy.donottrackheader.enabled": true,
                "intl.accept_languages": "fr",
            })
        );
    }

    #[test]
    fn a_plain_firefox_session_asks_for_no_preferences_but_the_downloads_folder() {
        let caps = caps_json(
            &BrowserConfig::builder()
                .browser(Browser::Firefox)
                .build()
                .expect("a valid config"),
        );
        let options = &caps["moz:firefoxOptions"];
        assert_eq!(without_downloads(&options["prefs"]), json!({}), "{options}");
        assert!(options.get("binary").is_none(), "{options}");
        assert!(caps.get("pageLoadStrategy").is_none());
    }

    #[test]
    fn firefox_gets_its_program_profile_user_agent_and_language() {
        let mut firefox = FirefoxOptions::default();
        firefox
            .add_preferences("intl.accept_languages:de")
            .expect("add preferences should succeed");
        let config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .headless(true)
            .browser_binary_path("/opt/firefox/firefox")
            .user_data_dir("/tmp/ff-profile")
            .user_agent("Agent/1.0")
            .locale("fr")
            .firefox_options(firefox)
            .build()
            .expect("a valid config");
        let options = &caps_json(&config)["moz:firefoxOptions"];
        assert_eq!(options["binary"], "/opt/firefox/firefox");
        assert_eq!(
            options["args"],
            json!(["-headless", "-profile", "/tmp/ff-profile"])
        );
        assert_eq!(options["prefs"]["general.useragent.override"], "Agent/1.0");
        // A preference named outright wins over the one the locale sets.
        assert_eq!(options["prefs"]["intl.accept_languages"], "de");
    }

    #[test]
    fn edge_is_asked_for_as_microsoft_edge_with_its_own_options() {
        let config = BrowserConfig::builder()
            .browser(Browser::Edge)
            .headless(true)
            .browser_binary_path("/opt/edge/msedge")
            .build()
            .expect("a valid config");
        let caps = caps_json(&config);
        assert_eq!(caps["browserName"], "MicrosoftEdge");
        assert!(caps.get("goog:chromeOptions").is_none(), "{caps}");
        let options = &caps["ms:edgeOptions"];
        assert_eq!(options["binary"], "/opt/edge/msedge");
        let args = options["args"]
            .as_array()
            .expect("JSON value should be an array");
        assert!(
            args.iter().any(|arg| arg
                .as_str()
                .is_some_and(|arg| arg.starts_with("--headless"))),
            "{args:?}"
        );
    }

    #[test]
    fn capability_overrides_are_merged_into_every_browsers_capabilities() {
        let overrides = CapabilityOverrides::from_text(
            r#"{"se:name": "smoke", "goog:chromeOptions": {"args": ["--mute-audio"]}}"#,
        )
        .expect("CapabilityOverrides::from_text should succeed");
        for browser in [
            Browser::Chrome,
            Browser::Chromium,
            Browser::Edge,
            Browser::Firefox,
        ] {
            let config = BrowserConfig::builder()
                .browser(browser)
                .capabilities(overrides.clone())
                .build()
                .expect("a valid config");
            assert_eq!(caps_json(&config)["se:name"], "smoke", "{browser:?}");
        }

        // Chrome's own arguments keep what the settings added.
        let config = BrowserConfig::builder()
            .window_size(WindowSize::new(800, 600))
            .capabilities(overrides)
            .build()
            .expect("a valid config");
        let args = caps_json(&config)["goog:chromeOptions"]["args"].clone();
        let args = args.as_array().expect("JSON value should be an array");
        assert!(args.contains(&json!("--mute-audio")), "{args:?}");
        assert!(args.contains(&json!("--window-size=800,600")), "{args:?}");
    }

    #[test]
    fn an_override_can_replace_what_the_settings_chose() {
        let config = BrowserConfig::builder()
            .page_load_strategy(PageLoadStrategy::Eager)
            .capabilities(
                CapabilityOverrides::from_text(r#"{"pageLoadStrategy": "none"}"#)
                    .expect("CapabilityOverrides::from_text should succeed"),
            )
            .build()
            .expect("a valid config");
        assert_eq!(caps_json(&config)["pageLoadStrategy"], "none");
    }

    #[test]
    fn firefox_gets_its_proxy_as_preferences() {
        let firefox = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .build()
            .expect("a valid config");
        let socks = firefox
            .clone()
            .into_builder()
            .proxy("socks5://proxy.test:1080")
            .proxy_bypass_list("*.example.com;localhost".parse().expect("parse value"))
            .build()
            .expect("a valid config");
        let caps = caps_json(&socks);
        let prefs = &caps["moz:firefoxOptions"]["prefs"];
        assert_eq!(prefs["network.proxy.type"], 1);
        assert_eq!(prefs["network.proxy.socks"], "proxy.test");
        assert_eq!(prefs["network.proxy.socks_port"], 1080);
        assert_eq!(prefs["network.proxy.socks_version"], 5);
        assert_eq!(
            prefs["network.proxy.no_proxies_on"],
            ".example.com, localhost"
        );

        let http = caps_json(
            &firefox
                .clone()
                .into_builder()
                .proxy("h.test:8080")
                .build()
                .expect("a valid config"),
        );
        let prefs = &http["moz:firefoxOptions"]["prefs"];
        assert_eq!(prefs["network.proxy.http"], "h.test");
        assert_eq!(prefs["network.proxy.http_port"], 8080);
        assert_eq!(prefs["network.proxy.ssl"], "h.test");
        assert_eq!(prefs["network.proxy.ssl_port"], 8080);

        let pac = caps_json(
            &firefox
                .into_builder()
                .proxy_pac_url("http://pac.test/p.pac")
                .build()
                .expect("a valid config"),
        );
        let prefs = &pac["moz:firefoxOptions"]["prefs"];
        assert_eq!(prefs["network.proxy.type"], 2);
        assert_eq!(
            prefs["network.proxy.autoconfig_url"],
            "http://pac.test/p.pac"
        );
    }

    #[test]
    fn firefox_with_a_proxy_login_auto_enables_bidi_without_leaking_credentials() {
        for config in [
            BrowserConfig::builder()
                .browser(Browser::Firefox)
                .proxy("user:hunter2@h.test:8080")
                .build()
                .expect("a valid config"),
            BrowserConfig::builder()
                .browser(Browser::Firefox)
                .proxy_pac_url("user:hunter2@http://pac.test/p.pac")
                .build()
                .expect("a valid config"),
        ] {
            let caps = caps_json(&config);
            assert_eq!(caps.get("webSocketUrl"), Some(&json!(true)), "{caps}");
            let serialized = caps.to_string();
            assert!(!serialized.contains("hunter2"), "{serialized}");
        }
    }

    #[test]
    fn firefox_maps_dark_mode_disable_gpu_password_prompts_and_downloads() {
        let config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .dark_mode(true)
            .disable_gpu(true)
            .build()
            .expect("a valid config");
        let caps = caps_json(&config);
        let prefs = &caps["moz:firefoxOptions"]["prefs"];
        assert_eq!(prefs["layout.css.prefers-color-scheme.content-override"], 0);
        assert_eq!(prefs["ui.systemUsesDarkTheme"], 1);
        assert_eq!(prefs["layers.acceleration.disabled"], true);
        assert_eq!(prefs["gfx.webrender.software"], true);
        assert_eq!(prefs["signon.rememberSignons"], false);
        assert_eq!(prefs["signon.management.page.breach-alerts.enabled"], false);
        assert_eq!(prefs["browser.download.alwaysOpenPanel"], false);
        assert_eq!(prefs["browser.helperApps.alwaysAsk.force"], false);
    }

    #[test]
    fn safari_exposes_vendor_capabilities_without_error() {
        let config = BrowserConfig::builder()
            .browser(Browser::Safari)
            .safari_automatic_inspection()
            .safari_automatic_profiling()
            .safari_use_simulator()
            .safari_diagnose()
            .headless(true)
            .build()
            .expect("a valid config");
        let caps = caps_json(&config);
        for key in SAFARI_CAPABILITY_KEYS {
            assert_eq!(caps.get(key), Some(&json!(true)), "{key}: {caps}");
        }
    }

    #[test]
    fn remote_asks_for_nothing_but_the_capabilities_it_was_given() {
        let caps = CapabilityOverrides::from_text(
            r#"{"browserName":"chrome","bstack:options":{"os":"Windows"}}"#,
        )
        .expect("CapabilityOverrides::from_text should succeed");
        let config = BrowserConfig::builder()
            .browser(Browser::Remote)
            .headless(true)
            .block_images(true)
            .window_size(WindowSize::new(800, 600))
            .capabilities(caps)
            .build()
            .expect("a valid config");
        assert_eq!(
            caps_json(&config),
            json!({"browserName": "chrome", "bstack:options": {"os": "Windows"}})
        );
    }

    #[test]
    fn firefox_is_asked_for_a_private_window_and_developer_tools() {
        let config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .headless(false)
            .incognito(true)
            .devtools(true)
            .build()
            .expect("a valid config");
        let caps = serde_json::to_value(
            session_capabilities(&config).expect("session capabilities should succeed"),
        )
        .expect("serialize to JSON value");
        assert_eq!(
            caps["moz:firefoxOptions"]["args"],
            json!(["-private", "-devtools"])
        );

        let headless = config
            .into_builder()
            .headless(true)
            .build()
            .expect("a valid config");
        let caps = serde_json::to_value(
            session_capabilities(&headless).expect("session capabilities should succeed"),
        )
        .expect("serialize to JSON value");
        assert_eq!(
            caps["moz:firefoxOptions"]["args"],
            json!(["-headless", "-private"])
        );
    }

    #[test]
    fn bidi_enables_websocket_url_for_firefox_chrome_and_edge() {
        for browser in [
            Browser::Firefox,
            Browser::Chrome,
            Browser::Chromium,
            Browser::Edge,
            Browser::Brave,
            Browser::Vivaldi,
            Browser::Safari,
        ] {
            let enabled = BrowserConfig::builder()
                .browser(browser)
                .bidi(true)
                .build()
                .expect("a valid config");
            let caps = caps_json(&enabled);
            assert_eq!(
                caps.get("webSocketUrl"),
                Some(&json!(true)),
                "{browser:?} with bidi=true must ask for webSocketUrl: {caps}"
            );

            let disabled = BrowserConfig::builder()
                .browser(browser)
                .bidi(false)
                .build()
                .expect("a valid config");
            let caps_off = caps_json(&disabled);
            assert!(
                caps_off.get("webSocketUrl").is_none(),
                "{browser:?} with bidi=false must not ask for webSocketUrl: {caps_off}"
            );
        }
    }

    #[test]
    fn mobile_capabilities_adapt_user_agent_to_detected_binary_major() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let contents = dir.path().join("Google Chrome.app/Contents");
        std::fs::create_dir_all(contents.join("MacOS")).expect("create directory");
        std::fs::write(
            contents.join("Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>160.0.8200.4</string></dict>",
        )
        .expect("write test file");
        let bin = contents.join("MacOS/Google Chrome");
        std::fs::write(&bin, b"").expect("write test file");

        let config = BrowserConfig::builder()
            .mobile(true)
            .browser_binary_path(&bin)
            .build()
            .expect("a valid config");
        let caps = caps_json(&config);
        let expected_ua = crate::base::options::mobile_user_agent_for_major(160);
        assert_eq!(
            caps["goog:chromeOptions"]["mobileEmulation"]["userAgent"],
            expected_ua
        );
        let args = caps["goog:chromeOptions"]["args"]
            .as_array()
            .expect("JSON value should be an array");
        assert!(
            args.contains(&json!(format!("--user-agent={expected_ua}"))),
            "{args:?}"
        );
    }

    #[test]
    fn tls_spki_pin_and_proxy_preset_reach_chromium_firefox_and_safari_without_disabling_cors() {
        const PIN: &str = "t2sJQ4rqUevn3Ir3aKFKIpIOa0RlORxdTyFlaUSVykU=";
        for browser in [
            Browser::Chrome,
            Browser::Chromium,
            Browser::Brave,
            Browser::Edge,
            Browser::Opera,
            Browser::Vivaldi,
        ] {
            let config = BrowserConfig::builder()
                .browser(browser)
                .proxy_preset(crate::base::options::ProxyPreset::Burp)
                .trusted_ca_spki(PIN)
                .allow_insecure_certs()
                .build()
                .expect("valid config");
            let caps = caps_json(&config);
            assert_eq!(caps["acceptInsecureCerts"], json!(true), "{browser:?}");
            let opt_key = if browser == Browser::Edge {
                "ms:edgeOptions"
            } else {
                "goog:chromeOptions"
            };
            let args: Vec<&str> = caps[opt_key]["args"]
                .as_array()
                .expect("JSON value should be an array")
                .iter()
                .filter_map(Value::as_str)
                .collect();
            assert!(
                args.contains(&"--proxy-server=127.0.0.1:8080"),
                "{browser:?}: {args:?}"
            );
            assert!(
                args.contains(&"--proxy-bypass-list=<-loopback>"),
                "{browser:?}: {args:?}"
            );
            assert!(
                args.contains(&format!("--ignore-certificate-errors-spki-list={PIN}").as_str()),
                "{browser:?}: {args:?}"
            );
            assert!(
                args.contains(&"--ignore-certificate-errors"),
                "{browser:?}: {args:?}"
            );
            assert!(
                !args.contains(&"--disable-web-security"),
                "CORS/SOP must remain enabled for {browser:?}: {args:?}"
            );
        }

        let ff = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .proxy_preset(crate::base::options::ProxyPreset::Charles)
            .allow_insecure_certs()
            .build()
            .expect("valid firefox config");
        let ff_caps = caps_json(&ff);
        assert_eq!(ff_caps["acceptInsecureCerts"], json!(true));
        let ff_prefs = &ff_caps["moz:firefoxOptions"]["prefs"];
        assert_eq!(ff_prefs["network.proxy.http"], json!("127.0.0.1"));
        assert_eq!(ff_prefs["network.proxy.http_port"], json!(8888));
        assert_eq!(
            ff_prefs["network.proxy.allow_hijacking_localhost"],
            json!(true)
        );
        assert_eq!(ff_prefs["security.enterprise_roots.enabled"], json!(true));

        let safari = BrowserConfig::builder()
            .browser(Browser::Safari)
            .allow_insecure_certs()
            .build()
            .expect("valid safari config");
        assert_eq!(caps_json(&safari)["acceptInsecureCerts"], json!(true));
    }

    #[test]
    fn firefox_maps_platform_geolocation_and_mobile_touch_preferences() {
        let config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .platform("MacIntel")
            .geolocation(37.7749, -122.4194, Some(25.0))
            .mobile(true)
            .build()
            .expect("valid firefox emulation config");
        let prefs = &caps_json(&config)["moz:firefoxOptions"]["prefs"];
        assert_eq!(prefs["general.platform.override"], json!("MacIntel"));
        assert_eq!(prefs["geo.enabled"], json!(true));
        assert_eq!(prefs["geo.prompt.testing"], json!(true));
        assert_eq!(prefs["geo.prompt.testing.allow"], json!(true));
        assert_eq!(
            prefs["geo.provider.network.url"],
            json!(
                "data:application/json,{\"location\":{\"lat\":37.7749,\"lng\":-122.4194},\"accuracy\":25}"
            )
        );
        assert_eq!(prefs["dom.w3c_touch_events.enabled"], json!(1));

        // Default geolocation accuracy is 100.0 and device_metrics also enables touch events.
        let metrics_only = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .geolocation(51.5, -0.12, None)
            .device_metrics(crate::base::options::DeviceMetrics::new(390, 844, 3.0))
            .build()
            .expect("valid firefox metrics config");
        let metrics_prefs = &caps_json(&metrics_only)["moz:firefoxOptions"]["prefs"];
        let geo_url = metrics_prefs["geo.provider.network.url"]
            .as_str()
            .expect("geo provider url string");
        let geo_json: Value = serde_json::from_str(
            geo_url
                .strip_prefix("data:application/json,")
                .expect("data url prefix"),
        )
        .expect("valid geo json");
        assert_eq!(
            geo_json,
            json!({ "location": { "lat": 51.5, "lng": -0.12 }, "accuracy": 100 })
        );
        assert_eq!(metrics_prefs["dom.w3c_touch_events.enabled"], json!(1));

        // Explicit Firefox preferences take precedence over derived emulation prefs.
        let mut firefox = FirefoxOptions::default();
        firefox
            .add_preferences("general.platform.override:Linux x86_64")
            .expect("valid override pref");
        let overridden = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .platform("Win32")
            .firefox_options(firefox)
            .build()
            .expect("valid overridden config");
        assert_eq!(
            caps_json(&overridden)["moz:firefoxOptions"]["prefs"]["general.platform.override"],
            json!("Linux x86_64")
        );
    }
}
