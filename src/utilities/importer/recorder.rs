//! The Chrome DevTools Recorder's JSON export, the format `@puppeteer/replay`
//! runs: a title and a list of steps (`navigate`, `click`, `change`, ...),
//! each target given as several alternative selectors.
//!
//! The JSON is read with the JavaScript tokenizer and parser (a JSON document
//! is a JavaScript expression), so its strings are decoded the same way and
//! each step keeps its line number for diagnostics.

use std::alloc::Allocator;

use super::emit::{Helper, float, rust_str};
use super::lexer::{Lexed, Tok};
use super::parser::Expr;
use super::selector::{self, Step};
use super::translate::Translator;

/// The line and byte span of each element of the top-level `"steps"` array.
pub(super) fn step_spans<A: Allocator>(lexed: &Lexed<'_, A>) -> Vec<(usize, usize, usize)> {
    let tokens = &lexed.tokens;
    let mut depth = 0_usize;
    let mut index = 0;
    // Find `"steps": [` at the first level of the document.
    let mut array_start = None;
    while index < tokens.len() {
        match &tokens[index].tok {
            Tok::Punct("{" | "[") => depth += 1,
            Tok::Punct("}" | "]") => depth = depth.saturating_sub(1),
            Tok::Str(key)
                if depth == 1
                    && key == "steps"
                    && matches!(tokens.get(index + 1).map(|t| &t.tok), Some(Tok::Punct(":")))
                    && matches!(tokens.get(index + 2).map(|t| &t.tok), Some(Tok::Punct("["))) =>
            {
                array_start = Some(index + 3);
                break;
            }
            _ => {}
        }
        index += 1;
    }
    let Some(mut index) = array_start else {
        return Vec::new();
    };
    let mut spans = Vec::new();
    while let Some(token) = tokens.get(index) {
        match token.tok {
            Tok::Punct("]") => break,
            Tok::Punct(",") => index += 1,
            _ => {
                let (line, start) = (token.line, token.start);
                // Skip the element: balanced brackets, or one token.
                let mut level = 0_usize;
                let mut end = token.end;
                while let Some(token) = tokens.get(index) {
                    match token.tok {
                        Tok::Punct("{" | "[") => level += 1,
                        Tok::Punct("}" | "]") => level = level.saturating_sub(1),
                        _ => {}
                    }
                    end = token.end;
                    index += 1;
                    if level == 0 {
                        break;
                    }
                }
                spans.push((line, start, end));
            }
        }
    }
    spans
}

fn field<'a>(entries: &'a [(String, Expr)], key: &str) -> Option<&'a Expr> {
    entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn text_field<'a>(entries: &'a [(String, Expr)], key: &str) -> Result<&'a str, String> {
    match field(entries, key) {
        Some(Expr::Str(text)) => Ok(text),
        _ => Err(format!("a step without a text `{key}` is not converted")),
    }
}

fn number_field(entries: &[(String, Expr)], key: &str) -> Option<f64> {
    match field(entries, key) {
        Some(Expr::Num(n)) => Some(*n),
        _ => None,
    }
}

/// The first selector of a step this crate can use: CSS first, then
/// `xpath/`, then `aria/` (a role approximation), then `text/`. Selectors
/// that go through frames or shadow roots (more than one part) and `pierce/`
/// are passed over.
fn choose_selector(entries: &[(String, Expr)]) -> Result<Vec<Step>, String> {
    let Some(Expr::Array(list)) = field(entries, "selectors") else {
        return Err("a step without selectors is not converted".to_owned());
    };
    let mut candidates: Vec<(u8, &str)> = Vec::new();
    for item in list {
        let text = match item {
            Expr::Array(parts) => match parts.as_slice() {
                [Expr::Str(text)] => text.as_str(),
                _ => continue,
            },
            Expr::Str(text) => text.as_str(),
            _ => continue,
        };
        let rank = if text.starts_with("pierce/") {
            continue;
        } else if text.starts_with("xpath/") {
            1
        } else if text.starts_with("aria/") {
            2
        } else if text.starts_with("text/") {
            3
        } else {
            0
        };
        candidates.push((rank, text));
    }
    candidates.sort_by_key(|(rank, _)| *rank);
    for (_, text) in &candidates {
        match selector::puppeteer(text) {
            Ok(steps) => return Ok(steps),
            Err(reason) => {
                tracing::debug!(
                    selector = %text,
                    %reason,
                    "skipping unsupported recorder selector candidate"
                );
            }
        }
    }
    Err("none of the step's selectors is one the importer converts".to_owned())
}

/// Translates the steps of a recording into the current test, and returns
/// the recording's title.
pub(super) fn translate(
    value: &Expr,
    spans: &[(usize, usize, usize)],
    translator: &mut Translator<'_>,
) -> Result<Option<String>, String> {
    let Expr::Object(entries) = value else {
        return Err("the file is not a JSON object".to_owned());
    };
    let title = match field(entries, "title") {
        Some(Expr::Str(title)) => Some(title.clone()),
        _ => None,
    };
    let Some(Expr::Array(steps)) = field(entries, "steps") else {
        return Err("the JSON has no \"steps\" array".to_owned());
    };
    for (index, step) in steps.iter().enumerate() {
        let (line, start, end) = spans.get(index).copied().unwrap_or((1, 0, 0));
        translator.at(line, start, end);
        match step_lines(step, translator) {
            Ok(lines) => {
                for line in lines {
                    translator.push_code(line);
                }
            }
            Err(reason) => translator.todo(&reason),
        }
    }
    Ok(title)
}

#[derive(Clone, Copy)]
enum StepKind {
    SetViewport,
    EmulateNetworkConditions,
    Navigate,
    Click(&'static str),
    Hover,
    Change,
    KeyDown,
    NoOp,
    Scroll,
    WaitForElement,
    WaitForExpression,
}

const STEP_TABLE: &[(&str, StepKind)] = &[
    ("setViewport", StepKind::SetViewport),
    (
        "emulateNetworkConditions",
        StepKind::EmulateNetworkConditions,
    ),
    ("navigate", StepKind::Navigate),
    ("click", StepKind::Click("click")),
    ("doubleClick", StepKind::Click("doubleClick")),
    ("hover", StepKind::Hover),
    ("change", StepKind::Change),
    ("keyDown", StepKind::KeyDown),
    // The key was pressed and released on `keyDown`.
    ("keyUp", StepKind::NoOp),
    ("close", StepKind::NoOp),
    ("scroll", StepKind::Scroll),
    ("waitForElement", StepKind::WaitForElement),
    ("waitForExpression", StepKind::WaitForExpression),
];

const CLICK_METHODS: &[(&str, Option<&str>, &str)] = &[
    ("click", None, "click"),
    ("click", Some("primary"), "click"),
    ("click", Some("secondary"), "right_click"),
    ("doubleClick", None, "double_click"),
    ("doubleClick", Some("primary"), "double_click"),
];

fn validate_step_context(entries: &[(String, Expr)]) -> Result<&str, String> {
    let kind = text_field(entries, "type")?;
    if let Some(target) = field(entries, "target")
        && !matches!(target, Expr::Str(t) if t == "main")
    {
        return Err("a step in another tab or window is not converted".to_owned());
    }
    if let Some(Expr::Array(frame)) = field(entries, "frame")
        && !frame.is_empty()
    {
        return Err("a step inside a frame is not converted".to_owned());
    }
    Ok(kind)
}

fn step_locator(
    entries: &[(String, Expr)],
    translator: &mut Translator<'_>,
) -> Result<String, String> {
    let steps = choose_selector(entries)?;
    translator.locator(&steps)
}

fn strip_step_metadata(entries: &[(String, Expr)]) -> Vec<(String, Expr)> {
    entries
        .iter()
        .filter(|(k, _)| !matches!(k.as_str(), "type" | "target" | "frame" | "assertedEvents"))
        .cloned()
        .collect()
}

fn step_viewport(
    entries: &[(String, Expr)],
    translator: &mut Translator<'_>,
) -> Result<Vec<String>, String> {
    translator.recorder_viewport(&strip_step_metadata(entries))
}

fn step_emulate_network_conditions(
    entries: &[(String, Expr)],
    translator: &mut Translator<'_>,
) -> Result<Vec<String>, String> {
    translator.recorder_network_throttle(&strip_step_metadata(entries))
}

fn step_click(
    kind: &str,
    entries: &[(String, Expr)],
    translator: &mut Translator<'_>,
) -> Result<Vec<String>, String> {
    let target = step_locator(entries, translator)?;
    let button = match field(entries, "button") {
        None => None,
        Some(Expr::Str(b)) => Some(b.as_str()),
        Some(_) => return Err("this kind of click is not converted".to_owned()),
    };
    let method = CLICK_METHODS
        .iter()
        .find_map(|&(k, b, m)| (k == kind && b == button).then_some(m))
        .ok_or_else(|| "this kind of click is not converted".to_owned())?;
    Ok(vec![format!("{target}.{method}().await?;")])
}

fn step_hover(
    entries: &[(String, Expr)],
    translator: &mut Translator<'_>,
) -> Result<Vec<String>, String> {
    Ok(vec![format!(
        "{}.hover().await?;",
        step_locator(entries, translator)?
    )])
}

fn step_change(
    entries: &[(String, Expr)],
    translator: &mut Translator<'_>,
) -> Result<Vec<String>, String> {
    let value = text_field(entries, "value")?;
    let target = step_locator(entries, translator)?;
    translator.need_helper(Helper::Change);
    Ok(vec![format!(
        "support::change(&{target}, {}).await?;",
        rust_str(value)
    )])
}

fn step_key_down(
    entries: &[(String, Expr)],
    translator: &mut Translator<'_>,
) -> Result<Vec<String>, String> {
    Ok(vec![translator.key(text_field(entries, "key")?)?])
}

fn step_scroll(
    entries: &[(String, Expr)],
    translator: &mut Translator<'_>,
) -> Result<Vec<String>, String> {
    if field(entries, "selectors").is_some() {
        return Ok(vec![format!(
            "{}.scroll_into_view().await?;",
            step_locator(entries, translator)?
        )]);
    }
    let y = number_field(entries, "y").unwrap_or(0.0);
    let y = float(y).ok_or("a scroll offset that is not a number")?;
    translator.need_sb_cdp("Scroll");
    Ok(vec![format!("page.scroll(Scroll::To({y})).await?;")])
}

fn step_wait_for_element(
    entries: &[(String, Expr)],
    translator: &mut Translator<'_>,
) -> Result<Vec<String>, String> {
    let count = number_field(entries, "count").unwrap_or(1.0);
    let operator = match field(entries, "operator") {
        Some(Expr::Str(op)) => op.as_str(),
        _ => ">=",
    };
    if !(count == 1.0 && operator == ">=") {
        return Err("waiting for a count of elements is not converted".to_owned());
    }
    let visible = !matches!(field(entries, "visible"), Some(Expr::Bool(false)));
    let state = if visible { "Visible" } else { "Present" };
    let target = step_locator(entries, translator)?;
    translator.need_sb_cdp("State");
    Ok(vec![format!("{target}.wait_for(State::{state}).await?;")])
}

fn step_wait_for_expression(entries: &[(String, Expr)]) -> Result<Vec<String>, String> {
    let expression = text_field(entries, "expression")?;
    Ok(vec![format!(
        "page.wait_for_function({}).await?;",
        rust_str(expression)
    )])
}

fn has_navigation_event(entries: &[(String, Expr)]) -> bool {
    let Some(Expr::Array(events)) = field(entries, "assertedEvents") else {
        return false;
    };
    events.iter().any(|event| match event {
        Expr::Object(event) => {
            matches!(field(event, "type"), Some(Expr::Str(t)) if t == "navigation")
        }
        _ => false,
    })
}

fn step_lines(step: &Expr, translator: &mut Translator<'_>) -> Result<Vec<String>, String> {
    let Expr::Object(entries) = step else {
        return Err("a step that is not an object is not converted".to_owned());
    };
    let kind = validate_step_context(entries)?;
    let step_kind = STEP_TABLE
        .iter()
        .find_map(|&(step_type, step_kind)| (step_type == kind).then_some(step_kind))
        .ok_or_else(|| format!("the Recorder step type {kind:?} is not converted"))?;
    let mut lines = match step_kind {
        StepKind::Navigate => {
            let url = text_field(entries, "url")?;
            return Ok(vec![format!("page.goto({}).await?;", rust_str(url))]);
        }
        StepKind::SetViewport => step_viewport(entries, translator)?,
        StepKind::EmulateNetworkConditions => step_emulate_network_conditions(entries, translator)?,
        StepKind::Click(click_kind) => step_click(click_kind, entries, translator)?,
        StepKind::Hover => step_hover(entries, translator)?,
        StepKind::Change => step_change(entries, translator)?,
        StepKind::KeyDown => step_key_down(entries, translator)?,
        StepKind::NoOp => Vec::new(),
        StepKind::Scroll => step_scroll(entries, translator)?,
        StepKind::WaitForElement => step_wait_for_element(entries, translator)?,
        StepKind::WaitForExpression => step_wait_for_expression(entries)?,
    };
    // A step that was recorded to cause a navigation waits for the new page.
    if has_navigation_event(entries) {
        lines.push("page.wait_for_load().await?;".to_owned());
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::super::{ScriptImportOptions, import_puppeteer};

    fn import_recording(steps: &str) -> super::super::ScriptImport {
        let json = format!("{{\"title\": \"rec\", \"steps\": [{steps}]}}");
        import_puppeteer(&json, &ScriptImportOptions::default()).expect("imports")
    }

    #[test]
    fn recorder_step_table_handles_clicks_navigation_and_waits() {
        let import = import_recording(
            r##"
            {"type": "navigate", "url": "https://x.test/", "assertedEvents": [{"type": "navigation"}]},
            {"type": "click", "button": "secondary", "selectors": [["#ctx"]], "assertedEvents": [{"type": "navigation"}]},
            {"type": "doubleClick", "selectors": [["#dbl"]]},
            {"type": "scroll", "selectors": [["#bot"]]},
            {"type": "scroll", "y": 120},
            {"type": "waitForElement", "selectors": [["#hid"]], "visible": false},
            {"type": "waitForExpression", "expression": "window.ready === true"},
            {"type": "keyUp", "key": "Enter"},
            {"type": "close"}
            "##,
        );
        assert!(import.is_complete(), "{:?}", import.diagnostics);
        assert_eq!(
            import.rust.matches("page.wait_for_load().await?;").count(),
            1,
            "navigate must not emit a duplicate wait_for_load:\n{}",
            import.rust
        );
        for line in [
            "page.goto(\"https://x.test/\").await?;",
            "page.locator(\"#ctx\").right_click().await?;",
            "page.locator(\"#dbl\").double_click().await?;",
            "page.locator(\"#bot\").scroll_into_view().await?;",
            "page.scroll(Scroll::To(120.0)).await?;",
            "page.locator(\"#hid\").wait_for(State::Present).await?;",
            "page.wait_for_function(\"window.ready === true\").await?;",
        ] {
            assert!(
                import.rust.lines().any(|l| l.trim() == line),
                "missing `{line}` in:\n{}",
                import.rust
            );
        }
    }

    #[test]
    fn recorder_step_table_reports_unconverted_variants() {
        let import = import_recording(
            r##"
            {"type": "doubleClick", "button": "secondary", "selectors": [["#dbl"]]},
            {"type": "waitForElement", "selectors": [["#n"]], "count": 2},
            {"type": "click", "target": "popup", "selectors": [["#x"]]},
            {"type": "click", "frame": [0], "selectors": [["#x"]]},
            {"type": "unknownStep"}
            "##,
        );
        assert!(!import.is_complete());
        let messages: Vec<&str> = import
            .diagnostics
            .iter()
            .map(|d| d.message.as_str())
            .collect();
        for expected in [
            "this kind of click is not converted",
            "waiting for a count of elements is not converted",
            "another tab or window",
            "inside a frame",
            "unknownStep",
        ] {
            assert!(
                messages.iter().any(|m| m.contains(expected)),
                "missing `{expected}` in {messages:?}"
            );
        }
    }
}
