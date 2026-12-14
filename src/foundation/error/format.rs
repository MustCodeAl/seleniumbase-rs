use std::fmt::Write as _;

#[cfg(feature = "error-backtrace")]
use super::color;
use super::color::{Color, Style, palette, sanitize};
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
pub(super) fn format_pretty(
    category: &str,
    remediation: ErrorRemediation,
    display: &str,
    source: Option<&(dyn std::error::Error + 'static)>,
    hint: Option<&str>,
    #[cfg(feature = "error-backtrace")] backtrace: Option<&std::backtrace::Backtrace>,
    on: bool,
) -> String {
    let message = sanitize(display);
    let mut out = String::with_capacity(message.len() + 160);
    append_pretty_header(&mut out, category, remediation, &message, on);
    append_pretty_causes(&mut out, message, source, on);
    append_pretty_hint(&mut out, hint, on);
    #[cfg(feature = "error-backtrace")]
    append_pretty_backtrace(&mut out, backtrace, on);
    out
}

/// Semantic badge label and terminal style for an [`ErrorRemediation`].
pub(crate) const fn remediation_badge(remediation: ErrorRemediation) -> (&'static str, Style) {
    match remediation {
        ErrorRemediation::Retry => ("[RETRY]", palette::WARNING),
        ErrorRemediation::RestartSession => ("[RESTART SESSION]", palette::ERROR),
        ErrorRemediation::SolveChallenge => ("[SOLVE CHALLENGE]", palette::STEP),
        ErrorRemediation::FixInput => ("[FIX INPUT]", palette::BANNER_LABEL),
        ErrorRemediation::Terminal => ("[TERMINAL]", palette::ERROR),
    }
}

fn append_pretty_header(
    out: &mut String,
    category: &str,
    remediation: ErrorRemediation,
    message: &str,
    on: bool,
) {
    let (badge, badge_style) = remediation_badge(remediation);
    let _ = write!(
        out,
        "{} {} {}\n  {}",
        palette::ERROR.paint("[FAIL]", on),
        palette::BANNER_LABEL.paint(format!("sbrs::{category}"), on),
        badge_style.paint(badge, on),
        palette::ERROR.paint(format!("x {message}"), on),
    );
}

fn append_pretty_causes(
    out: &mut String,
    root_message: String,
    first_source: Option<&(dyn std::error::Error + 'static)>,
    on: bool,
) {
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
            let _ = write!(
                out,
                "\n  {} {}",
                palette::DIM.paint("-> caused by:", on),
                cause_style.paint(&cause_text, on),
            );
            seen.push(cause_text);
        }
        current = source.source();
    }
}

fn append_pretty_hint(out: &mut String, hint: Option<&str>, on: bool) {
    if let Some(hint) = hint {
        let clean_hint = sanitize(hint);
        let _ = write!(
            out,
            "\n  {} {}",
            palette::WARNING.paint("hint:", on),
            palette::PATH.paint(&clean_hint, on),
        );
    }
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
