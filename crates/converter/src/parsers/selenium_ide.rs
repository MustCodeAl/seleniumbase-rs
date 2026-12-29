//! Selenium IDE (`.side` JSON) script converter.

use serde_json::{Map, Value};

use crate::parsers::common::{make_target_step, normalize_key_name, parse_number_literal};
use crate::parsers::selectors::convert_side_target;
use crate::parsers::selenium_ide_util::{
    apply_side_select, parse_window_size, pick_command_target, resolve_side_url, value_as_string,
};
use crate::steps::{Step, StepType};
use crate::{ConverterError, ParsedScript};

fn push_warning(steps: &mut Vec<Step>, warnings: &mut Vec<String>, msg: String) {
    warnings.push(msg.clone());
    let mut s = Step::new(StepType::Unsupported);
    s.description = Some(msg);
    steps.push(s);
}

fn convert_send_keys(
    selector: &str,
    value: String,
    index_label: &str,
    steps: &mut Vec<Step>,
    warnings: &mut Vec<String>,
) {
    let trimmed = value.trim();
    let is_key_token = (trimmed
        .get(..6)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("${KEY_"))
        && trimmed.ends_with('}'))
        || value == "\n"
        || value == "\t";
    let key = if is_key_token {
        normalize_key_name(&value)
    } else {
        None
    };
    if let Some(k) = key {
        let mut s = if selector.is_empty() {
            Step::new(StepType::KeyPress)
        } else {
            make_target_step(StepType::KeyPress, selector)
        };
        s.key = Some(k);
        steps.push(s);
    } else if !selector.is_empty() {
        let mut s = make_target_step(StepType::Change, selector);
        s.value = Some(value);
        steps.push(s);
    } else {
        let lit = serde_json::to_string(&value).unwrap_or_else(|_| String::from("\"\""));
        push_warning(
            steps,
            warnings,
            format!("{index_label}: sendKeys {lit} has no target or named key"),
        );
    }
}

fn convert_command(
    cmd: &Map<String, Value>,
    base_url: &str,
    index_label: &str,
    steps: &mut Vec<Step>,
    warnings: &mut Vec<String>,
) {
    let command = cmd
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if command.is_empty() || command.starts_with("//") {
        return;
    }
    let raw_target = pick_command_target(cmd);
    let value = value_as_string(cmd.get("value"));
    let selector = convert_side_target(&raw_target);

    let require_selector =
        |steps: &mut Vec<Step>, warnings: &mut Vec<String>, what: &str| -> bool {
            if !selector.is_empty() {
                return true;
            }
            push_warning(
                steps,
                warnings,
                format!("{index_label}: {command} has no target ({what})"),
            );
            false
        };

    match command {
        "open" => {
            let mut s = Step::new(StepType::Navigate);
            s.url = Some(resolve_side_url(base_url, &raw_target));
            steps.push(s);
        }
        "click" | "clickAt" => {
            if require_selector(steps, warnings, "selector") {
                steps.push(make_target_step(StepType::Click, &selector));
            }
        }
        "doubleClick" | "doubleClickAt" => {
            if require_selector(steps, warnings, "selector") {
                steps.push(make_target_step(StepType::DoubleClick, &selector));
            }
        }
        "mouseOver" => {
            if require_selector(steps, warnings, "selector") {
                steps.push(make_target_step(StepType::Hover, &selector));
            }
        }
        "type" => {
            if require_selector(steps, warnings, "selector") {
                let mut s = make_target_step(StepType::Change, &selector);
                s.value = Some(value);
                steps.push(s);
            }
        }
        "sendKeys" => convert_send_keys(&selector, value, index_label, steps, warnings),
        "select" => {
            if require_selector(steps, warnings, "selector") {
                let mut s = make_target_step(StepType::Select, &selector);
                apply_side_select(&mut s, &value);
                steps.push(s);
            }
        }
        "check" => {
            if require_selector(steps, warnings, "selector") {
                steps.push(make_target_step(StepType::Check, &selector));
            }
        }
        "uncheck" => {
            if require_selector(steps, warnings, "selector") {
                steps.push(make_target_step(StepType::Uncheck, &selector));
            }
        }
        "assertText" | "verifyText" => {
            if require_selector(steps, warnings, "selector") {
                let mut s = make_target_step(StepType::AssertText, &selector);
                s.text = Some(value);
                steps.push(s);
            }
        }
        "assertExactText" | "verifyExactText" => {
            if require_selector(steps, warnings, "selector") {
                let mut s = make_target_step(StepType::AssertExactText, &selector);
                s.text = Some(value);
                steps.push(s);
            }
        }
        "assertElementPresent" | "verifyElementPresent" => {
            if require_selector(steps, warnings, "selector") {
                steps.push(make_target_step(StepType::AssertElement, &selector));
            }
        }
        "assertTitle" | "verifyTitle" => {
            let mut s = Step::new(StepType::AssertTitle);
            s.text = Some(if raw_target.is_empty() {
                value
            } else {
                raw_target
            });
            steps.push(s);
        }
        "waitForElementVisible" => {
            if require_selector(steps, warnings, "selector") {
                let mut s = make_target_step(StepType::WaitFor, &selector);
                s.visible = Some(true);
                steps.push(s);
            }
        }
        "waitForElementPresent" => {
            if require_selector(steps, warnings, "selector") {
                let mut s = make_target_step(StepType::WaitFor, &selector);
                s.visible = Some(false);
                steps.push(s);
            }
        }
        "setWindowSize" => {
            if let Some((w, h)) = parse_window_size(&raw_target) {
                let mut s = Step::new(StepType::Viewport);
                s.width = Some(w);
                s.height = Some(h);
                steps.push(s);
            } else {
                let lit =
                    serde_json::to_string(&raw_target).unwrap_or_else(|_| String::from("\"\""));
                push_warning(
                    steps,
                    warnings,
                    format!("{index_label}: setWindowSize expected WxH, got {lit}"),
                );
            }
        }
        "pause" => {
            let arg = if raw_target.is_empty() {
                value.as_str()
            } else {
                raw_target.as_str()
            };
            if let Some(ms) = parse_number_literal(arg)
                && ms >= 0.0
            {
                let mut s = Step::new(StepType::Sleep);
                s.duration_ms = Some(ms.trunc());
                steps.push(s);
            } else {
                push_warning(
                    steps,
                    warnings,
                    format!("{index_label}: pause expected numeric milliseconds"),
                );
            }
        }
        "runScript" | "executeScript" => {
            if !raw_target.trim().is_empty() {
                let mut s = Step::new(StepType::Evaluate);
                s.value = Some(raw_target);
                steps.push(s);
            } else {
                push_warning(
                    steps,
                    warnings,
                    format!("{index_label}: {command} has no script body"),
                );
            }
        }
        _ => {
            let lit = serde_json::to_string(command).unwrap_or_else(|_| String::from("\"\""));
            push_warning(
                steps,
                warnings,
                format!("{index_label}: unsupported Selenium IDE command {lit}"),
            );
        }
    }
}

/// Parses a Selenium IDE `.side` JSON project or command list into a [`ParsedScript`].
///
/// # Errors
///
/// Returns [`ConverterError::InvalidJson`] if `source` is not valid JSON, or
/// [`ConverterError::InvalidStructure`] if it lacks `tests` or `commands`.
pub fn parse_selenium_ide(source: &str) -> Result<ParsedScript, ConverterError> {
    let raw: Value = serde_json::from_str(source).map_err(|err| ConverterError::InvalidJson {
        format: "Selenium IDE",
        source: err,
    })?;

    let mut steps = Vec::new();
    let mut warnings = Vec::new();
    let mut title = String::from("selenium_ide_test");
    let mut base_url = String::new();

    if let Some(arr) = raw.as_array() {
        for (idx, cmd) in arr.iter().enumerate() {
            if let Some(obj) = cmd.as_object() {
                convert_command(
                    obj,
                    &base_url,
                    &format!("Command {}", idx + 1),
                    &mut steps,
                    &mut warnings,
                );
            }
        }
        return Ok(ParsedScript {
            title,
            steps,
            warnings,
        });
    }

    let Some(obj) = raw.as_object() else {
        return Err(ConverterError::InvalidStructure(String::from(
            "Expected a Selenium IDE .side JSON object.",
        )));
    };

    if let Some(url) = obj.get("url").and_then(Value::as_str) {
        base_url = url.to_owned();
    }
    if let Some(name) = obj.get("name").and_then(Value::as_str)
        && !name.trim().is_empty()
    {
        title = name.trim().to_owned();
    }

    if let Some(raw_tests) = obj.get("tests").and_then(Value::as_array) {
        let tests: Vec<&Map<String, Value>> =
            raw_tests.iter().filter_map(Value::as_object).collect();
        if tests.is_empty() {
            warnings.push(String::from("Selenium IDE file has an empty tests array."));
            return Ok(ParsedScript {
                title,
                steps,
                warnings,
            });
        }
        if tests.len() > 1 {
            warnings.push(format!(
                "Combined {} tests from .side project into one sequence.",
                tests.len()
            ));
        }
        if title == "selenium_ide_test"
            && let Some(first_name) = tests
                .first()
                .and_then(|t| t.get("name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            title = first_name.to_owned();
        }
        for (test_idx, test_obj) in tests.iter().enumerate() {
            let test_label = test_obj
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("Test {}", test_idx + 1), str::to_owned);
            if let Some(commands) = test_obj.get("commands").and_then(Value::as_array) {
                for (cmd_idx, cmd) in commands.iter().enumerate() {
                    if let Some(cmd_obj) = cmd.as_object() {
                        convert_command(
                            cmd_obj,
                            &base_url,
                            &format!("{test_label} #{}", cmd_idx + 1),
                            &mut steps,
                            &mut warnings,
                        );
                    }
                }
            }
        }
        return Ok(ParsedScript {
            title,
            steps,
            warnings,
        });
    }

    if let Some(commands) = obj.get("commands").and_then(Value::as_array) {
        for (cmd_idx, cmd) in commands.iter().enumerate() {
            if let Some(cmd_obj) = cmd.as_object() {
                convert_command(
                    cmd_obj,
                    &base_url,
                    &format!("Command {}", cmd_idx + 1),
                    &mut steps,
                    &mut warnings,
                );
            }
        }
        return Ok(ParsedScript {
            title,
            steps,
            warnings,
        });
    }

    Err(ConverterError::InvalidStructure(String::from(
        "JSON does not look like a Selenium IDE .side project (missing tests or commands).",
    )))
}
