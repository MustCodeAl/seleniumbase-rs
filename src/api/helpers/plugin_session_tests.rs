//! The hooks of a running session, against the mock WebDriver of
//! `webdriver_support`: what reaches the driver, and in which order.
use crate::error::ErrorKind;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use seleniumbase_rs_plugin::{
    BrowserHandle, LaunchSettings, Package, PageHandle, Plugin, PluginError, PluginSet,
    Requirements, Result, async_trait,
};
use serde_json::{Value, json};

use crate::BaseCase;
use crate::api::base_case::webdriver_support::{MockWebDriver, Reply};
use crate::base::ad_block_list::{AdBlockList, MAX_URL_PATTERNS};
use crate::base::config::{Browser, BrowserConfig};
use crate::browser::session::BrowserSession;
use crate::error::SeleniumBaseError;

type Log = Arc<Mutex<Vec<String>>>;

fn entries(log: &Log) -> Vec<String> {
    log.lock().expect("acquire mutex lock").clone()
}

fn count(log: &Log, entry: &str) -> usize {
    entries(log).iter().filter(|seen| *seen == entry).count()
}

/// Notes each hook and what the handles answered; fails in the hook named
/// by `fail_in`.
struct Probe {
    log: Log,
    fail_in: Option<&'static str>,
    closed: Option<Arc<tokio::sync::Notify>>,
}

impl Probe {
    fn note(&self, entry: impl Into<String>) {
        self.log
            .lock()
            .expect("acquire mutex lock")
            .push(entry.into());
    }

    fn fail_if(&self, hook: &str) -> Result<()> {
        if self.fail_in == Some(hook) {
            Err(PluginError::other(format!("{hook} failed on purpose")))
        } else {
            Ok(())
        }
    }
}

#[async_trait]
impl Plugin for Probe {
    fn name(&self) -> &str {
        "probe"
    }

    fn packages(&self) -> Vec<Package> {
        vec![Package::script("window.packaged = 1;").everywhere()]
    }

    async fn before_launch(&self, launch: &mut LaunchSettings) -> Result<()> {
        self.note("before_launch");
        launch.args.push("--lang=de".to_owned());
        Ok(())
    }

    async fn on_browser(&self, browser: &dyn BrowserHandle) -> Result<()> {
        self.note(format!(
            "on_browser {:?} {:?}",
            browser.engine(),
            browser.family()
        ));
        match browser.send("Browser.getVersion", json!({})).await {
            Ok(_) => self.note("browser.send ok"),
            Err(error) => self.note(format!("browser.send refused: {error}")),
        }
        self.fail_if("on_browser")
    }

    async fn on_page_created(&self, page: &dyn PageHandle) -> Result<()> {
        self.note(format!("on_page_created {:?}", page.engine()));
        let timezone = json!({ "timezoneId": "Europe/Berlin" });
        match page.send("Emulation.setTimezoneOverride", timezone).await {
            Ok(_) => self.note("page.send ok"),
            Err(error) => self.note(format!("page.send refused: {error}")),
        }
        page.add_init_script("window.planet = 'Erde';").await?;
        let value = page.evaluate("6 * 7;").await?;
        self.note(format!("evaluate {value}"));
        self.fail_if("on_page_created")
    }

    async fn on_close(&self) -> Result<()> {
        self.note("on_close");
        if let Some(closed) = &self.closed {
            closed.notify_waiters();
        }
        self.fail_if("on_close")
    }
}

fn probe(fail_in: Option<&'static str>) -> (PluginSet, Log) {
    let log = Log::default();
    let plugin = Probe {
        log: Arc::clone(&log),
        fail_in,
        closed: None,
    };
    (
        PluginSet::new()
            .with(plugin)
            .expect("register plugin in PluginSet"),
        log,
    )
}

fn probe_with_close_notify() -> (PluginSet, Log, Arc<tokio::sync::Notify>) {
    let log = Log::default();
    let closed = Arc::new(tokio::sync::Notify::new());
    let plugin = Probe {
        log: Arc::clone(&log),
        fail_in: None,
        closed: Some(Arc::clone(&closed)),
    };
    (
        PluginSet::new()
            .with(plugin)
            .expect("register plugin in PluginSet"),
        log,
        closed,
    )
}

/// A WebDriver that answers scripts with 42, opens a second window, and
/// answers everything else, DevTools commands included, with `null`.
fn driver() -> MockWebDriver {
    MockWebDriver::start(json!({}), |request| {
        match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/execute/sync") => Reply::Value(json!(42)),
            ("POST", "/window/new") => Reply::Value(json!({ "handle": "w2", "type": "tab" })),
            _ => Reply::Value(Value::Null),
        }
    })
}

fn config_for(driver: &MockWebDriver, browser: Browser, plugins: PluginSet) -> BrowserConfig {
    let mut config = BrowserConfig::builder()
        .webdriver_url(driver.url())
        .browser(browser)
        .plugins(plugins)
        .build()
        .expect("a valid config");
    config.session.auto_start_driver = false;
    config
}

/// The DevTools commands the driver was sent, as `(method, params)`.
fn devtools(driver: &MockWebDriver) -> Vec<(String, Value)> {
    driver
        .requests("/goog/cdp/execute")
        .into_iter()
        .map(|request| {
            let method = request.body["cmd"].as_str().unwrap_or_default().to_owned();
            (method, request.body["params"].clone())
        })
        .collect()
}

/// The scripts the driver was asked to run.
fn scripts(driver: &MockWebDriver) -> Vec<String> {
    driver
        .requests("/execute/sync")
        .into_iter()
        .map(|request| {
            request.body["script"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

fn mentioning(scripts: &[String], needle: &str) -> usize {
    scripts
        .iter()
        .filter(|script| script.contains(needle))
        .count()
}

#[tokio::test]
async fn a_chromium_session_runs_every_hook_in_order_through_the_devtools_channel() {
    let driver = driver();
    let (plugins, log) = probe(None);

    let mut session = BrowserSession::connect(config_for(&driver, Browser::Chrome, plugins))
        .await
        .expect("connect to endpoint");

    assert_eq!(
        entries(&log),
        [
            "before_launch",
            "on_browser WebDriver Chromium",
            "browser.send ok",
            "on_page_created WebDriver",
            "page.send ok",
            "evaluate 42",
        ]
    );
    let new_session = driver.requests("/session");
    assert!(
        new_session[0].body.to_string().contains("--lang=de"),
        "before_launch reached the capabilities: {}",
        new_session[0].body
    );
    let sent = devtools(&driver);
    let methods: Vec<&str> = sent.iter().map(|(method, _)| method.as_str()).collect();
    assert_eq!(
        methods,
        [
            "Browser.getVersion",
            "Page.addScriptToEvaluateOnNewDocument",
            "Runtime.evaluate",
            "Emulation.setTimezoneOverride",
            "Page.addScriptToEvaluateOnNewDocument",
            "Runtime.evaluate",
        ]
    );
    assert!(
        sent[1].1["source"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("window.packaged")
    );
    assert!(
        sent[2].1["expression"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("window.packaged")
    );
    assert_eq!(sent[4].1["source"], "window.planet = 'Erde';");
    assert_eq!(sent[5].1["expression"], "window.planet = 'Erde';");
    assert_eq!(
        scripts(&driver),
        ["return (\n6 * 7\n);"],
        "evaluate runs as a WebDriver script"
    );

    session.quit().await.expect("quit session");
    assert_eq!(entries(&log).last().map(String::as_str), Some("on_close"));
    assert_eq!(driver.requests("").len(), 1, "the browser was closed");
}

#[tokio::test]
async fn firefox_runs_page_scripts_now_and_again_after_each_navigation() {
    let driver = driver();
    let (plugins, log) = probe(None);
    let mut session = BrowserSession::connect(config_for(&driver, Browser::Firefox, plugins))
        .await
        .expect("connect to endpoint");

    let seen = entries(&log);
    assert_eq!(seen[1], "on_browser WebDriver Firefox");
    assert!(
        seen[2].starts_with("browser.send refused:") && seen[2].contains("DevTools"),
        "{seen:?}"
    );
    assert!(seen[4].starts_with("page.send refused:"), "{seen:?}");
    assert!(
        devtools(&driver).is_empty(),
        "Firefox has no DevTools channel"
    );
    let ran = scripts(&driver);
    assert_eq!(mentioning(&ran, "window.packaged"), 1, "{ran:?}");
    assert_eq!(mentioning(&ran, "window.planet"), 1, "{ran:?}");

    session
        .goto("https://example.com/")
        .await
        .expect("goto should succeed");

    let ran = scripts(&driver);
    assert_eq!(
        mentioning(&ran, "window.packaged"),
        2,
        "again after goto: {ran:?}"
    );
    assert_eq!(mentioning(&ran, "window.planet"), 2, "{ran:?}");
    session.quit().await.expect("quit session");
    assert_eq!(count(&log, "on_close"), 1);
}

#[tokio::test]
async fn firefox_replays_page_scripts_after_back_forward_and_refresh() {
    let driver = driver();
    let (plugins, _log) = probe(None);
    let mut session = BrowserSession::connect(config_for(&driver, Browser::Firefox, plugins))
        .await
        .expect("connect to endpoint");

    session
        .goto("https://example.com/")
        .await
        .expect("goto should succeed");
    session.back().await.expect("back should succeed");
    session.forward().await.expect("forward connection");
    session.refresh().await.expect("refresh should succeed");

    let ran = scripts(&driver);
    // Initial on_page_created + goto + back + forward + refresh = 5.
    assert_eq!(mentioning(&ran, "window.packaged"), 5, "{ran:?}");
    assert_eq!(mentioning(&ran, "window.planet"), 5, "{ran:?}");
    session.quit().await.expect("quit session");
}

#[tokio::test]
async fn firefox_with_bidi_uses_preload_script_and_skips_post_load_replay() {
    use crate::common::webdriver_mock::MockBidiServer;

    let bidi_server = MockBidiServer::start(|command| match command.method.as_str() {
        "script.addPreloadScript" => Ok(json!({ "script": "preload-ff" })),
        _ => Ok(json!({})),
    })
    .await;
    let driver = MockWebDriver::start(
        json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
        |request| match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/execute/sync") => Reply::Value(json!(42)),
            ("POST", "/window/new") => Reply::Value(json!({ "handle": "w2", "type": "tab" })),
            _ => Reply::Value(Value::Null),
        },
    );
    let (plugins, log) = probe(None);
    let mut config = config_for(&driver, Browser::Firefox, plugins);
    config.session.bidi = true;

    let mut session = BrowserSession::connect(config)
        .await
        .expect("connect to endpoint");
    let preloads = bidi_server.commands();
    assert_eq!(preloads.len(), 2, "packaged + planet: {preloads:?}");
    assert!(
        preloads
            .iter()
            .all(|command| command.method == "script.addPreloadScript"),
        "{preloads:?}"
    );
    let packaged_decl = preloads[0].params["functionDeclaration"]
        .as_str()
        .unwrap_or_default();
    assert!(
        packaged_decl.starts_with("function() {") && packaged_decl.contains("window.packaged"),
        "{packaged_decl}"
    );
    let planet_decl = preloads[1].params["functionDeclaration"]
        .as_str()
        .unwrap_or_default();
    assert!(
        planet_decl.starts_with("function() {") && planet_decl.contains("window.planet"),
        "{planet_decl}"
    );

    let initial_scripts = scripts(&driver);
    assert_eq!(mentioning(&initial_scripts, "window.packaged"), 1);
    assert_eq!(mentioning(&initial_scripts, "window.planet"), 1);

    // Navigating with BiDi preload active must not re-run scripts post-load.
    session
        .goto("https://example.com/")
        .await
        .expect("goto should succeed");
    session.back().await.expect("back should succeed");
    session.forward().await.expect("forward connection");
    session.refresh().await.expect("refresh should succeed");

    let after_nav_scripts = scripts(&driver);
    assert_eq!(mentioning(&after_nav_scripts, "window.packaged"), 1);
    assert_eq!(mentioning(&after_nav_scripts, "window.planet"), 1);

    // Opening another window does not duplicate global preload registrations.
    session
        .switch_to_new_window()
        .await
        .expect("switch to new window should succeed");
    assert_eq!(bidi_server.commands().len(), 2);

    session.quit().await.expect("quit session");
    assert_eq!(count(&log, "on_close"), 1);
}

#[tokio::test]
async fn base_case_runs_the_hooks_and_its_open_runs_the_scripts_again() {
    let driver = driver();
    let (plugins, log) = probe(None);

    let mut sb = BaseCase::new(config_for(&driver, Browser::Firefox, plugins))
        .await
        .expect("construct instance");
    sb.open("https://example.com/")
        .await
        .expect("open file or resource");
    sb.quit().await.expect("quit session");

    assert_eq!(entries(&log)[1], "on_browser WebDriver Firefox");
    assert_eq!(mentioning(&scripts(&driver), "window.planet"), 2);
    assert_eq!(count(&log, "on_close"), 1);
}

#[tokio::test]
async fn a_failing_hook_stops_the_session_and_closes_the_browser() {
    for hook in ["on_browser", "on_page_created"] {
        let driver = driver();
        let (plugins, log) = probe(Some(hook));

        let error = BrowserSession::connect(config_for(&driver, Browser::Chrome, plugins))
            .await
            .expect_err("expected Err result");

        assert!(
            matches!(error.kind(), ErrorKind::Plugin{ plugin, reason, .. } if plugin == "probe" && reason.contains(hook)),
            "{error:?}"
        );
        assert_eq!(
            driver.requests("").len(),
            1,
            "{hook}: the browser was closed"
        );
        assert_eq!(count(&log, "on_close"), 1, "{hook}: {:?}", entries(&log));
    }
}

#[tokio::test]
async fn a_failure_after_before_launch_tells_the_plugins_the_launch_ended() {
    let driver = driver();
    let (plugins, log) = probe(None);
    let hosts: Vec<String> = (0..=MAX_URL_PATTERNS / 2)
        .map(|i| format!("host{i}.com"))
        .collect();
    let config = config_for(&driver, Browser::Chrome, plugins)
        .into_builder()
        .ad_block_list(
            AdBlockList::from_hosts(hosts).expect("AdBlockList::from_hosts should succeed"),
        )
        .build()
        .expect("a valid config");

    let connected = BrowserSession::connect(config).await;

    assert!(matches!(
        connected.as_ref().map_err(SeleniumBaseError::kind),
        Err(ErrorKind::InvalidConfig(_))
    ));
    assert_eq!(entries(&log), ["before_launch", "on_close"]);
}

/// Refuses a headless browser.
struct Headful;

#[async_trait]
impl Plugin for Headful {
    fn name(&self) -> &str {
        "headful"
    }

    fn requirements(&self) -> Requirements {
        Requirements::HEADFUL
    }
}

#[tokio::test]
async fn a_refused_plugin_starts_no_browser() {
    let driver = driver();
    let plugins = PluginSet::new()
        .with(Headful)
        .expect("register plugin in PluginSet");

    let connected = BrowserSession::connect(config_for(&driver, Browser::Chrome, plugins)).await;

    assert!(matches!(
        connected.as_ref().map_err(SeleniumBaseError::kind),
        Err(ErrorKind::Plugin { .. })
    ));
    assert!(
        driver.requests("/session").is_empty(),
        "no browser was asked for"
    );
}

#[tokio::test]
async fn every_window_the_session_opens_gets_the_page_hooks() {
    let driver = driver();
    let (plugins, log) = probe(None);
    let mut session = BrowserSession::connect(config_for(&driver, Browser::Chrome, plugins))
        .await
        .expect("connect to endpoint");

    session
        .switch_to_new_window()
        .await
        .expect("switch to new window should succeed");
    assert_eq!(count(&log, "on_page_created WebDriver"), 2);

    session
        .apply_plugins_to_window()
        .await
        .expect("apply plugins to window should succeed");
    assert_eq!(
        count(&log, "on_page_created WebDriver"),
        3,
        "a window reached some other way gets them on request"
    );
    session.quit().await.expect("quit session");
}

#[tokio::test]
async fn base_case_gives_the_windows_it_opens_the_page_hooks() {
    let driver = MockWebDriver::start(json!({}), |request| {
        match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/execute/sync") => Reply::Value(json!(42)),
            ("GET", "/window/handles") => Reply::Value(json!(["w1", "w2"])),
            _ => Reply::Value(Value::Null),
        }
    });
    let (plugins, log) = probe(None);
    let mut sb = BaseCase::new(config_for(&driver, Browser::Chrome, plugins))
        .await
        .expect("construct instance");
    let created = |log: &Log| count(log, "on_page_created WebDriver");
    assert_eq!(created(&log), 1, "the first window");

    sb.open_new_window()
        .await
        .expect("open new window should succeed");
    assert_eq!(created(&log), 2, "open_new_window: {:?}", entries(&log));
    sb.open_new_tab_url("https://example.com/")
        .await
        .expect("open new tab url should succeed");
    assert_eq!(created(&log), 3, "open_new_tab_url: {:?}", entries(&log));

    // A window the page opened: switching to it runs no hook, asking does.
    sb.switch_to_newest_window()
        .await
        .expect("switch to newest window should succeed");
    assert_eq!(created(&log), 3);
    sb.apply_plugins_to_window()
        .await
        .expect("apply plugins to window should succeed");
    assert_eq!(created(&log), 4);
    sb.quit().await.expect("quit session");
}

#[tokio::test]
async fn on_close_failures_are_logged_and_the_session_still_quits() {
    let driver = driver();
    let (plugins, log) = probe(Some("on_close"));
    let mut session = BrowserSession::connect(config_for(&driver, Browser::Chrome, plugins))
        .await
        .expect("connect to endpoint");

    session.quit().await.expect("quit session");

    assert_eq!(count(&log, "on_close"), 1);
    assert_eq!(driver.requests("").len(), 1);
}

#[tokio::test]
async fn a_reconnected_session_runs_the_hooks_for_its_new_browser() {
    let driver = driver();
    let (plugins, log) = probe(None);
    let config = config_for(&driver, Browser::Chrome, plugins);
    let mut session = BrowserSession::connect(config.clone())
        .await
        .expect("connect to endpoint");

    session
        .reconnect(&config)
        .await
        .expect("reconnect should succeed");

    let seen = entries(&log);
    assert_eq!(count(&log, "before_launch"), 2, "{seen:?}");
    assert_eq!(count(&log, "on_browser WebDriver Chromium"), 2, "{seen:?}");
    assert_eq!(count(&log, "on_close"), 1, "{seen:?}");
    let close = seen
        .iter()
        .position(|entry| entry == "on_close")
        .expect("matching element position should exist");
    let second_launch = seen
        .iter()
        .rposition(|entry| entry == "before_launch")
        .expect("rposition should succeed");
    let second_browser = seen
        .iter()
        .rposition(|entry| entry == "on_browser WebDriver Chromium")
        .expect("rposition should succeed");
    assert!(
        second_launch < close && close < second_browser,
        "the plugins are checked for the new browser first, so a refusal changes nothing; \
         then the old browser's plugins hear it close, then the new one starts: {seen:?}"
    );
    assert_eq!(
        driver.requests("/session")[1]
            .body
            .to_string()
            .matches("--lang=de")
            .count(),
        driver.requests("/session")[0]
            .body
            .to_string()
            .matches("--lang=de")
            .count(),
        "before_launch starts again from the configuration, not from its last result"
    );
    session.quit().await.expect("quit session");
    assert_eq!(count(&log, "on_close"), 2);
}

#[tokio::test]
async fn a_session_dropped_without_quit_still_tells_the_plugins() {
    let driver = driver();
    let (plugins, log, closed) = probe_with_close_notify();
    {
        let session = BrowserSession::connect(config_for(&driver, Browser::Chrome, plugins))
            .await
            .expect("connect to endpoint");
        assert!(!session.session_id().expect("session id").is_empty());
    }

    if count(&log, "on_close") == 0 {
        tokio::time::timeout(Duration::from_secs(2), closed.notified())
            .await
            .expect("on_close should fire after session drop");
    }
    assert_eq!(count(&log, "on_close"), 1, "{:?}", entries(&log));
}

/// Needs the DevTools Protocol, which a Tauri webview does not give, and
/// notes the hooks that run.
struct NeedsDevTools {
    log: Log,
}

#[async_trait]
impl Plugin for NeedsDevTools {
    fn name(&self) -> &str {
        "needs-devtools"
    }

    fn metadata(&self) -> seleniumbase_rs_plugin::Metadata {
        seleniumbase_rs_plugin::Metadata::new(seleniumbase_rs_plugin::Category::Core)
            .capability(seleniumbase_rs_plugin::Capability::Cdp("Network".into()))
    }

    async fn before_launch(&self, _launch: &mut LaunchSettings) -> Result<()> {
        self.log
            .lock()
            .expect("acquire mutex lock")
            .push("before_launch".to_owned());
        Ok(())
    }

    async fn on_close(&self) -> Result<()> {
        self.log
            .lock()
            .expect("acquire mutex lock")
            .push("on_close".to_owned());
        Ok(())
    }
}

fn server(browser_name: &str) -> MockWebDriver {
    MockWebDriver::start(json!({ "browserName": browser_name }), |_| {
        Reply::Value(Value::Null)
    })
}

#[tokio::test]
async fn a_tauri_window_is_checked_as_an_embedded_webview_once_the_session_answers() {
    let log = Log::default();
    let tauri = server("tauri");
    let plugins = PluginSet::new()
        .with(NeedsDevTools { log: log.clone() })
        .expect("register plugin in PluginSet");

    let error = BrowserSession::connect(config_for(&tauri, Browser::Chrome, plugins))
        .await
        .expect_err("expected Err result");

    assert!(
        matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "needs-devtools"),
        "{error:?}"
    );
    assert!(error.to_string().contains("an embedded webview"), "{error}");
    assert_eq!(
        entries(&log),
        ["before_launch", "on_close"],
        "the launch ended after before_launch, and the plugins hear it"
    );
    assert_eq!(tauri.requests("").len(), 1, "the session was closed");
}

#[tokio::test]
async fn the_same_plugin_runs_when_the_server_is_a_chrome() {
    let log = Log::default();
    let chrome = server("chrome");
    let plugins = PluginSet::new()
        .with(NeedsDevTools { log: log.clone() })
        .expect("register plugin in PluginSet");

    let mut session = BrowserSession::connect(config_for(&chrome, Browser::Chrome, plugins))
        .await
        .expect("connect to endpoint");
    session.quit().await.expect("quit session");

    assert_eq!(entries(&log), ["before_launch", "on_close"]);
}

/// Sends raw protocol commands from `on_page_created`.
struct Raw {
    name: &'static str,
    commands: Vec<(&'static str, Value)>,
}

#[async_trait]
impl Plugin for Raw {
    fn name(&self) -> &str {
        self.name
    }

    async fn on_page_created(&self, page: &dyn PageHandle) -> Result<()> {
        for (method, params) in &self.commands {
            page.send(method, params.clone()).await?;
        }
        Ok(())
    }
}

fn blocks(name: &'static str, urls: &[&str]) -> Raw {
    Raw {
        name,
        commands: vec![("Network.setBlockedURLs", json!({ "urls": urls }))],
    }
}

/// The `urls` of every `Network.setBlockedURLs` the driver was sent.
fn blocklists(driver: &MockWebDriver) -> Vec<Vec<String>> {
    devtools(driver)
        .into_iter()
        .filter(|(method, _)| method == "Network.setBlockedURLs")
        .map(|(_, params)| {
            serde_json::from_value(params["urls"].clone()).expect("deserialize JSON value")
        })
        .collect()
}

#[tokio::test]
async fn blocklists_of_several_plugins_and_the_ad_block_list_are_one_list_per_window() {
    let driver = driver();
    let plugins = PluginSet::new()
        .with(blocks("first", &["*://a.example/*"]))
        .expect("register plugin in PluginSet")
        .with(blocks("second", &["*://b.example/*", "*://a.example/*"]))
        .expect("register plugin in PluginSet");
    let config = config_for(&driver, Browser::Chrome, plugins)
        .into_builder()
        .ad_block_list(
            AdBlockList::from_hosts(["ads.example"])
                .expect("AdBlockList::from_hosts should succeed"),
        )
        .build()
        .expect("a valid config");

    let mut session = BrowserSession::connect(config)
        .await
        .expect("connect to endpoint");

    let sent = blocklists(&driver);
    let library = sent.first().expect("the ad-block list").clone();
    assert!(!library.is_empty());
    assert_eq!(
        sent.last().expect("slice should be non-empty"),
        &[
            library.clone(),
            vec!["*://a.example/*".into(), "*://b.example/*".into()]
        ]
        .concat(),
        "the library's patterns, then each plugin's, none replaced: {sent:?}"
    );

    // A window the session opens starts from the library's list again.
    session
        .switch_to_new_window()
        .await
        .expect("switch to new window should succeed");
    let sent = blocklists(&driver);
    assert_eq!(
        sent.last().expect("slice should be non-empty"),
        &[
            library,
            vec!["*://a.example/*".into(), "*://b.example/*".into()]
        ]
        .concat(),
        "the same union, not that list twice: {sent:?}"
    );
    session.quit().await.expect("quit session");
}

/// A WebDriver that knows which window the session is on, opens a second
/// one (`w2`), and answers everything else with `null`.
fn two_window_driver() -> MockWebDriver {
    let current = Arc::new(Mutex::new("w1".to_owned()));
    MockWebDriver::start(json!({}), move |request| {
        match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/execute/sync") => Reply::Value(json!(42)),
            ("POST", "/window/new") => Reply::Value(json!({ "handle": "w2", "type": "tab" })),
            ("GET", "/window") => {
                Reply::Value(json!(current.lock().expect("acquire mutex lock").clone()))
            }
            ("POST", "/window") => {
                if let Some(handle) = request.body["handle"].as_str() {
                    *current.lock().expect("acquire mutex lock") = handle.to_owned();
                }
                Reply::Value(Value::Null)
            }
            _ => Reply::Value(Value::Null),
        }
    })
}

#[tokio::test]
async fn switching_back_to_a_window_keeps_the_blocklist_its_plugins_built() {
    let driver = two_window_driver();
    let plugins = PluginSet::new()
        .with(blocks("images", &["*.png"]))
        .expect("register plugin in PluginSet");
    let config = config_for(&driver, Browser::Chrome, plugins)
        .into_builder()
        .ad_block_list(
            AdBlockList::from_hosts(["ads.example"])
                .expect("AdBlockList::from_hosts should succeed"),
        )
        .build()
        .expect("a valid config");
    let mut session = BrowserSession::connect(config)
        .await
        .expect("connect to endpoint");
    let library = blocklists(&driver)
        .first()
        .expect("the ad-block list")
        .clone();
    let union = [library.clone(), vec!["*.png".to_owned()]].concat();
    assert_eq!(blocklists(&driver).last(), Some(&union));

    // The second window is opened and gets its own union.
    session
        .switch_to_new_window()
        .await
        .expect("switch to new window should succeed");
    assert_eq!(blocklists(&driver).last(), Some(&union));

    // Back on the first window, the library's list alone would replace it.
    session
        .switch_to_window("w1")
        .await
        .expect("switch to window should succeed");
    assert_eq!(
        blocklists(&driver).last(),
        Some(&union),
        "the plugin's pattern is still blocked: {:?}",
        blocklists(&driver)
    );
    session.quit().await.expect("quit session");
}

#[tokio::test]
async fn a_window_its_plugins_did_not_touch_gets_the_librarys_list_when_switched_to() {
    let driver = two_window_driver();
    // Blocks only in the first window.
    struct FirstOnly(std::sync::atomic::AtomicBool);
    #[async_trait]
    impl Plugin for FirstOnly {
        fn name(&self) -> &str {
            "first-only"
        }
        async fn on_page_created(&self, page: &dyn PageHandle) -> Result<()> {
            if !self.0.swap(true, std::sync::atomic::Ordering::SeqCst) {
                page.send("Network.setBlockedURLs", json!({ "urls": ["*.png"] }))
                    .await?;
            }
            Ok(())
        }
    }
    let plugins = PluginSet::new()
        .with(FirstOnly(std::sync::atomic::AtomicBool::new(false)))
        .expect("register plugin in PluginSet");
    let config = config_for(&driver, Browser::Chrome, plugins)
        .into_builder()
        .ad_block_list(
            AdBlockList::from_hosts(["ads.example"])
                .expect("AdBlockList::from_hosts should succeed"),
        )
        .build()
        .expect("a valid config");
    let mut session = BrowserSession::connect(config)
        .await
        .expect("connect to endpoint");
    let library = blocklists(&driver)
        .first()
        .expect("slice should be non-empty")
        .clone();

    session
        .switch_to_new_window()
        .await
        .expect("switch to new window should succeed");
    assert_eq!(
        blocklists(&driver).last(),
        Some(&library),
        "the second window starts from the library's list"
    );
    session
        .switch_to_window("w1")
        .await
        .expect("switch to window should succeed");
    assert_eq!(
        blocklists(&driver).last(),
        Some(&[library, vec!["*.png".to_owned()]].concat())
    );
    session.quit().await.expect("quit session");
}

#[tokio::test]
async fn a_plugin_cannot_take_over_request_interception_through_chromedriver_either() {
    let driver = driver();
    let plugins = PluginSet::new()
        .with(Raw {
            name: "sends-fetch",
            commands: vec![("Fetch.enable", json!({}))],
        })
        .expect("register plugin in PluginSet");

    let error = BrowserSession::connect(config_for(&driver, Browser::Chrome, plugins))
        .await
        .expect_err("expected Err result");

    assert!(
        matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "sends-fetch"),
        "{error:?}"
    );
    assert!(error.to_string().contains("Fetch.enable"), "{error}");
    assert!(
        devtools(&driver)
            .iter()
            .all(|(method, _)| method != "Fetch.enable"),
        "it never reached the driver"
    );
}

#[tokio::test]
async fn a_session_launched_twice_from_one_set_gives_each_its_own_per_launch_plugins() {
    let driver = driver();
    let log = Log::default();
    let plugins = PluginSet::new()
        .with(PerLaunch {
            number: 0,
            issued: Arc::default(),
            log: log.clone(),
        })
        .expect("register plugin in PluginSet");
    let config = config_for(&driver, Browser::Chrome, plugins);

    let mut first = BrowserSession::connect(config.clone())
        .await
        .expect("connect to endpoint");
    let mut second = BrowserSession::connect(config)
        .await
        .expect("connect to endpoint");
    first.quit().await.expect("quit session");
    second.quit().await.expect("quit session");

    assert_eq!(
        entries(&log),
        ["#1 started", "#2 started", "#1 closed", "#2 closed"],
        "each session starts and closes its own instance"
    );
}

/// Numbered per launch, noting its own start and close.
struct PerLaunch {
    number: usize,
    issued: Arc<Mutex<usize>>,
    log: Log,
}

#[async_trait]
impl Plugin for PerLaunch {
    fn name(&self) -> &str {
        "per-launch"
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

    async fn on_browser(&self, _browser: &dyn BrowserHandle) -> Result<()> {
        self.log
            .lock()
            .expect("acquire mutex lock")
            .push(format!("#{} started", self.number));
        Ok(())
    }

    async fn on_close(&self) -> Result<()> {
        self.log
            .lock()
            .expect("acquire mutex lock")
            .push(format!("#{} closed", self.number));
        Ok(())
    }
}
