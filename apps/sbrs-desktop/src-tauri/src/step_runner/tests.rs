//! Offline unit tests for `step_runner` parsing, export, selector resolution, and lifecycle.

use std::sync::{Arc, Mutex};

use seleniumbase_rs_converter::{Candidate, SelectorSyntax, SourceFormat, Step, StepType, Target};
use tokio_util::sync::CancellationToken;

use super::exec::build_launch_options;
use super::keys::map_cdp_key;
use super::{
    ExportTarget, export_steps_to_rust, parse_and_preview_steps, resolve_step_selector, run_steps,
};
use crate::script_events::{ScriptBrowserOptions, StepProgressEvent, StepStatus};

#[test]
fn parses_devtools_recorder_json_into_canonical_steps() {
    let recorder_json = r##"{
        "title": "Login Flow",
        "steps": [
            { "type": "setViewport", "width": 1280, "height": 720 },
            { "type": "navigate", "url": "https://example.com/login" },
            { "type": "click", "selectors": [["#login-btn"]] },
            { "type": "change", "selectors": [["#email"]], "value": "qa@example.com" }
        ]
    }"##;

    let preview =
        parse_and_preview_steps(recorder_json, None).expect("recorder JSON should parse cleanly");
    assert_eq!(
        preview.format,
        SourceFormat::Puppeteer,
        "DevTools Recorder JSON maps to Puppeteer source format"
    );
    assert!(
        preview.warnings.is_empty(),
        "unexpected recorder warnings: {:?}",
        preview.warnings
    );
    assert_eq!(preview.steps.len(), 4, "expected 4 parsed recorder steps");
    assert_eq!(preview.steps[0].step_type, StepType::Viewport);
    assert_eq!(preview.steps[1].step_type, StepType::Navigate);
    assert_eq!(
        preview.steps[1].url.as_deref(),
        Some("https://example.com/login")
    );
    assert_eq!(preview.steps[2].step_type, StepType::Click);
    assert_eq!(resolve_step_selector(&preview.steps[2]), Some("#login-btn"));
    assert_eq!(preview.steps[3].step_type, StepType::SetValue);
    assert_eq!(preview.steps[3].value.as_deref(), Some("qa@example.com"));
}

#[test]
fn parses_python_seleniumbase_and_playwright_scripts() {
    let python_src = r##"
from seleniumbase import BaseCase

class LoginTest(BaseCase):
    def test_login(self):
        self.open("https://example.com")
        self.type("#user", "alice")
        self.click("#submit")
        self.assert_text("Welcome", "h1")
"##;

    let py_preview =
        parse_and_preview_steps(python_src, None).expect("Python SeleniumBase should parse");
    assert_eq!(py_preview.format, SourceFormat::PythonSb);
    assert_eq!(py_preview.steps.len(), 4, "expected 4 Python steps");
    assert_eq!(py_preview.steps[0].step_type, StepType::Navigate);
    assert_eq!(py_preview.steps[1].step_type, StepType::Change);
    assert_eq!(py_preview.steps[2].step_type, StepType::Click);
    assert_eq!(py_preview.steps[3].step_type, StepType::AssertText);

    let playwright_src = r#"
import { test, expect } from '@playwright/test';
await page.goto('https://example.com/app');
await page.fill('#search', 'rust');
await page.click('#go');
await expect(page.locator('h1')).toContainText('Results');
"#;

    let pw_preview = parse_and_preview_steps(playwright_src, Some(SourceFormat::Playwright))
        .expect("Playwright script should parse");
    assert_eq!(pw_preview.format, SourceFormat::Playwright);
    assert_eq!(pw_preview.steps.len(), 4, "expected 4 Playwright steps");
    assert_eq!(pw_preview.steps[0].step_type, StepType::Navigate);
    assert_eq!(pw_preview.steps[1].step_type, StepType::Change);
    assert_eq!(pw_preview.steps[2].step_type, StepType::Click);
    assert_eq!(pw_preview.steps[3].step_type, StepType::AssertText);
}

#[test]
fn rejects_empty_source_on_preview() {
    let err = parse_and_preview_steps("   \n\t ", None)
        .expect_err("blank source must return a parse error");
    assert!(
        err.contains("empty"),
        "expected empty-source error message, got: {err}"
    );
}

#[test]
fn exports_steps_to_basecase_and_cdp_rust_programs() {
    let mut nav = Step::new(StepType::Navigate);
    nav.url = Some(String::from("https://example.com"));

    let mut click = Step::new(StepType::Click);
    click.selector = Some(String::from("#cta"));

    let mut assert_title = Step::new(StepType::AssertTitle);
    assert_title.text = Some(String::from("Example Domain"));

    let steps = vec![nav, click, assert_title];

    let basecase = export_steps_to_rust(&steps, ExportTarget::BaseCase);
    assert!(
        basecase.contains("BaseCase::new"),
        "BaseCase export must construct BaseCase: {basecase}"
    );
    assert!(
        basecase.contains(r#"sb.open("https://example.com").await?;"#),
        "BaseCase export must open URL: {basecase}"
    );
    assert!(
        basecase.contains(r##"sb.click("#cta").await?;"##),
        "BaseCase export must click selector: {basecase}"
    );

    let cdp = export_steps_to_rust(&steps, ExportTarget::Cdp);
    assert!(
        cdp.contains("Browser::launch"),
        "CDP export must launch sb_cdp Browser: {cdp}"
    );
    assert!(
        cdp.contains(r#"page.goto("https://example.com").await?;"#),
        "CDP export must navigate page: {cdp}"
    );
    assert!(
        cdp.contains(r##"page.locator("#cta").click().await?;"##),
        "CDP export must click via Locator: {cdp}"
    );
    assert!(
        cdp.contains(r#"page.expect().to_have_title("Example Domain").await?;"#),
        "CDP export must assert page title: {cdp}"
    );
}

#[test]
fn resolves_selector_override_and_ranked_target_candidates() {
    let mut step = Step::new(StepType::Click);
    step.target = Some(Target {
        selectors: vec![
            Candidate {
                kind: String::from("aria"),
                syntax: SelectorSyntax::Aria,
                value: String::from("Submit"),
                count: Some(1),
                unique: Some(true),
                aria: Some(String::from("Submit")),
            },
            Candidate {
                kind: String::from("css"),
                syntax: SelectorSyntax::Css,
                value: String::from(".non-unique"),
                count: Some(3),
                unique: Some(false),
                aria: None,
            },
            Candidate {
                kind: String::from("testid"),
                syntax: SelectorSyntax::Css,
                value: String::from(r#"[data-testid="submit"]"#),
                count: Some(1),
                unique: Some(true),
                aria: None,
            },
        ],
        ..Target::default()
    });

    assert_eq!(
        resolve_step_selector(&step),
        Some(r#"[data-testid="submit"]"#),
        "must skip aria and non-unique candidates"
    );

    step.selector = Some(String::from("#override"));
    assert_eq!(
        resolve_step_selector(&step),
        Some("#override"),
        "explicit selector override takes precedence over target candidates"
    );

    step.selector = Some(String::from("   "));
    assert_eq!(
        resolve_step_selector(&step),
        Some(r#"[data-testid="submit"]"#),
        "whitespace-only override falls back to target candidates"
    );
}

#[test]
fn validates_browser_launch_options_and_key_mapping() {
    let opts = ScriptBrowserOptions {
        headless: true,
        browser: Some(String::from("chrome")),
        timeout_secs: Some(30),
    };
    let built = build_launch_options(&opts).expect("chrome headless launch options should build");
    assert!(built.is_headless(), "headless flag should propagate");

    let bad_opts = ScriptBrowserOptions {
        headless: true,
        browser: Some(String::from("nonexistent-browser")),
        timeout_secs: None,
    };
    let err = build_launch_options(&bad_opts).expect_err("unknown browser name must error");
    assert!(
        err.contains("invalid browser"),
        "expected invalid browser diagnostic, got: {err}"
    );

    assert!(map_cdp_key("Enter").is_some(), "Enter maps to Key::Enter");
    assert!(map_cdp_key("F12").is_some(), "F12 maps to Key::F12");
    assert!(
        map_cdp_key("UnknownKey").is_none(),
        "unknown key returns None"
    );
}

#[tokio::test]
async fn pre_cancelled_token_returns_immediately_without_launching_chrome() {
    let cancel = CancellationToken::new();
    cancel.cancel();

    let mut nav = Step::new(StepType::Navigate);
    nav.url = Some(String::from("https://example.com"));

    let events: Arc<Mutex<Vec<StepProgressEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();

    let res = run_steps(
        7,
        vec![nav],
        ScriptBrowserOptions {
            headless: true,
            browser: Some(String::from("definitely-not-a-browser")),
            timeout_secs: Some(5),
        },
        cancel,
        move |ev| {
            sink.lock().expect("events lock poisoned").push(ev);
        },
    )
    .await;

    let err = res.expect_err("pre-cancelled replay must return Err");
    assert!(
        err.contains("cancelled"),
        "expected cancellation error, got: {err}"
    );
    assert!(
        events.lock().expect("events lock poisoned").is_empty(),
        "pre-cancelled replay must not emit step events or launch Chrome"
    );
}

#[tokio::test]
async fn unsupported_and_unknown_steps_skip_without_launching_chrome() {
    let mut unsupported = Step::new(StepType::Unsupported);
    unsupported.description = Some(String::from("custom plugin command not supported"));

    let unknown = Step::new(StepType::Unknown(String::from("magicAction")));

    let events: Arc<Mutex<Vec<StepProgressEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();

    let res = run_steps(
        42,
        vec![unsupported, unknown],
        ScriptBrowserOptions {
            headless: true,
            // An invalid browser name proves Chrome launch was never attempted.
            browser: Some(String::from("never-launched-browser")),
            timeout_secs: Some(10),
        },
        CancellationToken::new(),
        move |ev| {
            sink.lock().expect("events lock poisoned").push(ev);
        },
    )
    .await;

    res.expect("skippable-only step list must succeed without launching Chrome");

    let recorded = events.lock().expect("events lock poisoned");
    assert_eq!(recorded.len(), 4, "each step emits Running then Skipped");

    assert_eq!(recorded[0].run_id, 42);
    assert_eq!(recorded[0].index, 0);
    assert_eq!(recorded[0].step_type, "unsupported");
    assert_eq!(recorded[0].status, StepStatus::Running);

    assert_eq!(recorded[1].index, 0);
    assert_eq!(recorded[1].status, StepStatus::Skipped);
    assert_eq!(
        recorded[1].message.as_deref(),
        Some("custom plugin command not supported")
    );

    assert_eq!(recorded[2].index, 1);
    assert_eq!(recorded[2].step_type, "magicAction");
    assert_eq!(recorded[2].status, StepStatus::Running);

    assert_eq!(recorded[3].index, 1);
    assert_eq!(recorded[3].status, StepStatus::Skipped);
    assert!(
        recorded[3]
            .message
            .as_deref()
            .is_some_and(|m| m.contains("magicAction")),
        "unknown step skip message should mention raw type: {:?}",
        recorded[3].message
    );
}

#[tokio::test]
async fn empty_step_list_succeeds_without_launching_chrome() {
    let events: Arc<Mutex<Vec<StepProgressEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();

    let res = run_steps(
        99,
        Vec::new(),
        ScriptBrowserOptions {
            headless: true,
            browser: Some(String::from("never-launched-browser")),
            timeout_secs: Some(5),
        },
        CancellationToken::new(),
        move |ev| {
            sink.lock().expect("events lock poisoned").push(ev);
        },
    )
    .await;

    res.expect("empty step list must succeed immediately");
    assert!(
        events.lock().expect("events lock poisoned").is_empty(),
        "empty step list emits no step events"
    );
}
