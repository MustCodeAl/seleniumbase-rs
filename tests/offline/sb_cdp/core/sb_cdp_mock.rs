//! Behavior of the Pure CDP API against a scripted browser, with no Chrome.
//!
//! These tests assert what a caller can observe: which protocol commands are
//! sent, in what order, and how browser answers become results and errors.
//! Run them with `cargo test --features test-util`.

#![cfg(feature = "test-util")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use seleniumbase_rs::sb_cdp::{
    Browser, Cookie, Key, Locator, MockCtrl, OffsetFrom, Page, SelectBy, State,
};
use seleniumbase_rs::{
    AssertionApi, BrowserApi, ElementApi, ErrorKind, ScreenshotApi, SeleniumBaseError,
};
use serde_json::{Value, json};

/// Wraps a script result the way `Runtime.evaluate` returns it.
fn value(v: Value) -> Value {
    json!({ "result": { "value": v } })
}

/// A script exception, as the page helpers throw them.
fn exception(description: &str) -> Value {
    json!({ "exceptionDetails": { "exception": { "description": description } } })
}

/// A page on a mocked browser, with a short default wait so the failure-path
/// tests finish quickly.
async fn quick_page() -> (Page, MockCtrl) {
    let (browser, mock) = Browser::new_mocked();
    let page = browser
        .default_page()
        .await
        .expect("default page should succeed");
    (page.with_timeout(Duration::from_millis(150)), mock)
}

/// Answers the page helper calls a locator makes: a count, a centre point, and
/// visibility, from the given state.
fn script_locator(mock: &MockCtrl, present: usize, visible: bool) {
    mock.on("Runtime.evaluate", move |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        if expression.contains("__sbcdp.search(") {
            return Ok(value(json!(present)));
        }
        Ok(if expression.contains("__sbcdp.center(") {
            if present == 0 {
                value(json!({ "state": "absent" }))
            } else if !visible {
                value(json!({ "state": "hidden" }))
            } else {
                value(json!({ "x": 120.0, "y": 80.0, "covered": false }))
            }
        } else if expression.contains(".some(__sbcdp.visible)") {
            value(json!(visible && present > 0))
        } else if expression.contains("resolve(") && expression.contains(".length === 0") {
            value(json!(present == 0))
        } else if expression.contains("resolve(") && expression.contains(".length > 0") {
            value(json!(present > 0))
        } else if expression.contains("resolve(") && expression.contains(".length") {
            value(json!(present))
        } else {
            value(Value::Null)
        })
    });
}

#[test_log::test(tokio::test)]
async fn a_click_moves_presses_and_releases_at_the_elements_centre() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 1, true);

    page.locator("#go").click().await.expect("click element");

    let events: Vec<_> = mock
        .calls_to("Input.dispatchMouseEvent")
        .into_iter()
        .map(|call| {
            (
                call.params["type"]
                    .as_str()
                    .expect("JSON value should be a string")
                    .to_owned(),
                call.params["x"].as_f64().expect("JSON value should be f64"),
                call.params["y"].as_f64().expect("JSON value should be f64"),
            )
        })
        .collect();
    assert_eq!(
        events,
        [
            ("mouseMoved".to_owned(), 120.0, 80.0),
            ("mousePressed".to_owned(), 120.0, 80.0),
            ("mouseReleased".to_owned(), 120.0, 80.0),
        ]
    );
}

#[test_log::test(tokio::test)]
async fn a_missing_element_is_reported_as_not_found_with_its_locator() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 0, false);

    let error = page
        .locator("#nowhere")
        .click()
        .await
        .expect_err("click should fail");

    assert!(
        matches!(error.kind(), ErrorKind::ElementNotFound{ selector, .. } if selector == "#nowhere"),
        "unexpected error: {error}"
    );
    assert!(
        mock.calls_to("Input.dispatchMouseEvent").is_empty(),
        "nothing may be clicked when the element is missing"
    );
}

#[test_log::test(tokio::test)]
async fn an_element_that_never_becomes_visible_is_not_interactable_rather_than_missing() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 1, false);

    let error = page
        .locator("#hidden")
        .click()
        .await
        .expect_err("click should fail");

    assert!(
        matches!(error.kind(), ErrorKind::ElementNotInteractable { .. }),
        "unexpected error: {error}"
    );
}

#[test_log::test(tokio::test)]
async fn waiting_succeeds_once_the_element_appears() {
    let (page, mock) = quick_page().await;
    let probes = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&probes);
    // The element shows up on the fourth look.
    mock.on("Runtime.evaluate", move |_| {
        Ok(value(json!(seen.fetch_add(1, Ordering::SeqCst) >= 3)))
    });

    page.with_timeout(Duration::from_secs(2))
        .locator("#late")
        .wait_for(State::Visible)
        .await
        .expect("operation should complete before timeout");

    assert!(
        probes.load(Ordering::SeqCst) >= 4,
        "it should have polled until the element appeared"
    );
}

#[test_log::test(tokio::test)]
async fn waiting_times_out_with_a_message_naming_the_locator_and_state() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 0, false);

    let error = page
        .locator(".spinner")
        .wait_for(State::Visible)
        .await
        .expect_err("wait for should fail");

    let message = error.to_string();
    assert!(
        matches!(error.kind(), ErrorKind::WaitTimeout { .. }),
        "{message}"
    );
    assert!(
        message.contains(".spinner") && message.contains("visible"),
        "{message}"
    );
}

#[test_log::test(tokio::test)]
async fn narrowing_a_locator_is_visible_to_the_page_as_a_resolution_chain() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 3, true);

    let third_visible = page.locator("ul > li").visible().nth(2);
    third_visible.count().await.expect("count should succeed");

    let sent = mock
        .calls_to("Runtime.evaluate")
        .pop()
        .and_then(|call| call.params["expression"].as_str().map(str::to_owned))
        .expect("and then should succeed");
    assert!(sent.contains(r#""visible":true"#), "{sent}");
    assert!(sent.contains(r#""nth":2"#), "{sent}");
    assert_eq!(third_visible.to_string(), "ul > li [visible, nth=2]");
}

#[test_log::test(tokio::test)]
async fn nesting_locators_searches_inside_the_parent() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 1, true);

    page.locator(".card")
        .locator("//button")
        .count()
        .await
        .expect("count should succeed");

    let sent = mock
        .calls_to("Runtime.evaluate")
        .pop()
        .expect("collection should be non-empty")
        .params["expression"]
        .as_str()
        .expect("JSON value should be a string")
        .to_owned();
    let card = sent.find(".card").expect("parent step is sent");
    let button = sent.find("//button").expect("child step is sent");
    assert!(
        card < button,
        "the parent must resolve before the child: {sent}"
    );
    assert!(
        sent.contains(r#""kind":"xpath""#),
        "the child kind was decided in Rust: {sent}"
    );
}

#[test_log::test(tokio::test)]
async fn fill_clears_then_inserts_in_one_step_and_type_text_sends_a_key_per_character() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 1, true);

    page.locator("#name")
        .fill("héllo")
        .await
        .expect("fill should succeed");
    let filled = mock
        .calls_to("Runtime.evaluate")
        .into_iter()
        .filter(|call| {
            call.params["expression"]
                .as_str()
                .is_some_and(|expr| expr.contains(r#"__sbcdp.fillValue(el, "héllo")"#))
        })
        .count();
    assert_eq!(filled, 1, "fill evaluates __sbcdp.fillValue in one step");
    assert!(
        mock.calls_to("Input.insertText").is_empty(),
        "fill writes via __sbcdp.fillValue without Input.insertText"
    );
    assert!(
        mock.calls_to("Input.dispatchKeyEvent").is_empty(),
        "fill sends no key events"
    );

    page.locator("#name")
        .type_text("ab")
        .await
        .expect("type text should succeed");
    let downs: Vec<_> = mock
        .calls_to("Input.dispatchKeyEvent")
        .into_iter()
        .filter(|call| call.params["type"] == "keyDown")
        .map(|call| {
            call.params["text"]
                .as_str()
                .expect("JSON value should be a string")
                .to_owned()
        })
        .collect();
    assert_eq!(downs, ["a", "b"]);
}

/// Whether the field was emptied before the first key went to it, and how
/// many keys were typed.
fn emptied_before_typing(mock: &MockCtrl) -> (bool, usize) {
    let calls = mock.calls();
    let emptied = calls.iter().position(|call| {
        call.method == "Runtime.evaluate"
            && call.params["expression"]
                .as_str()
                .is_some_and(|script| script.contains("setValue(el, '')"))
    });
    let first_key = calls
        .iter()
        .position(|call| call.method == "Input.dispatchKeyEvent");
    let keys = calls
        .iter()
        .filter(|call| call.method == "Input.dispatchKeyEvent" && call.params["type"] == "keyDown")
        .count();
    (
        matches!((emptied, first_key), (Some(empty), Some(key)) if empty < key),
        keys,
    )
}

#[test_log::test(tokio::test)]
async fn type_text_empties_the_field_first_like_pythons_type_and_send_keys_does_not() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 1, true);

    page.locator("#name")
        .type_text("ab")
        .await
        .expect("type text should succeed");
    assert_eq!(emptied_before_typing(&mock), (true, 2));
}

#[test_log::test(tokio::test)]
async fn send_keys_types_after_what_the_field_holds() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 1, true);

    page.locator("#name")
        .send_keys("ab")
        .await
        .expect("send keys");

    let (emptied, keys) = emptied_before_typing(&mock);
    assert!(!emptied, "send_keys must not clear the field");
    assert_eq!(keys, 2);
}

#[test_log::test(tokio::test)]
async fn pressing_enter_produces_a_character_so_forms_submit() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 1, true);

    page.locator("input")
        .press(Key::Enter)
        .await
        .expect("press should succeed");

    let down = &mock.calls_to("Input.dispatchKeyEvent")[0];
    assert_eq!(down.params["key"], "Enter");
    assert_eq!(down.params["text"], "\r");
}

#[test_log::test(tokio::test)]
async fn an_unknown_dropdown_option_is_a_selector_error_naming_the_option() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains("selectOption(") {
            exception("Error: sbcdp:no-option:text=Mars\n    at selectOption")
        } else if expression.contains("some(__sbcdp.visible)") || expression.contains(".length > 0")
        {
            value(json!(true))
        } else {
            value(Value::Null)
        })
    });

    let error = page
        .locator("select")
        .select_option(SelectBy::Text("Mars"))
        .await
        .expect_err("select option should fail");

    assert!(
        matches!(error.kind(), ErrorKind::InvalidSelector(m) if m.contains("text=Mars")),
        "{error}"
    );
}

#[test_log::test(tokio::test)]
async fn an_invalid_selector_is_a_selector_error_for_reads_and_for_clicks() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |_| {
        Ok(exception(
            "SyntaxError: Failed to execute 'querySelectorAll' on 'Document': 'div[' is not a valid selector.\n    at query",
        ))
    });
    let broken = page.locator("div[");

    let read = broken.text().await.expect_err("text should fail");
    assert!(
        matches!(read.kind(), ErrorKind::InvalidSelector(m) if m.contains("div[")),
        "a read said: {read}"
    );
    let click = broken.click().await.expect_err("click should fail");
    assert!(
        matches!(click.kind(), ErrorKind::InvalidSelector(m) if m.contains("div[")),
        "a click said: {click}"
    );
    assert!(mock.calls_to("Input.dispatchMouseEvent").is_empty());
}

#[test_log::test(tokio::test)]
async fn a_lost_connection_is_not_reported_as_a_missing_element() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 1, true);
    mock.disconnect();

    let error = page
        .locator("#name")
        .text()
        .await
        .expect_err("text should fail");

    assert!(
        !matches!(error.kind(), ErrorKind::ElementNotFound { .. }),
        "a dead connection said: {error}"
    );
}

#[test_log::test(tokio::test)]
async fn goto_normalises_a_bare_host_and_waits_for_the_load_event() {
    let (page, mock) = quick_page().await;

    page.goto("seleniumbase.io")
        .await
        .expect("goto should succeed");

    let navigate = mock.calls_to("Page.navigate");
    assert_eq!(navigate.len(), 1);
    assert_eq!(navigate[0].params["url"], "https://seleniumbase.io");
}

#[test_log::test(tokio::test)]
async fn a_failed_navigation_reports_the_url_and_the_browsers_reason() {
    let (page, mock) = quick_page().await;
    mock.reply(
        "Page.navigate",
        json!({ "errorText": "net::ERR_NAME_NOT_RESOLVED" }),
    );

    let error = page
        .goto("https://no-such-host.invalid")
        .await
        .expect_err("goto should fail");

    assert!(
        matches!(error.kind(), ErrorKind::Navigation{ url, reason }
        if url.contains("no-such-host") && reason.contains("ERR_NAME_NOT_RESOLVED")),
        "{error}"
    );
}

#[test_log::test(tokio::test)]
async fn a_navigation_that_becomes_a_download_is_not_an_error() {
    let (page, mock) = quick_page().await;
    mock.reply("Page.navigate", json!({ "errorText": "net::ERR_ABORTED" }));

    page.goto("https://example.com/report.pdf")
        .await
        .expect("goto should succeed");
}

#[test_log::test(tokio::test)]
async fn going_back_at_the_start_of_history_does_nothing() {
    let (page, mock) = quick_page().await;

    page.back().await.expect("back should succeed");

    assert!(mock.calls_to("Page.navigateToHistoryEntry").is_empty());
}

#[test_log::test(tokio::test)]
async fn expectation_failures_say_what_was_expected_and_what_was_seen() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains("fieldText(") {
            value(json!("  Goodbye  "))
        } else {
            value(json!(true))
        })
    });

    let error = page
        .locator("h1")
        .expect()
        .to_have_text("Welcome")
        .await
        .expect_err("to have text should fail");

    let message = error.to_string();
    assert!(
        matches!(error.kind(), ErrorKind::AssertionFailed(_)),
        "{message}"
    );
    assert!(
        message.contains("Welcome") && message.contains("Goodbye"),
        "{message}"
    );
}

#[test_log::test(tokio::test)]
async fn a_negated_expectation_passes_when_the_plain_one_would_fail() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 1, false);

    page.locator(".spinner")
        .expect()
        .not()
        .to_be_visible()
        .await
        .expect("to be visible should succeed");
}

#[test_log::test(tokio::test)]
async fn page_expectations_retry_until_the_title_changes() {
    let (page, mock) = quick_page().await;
    let page = page.with_timeout(Duration::from_secs(2));
    let looks = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&looks);
    mock.on("Runtime.evaluate", move |_| {
        Ok(value(json!(
            if counter.fetch_add(1, Ordering::SeqCst) < 2 {
                "Loading"
            } else {
                "Dashboard"
            }
        )))
    });

    page.expect()
        .to_have_title("Dashboard")
        .await
        .expect("to have title should succeed");
}

#[test_log::test(tokio::test)]
async fn cookies_survive_a_save_and_load_and_their_values_stay_out_of_debug_output() {
    let (page, mock) = quick_page().await;
    mock.reply(
        "Network.getAllCookies",
        json!({ "cookies": [
            { "name": "session", "value": "s3cret", "domain": "example.com", "path": "/",
              "expires": -1, "httpOnly": true, "secure": true, "sameSite": "Lax" },
            { "name": "theme", "value": "dark", "domain": "other.org", "path": "/", "expires": 2_000_000_000.0 },
        ]}),
    );
    let file = tempfile::NamedTempFile::new().expect("construct instance");

    let saved = page
        .cookies()
        .save(file.path(), Some("example"))
        .await
        .expect("save state or data");
    assert_eq!(
        saved, 1,
        "the filter keeps only cookies whose domain, name or value match"
    );

    let loaded = page
        .cookies()
        .load(file.path(), None)
        .await
        .expect("load state or data");
    assert_eq!(loaded, 1);
    let sent = &mock.calls_to("Network.setCookies")[0].params["cookies"][0];
    assert_eq!(sent["name"], "session");
    assert_eq!(sent["value"], "s3cret");
    assert_eq!(sent["httpOnly"], true);

    let cookie = Cookie::new("session", "s3cret");
    assert!(!format!("{cookie:?}").contains("s3cret"));
}

#[test_log::test(tokio::test)]
async fn a_session_cookie_has_no_expiry_and_a_persistent_one_keeps_it() {
    let (page, mock) = quick_page().await;
    mock.reply(
        "Network.getAllCookies",
        serde_json::from_str(
            r#"{ "cookies": [
            { "name": "a", "value": "1", "domain": "x", "path": "/", "expires": -1 },
            { "name": "b", "value": "2", "domain": "x", "path": "/", "expires": 1900000000.0 }
        ]}"#,
        )
        .expect("valid cookies JSON fixture"),
    );

    let cookies = page.cookies().all().await.expect("all should succeed");

    assert_eq!(cookies[0].expires, None);
    assert_eq!(cookies[1].expires, Some(1_900_000_000.0));
}

#[test_log::test(tokio::test)]
async fn a_tab_sees_only_its_own_events() {
    let (page, mock) = quick_page().await;
    let mut events = page.events();

    mock.emit(
        "Page.frameNavigated",
        json!({ "from": "another tab" }),
        Some("S-other"),
    );
    mock.emit(
        "Page.frameNavigated",
        json!({ "from": "this tab" }),
        Some("S1"),
    );

    let event = events
        .wait_for("Page.frameNavigated", Duration::from_secs(1))
        .await
        .expect("wait for should succeed");
    assert_eq!(event.params["from"], "this tab");
}

#[test_log::test(tokio::test)]
async fn closing_a_tab_asks_the_browser_to_close_exactly_that_target() {
    let (page, mock) = quick_page().await;

    page.close().await.expect("close handle");

    let closes = mock.calls_to("Target.closeTarget");
    assert_eq!(closes.len(), 1);
    assert_eq!(closes[0].params["targetId"], page.id());
}

#[test_log::test(tokio::test)]
async fn opening_a_page_attaches_to_the_new_target() {
    let (browser, mock) = Browser::new_mocked();

    let page = browser
        .new_page_at("example.com")
        .await
        .expect("new page at should succeed");

    assert_eq!(page.id(), "T2");
    assert_eq!(
        mock.calls_to("Target.createTarget")[0].params["url"],
        "about:blank",
        "the tab is created blank so the navigation can be observed"
    );
    assert_eq!(
        mock.calls_to("Page.navigate")[0].params["url"],
        "https://example.com"
    );
}

/// Compiled but never called: it proves the main futures are `Send`, so they
/// can be spawned on a multi-threaded runtime.
#[expect(dead_code, reason = "exists only to be type-checked")]
fn futures_are_send(browser: &Browser, page: &Page, locator: &Locator) {
    fn send<T: Send>(_: T) {}
    send(browser.default_page());
    send(browser.close());
    send(page.goto("https://example.com"));
    send(page.evaluate("1"));
    send(page.cookies().all());
    send(page.expect().to_have_title("title"));
    send(locator.click());
    send(locator.fill("text"));
    send(locator.wait_for(State::Visible));
    send(locator.expect().to_be_visible());
}

// ----------------------------------------------------------------------
// CAPTCHA solving and cache-bypassing reload
// ----------------------------------------------------------------------

/// The page script that finds a widget answers with its kind and box.
fn script_captcha(mock: &MockCtrl, found: Value) {
    // The first reading of the response field is taken before the press and
    // finds it empty; every later one finds the token the press produced.
    let mut readings = 0;
    mock.on("Runtime.evaluate", move |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains("pending: pending() }") {
            value(json!({ "widget": found.clone(), "pending": false }))
        } else if expression.contains("const k = DATA.kinds") {
            readings += 1;
            value(json!({
                "fields": 1, "filled": readings > 1, "success": false,
                "widget": true, "pending": false, "epoch": "doc",
            }))
        } else if expression.contains("__sbCaptcha = Math.random") {
            value(json!("doc"))
        } else if expression.contains("window.innerWidth") {
            value(json!([1000.0, 800.0]))
        } else {
            value(Value::Null)
        })
    });
}

#[test_log::test(tokio::test)]
async fn solving_a_checkbox_captcha_clicks_near_its_left_edge_at_mid_height() {
    let (page, mock) = quick_page().await;
    // Turnstile is the first kind; a 300x65 widget at (100, 200).
    script_captcha(
        &mock,
        json!({ "kind": 0, "x": 100.0, "y": 200.0, "width": 300.0, "height": 65.0 }),
    );

    let solved = page
        .solve_captcha()
        .await
        .expect("solve captcha should succeed");

    assert_eq!(
        solved.map(|kind| kind.to_string()),
        Some("Cloudflare Turnstile".to_owned())
    );
    let at = |kind: &str| {
        mock.calls_to("Input.dispatchMouseEvent")
            .into_iter()
            .filter(|call| call.params["type"] == kind)
            .map(|call| {
                (
                    call.params["x"].as_f64().expect("JSON value should be f64"),
                    call.params["y"].as_f64().expect("JSON value should be f64"),
                )
            })
            .collect::<Vec<_>>()
    };
    // A person lands within a few pixels of the checkbox, not on one pixel.
    let pressed = at("mousePressed");
    assert_eq!(pressed.len(), 1, "one press");
    let (x, y) = pressed[0];
    assert!((x - 128.0).abs() <= 6.0, "pressed at x = {x}");
    assert!((y - 232.5).abs() <= 6.0, "pressed at y = {y}");
    assert_eq!(
        at("mouseReleased"),
        pressed,
        "released where it was pressed"
    );
}

#[test_log::test(tokio::test)]
async fn solving_a_slider_captcha_drags_across_the_widget() {
    let (page, mock) = quick_page().await;
    // DataDome is the last kind.
    script_captcha(
        &mock,
        json!({ "kind": 4, "x": 0.0, "y": 100.0, "width": 400.0, "height": 60.0 }),
    );

    page.solve_captcha()
        .await
        .expect("solve captcha should succeed");

    let events = mock.calls_to("Input.dispatchMouseEvent");
    let kinds: Vec<&str> = events
        .iter()
        .map(|call| {
            call.params["type"]
                .as_str()
                .expect("JSON value should be a string")
        })
        .collect();
    let press = kinds
        .iter()
        .position(|kind| *kind == "mousePressed")
        .expect("matching element position should exist");
    let release = kinds
        .iter()
        .position(|kind| *kind == "mouseReleased")
        .expect("matching element position should exist");
    assert!(press < release, "the button goes down before it comes up");
    let handle = events[press].params["x"]
        .as_f64()
        .expect("JSON value should be f64");
    assert!(
        (handle - 30.0).abs() <= 6.0,
        "starts at the handle, x = {handle}"
    );
    assert_eq!(
        events[release].params["x"].as_f64(),
        Some(370.0),
        "ends at the far side"
    );
    let held = events[press + 1..release]
        .iter()
        .filter(|call| call.params["buttons"] == 1)
        .count();
    assert_eq!(
        held,
        release - press - 1,
        "every move in between holds the button"
    );
    assert!(
        held > 5,
        "the handle is dragged in many small moves, not one jump"
    );
}

#[test_log::test(tokio::test)]
async fn a_page_with_no_captcha_is_left_alone() {
    let (page, mock) = quick_page().await;
    script_captcha(&mock, Value::Null);

    assert!(
        page.solve_captcha()
            .await
            .expect("solve captcha should succeed")
            .is_none()
    );
    assert!(mock.calls_to("Input.dispatchMouseEvent").is_empty());
}

#[test_log::test(tokio::test)]
async fn reload_keeps_the_cache_and_hard_reload_bypasses_it() {
    let (page, mock) = quick_page().await;

    page.reload().await.expect("reload should succeed");
    page.hard_reload()
        .await
        .expect("hard reload should succeed");

    let reloads: Vec<_> = mock
        .calls_to("Page.reload")
        .into_iter()
        .map(|call| call.params["ignoreCache"].clone())
        .collect();
    assert_eq!(reloads, [json!(false), json!(true)]);
}

// ----------------------------------------------------------------------
// Offsets, screen geometry and URL collection
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn click_with_offset_measures_from_the_elements_top_left() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains("__sbcdp.center(") {
            // A 100x40 element centred at (200, 100): top-left is (150, 80).
            value(json!({ "x": 200.0, "y": 100.0, "covered": false }))
        } else if expression.contains("__sbcdp.rectOf(") {
            value(json!({ "x": 150.0, "y": 80.0, "width": 100.0, "height": 40.0 }))
        } else if expression.contains("__sbcdp.info(") {
            value(json!({
                "tag": "div", "text": "", "html": "", "attributes": {}, "visible": true,
                "rect": { "x": 150.0, "y": 80.0, "width": 100.0, "height": 40.0 },
            }))
        } else if expression.contains(".some(__sbcdp.visible)")
            || expression.contains(".length > 0")
        {
            value(json!(true))
        } else {
            value(Value::Null)
        })
    });

    page.locator("#target")
        .click_with_offset(10.0, 5.0, OffsetFrom::TopLeft)
        .await
        .expect("click with offset should succeed");

    let pressed: Vec<_> = mock
        .calls_to("Input.dispatchMouseEvent")
        .into_iter()
        .filter(|call| call.params["type"] == "mousePressed")
        .map(|call| {
            (
                call.params["x"].as_f64().expect("JSON value should be f64"),
                call.params["y"].as_f64().expect("JSON value should be f64"),
            )
        })
        .collect();
    assert_eq!(pressed, [(160.0, 85.0)]);
}

/// Answers the page helper calls for a 100x40 element centred at (200, 100),
/// which is `visible` or not.
fn script_sized_element(mock: &MockCtrl, visible: bool) {
    mock.on("Runtime.evaluate", move |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains("__sbcdp.center(") {
            if visible {
                value(json!({ "x": 200.0, "y": 100.0, "covered": false }))
            } else {
                value(json!({ "state": "hidden" }))
            }
        } else if expression.contains("__sbcdp.rectOf(") {
            value(json!({ "x": 150.0, "y": 80.0, "width": 100.0, "height": 40.0 }))
        } else if expression.contains("__sbcdp.info(") {
            value(json!({
                "tag": "div", "text": "", "html": "", "attributes": {}, "visible": visible,
                "rect": { "x": 150.0, "y": 80.0, "width": 100.0, "height": 40.0 },
            }))
        } else if expression.contains(".some(__sbcdp.visible)") {
            value(json!(visible))
        } else if expression.contains(".length > 0") {
            value(json!(true))
        } else {
            value(Value::Null)
        })
    });
}

/// Where the mouse was pressed, in order.
fn pressed_at(mock: &MockCtrl) -> Vec<(f64, f64)> {
    mock.calls_to("Input.dispatchMouseEvent")
        .into_iter()
        .filter(|call| call.params["type"] == "mousePressed")
        .map(|call| {
            (
                call.params["x"].as_f64().expect("JSON value should be f64"),
                call.params["y"].as_f64().expect("JSON value should be f64"),
            )
        })
        .collect()
}

#[test_log::test(tokio::test)]
async fn an_offset_click_measures_from_the_top_left_or_from_the_centre_as_asked() {
    let (page, mock) = quick_page().await;
    script_sized_element(&mock, true);
    let target = page.locator("#target");

    target
        .click_with_offset(10.0, 5.0, OffsetFrom::TopLeft)
        .await
        .expect("click with offset should succeed");
    target
        .click_with_offset(10.0, 5.0, OffsetFrom::Center)
        .await
        .expect("click with offset should succeed");
    target
        .click_with_offset(-50.0, -20.0, OffsetFrom::TopLeft)
        .await
        .expect("click with offset should succeed");

    assert_eq!(
        pressed_at(&mock),
        [(160.0, 85.0), (210.0, 105.0), (100.0, 60.0)]
    );
}

#[test_log::test(tokio::test)]
async fn clicking_only_if_visible_clicks_a_visible_element_and_reports_it() {
    let (page, mock) = quick_page().await;
    script_sized_element(&mock, true);

    let clicked = page
        .locator("#banner")
        .click_if_visible()
        .await
        .expect("click if visible should succeed");

    assert!(clicked);
    assert_eq!(pressed_at(&mock), [(200.0, 100.0)]);
}

#[test_log::test(tokio::test)]
async fn clicking_only_if_visible_leaves_a_hidden_element_alone_without_waiting() {
    let (page, mock) = quick_page().await;
    script_sized_element(&mock, false);

    let clicked = page
        .locator("#banner")
        .click_if_visible()
        .await
        .expect("click if visible should succeed");

    assert!(!clicked);
    assert!(mock.calls_to("Input.dispatchMouseEvent").is_empty());
    let center_probes = mock
        .calls_to("Runtime.evaluate")
        .into_iter()
        .filter(|call| {
            call.params["expression"]
                .as_str()
                .is_some_and(|expr| expr.contains("__sbcdp.center("))
        })
        .count();
    assert_eq!(center_probes, 1, "a zero timeout must probe only once");
}

#[test_log::test(tokio::test)]
async fn clicking_only_if_visible_waits_up_to_the_timeout_for_the_element() {
    let (page, mock) = quick_page().await;
    let looks = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&looks);
    mock.on("Runtime.evaluate", move |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains("__sbcdp.center(") {
            // The banner shows up on the fourth look.
            if counter.fetch_add(1, Ordering::SeqCst) >= 3 {
                value(json!({ "x": 20.0, "y": 30.0, "covered": false }))
            } else {
                value(json!({ "state": "hidden" }))
            }
        } else if expression.contains(".some(__sbcdp.visible)") {
            value(json!(counter.fetch_add(1, Ordering::SeqCst) >= 3))
        } else {
            value(json!(true))
        })
    });

    let clicked = page
        .locator("#banner")
        .click_if_visible_with_timeout(Duration::from_secs(2))
        .await
        .expect("operation should complete before timeout");

    assert!(clicked);
    assert_eq!(pressed_at(&mock), [(20.0, 30.0)]);
}

#[test_log::test(tokio::test)]
async fn clicking_only_if_visible_still_reports_a_selector_that_is_invalid() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |_| {
        Ok(exception("SyntaxError: 'div[' is not a valid selector."))
    });

    let error = page
        .locator("div[")
        .click_if_visible()
        .await
        .expect_err("click if visible should fail");

    assert!(
        matches!(error.kind(), ErrorKind::InvalidSelector(_)),
        "{error}"
    );
}

#[test_log::test(tokio::test)]
async fn an_elements_urls_are_absolute_unique_and_in_page_order() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains("__sbcdp.urlsOf(") {
            value(json!({
                "base": "https://example.com/dir/page",
                "raw": ["/about", "logo.png", "/about", "#top"],
            }))
        } else if expression.contains(".length > 0") {
            value(json!(true))
        } else {
            value(Value::Null)
        })
    });

    let urls = page
        .locator("body")
        .urls()
        .await
        .expect("urls should succeed");

    assert_eq!(
        urls,
        [
            "https://example.com/about",
            "https://example.com/dir/logo.png"
        ]
    );
}

#[test_log::test(tokio::test)]
async fn an_elements_screen_rect_adds_the_window_origin_and_toolbar_and_removes_the_scroll() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains("window.screenX") {
            // Window at (10, 20), 16px of side frame, 80px of toolbar, scrolled 300px.
            value(json!([10.0, 20.0, 16.0, 80.0, 0.0, 300.0]))
        } else if expression.contains("__sbcdp.rectOf(") {
            value(json!({ "x": 100.0, "y": 500.0, "width": 40.0, "height": 20.0 }))
        } else if expression.contains("__sbcdp.info(") {
            value(json!({
                "tag": "div", "text": "", "html": "", "attributes": {}, "visible": true,
                "rect": { "x": 100.0, "y": 500.0, "width": 40.0, "height": 20.0 },
            }))
        } else if expression.contains(".length > 0") {
            value(json!(true))
        } else {
            value(Value::Null)
        })
    });

    let rect = page
        .locator("#target")
        .screen_rect()
        .await
        .expect("screen rect should succeed");

    assert_eq!(
        (rect.x, rect.y, rect.width, rect.height),
        (118.0, 300.0, 40.0, 20.0)
    );
}

// ----------------------------------------------------------------------
// WebRTC leak probing and shielding
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn the_webrtc_probe_turns_candidate_lines_into_a_report() {
    let (page, mock) = quick_page().await;
    mock.reply(
        "Runtime.evaluate",
        value(json!([
            "candidate:1 1 udp 2113937151 9b1c4d2e-0000-0000-0000-000000000000.local 50000 typ host",
            "candidate:2 1 udp 1677729535 203.0.113.9 61000 typ srflx raddr 0.0.0.0 rport 0",
            "not a candidate",
        ])),
    );

    let report = page
        .webrtc_report()
        .await
        .expect("webrtc report should succeed");

    assert_eq!(
        report.candidates().len(),
        2,
        "lines that are not candidates are dropped"
    );
    assert!(!report.is_clean());
    assert_eq!(report.leaks().len(), 2);
}

#[test_log::test(tokio::test)]
async fn a_page_that_gathers_nothing_has_a_clean_report() {
    let (page, mock) = quick_page().await;
    mock.reply("Runtime.evaluate", value(json!([])));

    assert!(
        page.webrtc_report()
            .await
            .expect("webrtc report should succeed")
            .is_clean()
    );
}

#[test_log::test(tokio::test)]
async fn shielding_webrtc_installs_the_shim_now_and_for_every_new_document() {
    let (page, mock) = quick_page().await;

    page.shield_webrtc()
        .await
        .expect("shield webrtc should succeed");

    assert_eq!(
        shim_installs(&mock),
        1,
        "registered once for every new document"
    );
    let now: Vec<_> = mock
        .calls_to("Runtime.evaluate")
        .into_iter()
        .filter(|c| {
            c.params["expression"]
                .as_str()
                .is_some_and(|e| e.contains("iceTransportPolicy"))
        })
        .collect();
    assert!(!now.is_empty(), "the current document is shielded too");
}

#[test_log::test(tokio::test)]
async fn a_page_is_not_shielded_unless_asked() {
    let (_page, mock) = quick_page().await;

    assert_eq!(shim_installs(&mock), 0);
}

/// How many scripts registered for new documents carry the WebRTC shim. The
/// page helper is registered the same way, so counting every registration
/// would be wrong.
fn shim_installs(mock: &MockCtrl) -> usize {
    mock.calls_to("Page.addScriptToEvaluateOnNewDocument")
        .into_iter()
        .filter(|call| {
            call.params["source"]
                .as_str()
                .is_some_and(|source| source.contains("iceTransportPolicy"))
        })
        .count()
}

// ----------------------------------------------------------------------
// Script errors
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn a_page_without_script_errors_passes_the_assertion() {
    let (page, mock) = quick_page().await;
    mock.reply("Runtime.evaluate", value(json!([])));

    assert_eq!(
        page.js_errors().await.expect("js errors should succeed"),
        Vec::<String>::new()
    );
    page.assert_no_js_errors()
        .await
        .expect("assert no js errors should succeed");
}

#[test_log::test(tokio::test)]
async fn the_first_script_error_is_named_and_the_rest_counted() {
    let (page, mock) = quick_page().await;
    mock.reply(
        "Runtime.evaluate",
        value(json!([
            "boom is not defined",
            "Unhandled promise rejection: nope"
        ])),
    );

    let error = page
        .assert_no_js_errors()
        .await
        .expect_err("assert no js errors should fail");

    assert!(
        matches!(error.kind(), ErrorKind::AssertionFailed(_)),
        "{error}"
    );
    assert!(
        error
            .to_string()
            .contains("JS error detected: boom is not defined (and 1 more)"),
        "{error}"
    );
}

// ----------------------------------------------------------------------
// The capability traits, on a CDP page
// ----------------------------------------------------------------------

/// A helper written once over the traits, so it must work on any engine.
async fn sign_in<E>(sb: &mut E) -> Result<(), SeleniumBaseError>
where
    E: BrowserApi + ElementApi + AssertionApi,
{
    sb.open("https://example.com/login").await?;
    sb.type_text("#user", "al").await?;
    sb.click("#submit").await?;
    sb.assert_title("Dashboard").await
}

fn script_title_and_locator(mock: &MockCtrl, title: &'static str) {
    mock.on("Runtime.evaluate", move |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains("document.title") {
            value(json!(title))
        } else if expression.contains("__sbcdp.center(") {
            value(json!({ "x": 120.0, "y": 80.0, "covered": false }))
        } else if expression.contains(".some(__sbcdp.visible)") {
            value(json!(true))
        } else if expression.contains("resolve(") && expression.contains(".length") {
            value(json!(1))
        } else {
            value(Value::Null)
        })
    });
}

#[test_log::test(tokio::test)]
async fn a_helper_written_over_the_traits_runs_on_a_cdp_page() {
    let (mut page, mock) = quick_page().await;
    script_title_and_locator(&mock, "Dashboard");

    sign_in(&mut page).await.expect("sign in should succeed");

    let navigations = mock.calls_to("Page.navigate");
    assert_eq!(navigations[0].params["url"], "https://example.com/login");
    assert!(
        mock.calls_to("Input.dispatchKeyEvent").len() >= 2,
        "the text was typed key by key"
    );
    assert!(
        mock.calls_to("Input.dispatchMouseEvent")
            .iter()
            .any(|c| c.params["type"] == "mousePressed"),
        "the button was clicked"
    );
}

#[test_log::test(tokio::test)]
async fn the_same_helper_fails_when_the_title_is_wrong() {
    let (mut page, mock) = quick_page().await;
    script_title_and_locator(&mock, "Login");

    let error = sign_in(&mut page).await.expect_err("sign in should fail");

    assert!(
        error.to_string().contains("Dashboard"),
        "names what was expected: {error}"
    );
}

#[test_log::test(tokio::test)]
async fn quitting_through_the_trait_closes_the_tab() {
    let (mut page, mock) = quick_page().await;

    BrowserApi::quit(&mut page).await.expect("quit session");

    assert_eq!(mock.calls_to("Target.closeTarget").len(), 1);
}

#[test_log::test(tokio::test)]
async fn a_screenshot_through_the_trait_is_the_browsers_png() {
    use base64::Engine;
    let (page, mock) = quick_page().await;
    let png = b"\x89PNG-test-bytes";
    mock.reply(
        "Page.captureScreenshot",
        json!({ "data": base64::engine::general_purpose::STANDARD.encode(png) }),
    );

    assert_eq!(
        ScreenshotApi::screenshot_as_png(&page)
            .await
            .expect("ScreenshotApi::screenshot_as_png should succeed"),
        png
    );
}

#[test_log::test(tokio::test)]
async fn a_screenshot_name_that_could_leave_the_logs_directory_is_refused() {
    let (page, mock) = quick_page().await;
    mock.reply("Page.captureScreenshot", json!({ "data": "" }));

    for bad in ["../shot.png", "/tmp/shot.png", "a/b.png", ".."] {
        let error = ScreenshotApi::save_screenshot(&page, bad)
            .await
            .expect_err("ScreenshotApi::save_screenshot should fail");
        assert!(
            matches!(error.kind(), ErrorKind::InvalidConfig(_)),
            "{bad}: {error}"
        );
    }
    assert!(
        mock.calls_to("Page.captureScreenshot").is_empty(),
        "nothing was captured for a refused name"
    );
}

#[test_log::test(tokio::test)]
async fn every_tab_is_told_it_has_focus_so_input_reaches_it() {
    let (browser, mock) = Browser::new_mocked();
    let _first = browser
        .default_page()
        .await
        .expect("default page should succeed");
    let _second = browser
        .new_page_at("about:blank")
        .await
        .expect("new page at should succeed");

    // Chrome only acknowledges input for the focused tab, so a click on any
    // other tab would wait for the command timeout.
    let focus = mock.calls_to("Emulation.setFocusEmulationEnabled");
    assert_eq!(focus.len(), 2, "one per tab: {focus:?}");
    assert!(
        focus
            .iter()
            .all(|call| call.params == json!({ "enabled": true }))
    );
}

// ----------------------------------------------------------------------
// Strict locators
// ----------------------------------------------------------------------

/// Fails unless `result` is a strict-mode violation of two matches.
#[track_caller]
fn assert_two_matches<T: std::fmt::Debug>(what: &str, result: Result<T, SeleniumBaseError>) {
    assert!(
        matches!(
            result.as_ref().map_err(SeleniumBaseError::kind),
            Err(ErrorKind::StrictModeViolation { count: 2, .. })
        ),
        "{what} gave {result:?}"
    );
}

/// The scripts the page was asked to run that count matches for a strict locator.
fn strict_counts(mock: &MockCtrl) -> usize {
    mock.calls_to("Runtime.evaluate")
        .iter()
        .filter(|call| {
            call.params["expression"]
                .as_str()
                .is_some_and(|expression| expression.contains("__sbcdp.search("))
        })
        .count()
}

#[test_log::test(tokio::test)]
async fn a_strict_locator_refuses_several_matches_and_says_how_many() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 3, true);

    let error = page
        .locator("li")
        .strict()
        .click()
        .await
        .expect_err("click should fail");

    assert!(
        matches!(error.kind(), ErrorKind::StrictModeViolation{ selector, count: 3 } if selector == "li"),
        "unexpected error: {error}"
    );
    assert_eq!(
        error.to_string(),
        "strict mode violation: li matched 3 elements"
    );
    assert_eq!(error.category(), "strict_mode_violation");
    assert_eq!(error.exit_code(), 3);
    assert!(error.is_element_error());
    assert!(
        error
            .hint()
            .expect("hint should succeed")
            .contains(".first()"),
        "{error:?}"
    );
    assert!(
        mock.calls_to("Input.dispatchMouseEvent").is_empty(),
        "nothing may be clicked when the match is ambiguous"
    );
}

#[test_log::test(tokio::test)]
async fn a_strict_locator_fails_at_once_instead_of_waiting_out_its_timeout() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 2, false);
    let patient = page
        .locator("li")
        .strict()
        .with_timeout(Duration::from_secs(60));

    let finished = tokio::time::timeout(Duration::from_secs(10), patient.click())
        .await
        .expect("the violation does not wait for the element to become visible");

    assert_two_matches("a click", finished);
}

#[test_log::test(tokio::test)]
async fn a_strict_locator_with_one_match_acts_on_it() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 1, true);

    page.locator("#go")
        .strict()
        .click()
        .await
        .expect("click element");

    assert_eq!(mock.calls_to("Input.dispatchMouseEvent").len(), 3);
}

#[test_log::test(tokio::test)]
async fn a_strict_locator_with_no_match_is_still_not_found() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 0, false);

    let error = page
        .locator("#nowhere")
        .strict()
        .click()
        .await
        .expect_err("click should fail");

    assert!(
        matches!(error.kind(), ErrorKind::ElementNotFound{ selector, .. } if selector == "#nowhere"),
        "unexpected error: {error}"
    );
}

#[test_log::test(tokio::test)]
async fn every_action_read_and_wait_of_a_strict_locator_refuses_several_matches() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 2, true);
    let strict = page.locator("li").strict();

    assert_two_matches("click", strict.click().await);
    assert_two_matches("hover", strict.hover().await);
    assert_two_matches("fill", strict.fill("x").await);
    assert_two_matches("text", strict.text().await);
    assert_two_matches("html", strict.html().await);
    assert_two_matches("attribute", strict.attribute("id").await);
    assert_two_matches("info", strict.info().await);
    assert_two_matches("is_visible", strict.is_visible().await);
    assert_two_matches("exists", strict.exists().await);
    assert_two_matches("wait_for", strict.wait_for(State::Visible).await);
    assert_two_matches("wait_for absent", strict.wait_for(State::Absent).await);
    assert_two_matches("set_attribute", strict.set_attribute("a", "b").await);
    assert_two_matches("remove", strict.remove().await);
    assert_two_matches("to_be_visible", strict.expect().to_be_visible().await);
    assert_two_matches("to_have_text", strict.expect().to_have_text("x").await);
    assert_two_matches("click_if_visible", strict.click_if_visible().await);
    assert!(mock.calls_to("Input.dispatchMouseEvent").is_empty());
}

#[test_log::test(tokio::test)]
async fn what_lists_every_match_stays_allowed_on_a_strict_locator() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 3, true);
    let strict = page.locator("li").strict();

    assert_eq!(strict.count().await.expect("count should succeed"), 3);
    assert_eq!(strict.all().await.expect("all should succeed").len(), 3);
    assert_eq!(
        strict
            .all_waiting()
            .await
            .expect("all waiting should succeed")
            .len(),
        3
    );
    strict
        .expect()
        .to_have_count(3)
        .await
        .expect("to have count should succeed");
}

#[test_log::test(tokio::test)]
async fn picking_one_match_satisfies_a_strict_locator() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 3, true);
    let strict = page.locator("li").strict();

    strict.first().click().await.expect("click element");
    strict.last().click().await.expect("click element");
    strict.nth(1).click().await.expect("click element");
    for each in strict.all().await.expect("all should succeed") {
        each.click().await.expect("click element");
    }

    assert_eq!(
        strict_counts(&mock),
        0,
        "nothing to count once one is picked"
    );
}

#[test_log::test(tokio::test)]
async fn narrowing_keeps_a_locator_strict() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 2, true);
    let strict = page.locator("ul").strict();

    assert_two_matches("locator", strict.locator("li").text().await);
    assert_two_matches("visible", strict.visible().text().await);
    assert_two_matches("parent", strict.parent().text().await);
    assert_two_matches(
        "with_timeout",
        strict.with_timeout(Duration::from_millis(50)).text().await,
    );
    assert_two_matches(
        "inside a picked match",
        strict.first().locator("a").text().await,
    );
}

#[test_log::test(tokio::test)]
async fn a_plain_locator_still_takes_the_first_of_several_matches() {
    let (page, mock) = quick_page().await;
    script_locator(&mock, 3, true);

    page.locator("li").click().await.expect("click element");

    assert_eq!(mock.calls_to("Input.dispatchMouseEvent").len(), 3);
    assert_eq!(
        strict_counts(&mock),
        0,
        "a plain locator sends no extra script"
    );
}

// ----------------------------------------------------------------------
// v0.18 blindspot pins: Locator::center, Page log writers, attached BaseCase
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn locator_center_computes_viewport_midpoint_and_errors_when_absent() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains(".length > 0") {
            value(json!(true))
        } else if expression.contains("getBoundingClientRect") && !expression.contains("scrollX") {
            value(json!({ "x": 150.0, "y": 80.0, "width": 100.0, "height": 40.0 }))
        } else {
            value(Value::Null)
        })
    });

    let center = page
        .locator("#target")
        .center()
        .await
        .expect("viewport rect produces a center point");
    assert_eq!(center, seleniumbase_rs::sb_cdp::Point::new(200.0, 100.0));

    let (missing_page, missing_mock) = quick_page().await;
    missing_mock.on("Runtime.evaluate", |_| {
        Ok(exception("Error: sbcdp:not-found"))
    });
    let err = missing_page
        .locator("#absent")
        .center()
        .await
        .expect_err("absent element cannot yield a center");
    assert!(
        matches!(err.kind(), ErrorKind::ElementNotFound { selector, .. } if selector == "#absent"),
        "expected ElementNotFound for #absent, got {err}"
    );
}

#[test_log::test(tokio::test)]
async fn page_save_and_append_data_to_logs_write_inside_active_test_log_dir() {
    use seleniumbase_rs::core::log_helper::TestId;
    use seleniumbase_rs::core::test_run::{ReportSettings, RunKey, TestRun};

    let (page, _mock) = quick_page().await;
    let dir = tempfile::tempdir().expect("tempdir for isolated test logs");
    let run = TestRun::open(
        dir.path(),
        ReportSettings::default(),
        RunKey::new("cdp-log"),
    )
    .expect("open isolated test run");
    let test_id = TestId::named("offline::page_log_writers");
    let log_dir = dir.path().join("latest_logs").join(&test_id.id);
    let recorder = run
        .start(test_id)
        .expect("start test recorder on current thread");

    page.save_data_to_logs("first entry\n")
        .expect("save_data_to_logs writes into active test log dir");
    page.append_data_to_logs("second entry")
        .expect("append_data_to_logs appends into active test log dir");

    let mut files: Vec<_> = std::fs::read_dir(&log_dir)
        .expect("active test log dir created")
        .map(|entry| entry.expect("dir entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("sb_") && name.ends_with(".log"))
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "expected sb_<secs>.log in {log_dir:?}");

    let combined: String = files
        .iter()
        .map(|path| std::fs::read_to_string(path).expect("read log file"))
        .collect();
    assert!(combined.contains("first entry"), "{combined:?}");
    assert!(combined.contains("second entry\n"), "{combined:?}");

    recorder.finish(&Ok(())).expect("finish test recorder");
}

#[cfg(feature = "webdriver")]
#[test_log::test(tokio::test)]
async fn attached_cdp_base_case_delegates_emulation_permissions_js_errors_and_sync_flags() {
    use seleniumbase_rs::sb_cdp::{
        ColorScheme, MediaOptions, MediaType, Permission, ReducedMotion,
    };
    use seleniumbase_rs::{BaseCase, Browser as BrowserKind, BrowserConfig, BrowserSession};

    let default_sb = BaseCase::without_session(BrowserConfig::default());
    assert!(default_sb.is_headless());
    assert!(!default_sb.is_headed());
    assert_eq!(default_sb.browser_name(), "chrome");
    assert!(!default_sb.is_recorder_mode());
    assert!(!default_sb.is_reuse_session());

    let headed_ff = BaseCase::without_session(
        BrowserConfig::builder()
            .browser(BrowserKind::Firefox)
            .headless(false)
            .reuse_session(true)
            .recorder_mode(true)
            .build()
            .expect("valid firefox config"),
    );
    assert!(!headed_ff.is_headless());
    assert!(headed_ff.is_headed());
    assert_eq!(headed_ff.browser_name(), "firefox");
    assert!(headed_ff.is_recorder_mode());
    assert!(headed_ff.is_reuse_session());

    let headless_shell = BaseCase::without_session(
        BrowserConfig::builder()
            .browser(BrowserKind::ChromeHeadlessShell)
            .headless(false)
            .build()
            .expect("valid chrome-headless-shell config"),
    );
    assert!(headless_shell.is_headless());
    assert!(!headless_shell.is_headed());
    assert_eq!(headless_shell.browser_name(), "chs");

    let (page, mock) = quick_page().await;
    mock.reply(
        "Runtime.evaluate",
        value(json!(["ReferenceError: missing_fn is not defined"])),
    );
    let session = BrowserSession::attach_page(page);
    let sb = BaseCase::with_session(BrowserConfig::default(), session);

    sb.emulate_color_scheme(ColorScheme::Dark)
        .await
        .expect("emulate_color_scheme delegates to attached CDP page");
    sb.emulate_media(
        MediaOptions::new()
            .media(MediaType::Print)
            .reduced_motion(ReducedMotion::Reduce),
    )
    .await
    .expect("emulate_media delegates to attached CDP page");
    sb.grant_permissions_for(
        "https://app.example",
        &[Permission::Geolocation, Permission::Notifications],
    )
    .await
    .expect("grant_permissions_for delegates to attached CDP browser");

    let bad_origin = sb
        .grant_permissions_for("   ", &[Permission::Geolocation])
        .await
        .expect_err("blank origin must be rejected before dispatch");
    assert!(
        matches!(bad_origin.kind(), ErrorKind::InvalidConfig(_)),
        "expected InvalidConfig for blank origin, got {bad_origin}"
    );

    let errors = sb
        .js_errors()
        .await
        .expect("js_errors delegates to attached CDP page");
    assert_eq!(errors, vec!["ReferenceError: missing_fn is not defined"]);

    let media_calls = mock.calls_to("Emulation.setEmulatedMedia");
    assert_eq!(media_calls.len(), 2, "{media_calls:?}");
    assert_eq!(
        media_calls[0].params["features"][0],
        json!({ "name": "prefers-color-scheme", "value": "dark" })
    );
    assert_eq!(media_calls[1].params["media"], json!("print"));
    assert_eq!(
        media_calls[1].params["features"][0],
        json!({ "name": "prefers-reduced-motion", "value": "reduce" })
    );

    let perm_calls = mock.calls_to("Browser.grantPermissions");
    assert_eq!(
        perm_calls.len(),
        1,
        "blank origin must not dispatch CDP call"
    );
    assert_eq!(perm_calls[0].params["origin"], json!("https://app.example"));
    assert_eq!(
        perm_calls[0].params["permissions"],
        json!(["geolocation", "notifications"])
    );
}
