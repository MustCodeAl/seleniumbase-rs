//! Puppeteer JS/TS and Chrome DevTools Recorder JSON converter.

use serde_json::Value;

use crate::codegen::replay::from_replay;
use crate::parsers::common::{
    StatementStyle, find_matching_paren, is_ident, make_target_step, normalize_key_name,
    parse_number_literal, parse_object_literal, parse_screenshot_path, parse_string_literal,
    record_unsupported, split_statements, split_top_level_args, strip_leading_await,
};
use crate::steps::{Step, StepType};
use crate::{ConverterError, ParsedScript};

fn is_puppeteer_boilerplate(stmt: &str) -> bool {
    if matches!(
        stmt,
        "{" | "}" | "};" | "})" | "});" | "})()" | "})();" | "browser.close()" | "page.close()"
    ) {
        return true;
    }
    if let Some(after_import) = stmt.strip_prefix("import")
        && after_import.starts_with(|c: char| c.is_whitespace() || matches!(c, '{' | '\'' | '"'))
    {
        return true;
    }
    if stmt.starts_with("const puppeteer")
        || stmt.starts_with("let puppeteer")
        || stmt.starts_with("const browser")
        || stmt.starts_with("const page")
        || stmt.starts_with("async function")
        || stmt.starts_with("function")
        || stmt.starts_with("try")
        || stmt.starts_with("} catch")
        || stmt.starts_with("} finally")
        || stmt.starts_with("}catch")
        || stmt.starts_with("}finally")
    {
        return true;
    }
    if let Some(rest) = stmt.strip_prefix("(async") {
        let compact: String = rest.chars().filter(|c| !c.is_whitespace()).collect();
        if compact == "()=>{" {
            return true;
        }
    }
    false
}

fn parse_replay_recording(source: &str) -> Result<ParsedScript, ConverterError> {
    let raw: Value = serde_json::from_str(source).map_err(|err| ConverterError::InvalidJson {
        format: "DevTools Recorder",
        source: err,
    })?;
    let Some(obj) = raw.as_object() else {
        return Err(ConverterError::InvalidStructure(String::from(
            "Expected Chrome DevTools Recorder JSON with a steps array.",
        )));
    };
    if !obj.get("steps").is_some_and(Value::is_array) {
        return Err(ConverterError::InvalidStructure(String::from(
            "Expected Chrome DevTools Recorder JSON with a steps array.",
        )));
    }
    let title = obj
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("recorder_flow")
        .to_owned();
    let steps = from_replay(&raw);
    let mut warnings = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        if step.step_type == StepType::Unsupported {
            let desc = step
                .description
                .as_deref()
                .unwrap_or("unsupported Recorder step");
            warnings.push(format!("Step {}: {desc}", index + 1));
        }
    }
    Ok(ParsedScript {
        title,
        steps,
        warnings,
    })
}

fn unwrap_promise_all(stmt: &str) -> Option<&str> {
    let inner = stmt.strip_prefix("Promise.all(")?.strip_suffix(')')?.trim();
    inner.strip_prefix('[')?.strip_suffix(']')
}

fn try_convert_keyboard_press(
    stmt: &str,
    line: usize,
    steps: &mut Vec<Step>,
    warnings: &mut Vec<String>,
) -> bool {
    let Some(after_kb) = stmt.strip_prefix("page.keyboard.press") else {
        return false;
    };
    if !after_kb.trim_start().starts_with('(') {
        return false;
    }
    let Some(open) = stmt.find('(') else {
        return false;
    };
    if find_matching_paren(stmt, open) != Some(stmt.len() - 1) {
        return false;
    }
    let args = split_top_level_args(&stmt[open + 1..stmt.len() - 1]);
    let raw_key = args.first().and_then(|a| parse_string_literal(a));
    if let Some(k) = raw_key.as_deref().and_then(normalize_key_name) {
        let mut s = Step::new(StepType::KeyPress);
        s.key = Some(k);
        steps.push(s);
    } else {
        record_unsupported(
            steps,
            warnings,
            line,
            "page.keyboard.press expected a supported key name",
        );
    }
    true
}

fn convert_wait_for_selector(
    selector: Option<&str>,
    opts_arg: Option<&str>,
    line: usize,
    steps: &mut Vec<Step>,
    warnings: &mut Vec<String>,
) {
    let Some(sel) = selector else {
        record_unsupported(
            steps,
            warnings,
            line,
            "page.waitForSelector expected a selector",
        );
        return;
    };
    let opts = opts_arg.and_then(parse_object_literal);
    if opts
        .as_ref()
        .and_then(|o| o.get("hidden"))
        .map(String::as_str)
        == Some("true")
    {
        record_unsupported(
            steps,
            warnings,
            line,
            "page.waitForSelector({ hidden: true }) is not supported",
        );
        return;
    }
    let mut s = make_target_step(StepType::WaitFor, sel);
    s.visible = Some(
        opts.as_ref()
            .and_then(|o| o.get("visible"))
            .map(String::as_str)
            == Some("true"),
    );
    steps.push(s);
}

fn convert_single_call(stmt: &str, line: usize, steps: &mut Vec<Step>, warnings: &mut Vec<String>) {
    if try_convert_keyboard_press(stmt, line, steps, warnings) {
        return;
    }

    let Some(rest) = stmt.strip_prefix("page.") else {
        record_unsupported(
            steps,
            warnings,
            line,
            &format!("unrecognized Puppeteer statement {stmt}"),
        );
        return;
    };
    let Some(open) = rest.find('(') else {
        record_unsupported(
            steps,
            warnings,
            line,
            &format!("unrecognized Puppeteer statement {stmt}"),
        );
        return;
    };
    let method = &rest[..open];
    if !is_ident(method) || !rest.ends_with(')') {
        record_unsupported(
            steps,
            warnings,
            line,
            &format!("unrecognized Puppeteer statement {stmt}"),
        );
        return;
    }

    let args = split_top_level_args(&rest[open + 1..rest.len() - 1]);
    let a0 = args.first().and_then(|a| parse_string_literal(a));
    let a1 = args.get(1).and_then(|a| parse_string_literal(a));

    match method {
        "goto" => {
            if let Some(url) = a0 {
                let mut s = Step::new(StepType::Navigate);
                s.url = Some(url);
                steps.push(s);
            } else {
                record_unsupported(steps, warnings, line, "page.goto expected a URL string");
            }
        }
        "click" => {
            if let Some(sel) = a0 {
                steps.push(make_target_step(StepType::Click, &sel));
            } else {
                record_unsupported(steps, warnings, line, "page.click expected a selector");
            }
        }
        "type" => {
            if let (Some(sel), Some(val)) = (a0, a1) {
                let mut s = make_target_step(StepType::Change, &sel);
                s.value = Some(val);
                steps.push(s);
            } else {
                record_unsupported(steps, warnings, line, "page.type expected (selector, text)");
            }
        }
        "select" => {
            if let (Some(sel), Some(val)) = (a0, a1) {
                let mut s = make_target_step(StepType::Select, &sel);
                s.value = Some(val);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "page.select expected (selector, value)",
                );
            }
        }
        "hover" => {
            if let Some(sel) = a0 {
                steps.push(make_target_step(StepType::Hover, &sel));
            } else {
                record_unsupported(steps, warnings, line, "page.hover expected a selector");
            }
        }
        "waitForSelector" => convert_wait_for_selector(
            a0.as_deref(),
            args.get(1).map(String::as_str),
            line,
            steps,
            warnings,
        ),
        "waitForNavigation" => steps.push(Step::new(StepType::WaitForLoad)),
        "waitForTimeout" => {
            if let Some(ms) = args.first().and_then(|a| parse_number_literal(a))
                && ms >= 0.0
            {
                let mut s = Step::new(StepType::Sleep);
                s.duration_ms = Some(ms.trunc());
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "page.waitForTimeout expected numeric milliseconds",
                );
            }
        }
        "setViewport" => {
            let opts = args.first().and_then(|a| parse_object_literal(a));
            let w = opts
                .as_ref()
                .and_then(|o| o.get("width"))
                .and_then(|v| parse_number_literal(v));
            let h = opts
                .as_ref()
                .and_then(|o| o.get("height"))
                .and_then(|v| parse_number_literal(v));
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
                    "page.setViewport expected { width, height }",
                );
            }
        }
        "screenshot" => {
            let mut s = Step::new(StepType::Screenshot);
            s.value = Some(parse_screenshot_path(&args));
            steps.push(s);
        }
        "evaluate" => {
            if let Some(script) = a0 {
                let mut s = Step::new(StepType::Evaluate);
                s.value = Some(script);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "page.evaluate with function literal needs manual Rust review",
                );
            }
        }
        _ => record_unsupported(
            steps,
            warnings,
            line,
            &format!("unsupported Puppeteer method page.{method}"),
        ),
    }
}

/// Parses a Puppeteer JS/TS script or Chrome DevTools Recorder JSON into a [`ParsedScript`].
///
/// # Errors
///
/// Returns [`ConverterError::InvalidJson`] or [`ConverterError::InvalidStructure`] if
/// a DevTools Recorder JSON payload is malformed.
pub fn parse_puppeteer(source: &str) -> Result<ParsedScript, ConverterError> {
    let trimmed = source.trim();
    if trimmed.starts_with('{')
        && let Ok(maybe_json) = serde_json::from_str::<Value>(trimmed)
        && maybe_json
            .as_object()
            .and_then(|o| o.get("steps"))
            .is_some_and(Value::is_array)
    {
        return parse_replay_recording(trimmed);
    }

    let mut steps = Vec::new();
    let mut warnings = Vec::new();
    let title = String::from("puppeteer_test");

    for st in split_statements(source, StatementStyle::Js) {
        let without_semi = st.text.trim_end_matches(';').trim();
        let stmt = strip_leading_await(without_semi);
        if stmt.is_empty() || is_puppeteer_boilerplate(stmt) {
            continue;
        }
        if let Some(inner) = unwrap_promise_all(stmt) {
            for item in split_top_level_args(inner) {
                convert_single_call(item.trim(), st.line, &mut steps, &mut warnings);
            }
            continue;
        }
        convert_single_call(stmt, st.line, &mut steps, &mut warnings);
    }

    Ok(ParsedScript {
        title,
        steps,
        warnings,
    })
}
