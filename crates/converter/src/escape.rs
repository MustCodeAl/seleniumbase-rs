//! Escaping helpers for CSS identifiers, CSS attribute strings, and XPath 1.0 literals.

use std::fmt::Write as _;

/// XPath `normalize-space`: collapses runs of ASCII space, tab, CR, and LF to a single
/// space and trims leading/trailing ASCII whitespace (preserving non-breaking spaces).
#[must_use]
pub fn normalize_space(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_space = false;
    for ch in text.chars() {
        if matches!(ch, ' ' | '\t' | '\r' | '\n') {
            if !out.is_empty() {
                in_space = true;
            }
        } else {
            if in_space {
                out.push(' ');
                in_space = false;
            }
            out.push(ch);
        }
    }
    out
}

/// Serializes `value` as a CSS identifier (CSSOM `CSS.escape`).
#[must_use]
pub fn css_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    let first = chars.peek().copied();
    let total_chars = value.chars().count();

    for (idx, ch) in value.chars().enumerate() {
        let code = u32::from(ch);
        if code == 0 {
            out.push('\u{fffd}');
        } else if (1..=0x1f).contains(&code)
            || code == 0x7f
            || (idx == 0 && ch.is_ascii_digit())
            || (idx == 1 && ch.is_ascii_digit() && first == Some('-'))
        {
            let _ = write!(out, "\\{code:x} ");
        } else if idx == 0 && total_chars == 1 && ch == '-' {
            out.push_str("\\-");
        } else if code >= 0x80 || ch == '-' || ch == '_' || ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else {
            out.push('\\');
            out.push(ch);
        }
    }
    out
}

/// Formats `value` as a double-quoted CSS string literal for `[attr="value"]`.
#[must_use]
pub fn css_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\a "),
            '\r' => out.push_str("\\d "),
            '\x0c' => out.push_str("\\c "),
            '\0' => out.push('\u{fffd}'),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Formats `value` as an XPath 1.0 string literal.
///
/// XPath 1.0 has no escape sequences, so strings containing both `"` and `'`
/// are split into a `concat(...)` expression.
#[must_use]
pub fn xpath_literal(value: &str) -> String {
    if !value.contains('"') {
        return format!("\"{value}\"");
    }
    if !value.contains('\'') {
        return format!("'{value}'");
    }
    let mut pieces = Vec::new();
    let mut rest = value;
    while !rest.is_empty() {
        if let Some(at) = rest.find('"') {
            if at > 0 {
                pieces.push(format!("\"{}\"", &rest[..at]));
            }
            pieces.push(String::from("'\"'"));
            rest = &rest[at + 1..];
        } else {
            pieces.push(format!("\"{rest}\""));
            break;
        }
    }
    format!("concat({})", pieces.join(", "))
}
