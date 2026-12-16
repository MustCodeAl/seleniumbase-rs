//! Mobile emulation, the launch switches and the `BrowserConfig` bridge of the
//! pure CDP engine, against a scripted browser, with no Chrome.
//!
//! The tests read back the protocol commands the mock received and the
//! arguments the options would start Chrome with. Run them with
//! `cargo test --features test-util --test offline sb_cdp_mobile`.

#![cfg(feature = "test-util")]

use std::path::Path;
use std::time::Duration;

use seleniumbase_rs::browser::options::{
    DeviceMetrics, LaunchSwitch, ProxyBypassList, WindowPosition, WindowSize,
    default_mobile_user_agent, mobile_user_agent_for_major,
};
use seleniumbase_rs::sb_cdp::{
    Browser, ColorScheme, LaunchOptions, LaunchOptionsBuilder, MockCtrl,
};
use seleniumbase_rs::{BrowserConfig, Fingerprint, NetworkThrottle, OsType, SeleniumBaseError};
use serde_json::json;

async fn launched(options: LaunchOptions) -> (Browser, MockCtrl) {
    let mock = MockCtrl::new();
    let browser = Browser::launch_mocked(options, &mock).await.unwrap();
    (browser, mock)
}

fn args(builder: LaunchOptionsBuilder) -> Vec<String> {
    builder
        .no_sandbox(false)
        .build()
        .unwrap()
        .browser_args(Path::new("/tmp/profile"))
}

#[test_log::test(tokio::test)]
async fn a_mobile_launch_sets_every_tab_up_as_a_phone() {
    let options = LaunchOptions::builder().mobile(true).build().unwrap();
    let (browser, mock) = launched(options).await;

    let metrics = mock.calls_to("Emulation.setDeviceMetricsOverride");
    assert_eq!(metrics.len(), 1, "{metrics:?}");
    assert_eq!(
        metrics[0].params,
        json!({ "width": 390, "height": 715, "deviceScaleFactor": 3.0, "mobile": true })
    );
    assert_eq!(metrics[0].session_id.as_deref(), Some("S1"));

    let touch = mock.calls_to("Emulation.setTouchEmulationEnabled");
    assert_eq!(touch.len(), 1);
    assert_eq!(
        touch[0].params,
        json!({ "enabled": true, "maxTouchPoints": 5 })
    );

    let agent = mock.calls_to("Emulation.setUserAgentOverride");
    assert_eq!(agent.len(), 1);
    assert_eq!(
        agent[0].params["userAgent"],
        json!(default_mobile_user_agent())
    );
    assert_eq!(agent[0].params["userAgentMetadata"]["mobile"], json!(true));
    assert_eq!(
        agent[0].params["userAgentMetadata"]["platform"],
        json!("Android")
    );

    // A tab opened later is a phone too.
    browser.new_page().await.unwrap();
    assert_eq!(mock.calls_to("Emulation.setDeviceMetricsOverride").len(), 2);
    assert_eq!(mock.calls_to("Emulation.setTouchEmulationEnabled").len(), 2);
}

#[test_log::test(tokio::test)]
async fn chosen_metrics_and_a_chosen_agent_replace_the_defaults() {
    let options = LaunchOptions::builder()
        .device_metrics(DeviceMetrics::new(412, 732, 2.625))
        .user_agent("Agent/1")
        .build()
        .unwrap();
    let (_browser, mock) = launched(options).await;

    let metrics = mock.calls_to("Emulation.setDeviceMetricsOverride");
    assert_eq!(
        metrics[0].params,
        json!({ "width": 412, "height": 732, "deviceScaleFactor": 2.625, "mobile": true })
    );
    let agent = mock.calls_to("Emulation.setUserAgentOverride");
    assert_eq!(agent[0].params["userAgent"], json!("Agent/1"));
}

#[test_log::test(tokio::test)]
async fn a_plain_launch_emulates_no_device() {
    let (_browser, mock) = launched(LaunchOptions::default()).await;

    assert!(mock
        .calls_to("Emulation.setDeviceMetricsOverride")
        .is_empty());
    assert!(mock
        .calls_to("Emulation.setTouchEmulationEnabled")
        .is_empty());
    assert!(mock.calls_to("Page.setBypassCSP").is_empty());
}

#[test]
fn the_phone_agent_is_also_the_browsers_own_agent() {
    let arguments = args(LaunchOptions::builder().mobile(true));
    let expected = default_mobile_user_agent();
    assert!(
        arguments.contains(&format!("--user-agent={expected}")),
        "{arguments:?}"
    );
}

#[test_log::test(tokio::test)]
async fn mobile_launch_dynamically_matches_executable_major_version() {
    let dir = tempfile::tempdir().unwrap();
    let contents = dir.path().join("Google Chrome.app/Contents");
    std::fs::create_dir_all(contents.join("MacOS")).unwrap();
    std::fs::write(
        contents.join("Info.plist"),
        "<dict><key>CFBundleShortVersionString</key><string>160.0.8200.99</string></dict>",
    )
    .unwrap();
    let bin = contents.join("MacOS/Google Chrome");
    std::fs::write(&bin, b"").unwrap();

    let expected = mobile_user_agent_for_major(160);
    let options = LaunchOptions::builder()
        .mobile(true)
        .executable_path(&bin)
        .build()
        .unwrap();
    let cli_args = options.browser_args(Path::new("/tmp/profile"));
    assert!(
        cli_args.contains(&format!("--user-agent={expected}")),
        "{cli_args:?}"
    );
    let (_browser, mock) = launched(options).await;
    let agent = mock.calls_to("Emulation.setUserAgentOverride");
    assert_eq!(agent.len(), 1);
    assert_eq!(agent[0].params["userAgent"], json!(expected));
}

#[test]
fn built_options_hold_the_fingerprint_they_were_given() {
    let fingerprint = Fingerprint::randomized(OsType::Windows, 7);
    let options = LaunchOptions::builder()
        .fingerprint(&fingerprint)
        .build()
        .unwrap();
    assert_eq!(options.fingerprint(), Some(&fingerprint));
    assert_eq!(options.user_agent(), fingerprint.user_agent().as_str());
    assert_eq!(LaunchOptions::default().fingerprint(), None);
}

#[test]
fn mobile_emulation_and_a_fingerprint_are_refused_together() {
    let fingerprint = Fingerprint::randomized(OsType::Windows, 7);
    for builder in [
        LaunchOptions::builder().mobile(true),
        LaunchOptions::builder().device_metrics(DeviceMetrics::default()),
    ] {
        let error = builder.fingerprint(&fingerprint).build().unwrap_err();
        assert!(matches!(error.kind(), ErrorKind::InvalidConfig(message)
            if message.contains("mobile emulation and a fingerprint")),
                    "{error:?}");
    }
    // Either alone is fine.
    LaunchOptions::builder()
        .fingerprint(&fingerprint)
        .build()
        .unwrap();
}

#[test_log::test(tokio::test)]
async fn disable_csp_bypasses_the_policy_in_every_tab() {
    let options = LaunchOptions::builder()
        .switch(LaunchSwitch::DisableCsp, true)
        .build()
        .unwrap();
    let (browser, mock) = launched(options).await;

    let bypass = mock.calls_to("Page.setBypassCSP");
    assert_eq!(bypass.len(), 1);
    assert_eq!(bypass[0].params, json!({ "enabled": true }));
    assert_eq!(bypass[0].session_id.as_deref(), Some("S1"));

    browser.new_page().await.unwrap();
    assert_eq!(mock.calls_to("Page.setBypassCSP").len(), 2);
}

#[test_log::test(tokio::test)]
async fn the_emulation_of_a_tab_can_be_changed_at_run_time() {
    let (browser, mock) = Browser::new_mocked();
    let emulation = browser.default_page().await.unwrap().emulation();

    emulation
        .device_metrics(DeviceMetrics::new(360, 640, 2.0), true)
        .await
        .unwrap();
    emulation.touch(true).await.unwrap();
    emulation.touch(false).await.unwrap();
    emulation.clear_device_metrics().await.unwrap();
    emulation.color_scheme(ColorScheme::Dark).await.unwrap();
    emulation
        .color_scheme(ColorScheme::NoPreference)
        .await
        .unwrap();

    assert_eq!(
        mock.calls_to("Emulation.setDeviceMetricsOverride")[0].params,
        json!({ "width": 360, "height": 640, "deviceScaleFactor": 2.0, "mobile": true })
    );
    let touch: Vec<_> = mock
        .calls_to("Emulation.setTouchEmulationEnabled")
        .into_iter()
        .map(|call| call.params)
        .collect();
    assert_eq!(
        touch,
        [
            json!({ "enabled": true, "maxTouchPoints": 5 }),
            json!({ "enabled": false })
        ]
    );
    assert_eq!(
        mock.calls_to("Emulation.clearDeviceMetricsOverride").len(),
        1
    );
    let media: Vec<_> = mock
        .calls_to("Emulation.setEmulatedMedia")
        .into_iter()
        .map(|call| call.params["features"][0].clone())
        .collect();
    assert_eq!(
        media,
        [
            json!({ "name": "prefers-color-scheme", "value": "dark" }),
            json!({ "name": "prefers-color-scheme", "value": "" })
        ]
    );
}

#[test_log::test(tokio::test)]
async fn a_tab_is_throttled_cut_off_and_put_back_with_one_type() {
    let (browser, mock) = Browser::new_mocked();
    let emulation = browser.default_page().await.unwrap().emulation();

    emulation
        .network_throttle(&NetworkThrottle {
            offline: false,
            latency: Duration::from_millis(400),
            download: Some(200_000),
            upload: Some(94_000),
        })
        .await
        .unwrap();
    emulation
        .network_throttle(&NetworkThrottle::default())
        .await
        .unwrap();
    emulation.offline(true).await.unwrap();

    // Each throttle enables the domain, then emulates, in that order.
    let methods: Vec<_> = mock
        .calls()
        .into_iter()
        .map(|call| call.method)
        .filter(|method| method.starts_with("Network."))
        .collect();
    assert_eq!(
        methods,
        [
            "Network.enable",
            "Network.emulateNetworkConditions",
            "Network.enable",
            "Network.emulateNetworkConditions",
            "Network.enable",
            "Network.emulateNetworkConditions",
        ]
    );
    let emulated: Vec<_> = mock
        .calls_to("Network.emulateNetworkConditions")
        .into_iter()
        .map(|call| call.params)
        .collect();
    assert_eq!(
        emulated,
        [
            json!({
                "offline": false,
                "latency": 400,
                "downloadThroughput": 200_000,
                "uploadThroughput": 94_000,
            }),
            // The default puts the connection back: no latency, no limits.
            json!({
                "offline": false,
                "latency": 0,
                "downloadThroughput": -1,
                "uploadThroughput": -1,
            }),
            // `offline(true)` is a throttle that only cuts the network off.
            json!({
                "offline": true,
                "latency": 0,
                "downloadThroughput": -1,
                "uploadThroughput": -1,
            }),
        ]
    );
}

#[test_log::test(tokio::test)]
async fn a_refused_throttle_is_a_cdp_driver_error() {
    let (browser, mock) = Browser::new_mocked();
    let emulation = browser.default_page().await.unwrap().emulation();
    mock.fail("Network.emulateNetworkConditions", "not allowed here");

    let error = emulation
        .network_throttle(&NetworkThrottle::default())
        .await
        .unwrap_err();

    assert!(matches!(error.kind(), ErrorKind::CdpDriver(message) if message.contains("not allowed here")),
    "{error:?}");
}

#[test]
fn each_switch_gives_the_arguments_the_webdriver_engine_gives() {
    let contains = |builder: LaunchOptionsBuilder, wanted: &[&str]| {
        let arguments = args(builder);
        for want in wanted {
            assert!(
                arguments.iter().any(|arg| arg == want),
                "{want} is missing from {arguments:?}"
            );
        }
    };
    assert!(
        args(LaunchOptions::builder().dark_mode(true))
            .iter()
            .any(|arg| {
                arg.strip_prefix("--enable-features=")
                    .is_some_and(|list| list.split(',').any(|f| f == "WebContentsForceDark"))
            }),
        "WebContentsForceDark is missing from --enable-features"
    );
    contains(
        LaunchOptions::builder().headless(false).devtools(true),
        &["--auto-open-devtools-for-tabs"],
    );
    contains(
        LaunchOptions::builder().disable_web_security(true),
        &[
            "--disable-web-security",
            "--ignore-certificate-errors",
            "--ignore-ssl-errors=yes",
        ],
    );
    contains(
        LaunchOptions::builder().swiftshader(true),
        &["--use-gl=angle", "--use-angle=swiftshader-webgl"],
    );
    contains(
        LaunchOptions::builder().headless(false).maximize(true),
        &["--start-maximized"],
    );
    contains(
        LaunchOptions::builder().switch(LaunchSwitch::DisableGpu, true),
        &["--disable-gpu"],
    );
    contains(
        LaunchOptions::builder().switch(LaunchSwitch::Incognito, true),
        &["--incognito"],
    );
}

#[test]
fn the_lists_of_values_become_one_switch_each() {
    let arguments = args(
        LaunchOptions::builder()
            .disable_features(["A", "B"])
            .disable_features(["B", "C"])
            .enable_features(["X"])
            .host_resolver_rules("MAP a.test 127.0.0.1")
            .host_resolver_rules("MAP b.test 127.0.0.1")
            .arg("--disable-features=D"),
    );
    let one = |name: &str| {
        let found: Vec<_> = arguments
            .iter()
            .filter(|arg| arg.starts_with(&format!("--{name}=")))
            .collect();
        assert_eq!(found.len(), 1, "{name}: {arguments:?}");
        found[0].clone()
    };
    let disabled = one("disable-features");
    let disabled_items: Vec<_> = disabled
        .strip_prefix("--disable-features=")
        .unwrap()
        .split(',')
        .collect();
    for feat in ["Translate", "A", "B", "C", "D"] {
        assert_eq!(
            disabled_items.iter().filter(|&&f| f == feat).count(),
            1,
            "{feat}: {disabled_items:?}"
        );
    }
    let enabled = one("enable-features");
    assert!(
        enabled
            .strip_prefix("--enable-features=")
            .is_some_and(|list| list.split(',').any(|f| f == "X")),
        "{enabled}"
    );
    assert_eq!(
        one("host-resolver-rules"),
        "--host-resolver-rules=MAP a.test 127.0.0.1,MAP b.test 127.0.0.1"
    );
}

#[test]
fn a_bypass_list_and_a_pac_file_reach_chrome_without_a_login() {
    let list = ProxyBypassList::try_new(["*.example.com", "localhost"]).unwrap();
    let arguments = args(
        LaunchOptions::builder()
            .proxy_bypass_list(list.clone())
            .proxy_pac_url("user:secret@http://pac.example/proxy.pac"),
    );
    assert!(arguments.contains(&format!(
        "--proxy-bypass-list={}",
        list.to_chrome_value().unwrap()
    )));
    assert!(arguments.contains(&"--proxy-pac-url=http://pac.example/proxy.pac".to_owned()));
    assert!(
        !arguments.iter().any(|arg| arg.contains("secret")),
        "{arguments:?}"
    );
}

#[test_log::test(tokio::test)]
async fn a_pac_file_that_asks_for_a_login_is_answered_over_the_protocol() {
    let options = LaunchOptions::builder()
        .proxy_pac_url("user:secret@http://pac.example/proxy.pac")
        .build()
        .unwrap();
    assert!(!format!("{options:?}").contains("secret"));
    let (_browser, mock) = launched(options).await;

    let enabled = mock.calls_to("Fetch.enable");
    assert!(!enabled.is_empty(), "no Fetch.enable");
    assert_eq!(enabled[0].params["handleAuthRequests"], json!(true));
}

/// A config that sets every option the pure CDP engine can use.
fn full_config() -> BrowserConfig {
    let mut config = BrowserConfig::builder()
        .headless(false)
        .mobile(true)
        .user_agent("Agent/1")
        .locale("ar_eg")
        .proxy("user:secret@127.0.0.1:8080")
        .start_page("https://example.com/")
        .extra_args(["mute-audio", "--no-pings"])
        .ad_block(true)
        .build()
        .expect("a valid config");
    let launch = &mut config.browser;
    for switch in [
        LaunchSwitch::DarkMode,
        LaunchSwitch::Incognito,
        LaunchSwitch::Devtools,
        LaunchSwitch::DisableWebSecurity,
        LaunchSwitch::Swiftshader,
        LaunchSwitch::Maximize,
        LaunchSwitch::DisableGpu,
        LaunchSwitch::BlockImages,
        LaunchSwitch::EscEnd,
    ] {
        launch.set(switch, true);
    }
    launch.window_size = Some(WindowSize::new(1000, 700));
    launch.window_position = Some(WindowPosition::new(5, 6));
    launch.proxy.bypass_list = ProxyBypassList::try_new(["localhost"]).unwrap();
    launch.chromium.disable_features = vec!["Bar".to_owned()];
    launch.chromium.host_resolver_rules = Some("MAP a.test 127.0.0.1".to_owned());
    config
}

#[test]
fn a_config_with_every_option_gives_this_command_line() {
    let options = LaunchOptions::builder()
        .browser_config(&full_config())
        .no_sandbox(false)
        .build()
        .unwrap();
    let actual = options.browser_args(Path::new("/tmp/profile"));
    for flag in [
        "--remote-debugging-port=0",
        "--user-data-dir=/tmp/profile",
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-search-engine-choice-screen",
        "--disable-blink-features=AutomationControlled",
        "--disable-infobars",
        "--test-type",
        "--password-store=basic",
        "--use-mock-keychain",
        "--incognito",
        "--host-resolver-rules=MAP a.test 127.0.0.1",
        "--proxy-server=127.0.0.1:8080",
        "--proxy-bypass-list=localhost",
        "--user-agent=Agent/1",
        "--lang=ar-EG",
        "--window-position=5,6",
        "--auto-open-devtools-for-tabs",
        "--disable-web-security",
        "--ignore-certificate-errors",
        "--ignore-ssl-errors=yes",
        "--use-gl=angle",
        "--use-angle=swiftshader-webgl",
        "--disable-gpu",
        "--start-maximized",
        "--mute-audio",
        "--no-pings",
        "about:blank",
    ] {
        assert!(
            actual.iter().any(|arg| arg == flag),
            "{flag} missing from {actual:?}"
        );
    }
    assert!(actual.iter().any(|arg| {
        arg.strip_prefix("--disable-features=")
            .is_some_and(|list| list.split(',').any(|f| f == "Translate") && list.split(',').any(|f| f == "Bar"))
    }));
    assert!(actual.iter().any(|arg| {
        arg.strip_prefix("--enable-features=")
            .is_some_and(|list| list.split(',').any(|f| f == "WebContentsForceDark"))
    }));
    assert_eq!(actual.last().map(String::as_str), Some("about:blank"));
    assert!(!options.is_headless());
    assert_eq!(options.url(), Some("https://example.com/"));
    assert_eq!(options.lang(), Some("ar-EG"));
    assert_eq!(options.user_agent(), Some("Agent/1"));
    assert!(options.proxy().is_some_and(|proxy| proxy.has_credentials()));
    assert!(!format!("{options:?}").contains("secret"));
}

#[test_log::test(tokio::test)]
async fn a_config_with_mobile_set_makes_every_tab_a_phone() {
    let mut config = BrowserConfig::builder()
        .mobile(true)
        .build()
        .expect("a valid config");
    config.browser.device_metrics = Some(DeviceMetrics::new(360, 780, 2.0));
    let options = LaunchOptions::builder()
        .browser_config(&config)
        .build()
        .unwrap();
    let (_browser, mock) = launched(options).await;

    assert_eq!(
        mock.calls_to("Emulation.setDeviceMetricsOverride")[0].params,
        json!({ "width": 360, "height": 780, "deviceScaleFactor": 2.0, "mobile": true })
    );
    assert_eq!(
        mock.calls_to("Emulation.setUserAgentOverride")[0].params["userAgent"],
        json!(default_mobile_user_agent())
    );
}

#[test]
fn a_config_with_a_fingerprint_and_mobile_is_refused() {
    let config = BrowserConfig::builder()
        .mobile(true)
        .fingerprint(Fingerprint::randomized(OsType::Linux, 3))
        .build()
        .expect("a valid config");
    let error = LaunchOptions::builder()
        .browser_config(&config)
        .build()
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("mobile emulation and a fingerprint"),
        "{error}"
    );
}

#[test]
fn a_config_proxy_is_checked_as_python_checks_it() {
    for bad in [
        "ftp://proxy.example:21",
        "host:notaport",
        "user:hunter2@:80",
    ] {
        let config = BrowserConfig::builder()
            .proxy(bad)
            .build()
            .expect("a valid config");
        let error = LaunchOptions::builder()
            .browser_config(&config)
            .build()
            .unwrap_err();
        assert!(!error.to_string().contains("hunter2"), "{error}");
    }
    // A SOCKS proxy is written the way Chrome reads it.
    let config = BrowserConfig::builder()
        .proxy("socks5h://10.0.0.1:1080")
        .build()
        .expect("a valid config");
    let arguments = LaunchOptions::builder()
        .browser_config(&config)
        .build()
        .unwrap()
        .browser_args(Path::new("/tmp/profile"));
    assert!(arguments.contains(&"--proxy-server=socks5://10.0.0.1:1080".to_owned()));
}

#[test]
fn a_config_switch_that_is_a_profile_preference_reaches_the_profile() {
    // The preferences are written into the profile before Chrome starts; the
    // real-Chrome test reads them back.
    let mut config = BrowserConfig::default();
    config.browser.set(LaunchSwitch::BlockImages, true);
    let builder = LaunchOptions::builder().browser_config(&config);
    assert!(format!("{builder:?}").contains("BlockImages"));
}
