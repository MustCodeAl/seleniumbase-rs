//! `BaseCase` and `BrowserSession` with reuse on, against the mock WebDriver
//! of `webdriver_support`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use crate::BaseCase;
use crate::api::base_case::webdriver_support::{MockWebDriver, Reply, Seen};
use crate::base::config::{Browser, BrowserConfig, server_url_for_joins};
use crate::browser::reuse::{crumbs, parse_crumbs, reset, set_crumbs};
use crate::error::ErrorKind;

fn method_and_path(request: &Seen) -> (&str, &str) {
    (request.method.as_str(), request.path.as_str())
}

/// A mock browser with the windows `windows`.
fn mock_with_windows(windows: &'static [&'static str]) -> MockWebDriver {
    MockWebDriver::start(
        json!({ "browserName": "chrome" }),
        move |request| match method_and_path(request) {
            ("GET", "/window/handles") => Reply::Value(json!(windows)),
            _ => Reply::Value(Value::Null),
        },
    )
}

/// A configuration that reuses browsers of `driver`. The server's address
/// is part of the key, so the tests do not share browsers with each other.
fn reusing(driver: &MockWebDriver) -> BrowserConfig {
    // Most of these tests look at how a browser is cleaned, cookies included,
    // which is what crumbs ask for; the process-wide setting is on for all of
    // them, and `cookies_are_kept_unless_crumbs_are_on` calls `reset` itself.
    const CLEAR_COOKIES: bool = true;
    const REUSE_SESSION: bool = true;
    set_crumbs(CLEAR_COOKIES);
    let mut config = BrowserConfig::builder()
        .webdriver_url(driver.url())
        .reuse_session(REUSE_SESSION)
        .build()
        .expect("a valid config");
    config.session.auto_start_driver = false;
    config
}

fn new_session_requests(driver: &MockWebDriver) -> usize {
    driver
        .requests("/session")
        .iter()
        .filter(|request| request.method == "POST")
        .count()
}

fn ended_sessions(driver: &MockWebDriver) -> usize {
    driver
        .requests("")
        .iter()
        .filter(|request| request.method == "DELETE")
        .count()
}

/// Runs `work` on a Tokio runtime of its own on another thread, as a second
/// `#[tokio::test]` would.
fn on_another_runtime<T, F, Fut>(work: F) -> T
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = T>,
    T: Send + 'static,
{
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build instance")
            .block_on(work())
    })
    .join()
    .expect("join worker thread")
}

#[tokio::test]
async fn a_second_case_on_another_runtime_attaches_to_the_first_browser() {
    let driver = mock_with_windows(&["w1"]);
    let config = reusing(&driver);

    let first_config = config.clone();
    let first_id = on_another_runtime(move || async move {
        let mut first = BaseCase::new(first_config)
            .await
            .expect("construct instance");
        let id = first.session_id();
        first.quit().await.expect("quit session");
        id
    });
    let before = driver.all_requests().len();

    let mut second = BaseCase::new(config).await.expect("construct instance");
    assert_eq!(second.session_id(), first_id);
    second.quit().await.expect("quit session");

    assert_eq!(
        new_session_requests(&driver),
        1,
        "only the first case starts a browser"
    );
    assert_eq!(
        ended_sessions(&driver),
        0,
        "quitting gives the browser back"
    );
    let sent: Vec<(String, String)> = driver.all_requests()[before..]
        .iter()
        .map(|r| (r.method.clone(), r.path.clone()))
        .collect();
    let at = |method: &str, path: &str| {
        sent.iter()
            .position(|(m, p)| m == method && p == path)
            .unwrap_or_else(|| panic!("{method} {path} was not sent: {sent:?}"))
    };
    let (dismiss, windows, cookies, storage, blank) = (
        at("POST", "/alert/dismiss"),
        at("GET", "/window/handles"),
        at("POST", "/goog/cdp/execute"),
        at("POST", "/execute/sync"),
        at("POST", "/url"),
    );
    assert!(
        dismiss < windows && windows < cookies && cookies < storage && storage < blank,
        "{sent:?}"
    );
    let requests = driver.all_requests();
    let cdp = &requests[before + cookies];
    assert_eq!(cdp.body["cmd"], "Network.clearBrowserCookies");
    assert_eq!(requests[before + blank].body["url"], "about:blank");
}

#[tokio::test]
async fn every_window_but_the_first_is_closed() {
    let driver = mock_with_windows(&["w1", "w2", "w3"]);
    let config = reusing(&driver);
    BaseCase::new(config.clone())
        .await
        .expect("construct instance")
        .quit()
        .await
        .expect("quit session");
    let before = driver.all_requests().len();

    let mut second = BaseCase::new(config).await.expect("construct instance");
    second.quit().await.expect("quit session");

    let windows: Vec<String> = driver.all_requests()[before..]
        .iter()
        .filter(|r| r.path == "/window" && r.method != "GET")
        .map(|r| match r.method.as_str() {
            "DELETE" => "close".to_owned(),
            _ => format!("to {}", r.body["handle"].as_str().unwrap_or_default()),
        })
        .collect();
    assert_eq!(windows, ["to w2", "close", "to w3", "close", "to w1"]);
}

/// `reset` run by hand on a new session of `driver`, with `crumbs` as given.
async fn reset_by_hand(driver: &MockWebDriver, config: &BrowserConfig, crumbs: bool) {
    crate::install_tls_provider();
    let url = server_url_for_joins(driver.url());
    let web = thirtyfour::WebDriver::new(url, thirtyfour::DesiredCapabilities::chrome())
        .await
        .expect("construct instance");
    reset(&web, config, crumbs).await.expect("reset state");
}

#[tokio::test]
async fn cookies_are_kept_unless_crumbs_are_on() {
    let driver = mock_with_windows(&["w1"]);
    let config = reusing(&driver);

    reset_by_hand(&driver, &config, false).await;
    assert!(
        driver.requests("/goog/cdp/execute").is_empty(),
        "no cookie is deleted without crumbs"
    );
    assert!(
        driver
            .requests("/cookie")
            .iter()
            .all(|r| r.method != "DELETE")
    );
    for on in ["1", "true", "Yes", "ON"] {
        assert!(
            parse_crumbs(Some(on)).expect("parse crumbs should succeed"),
            "{on}"
        );
    }
    for off in ["0", "false", "No", "off"] {
        assert!(
            !parse_crumbs(Some(off)).expect("parse crumbs should succeed"),
            "{off}"
        );
    }
    let error = parse_crumbs(Some("maybe")).expect_err("parse crumbs should fail");
    assert!(
        matches!(error.kind(), ErrorKind::InvalidConfig(m)
        if m.contains("SB_CRUMBS") && m.contains("maybe")),
        "{error:?}"
    );
    set_crumbs(true);
    assert!(crumbs(), "the setting of the process wins");
}

#[tokio::test]
async fn a_firefox_session_deletes_cookies_through_webdriver() {
    let driver =
        MockWebDriver::start(
            json!({ "browserName": "firefox" }),
            |request| match method_and_path(request) {
                ("GET", "/window/handles") => Reply::Value(json!(["w1"])),
                _ => Reply::Value(Value::Null),
            },
        );
    let config = reusing(&driver)
        .into_builder()
        .browser(Browser::Firefox)
        .build()
        .expect("a valid config");
    BaseCase::new(config.clone())
        .await
        .expect("construct instance")
        .quit()
        .await
        .expect("quit session");
    BaseCase::new(config)
        .await
        .expect("construct instance")
        .quit()
        .await
        .expect("quit session");

    assert_eq!(new_session_requests(&driver), 1);
    assert!(
        driver
            .requests("/cookie")
            .iter()
            .any(|r| r.method == "DELETE")
    );
    assert!(driver.requests("/goog/cdp/execute").is_empty());
}

#[tokio::test]
async fn two_cases_at_once_get_two_browsers_which_are_both_kept() {
    let driver = mock_with_windows(&["w1"]);
    let config = reusing(&driver);

    let mut first = BaseCase::new(config.clone())
        .await
        .expect("construct instance");
    let mut second = BaseCase::new(config.clone())
        .await
        .expect("construct instance");
    assert_eq!(
        new_session_requests(&driver),
        2,
        "the first browser is held"
    );
    first.quit().await.expect("quit session");
    second.quit().await.expect("quit session");

    let mut third = BaseCase::new(config.clone())
        .await
        .expect("construct instance");
    let mut fourth = BaseCase::new(config).await.expect("construct instance");
    assert_eq!(new_session_requests(&driver), 2, "both browsers are reused");
    third.quit().await.expect("quit session");
    fourth.quit().await.expect("quit session");
    assert_eq!(ended_sessions(&driver), 0);
}

#[tokio::test]
async fn a_browser_that_no_longer_answers_is_closed_and_replaced() {
    let gone = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&gone);
    let closed = std::sync::Arc::new(tokio::sync::Notify::new());
    let closed_hook = std::sync::Arc::clone(&closed);
    let driver = MockWebDriver::start(json!({}), move |request| match method_and_path(request) {
        ("GET", "/window/handles") if flag.load(Ordering::SeqCst) => {
            Reply::Error(404, "invalid session id")
        }
        ("GET", "/window/handles") => Reply::Value(json!(["w1"])),
        ("DELETE", _) => {
            closed_hook.notify_one();
            Reply::Value(Value::Null)
        }
        _ => Reply::Value(Value::Null),
    });
    let config = reusing(&driver);
    BaseCase::new(config.clone())
        .await
        .expect("construct instance")
        .quit()
        .await
        .expect("quit session");
    gone.store(true, Ordering::SeqCst);

    let mut second = BaseCase::new(config).await.expect("construct instance");
    assert_eq!(
        new_session_requests(&driver),
        2,
        "a new browser replaces it"
    );
    // The broken one is closed in the background.
    if ended_sessions(&driver) == 0 {
        tokio::time::timeout(Duration::from_secs(10), closed.notified())
            .await
            .expect("broken session closed in background");
    }
    assert_eq!(ended_sessions(&driver), 1);
    second.quit().await.expect("quit session");
}

#[tokio::test]
async fn a_case_that_is_dropped_gives_its_browser_back() {
    let driver = mock_with_windows(&["w1"]);
    let config = reusing(&driver);
    {
        let case = BaseCase::new(config.clone())
            .await
            .expect("construct instance");
        assert_eq!(new_session_requests(&driver), 1);
        assert!(case.timeout() > Duration::ZERO);
    }
    BaseCase::new(config)
        .await
        .expect("construct instance")
        .quit()
        .await
        .expect("quit session");
    assert_eq!(new_session_requests(&driver), 1);
    assert_eq!(ended_sessions(&driver), 0);
}

#[tokio::test]
async fn without_reuse_every_case_starts_and_ends_its_own_session() {
    let driver = mock_with_windows(&["w1"]);
    let config = reusing(&driver)
        .into_builder()
        .reuse_session(false)
        .build()
        .expect("a valid config");
    BaseCase::new(config.clone())
        .await
        .expect("construct instance")
        .quit()
        .await
        .expect("quit session");
    BaseCase::new(config)
        .await
        .expect("construct instance")
        .quit()
        .await
        .expect("quit session");
    assert_eq!(new_session_requests(&driver), 2);
    assert_eq!(ended_sessions(&driver), 2);
}

#[tokio::test]
async fn an_extra_driver_is_never_shared() {
    let driver = mock_with_windows(&["w1"]);
    let config = reusing(&driver);
    let mut sb = BaseCase::new(config.clone())
        .await
        .expect("construct instance");
    sb.new_driver().await.expect("new driver should succeed");
    sb.quit().await.expect("quit session");
    assert_eq!(
        ended_sessions(&driver),
        1,
        "the extra driver's own session ends"
    );
    drop(sb);
    // The first browser was parked, held, and is given back when the case
    // is dropped; it is reused next.
    BaseCase::new(config)
        .await
        .expect("construct instance")
        .quit()
        .await
        .expect("quit session");
    assert_eq!(new_session_requests(&driver), 2);
}
