//! Pure CDP behaviour that the parity audit of `parity/api.toml` found missing
//! or different from Python SeleniumBase, checked against a scripted browser.
//!
//! Each test names the `sb.cdp` method it covers. No Chrome is needed; run them
//! with `cargo test --features test-util --test offline sb_cdp_parity_mock`.

#![cfg(feature = "test-util")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions, MockCtrl, Page, Permission};
use seleniumbase_rs::utils::selectors::{Selector, TextMatching};
use serde_json::{Value, json};

/// Wraps a script result the way `Runtime.evaluate` returns it.
fn value(v: Value) -> Value {
    json!({ "result": { "value": v } })
}

/// A page on a mocked browser, with a short default wait.
async fn quick_page() -> (Page, MockCtrl) {
    let (browser, mock) = Browser::new_mocked();
    let page = browser
        .default_page()
        .await
        .expect("default page should succeed");
    (page.with_timeout(Duration::from_millis(200)), mock)
}

/// The expressions sent to `Runtime.evaluate`, oldest first, without the
/// helper script or headless UA probe that opening a page installs.
fn evaluated(mock: &MockCtrl) -> Vec<String> {
    mock.calls_to("Runtime.evaluate")
        .into_iter()
        .filter_map(|call| call.params["expression"].as_str().map(str::to_owned))
        .filter(|expression| {
            !expression.contains("window.__sbcdp = {") && expression != "navigator.userAgent"
        })
        .collect()
}

/// Makes every `Runtime.evaluate` answer with `answer`.
fn answer_every_script_with(mock: &MockCtrl, answer: Value) {
    mock.reply("Runtime.evaluate", value(answer));
}

// ----------------------------------------------------------------------
// find_element_by_text, find_elements_by_text, click_link, :contains()
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn a_contains_selector_is_sent_to_the_page_as_xpath() {
    let (page, mock) = quick_page().await;
    answer_every_script_with(&mock, json!(1));

    page.locator("button:contains(\"Go on\")")
        .count()
        .await
        .expect("count should succeed");

    let sent = evaluated(&mock)
        .pop()
        .expect("collection should be non-empty");
    assert!(sent.contains(r#""kind":"xpath""#), "{sent}");
    assert!(sent.contains("//button[contains(., 'Go on')]"), "{sent}");
}

#[test_log::test(tokio::test)]
async fn a_role_selector_is_sent_to_the_page_as_a_path_from_the_context_node() {
    let (page, mock) = quick_page().await;
    answer_every_script_with(&mock, json!(1));

    // The locator of a page and a step below another one send the same path:
    // `.//` is the descendants of the context node, which is the document for the page.
    page.locator(Selector::role(
        "button",
        Some("Save"),
        TextMatching::Contains,
    ))
    .count()
    .await
    .expect("count should succeed");
    page.locator("form")
        .locator(Selector::role(
            "button",
            Some("Save"),
            TextMatching::Contains,
        ))
        .count()
        .await
        .expect("count should succeed");

    let sent = evaluated(&mock);
    let role = r#""kind":"xpath","value":".//*[@role='button' or "#;
    assert!(sent[sent.len() - 2].contains(role), "{sent:?}");
    assert!(sent[sent.len() - 1].contains(role), "{sent:?}");
}

#[test_log::test(tokio::test)]
async fn an_xpath_with_a_branch_at_the_root_is_sent_to_the_page_to_stay_inside_its_scope() {
    let (page, mock) = quick_page().await;
    answer_every_script_with(&mock, json!(1));

    // An XPath is evaluated from the root of the document whatever its context
    // node is, for every branch of a union, a group and a call of `id()` that
    // starts there, so the page script must keep what such a path finds inside
    // the elements before it. A path that starts at the context node, wherever
    // a `//` or a `|` stands, needs nothing of the kind.
    let rooted = [
        "//button",
        ".//p | //button",
        "(.//p | //button)[1]",
        "id('outside')",
    ];
    let inside = [
        ".//p",
        ".//p | .//button",
        ".//a[@title='x | //y']",
        "parent::div",
    ];
    for xpath in rooted.iter().chain(inside.iter()) {
        page.locator("#panel")
            .locator(Selector::xpath(*xpath))
            .count()
            .await
            .expect("count should succeed");

        let sent = evaluated(&mock)
            .pop()
            .expect("collection should be non-empty");
        let step = format!(
            r#"{{"selector":{{"kind":"xpath","value":{}}},"visible":false,"nth":null,"last":false,"confine":{}}}"#,
            json!(xpath),
            rooted.contains(xpath)
        );
        assert!(sent.contains(&step), "{xpath}: {sent}");
    }

    // A CSS step is never confined by path.
    page.locator("#panel")
        .locator("p")
        .count()
        .await
        .expect("count should succeed");
    let sent = evaluated(&mock)
        .pop()
        .expect("collection should be non-empty");
    assert!(sent.contains(r#""confine":false"#), "{sent}");
    assert!(!sent.contains(r#""confine":true"#), "{sent}");
}

#[test]
fn a_contains_selector_is_read_as_xpath_at_lookup_and_plain_css_stays_css() {
    let written = Selector::from("span:contains(\"Championship\")");
    // Construction keeps the text as written; the lookup form is the XPath.
    assert_eq!(written, Selector::css("span:contains(\"Championship\")"));
    assert_eq!(
        written.lookup_form().into_owned(),
        Selector::xpath(".//span[contains(., 'Championship')]")
    );
    assert_eq!(
        Selector::from("div.card > a"),
        Selector::css("div.card > a")
    );
    assert_eq!(
        Selector::from("div.card > a").lookup_form().into_owned(),
        Selector::css("div.card > a")
    );
}

#[test_log::test(tokio::test)]
async fn a_locator_shows_the_selector_as_written_and_the_page_gets_xpath() {
    let (page, mock) = quick_page().await;
    answer_every_script_with(&mock, json!(1));

    let locator = page.locator("button:contains(\"Go on\")");
    locator.count().await.expect("count should succeed");

    // `Display` is what errors and reports show: the text the user wrote.
    assert_eq!(locator.to_string(), "button:contains(\"Go on\")");
    let sent = evaluated(&mock)
        .pop()
        .expect("collection should be non-empty");
    assert!(sent.contains(r#""kind":"xpath""#), "{sent}");
    assert!(!sent.contains(":contains("), "{sent}");
}

#[test]
fn a_selector_buf_may_be_matched_by_another_crate_with_a_catch_all_arm() {
    // `Selector` is `#[non_exhaustive]`: from here, outside the crate, a
    // `match` needs the `_` arm, which is what lets a kind be added later.
    let kind = |selector: &Selector| match selector {
        Selector::Css(_) => "css",
        Selector::XPath(_) => "xpath",
        Selector::LinkText(_) | Selector::PartialLinkText(_) => "link",
        _ => "other",
    };
    assert_eq!(kind(&Selector::from("#a")), "css");
    assert_eq!(kind(&Selector::from("//a")), "xpath");
    assert_eq!(kind(&Selector::from("link=a")), "link");
}

#[test]
fn text_selectors_find_any_element_not_only_links() {
    assert_eq!(
        Selector::containing_text("Sign in", Some("button")),
        Selector::xpath(".//button[contains(normalize-space(.), 'Sign in')]")
    );
    // Without a tag the innermost element that holds the text is meant, so the
    // page's <html> and <body> do not match.
    assert_eq!(
        Selector::containing_text("Sign in", None),
        Selector::xpath(".//*[text()[contains(normalize-space(.), 'Sign in')]]")
    );
}

#[test]
fn text_selectors_collapse_white_space_and_quote_awkward_text() {
    assert_eq!(
        Selector::containing_text("Sign \n   in", Some("a")),
        Selector::xpath(".//a[contains(normalize-space(.), 'Sign in')]")
    );
    assert_eq!(
        Selector::containing_text("it's", Some("p")),
        Selector::xpath(".//p[contains(normalize-space(.), \"it's\")]")
    );
    // A tag that is not a name cannot smuggle XPath in.
    assert_eq!(
        Selector::containing_text("x", Some("a] | //b[")),
        Selector::containing_text("x", None)
    );
}

// ----------------------------------------------------------------------
// evaluate, execute_script
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn evaluate_drops_the_return_keyword_of_the_last_line_like_python() {
    let (page, mock) = quick_page().await;
    answer_every_script_with(&mock, json!(2));

    page.evaluate("return document.title")
        .await
        .expect("evaluate script on page");
    page.evaluate("const a = 1;\n  return a + 1;\n")
        .await
        .expect("evaluate script on page");
    page.evaluate("document.title")
        .await
        .expect("evaluate script on page");
    page.evaluate("(() => {\n  return 5;\n})()")
        .await
        .expect("evaluate script on page");

    assert_eq!(
        evaluated(&mock),
        [
            "document.title",
            "const a = 1;\na + 1;",
            "document.title",
            "(() => {\n  return 5;\n})()",
        ]
    );
}

// ----------------------------------------------------------------------
// goto_if_not_url
// ----------------------------------------------------------------------

fn navigations(mock: &MockCtrl) -> Vec<String> {
    mock.calls_to("Page.navigate")
        .into_iter()
        .filter_map(|call| call.params["url"].as_str().map(str::to_owned))
        .collect()
}

#[test_log::test(tokio::test)]
async fn goto_if_not_url_stays_put_on_the_page_it_is_already_on() {
    let (page, mock) = quick_page().await;
    answer_every_script_with(&mock, json!("https://example.com/"));

    page.goto_if_not_url("https://example.com")
        .await
        .expect("goto if not url should succeed");
    page.goto_if_not_url("example.com/")
        .await
        .expect("goto if not url should succeed");

    assert!(navigations(&mock).is_empty(), "{:?}", navigations(&mock));
}

#[test_log::test(tokio::test)]
async fn goto_if_not_url_navigates_when_the_page_differs() {
    let (page, mock) = quick_page().await;
    answer_every_script_with(&mock, json!("https://example.com/a"));

    page.goto_if_not_url("https://example.com/b")
        .await
        .expect("goto if not url should succeed");

    assert_eq!(navigations(&mock), ["https://example.com/b"]);
}

#[test_log::test(tokio::test)]
async fn goto_if_not_url_ignores_what_a_search_engine_tacks_on() {
    let (page, mock) = quick_page().await;
    answer_every_script_with(
        &mock,
        json!("https://www.bing.com/search?q=SeleniumBase&source=hp"),
    );

    page.goto_if_not_url("https://www.bing.com/search?q=SeleniumBase")
        .await
        .expect("goto if not url should succeed");

    assert!(navigations(&mock).is_empty(), "{:?}", navigations(&mock));
}

// ----------------------------------------------------------------------
// get_active_element, get_active_element_css
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn the_active_element_is_named_by_a_selector_and_found_again_through_it() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(
            if expression.contains("sbBestSelector(document.activeElement)") {
                value(json!("input#email"))
            } else {
                value(Value::Null)
            },
        )
    });

    assert_eq!(
        page.active_element_css()
            .await
            .expect("active element css should succeed"),
        "input#email"
    );
    assert_eq!(
        page.active_element()
            .await
            .expect("active element should succeed")
            .to_string(),
        "input#email"
    );

    // The script is wrapped in a function: a bare top-level `return` would be
    // a syntax error in Runtime.evaluate.
    let sent = evaluated(&mock).remove(0);
    assert!(sent.trim_start().starts_with("(function"), "{sent}");
    assert!(sent.trim_end().ends_with("})()"), "{sent}");
}

// ----------------------------------------------------------------------
// get_element_rect, get_element_position
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn the_viewport_rect_is_the_window_relative_rectangle() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains(".length > 0") {
            value(json!(true))
        } else if expression.contains("getBoundingClientRect") && !expression.contains("scrollX") {
            value(json!({ "x": 10.0, "y": 20.0, "width": 30.0, "height": 40.0 }))
        } else {
            value(Value::Null)
        })
    });

    let rect = page
        .locator("#box")
        .viewport_rect()
        .await
        .expect("viewport rect should succeed");

    assert_eq!(
        (rect.x, rect.y, rect.width, rect.height),
        (10.0, 20.0, 30.0, 40.0)
    );
}

// ----------------------------------------------------------------------
// click_and_hold
// ----------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn click_and_hold_presses_waits_and_releases_at_the_centre() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains("__sbcdp.center(") {
            value(json!({ "x": 120.0, "y": 80.0, "covered": false }))
        } else if expression.contains(".some(__sbcdp.visible)")
            || expression.contains(".length > 0")
        {
            value(json!(true))
        } else {
            value(Value::Null)
        })
    });

    let started = tokio::time::Instant::now();
    page.locator("#drag")
        .click_and_hold(Duration::from_millis(250))
        .await
        .expect("click and hold should succeed");

    assert!(started.elapsed() >= Duration::from_millis(250));
    let events: Vec<_> = mock
        .calls_to("Input.dispatchMouseEvent")
        .into_iter()
        .map(|call| {
            call.params["type"]
                .as_str()
                .expect("JSON value should be a string")
                .to_owned()
        })
        .collect();
    assert_eq!(events, ["mouseMoved", "mousePressed", "mouseReleased"]);
}

// ----------------------------------------------------------------------
// find_elements, find_all, select_all
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn all_waiting_waits_for_the_first_match_and_then_returns_every_match() {
    let (page, mock) = quick_page().await;
    let looks = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&looks);
    // The list renders on the fourth look.
    mock.on("Runtime.evaluate", move |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        let ready = seen.fetch_add(1, Ordering::SeqCst) >= 3;
        Ok(if expression.contains(".length > 0") {
            value(json!(ready))
        } else if expression.contains(".length") {
            value(json!(if ready { 3 } else { 0 }))
        } else {
            value(Value::Null)
        })
    });

    let found = page
        .with_timeout(Duration::from_secs(3))
        .locator("li")
        .all_waiting()
        .await
        .expect("operation should complete before timeout");

    assert_eq!(found.len(), 3);
    assert_eq!(found[2].to_string(), "li [nth=2]");
}

#[test_log::test(tokio::test)]
async fn all_waiting_gives_an_empty_list_when_nothing_ever_matches() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains(".length > 0") {
            value(json!(false))
        } else {
            value(json!(0))
        })
    });

    let found = page
        .locator("li")
        .all_waiting()
        .await
        .expect("all waiting should succeed");

    assert!(found.is_empty());
}

// ----------------------------------------------------------------------
// flash
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn flash_with_passes_the_colour_and_the_duration_to_the_page() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains(".length > 0") {
            value(json!(true))
        } else {
            value(Value::Null)
        })
    });

    page.locator("#logo")
        .flash_with("#44CC88", Duration::from_millis(1500))
        .await
        .expect("flash with should succeed");

    let sent = evaluated(&mock)
        .pop()
        .expect("collection should be non-empty");
    assert!(
        sent.contains(r##"__sbcdp.flash(el, "#44CC88", 1500)"##),
        "{sent}"
    );
}

// ----------------------------------------------------------------------
// get_rd_host, get_rd_url, get_endpoint_url
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn a_browser_reports_the_host_its_devtools_endpoint_is_on() {
    let (browser, _mock) = Browser::new_mocked();

    assert_eq!(browser.debugging_host(), "127.0.0.1");
    assert_eq!(browser.http_url(), "http://127.0.0.1:0");
}

// ----------------------------------------------------------------------
// grant_all_permissions, grant_permissions
// ----------------------------------------------------------------------

#[test]
fn every_permission_python_grants_is_known_and_named_once() {
    let names: std::collections::BTreeSet<_> = Permission::ALL
        .iter()
        .map(|permission| permission.name())
        .collect();

    assert_eq!(Permission::ALL.len(), 23);
    assert_eq!(names.len(), 23, "a name is used twice");
    for expected in [
        "audioCapture",
        "backgroundSync",
        "backgroundFetch",
        "clipboardReadWrite",
        "clipboardSanitizedWrite",
        "displayCapture",
        "durableStorage",
        "geolocation",
        "idleDetection",
        "localFonts",
        "midi",
        "midiSysex",
        "nfc",
        "notifications",
        "paymentHandler",
        "periodicBackgroundSync",
        "sensors",
        "storageAccess",
        "topLevelStorageAccess",
        "videoCapture",
        "wakeLockScreen",
        "wakeLockSystem",
        "windowManagement",
    ] {
        assert!(names.contains(expected), "{expected} is missing");
    }
}

#[test_log::test(tokio::test)]
async fn grant_all_permissions_asks_for_every_kind_for_all_origins() {
    let (browser, mock) = Browser::new_mocked();

    browser
        .grant_all_permissions()
        .await
        .expect("grant all permissions should succeed");

    let call = mock
        .calls_to("Browser.grantPermissions")
        .pop()
        .expect("collection should be non-empty");
    assert_eq!(
        call.params["permissions"]
            .as_array()
            .expect("JSON value should be an array")
            .len(),
        23
    );
    assert!(call.params.get("origin").is_none(), "{}", call.params);
}

#[test_log::test(tokio::test)]
async fn permissions_can_be_granted_for_one_origin() {
    let (browser, mock) = Browser::new_mocked();

    browser
        .grant_permissions_for("https://example.com", &[Permission::Camera])
        .await
        .expect("grant permissions for should succeed");

    let call = mock
        .calls_to("Browser.grantPermissions")
        .pop()
        .expect("collection should be non-empty");
    assert_eq!(call.params["permissions"], json!(["videoCapture"]));
    assert_eq!(call.params["origin"], "https://example.com");
}

// ----------------------------------------------------------------------
// set_locale
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn setting_the_locale_also_sets_the_accept_language_the_page_reports() {
    let (page, mock) = quick_page().await;
    let metadata =
        json!({ "brands": [{ "brand": "Chromium", "version": "155" }], "platform": "macOS" });
    let reply = json!({ "userAgent": "Mozilla/5.0 Test", "metadata": metadata });
    mock.on("Runtime.evaluate", move |_| Ok(value(reply.clone())));

    page.emulation()
        .locale("de-DE")
        .await
        .expect("locale should succeed");

    let locale = mock
        .calls_to("Emulation.setLocaleOverride")
        .pop()
        .expect("collection should be non-empty");
    assert_eq!(locale.params["locale"], "de-DE");
    let agent = mock
        .calls_to("Emulation.setUserAgentOverride")
        .pop()
        .expect("collection should be non-empty");
    assert_eq!(agent.params["userAgent"], "Mozilla/5.0 Test");
    assert_eq!(agent.params["acceptLanguage"], "de-DE");
    // The client hints the page had stay as they were.
    assert_eq!(agent.params["userAgentMetadata"], metadata);
}

#[test_log::test(tokio::test)]
async fn setting_the_locale_keeps_working_on_a_page_without_client_hints() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |_| {
        Ok(value(
            json!({ "userAgent": "Mozilla/5.0 Test", "metadata": null }),
        ))
    });

    page.emulation()
        .locale("fr-FR")
        .await
        .expect("locale should succeed");

    let agent = mock
        .calls_to("Emulation.setUserAgentOverride")
        .pop()
        .expect("collection should be non-empty");
    assert_eq!(agent.params["acceptLanguage"], "fr-FR");
    assert!(agent.params.get("userAgentMetadata").is_none());
}

// ----------------------------------------------------------------------
// get_origin, get_locale_code, get_screen_rect, click_active_element
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn the_origin_and_the_locale_code_are_what_the_page_reports() {
    let (page, mock) = quick_page().await;
    answer_every_script_with(&mock, json!("https://example.test"));
    assert_eq!(
        page.origin().await.expect("origin should succeed"),
        "https://example.test"
    );
    answer_every_script_with(&mock, json!("en-GB"));
    assert_eq!(
        page.locale_code()
            .await
            .expect("locale code should succeed"),
        "en-GB"
    );

    let sent = evaluated(&mock);
    assert_eq!(sent[0], "window.location.origin");
    assert!(
        sent[1].contains("navigator.language") && sent[1].contains("navigator.languages[0]"),
        "{}",
        sent[1]
    );
}

#[test_log::test(tokio::test)]
async fn the_screen_rect_describes_the_display_not_the_window() {
    let (page, mock) = quick_page().await;
    answer_every_script_with(
        &mock,
        json!({
            "width": 1920.0, "height": 1080.0, "availWidth": 1920.0, "availHeight": 1055.0,
            "availLeft": 0.0, "availTop": 25.0, "colorDepth": 24, "pixelDepth": 24,
        }),
    );

    let screen = page
        .screen_rect()
        .await
        .expect("screen rect should succeed");

    assert_eq!((screen.width, screen.height), (1920.0, 1080.0));
    assert_eq!((screen.avail_width, screen.avail_height), (1920.0, 1055.0));
    assert_eq!((screen.avail_left, screen.avail_top), (0.0, 25.0));
    assert_eq!((screen.color_depth, screen.pixel_depth), (24, 24));
    assert!(evaluated(&mock)[0].contains("screen"));
}

#[test_log::test(tokio::test)]
async fn clicking_the_active_element_calls_click_on_the_focused_one() {
    let (page, mock) = quick_page().await;
    answer_every_script_with(&mock, Value::Null);

    page.click_active_element()
        .await
        .expect("click active element should succeed");

    let sent = evaluated(&mock);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("document.activeElement"), "{}", sent[0]);
    assert!(sent[0].contains(".click()"), "{}", sent[0]);
}

#[test_log::test(tokio::test)]
async fn numeric_text_waits_for_a_finite_number() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (page, mock) = quick_page().await;
    let calls = AtomicUsize::new(0);
    mock.on("Runtime.evaluate", move |params| {
        let expr = params["expression"].as_str().unwrap_or_default();
        if expr.contains("__sbcdp.resolve(") && expr.contains(".length > 0") {
            return Ok(value(json!(true)));
        }
        if expr.contains("__sbcdp.resolve(") && expr.ends_with(".length") {
            return Ok(value(json!(1)));
        }
        if expr.contains("__sbcdp.fieldText") {
            let n = calls.fetch_add(1, Ordering::Relaxed);
            let text = if n == 0 { "loading..." } else { " 42.5 " };
            return Ok(value(json!(text)));
        }
        Ok(value(Value::Null))
    });

    let got = page
        .locator("#price")
        .with_timeout(Duration::from_secs(2))
        .numeric_text()
        .await
        .expect("operation should complete before timeout");
    assert_eq!(got, "42.5");
}

#[test_log::test(tokio::test)]
async fn highlight_if_visible_flashes_only_when_visible() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |params| {
        let expr = params["expression"].as_str().unwrap_or_default();
        if expr.contains("__sbcdp.resolve(") && expr.ends_with(".length") {
            return Ok(value(json!(1)));
        }
        if expr.contains("__sbcdp.visible") {
            return Ok(value(json!(false)));
        }
        Ok(value(Value::Null))
    });
    assert!(
        !page
            .locator("#hidden")
            .highlight_if_visible()
            .await
            .expect("highlight if visible should succeed")
    );

    mock.on("Runtime.evaluate", |params| {
        let expr = params["expression"].as_str().unwrap_or_default();
        if expr.contains("__sbcdp.resolve(") && expr.contains(".length > 0") {
            return Ok(value(json!(true)));
        }
        if expr.contains("__sbcdp.resolve(") && expr.ends_with(".length") {
            return Ok(value(json!(1)));
        }
        if expr.contains("__sbcdp.visible") {
            return Ok(value(json!(true)));
        }
        Ok(value(Value::Null))
    });
    assert!(
        page.locator("#shown")
            .highlight_if_visible()
            .await
            .expect("highlight if visible should succeed")
    );
}

#[test_log::test(tokio::test)]
async fn headless_default_page_does_not_shift_evaluated_expressions() {
    let mock = MockCtrl::new();
    let options = LaunchOptions::builder()
        .headless(true)
        .build()
        .expect("build instance");
    let browser = Browser::launch_mocked(options, &mock)
        .await
        .expect("Browser::launch_mocked should succeed");
    let page = browser
        .default_page()
        .await
        .expect("default page should succeed");
    answer_every_script_with(&mock, json!("Ready"));

    let title = page
        .evaluate("document.title")
        .await
        .expect("evaluate script on page");
    assert_eq!(title, json!("Ready"));
    assert!(
        mock.calls_to("Runtime.evaluate")
            .iter()
            .any(|call| call.params["expression"] == "navigator.userAgent")
    );
    assert_eq!(evaluated(&mock), ["document.title"]);
}

#[test_log::test(tokio::test)]
async fn locator_text_content_and_single_round_trip_all_text_contents() {
    let (page, mock) = quick_page().await;
    mock.on("Runtime.evaluate", |params| {
        let expr = params["expression"].as_str().unwrap_or_default();
        if expr.contains("__sbcdp.resolve(") && expr.contains(".length > 0") {
            return Ok(value(json!(true)));
        }
        if expr.contains("__sbcdp.resolve(") && expr.ends_with(".length") {
            return Ok(value(json!(1)));
        }
        if expr.contains(".map(el => el.textContent ?? '')") {
            return Ok(value(json!(["alpha", "hidden beta", "gamma"])));
        }
        if expr.contains("el.textContent ?? ''") {
            return Ok(value(json!("hidden beta")));
        }
        Ok(value(Value::Null))
    });

    let one = page
        .locator("#hidden")
        .text_content()
        .await
        .expect("locator text_content should succeed");
    assert_eq!(one, "hidden beta");

    let before = mock.calls_to("Runtime.evaluate").len();
    let all = page
        .locator("li")
        .all_text_contents()
        .await
        .expect("all_text_contents should succeed");
    let after = mock.calls_to("Runtime.evaluate").len();
    assert_eq!(all, vec!["alpha", "hidden beta", "gamma"]);
    assert_eq!(
        after - before,
        1,
        "all_text_contents must fetch all nodes in a single CDP round-trip"
    );
}
