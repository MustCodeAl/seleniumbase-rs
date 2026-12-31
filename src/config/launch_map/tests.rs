use super::*;
use crate::base::config::{Browser, DriverMode};
use crate::base::options::{
    DeviceMetrics, LaunchSwitch, PageLoadStrategy, ReuseClass, VirtualDisplay, WindowPosition,
    WindowSize,
};
use crate::base::run_settings::RunSettings;
use crate::config::settings::{FINGERPRINT_ENV, START_PAGE_ENV, SettingsOverrides};
use crate::error::ErrorKind;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The settings the variables `pairs` make, as the environment gives them.
fn env_settings(pairs: &[(&str, &str)]) -> Settings {
    let pairs: Vec<(&str, String)> = pairs
        .iter()
        .map(|(name, value)| (*name, (*value).to_owned()))
        .collect();
    let mut settings = Settings::default();
    settings
        .apply_options(&pairs)
        .expect("apply options should succeed");
    settings
}

fn args_of(settings: &Settings) -> Vec<String> {
    settings
        .to_launch_options()
        .expect("to launch options should succeed")
        .browser_args(std::path::Path::new("/tmp/profile"))
}

#[test]
fn the_defaults_add_nothing_to_the_browser_config() {
    let settings = Settings::default();
    let config = settings.to_browser_config();
    assert!(config.browser.switches.is_empty());
    assert!(config.browser.chromium.args.is_empty());
    assert_eq!(config.run_settings(), &RunSettings::default());
    assert_eq!(config.test_data, settings.test.data);
    assert_eq!(config.session.webdriver_url(), "http://localhost:4444");
}

#[test]
fn each_switch_of_the_settings_turns_its_launch_switch_on() {
    let cases: [(&str, LaunchSwitch); 20] = [
        ("SB_BLOCK_IMAGES", LaunchSwitch::BlockImages),
        ("SB_DISABLE_JS", LaunchSwitch::DisableJavaScript),
        ("SB_DISABLE_COOKIES", LaunchSwitch::DisableCookies),
        ("SB_DO_NOT_TRACK", LaunchSwitch::DoNotTrack),
        ("SB_EXTERNAL_PDF", LaunchSwitch::ExternalPdf),
        ("SB_ENABLE_SYNC", LaunchSwitch::EnableSync),
        (
            "SB_ENABLE_POPUP_BLOCKING",
            LaunchSwitch::EnablePopupBlocking,
        ),
        ("SB_DISABLE_CSP", LaunchSwitch::DisableCsp),
        ("SB_USE_AUTO_EXT", LaunchSwitch::AutomationExtension),
        ("SB_PROXY_DRIVER", LaunchSwitch::ProxyForDriverDownload),
        ("SB_DARK_MODE", LaunchSwitch::DarkMode),
        ("SB_INCOGNITO", LaunchSwitch::Incognito),
        ("SB_GUEST_MODE", LaunchSwitch::Guest),
        ("SB_DEVTOOLS", LaunchSwitch::Devtools),
        ("SB_DISABLE_WS", LaunchSwitch::DisableWebSecurity),
        ("SB_SWIFTSHADER", LaunchSwitch::Swiftshader),
        ("SB_ENABLE_3D_APIS", LaunchSwitch::Enable3dApis),
        ("SB_MAXIMIZE", LaunchSwitch::Maximize),
        ("SB_NO_SANDBOX", LaunchSwitch::NoSandbox),
        ("SB_DISABLE_GPU", LaunchSwitch::DisableGpu),
    ];
    for (variable, switch) in cases {
        let config = env_settings(&[(variable, "true")]).to_browser_config();
        assert!(config.browser.has(switch), "{switch:?}");
        assert_eq!(config.browser.switches.len(), 1, "{switch:?}");
    }
}

#[test]
fn headless1_makes_the_session_headless_too() {
    let config = env_settings(&[("SB_HEADLESS1", "true")]).to_browser_config();
    assert!(config.browser.headless);
    assert!(config.browser.has(LaunchSwitch::Headless1));
}

#[test]
fn chromium_text_options_reach_the_arguments() {
    let settings = env_settings(&[
        (
            "SB_CHROMIUM_ARG",
            "--mute-audio, lang=fr, disable-features=Foo",
        ),
        ("SB_DISABLE_FEATURES", "Bar, Baz,"),
        ("SB_HOST_RESOLVER_RULES", "MAP example.test 127.0.0.1"),
    ]);
    let config = settings.to_browser_config();
    assert_eq!(config.browser.chromium.args, ["--mute-audio", "--lang=fr"]);
    assert_eq!(
        config.browser.chromium.disable_features,
        ["Foo", "Bar", "Baz"]
    );
    assert_eq!(
        config.browser.chromium.host_resolver_rules.as_deref(),
        Some("MAP example.test 127.0.0.1")
    );
}

#[test]
fn server_port_and_protocol_fill_the_webdriver_url_unless_it_is_given() {
    let mut settings = env_settings(&[("SB_SERVER", "grid.test"), ("SB_PORT", "4445")]);
    assert_eq!(
        settings.to_browser_config().session.webdriver_url(),
        "http://grid.test:4445/wd/hub"
    );
    settings.session.webdriver_url = Some("http://other.test:1".to_owned());
    assert_eq!(
        settings.to_browser_config().session.webdriver_url(),
        "http://other.test:1"
    );
}

#[test]
fn typed_text_options_become_typed_launch_settings() {
    let settings = env_settings(&[
        ("SB_WINDOW_WIDTH", "800"),
        ("SB_WINDOW_HEIGHT", "600"),
        ("SB_WINDOW_SIZE", "1280,720"),
        ("SB_WINDOW_POSITION", "10,20"),
        ("SB_DEVICE_METRICS", "412,732,3"),
        ("SB_PAGE_LOAD_STRATEGY", "eager"),
        ("SB_DRIVER_VERSION", "126"),
        ("SB_PROXY_BYPASS_LIST", "*.example.test;localhost"),
        ("SB_LOCALE", "de"),
        ("SB_LOCALE_CODE", "ar_eg"),
        ("SB_XVFB", "true"),
        ("SB_XVFB_METRICS", "1920,1080"),
        ("SB_REMOTE_DEBUG", "true"),
    ]);
    let config = settings.to_browser_config();
    let launch = &config.browser;
    assert_eq!(launch.window_size, Some(WindowSize::new(1280, 720)));
    assert_eq!(launch.window_position, Some(WindowPosition::new(10, 20)));
    assert_eq!(
        launch.device_metrics,
        Some(DeviceMetrics::new(412, 732, 3.0))
    );
    assert!(config.browser.mobile);
    assert_eq!(
        config.session.page_load_strategy,
        Some(PageLoadStrategy::Eager)
    );
    assert!(config.session.driver_version.is_some());
    assert!(!launch.proxy.bypass_list.is_empty());
    assert_eq!(config.browser.lang.as_deref(), Some("ar-EG"));
    assert_eq!(
        launch.virtual_display,
        Some(VirtualDisplay::new(1920, 1080))
    );
    assert!(launch.debugging_port.is_some());
}

#[test]
fn a_value_that_does_not_parse_is_refused_when_it_is_read() {
    for pair in [
        ("SB_WINDOW_SIZE", "wide"),
        ("SB_WINDOW_POSITION", "here"),
        ("SB_DEVICE_METRICS", "412"),
        ("SB_PAGE_LOAD_STRATEGY", "slow"),
        ("SB_LOCALE_CODE", "english"),
        ("SB_XVFB_METRICS", "big"),
        ("SB_CAP_STRING", "[1]"),
        ("SB_CAP_FILE", "/no/such/caps.json"),
    ] {
        let error = Settings::default()
            .apply_options(&[(pair.0, pair.1.to_owned())])
            .expect_err("apply options should fail")
            .to_string();
        assert!(error.contains(pair.0), "{error}");
    }
    assert!(Settings::default().validate().is_ok());
}

#[test]
fn capabilities_come_from_a_string_over_a_file() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let file = dir.path().join("caps.json");
    std::fs::write(&file, r#"{"name": "from-file", "extra": 1}"#).expect("write test file");
    let settings = env_settings(&[
        ("SB_CAP_FILE", &file.display().to_string()),
        ("SB_CAP_STRING", r#"{"name": "from-text"}"#),
    ]);
    let config = settings.to_browser_config();
    let capabilities = &config.session.capabilities;
    assert_eq!(
        capabilities.get("name"),
        Some(&serde_json::json!("from-text"))
    );
    assert_eq!(capabilities.get("extra"), Some(&serde_json::json!(1)));
}

#[test]
fn run_settings_come_from_the_demo_slow_and_timeout_options() {
    let mut settings = Settings::default();
    settings
        .apply_options(&[
            ("SB_DEMO", "true".to_owned()),
            ("SB_SLOW", "true".to_owned()),
            ("SB_SKIP_JS_WAITS", "true".to_owned()),
            ("SB_VISUAL_BASELINE", "true".to_owned()),
            ("SB_DEMO_SLEEP", "0.5".to_owned()),
            ("SB_MESSAGE_DURATION", "3".to_owned()),
            ("SB_TIMEOUT", "4".to_owned()),
            ("SB_REC_SLEEP", "true".to_owned()),
        ])
        .expect("apply options should succeed");
    let expected = RunSettings::builder()
        .default_timeout(Duration::from_secs(4))
        .demo_mode(true)
        .slow_mode(true)
        .demo_sleep(Duration::from_millis(500))
        .message_duration(Duration::from_secs(3))
        .skip_js_waits(true)
        .record_sleep(true)
        .reset_visual_baseline(true)
        .build();
    assert_eq!(settings.run, expected);
    assert_eq!(settings.to_browser_config().run_settings(), &expected);
}

#[test]
fn the_run_settings_of_the_fixture_come_from_the_settings() {
    let mut settings = Settings::default();
    settings
        .apply_options(&[
            ("SB_HIGHLIGHTS", "3".to_owned()),
            ("SB_INTERVAL", "1.5".to_owned()),
            ("SB_VERIFY_DELAY", "0".to_owned()),
            ("SB_CHECK_JS", "true".to_owned()),
            ("SB_WAIT_FOR_ANGULARJS", "true".to_owned()),
            ("SB_DISABLE_BEFOREUNLOAD", "true".to_owned()),
            ("SB_TIMEOUT_MULTIPLIER", "2".to_owned()),
            ("SB_TIMEOUT", "10".to_owned()),
        ])
        .expect("apply options should succeed");
    let expected = RunSettings::builder()
        .default_timeout(Duration::from_secs(10))
        .highlights(3)
        .interval(Duration::from_millis(1500))
        .verify_delay(Duration::ZERO)
        .check_js(true)
        .wait_for_angularjs(true)
        .disable_beforeunload(true)
        .timeout_multiplier(2.0)
        .build();
    let config = settings.to_browser_config();
    assert_eq!(config.run_settings(), &expected);
    assert_eq!(
        config.run_settings().scale_timeout(Duration::from_secs(10)),
        Duration::from_secs(20)
    );
}

#[test]
fn a_multiplier_below_the_minimum_is_raised_and_a_negative_pause_is_refused() {
    let mut slow = Settings::default();
    slow.apply_options(&[("SB_TIMEOUT_MULTIPLIER", "0.1".to_owned())])
        .expect("apply options should succeed");
    let config = slow.to_browser_config();
    assert_eq!(config.run_settings().timeout_multiplier(), Some(0.5));
    let wrong = Settings::default().apply_options(&[("SB_INTERVAL", "-1".to_owned())]);
    assert!(wrong.is_err());
}

#[test]
fn an_array_item_of_chromium_arg_keeps_its_commas() {
    let rules = "--host-resolver-rules=MAP a 1.2.3.4,EXCLUDE b";
    let mut settings = Settings::default();
    crate::config::text::add_chromium_items(
        &mut settings.browser,
        &[rules.to_owned(), "disable-features=Foo".to_owned()],
    );
    let args = args_of(&settings);
    assert!(args.iter().any(|arg| arg == rules), "{args:?}");
    assert!(
        args.iter().any(|arg| {
            arg.strip_prefix("--disable-features=").is_some_and(|list| {
                let items: Vec<_> = list.split(',').collect();
                items.contains(&"Translate") && items.contains(&"Foo")
            })
        }),
        "{args:?}"
    );
}

#[test]
fn test_data_reaches_the_launch_settings() {
    let mut settings = Settings::default();
    settings.test.data.env = Some("qa".to_owned());
    settings.test.data.var1 = Some("x".to_owned());
    let config = settings.to_browser_config();
    assert_eq!(config.test_data.env(), "qa");
    assert_eq!(config.test_data.var1.as_deref(), Some("x"));
}

#[test]
fn the_cdp_options_carry_the_chromium_settings() {
    let settings = env_settings(&[
        ("SB_HEADLESS", "true"),
        ("SB_DARK_MODE", "true"),
        ("SB_SWIFTSHADER", "true"),
        ("SB_DISABLE_WS", "true"),
        ("SB_HOST_RESOLVER_RULES", "MAP a.test 127.0.0.1"),
        ("SB_DISABLE_FEATURES", "Foo"),
        ("SB_CHROMIUM_ARG", "--mute-audio"),
        ("SB_START_PAGE", "https://example.test/"),
        ("SB_PROXY", "proxy.test:8080"),
        ("SB_USER_AGENT", "tests/1.0"),
        ("SB_LOCALE_CODE", "fr_FR"),
        ("SB_WINDOW_SIZE", "1000,700"),
        ("SB_WINDOW_POSITION", "5,6"),
        ("SB_NO_SANDBOX", "true"),
    ]);
    let options = settings
        .to_launch_options()
        .expect("to launch options should succeed");
    assert!(options.is_headless());
    assert_eq!(options.url(), Some("https://example.test/"));
    assert_eq!(options.user_agent(), Some("tests/1.0"));
    assert_eq!(options.lang(), Some("fr-FR"));
    let args = args_of(&settings);
    for expected in [
        "--disable-web-security",
        "--use-gl=angle",
        "--use-angle=swiftshader-webgl",
        "--host-resolver-rules=MAP a.test 127.0.0.1",
        "--mute-audio",
        "--window-size=1000,700",
        "--window-position=5,6",
        "--no-sandbox",
        "--proxy-server=proxy.test:8080",
    ] {
        assert!(
            args.iter().any(|arg| arg == expected),
            "{expected}: {args:?}"
        );
    }
    let enabled: Vec<_> = args
        .iter()
        .filter(|arg| arg.starts_with("--enable-features="))
        .collect();
    assert_eq!(enabled.len(), 1, "{enabled:?}");
    assert!(
        enabled[0]
            .strip_prefix("--enable-features=")
            .is_some_and(|list| list.split(',').any(|f| f == "WebContentsForceDark")),
        "{enabled:?}"
    );
    let features: Vec<_> = args
        .iter()
        .filter(|arg| arg.starts_with("--disable-features="))
        .collect();
    assert_eq!(features.len(), 1, "{features:?}");
    assert!(
        features[0]
            .strip_prefix("--disable-features=")
            .is_some_and(|list| {
                let items: Vec<_> = list.split(',').collect();
                items.contains(&"Translate") && items.contains(&"Foo")
            }),
        "{features:?}"
    );
    assert_eq!(args.iter().filter(|arg| *arg == "--no-sandbox").count(), 1);
}

#[test]
fn the_cdp_options_carry_the_profile_preferences_of_the_switches() {
    let settings = env_settings(&[("SB_BLOCK_IMAGES", "true"), ("SB_DO_NOT_TRACK", "true")]);
    let options = settings
        .to_launch_options()
        .expect("to launch options should succeed");
    assert_eq!(
        options.prefs["profile.managed_default_content_settings.images"],
        serde_json::json!(2)
    );
    assert_eq!(
        options.prefs["enable_do_not_track"],
        serde_json::json!(true)
    );
}

#[test]
fn a_phone_a_pac_file_a_bypass_list_and_block_images_in_the_settings_reach_the_launch_options() {
    let mut settings = Settings::default();
    settings.browser.mobile = true;
    settings.browser.device_metrics = Some(DeviceMetrics::new(412, 732, 3.0));
    settings.browser.proxy.pac_url = Some("http://pac.example/proxy.pac".to_owned());
    settings.browser.proxy.bypass_list = "*.example.test;localhost".parse().expect("parse value");
    settings.browser.set(LaunchSwitch::BlockImages, true);

    let options = settings
        .to_launch_options()
        .expect("to launch options should succeed");
    // The phone: a mobile user agent.
    assert!(options.user_agent().is_some());
    // The proxy's PAC file and bypass list reach the command line.
    let args = options.browser_args(std::path::Path::new("/tmp/profile"));
    assert!(
        args.iter().any(|arg| arg.starts_with("--proxy-pac-url=")),
        "{args:?}"
    );
    assert!(
        args.iter()
            .any(|arg| arg.starts_with("--proxy-bypass-list=")),
        "{args:?}"
    );
    // The preference of `block_images` is a profile preference, not an argument.
    assert_eq!(
        options.prefs["profile.managed_default_content_settings.images"],
        serde_json::json!(2)
    );
}

#[test]
fn a_browser_the_engine_cannot_start_is_refused_unless_a_program_is_named() {
    let mut firefox = env_settings(&[("SB_BROWSER", "firefox")]);
    let error = firefox
        .to_launch_options()
        .expect_err("to launch options should fail")
        .to_string();
    assert!(error.contains("set chrome_bin to run firefox"), "{error}");
    firefox.browser.executable_path = Some(PathBuf::from("/opt/other/chrome"));
    assert!(firefox.to_launch_options().is_ok());
}

fn settings_file(name: &str, text: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix(&format!("sb-settings-{name}-"))
        .tempdir()
        .expect("create temp directory");
    let file = dir.path().join("run.toml");
    std::fs::write(&file, text).expect("write test file");
    (dir, file)
}

#[test]
fn the_variable_names_the_settings_file_and_the_table_reads_the_new_keys() {
    let (_dir, file) = settings_file(
        "named",
        "dark_mode = true\nwindow_size = \"1000,700\"\n[test]\nenv = \"qa\"\ndebug_on_fail = true\nreruns = 2\n",
    );
    let named = file.display().to_string();
    let check = Settings::check_with(None::<&std::path::Path>, |name| {
        (name == "SB_SETTINGS_FILE").then(|| named.clone())
    });
    assert!(check.problems.is_empty(), "{:?}", check.problems);
    assert_eq!(check.file.as_deref(), Some(file.as_path()));
    let settings = check.settings;
    assert!(settings.browser.has(LaunchSwitch::DarkMode) && settings.test.debug_on_fail);
    assert_eq!(settings.test.data.env(), "qa");
    assert_eq!(settings.test.reruns, 2);
    assert_eq!(
        settings.to_browser_config().browser.window_size,
        Some(WindowSize::new(1000, 700))
    );
}

#[test]
fn a_variable_beats_the_file_and_a_blank_file_name_is_unset() {
    let (_dir, file) = settings_file("precedence", "dark_mode = true\n[test]\nenv = \"qa\"\n");
    let named = file.display().to_string();
    let check = Settings::check_with(None::<&std::path::Path>, |name| match name {
        "SB_SETTINGS_FILE" => Some(named.clone()),
        "SB_DARK_MODE" => Some("false".to_owned()),
        "SB_ENV" => Some("Staging".to_owned()),
        _ => None,
    });
    assert!(check.problems.is_empty(), "{:?}", check.problems);
    assert!(!check.settings.browser.has(LaunchSwitch::DarkMode));
    assert_eq!(check.settings.test.data.env(), "staging");

    let blank =
        Settings::global_file_with(&|name| (name == "SB_SETTINGS_FILE").then(|| "  ".to_owned()));
    assert_ne!(blank, Some(PathBuf::from("  ")));
}

#[test]
fn a_bad_value_in_the_file_is_reported_by_the_check_with_its_key() {
    let (_dir, file) = settings_file("bad", "window_size = \"wide\"\n[test]\nenv = \"nosuch\"\n");
    let named = file.display().to_string();
    let check = Settings::check_with(None::<&std::path::Path>, |name| {
        (name == "SB_SETTINGS_FILE").then(|| named.clone())
    });
    // The value is refused where it is read, naming the key; the file is dropped whole.
    assert!(
        check.problems.iter().any(|problem| {
            problem.source == named && problem.error.to_string().contains("window_size")
        }),
        "{:?}",
        check.problems
    );
}

#[test]
fn the_cdp_engine_refuses_the_browsers_it_cannot_start() {
    let firefox = env_settings(&[("SB_BROWSER", "firefox")]);
    let error = firefox
        .to_launch_options()
        .expect_err("to launch options should fail")
        .to_string();
    assert!(error.contains("set chrome_bin to run firefox"), "{error}");
    let mut with_binary = env_settings(&[("SB_BROWSER", "brave")]);
    with_binary.browser.executable_path = Some(PathBuf::from("/opt/brave/brave"));
    assert!(with_binary.to_launch_options().is_ok());
    let both = env_settings(&[("SB_INCOGNITO", "true"), ("SB_GUEST_MODE", "true")]);
    assert!(both.to_launch_options().is_err());
}

#[test]
fn a_refused_variable_is_named_with_its_flag() {
    let refused = |name: &'static str, value: &str| {
        Settings::default()
            .apply_options(&[(name, value.to_owned())])
            .expect_err("apply options should fail")
            .to_string()
    };

    let error = refused("SB_HEADLESS", "maybe");
    assert!(
        error.contains("SB_HEADLESS (--headless): cannot parse bool: maybe"),
        "{error}"
    );
    // A variable with no flag of its own is named alone.
    let error = refused("SB_TIMEOUT", "soon");
    assert!(error.contains("SB_TIMEOUT: "), "{error}");
    // A name or a mode is checked after the settings are read, and says where it was set.
    let error = refused("SB_BROWSER", "chrom");
    assert!(error.contains("SB_BROWSER"), "{error}");
    let error = refused("SB_MODE", "stealth");
    assert!(error.contains("SB_MODE"), "{error}");
}

#[test]
fn default_settings_are_sensible() {
    let s = Settings::default();
    assert_eq!(s.browser.kind, Browser::Chrome);
    assert!(!s.browser.headless);
    assert_eq!(s.run, RunSettings::default());
    assert!(s.browser.switches.is_empty());
    assert_eq!(s.browser.window_size, None);
    assert!(s.browser.proxy.server.is_none());
}

/// The settings a TOML settings file with the text `text` gives.
fn settings_of(text: &str) -> Settings {
    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(text.as_bytes())
        .expect("write bytes to stream");
    Settings::from_file(file.path()).expect("load from file")
}

fn with_vars(
    pairs: &'static [(&'static str, &'static str)],
) -> Result<Settings, SeleniumBaseError> {
    Settings::apply_overrides(Settings::default(), |name| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    })
}

#[test]
fn the_webdriver_url_and_the_browser_binary_reach_the_browser_config() {
    let defaults = Settings::default().to_browser_config();
    assert_eq!(defaults.session.webdriver_url(), "http://localhost:4444");
    assert_eq!(defaults.browser.executable_path, None);

    let config = with_vars(&[
        ("SB_WEBDRIVER_URL", "http://grid.test:4444"),
        ("SB_CHROME_BIN", "/opt/chrome/chrome"),
    ])
    .expect("with vars should succeed")
    .to_browser_config();
    assert_eq!(config.session.webdriver_url(), "http://grid.test:4444");
    assert_eq!(
        config.browser.executable_path,
        Some(PathBuf::from("/opt/chrome/chrome"))
    );
}

#[test]
fn the_window_size_reaches_the_launch_settings_when_both_sides_are_set() {
    assert_eq!(
        Settings::default().to_browser_config().browser.window_size,
        None
    );
    let config = with_vars(&[("SB_WINDOW_WIDTH", "1280"), ("SB_WINDOW_HEIGHT", "720")])
        .expect("with vars should succeed")
        .to_browser_config();
    assert_eq!(config.browser.window_size, Some(WindowSize::new(1280, 720)));
}

#[test]
fn a_lone_or_empty_window_dimension_is_an_error() {
    assert!(with_vars(&[("SB_WINDOW_WIDTH", "1280")]).is_err());
    assert!(with_vars(&[("SB_WINDOW_WIDTH", "0"), ("SB_WINDOW_HEIGHT", "720")]).is_err());
}

#[test]
fn the_timeout_reaches_the_run_settings() {
    assert_eq!(
        Settings::default()
            .to_browser_config()
            .run_settings()
            .default_timeout(),
        None
    );
    let config = with_vars(&[("SB_TIMEOUT", "5")])
        .expect("with vars should succeed")
        .to_browser_config();
    assert_eq!(
        config.run_settings().default_timeout(),
        Some(Duration::from_secs(5))
    );
}

#[test]
fn a_blank_variable_counts_as_unset() {
    let settings = with_vars(&[
        ("SB_MODE", ""),
        ("SB_BROWSER", "  "),
        ("SB_CHROME_BIN", ""),
        ("SB_WEBDRIVER_URL", ""),
        ("SB_TIMEOUT", ""),
    ])
    .expect("with vars should succeed");
    assert_eq!(settings.session.mode, None);
    assert_eq!(settings.browser.kind, Browser::Chrome);
    assert_eq!(settings.browser.executable_path, None);
    assert_eq!(settings.session.webdriver_url, None);
    assert_eq!(settings.run.default_timeout, None);
}

#[test]
fn an_unknown_browser_or_mode_is_an_error_not_chrome() {
    let browser = with_vars(&[("SB_BROWSER", "chrom")]).expect_err("with vars should fail");
    assert!(browser.to_string().contains("chrom"), "{browser}");
    let mode = with_vars(&[("SB_MODE", "stealth")]).expect_err("with vars should fail");
    assert!(mode.to_string().contains("stealth"), "{mode}");
    assert!(with_vars(&[("SB_BROWSER", "Firefox"), ("SB_MODE", "UC")]).is_ok());

    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(b"browser = \"chrom\"\n")
        .expect("write bytes to stream");
    assert!(Settings::from_file(file.path()).is_err());
}

#[test]
fn remote_webdriver_timeout_defaults_to_unset() {
    // SeleniumBase's REMOTE_WEBDRIVER_TIMEOUT defaults to None, leaving the
    // client's own timeout in place.
    assert!(
        Settings::default()
            .session
            .remote_webdriver_timeout_seconds
            .is_none()
    );
    assert!(
        Settings::default()
            .to_browser_config()
            .session
            .remote_webdriver_timeout_seconds
            .is_none()
    );
}

#[test]
fn remote_webdriver_timeout_reaches_the_browser_config() {
    let mut settings = Settings::default();
    settings.session.remote_webdriver_timeout_seconds = Some(420);
    assert_eq!(
        settings
            .to_browser_config()
            .session
            .remote_webdriver_timeout_seconds,
        Some(420)
    );
}

#[test]
fn remote_webdriver_timeout_round_trips_through_json() {
    let mut tmp = tempfile::NamedTempFile::new().expect("construct instance");
    tmp.write_all(br#"{"remote_webdriver_timeout_seconds":600}"#)
        .expect("write bytes to stream");
    let s = Settings::from_file(tmp.path()).expect("load from file");
    assert_eq!(s.session.remote_webdriver_timeout_seconds, Some(600));
}

#[test]
fn settings_from_file() {
    let mut tmp = tempfile::NamedTempFile::new().expect("construct instance");
    let json = r#"{"browser":"firefox","headless":true,"timeout_seconds":60,"proxy":"http://proxy:8080","window_width":1280,"window_height":720,"user_data_dir":null}"#;
    tmp.write_all(json.as_bytes())
        .expect("write bytes to stream");
    let s = Settings::from_file(tmp.path()).expect("load from file");
    assert_eq!(s.browser.kind, Browser::Firefox);
    assert!(s.browser.headless);
    assert_eq!(s.run.default_timeout, Some(Duration::from_secs(60)));
    assert!(!s.test.debug_on_fail);
    assert_eq!(
        s.browser.proxy.server,
        Some("http://proxy:8080".to_string())
    );
    assert_eq!(s.browser.window_size, Some(WindowSize::new(1280, 720)));
    assert_eq!(s.browser.user_data_dir, None);
}

#[test]
fn settings_from_toml() {
    let mut tmp = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    let toml = r#"
browser = "edge"
headless = true
proxy = "http://proxy:8080"
mode = "uc"
mobile = true
threads = 4
"#;
    tmp.write_all(toml.as_bytes())
        .expect("write bytes to stream");
    let s = Settings::from_file(tmp.path()).expect("load from file");
    assert_eq!(s.browser.kind, Browser::Edge);
    assert!(s.browser.headless);
    assert_eq!(
        s.browser.proxy.server,
        Some("http://proxy:8080".to_string())
    );
    assert_eq!(s.session.mode, Some(DriverMode::Uc));
    assert!(s.browser.mobile);
    assert_eq!(s.test.threads, Some(4));
}

#[test]
fn to_browser_config_maps_fields() {
    let mut s = Settings::default();
    s.browser.kind = Browser::Firefox;
    s.browser.headless = true;
    s.session.mode = Some(DriverMode::Cdp);
    s.browser.mobile = true;
    s.test.threads = Some(2);
    s.browser.proxy.pac_url = Some("http://proxy/proxy.pac".to_string());
    let config = s.to_browser_config();
    assert!(matches!(config.browser.kind, Browser::Firefox));
    assert!(config.browser.headless);
    assert!(matches!(config.session.mode, Some(DriverMode::Cdp)));
    assert!(config.browser.mobile);

    assert_eq!(
        config.browser.proxy.pac_url,
        Some("http://proxy/proxy.pac".to_string())
    );
}

/// A folder holding a fingerprint file, and the path of the file.
fn fingerprint_file() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("create temp directory");
    let path = dir.path().join("fp.json");
    std::fs::write(&path, "{}").expect("write test file");
    (dir, path)
}

fn every_option(fingerprint: &Path) -> SettingsOverrides {
    let pair = |variable: &'static str, value: &str| (variable, value.to_owned());
    SettingsOverrides {
        options: vec![
            pair(FINGERPRINT_ENV, &fingerprint.display().to_string()),
            pair("SB_BROWSER", "firefox"),
            pair("SB_HEADLESS", "true"),
            pair("SB_MODE", "uc"),
            pair("SB_USER_AGENT", "TestAgent/1.0"),
            pair("SB_LOCALE", "fr-FR"),
            pair("SB_AD_BLOCK", "true"),
            pair("SB_PROXY", "proxy.test:8080"),
            pair("SB_PROXY_PAC_URL", "http://proxy.test/proxy.pac"),
            pair("SB_USER_DATA_DIR", "/tmp/profile"),
            pair("SB_EXTENSION_DIR", "/tmp/ext"),
            pair("SB_REUSE_SESSION", "true"),
            pair("SB_REUSE_CLASS_SESSION", "true"),
            pair("SB_MOBILE", "true"),
            pair("SB_THREADS", "4"),
            pair("SB_ESC_END", "true"),
            pair("SB_REC_SB_CDP", "true"),
            pair(START_PAGE_ENV, "https://example.test/"),
        ],
    }
}

#[test]
fn reuse_follows_its_variables_and_reaches_the_browser_config() {
    let off = Settings::default().to_browser_config();
    assert!(!off.session.reuse);
    assert_eq!(off.session.reuse_class, None);

    let run = Settings::apply_overrides(Settings::default(), |name| {
        (name == "SB_REUSE_SESSION").then(|| "true".to_owned())
    })
    .expect("Settings::apply_overrides should succeed")
    .to_browser_config();
    assert!(run.session.reuse);
    assert_eq!(run.session.reuse_class, None, "--rs shares across the run");

    let module = Settings::apply_overrides(Settings::default(), |name| {
        (name == "SB_REUSE_CLASS_SESSION").then(|| "1".to_owned())
    })
    .expect("Settings::apply_overrides should succeed")
    .to_browser_config();
    assert!(module.session.reuse, "--rcs implies --rs, as in Python");
    assert_eq!(module.session.reuse_class, Some(ReuseClass::TestModule));

    let from_file = settings_of("reuse_class_session = true");
    assert_eq!(from_file.session.reuse_class, Some(ReuseClass::TestModule));
    let only = SettingsOverrides {
        options: vec![("SB_REUSE_CLASS_SESSION", "true".to_owned())],
    };
    assert_eq!(only.env(), [("SB_REUSE_CLASS_SESSION", "true".to_owned())]);
}

#[test]
fn overrides_that_are_set_replace_the_settings() {
    let (_dir, file) = fingerprint_file();
    let mut settings = Settings::default();
    every_option(&file)
        .try_apply(&mut settings)
        .expect("try apply should succeed");

    assert_eq!(settings.fingerprint.file.as_deref(), Some(file.as_path()));
    let (browser, session) = (&settings.browser, &settings.session);
    assert_eq!(browser.kind, Browser::Firefox);
    assert!(browser.headless && browser.ad_block && session.reuse && browser.mobile);
    assert_eq!(session.mode, Some(DriverMode::Uc));
    assert_eq!(browser.user_agent.as_deref(), Some("TestAgent/1.0"));
    assert_eq!(browser.lang.as_deref(), Some("fr-FR"));
    assert_eq!(browser.proxy.server.as_deref(), Some("proxy.test:8080"));
    assert_eq!(
        browser.proxy.pac_url.as_deref(),
        Some("http://proxy.test/proxy.pac")
    );
    assert_eq!(
        browser.user_data_dir.as_deref(),
        Some(Path::new("/tmp/profile"))
    );
    assert_eq!(browser.extensions, [PathBuf::from("/tmp/ext")]);
    assert_eq!(settings.test.threads, Some(4));
    assert!(browser.has(LaunchSwitch::EscEnd) && browser.has(LaunchSwitch::RecSbCdp));
    assert_eq!(browser.url.as_deref(), Some("https://example.test/"));
    assert_eq!(session.reuse_class, Some(ReuseClass::TestModule));
}

#[test]
fn the_plugins_table_of_a_toml_file_reaches_the_settings() {
    let settings: Settings = toml::from_str(
        r#"
        [browser]

        headless = true

        [plugins]
        enable = ["shield", "crx"]

        [plugins.shield]
        level = "strict"
        "#,
    )
    .expect("parse serialized payload");

    assert!(settings.browser.headless);
    assert_eq!(settings.plugins.enabled(), ["shield", "crx"]);
    assert_eq!(
        settings
            .plugins
            .options_of("shield")
            .expect("options of should succeed")["level"],
        "strict"
    );
}

#[test]
fn settings_without_plugins_write_no_plugins_key() {
    let text = toml::to_string(&Settings::default()).expect("serialize to string");
    assert!(!text.contains("plugins"), "{text}");
    let json = serde_json::to_string(&Settings::default()).expect("serialize JSON to string");
    assert!(!json.contains("plugins"), "{json}");

    let with: Settings =
        toml::from_str("[plugins]\nenable = [\"shield\"]").expect("parse serialized payload");
    let round_trip: Settings =
        toml::from_str(&toml::to_string(&with).expect("serialize to string"))
            .expect("parse serialized payload");
    assert_eq!(round_trip, with);

    // The options table comes after `enable` and the other keys on the way out.
    let with: Settings = toml::from_str(
        "headless = true\n[plugins]\nenable = [\"shield\"]\n[plugins.shield]\nlevel = \"strict\"\n",
    )
    .expect("parse serialized payload");
    let round_trip: Settings =
        toml::from_str(&toml::to_string(&with).expect("serialize to string"))
            .expect("parse serialized payload");
    assert_eq!(round_trip, with);
    let json_trip: Settings =
        serde_json::from_str(&serde_json::to_string(&with).expect("serialize JSON to string"))
            .expect("parse JSON string");
    assert_eq!(json_trip, with);
}

#[cfg(feature = "plugins")]
#[test]
fn sb_plugins_replaces_the_names_and_keeps_the_options_of_the_file() {
    let from_file: Settings =
        toml::from_str("[plugins]\nenable = [\"crx\"]\n[plugins.shield]\nlevel = \"strict\"\n")
            .expect("parse serialized payload");

    let settings = Settings::apply_overrides(from_file, |name| {
        (name == "SB_PLUGINS").then(|| "shield, block-resources".to_owned())
    })
    .expect("Settings::apply_overrides should succeed");

    assert_eq!(settings.plugins.enabled(), ["shield", "block-resources"]);
    assert!(settings.plugins.options_of("shield").is_some());
}

#[cfg(feature = "plugins")]
#[test]
fn an_sb_plugins_list_drops_the_options_of_the_names_it_no_longer_has() {
    let from_file: Settings =
        toml::from_str("[plugins]\nenable = [\"shield\"]\n[plugins.shield]\nlevel = \"strict\"\n")
            .expect("parse serialized payload");

    let off = Settings::apply_overrides(from_file.clone(), |name| {
        (name == "SB_PLUGINS").then(String::new)
    })
    .expect("Settings::apply_overrides should succeed");
    assert!(off.plugins.is_empty(), "{:?}", off.plugins);

    let other = Settings::apply_overrides(from_file, |name| {
        (name == "SB_PLUGINS").then(|| "crx".to_owned())
    })
    .expect("Settings::apply_overrides should succeed");
    assert_eq!(other.plugins.enabled(), ["crx"]);
    assert!(other.plugins.options_of("shield").is_none());
}

#[cfg(feature = "plugins")]
#[test]
fn an_empty_sb_plugins_turns_the_plugins_of_the_file_off() {
    let from_file: Settings =
        toml::from_str("[plugins]\nenable = [\"shield\"]\n").expect("parse serialized payload");

    let settings = Settings::apply_overrides(from_file.clone(), |name| {
        (name == "SB_PLUGINS").then(String::new)
    })
    .expect("Settings::apply_overrides should succeed");
    assert!(settings.plugins.enabled().is_empty());

    let untouched = Settings::apply_overrides(from_file, |_| None)
        .expect("Settings::apply_overrides should succeed");
    assert_eq!(untouched.plugins.enabled(), ["shield"]);
}

#[test]
fn the_plugin_table_is_read_whatever_the_rest_of_the_file_holds() {
    // Not a valid `Settings` file: `headless` is not a boolean, `browser` is no browser.
    let body = "headless = \"maybe\"\nbrowser = \"nope\"\n[plugins]\nenable = [\"shield\"]\n\
                [plugins.shield]\nlevel = \"strict\"\n";
    let mut toml_file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    toml_file
        .write_all(body.as_bytes())
        .expect("write bytes to stream");
    assert!(
        Settings::from_file(toml_file.path()).is_err(),
        "the file as a whole is wrong"
    );

    let table = Settings::load_plugin_table(Some(toml_file.path()))
        .expect("Settings::load_plugin_table should succeed");
    assert_eq!(table.enabled(), ["shield"]);
    assert_eq!(
        table
            .options_of("shield")
            .expect("options of should succeed")["level"],
        "strict"
    );
    let selection = Settings::plugin_selection_with(Some(toml_file.path()), |_| None)
        .expect("Settings::plugin_selection_with should succeed");
    assert_eq!(selection, table);

    let mut json_file = tempfile::NamedTempFile::with_suffix(".json")
        .expect("NamedTempFile::with_suffix should succeed");
    json_file
        .write_all(br#"{"headless":"maybe","plugins":{"enable":["crx"]}}"#)
        .expect("write bytes to stream");
    let table = Settings::load_plugin_table(Some(json_file.path()))
        .expect("Settings::load_plugin_table should succeed");
    assert_eq!(table.enabled(), ["crx"]);

    // A file that is not TOML at all still cannot be read.
    let mut broken = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    broken
        .write_all(b"[plugins\n")
        .expect("write bytes to stream");
    let error = Settings::load_plugin_table(Some(broken.path()))
        .expect_err("Settings::load_plugin_table should fail");
    assert!(error.to_string().contains("failed to parse"), "{error}");
}

#[test]
fn a_settings_file_without_a_plugins_table_selects_nothing() {
    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(b"headless = true\n")
        .expect("write bytes to stream");
    assert!(
        Settings::load_plugin_table(Some(file.path()))
            .expect("Settings::load_plugin_table should succeed")
            .is_empty()
    );
}

#[test]
fn the_plugin_selection_alone_is_the_file_with_sb_plugins_on_top() {
    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(
        b"headless = true\n[plugins]\nenable = [\"shield\", \"crx\"]\n\
          [plugins.shield]\nlevel = \"strict\"\n",
    )
    .expect("write bytes to stream");

    let from_file = Settings::plugin_selection_with(Some(file.path()), |_| None)
        .expect("Settings::plugin_selection_with should succeed");
    assert_eq!(from_file.enabled(), ["shield", "crx"]);
    assert_eq!(
        from_file
            .options_of("shield")
            .expect("options of should succeed")["level"],
        "strict"
    );

    // The variable replaces the names and drops the options of the others;
    // another variable with a bad value is not read at all.
    let replaced = Settings::plugin_selection_with(Some(file.path()), |name| match name {
        "SB_PLUGINS" => Some("crx".to_owned()),
        "SB_HEADLESS" => Some("maybe".to_owned()),
        _ => None,
    })
    .expect("Settings::plugin_selection_with should succeed");
    assert_eq!(replaced.enabled(), ["crx"]);
    assert!(replaced.options_of("shield").is_none());

    // An empty variable is an answer: no plugin at all.
    let off = Settings::plugin_selection_with(Some(file.path()), |name| {
        (name == "SB_PLUGINS").then(String::new)
    })
    .expect("Settings::plugin_selection_with should succeed");
    assert!(off.is_empty(), "{off:?}");

    // A file that is not there is an error, as it is for `load_from`.
    let error = Settings::plugin_selection_with(Some("no-such-settings.toml"), |_| None)
        .expect_err("Settings::plugin_selection_with should fail");
    assert!(error.to_string().contains("failed to read"), "{error}");
}

#[cfg(not(feature = "plugins"))]
#[test]
fn without_plugin_support_an_empty_sb_plugins_still_overrides_the_file() {
    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(b"[plugins]\nenable = [\"shield\"]\n[plugins.shield]\nlevel = \"strict\"\n")
        .expect("write bytes to stream");

    let settings = Settings::load_with(Some(file.path()), |name| {
        (name == "SB_PLUGINS").then(String::new)
    })
    .expect("Settings::load_with should succeed");
    assert!(settings.plugins.is_empty());

    // Without the override the file's selection stops the load.
    let error = Settings::load_with(Some(file.path()), |_| None)
        .expect_err("Settings::load_with should fail");
    assert!(
        error.to_string().contains("--features plugins-builtin"),
        "{error}"
    );
}

#[cfg(not(feature = "plugins"))]
#[test]
fn without_plugin_support_a_selection_stops_the_load() {
    let hint = "--features plugins-builtin";
    let error = Settings::apply_overrides(Settings::default(), |name| {
        (name == "SB_PLUGINS").then(|| "shield".to_owned())
    })
    .expect_err("Settings::apply_overrides should fail");
    assert!(error.to_string().contains(hint), "{error}");

    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(b"[plugins]\nenable = [\"shield\"]\n")
        .expect("write bytes to stream");
    let error = Settings::from_file(file.path()).expect_err("Settings::from_file should fail");
    assert!(error.to_string().contains(hint), "{error}");

    // Asking for nothing is fine.
    Settings::apply_overrides(Settings::default(), |name| {
        (name == "SB_PLUGINS").then(String::new)
    })
    .expect("Settings::apply_overrides should succeed");
}

fn variables(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    move |name| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    }
}

#[test]
fn check_reports_every_bad_variable_and_keeps_the_good_ones() {
    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(b"locale = \"de-DE\"\n")
        .expect("write bytes to stream");

    let check = Settings::check_with(
        Some(file.path()),
        variables(&[
            ("SB_HEADLESS", "maybe"),
            ("SB_THREADS", "many"),
            ("SB_WINDOW_WIDTH", "wide"),
            ("SB_BROWSER", "chrom"),
            ("SB_MOBILE", "yes"),
        ]),
    );

    // A name that is wrong is refused when it is read, so the browser is a problem of
    // its variable, in the order of the table.
    let sources: Vec<&str> = check.problems.iter().map(|p| p.source.as_str()).collect();
    assert_eq!(
        sources,
        ["SB_BROWSER", "SB_HEADLESS", "SB_WINDOW_WIDTH", "SB_THREADS"]
    );
    assert!(check.problems[0].error.to_string().contains("chrom"));
    assert!(check.problems[1].error.to_string().contains("maybe"));
    assert!(
        check.problems[3]
            .error
            .to_string()
            .starts_with("invalid configuration: SB_THREADS:")
    );
    // The good variables and the file are kept.
    assert!(check.settings.browser.mobile);
    assert_eq!(check.settings.browser.lang.as_deref(), Some("de-DE"));
    assert_eq!(check.file.as_deref(), Some(file.path()));
}

#[test]
fn check_finds_nothing_in_good_settings_and_load_agrees() {
    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(b"browser = \"edge\"\nthreads = 2\n")
        .expect("write bytes to stream");
    let pairs: &'static [(&str, &str)] = &[("SB_HEADLESS", "true"), ("SB_TIMEOUT", "7")];

    let check = Settings::check_with(Some(file.path()), variables(pairs));
    let loaded = Settings::load_with(Some(file.path()), variables(pairs))
        .expect("Settings::load_with should succeed");

    assert!(check.problems.is_empty(), "{:?}", check.problems);
    assert_eq!(check.settings, loaded);
}

#[test]
fn check_names_a_file_that_cannot_be_read_and_still_checks_the_variables() {
    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(b"headless = \"maybe\"\n")
        .expect("write bytes to stream");

    let broken = Settings::check_with(Some(file.path()), variables(&[("SB_THREADS", "x")]));
    let missing = Settings::check_with(Some("no-such-settings.toml"), variables(&[]));

    let sources: Vec<&str> = broken.problems.iter().map(|p| p.source.as_str()).collect();
    assert_eq!(
        sources,
        [file.path().display().to_string().as_str(), "SB_THREADS"]
    );
    assert!(
        broken.problems[0]
            .error
            .to_string()
            .contains("failed to parse TOML settings")
    );
    assert_eq!(missing.problems.len(), 1);
    assert!(
        missing.problems[0]
            .error
            .to_string()
            .contains("failed to read")
    );
}

#[test]
fn the_first_problem_check_reports_is_the_error_load_returns() {
    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(b"browser = \"firefox\"\n")
        .expect("write bytes to stream");
    for pairs in [
        &[("SB_HEADLESS", "maybe"), ("SB_THREADS", "x")][..],
        &[("SB_BROWSER", "chrom")][..],
        &[("SB_WINDOW_WIDTH", "800")][..],
    ] {
        let pairs: &'static [(&str, &str)] = Box::leak(pairs.to_vec().into_boxed_slice());
        let check = Settings::check_with(Some(file.path()), variables(pairs));
        let error = Settings::load_with(Some(file.path()), variables(pairs))
            .expect_err("Settings::load_with should fail");
        assert_eq!(
            check.problems[0].error.to_string(),
            error.to_string(),
            "{pairs:?}"
        );
    }
}

/// The settings of a TOML settings file with the text `file` and the variables `vars` over
/// it, read by `load` and by `check`, which must agree.
fn layered(file: &str, vars: &'static [(&'static str, &'static str)]) -> Settings {
    let mut tmp = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    tmp.write_all(file.as_bytes())
        .expect("write bytes to stream");
    let check = Settings::check_with(Some(tmp.path()), variables(vars));
    assert!(check.problems.is_empty(), "{:?}", check.problems);
    let loaded = Settings::load_with(Some(tmp.path()), variables(vars))
        .expect("Settings::load_with should succeed");
    assert_eq!(check.settings, loaded);
    loaded
}

#[test]
fn the_display_and_its_size_come_from_whichever_source_gives_each() {
    use crate::base::options::VirtualDisplay;
    let big = Some(VirtualDisplay::new(1920, 1080));
    let display = |file: &str, vars| layered(file, vars).browser.virtual_display;
    // The switch in the file and the size in a variable, and the other way round.
    assert_eq!(
        display("xvfb = true", &[("SB_XVFB_METRICS", "1920,1080")]),
        big
    );
    assert_eq!(
        display("xvfb_metrics = \"1920,1080\"", &[("SB_XVFB", "true")]),
        big
    );
    // A size with no switch opens no display.
    assert_eq!(display("xvfb_metrics = \"1920,1080\"", &[]), None);
    assert_eq!(display("", &[("SB_XVFB_METRICS", "1920,1080")]), None);
    // A higher source that repeats the switch leaves the size of a lower one, and one that
    // turns the switch off closes the display.
    let both = "xvfb = true\nxvfb_metrics = \"1920,1080\"\n";
    assert_eq!(display(both, &[("SB_XVFB", "true")]), big);
    assert_eq!(display(both, &[("SB_XVFB", "false")]), None);
    // The size of the higher source wins.
    assert_eq!(
        display(both, &[("SB_XVFB_METRICS", "800,600")]),
        Some(VirtualDisplay::new(800, 600))
    );
}

#[test]
fn the_event_capture_is_worked_out_from_both_variables_of_all_the_sources() {
    use crate::base::options::CdpEventCapture::{Always, Off, UndetectedOnly};
    let capture = |file: &str, vars| layered(file, vars).session.cdp_events;
    // `SB_UC_CDP_EVENTS` never lowers the capture of every session, whichever source says so.
    assert_eq!(
        capture("log_cdp_events = true", &[("SB_UC_CDP_EVENTS", "false")]),
        Always
    );
    // Turning the capture of every session off leaves the undetected-only one alone.
    assert_eq!(
        capture("uc_cdp_events = true", &[("SB_LOG_CDP_EVENTS", "false")]),
        UndetectedOnly
    );
    assert_eq!(
        capture("log_cdp_events = true", &[("SB_LOG_CDP_EVENTS", "false")]),
        Off
    );
    assert_eq!(
        capture("uc_cdp_events = true", &[("SB_LOG_CDP_EVENTS", "true")]),
        Always
    );
    assert_eq!(
        capture(
            "log_cdp_events = true\nuc_cdp_events = true\n",
            &[("SB_LOG_CDP_EVENTS", "false")]
        ),
        UndetectedOnly
    );
}

#[test]
fn the_chromium_features_follow_the_variable_that_names_them() {
    let chromium = |file: &str, vars| layered(file, vars).browser.chromium;
    // A list of switches replaces the lower one's, and the features named in it with it.
    let over = chromium(
        "chromium_arg = \"--a,disable-features=A\"",
        &[("SB_CHROMIUM_ARG", "--y")],
    );
    assert_eq!(over.args, ["--y"]);
    assert!(over.disable_features.is_empty(), "{over:?}");
    // The features of `SB_DISABLE_FEATURES` are not the switches' own.
    let kept = chromium("disable_features = \"X\"", &[("SB_CHROMIUM_ARG", "--y")]);
    assert_eq!(kept.args, ["--y"]);
    assert_eq!(kept.disable_features, ["X"]);
    // The two variables name features together; one variable replaces its own kind.
    let mut both = chromium(
        "chromium_arg = \"disable-features=A\"",
        &[("SB_DISABLE_FEATURES", "B")],
    )
    .disable_features;
    both.sort();
    assert_eq!(both, ["A", "B"]);
    let replaced = chromium("disable_features = \"X\"", &[("SB_DISABLE_FEATURES", "B")]);
    assert_eq!(replaced.disable_features, ["B"]);
}

#[test]
fn the_array_form_of_chromium_arg_of_a_file_is_one_input_like_the_text_of_a_variable() {
    // An item that holds a comma stays whole, and the features its items name join the list.
    let file = "chromium_arg = [\"--a=b,c\", \"disable-features=X\"]\n";
    let chromium = layered(file, &[]).browser.chromium;
    assert_eq!(chromium.args, ["--a=b,c"]);
    assert_eq!(chromium.disable_features, ["X"]);
    // The text of a variable replaces the array of the file, and the features it named.
    let over = layered(file, &[("SB_CHROMIUM_ARG", "--y")])
        .browser
        .chromium;
    assert_eq!(over.args, ["--y"]);
    assert!(over.disable_features.is_empty(), "{over:?}");
}

#[test]

fn a_pair_works_out_the_display_and_the_events_over_the_settings_it_is_laid_on() {
    use crate::base::options::{CdpEventCapture, VirtualDisplay};
    let pair = |variable: &'static str, value: &str| (variable, value.to_owned());
    let mut settings = Settings::default();
    settings.browser.virtual_display = Some(VirtualDisplay::default());
    settings
        .apply_options(&[pair("SB_XVFB_METRICS", "1920,1080")])
        .expect("apply options should succeed");
    let big = Some(VirtualDisplay::new(1920, 1080));
    assert_eq!(settings.browser.virtual_display, big);
    // The switch again does not forget the size the settings already hold.
    settings
        .apply_options(&[pair("SB_XVFB", "true")])
        .expect("apply options should succeed");
    assert_eq!(settings.browser.virtual_display, big);
    settings.session.cdp_events = CdpEventCapture::Always;
    settings
        .apply_options(&[pair("SB_UC_CDP_EVENTS", "false")])
        .expect("apply options should succeed");
    assert_eq!(settings.session.cdp_events, CdpEventCapture::Always);
}

#[test]
fn a_pair_for_sb_plugins_names_the_plugins_as_the_variable_does() {
    let mut settings = Settings::default();
    settings.plugins.set_enabled_from_list("first,second");
    settings
        .apply_options(&[("SB_PLUGINS", "shield".to_owned())])
        .expect("apply options should succeed");
    assert_eq!(settings.plugins.enabled(), ["shield"]);
    // An empty value is an answer: no plugin at all.
    settings
        .apply_options(&[("SB_PLUGINS", String::new())])
        .expect("apply options should succeed");
    assert!(settings.plugins.enabled().is_empty());
}

#[test]
fn load_meets_the_problems_of_the_file_and_of_the_variables_in_the_order_check_lists_them() {
    // The refused value of the file is at a later row than the refused variable.
    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(b"window_width = \"wide\"\n")
        .expect("write bytes to stream");
    let pairs: &'static [(&str, &str)] = &[("SB_HEADLESS", "maybe")];
    let check = Settings::check_with(Some(file.path()), variables(pairs));
    let error = Settings::load_with(Some(file.path()), variables(pairs))
        .expect_err("Settings::load_with should fail");
    assert_eq!(check.problems.len(), 2, "{:?}", check.problems);
    assert_eq!(check.problems[0].source, "SB_HEADLESS");
    assert_eq!(check.problems[0].error.to_string(), error.to_string());
}

#[test]
fn a_lone_window_side_of_the_file_is_completed_by_a_variable() {
    let size = layered("window_width = 800\n", &[("SB_WINDOW_HEIGHT", "600")])
        .browser
        .window_size;
    assert_eq!(size, Some(WindowSize::new(800, 600)));
    // With nothing to complete it, it is refused by both.
    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(b"window_width = 800\n")
        .expect("write bytes to stream");
    let check = Settings::check_with(Some(file.path()), variables(&[]));
    let error = Settings::load_with(Some(file.path()), variables(&[]))
        .expect_err("Settings::load_with should fail");
    assert_eq!(check.problems[0].error.to_string(), error.to_string());
}

#[test]
fn laying_no_option_over_loaded_settings_changes_nothing() {
    let mut settings = settings_of(
        r#"
        browser = "firefox"
        headless = true
        proxy = "proxy.test:8080"
        proxy_bypass_list = "a.test,b.test"
        window_size = "800,600"
        window_position = "10,20"
        device_metrics = "360,640,2"
        locale = "fr-FR"
        user_agent = "agent"
        extension_dir = "/a,/b"
        chromium_arg = "--mute-audio,disable-features=Foo"
        disable_features = "Bar"
        host_resolver_rules = "MAP a.test 127.0.0.1"
        xvfb = true
        xvfb_metrics = "1920,1080"
        remote_debug = true
        dark_mode = true
        block_images = true
        mode = "cdp"
        server = "hub.test"
        port = 4445
        protocol = "https"
        page_load_strategy = "eager"
        cap_string = '{"acceptInsecureCerts": true}'
        firefox_arg = "-private"
        log_cdp_events = true
        reuse_class_session = true
        crumbs = true
        threads = 3
        timeout_seconds = 12
        demo = true

        [report]
        dashboard = true
        dash_title = "Title"
        "#,
    );
    settings.plugins.set_enabled_from_list("shield");
    settings.test.data.account = Some("account".to_owned());
    let before = settings.clone();
    settings
        .apply_options(&[])
        .expect("apply options should succeed");
    assert_eq!(settings, before);
}

#[test]
fn a_refused_value_of_a_table_is_not_repeated_in_the_error() {
    // The value may be a secret: the error names the file and the key and leaves it out,
    // as it does for a flat key.
    for (file, key) in [
        ("[run]\ndemo_mode = \"hunter2\"\n", "demo_mode"),
        ("[test]\nthreads = \"hunter2\"\n", "threads"),
        ("[report]\ndashboard = \"hunter2\"\n", "dashboard"),
    ] {
        let mut tmp = tempfile::NamedTempFile::with_suffix(".toml")
            .expect("NamedTempFile::with_suffix should succeed");
        tmp.write_all(file.as_bytes())
            .expect("write bytes to stream");
        let error = Settings::from_file(tmp.path())
            .expect_err("Settings::from_file should fail")
            .to_string();
        assert!(error.contains(key), "{error}");
        assert!(!error.contains("hunter2"), "{error}");
        let check = Settings::check_with(Some(tmp.path()), variables(&[]));
        assert_eq!(check.problems.len(), 1, "{:?}", check.problems);
        let error = check.problems[0].error.to_string();
        assert!(error.contains(key), "{error}");
        assert!(!error.contains("hunter2"), "{error}");
    }
}

#[test]

fn a_driver_mode_that_was_asked_for_is_told_from_none_even_when_it_is_webdriver() {
    // `sbrs` gives a command its own mode only when none was asked for, so asking for
    // WebDriver must not read as asking for nothing.
    assert_eq!(Settings::default().session.mode, None);
    assert_eq!(
        with_vars(&[("SB_MODE", "  ")])
            .expect("with vars should succeed")
            .session
            .mode,
        None
    );
    assert_eq!(
        with_vars(&[("SB_MODE", "webdriver")])
            .expect("with vars should succeed")
            .session
            .mode,
        Some(DriverMode::WebDriver)
    );
    assert_eq!(
        settings_of("mode = \"webdriver\"").session.mode,
        Some(DriverMode::WebDriver)
    );
    assert_eq!(settings_of("headless = true").session.mode, None);
    let mut settings = Settings::default();
    settings
        .apply_options(&[("SB_MODE", "webdriver".to_owned())])
        .expect("apply options should succeed");
    assert_eq!(settings.session.mode, Some(DriverMode::WebDriver));
    assert_eq!(settings.session.driver_mode(), DriverMode::WebDriver);
    assert_eq!(
        Settings::default().session.driver_mode(),
        DriverMode::WebDriver
    );
}

#[test]
fn rec_sb_cdp_is_off_by_default_and_follows_its_variable_and_key() {
    assert!(!Settings::default().browser.has(LaunchSwitch::RecSbCdp));
    assert!(!Settings::default().to_browser_config().recording_sb_cdp());
    let settings = Settings::apply_overrides(Settings::default(), |name| {
        (name == "SB_REC_SB_CDP").then(|| "yes".to_owned())
    })
    .expect("Settings::apply_overrides should succeed");
    assert!(settings.browser.has(LaunchSwitch::RecSbCdp));
    assert!(settings.to_browser_config().recording_sb_cdp());
    assert!(!settings.to_browser_config().esc_end());
    let from_file = settings_of("rec_sb_cdp = true");
    assert!(from_file.browser.has(LaunchSwitch::RecSbCdp));
    let only = SettingsOverrides {
        options: vec![("SB_REC_SB_CDP", "true".to_owned())],
    };
    assert_eq!(only.env(), [("SB_REC_SB_CDP", "true".to_owned())]);
}

#[test]
fn esc_end_is_off_by_default_and_reaches_the_browser_config() {
    assert!(!Settings::default().browser.has(LaunchSwitch::EscEnd));
    assert!(!Settings::default().to_browser_config().esc_end());
    let mut settings = Settings::default();
    settings.browser.set(LaunchSwitch::EscEnd, true);
    assert!(settings.to_browser_config().esc_end());
}

#[test]
fn the_esc_end_variable_and_the_config_file_key_turn_it_on() {
    for (value, expected) in [("true", true), ("1", true), ("off", false)] {
        let settings = Settings::apply_overrides(Settings::default(), |name| {
            (name == "SB_ESC_END").then(|| value.to_owned())
        })
        .expect("Settings::apply_overrides should succeed");
        assert_eq!(
            settings.browser.has(LaunchSwitch::EscEnd),
            expected,
            "{value}"
        );
    }
    assert!(
        Settings::apply_overrides(Settings::default(), |name| {
            (name == "SB_ESC_END").then(|| "maybe".to_owned())
        })
        .is_err()
    );

    assert!(
        settings_of("esc_end = true")
            .browser
            .has(LaunchSwitch::EscEnd)
    );
    let old: Settings =
        serde_json::from_value(serde_json::json!({"browser": {"kind": Browser::Edge}}))
            .expect("deserialize JSON value");
    assert!(
        !old.browser.has(LaunchSwitch::EscEnd),
        "a file without the key leaves it off"
    );
}

#[test]
fn the_esc_end_override_is_exported_as_its_variable() {
    let only = SettingsOverrides {
        options: vec![("SB_ESC_END", "true".to_owned())],
    };
    assert_eq!(only.env(), [("SB_ESC_END", "true".to_owned())]);
}

#[test]
fn overrides_that_are_not_set_leave_the_settings_alone() {
    let mut before = Settings::default();
    before.browser.kind = Browser::Edge;
    before.browser.headless = true;
    before.browser.proxy.server = Some("from-config:1".to_owned());
    before.test.threads = Some(2);
    let mut after = before.clone();

    SettingsOverrides::default()
        .try_apply(&mut after)
        .expect("try apply should succeed");

    assert_eq!(after, before);
}

#[test]
fn an_explicit_false_beats_a_true_in_the_settings() {
    let mut settings = Settings::default();
    settings.browser.headless = true;
    SettingsOverrides {
        options: vec![("SB_HEADLESS", "false".to_owned())],
    }
    .try_apply(&mut settings)
    .expect("try apply should succeed");
    assert!(!settings.browser.headless);
}

#[test]
fn the_environment_form_means_the_same_as_applying_directly() {
    let (_dir, file) = fingerprint_file();
    let overrides = every_option(&file);
    let vars: std::collections::HashMap<_, _> = overrides.env().into_iter().collect();
    assert_eq!(vars.len(), 18, "one variable per option");

    let via_env = Settings::apply_overrides(Settings::default(), |name| vars.get(name).cloned())
        .expect("Settings::apply_overrides should succeed");
    let mut direct = Settings::default();
    overrides
        .try_apply(&mut direct)
        .expect("try apply should succeed");

    assert_eq!(via_env, direct);
}

#[test]
fn options_that_are_not_set_produce_no_variable() {
    assert!(SettingsOverrides::default().env().is_empty());
    let only_proxy = SettingsOverrides {
        options: vec![("SB_PROXY", "p:1".to_owned())],
    };
    assert_eq!(only_proxy.env(), [("SB_PROXY", "p:1".to_owned())]);
}

#[test]
fn an_override_lookup_that_finds_nothing_changes_nothing() {
    let mut original = Settings::default();
    original.browser.kind = Browser::Edge;
    original.browser.mobile = true;
    let same = Settings::apply_overrides(original.clone(), |_| None)
        .expect("Settings::apply_overrides should succeed");
    assert_eq!(same, original);
}

#[test]
fn a_bad_override_value_is_an_error() {
    let result = Settings::apply_overrides(Settings::default(), |name| {
        (name == "SB_THREADS").then(|| "many".to_owned())
    });
    assert!(result.is_err());
}

#[test]
fn the_settings_file_names_its_fingerprint_in_a_table_and_a_default_writes_none() {
    let from_toml: Settings =
        toml::from_str("headless = true\n[fingerprint]\nfile = \"profiles/real.json\"\n")
            .expect("parse serialized payload");
    let from_json: Settings =
        serde_json::from_str(r#"{"fingerprint": {"file": "profiles/real.json"}}"#)
            .expect("parse JSON string");

    assert_eq!(
        from_toml.fingerprint.file.as_deref(),
        Some(Path::new("profiles/real.json"))
    );
    assert_eq!(from_json.fingerprint, from_toml.fingerprint);
    let round_trip: Settings =
        toml::from_str(&toml::to_string(&from_toml).expect("serialize to string"))
            .expect("parse serialized payload");
    assert_eq!(round_trip, from_toml);
    assert!(
        !toml::to_string(&Settings::default())
            .expect("serialize to string")
            .contains("fingerprint")
    );
    assert!(
        !serde_json::to_string(&Settings::default())
            .expect("serialize JSON to string")
            .contains("fingerprint")
    );
    assert!(Settings::default().fingerprint.is_empty());
}

#[test]
fn a_misspelt_key_of_the_fingerprint_table_is_an_error() {
    let result = toml::from_str::<Settings>("[fingerprint]\nfle = \"x.json\"\n");

    assert!(result.is_err());
}

#[test]
fn the_fingerprint_variable_beats_the_table_of_the_file() {
    let (dir, from_variable) = fingerprint_file();
    let from_table = dir.path().join("table.json");
    std::fs::write(&from_table, "{}").expect("write test file");
    let file: Settings = toml::from_str(&format!(
        "[fingerprint]\nfile = '{}'\n",
        from_table.display()
    ))
    .expect("parse serialized payload");
    let variable = from_variable.display().to_string();

    let untouched = Settings::apply_overrides(file.clone(), |_| None)
        .expect("Settings::apply_overrides should succeed");
    let replaced = Settings::apply_overrides(file, |name| {
        (name == FINGERPRINT_ENV).then(|| variable.clone())
    })
    .expect("Settings::apply_overrides should succeed");

    assert_eq!(
        untouched.fingerprint.file.as_deref(),
        Some(from_table.as_path())
    );
    assert_eq!(
        replaced.fingerprint.file.as_deref(),
        Some(from_variable.as_path())
    );
}

#[test]
fn the_command_line_beats_the_variable_and_the_table() {
    let (dir, from_flag) = fingerprint_file();
    let from_variable = dir.path().join("variable.json");
    std::fs::write(&from_variable, "{}").expect("write test file");
    let variable = from_variable.display().to_string();
    let mut settings = Settings::apply_overrides(Settings::default(), |name| {
        (name == FINGERPRINT_ENV).then(|| variable.clone())
    })
    .expect("Settings::apply_overrides should succeed");
    assert_eq!(
        settings.fingerprint.file.as_deref(),
        Some(from_variable.as_path())
    );

    SettingsOverrides {
        options: vec![(FINGERPRINT_ENV, from_flag.display().to_string())],
    }
    .try_apply(&mut settings)
    .expect("try apply should succeed");

    assert_eq!(
        settings.fingerprint.file.as_deref(),
        Some(from_flag.as_path())
    );
}

#[test]
fn a_fingerprint_file_that_cannot_be_used_stops_the_settings_from_loading() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let missing = dir.path().join("missing.json").display().to_string();
    let garbage = dir.path().join("garbage.json");
    fs::write(&garbage, "{ not valid json").expect("write test file");
    let garbage = garbage.display().to_string();

    let not_there = Settings::apply_overrides(Settings::default(), |name| {
        (name == FINGERPRINT_ENV).then(|| missing.clone())
    })
    .expect_err("Settings::apply_overrides should fail");
    let not_a_fingerprint = Settings::apply_overrides(Settings::default(), |name| {
        (name == FINGERPRINT_ENV).then(|| garbage.clone())
    })
    .expect_err("Settings::apply_overrides should fail");

    assert!(
        matches!(not_there.kind(), ErrorKind::InvalidConfig(_)),
        "{not_there:?}"
    );
    assert!(
        not_there.to_string().contains("missing.json"),
        "{not_there}"
    );
    assert!(
        not_a_fingerprint.to_string().contains("garbage.json"),
        "{not_a_fingerprint}"
    );
    assert_eq!(not_there.exit_code(), 2);
}

#[test]
fn a_settings_file_with_a_wrong_fingerprint_path_does_not_load() {
    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(b"[fingerprint]\nfile = \"/no/such/fingerprint.json\"\n")
        .expect("write bytes to stream");

    let error = Settings::from_file(file.path()).expect_err("Settings::from_file should fail");

    assert!(error.to_string().contains("fingerprint.json"), "{error}");
}

#[test]
fn a_blank_fingerprint_variable_counts_as_unset() {
    let settings = with_vars(&[("SB_FINGERPRINT", "   ")]).expect("with vars should succeed");

    assert!(settings.fingerprint.is_empty());
}

#[test]
fn the_override_is_exported_as_its_variable() {
    let only = SettingsOverrides {
        options: vec![(FINGERPRINT_ENV, "profiles/real.json".to_owned())],
    };

    assert_eq!(
        only.env(),
        [("SB_FINGERPRINT", "profiles/real.json".to_owned())]
    );
}

#[test]
fn the_fingerprint_file_a_command_presents_comes_from_the_flag_then_the_variable_then_the_table() {
    // Not a valid `Settings` file: `headless` is not a boolean. Only the table is read.
    let body = "headless = \"maybe\"\n[fingerprint]\nfile = \"from-table.json\"\n";
    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(body.as_bytes())
        .expect("write bytes to stream");
    let variable = |name: &str| (name == FINGERPRINT_ENV).then(|| "from-variable.json".to_owned());
    let flag = Path::new("from-flag.json");

    let resolved = |flag, var: &dyn Fn(&str) -> Option<String>| {
        Settings::fingerprint_file_with(Some(file.path()), flag, var)
            .expect("Settings::fingerprint_file_with should succeed")
    };

    assert_eq!(resolved(Some(flag), &variable).as_deref(), Some(flag));
    assert_eq!(
        resolved(None, &variable).as_deref(),
        Some(Path::new("from-variable.json"))
    );
    assert_eq!(
        resolved(None, &|_| None).as_deref(),
        Some(Path::new("from-table.json"))
    );
    assert_eq!(
        resolved(None, &|_| Some("  ".to_owned())).as_deref(),
        Some(Path::new("from-table.json"))
    );
    // Nothing is named anywhere.
    let mut empty = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    empty
        .write_all(b"headless = true\n")
        .expect("write bytes to stream");
    assert!(
        Settings::fingerprint_file_with(Some(empty.path()), None, |_| None)
            .expect("Settings::fingerprint_file_with should succeed")
            .is_none()
    );
    // A settings file that is not there is an error, as it is for the plugins.
    let error = Settings::fingerprint_file_with(Some("no-such-settings.toml"), None, |_| None)
        .expect_err("Settings::fingerprint_file_with should fail");
    assert!(error.to_string().contains("failed to read"), "{error}");
}

#[test]
fn parse_bool_values() {
    assert!(crate::config::text::parse_bool("true").expect("text::parse_bool should succeed"));
    assert!(crate::config::text::parse_bool("YES").expect("text::parse_bool should succeed"));
    assert!(crate::config::text::parse_bool("1").expect("text::parse_bool should succeed"));
    assert!(!crate::config::text::parse_bool("false").expect("text::parse_bool should succeed"));
    assert!(!crate::config::text::parse_bool("OFF").expect("text::parse_bool should succeed"));
    assert!(crate::config::text::parse_bool("not-a-bool").is_err());
}

#[test]
fn the_start_page_comes_from_the_variable_the_file_or_the_command_line() {
    // Nothing names a page: a browser opens none.
    assert_eq!(Settings::default().browser.url, None);
    assert_eq!(Settings::default().to_browser_config().browser.url, None);

    // The variable, a blank one counting as unset.
    let from_variable =
        with_vars(&[("SB_START_PAGE", "https://start.test/")]).expect("with vars should succeed");
    assert_eq!(
        from_variable.browser.url.as_deref(),
        Some("https://start.test/")
    );
    assert_eq!(
        from_variable.to_browser_config().browser.url.as_deref(),
        Some("https://start.test/")
    );
    assert_eq!(
        with_vars(&[("SB_START_PAGE", "  ")])
            .expect("with vars should succeed")
            .browser
            .url,
        None
    );

    // The `start_page` key of the settings file, and the variable over it.
    let from_file = settings_of("start_page = \"https://file.test/\"");
    assert_eq!(from_file.browser.url.as_deref(), Some("https://file.test/"));
    let both = Settings::apply_overrides(from_file, |name| {
        (name == START_PAGE_ENV).then(|| "https://start.test/".to_owned())
    })
    .expect("Settings::apply_overrides should succeed");
    assert_eq!(both.browser.url.as_deref(), Some("https://start.test/"));

    // The command line over both, and on to the tests as the variable.
    let mut settings = both;
    let flag = SettingsOverrides {
        options: vec![(START_PAGE_ENV, "https://flag.test/".to_owned())],
    };
    flag.try_apply(&mut settings)
        .expect("try apply should succeed");
    assert_eq!(settings.browser.url.as_deref(), Some("https://flag.test/"));
    assert_eq!(
        flag.env(),
        [(START_PAGE_ENV, "https://flag.test/".to_owned())]
    );
    // A settings file that does not name one writes none.
    assert!(
        serde_json::to_value(Settings::default()).expect("serialize to JSON value")["browser"]
            .get("url")
            .is_none()
    );
}

#[test]
fn the_variable_of_chromium_arg_is_split_at_commas() {
    let mut settings = Settings::default();
    settings
        .apply_options(&[("SB_CHROMIUM_ARG", "--a, --b".to_owned())])
        .expect("apply options should succeed");
    assert_eq!(settings.browser.chromium.args, ["--a", "--b"]);
}
