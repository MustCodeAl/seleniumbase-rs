use crate::error::ErrorKind;
use std::sync::{Arc, Mutex};

use seleniumbase_rs_plugin::{Plugin, PluginSet, Requirements, Result, async_trait};
use serde_json::json;

use super::*;
use crate::base::options::CapabilityOverrides;

fn caps(text: &str) -> CapabilityOverrides {
    CapabilityOverrides::from_text(text).expect("CapabilityOverrides::from_text should succeed")
}

#[test]
fn every_browser_has_a_family_but_internet_explorer() {
    for browser in [
        Browser::Chrome,
        Browser::Chromium,
        Browser::Edge,
        Browser::Brave,
        Browser::Comet,
        Browser::Opera,
        Browser::Vivaldi,
        Browser::ChromeForTesting,
        Browser::ChromeHeadlessShell,
    ] {
        assert_eq!(
            family_of(browser).expect("family of should succeed"),
            BrowserFamily::Chromium,
            "{browser}"
        );
    }
    assert_eq!(
        family_of(Browser::Firefox).expect("family of should succeed"),
        BrowserFamily::Firefox
    );
    assert_eq!(
        family_of(Browser::Safari).expect("family of should succeed"),
        BrowserFamily::Safari
    );
    assert!(matches!(
        family_of(Browser::InternetExplorer).map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::Plugin { .. })
    ));
}

#[test]
fn the_context_names_the_engine_family_window_and_server() {
    let local = BrowserConfig::default();
    assert_eq!(
        launch_context(&local, BrowserFamily::Chromium),
        LaunchContext {
            engine: Engine::WebDriver,
            family: BrowserFamily::Chromium,
            headless: true,
            connecting: false,
        }
    );

    let grid = BrowserConfig::builder()
        .headless(false)
        .webdriver_url("http://grid.example.com:4444/wd/hub")
        .build()
        .expect("a valid config");
    let context = launch_context(&grid, BrowserFamily::Chromium);
    assert!(context.connecting, "a remote server starts the browser");
    assert!(!context.headless);

    // Safari always has a window, whatever the headless setting says.
    let safari = BrowserConfig::builder()
        .browser(Browser::Safari)
        .build()
        .expect("a valid config");
    assert!(!launch_context(&safari, BrowserFamily::Safari).headless);
}

fn chrome() -> BrowserConfig {
    BrowserConfig::builder()
        .extra_args(["--mute-audio"])
        .capabilities(caps(
            r#"{"goog:chromeOptions": {"prefs": {"intl.accept_languages": "de-DE"}}}"#,
        ))
        .extension_dir("/opt/ext/a,/opt/ext/b")
        .proxy("alice:s3cret@proxy.example.com:8080")
        .build()
        .expect("a valid config")
}

#[test]
fn chromium_settings_come_from_the_config_without_the_proxy_password() {
    let settings = settings_of(&chrome(), BrowserFamily::Chromium);

    assert_eq!(settings.args, ["--mute-audio"]);
    assert_eq!(settings.prefs["intl.accept_languages"], "de-DE");
    assert_eq!(
        settings.extensions,
        [PathBuf::from("/opt/ext/a"), PathBuf::from("/opt/ext/b")]
    );
    assert_eq!(settings.proxy.as_deref(), Some("proxy.example.com:8080"));
    assert_eq!(settings.family(), BrowserFamily::Chromium);
    assert!(settings.headless);
}

#[test]
fn settings_left_alone_change_nothing() {
    let firefox = {
        let mut config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .build()
            .expect("a valid config");
        config
            .session
            .firefox
            .add_args("width=800")
            .expect("add args should succeed");
        config
            .session
            .firefox
            .add_preferences("a.b:1,c.d:true")
            .expect("add preferences should succeed");
        config
    };
    for (config, family) in [
        (chrome(), BrowserFamily::Chromium),
        (BrowserConfig::default(), BrowserFamily::Chromium),
        (firefox, BrowserFamily::Firefox),
        (
            BrowserConfig::builder()
                .browser(Browser::Safari)
                .build()
                .expect("a valid config"),
            BrowserFamily::Safari,
        ),
    ] {
        let mut changed = config.clone();
        let settings = settings_of(&config, family);
        assert_eq!(settings.family(), family);
        apply_settings(&mut changed, family, settings).expect("unchanged settings apply cleanly");
        assert_eq!(changed, config, "{family:?}");
        assert_eq!(
            changed.browser.proxy.server, config.browser.proxy.server,
            "the password stays when the plugins keep the proxy"
        );
    }
}

#[test]
fn chromium_settings_a_plugin_changed_reach_the_config() {
    let mut config = chrome();
    let mut settings = settings_of(&config, BrowserFamily::Chromium);
    settings.args.push("--lang=de".to_owned());
    settings
        .prefs
        .insert("webkit.webprefs.default_font_size".to_owned(), json!(22));
    settings.extensions.push(PathBuf::from("/opt/ext/c"));
    settings.proxy = Some("socks5://10.0.0.1:1080".to_owned());
    settings.headless = false;

    apply_settings(&mut config, BrowserFamily::Chromium, settings)
        .expect("apply settings should succeed");

    assert_eq!(config.browser.chromium.args, ["--mute-audio", "--lang=de"]);
    let prefs = &config
        .session
        .capabilities
        .get("goog:chromeOptions")
        .expect("entry should be present")["prefs"];
    assert_eq!(prefs["intl.accept_languages"], "de-DE");
    assert_eq!(prefs["webkit.webprefs.default_font_size"], 22);
    assert_eq!(
        config.browser.extensions,
        ["/opt/ext/a", "/opt/ext/b", "/opt/ext/c"].map(PathBuf::from)
    );
    assert_eq!(
        config.browser.proxy.server.as_deref(),
        Some("socks5://10.0.0.1:1080")
    );
    assert!(!config.browser.headless);
}

#[test]
fn chromium_settings_a_plugin_removed_leave_the_config() {
    let mut config = chrome();
    let mut settings = settings_of(&config, BrowserFamily::Chromium);
    settings.prefs.clear();
    settings.extensions.clear();
    settings.proxy = None;

    apply_settings(&mut config, BrowserFamily::Chromium, settings)
        .expect("apply settings should succeed");

    assert!(
        config
            .session
            .capabilities
            .get("goog:chromeOptions")
            .is_none(),
        "{:?}",
        config.session.capabilities
    );
    assert!(config.browser.extensions.is_empty());
    assert_eq!(config.browser.proxy.server, None);
}

#[test]
fn edge_preferences_go_to_its_own_options() {
    let mut config = BrowserConfig::builder()
        .browser(Browser::Edge)
        .build()
        .expect("a valid config");
    let mut settings = settings_of(&config, BrowserFamily::Chromium);
    settings
        .prefs
        .insert("intl.accept_languages".to_owned(), json!("fr"));

    apply_settings(&mut config, BrowserFamily::Chromium, settings)
        .expect("apply settings should succeed");

    assert_eq!(
        config
            .session
            .capabilities
            .get("ms:edgeOptions")
            .expect("entry should be present")["prefs"]["intl.accept_languages"],
        "fr"
    );
    assert!(
        config
            .session
            .capabilities
            .get("goog:chromeOptions")
            .is_none()
    );
    assert_eq!(
        settings_of(&config, BrowserFamily::Chromium).prefs["intl.accept_languages"],
        "fr",
        "and are read back from there"
    );
}

#[test]
fn an_extension_folder_chrome_cannot_be_given_is_refused() {
    let mut config = BrowserConfig::default();
    let mut settings = settings_of(&config, BrowserFamily::Chromium);
    settings.extensions.push(PathBuf::from("/opt/a,b"));

    let error = apply_settings(&mut config, BrowserFamily::Chromium, settings)
        .expect_err("apply settings should fail");

    assert!(
        matches!(error.kind(), ErrorKind::InvalidConfig(message) if message.contains("/opt/a,b")),
        "{error:?}"
    );
}

#[test]
fn firefox_takes_arguments_and_preferences_as_its_own_options() {
    let mut config = BrowserConfig::builder()
        .browser(Browser::Firefox)
        .build()
        .expect("a valid config");
    config
        .session
        .firefox
        .add_preferences("a.b:1")
        .expect("add preferences should succeed");
    let mut settings = settings_of(&config, BrowserFamily::Firefox);
    assert_eq!(settings.prefs["a.b"], 1);
    settings.args.push("--width=800".to_owned());
    settings
        .prefs
        .insert("intl.accept_languages".to_owned(), json!("de"));
    settings
        .prefs
        .insert("dom.webdriver.enabled".to_owned(), json!(false));

    apply_settings(&mut config, BrowserFamily::Firefox, settings)
        .expect("apply settings should succeed");

    assert_eq!(config.session.firefox.args(), ["--width=800"]);
    let prefs = config.session.firefox.preferences();
    assert_eq!(prefs["a.b"], FirefoxPreference::Int(1));
    assert_eq!(
        prefs["intl.accept_languages"],
        FirefoxPreference::Text("de".to_owned())
    );
    assert_eq!(
        prefs["dom.webdriver.enabled"],
        FirefoxPreference::Bool(false)
    );
}

#[test]
fn a_firefox_preference_that_is_not_a_flag_number_or_text_is_refused() {
    let mut config = BrowserConfig::builder()
        .browser(Browser::Firefox)
        .build()
        .expect("a valid config");
    let mut settings = settings_of(&config, BrowserFamily::Firefox);
    settings
        .prefs
        .insert("layout.css.devPixelsPerPx".to_owned(), json!(1.5));

    let error = apply_settings(&mut config, BrowserFamily::Firefox, settings)
        .expect_err("apply settings should fail");

    assert!(
        matches!(error.kind(), ErrorKind::InvalidConfig(message) if message.contains("layout.css.devPixelsPerPx")),
        "{error:?}"
    );
}

#[test]
fn firefox_takes_unauthenticated_proxy_and_clears_it() {
    let mut config = BrowserConfig::builder()
        .browser(Browser::Firefox)
        .proxy("http://initial.proxy:3128")
        .build()
        .expect("a valid config");
    let mut settings = settings_of(&config, BrowserFamily::Firefox);
    assert_eq!(settings.proxy.as_deref(), Some("http://initial.proxy:3128"));

    settings.proxy = Some("socks5://127.0.0.1:1080".to_owned());
    apply_settings(&mut config, BrowserFamily::Firefox, settings)
        .expect("apply settings should succeed");
    assert_eq!(
        config.browser.proxy.server.as_deref(),
        Some("socks5://127.0.0.1:1080")
    );

    let mut clear = settings_of(&config, BrowserFamily::Firefox);
    clear.proxy = None;
    apply_settings(&mut config, BrowserFamily::Firefox, clear)
        .expect("apply settings should succeed");
    assert_eq!(config.browser.proxy.server, None);
}

#[test]
fn what_firefox_and_safari_cannot_take_at_launch_is_refused() {
    let refused = |browser: Browser, family: BrowserFamily, change: fn(&mut LaunchSettings)| {
        let mut config = BrowserConfig::builder()
            .browser(browser)
            .build()
            .expect("a valid config");
        let mut settings = settings_of(&config, family);
        change(&mut settings);
        let error =
            apply_settings(&mut config, family, settings).expect_err("apply settings should fail");
        assert!(
            matches!(error.kind(), ErrorKind::Plugin { .. }),
            "{error:?}"
        );
        error.to_string()
    };

    let firefox = |change| refused(Browser::Firefox, BrowserFamily::Firefox, change);
    assert!(firefox(|s| s.extensions.push(PathBuf::from("/x"))).contains("install_addon"));
    assert!(firefox(|s| s.proxy = Some("user:cred@proxy:8080".to_owned())).contains("proxy"));

    let safari = |change| refused(Browser::Safari, BrowserFamily::Safari, change);
    assert!(safari(|s| s.args.push("--x".to_owned())).contains("Safari"));
    assert!(
        safari(|s| {
            s.prefs.insert("a".to_owned(), json!(1));
        })
        .contains("Safari")
    );
    assert!(safari(|s| s.headless = true).contains("headless"));
}

/// Records the hooks that ran; adds `--lang=de` and may switch headless.
struct Recorder {
    log: Arc<Mutex<Vec<String>>>,
    requirements: Requirements,
    headful: bool,
}

#[async_trait]
impl Plugin for Recorder {
    fn name(&self) -> &str {
        "recorder"
    }

    fn requirements(&self) -> Requirements {
        self.requirements
    }

    async fn before_launch(&self, launch: &mut LaunchSettings) -> Result<()> {
        self.log
            .lock()
            .expect("acquire mutex lock")
            .push("before_launch".to_owned());
        launch.args.push("--lang=de".to_owned());
        if self.headful {
            launch.headless = false;
        }
        Ok(())
    }
}

fn recorder(requirements: Requirements, headful: bool) -> (PluginSet, Arc<Mutex<Vec<String>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let plugin = Recorder {
        log: Arc::clone(&log),
        requirements,
        headful,
    };
    (
        PluginSet::new()
            .with(plugin)
            .expect("register plugin in PluginSet"),
        log,
    )
}

#[tokio::test]
async fn before_launch_changes_the_config_the_session_starts_with() {
    let (plugins, log) = recorder(Requirements::empty(), true);
    let config = BrowserConfig::builder()
        .plugins(plugins)
        .build()
        .expect("a valid config");

    let config = before_launch(config)
        .await
        .expect("before_launch hook should succeed");

    assert_eq!(*log.lock().expect("acquire mutex lock"), ["before_launch"]);
    assert_eq!(config.browser.chromium.args, ["--lang=de"]);
    assert!(!config.browser.headless);
    assert_eq!(config.plugins().names(), ["recorder"], "the plugins stay");
}

#[tokio::test]
async fn a_refused_plugin_runs_no_hook() {
    let (plugins, log) = recorder(Requirements::HEADFUL, false);
    let config = BrowserConfig::builder()
        .plugins(plugins)
        .build()
        .expect("a valid config");

    let error = before_launch(config)
        .await
        .expect_err("before launch should fail");

    assert!(
        matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "recorder"),
        "{error:?}"
    );
    assert!(log.lock().expect("acquire mutex lock").is_empty());
}

#[tokio::test]
async fn a_remote_server_is_refused_to_a_launch_only_plugin() {
    let (plugins, _) = recorder(Requirements::LAUNCH_ONLY, false);
    let config = BrowserConfig::builder()
        .webdriver_url("http://grid.example.com:4444")
        .plugins(plugins)
        .build()
        .expect("a valid config");

    let error = before_launch(config)
        .await
        .expect_err("before launch should fail");

    assert!(error.to_string().contains("attaches"), "{error}");
}

#[tokio::test]
async fn plugins_and_reuse_session_are_allowed_together() {
    let (plugins, log) = recorder(Requirements::empty(), false);
    let config = BrowserConfig::builder()
        .reuse_session(true)
        .plugins(plugins)
        .build()
        .expect("a valid config");

    let prepared = before_launch(config)
        .await
        .expect("before_launch hook should succeed");

    assert!(prepared.session.reuse);
    assert_eq!(prepared.browser.chromium.args, ["--lang=de"]);
    assert_eq!(prepared.plugins().names(), ["recorder"]);
    assert_eq!(*log.lock().expect("acquire mutex lock"), ["before_launch"]);
}

#[tokio::test]
async fn a_config_without_plugins_is_returned_as_it_is() {
    let config = BrowserConfig::builder()
        .reuse_session(true)
        .browser(Browser::InternetExplorer)
        .build()
        .expect("a valid config");

    assert_eq!(
        before_launch(config.clone())
            .await
            .expect("before_launch hook should succeed"),
        config
    );
}

/// The `--name` switches of `args`, whatever their value.
fn switches<'a>(args: &'a [String], name: &str) -> Vec<&'a str> {
    args.iter()
        .map(String::as_str)
        .filter(|arg| switch_value(arg, name).is_some())
        .collect()
}

/// How many times `--disable-quic`, which has no value, is in `args`.
fn quic_switches(args: &[String]) -> usize {
    args.iter()
        .filter(|arg| arg.as_str() == "--disable-quic")
        .count()
}

/// `settings_of(config)` with the Chromium switches `change` sets, applied.
fn applied(config: &mut BrowserConfig, change: impl FnOnce(&mut LaunchSettings)) {
    let mut settings = settings_of(config, BrowserFamily::Chromium);
    change(&mut settings);
    apply_settings(config, BrowserFamily::Chromium, settings)
        .expect("apply settings should succeed");
}

#[test]
fn plugin_switches_reach_a_chromium_configuration_once_each() {
    let mut config = BrowserConfig::builder()
        .extra_args(["--mute-audio"])
        .build()
        .expect("a valid config");

    applied(&mut config, |settings| {
        settings.host_resolver_rules = vec![
            "MAP a.example ^NOTFOUND".to_owned(),
            "MAP b.example ^NOTFOUND".to_owned(),
        ];
        settings.disable_features = vec!["OptimizationHints".to_owned(), "MediaRouter".to_owned()];
        settings.enable_features = vec!["Foo".to_owned()];
        settings.disable_quic = true;
        settings.webrtc_policy = Some(WebRtcPolicy::DisableNonProxiedUdp);
    });

    let args = &config.browser.chromium.args;
    assert_eq!(args[0], "--mute-audio");
    assert_eq!(
        switches(args, "host-resolver-rules"),
        ["--host-resolver-rules=MAP a.example ^NOTFOUND,MAP b.example ^NOTFOUND"]
    );
    assert_eq!(
        switches(args, "disable-features"),
        ["--disable-features=OptimizationHints,MediaRouter"]
    );
    assert_eq!(switches(args, "enable-features"), ["--enable-features=Foo"]);
    assert_eq!(quic_switches(args), 1);
    assert_eq!(
        switches(args, "force-webrtc-ip-handling-policy"),
        ["--force-webrtc-ip-handling-policy=disable_non_proxied_udp"]
    );
}

#[test]
fn plugin_switches_join_the_ones_the_configuration_already_has() {
    let mut config = BrowserConfig::builder()
        .extra_args([
            "--host-resolver-rules=MAP own.example 127.0.0.1",
            "disable-features=Own",
            "--force-webrtc-ip-handling-policy=default_public_interface_only",
            "--disable-quic",
        ])
        .build()
        .expect("a valid config");

    applied(&mut config, |settings| {
        settings.host_resolver_rules = vec!["MAP a.example ^NOTFOUND".to_owned()];
        settings.disable_features = vec!["Own".to_owned(), "Other".to_owned()];
        settings.webrtc_policy = Some(WebRtcPolicy::DisableNonProxiedUdp);
        settings.disable_quic = true;
    });

    let args = &config.browser.chromium.args;
    assert_eq!(
        switches(args, "host-resolver-rules"),
        ["--host-resolver-rules=MAP own.example 127.0.0.1,MAP a.example ^NOTFOUND"],
        "one list, the configuration's rules first"
    );
    assert_eq!(
        switches(args, "disable-features"),
        ["--disable-features=Own,Other"],
        "a switch written without dashes is the same switch"
    );
    assert_eq!(
        switches(args, "force-webrtc-ip-handling-policy"),
        ["--force-webrtc-ip-handling-policy=disable_non_proxied_udp"],
        "the plugin's policy takes the place of the configured one"
    );
    assert_eq!(quic_switches(args), 1, "the switch is not added twice");
}

#[test]
fn chromes_default_webrtc_policy_adds_no_switch() {
    let mut config = BrowserConfig::default();

    applied(&mut config, |settings| {
        settings.webrtc_policy = Some(WebRtcPolicy::Default);
    });

    assert!(
        config.browser.chromium.args.is_empty(),
        "{:?}",
        config.browser.chromium.args
    );
}

#[test]
fn firefox_and_safari_refuse_what_only_chromium_switches_do() {
    let changes: [fn(&mut LaunchSettings); 5] = [
        |s| s.host_resolver_rules.push("MAP a b".to_owned()),
        |s| s.webrtc_policy = Some(WebRtcPolicy::DisableNonProxiedUdp),
        |s| s.disable_features.push("Foo".to_owned()),
        |s| s.enable_features.push("Foo".to_owned()),
        |s| s.disable_quic = true,
    ];
    for (browser, family) in [
        (Browser::Firefox, BrowserFamily::Firefox),
        (Browser::Safari, BrowserFamily::Safari),
    ] {
        for change in changes {
            let mut config = BrowserConfig::builder()
                .browser(browser)
                .build()
                .expect("a valid config");
            let mut settings = settings_of(&config, family);
            change(&mut settings);

            let error = apply_settings(&mut config, family, settings)
                .expect_err("apply settings should fail");

            assert!(
                matches!(error.kind(), ErrorKind::Plugin { .. })
                    && error.to_string().contains("Chromium switches"),
                "{browser}: {error:?}"
            );
        }
    }
}

#[test]
fn the_profile_plugins_see_follows_the_configurations_folder() {
    let kept = BrowserConfig::builder()
        .user_data_dir("/var/profile")
        .build()
        .expect("a valid config");
    assert_eq!(
        settings_of(&kept, BrowserFamily::Chromium).profile(),
        &ProfileView::Persistent(PathBuf::from("/var/profile"))
    );
    assert_eq!(
        settings_of(&BrowserConfig::default(), BrowserFamily::Chromium).profile(),
        &ProfileView::Ephemeral
    );
}

#[test]
fn a_tauri_server_is_an_embedded_webview_and_the_others_keep_their_family() {
    let tauri = json!({ "browserName": "tauri" });
    let (family, host) = host_for_server(BrowserFamily::Chromium, &tauri);
    assert_eq!(family, BrowserFamily::Embedded);
    assert_eq!(host, HostInfo::embedded());
    assert_eq!(
        host_for_server(BrowserFamily::Chromium, &json!({ "browserName": "Tauri" })).0,
        BrowserFamily::Embedded,
        "the name is compared without case"
    );

    for capabilities in [
        json!({ "browserName": "chrome" }),
        json!({ "browserName": "firefox" }),
        json!({}),
        Value::Null,
    ] {
        let (family, host) = host_for_server(BrowserFamily::Firefox, &capabilities);
        assert_eq!(family, BrowserFamily::Firefox, "{capabilities}");
        assert_eq!(host, HostInfo::webdriver(BrowserFamily::Firefox));
    }

    let firefox_bidi = json!({
        "browserName": "firefox",
        "webSocketUrl": "ws://127.0.0.1:9222/session/1"
    });
    let (bidi_family, bidi_host) = host_for_server(BrowserFamily::Firefox, &firefox_bidi);
    assert_eq!(bidi_family, BrowserFamily::Firefox);
    assert_eq!(bidi_host, HostInfo::webdriver_firefox_bidi());
}

/// Needs the DevTools Protocol, and is declared, which a webview cannot give.
struct NeedsDevTools;

#[async_trait]
impl Plugin for NeedsDevTools {
    fn name(&self) -> &str {
        "needs-devtools"
    }

    fn metadata(&self) -> seleniumbase_rs_plugin::Metadata {
        seleniumbase_rs_plugin::Metadata::new(seleniumbase_rs_plugin::Category::Core)
            .capability(seleniumbase_rs_plugin::Capability::Cdp("Network".into()))
    }
}

#[test]
fn an_embedded_server_is_checked_against_what_a_webview_gives() {
    let set = PluginSet::new()
        .with(NeedsDevTools)
        .expect("register plugin in PluginSet");

    let tauri = check_server(
        &set,
        BrowserFamily::Chromium,
        &json!({ "browserName": "tauri" }),
    )
    .expect_err("check server should fail");
    assert!(
        matches!(tauri.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "needs-devtools"),
        "{tauri:?}"
    );
    assert!(tauri.to_string().contains("an embedded webview"), "{tauri}");

    check_server(
        &set,
        BrowserFamily::Chromium,
        &json!({ "browserName": "chrome" }),
    )
    .expect("check server should succeed");
    check_server(&set, BrowserFamily::Chromium, &Value::Null).expect("check server should succeed");
}

/// Declares nothing, so it counts as holding the legacy capabilities.
struct Undeclared;

#[async_trait]
impl Plugin for Undeclared {
    fn name(&self) -> &str {
        "undeclared"
    }
}

#[test]
fn a_plugin_that_declares_nothing_keeps_running_on_firefox_safari_and_tauri() {
    let legacy = PluginSet::new()
        .with(Undeclared)
        .expect("register plugin in PluginSet");
    let mixed = legacy
        .clone()
        .with(NeedsDevTools)
        .expect("register plugin in PluginSet");
    let declared = PluginSet::new()
        .with(NeedsDevTools)
        .expect("register plugin in PluginSet");
    let chromium = HostInfo::webdriver(BrowserFamily::Chromium);

    for family in [BrowserFamily::Firefox, BrowserFamily::Safari] {
        assert_eq!(
            webdriver_host(&legacy, family, false),
            chromium,
            "{family:?}: a legacy set is not refused for raw:cdp"
        );
        assert_eq!(webdriver_host(&mixed, family, false), chromium);
        assert_eq!(
            webdriver_host(&declared, family, false),
            HostInfo::webdriver(family),
            "{family:?}: declared plugins are checked against the browser's own host"
        );
    }
    assert_eq!(
        webdriver_host(&declared, BrowserFamily::Firefox, true),
        HostInfo::webdriver_firefox_bidi(),
        "declared BiDi plugins get the Firefox BiDi host when session.bidi is enabled"
    );
    assert_eq!(
        webdriver_host(&legacy, BrowserFamily::Firefox, true),
        HostInfo::webdriver_firefox_bidi(),
        "Firefox BiDi keeps the BiDi host even when a legacy plugin is present"
    );
    assert_eq!(
        webdriver_host(&legacy, BrowserFamily::Chromium, false),
        chromium
    );

    let tauri = json!({ "browserName": "tauri" });
    check_server(&legacy, BrowserFamily::Chromium, &tauri).expect("check server should succeed");
    assert!(check_server(&declared, BrowserFamily::Chromium, &tauri).is_err());
}

/// Needs what the DevTools-less WebDriver engine cannot provide: it
/// observes the network.
struct ObservesNetwork;

#[async_trait]
impl Plugin for ObservesNetwork {
    fn name(&self) -> &str {
        "observes-network"
    }

    fn metadata(&self) -> seleniumbase_rs_plugin::Metadata {
        seleniumbase_rs_plugin::Metadata::new(seleniumbase_rs_plugin::Category::Core)
            .capability(seleniumbase_rs_plugin::Capability::NetObserve)
    }
}

#[tokio::test]
async fn a_capability_the_webdriver_engine_cannot_provide_stops_the_launch() {
    let config = BrowserConfig::builder()
        .plugins(
            PluginSet::new()
                .with(ObservesNetwork)
                .expect("register plugin in PluginSet"),
        )
        .build()
        .expect("a valid config");

    let error = before_launch(config)
        .await
        .expect_err("before launch should fail");

    assert!(
        matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "observes-network"),
        "{error:?}"
    );
    assert!(
        error.to_string().contains("WebDriver with Chromium"),
        "the host is named: {error}"
    );
}

/// One instance per launch: `per_launch` numbers them.
struct Numbered {
    number: usize,
    issued: Arc<Mutex<usize>>,
    log: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Plugin for Numbered {
    fn name(&self) -> &str {
        "numbered"
    }

    fn per_launch(&self) -> Option<Arc<dyn Plugin>> {
        let mut issued = self.issued.lock().expect("acquire mutex lock");
        *issued += 1;
        Some(Arc::new(Self {
            number: *issued,
            issued: Arc::clone(&self.issued),
            log: Arc::clone(&self.log),
        }))
    }

    async fn before_launch(&self, _launch: &mut LaunchSettings) -> Result<()> {
        self.log
            .lock()
            .expect("acquire mutex lock")
            .push(format!("before_launch #{}", self.number));
        Ok(())
    }
}

#[tokio::test]
async fn each_launch_of_a_shared_configuration_gets_fresh_per_launch_plugins() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let shared = BrowserConfig::builder()
        .plugins(
            PluginSet::new()
                .with(Numbered {
                    number: 0,
                    issued: Arc::default(),
                    log: Arc::clone(&log),
                })
                .expect("register plugin in PluginSet"),
        )
        .build()
        .expect("a valid config");

    let first = before_launch(shared.clone())
        .await
        .expect("before_launch hook should succeed");
    let second = before_launch(shared.clone())
        .await
        .expect("before_launch hook should succeed");

    assert_eq!(
        *log.lock().expect("acquire mutex lock"),
        ["before_launch #1", "before_launch #2"]
    );
    assert_eq!(first.plugins().names(), ["numbered"]);
    assert_eq!(second.plugins().names(), ["numbered"]);
}

#[test]
fn the_blocklist_of_the_librarys_ad_block_is_read_from_its_commands() {
    let commands = [
        ("Network.enable", json!({})),
        (
            "Network.setBlockedURLs",
            json!({ "urls": ["*://a.example/*", "*://b.example/*", "*://a.example/*"] }),
        ),
    ];
    assert_eq!(
        blocked_urls_of(&commands),
        ["*://a.example/*", "*://b.example/*"]
    );
    assert!(blocked_urls_of(&[]).is_empty());
    assert!(blocked_urls_of(&[("Network.enable", json!({}))]).is_empty());
}

/// Declares a WebDriver BiDi capability (`bidi:script`) supported only on Firefox BiDi.
struct NeedsBidi;

#[async_trait]
impl Plugin for NeedsBidi {
    fn name(&self) -> &str {
        "needs-bidi"
    }

    fn metadata(&self) -> seleniumbase_rs_plugin::Metadata {
        seleniumbase_rs_plugin::Metadata::new(seleniumbase_rs_plugin::Category::Core)
            .capability(seleniumbase_rs_plugin::Capability::Bidi("script"))
    }
}

#[tokio::test]
async fn firefox_ad_block_and_proxy_auth_auto_enable_bidi_before_plugin_launch() {
    let bidi_plugins = PluginSet::new()
        .with(NeedsBidi)
        .expect("register NeedsBidi plugin");

    let ad_block_cfg = BrowserConfig::builder()
        .browser(Browser::Firefox)
        .ad_block(true)
        .plugins(bidi_plugins.clone())
        .build()
        .expect("valid Firefox ad_block config");
    assert!(!ad_block_cfg.session.bidi);
    let prepared = before_launch(ad_block_cfg)
        .await
        .expect("Firefox ad_block auto-enables BiDi before plugin check");
    assert!(prepared.session.bidi);

    let proxy_auth_cfg = BrowserConfig::builder()
        .browser(Browser::Firefox)
        .proxy("alice:s3cret@proxy.example.com:8080")
        .plugins(bidi_plugins.clone())
        .build()
        .expect("valid Firefox proxy-auth config");
    assert!(!proxy_auth_cfg.session.bidi);
    let prepared_proxy = before_launch(proxy_auth_cfg)
        .await
        .expect("Firefox proxy auth auto-enables BiDi before plugin check");
    assert!(prepared_proxy.session.bidi);

    let plain_firefox = BrowserConfig::builder()
        .browser(Browser::Firefox)
        .plugins(bidi_plugins)
        .build()
        .expect("valid plain Firefox config");
    let refused = before_launch(plain_firefox)
        .await
        .expect_err("classic Firefox without BiDi must refuse BiDi-only plugins");
    assert!(
        matches!(refused.kind(), ErrorKind::Plugin { plugin, .. } if plugin == "needs-bidi"),
        "{refused:?}"
    );
}

#[tokio::test]
async fn mixed_legacy_and_bidi_plugins_use_firefox_bidi_host_and_still_reject_unsupported() {
    let legacy = PluginSet::new()
        .with(Undeclared)
        .expect("register Undeclared plugin");
    let mixed_bidi = legacy
        .clone()
        .with(NeedsBidi)
        .expect("register NeedsBidi with Undeclared");

    assert_eq!(
        webdriver_host(&mixed_bidi, BrowserFamily::Firefox, true),
        HostInfo::webdriver_firefox_bidi(),
        "mixed legacy + BiDi set on Firefox BiDi must not be misclassified as Chromium"
    );

    let firefox_bidi = |plugins: PluginSet| {
        BrowserConfig::builder()
            .browser(Browser::Firefox)
            .bidi(true)
            .plugins(plugins)
            .build()
            .expect("valid Firefox BiDi config")
    };

    before_launch(firefox_bidi(legacy.clone()))
        .await
        .expect("legacy-only plugin stays allowed on Firefox BiDi");
    before_launch(firefox_bidi(mixed_bidi.clone()))
        .await
        .expect("mixed legacy + BiDi plugin set succeeds on Firefox BiDi");

    let mixed_with_cdp = mixed_bidi
        .clone()
        .with(NeedsDevTools)
        .expect("register NeedsDevTools");
    let cdp_err = before_launch(firefox_bidi(mixed_with_cdp))
        .await
        .expect_err("declared CDP plugin must still be refused on Firefox BiDi");
    assert!(
        matches!(cdp_err.kind(), ErrorKind::Plugin { plugin, .. } if plugin == "needs-devtools"),
        "{cdp_err:?}"
    );
    assert!(
        cdp_err.to_string().contains("WebDriver with Firefox BiDi"),
        "{cdp_err}"
    );

    let mixed_with_observe = mixed_bidi
        .with(ObservesNetwork)
        .expect("register ObservesNetwork");
    let observe_err = before_launch(firefox_bidi(mixed_with_observe))
        .await
        .expect_err("unsupported NetObserve capability must still be refused on Firefox BiDi");
    assert!(
        matches!(observe_err.kind(), ErrorKind::Plugin { plugin, .. } if plugin == "observes-network"),
        "{observe_err:?}"
    );
}
