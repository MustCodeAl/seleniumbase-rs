//! TTY-aware syntax and JSON output writers for `sbrs`.
//!
//! Routes structured JSON and code output through `BatHighlighter` (`bat` /
//! `batcat`) and built-in ANSI highlighters on colour-capable terminals while
//! preserving raw valid JSON and exact plain text on pipes or under `NO_COLOR`.

use std::io::Write as _;
use std::path::Path;

use seleniumbase_rs::common::color::{
    BatHighlighter, Color, Style, SyntaxLanguage, TerminalCaps, UseColor, highlight_cli_prose,
    highlight_json, sanitize, write_json_styled, write_styled,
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

const OK_ICON: Style = Style::PLAIN.fg(Color::Green).bold();
const NOTE_ICON: Style = Style::PLAIN.fg(Color::Yellow).bold();
const LINK_STYLE: Style = Style::PLAIN.fg(Color::Cyan).underline();
const DIM_STYLE: Style = Style::PLAIN.dim();

/// Formats a positive status line (`✓ <highlighted prose>` on TTY, exact plain text on pipes).
#[must_use]
pub(crate) fn format_status_ok(message: &str, caps: TerminalCaps) -> String {
    let clean = sanitize(message);
    if !caps.supports_color() {
        return clean;
    }
    format!(
        "{} {}",
        OK_ICON.paint_for("✓", caps),
        highlight_cli_prose(&clean, Style::PLAIN, caps)
    )
}

/// Formats an informational or neutral status line (`• <highlighted prose>` on TTY, exact plain
/// text on pipes).
#[must_use]
pub(crate) fn format_status_note(message: &str, caps: TerminalCaps) -> String {
    let clean = sanitize(message);
    if !caps.supports_color() {
        return clean;
    }
    format!(
        "{} {}",
        NOTE_ICON.paint_for("•", caps),
        highlight_cli_prose(&clean, Style::PLAIN, caps)
    )
}

/// Formats the `Now at: <url> (<title>)` summary line with URL/label accents on TTY and exact
/// plain text when colour is disabled.
#[must_use]
pub(crate) fn format_now_at(url: &str, title: &str, caps: TerminalCaps) -> String {
    let clean_url = sanitize(url);
    let clean_title = sanitize(title);
    if !caps.supports_color() {
        return format!("Now at: {clean_url} ({clean_title})");
    }
    format!(
        "{} {} {}",
        Style::singleton().paint_for("Now at:", caps),
        LINK_STYLE.paint_for(&clean_url, caps),
        DIM_STYLE.paint_for(format!("({clean_title})"), caps),
    )
}

/// Formats a saved-artifact notice (`Saved screenshot: <path>`) with TTY styling and exact plain
/// text when colour is disabled.
#[must_use]
pub(crate) fn format_saved_artifact(label: &str, path: &Path, caps: TerminalCaps) -> String {
    let shown = sanitize(&path.display().to_string());
    if !caps.supports_color() {
        return format!("{label}: {shown}");
    }
    format!(
        "{} {} {}",
        OK_ICON.paint_for("✓", caps),
        DIM_STYLE.paint_for(format!("{label}:"), caps),
        LINK_STYLE.paint_for(&shown, caps),
    )
}

/// Prints a positive status line to standard output.
pub(crate) fn print_status_ok(message: &str) {
    let caps = TerminalCaps::detect_stdout();
    anstream::println!("{}", format_status_ok(message, caps));
}

/// Prints a neutral/informational status line to standard output.
pub(crate) fn print_status_note(message: &str) {
    let caps = TerminalCaps::detect_stdout();
    anstream::println!("{}", format_status_note(message, caps));
}

/// Prints `Now at: <url> (<title>)` to standard output.
pub(crate) fn print_now_at(url: &str, title: &str) {
    let caps = TerminalCaps::detect_stdout();
    anstream::println!("{}", format_now_at(url, title, caps));
}

/// Prints `<label>: <path>` for a saved artifact to standard output.
pub(crate) fn print_saved_artifact(label: &str, path: &Path) {
    let caps = TerminalCaps::detect_stdout();
    anstream::println!("{}", format_saved_artifact(label, path, caps));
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

    #[test]
    fn status_and_navigation_printers_keep_plain_pipes_exact_and_color_ttys() {
        assert_eq!(
            format_status_ok("The page shows 'nowsecure'.", TerminalCaps::PLAIN),
            "The page shows 'nowsecure'."
        );
        let ok_tty = format_status_ok("The page shows 'nowsecure'.", TerminalCaps::ANSI16);
        assert!(ok_tty.contains("\x1b[32;1m✓\x1b[0m"), "{ok_tty:?}");
        assert!(ok_tty.contains("\x1b[32m'nowsecure'\x1b[0m"), "{ok_tty:?}");
        assert_eq!(strip_ansi(&ok_tty), "✓ The page shows 'nowsecure'.");

        assert_eq!(
            format_status_note(
                "No supported CAPTCHA was found on the page.",
                TerminalCaps::PLAIN
            ),
            "No supported CAPTCHA was found on the page."
        );
        let note_tty = format_status_note(
            "No supported CAPTCHA was found on the page.",
            TerminalCaps::ANSI16,
        );
        assert!(note_tty.contains("\x1b[33;1m•\x1b[0m"), "{note_tty:?}");
        assert_eq!(
            strip_ansi(&note_tty),
            "• No supported CAPTCHA was found on the page."
        );

        assert_eq!(
            format_now_at("https://nowsecure.nl/", "nowsecure", TerminalCaps::PLAIN),
            "Now at: https://nowsecure.nl/ (nowsecure)"
        );
        let now_tty = format_now_at("https://nowsecure.nl/", "nowsecure", TerminalCaps::ANSI16);
        assert!(now_tty.contains("\x1b[36;1mNow at:\x1b[0m"), "{now_tty:?}");
        assert!(
            now_tty.contains("\x1b[36;4mhttps://nowsecure.nl/\x1b[0m"),
            "{now_tty:?}"
        );
        assert_eq!(
            strip_ansi(&now_tty),
            "Now at: https://nowsecure.nl/ (nowsecure)"
        );

        let shot = Path::new("latest_logs/page.png");
        assert_eq!(
            format_saved_artifact("Saved screenshot", shot, TerminalCaps::PLAIN),
            "Saved screenshot: latest_logs/page.png"
        );
        let shot_tty = format_saved_artifact("Saved screenshot", shot, TerminalCaps::ANSI16);
        assert!(
            shot_tty.contains("\x1b[36;4mlatest_logs/page.png\x1b[0m"),
            "{shot_tty:?}"
        );
        assert_eq!(
            strip_ansi(&shot_tty),
            "✓ Saved screenshot: latest_logs/page.png"
        );
    }
}
