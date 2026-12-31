#[cfg(test)]
mod url_tests {
    use crate::sb_cdp::locator_core::*;

    fn base() -> Option<url::Url> {
        url::Url::parse("https://shop.example/dir/page.html").ok()
    }

    #[test]
    fn relative_links_resolve_against_the_page() {
        assert_eq!(
            absolute_url("/home", base().as_ref()).as_deref(),
            Some("https://shop.example/home")
        );
        assert_eq!(
            absolute_url("sub.html?q=1#top", base().as_ref()).as_deref(),
            Some("https://shop.example/dir/sub.html?q=1#top")
        );
        assert_eq!(
            absolute_url("//cdn.example/a.js", base().as_ref()).as_deref(),
            Some("https://cdn.example/a.js")
        );
    }

    #[test]
    fn fragments_scripts_and_blanks_are_not_urls() {
        for raw in ["", "   ", "#section", "javascript:void(0)", "mailto:a@b.c"] {
            assert_eq!(absolute_url(raw, base().as_ref()), None, "{raw:?}");
        }
    }

    #[test]
    fn without_a_page_url_only_absolute_links_survive() {
        assert_eq!(absolute_url("/relative", None), None);
        assert_eq!(
            absolute_url("https://example.com/a", None).as_deref(),
            Some("https://example.com/a")
        );
    }
}

#[cfg(test)]
mod actionable_center_tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use serde_json::{Value, json};

    use crate::error::ErrorKind;
    use crate::sb_cdp::browser::Browser;
    use crate::sb_cdp::mock::MockCtrl;
    use crate::sb_cdp::page::Page;

    fn value(v: &Value) -> Value {
        json!({ "result": { "value": v } })
    }

    fn exception(description: &str) -> Value {
        json!({ "exceptionDetails": { "exception": { "description": description } } })
    }

    fn quick_page() -> (Page, MockCtrl) {
        let (browser, mock) = Browser::new_mocked();
        let page = Page::new(
            browser,
            Arc::from("T1"),
            Arc::from("S1"),
            Duration::from_millis(120),
        );
        (page, mock)
    }

    fn script_visible_element(mock: &MockCtrl, x: f64, y: f64) {
        mock.on("Runtime.evaluate", move |params| {
            let expr = params["expression"].as_str().unwrap_or_default();
            if expr.contains("__sbcdp.search(") {
                return Ok(value(&json!(1)));
            }
            if expr.contains("__sbcdp.center(") {
                return Ok(value(&json!({ "x": x, "y": y, "covered": false })));
            }
            Ok(value(&Value::Null))
        });
    }

    #[tokio::test]
    async fn locator_actions_evaluate_visibility_and_center_in_one_cdp_call() {
        let (page, mock) = quick_page();
        script_visible_element(&mock, 120.0, 80.0);

        let eval_count = || mock.calls_to("Runtime.evaluate").len();

        let before = eval_count();
        page.locator("host::shadow button")
            .click()
            .await
            .expect("shadow click");
        assert_eq!(eval_count() - before, 1, "click uses 1 Runtime.evaluate");
        let expr = mock
            .calls_to("Runtime.evaluate")
            .pop()
            .expect("eval recorded")
            .params["expression"]
            .as_str()
            .expect("expression string")
            .to_owned();
        assert!(expr.contains("__sbcdp.resolve("), "{expr}");
        assert!(expr.contains("__sbcdp.visible"), "{expr}");
        assert!(expr.contains("__sbcdp.center("), "{expr}");
        assert!(expr.contains("host::shadow button"), "{expr}");

        let before = eval_count();
        page.locator("#btn")
            .double_click()
            .await
            .expect("double_click");
        assert_eq!(
            eval_count() - before,
            1,
            "double_click uses 1 Runtime.evaluate"
        );

        let before = eval_count();
        page.locator("#btn")
            .right_click()
            .await
            .expect("right_click");
        assert_eq!(
            eval_count() - before,
            1,
            "right_click uses 1 Runtime.evaluate"
        );

        let before = eval_count();
        page.locator("#btn").hover().await.expect("hover");
        assert_eq!(eval_count() - before, 1, "hover uses 1 Runtime.evaluate");

        let before = eval_count();
        page.locator("#btn")
            .click_and_hold(Duration::from_millis(1))
            .await
            .expect("click_and_hold");
        assert_eq!(
            eval_count() - before,
            1,
            "click_and_hold uses 1 Runtime.evaluate"
        );

        let before = eval_count();
        assert!(
            page.locator("#btn")
                .click_if_visible()
                .await
                .expect("click_if_visible")
        );
        assert_eq!(
            eval_count() - before,
            1,
            "click_if_visible drops from 3 to 1 Runtime.evaluate"
        );

        let before = eval_count();
        page.locator("#src")
            .drag_to(&page.locator("#dst"))
            .await
            .expect("drag_to");
        assert_eq!(
            eval_count() - before,
            2,
            "drag_to uses 1 Runtime.evaluate per locator"
        );

        let before = eval_count();
        page.locator("#only")
            .strict()
            .click()
            .await
            .expect("strict click");
        assert_eq!(
            eval_count() - before,
            3,
            "strict click uses 1 search + 1 blockedSteps + 1 combined eval (down from 6)"
        );
    }

    #[tokio::test]
    async fn hidden_absent_detached_and_offscreen_transitions_preserve_errors() {
        // Hidden element times out as ElementNotInteractable with no extra fallback eval.
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |_| {
            Ok(value(&json!({ "state": "hidden" })))
        });
        let error = page
            .locator("#hidden")
            .with_timeout(Duration::ZERO)
            .click()
            .await
            .expect_err("hidden fails");
        assert!(
            matches!(error.kind(), ErrorKind::ElementNotInteractable { .. }),
            "unexpected error: {error}"
        );
        assert_eq!(
            mock.calls_to("Runtime.evaluate").len(),
            1,
            "timeout classifies hidden without an extra State::Present call"
        );

        // Absent element times out as ElementNotFound with no extra fallback eval.
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |_| {
            Ok(value(&json!({ "state": "absent" })))
        });
        let error = page
            .locator("#missing")
            .with_timeout(Duration::ZERO)
            .click()
            .await
            .expect_err("absent fails");
        assert!(
            matches!(error.kind(), ErrorKind::ElementNotFound { selector, .. } if selector == "#missing"),
            "unexpected error: {error}"
        );
        assert_eq!(mock.calls_to("Runtime.evaluate").len(), 1);

        // Element hidden on first poll, then detached on second poll, reports ElementNotFound.
        let (page, mock) = quick_page();
        let step = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&step);
        mock.on("Runtime.evaluate", move |_| {
            let state = if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                "hidden"
            } else {
                "absent"
            };
            Ok(value(&json!({ "state": state })))
        });
        let error = page
            .locator("#detached")
            .with_timeout(Duration::from_millis(80))
            .click()
            .await
            .expect_err("detached fails");
        assert!(
            matches!(error.kind(), ErrorKind::ElementNotFound { .. }),
            "unexpected error: {error}"
        );

        // Element hidden/offscreen then becomes visible on poll 3 -> 3 total evals, not 4.
        let (page, mock) = quick_page();
        let step = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&step);
        mock.on("Runtime.evaluate", move |_| {
            let n = counter.fetch_add(1, Ordering::SeqCst);
            if n < 2 {
                Ok(value(&json!({ "state": "hidden" })))
            } else {
                Ok(value(&json!({ "x": 42.0, "y": 84.0, "covered": false })))
            }
        });
        page.locator("#offscreen")
            .with_timeout(Duration::from_secs(2))
            .click()
            .await
            .expect("succeeds once visible");
        assert_eq!(mock.calls_to("Runtime.evaluate").len(), 3);
        let pressed = mock
            .calls_to("Input.dispatchMouseEvent")
            .into_iter()
            .find(|c| c.params["type"] == "mousePressed")
            .expect("mousePressed sent");
        assert_eq!(pressed.params["x"], json!(42.0));
        assert_eq!(pressed.params["y"], json!(84.0));
    }

    #[tokio::test]
    async fn zero_size_nav_race_invalid_selector_and_click_if_visible_edge_cases() {
        // Zero-size after scrollIntoView fails immediately without polling.
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |_| {
            Ok(exception(
                "Error: sbcdp:not-interactable:the element has no size",
            ))
        });
        let error = page
            .locator("#collapsed")
            .with_timeout(Duration::from_secs(2))
            .click()
            .await
            .expect_err("zero-size fails");
        assert!(
            matches!(error.kind(), ErrorKind::ElementNotInteractable { reason, .. } if reason.contains("no size")),
            "unexpected error: {error}"
        );
        assert_eq!(mock.calls_to("Runtime.evaluate").len(), 1);

        // click_if_visible suppresses zero-size / hidden / absent in 1 eval with no clicks.
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |_| {
            Ok(exception(
                "Error: sbcdp:not-interactable:the element has no size",
            ))
        });
        assert!(
            !page
                .locator("#collapsed")
                .click_if_visible()
                .await
                .expect("zero-size returns false")
        );
        assert_eq!(mock.calls_to("Runtime.evaluate").len(), 1);
        assert_eq!(mock.calls_to("Input.dispatchMouseEvent").len(), 0);

        // Navigation race retries cleanly and succeeds on the next probe.
        let (page, mock) = quick_page();
        let step = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&step);
        mock.on("Runtime.evaluate", move |_| {
            if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                Ok(exception("Error: Execution context was destroyed."))
            } else {
                Ok(value(&json!({ "x": 15.0, "y": 25.0, "covered": false })))
            }
        });
        page.locator("#nav")
            .with_timeout(Duration::from_secs(2))
            .hover()
            .await
            .expect("recovers after navigation race");
        assert_eq!(mock.calls_to("Runtime.evaluate").len(), 2);

        // Invalid selector fails immediately in 1 eval.
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |_| {
            Ok(exception("SyntaxError: 'div[' is not a valid selector."))
        });
        let error = page
            .locator("div[")
            .with_timeout(Duration::from_secs(2))
            .click()
            .await
            .expect_err("invalid selector fails");
        assert!(matches!(error.kind(), ErrorKind::InvalidSelector(_)));
        assert_eq!(mock.calls_to("Runtime.evaluate").len(), 1);
    }

    fn script_cross_origin_frame(mock: &MockCtrl, center_reply: Value) {
        mock.on("Runtime.evaluate", move |params| {
            let expr = params["expression"].as_str().unwrap_or_default();
            if expr.contains("__sbcdp.blockedSteps(") {
                return Ok(value(&json!([1])));
            }
            if expr.contains("__sbcdp.blockedFrame(") {
                return Ok(json!({ "result": { "objectId": "frame-obj" } }));
            }
            if expr.contains("iframe#f") {
                return Ok(exception("Error: sbcdp:frames"));
            }
            if expr.contains("__sbcdp.center(") {
                return Ok(value(&center_reply));
            }
            Ok(value(&json!(1)))
        });
        mock.reply("DOM.describeNode", json!({ "node": { "frameId": "F2" } }));
        mock.reply(
            "Page.createIsolatedWorld",
            json!({ "executionContextId": 9 }),
        );
        mock.on("Runtime.callFunctionOn", |params| {
            let func = params["functionDeclaration"].as_str().unwrap_or_default();
            Ok(if func.contains("frameOrigin") {
                value(&json!({ "x": 30.0, "y": 100.0 }))
            } else {
                json!({})
            })
        });
    }

    #[tokio::test]
    async fn cross_origin_iframe_enters_frame_once_for_actionable_center() {
        let (page, mock) = quick_page();
        script_cross_origin_frame(&mock, json!({ "x": 12.0, "y": 18.0, "covered": false }));

        page.locator("iframe#f")
            .locator("#b")
            .click()
            .await
            .expect("iframe click");

        assert_eq!(
            mock.calls_to("Page.createIsolatedWorld").len(),
            1,
            "frame is entered once instead of twice"
        );
        assert_eq!(mock.calls_to("DOM.describeNode").len(), 1);
        assert_eq!(mock.calls_to("Runtime.releaseObject").len(), 1);
        let pressed = mock
            .calls_to("Input.dispatchMouseEvent")
            .into_iter()
            .find(|c| c.params["type"] == "mousePressed")
            .expect("mousePressed");
        assert_eq!(pressed.params["x"], json!(42.0));
        assert_eq!(pressed.params["y"], json!(118.0));
    }

    #[tokio::test]
    async fn hidden_element_in_iframe_skips_scope_origin_and_clicks() {
        let (page, mock) = quick_page();
        script_cross_origin_frame(&mock, json!({ "state": "hidden" }));

        let error = page
            .locator("iframe#f")
            .locator("#hidden")
            .with_timeout(Duration::ZERO)
            .click()
            .await
            .expect_err("hidden in frame fails");
        assert!(matches!(
            error.kind(),
            ErrorKind::ElementNotInteractable { .. }
        ));
        let origin_calls = mock
            .calls_to("Runtime.callFunctionOn")
            .into_iter()
            .filter(|c| {
                c.params["functionDeclaration"]
                    .as_str()
                    .is_some_and(|f| f.contains("frameOrigin"))
            })
            .count();
        assert_eq!(origin_calls, 0, "hidden probe skips scope_origin");
    }

    #[tokio::test]
    async fn plain_css_count_and_single_eval_reads_avoid_extra_round_trips() {
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |params| {
            let expr = params["expression"].as_str().unwrap_or_default();
            if expr.contains("__sbcdp.fieldText(") {
                return Ok(value(&json!("hello")));
            }
            if expr.contains("el.outerHTML") {
                return Ok(value(&json!("<p>hello</p>")));
            }
            if expr.contains("el.getAttribute(") {
                return Ok(value(&json!("val")));
            }
            if expr.contains("el.checked") || expr.contains("!el.disabled") {
                return Ok(value(&json!(true)));
            }
            if expr.ends_with(".length") {
                return Ok(value(&json!(1)));
            }
            Ok(value(&Value::Null))
        });

        let eval_count = || mock.calls_to("Runtime.evaluate").len();

        let before = eval_count();
        assert_eq!(page.locator("#btn").count().await.expect("count"), 1);
        assert_eq!(eval_count() - before, 1, "count uses 1 Runtime.evaluate");
        let count_expr = mock
            .calls_to("Runtime.evaluate")
            .pop()
            .expect("count eval")
            .params["expression"]
            .as_str()
            .expect("count expr")
            .to_owned();
        assert_eq!(
            count_expr, r##"__sbcdp.resolve("#btn").length"##,
            "plain CSS count uses direct string fast path"
        );

        let before = eval_count();
        assert_eq!(page.locator("#para").text().await.expect("text"), "hello");
        assert_eq!(eval_count() - before, 1, "text uses 1 Runtime.evaluate");

        let before = eval_count();
        assert_eq!(
            page.locator("#para").html().await.expect("html"),
            "<p>hello</p>"
        );
        assert_eq!(eval_count() - before, 1, "html uses 1 Runtime.evaluate");

        let before = eval_count();
        assert_eq!(
            page.locator("#para")
                .attribute("data-k")
                .await
                .expect("attribute")
                .as_deref(),
            Some("val")
        );
        assert_eq!(
            eval_count() - before,
            1,
            "attribute uses 1 Runtime.evaluate"
        );

        let before = eval_count();
        assert!(page.locator("#chk").is_checked().await.expect("is_checked"));
        assert_eq!(
            eval_count() - before,
            1,
            "is_checked uses 1 Runtime.evaluate"
        );

        let before = eval_count();
        assert!(page.locator("#btn").is_enabled().await.expect("is_enabled"));
        assert_eq!(
            eval_count() - before,
            1,
            "is_enabled uses 1 Runtime.evaluate"
        );
    }

    #[tokio::test]
    async fn single_eval_inputs_combine_actionability_and_dom_work() {
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |_| Ok(value(&Value::Null)));

        let eval_count = || mock.calls_to("Runtime.evaluate").len();

        let before = eval_count();
        page.locator("#field")
            .fill("hello world")
            .await
            .expect("fill");
        assert_eq!(
            eval_count() - before,
            1,
            "fill combines wait_actionable + focus + fillValue into 1 Runtime.evaluate"
        );
        assert!(
            mock.calls_to("Input.insertText").is_empty(),
            "fill must not issue a separate Input.insertText round trip"
        );

        let before = eval_count();
        page.locator("#field").clear().await.expect("clear");
        assert_eq!(eval_count() - before, 1, "clear uses 1 Runtime.evaluate");

        let before = eval_count();
        page.locator("#field")
            .set_value("abc")
            .await
            .expect("set_value");
        assert_eq!(
            eval_count() - before,
            1,
            "set_value uses 1 Runtime.evaluate"
        );

        let before = eval_count();
        page.locator("#field")
            .send_keys("x")
            .await
            .expect("send_keys");
        assert_eq!(
            eval_count() - before,
            1,
            "send_keys combines wait_actionable + focus + caretToEnd into 1 Runtime.evaluate"
        );
    }

    #[tokio::test]
    async fn fill_uses_single_runtime_evaluate_and_no_insert_text() {
        let (page, mock) = quick_page();
        mock.on("Runtime.evaluate", |_| Ok(value(&Value::Null)));
        page.locator("#email").fill("a@b.c").await.expect("fill");
        let evals = mock.calls_to("Runtime.evaluate");
        assert_eq!(evals.len(), 1);
        let expr = evals[0].params["expression"].as_str().unwrap_or_default();
        assert!(expr.contains("__sbcdp.fillValue(el, \"a@b.c\")"), "{expr}");
        assert_eq!(mock.calls_to("Input.insertText"), Vec::new());

        let prompt = json!({ "type": "prompt", "message": "Name?" });
        page.core()
            .record_open_dialog(crate::sb_cdp::types::PendingDialog::from_event(&prompt));
        page.locator("#email").fill("Ada").await.expect("dialog");
        assert_eq!(mock.calls_to("Runtime.evaluate").len(), 1);
        assert_eq!(mock.calls_to("Input.insertText"), Vec::new());
        assert_eq!(
            page.core()
                .take_open_dialog()
                .expect("take open dialog should succeed")
                .typed
                .as_deref(),
            Some("Ada")
        );
    }

    #[tokio::test]
    async fn rect_urls_and_screenshot_avoid_full_element_info_and_extra_evals() {
        let (page, mock) = quick_page();
        mock.reply("Page.captureScreenshot", json!({ "data": "AAAA" }));
        mock.on("Runtime.evaluate", |params| {
            let expr = params["expression"].as_str().unwrap_or_default();
            assert!(
                !expr.contains("__sbcdp.info("),
                "bounding_box/screenshot/urls must not serialize full __sbcdp.info: {expr}"
            );
            if expr.contains("__sbcdp.rectOf(") {
                return Ok(value(&json!({
                    "x": 10.0, "y": 20.0, "width": 80.0, "height": 30.0
                })));
            }
            if expr.contains("__sbcdp.urlsOf(") {
                return Ok(value(&json!({
                    "base": "https://example.com/",
                    "raw": ["/docs", "/docs", "#frag"]
                })));
            }
            if expr.contains("__sbcdp.flash(") {
                return Ok(value(&json!(true)));
            }
            Ok(value(&Value::Null))
        });

        let eval_count = || mock.calls_to("Runtime.evaluate").len();

        let before = eval_count();
        let rect = page
            .locator("#box")
            .bounding_box()
            .await
            .expect("bounding_box");
        assert_eq!(
            eval_count() - before,
            1,
            "bounding_box uses 1 Runtime.evaluate"
        );
        assert_eq!(
            (rect.x, rect.y, rect.width, rect.height),
            (10.0, 20.0, 80.0, 30.0)
        );

        let before = eval_count();
        let png = page.locator("#box").screenshot().await.expect("screenshot");
        assert_eq!(
            eval_count() - before,
            1,
            "screenshot combines scrollIntoView + rectOf into 1 Runtime.evaluate"
        );
        assert_eq!(png, [0, 0, 0]);

        let before = eval_count();
        let urls = page.locator("body").urls().await.expect("urls");
        assert_eq!(eval_count() - before, 1, "urls uses 1 Runtime.evaluate");
        assert_eq!(urls, vec!["https://example.com/docs"]);

        let before = eval_count();
        assert!(
            page.locator("#box")
                .highlight_if_visible()
                .await
                .expect("highlight_if_visible")
        );
        assert_eq!(
            eval_count() - before,
            1,
            "highlight_if_visible combines visibility check + flash into 1 Runtime.evaluate"
        );
    }
}
