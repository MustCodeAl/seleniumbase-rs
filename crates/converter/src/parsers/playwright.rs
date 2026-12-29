//! Playwright (JS/TS) script converter.

use std::collections::BTreeMap;

use crate::ParsedScript;
use crate::parsers::common::{
    StatementStyle, find_last_top_level_dot, find_matching_paren, make_target_step,
    normalize_key_name, parse_number_literal, parse_object_literal, parse_screenshot_path,
    parse_string_literal, record_unsupported, split_statements, split_top_level_args,
    strip_leading_await,
};
use crate::parsers::playwright_locators::{
    WaitForState, apply_select_choice, handle_expect, handle_locator_action, is_js_ident,
    parse_locator_expr, parse_select_value, parse_wait_for_state,
};
use crate::steps::{Step, StepType};

fn is_word_prefix(stmt: &str, keyword: &str) -> bool {
    stmt.strip_prefix(keyword)
        .is_some_and(|rest| rest.is_empty() || !rest.as_bytes()[0].is_ascii_alphanumeric())
}

fn is_js_boilerplate(stmt: &str) -> bool {
    if matches!(
        stmt,
        "{" | "}" | "};" | "})" | "});" | "browser.close()" | "context.close()" | "page.close()"
    ) {
        return true;
    }
    if is_word_prefix(stmt, "import")
        || is_word_prefix(stmt, "export")
        || stmt.starts_with("async function")
        || stmt.starts_with("function")
        || stmt.starts_with("try")
        || stmt.starts_with("} catch")
        || stmt.starts_with("} finally")
        || stmt.starts_with("}catch")
        || stmt.starts_with("}finally")
        || stmt.starts_with("const browser")
        || stmt.starts_with("const context")
        || stmt.starts_with("const page")
        || stmt.starts_with("describe(")
        || stmt.starts_with("it(")
    {
        return true;
    }
    if (stmt.starts_with("const {") || stmt.starts_with("let {")) && stmt.contains("require(") {
        return true;
    }
    if let Some(rest) = stmt.strip_prefix("test.") {
        for hook in [
            "describe",
            "beforeEach",
            "afterEach",
            "beforeAll",
            "afterAll",
            "use",
        ] {
            if let Some(after) = rest.strip_prefix(hook)
                && after.trim_start().starts_with('(')
            {
                return true;
            }
        }
    }
    false
}

fn extract_test_title(clean: &str) -> Option<String> {
    let rest = clean
        .strip_prefix("test.only(")
        .or_else(|| clean.strip_prefix("test.skip("))
        .or_else(|| clean.strip_prefix("test("))
        .or_else(|| clean.strip_prefix("it("))?;
    let trimmed = rest.trim_start();
    let quote_char = ['\'', '"', '`']
        .into_iter()
        .find(|&q| trimmed.starts_with(q))?;
    let after_open = trimmed.strip_prefix(quote_char)?;
    let mut escaped = false;
    let mut end = None;
    for (idx, ch) in after_open.char_indices() {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == quote_char {
            end = Some(idx);
            break;
        }
    }
    let end = end?;
    parse_string_literal(trimmed.get(..end + 2)?)
}

fn parse_var_binding(clean: &str) -> Option<(&str, &str)> {
    let rest = clean
        .strip_prefix("const ")
        .or_else(|| clean.strip_prefix("let "))
        .or_else(|| clean.strip_prefix("var "))?
        .trim_start();
    let eq = rest.find('=')?;
    let name = rest[..eq].trim();
    if !is_js_ident(name) {
        return None;
    }
    let rhs = rest[eq + 1..].trim();
    if rhs.starts_with('=') {
        return None;
    }
    Some((name, rhs))
}

fn handle_page_method(
    method: &str,
    args: &[String],
    line: usize,
    steps: &mut Vec<Step>,
    warnings: &mut Vec<String>,
) {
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
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "page.click expected a selector string",
                );
            }
        }
        "dblclick" => {
            if let Some(sel) = a0 {
                steps.push(make_target_step(StepType::DoubleClick, &sel));
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "page.dblclick expected a selector string",
                );
            }
        }
        "hover" => {
            if let Some(sel) = a0 {
                steps.push(make_target_step(StepType::Hover, &sel));
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "page.hover expected a selector string",
                );
            }
        }
        "fill" | "type" => {
            if let (Some(sel), Some(val)) = (a0, a1) {
                let mut s = make_target_step(StepType::Change, &sel);
                s.value = Some(val);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    &format!("page.{method} expected (selector, text)"),
                );
            }
        }
        "press" => {
            let key = a1.as_deref().and_then(normalize_key_name);
            if let (Some(sel), Some(k)) = (a0, key) {
                let mut s = make_target_step(StepType::KeyPress, &sel);
                s.key = Some(k);
                steps.push(s);
            } else {
                record_unsupported(steps, warnings, line, "page.press expected (selector, key)");
            }
        }
        "check" => {
            if let Some(sel) = a0 {
                steps.push(make_target_step(StepType::Check, &sel));
            } else {
                record_unsupported(steps, warnings, line, "page.check expected a selector");
            }
        }
        "uncheck" => {
            if let Some(sel) = a0 {
                steps.push(make_target_step(StepType::Uncheck, &sel));
            } else {
                record_unsupported(steps, warnings, line, "page.uncheck expected a selector");
            }
        }
        "selectOption" => {
            let choice = args.get(1).and_then(|a| parse_select_value(a));
            if let (Some(sel), Some(sel_val)) = (a0, choice) {
                let mut s = make_target_step(StepType::Select, &sel);
                apply_select_choice(&mut s, sel_val);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "page.selectOption expected (selector, option)",
                );
            }
        }
        "waitForSelector" => {
            if let Some(sel) = a0 {
                match parse_wait_for_state(args.get(1).map(String::as_str)) {
                    WaitForState::Visible => {
                        let mut s = make_target_step(StepType::WaitFor, &sel);
                        s.visible = Some(true);
                        steps.push(s);
                    }
                    WaitForState::Attached => {
                        let mut s = make_target_step(StepType::WaitFor, &sel);
                        s.visible = Some(false);
                        steps.push(s);
                    }
                    WaitForState::Unsupported(reason) => record_unsupported(
                        steps,
                        warnings,
                        line,
                        &format!("unsupported page.waitForSelector {reason}"),
                    ),
                }
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "page.waitForSelector expected a selector",
                );
            }
        }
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
        "waitForLoadState" | "waitForNavigation" => steps.push(Step::new(StepType::WaitForLoad)),
        "setViewportSize" => {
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
                    "page.setViewportSize expected { width, height }",
                );
            }
        }
        "screenshot" => {
            let mut s = Step::new(StepType::Screenshot);
            s.value = Some(parse_screenshot_path(args));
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
        _ => record_unsupported(steps, warnings, line, &format!("unsupported page.{method}")),
    }
}

/// Parses a Playwright JS/TS test script into a [`ParsedScript`].
#[must_use]
pub fn parse_playwright(source: &str) -> ParsedScript {
    let mut steps = Vec::new();
    let mut warnings = Vec::new();
    let mut vars = BTreeMap::new();
    let mut title = String::from("playwright_test");

    for st in split_statements(source, StatementStyle::Js) {
        let clean = st.text.trim_end_matches(';').trim();
        if clean.is_empty() {
            continue;
        }
        if let Some(parsed_title) = extract_test_title(clean) {
            if !parsed_title.is_empty() && title == "playwright_test" {
                title = parsed_title;
            }
            continue;
        }
        if let Some((var_name, rhs)) = parse_var_binding(clean)
            && let Some(resolved) = parse_locator_expr(rhs, &vars)
        {
            vars.insert(var_name.to_owned(), resolved);
            continue;
        }

        let stmt = strip_leading_await(clean);
        if is_js_boilerplate(stmt) {
            continue;
        }
        if handle_expect(stmt, st.line, &vars, &mut steps, &mut warnings) {
            continue;
        }

        let Some(last_dot) = find_last_top_level_dot(stmt) else {
            record_unsupported(
                &mut steps,
                &mut warnings,
                st.line,
                &format!("unrecognized statement {stmt}"),
            );
            continue;
        };

        let receiver = stmt[..last_dot].trim();
        let tail = stmt[last_dot + 1..].trim();
        let call_open = tail.find('(');
        let call_close = call_open.and_then(|open| find_matching_paren(tail, open));
        let (Some(open), Some(close)) = (call_open, call_close) else {
            record_unsupported(
                &mut steps,
                &mut warnings,
                st.line,
                &format!("unrecognized statement {stmt}"),
            );
            continue;
        };
        if close != tail.len() - 1 {
            record_unsupported(
                &mut steps,
                &mut warnings,
                st.line,
                &format!("unrecognized statement {stmt}"),
            );
            continue;
        }

        let method = tail[..open].trim();
        let args = split_top_level_args(&tail[open + 1..close]);

        if receiver == "page.keyboard" && (method == "press" || method == "type") {
            let val = args.first().and_then(|a| parse_string_literal(a));
            let key = val.as_deref().and_then(normalize_key_name);
            if method == "press"
                && let Some(k) = key
            {
                let mut s = Step::new(StepType::KeyPress);
                s.key = Some(k);
                steps.push(s);
            } else {
                record_unsupported(
                    &mut steps,
                    &mut warnings,
                    st.line,
                    &format!("unsupported keyboard.{method}"),
                );
            }
            continue;
        }

        if receiver == "page" {
            handle_page_method(method, &args, st.line, &mut steps, &mut warnings);
            continue;
        }

        if handle_locator_action(
            receiver,
            method,
            &args,
            st.line,
            &vars,
            &mut steps,
            &mut warnings,
        ) {
            continue;
        }

        record_unsupported(
            &mut steps,
            &mut warnings,
            st.line,
            &format!("unrecognized call {stmt}"),
        );
    }

    ParsedScript {
        title,
        steps,
        warnings,
    }
}
