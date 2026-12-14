//! CLI terminal styling helpers built on `anstyle`, `anstream`, `owo-colors`,
//! and `seleniumbase_rs::common::color`.
//!
//! All colours stay within the user's standard terminal ANSI palette so output
//! adapts natively to dark and light terminal themes, using systematic text
//! attributes (bold, bold+italic, underline, strikethrough, curly underline,
//! and subtle ANSI background) for visual hierarchy. Explicit True Color RGB
//! values degrade automatically to 256-colour -> 16-colour ANSI -> plain text
//! via [`TerminalCaps`], and all output routes through `anstream` so
//! `NO_COLOR`, `CLICOLOR`, `CLICOLOR_FORCE`, `TERM=dumb`, and piped streams
//! cleanly strip escape sequences.

use std::fmt::{self, Display, Write as _};

use anstyle::{AnsiColor, Color as AnstyleColor, Effects, Style as AnstyleStyle};
use owo_colors::OwoColorize as _;
use seleniumbase_rs::common::color::{SemanticRole, Style, TerminalCaps, sanitize};

/// `anstyle` style for CLI error prefixes (`error:`).
#[must_use]
pub(crate) const fn error_style() -> AnstyleStyle {
    AnstyleStyle::new()
        .fg_color(Some(AnstyleColor::Ansi(AnsiColor::Red)))
        .bold()
}

/// Maps a [`SemanticRole`] to its corresponding `anstyle::Style` using the
/// user's standard terminal ANSI palette and typographic attributes.
#[must_use]
pub(crate) const fn anstyle_for(role: SemanticRole) -> AnstyleStyle {
    match role {
        SemanticRole::Keyword => AnstyleStyle::new()
            .fg_color(Some(AnstyleColor::Ansi(AnsiColor::Yellow)))
            .bold(),
        SemanticRole::Singleton => AnstyleStyle::new()
            .fg_color(Some(AnstyleColor::Ansi(AnsiColor::Cyan)))
            .bold(),
        SemanticRole::GlobalVar => AnstyleStyle::new()
            .fg_color(Some(AnstyleColor::Ansi(AnsiColor::Magenta)))
            .effects(Effects::BOLD.union(Effects::ITALIC)),
        SemanticRole::Inferred => AnstyleStyle::new()
            .fg_color(Some(AnstyleColor::Ansi(AnsiColor::BrightWhite)))
            .bg_color(Some(AnstyleColor::Ansi(AnsiColor::BrightBlack))),
        SemanticRole::InvalidExpr => AnstyleStyle::new()
            .fg_color(Some(AnstyleColor::Ansi(AnsiColor::Red)))
            .underline(),
        SemanticRole::Reassigned => AnstyleStyle::new().underline(),
        SemanticRole::Deprecated => AnstyleStyle::new().effects(Effects::STRIKETHROUGH),
    }
}

/// Formats a CLI error line with `error:` styled via `anstyle` and semantic
/// token highlighting (`SB_*` / `RUST_*` environment variables in bold+italic,
/// invalid selector tails undercurled) adapted to `caps`.
#[must_use]
pub(crate) fn format_cli_error(message: &str, caps: TerminalCaps) -> String {
    let clean = sanitize(message);
    if !caps.supports_color() {
        return format!("error: {clean}");
    }
    let err = error_style();
    let mut out = String::with_capacity(clean.len() + 32);
    if let Err(error) = write!(out, "{err}error:{err:#} ") {
        tracing::debug!(%error, "unexpected error formatting CLI error prefix");
        return format!("error: {clean}");
    }
    if let Err(error) = write_semantic_cli_message(&mut out, &clean, caps) {
        tracing::debug!(%error, "unexpected error formatting CLI error body");
        return format!("error: {clean}");
    }
    out
}

fn write_semantic_cli_message(out: &mut String, clean: &str, caps: TerminalCaps) -> fmt::Result {
    if let Some((prefix, expr)) = split_invalid_selector_tail(clean) {
        write_env_highlighted(out, prefix)?;
        let styled_expr = Style::invalid_expr().paint_for(expr, caps);
        return out.write_str(&styled_expr);
    }
    write_env_highlighted(out, clean)
}

fn split_invalid_selector_tail(message: &str) -> Option<(&str, &str)> {
    let marker = "invalid selector:";
    let idx = message.find(marker)?;
    let split_at = idx + marker.len();
    let tail = message[split_at..].trim_start_matches(' ');
    let space_len = message[split_at..].len() - tail.len();
    Some((&message[..split_at + space_len], tail))
}

fn write_env_highlighted(out: &mut String, text: &str) -> fmt::Result {
    let env_style = anstyle_for(SemanticRole::GlobalVar);
    let bytes = text.as_bytes();
    let mut seg_start = 0;
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i].is_ascii_uppercase() && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            let mut end = i;
            while end < bytes.len() && is_ident_byte(bytes[end]) {
                end += 1;
            }
            let token = &text[i..end];
            if is_cli_env_token(token) {
                if seg_start < i {
                    write!(out, "{}", (&text[seg_start..i]).default_color())?;
                }
                write!(out, "{env_style}{token}{env_style:#}")?;
                seg_start = end;
            }
            i = end;
        } else if let Some(ch) = text[i..].chars().next() {
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    if seg_start < text.len() {
        write!(out, "{}", (&text[seg_start..]).default_color())?;
    }
    Ok(())
}

const fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_cli_env_token(token: &str) -> bool {
    (token.starts_with("SB_") || token.starts_with("RUST_"))
        && token
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// Formats an error line with `error:` styled via `anstyle` and semantic
/// tokens emphasized when colour is permitted, letting `anstream` strip escapes
/// when color is disallowed.
pub(crate) fn eprint_error(message: impl Display) {
    let caps = TerminalCaps::detect_stderr();
    let formatted = format_cli_error(&message.to_string(), caps);
    anstream::eprintln!("{formatted}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use seleniumbase_rs::common::color::{
        BatHighlighter, SyntaxLanguage, UNDERCURL, UseColor, format_deprecated,
        format_inferred_value, format_invalid_expression, format_setting_override,
        highlight_markup, strip_ansi, write_json_styled, write_styled,
    };
    use std::io::Write as _;

    #[test]
    fn anstream_strips_styles_when_never_and_keeps_when_always() {
        let style = error_style();
        let formatted = format!("{style}error:{style:#} missing target");

        let mut never = anstream::AutoStream::new(Vec::new(), anstream::ColorChoice::Never);
        writeln!(never, "{formatted}").expect("write to vec");
        let stripped = String::from_utf8(never.into_inner()).expect("utf8");
        assert_eq!(stripped, "error: missing target\n");

        let mut always = anstream::AutoStream::new(Vec::new(), anstream::ColorChoice::Always);
        writeln!(always, "{formatted}").expect("write to vec");
        let colored = String::from_utf8(always.into_inner()).expect("utf8");
        assert!(colored.contains("\x1b["));
        assert!(colored.contains("missing target"));
    }

    #[test]
    fn anstyle_for_maps_all_semantic_roles_with_standard_ansi_and_attributes() {
        let line = format!(
            "{k}run{k:#} {s}chrome{s:#} {g}SB_MODE{g:#} {i}auto{i:#} {r}headed{r:#} {d}--old{d:#} {}",
            SemanticRole::InvalidExpr
                .style()
                .paint_for("div[", TerminalCaps::TRUECOLOR),
            k = anstyle_for(SemanticRole::Keyword),
            s = anstyle_for(SemanticRole::Singleton),
            g = anstyle_for(SemanticRole::GlobalVar),
            i = anstyle_for(SemanticRole::Inferred),
            r = anstyle_for(SemanticRole::Reassigned),
            d = anstyle_for(SemanticRole::Deprecated),
        );
        assert!(line.contains("\x1b[1;33mrun"), "{line:?}");
        assert!(line.contains("\x1b[1;36mchrome"), "{line:?}");
        assert!(line.contains("\x1b[1;3;35mSB_MODE"), "{line:?}");
        assert!(line.contains("\x1b[97;100mauto"), "{line:?}");
        assert!(line.contains("\x1b[4mheaded"), "{line:?}");
        assert!(line.contains("\x1b[9m--old"), "{line:?}");
        assert!(line.contains(UNDERCURL), "{line:?}");

        let mut plain_buf = Vec::new();
        write_styled(&mut plain_buf, UseColor::Never, &line).expect("write plain");
        assert_eq!(
            String::from_utf8(plain_buf).expect("utf8"),
            "run chrome SB_MODE auto headed --old div["
        );

        let mut colored_buf = Vec::new();
        write_styled(&mut colored_buf, UseColor::Always, &line).expect("write colored");
        let colored = String::from_utf8(colored_buf).expect("utf8");
        assert!(colored.contains(UNDERCURL));
        assert_eq!(
            strip_ansi(&colored),
            "run chrome SB_MODE auto headed --old div["
        );
    }

    #[test]
    fn format_cli_error_highlights_env_vars_and_invalid_selectors_with_capability_fallback() {
        let plain = format_cli_error(
            "invalid SB_BROWSER or invalid selector: div[",
            TerminalCaps::PLAIN,
        );
        assert_eq!(plain, "error: invalid SB_BROWSER or invalid selector: div[");
        assert!(!plain.contains('\x1b'));

        let tc = format_cli_error(
            "invalid SB_BROWSER or invalid selector: div[\x1b[2J",
            TerminalCaps::TRUECOLOR,
        );
        assert!(tc.contains("\x1b[1;31merror:"), "{tc:?}");
        assert!(tc.contains("\x1b[1;3;35mSB_BROWSER"), "{tc:?}");
        assert!(tc.contains(UNDERCURL), "{tc:?}");
        assert!(!tc.contains("\x1b[2J"), "{tc:?}");
        assert_eq!(
            strip_ansi(&tc),
            "error: invalid SB_BROWSER or invalid selector: div[\u{fffd}[2J"
        );

        let c16 = format_cli_error("invalid selector: div[", TerminalCaps::ANSI16);
        assert!(!c16.contains(UNDERCURL), "{c16:?}");
        assert!(c16.contains("\x1b[31;4mdiv[\x1b[0m"), "{c16:?}");
    }

    #[test]
    fn write_json_styled_and_markup_highlighting_preserve_plain_pipes() {
        let payload = serde_json::json!({
            "browser": "chromium",
            "version": 134,
            "headless": true,
            "proxy": null
        });

        let mut piped = Vec::new();
        write_json_styled(&mut piped, UseColor::Never, &payload).expect("write piped json");
        let piped_text = String::from_utf8(piped).expect("utf8");
        assert!(!piped_text.contains('\x1b'));
        let parsed: serde_json::Value = serde_json::from_str(&piped_text).expect("valid JSON");
        assert_eq!(parsed, payload);

        let mut tty = Vec::new();
        write_json_styled(&mut tty, UseColor::Always, &payload).expect("write tty json");
        let tty_text = String::from_utf8(tty).expect("utf8");
        assert!(tty_text.contains("\x1b[35m\"browser\"\x1b[0m"));
        assert!(tty_text.contains("\x1b[32m\"chromium\"\x1b[0m"));
        assert!(tty_text.contains("\x1b[36m134\x1b[0m"));
        assert!(tty_text.contains("\x1b[33;1mtrue\x1b[0m"));
        assert!(tty_text.contains("\x1b[33;3mnull\x1b[0m"));
        assert_eq!(strip_ansi(&tty_text), piped_text);

        let dom = r#"<input name="q" value="rust" />"#;
        let colored_dom = highlight_markup(dom, true);
        assert!(colored_dom.contains("\x1b[33minput\x1b[0m"));
        assert!(!colored_dom.contains(";1m") && !colored_dom.contains("[1m"));
        assert_eq!(strip_ansi(&colored_dom), dom);
        assert_eq!(highlight_markup(dom, false), dom);
    }

    #[test]
    fn diagnostic_helpers_and_bat_fallback_work_deterministically() {
        assert_eq!(
            format_deprecated("--old", Some("--new"), false),
            "--old (deprecated, use --new)"
        );
        assert_eq!(format_inferred_value("mode", "cdp", false), "mode: cdp");
        assert_eq!(
            format_setting_override("SB_HEADLESS", "false", "true", false),
            "SB_HEADLESS: true (overrides false)"
        );
        assert_eq!(
            format_invalid_expression("selector", "div[", false),
            "selector: div["
        );

        let disabled = BatHighlighter::disabled();
        let json = disabled.highlight_snippet(r#"{"k": 1}"#, SyntaxLanguage::Json, None, true);
        assert_eq!(strip_ansi(&json), r#"{"k": 1}"#);
    }
}
