//! What an element answers, against the mock WebDriver in `webdriver_support`.
use crate::error::ErrorKind;
use serde_json::{Value, json};
use thirtyfour::prelude::By;

use super::*;
use crate::base::selectors::TextMatching;
use crate::common::webdriver_mock::{MockWebDriver, Reply, Seen, element};

/// The session WebDriver on `driver` and the element `#a` as it finds it.
async fn found(driver: &MockWebDriver, css: &str) -> (thirtyfour::WebDriver, Element) {
    crate::install_tls_provider();
    let url = crate::base::config::server_url_for_joins(driver.url());
    let webdriver = thirtyfour::WebDriver::new(url, thirtyfour::DesiredCapabilities::chrome())
        .await
        .expect("connects");
    let inner = webdriver
        .find(By::Css(css))
        .await
        .expect("the mock finds #a");
    let element = Element::new(inner, webdriver.clone(), Selector::css(css));
    (webdriver, element)
}

/// A page whose `#a` is the element `e1`, a `tag` with `text` and a
/// `value` property, and which answers `commands` the way the table says.
fn page(tag: &'static str, text: &'static str, value: &'static str) -> MockWebDriver {
    MockWebDriver::start(json!({}), move |request: &Seen| {
        match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/element") => Reply::Value(element("e1")),
            ("GET", "/element/e1/name") => Reply::Value(json!(tag)),
            ("GET", "/element/e1/text") => Reply::Value(json!(text)),
            ("GET", "/element/e1/property/value") => Reply::Value(json!(value)),
            ("GET", "/element/e1/property/outerHTML") => Reply::Value(json!("<a id=\"a\">Go</a>")),
            ("GET", "/element/e1/rect") => {
                Reply::Value(json!({ "x": 10.0, "y": 20.0, "width": 30.0, "height": 40.0 }))
            }
            ("GET", "/element/e1/displayed" | "/element/e1/enabled") => Reply::Value(json!(true)),
            ("GET", "/element/e1/selected") => Reply::Value(json!(false)),
            ("POST", "/execute/sync") => Reply::Value(json!("primary")),
            _ => Reply::Value(Value::Null),
        }
    })
}

/// A page with the elements `#a` (`e1`), `#b` (`e2`) and the `<select>`
/// `#s` (`s1`), whose option `o1` is not selected.
fn form() -> MockWebDriver {
    MockWebDriver::start(json!({}), |request: &Seen| {
        let asked = request.body["value"].as_str().unwrap_or_default();
        match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/element") => Reply::Value(match asked {
                "#b" => element("e2"),
                "#s" => element("s1"),
                _ => element("e1"),
            }),
            ("POST", "/element/s1/elements") => Reply::Value(json!([element("o1")])),
            ("POST", "/element/s1/element") => Reply::Value(element("o1")),
            ("GET", "/element/o1/selected") => Reply::Value(json!(false)),
            _ => Reply::Value(Value::Null),
        }
    })
}

/// The body of the one request the driver got for `path`.
fn only_request(driver: &MockWebDriver, path: &str) -> Value {
    let sent = driver.requests(path);
    assert_eq!(sent.len(), 1, "{path}: {sent:?}");
    sent[0].body.clone()
}

#[tokio::test]
async fn click_clear_and_scroll_send_the_commands_for_the_element() {
    let driver = form();
    let (_session, field) = found(&driver, "#a").await;

    field.click().await.expect("click element");
    field.clear().await.expect("clear state");
    field
        .scroll_into_view()
        .await
        .expect("scroll into view should succeed");

    only_request(&driver, "/element/e1/click");
    only_request(&driver, "/element/e1/clear");
    let script = only_request(&driver, "/execute/sync");
    assert!(
        script["script"]
            .as_str()
            .is_some_and(|script| script.contains("scrollIntoView")),
        "{script}"
    );
}

#[tokio::test]
async fn send_keys_types_after_what_is_there_and_type_text_clears_first() {
    let driver = form();
    let (_session, field) = found(&driver, "#a").await;

    field.send_keys("abc").await.expect("send keys");
    field
        .type_text("xyz")
        .await
        .expect("type text should succeed");

    let commands: Vec<_> = driver
        .all_requests()
        .into_iter()
        .filter(|request| request.path.ends_with("/clear") || request.path.ends_with("/value"))
        .map(|request| (request.path, request.body["text"].clone()))
        .collect();
    assert_eq!(
        commands,
        [
            ("/element/e1/value".to_owned(), json!("abc")),
            ("/element/e1/clear".to_owned(), Value::Null),
            ("/element/e1/value".to_owned(), json!("xyz")),
        ]
    );
}

#[tokio::test]
async fn press_types_the_key_the_driver_knows() {
    let driver = form();
    let (_session, field) = found(&driver, "#a").await;

    field.press(Key::Enter).await.expect("press should succeed");
    field
        .press(Key::ArrowDown)
        .await
        .expect("press should succeed");

    let typed: Vec<_> = driver
        .requests("/element/e1/value")
        .into_iter()
        .map(|request| request.body["text"].clone())
        .collect();
    assert_eq!(typed, [json!("\u{e007}"), json!("\u{e015}")]);
}

#[tokio::test]
async fn the_pointer_actions_are_action_chains_on_the_element() {
    let driver = form();
    let (_session, field) = found(&driver, "#a").await;

    field.hover().await.expect("hover should succeed");
    let hovered = only_request(&driver, "/actions").to_string();
    assert!(hovered.contains("pointerMove"), "{hovered}");
    assert!(hovered.contains("e1"), "{hovered}");
    assert!(!hovered.contains("pointerDown"), "{hovered}");

    field
        .double_click()
        .await
        .expect("double click should succeed");
    field
        .right_click()
        .await
        .expect("right click should succeed");
    let chains: Vec<_> = driver
        .requests("/actions")
        .into_iter()
        .map(|request| request.body.to_string())
        .collect();
    assert_eq!(chains[1].matches("pointerDown").count(), 2, "{}", chains[1]);
    assert!(chains[2].contains("\"button\":2"), "{}", chains[2]);
}

#[tokio::test]
async fn dragging_moves_from_the_element_to_the_target() {
    let driver = form();
    let (_session, source) = found(&driver, "#a").await;
    let (_other, target) = found(&driver, "#b").await;

    source
        .drag_to(&target)
        .await
        .expect("drag to should succeed");

    let chain = only_request(&driver, "/actions").to_string();
    let (from, to) = (chain.find("e1"), chain.find("e2"));
    assert!(from.is_some() && from < to, "{chain}");
}

#[tokio::test]
async fn submit_submits_the_form_of_the_element() {
    let driver = form();
    let (_session, field) = found(&driver, "#a").await;

    field.submit().await.expect("submit request");

    let script = only_request(&driver, "/execute/sync");
    assert!(
        script["script"]
            .as_str()
            .is_some_and(|script| script.contains("closest('form').submit()")),
        "{script}"
    );
    assert_eq!(script["args"][0], element("e1"));
}

#[tokio::test]
async fn select_option_clicks_the_option_each_kind_of_choice_names() {
    let driver = form();
    let (_session, dropdown) = found(&driver, "#s").await;

    dropdown
        .select_option(SelectBy::Text("Two"))
        .await
        .expect("select option should succeed");
    dropdown
        .select_option(SelectBy::Value("b"))
        .await
        .expect("select option should succeed");
    dropdown
        .select_option(SelectBy::Index(1))
        .await
        .expect("select option should succeed");

    assert_eq!(driver.requests("/element/o1/click").len(), 3);
    let looked_for: Vec<_> = driver
        .all_requests()
        .into_iter()
        .filter(|request| {
            request.method == "POST" && request.path.starts_with("/element/s1/element")
        })
        .map(|request| {
            request.body["value"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    assert!(
        looked_for[0].contains("normalize-space(.) = \"Two\""),
        "{looked_for:?}"
    );
    assert!(
        looked_for[1].contains("option[value=\"b\"]"),
        "{looked_for:?}"
    );
    assert_eq!(looked_for[2], "option:nth-of-type(2)");
}

/// A cart: `#a` (`e1`) holds the rows `r1`, which has gone stale, and `r2`,
/// and its parent is `p1`. `#b` (`e2`) has gone stale itself.
fn cart() -> MockWebDriver {
    MockWebDriver::start(json!({}), |request: &Seen| {
        let asked = request.body["value"].as_str().unwrap_or_default();
        match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/element") => Reply::Value(match asked {
                "#b" => element("e2"),
                _ => element("e1"),
            }),
            ("POST", "/element/e1/element") => match asked {
                ".row" => Reply::Value(element("r1")),
                "./.." | ".." => Reply::Value(element("p1")),
                _ => Reply::Error(404, "no such element"),
            },
            ("POST", "/element/e1/elements") => match asked {
                ".row" => Reply::Value(json!([element("r1"), element("r2")])),
                _ => Reply::Value(json!([])),
            },
            ("POST", "/element/e2/element" | "/element/e2/elements") => {
                Reply::Error(404, "stale element reference")
            }
            ("POST", "/element/r1/element") => Reply::Value(element("c1")),
            ("POST", "/execute/sync") => Reply::Value(element("p1")),
            ("GET", "/element/r1/displayed") => Reply::Error(404, "stale element reference"),
            ("GET", "/element/r2/displayed" | "/element/p1/displayed") => Reply::Value(json!(true)),
            _ => Reply::Value(Value::Null),
        }
    })
}

#[tokio::test]
async fn find_looks_once_inside_the_element_and_names_the_chain() {
    let driver = cart();
    let (_session, cart) = found(&driver, "#a").await;

    let row = cart.find(".row").await.expect("matching item should exist");

    assert_eq!(row.to_string(), "#a >> .row");
    assert_eq!(
        row.as_webdriver_element()
            .expect("as webdriver element should succeed")
            .element_id()
            .to_string(),
        "r1"
    );
    let asked = only_request(&driver, "/element/e1/element");
    assert_eq!(asked["using"], "css selector");
    assert_eq!(asked["value"], ".row");
    // The chain goes on from there.
    let cell = row.find("td").await.expect("matching item should exist");
    assert_eq!(cell.to_string(), "#a >> .row >> td");
}

#[tokio::test]
async fn a_search_reads_the_kind_of_its_selector() {
    let driver = cart();
    let (_session, cart) = found(&driver, "#a").await;

    // Nothing matches, and the error names the chain.
    let error = cart.find(".//td").await.expect_err("find should fail");
    assert!(
        matches!(error.kind(), ErrorKind::ElementNotFound{ selector, .. } if selector == "#a >> .//td"),
        "{error:?}"
    );
    cart.find("link=Edit").await.expect_err("find should fail");

    let kinds: Vec<_> = driver
        .requests("/element/e1/element")
        .into_iter()
        .map(|request| {
            request.body["using"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    assert_eq!(kinds, ["xpath", "link text"]);
}

#[tokio::test]
async fn contains_is_looked_for_inside_the_element_not_in_the_whole_page() {
    let driver = cart();
    let (_session, cart) = found(&driver, "#a").await;

    // `p:contains('x')` is XPath. An absolute `//p[..]` would match the
    // whole page from inside an element, so it must start at the element.
    cart.find("p:contains('x')")
        .await
        .expect_err("find should fail");
    assert!(
        cart.find_all("p:contains('x')")
            .await
            .expect("find all should succeed")
            .is_empty()
    );

    for path in ["/element/e1/element", "/element/e1/elements"] {
        let asked = only_request(&driver, path);
        assert_eq!(asked["using"], "xpath", "{path}");
        assert_eq!(asked["value"], ".//p[contains(., 'x')]", "{path}");
    }
}

#[tokio::test]
async fn an_xpath_from_the_root_is_refused_with_a_hint() {
    let driver = cart();
    let (_session, cart) = found(&driver, "#a").await;

    for xpath in [
        "//td",
        "/html/body//td",
        "  //td",
        "(//td)[1]",
        "( //td)[1]",
        "((//td))",
    ] {
        for error in [
            cart.find(xpath).await.expect_err("find should fail"),
            cart.find_all(xpath)
                .await
                .expect_err("find all should fail"),
        ] {
            let ErrorKind::InvalidSelector(message) = error.kind() else {
                panic!("{xpath:?}: expected InvalidSelector, got {error:?}");
            };
            assert!(message.contains(".//td"), "{xpath:?}: {message}");
            assert!(message.contains("find_element"), "{xpath:?}: {message}");
        }
    }
    // The driver was not asked: it would have searched the whole page.
    assert!(driver.requests("/element/e1/element").is_empty());
    assert!(driver.requests("/element/e1/elements").is_empty());
}

#[tokio::test]
async fn an_xpath_union_is_refused_when_any_branch_starts_at_the_root() {
    let driver = cart();
    let (_session, cart) = found(&driver, "#a").await;

    // Each selector with the branch the message names. A group holds a union
    // too, and the function `id()` searches the whole document, as `//` does.
    for (selector, branch) in [
        (Selector::xpath(".//a | //b"), "//b"),
        (Selector::xpath("./a|/html/body"), "/html/body"),
        (Selector::xpath(".//a | (//b)[1]"), "(//b)[1]"),
        (Selector::xpath("(.//a | //b)[1]"), "(.//a | //b)[1]"),
        (Selector::xpath("((.//a) | ( //b))"), "((.//a) | ( //b))"),
        (Selector::xpath(".//a[@x='|'] | //b"), "//b"),
        (Selector::xpath("id('y')//b"), "id('y')//b"),
        (Selector::xpath(".//a | id ( 'y' )"), "id ( 'y' )"),
        (Selector::xpath("(//b)[1]"), "(//b)[1]"),
    ] {
        for error in [
            cart.find(selector.clone())
                .await
                .expect_err("find should fail"),
            cart.find_all(selector.clone())
                .await
                .expect_err("find all should fail"),
        ] {
            let ErrorKind::InvalidSelector(message) = error.kind() else {
                panic!("{selector}: expected InvalidSelector, got {error:?}");
            };
            // It names the branch, and keeps the hint.
            assert!(
                message.contains(&format!("page, '{branch}', so")),
                "{selector}: {message}"
            );
            assert!(message.contains(".//td"), "{selector}: {message}");
            assert!(message.contains("find_element"), "{selector}: {message}");
        }
    }
    // The driver was not asked: it would have searched the whole page.
    assert!(driver.requests("/element/e1/element").is_empty());
    assert!(driver.requests("/element/e1/elements").is_empty());
}

#[tokio::test]
async fn the_xpath_the_selector_builders_write_is_looked_up_from_the_element() {
    let driver = cart();
    let (_session, cart) = found(&driver, "#a").await;
    let selectors = [
        Selector::role("button", Some("Save"), TextMatching::Contains),
        Selector::role("", None, TextMatching::Exact),
        Selector::containing_text("Save", Some("button")),
        Selector::containing_text("Save", None),
        Selector::text("Save", TextMatching::Contains),
        Selector::label("Email", TextMatching::Contains),
        Selector::has_text("Save"),
    ];

    for selector in &selectors {
        // The mock finds nothing; what matters is that the driver is asked.
        let error = cart
            .find(selector.clone())
            .await
            .expect_err("find should fail");
        assert!(
            matches!(error.kind(), ErrorKind::ElementNotFound { .. }),
            "{selector}: {error:?}"
        );
        let all = cart
            .find_all(selector.clone())
            .await
            .expect("find all should succeed");
        assert!(all.is_empty(), "{selector}");
    }

    for path in ["/element/e1/element", "/element/e1/elements"] {
        let asked = driver.requests(path);
        assert_eq!(asked.len(), selectors.len(), "{path}");
        for (request, selector) in asked.iter().zip(&selectors) {
            let xpath = request.body["value"].as_str().unwrap_or_default();
            assert_eq!(request.body["using"], "xpath", "{path}: {selector}");
            assert!(
                xpath.starts_with(".//") || xpath.starts_with("self::"),
                "{path}: {xpath}"
            );
        }
    }
}

#[tokio::test]
async fn an_xpath_that_starts_at_the_element_is_looked_up_as_written() {
    let driver = cart();
    let (_session, cart) = found(&driver, "#a").await;
    let relative = [
        ".//td",
        "./td",
        "(.//td)[1]",
        "parent::div",
        "descendant::td",
        // A union is a path in every branch, and a `|`, a `/` or a `[` inside a
        // string or a predicate is no branch.
        ".//a | .//b",
        "./a|./b",
        "(.//a | .//b)[1]",
        ".//a[@title='x | //y']",
        ".//a[@title=\"x | //y\"]",
        ".//a[.//b]",
        ".//a[//b]",
        ".//a[@href='/x'] | ./b[@id=\"/y\"]",
    ];

    for xpath in relative {
        // The mock finds nothing; what matters is what the driver is asked.
        if let Err(error) = cart.find(xpath).await {
            eprintln!("mock find returned expected non-match: {error}");
        }
        if let Err(error) = cart.find_all(xpath).await {
            eprintln!("mock find_all returned expected non-match: {error}");
        }
    }

    for path in ["/element/e1/element", "/element/e1/elements"] {
        let asked: Vec<_> = driver
            .requests(path)
            .into_iter()
            .map(|request| (request.body["using"].clone(), request.body["value"].clone()))
            .collect();
        let expected: Vec<_> = relative
            .iter()
            .map(|xpath| (json!("xpath"), json!(xpath)))
            .collect();
        assert_eq!(asked, expected, "{path}");
    }
}

#[tokio::test]

async fn find_all_returns_every_match_and_no_match_is_an_empty_list() {
    let driver = cart();
    let (_session, cart) = found(&driver, "#a").await;

    let rows = cart
        .find_all(".row")
        .await
        .expect("find all should succeed");
    let ids: Vec<_> = rows
        .iter()
        .map(|row| {
            row.as_webdriver_element()
                .expect("a WebDriver element")
                .element_id()
                .to_string()
        })
        .collect();
    assert_eq!(ids, ["r1", "r2"]);
    assert!(rows.iter().all(|row| row.to_string() == "#a >> .row"));

    assert!(
        cart.find_all(".nothing")
            .await
            .expect("find all should succeed")
            .is_empty()
    );
}

#[tokio::test]
async fn parent_is_the_element_above_and_is_named_so() {
    let driver = cart();
    let (_session, cart) = found(&driver, "#a").await;

    let parent = cart
        .parent()
        .await
        .expect("path should have parent directory");

    assert_eq!(parent.to_string(), "#a >> ..");
    assert_eq!(
        parent
            .as_webdriver_element()
            .expect("as webdriver element should succeed")
            .element_id()
            .to_string(),
        "p1"
    );
    assert!(
        parent
            .is_visible()
            .await
            .expect("is visible should succeed")
    );
}

#[tokio::test]
async fn an_element_found_from_another_goes_stale_naming_the_chain() {
    let driver = cart();
    let (_session, cart) = found(&driver, "#a").await;
    let rows = cart
        .find_all(".row")
        .await
        .expect("find all should succeed");

    // The mock says `r1` is stale and `r2` is not; both are `#a >> .row`.
    match rows[0]
        .is_visible()
        .await
        .map_err(SeleniumBaseError::into_kind)
    {
        Err(ErrorKind::StaleElement { selector }) => {
            assert_eq!(selector, "#a >> .row");
        }
        other => panic!("expected StaleElement, got {other:?}"),
    }
    assert!(
        rows[1]
            .is_visible()
            .await
            .expect("is visible should succeed")
    );
}

#[tokio::test]
async fn a_search_from_a_stale_element_names_that_element() {
    let driver = cart();
    let (_session, gone) = found(&driver, "#b").await;

    for error in [
        gone.find(".row").await.expect_err("find should fail"),
        gone.find_all(".row")
            .await
            .expect_err("find all should fail"),
    ] {
        match error.kind() {
            ErrorKind::StaleElement { selector } => assert_eq!(selector, "#b"),
            other => panic!("expected StaleElement, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_search_that_cannot_work_is_refused_before_the_driver_is_asked() {
    let driver = cart();
    let (_session, cart) = found(&driver, "#a").await;

    for selector in ["", "  ", "host ::shadow", "host::shadow .row"] {
        let error = cart.find(selector).await.expect_err("find should fail");
        assert!(
            matches!(error.kind(), ErrorKind::InvalidSelector(_)),
            "{selector:?}: {error:?}"
        );
        cart.find_all(selector)
            .await
            .expect_err("find all should fail");
    }
    let message = cart
        .find("host::shadow .row")
        .await
        .expect_err("find should fail")
        .to_string();
    assert!(message.contains("find_element"), "{message}");
    assert!(driver.requests("/element/e1/element").is_empty());
    assert!(driver.requests("/element/e1/elements").is_empty());
}

fn assert_send_sync_clone<T: Send + Sync + Clone>() {}

#[test]
fn an_element_can_be_shared_between_tasks_and_cloned() {
    assert_send_sync_clone::<Element>();
}

#[tokio::test]
async fn the_text_of_an_input_is_its_value() {
    // The rendered text of a field is empty; Python compares the value.
    let driver = page("INPUT", "", "typed");
    let (_session, input) = found(&driver, "#a").await;

    assert_eq!(
        input.text().await.expect("read HTTP response text"),
        "typed"
    );
}

#[tokio::test]
async fn the_text_of_anything_else_is_the_rendered_text() {
    let driver = page("H1", "Welcome", "ignored");
    let (_session, heading) = found(&driver, "#a").await;

    assert_eq!(
        heading.text().await.expect("read HTTP response text"),
        "Welcome"
    );
    assert!(driver.requests("/element/e1/property/value").is_empty());
}

#[tokio::test]
async fn the_reading_methods_ask_the_driver_for_what_they_name() {
    let driver = page("A", "Go", "");
    let (_session, link) = found(&driver, "#a").await;

    assert_eq!(
        link.html().await.expect("read page HTML"),
        "<a id=\"a\">Go</a>"
    );
    assert_eq!(
        link.tag().await.expect("tag should succeed"),
        "a",
        "the tag is in lower case"
    );
    assert_eq!(
        link.property("value")
            .await
            .expect("property should succeed")
            .as_deref(),
        Some("")
    );
    let rect = link
        .bounding_box()
        .await
        .expect("bounding box should succeed");
    assert_eq!(
        (rect.x, rect.y, rect.width, rect.height),
        (10.0, 20.0, 30.0, 40.0)
    );
    assert!(link.is_visible().await.expect("is visible should succeed"));
    assert!(link.is_enabled().await.expect("is enabled should succeed"));
    assert!(
        !link
            .is_selected()
            .await
            .expect("is selected should succeed")
    );
}

#[tokio::test]
async fn an_attribute_is_read_as_the_markup_has_it() {
    let driver = page("A", "Go", "");
    let (_session, link) = found(&driver, "#a").await;

    assert_eq!(
        link.attribute("data-kind")
            .await
            .expect("attribute should succeed")
            .as_deref(),
        Some("primary")
    );
    let scripts = driver.requests("/execute/sync");
    let script = scripts.last().expect("a script ran");
    assert!(
        script.body["script"]
            .as_str()
            .is_some_and(|script| script.contains("getAttribute(arguments[1])")),
        "{:?}",
        script.body
    );
    assert_eq!(script.body["args"][1], json!("data-kind"));
    assert!(
        driver
            .requests("/element/e1/attribute/data-kind")
            .is_empty(),
        "the driver's attribute command prefers the property"
    );
}

#[tokio::test]
async fn debug_and_display_show_the_selector_and_the_id() {
    let driver = page("A", "Go", "");
    let (_session, link) = found(&driver, "#a").await;

    assert_eq!(link.to_string(), "#a");
    let debug = format!("{link:?}");
    assert!(debug.contains("selector: \"#a\""), "{debug}");
    assert!(debug.contains("id: \"e1\""), "{debug}");
}

#[tokio::test]
async fn the_raw_element_stays_reachable() {
    let driver = page("A", "Go", "");
    let (_session, link) = found(&driver, "#a").await;

    assert_eq!(
        link.as_webdriver_element()
            .expect("as webdriver element should succeed")
            .element_id()
            .to_string(),
        "e1"
    );
    assert_eq!(
        link.into_webdriver_element()
            .expect("into webdriver element should succeed")
            .element_id()
            .to_string(),
        "e1"
    );
}

#[tokio::test]
async fn an_option_index_no_select_can_have_is_a_bad_argument() {
    let driver = form();
    let (_session, dropdown) = found(&driver, "#s").await;
    // On a 32-bit target every `usize` is an index.
    if let Ok(too_large) = usize::try_from(u64::from(u32::MAX) + 1) {
        let error = dropdown
            .select_option(SelectBy::Index(too_large))
            .await
            .expect_err("select option should fail");

        // The selector is fine and the argument is not, so not `InvalidSelector`.
        assert!(
            matches!(error.kind(), ErrorKind::InvalidConfig(_)),
            "{error:?}"
        );
        assert_eq!(error.exit_code(), 2);
        assert!(
            error.to_string().contains(&too_large.to_string()),
            "{error}"
        );
        assert!(driver.requests("/element/o1/click").is_empty());
    } else {
        assert_eq!(usize::MAX, u32::MAX as usize);
    }
}

/// The WebDriver's code point for `key` ("Keys" of the W3C WebDriver
/// specification, the values thirtyfour's `Key::value` has), written out
/// here and not read from the code under test. The match has no wildcard,
/// so a new `Key` does not compile until it has its code point.
fn w3c_code_point(key: Key) -> char {
    match key {
        Key::Enter => '\u{e007}',
        Key::Tab => '\u{e004}',
        Key::Escape => '\u{e00c}',
        Key::Backspace => '\u{e003}',
        Key::Delete => '\u{e017}',
        Key::ArrowUp => '\u{e013}',
        Key::ArrowDown => '\u{e015}',
        Key::ArrowLeft => '\u{e012}',
        Key::ArrowRight => '\u{e014}',
        Key::Home => '\u{e011}',
        Key::End => '\u{e010}',
        Key::PageUp => '\u{e00e}',
        Key::PageDown => '\u{e00f}',
        Key::Insert => '\u{e016}',
        Key::Space => '\u{e00d}',
        Key::Pause => '\u{e00b}',
        Key::Shift => '\u{e008}',
        Key::Control => '\u{e009}',
        Key::Alt => '\u{e00a}',
        Key::Meta => '\u{e03d}',
        Key::F1 => '\u{e031}',
        Key::F2 => '\u{e032}',
        Key::F3 => '\u{e033}',
        Key::F4 => '\u{e034}',
        Key::F5 => '\u{e035}',
        Key::F6 => '\u{e036}',
        Key::F7 => '\u{e037}',
        Key::F8 => '\u{e038}',
        Key::F9 => '\u{e039}',
        Key::F10 => '\u{e03a}',
        Key::F11 => '\u{e03b}',
        Key::F12 => '\u{e03c}',
        Key::NumPad0 => '\u{e01a}',
        Key::NumPad1 => '\u{e01b}',
        Key::NumPad2 => '\u{e01c}',
        Key::NumPad3 => '\u{e01d}',
        Key::NumPad4 => '\u{e01e}',
        Key::NumPad5 => '\u{e01f}',
        Key::NumPad6 => '\u{e020}',
        Key::NumPad7 => '\u{e021}',
        Key::NumPad8 => '\u{e022}',
        Key::NumPad9 => '\u{e023}',
        Key::Multiply => '\u{e024}',
        Key::Add => '\u{e025}',
        Key::Subtract => '\u{e027}',
        Key::Decimal => '\u{e028}',
        Key::Divide => '\u{e029}',
    }
}

#[tokio::test]
async fn press_types_the_w3c_code_point_of_every_key() {
    let driver = form();
    let (_session, field) = found(&driver, "#a").await;
    let keys = [
        Key::Enter,
        Key::Tab,
        Key::Escape,
        Key::Backspace,
        Key::Delete,
        Key::ArrowUp,
        Key::ArrowDown,
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::Home,
        Key::End,
        Key::PageUp,
        Key::PageDown,
    ];

    for key in keys {
        field.press(key).await.expect("press should succeed");
    }

    let typed: Vec<_> = driver
        .requests("/element/e1/value")
        .into_iter()
        .map(|request| request.body["text"].clone())
        .collect();
    let expected: Vec<_> = keys
        .iter()
        .map(|key| json!(w3c_code_point(*key).to_string()))
        .collect();
    assert_eq!(typed, expected);
}

#[tokio::test]
async fn an_attribute_the_element_lacks_is_none_and_an_empty_one_is_empty() {
    // The page script answers `null` for an attribute that is not there.
    let driver = form();
    let (_session, field) = found(&driver, "#a").await;
    assert_eq!(
        field
            .attribute("data-missing")
            .await
            .expect("attribute should succeed"),
        None
    );
    let script = only_request(&driver, "/execute/sync");
    assert_eq!(script["args"][1], json!("data-missing"));

    // `data-flag=""` is there, with no value.
    let driver = MockWebDriver::start(json!({}), |request: &Seen| {
        match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/element") => Reply::Value(element("e1")),
            ("POST", "/execute/sync") => Reply::Value(json!("")),
            _ => Reply::Value(Value::Null),
        }
    });
    let (_session, field) = found(&driver, "#a").await;
    assert_eq!(
        field
            .attribute("data-flag")
            .await
            .expect("attribute should succeed")
            .as_deref(),
        Some("")
    );
}

/// A driver whose element `#a` (`e1`) has gone stale: every command on it,
/// and every script or action that takes it, answers `stale element
/// reference`. `#b` (`e2`) is fine.
fn gone() -> MockWebDriver {
    MockWebDriver::start(json!({}), |request: &Seen| {
        let takes_e1 = request.path.starts_with("/element/e1/")
            || (matches!(request.path.as_str(), "/actions" | "/execute/sync")
                && request.body.to_string().contains("\"e1\""));
        match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/element") => Reply::Value(
                if request.body["value"].as_str().unwrap_or_default() == "#b" {
                    element("e2")
                } else {
                    element("e1")
                },
            ),
            _ if takes_e1 => Reply::Error(404, "stale element reference"),
            _ => Reply::Value(Value::Null),
        }
    })
}

/// `result` is the stale-element error that names `selector`.
fn assert_stale<T: fmt::Debug>(what: &str, selector: &str, result: Result<T, SeleniumBaseError>) {
    match result.map_err(SeleniumBaseError::into_kind) {
        Err(ErrorKind::StaleElement { selector: named }) => {
            assert_eq!(named, selector, "{what}");
        }
        other => panic!("{what}: expected StaleElement, got {other:?}"),
    }
}

#[tokio::test]
async fn every_command_on_a_stale_element_names_the_selector_it_was_found_by() {
    let driver = gone();
    let (_session, stale) = found(&driver, "#a").await;
    let (_other, live) = found(&driver, "#b").await;

    // Reads.
    assert_stale("text", "#a", stale.text().await);
    assert_stale("html", "#a", stale.html().await);
    assert_stale("tag", "#a", stale.tag().await);
    assert_stale("attribute", "#a", stale.attribute("id").await);
    assert_stale("property", "#a", stale.property("value").await);
    assert_stale("bounding_box", "#a", stale.bounding_box().await);
    assert_stale("is_visible", "#a", stale.is_visible().await);
    assert_stale("is_enabled", "#a", stale.is_enabled().await);
    assert_stale("is_selected", "#a", stale.is_selected().await);
    // Actions.
    assert_stale("click", "#a", stale.click().await);
    assert_stale("double_click", "#a", stale.double_click().await);
    assert_stale("right_click", "#a", stale.right_click().await);
    assert_stale("hover", "#a", stale.hover().await);
    assert_stale("clear", "#a", stale.clear().await);
    assert_stale("send_keys", "#a", stale.send_keys("x").await);
    assert_stale("type_text", "#a", stale.type_text("x").await);
    assert_stale("press", "#a", stale.press(Key::Enter).await);
    assert_stale(
        "select_option",
        "#a",
        stale.select_option(SelectBy::Text("Two")).await,
    );
    assert_stale("submit", "#a", stale.submit().await);
    assert_stale("scroll_into_view", "#a", stale.scroll_into_view().await);
    assert_stale("drag_to", "#a", stale.drag_to(&live).await);
    // Searches.
    assert_stale("find", "#a", stale.find(".row").await);
    assert_stale("find_all", "#a", stale.find_all(".row").await);
    assert_stale("parent", "#a", stale.parent().await);

    // A stale target is reported with the element that was being dragged.
    assert_stale("drag_to a stale target", "#b", live.drag_to(&stale).await);
}

#[tokio::test]

async fn a_stale_element_names_the_selector_it_was_found_by() {
    let driver = MockWebDriver::start(json!({}), |request: &Seen| {
        match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/element") => Reply::Value(element("e1")),
            ("GET", "/element/e1/displayed") => Reply::Error(404, "stale element reference"),
            ("GET", "/element/e1/enabled") => Reply::Error(404, "element not interactable"),
            ("GET", "/element/e1/selected") => Reply::Error(500, "javascript error"),
            _ => Reply::Value(Value::Null),
        }
    });
    let (_session, link) = found(&driver, "#a").await;

    match link
        .is_visible()
        .await
        .map_err(SeleniumBaseError::into_kind)
    {
        Err(ErrorKind::StaleElement { selector }) => assert_eq!(selector, "#a"),
        other => panic!("expected StaleElement, got {other:?}"),
    }
    // A refusal as not interactable is told apart, and names the selector too.
    match link
        .is_enabled()
        .await
        .map_err(SeleniumBaseError::into_kind)
    {
        Err(ErrorKind::ElementNotInteractable { selector, .. }) => {
            assert_eq!(selector, "#a")
        }
        other => panic!("expected ElementNotInteractable, got {other:?}"),
    }
    // Any other driver error is passed on as it is.
    assert!(matches!(
        link.is_selected()
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::WebDriver(_))
    ));
}
