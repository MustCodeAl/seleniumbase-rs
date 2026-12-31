//! Structured CLI error reporting and panic hooks for `sbrs`, `sbrs-mcp`, and `sbrs-dev`
//! powered by [`jdx_err`].
//!
//! [`Failure::of`] reads any error and keeps what a person needs: the message, a code that names
//! the kind of failure (`sbrs::element_not_found`), the hint of the first `SeleniumBaseError` in
//! the chain as the help line, and the causes the message does not already say. [`render`] draws
//! it; [`print()`] writes it to standard error.
//!
//! Colour follows the rules of the rest of the command line (`TerminalCaps::detect_stderr`: a
//! terminal, no `NO_COLOR`, `TERM` not `dumb`). With none, and always when standard error is a
//! pipe or a file, the report is plain ASCII and its lines are not wrapped, so a log or a test
//! can search it. The exit status is not decided here: it stays
//! `rich_helper::exit_code_for`.
//!
//! A command line the parser refuses keeps the page of the command and the `error:` line under
//! it (see `failure.rs`); this is the report of a command that ran and failed.

use std::borrow::Cow;
use std::error::Error;
use std::fmt;
use std::io::IsTerminal;
use std::sync::Once;

use jdx_err::{
    ColorChoice, Diagnostic, DiagnosticExt as _, Mode, PanicHook, RenderLimits, Renderer, Report,
    UnicodeChoice,
};
use seleniumbase_rs::cli::scripts::rich_helper::sanitize;
use seleniumbase_rs::common::color::{Color, RESET, Style, TerminalCaps, highlight_cli_prose};
use seleniumbase_rs::{ErrorRemediation, SeleniumBaseError};

/// The width a report wraps at on a terminal that does not say how wide it is.
pub(crate) const DEFAULT_WIDTH: usize = 80;

/// The code of an error that is neither a `SeleniumBaseError` nor an I/O error.
const GENERIC_CODE: &str = "error";

/// Whether a rendered report emits ANSI colour and box-drawing glyphs or plain ASCII.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColorMode {
    /// Plain ASCII with zero ANSI escape sequences (pipes, logs, `NO_COLOR`).
    Plain,
    /// Terminal ANSI colours and Unicode box-drawing characters.
    Colored,
}

impl ColorMode {
    pub(crate) fn from_caps(caps: TerminalCaps) -> Self {
        if caps.supports_color() {
            Self::Colored
        } else {
            Self::Plain
        }
    }
}

/// Installs the CLI [`jdx_err::PanicHook`] once per process.
///
/// Honours `NO_COLOR`, `TERM=dumb`, and non-TTY standard error by disabling ANSI colours when
/// colour is unavailable, so piped logs and tests never receive stray escape sequences.
pub(crate) fn install_panic_hook() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let caps = TerminalCaps::detect_stderr();
        let color = if caps.supports_color() {
            ColorChoice::Always
        } else {
            ColorChoice::Never
        };
        PanicHook::new()
            .app(env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"))
            .color(color)
            .install();
    });
}

/// An error as [`jdx_err::Diagnostic`] reads it: a message, a code, a help line, and causes.
///
/// Only the first link of the chain has a code and a help line; the links under it are the
/// causes the message above does not already contain.
#[derive(Debug)]
pub(crate) struct Failure {
    message: String,
    code: Option<String>,
    remediation: Option<ErrorRemediation>,
    help: Option<String>,
    cause: Option<Box<Failure>>,
}

impl Failure {
    /// The failure `error` is, for the program `program` (`sbrs`, `sbrs_mcp`, or `sbrs_dev`,
    /// the start of the code).
    pub(crate) fn of(program: &str, error: &(dyn Error + 'static)) -> Self {
        let summary = error.to_string();
        let mut said = vec![summary.clone()];
        let mut causes = Vec::new();
        let mut next = error.source();
        while let Some(inner) = next {
            let text = inner.to_string();
            if !text.is_empty() && !said.iter().any(|line| line.contains(&text)) {
                said.push(text.clone());
                causes.push(text);
            }
            next = inner.source();
        }
        let cause = causes.into_iter().rev().fold(None, |below, text| {
            Some(Box::new(Self {
                message: sanitize(&text),
                code: None,
                remediation: None,
                help: None,
                cause: below,
            }))
        });
        let own = own_error(error);
        Self {
            message: sanitize(&summary),
            code: Some(format!("{program}::{}", kind(error, own))),
            remediation: own.map(SeleniumBaseError::remediation),
            help: own
                .and_then(SeleniumBaseError::hint)
                .map(|hint| sanitize(&hint)),
            cause,
        }
    }

    fn styled(&self, caps: TerminalCaps) -> Self {
        let code = self.code.as_ref().map(|code| match self.remediation {
            Some(remediation) => {
                format!("{code}{RESET} {}", remediation_tag(remediation, caps))
            }
            None => code.clone(),
        });
        Self {
            message: highlight_cli_prose(&self.message, Style::PLAIN, caps),
            code,
            remediation: self.remediation,
            help: self
                .help
                .as_deref()
                .map(|help| highlight_cli_prose(help, Style::PLAIN, caps)),
            cause: self
                .cause
                .as_deref()
                .map(|cause| Box::new(cause.styled(caps))),
        }
    }
}

fn remediation_tag(remediation: ErrorRemediation, caps: TerminalCaps) -> String {
    let (label, style) = match remediation {
        ErrorRemediation::Retry => ("[retry]", Style::PLAIN.fg(Color::Yellow).bold()),
        ErrorRemediation::RestartSession => {
            ("[restart session]", Style::PLAIN.fg(Color::Red).bold())
        }
        ErrorRemediation::SolveChallenge => {
            ("[solve challenge]", Style::PLAIN.fg(Color::Magenta).bold())
        }
        ErrorRemediation::FixInput => ("[fix input]", Style::PLAIN.fg(Color::Cyan).bold()),
        ErrorRemediation::Terminal | _ => ("[terminal]", Style::PLAIN.dim()),
    };
    style.paint_for(label, caps)
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for Failure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause
            .as_deref()
            .map(|cause| cause as &(dyn Error + 'static))
    }
}

impl Diagnostic for Failure {
    fn code(&self) -> Option<Cow<'_, str>> {
        self.code.as_deref().map(Cow::Borrowed)
    }

    fn help(&self) -> Option<Cow<'_, str>> {
        self.help.as_deref().map(Cow::Borrowed)
    }
}

/// The first `SeleniumBaseError` in `error`'s chain of causes, `error` itself included.
fn own_error<'a>(error: &'a (dyn Error + 'static)) -> Option<&'a SeleniumBaseError> {
    let mut next = Some(error);
    while let Some(current) = next {
        if let Some(own) = current.downcast_ref::<SeleniumBaseError>() {
            return Some(own);
        }
        next = current.source();
    }
    None
}

/// The word after `program::` in the code: the category of the library's error, `io` for an
/// I/O error, `error` for anything else.
fn kind(error: &(dyn Error + 'static), own: Option<&SeleniumBaseError>) -> &'static str {
    match own {
        Some(own) => own.category(),
        None if error.is::<std::io::Error>() => "io",
        None => GENERIC_CODE,
    }
}

/// The width of the terminal as `COLUMNS` says it, else 80.
fn terminal_width() -> usize {
    let parsed = match std::env::var("COLUMNS") {
        Ok(columns) => match columns.trim().parse::<usize>() {
            Ok(width) => Some(width),
            Err(error) => {
                tracing::debug!(%error, columns = %columns, "ignoring invalid COLUMNS width");
                None
            }
        },
        Err(std::env::VarError::NotPresent) => None,
        Err(error) => {
            tracing::debug!(%error, "ignoring unreadable COLUMNS variable");
            None
        }
    };
    match parsed {
        Some(columns) => columns.clamp(40, 200),
        None => DEFAULT_WIDTH,
    }
}

/// Builds a [`jdx_err::Report`] carrying the sanitized error code, cause chain, and help text.
pub(crate) fn diagnostic_report(program: &str, error: &(dyn Error + 'static)) -> Report {
    Failure::of(program, error).into_report()
}

fn renderer_for(mode: ColorMode, render_mode: Mode) -> Renderer {
    let (color, unicode, escape_control_chars) = match mode {
        ColorMode::Colored => (ColorChoice::Always, UnicodeChoice::Always, false),
        ColorMode::Plain => (ColorChoice::Never, UnicodeChoice::Never, true),
    };
    Renderer::new()
        .mode(render_mode)
        .color(color)
        .unicode(unicode)
        .hyperlinks(false)
        .limits(RenderLimits {
            escape_control_chars,
            ..RenderLimits::default()
        })
}

fn wrap_plain_line(line: &str, width: usize, out: &mut String) {
    if line.len() <= width {
        out.push_str(line);
        out.push('\n');
        return;
    }
    let indent_len = line.len() - line.trim_start_matches(' ').len();
    let cont_indent = " ".repeat((indent_len + 2).min(width.saturating_sub(8)));
    let mut current = " ".repeat(indent_len);
    for word in line.split_whitespace() {
        let sep = usize::from(!current.trim_start().is_empty());
        if current.len() + sep + word.len() > width && !current.trim_start().is_empty() {
            out.push_str(&current);
            out.push('\n');
            current.clear();
            current.push_str(&cont_indent);
        } else if sep == 1 {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.is_empty() {
        out.push_str(&current);
        out.push('\n');
    }
}

fn wrap_rendered(text: &str, width: usize) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    for line in text.lines() {
        wrap_plain_line(line, width, &mut out);
    }
    out
}

/// `failure` drawn as a report: with colour when [`ColorMode::Colored`], else in plain ASCII.
/// It wraps at `wrap_at` columns when that is given and keeps every line whole when it is not.
pub(crate) fn render(failure: &Failure, mode: ColorMode, wrap_at: Option<usize>) -> String {
    let styled = (mode == ColorMode::Colored).then(|| failure.styled(TerminalCaps::ANSI16));
    let target = styled.as_ref().unwrap_or(failure);
    let rendered = renderer_for(mode, Mode::Friendly).render_diagnostic(target);
    let mut text = match (mode, wrap_at) {
        (ColorMode::Plain, Some(width)) => wrap_rendered(&rendered, width),
        _ => rendered,
    };
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// Prints the report of `error` to standard error: coloured on a terminal, plain and unwrapped
/// anywhere else. When `RUST_BACKTRACE` is active, renders verbose backtrace context via [`jdx_err`].
pub(crate) fn print(program: &str, error: &(dyn Error + 'static)) {
    let caps = TerminalCaps::detect_stderr();
    let mode = ColorMode::from_caps(caps);
    let wrap_at = std::io::stderr().is_terminal().then(terminal_width);
    if std::env::var("RUST_BACKTRACE")
        .map(|v| v != "0")
        .unwrap_or(false)
    {
        install_panic_hook();
        let report = diagnostic_report(program, error);
        let mut rendered = renderer_for(mode, Mode::Verbose).render(&report);
        if !rendered.ends_with('\n') {
            rendered.push('\n');
        }
        anstream::eprint!("{rendered}");
    } else {
        anstream::eprint!("{}", render(&Failure::of(program, error), mode, wrap_at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An error with a cause below it, as `anyhow`/`eyre`-style wrappers make.
    #[derive(Debug)]
    struct Wrapped(SeleniumBaseError);

    impl fmt::Display for Wrapped {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("could not open the page")
        }
    }

    impl Error for Wrapped {
        fn source(&self) -> Option<&(dyn Error + 'static)> {
            Some(&self.0)
        }
    }

    fn plain(error: &(dyn Error + 'static)) -> String {
        render(&Failure::of("sbrs", error), ColorMode::Plain, None)
    }

    #[test]
    fn a_library_error_shows_its_category_as_the_code_and_its_hint_as_help() {
        let text = plain(&SeleniumBaseError::element_not_found("#buy"));

        assert!(text.contains("sbrs::element_not_found"), "{text}");
        assert!(
            text.contains("element not found: #buy (strategy: css selector)"),
            "{text}"
        );
        assert!(
            text.contains("help: Nothing on the page matched the css selector `#buy`"),
            "{text}"
        );
    }

    #[test]
    fn the_report_of_a_pipe_is_plain_ascii_on_whole_lines() {
        let hint_error = SeleniumBaseError::element_not_found("#buy");
        let text = plain(&hint_error);

        assert!(text.is_ascii(), "{text}");
        assert!(!text.contains('\x1b'), "{text}");
        assert!(text.ends_with('\n'), "{text:?}");
        let help = text
            .lines()
            .find(|line| line.contains("help:"))
            .expect("a help line");
        assert!(
            help.len() > 120,
            "a long hint stays on one line when nothing wraps it: {help}"
        );
    }

    #[test]
    fn a_terminal_gets_colour_and_a_wrapped_report() {
        let failure = Failure::of("sbrs", &SeleniumBaseError::element_not_found("#buy"));

        let coloured = render(&failure, ColorMode::Colored, Some(60));

        assert!(coloured.contains('\x1b'), "{coloured:?}");
        assert!(coloured.contains("sbrs::element_not_found"), "{coloured:?}");
        let uncoloured = render(&failure, ColorMode::Plain, Some(60));
        assert!(!uncoloured.contains('\x1b'), "{uncoloured:?}");
        assert!(
            uncoloured.lines().all(|line| line.len() <= 60),
            "wrapped at 60 columns:\n{uncoloured}"
        );
    }

    #[test]
    fn a_cause_the_message_does_not_say_gets_its_own_line_under_it() {
        let error = Wrapped(SeleniumBaseError::navigation("https://a.test", "dns"));

        let text = plain(&error);

        assert!(text.contains("could not open the page"), "{text}");
        assert!(
            text.contains("navigation to 'https://a.test' failed: dns"),
            "{text}"
        );
        assert!(
            text.contains("sbrs::navigation"),
            "the code is the kind of the library's error further down the chain:\n{text}"
        );
        assert!(
            text.contains("help: Check that 'https://a.test' is spelled right"),
            "the hint comes from the library's error further down the chain:\n{text}"
        );
    }

    #[test]
    fn the_plain_report_is_the_code_the_message_the_cause_and_the_help() {
        let inner = SeleniumBaseError::navigation("https://a.test", "dns");
        let help = inner.hint().expect("a navigation error has a hint");
        let error = Wrapped(inner);

        let text = plain(&error);

        assert_eq!(
            text.trim_end(),
            format!(
                "error[sbrs::navigation]: could not open the page\n  caused by: navigation to \
                 'https://a.test' failed: dns\n  help: {help}"
            )
        );
    }

    #[test]
    fn a_cause_the_message_already_contains_is_not_repeated() {
        let error = SeleniumBaseError::from(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "settings.toml is missing",
        ));

        let text = plain(&error);

        assert_eq!(
            text.matches("settings.toml is missing").count(),
            1,
            "{text}"
        );
        assert!(text.contains("sbrs::io"), "{text}");
    }

    #[test]
    fn an_io_error_and_a_plain_error_have_codes_of_their_own() {
        let io = std::io::Error::from(std::io::ErrorKind::NotFound);
        assert!(plain(&io).contains("sbrs::io"));

        let other: Box<dyn Error> = "plain text".into();
        let text = plain(other.as_ref());
        assert!(text.contains("sbrs::error"), "{text}");
        assert!(text.contains("plain text"), "{text}");
        assert!(
            !text.contains("help:"),
            "a plain message has no help: {text}"
        );
    }

    #[test]
    fn the_code_starts_with_the_program() {
        let failure = Failure::of("sbrs_mcp", &SeleniumBaseError::invalid_config("bad"));
        let text = render(&failure, ColorMode::Plain, None);

        assert!(text.contains("sbrs_mcp::invalid_config"), "{text}");
    }

    #[test]
    fn an_escape_sequence_in_the_message_cannot_reach_the_terminal() {
        let error = SeleniumBaseError::invalid_config("bad \x1b[31mred\x1b[0m value");

        let text = plain(&error);

        assert!(!text.contains('\x1b'), "{text:?}");
        assert!(
            text.contains("bad \u{fffd}[31mred\u{fffd}[0m value"),
            "{text:?}"
        );
    }

    #[test]
    fn diagnostic_report_carries_sanitized_causes_and_help() {
        install_panic_hook();
        let error = Wrapped(SeleniumBaseError::navigation(
            "https://a.test",
            "dns \x1b[31mfail\x1b[0m",
        ));
        let rendered = renderer_for(ColorMode::Plain, Mode::Verbose)
            .render(&diagnostic_report("sbrs", &error));

        assert!(!rendered.contains('\x1b'), "{rendered:?}");
        assert!(rendered.contains("could not open the page"), "{rendered}");
        assert!(rendered.contains("sbrs::navigation"), "{rendered}");
        assert!(
            rendered.contains("dns \u{fffd}[31mfail\u{fffd}[0m"),
            "{rendered:?}"
        );
        assert!(
            rendered.contains("Check that 'https://a.test' is spelled right"),
            "{rendered}"
        );
    }

    #[test]
    fn colored_report_highlights_cli_tokens_and_remediation_without_changing_plain_mode() {
        let error =
            SeleniumBaseError::assertion_failed("the browser holds no cookie named 'cf_clearance'");
        let failure = Failure::of("sbrs", &error);
        let colored = render(&failure, ColorMode::Colored, Some(88));
        assert!(
            colored.contains("\x1b[32m'cf_clearance'\x1b[0m"),
            "{colored:?}"
        );
        assert!(colored.contains("[terminal]"), "{colored:?}");

        let fix_input = Failure::of(
            "sbrs",
            &SeleniumBaseError::unsupported("add --cdp or --uc for https://nowsecure.nl"),
        );
        let colored_fix = render(&fix_input, ColorMode::Colored, Some(88));
        assert!(colored_fix.contains("[fix input]"), "{colored_fix:?}");
        assert!(
            colored_fix.contains("\x1b[36;1m--cdp\x1b[0m"),
            "{colored_fix:?}"
        );
        assert!(
            colored_fix.contains("\x1b[36;4mhttps://nowsecure.nl\x1b[0m"),
            "{colored_fix:?}"
        );

        let plain_fix = render(&fix_input, ColorMode::Plain, None);
        assert!(!plain_fix.contains('\x1b'));
        assert!(!plain_fix.contains("[fix input]"));
    }
}
