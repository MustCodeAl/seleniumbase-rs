//! Parser from Chrome DevTools Recorder (`@puppeteer/replay`) JSON into [`Step`]s.

use serde_json::{Map, Value};

use crate::escape::{normalize_space, xpath_literal};
use crate::steps::{Candidate, SelectorSyntax, Step, StepType, Target};

fn aria_to_xpath(text: &str) -> String {
    let (name, role) = if let Some(without_end) = text.strip_suffix("\"]")
        && let Some(pos) = without_end.rfind("[role=\"")
    {
        let candidate_role = &without_end[pos + "[role=\"".len()..];
        if !candidate_role.is_empty() && !candidate_role.contains('"') {
            (&without_end[..pos], Some(candidate_role))
        } else {
            (text, None)
        }
    } else {
        (text, None)
    };
    let lit = xpath_literal(name);
    let name_test = format!("(@aria-label={lit} or normalize-space(.)={lit})");
    if let Some(r) = role {
        format!("//*[@role={} and {name_test}]", xpath_literal(r))
    } else {
        format!("//*[{name_test}]")
    }
}

fn candidate(kind: &str, syntax: SelectorSyntax, value: String) -> Candidate {
    Candidate {
        kind: kind.to_owned(),
        syntax,
        value,
        count: Some(1),
        unique: Some(true),
        aria: None,
    }
}

fn target_from_selectors(selectors: Option<&Value>) -> Option<Target> {
    let list = selectors.and_then(Value::as_array)?;
    let mut css = Vec::new();
    let mut xpath = Vec::new();
    let mut text = Vec::new();
    let mut aria = Vec::new();

    for entry in list {
        let Some(arr) = entry.as_array() else {
            continue;
        };
        if arr.len() != 1 {
            continue;
        }
        let Some(value) = arr.first().and_then(Value::as_str) else {
            continue;
        };
        if value.starts_with("pierce/") {
            continue;
        }
        if let Some(rest) = value.strip_prefix("xpath/") {
            xpath.push(candidate("xpath", SelectorSyntax::Xpath, rest.to_owned()));
        } else if let Some(rest) = value.strip_prefix("aria/") {
            aria.push(candidate(
                "role-name",
                SelectorSyntax::Xpath,
                aria_to_xpath(rest),
            ));
        } else if let Some(rest) = value.strip_prefix("text/") {
            let expr = format!(
                "//*[normalize-space(text())={}]",
                xpath_literal(&normalize_space(rest))
            );
            text.push(candidate("text", SelectorSyntax::Xpath, expr));
        } else {
            css.push(candidate("css", SelectorSyntax::Css, value.to_owned()));
        }
    }

    let mut all = css;
    all.extend(xpath);
    all.extend(text);
    all.extend(aria);
    if all.is_empty() {
        None
    } else {
        Some(Target {
            selectors: all,
            ..Target::default()
        })
    }
}

fn unsupported(step_type: &str, why: &str) -> Step {
    let mut s = Step::new(StepType::Unsupported);
    s.description = Some(format!("the Recorder step {step_type} {why}"));
    s
}

fn value_as_f64(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64)
}

fn position_of(value: Option<&Value>) -> Option<f64> {
    match value {
        None | Some(Value::Null) => Some(0.0),
        Some(v) => v.as_f64(),
    }
}

fn stringify_js_value(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => other.to_string(),
    }
}

/// Parses a Chrome DevTools Recorder (`@puppeteer/replay`) JSON value into [`Step`]s.
#[must_use]
pub fn from_replay(recording: &Value) -> Vec<Step> {
    let mut out = Vec::new();
    let Some(list) = recording
        .as_object()
        .and_then(|obj| obj.get("steps"))
        .and_then(Value::as_array)
    else {
        return out;
    };

    for entry in list {
        let empty = Map::new();
        let raw = entry.as_object().unwrap_or(&empty);
        let step_type = stringify_js_value(raw.get("type"));
        if step_type == "keyUp" || step_type == "close" {
            continue;
        }
        if let Some(target_val) = raw.get("target")
            && !target_val.is_null()
            && target_val.as_str() != Some("main")
        {
            out.push(unsupported(
                &step_type,
                "is in another tab or window and has no equivalent",
            ));
            continue;
        }
        if raw
            .get("frame")
            .and_then(Value::as_array)
            .is_some_and(|f| !f.is_empty())
        {
            out.push(unsupported(
                &step_type,
                "is inside a frame and has no equivalent",
            ));
            continue;
        }

        let loads = raw
            .get("assertedEvents")
            .and_then(Value::as_array)
            .is_some_and(|events| {
                events
                    .iter()
                    .any(|e| e.get("type").and_then(Value::as_str) == Some("navigation"))
            });
        let navigates = (loads && step_type != "navigate").then_some(true);

        match step_type.as_str() {
            "setViewport" => {
                if raw.get("isMobile").and_then(Value::as_bool) == Some(true) {
                    out.push(unsupported(
                        &step_type,
                        "is a mobile viewport and has no equivalent",
                    ));
                } else {
                    let mut s = Step::new(StepType::Viewport);
                    s.width = value_as_f64(raw.get("width"));
                    s.height = value_as_f64(raw.get("height"));
                    out.push(s);
                }
            }
            "navigate" => {
                let mut s = Step::new(StepType::Navigate);
                s.url = raw.get("url").and_then(Value::as_str).map(str::to_owned);
                out.push(s);
            }
            "click" | "doubleClick" | "hover" => {
                let Some(target) = target_from_selectors(raw.get("selectors")) else {
                    out.push(unsupported(
                        &step_type,
                        "has no selector the generator can use",
                    ));
                    continue;
                };
                let button = raw.get("button").filter(|v| !v.is_null());
                if step_type == "click" && button.and_then(Value::as_str) == Some("secondary") {
                    let mut s = Step::new(StepType::RightClick);
                    s.target = Some(target);
                    s.offset_x = value_as_f64(raw.get("offsetX"));
                    s.offset_y = value_as_f64(raw.get("offsetY"));
                    out.push(s);
                } else if step_type == "click"
                    && let Some(btn) = button
                    && btn.as_str() != Some("primary")
                {
                    let label = stringify_js_value(Some(btn));
                    out.push(unsupported(
                        &step_type,
                        &format!("uses the {label} button and has no equivalent"),
                    ));
                } else {
                    let kind = match step_type.as_str() {
                        "doubleClick" => StepType::DoubleClick,
                        "hover" => StepType::Hover,
                        _ => StepType::Click,
                    };
                    let mut s = Step::new(kind);
                    s.target = Some(target);
                    s.offset_x = value_as_f64(raw.get("offsetX"));
                    s.offset_y = value_as_f64(raw.get("offsetY"));
                    s.navigates = navigates;
                    out.push(s);
                }
            }
            "change" => {
                let Some(target) = target_from_selectors(raw.get("selectors")) else {
                    out.push(unsupported(
                        &step_type,
                        "has no selector the generator can use",
                    ));
                    continue;
                };
                let mut s = Step::new(StepType::SetValue);
                s.target = Some(target);
                s.value = Some(stringify_js_value(raw.get("value")));
                out.push(s);
            }
            "keyDown" => {
                let mut s = Step::new(StepType::KeyPress);
                s.key = Some(stringify_js_value(raw.get("key")));
                s.navigates = navigates;
                out.push(s);
            }
            "scroll" => {
                if raw.get("selectors").is_some_and(|v| !v.is_null()) {
                    if let Some(target) = target_from_selectors(raw.get("selectors")) {
                        let mut s = Step::new(StepType::ScrollIntoView);
                        s.target = Some(target);
                        out.push(s);
                    } else {
                        out.push(unsupported(
                            &step_type,
                            "has no selector the generator can use",
                        ));
                    }
                } else {
                    let mut s = Step::new(StepType::Scroll);
                    s.x = position_of(raw.get("x"));
                    s.y = position_of(raw.get("y"));
                    out.push(s);
                }
            }
            "waitForElement" => {
                let count_ok = match raw.get("count") {
                    None | Some(Value::Null) => true,
                    Some(v) => v.as_f64() == Some(1.0),
                };
                let op_ok = match raw.get("operator") {
                    None | Some(Value::Null) => true,
                    Some(v) => v.as_str() == Some(">="),
                };
                if let Some(target) = target_from_selectors(raw.get("selectors"))
                    && count_ok
                    && op_ok
                {
                    let mut s = Step::new(StepType::WaitFor);
                    s.target = Some(target);
                    s.visible = Some(raw.get("visible").and_then(Value::as_bool) != Some(false));
                    out.push(s);
                } else {
                    out.push(unsupported(
                        &step_type,
                        "waits for a count of elements and has no equivalent",
                    ));
                }
            }
            _ => {
                let label = if step_type.is_empty() {
                    "(unnamed)"
                } else {
                    step_type.as_str()
                };
                out.push(unsupported(label, "has no equivalent"));
            }
        }
    }

    out
}
