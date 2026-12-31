// Tests of the text assertions and waits: the order of their arguments (the
// text first and the selector second, as in Python SeleniumBase) and what they
// look at. They run against the scripted test WebDriver in `webdriver_support` (no
// browser needed). Included (for tests only) at the end of `base_case.rs` like
// the files beside it.

mod tests_text_argument_order {
    use super::webdriver_support::{element, MockWebDriver, Reply};
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    #[derive(Clone, Copy)]
    enum HeadingVisibility {
        Displayed,
        Hidden,
    }

    /// A page with one element, `h1`, which is displayed and says "Welcome".
    /// Every other selector finds nothing.
    fn welcome_page() -> MockWebDriver {
        heading(HeadingVisibility::Displayed)
    }

    /// A page whose only element, `h1`, says "Welcome" with visibility `state`.
    /// Every other selector finds nothing.
    fn heading(state: HeadingVisibility) -> MockWebDriver {
        page(|_| "Welcome", state)
    }

    /// A page whose only element, `h1`, has visibility `state` and says
    /// `says(n)` the n-th time its text is read (counting from 0), so a test
    /// can have the text arrive late. Every other selector finds nothing.
    fn page(says: fn(usize) -> &'static str, state: HeadingVisibility) -> MockWebDriver {
        let displayed = matches!(state, HeadingVisibility::Displayed);
        let reads = Arc::new(AtomicUsize::new(0));
        MockWebDriver::start(json!({}), move |request| {
            let asked_for_h1 = request.body["value"].as_str() == Some("h1");
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") if asked_for_h1 => Reply::Value(element("h1")),
                ("POST", "/element") => Reply::Error(404, "no such element"),
                ("POST", "/elements") if asked_for_h1 => Reply::Value(json!([element("h1")])),
                ("POST", "/elements") => Reply::Value(json!([])),
                ("GET", "/element/h1/text") => Reply::Value(json!(says(
                    reads.fetch_add(1, Ordering::SeqCst)
                ))),
                ("GET", "/element/h1/displayed") => Reply::Value(json!(displayed)),
                ("GET", "/element/h1/enabled") => Reply::Value(json!(true)),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    /// The selectors the driver was asked to find, oldest first.
    fn looked_up(driver: &MockWebDriver) -> Vec<String> {
        ["/element", "/elements"]
            .into_iter()
            .flat_map(|path| driver.requests(path))
            .map(|request| request.body["value"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    #[tokio::test]
    async fn the_text_assertions_take_the_text_first_and_the_selector_second() {
        let driver = welcome_page();
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::ZERO).await.expect("operation should complete before timeout");

        sb.assert_text("Welcome", "h1")
            .await
            .expect("h1 contains Welcome");
        sb.assert_exact_text("Welcome", "h1")
            .await
            .expect("h1 is exactly Welcome");
        sb.assert_exact_text_not_visible("Goodbye", "h1")
            .await
            .expect("h1 does not say Goodbye");
        sb.assert_exact_text_not_visible("Welcome", "h1")
            .await
            .expect_err("h1 does say Welcome");

        assert!(
            looked_up(&driver).iter().all(|selector| selector == "h1"),
            "the driver was asked for something that is not a selector: {:?}",
            looked_up(&driver)
        );
    }

    #[tokio::test]
    async fn the_text_waits_take_the_text_first_and_the_selector_second() {
        let driver = welcome_page();
        let sb = driver.base_case().await;

        sb.wait_for_text("Welcome", "h1", Duration::from_secs(1)).await.expect("wait for text should succeed");
        sb.wait_for_text_visible("Welcome", "h1", Duration::from_secs(1)).await.expect("wait for text visible should succeed");
        sb.wait_for_exact_text_visible("Welcome", "h1", Duration::from_secs(1))
            .await
            .expect("wait for exact text visible should succeed");
        sb.wait_for_exact_text("Welcome", "h1", Duration::from_secs(1)).await.expect("wait for exact text should succeed");
        sb.wait_for_text_not_visible("Goodbye", "h1", Duration::from_secs(1))
            .await
            .expect("wait for text not visible should succeed");
        sb.wait_for_exact_text_not_visible("Goodbye", "h1", Duration::from_secs(1))
            .await
            .expect("wait for exact text not visible should succeed");

        assert!(
            looked_up(&driver).iter().all(|selector| selector == "h1"),
            "the driver was asked for something that is not a selector: {:?}",
            looked_up(&driver)
        );
    }

    #[tokio::test]
    async fn the_text_waits_look_at_the_element_and_nothing_else() {
        // `wait_for_exact_text` used to look at every element of the page,
        // `<title>` and `<script>` included, so it found text the element
        // does not show. It is `h1` that says "Welcome"; "Home" is elsewhere.
        let driver = welcome_page();
        let sb = driver.base_case().await;

        sb.wait_for_exact_text("Home", "h1", Duration::ZERO).await.expect_err("wait for exact text should fail");
        sb.wait_for_exact_text_visible("Home", "h1", Duration::ZERO)
            .await
            .expect_err("wait for exact text visible should fail");
        sb.wait_for_text("Home", "h1", Duration::ZERO).await.expect_err("wait for text should fail");
        sb.wait_for_text_not_visible("Welcome", "h1", Duration::ZERO)
            .await
            .expect_err("wait for text not visible should fail");
        sb.wait_for_exact_text_not_visible("Welcome", "h1", Duration::ZERO)
            .await
            .expect_err("wait for exact text not visible should fail");
        assert!(
            driver.requests("/execute/sync").is_empty(),
            "the waits ran a page script instead of asking for the element"
        );
    }

    #[tokio::test]
    async fn text_in_an_element_that_is_not_displayed_is_not_visible() {
        let driver = heading(HeadingVisibility::Hidden);
        let sb = driver.base_case().await;

        sb.wait_for_text_visible("Welcome", "h1", Duration::ZERO)
            .await
            .expect_err("wait for text visible should fail");
        sb.wait_for_exact_text_visible("Welcome", "h1", Duration::ZERO)
            .await
            .expect_err("wait for exact text visible should fail");
        sb.wait_for_text_not_visible("Welcome", "h1", Duration::ZERO)
            .await
            .expect("wait for text not visible should succeed");
    }

    #[tokio::test]
    async fn the_deferred_text_checks_and_their_delayed_aliases_take_the_text_first() {
        // `delayed_assert_text` used to take the selector first while the
        // method it calls takes the text first, so `("Welcome", "h1")` looked
        // for an element called `Welcome`.
        let driver = welcome_page();
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::ZERO).await.expect("operation should complete before timeout");

        sb.deferred_assert_text("Welcome", "h1").await.expect("deferred assert text should succeed");
        sb.delayed_assert_text("Welcome", "h1").await.expect("delayed assert text should succeed");
        sb.deferred_assert_exact_text("Welcome", "h1").await.expect("deferred assert exact text should succeed");
        sb.delayed_assert_exact_text("Welcome", "h1").await.expect("delayed assert exact text should succeed");
        sb.process_deferred_asserts()
            .await
            .expect("all four checks hold");

        assert!(
            looked_up(&driver).iter().all(|selector| selector == "h1"),
            "the driver was asked for something that is not a selector: {:?}",
            looked_up(&driver)
        );
    }

    #[tokio::test]
    async fn a_deferred_text_check_that_fails_is_reported_when_the_asserts_are_processed() {
        let driver = welcome_page();
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::ZERO).await.expect("operation should complete before timeout");

        sb.delayed_assert_text("Goodbye", "h1").await.expect("delayed assert text should succeed");
        let error = sb
            .process_deferred_asserts()
            .await
            .expect_err("the check failed")
            .to_string();
        assert!(error.contains("Goodbye"), "{error}");
    }

    #[tokio::test]
    async fn the_text_assertions_wait_for_text_that_shows_up_late() {
        // Python's `assert_text` waits for the text; this one used to read the
        // text once and fail on a page that was still loading.
        let late = || page(|read| if read < 2 { "Loading" } else { "Welcome" }, HeadingVisibility::Displayed);
        for check in 0..3 {
            let driver = late();
            let mut sb = driver.base_case().await;
            sb.set_timeout(Duration::from_secs(5)).await.expect("operation should complete before timeout");
            match check {
                0 => sb.assert_text("Welcome", "h1").await,
                1 => sb.assert_text_visible("Welcome", "h1").await,
                _ => sb.assert_exact_text("Welcome", "h1").await,
            }
            .expect("the text shows up on the third look");
        }
    }

    #[tokio::test]
    async fn the_not_visible_assertions_wait_for_the_text_to_go() {
        let going = || page(|read| if read < 2 { "Welcome" } else { "Bye" }, HeadingVisibility::Displayed);
        let driver = going();
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::from_secs(5)).await.expect("operation should complete before timeout");
        sb.assert_text_not_visible("Welcome", "h1")
            .await
            .expect("the text is gone on the third look");

        let driver = going();
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::from_secs(5)).await.expect("operation should complete before timeout");
        sb.assert_exact_text_not_visible("Welcome", "h1")
            .await
            .expect("the text is gone on the third look");

        // Text that stays is reported once the timeout ends.
        let driver = heading(HeadingVisibility::Displayed);
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::ZERO).await.expect("operation should complete before timeout");
        sb.assert_text_not_visible("Welcome", "h1")
            .await
            .expect_err("the text stays");
    }

    #[tokio::test]
    async fn exact_text_ignores_whitespace_at_the_ends() {
        let driver = page(|_| "  Welcome \n", HeadingVisibility::Displayed);
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::ZERO).await.expect("operation should complete before timeout");

        sb.assert_exact_text("Welcome", "h1").await.expect("assert exact text should succeed");
        sb.assert_exact_text(" Welcome ", "h1").await.expect("assert exact text should succeed");
        assert!(sb.is_exact_text_visible("Welcome", "h1").await.expect("is exact text visible should succeed"));
        sb.assert_exact_text("Welcom", "h1").await.expect_err("assert exact text should fail");
    }

    #[tokio::test]
    async fn text_in_an_element_that_is_not_displayed_does_not_pass_an_assertion() {
        let driver = heading(HeadingVisibility::Hidden);
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::ZERO).await.expect("operation should complete before timeout");

        sb.assert_text("Welcome", "h1").await.expect_err("assert text should fail");
        sb.assert_exact_text("Welcome", "h1").await.expect_err("assert exact text should fail");
        sb.assert_text_not_visible("Welcome", "h1").await.expect("assert text not visible should succeed");
    }

    #[tokio::test]
    async fn a_deferred_text_check_waits_a_couple_of_seconds_whatever_the_default_timeout() {
        let driver = page(|read| if read < 2 { "Loading" } else { "Welcome" }, HeadingVisibility::Displayed);
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::ZERO).await.expect("operation should complete before timeout");

        sb.deferred_assert_text("Welcome", "h1").await.expect("deferred assert text should succeed");
        sb.process_deferred_asserts()
            .await
            .expect("the text showed up within the wait of a deferred check");
    }

    #[tokio::test]
    async fn the_find_text_methods_return_the_element_of_the_selector() {
        // Python's `find_text(text, selector)` returns the selector's element;
        // these used to search all of `<body>` and return an `Option`.
        let driver = welcome_page();
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::ZERO).await.expect("operation should complete before timeout");

        for found in [
            sb.find_text("Welcome", "h1").await.expect("find text should succeed"),
            sb.find_exact_text(" Welcome ", "h1").await.expect("find exact text should succeed"),
            sb.find_non_empty_text("h1").await.expect("find non empty text should succeed"),
        ] {
            assert_eq!(found.as_webdriver_element().expect("as webdriver element should succeed").element_id().to_string(), "h1");
        }
        sb.find_text("Goodbye", "h1").await.expect_err("find text should fail");
        sb.find_exact_text("Welcom", "h1").await.expect_err("find exact text should fail");
        sb.find_non_empty_text("h2").await.expect_err("find non empty text should fail");
        assert!(
            looked_up(&driver)
                .iter()
                .all(|selector| selector == "h1" || selector == "h2"),
            "{:?}",
            looked_up(&driver)
        );
        assert!(driver.requests("/execute/sync").is_empty());
    }

    #[tokio::test]
    async fn find_text_waits_for_text_that_shows_up_late() {
        let driver = page(|read| if read < 2 { "Loading" } else { "Welcome" }, HeadingVisibility::Displayed);
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::from_secs(5)).await.expect("operation should complete before timeout");
        sb.find_text("Welcome", "h1")
            .await
            .expect("the text shows up on the third look");
    }

    #[tokio::test]
    async fn the_mfa_code_is_typed_followed_by_enter() {
        // Python types the code plus a newline, so the form is submitted.
        let driver = MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => Reply::Value(element("code")),
                ("POST", "/elements") => Reply::Value(json!([element("code")])),
                ("GET", "/element/code/displayed" | "/element/code/enabled") => {
                    Reply::Value(json!(true))
                }
                _ => Reply::Value(Value::Null),
            }
        });
        let mut sb = driver.base_case().await;
        let secret = "JBSWY3DPEHPK3PXP";

        for enter in 0..2 {
            if enter == 0 {
                sb.enter_totp_code("#code", secret).await.expect("enter totp code should succeed");
            } else {
                sb.enter_mfa_code("#code", secret).await.expect("enter mfa code should succeed");
            }
            let sent = driver.requests("/element/code/value");
            let typed = sent.last().expect("keys were sent").body["text"]
                .as_str()
                .expect("the keys")
                .to_owned();
            assert!(
                typed.len() == 7
                    && typed.ends_with('\n')
                    && typed[..6].chars().all(|c| c.is_ascii_digit()),
                "{typed:?}"
            );
        }
    }

    #[tokio::test]
    async fn swapped_arguments_are_named_in_the_failure() {
        let driver = welcome_page();
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::ZERO).await.expect("operation should complete before timeout");

        // The old order: selector first, text second.
        let message = sb
            .assert_text("h1", "Welcome")
            .await
            .expect_err("no element is called Welcome")
            .to_string();
        assert!(message.contains("swapped"), "{message}");
        let message = sb
            .assert_exact_text("h1", "Welcome")
            .await
            .expect_err("no element is called Welcome")
            .to_string();
        assert!(message.contains("swapped"), "{message}");
    }

    #[tokio::test]
    async fn a_failed_text_assertion_names_the_text_and_the_selector() {
        let driver = welcome_page();
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::ZERO).await.expect("operation should complete before timeout");

        let error = sb
            .assert_text("Goodbye", "h1")
            .await
            .expect_err("h1 does not say Goodbye");
        let message = error.to_string();
        assert!(
            message.contains("Goodbye") && message.contains("h1"),
            "{message}"
        );
    }

    #[tokio::test]
    async fn assert_shadow_text_takes_the_text_first_and_the_selector_second() {
        // It used to take (selector, text). It is `assert_text` for a selector
        // that may cross shadow roots, so the order is the same.
        let driver = welcome_page();
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::ZERO).await.expect("operation should complete before timeout");

        sb.assert_shadow_text("Welcome", "h1")
            .await
            .expect("the heading says Welcome");

        // The old order is a different expectation: the text is not the selector.
        let message = sb
            .assert_shadow_text("h1", "Welcome")
            .await
            .expect_err("no element is called Welcome")
            .to_string();
        assert!(message.contains("Welcome") && message.contains("h1"), "{message}");
    }

    #[tokio::test]
    async fn wait_takes_duration() {
        let driver = welcome_page();
        let sb = driver.base_case().await;

        let started = std::time::Instant::now();
        sb.wait(Duration::from_millis(200)).await;
        assert!(started.elapsed() >= Duration::from_millis(190));
        sb.wait(Duration::ZERO).await;
    }
}

// What `get_text` answers for a field and for anything else. Python's
// `get_text` (`base_case.py`, `page_actions.py`) reads `element.text` and, for
// an `input` or a `textarea`, `element.get_property("value")` instead.
mod tests_get_text {
    use super::webdriver_support::{element, MockWebDriver, Reply};
    use serde_json::{json, Value};
    use std::time::Duration;

    /// A form: `#name` is an `<input>` and `#bio` a `<textarea>`, each with a
    /// value that is not the text the driver renders for it (none for the
    /// input, what the textarea was written with); `#title` is a `<div>` that
    /// shows "Order form" and has a `value` property that is no business of
    /// anyone's.
    fn form() -> MockWebDriver {
        MockWebDriver::start(json!({}), |request| {
            let asked = request.body["value"].as_str().unwrap_or_default();
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => match asked {
                    "#name" => Reply::Value(element("name")),
                    "#bio" => Reply::Value(element("bio")),
                    "#title" => Reply::Value(element("title")),
                    _ => Reply::Error(404, "no such element"),
                },
                ("GET", "/element/name/name") => Reply::Value(json!("input")),
                ("GET", "/element/name/text") => Reply::Value(json!("")),
                ("GET", "/element/name/property/value") => Reply::Value(json!("Ada Lovelace")),
                ("GET", "/element/bio/name") => Reply::Value(json!("textarea")),
                ("GET", "/element/bio/text") => Reply::Value(json!("Written first")),
                ("GET", "/element/bio/property/value") => Reply::Value(json!("Typed since")),
                ("GET", "/element/title/name") => Reply::Value(json!("div")),
                ("GET", "/element/title/text") => Reply::Value(json!("Order form")),
                ("GET", "/element/title/property/value") => Reply::Value(json!("not a field")),
                ("GET", path) if path.ends_with("/displayed") => Reply::Value(json!(true)),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    #[tokio::test]
    async fn the_text_of_an_input_or_a_textarea_is_its_value() {
        let driver = form();
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::from_secs(1)).await.expect("operation should complete before timeout");

        assert_eq!(sb.text("#name").await.expect("read HTTP response text"), "Ada Lovelace");
        assert_eq!(sb.text("#bio").await.expect("read HTTP response text"), "Typed since");
        // The alias reads the same.
        assert_eq!(sb.text_of_element("#name").await.expect("text of element should succeed"), "Ada Lovelace");
    }

    #[tokio::test]
    async fn the_text_of_anything_else_is_what_the_driver_renders() {
        let driver = form();
        let sb = driver.base_case().await;

        assert_eq!(sb.text("#title").await.expect("read HTTP response text"), "Order form");
        // The value of a `div` is not asked for.
        assert!(
            driver.requests("/element/title/property/value").is_empty(),
            "{:?}",
            driver.all_requests()
        );
    }

    #[tokio::test]
    async fn the_non_empty_text_checks_read_the_value_of_a_field() {
        // Python's `is_non_empty_text_visible` and
        // `wait_for_non_empty_text_visible` read `get_property("value")` of an
        // `input` or a `textarea`; the text the driver renders for an input
        // is empty.
        let driver = form();
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::from_secs(1)).await.expect("operation should complete before timeout");

        assert!(sb.is_non_empty_text_visible("#name").await.expect("is non empty text visible should succeed"));
        assert!(sb.is_non_empty_text_visible("#bio").await.expect("is non empty text visible should succeed"));
        assert!(sb.is_non_empty_text_visible("#title").await.expect("is non empty text visible should succeed"));
        sb.assert_non_empty_text("#name").await.expect("assert non empty text should succeed");
        sb.wait_for_non_empty_text("#name", Duration::from_secs(1))
            .await
            .expect("wait for non empty text should succeed");
        sb.wait_for_non_empty_text_visible("#name", Duration::from_secs(1))
            .await
            .expect("wait for non empty text visible should succeed");
        let found = sb.find_non_empty_text("#name").await.expect("find non empty text should succeed");
        assert_eq!(found.as_webdriver_element().expect("as webdriver element should succeed").element_id().to_string(), "name");
    }

    #[tokio::test]
    async fn the_find_text_methods_read_the_value_of_a_field() {
        // Python's `wait_for_text_visible` and `wait_for_exact_text_visible`
        // compare the value of an `input` or a `textarea`, not the text the
        // driver renders for it (empty for an input, what a textarea was
        // written with).
        let driver = form();
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::ZERO).await.expect("operation should complete before timeout");

        let found = sb.find_text("Ada", "#name").await.expect("find text should succeed");
        assert_eq!(found.as_webdriver_element().expect("as webdriver element should succeed").element_id().to_string(), "name");
        sb.find_exact_text(" Ada Lovelace ", "#name").await.expect("find exact text should succeed");
        sb.find_text("Typed", "#bio").await.expect("find text should succeed");
        sb.find_exact_text("Typed since", "#bio").await.expect("find exact text should succeed");

        sb.find_exact_text("Ada", "#name").await.expect_err("find exact text should fail");
        sb.find_text("Written", "#bio").await.expect_err("find text should fail");
    }
}

mod tests_parity_and_ergonomics {
    use super::webdriver_support::{MockWebDriver, Reply, element};
    use super::*;
    use serde_json::{Value, json};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[tokio::test]
    async fn text_content_reads_dom_text_content_even_when_hidden() {
        let driver = MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => Reply::Value(element("hidden-1")),
                ("GET", "/element/hidden-1/text") => {
                    panic!("text_content should read DOM textContent, not rendered /text")
                }
                ("GET", "/element/hidden-1/property/textContent") => {
                    Reply::Value(json!("secret hidden text"))
                }
                _ => Reply::Value(Value::Null),
            }
        });
        let sb = driver.base_case().await;
        let text = sb
            .text_content("#hidden")
            .await
            .expect("text_content should succeed");
        assert_eq!(text, "secret hidden text");
    }

    #[tokio::test]
    async fn execute_script_with_and_as_pass_args_and_deserialize() {
        let driver = MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/execute/sync") => {
                    let args = request.body["args"].clone();
                    Reply::Value(json!({ "sum": 42, "received": args }))
                }
                _ => Reply::Value(Value::Null),
            }
        });
        let sb = driver.base_case().await;
        let raw = sb
            .execute_script_with("return arguments[0] + arguments[1];", [json!(40), json!(2)])
            .await
            .expect("execute_script_with should succeed");
        assert_eq!(raw["received"], json!([40, 2]));

        #[derive(serde::Deserialize, Debug, PartialEq, Eq)]
        struct SumReply {
            sum: u32,
        }
        let typed: SumReply = sb
            .execute_script_as("return { sum: 42 };")
            .await
            .expect("execute_script_as should deserialize");
        assert_eq!(typed, SumReply { sum: 42 });
    }

    #[tokio::test]
    async fn safe_execute_script_recovers_js_errors_but_propagates_session_errors() {
        let detached = BaseCase::without_session(BrowserConfig::default());
        let err = detached
            .safe_execute_script("return 1;", Value::Null)
            .await
            .expect_err("missing session must not be swallowed");
        assert!(matches!(err.kind(), ErrorKind::SessionNotStarted), "{err:?}");

        let driver = MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/execute/sync") => Reply::Error(500, "javascript error: boom"),
                _ => Reply::Value(Value::Null),
            }
        });
        let sb = driver.base_case().await;
        let fallback = sb
            .safe_execute_script("throw new Error('boom');", json!("fallback"))
            .await
            .expect("JS exception should return default");
        assert_eq!(fallback, json!("fallback"));
    }

    #[tokio::test]
    async fn deferred_asserts_return_bool_and_record_failures() {
        let driver = MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") if request.body["value"] == "#present" => {
                    Reply::Value(element("e1"))
                }
                ("POST", "/element") => Reply::Error(404, "no such element"),
                ("GET", "/element/e1/displayed") => Reply::Value(json!(true)),
                ("GET", "/element/e1/text") => Reply::Value(json!("Ready")),
                _ => Reply::Value(Value::Null),
            }
        });
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::ZERO)
            .await
            .expect("set zero timeout");

        assert!(
            sb.deferred_assert_element("#present")
                .await
                .expect("deferred_assert_element should succeed")
        );
        assert!(
            !sb.deferred_assert_element("#missing")
                .await
                .expect("deferred_assert_element records failure instead of erring")
        );
        assert!(
            !sb.deferred_assert_text("Other", "#present")
                .await
                .expect("deferred_assert_text records failure instead of erring")
        );
        let err = sb
            .process_deferred_asserts()
            .await
            .expect_err("process_deferred_asserts must report the 2 recorded failures");
        assert!(matches!(err.kind(), ErrorKind::AssertionFailed(_)), "{err:?}");
    }

    #[tokio::test]
    async fn screen_rect_and_window_rect_return_named_structs() {
        let driver = MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/execute/sync") => Reply::Value(json!({
                    "width": 2560.0,
                    "height": 1440.0,
                    "availWidth": 2560.0,
                    "availHeight": 1400.0,
                    "availLeft": 0.0,
                    "availTop": 40.0,
                    "colorDepth": 30,
                    "pixelDepth": 30
                })),
                _ => Reply::Value(Value::Null),
            }
        });
        let sb = driver.base_case().await;
        let screen = sb.screen_rect().await.expect("screen_rect should succeed");
        assert_eq!((screen.width, screen.height), (2560.0, 1440.0));
        assert_eq!((screen.avail_width, screen.avail_height), (2560.0, 1400.0));
        assert_eq!((screen.avail_left, screen.avail_top), (0.0, 40.0));
        assert_eq!((screen.color_depth, screen.pixel_depth), (30, 30));

        let rect = crate::WindowRect::new(12, 34, 1280, 720);
        assert_eq!(rect.position(), crate::WindowPosition::new(12, 34));
        assert_eq!(rect.size(), crate::WindowSize::new(1280, 720));
    }

    #[tokio::test]
    async fn numeric_text_waits_using_default_timeout_instead_of_zero() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let driver = MockWebDriver::start(json!({}), move |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => Reply::Value(element("price")),
                ("GET", "/element/price/displayed") => Reply::Value(json!(true)),
                ("GET", "/element/price/name") => Reply::Value(json!("span")),
                ("GET", "/element/price/text") => {
                    if counter.fetch_add(1, Ordering::Relaxed) == 0 {
                        Reply::Value(json!("loading"))
                    } else {
                        Reply::Value(json!("99.5"))
                    }
                }
                _ => Reply::Value(Value::Null),
            }
        });
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::from_secs(2))
            .await
            .expect("set timeout");
        let text = sb
            .numeric_text("#price")
            .await
            .expect("numeric_text should poll until numeric");
        assert_eq!(text, "99.5");
        assert!(calls.load(Ordering::Relaxed) >= 2);
    }

    #[test]
    fn format_timeout_short_preserves_whole_and_fractional_durations() {
        assert_eq!(format_timeout_short(Duration::ZERO), "0s");
        assert_eq!(format_timeout_short(Duration::from_secs(5)), "5s");
        assert_eq!(format_timeout_short(Duration::from_millis(250)), "250ms");
        assert_eq!(format_timeout_short(Duration::from_millis(1_500)), "1.5s");
    }
}

