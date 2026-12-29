//! Python SeleniumBase (`BaseCase` + `sb.cdp`) script converter.

use crate::ParsedScript;
use crate::parsers::common::{
    StatementStyle, find_matching_paren, is_ident, parse_number_literal, record_unsupported,
    split_python_args, split_statements, strip_leading_await,
};
use crate::parsers::python_sb_methods::{
    convert_assertion_or_browser_method, convert_interaction_method,
};
use crate::steps::{Step, StepType};

fn is_py_boilerplate(clean: &str) -> bool {
    if clean == "pass"
        || (clean.starts_with("from ") && clean.contains(" import"))
        || clean.starts_with("import ")
        || clean.starts_with("class ")
        || clean.starts_with("with SB(")
        || clean.starts_with("if __name__")
        || clean.starts_with("BaseCase.main(")
        || clean.starts_with("super().")
        || clean.starts_with("self.setUp(")
        || clean.starts_with("self.tearDown(")
    {
        return true;
    }
    clean == "return" || clean.starts_with("return ")
}

fn extract_def_name(clean: &str) -> Option<&str> {
    let rest = clean
        .strip_prefix("async def ")
        .or_else(|| clean.strip_prefix("def "))?
        .trim_start();
    let open = rest.find('(')?;
    let name = rest[..open].trim();
    is_ident(name).then_some(name)
}

fn parse_sb_call(stmt: &str) -> Option<(bool, &str, &str)> {
    let rest = stmt
        .strip_prefix("self.")
        .or_else(|| stmt.strip_prefix("sb."))?;
    let (is_cdp, after_receiver) = match rest.strip_prefix("cdp.") {
        Some(r) => (true, r),
        None => (false, rest),
    };
    let open = after_receiver.find('(')?;
    let close = find_matching_paren(after_receiver, open)?;
    if close != after_receiver.len() - 1 {
        return None;
    }
    let method = &after_receiver[..open];
    if !is_ident(method) {
        return None;
    }
    let args = &after_receiver[open + 1..close];
    Some((is_cdp, method, args))
}

/// Parses a Python SeleniumBase (`BaseCase` or `sb.cdp`) test script into a [`ParsedScript`].
#[must_use]
pub fn parse_python_sb(source: &str) -> ParsedScript {
    let mut steps = Vec::new();
    let mut warnings = Vec::new();
    let mut title = String::from("seleniumbase_test");

    for st in split_statements(source, StatementStyle::Python) {
        let clean = st.text.trim();
        if clean.is_empty() {
            continue;
        }
        if let Some(def_name) = extract_def_name(clean) {
            if title == "seleniumbase_test" && def_name != "setUp" && def_name != "tearDown" {
                title = def_name.to_owned();
            }
            continue;
        }
        if is_py_boilerplate(clean) {
            continue;
        }

        let stmt = strip_leading_await(clean);
        if let Some(inner) = stmt
            .strip_prefix("time.sleep(")
            .and_then(|s| s.strip_suffix(')'))
        {
            if let Some(secs) = parse_number_literal(inner)
                && secs >= 0.0
            {
                let mut s = Step::new(StepType::Sleep);
                s.duration_ms = Some((secs * 1000.0).round());
                steps.push(s);
            } else {
                record_unsupported(
                    &mut steps,
                    &mut warnings,
                    st.line,
                    "time.sleep expected a numeric literal",
                );
            }
            continue;
        }

        let Some((is_cdp, method, args_text)) = parse_sb_call(stmt) else {
            record_unsupported(
                &mut steps,
                &mut warnings,
                st.line,
                &format!("unrecognized Python statement {stmt}"),
            );
            continue;
        };

        let (positional, kwargs) = split_python_args(args_text);
        let handled = convert_interaction_method(
            method,
            &positional,
            &kwargs,
            st.line,
            &mut steps,
            &mut warnings,
        ) || convert_assertion_or_browser_method(
            method,
            &positional,
            &kwargs,
            st.line,
            &mut steps,
            &mut warnings,
        );
        if !handled {
            let prefix = if is_cdp { "sb.cdp." } else { "SeleniumBase " };
            record_unsupported(
                &mut steps,
                &mut warnings,
                st.line,
                &format!("unsupported {prefix}method {method}"),
            );
        }
    }

    ParsedScript {
        title,
        steps,
        warnings,
    }
}
