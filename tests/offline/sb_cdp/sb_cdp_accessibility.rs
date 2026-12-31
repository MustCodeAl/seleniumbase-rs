//! Accessibility audit and `assert_accessibility()` against a scripted
//! browser (`MockCtrl`), with no Chrome binary.
//!
//! Run with `cargo test --features test-util --test offline sb_cdp_accessibility`.

#![cfg(feature = "test-util")]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use seleniumbase_rs::sb_cdp::{
    AccessibilityImpact, AccessibilityOptions, AccessibilitySource, Browser, MockCtrl, Page,
    WcagLevel,
};
use seleniumbase_rs::{AssertionApi, ErrorKind};
use serde_json::{Value, json};

fn value(v: Value) -> Value {
    json!({ "result": { "value": v } })
}

fn clean_report(url: &str) -> Value {
    json!({
        "ok": true,
        "report": {
            "url": url,
            "timestamp": "2026-12-02T00:00:00.000Z",
            "engine_name": "axe-core",
            "engine_version": "4.14.1",
            "violations": [],
            "incomplete": [],
            "passes": [],
            "inapplicable": [],
            "inapplicable_count": 30
        }
    })
}

async fn scripted_page(
    initially_loaded: bool,
    report_value: Value,
) -> (Page, MockCtrl, Arc<AtomicU32>) {
    let loaded = Arc::new(AtomicBool::new(initially_loaded));
    let injections = Arc::new(AtomicU32::new(0));
    let loaded_flag = Arc::clone(&loaded);
    let inject_count = Arc::clone(&injections);

    let (browser, mock) = Browser::new_mocked();
    mock.on("Runtime.evaluate", move |params| {
        let expr = params["expression"].as_str().unwrap_or_default();
        if expr.contains("typeof window.axe.run === 'function'")
            && !expr.contains("function(module")
        {
            return Ok(value(Value::Bool(loaded_flag.load(Ordering::SeqCst))));
        }
        if expr.contains("function(module, exports, define)") {
            inject_count.fetch_add(1, Ordering::SeqCst);
            loaded_flag.store(true, Ordering::SeqCst);
            return Ok(value(Value::Bool(true)));
        }
        if expr.contains("window.axe.run(") {
            return Ok(value(report_value.clone()));
        }
        Ok(value(Value::Null))
    });

    let page = browser
        .default_page()
        .await
        .expect("mock browser exposes default page");
    (page, mock, injections)
}

#[tokio::test(flavor = "multi_thread")]
async fn assert_accessibility_injects_axe_once_and_passes_clean_page() {
    let (page, mock, injections) =
        scripted_page(false, clean_report("https://example.test/")).await;

    page.assert_accessibility()
        .await
        .expect("clean page passes");
    page.assert_accessibility()
        .await
        .expect("second call reuses loaded window.axe");

    assert_eq!(injections.load(Ordering::SeqCst), 1);
    let run_calls: Vec<_> = mock
        .calls_to("Runtime.evaluate")
        .into_iter()
        .filter(|call| {
            call.params["expression"]
                .as_str()
                .is_some_and(|e| e.contains("window.axe.run("))
        })
        .collect();
    assert_eq!(run_calls.len(), 2);
    let first_expr = run_calls[0].params["expression"]
        .as_str()
        .expect("JSON value should be a string");
    assert!(first_expr.contains("wcag22aa"));
    assert!(first_expr.contains("document"));
}

#[tokio::test(flavor = "multi_thread")]
async fn assert_accessibility_reports_violations_and_honors_minimum_impact() {
    let report = json!({
        "ok": true,
        "report": {
            "url": "https://example.test/form",
            "timestamp": "2026-12-02T00:00:00.000Z",
            "engine_name": "axe-core",
            "engine_version": "4.14.1",
            "violations": [{
                "id": "label",
                "impact": "moderate",
                "tags": ["wcag2a", "wcag412"],
                "description": "Form elements must have labels",
                "help": "Form elements must have labels",
                "help_url": "https://dequeuniversity.com/rules/axe/4.14/label",
                "nodes": [{
                    "target": [["#shadow-form", "input#email"]],
                    "html": "<input id=\"email\">",
                    "failure_summary": "Fix any of the following:\n  aria-label attribute does not exist",
                    "any": [],
                    "all": [],
                    "none": []
                }]
            }],
            "incomplete": [],
            "passes": [],
            "inapplicable": [],
            "inapplicable_count": 12
        }
    });
    let (page, _mock, _) = scripted_page(true, report).await;

    let err = page
        .assert_accessibility()
        .await
        .expect_err("assert accessibility should fail");
    assert!(matches!(err.kind(), ErrorKind::AssertionFailed(_)));
    let msg = err.to_string();
    assert!(msg.contains("label"));
    assert!(msg.contains("moderate"));
    assert!(msg.contains("#shadow-form >>> input#email"));

    let serious_only = AccessibilityOptions::builder()
        .minimum_impact(AccessibilityImpact::Serious)
        .build()
        .expect("build instance");
    page.assert_accessibility_with(&serious_only)
        .await
        .expect("moderate violation is ignored under serious threshold");

    let fetched = page
        .accessibility_report_with(&serious_only)
        .await
        .expect("report still returns all violations");
    assert_eq!(fetched.violation_count(), 1);
    assert!(
        fetched
            .violations_at_least(AccessibilityImpact::Serious)
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn options_scope_tags_rules_and_custom_script_source() {
    let (page, mock, injections) =
        scripted_page(false, clean_report("https://example.test/app")).await;
    let custom_js = "window.axe = { run: async () => ({ violations: [] }) };";
    let options = AccessibilityOptions::builder()
        .wcag_level(WcagLevel::All)
        .best_practices(true)
        .enable_rule("color-contrast")
        .disable_rule("region")
        .include("#app")
        .exclude(".ads")
        .iframes(false)
        .frame_wait(Duration::from_secs(3))
        .include_passes(true)
        .source(AccessibilitySource::script(custom_js))
        .build()
        .expect("build instance");

    let report = page
        .accessibility_report_with(&options)
        .await
        .expect("accessibility report with should succeed");
    assert!(report.is_clean());
    assert_eq!(injections.load(Ordering::SeqCst), 1);

    let evals = mock.calls_to("Runtime.evaluate");
    let injected = evals
        .iter()
        .find(|c| {
            c.params["expression"]
                .as_str()
                .is_some_and(|e| e.contains("function(module, exports, define)"))
        })
        .expect("custom script evaluated");
    assert!(
        injected.params["expression"]
            .as_str()
            .expect("JSON value should be a string")
            .contains(custom_js)
    );

    let run_expr = evals
        .iter()
        .find(|c| {
            c.params["expression"]
                .as_str()
                .is_some_and(|e| e.contains("window.axe.run("))
        })
        .expect("axe.run called")
        .params["expression"]
        .as_str()
        .expect("JSON value should be a string");
    assert!(run_expr.contains(r##""include":["#app"]"##));
    assert!(run_expr.contains(r#""exclude":[".ads"]"#));
    assert!(run_expr.contains(r#""values":["best-practice"]"#));
    assert!(run_expr.contains(r#""color-contrast":{"enabled":true}"#));
    assert!(run_expr.contains(r#""region":{"enabled":false}"#));
    assert!(run_expr.contains(r#""iframes":false"#));
    assert!(run_expr.contains(r#""frameWaitTime":3000"#));
    assert!(run_expr.contains(r#""passes""#));
}

#[tokio::test(flavor = "multi_thread")]
async fn url_source_errors_when_loaded_script_omits_window_axe() {
    let (browser, mock) = Browser::new_mocked();
    mock.on("Runtime.evaluate", move |params| {
        let expr = params["expression"].as_str().unwrap_or_default();
        if expr.contains("typeof window.axe.run === 'function'") {
            return Ok(value(Value::Bool(false)));
        }
        Ok(value(Value::Null))
    });
    let page = browser
        .default_page()
        .await
        .expect("default page should succeed");
    let opts = AccessibilityOptions::builder()
        .source(AccessibilitySource::url(
            "https://cdn.example.test/axe.min.js",
        ))
        .build()
        .expect("build instance");

    let err = page
        .accessibility_report_with(&opts)
        .await
        .expect_err("accessibility report with should fail");
    assert!(matches!(err.kind(), ErrorKind::Download { .. }));
}

async fn generic_assertion<E: AssertionApi + Sync>(engine: &E) -> seleniumbase_rs::Result<()> {
    engine.assert_accessibility().await
}

#[cfg(feature = "webdriver")]
#[tokio::test(flavor = "multi_thread")]
async fn assertion_api_and_cdp_attached_basecase_share_behavior() {
    use seleniumbase_rs::{BaseCase, BrowserConfig, BrowserSession};

    let (page, _mock, _) = scripted_page(false, clean_report("https://example.test/shared")).await;
    generic_assertion(&page)
        .await
        .expect("Page implements AssertionApi::assert_accessibility");

    let (page_for_bc, _mock2, _) =
        scripted_page(false, clean_report("https://example.test/bc")).await;
    let session = BrowserSession::attach_page(page_for_bc);
    let sb = BaseCase::with_session(BrowserConfig::default(), session);
    generic_assertion(&sb)
        .await
        .expect("BaseCase implements AssertionApi::assert_accessibility");
}
