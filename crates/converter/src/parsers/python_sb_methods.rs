//! Method dispatch helpers for Python SeleniumBase (`BaseCase` and `sb.cdp`) calls.

use std::collections::BTreeMap;

use crate::parsers::common::{
    make_target_step, normalize_key_name, parse_number_literal, parse_string_literal,
    record_unsupported,
};
use crate::steps::{Step, StepType};

pub(crate) fn str_arg(
    positional: &[String],
    kwargs: &BTreeMap<String, String>,
    index: usize,
    names: &[&str],
) -> Option<String> {
    for name in names {
        if let Some(val) = kwargs.get(*name) {
            return parse_string_literal(val);
        }
    }
    positional
        .get(index)
        .and_then(|raw| parse_string_literal(raw))
}

pub(crate) fn num_arg(
    positional: &[String],
    kwargs: &BTreeMap<String, String>,
    index: usize,
    names: &[&str],
) -> Option<f64> {
    for name in names {
        if let Some(val) = kwargs.get(*name) {
            return parse_number_literal(val);
        }
    }
    positional
        .get(index)
        .and_then(|raw| parse_number_literal(raw))
}

fn parse_key_token(raw: &str) -> Option<String> {
    if let Some(s) = parse_string_literal(raw) {
        return normalize_key_name(&s);
    }
    normalize_key_name(raw)
}

/// Converts pointer, typing, selection, and checkbox SeleniumBase methods.
/// Returns `true` if `method` was handled.
pub(crate) fn convert_interaction_method(
    method: &str,
    positional: &[String],
    kwargs: &BTreeMap<String, String>,
    line: usize,
    steps: &mut Vec<Step>,
    warnings: &mut Vec<String>,
) -> bool {
    match method {
        "open" | "get" => {
            if let Some(url) = str_arg(positional, kwargs, 0, &["url"]) {
                let mut s = Step::new(StepType::Navigate);
                s.url = Some(url);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    &format!("{method} expected a URL string"),
                );
            }
        }
        "click" => push_selector_step(
            positional,
            kwargs,
            StepType::Click,
            "click",
            line,
            steps,
            warnings,
        ),
        "double_click" => {
            push_selector_step(
                positional,
                kwargs,
                StepType::DoubleClick,
                "double_click",
                line,
                steps,
                warnings,
            );
        }
        "context_click" | "right_click" => {
            push_selector_step(
                positional,
                kwargs,
                StepType::RightClick,
                method,
                line,
                steps,
                warnings,
            );
        }
        "hover" | "hover_on_element" | "hover_element" => {
            push_selector_step(
                positional,
                kwargs,
                StepType::Hover,
                method,
                line,
                steps,
                warnings,
            );
        }
        "check_if_unchecked" | "check" => {
            push_selector_step(
                positional,
                kwargs,
                StepType::Check,
                method,
                line,
                steps,
                warnings,
            );
        }
        "uncheck_if_checked" | "uncheck" => {
            push_selector_step(
                positional,
                kwargs,
                StepType::Uncheck,
                method,
                line,
                steps,
                warnings,
            );
        }
        "type" | "update_text" => {
            let sel = str_arg(positional, kwargs, 0, &["selector"]);
            let val = str_arg(positional, kwargs, 1, &["text", "new_value"]);
            if let (Some(sel), Some(val)) = (sel, val) {
                let mut s = make_target_step(StepType::Change, &sel);
                s.value = Some(val);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    &format!("{method} expected (selector, text)"),
                );
            }
        }
        "send_keys" | "press_keys" => {
            convert_send_keys(method, positional, kwargs, line, steps, warnings);
        }
        "select_option_by_text" => {
            let sel = str_arg(positional, kwargs, 0, &["dropdown_selector", "selector"]);
            let text = str_arg(positional, kwargs, 1, &["option", "text"]);
            if let (Some(sel), Some(text)) = (sel, text) {
                let mut s = make_target_step(StepType::Select, &sel);
                s.text = Some(text);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "select_option_by_text expected (selector, option)",
                );
            }
        }
        "select_option_by_value" => {
            let sel = str_arg(positional, kwargs, 0, &["dropdown_selector", "selector"]);
            let value = str_arg(positional, kwargs, 1, &["option", "value"]);
            if let (Some(sel), Some(value)) = (sel, value) {
                let mut s = make_target_step(StepType::Select, &sel);
                s.value = Some(value);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "select_option_by_value expected (selector, value)",
                );
            }
        }
        "select_option_by_index" => {
            let sel = str_arg(positional, kwargs, 0, &["dropdown_selector", "selector"]);
            let idx = num_arg(positional, kwargs, 1, &["option", "index"]);
            if let (Some(sel), Some(index)) = (sel, idx)
                && index >= 0.0
            {
                let mut s = make_target_step(StepType::Select, &sel);
                s.index = Some(index.trunc());
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "select_option_by_index expected (selector, index)",
                );
            }
        }
        _ => return false,
    }
    true
}

fn push_selector_step(
    positional: &[String],
    kwargs: &BTreeMap<String, String>,
    kind: StepType,
    method: &str,
    line: usize,
    steps: &mut Vec<Step>,
    warnings: &mut Vec<String>,
) {
    if let Some(sel) = str_arg(positional, kwargs, 0, &["selector"]) {
        steps.push(make_target_step(kind, &sel));
    } else {
        record_unsupported(
            steps,
            warnings,
            line,
            &format!("{method} expected a selector"),
        );
    }
}

fn convert_send_keys(
    method: &str,
    positional: &[String],
    kwargs: &BTreeMap<String, String>,
    line: usize,
    steps: &mut Vec<Step>,
    warnings: &mut Vec<String>,
) {
    let sel = str_arg(positional, kwargs, 0, &["selector"]);
    let raw_key_arg = kwargs
        .get("text")
        .or_else(|| kwargs.get("keys"))
        .or_else(|| positional.get(1))
        .map_or("", String::as_str);
    let trimmed_key_arg = raw_key_arg.trim();
    let parsed_str = parse_string_literal(raw_key_arg);
    let special_key = if trimmed_key_arg.starts_with("Keys.")
        || parsed_str.as_deref() == Some("\n")
        || parsed_str.as_deref() == Some("\t")
    {
        parse_key_token(raw_key_arg)
    } else {
        None
    };
    if let (Some(sel), Some(key)) = (&sel, special_key) {
        let mut s = make_target_step(StepType::KeyPress, sel);
        s.key = Some(key);
        steps.push(s);
    } else if let (Some(sel), Some(val)) = (sel, parsed_str) {
        let mut s = make_target_step(StepType::Change, &sel);
        s.value = Some(val);
        steps.push(s);
    } else {
        record_unsupported(
            steps,
            warnings,
            line,
            &format!("{method} expected (selector, keys)"),
        );
    }
}

/// Converts assertion, wait, viewport, screenshot, scroll, and script SeleniumBase methods.
/// Returns `true` if `method` was handled.
pub(crate) fn convert_assertion_or_browser_method(
    method: &str,
    positional: &[String],
    kwargs: &BTreeMap<String, String>,
    line: usize,
    steps: &mut Vec<Step>,
    warnings: &mut Vec<String>,
) -> bool {
    match method {
        "assert_text" | "assert_exact_text" => {
            let text = str_arg(positional, kwargs, 0, &["text"]);
            let sel = str_arg(positional, kwargs, 1, &["selector"])
                .unwrap_or_else(|| String::from("body"));
            let kind = if method == "assert_exact_text" {
                StepType::AssertExactText
            } else {
                StepType::AssertText
            };
            if let Some(text) = text {
                let mut s = make_target_step(kind, &sel);
                s.text = Some(text);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    &format!("{method} expected (text, selector)"),
                );
            }
        }
        "assert_element" | "assert_element_visible" => {
            push_selector_step(
                positional,
                kwargs,
                StepType::AssertElement,
                method,
                line,
                steps,
                warnings,
            );
        }
        "assert_title" => {
            if let Some(expected) = str_arg(positional, kwargs, 0, &["title"]) {
                let mut s = Step::new(StepType::AssertTitle);
                s.text = Some(expected);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "assert_title expected a title string",
                );
            }
        }
        "assert_url" => {
            if let Some(url) = str_arg(positional, kwargs, 0, &["url"]) {
                let mut s = Step::new(StepType::AssertUrl);
                s.url = Some(url);
                steps.push(s);
            } else {
                record_unsupported(steps, warnings, line, "assert_url expected a URL string");
            }
        }
        "wait_for_element" | "wait_for_element_visible" | "wait_for_element_present" => {
            if let Some(sel) = str_arg(positional, kwargs, 0, &["selector"]) {
                let mut s = make_target_step(StepType::WaitFor, &sel);
                s.visible = Some(method != "wait_for_element_present");
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    &format!("{method} expected a selector"),
                );
            }
        }
        "sleep" => {
            if let Some(secs) = num_arg(positional, kwargs, 0, &["seconds"])
                && secs >= 0.0
            {
                let mut s = Step::new(StepType::Sleep);
                s.duration_ms = Some((secs * 1000.0).round());
                steps.push(s);
            } else {
                record_unsupported(steps, warnings, line, "sleep expected numeric seconds");
            }
        }
        "save_screenshot" => {
            let name = str_arg(positional, kwargs, 0, &["name", "filename"])
                .unwrap_or_else(|| String::from("screenshot.png"));
            let mut s = Step::new(StepType::Screenshot);
            s.value = Some(name);
            steps.push(s);
        }
        "set_window_size" => {
            let w = num_arg(positional, kwargs, 0, &["width"]);
            let h = num_arg(positional, kwargs, 1, &["height"]);
            if let (Some(width), Some(height)) = (w, h) {
                let mut s = Step::new(StepType::Viewport);
                s.width = Some(width.trunc());
                s.height = Some(height.trunc());
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "set_window_size expected (width, height)",
                );
            }
        }
        "scroll_to_top" => {
            let mut s = Step::new(StepType::Scroll);
            s.x = Some(0.0);
            s.y = Some(0.0);
            steps.push(s);
        }
        "scroll_into_view" => {
            push_selector_step(
                positional,
                kwargs,
                StepType::ScrollIntoView,
                "scroll_into_view",
                line,
                steps,
                warnings,
            );
        }
        "execute_script" | "evaluate" => {
            if let Some(script) = str_arg(positional, kwargs, 0, &["script", "expression"]) {
                let mut s = Step::new(StepType::Evaluate);
                s.value = Some(script);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    &format!("{method} expected a script string"),
                );
            }
        }
        "activate_cdp_mode" => {
            if let Some(url) = str_arg(positional, kwargs, 0, &["url"]) {
                let mut s = Step::new(StepType::Navigate);
                s.url = Some(url);
                steps.push(s);
            }
        }
        _ => return false,
    }
    true
}
