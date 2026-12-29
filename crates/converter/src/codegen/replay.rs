//! Chrome DevTools Recorder (`@puppeteer/replay`) JSON serializer and parser.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value, json};

use crate::steps::{Candidate, SelectorSyntax, Step, StepType, selector_syntax};

pub use super::replay_parse::from_replay;

/// Recorded window dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    /// Width in CSS pixels.
    pub width: f64,
    /// Height in CSS pixels.
    pub height: f64,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 720.0,
        }
    }
}

/// Options accepted by [`to_replay`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplayOptions {
    /// Recording title (defaults to `"Recording"`).
    #[serde(default)]
    pub title: Option<String>,
    /// Initial viewport dimensions when `steps` has no `viewport` step.
    #[serde(default)]
    pub viewport: Option<Viewport>,
}

/// A Chrome DevTools Recorder (`@puppeteer/replay`) user flow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayRecording {
    /// Recording title.
    pub title: String,
    /// Sequence of `@puppeteer/replay` step JSON objects.
    pub steps: Vec<Value>,
}

fn json_number(n: f64) -> Value {
    if n.is_finite()
        && n.fract() == 0.0
        && n.abs() <= 9_007_199_254_740_991.0
        && let Ok(i) = format!("{n:.0}").parse::<i64>()
    {
        return Value::from(i);
    }
    match Number::from_f64(n) {
        Some(num) => Value::Number(num),
        None => Value::Null,
    }
}

fn viewport_step(width: Option<f64>, height: Option<f64>) -> Value {
    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("setViewport"));
    if let Some(w) = width {
        obj.insert(String::from("width"), json_number(w));
    }
    if let Some(h) = height {
        obj.insert(String::from("height"), json_number(h));
    }
    obj.insert(String::from("deviceScaleFactor"), Value::from(1));
    obj.insert(String::from("isMobile"), Value::from(false));
    obj.insert(String::from("hasTouch"), Value::from(false));
    obj.insert(String::from("isLandscape"), Value::from(false));
    Value::Object(obj)
}

fn strip_link_prefix(value: &str) -> &str {
    if let Some(eq) = value.find('=')
        && eq > 0
        && value[..eq]
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b == b'_')
    {
        return &value[eq + 1..];
    }
    value
}

fn replay_selectors(step: &Step) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |text: String| {
        if seen.insert(text.clone()) {
            out.push(vec![text]);
        }
    };

    if let Some(sel) = step.selector.as_deref()
        && !sel.trim().is_empty()
    {
        match selector_syntax(sel) {
            SelectorSyntax::Xpath => push(format!("xpath/{sel}")),
            SelectorSyntax::Link => push(format!("text/{}", strip_link_prefix(sel))),
            SelectorSyntax::Css | SelectorSyntax::Aria => push(sel.to_owned()),
        }
        return out;
    }

    let Some(target) = step.target.as_ref() else {
        return out;
    };
    let candidates: Vec<&Candidate> = target
        .selectors
        .iter()
        .filter(|c| c.unique != Some(false))
        .collect();
    for c in &candidates {
        if let Some(aria) = c.aria.as_deref()
            && !aria.is_empty()
        {
            push(format!("aria/{aria}"));
        }
    }
    for c in &candidates {
        match c.syntax {
            SelectorSyntax::Css => push(c.value.clone()),
            SelectorSyntax::Xpath => push(format!("xpath/{}", c.value)),
            SelectorSyntax::Link => push(format!("text/{}", strip_link_prefix(&c.value))),
            SelectorSyntax::Aria => {}
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClickButton {
    Primary,
    Secondary,
}

fn emit_click_replay(step: &Step, selectors: Vec<Vec<String>>, button: ClickButton) -> Value {
    let mut obj = Map::new();
    let kind = if step.step_type == StepType::DoubleClick {
        "doubleClick"
    } else {
        "click"
    };
    obj.insert(String::from("type"), Value::from(kind));
    obj.insert(String::from("target"), Value::from("main"));
    obj.insert(String::from("selectors"), json!(selectors));
    if button == ClickButton::Secondary {
        obj.insert(String::from("button"), Value::from("secondary"));
    }
    obj.insert(
        String::from("offsetX"),
        json_number(step.offset_x.unwrap_or(1.0)),
    );
    obj.insert(
        String::from("offsetY"),
        json_number(step.offset_y.unwrap_or(1.0)),
    );
    if button == ClickButton::Primary && step.navigates == Some(true) {
        obj.insert(
            String::from("assertedEvents"),
            json!([{ "type": "navigation" }]),
        );
    }
    Value::Object(obj)
}

/// Converts [`Step`]s into a Chrome DevTools Recorder (`@puppeteer/replay`) flow.
#[must_use]
pub fn to_replay(steps: &[Step], options: &ReplayOptions) -> ReplayRecording {
    let viewport = options.viewport.unwrap_or_default();
    let mut out = Vec::new();
    if !steps.iter().any(|s| s.step_type == StepType::Viewport) {
        out.push(viewport_step(Some(viewport.width), Some(viewport.height)));
    }

    for step in steps {
        let selectors = replay_selectors(step);
        let has_target = !selectors.is_empty();
        match &step.step_type {
            StepType::Viewport => out.push(viewport_step(step.width, step.height)),
            StepType::Navigate => {
                let mut nav = Map::new();
                nav.insert(String::from("type"), Value::from("navigate"));
                let mut evt = Map::new();
                evt.insert(String::from("type"), Value::from("navigation"));
                if let Some(url) = step.url.as_deref() {
                    nav.insert(String::from("url"), Value::from(url));
                    evt.insert(String::from("url"), Value::from(url));
                }
                evt.insert(String::from("title"), Value::from(""));
                nav.insert(
                    String::from("assertedEvents"),
                    Value::Array(vec![Value::Object(evt)]),
                );
                out.push(Value::Object(nav));
            }
            StepType::Click | StepType::DoubleClick | StepType::Check | StepType::Uncheck => {
                if has_target {
                    out.push(emit_click_replay(step, selectors, ClickButton::Primary));
                }
            }
            StepType::RightClick => {
                if has_target {
                    out.push(emit_click_replay(step, selectors, ClickButton::Secondary));
                }
            }
            StepType::Hover => {
                if has_target {
                    out.push(json!({ "type": "hover", "target": "main", "selectors": selectors }));
                }
            }
            StepType::Change | StepType::SetValue => {
                if has_target {
                    let val = if step.sensitive == Some(true) {
                        ""
                    } else {
                        step.value.as_deref().unwrap_or("")
                    };
                    out.push(json!({
                        "type": "change",
                        "value": val,
                        "selectors": selectors,
                        "target": "main",
                    }));
                }
            }
            StepType::Select => {
                if has_target {
                    let val = step.value.as_deref().or(step.text.as_deref()).unwrap_or("");
                    out.push(json!({
                        "type": "change",
                        "value": val,
                        "selectors": selectors,
                        "target": "main",
                    }));
                }
            }
            StepType::SetFiles => {
                if has_target {
                    let val = step
                        .names
                        .as_deref()
                        .and_then(|n| n.first())
                        .map_or("", String::as_str);
                    out.push(json!({
                        "type": "change",
                        "value": val,
                        "selectors": selectors,
                        "target": "main",
                    }));
                }
            }
            StepType::KeyPress => {
                let mut down = Map::new();
                down.insert(String::from("type"), Value::from("keyDown"));
                down.insert(String::from("target"), Value::from("main"));
                if let Some(key) = step.key.as_deref() {
                    down.insert(String::from("key"), Value::from(key));
                }
                if step.navigates == Some(true) {
                    down.insert(
                        String::from("assertedEvents"),
                        json!([{ "type": "navigation" }]),
                    );
                }
                out.push(Value::Object(down));

                let mut up = Map::new();
                up.insert(String::from("type"), Value::from("keyUp"));
                if let Some(key) = step.key.as_deref() {
                    up.insert(String::from("key"), Value::from(key));
                }
                up.insert(String::from("target"), Value::from("main"));
                out.push(Value::Object(up));
            }
            StepType::Scroll => {
                out.push(json!({
                    "type": "scroll",
                    "target": "main",
                    "x": json_number(step.x.unwrap_or(0.0)),
                    "y": json_number(step.y.unwrap_or(0.0)),
                }));
            }
            StepType::ScrollIntoView => {
                if has_target {
                    out.push(json!({ "type": "scroll", "target": "main", "selectors": selectors }));
                }
            }
            StepType::WaitFor | StepType::AssertElement => {
                if has_target {
                    out.push(json!({
                        "type": "waitForElement",
                        "selectors": selectors,
                        "visible": step.visible != Some(false),
                    }));
                }
            }
            StepType::WaitForLoad => {
                out.push(json!({
                    "type": "waitForExpression",
                    "expression": "document.readyState === 'complete'",
                }));
            }
            StepType::AssertTitle => {
                let text = step.text.as_deref().unwrap_or("");
                let lit = serde_json::to_string(text).unwrap_or_else(|_| String::from("\"\""));
                out.push(json!({
                    "type": "waitForExpression",
                    "expression": format!("document.title === {lit}"),
                }));
            }
            StepType::AssertUrl => {
                let url = step.url.as_deref().unwrap_or("");
                let lit = serde_json::to_string(url).unwrap_or_else(|_| String::from("\"\""));
                out.push(json!({
                    "type": "waitForExpression",
                    "expression": format!("location.href === {lit}"),
                }));
            }
            _ => {}
        }
    }

    ReplayRecording {
        title: options
            .title
            .clone()
            .unwrap_or_else(|| String::from("Recording")),
        steps: out,
    }
}
