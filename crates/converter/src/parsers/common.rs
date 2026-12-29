//! Shared lexical and argument-parsing helpers for the test script parsers.

use std::collections::BTreeMap;

use crate::codegen::common::is_cdp_key;
use crate::steps::{Step, StepType, target_of};

pub use super::statements::{SourceStatement, StatementStyle, split_statements};

fn key_alias(lower: &str) -> Option<&'static str> {
    match lower {
        "enter" | "return" => Some("Enter"),
        "tab" => Some("Tab"),
        "esc" | "escape" => Some("Escape"),
        "backspace" => Some("Backspace"),
        "delete" | "del" => Some("Delete"),
        "up" | "arrowup" => Some("ArrowUp"),
        "down" | "arrowdown" => Some("ArrowDown"),
        "left" | "arrowleft" => Some("ArrowLeft"),
        "right" | "arrowright" => Some("ArrowRight"),
        "home" => Some("Home"),
        "end" => Some("End"),
        "pageup" | "page_up" => Some("PageUp"),
        "pagedown" | "page_down" => Some("PageDown"),
        _ => None,
    }
}

/// Normalizes a key name (e.g. `Keys.ENTER`, `${KEY_ENTER}`, `"Enter"`, `"\n"`) into a step key.
#[must_use]
pub fn normalize_key_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if raw == "\n" || trimmed == "\\n" {
        return Some(String::from("Enter"));
    }
    if raw == "\t" || trimmed == "\\t" {
        return Some(String::from("Tab"));
    }
    if let Some(prefix) = trimmed.get(..6)
        && prefix.eq_ignore_ascii_case("${KEY_")
        && let Some(inner) = trimmed.get(6..).and_then(|s| s.strip_suffix('}'))
        && !inner.is_empty()
        && inner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && let Some(mapped) = key_alias(&inner.to_ascii_lowercase())
    {
        return Some(mapped.to_owned());
    }
    if let Some(prefix) = trimmed.get(..5)
        && prefix.eq_ignore_ascii_case("Keys.")
        && let Some(inner) = trimmed.get(5..)
        && !inner.is_empty()
        && inner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && let Some(mapped) = key_alias(&inner.to_ascii_lowercase())
    {
        return Some(mapped.to_owned());
    }
    if is_cdp_key(trimmed) {
        return Some(trimmed.to_owned());
    }
    if let Some(mapped) = key_alias(&trimmed.to_ascii_lowercase()) {
        return Some(mapped.to_owned());
    }
    if trimmed.chars().count() == 1 {
        return Some(trimmed.to_owned());
    }
    None
}

fn has_unescaped_delim(inner: &str, delim: &[u8]) -> bool {
    let bytes = inner.as_bytes();
    let mut escaped = false;
    for (idx, &b) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
        } else if b == b'\\' {
            escaped = true;
        } else if bytes[idx..].starts_with(delim) {
            return true;
        }
    }
    escaped
}

/// Unquotes a JS/TS/Python string literal (`'...'`, `"..."`, `` `...` ``, `r"..."`, triple quotes).
#[must_use]
pub fn parse_string_literal(raw: &str) -> Option<String> {
    let mut s = raw.trim();
    let mut is_raw = false;

    let prefix_len = s
        .bytes()
        .take(2)
        .take_while(|b| matches!(b.to_ascii_lowercase(), b'r' | b'f' | b'u' | b'b'))
        .count();
    if prefix_len > 0 {
        let rest = &s[prefix_len..];
        if rest.starts_with("\"\"\"")
            || rest.starts_with("'''")
            || rest.starts_with('"')
            || rest.starts_with('\'')
        {
            let prefix = &s[..prefix_len];
            if prefix.bytes().any(|b| b.eq_ignore_ascii_case(&b'f')) && s.contains('{') {
                return None;
            }
            if prefix.bytes().any(|b| b.eq_ignore_ascii_case(&b'r')) {
                is_raw = true;
            }
            s = rest;
        }
    }

    for triple in ["\"\"\"", "'''"] {
        if let Some(inner) = s.strip_prefix(triple).and_then(|r| r.strip_suffix(triple)) {
            return (!has_unescaped_delim(inner, triple.as_bytes())).then(|| inner.to_owned());
        }
    }

    let (quote_ch, delim, rest) = if let Some(r) = s.strip_prefix('"') {
        ('"', b"\"", r)
    } else if let Some(r) = s.strip_prefix('\'') {
        ('\'', b"'", r)
    } else {
        ('`', b"`", s.strip_prefix('`')?)
    };
    let inner = rest.strip_suffix(quote_ch)?;
    if (quote_ch == '`' && inner.contains("${")) || has_unescaped_delim(inner, delim) {
        return None;
    }
    if is_raw {
        return Some(inner.to_owned());
    }

    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let next = chars.next()?;
        match next {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '\\' => out.push('\\'),
            '\'' => out.push('\''),
            '"' => out.push('"'),
            '`' => out.push('`'),
            other => out.push(other),
        }
    }
    Some(out)
}

/// Parses a plain decimal number literal (`-?\d+(?:\.\d+)?`).
#[must_use]
pub fn parse_number_literal(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    let rest = trimmed.strip_prefix('-').unwrap_or(trimmed);
    if rest.is_empty() {
        return None;
    }
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    if int_part.is_empty() || !int_part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if let Some(frac) = frac_part
        && (frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let val = trimmed.parse::<f64>().ok()?;
    val.is_finite().then_some(val)
}

/// Splits comma-separated call arguments at top level, respecting quotes and nested brackets.
#[must_use]
pub fn split_top_level_args(text: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut depth_paren: usize = 0;
    let mut depth_bracket: usize = 0;
    let mut depth_brace: usize = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for ch in text.chars() {
        if let Some(q) = quote {
            current.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        if matches!(ch, '\'' | '"' | '`') {
            quote = Some(ch);
            current.push(ch);
            continue;
        }
        match ch {
            '(' => depth_paren += 1,
            ')' => depth_paren = depth_paren.saturating_sub(1),
            '[' => depth_bracket += 1,
            ']' => depth_bracket = depth_bracket.saturating_sub(1),
            '{' => depth_brace += 1,
            '}' => depth_brace = depth_brace.saturating_sub(1),
            ',' if depth_paren == 0 && depth_bracket == 0 && depth_brace == 0 => {
                let piece = current.trim();
                if !piece.is_empty() {
                    args.push(piece.to_owned());
                }
                current.clear();
                continue;
            }
            _ => {}
        }
        current.push(ch);
    }
    let piece = current.trim();
    if !piece.is_empty() {
        args.push(piece.to_owned());
    }
    args
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScanMode {
    First,
    Last,
}

fn scan_top_level_char(text: &str, target: char, mode: ScanMode) -> Option<usize> {
    let mut depth_paren: usize = 0;
    let mut depth_bracket: usize = 0;
    let mut depth_brace: usize = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut found = None;

    for (idx, ch) in text.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        if matches!(ch, '\'' | '"' | '`') {
            quote = Some(ch);
            continue;
        }
        match ch {
            '(' => depth_paren += 1,
            ')' => depth_paren = depth_paren.saturating_sub(1),
            '[' => depth_bracket += 1,
            ']' => depth_bracket = depth_bracket.saturating_sub(1),
            '{' => depth_brace += 1,
            '}' => depth_brace = depth_brace.saturating_sub(1),
            c if c == target && depth_paren == 0 && depth_bracket == 0 && depth_brace == 0 => {
                if mode == ScanMode::First {
                    return Some(idx);
                }
                found = Some(idx);
            }
            _ => {}
        }
    }
    found
}

/// Finds the first top-level occurrence of `target` outside quotes and nested brackets.
#[must_use]
pub fn find_top_level_char(text: &str, target: char) -> Option<usize> {
    scan_top_level_char(text, target, ScanMode::First)
}

/// Finds the last top-level `.` outside quotes and nested brackets.
#[must_use]
pub fn find_last_top_level_dot(text: &str) -> Option<usize> {
    scan_top_level_char(text, '.', ScanMode::Last)
}

/// Finds the closing `)` matching the `(` at byte offset `open_index`.
#[must_use]
pub fn find_matching_paren(text: &str, open_index: usize) -> Option<usize> {
    let mut depth: usize = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for (rel, ch) in text.get(open_index..)?.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        if matches!(ch, '\'' | '"' | '`') {
            quote = Some(ch);
            continue;
        }
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(open_index + rel);
            }
        }
    }
    None
}

/// Parses a shallow JS `{ key: value, ... }` object literal into raw value tokens.
#[must_use]
pub fn parse_object_literal(raw: &str) -> Option<BTreeMap<String, String>> {
    let trimmed = raw.trim();
    let inner = trimmed.strip_prefix('{')?.strip_suffix('}')?.trim();
    let mut result = BTreeMap::new();
    if inner.is_empty() {
        return Some(result);
    }
    for pair in split_top_level_args(inner) {
        let Some(colon) = find_top_level_char(&pair, ':') else {
            continue;
        };
        let raw_key = pair[..colon].trim();
        let key = parse_string_literal(raw_key).unwrap_or_else(|| raw_key.to_owned());
        let val = pair[colon + 1..].trim().to_owned();
        if !key.is_empty() {
            result.insert(key, val);
        }
    }
    Some(result)
}

/// Returns whether `name` is a plain ASCII identifier (`[A-Za-z_][A-Za-z0-9_]*`).
pub(crate) fn is_ident(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Splits Python call arguments into positional arguments and `kw=val` entries.
#[must_use]
pub fn split_python_args(args_text: &str) -> (Vec<String>, BTreeMap<String, String>) {
    let mut positional = Vec::new();
    let mut kwargs = BTreeMap::new();
    for part in split_top_level_args(args_text) {
        if let Some(eq) = find_top_level_char(&part, '=')
            && eq > 0
        {
            let bytes = part.as_bytes();
            let prev = bytes.get(eq - 1).copied();
            let next = bytes.get(eq + 1).copied();
            if prev != Some(b'!') && prev != Some(b'=') && next != Some(b'=') {
                let key = part[..eq].trim();
                let val = part[eq + 1..].trim();
                if is_ident(key) {
                    kwargs.insert(key.to_owned(), val.to_owned());
                    continue;
                }
            }
        }
        positional.push(part);
    }
    (positional, kwargs)
}

/// Records an unsupported source line as both a warning and an `unsupported` step.
pub fn record_unsupported(
    steps: &mut Vec<Step>,
    warnings: &mut Vec<String>,
    line: usize,
    reason: &str,
) {
    let msg = format!("Line {line}: {reason}");
    warnings.push(msg.clone());
    let mut step = Step::new(StepType::Unsupported);
    step.description = Some(msg);
    steps.push(step);
}

/// Builds a [`Step`] targeting `selector`.
#[must_use]
pub fn make_target_step(step_type: StepType, selector: &str) -> Step {
    let mut step = Step::new(step_type);
    step.target = Some(target_of(selector));
    step
}

/// Extracts the output path from Playwright/Puppeteer `page.screenshot(...)` arguments.
#[must_use]
pub fn parse_screenshot_path(args: &[String]) -> String {
    let Some(first) = args.first() else {
        return String::from("screenshot.png");
    };
    if let Some(direct) = parse_string_literal(first) {
        return direct;
    }
    if let Some(opts) = parse_object_literal(first)
        && let Some(raw_path) = opts.get("path")
        && let Some(path) = parse_string_literal(raw_path)
    {
        return path;
    }
    String::from("screenshot.png")
}

/// Strips a leading `await` keyword followed by whitespace.
#[must_use]
pub fn strip_leading_await(text: &str) -> &str {
    let trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix("await")
        && rest.starts_with(|c: char| c.is_whitespace())
    {
        return rest.trim();
    }
    trimmed
}
