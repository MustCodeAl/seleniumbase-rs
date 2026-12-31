//! Built-in TTY-aware highlighters for structured JSON and XML/HTML/DOM output.
//!
//! All highlighting uses strictly the user's standard 16-colour terminal ANSI
//! palette (`palette::JSON_*` and `palette::MARKUP_*`) so colours adapt
//! natively to dark and light terminal themes.
//!
//! - [`highlight_json`] and [`format_json_styled`] follow a JavaScript
//!   object-derived hierarchy where property keys stand apart from string
//!   values, numbers, booleans, `null`, and dim punctuation. When `color` is
//!   `false`, raw valid JSON is returned with zero escape sequences.
//! - [`highlight_xml`] and [`highlight_markup`] use a restrained XML-inspired
//!   hierarchy with **no bold styling**, keeping tags and attributes crisp and
//!   subordinate to bold keyword and error emphasis.

use std::fmt::{self, Display};
use std::io::Write as _;

use super::{UseColor, palette};

/// Strips ANSI escape sequences (including SGR `4:3` undercurl, `58;...`
/// underline colours, and 24-bit RGB sequences) using `anstream`'s parser.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::color::{Style, strip_ansi};
///
/// let styled = Style::invalid_expr().paint("div[", true);
/// assert_eq!(strip_ansi(&styled), "div[");
/// ```
#[must_use]
pub fn strip_ansi(text: &str) -> String {
    if !text.as_bytes().contains(&0x1b) {
        return text.to_owned();
    }
    if let Some(stripped) = strip_ansi_fast(text) {
        return stripped;
    }
    let mut out =
        anstream::AutoStream::new(Vec::with_capacity(text.len()), anstream::ColorChoice::Never);
    if out.write_all(text.as_bytes()).is_err() {
        return text.to_owned();
    }
    let bytes = out.into_inner();
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

fn strip_ansi_fast(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut clean_start = 0;
    let mut idx = 0;

    while idx < bytes.len() {
        if bytes[idx] != 0x1b {
            idx += 1;
            continue;
        }
        out.push_str(&text[clean_start..idx]);
        let next = *bytes.get(idx + 1)?;
        if next == b'[' {
            let mut end = idx + 2;
            while end < bytes.len() && matches!(bytes[end], 0x20..=0x3f) {
                end += 1;
            }
            if end < bytes.len() && matches!(bytes[end], 0x40..=0x7e) {
                idx = end + 1;
                clean_start = idx;
                continue;
            }
            return None;
        }
        if next == b']' {
            let mut end = idx + 2;
            while end < bytes.len() {
                if bytes[end] == 0x07 {
                    idx = end + 1;
                    clean_start = idx;
                    break;
                }
                if bytes[end] == 0x1b && bytes.get(end + 1) == Some(&b'\\') {
                    idx = end + 2;
                    clean_start = idx;
                    break;
                }
                end += 1;
            }
            if clean_start == idx {
                continue;
            }
            return None;
        }
        return None;
    }

    out.push_str(&text[clean_start..]);
    Some(out)
}

/// Writes `text` through [`anstream::AutoStream`] using `choice`, stripping
/// ANSI escapes when `choice` is [`UseColor::Never`] or when `raw` is not a
/// terminal under [`UseColor::Auto`].
///
/// # Errors
///
/// Returns any I/O error encountered while writing to or flushing `raw`.
pub fn write_styled<W>(raw: W, choice: UseColor, text: impl Display) -> std::io::Result<()>
where
    W: anstream::stream::RawStream + anstream::stream::AsLockedWrite,
{
    let mut stream = anstream::AutoStream::new(raw, choice.to_anstream());
    write!(stream, "{text}")?;
    stream.flush()
}

/// Writes a pretty-printed JSON value to `raw`, applying JS-object-derived
/// highlighting when `choice` allows colour and guaranteeing valid plain JSON
/// whenever `choice` is [`UseColor::Never`] or `raw` is piped.
///
/// # Errors
///
/// Returns any I/O error encountered while writing to or flushing `raw`.
pub fn write_json_styled<W>(
    raw: W,
    choice: UseColor,
    value: &serde_json::Value,
) -> std::io::Result<()>
where
    W: anstream::stream::RawStream + anstream::stream::AsLockedWrite,
{
    let rendered = format_json_styled(value, choice != UseColor::Never);
    let mut stream = anstream::AutoStream::new(raw, choice.to_anstream());
    writeln!(stream, "{rendered}")?;
    stream.flush()
}

/// Replaces control characters except `\n`, `\r`, and `\t` with U+FFFD so
/// untrusted DOM or JSON text cannot inject raw terminal escape sequences.
pub(crate) fn sanitize_structured(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() && !matches!(c, '\n' | '\r' | '\t') {
                char::REPLACEMENT_CHARACTER
            } else {
                c
            }
        })
        .collect()
}

/// Pretty-prints a [`serde_json::Value`] and applies JS-object-derived ANSI
/// highlighting when `color` is `true`, or returns raw pretty JSON when
/// `color` is `false`.
///
/// Piped or `NO_COLOR` callers pass `color = false` so machine consumers always
/// receive valid, escape-free JSON.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::color::{format_json_styled, strip_ansi};
/// use serde_json::json;
///
/// let value = json!({"browser": "chrome", "headless": true});
/// let plain = format_json_styled(&value, false);
/// let colored = format_json_styled(&value, true);
/// assert!(!plain.contains('\x1b'));
/// assert!(colored.contains('\x1b'));
/// assert_eq!(strip_ansi(&colored), plain);
/// ```
#[must_use]
pub fn format_json_styled(value: &serde_json::Value, color: bool) -> String {
    let pretty = serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string());
    highlight_json(&pretty, color)
}

/// Highlights a JSON string using a JS-object-derived standard ANSI colour
/// hierarchy when `color` is `true`, or returns sanitized plain text when
/// `color` is `false`.
///
/// Property keys (`"key":`) are distinguished from string values, numbers,
/// booleans, `null`, and dim structural punctuation. Whitespace is preserved
/// verbatim, and partial or malformed JSON fragments never panic.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::color::{highlight_json, strip_ansi};
///
/// let raw = r#"{"ok": true, "count": 3, "note": null}"#;
/// assert_eq!(highlight_json(raw, false), raw);
/// assert_eq!(strip_ansi(&highlight_json(raw, true)), raw);
/// ```
#[must_use]
pub fn highlight_json(json: &str, color: bool) -> String {
    let clean = sanitize_structured(json);
    if !color {
        return clean;
    }
    let mut out = String::with_capacity(clean.len().saturating_mul(2));
    if let Err(error) = write_highlighted_json(&clean, &mut out) {
        tracing::error!(%error, "unexpected failure formatting highlighted JSON into String");
        return clean;
    }
    out
}

fn write_highlighted_json(clean: &str, out: &mut String) -> fmt::Result {
    let bytes = clean.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let byte = bytes[i];
        match byte {
            b' ' | b'\t' | b'\n' | b'\r' => {
                out.push(char::from(byte));
                i += 1;
            }
            b'{' | b'}' | b'[' | b']' | b':' | b',' => {
                palette::JSON_PUNCTUATION.write(out, char::from(byte), true)?;
                i += 1;
            }
            b'"' => {
                let end = scan_json_string(clean, i);
                let style = if next_non_ws_is_colon(clean, end) {
                    palette::JSON_KEY
                } else {
                    palette::JSON_STRING
                };
                style.write(out, &clean[i..end], true)?;
                i = end;
            }
            b'-' | b'0'..=b'9' => {
                if let Some(end) = scan_json_number(clean, i) {
                    palette::JSON_NUMBER.write(out, &clean[i..end], true)?;
                    i = end;
                } else {
                    out.push(char::from(byte));
                    i += 1;
                }
            }
            b't' if starts_bounded_word(clean, i, "true") => {
                palette::JSON_BOOL.write(out, "true", true)?;
                i += 4;
            }
            b'f' if starts_bounded_word(clean, i, "false") => {
                palette::JSON_BOOL.write(out, "false", true)?;
                i += 5;
            }
            b'n' if starts_bounded_word(clean, i, "null") => {
                palette::JSON_NULL.write(out, "null", true)?;
                i += 4;
            }
            _ => {
                if let Some(ch) = clean[i..].chars().next() {
                    out.push(ch);
                    i += ch.len_utf8();
                } else {
                    break;
                }
            }
        }
    }

    Ok(())
}

fn scan_json_string(src: &str, start: usize) -> usize {
    let mut i = start + 1;
    let mut escaped = false;
    for ch in src[i..].chars() {
        i += ch.len_utf8();
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            break;
        }
    }
    i
}

fn next_non_ws_is_colon(src: &str, from: usize) -> bool {
    src[from..]
        .bytes()
        .find(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        == Some(b':')
}

fn scan_json_number(src: &str, start: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let mut i = start;
    if bytes.get(i) == Some(&b'-') {
        i += 1;
    }
    let digits_start = i;
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    if i == digits_start {
        return None;
    }
    if bytes.get(i) == Some(&b'.') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
        i += 1;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut exp = i + 1;
        if matches!(bytes.get(exp), Some(b'+' | b'-')) {
            exp += 1;
        }
        let exp_digits = exp;
        while bytes.get(exp).is_some_and(u8::is_ascii_digit) {
            exp += 1;
        }
        if exp > exp_digits {
            i = exp;
        }
    }
    Some(i)
}

fn starts_bounded_word(src: &str, start: usize, word: &str) -> bool {
    let Some(rest) = src.get(start..) else {
        return false;
    };
    if !rest.starts_with(word) {
        return false;
    }
    !rest
        .as_bytes()
        .get(word.len())
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

/// Highlights an XML, HTML, or DOM snippet with a restrained XML-inspired
/// standard ANSI scheme when `color` is `true`, or returns sanitized plain
/// text when `color` is `false`.
///
/// Tags, attributes, and values stay intentionally **un-bolded** and text nodes
/// remain in the terminal's default foreground so markup snippets stay crisp
/// and never overpower bold keyword or error headings.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::color::{highlight_xml, strip_ansi};
///
/// let dom = r#"<button id="save">Save</button>"#;
/// assert_eq!(highlight_xml(dom, false), dom);
/// assert_eq!(strip_ansi(&highlight_xml(dom, true)), dom);
/// ```
#[must_use]
pub fn highlight_xml(markup: &str, color: bool) -> String {
    let clean = sanitize_structured(markup);
    if !color {
        return clean;
    }
    let mut out = String::with_capacity(clean.len().saturating_mul(2));
    if let Err(error) = write_highlighted_xml(&clean, &mut out) {
        tracing::error!(%error, "unexpected failure formatting highlighted markup into String");
        return clean;
    }
    out
}

/// Semantic alias for [`highlight_xml`] when highlighting HTML or DOM snippets.
#[must_use]
pub fn highlight_markup(markup: &str, color: bool) -> String {
    highlight_xml(markup, color)
}

fn write_highlighted_xml(clean: &str, out: &mut String) -> fmt::Result {
    let bytes = clean.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'<' {
            if let Some(next_i) = emit_markup_node(clean, i, out)? {
                i = next_i;
                continue;
            }
            out.push('<');
            i += 1;
        } else if byte == b'&' {
            if let Some(end) = scan_entity(clean, i) {
                palette::MARKUP_ENTITY.write(out, &clean[i..end], true)?;
                i = end;
            } else {
                out.push('&');
                i += 1;
            }
        } else if let Some(ch) = clean[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    Ok(())
}

fn emit_markup_node(
    src: &str,
    start: usize,
    out: &mut String,
) -> Result<Option<usize>, fmt::Error> {
    let rest = &src[start..];
    if rest.starts_with("<!--") {
        let end = rest
            .find("-->")
            .map_or(src.len(), |offset| start + offset + 3);
        palette::MARKUP_COMMENT.write(out, &src[start..end], true)?;
        return Ok(Some(end));
    }
    if rest.starts_with("<![CDATA[") {
        let end = rest
            .find("]]>")
            .map_or(src.len(), |offset| start + offset + 3);
        palette::MARKUP_COMMENT.write(out, &src[start..end], true)?;
        return Ok(Some(end));
    }
    if rest.starts_with("<?") {
        let end = rest
            .find("?>")
            .map_or(src.len(), |offset| start + offset + 2);
        palette::MARKUP_COMMENT.write(out, &src[start..end], true)?;
        return Ok(Some(end));
    }
    if rest.starts_with("<!") {
        let end = rest
            .find('>')
            .map_or(src.len(), |offset| start + offset + 1);
        palette::MARKUP_COMMENT.write(out, &src[start..end], true)?;
        return Ok(Some(end));
    }

    let Some(next_byte) = rest.as_bytes().get(1).copied() else {
        return Ok(None);
    };
    if !next_byte.is_ascii_alphabetic() && next_byte != b'/' {
        return Ok(None);
    }
    if next_byte == b'/' && !rest.as_bytes().get(2).is_some_and(u8::is_ascii_alphabetic) {
        return Ok(None);
    }

    emit_tag(src, start, out).map(Some)
}

fn emit_tag(src: &str, start: usize, out: &mut String) -> Result<usize, fmt::Error> {
    let bytes = src.as_bytes();
    let mut i = start;
    if bytes.get(i + 1) == Some(&b'/') {
        palette::MARKUP_PUNCTUATION.write(out, "</", true)?;
        i += 2;
    } else {
        palette::MARKUP_PUNCTUATION.write(out, "<", true)?;
        i += 1;
    }

    let name_start = i;
    while let Some(ch) = src[i..].chars().next() {
        if ch.is_whitespace() || matches!(ch, '>' | '/' | '<' | '=' | '"' | '\'') {
            break;
        }
        i += ch.len_utf8();
    }
    if i > name_start {
        palette::MARKUP_TAG.write(out, &src[name_start..i], true)?;
    }

    let mut expect_value = false;
    while i < bytes.len() {
        let byte = bytes[i];
        match byte {
            b' ' | b'\t' | b'\n' | b'\r' => {
                out.push(char::from(byte));
                i += 1;
            }
            b'>' => {
                palette::MARKUP_PUNCTUATION.write(out, ">", true)?;
                return Ok(i + 1);
            }
            b'/' if bytes.get(i + 1) == Some(&b'>') => {
                palette::MARKUP_PUNCTUATION.write(out, "/>", true)?;
                return Ok(i + 2);
            }
            b'=' => {
                palette::MARKUP_PUNCTUATION.write(out, "=", true)?;
                expect_value = true;
                i += 1;
            }
            b'"' | b'\'' => {
                let end = scan_quoted_attr(src, i, byte);
                palette::MARKUP_VALUE.write(out, &src[i..end], true)?;
                expect_value = false;
                i = end;
            }
            _ => {
                let tok_start = i;
                while let Some(ch) = src[i..].chars().next() {
                    if ch.is_whitespace() || matches!(ch, '>' | '/' | '=' | '"' | '\'') {
                        break;
                    }
                    i += ch.len_utf8();
                }
                if i == tok_start {
                    palette::MARKUP_PUNCTUATION.write(out, char::from(byte), true)?;
                    i += 1;
                } else {
                    let style = if expect_value {
                        palette::MARKUP_VALUE
                    } else {
                        palette::MARKUP_ATTR
                    };
                    style.write(out, &src[tok_start..i], true)?;
                    expect_value = false;
                }
            }
        }
    }

    Ok(i)
}

fn scan_quoted_attr(src: &str, start: usize, quote: u8) -> usize {
    let mut i = start + 1;
    let quote_ch = char::from(quote);
    for ch in src[i..].chars() {
        i += ch.len_utf8();
        if ch == quote_ch {
            break;
        }
    }
    i
}

fn scan_entity(src: &str, start: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let mut i = start + 1;
    let mut len = 0;
    while i < bytes.len() && len < 16 {
        let b = bytes[i];
        if b == b';' {
            return (len > 0).then_some(i + 1);
        }
        if b.is_ascii_alphanumeric() || b == b'#' {
            i += 1;
            len += 1;
        } else {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::color::Style;

    #[test]
    fn json_highlighter_separates_keys_strings_numbers_bools_null_and_round_trips() {
        let sample = serde_json::json!({
            "browser": "chrome",
            "escaped": "a\"b\\c",
            "port": 9222,
            "ratio": -1.5,
            "headless": true,
            "proxy": false,
            "error": null,
            "nested": {
                "items": ["one", 2, true, null]
            }
        });

        let plain = format_json_styled(&sample, false);
        assert!(!plain.contains('\x1b'));
        let parsed: serde_json::Value = serde_json::from_str(&plain).expect("valid plain JSON");
        assert_eq!(parsed, sample);

        let colored = format_json_styled(&sample, true);
        assert!(
            colored.contains("\x1b[35m\"browser\"\x1b[0m"),
            "{colored:?}"
        );
        assert!(colored.contains("\x1b[32m\"chrome\"\x1b[0m"), "{colored:?}");
        assert!(colored.contains("\x1b[36m9222\x1b[0m"), "{colored:?}");
        assert!(colored.contains("\x1b[36m-1.5\x1b[0m"), "{colored:?}");
        assert!(colored.contains("\x1b[33;1mtrue\x1b[0m"), "{colored:?}");
        assert!(colored.contains("\x1b[33;1mfalse\x1b[0m"), "{colored:?}");
        assert!(colored.contains("\x1b[33;3mnull\x1b[0m"), "{colored:?}");
        assert!(colored.contains("\x1b[2m:\x1b[0m"), "{colored:?}");

        assert_eq!(strip_ansi(&colored), plain);
    }

    #[test]
    fn write_json_styled_streams_plain_on_never_or_pipe_and_colored_on_always() {
        let payload = serde_json::json!({"browser": "chrome", "headless": true});

        let mut never_buf = Vec::new();
        write_json_styled(&mut never_buf, UseColor::Never, &payload).expect("write never");
        let plain = String::from_utf8(never_buf).expect("utf8");
        assert!(!plain.contains('\x1b'));
        let parsed: serde_json::Value = serde_json::from_str(&plain).expect("valid JSON");
        assert_eq!(parsed, payload);

        // UseColor::Auto on a non-TTY buffer also strips all escapes.
        let mut auto_pipe = Vec::new();
        write_json_styled(&mut auto_pipe, UseColor::Auto, &payload).expect("write auto pipe");
        let auto_plain = String::from_utf8(auto_pipe).expect("utf8");
        assert!(!auto_plain.contains('\x1b'));
        assert_eq!(auto_plain, plain);

        let mut always_buf = Vec::new();
        write_json_styled(&mut always_buf, UseColor::Always, &payload).expect("write always");
        let colored = String::from_utf8(always_buf).expect("utf8");
        assert!(colored.contains("\x1b[35m\"browser\"\x1b[0m"));
        assert_eq!(strip_ansi(&colored), plain);
    }

    #[test]
    fn json_highlighter_handles_unicode_scientific_numbers_and_malformed_fragments() {
        let snippet = "{\"label\": \"café\", \"sci\": 1.25e+4, \"partial\": \"unterminated";
        let colored = highlight_json(snippet, true);
        assert!(colored.contains("\x1b[35m\"label\"\x1b[0m"));
        assert!(colored.contains("\x1b[32m\"café\"\x1b[0m"));
        assert!(colored.contains("\x1b[36m1.25e+4\x1b[0m"));
        assert_eq!(strip_ansi(&colored), snippet);
    }

    #[test]
    fn xml_highlighter_is_restrained_never_bold_and_round_trips() {
        let dom = "<!DOCTYPE html>\n<!-- login form -->\n<button id=\"save\" data-testid='go' disabled tabindex=0>Sign &amp; save</button><br />";
        let plain = highlight_markup(dom, false);
        assert_eq!(plain, dom);
        assert!(!plain.contains('\x1b'));

        let colored = highlight_markup(dom, true);
        assert!(
            colored.contains("\x1b[33mbutton\x1b[0m"),
            "un-bolded tag: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[36mid\x1b[0m"),
            "un-bolded attr: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[32m\"save\"\x1b[0m"),
            "quoted value: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[32m0\x1b[0m"),
            "unquoted value: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[2;3m<!-- login form -->\x1b[0m"),
            "comment: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[35m&amp;\x1b[0m"),
            "entity: {colored:?}"
        );

        // Crucial visual hierarchy invariant: markup never emits bold escapes
        // so it never overpowers Style::keyword() (\x1b[33;1m).
        assert_eq!(Style::keyword().escape(), "\x1b[33;1m");
        assert!(
            !colored.contains(";1m") && !colored.contains("[1m"),
            "XML/HTML highlighter must remain un-bolded: {colored:?}"
        );

        assert_eq!(strip_ansi(&colored), plain);
    }

    #[test]
    fn highlighters_neutralize_hostile_control_sequences_and_preserve_bare_less_than() {
        let hostile_json = "{\"msg\": \"ok\x1b[2J\x07\"}";
        let colored_json = highlight_json(hostile_json, true);
        assert!(!colored_json.contains("\x1b[2J") && !colored_json.contains('\x07'));
        assert!(colored_json.contains('\u{fffd}'));
        assert_eq!(
            strip_ansi(&colored_json),
            highlight_json(hostile_json, false)
        );

        let text_with_lt = "<p>1 < 2 & raw\x1b]0;owned\x07</p>";
        let colored_xml = highlight_xml(text_with_lt, true);
        assert!(!colored_xml.contains("\x1b]0;") && !colored_xml.contains('\x07'));
        assert_eq!(strip_ansi(&colored_xml), highlight_xml(text_with_lt, false));
    }
}
