//! Semantic CLI prose highlighter using the user's standard 16-colour ANSI palette.
//!
//! Highlights `SB_*`/`RUST_*` environment variables, URLs, CLI flags (`--flag`),
//! backticked inline code, single-quoted literals, and `sbrs*` binary names while
//! preserving exact plain bytes when colour is disabled.

use std::fmt;

use super::{Color, Style, TerminalCaps, is_env_var_name};

const MAX_BACKTICK_BYTES: usize = 160;
const MAX_QUOTED_BYTES: usize = 120;

const URL_SCHEMES: [&str; 5] = ["https://", "http://", "wss://", "ws://", "file://"];
const CLI_BINARIES: [&str; 3] = ["sbrs-mcp", "sbrs-dev", "sbrs"];

const URL_STYLE: Style = Style::PLAIN.fg(Color::Cyan).underline();
const QUOTED_STYLE: Style = Style::PLAIN.fg(Color::Green);

const fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn prev_char_is_alnum(text: &str, idx: usize) -> bool {
    text[..idx]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
}

fn next_char_is_alnum(text: &str, idx: usize) -> bool {
    text[idx..]
        .chars()
        .next()
        .is_some_and(char::is_alphanumeric)
}

fn scan_url(text: &str, start: usize) -> Option<(usize, Style)> {
    let rest = &text[start..];
    let scheme = URL_SCHEMES
        .iter()
        .copied()
        .find(|prefix| rest.starts_with(prefix))?;
    if start > 0 {
        let prev = text.as_bytes()[start - 1];
        if is_ident_byte(prev) || prev == b'/' {
            return None;
        }
    }
    let bytes = text.as_bytes();
    let mut end = start + scheme.len();
    while end < bytes.len() {
        let b = bytes[end];
        if b.is_ascii_whitespace()
            || matches!(
                b,
                b'"' | b'\'' | b'<' | b'>' | b'(' | b')' | b'[' | b']' | b'{' | b'}'
            )
        {
            break;
        }
        end += 1;
    }
    while end > start + scheme.len()
        && matches!(bytes[end - 1], b'.' | b',' | b';' | b':' | b'!' | b'?')
    {
        end -= 1;
    }
    (end > start + scheme.len()).then_some((end, URL_STYLE))
}

fn scan_backtick_span(text: &str, start: usize) -> Option<(usize, Style)> {
    let bytes = text.as_bytes();
    if bytes[start] != b'`' {
        return None;
    }
    let limit = bytes.len().min(start + 1 + MAX_BACKTICK_BYTES);
    let mut idx = start + 1;
    while idx < limit {
        match bytes[idx] {
            b'\n' | b'\r' => return None,
            b'`' if idx > start + 1 => return Some((idx + 1, Style::singleton())),
            b'`' => return None,
            _ => idx += 1,
        }
    }
    None
}

fn scan_single_quoted(text: &str, start: usize) -> Option<(usize, Style)> {
    let bytes = text.as_bytes();
    if bytes[start] != b'\'' || prev_char_is_alnum(text, start) {
        return None;
    }
    let limit = bytes.len().min(start + 1 + MAX_QUOTED_BYTES);
    let mut idx = start + 1;
    while idx < limit {
        match bytes[idx] {
            b'\n' | b'\r' => return None,
            b'\'' if idx > start + 1 => {
                let end = idx + 1;
                if next_char_is_alnum(text, end) {
                    return None;
                }
                return Some((end, QUOTED_STYLE));
            }
            b'\'' => return None,
            _ => idx += 1,
        }
    }
    None
}

fn scan_cli_flag(text: &str, start: usize) -> Option<(usize, Style)> {
    let bytes = text.as_bytes();
    if !text[start..].starts_with("--") {
        return None;
    }
    if start > 0 {
        let prev = bytes[start - 1];
        if !prev.is_ascii_whitespace() && !matches!(prev, b'(' | b'[' | b',' | b':' | b'/') {
            return None;
        }
    }
    let first = *bytes.get(start + 2)?;
    if !first.is_ascii_alphanumeric() {
        return None;
    }
    let mut end = start + 3;
    while end < bytes.len() && (is_ident_byte(bytes[end]) || bytes[end] == b'-') {
        end += 1;
    }
    Some((end, Style::singleton()))
}

fn scan_env_var(text: &str, start: usize) -> Option<(usize, Style)> {
    let bytes = text.as_bytes();
    if !bytes[start].is_ascii_uppercase() || (start > 0 && is_ident_byte(bytes[start - 1])) {
        return None;
    }
    let mut end = start;
    while end < bytes.len() && is_ident_byte(bytes[end]) {
        end += 1;
    }
    let token = &text[start..end];
    ((token.starts_with("SB_") || token.starts_with("RUST_")) && is_env_var_name(token))
        .then_some((end, Style::global_var()))
}

fn scan_cli_binary(text: &str, start: usize) -> Option<(usize, Style)> {
    let bytes = text.as_bytes();
    if start > 0 {
        let prev = bytes[start - 1];
        if is_ident_byte(prev) || prev == b'-' || prev == b'/' {
            return None;
        }
    }
    let rest = &text[start..];
    for name in CLI_BINARIES {
        if rest.starts_with(name) {
            let end = start + name.len();
            if end < bytes.len()
                && (is_ident_byte(bytes[end])
                    || bytes[end] == b'-'
                    || text[end..].starts_with("::"))
            {
                continue;
            }
            return Some((end, Style::keyword()));
        }
    }
    None
}

fn match_token(text: &str, start: usize) -> Option<(usize, Style)> {
    match text.as_bytes()[start] {
        b'`' => scan_backtick_span(text, start),
        b'\'' => scan_single_quoted(text, start),
        b'-' => scan_cli_flag(text, start),
        b'h' | b'w' | b'f' => scan_url(text, start),
        b's' => scan_cli_binary(text, start),
        b'S' | b'R' => scan_env_var(text, start),
        _ => None,
    }
}

/// Writes `text` into `out`, painting surrounding prose with `base` and syntax-highlighting
/// `SB_*`/`RUST_*` env vars, URLs, `--flags`, backticked code, single-quoted values, and
/// `sbrs*` binary names when `caps` permits colour.
///
/// # Errors
///
/// Returns any formatting error from writing to `out`.
pub fn write_cli_prose_highlighted(
    out: &mut impl fmt::Write,
    text: &str,
    base: Style,
    caps: TerminalCaps,
) -> fmt::Result {
    if !caps.supports_color() {
        return out.write_str(text);
    }
    let bytes = text.as_bytes();
    let mut seg_start = 0;
    let mut idx = 0;

    while idx < bytes.len() {
        if let Some((end, style)) = match_token(text, idx) {
            if seg_start < idx {
                base.write_for(out, &text[seg_start..idx], caps)?;
            }
            style.write_for(out, &text[idx..end], caps)?;
            seg_start = end;
            idx = end;
        } else if let Some(ch) = text[idx..].chars().next() {
            idx += ch.len_utf8();
        } else {
            break;
        }
    }

    if seg_start < text.len() {
        base.write_for(out, &text[seg_start..], caps)?;
    }
    Ok(())
}

/// Syntax-highlights CLI prose (`SB_*`/`RUST_*` env vars, URLs, `--flags`, backticked code,
/// single-quoted literals, and `sbrs*` binary names) when `caps` permits colour, or returns
/// `text` unmodified when colour is disabled.
#[must_use]
pub fn highlight_cli_prose(text: &str, base: Style, caps: TerminalCaps) -> String {
    if !caps.supports_color() {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() + 32);
    if let Err(error) = write_cli_prose_highlighted(&mut out, text, base, caps) {
        tracing::debug!(%error, "could not write highlighted CLI prose");
        return text.to_owned();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::color::strip_ansi;

    #[test]
    fn highlights_cli_tokens_and_preserves_plain_text_round_trip() {
        let sample = "every sbrs command needs --url https://example.com. Set SB_BROWSER='chrome', pass `--uc`, and check the site's 'cf_clearance' cookie (not sbrs::assertion_failed).";
        let plain = highlight_cli_prose(sample, Style::PLAIN, TerminalCaps::PLAIN);
        assert_eq!(plain, sample);
        assert!(!plain.contains('\x1b'));

        let styled = highlight_cli_prose(sample, Style::PLAIN, TerminalCaps::ANSI16);
        assert!(styled.contains("\x1b[33;1msbrs\x1b[0m"), "{styled:?}");
        assert!(styled.contains("\x1b[36;1m--url\x1b[0m"), "{styled:?}");
        assert!(
            styled.contains("\x1b[36;4mhttps://example.com\x1b[0m."),
            "{styled:?}"
        );
        assert!(
            styled.contains("\x1b[35;1;3mSB_BROWSER\x1b[0m"),
            "{styled:?}"
        );
        assert!(styled.contains("\x1b[32m'chrome'\x1b[0m"), "{styled:?}");
        assert!(styled.contains("\x1b[36;1m`--uc`\x1b[0m"), "{styled:?}");
        assert!(
            styled.contains("\x1b[32m'cf_clearance'\x1b[0m"),
            "{styled:?}"
        );
        // Contractions and diagnostic codes are left untouched.
        assert!(styled.contains("site's "), "{styled:?}");
        assert!(styled.contains("sbrs::assertion_failed"), "{styled:?}");
        assert_eq!(strip_ansi(&styled), sample);
    }

    #[test]
    fn leaves_double_dash_separator_and_unicode_intact() {
        let sample = "pass -- before 'café' on https://nowsecure.nl/path?a=1";
        let styled = highlight_cli_prose(sample, Style::PLAIN, TerminalCaps::TRUECOLOR);
        assert!(styled.contains("pass -- before "), "{styled:?}");
        assert!(styled.contains("\x1b[32m'café'\x1b[0m"), "{styled:?}");
        assert!(
            styled.contains("\x1b[36;4mhttps://nowsecure.nl/path?a=1\x1b[0m"),
            "{styled:?}"
        );
        assert_eq!(strip_ansi(&styled), sample);
    }
}
