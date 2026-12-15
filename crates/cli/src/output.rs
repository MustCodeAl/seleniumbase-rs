//! TTY-aware syntax and JSON output writers for `sbrs`.
//!
//! Routes structured JSON and code output through `BatHighlighter` (`bat` /
//! `batcat`) and built-in ANSI highlighters on colour-capable terminals while
//! preserving raw valid JSON and exact plain text on pipes or under `NO_COLOR`.

use std::io::Write as _;

use seleniumbase_rs::common::color::{
    BatHighlighter, SyntaxLanguage, TerminalCaps, UseColor, highlight_json, write_json_styled,
    write_styled,
};

use crate::style::write_code_or_numbered_stdout;

/// Writes `content` to standard output, applying `bat` or built-in syntax
/// highlighting on a colour-capable TTY and exact plain bytes on pipes or
/// `NO_COLOR`.
pub(crate) fn write_code_stdout(
    content: &str,
    language: SyntaxLanguage,
    file_name: Option<&str>,
) -> std::io::Result<()> {
    write_code_or_numbered_stdout(
        content, language, file_name, /* line_numbers = */ false,
    )
}

/// Writes pretty-printed JSON to `raw`, highlighting via `bat` when available
/// on a colour-capable terminal, falling back to [`write_json_styled`], and
/// guaranteeing raw escape-free JSON when `caps` disables colour.
pub(crate) fn write_json_for<W>(
    raw: W,
    value: &serde_json::Value,
    caps: TerminalCaps,
    highlighter: &BatHighlighter,
) -> std::io::Result<()>
where
    W: anstream::stream::RawStream + anstream::stream::AsLockedWrite,
{
    if !caps.supports_color() {
        return write_json_styled(raw, UseColor::Never, value);
    }
    if highlighter.binary().is_some() {
        let pretty = serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string());
        let mut rendered = highlighter.highlight_snippet(&pretty, SyntaxLanguage::Json, None, true);
        if !rendered.ends_with('\n') {
            rendered.push('\n');
        }
        return write_styled(raw, UseColor::Always, &rendered);
    }
    write_json_styled(raw, UseColor::Always, value)
}

/// Writes pretty-printed JSON to standard output with TTY highlighting and raw
/// valid JSON on pipes or `NO_COLOR`.
pub(crate) fn write_json_stdout(value: &serde_json::Value) -> std::io::Result<()> {
    let caps = TerminalCaps::detect_stdout();
    let highlighter = BatHighlighter::detect(caps.supports_color());
    write_json_for(std::io::stdout(), value, caps, &highlighter)
}

/// Writes pretty-printed JSON to standard error with TTY highlighting and raw
/// valid JSON on pipes or `NO_COLOR`.
#[cfg(feature = "plugins")]
pub(crate) fn write_json_stderr(value: &serde_json::Value) -> std::io::Result<()> {
    let caps = TerminalCaps::detect_stderr();
    let highlighter = BatHighlighter::detect(caps.supports_color());
    write_json_for(std::io::stderr(), value, caps, &highlighter)
}

/// Formats single-line compact JSON, highlighted when `caps` enables colour and
/// raw escape-free JSON otherwise.
#[must_use]
pub(crate) fn format_json_compact_for(value: &serde_json::Value, caps: TerminalCaps) -> String {
    let compact = serde_json::to_string(value).unwrap_or_else(|_| value.to_string());
    if caps.supports_color() {
        highlight_json(&compact, true)
    } else {
        compact
    }
}

/// Writes single-line compact JSON to standard output, highlighted on a
/// colour-capable TTY and raw valid JSON when piped or under `NO_COLOR`.
pub(crate) fn write_json_compact_stdout(value: &serde_json::Value) -> std::io::Result<()> {
    let caps = TerminalCaps::detect_stdout();
    let mut rendered = format_json_compact_for(value, caps);
    rendered.push('\n');
    let choice = if caps.supports_color() {
        UseColor::Always
    } else {
        UseColor::Never
    };
    let mut stream = anstream::AutoStream::new(std::io::stdout(), choice.to_anstream());
    stream.write_all(rendered.as_bytes())?;
    stream.flush()
}

/// Writes `text` to standard output through `anstream`, preserving ANSI
/// sequences when `caps` permits colour and stripping them otherwise.
pub(crate) fn write_stdout_for(caps: TerminalCaps, text: &str) -> std::io::Result<()> {
    let choice = if caps.supports_color() {
        UseColor::Always
    } else {
        UseColor::Never
    };
    write_styled(std::io::stdout(), choice, text)
}

#[cfg(test)]
mod tests {
    use seleniumbase_rs::common::color::strip_ansi;

    use super::*;

    #[test]
    fn write_json_for_and_compact_preserve_plain_pipes_and_highlight_ttys() {
        let disabled = BatHighlighter::disabled();
        let payload = serde_json::json!({"ok": true, "count": 2});

        let mut piped = Vec::new();
        write_json_for(&mut piped, &payload, TerminalCaps::PLAIN, &disabled).expect("plain json");
        let piped_text = String::from_utf8(piped).expect("utf8");
        assert!(!piped_text.contains('\x1b'));
        let parsed: serde_json::Value = serde_json::from_str(&piped_text).expect("valid JSON");
        assert_eq!(parsed, payload);

        let mut tty = Vec::new();
        write_json_for(&mut tty, &payload, TerminalCaps::ANSI16, &disabled).expect("tty json");
        let tty_text = String::from_utf8(tty).expect("utf8");
        assert!(tty_text.contains('\x1b'), "{tty_text:?}");
        assert_eq!(strip_ansi(&tty_text), piped_text);

        let compact_plain = format_json_compact_for(&payload, TerminalCaps::PLAIN);
        let compact_tty = format_json_compact_for(&payload, TerminalCaps::TRUECOLOR);
        assert!(!compact_plain.contains('\x1b'));
        assert!(compact_tty.contains('\x1b'));
        assert_eq!(strip_ansi(&compact_tty), compact_plain);
    }
}
