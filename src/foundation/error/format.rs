use std::fmt::Write as _;

use super::color::{self, Color, Style, palette, sanitize};
use super::{ErrorKind, ErrorRemediation, SeleniumBaseError};

impl SeleniumBaseError {
    /// The `{:?}` form: the message, then the hint on its own line. With `on`
    /// set the message, the `hint:` label and the hint text each get a style;
    /// without it the text carries no escape sequence.
    pub(super) fn write_plain_or_styled(
        &self,
        out: &mut impl std::fmt::Write,
        on: bool,
    ) -> std::fmt::Result {
        palette::ERROR.write(out, self, on)?;
        if let Some(hint) = self.hint() {
            out.write_char('\n')?;
            palette::WARNING.write(out, "hint:", on)?;
            out.write_char(' ')?;
            palette::DIM.write(out, hint, on)?;
        }
        #[cfg(feature = "error-backtrace")]
        append_debug_backtrace(out, self.backtrace(), on)?;
        Ok(())
    }

    /// The `{:?}` text with colour forced on or off, for tests.
    #[cfg(test)]
    pub(super) fn debug_with_color(&self, on: bool) -> String {
        let mut text = String::new();
        if let Err(err) = self.write_plain_or_styled(&mut text, on) {
            panic!("formatting SeleniumBaseError into String failed: {err}");
        }
        text
    }

    /// Formats this error as a multi-line console diagnostic with a status
    /// header, sanitized message, distinct source chain links, and recovery
    /// hint.
    ///
    /// Pass `color = true` for ANSI styling or `color = false` for plain text
    /// without escape sequences. All dynamic text passes through
    /// [`color::sanitize`] first so untrusted page or driver
    /// data cannot inject terminal control sequences.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::SeleniumBaseError;
    ///
    /// let err = SeleniumBaseError::wait_timeout("visible #save", None);
    /// let plain = err.format_pretty(false);
    /// assert!(plain.starts_with("[FAIL] sbrs::wait_timeout [RETRY]\n"));
    /// assert!(plain.contains("  x wait timeout: visible #save\n"));
    /// assert!(plain.contains("  hint: "));
    /// ```
    #[must_use]
    pub fn format_pretty(&self, on: bool) -> String {
        use std::error::Error as _;

        let message = sanitize(&self.to_string());
        let mut out = String::with_capacity(message.len() + 160);
        if let Err(error) = write_pretty_diagnostic(
            &mut out,
            self.category(),
            self.remediation(),
            self.kind(),
            &message,
            self.source(),
            self.hint().as_deref(),
            on,
        ) {
            tracing::error!(%error, "unexpected failure formatting pretty SeleniumBaseError");
        }
        #[cfg(feature = "error-backtrace")]
        append_pretty_backtrace(&mut out, self.backtrace(), on);
        out
    }

    /// Formats this error with [`Self::format_pretty`], enabling ANSI color
    /// only when standard error allows color (`stderr_color()`).
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::SeleniumBaseError;
    ///
    /// let err = SeleniumBaseError::session_not_started();
    /// let rendered = err.pretty();
    /// assert!(rendered.contains("sbrs::session_not_started"));
    /// assert!(rendered.contains("[RESTART SESSION]"));
    /// ```
    #[must_use]
    pub fn pretty(&self) -> String {
        self.format_pretty(color::stderr_color())
    }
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
