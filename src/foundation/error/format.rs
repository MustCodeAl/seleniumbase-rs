use std::fmt::Write as _;

use super::color::{self, Color, Style, palette, sanitize};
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
    palette::ERROR.write(out, display, on)?;
    if let Some(hint) = hint {
        out.write_char('\n')?;
        palette::WARNING.write(out, "hint:", on)?;
        out.write_char(' ')?;
        palette::DIM.write(out, hint, on)?;
    }
    #[cfg(feature = "error-backtrace")]
    append_debug_backtrace(out, backtrace, on)?;
    Ok(())
}

/// Formats an error as a multi-line console diagnostic with a status
/// header, sanitized message, distinct source chain links, and recovery
/// hint.
#[expect(
    clippy::too_many_arguments,
    reason = "internal diagnostic formatter passes decomposed error parts to avoid a module cycle"
)]
pub(super) fn format_pretty(
    category: &str,
    remediation: ErrorRemediation,
    kind: &ErrorKind,
    display: &str,
    source: Option<&(dyn std::error::Error + 'static)>,
    hint: Option<&str>,
    #[cfg(feature = "error-backtrace")] backtrace: Option<&std::backtrace::Backtrace>,
    on: bool,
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
        on,
    ) {
        tracing::error!(%error, "unexpected failure formatting pretty SeleniumBaseError");
    }
    #[cfg(feature = "error-backtrace")]
    append_pretty_backtrace(&mut out, backtrace, on);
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
    on: bool,
) -> std::fmt::Result {
    append_pretty_header(out, category, remediation, kind, message, on)?;
    append_pretty_causes(out, message.to_owned(), first_source, on)?;
    append_pretty_hint(out, hint, on)
}

fn append_pretty_header(
    out: &mut String,
    category: &str,
    remediation: ErrorRemediation,
    kind: &ErrorKind,
    message: &str,
    on: bool,
) -> std::fmt::Result {
    let (badge, badge_style) = remediation_badge(remediation);
    write!(
        out,
        "{} {} {}\n  ",
        palette::ERROR.paint("[FAIL]", on),
        palette::BANNER_LABEL.paint(format!("sbrs::{category}"), on),
        badge_style.paint(badge, on),
    )?;
    append_pretty_message(out, kind, message, on)
}

fn append_pretty_message(
    out: &mut String,
    kind: &ErrorKind,
    message: &str,
    on: bool,
) -> std::fmt::Result {
    if on {
        match kind {
            ErrorKind::InvalidSelector(detail) => {
                let clean_detail = sanitize(detail);
                return write!(
                    out,
                    "{} {}",
                    palette::ERROR.paint("x invalid selector:", true),
                    Style::invalid_expr().paint(&clean_detail, true),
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
                    Style::invalid_expr().paint(&clean_input, true),
                    palette::ERROR.paint("'", true),
                );
            }
            _ => {}
        }
    }
    write!(out, "{}", palette::ERROR.paint(format!("x {message}"), on))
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

fn append_pretty_hint(out: &mut String, hint: Option<&str>, on: bool) -> std::fmt::Result {
    if let Some(hint) = hint {
        let clean_hint = sanitize(hint);
        write!(out, "\n  {} ", palette::WARNING.paint("hint:", on))?;
        if on {
            write_styled_hint_text(out, &clean_hint)?;
        } else {
            out.push_str(&clean_hint);
        }
    }
    Ok(())
}

/// Paints hint text in `palette::PATH`, emphasizing `SB_*` and `RUST_*`
/// environment variable names with [`Style::global_var`] (bold + italic).
fn write_styled_hint_text(out: &mut String, hint: &str) -> std::fmt::Result {
    let bytes = hint.as_bytes();
    let mut seg_start = 0;
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i].is_ascii_uppercase() && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            let mut end = i;
            while end < bytes.len() && is_ident_byte(bytes[end]) {
                end += 1;
            }
            let token = &hint[i..end];
            if (token.starts_with("SB_") || token.starts_with("RUST_"))
                && color::is_env_var_name(token)
            {
                if seg_start < i {
                    palette::PATH.write(out, &hint[seg_start..i], true)?;
                }
                Style::global_var().write(out, token, true)?;
                seg_start = end;
            }
            i = end;
        } else if let Some(ch) = hint[i..].chars().next() {
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    if seg_start < hint.len() {
        palette::PATH.write(out, &hint[seg_start..], true)?;
    }
    Ok(())
}

const fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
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
