use super::*;

mod base_tests {

    use super::*;
    use crate::base::options::{
        CapabilityOverrides, DeviceMetrics, PageLoadStrategy, ReuseClass, VirtualDisplay,
    };
    #[cfg(feature = "plugins")]
    use crate::error::ErrorKind;

    fn built(builder: BrowserConfigBuilder) -> BrowserConfig {
        builder.build().expect("a valid config")
    }

    #[cfg(feature = "plugins")]
    #[test]
    fn an_unknown_plugin_name_is_refused_when_it_is_added() {
        let error = BrowserConfig::builder()
            .plugins_named(["no-such-plugin"])
            .build()
            .expect_err("build should fail");

        assert!(
            matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "no-such-plugin"),
            "{error:?}"
        );
        assert!(error.to_string().contains("known:"), "{error}");
    }

    #[cfg(feature = "plugin-shield")]
    #[test]
    fn named_plugins_join_the_plugins_of_the_configuration() {
        use crate::base::plugins::PluginSelection;
        use seleniumbase_rs_plugin::{Plugin, PluginSet, async_trait};

        struct Mine;

        #[async_trait]
        impl Plugin for Mine {
            fn name(&self) -> &str {
                "mine"
            }
        }

        let config = BrowserConfig::builder()
            .plugins(
                PluginSet::new()
                    .with(Mine)
                    .expect("register plugin in PluginSet"),
            )
            .plugins_named(["shield"])
            .build()
            .expect("build instance");
        assert_eq!(config.plugins().names(), ["mine", "shield"]);

        let again = config
            .into_builder()
            .plugin_selection(&PluginSelection::new().enable("shield"))
            .build()
            .expect_err("build should fail");
        assert!(again.to_string().contains("already in the set"), "{again}");
    }

    #[test]
    fn the_builders_write_into_the_group_that_owns_the_setting() {
        let config = BrowserConfig::builder()
            .proxy("proxy.test:8080")
            .proxy_pac_url("http://pac.test/p.pac")
            .user_agent("Agent/1")
            .locale("fr_FR")
            .start_page("https://example.com/")
            .user_data_dir("/tmp/profile")
            .extension_dir("/ext/a, /ext/b")
            .browser_binary_path("/opt/chrome")
            .mode(DriverMode::Uc)
            .reuse_session(true)
            .webdriver_url("http://hub.test:4444/wd/hub")
            .build()
            .expect("a valid config");
        let browser = &config.browser;
        assert_eq!(browser.proxy.server.as_deref(), Some("proxy.test:8080"));
        assert_eq!(
            browser.proxy.pac_url.as_deref(),
            Some("http://pac.test/p.pac")
        );
        assert_eq!(browser.user_agent.as_deref(), Some("Agent/1"));
        assert_eq!(browser.lang.as_deref(), Some("fr_FR"));
        assert_eq!(browser.url.as_deref(), Some("https://example.com/"));
        assert_eq!(browser.user_data_dir, Some(PathBuf::from("/tmp/profile")));
        assert_eq!(
            browser.extensions,
            [PathBuf::from("/ext/a"), PathBuf::from("/ext/b")]
        );
        assert_eq!(browser.executable_path, Some(PathBuf::from("/opt/chrome")));
        assert_eq!(config.session.mode, Some(DriverMode::Uc));
        assert!(config.session.reuse);
        assert_eq!(
            config.session.webdriver_url.as_deref(),
            Some("http://hub.test:4444/wd/hub")
        );
        assert!(!config.is_default_webdriver_url());
    }

    #[test]
    fn each_group_has_one_default_and_matches_platform_headless() {
        let expected_headless = cfg!(target_os = "linux");
        assert_eq!(BrowserSettings::default().headless, expected_headless);
        assert_eq!(BrowserConfig::default().browser.headless, expected_headless);
        assert!(SessionSettings::default().auto_start_driver);
        assert_eq!(
            BrowserConfig::default().session.webdriver_url(),
            "http://localhost:4444"
        );
        let from_nothing: BrowserConfig = serde_json::from_str("{}").expect("parse JSON string");
        assert_eq!(from_nothing, BrowserConfig::default());
    }

    #[test]
    fn a_config_reads_its_groups_from_json() {
        let config: BrowserConfig = serde_json::from_str(
            r#"{
                "browser": {"kind": "Firefox", "headless": false,
                            "proxy": {"server": "p.test:1"},
                            "switches": {"dark-mode": true}},
                "session": {"mode": "Cdp", "grid": {"server": "hub.test", "port": 4445}},
                "cdp_target": "/settings"
            }"#,
        )
        .expect("parse JSON string");
        assert_eq!(config.browser.kind, Browser::Firefox);
        assert!(!config.browser.headless);
        assert_eq!(config.browser.proxy.server.as_deref(), Some("p.test:1"));
        assert!(config.browser.has(LaunchSwitch::DarkMode));
        assert_eq!(config.session.mode, Some(DriverMode::Cdp));
        assert_eq!(
            config.session.webdriver_url(),
            "http://hub.test:4445/wd/hub"
        );
        assert_eq!(config.cdp_target.as_deref(), Some("/settings"));
    }

    #[test]
    fn a_config_in_the_old_flat_shape_is_refused_and_not_silently_defaulted() {
        let error = serde_json::from_str::<BrowserConfig>(
            r#"{"webdriver_url": "http://hub.test/wd/hub", "headless": false}"#,
        )
        .expect_err("invalid JSON string should fail")
        .to_string();
        assert!(error.contains("unknown field"), "{error}");
    }

    #[test]

    fn the_debug_text_hides_every_login_and_the_discovery_url() {
        let config = BrowserConfig::builder()
            .proxy("user:PROXYPW@proxy.test:8080")
            .webdriver_url("https://USER:GRIDKEY@hub.test/wd/hub")
            .build()
            .expect("a valid config");
        let text = format!("{config:?}");
        assert!(!text.contains("PROXYPW"), "{text}");
        assert!(!text.contains("GRIDKEY"), "{text}");
        let discovery = BrowserConfig::builder()
            .webdriver_url("http://127.0.0.1:4445/TOKEN123/")
            .cdp_discovery(true)
            .build()
            .expect("a valid config");
        assert!(!format!("{discovery:?}").contains("TOKEN123"));
    }

    #[test]

    fn run_settings_are_set_by_a_builder_and_stay_out_of_config_files() {
        let demo = RunSettings::builder().demo_mode(true).build();
        let config = BrowserConfig::builder()
            .run_settings(demo.clone())
            .build()
            .expect("a valid config");
        assert_eq!(config.run_settings(), &demo);
        assert_eq!(
            BrowserConfig::default().run_settings(),
            &RunSettings::default()
        );
        let text = serde_json::to_string(&config).expect("serialize JSON to string");
        let back: BrowserConfig = serde_json::from_str(&text).expect("parse JSON string");
        assert_eq!(back.run_settings(), &RunSettings::default());
    }

    #[test]
    fn the_remote_timeout_builder_rounds_up_to_whole_seconds() {
        use std::time::Duration;
        let config = BrowserConfig::default();
        assert_eq!(config.session.remote_webdriver_timeout_seconds, None);
        let set = config
            .into_builder()
            .remote_webdriver_timeout(Duration::from_millis(2500))
            .build()
            .expect("a valid config");
        assert_eq!(set.session.remote_webdriver_timeout_seconds, Some(3));
        let exact = BrowserConfig::builder()
            .remote_webdriver_timeout(Duration::from_secs(600))
            .build()
            .expect("a valid config");
        assert_eq!(exact.session.remote_webdriver_timeout_seconds, Some(600));
    }

    #[test]
    fn a_driver_mode_is_read_from_its_name() {
        for (text, mode) in [
            ("webdriver", DriverMode::WebDriver),
            ("CDP", DriverMode::Cdp),
            (" uc ", DriverMode::Uc),
        ] {
            assert_eq!(
                text.parse::<DriverMode>().expect("parse value"),
                mode,
                "{text}"
            );
        }
        assert!("selenium".parse::<DriverMode>().is_err());
        assert_eq!(DriverMode::Cdp.to_string(), "cdp");
    }

    #[test]
    fn reuse_is_off_until_asked_for() {
        let config = BrowserConfig::default();
        assert!(!config.session.reuse);
        assert_eq!(config.session.reuse_class, None);
    }

    #[test]
    fn a_class_session_is_a_reused_session_for_one_class() {
        let config = BrowserConfig::builder()
            .reuse_class_session("Login")
            .build()
            .expect("a valid config");
        assert!(config.session.reuse);
        assert_eq!(
            config.session.reuse_class,
            Some(ReuseClass::Named("Login".to_owned()))
        );
    }

    #[test]
    fn the_module_flag_turns_reuse_on_and_comes_off_alone() {
        let on = BrowserConfig::builder()
            .reuse_module_session(true)
            .build()
            .expect("a valid config");
        assert!(on.session.reuse);
        assert_eq!(on.session.reuse_class, Some(ReuseClass::TestModule));
        let off = on
            .into_builder()
            .reuse_module_session(false)
            .build()
            .expect("a valid config");
        assert!(off.session.reuse, "--rs stays on");
        assert_eq!(off.session.reuse_class, None);
        let named = BrowserConfig::builder()
            .reuse_class_session("Login")
            .reuse_module_session(false)
            .build()
            .expect("a valid config");
        assert_eq!(
            named.session.reuse_class,
            Some(ReuseClass::Named("Login".to_owned())),
            "a named class is not the module flag"
        );
    }

    #[test]
    fn the_reuse_class_round_trips_through_a_config_file() {
        let config = BrowserConfig::builder()
            .reuse_class_session("Login")
            .build()
            .expect("a valid config");
        let text = serde_json::to_string(&config).expect("serialize JSON to string");
        assert!(
            text.contains(r#""reuse_class":{"named":"Login"}"#),
            "{text}"
        );
        let back: BrowserConfig = serde_json::from_str(&text).expect("parse JSON string");
        assert_eq!(back, config);
        let module = BrowserConfig::builder()
            .reuse_module_session(true)
            .build()
            .expect("a valid config");
        let text = serde_json::to_string(&module).expect("serialize JSON to string");
        assert!(text.contains(r#""reuse_class":"test_module""#), "{text}");
    }

    const ALL: [Browser; 13] = [
        Browser::Remote,
        Browser::Chrome,
        Browser::Chromium,
        Browser::Edge,
        Browser::Firefox,
        Browser::Brave,
        Browser::Comet,
        Browser::Opera,
        Browser::Vivaldi,
        Browser::Safari,
        Browser::InternetExplorer,
        Browser::ChromeForTesting,
        Browser::ChromeHeadlessShell,
    ];

    #[test]
    fn every_browser_reads_back_from_its_python_name() {
        for browser in ALL {
            assert_eq!(
                browser.as_str().parse::<Browser>().expect("parse value"),
                browser,
                "{browser:?}"
            );
            assert_eq!(browser.to_string(), browser.as_str());
        }
        // The names Python SeleniumBase takes.
        for (name, browser) in [
            ("brave", Browser::Brave),
            ("comet", Browser::Comet),
            ("opera", Browser::Opera),
            ("vivaldi", Browser::Vivaldi),
            ("safari", Browser::Safari),
            ("ie", Browser::InternetExplorer),
            ("cft", Browser::ChromeForTesting),
            ("chs", Browser::ChromeHeadlessShell),
            ("remote", Browser::Remote),
            ("Internet Explorer", Browser::InternetExplorer),
            (" CHROME ", Browser::Chrome),
        ] {
            assert_eq!(
                name.parse::<Browser>().expect("parse value"),
                browser,
                "{name}"
            );
        }
        assert!("netscape".parse::<Browser>().is_err());
        assert!("".parse::<Browser>().is_err());
    }

    #[test]
    fn only_firefox_safari_ie_and_remote_are_not_chromium_based() {
        let others: Vec<_> = ALL.into_iter().filter(|b| !b.is_chromium_based()).collect();
        assert_eq!(
            others,
            [
                Browser::Remote,
                Browser::Firefox,
                Browser::Safari,
                Browser::InternetExplorer
            ]
        );
    }

    #[test]
    fn the_default_browser_is_chrome() {
        assert_eq!(Browser::default(), Browser::Chrome);
        assert_eq!(BrowserConfig::default().browser.kind, Browser::Chrome);
    }

    #[test]
    fn validate_refuses_a_bad_proxy_before_anything_starts() {
        assert!(BrowserConfig::default().validate().is_ok());
        assert!(
            built(BrowserConfig::builder().proxy("user:pw@h:8080"))
                .validate()
                .is_ok()
        );
        assert!(
            built(BrowserConfig::builder().proxy_pac_url("user:pw@http://h/p.pac"))
                .validate()
                .is_ok()
        );

        let bad_proxy = built(BrowserConfig::builder().proxy("ftp://user:hunter2@h:21"))
            .validate()
            .expect_err("validate should fail")
            .to_string();
        assert!(bad_proxy.contains("is NOT in the expected"), "{bad_proxy}");
        assert!(!bad_proxy.contains("hunter2"), "{bad_proxy}");

        let bad_pac = built(BrowserConfig::builder().proxy_pac_url("http://h/p.js"))
            .validate()
            .expect_err("validate should fail")
            .to_string();
        assert!(
            bad_pac.contains("The proxy PAC URL must end with \".pac\""),
            "{bad_pac}"
        );
    }

    #[test]
    fn firefox_allows_a_proxy_login_for_bidi_auth() {
        let firefox = built(BrowserConfig::builder().browser(Browser::Firefox));
        assert!(
            built(firefox.clone().into_builder().proxy("user:pw@h:8080"))
                .validate()
                .is_ok()
        );
        assert!(
            built(
                firefox
                    .clone()
                    .into_builder()
                    .proxy_pac_url("user:pw@http://h/p.pac")
            )
            .validate()
            .is_ok()
        );
        assert!(
            built(firefox.into_builder().proxy("h:8080"))
                .validate()
                .is_ok()
        );
        for browser in [Browser::Chrome, Browser::Edge, Browser::Brave] {
            let config = built(
                BrowserConfig::builder()
                    .browser(browser)
                    .proxy("user:pw@h:8080"),
            );
            assert!(config.validate().is_ok(), "{browser}");
        }
    }

    #[test]
    fn remote_needs_capabilities_and_a_server() {
        let remote = built(BrowserConfig::builder().browser(Browser::Remote));
        let error = remote
            .clone()
            .validate()
            .expect_err("validate should fail")
            .to_string();
        assert!(
            error.contains("--browser=remote needs --cap-file or --cap-string"),
            "{error}"
        );
        let caps = CapabilityOverrides::from_text(r#"{"browserName":"chrome"}"#)
            .expect("CapabilityOverrides::from_text should succeed");
        let with_caps = built(remote.into_builder().capabilities(caps));
        let error = with_caps
            .clone()
            .validate()
            .expect_err("validate should fail")
            .to_string();
        assert!(
            error.contains("--browser=remote needs a WebDriver server"),
            "{error}"
        );
        let with_server = built(
            with_caps
                .into_builder()
                .webdriver_url("http://hub.example.com:4444/wd/hub"),
        );
        assert!(with_server.validate().is_ok());
    }

    #[test]
    fn a_grid_sets_the_server_and_localhost_keeps_the_local_driver() {
        use crate::base::options::GridProtocol;
        let config = built(BrowserConfig::builder().grid(
            GridProtocol::Https,
            "USER:KEY@hub.example.com",
            443,
        ));
        assert_eq!(
            config.session.webdriver_url(),
            "https://USER:KEY@hub.example.com/wd/hub"
        );
        // The access key stays out of the debug output.
        assert!(!format!("{config:?}").contains("KEY"));
        let local = built(BrowserConfig::builder().grid(GridProtocol::Http, "localhost", 4444));
        assert!(local.is_default_webdriver_url());
        assert!(
            BrowserConfig::builder()
                .grid(GridProtocol::Http, " ", 4444)
                .build()
                .is_err()
        );
    }

    #[test]
    fn a_binary_location_is_the_browser_binary_path() {
        let config = BrowserConfig::builder()
            .binary_location("/opt/chrome/chrome")
            .build()
            .expect("a valid config");
        assert_eq!(
            config.browser.executable_path,
            Some(PathBuf::from("/opt/chrome/chrome"))
        );
    }

    #[test]
    fn the_remote_debugger_may_move_only_when_the_default_port_was_asked_for() {
        let default = BrowserConfig::builder()
            .remote_debug(true)
            .build()
            .expect("a valid config");
        assert!(default.browser.debugging_any_port);
        let named = default
            .into_builder()
            .remote_debug_port(9333)
            .build()
            .expect("a valid config");
        assert!(!named.browser.debugging_any_port);
        assert_eq!(named.browser.debugging_port, Some(9333));
        let off = named
            .into_builder()
            .remote_debug(false)
            .build()
            .expect("a valid config");
        assert_eq!(off.browser.debugging_port, None);
        assert!(!off.browser.debugging_any_port);
    }

    #[test]
    fn a_default_config_writes_no_switches_and_a_set_one_sits_in_its_group() {
        let plain =
            serde_json::to_value(BrowserConfig::default()).expect("serialize to JSON value");
        assert!(plain["browser"].get("switches").is_none(), "{plain}");
        assert!(
            plain["session"].get("page_load_strategy").is_none(),
            "{plain}"
        );

        let config = BrowserConfig::builder()
            .browser(Browser::Brave)
            .block_images(true)
            .page_load_strategy(PageLoadStrategy::Eager)
            .build()
            .expect("a valid config");
        let json = serde_json::to_value(&config).expect("serialize to JSON value");
        assert_eq!(json["browser"]["kind"], "Brave");
        assert_eq!(
            json["browser"]["switches"],
            serde_json::json!({"block-images": true})
        );
        assert_eq!(json["session"]["page_load_strategy"], "eager");
        let back: BrowserConfig = serde_json::from_value(json).expect("deserialize JSON value");
        assert_eq!(back, config);
    }

    #[test]
    fn a_config_written_without_browser_and_session_settings_still_reads() {
        let mut old =
            serde_json::to_value(BrowserConfig::default()).expect("serialize to JSON value");
        old.as_object_mut()
            .expect("JSON value should be a mutable object")
            .remove("browser");
        old.as_object_mut()
            .expect("JSON value should be a mutable object")
            .remove("session");
        let config: BrowserConfig = serde_json::from_value(old).expect("deserialize JSON value");
        assert_eq!(config.browser, default_browser_settings());
        assert_eq!(config.session, SessionSettings::default());
    }

    #[test]
    fn device_metrics_turn_mobile_on() {
        let config = BrowserConfig::builder()
            .device_metrics(DeviceMetrics::new(360, 640, 2.0))
            .build()
            .expect("a valid config");
        assert!(config.browser.mobile);
        assert_eq!(
            config.browser.device_metrics,
            Some(DeviceMetrics::new(360, 640, 2.0))
        );
    }

    #[test]
    fn the_debug_output_hides_a_proxy_password_and_a_server_key() {
        let config = BrowserConfig::builder()
            .proxy("socks5://user:secret@proxy.example:1080")
            .proxy_pac_url("http://pac-user:pac-secret@pac.example/p.pac")
            .webdriver_url("https://USER:ACCESSKEY@hub.example.com/wd/hub")
            .build()
            .expect("a valid config");
        let shown = format!("{config:?}");
        for secret in ["secret", "ACCESSKEY", "pac-user", "USER:"] {
            assert!(!shown.contains(secret), "{secret} is in {shown}");
        }
        assert!(shown.contains("socks5://proxy.example:1080"), "{shown}");
        assert!(shown.contains("https://hub.example.com/wd/hub"), "{shown}");
        // The proxy itself is untouched.
        assert_eq!(
            config.browser.proxy.server.as_deref(),
            Some("socks5://user:secret@proxy.example:1080")
        );
    }

    #[test]
    fn the_switch_builders_turn_their_switches_on_and_off() {
        let on = BrowserConfig::builder()
            .dark_mode(true)
            .guest_mode(true)
            .incognito(true)
            .devtools(true)
            .disable_web_security(true)
            .build()
            .expect("a valid config")
            .into_builder()
            .swiftshader(true)
            .enable_3d_apis(true)
            .maximize(true)
            .no_sandbox(true)
            .disable_gpu(true)
            .build()
            .expect("a valid config");
        for switch in [
            LaunchSwitch::DarkMode,
            LaunchSwitch::Guest,
            LaunchSwitch::Incognito,
            LaunchSwitch::Devtools,
            LaunchSwitch::DisableWebSecurity,
            LaunchSwitch::Swiftshader,
            LaunchSwitch::Enable3dApis,
            LaunchSwitch::Maximize,
            LaunchSwitch::NoSandbox,
            LaunchSwitch::DisableGpu,
        ] {
            assert!(on.browser.has(switch), "{switch:?}");
        }
        let off = on
            .into_builder()
            .dark_mode(false)
            .enable_web_security(true)
            .build()
            .expect("a valid config");
        assert!(!off.browser.has(LaunchSwitch::DarkMode));
        assert!(!off.browser.has(LaunchSwitch::DisableWebSecurity));
        assert!(
            off.into_builder()
                .enable_web_security(false)
                .build()
                .expect("a valid config")
                .browser
                .has(LaunchSwitch::DisableWebSecurity)
        );
    }

    #[test]
    fn headless1_asks_for_a_headless_browser_and_headless2_is_headless() {
        let headed = BrowserConfig::builder()
            .headless(false)
            .build()
            .expect("a valid config");
        let one = headed
            .clone()
            .into_builder()
            .headless1(true)
            .build()
            .expect("a valid config");
        assert!(one.browser.headless && one.browser.has(LaunchSwitch::Headless1));
        let two = headed
            .into_builder()
            .headless2(true)
            .build()
            .expect("a valid config");
        assert!(two.browser.headless && !two.browser.has(LaunchSwitch::Headless1));
    }

    #[test]
    fn chromium_arg_text_adds_arguments_and_features_without_repeating_them() {
        let config = BrowserConfig::builder()
            .chromium_arg("mute-audio,disable-features=Translate")
            .chromium_arg("-ignore-gpu-blocklist,disable-features=Translate")
            .disable_features(["Foo", "Translate"])
            .host_resolver_rules("MAP a.test 127.0.0.1")
            .build()
            .expect("a valid config");
        assert_eq!(
            config.browser.chromium.args,
            ["--mute-audio", "--ignore-gpu-blocklist"]
        );
        assert_eq!(
            config.browser.chromium.disable_features,
            ["Translate", "Foo"]
        );
        assert_eq!(
            config.browser.chromium.host_resolver_rules.as_deref(),
            Some("MAP a.test 127.0.0.1")
        );
    }

    #[test]
    fn xvfb_is_the_default_virtual_display_or_none() {
        let on = BrowserConfig::builder()
            .xvfb(true)
            .build()
            .expect("a valid config");
        assert_eq!(on.browser.virtual_display, Some(VirtualDisplay::default()));
        let off = on
            .into_builder()
            .xvfb(false)
            .build()
            .expect("a valid config");
        assert_eq!(off.browser.virtual_display, None);
    }

    #[test]
    fn esc_end_is_off_until_it_is_asked_for() {
        assert!(!BrowserConfig::default().esc_end());
        let on = BrowserConfig::builder()
            .esc_end(true)
            .build()
            .expect("a valid config");
        assert!(on.esc_end());
        assert!(on.browser.has(LaunchSwitch::EscEnd));
        let off = on
            .into_builder()
            .esc_end(false)
            .build()
            .expect("a valid config");
        assert!(!off.esc_end());
    }

    #[test]
    fn rec_sb_cdp_is_off_until_it_is_asked_for_and_is_written_as_a_switch() {
        assert!(!BrowserConfig::default().recording_sb_cdp());
        let on = BrowserConfig::builder()
            .recording_sb_cdp(true)
            .build()
            .expect("a valid config");
        assert!(on.recording_sb_cdp());
        assert!(!on.esc_end(), "the switches are independent");
        let json = serde_json::to_value(&on).expect("serialize to JSON value");
        assert_eq!(
            json["browser"]["switches"],
            serde_json::json!({"rec-sb-cdp": true})
        );
        let back: BrowserConfig = serde_json::from_value(json).expect("deserialize JSON value");
        assert!(back.recording_sb_cdp());
        let off = on
            .into_builder()
            .recording_sb_cdp(false)
            .build()
            .expect("a valid config");
        assert!(!off.recording_sb_cdp());
    }

    #[test]
    fn recorder_mode_follows_its_switch_and_every_option_that_implies_it() {
        let off = BrowserConfig::default();
        assert!(!off.recorder_mode());
        let recording = off
            .clone()
            .into_builder()
            .recorder_mode(true)
            .build()
            .expect("a valid config");
        assert!(recording.recorder_mode());
        assert!(!recording.rec_print());
        for config in [
            off.clone()
                .into_builder()
                .recording_print(true)
                .build()
                .expect("a valid config"),
            off.clone()
                .into_builder()
                .recording_gherkin(true)
                .build()
                .expect("a valid config"),
            off.clone()
                .into_builder()
                .recording_script(true)
                .build()
                .expect("a valid config"),
            off.clone()
                .into_builder()
                .recording_sb_cdp(true)
                .build()
                .expect("a valid config"),
        ] {
            assert!(config.recorder_mode());
        }
        let on = off
            .into_builder()
            .recording_print(true)
            .recording_gherkin(true)
            .build()
            .expect("a valid config");
        assert!(on.rec_print() && on.rec_gherkin() && !on.rec_script());
        let json = serde_json::to_value(&on).expect("serialize to JSON value");
        assert_eq!(
            json["browser"]["switches"],
            serde_json::json!({"rec-print": true, "rec-gherkin": true})
        );
    }

    #[test]

    fn esc_end_is_written_beside_the_other_switches() {
        let config = BrowserConfig::builder()
            .esc_end(true)
            .build()
            .expect("a valid config");
        let json = serde_json::to_value(&config).expect("serialize to JSON value");
        assert_eq!(
            json["browser"]["switches"],
            serde_json::json!({"esc-end": true})
        );
        let back: BrowserConfig = serde_json::from_value(json).expect("deserialize JSON value");
        assert!(back.esc_end());
    }

    #[test]
    fn the_remote_debugger_has_a_default_port_and_can_be_closed() {
        let on = BrowserConfig::builder()
            .remote_debug(true)
            .build()
            .expect("a valid config");
        assert_eq!(on.browser.debugging_port, Some(9222));
        let off = on
            .into_builder()
            .remote_debug(false)
            .build()
            .expect("a valid config");
        assert_eq!(off.browser.debugging_port, None);
    }

    use crate::base::ad_block_list::AdBlockList;

    #[test]
    fn a_config_gets_the_builtin_list_only_when_it_asks_for_ad_blocking() {
        let off = BrowserConfig::default();
        assert!(off.resolved_ad_block_list().is_none());

        let on = BrowserConfig::builder()
            .ad_block(true)
            .build()
            .expect("a valid config");
        assert_eq!(on.resolved_ad_block_list(), Some(AdBlockList::builtin()));
    }

    #[test]
    fn a_list_of_the_callers_own_replaces_the_builtin_one() {
        let own = AdBlockList::from_hosts(["ads.example.com"])
            .expect("AdBlockList::from_hosts should succeed");
        let on = BrowserConfig::builder()
            .ad_block(true)
            .ad_block_list(own.clone())
            .build()
            .expect("a valid config");
        assert_eq!(on.resolved_ad_block_list(), Some(own.clone()));

        // A list that is set but not asked for blocks nothing.
        let mut off = on.clone();
        off.browser.ad_block = false;
        assert!(off.resolved_ad_block_list().is_none());

        // An empty list of one's own is not the built-in list in disguise.
        let empty = BrowserConfig::builder()
            .ad_block_list(AdBlockList::new())
            .build()
            .expect("a valid config");
        assert_eq!(empty.resolved_ad_block_list(), Some(AdBlockList::new()));
    }

    #[test]
    fn setting_a_list_of_ones_own_turns_ad_blocking_on() {
        let config = BrowserConfig::builder()
            .ad_block_list(
                AdBlockList::from_hosts(["ads.example.com"])
                    .expect("AdBlockList::from_hosts should succeed"),
            )
            .build()
            .expect("a valid config");
        assert!(config.browser.ad_block);
    }
}

mod builder_tests {

    use super::*;
    use crate::base::options::DEFAULT_WEBDRIVER_URL;
    use crate::error::ErrorKind;

    fn config_of(builder: BrowserConfigBuilder) -> BrowserConfig {
        builder.build().expect("a valid config")
    }

    #[test]
    fn a_builder_with_no_setter_builds_the_default_configuration() {
        assert_eq!(
            config_of(BrowserConfig::builder()),
            BrowserConfig::default()
        );
    }

    #[test]
    fn setters_write_into_the_group_that_owns_the_setting() {
        let config = config_of(
            BrowserConfig::builder()
                .proxy("proxy.test:8080")
                .proxy_pac_url("http://pac.test/p.pac")
                .user_agent("Agent/1")
                .locale("fr_FR")
                .start_page("https://example.com/")
                .user_data_dir("/tmp/profile")
                .extension_dir("/ext/a, /ext/b")
                .browser_binary_path("/opt/chrome")
                .mode(DriverMode::Uc)
                .reuse_session(true)
                .webdriver_url("http://hub.test:4444/wd/hub"),
        );
        let browser = &config.browser;
        assert_eq!(browser.proxy.server.as_deref(), Some("proxy.test:8080"));
        assert_eq!(
            browser.proxy.pac_url.as_deref(),
            Some("http://pac.test/p.pac")
        );
        assert_eq!(browser.user_agent.as_deref(), Some("Agent/1"));
        assert_eq!(browser.lang.as_deref(), Some("fr_FR"));
        assert_eq!(browser.url.as_deref(), Some("https://example.com/"));
        assert_eq!(browser.user_data_dir, Some(PathBuf::from("/tmp/profile")));
        assert_eq!(
            browser.extensions,
            [PathBuf::from("/ext/a"), PathBuf::from("/ext/b")]
        );
        assert_eq!(browser.executable_path, Some(PathBuf::from("/opt/chrome")));
        assert_eq!(config.session.mode, Some(DriverMode::Uc));
        assert!(config.session.reuse);
        assert_eq!(
            config.session.webdriver_url.as_deref(),
            Some("http://hub.test:4444/wd/hub")
        );
        assert!(!config.is_default_webdriver_url());
    }

    #[test]
    fn the_switch_setters_turn_their_launch_setting_on_and_off() {
        let on = config_of(
            BrowserConfig::builder()
                .block_images(true)
                .dark_mode(true)
                .incognito(true)
                .esc_end(true)
                .recording_sb_cdp(true),
        );
        for switch in [
            LaunchSwitch::BlockImages,
            LaunchSwitch::DarkMode,
            LaunchSwitch::Incognito,
            LaunchSwitch::EscEnd,
            LaunchSwitch::RecSbCdp,
        ] {
            assert!(on.browser.has(switch), "{switch:?}");
        }
        assert!(on.esc_end());
        assert!(on.recording_sb_cdp());
        let off = config_of(
            on.into_builder()
                .dark_mode(false)
                .switch(LaunchSwitch::EscEnd, false),
        );
        assert!(!off.browser.has(LaunchSwitch::DarkMode));
        assert!(!off.esc_end());
        assert!(
            off.browser.has(LaunchSwitch::BlockImages),
            "the others stay"
        );
    }

    #[test]
    fn a_setter_that_implies_another_setting_sets_it_too() {
        let metrics =
            config_of(BrowserConfig::builder().device_metrics(DeviceMetrics::new(390, 844, 3.0)));
        assert!(metrics.browser.mobile);
        let class = config_of(BrowserConfig::builder().reuse_class_session("Login"));
        assert!(class.session.reuse);
        assert_eq!(
            class.session.reuse_class,
            Some(ReuseClass::Named("Login".to_owned()))
        );
        let listed = config_of(BrowserConfig::builder().ad_block_list(AdBlockList::default()));
        assert!(listed.browser.ad_block);
        let shell = config_of(BrowserConfig::builder().headless(false).headless1(true));
        assert!(shell.browser.headless, "--headless1 is headless");
        assert!(shell.browser.has(LaunchSwitch::Headless1));
    }

    #[test]
    fn the_module_flag_turns_reuse_on_and_comes_off_alone() {
        let on = config_of(BrowserConfig::builder().reuse_module_session(true));
        assert!(on.session.reuse);
        assert_eq!(on.session.reuse_class, Some(ReuseClass::TestModule));
        let off = config_of(on.into_builder().reuse_module_session(false));
        assert!(off.session.reuse, "--rs stays on");
        assert_eq!(off.session.reuse_class, None);
        let named = config_of(
            BrowserConfig::builder()
                .reuse_class_session("Login")
                .reuse_module_session(false),
        );
        assert_eq!(
            named.session.reuse_class,
            Some(ReuseClass::Named("Login".to_owned())),
            "a named class is not the module flag"
        );
    }

    #[test]
    fn chromium_arguments_and_features_are_added_and_kept_once() {
        let config = config_of(
            BrowserConfig::builder()
                .chromium_arg("mute-audio,disable-features=A,B")
                .disable_features(["B", "C"])
                .extra_arg("--lang=fr"),
        );
        assert!(
            config
                .browser
                .chromium
                .args
                .contains(&"--mute-audio".to_owned())
        );
        assert_eq!(
            config.browser.chromium.args.last().map(String::as_str),
            Some("--lang=fr")
        );
        assert_eq!(config.browser.chromium.disable_features, ["A", "B", "C"]);
        let replaced = config_of(config.into_builder().extra_args(["--only"]));
        assert_eq!(replaced.browser.chromium.args, ["--only"]);
    }

    #[test]
    fn the_remote_timeout_rounds_up_to_whole_seconds() {
        use std::time::Duration;
        let set = config_of(
            BrowserConfig::builder().remote_webdriver_timeout(Duration::from_millis(2500)),
        );
        assert_eq!(set.session.remote_webdriver_timeout_seconds, Some(3));
        let exact =
            config_of(BrowserConfig::builder().remote_webdriver_timeout(Duration::from_secs(600)));
        assert_eq!(exact.session.remote_webdriver_timeout_seconds, Some(600));
    }

    #[test]
    fn run_settings_are_set_by_the_builder_and_stay_out_of_config_files() {
        let demo = RunSettings::builder().demo_mode(true).build();
        let config = config_of(BrowserConfig::builder().run_settings(demo.clone()));
        assert_eq!(config.run_settings(), &demo);
        let text = serde_json::to_string(&config).expect("a config is written as JSON");
        let back: BrowserConfig = serde_json::from_str(&text).expect("it reads back");
        assert_eq!(back.run_settings(), &RunSettings::default());
    }

    #[test]
    fn into_builder_gives_back_a_loaded_configuration_unchanged() {
        let from_env = BrowserConfig::from_vars(|name| match name {
            "SB_WEBDRIVER_URL" => Some("http://hub.test:4444/wd/hub".to_owned()),
            "SB_CHROME_BIN" => Some("/opt/chrome".to_owned()),
            "SB_REMOTE_WEBDRIVER_TIMEOUT" => Some("45".to_owned()),
            _ => None,
        })
        .expect("a valid environment");
        assert_eq!(config_of(from_env.clone().into_builder()), from_env);

        let demo = RunSettings::builder().demo_mode(true).build();
        let rich = config_of(
            BrowserConfig::builder()
                .headless(false)
                .proxy("proxy.test:8080")
                .run_settings(demo)
                .cdp_target("/settings"),
        );
        assert_eq!(config_of(rich.clone().into_builder()), rich);

        let from_json: BrowserConfig = serde_json::from_str(
            r#"{"browser": {"kind": "Firefox", "headless": false}, "session": {"mode": "Cdp"}}"#,
        )
        .expect("a config file");
        assert_eq!(config_of(from_json.clone().into_builder()), from_json);
    }

    #[test]
    fn a_setter_on_a_loaded_configuration_changes_only_its_setting() {
        let loaded = BrowserConfig::from_vars(|name| {
            (name == "SB_CHROME_BIN").then(|| "/opt/chrome".to_owned())
        })
        .expect("a valid environment");
        let changed = config_of(loaded.clone().into_builder().mode(DriverMode::Uc));
        assert_eq!(changed.session.mode, Some(DriverMode::Uc));
        assert_eq!(changed.browser, loaded.browser);
        assert_eq!(changed.session.webdriver_url, loaded.session.webdriver_url);
    }

    #[test]
    fn grid_builds_the_selenium_grid_address() {
        let config = config_of(BrowserConfig::builder().grid(
            GridProtocol::Https,
            "USER:KEY@hub.browserstack.com",
            443,
        ));
        assert_eq!(
            config.session.webdriver_url(),
            "https://USER:KEY@hub.browserstack.com/wd/hub"
        );
        let local =
            config_of(BrowserConfig::builder().grid(GridProtocol::Http, " localhost ", 4444));
        assert_eq!(local.session.webdriver_url(), DEFAULT_WEBDRIVER_URL);
        assert!(
            local.is_default_webdriver_url(),
            "localhost leaves it as it is"
        );
    }

    #[test]
    fn build_refuses_a_grid_without_a_server_name_as_with_grid_did() {
        for name in ["", "  "] {
            let error = BrowserConfig::builder()
                .grid(GridProtocol::Http, name, 4444)
                .build()
                .expect_err("an empty Selenium Grid server name");
            assert!(
                matches!(error.kind(), ErrorKind::InvalidConfig { .. }),
                "{error:?}"
            );
            assert!(
                error.to_string().contains("Selenium Grid server name"),
                "{error}"
            );
        }
    }

    #[test]
    fn the_setter_called_last_decides_between_a_grid_and_a_webdriver_url() {
        let url_last = config_of(
            BrowserConfig::builder()
                .grid(GridProtocol::Http, "hub.test", 4444)
                .webdriver_url("http://other.test:4444/wd/hub"),
        );
        assert_eq!(
            url_last.session.webdriver_url(),
            "http://other.test:4444/wd/hub"
        );
        let grid_last = config_of(
            BrowserConfig::builder()
                .webdriver_url("http://other.test:4444/wd/hub")
                .grid(GridProtocol::Http, "hub.test", 4444),
        );
        assert_eq!(
            grid_last.session.webdriver_url(),
            "http://hub.test:4444/wd/hub"
        );
        // A refused grid that a later URL replaces is not an error, as it was not one when the
        // URL was written after `with_grid` returned its error handled.
        let replaced = BrowserConfig::builder()
            .grid(GridProtocol::Http, "", 4444)
            .session_settings(SessionSettings::default())
            .build();
        assert!(replaced.is_ok());
    }

    #[test]
    fn the_debug_text_hides_a_grid_login_and_the_config_secrets() {
        let builder = BrowserConfig::builder()
            .grid(GridProtocol::Http, "USER:GRIDKEY@hub.test", 80)
            .proxy("user:PROXYPW@proxy.test:8080");
        let text = format!("{builder:?}");
        assert!(!text.contains("GRIDKEY"), "{text}");
        assert!(!text.contains("PROXYPW"), "{text}");
    }

    #[test]
    fn a_later_webdriver_url_drops_a_refused_grid() {
        let config = BrowserConfig::builder()
            .grid(GridProtocol::Http, "", 4444)
            .webdriver_url("http://other.test:4444/wd/hub")
            .build()
            .expect("the URL replaces the refused grid");
        assert_eq!(
            config.session.webdriver_url(),
            "http://other.test:4444/wd/hub"
        );
    }

    #[test]
    fn the_last_of_two_grids_decides_the_address() {
        let config = config_of(
            BrowserConfig::builder()
                .grid(GridProtocol::Http, "first.test", 4444)
                .grid(GridProtocol::Http, "second.test", 4444),
        );
        assert_eq!(
            config.session.webdriver_url(),
            "http://second.test:4444/wd/hub"
        );
    }

    #[cfg(feature = "plugins")]
    #[test]
    fn the_first_failing_setter_in_call_order_is_the_error() {
        let grid_first = BrowserConfig::builder()
            .grid(GridProtocol::Http, "", 4444)
            .plugins_named(["no-such-plugin"])
            .build()
            .expect_err("both settings fail");
        assert!(
            matches!(grid_first.kind(), ErrorKind::InvalidConfig { .. }),
            "{grid_first:?}"
        );
        let plugins_first = BrowserConfig::builder()
            .plugins_named(["no-such-plugin"])
            .grid(GridProtocol::Http, "", 4444)
            .build()
            .expect_err("both settings fail");
        assert!(
            matches!(plugins_first.kind(), ErrorKind::Plugin { .. }),
            "{plugins_first:?}"
        );
    }

    #[cfg(feature = "plugins")]
    #[test]
    fn the_debug_text_hides_the_options_of_a_plugin() {
        use crate::base::plugins::PluginSelection;
        let selection = PluginSelection::new()
            .enable("tokened")
            .options("tokened", serde_json::json!({ "token": "PLUGINSECRET" }));
        let builder = BrowserConfig::builder().plugin_selection(&selection);
        let text = format!("{builder:?}");
        assert!(!text.contains("PLUGINSECRET"), "{text}");
        assert!(text.contains("tokened"), "{text}");
    }

    #[cfg(feature = "plugins")]
    #[test]
    fn an_unknown_plugin_name_is_refused_when_the_configuration_is_built() {
        let builder = BrowserConfig::builder().plugins_named(["no-such-plugin"]);
        let error = builder.build().expect_err("an unknown plugin");
        assert!(
            matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "no-such-plugin"),
            "{error:?}"
        );
        assert!(error.to_string().contains("known:"), "{error}");
    }

    #[cfg(feature = "plugin-shield")]
    #[test]
    fn named_plugins_join_the_plugins_of_the_configuration() {
        use crate::base::plugins::PluginSelection;
        use seleniumbase_rs_plugin::{Plugin, PluginSet, async_trait};

        struct Mine;

        #[async_trait]
        impl Plugin for Mine {
            fn name(&self) -> &str {
                "mine"
            }
        }

        let config = config_of(
            BrowserConfig::builder()
                .plugins(PluginSet::new().with(Mine).expect("a plugin set"))
                .plugins_named(["shield"]),
        );
        assert_eq!(config.plugins().names(), ["mine", "shield"]);

        let again = config
            .into_builder()
            .plugin_selection(&PluginSelection::new().enable("shield"))
            .build()
            .expect_err("shield is in the set already");
        assert!(again.to_string().contains("already in the set"), "{again}");

        let replaced = config_of(
            BrowserConfig::builder()
                .plugins_named(["shield"])
                .plugins(PluginSet::new()),
        );
        assert!(
            replaced.plugins().names().is_empty(),
            "plugins() replaces what came before"
        );
    }
}

#[cfg(feature = "webdriver")]
mod stealth_tests {

    use super::*;
    use crate::base::options::{default_mobile_user_agent, mobile_user_agent_for_major};
    use thirtyfour::DesiredCapabilities;

    // -- Launch settings ---------------------------------------------------

    use crate::base::config::DriverMode;
    use crate::base::options::chromium::StealthOptions;
    use crate::base::options::{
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
        options
            .apply_to(&mut caps)
            .expect("apply to should succeed");
        serde_json::to_value(&caps).expect("serialize to JSON value")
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
        let args = options_for(&config).args().expect("args should succeed");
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

        let plain = options_for(&BrowserConfig::default())
            .args()
            .expect("args should succeed");
        assert!(!plain.iter().any(|a| a.starts_with("--window-position=")));
        assert!(plain.contains(&"--window-size=1280,720".to_owned()));
    }

    #[test]
    fn the_proxy_bypass_list_is_one_semicolon_separated_flag() {
        let config = BrowserConfig::builder()
            .proxy("proxy.example:8080")
            .proxy_bypass_list(
                ProxyBypassList::try_new(["*.example.com", "localhost"])
                    .expect("construct instance"),
            )
            .build()
            .expect("a valid config");
        let args = options_for(&config).args().expect("args should succeed");
        assert!(args.contains(&"--proxy-server=proxy.example:8080".to_owned()));
        assert!(
            args.contains(&"--proxy-bypass-list=*.example.com;localhost".to_owned()),
            "{args:?}"
        );

        let none = options_for(&BrowserConfig::default())
            .args()
            .expect("args should succeed");
        assert!(!none.iter().any(|a| a.starts_with("--proxy-bypass-list")));
    }

    #[test]
    fn chrome_is_given_the_proxy_and_the_pac_file_without_their_login() {
        let config = BrowserConfig::builder()
            .proxy("user:hunter2@proxy.example:8080")
            .proxy_pac_url("pac-user:hunter3@http://pac.example/proxy.pac")
            .build()
            .expect("a valid config");
        let args = options_for(&config).args().expect("args should succeed");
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
        let args = options_for(&socks).args().expect("args should succeed");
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

            let error = options_for(&config)
                .args()
                .expect_err("args should fail")
                .to_string();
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
        assert!(
            emulation["userAgent"]
                .as_str()
                .expect("JSON value should be a string")
                .contains("Android")
        );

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
        assert_eq!(emulation["userAgent"], default_mobile_user_agent());

        // An explicit Chromium binary path adapts mobileEmulation.userAgent dynamically.
        let dir = tempfile::tempdir().expect("create temp directory");
        let contents = dir.path().join("Google Chrome.app/Contents");
        std::fs::create_dir_all(contents.join("MacOS")).expect("create directory");
        std::fs::write(
            contents.join("Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>160.0.8200.5</string></dict>",
        )
        .expect("write test file");
        let bin = contents.join("MacOS/Google Chrome");
        std::fs::write(&bin, b"").expect("write test file");
        let dynamic_mobile = BrowserConfig::builder()
            .mobile(true)
            .browser_binary_path(&bin)
            .build()
            .expect("a valid config");
        let dynamic_emulation =
            chrome_options(&options_for(&dynamic_mobile))["mobileEmulation"].clone();
        assert_eq!(
            dynamic_emulation["userAgent"],
            mobile_user_agent_for_major(160)
        );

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
        let args = options_for(&config).args().expect("args should succeed");
        for wanted in [
            "--incognito",
            "--auto-open-devtools-for-tabs",
            "--disable-gpu",
            "--mute-audio",
            "--host-resolver-rules=MAP a.test 127.0.0.1",
        ] {
            assert!(args.contains(&wanted.to_owned()), "{wanted}: {args:?}");
        }
        assert!(
            args.iter().any(|arg| {
                arg.strip_prefix("--enable-features=")
                    .is_some_and(|list| list.split(',').any(|f| f == "WebContentsForceDark"))
            }),
            "WebContentsForceDark missing: {args:?}"
        );
        assert!(
            args.iter().any(|arg| {
                arg.strip_prefix("--disable-features=").is_some_and(|list| {
                    let items: Vec<_> = list.split(',').collect();
                    items.contains(&"Translate") && items.contains(&"Foo")
                })
            }),
            "Translate/Foo missing: {args:?}"
        );
        // The headed window keeps the GPU unless it was switched off.
        let plain = options_for(
            &BrowserConfig::builder()
                .headless(false)
                .build()
                .expect("a valid config"),
        )
        .args()
        .expect("args should succeed");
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
        let args = options_for(&config).args().expect("args should succeed");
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
        .expect("args should succeed");
        assert!(
            headed.contains(&"--start-maximized".to_owned()),
            "{headed:?}"
        );
        assert!(!headed.iter().any(|a| a.starts_with("--window-size=")));

        let headless = options_for(
            &BrowserConfig::builder()
                .headless(true)
                .maximize(true)
                .build()
                .expect("a valid config"),
        )
        .args()
        .expect("args should succeed");
        assert!(!headless.contains(&"--start-maximized".to_owned()));
        assert!(headless.iter().any(|a| a.starts_with("--window-size=")));
    }

    #[test]
    fn chrome_headless_shell_is_always_headless() {
        let shell = BrowserConfig::builder()
            .browser(Browser::ChromeHeadlessShell)
            .headless(false)
            .build()
            .expect("a valid config");
        let args = options_for(&shell).args().expect("args should succeed");
        assert!(args.contains(&"--headless=new".to_owned()), "{args:?}");
    }

    #[test]
    fn the_locale_is_chromes_form_in_the_switch_and_the_preference() {
        let config = BrowserConfig::builder()
            .locale("ar_eg")
            .build()
            .expect("a valid config");
        let options = options_for(&config);
        assert!(
            options
                .args()
                .expect("args should succeed")
                .contains(&"--lang=ar-EG".to_owned())
        );
        assert_eq!(
            chrome_options(&options)["prefs"]["intl.accept_languages"],
            "ar-EG"
        );
        let plain = chrome_options(&options_for(&BrowserConfig::default()));
        assert!(plain.get("prefs").is_none(), "{plain}");
    }

    #[test]
    fn chrome_sync_is_off_unless_it_was_asked_for() {
        let default = options_for(&BrowserConfig::default())
            .args()
            .expect("args should succeed");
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
                .expect("args should succeed")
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
                .expect("args should succeed")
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
                .expect("args should succeed")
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
        let dir = tempfile::tempdir().expect("create temp directory");
        let crx = dir.path().join("mine.crx");
        std::fs::write(&crx, b"crx bytes").expect("write test file");

        let config = BrowserConfig::builder()
            .extension_archive(ExtensionArchive::try_new(&crx).expect("construct instance"))
            .extension_archive(ExtensionArchive::try_new(&crx).expect("construct instance"))
            .build()
            .expect("a valid config");
        let options = chrome_options(&options_for(&config));
        let encoded = base64::engine::general_purpose::STANDARD.encode(b"crx bytes");
        assert_eq!(
            options["extensions"],
            json!([encoded]),
            "added twice, loaded once"
        );
        assert!(
            options["args"]
                .as_array()
                .expect("JSON value should be an array")
                .iter()
                .any(|arg| {
                    arg.as_str()
                        .and_then(|s| s.strip_prefix("--disable-features="))
                        .is_some_and(|list| {
                            list.split(',')
                                .any(|f| f == "DisableLoadExtensionCommandLineSwitch")
                        })
                })
        );

        let bundled = BrowserConfig::builder()
            .disable_csp(true)
            .recorder_extension(true)
            .build()
            .expect("a valid config");
        let extensions = chrome_options(&options_for(&bundled))["extensions"].clone();
        assert_eq!(
            extensions
                .as_array()
                .expect("JSON value should be an array")
                .len(),
            2
        );

        let none = chrome_options(&options_for(&BrowserConfig::default()));
        assert!(none.get("extensions").is_none());
        assert!(
            !none["args"]
                .as_array()
                .expect("JSON value should be an array")
                .iter()
                .any(|a| a
                    .as_str()
                    .expect("JSON value should be a string")
                    .contains("DisableLoadExtension"))
        );
    }

    #[test]
    fn a_missing_extension_file_fails_the_session_before_it_starts() {
        let config = BrowserConfig::builder()
            .extension_archive(
                ExtensionArchive::try_new("/no/such/extension.zip").expect("construct instance"),
            )
            .build()
            .expect("a valid config");
        let error = options_for(&config).args().expect_err("args should fail");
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
        let args = options_for(&config).args().expect("args should succeed");
        let lists: Vec<_> = args
            .iter()
            .filter(|a| a.starts_with("--disable-features="))
            .collect();
        assert_eq!(lists.len(), 1, "{args:?}");
        let items: Vec<_> = lists[0]
            .strip_prefix("--disable-features=")
            .expect("expected prefix should match")
            .split(',')
            .collect();
        assert!(
            items.contains(&"DisableLoadExtensionCommandLineSwitch")
                && items.contains(&"Foo")
                && items.contains(&"Bar"),
            "{items:?}"
        );
        assert_eq!(
            items.iter().filter(|&&f| f == "Foo").count(),
            1,
            "duplicate Foo must be deduplicated: {items:?}"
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
                .expect("args should succeed")
                .contains(&"--remote-debugging-port=9222".to_owned())
        );
        let custom = BrowserConfig::builder()
            .remote_debug_port(9333)
            .build()
            .expect("a valid config");
        assert!(
            options_for(&custom)
                .args()
                .expect("args should succeed")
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
                .expect("args should succeed")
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
        let caps = CapabilityOverrides::from_text(r#"{"name": "x"}"#)
            .expect("CapabilityOverrides::from_text should succeed");
        let config = BrowserConfig::builder()
            .capabilities(caps)
            .build()
            .expect("a valid config");
        assert_eq!(
            options_for(&config).args().expect("args should succeed"),
            options_for(&BrowserConfig::default())
                .args()
                .expect("args should succeed")
        );
    }
}
