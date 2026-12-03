//! The WebDriver-side types and the JSON values, imported from `seleniumbase_rs` alone.
//!
//! The manifest of this crate lists neither `thirtyfour` nor `serde_json`. The assertions
//! also show that the types are the ones the API itself uses: the raw element behind an
//! `Element` is the `WebElement` of `seleniumbase_rs::drivers`, and `json!` of
//! `seleniumbase_rs::json` reads a W3C cookie object as the `Cookie` that `BaseCase::add_cookie`
//! takes.

use std::time::Duration;

use seleniumbase_rs::browser::options::CapabilityOverrides;
use seleniumbase_rs::drivers::{WebDriver, WebDriverError, WebElement};
use seleniumbase_rs::json::{Value, from_value, json};
use seleniumbase_rs::{
    BaseCase, BrowserSession, Cookie, DriverErrorKind, Element, ErrorKind, Key, NetworkThrottle,
    SameSite, SelectBy, SeleniumBaseError,
};

const _: fn() = || {
    // Naming the functions is enough: they compile without `thirtyfour` in the manifest.
    let _ = what_a_test_writes_with_an_element;
    let _ = what_a_test_writes_with_the_raw_driver;
};

#[test]
fn an_element_and_the_types_around_it_come_from_our_crate() {
    assert_ne!(SelectBy::Text("Two"), SelectBy::Value("2"));
    assert_ne!(Key::Enter, Key::Tab);
}

#[test]
fn the_raw_driver_of_a_session_comes_from_our_crate() {
    let config = seleniumbase_rs::BrowserConfig::default();
    let error = std::any::type_name::<WebDriver>();
    assert!(error.contains("WebDriver"), "{error}");
    let _ = config;
}

/// What a test writes for a call that `BrowserSession` has no method for: `webdriver()` gives
/// the `drivers::WebDriver` (an error, not a panic, for a session without one), and a failed call
/// on it is a `drivers::WebDriverError`, which `?` turns into the error type of the crate.
async fn what_a_test_writes_with_the_raw_driver(
    session: &BrowserSession,
) -> seleniumbase_rs::Result<()> {
    let raw: &WebDriver = session.webdriver()?;
    println!("{}", raw.title().await?);
    Ok(())
}

/// What a test of the WebDriver engine writes with an element: `Element`, `Key` and
/// `SelectBy` are at the crate root, the raw element is `drivers::WebElement`, and a
/// selector is a plain string.
async fn what_a_test_writes_with_an_element(element: &Element) -> seleniumbase_rs::Result<()> {
    element.find(".remove").await?.click().await?;
    element.press(Key::Enter).await?;
    element.select_option(SelectBy::Text("Two")).await?;
    let raw: &WebElement = element.as_webdriver_element().expect("a WebDriver element");
    println!("{} is {}", element, raw.element_id());
    Ok(())
}

#[test]
fn capabilities_of_a_custom_launch_are_given_with_our_types() {
    // Python's `--cap-string`: extra capabilities as JSON, given to the configuration. No
    // capability type of `thirtyfour` is named.
    let caps =
        CapabilityOverrides::from_text(r#"{"goog:chromeOptions": {"args": ["--headless=new"]}}"#)
            .expect("JSON capabilities");
    assert!(caps.keys().any(|key| key == "goog:chromeOptions"));
    let _config = seleniumbase_rs::BrowserConfig::builder()
        .capabilities(caps)
        .build()
        .expect("a valid config");
}

#[test]
fn a_network_throttle_is_built_and_set_from_our_crate() {
    let slow = NetworkThrottle {
        latency: Duration::from_millis(400),
        download: Some(200_000),
        ..NetworkThrottle::default()
    };
    assert_eq!(slow.latency, Duration::from_millis(400));
    assert_ne!(slow, NetworkThrottle::default());
    // Naming the function is enough: it compiles without `thirtyfour` in the manifest.
    let _what_a_test_writes = what_a_test_writes_with_a_throttle;
}

/// What a test writes to slow the network, cut it off and put it back: the type is at the
/// crate root and the default is the connection as it is.
async fn what_a_test_writes_with_a_throttle(sb: &BaseCase) -> seleniumbase_rs::Result<()> {
    sb.set_network_throttle(&NetworkThrottle {
        latency: Duration::from_millis(400),
        ..NetworkThrottle::default()
    })
    .await?;
    sb.set_network_throttle(&NetworkThrottle {
        offline: true,
        ..NetworkThrottle::default()
    })
    .await?;
    sb.set_network_throttle(&NetworkThrottle::default()).await
}

#[test]
fn a_webdriver_error_becomes_the_error_type_and_its_kind_is_read_without_thirtyfour() {
    let error = SeleniumBaseError::from(WebDriverError::FatalError("gone".to_owned()));
    assert!(error.to_string().contains("gone"));
    // The kind is read from our own enum: no `thirtyfour` item is named.
    assert!(
        matches!(error.kind(), ErrorKind::WebDriver(driver) if driver.kind() == DriverErrorKind::Other),
        "{error:?}"
    );
}

#[test]
fn the_json_macro_makes_the_value_the_api_trades_in() {
    let object: Value = json!({ "name": "session", "value": "abc123" });
    assert_eq!(object["name"], "session");
    assert_eq!(object["value"], json!("abc123"));
}

#[test]
fn a_w3c_cookie_object_reads_as_the_cookie_the_api_takes() {
    let cookie: Cookie = from_value(json!({
        "name": "session", "value": "abc123", "expiry": 4_102_444_800_i64, "sameSite": "Lax"
    }))
    .expect("a W3C cookie object");
    assert_eq!(cookie.path, "/");
    assert_eq!(cookie.expires, Some(4_102_444_800.0));
    assert_eq!(cookie.same_site, Some(SameSite::Lax));
}

/// What a test writes with a cookie: the type is at the crate root, and the same one goes in and
/// comes out. Naming the function is enough: it compiles without `thirtyfour` in the manifest.
async fn what_a_test_writes_with_a_cookie(sb: &BaseCase) -> seleniumbase_rs::Result<()> {
    sb.add_cookie(&Cookie::new("session", "abc123").http_only(true))
        .expiry(true)
        .await?;
    if let Some(cookie) = sb.cookie("session").await? {
        println!("{cookie:?}");
    }
    for cookie in sb.cookies().await? {
        println!("{} expires {:?}", cookie.name, cookie.expires);
    }
    Ok(())
}

const _: fn() = || {
    let _ = what_a_test_writes_with_a_cookie;
};

#[test]
fn the_cookie_calls_come_from_our_crate() {
    let cookie = Cookie::new("session", "abc123").http_only(true);
    assert_eq!(cookie.name, "session");
    assert!(cookie.http_only);
}
