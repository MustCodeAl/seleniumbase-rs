use std::fmt::Write as _;

use super::color::{self, Color, Style, palette, sanitize};
use super::{ErrorRemediation, SeleniumBaseError};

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
        append_pretty_header(&mut out, self.category(), self.remediation(), &message, on);
        append_pretty_causes(&mut out, message, self.source(), on);
        append_pretty_hint(&mut out, self.hint().as_deref(), on);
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
