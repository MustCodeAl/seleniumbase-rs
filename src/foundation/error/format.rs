use std::fmt::Write as _;

use super::color::{self, Color, Style, TerminalCaps, palette, sanitize};
use super::kind::ErrorKind;
use super::remediation::ErrorRemediation;

/// The `{:?}` form: the message, then the hint on its own line. With `on`
/// set the message, the `hint:` label and the hint text each get a style;
/// without it the text carries no escape sequence.
pub(super) fn write_plain_or_styled(
    display: &dyn std::fmt::Display,
    hint: Option<&str>,
    #[cfg(feature = "error-backtrace")] backtrace: Option<&std::backtrace::Backtrace>,
    out: &mut impl std::fmt::Write,
    on: bool,
) -> std::fmt::Result {
    let caps = if on {
        TerminalCaps::TRUECOLOR
    } else {
        TerminalCaps::PLAIN
    };
    let rendered = sanitize(&display.to_string());
    color::write_cli_prose_highlighted(out, &rendered, palette::ERROR, caps)?;
    if let Some(hint) = hint {
        out.write_char('\n')?;
        palette::WARNING.write(out, "hint:", on)?;
        out.write_char(' ')?;
        color::write_cli_prose_highlighted(out, &sanitize(hint), palette::DIM, caps)?;
    }
    #[cfg(feature = "error-backtrace")]
    append_debug_backtrace(out, backtrace, on)?;
    Ok(())
}

/// Formats an error as a multi-line console diagnostic with a status
/// header, sanitized message, distinct source chain links, and recovery
/// hint, adapting styling to `caps`.
#[cfg_attr(
    feature = "error-backtrace",
    expect(
        clippy::too_many_arguments,
        reason = "internal diagnostic formatter passes decomposed error parts to avoid a module cycle"
    )
)]
pub(super) fn format_pretty(
    category: &str,
    remediation: ErrorRemediation,
    kind: &ErrorKind,
    display: &str,
    source: Option<&(dyn std::error::Error + 'static)>,
    hint: Option<&str>,
    #[cfg(feature = "error-backtrace")] backtrace: Option<&std::backtrace::Backtrace>,
    caps: TerminalCaps,
) -> String {
    let message = sanitize(display);
    let mut out = String::with_capacity(message.len() + 160);
    if let Err(error) = write_pretty_diagnostic(
        &mut out,
        category,
        remediation,
        kind,
        &message,
        source,
        hint,
        caps,
    ) {
        tracing::error!(%error, "unexpected failure formatting pretty SeleniumBaseError");
    }
    #[cfg(feature = "error-backtrace")]
    append_pretty_backtrace(&mut out, backtrace, caps.supports_color());
    out
}

/// Semantic badge label and terminal style for an [`ErrorRemediation`].
pub(crate) const fn remediation_badge(remediation: ErrorRemediation) -> (&'static str, Style) {
    match remediation {
        ErrorRemediation::Retry => ("[RETRY]", palette::KEYWORD),
        ErrorRemediation::RestartSession => ("[RESTART SESSION]", palette::ERROR),
        ErrorRemediation::SolveChallenge => ("[SOLVE CHALLENGE]", palette::STEP),
        ErrorRemediation::FixInput => ("[FIX INPUT]", palette::SINGLETON),
        ErrorRemediation::Terminal => ("[TERMINAL]", palette::ERROR),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal diagnostic formatter avoids an intermediate parameter struct"
)]
fn write_pretty_diagnostic(
    out: &mut String,
    category: &str,
    remediation: ErrorRemediation,
    kind: &ErrorKind,
    message: &str,
    first_source: Option<&(dyn std::error::Error + 'static)>,
    hint: Option<&str>,
    caps: TerminalCaps,
) -> std::fmt::Result {
    let on = caps.supports_color();
    append_pretty_header(out, category, remediation, kind, message, caps)?;
    append_pretty_causes(out, message.to_owned(), first_source, on)?;
    append_pretty_hint(out, hint, caps)
}

fn append_pretty_header(
    out: &mut String,
    category: &str,
    remediation: ErrorRemediation,
    kind: &ErrorKind,
    message: &str,
    caps: TerminalCaps,
) -> std::fmt::Result {
    let on = caps.supports_color();
    let (badge, badge_style) = remediation_badge(remediation);
    write!(
        out,
        "{} {} {}\n  ",
        palette::ERROR.paint("[FAIL]", on),
        palette::BANNER_LABEL.paint(format!("sbrs::{category}"), on),
        badge_style.paint(badge, on),
    )?;
    append_pretty_message(out, kind, message, caps)
}

fn append_pretty_message(
    out: &mut String,
    kind: &ErrorKind,
    message: &str,
    caps: TerminalCaps,
) -> std::fmt::Result {
    if caps.supports_color() {
        match kind {
            ErrorKind::InvalidSelector(detail) => {
                let clean_detail = sanitize(detail);
                return write!(
                    out,
                    "{} {}",
                    palette::ERROR.paint("x invalid selector:", true),
                    Style::invalid_expr().paint_for(&clean_detail, caps),
                );
            }
            ErrorKind::Parse { input, expected } => {
                let clean_expected = sanitize(expected);
                let clean_input = sanitize(input);
                return write!(
                    out,
                    "{}{}{}",
                    palette::ERROR.paint(
                        format!("x parse error: expected {clean_expected}, got '"),
                        true
                    ),
                    Style::invalid_expr().paint_for(&clean_input, caps),
                    palette::ERROR.paint("'", true),
                );
            }
            _ => {}
        }
    }
    let full = format!("x {message}");
    color::write_cli_prose_highlighted(out, &full, palette::ERROR, caps)
}

fn append_pretty_causes(
    out: &mut String,
    root_message: String,
    first_source: Option<&(dyn std::error::Error + 'static)>,
    on: bool,
) -> std::fmt::Result {
    let cause_style = Style::PLAIN.fg(Color::Yellow);
    let mut seen = vec![root_message];
    let mut current = first_source;
    for _ in 0..16 {
        let Some(source) = current else {
            break;
        };
        let cause_text = sanitize(&source.to_string());
        let duplicate = cause_text.is_empty()
            || seen
                .iter()
                .any(|prev| prev == &cause_text || prev.ends_with(&format!(": {cause_text}")));
        if !duplicate {
            write!(
                out,
                "\n  {} {}",
                palette::DIM.paint("-> caused by:", on),
                cause_style.paint(&cause_text, on),
            )?;
            seen.push(cause_text);
        }
        current = source.source();
    }
    Ok(())
}

fn append_pretty_hint(
    out: &mut String,
    hint: Option<&str>,
    caps: TerminalCaps,
) -> std::fmt::Result {
    if let Some(hint) = hint {
        let clean_hint = sanitize(hint);
        write!(
            out,
            "\n  {} ",
            palette::WARNING.paint("hint:", caps.supports_color())
        )?;
        color::write_cli_prose_highlighted(out, &clean_hint, palette::PATH, caps)?;
    }
    Ok(())
}

#[cfg(feature = "error-backtrace")]
fn append_debug_backtrace(
    out: &mut impl std::fmt::Write,
    backtrace: Option<&std::backtrace::Backtrace>,
    on: bool,
) -> std::fmt::Result {
    if let Some(backtrace) = backtrace {
        out.write_char('\n')?;
        out.write_str(&color::format_backtrace(&backtrace.to_string(), on))?;
    }
    Ok(())
}

#[cfg(feature = "error-backtrace")]
fn append_pretty_backtrace(
    out: &mut String,
    backtrace: Option<&std::backtrace::Backtrace>,
    on: bool,
) {
    if let Some(backtrace) = backtrace {
        out.push('\n');
        out.push_str(&color::format_backtrace(&backtrace.to_string(), on));
    }
}
