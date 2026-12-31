//! Built-in Rust and Gherkin syntax highlighters.
//!
//! Uses only the standard 16-colour terminal ANSI palette so highlighted output
//! adapts cleanly to both dark and light terminal themes. Serves both as a
//! direct API (`highlight_rust`, `highlight_gherkin`) and as the automatic
//! fallback inside [`super::BatHighlighter`] when `bat` is not installed or
//! `SB_NO_BAT=1` is set.

use super::highlight::sanitize_structured;
use super::{Color, Style, palette};

const RUST_KEYWORD: Style = Style::PLAIN.fg(Color::Magenta).bold();
const RUST_ATTRIBUTE: Style = Style::PLAIN.fg(Color::Yellow);
const RUST_STRING: Style = Style::PLAIN.fg(Color::Green);
const RUST_NUMBER: Style = Style::PLAIN.fg(Color::Cyan);
const RUST_TYPE: Style = Style::PLAIN.fg(Color::LightBlue);
const RUST_MACRO: Style = Style::PLAIN.fg(Color::Cyan).bold();
const RUST_COMMENT: Style = Style::PLAIN.dim().italic();
const RUST_METHOD: Style = Style::PLAIN.fg(Color::Blue);

const GHERKIN_HEADER: Style = Style::PLAIN.fg(Color::Magenta).bold();
const GHERKIN_STEP: Style = Style::PLAIN.fg(Color::Cyan).bold();
const GHERKIN_TAG: Style = Style::PLAIN.fg(Color::Yellow);
const GHERKIN_STRING: Style = Style::PLAIN.fg(Color::Green);
const GHERKIN_COMMENT: Style = Style::PLAIN.dim().italic();

const RUST_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];

const GHERKIN_HEADER_PREFIXES: &[&str] = &[
    "Feature:",
    "Rule:",
    "Background:",
    "Scenario Outline:",
    "Scenario Template:",
    "Scenario:",
    "Examples:",
];

const GHERKIN_STEP_PREFIXES: &[&str] = &["Given ", "When ", "Then ", "And ", "But ", "* "];

/// Highlights Rust source code with standard 16-colour ANSI styles when `color`
/// is `true`, or returns sanitized plain text when `color` is `false`.
#[must_use]
pub fn highlight_rust(content: &str, color: bool) -> String {
    let clean = sanitize_structured(content);
    if !color {
        return clean;
    }
    let mut out = String::with_capacity(clean.len() + clean.len() / 2);
    for (idx, line) in clean.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        highlight_rust_line(line, &mut out);
    }
    out
}

/// Highlights Gherkin `.feature` content with standard 16-colour ANSI styles
/// when `color` is `true`, or returns sanitized plain text when `color` is `false`.
#[must_use]
pub fn highlight_gherkin(content: &str, color: bool) -> String {
    let clean = sanitize_structured(content);
    if !color {
        return clean;
    }
    let mut out = String::with_capacity(clean.len() + clean.len() / 3);
    for (idx, line) in clean.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        highlight_gherkin_line(line, &mut out);
    }
    out
}

fn highlight_rust_line(line: &str, out: &mut String) {
    let trimmed = line.trim_start();
    if trimmed.starts_with("#[") || trimmed.starts_with("#![") {
        let indent = line.len() - trimmed.len();
        out.push_str(&line[..indent]);
        out.push_str(&RUST_ATTRIBUTE.paint_ansi(trimmed));
        return;
    }

    let bytes = line.as_bytes();
    let mut i = 0;
    let mut after_dot = false;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            out.push_str(&RUST_COMMENT.paint_ansi(&line[i..]));
            return;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let end = line[i + 2..]
                .find("*/")
                .map_or(bytes.len(), |pos| i + 2 + pos + 2);
            out.push_str(&RUST_COMMENT.paint_ansi(&line[i..end]));
            i = end;
            after_dot = false;
            continue;
        }
        if b == b'"' {
            let end = scan_quoted_string(bytes, i);
            out.push_str(&RUST_STRING.paint_ansi(&line[i..end]));
            i = end;
            after_dot = false;
            continue;
        }
        if b == b'r'
            && let Some(end) = scan_raw_string(bytes, i + 1)
        {
            out.push_str(&RUST_STRING.paint_ansi(&line[i..end]));
            i = end;
            after_dot = false;
            continue;
        }
        if b.is_ascii_digit() && (i == 0 || !is_ident_continue(bytes[i - 1])) {
            let end = scan_number(bytes, i);
            out.push_str(&RUST_NUMBER.paint_ansi(&line[i..end]));
            i = end;
            after_dot = false;
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let mut end = i + 1;
            while end < bytes.len() && is_ident_continue(bytes[end]) {
                end += 1;
            }
            let ident = &line[i..end];
            if bytes.get(end) == Some(&b'!')
                && matches!(bytes.get(end + 1), Some(b'(' | b'[' | b'{'))
            {
                out.push_str(&RUST_MACRO.paint_ansi(&line[i..=end]));
                i = end + 1;
            } else if RUST_KEYWORDS.contains(&ident) {
                out.push_str(&RUST_KEYWORD.paint_ansi(ident));
                i = end;
            } else if ident.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
                out.push_str(&RUST_TYPE.paint_ansi(ident));
                i = end;
            } else if after_dot && bytes.get(end) == Some(&b'(') {
                out.push_str(&RUST_METHOD.paint_ansi(ident));
                i = end;
            } else {
                out.push_str(ident);
                i = end;
            }
            after_dot = false;
            continue;
        }
        if let Some(ch) = line[i..].chars().next() {
            if matches!(ch, '{' | '}' | '(' | ')' | '[' | ']' | ';' | ',') {
                out.push_str(&palette::DIM.paint_ansi(ch));
            } else {
                out.push(ch);
            }
            after_dot = ch == '.';
            i += ch.len_utf8();
        } else {
            break;
        }
    }
}

fn highlight_gherkin_line(line: &str, out: &mut String) {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    out.push_str(&line[..indent]);

    if trimmed.starts_with('#') {
        out.push_str(&GHERKIN_COMMENT.paint_ansi(trimmed));
        return;
    }
    if trimmed.starts_with('@') {
        out.push_str(&GHERKIN_TAG.paint_ansi(trimmed));
        return;
    }
    for prefix in GHERKIN_HEADER_PREFIXES {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            out.push_str(&GHERKIN_HEADER.paint_ansi(prefix));
            out.push_str(rest);
            return;
        }
    }
    for prefix in GHERKIN_STEP_PREFIXES {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            out.push_str(&GHERKIN_STEP.paint_ansi(prefix));
            highlight_inline_quotes(rest, out);
            return;
        }
    }
    highlight_inline_quotes(trimmed, out);
}

fn highlight_inline_quotes(text: &str, out: &mut String) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let end = scan_quoted_string(bytes, i);
            out.push_str(&GHERKIN_STRING.paint_ansi(&text[i..end]));
            i = end;
        } else if let Some(ch) = text[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
}

const fn is_ident_continue(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn scan_quoted_string(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = (i + 2).min(bytes.len());
            continue;
        }
        if bytes[i] == b'"' {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn scan_raw_string(bytes: &[u8], start: usize) -> Option<usize> {
    let hashes = bytes
        .get(start..)?
        .iter()
        .take_while(|&&byte| byte == b'#')
        .count();
    let quote = start + hashes;
    if bytes.get(quote) != Some(&b'"') {
        return None;
    }
    let mut closing = Vec::with_capacity(hashes + 1);
    closing.push(b'"');
    closing.resize(hashes + 1, b'#');
    let rest = bytes.get(quote + 1..)?;
    Some(
        rest.windows(closing.len())
            .position(|window| window == closing.as_slice())
            .map_or(bytes.len(), |pos| quote + 1 + pos + closing.len()),
    )
}

pub(crate) fn scan_number(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while bytes
        .get(end)
        .is_some_and(|&byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        end += 1;
    }
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
        end += 1;
        while bytes
            .get(end)
            .is_some_and(|&byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            end += 1;
        }
    }
    end
}

#[cfg(test)]
mod tests {
    use super::super::{SyntaxLanguage, format_numbered_code};
    use super::*;
    use crate::error::color::highlight::strip_ansi;

    #[test]
    fn highlight_rust_colors_keywords_strings_attributes_and_preserves_text() {
        let sample =
            "#[rstest]\nasync fn demo(sb: Sb) -> Result<()> {\n    sb.click(\"#go\").await?;\n}";
        assert_eq!(highlight_rust(sample, false), sample);

        let styled = highlight_rust(sample, true);
        assert!(styled.contains('\x1b'), "expected ANSI escapes: {styled:?}");
        assert_eq!(strip_ansi(&styled), sample);
    }

    #[test]
    fn highlight_gherkin_colors_headers_steps_strings_and_preserves_text() {
        let sample =
            "@smoke\nFeature: Login\n  Scenario: Demo\n    Given I open \"https://a.test\"";
        assert_eq!(highlight_gherkin(sample, false), sample);

        let styled = highlight_gherkin(sample, true);
        assert!(styled.contains('\x1b'), "expected ANSI escapes: {styled:?}");
        assert_eq!(strip_ansi(&styled), sample);
    }

    #[test]
    fn format_numbered_code_stays_plain_when_disabled_and_highlights_when_enabled() {
        let sample = "use seleniumbase_rs::Result;\nfn main() {}\n";
        let plain = format_numbered_code(sample, SyntaxLanguage::Rust, Some("rec.rs"), false);
        assert!(!plain.contains('\x1b'), "{plain:?}");
        assert!(plain.contains("   1  use seleniumbase_rs::Result;\n"));

        let styled = format_numbered_code(sample, SyntaxLanguage::Rust, Some("rec.rs"), true);
        assert!(styled.contains('\x1b'), "{styled:?}");
        let stripped = strip_ansi(&styled);
        assert!(
            stripped.contains("   1 │ use seleniumbase_rs::Result;"),
            "{stripped:?}"
        );
        assert!(stripped.contains("   2 │ fn main() {}"), "{stripped:?}");
    }
}
