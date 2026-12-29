//! Playwright locator resolution, `selectOption`, and `expect(...)` handlers.

use std::collections::BTreeMap;

use crate::escape::css_string;
use crate::parsers::common::{
    find_matching_paren, make_target_step, normalize_key_name, parse_number_literal,
    parse_object_literal, parse_string_literal, record_unsupported, split_top_level_args,
    strip_leading_await,
};
use crate::parsers::selectors::{MatchMode, label_selector, role_selector, text_selector};
use crate::steps::{Step, StepType};

pub(crate) fn is_js_ident(s: &str) -> bool {
    let mut bytes = s.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_' || first == b'$')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
}

fn strip_locator_chain(mut expr: &str) -> &str {
    loop {
        expr = expr.trim();
        if let Some(base) = expr
            .strip_suffix(".first()")
            .or_else(|| expr.strip_suffix(".last()"))
        {
            expr = base;
            continue;
        }
        if let Some(without_close) = expr.strip_suffix(')')
            && let Some(pos) = without_close.rfind(".nth(")
            && !without_close[pos + 5..].contains(')')
            && !without_close[pos + 5..].contains('(')
        {
            expr = &without_close[..pos];
            continue;
        }
        return expr;
    }
}

pub(crate) enum WaitForState {
    Visible,
    Attached,
    Unsupported(String),
}

pub(crate) fn parse_wait_for_state(opts_arg: Option<&str>) -> WaitForState {
    let Some(opts) = opts_arg.and_then(parse_object_literal) else {
        return WaitForState::Visible;
    };
    let Some(raw) = opts.get("state") else {
        return WaitForState::Visible;
    };
    match parse_string_literal(raw).as_deref() {
        Some("visible") => WaitForState::Visible,
        Some("attached") => WaitForState::Attached,
        Some(other) => WaitForState::Unsupported(format!("state \"{other}\"")),
        None => WaitForState::Unsupported(format!("state {raw}")),
    }
}

pub(crate) fn parse_locator_expr(expr: &str, vars: &BTreeMap<String, String>) -> Option<String> {
    let trimmed = strip_leading_await(expr);
    if let Some(bound) = vars.get(trimmed) {
        return Some(bound.clone());
    }
    let base = strip_locator_chain(trimmed);
    let call_start = base.find('(')?;
    let close_idx = find_matching_paren(base, call_start)?;
    if close_idx != base.len() - 1 {
        return None;
    }
    let callee = base[..call_start].trim();
    let args = split_top_level_args(&base[call_start + 1..close_idx]);
    let first_str = args.first().and_then(|a| parse_string_literal(a));
    let opts = args.get(1).and_then(|a| parse_object_literal(a));
    let mode = if opts
        .as_ref()
        .and_then(|o| o.get("exact"))
        .map(String::as_str)
        == Some("true")
    {
        MatchMode::Exact
    } else {
        MatchMode::Contains
    };

    match callee {
        "page.locator" => first_str,
        "page.getByRole" => {
            let role = first_str?;
            let name = opts
                .as_ref()
                .and_then(|o| o.get("name"))
                .and_then(|v| parse_string_literal(v));
            Some(role_selector(&role, name.as_deref(), mode))
        }
        "page.getByText" => first_str.map(|t| text_selector(&t, mode)),
        "page.getByLabel" => first_str.map(|l| label_selector(&l, mode)),
        "page.getByPlaceholder" => first_str.map(|p| format!("[placeholder={}]", css_string(&p))),
        "page.getByTestId" => first_str.map(|id| format!("[data-testid={}]", css_string(&id))),
        _ => None,
    }
}

pub(crate) enum SelectChoice {
    Text(String),
    Value(String),
    Index(f64),
}

pub(crate) fn parse_select_value(arg: &str) -> Option<SelectChoice> {
    if let Some(val) = parse_string_literal(arg) {
        return Some(SelectChoice::Value(val));
    }
    let obj = parse_object_literal(arg)?;
    if let Some(raw_label) = obj.get("label")
        && let Some(label) = parse_string_literal(raw_label)
    {
        return Some(SelectChoice::Text(label));
    }
    if let Some(raw_val) = obj.get("value")
        && let Some(val) = parse_string_literal(raw_val)
    {
        return Some(SelectChoice::Value(val));
    }
    if let Some(raw_idx) = obj.get("index")
        && let Some(idx) = parse_number_literal(raw_idx)
        && idx >= 0.0
    {
        return Some(SelectChoice::Index(idx.trunc()));
    }
    None
}

pub(crate) fn apply_select_choice(step: &mut Step, choice: SelectChoice) {
    match choice {
        SelectChoice::Text(text) => step.text = Some(text),
        SelectChoice::Value(val) => step.value = Some(val),
        SelectChoice::Index(idx) => step.index = Some(idx),
    }
}

pub(crate) fn handle_expect(
    stmt: &str,
    line: usize,
    vars: &BTreeMap<String, String>,
    steps: &mut Vec<Step>,
    warnings: &mut Vec<String>,
) -> bool {
    if !stmt.starts_with("expect(") {
        return false;
    }
    let Some(close_expect) = find_matching_paren(stmt, "expect".len()) else {
        return false;
    };
    let subject = stmt["expect(".len()..close_expect].trim();
    let rest = stmt[close_expect + 1..].trim();
    let Some(after_dot) = rest.strip_prefix('.') else {
        record_unsupported(
            steps,
            warnings,
            line,
            &format!("unsupported expectation {stmt}"),
        );
        return true;
    };
    let Some(open) = after_dot.find('(') else {
        record_unsupported(
            steps,
            warnings,
            line,
            &format!("unsupported expectation {stmt}"),
        );
        return true;
    };
    let method = &after_dot[..open];
    if !is_js_ident(method) || !after_dot.ends_with(')') {
        record_unsupported(
            steps,
            warnings,
            line,
            &format!("unsupported expectation {stmt}"),
        );
        return true;
    }

    let args = split_top_level_args(&after_dot[open + 1..after_dot.len() - 1]);
    let arg0 = args.first().and_then(|a| parse_string_literal(a));

    if subject == "page" {
        match (method, arg0) {
            ("toHaveURL", Some(url)) => {
                let mut s = Step::new(StepType::AssertUrl);
                s.url = Some(url);
                steps.push(s);
            }
            ("toHaveTitle", Some(title)) => {
                let mut s = Step::new(StepType::AssertTitle);
                s.text = Some(title);
                steps.push(s);
            }
            _ => record_unsupported(
                steps,
                warnings,
                line,
                &format!("unsupported page expectation {method}"),
            ),
        }
        return true;
    }

    let Some(selector) = parse_locator_expr(subject, vars) else {
        record_unsupported(
            steps,
            warnings,
            line,
            &format!("cannot resolve locator in expect({subject})"),
        );
        return true;
    };

    match method {
        "toContainText" => {
            if let Some(text) = arg0 {
                let mut s = make_target_step(StepType::AssertText, &selector);
                s.text = Some(text);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "toContainText expected a string literal",
                );
            }
        }
        "toHaveText" => {
            if let Some(text) = arg0 {
                let mut s = make_target_step(StepType::AssertExactText, &selector);
                s.text = Some(text);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "toHaveText expected a string literal",
                );
            }
        }
        "toBeVisible" => steps.push(make_target_step(StepType::AssertElement, &selector)),
        _ => record_unsupported(
            steps,
            warnings,
            line,
            &format!("unsupported locator expectation {method}"),
        ),
    }
    true
}

pub(crate) fn handle_locator_action(
    receiver: &str,
    method: &str,
    args: &[String],
    line: usize,
    vars: &BTreeMap<String, String>,
    steps: &mut Vec<Step>,
    warnings: &mut Vec<String>,
) -> bool {
    let Some(selector) = parse_locator_expr(receiver, vars) else {
        return false;
    };
    let arg0 = args.first().and_then(|a| parse_string_literal(a));

    match method {
        "click" => steps.push(make_target_step(StepType::Click, &selector)),
        "dblclick" => steps.push(make_target_step(StepType::DoubleClick, &selector)),
        "hover" => steps.push(make_target_step(StepType::Hover, &selector)),
        "fill" | "type" => {
            if let Some(val) = arg0 {
                let mut s = make_target_step(StepType::Change, &selector);
                s.value = Some(val);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    &format!("{method} expected a string value"),
                );
            }
        }
        "press" => {
            if let Some(key) = arg0.as_deref().and_then(normalize_key_name) {
                let mut s = make_target_step(StepType::KeyPress, &selector);
                s.key = Some(key);
                steps.push(s);
            } else {
                let raw = args.first().map_or("", String::as_str);
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    &format!("unsupported key in press({raw})"),
                );
            }
        }
        "check" => steps.push(make_target_step(StepType::Check, &selector)),
        "uncheck" => steps.push(make_target_step(StepType::Uncheck, &selector)),
        "selectOption" => {
            if let Some(choice) = args.first().and_then(|a| parse_select_value(a)) {
                let mut s = make_target_step(StepType::Select, &selector);
                apply_select_choice(&mut s, choice);
                steps.push(s);
            } else {
                record_unsupported(
                    steps,
                    warnings,
                    line,
                    "selectOption expected string or { label | value | index }",
                );
            }
        }
        "waitFor" => match parse_wait_for_state(args.first().map(String::as_str)) {
            WaitForState::Visible => {
                let mut s = make_target_step(StepType::WaitFor, &selector);
                s.visible = Some(true);
                steps.push(s);
            }
            WaitForState::Attached => {
                let mut s = make_target_step(StepType::WaitFor, &selector);
                s.visible = Some(false);
                steps.push(s);
            }
            WaitForState::Unsupported(reason) => record_unsupported(
                steps,
                warnings,
                line,
                &format!("unsupported waitFor {reason}"),
            ),
        },
        "scrollIntoViewIfNeeded" => {
            steps.push(make_target_step(StepType::ScrollIntoView, &selector))
        }
        _ => record_unsupported(
            steps,
            warnings,
            line,
            &format!("unsupported locator action {method}"),
        ),
    }
    true
}
