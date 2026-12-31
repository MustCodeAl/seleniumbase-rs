// Tests of the scripts `BaseCase` sends to a page and of how its waits end,
// against the scripted test WebDriver in `webdriver_support` (no browser needed).
// Included (for tests only) at the end of `base_case.rs` like the files beside it.

/// A script cut into its code and its string literals, the way a JavaScript
/// engine reads it, so a test can see whether text that came from a caller
/// stayed *data*.
#[derive(Debug, PartialEq)]
struct ReadScript {
    /// The code with every string literal replaced by `S`.
    skeleton: String,
    /// What each string literal evaluates to, in order.
    literals: Vec<String>,
}

impl ReadScript {
    /// Reads `script`, or says why an engine would not: a literal that never
    /// ends, or one with a raw line terminator in it (which ends the literal
    /// in engines older than ES2019, or is a syntax error for `\n` and `\r`).
    fn read(script: &str) -> Result<Self, String> {
        fn hex(chars: &mut std::str::Chars<'_>, digits: usize) -> Result<char, String> {
            let text: String = chars.by_ref().take(digits).collect();
            u32::from_str_radix(&text, 16)
                .ok()
                .and_then(char::from_u32)
                .ok_or_else(|| format!("bad escape \\x{text}"))
        }

        let mut skeleton = String::new();
        let mut literals = Vec::new();
        let mut chars = script.chars();
        while let Some(c) = chars.next() {
            if c != '\'' && c != '"' {
                skeleton.push(c);
                continue;
            }
            let mut value = String::new();
            loop {
                match chars.next().ok_or("a string literal never ends")? {
                    end if end == c => break,
                    '\\' => match chars.next().ok_or("a backslash ends the script")? {
                        'n' => value.push('\n'),
                        'r' => value.push('\r'),
                        't' => value.push('\t'),
                        'b' => value.push('\u{8}'),
                        'f' => value.push('\u{c}'),
                        'v' => value.push('\u{b}'),
                        '0' => value.push('\0'),
                        'x' => value.push(hex(&mut chars, 2)?),
                        'u' => value.push(hex(&mut chars, 4)?),
                        '\n' | '\r' | '\u{2028}' | '\u{2029}' => {
                            return Err("a line continuation inside a string literal".to_owned())
                        }
                        other => value.push(other),
                    },
                    '\n' | '\r' | '\u{2028}' | '\u{2029}' => {
                        return Err("a raw line terminator inside a string literal".to_owned())
                    }
                    other => value.push(other),
                }
            }
            skeleton.push('S');
            literals.push(value);
        }
        Ok(Self { skeleton, literals })
    }
}

mod tests_page_scripts {
    use super::webdriver_support::{element, MockWebDriver, Reply};
    use super::*;
    use serde_json::json;

    /// Text a test case or a page could hold, each of which breaks a script
    /// that pastes it between quotes or lets it end the literal.
    const HOSTILE: [&str; 8] = [
        "a[title='x']",
        "x'); alert(1); ('",
        r#"say "hi" and C:\dir\new"#,
        "line one\nline two\r\n\ttabbed",
        "separators \u{2028} and \u{2029} inside",
        "</script><!-- &amp; -->",
        "emoji 🦀 and 日本語",
        "",
    ];

    /// A driver that finds one element for any selector and answers every
    /// other command with `null`.
    fn quiet_driver() -> MockWebDriver {
        MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => Reply::Value(element("e1")),
                ("POST", "/elements") => Reply::Value(json!([element("e1")])),
                _ => Reply::Value(serde_json::Value::Null),
            }
        })
    }

    /// The last script the driver was asked to run.
    fn last_script(driver: &MockWebDriver) -> String {
        driver
            .requests("/execute/sync")
            .last()
            .and_then(|request| request.body["script"].as_str().map(str::to_owned))
            .expect("a script was sent")
    }

    /// `text` with every run of white space as one space.
    fn squash(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Checks that `script` is `skeleton` (white space aside) with exactly
    /// `literals` in its string literals, so nothing the caller passed became
    /// code.
    fn assert_inert(script: &str, skeleton: &str, literals: &[&str]) {
        let read = ReadScript::read(script).unwrap_or_else(|why| panic!("{why}: {script:?}"));
        assert_eq!(
            squash(&read.skeleton),
            squash(skeleton),
            "script: {script:?}"
        );
        assert_eq!(read.literals, literals, "script: {script:?}");
    }

    /// Calls `$call` once for each text in `HOSTILE` (named `$text` for the
    /// call and the literals) and checks the script it sent with
    /// `assert_inert`. The call may fail; the script is what is checked.
    macro_rules! assert_script {
        ($driver:expr, $text:ident, $call:expr, $skeleton:expr, $literals:expr) => {
            for $text in HOSTILE {
                let _ = $call.await;
                assert_inert(&last_script(&$driver), $skeleton, &$literals);
            }
        };
    }

    #[test]
    fn the_reader_sees_through_quotes_and_escapes() {
        let read = ReadScript::read(r#"f('it\'s', "a\"b\n\u003c", 'x');"#).expect("read from stream");
        assert_eq!(read.skeleton, "f(S, S, S);");
        assert_eq!(read.literals, ["it's", "a\"b\n<", "x"]);
    }

    #[test]
    fn the_reader_rejects_what_an_engine_would_reject() {
        assert!(ReadScript::read("f('x');").is_ok());
        assert!(
            ReadScript::read("f('it's');").is_err(),
            "an apostrophe ends the literal"
        );
        assert!(ReadScript::read("f('a\nb');").is_err(), "a raw newline");
        assert!(
            ReadScript::read("f(\"a\u{2028}b\");").is_err(),
            "a raw line separator"
        );
        assert!(ReadScript::read("f(\"open").is_err(), "no end");
    }

    #[tokio::test]
    async fn js_click_keeps_the_selector_out_of_its_script() {
        let driver = quiet_driver();
        let mut sb = driver.base_case().await;
        for css in HOSTILE {
            if css.is_empty() {
                            // An empty selector is refused before a script is sent.
                            sb.js_click(css).await.expect_err("js click should fail");
                            continue;
                        }
                        sb.js_click(css).await.expect("js click should succeed");
            assert_inert(&last_script(&driver), "arguments[0].click();", &[]);
        }
    }

    #[tokio::test]
    async fn js_type_keeps_the_selector_and_the_text_inside_their_strings() {
        let driver = quiet_driver();
        let mut sb = driver.base_case().await;
        for text in HOSTILE {
            let css = format!("input[name='{text}']");
            sb.js_type(&css, text).await.expect("js type should succeed");
            assert_inert(
                &last_script(&driver),
                "document.querySelector(S).value = S;",
                &[&css, text],
            );
        }
    }

    #[tokio::test]
    async fn set_attribute_keeps_every_argument_inside_its_string() {
        let driver = quiet_driver();
        let mut sb = driver.base_case().await;
        for value in HOSTILE {
            let css = format!("a[title='{value}']");
            let attribute = format!("data-{value}");
            sb.set_attribute(&css, &attribute, value).await.expect("set attribute should succeed");
            assert_inert(
                &last_script(&driver),
                "document.querySelector(S).setAttribute(S, S);",
                &[&css, &attribute, value],
            );
        }
    }

    #[tokio::test]
    async fn remove_attribute_keeps_every_argument_inside_its_string() {
        let driver = quiet_driver();
        let mut sb = driver.base_case().await;
        for name in HOSTILE {
            let css = format!("a[title='{name}']");
            sb.remove_attribute(&css, name).await.expect("remove attribute should succeed");
            assert_inert(
                &last_script(&driver),
                "document.querySelector(S).removeAttribute(S);",
                &[&css, name],
            );
        }
    }

    #[tokio::test]
    async fn scroll_to_keeps_the_selector_inside_its_string() {
        let driver = quiet_driver();
        let sb = driver.base_case().await;
        for css in HOSTILE {
            sb.scroll_to(css).await.expect("scroll to should succeed");
            assert_inert(
                &last_script(&driver),
                "document.querySelector(S).scrollIntoView();",
                &[css],
            );
        }
    }

    #[tokio::test]
    async fn local_storage_keys_and_values_stay_inside_their_strings() {
        let driver = quiet_driver();
        let sb = driver.base_case().await;
        for text in HOSTILE {
            let key = format!("key '{text}'");
            sb.set_local_storage_item(&key, text).await.expect("set local storage item should succeed");
            assert_inert(
                &last_script(&driver),
                "window.localStorage.setItem(S, S);",
                &[&key, text],
            );
            sb.local_storage_item(&key).await.expect("local storage item should succeed");
            assert_inert(
                &last_script(&driver),
                "return window.localStorage.getItem(S);",
                &[&key],
            );
            sb.remove_local_storage_item(&key).await.expect("remove local storage item should succeed");
            assert_inert(
                &last_script(&driver),
                "window.localStorage.removeItem(S);",
                &[&key],
            );
        }
    }

    /// Checks that `script` reads as complete string literals and that each of
    /// `values` is one of them. For scripts too long to spell out in full.
    fn assert_carries(script: &str, values: &[&str]) {
        let read = ReadScript::read(script).unwrap_or_else(|why| panic!("{why}: {script:?}"));
        for value in values {
            assert!(
                read.literals.iter().any(|literal| literal == value),
                "{value:?} is not a string literal of {script:?}"
            );
        }
    }

    #[tokio::test]
    async fn the_element_helpers_keep_their_arguments_inside_strings() {
        let driver = quiet_driver();
        let mut sb = driver.base_case().await;
        assert_script!(
            driver,
            css,
            sb.focus(css),
            "document.querySelector(S).focus();",
            [css]
        );
        assert_script!(
            driver,
            css,
            sb.js_click_all(css),
            "document.querySelectorAll(S).forEach(e => e.click());",
            [css]
        );
        assert_script!(
            driver,
            css,
            sb.jquery_click(css),
            "(function(){ if (window.jQuery && jQuery(S).length) { jQuery(S)[0].click(); } \
             else { document.querySelector(S).click(); } })();",
            [css, css, css]
        );
        assert_script!(
            driver,
            css,
            sb.hide_element(css),
            "document.querySelector(S).style.display=S;",
            [css, "none"]
        );
        assert_script!(
            driver,
            css,
            sb.show_element(css),
            "document.querySelector(S).style.display=S;",
            [css, "block"]
        );
        assert_script!(
            driver,
            css,
            sb.remove_element(css),
            "var e=document.querySelector(S); if(e) e.parentNode.removeChild(e);",
            [css]
        );
        for value in HOSTILE {
                    // The value travels as an argument of a fixed script.
                    sb.set_value(&format!("input[value='{value}']"), value)
                        .await
                        .expect("set value should succeed");
                    assert_inert(
                        &last_script(&driver),
                        "arguments[0].value = arguments[1]; return arguments[0].getAttribute(S);",
                        &["type"],
                    );
                    let sent = driver.requests("/execute/sync").pop().expect("a script");
                    assert_eq!(sent.body["args"][1], *value);
                }
        for css in [HOSTILE[0], HOSTILE[4]] {
            sb.smooth_scroll_to(css).await.expect("smooth scroll to should succeed");
            assert_inert(
                &last_script(&driver),
                "document.querySelector(S).scrollIntoView({behavior: S, block: S});",
                &[css, "smooth", "center"],
            );
        }
    }

    #[tokio::test]
    async fn session_storage_keys_and_values_stay_inside_their_strings() {
        let driver = quiet_driver();
        let sb = driver.base_case().await;
        for text in HOSTILE {
            let key = format!("key '{text}'");
            sb.set_session_storage_item(&key, text).await.expect("set session storage item should succeed");
            assert_inert(
                &last_script(&driver),
                "window.sessionStorage.setItem(S, S);",
                &[&key, text],
            );
            sb.session_storage_item(&key).await.expect("session storage item should succeed");
            assert_inert(
                &last_script(&driver),
                "return window.sessionStorage.getItem(S);",
                &[&key],
            );
            sb.remove_session_storage_item(&key).await.expect("remove session storage item should succeed");
            assert_inert(
                &last_script(&driver),
                "window.sessionStorage.removeItem(S);",
                &[&key],
            );
        }
    }

    #[tokio::test]
    async fn a_posted_message_stays_inside_its_string() {
        // Messenger answers true to the post script, so the message is posted
        // at once and the last script is the one that carries it.
        let driver = MockWebDriver::start(json!({}), |request| match request.path.as_str() {
            "/execute/sync" => Reply::Value(json!(true)),
            _ => Reply::Value(serde_json::Value::Null),
        });
        let sb = driver.base_case().await;
        for message in HOSTILE {
            sb.post_message(message)
                .duration(Duration::from_millis(1))
                .pause(false)
                .await
                .expect("pause should succeed");
            assert_carries(&last_script(&driver), &[message]);
        }
    }

    #[tokio::test]
    async fn the_dom_helpers_keep_their_arguments_inside_strings() {
        let driver = quiet_driver();
        let mut sb = driver.base_case().await;
        assert_script!(
            driver,
            html,
            sb.set_content(html),
            "document.body.innerHTML = S;",
            [html]
        );
        assert_script!(
            driver,
            css,
            sb.remove_elements(css),
            "document.querySelectorAll(S).forEach(el => el.remove());",
            [css]
        );
        assert_script!(
            driver,
            css,
            sb.hide_elements(css),
            "document.querySelectorAll(S).forEach(el => el.style.display = S);",
            [css, "none"]
        );
        assert_script!(
            driver,
            css,
            sb.show_elements(css),
            "document.querySelectorAll(S).forEach(el => el.style.display = S);",
            [css, ""]
        );
        assert_script!(
            driver,
            name,
            sb.remove_attributes(name, name),
            "document.querySelectorAll(S).forEach(el => el.removeAttribute(S));",
            [name, name]
        );
        assert_script!(
            driver,
            value,
            sb.set_attributes(value, value, value),
            "document.querySelectorAll(S).forEach(el => el.setAttribute(S, S));",
            [value, value, value]
        );
        assert_script!(
            driver,
            css,
            sb.parent(css),
            "return document.querySelector(S)?.parentElement;",
            [css]
        );
        assert_script!(
            driver,
            href,
            sb.add_css_link(href),
            "var l=document.createElement(S); l.rel=S; l.href=S; document.head.appendChild(l);",
            ["link", "stylesheet", href]
        );
        assert_script!(
            driver,
            src,
            sb.add_js_link(src),
            "var s=document.createElement(S); s.src=S; document.head.appendChild(s);",
            ["script", src]
        );
        assert_script!(
            driver,
            css,
            sb.add_css_style(css),
            "var s=document.createElement(S); s.textContent=S; document.head.appendChild(s);",
            ["style", css]
        );
        assert_script!(
            driver,
            js,
            sb.add_js_code(js),
            "var s=document.createElement(S); s.textContent=S; document.head.appendChild(s);",
            ["script", js]
        );
        assert_script!(
            driver,
            text,
            sb.add_meta_tag(text, text),
            "var m=document.createElement(S); m.name=S; m.content=S; \
             document.head.appendChild(m);",
            ["meta", text, text]
        );
    }

    #[tokio::test]
    async fn the_attribute_and_select_helpers_keep_their_arguments_inside_strings() {
        let driver = quiet_driver();
        let mut sb = driver.base_case().await;
        assert_script!(
            driver,
            text,
            sb.is_attribute_present(text, text),
            "var el = document.querySelector(S); return !!(el && el.hasAttribute(S));",
            [text, text]
        );
        assert_script!(
            driver,
            css,
            sb.scroll_into_view(css),
            "document.querySelector(S).scrollIntoView();",
            [css]
        );
        assert_script!(
            driver,
            css,
            sb.slow_scroll_to(css),
            "document.querySelector(S).scrollIntoView({behavior: S});",
            [css, "smooth"]
        );
        assert_script!(
            driver,
            css,
            sb.select_all_options(css),
            "var s = document.querySelector(S); if (s) { for (var i = 0; \
             i < s.options.length; i++) s.options[i].selected = true; \
             s.dispatchEvent(new Event(S)); }",
            [css, "change"]
        );
        assert_script!(
            driver,
            css,
            sb.unselect_all(css),
            "var s = document.querySelector(S); if (s) { for (var i = 0; \
             i < s.options.length; i++) s.options[i].selected = false; \
             s.dispatchEvent(new Event(S)); }",
            [css, "change"]
        );
    }

    #[tokio::test]
    async fn the_jquery_style_helpers_keep_their_arguments_inside_strings() {
        let driver = quiet_driver();
        let mut sb = driver.base_case().await;
        assert_script!(
            driver,
            css,
            sb.jquery_click_all(css),
            "document.querySelectorAll(S).forEach(el => el.click());",
            [css]
        );
        assert_script!(
            driver,
            text,
            sb.jquery_type(text, text),
            "document.querySelectorAll(S).forEach(el => { el.value = S; \
             el.dispatchEvent(new Event(S)); el.dispatchEvent(new Event(S)); });",
            [text, text, "input", "change"]
        );
        assert_script!(
            driver,
            text,
            sb.jquery_update_text(text, text),
            "document.querySelectorAll(S).forEach(el => el.textContent = S);",
            [text, text]
        );
        assert_script!(
            driver,
            text,
            sb.js_update_text(text, text),
            "document.querySelectorAll(S).forEach(el => { if (S in el) el.value = S; \
             el.dispatchEvent(new Event(S)); el.dispatchEvent(new Event(S)); });",
            [text, "value", text, "input", "change"]
        );
    }

    #[test]
    fn the_scripts_built_from_a_url_or_a_selector_keep_it_inside_its_string() {
        for text in HOSTILE {
            assert_carries(&element_in_iframe_script(text), &[text]);
            for kind in [PageResource::Script, PageResource::Stylesheet] {
                assert_carries(&load_resource_script(kind, text, None), &[text]);
            }
        }
    }
}

mod tests_wait_errors {
    use super::webdriver_support::{element, MockWebDriver, Reply};
    use super::*;
    use serde_json::{json, Value};

    /// A driver whose page has the given `title`, finds an element for every
    /// lookup when `found` (and none otherwise), and answers every script with
    /// `answer`.
    #[derive(Clone, Copy)]
    enum MockElement {
        Missing,
        Present,
    }

    fn mock_page(title: &str, element_state: MockElement, answer: Value) -> MockWebDriver {
        let found = matches!(element_state, MockElement::Present);
        let title = title.to_owned();
        MockWebDriver::start(json!({}), move |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/title") => Reply::Value(json!(title)),
                ("POST", "/execute/sync") => Reply::Value(answer.clone()),
                ("POST", "/element") if found => Reply::Value(element("e1")),
                ("POST", "/element") => Reply::Error(404, "no such element"),
                ("POST", "/elements") if found => Reply::Value(json!([element("e1")])),
                ("POST", "/elements") => Reply::Value(json!([])),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    /// The message of the `WaitTimeout` in `result`; panics with what came
    /// instead (an `AssertionFailed` is what these waits used to return).
    fn timed_out<T: std::fmt::Debug>(result: Result<T, SeleniumBaseError>) -> String {
        match result {
            Err(error) if matches!(error.kind(), ErrorKind::WaitTimeout(_)) => {
                let ErrorKind::WaitTimeout(message) = error.into_kind() else {
                    unreachable!()
                };
                message
            }
            other => panic!("expected a WaitTimeout, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_title_that_never_matches_times_out_naming_the_title_it_saw() {
        let driver = mock_page("Welcome page", MockElement::Missing, Value::Null);
        let sb = driver.base_case().await;
        let message = timed_out(sb.wait_for_title("Dashboard", Duration::ZERO).await);
        assert!(message.contains("Dashboard"), "{message}");
        assert!(message.contains("Welcome page"), "{message}");
    }

    #[tokio::test]
    async fn a_title_that_matches_ends_the_wait() {
        let driver = mock_page("My Dashboard", MockElement::Missing, Value::Null);
        let sb = driver.base_case().await;
        sb.wait_for_title("Dashboard", Duration::ZERO)
            .await
            .expect("wait for title should succeed");
    }

    #[tokio::test]
    async fn an_attribute_that_never_appears_times_out() {
        let driver = mock_page("", MockElement::Missing, json!(false));
        let sb = driver.base_case().await;
        let message = timed_out(sb.wait_for_attribute("#app", "data-ready").timeout(Duration::ZERO).await);
        assert!(
            message.contains("#app") && message.contains("data-ready"),
            "{message}"
        );

        let driver = driver_with_answer(true);
        let sb = driver.base_case().await;
        sb.wait_for_attribute("#app", "data-ready").timeout(Duration::ZERO)
            .await
            .expect("operation should complete before timeout");
    }

    #[tokio::test]
    async fn an_attribute_that_never_goes_away_times_out() {
        let driver = mock_page("", MockElement::Missing, json!(true));
        let sb = driver.base_case().await;
        let message = timed_out(
            sb.wait_for_attribute_not_present("#app", "data-busy").timeout(Duration::ZERO)
                .await,
        );
        assert!(
            message.contains("#app") && message.contains("data-busy"),
            "{message}"
        );

        let driver = driver_with_answer(false);
        let sb = driver.base_case().await;
        sb.wait_for_attribute_not_present("#app", "data-busy").timeout(Duration::ZERO)
            .await
            .expect("operation should complete before timeout");
    }

    /// A driver that answers every script with `answer`.
    fn driver_with_answer(answer: bool) -> MockWebDriver {
        mock_page("", MockElement::Missing, json!(answer))
    }

    #[tokio::test]
    async fn text_that_never_appears_times_out() {
        let driver = mock_page("", MockElement::Missing, json!(false));
        let sb = driver.base_case().await;
        let message = timed_out(
            sb.wait_for_exact_text("All done", "#status", Duration::ZERO)
                .await,
        );
        assert!(
            message.contains("All done") && message.contains("#status"),
            "{message}"
        );
    }

    #[tokio::test]
    async fn a_link_that_never_appears_times_out() {
        let driver = mock_page("", MockElement::Missing, Value::Null);
        let sb = driver.base_case().await;
        let message = timed_out(sb.wait_for_link_text("Sign in", Duration::ZERO).await);
        assert!(message.contains("Sign in"), "{message}");
        let message = timed_out(
            sb.wait_for_partial_link_text("Sign", Duration::ZERO).await,
        );
        assert!(message.contains("Sign"), "{message}");

        let driver = mock_page("", MockElement::Present, Value::Null);
        let sb = driver.base_case().await;
        sb.wait_for_link_text("Sign in", Duration::ZERO)
            .await
            .expect("wait for link text should succeed");
        sb.wait_for_partial_link_text("Sign", Duration::ZERO)
            .await
            .expect("wait for partial link text should succeed");
    }

    #[tokio::test]
    async fn none_of_the_elements_appearing_times_out_naming_them() {
        let driver = mock_page("", MockElement::Missing, Value::Null);
        let sb = driver.base_case().await;
        let message = timed_out(
            sb.wait_for_any_of_elements_present(&["#a", "#b"], Duration::ZERO)
                .await,
        );
        assert!(
            message.contains("#a") && message.contains("#b"),
            "{message}"
        );

        let driver = mock_page("", MockElement::Present, Value::Null);
        let sb = driver.base_case().await;
        sb.wait_for_any_of_elements_present(&["#a", "#b"], Duration::ZERO)
            .await
            .expect("wait for any of elements present should succeed");
    }

    #[tokio::test]
    async fn a_selector_that_cannot_match_is_reported_at_once() {
        let driver = mock_page("", MockElement::Missing, Value::Null);
        let sb = driver.base_case().await;
        let waited = tokio::time::timeout(
            Duration::from_secs(5),
            sb.wait_for_any_of_elements_present(&["#a", ""], Duration::from_secs(30)),
        )
        .await
        .expect("an empty selector is not worth waiting 30 seconds for");
        assert!(matches!(waited.as_ref().map_err(SeleniumBaseError::kind), Err(ErrorKind::InvalidSelector (_)) ) ,
        "{waited:?}");
    }

    #[tokio::test]
    async fn a_blank_link_text_or_xpath_is_reported_at_once_not_waited_for() {
        /// The error `call` ends with, which it must reach long before any wait.
        async fn ends_at_once<T: std::fmt::Debug>(
            what: &str,
            call: impl std::future::Future<Output = Result<T, SeleniumBaseError>>,
        ) -> SeleniumBaseError {
            match tokio::time::timeout(Duration::from_secs(5), call).await {
                Ok(Err(error)) => error,
                Ok(Ok(value)) => panic!("{what}: expected an error, got {value:?}"),
                Err(_) => panic!("{what}: an empty text is not worth waiting 30 seconds for"),
            }
        }

        let driver = mock_page("", MockElement::Missing, Value::Null);
        let mut sb = driver.base_case().await;
        for text in ["", " ", "\t"] {
            let errors = [
                ends_at_once(
                    "wait_for_link_text",
                    sb.wait_for_link_text(text, Duration::from_secs(30)),
                )
                .await,
                ends_at_once(
                    "wait_for_partial_link_text",
                    sb.wait_for_partial_link_text(text, Duration::from_secs(30)),
                )
                .await,
                ends_at_once("click_link_text", sb.click_link_text(text)).await,
                ends_at_once("click_xpath", sb.click_xpath(text)).await,
            ];
            for error in errors {
                assert!(matches!(error.kind(), ErrorKind::InvalidSelector(_)),
                "{text:?}: {error:?}");
            }
        }
        // The driver was never asked to look for nothing.
        assert!(driver.requests("/element").is_empty());
        assert!(driver.requests("/elements").is_empty());
    }

    #[tokio::test]

    async fn a_download_that_never_arrives_times_out_and_returns_to_the_first_tab() {
        let driver = MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/window") => Reply::Value(json!("first-tab")),
                ("POST", "/window/new") => {
                    Reply::Value(json!({ "handle": "download-tab", "type": "tab" }))
                }
                _ => Reply::Value(Value::Null),
            }
        });
        let mut sb = driver.base_case().await;
        let name = format!("sbrs-never-downloaded-{}.bin", std::process::id());

        let message = timed_out(
            sb.download_file_in_browser("https://example.test/file.bin", &name, Duration::ZERO)
                .await,
        );

        assert!(message.contains(&name), "{message}");
        let switches: Vec<String> = driver
            .requests("/window")
            .iter()
            .filter(|request| request.method == "POST")
            .filter_map(|request| request.body["handle"].as_str().map(str::to_owned))
            .collect();
        assert_eq!(switches, ["download-tab", "first-tab"]);
    }
}

/// What a failure the driver reports becomes in the calls that know more than
/// the driver does: the selector that found nothing, and a browser that is gone.
mod tests_driver_errors {
    use super::webdriver_support::{MockWebDriver, Reply};
    use super::*;
    use serde_json::{json, Value};

    /// A driver that answers every lookup with the W3C error `code`.
    fn failing_lookups(status: u16, code: &'static str) -> MockWebDriver {
        MockWebDriver::start(json!({}), move |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element" | "/elements") => Reply::Error(status, code),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    #[tokio::test]
    async fn a_lookup_that_finds_nothing_is_an_element_not_found_naming_the_selector() {
        let driver = failing_lookups(404, "no such element");
        let sb = driver.base_case().await;

        let error = sb
            .session
            .find("#missing")
            .await
            .expect_err("nothing matches");

        assert!(matches!(error.kind(), ErrorKind::ElementNotFound{ selector, .. } if selector == "#missing"),
        "{error:?}");
        assert!(error.is_element_error());
        assert_eq!(error.exit_code(), 3);
    }

    #[tokio::test]
    async fn a_wait_ends_at_once_when_the_driver_says_the_session_is_gone() {
        let driver = failing_lookups(404, "invalid session id");
        let sb = driver.base_case().await;

        let waited = tokio::time::timeout(
            Duration::from_secs(5),
            sb.wait_for_any_of_elements_present(&["#a"], Duration::from_secs(30)),
        )
        .await
        .expect("a session that is gone is not worth waiting 30 seconds for");

        assert!(matches!(waited.as_ref().map_err(SeleniumBaseError::kind), Err(ErrorKind::BrowserDisconnected { .. }) ) ,
        "{waited:?}");
    }

    #[tokio::test]
    async fn a_wait_ends_at_once_when_the_browser_refuses_the_selector() {
        let driver = failing_lookups(400, "invalid selector");
        let sb = driver.base_case().await;

        let waited = tokio::time::timeout(
            Duration::from_secs(5),
            sb.wait_for_any_of_elements_present(&["p["], Duration::from_secs(30)),
        )
        .await
        .expect("a selector the browser refuses is not worth waiting 30 seconds for");

        assert!(matches!(waited.as_ref().map_err(SeleniumBaseError::kind), Err(ErrorKind::InvalidSelector (_)) ) ,
        "{waited:?}");
    }
}

mod tests_element_names {
    use super::webdriver_support::{element, MockWebDriver, Reply};
    use super::*;
    use serde_json::{json, Value};

    /// A driver whose every script hands back the element `p1`, as
    /// `document.elementFromPoint` and `parentElement` do, and whose `p1` has
    /// gone stale by the time something is asked of it.
    fn driver() -> MockWebDriver {
        MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/execute/sync" | "/element") => Reply::Value(element("p1")),
                ("GET", "/element/p1/displayed") => Reply::Error(404, "stale element reference"),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    #[tokio::test]
    async fn an_element_found_by_position_or_as_a_parent_is_named_for_what_it_is() {
        let driver = driver();
        let mut sb = driver.base_case().await;

        let parent = sb.parent("#a").await.expect("path should have parent directory").expect("a parent");
        let at_point = sb.element_at_x_y(10, 20)
            .await
            .expect("element at x y should succeed")
            .expect("an element");

        // Not the attribute selector the element was looked up by, which is gone.
        assert_eq!(parent.to_string(), "#a >> ..");
        assert_eq!(at_point.to_string(), "element at (10, 20)");
        for found in [&parent, &at_point] {
            let shown = format!("{found:?}");
            assert!(!shown.contains("sb-find-mark"), "{shown}");
        }
        match parent.is_visible().await {
            Err(error) => match error.kind() {
                ErrorKind::StaleElement { selector } => assert_eq!(selector, "#a >> .."),
                other => panic!("expected StaleElement, got {other:?}"),
            },
            other => panic!("expected StaleElement, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn the_marker_attribute_is_taken_off_again() {
        let driver = driver();
        let mut sb = driver.base_case().await;

        sb.parent("#a").await.expect("path should have parent directory").expect("a parent");

        let scripts: Vec<String> = driver
            .requests("/execute/sync")
            .iter()
            .filter_map(|request| request.body["script"].as_str().map(str::to_owned))
            .collect();
        assert!(
            scripts
                .iter()
                .any(|script| script.contains("removeAttribute")),
            "{scripts:?}"
        );
    }
}


mod tests_ready_state {
    use super::webdriver_support::{MockWebDriver, Reply};
    use super::*;
    use serde_json::{json, Value};
    use std::time::Instant;

    /// A driver whose page is in `state`.
    fn page_in(state: &'static str) -> MockWebDriver {
        MockWebDriver::start(json!({}), move |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/execute/sync") => Reply::Value(json!(state)),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    /// Waits for the ready state of a page that stays `loading`, and says how
    /// long the wait lasted. Gives up on the wait itself after five seconds so
    /// a wait that ignores its limit fails the test instead of hanging it.
    async fn wait_on_a_loading_page(sb: &BaseCase) -> (Result<(), SeleniumBaseError>, Duration) {
        let started = Instant::now();
        let waited =
            tokio::time::timeout(Duration::from_secs(5), sb.wait_for_ready_state_complete())
                .await
                .expect("the wait ran past five seconds: it is not using the configured timeout");
        (waited, started.elapsed())
    }

    #[tokio::test]
    async fn a_complete_page_is_ready_at_once() {
        let driver = page_in("complete");
        let sb = driver.base_case().await;
        sb.wait_for_ready_state_complete().await.expect("wait for ready state complete should succeed");
    }

    #[tokio::test]
    async fn the_wait_lasts_as_long_as_the_timeout_the_test_set() {
        let driver = page_in("loading");
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::from_secs(1))
            .await
            .expect("operation should complete before timeout");

        let (waited, lasted) = wait_on_a_loading_page(&sb).await;

        let Err(ErrorKind::WaitTimeout(message)) = waited.as_ref().map_err(SeleniumBaseError::kind) else { panic!("expected a WaitTimeout, got {waited:?}"); };
        assert!(message.contains("readyState"), "{message}");
        assert!(lasted >= Duration::from_secs(1), "gave up after {lasted:?}");
    }

    #[tokio::test]
    async fn the_time_limit_still_cuts_the_wait_short() {
        let driver = page_in("loading");
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::from_secs(30))
            .await
            .expect("operation should complete before timeout");
        sb.set_time_limit(Duration::from_secs(1))
            .expect("set time limit should succeed");

        let (waited, lasted) = wait_on_a_loading_page(&sb).await;

        assert!(matches!(waited.as_ref().map_err(SeleniumBaseError::kind), Err(ErrorKind::WaitTimeout (_)) ) ,
        "{waited:?}");
        assert!(lasted >= Duration::from_secs(1), "gave up after {lasted:?}");
    }

    #[tokio::test]
    async fn skipping_js_waits_returns_at_once_on_a_loading_page() {
        let driver = page_in("loading");
        let mut sb = driver.base_case().await;
        sb.set_run_settings(RunSettings::builder().skip_js_waits(true).build());
        let (waited, lasted) = wait_on_a_loading_page(&sb).await;
        waited.expect("waited should succeed");
        assert!(lasted < Duration::from_secs(1), "waited {lasted:?}");
    }

    #[tokio::test]
    async fn a_test_that_sets_nothing_waits_ten_seconds() {
        let sb = BaseCase::without_session(BrowserConfig::default());
        assert_eq!(sb.timeout(), Duration::from_secs(10));
        assert_eq!(sb.default_wait(), Duration::from_secs(10));
    }

    #[tokio::test]
    async fn the_default_wait_follows_the_default_timeout_and_is_cut_to_the_time_left() {
        let mut sb = BaseCase::without_session(BrowserConfig::default());
        sb.set_timeout(Duration::from_secs(25))
            .await
            .expect("operation should complete before timeout");
        assert_eq!(sb.default_wait(), Duration::from_secs(25));
        sb.set_default_timeout(Duration::from_secs(3));
        assert_eq!(sb.default_wait(), Duration::from_secs(3));
        sb.reset_default_timeout();
        assert_eq!(sb.default_wait(), Duration::from_secs(25));
        // A test with five seconds left does not wait longer for anything.
        sb.set_time_limit(Duration::from_secs(5))
            .expect("set time limit should succeed");
        let capped = sb.default_wait();
        assert!(
            capped <= Duration::from_secs(5) && capped >= Duration::from_secs(4),
            "expected time limit to cap 25s wait to ~5s, got {capped:?}"
        );
        // A limit above the default does not stretch it.
        sb.set_time_limit(Duration::from_secs(600))
            .expect("set time limit should succeed");
        assert_eq!(sb.default_wait(), Duration::from_secs(25));
        sb.set_time_limit(Duration::ZERO)
            .expect("set time limit should succeed");
        assert_eq!(sb.default_wait(), Duration::from_secs(25));
    }
}

// The run settings that hook into a page load or a wait (`--check-js`,
// `--wfa`, `--disable-beforeunload`, `--skip-js-waits`, `--timeout-multiplier`),
// against the scripted test WebDriver.
mod tests_page_load_hooks {
    use super::webdriver_support::{element, MockWebDriver, Reply};
    use super::*;
    use crate::base::config::Browser;
    use serde_json::{json, Value};
    use std::time::Instant;

    const LOCAL: &str = "http://localhost/page";

    /// A page that is `complete`, has one element, `#a`, and whose browser
    /// log holds `log`.
    fn page(log: Value) -> MockWebDriver {
        MockWebDriver::start(json!({}), move |request| {
            let script = request.body["script"].as_str().unwrap_or_default();
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => Reply::Value(element("a")),
                ("POST", "/elements") => Reply::Value(json!([element("a")])),
                ("GET", "/element/a/displayed" | "/element/a/enabled") => {
                    Reply::Value(json!(true))
                }
                ("POST", "/log") => Reply::Value(log.clone()),
                ("GET", "/url") => Reply::Value(json!(LOCAL)),
                ("POST", "/execute/sync") if script.contains("readyState") => {
                    Reply::Value(json!("complete"))
                }
                ("POST", "/execute/sync") => Reply::Value(json!(true)),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    async fn case(driver: &MockWebDriver, settings: RunSettings) -> BaseCase {
        let mut sb = driver.base_case().await;
        sb.set_run_settings(settings);
        sb
    }

    /// The settings of `--check-js`, `--wfa` and `--disable-beforeunload`.
    fn all_three() -> RunSettings {
        RunSettings::builder().check_js(true).wait_for_angularjs(true).disable_beforeunload(true).build()
    }

    fn log_reads(driver: &MockWebDriver) -> usize {
        driver.requests("/log").len()
    }

    /// Whether a script with `needle` in it ran.
    fn ran(driver: &MockWebDriver, needle: &str) -> bool {
        driver
            .requests("/execute/sync")
            .iter()
            .any(|request| request.body["script"].as_str().is_some_and(|s| s.contains(needle)))
    }

    /// The script of the AngularJS wait, and the one that switches off the
    /// `beforeunload` dialog.
    const ANGULAR: &str = "injector";
    const BEFOREUNLOAD: &str = "onbeforeunload";

    #[tokio::test]
    async fn a_ready_page_runs_no_hook_unless_asked() {
        let driver = page(json!([]));
        let sb = case(&driver, RunSettings::default()).await;
        sb.wait_for_ready_state_complete().await.expect("wait for ready state complete should succeed");
        assert_eq!(log_reads(&driver), 0);
        assert!(!ran(&driver, ANGULAR) && !ran(&driver, BEFOREUNLOAD));
    }

    #[tokio::test]
    async fn check_js_reads_the_browser_log_when_the_page_is_ready() {
        let driver = page(json!([]));
        let sb = case(&driver, RunSettings::builder().check_js(true).build()).await;
        sb.wait_for_ready_state_complete().await.expect("wait for ready state complete should succeed");
        assert_eq!(log_reads(&driver), 1);
        assert!(!ran(&driver, ANGULAR) && !ran(&driver, BEFOREUNLOAD));
    }

    #[tokio::test]
    async fn check_js_fails_the_wait_on_a_severe_error() {
        let driver = page(json!([
            { "level": "SEVERE", "message": "http://localhost/app.js 1:1 Uncaught TypeError: x", "timestamp": 3 },
        ]));
        let sb = case(&driver, RunSettings::builder().check_js(true).build()).await;
        let error = sb.wait_for_ready_state_complete().await.expect_err("wait for ready state complete should fail");
        let ErrorKind::AssertionFailed(message) = error.kind() else { panic!("expected an assertion failure, got {error:?}"); };
        assert!(message.contains("Uncaught TypeError"), "{message}");
    }

    #[tokio::test]
    async fn wait_for_angularjs_asks_the_page_about_its_angular_requests() {
        let driver = page(json!([]));
        let sb = case(&driver, RunSettings::builder().wait_for_angularjs(true).build()).await;
        sb.wait_for_ready_state_complete().await.expect("wait for ready state complete should succeed");
        assert!(ran(&driver, ANGULAR));
        assert_eq!(log_reads(&driver), 0);
        assert!(!ran(&driver, BEFOREUNLOAD));
    }

    #[tokio::test]
    async fn disable_beforeunload_runs_its_script_when_the_page_is_ready() {
        let driver = page(json!([]));
        let sb = case(&driver, RunSettings::builder().disable_beforeunload(true).build()).await;
        sb.wait_for_ready_state_complete().await.expect("wait for ready state complete should succeed");
        assert!(ran(&driver, BEFOREUNLOAD));
        assert_eq!(log_reads(&driver), 0);
        assert!(!ran(&driver, ANGULAR));
    }

    #[tokio::test]
    async fn skipping_the_js_waits_skips_all_three_hooks() {
        let driver = page(json!([]));
        let sb = case(&driver, all_three().into_builder().skip_js_waits(true).build()).await;
        sb.wait_for_ready_state_complete().await.expect("wait for ready state complete should succeed");
        assert!(driver.requests("/execute/sync").is_empty());
        assert_eq!(log_reads(&driver), 0);
    }

    #[tokio::test]
    async fn a_browser_that_is_not_chromium_has_no_log_and_no_dialog_to_switch_off() {
        let driver = page(json!([]));
        let mut config = BrowserConfig::builder().webdriver_url(driver.url().to_owned()).build().expect("a valid config");
        config.session.auto_start_driver = false;
        config.browser.kind = Browser::Firefox;
        let mut sb = BaseCase::new(config).await.expect("construct instance");
        sb.set_run_settings(all_three());
        sb.wait_for_ready_state_complete().await.expect("wait for ready state complete should succeed");
        assert_eq!(log_reads(&driver), 0);
        assert!(!ran(&driver, BEFOREUNLOAD));
        assert!(ran(&driver, ANGULAR), "AngularJS is not a Chromium matter");
    }

    #[tokio::test]
    async fn opening_a_page_runs_the_hooks_after_the_navigation() {
        let driver = page(json!([]));
        let mut sb = case(&driver, all_three()).await;
        sb.open(LOCAL).await.expect("open file or resource");
        let requests = driver.all_requests();
        let position = |method: &str, path: &str| {
            requests
                .iter()
                .position(|request| request.method == method && request.path == path)
        };
        let navigated = position("POST", "/url").expect("the page was opened");
        let checked = position("POST", "/log").expect("the log was read");
        assert!(navigated < checked, "{requests:?}");
        assert!(ran(&driver, ANGULAR) && ran(&driver, BEFOREUNLOAD));
    }

    #[tokio::test]
    async fn opening_a_page_runs_no_hook_unless_asked() {
        let driver = page(json!([]));
        let mut sb = case(&driver, RunSettings::default()).await;
        sb.open(LOCAL).await.expect("open file or resource");
        assert!(driver.requests("/execute/sync").is_empty());
        assert_eq!(log_reads(&driver), 0);
    }

    #[tokio::test]
    async fn skipping_the_js_waits_skips_the_hooks_of_an_open_too() {
        let driver = page(json!([]));
        let mut sb = case(&driver, all_three().into_builder().skip_js_waits(true).build()).await;
        sb.open(LOCAL).await.expect("open file or resource");
        assert!(driver.requests("/execute/sync").is_empty());
        assert_eq!(log_reads(&driver), 0);
    }

    #[tokio::test]
    async fn back_forward_and_refresh_run_the_hooks_too() {
        let driver = page(json!([]));
        let sb = case(&driver, RunSettings::builder().check_js(true).build()).await;
        sb.go_back().await.expect("go back should succeed");
        assert_eq!(log_reads(&driver), 1);
        sb.go_forward().await.expect("go forward should succeed");
        assert_eq!(log_reads(&driver), 2);
        sb.refresh().await.expect("refresh should succeed");
        assert_eq!(log_reads(&driver), 3);
    }

    #[tokio::test]
    async fn a_click_waits_for_angularjs_only_when_asked() {
        let driver = page(json!([]));
        let mut quiet = case(&driver, RunSettings::default()).await;
        quiet.click("#a").await.expect("click element");
        assert!(!ran(&driver, ANGULAR));

        let mut waiting = case(&driver, RunSettings::builder().wait_for_angularjs(true).build()).await;
        waiting.click("#a").await.expect("click element");
        assert!(ran(&driver, ANGULAR));
    }

    #[tokio::test]
    async fn the_multiplier_scales_the_default_wait_but_not_the_time_a_call_names() {
        let mut sb = BaseCase::without_session(BrowserConfig::default());
        sb.set_run_settings(RunSettings::builder().timeout_multiplier(1.5).build());
        assert_eq!(sb.default_wait(), Duration::from_secs(15));
        sb.set_timeout(Duration::from_secs(3))
            .await
            .expect("operation should complete before timeout");
        assert_eq!(sb.default_wait(), Duration::from_millis(4_500));
        assert_eq!(
            sb.timeout(),
            Duration::from_secs(3),
            "the default itself is not changed"
        );
        assert_eq!(
            sb.effective_timeout(Duration::from_secs(7)),
            Duration::from_secs(7),
            "a time a call names is kept"
        );
    }

    #[tokio::test]
    async fn a_multiplier_below_half_waits_half_as_long() {
        let mut sb = BaseCase::without_session(BrowserConfig::default());
        sb.set_run_settings(RunSettings::builder().timeout_multiplier(0.3).build());
        assert_eq!(sb.default_wait(), Duration::from_secs(5));
    }

    #[tokio::test]
    async fn the_time_limit_still_cuts_a_scaled_wait() {
        let mut sb = BaseCase::without_session(BrowserConfig::default());
        sb.set_run_settings(RunSettings::builder().timeout_multiplier(3.0).build());
        assert_eq!(sb.default_wait(), Duration::from_secs(30));
        sb.set_time_limit(Duration::from_secs(5))
            .expect("set time limit should succeed");
        let capped = sb.default_wait();
        assert!(
            capped <= Duration::from_secs(5) && capped >= Duration::from_secs(4),
            "expected time limit to cap 30s scaled wait to ~5s, got {capped:?}"
        );
    }

    #[tokio::test]
    async fn the_multiplier_of_the_browser_config_reaches_the_case() {
        let config = BrowserConfig::builder()
            .run_settings(RunSettings::builder().timeout_multiplier(2.0).build())
            .build()
            .expect("a valid config");
        assert_eq!(
            BaseCase::without_session(config).default_wait(),
            Duration::from_secs(20)
        );
    }

    #[tokio::test]
    async fn a_wait_on_a_loading_page_lasts_the_scaled_time() {
        let driver = MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/execute/sync") => Reply::Value(json!("loading")),
                _ => Reply::Value(Value::Null),
            }
        });
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::from_secs(1))
            .await
            .expect("operation should complete before timeout");
        sb.set_run_settings(RunSettings::builder().timeout_multiplier(2.0).build());
        let started = Instant::now();
        let waited = tokio::time::timeout(Duration::from_secs(10), sb.wait_for_ready_state_complete())
            .await
            .expect("the wait ran past ten seconds: it ignores the scaled timeout");
        assert!(matches!(waited.as_ref().map_err(SeleniumBaseError::kind), Err(ErrorKind::WaitTimeout (_)) ) , "{waited:?}");
        assert!(
            started.elapsed() >= Duration::from_secs(2),
            "gave up after {:?}",
            started.elapsed()
        );
    }
}

