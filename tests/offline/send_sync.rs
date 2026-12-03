//! Compile-time pins of the traits the public handle and value types promise.
//!
//! C-SEND-SYNC and M-TYPES-SEND: a test moves a browser handle into `tokio::spawn`, shares one
//! across tasks and threads, and returns an error from a spawned task, so those types must be
//! `Send` and `Sync` (and `'static`: nothing borrows from the case that made it). C-DEBUG and
//! M-PUBLIC-DEBUG: every public type has `Debug`, and the main types are pinned here as well,
//! next to the `missing_debug_implementations` lint of `src/lib.rs`, which covers the rest.
//!
//! Nothing runs: a function that names a type in a bound compiles only when the type has the
//! traits, so the test is the compilation of this file. A change that puts a `Rc`, a `RefCell`
//! or a raw pointer in one of these types stops this file from compiling.

use std::fmt::Debug;

/// A type that a task may own (`Send`), that several tasks may share (`Sync`), that owns what
/// it uses (`'static`) and that prints for a failure message (`Debug`).
fn handle<T: Send + Sync + Debug + 'static>() {}

/// The same for a value that is also cloned and compared in tests.
fn value<T: Send + Sync + Debug + Clone + PartialEq + 'static>() {}

const _: fn() = || {
    handle::<seleniumbase_rs::BaseCase>();
    handle::<seleniumbase_rs::BrowserSession>();
    handle::<seleniumbase_rs::Element>();
    handle::<seleniumbase_rs::RunSettings>();
    handle::<seleniumbase_rs::api::deferred::DeferredAsserts>();
    value::<seleniumbase_rs::BrowserConfig>();
    handle::<seleniumbase_rs::BrowserConfigBuilder>();
    handle::<seleniumbase_rs::RunSettingsBuilder>();
    value::<seleniumbase_rs::Settings>();
    handle::<seleniumbase_rs::SettingsOverrides>();
    value::<seleniumbase_rs::RuntimeConfig>();
    value::<seleniumbase_rs::RetryPolicy>();
    value::<seleniumbase_rs::Browser>();
    value::<seleniumbase_rs::DriverMode>();
    handle::<seleniumbase_rs::sb_cdp::Browser>();
    handle::<seleniumbase_rs::sb_cdp::Page>();
    handle::<seleniumbase_rs::sb_cdp::Locator>();
    handle::<seleniumbase_rs::sb_cdp::BrowserContext>();
    handle::<seleniumbase_rs::sb_cdp::BrowserPool>();
    handle::<seleniumbase_rs::sb_cdp::Lease>();
    handle::<seleniumbase_rs::sb_cdp::SessionStore>();
    handle::<seleniumbase_rs::sb_cdp::Session>();
    handle::<seleniumbase_rs::sb_cdp::Cookies>();
    handle::<seleniumbase_rs::sb_cdp::Storage>();
    handle::<seleniumbase_rs::sb_cdp::Window>();
    handle::<seleniumbase_rs::sb_cdp::Emulation>();
    handle::<seleniumbase_rs::sb_cdp::Mouse>();
    handle::<seleniumbase_rs::sb_cdp::Keyboard>();
    handle::<seleniumbase_rs::sb_cdp::Human>();
    handle::<seleniumbase_rs::sb_cdp::LocatorExpect>();
    handle::<seleniumbase_rs::sb_cdp::PageExpect>();
    handle::<seleniumbase_rs::sb_cdp::HarRecorder>();
    handle::<seleniumbase_rs::sb_cdp::TraceRecorder>();
    handle::<seleniumbase_rs::sb_cdp::Interception>();
    handle::<seleniumbase_rs::sb_cdp::CdpInbox>();
    handle::<seleniumbase_rs::sb_cdp::StealthPlan>();
    handle::<seleniumbase_rs::sb_cdp::DevToolsEndpoint>();
    handle::<seleniumbase_rs::sb_cdp::LaunchOptions>();
    handle::<seleniumbase_rs::sb_cdp::LaunchOptionsBuilder>();
    value::<seleniumbase_rs::sb_cdp::PoolOptions>();
    handle::<seleniumbase_rs::sb_cdp::PoolOptionsBuilder>();
    value::<seleniumbase_rs::sb_cdp::PoolStats>();
    value::<seleniumbase_rs::sb_cdp::ContextOptions>();
    handle::<seleniumbase_rs::sb_cdp::ContextOptionsBuilder>();
    value::<seleniumbase_rs::sb_cdp::Point>();
    value::<seleniumbase_rs::sb_cdp::Rect>();
    value::<seleniumbase_rs::sb_cdp::PageInfo>();
    value::<seleniumbase_rs::sb_cdp::ElementInfo>();
    value::<seleniumbase_rs::sb_cdp::CdpRequest>();
    value::<seleniumbase_rs::Cookie>();
    value::<seleniumbase_rs::SameSite>();
    value::<seleniumbase_rs::api::recorder::RecordedCommand>();
    value::<seleniumbase_rs::utils::selectors::Selector>();
    value::<seleniumbase_rs::utils::selectors::SelectorRef<'static>>();
    handle::<seleniumbase_rs::SeleniumBaseError>();
    handle::<seleniumbase_rs::DriverError>();
    handle::<seleniumbase_rs::sb_cdp::TransportError>();
    value::<seleniumbase_rs::Fingerprint>();
    handle::<seleniumbase_rs::FingerprintBuilder>();
    handle::<seleniumbase_rs::FingerprintError>();
    value::<seleniumbase_rs::StealthPolicy>();
    value::<seleniumbase_rs::ProxyConfig>();
    value::<seleniumbase_rs::CapturedFingerprint>();
    value::<seleniumbase_rs::sb_cdp::WcagLevel>();
    value::<seleniumbase_rs::sb_cdp::AccessibilityImpact>();
    value::<seleniumbase_rs::sb_cdp::AccessibilitySource>();
    value::<seleniumbase_rs::sb_cdp::AccessibilityOptions>();
    handle::<seleniumbase_rs::sb_cdp::AccessibilityOptionsBuilder>();
    value::<seleniumbase_rs::sb_cdp::AccessibilityReport>();
    value::<seleniumbase_rs::sb_cdp::AccessibilityViolation>();
    value::<seleniumbase_rs::sb_cdp::AccessibilityNode>();
    value::<seleniumbase_rs::sb_cdp::AccessibilityCheck>();
    value::<seleniumbase_rs::sb_cdp::AccessibilityRuleSummary>();
};

/// The WebDriver engine: the case a test owns, its session and its configuration.
#[test]
fn the_webdriver_engine_handles_are_send_and_sync() {
    let settings = seleniumbase_rs::RunSettings::builder()
        .headless(true)
        .build();
    let returned = std::thread::spawn(move || settings)
        .join()
        .expect("worker thread returns RunSettings");
    assert!(returned.headless);
}

/// The configuration and the settings are built on one thread and read on another.
#[test]
fn the_configuration_types_are_send_and_sync() {
    let config = seleniumbase_rs::BrowserConfig::default();
    let settings = seleniumbase_rs::Settings::default();
    let policy = seleniumbase_rs::RetryPolicy::default();
    let returned = std::thread::spawn(move || (config, settings, policy))
        .join()
        .expect("worker thread returns configuration types");
    assert_eq!(returned.0.browser, seleniumbase_rs::Browser::Chrome);
    assert_eq!(returned.2, seleniumbase_rs::RetryPolicy::default());
}

/// The pure CDP engine: the handles are cheap to clone and every clone is usable on any task.
#[test]
fn the_pure_cdp_handles_are_send_and_sync() {
    let endpoint = seleniumbase_rs::sb_cdp::DevToolsEndpoint::new("127.0.0.1", 9222);
    let cloned = endpoint.clone();
    let returned = std::thread::spawn(move || cloned)
        .join()
        .expect("worker thread returns cloned endpoint");
    assert!(format!("{returned:?}").contains("9222"));
}

/// The options of the pure CDP engine and the plain values its calls take and return.
#[test]
fn the_pure_cdp_values_are_send_and_sync() {
    use seleniumbase_rs::sb_cdp;

    let options = sb_cdp::PoolOptions::builder().max_browsers(3).build();
    let req = sb_cdp::CdpRequest {
        id: 7,
        method: "Page.reload".to_owned(),
        params: serde_json::Value::Null,
        session_id: None,
    };
    let (ret_opts, ret_req) = std::thread::spawn(move || (options, req))
        .join()
        .expect("worker thread returns CDP values");
    assert_eq!(ret_req.id, 7);
    assert_eq!(ret_req.method, "Page.reload");
    assert!(format!("{ret_opts:?}").contains('3'));
}

/// A cookie and a recorded action cross tasks; an error comes back from a spawned task.
#[test]
fn the_value_types_a_task_returns_are_send_and_sync() {
    let cookie =
        seleniumbase_rs::Cookie::new("sid", "xyz").same_site(seleniumbase_rs::SameSite::Lax);
    let selector = seleniumbase_rs::utils::selectors::Selector::css("#login");
    let err = seleniumbase_rs::SeleniumBaseError::cdp_driver("boom");
    let (ret_cookie, ret_sel, ret_err) = std::thread::spawn(move || (cookie, selector, err))
        .join()
        .expect("worker thread returns value types");
    assert_eq!(ret_cookie.name, "sid");
    assert_eq!(ret_sel.as_str(), "#login");
    assert!(ret_err.to_string().contains("boom"));
}

/// The fingerprint is built once and handed to every browser of a pool.
#[test]
fn the_fingerprint_types_are_send_and_sync() {
    let policy = seleniumbase_rs::StealthPolicy::default();
    let fp = seleniumbase_rs::Fingerprint::builder().build();
    let (ret_policy, ret_fp) = std::thread::spawn(move || (policy, fp))
        .join()
        .expect("worker thread returns fingerprint types");
    assert_eq!(ret_policy, seleniumbase_rs::StealthPolicy::default());
    assert!(!format!("{ret_fp:?}").is_empty());
}

/// The fixtures of the `testing` feature are moved into the test body that `run` drives.
#[cfg(feature = "testing")]
const _: fn() = || {
    handle::<seleniumbase_rs::testing::Sb>();
    handle::<seleniumbase_rs::testing::SbCdp>();
};

#[cfg(feature = "testing")]
#[test]
fn the_test_fixtures_are_send_and_sync() {
    let sb = seleniumbase_rs::testing::Sb::new(seleniumbase_rs::Settings::default());
    let shown = std::thread::spawn(move || format!("{sb:?}"))
        .join()
        .expect("worker thread inspects Sb fixture");
    assert!(shown.starts_with("Sb {"), "{shown}");
}
