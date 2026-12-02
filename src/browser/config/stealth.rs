//! Conversion from [`BrowserConfig`] into Chromium [`StealthOptions`].

use std::collections::HashMap;
use std::path::PathBuf;

use super::{Browser, BrowserConfig};
use crate::browser::options::chromium::StealthOptions;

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
            proxy: config.browser.proxy.server.clone(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::options::MOBILE_USER_AGENT;
    use thirtyfour::DesiredCapabilities;

    // -- Launch settings ---------------------------------------------------

    use crate::browser::config::DriverMode;
    use crate::browser::options::{
        CapabilityOverrides, CdpEventCapture, DeviceMetrics, ExtensionArchive, PageLoadStrategy,
        ProxyBypassList, WindowPosition, WindowSize,
    };
    use serde_json::{Value, json};

    fn options_for(config: &BrowserConfig) -> StealthOptions {
        StealthOptions::from(config)
    }

    /// The capabilities Chrome would be asked for, as JSON.
    fn chrome_caps(options: &StealthOptions) -> Value {
        let mut caps = DesiredCapabilities::chrome();
        options.apply_to(&mut caps).unwrap();
        serde_json::to_value(&caps).unwrap()
    }

    fn chrome_options(options: &StealthOptions) -> Value {
        chrome_caps(options)["goog:chromeOptions"].clone()
    }

    #[test]
    fn the_window_geometry_comes_from_the_launch_settings() {
        let config = BrowserConfig::builder()
            .window_size(WindowSize::new(1920, 1080))
            .window_position(WindowPosition::new(-10, 20))
            .build()
            .expect("a valid config");
        let args = options_for(&config).args().unwrap();
        assert!(
            args.contains(&"--window-size=1920,1080".to_owned()),
            "{args:?}"
        );
        assert!(
            args.contains(&"--window-position=-10,20".to_owned()),
            "{args:?}"
        );
        assert_eq!(
            args.iter()
                .filter(|a| a.starts_with("--window-size="))
                .count(),
            1
        );

        let plain = options_for(&BrowserConfig::default()).args().unwrap();
        assert!(!plain.iter().any(|a| a.starts_with("--window-position=")));
        assert!(plain.contains(&"--window-size=1280,720".to_owned()));
    }

    #[test]
    fn the_proxy_bypass_list_is_one_semicolon_separated_flag() {
        let config = BrowserConfig::builder()
            .proxy("proxy.example:8080")
            .proxy_bypass_list(ProxyBypassList::try_new(["*.example.com", "localhost"]).unwrap())
            .build()
            .expect("a valid config");
        let args = options_for(&config).args().unwrap();
        assert!(args.contains(&"--proxy-server=proxy.example:8080".to_owned()));
        assert!(
            args.contains(&"--proxy-bypass-list=*.example.com;localhost".to_owned()),
            "{args:?}"
        );

        let none = options_for(&BrowserConfig::default()).args().unwrap();
        assert!(!none.iter().any(|a| a.starts_with("--proxy-bypass-list")));
    }

    #[test]
    fn chrome_is_given_the_proxy_and_the_pac_file_without_their_login() {
        let config = BrowserConfig::builder()
            .proxy("user:hunter2@proxy.example:8080")
            .proxy_pac_url("pac-user:hunter3@http://pac.example/proxy.pac")
            .build()
            .expect("a valid config");
        let args = options_for(&config).args().unwrap();
        assert!(
            args.contains(&"--proxy-server=proxy.example:8080".to_owned()),
            "{args:?}"
        );
        assert!(
            args.contains(&"--proxy-pac-url=http://pac.example/proxy.pac".to_owned()),
            "{args:?}"
        );
        let everything = args.join(" ");
        assert!(!everything.contains("hunter"), "{everything}");

        let socks = BrowserConfig::builder()
            .proxy("socks5h://10.0.0.1:1080")
            .build()
            .expect("a valid config");
        let args = options_for(&socks).args().unwrap();
        assert!(
            args.contains(&"--proxy-server=socks5://10.0.0.1:1080".to_owned()),
            "{args:?}"
        );
    }

    #[test]
    fn a_proxy_that_is_not_one_stops_the_launch_arguments_without_echoing_the_password() {
        for (proxy, pac) in [
            (Some("ftp://user:hunter2@proxy.example:21"), None),
            (Some("proxy.example"), None),
            (None, Some("user:hunter2@http://pac.example/proxy.js")),
        ] {
            let config = {
                let mut config = BrowserConfig::default();
                config.browser.proxy.server = proxy.map(str::to_owned);
                config.browser.proxy.pac_url = pac.map(str::to_owned);
                config
            };

            let error = options_for(&config).args().unwrap_err().to_string();
            assert!(!error.contains("hunter2"), "{error}");
        }
    }

    #[test]
    fn the_content_switches_become_chrome_preferences() {
        let config = BrowserConfig::builder()
            .block_images(true)
            .disable_js(true)
            .disable_cookies(true)
            .do_not_track(true)
            .external_pdf(true)
            .build()
            .expect("a valid config");
        assert_eq!(
            chrome_options(&options_for(&config))["prefs"],
            json!({
                "profile.managed_default_content_settings.images": 2,
                "profile.managed_default_content_settings.javascript": 2,
                "profile.default_content_setting_values.cookies": 2,
                "enable_do_not_track": true,
                "plugins.always_open_pdf_externally": true,
            })
        );

        let off = BrowserConfig::builder()
            .block_images(true)
            .block_images(false)
            .build()
            .expect("a valid config");
        assert!(chrome_options(&options_for(&off)).get("prefs").is_none());
    }

    #[test]
    fn the_page_load_strategy_is_a_capability() {
        for (strategy, wanted) in [
            (PageLoadStrategy::Normal, "normal"),
            (PageLoadStrategy::Eager, "eager"),
            (PageLoadStrategy::None, "none"),
        ] {
            let config = BrowserConfig::builder()
                .page_load_strategy(strategy)
                .build()
                .expect("a valid config");
            assert_eq!(
                chrome_caps(&options_for(&config))["pageLoadStrategy"],
                wanted
            );
        }
        let unset = chrome_caps(&options_for(&BrowserConfig::default()));
        assert!(unset.get("pageLoadStrategy").is_none());
    }

    #[test]
    fn device_metrics_turn_on_chromes_mobile_emulation() {
        let config = BrowserConfig::builder()
            .device_metrics(DeviceMetrics::new(412, 732, 3.0))
            .build()
            .expect("a valid config");
        let emulation = chrome_options(&options_for(&config))["mobileEmulation"].clone();
        assert_eq!(
            emulation["deviceMetrics"],
            json!({"width": 412, "height": 732, "pixelRatio": 3.0})
        );
        assert!(emulation["userAgent"].as_str().unwrap().contains("Android"));

        let own = config
            .clone()
            .into_builder()
            .user_agent("MyAgent/1.0")
            .build()
            .expect("a valid config");
        let emulation = chrome_options(&options_for(&own))["mobileEmulation"].clone();
        assert_eq!(emulation["userAgent"], "MyAgent/1.0");

        // Without metrics the default phone is emulated, as Python does.
        let mobile = BrowserConfig::builder()
            .mobile(true)
            .build()
            .expect("a valid config");
        let emulation = chrome_options(&options_for(&mobile))["mobileEmulation"].clone();
        assert_eq!(
            emulation["deviceMetrics"],
            json!({"width": 390, "height": 715, "pixelRatio": 3.0})
        );
        assert_eq!(emulation["userAgent"], MOBILE_USER_AGENT);

        // The undetected mode would show the capability: it is sent the phone
        // over DevTools instead (`BrowserSession::apply_mobile_emulation`).
        let uc = mobile
            .clone()
            .into_builder()
            .mode(DriverMode::Uc)
            .build()
            .expect("a valid config");
        assert!(
            chrome_options(&options_for(&uc))
                .get("mobileEmulation")
                .is_none()
        );
        let uc_metrics = uc
            .into_builder()
            .device_metrics(DeviceMetrics::new(360, 640, 2.0))
            .build()
            .expect("a valid config");
        assert!(
            chrome_options(&options_for(&uc_metrics))
                .get("mobileEmulation")
                .is_none()
        );

        // Metrics given alone do not choose a user agent.
        let mut metrics_only = BrowserConfig::default();
        metrics_only.browser.device_metrics = Some(DeviceMetrics::new(360, 640, 2.0));
        let emulation = chrome_options(&options_for(&metrics_only))["mobileEmulation"].clone();
        assert!(emulation.get("userAgent").is_none());
    }

    #[test]
    fn the_switches_reach_the_chromium_arguments() {
        let config = BrowserConfig::builder()
            .headless(false)
            .dark_mode(true)
            .incognito(true)
            .devtools(true)
            .disable_gpu(true)
            .chromium_arg("mute-audio,disable-features=Translate")
            .disable_features(["Foo"])
            .host_resolver_rules("MAP a.test 127.0.0.1")
            .build()
            .expect("a valid config");
        let args = options_for(&config).args().unwrap();
        for wanted in [
            "--enable-features=WebContentsForceDark",
            "--incognito",
            "--auto-open-devtools-for-tabs",
            "--disable-gpu",
            "--mute-audio",
            "--host-resolver-rules=MAP a.test 127.0.0.1",
            "--disable-features=Translate,Foo",
        ] {
            assert!(args.contains(&wanted.to_owned()), "{wanted}: {args:?}");
        }
        // The headed window keeps the GPU unless it was switched off.
        let plain = options_for(
            &BrowserConfig::builder()
                .headless(false)
                .build()
                .expect("a valid config"),
        )
        .args()
        .unwrap();
        assert!(!plain.contains(&"--disable-gpu".to_owned()), "{plain:?}");
    }

    #[test]
    fn a_loaded_extension_drops_incognito_and_the_feature_lists_are_one_switch() {
        let config = BrowserConfig::builder()
            .incognito(true)
            .guest_mode(true)
            .disable_csp(true)
            .disable_features(["Foo"])
            .build()
            .expect("a valid config");
        let args = options_for(&config).args().unwrap();
        assert!(!args.contains(&"--incognito".to_owned()), "{args:?}");
        assert!(!args.contains(&"--guest".to_owned()), "{args:?}");
        let features: Vec<&String> = args
            .iter()
            .filter(|a| a.starts_with("--disable-features="))
            .collect();
        assert_eq!(features.len(), 1, "{args:?}");
        assert!(features[0].contains("Foo"));
        assert!(features[0].contains("DisableLoadExtensionCommandLineSwitch"));
    }

    #[test]
    fn a_maximized_headed_window_asks_for_no_size_and_a_headless_one_keeps_it() {
        let headed = options_for(
            &BrowserConfig::builder()
                .headless(false)
                .maximize(true)
                .build()
                .expect("a valid config"),
        )
        .args()
        .unwrap();
        assert!(
            headed.contains(&"--start-maximized".to_owned()),
            "{headed:?}"
        );
        assert!(!headed.iter().any(|a| a.starts_with("--window-size=")));

        let headless = options_for(
            &BrowserConfig::builder()
                .maximize(true)
                .build()
                .expect("a valid config"),
        )
        .args()
        .unwrap();
        assert!(!headless.contains(&"--start-maximized".to_owned()));
        assert!(headless.iter().any(|a| a.starts_with("--window-size=")));
    }

    #[test]
    fn chrome_headless_shell_is_always_headless() {
        let shell = BrowserConfig::builder()
            .browser(crate::browser::config::Browser::ChromeHeadlessShell)
            .headless(false)
            .build()
            .expect("a valid config");
        let args = options_for(&shell).args().unwrap();
        assert!(args.contains(&"--headless=new".to_owned()), "{args:?}");
    }

    #[test]
    fn the_locale_is_chromes_form_in_the_switch_and_the_preference() {
        let config = BrowserConfig::builder()
            .locale("ar_eg")
            .build()
            .expect("a valid config");
        let options = options_for(&config);
        assert!(options.args().unwrap().contains(&"--lang=ar-EG".to_owned()));
        assert_eq!(
            chrome_options(&options)["prefs"]["intl.accept_languages"],
            "ar-EG"
        );
        let plain = chrome_options(&options_for(&BrowserConfig::default()));
        assert!(plain.get("prefs").is_none(), "{plain}");
    }

    #[test]
    fn chrome_sync_is_off_unless_it_was_asked_for() {
        let default = options_for(&BrowserConfig::default()).args().unwrap();
        assert!(
            default.contains(&"--disable-sync".to_owned()),
            "{default:?}"
        );

        let enabled = BrowserConfig::builder()
            .enable_sync(true)
            .build()
            .expect("a valid config");
        assert!(
            !options_for(&enabled)
                .args()
                .unwrap()
                .contains(&"--disable-sync".to_owned())
        );

        // The undetected-mode arguments carry the switch too.
        let uc = BrowserConfig::builder()
            .mode(DriverMode::Uc)
            .build()
            .expect("a valid config");
        assert!(
            options_for(&uc)
                .args()
                .unwrap()
                .contains(&"--disable-sync".to_owned())
        );
        let uc_synced = uc
            .into_builder()
            .enable_sync(true)
            .build()
            .expect("a valid config");
        assert!(
            !options_for(&uc_synced)
                .args()
                .unwrap()
                .contains(&"--disable-sync".to_owned())
        );
    }

    #[test]
    fn the_automation_extension_is_kept_only_when_asked_for() {
        let uc = BrowserConfig::builder()
            .mode(DriverMode::Uc)
            .build()
            .expect("a valid config");
        assert_eq!(
            chrome_options(&options_for(&uc))["useAutomationExtension"],
            false
        );
        let kept = uc
            .into_builder()
            .automation_extension(true)
            .build()
            .expect("a valid config");
        assert_eq!(
            chrome_options(&options_for(&kept))["useAutomationExtension"],
            true
        );
        let plain = chrome_options(&options_for(&BrowserConfig::default()));
        assert!(plain.get("useAutomationExtension").is_none());
    }

    #[test]
    fn extension_files_and_bundled_extensions_reach_the_extensions_capability() {
        use base64::Engine;
        let dir = tempfile::tempdir().unwrap();
        let crx = dir.path().join("mine.crx");
        std::fs::write(&crx, b"crx bytes").unwrap();

        let config = BrowserConfig::builder()
            .extension_archive(ExtensionArchive::try_new(&crx).unwrap())
            .extension_archive(ExtensionArchive::try_new(&crx).unwrap())
            .build()
            .expect("a valid config");
        let options = chrome_options(&options_for(&config));
        let encoded = base64::engine::general_purpose::STANDARD.encode(b"crx bytes");
        assert_eq!(
            options["extensions"],
            json!([encoded]),
            "added twice, loaded once"
        );
        assert!(options["args"].as_array().unwrap().contains(&json!(
            "--disable-features=DisableLoadExtensionCommandLineSwitch"
        )));

        let bundled = BrowserConfig::builder()
            .disable_csp(true)
            .recorder_extension(true)
            .build()
            .expect("a valid config");
        let extensions = chrome_options(&options_for(&bundled))["extensions"].clone();
        assert_eq!(extensions.as_array().unwrap().len(), 2);

        let none = chrome_options(&options_for(&BrowserConfig::default()));
        assert!(none.get("extensions").is_none());
        assert!(
            !none["args"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a.as_str().unwrap().contains("DisableLoadExtension"))
        );
    }

    #[test]
    fn a_missing_extension_file_fails_the_session_before_it_starts() {
        let config = BrowserConfig::builder()
            .extension_archive(ExtensionArchive::try_new("/no/such/extension.zip").unwrap())
            .build()
            .expect("a valid config");
        let error = options_for(&config).args().unwrap_err();
        assert!(
            error.to_string().contains("/no/such/extension.zip"),
            "{error}"
        );
    }

    #[test]
    fn disable_features_lists_are_merged_not_overridden() {
        let config = BrowserConfig::builder()
            .disable_csp(true)
            .extra_args(["disable-features=Foo", "--disable-features=Bar,Foo"])
            .build()
            .expect("a valid config");
        let args = options_for(&config).args().unwrap();
        let lists: Vec<_> = args
            .iter()
            .filter(|a| a.starts_with("--disable-features="))
            .collect();
        assert_eq!(
            lists,
            ["--disable-features=DisableLoadExtensionCommandLineSwitch,Foo,Bar"],
            "{args:?}"
        );
    }

    #[test]
    fn the_remote_debugger_port_is_a_chrome_flag() {
        let on = BrowserConfig::builder()
            .remote_debug(true)
            .build()
            .expect("a valid config");
        assert!(
            options_for(&on)
                .args()
                .unwrap()
                .contains(&"--remote-debugging-port=9222".to_owned())
        );
        let custom = BrowserConfig::builder()
            .remote_debug_port(9333)
            .build()
            .expect("a valid config");
        assert!(
            options_for(&custom)
                .args()
                .unwrap()
                .contains(&"--remote-debugging-port=9333".to_owned())
        );
        let off = on
            .into_builder()
            .remote_debug(false)
            .build()
            .expect("a valid config");
        assert!(
            !options_for(&off)
                .args()
                .unwrap()
                .iter()
                .any(|a| a.starts_with("--remote-debugging-port"))
        );
    }

    #[test]
    fn the_cdp_event_log_is_the_performance_and_browser_logging_capability() {
        let logged = BrowserConfig::builder()
            .cdp_events(CdpEventCapture::Always)
            .build()
            .expect("a valid config");
        assert_eq!(
            chrome_caps(&options_for(&logged))["goog:loggingPrefs"],
            json!({"performance": "ALL", "browser": "ALL"})
        );

        // UC-only capture leaves a plain session alone, and logs a UC one.
        let uc_only = BrowserConfig::builder()
            .cdp_events(CdpEventCapture::UndetectedOnly)
            .build()
            .expect("a valid config");
        assert!(
            chrome_caps(&options_for(&uc_only))
                .get("goog:loggingPrefs")
                .is_none()
        );
        let uc = uc_only
            .into_builder()
            .mode(DriverMode::Uc)
            .build()
            .expect("a valid config");
        assert!(
            chrome_caps(&options_for(&uc))
                .get("goog:loggingPrefs")
                .is_some()
        );

        let off = chrome_caps(&options_for(&BrowserConfig::default()));
        assert!(off.get("goog:loggingPrefs").is_none());
    }

    #[test]
    fn capability_overrides_do_not_change_the_chrome_arguments() {
        // They are merged into the capabilities when the session is built.
        let caps = CapabilityOverrides::from_text(r#"{"name": "x"}"#).unwrap();
        let config = BrowserConfig::builder()
            .capabilities(caps)
            .build()
            .expect("a valid config");
        assert_eq!(
            options_for(&config).args().unwrap(),
            options_for(&BrowserConfig::default()).args().unwrap()
        );
    }
}
