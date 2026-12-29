//! Safe Rust source formatting: string literals, comments, identifiers, and env names.
//!
//! Mirrors `seleniumbase-rs`'s `utilities::importer::emit` escaping rules so untrusted
//! recorded or imported text can never terminate a string literal or comment or inject code.

use std::fmt::Write as _;

/// Strict and reserved Rust keywords (including Edition 2024 `gen` and `Self`).
const KEYWORDS: &[&str] = &[
    "Self", "abstract", "as", "async", "await", "become", "box", "break", "const", "continue",
    "crate", "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if",
    "impl", "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub",
    "ref", "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

fn is_keyword(ident: &str) -> bool {
    KEYWORDS.contains(&ident)
}

/// Whether `ch` must be written as a `\u{...}` escape in Rust string literals and comments.
///
/// Escapes control characters, bidi/invisible format characters, replacement characters
/// (from lone UTF-16 surrogates transcoded at the JS/WASM boundary), non-ASCII spaces,
/// private-use code points (including Selenium WebDriver PUA key codes), and characters
/// that Rust's debug escaping escapes (unassigned, combining marks).
fn needs_unicode_escape(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{061c}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{2069}'
                | '\u{feff}'
                | '\u{fffd}'
        )
        || (ch != ' ' && ch.is_whitespace())
        || (ch != '\'' && ch != '"' && ch != '\\' && ch.escape_debug().nth(1).is_some())
}

/// Formats `text` as a safe, double-quoted Rust string literal.
#[must_use]
pub fn rust_str(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if needs_unicode_escape(c) => {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Formats `text` as the body of a single-line `//` comment with unsafe characters escaped.
#[must_use]
pub fn comment_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_space = false;
    let mut wrote = false;

    for ch in text.chars() {
        if matches!(ch, '\n' | '\r' | '\t') {
            if wrote {
                pending_space = true;
            }
            continue;
        }
        if needs_unicode_escape(ch) {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            let _ = write!(out, "\\u{{{:x}}}", u32::from(ch));
            wrote = true;
            continue;
        }
        if ch.is_whitespace() {
            if wrote {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(ch);
        wrote = true;
    }
    out
}

/// Converts `name` into a safe Rust function identifier (mirrors `ActionRecorder`'s `rust_identifier`).
#[must_use]
pub fn fn_ident(name: &str) -> String {
    let mut ident = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            ident.push(ch);
        } else {
            ident.push('_');
        }
    }
    if ident.is_empty() || ident == "_" {
        return String::from("recorded_test");
    }
    if ident.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        ident.insert(0, '_');
    }
    if is_keyword(&ident) {
        ident.push('_');
    }
    ident
}

fn snake_words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut previous_lower = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            if ch.is_ascii_uppercase() && previous_lower {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
            previous_lower = ch.is_ascii_lowercase() || ch.is_ascii_digit();
        } else {
            if !out.ends_with('_') && !out.is_empty() {
                out.push('_');
            }
            previous_lower = false;
        }
    }
    out.trim_matches('_').to_owned()
}

/// Converts a human title into a `snake_case` Rust test identifier (mirrors `emit::test_ident`).
#[must_use]
pub fn test_ident(title: &str, fallback: &str) -> String {
    let mut name = snake_words(title);
    if name.len() > 80 {
        name.truncate(80);
        while name.ends_with('_') {
            name.pop();
        }
    }
    if name.is_empty() {
        return fallback.to_owned();
    }
    if name.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        name.insert_str(0, "test_");
    }
    if is_keyword(&name) {
        name.push_str("_test");
    }
    name
}

/// Formats the environment variable name that supplies an unrecorded secret field value.
#[must_use]
pub fn env_name(label: &str) -> String {
    let words = snake_words(label);
    if words.is_empty() {
        String::from("RECORDED_SECRET")
    } else {
        format!("RECORDED_{}", words.to_ascii_uppercase())
    }
}
