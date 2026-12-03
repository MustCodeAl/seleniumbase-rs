//! Terminal colour for the crate's own output: one decision and one palette.
//!
//! Everything that writes coloured text for a person to read asks this module
//! two questions: the log lines of `tracing_util`, the
//! recorder's banners, the messages of `sbrs`, and later the debug prompts.
//!
//! 1. **May I colour?** [`color_allowed`] and [`use_color`] say yes only when
//!    the destination is a terminal, `NO_COLOR` is unset or empty
//!    (<https://no-color.org>) and `TERM` is not `dumb`. A pipe, a file, a CI
//!    capture and JSON logs (`SB_LOG_FORMAT=json`) therefore get plain text.
//! 2. **With what?** A [`Style`] is a foreground, a background and the
//!    attributes bold, dim and underline. The named styles in [`palette`] keep
//!    the colours in one place; the banner ones use clean, modern foreground
//!    colours that adapt cleanly to dark and light terminal backgrounds.
//!
//! Painting never decides for itself. [`Style::paint`] takes the answer to the
//! first question, so a caller that owns a stream decides once, and a test
//! forces either answer without a terminal.
//!
//! # Examples
//!
//! ```
//! use seleniumbase_rs::common::color::{palette, use_color};
//!
//! // False when standard output is piped, or when NO_COLOR is set.
//! let on = use_color(&std::io::stdout());
//! let shown = palette::BANNER_FILE.paint("login_rec.rs", on);
//! assert!(shown.contains("login_rec.rs"));
//!
//! // Forced on, it is painted with the clean banner style.
//! assert_eq!(
//!     palette::BANNER_FILE.paint("x.rs", true),
//!     "\x1b[32;1mx.rs\x1b[0m"
//! );
//! ```

use owo_colors::OwoColorize as _;
use std::ffi::OsStr;
use std::fmt::{self, Display};
use std::io::IsTerminal;

/// The escape sequence that resets every attribute.
pub const RESET: &str = "\x1b[0m";

/// Decides whether colour may be used, from the facts that matter.
///
/// `no_color` and `term` are the values of the `NO_COLOR` and `TERM`
/// environment variables, if set. An empty `NO_COLOR` does not count.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::color::color_allowed;
///
/// assert!(color_allowed(true, None, Some("xterm-256color".as_ref())));
/// assert!(!color_allowed(false, None, None), "a pipe or a file");
/// assert!(!color_allowed(true, Some("1".as_ref()), None), "NO_COLOR");
/// ```
#[must_use]
pub fn color_allowed(is_terminal: bool, no_color: Option<&OsStr>, term: Option<&OsStr>) -> bool {
    is_terminal
        && no_color.is_none_or(OsStr::is_empty)
        && term.is_none_or(|term| term != OsStr::new("dumb"))
}

/// Whether text written to `stream` should be coloured right now: it is a
/// terminal and the environment (`NO_COLOR`, `TERM`) allows colour.
///
/// `stream` is any handle that knows whether it is a terminal, usually
/// `&std::io::stdout()` or `&std::io::stderr()`.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::color::use_color;
///
/// let on = use_color(&std::io::stderr());
/// println!("colour on standard error: {on}");
/// ```
#[must_use]
pub fn use_color(stream: &impl IsTerminal) -> bool {
    let no_color = std::env::var_os("NO_COLOR");
    if no_color.as_deref().is_some_and(|v| !v.is_empty()) {
        return false;
    }
    // The `anstream` rules: CLICOLOR_FORCE (not "0") forces colour on, CLICOLOR=0 turns it off.
    if std::env::var_os("CLICOLOR_FORCE").is_some_and(|v| !v.is_empty() && v != "0") {
        return true;
    }
    if std::env::var_os("CLICOLOR").is_some_and(|v| v == "0") {
        return false;
    }
    color_allowed(
        stream.is_terminal(),
        no_color.as_deref(),
        std::env::var_os("TERM").as_deref(),
    )
}

/// Whether text written to standard error may be coloured, by the rules of
/// `anstream`: a terminal, `NO_COLOR`, `CLICOLOR`, `CLICOLOR_FORCE`, `TERM`.
#[must_use]
pub fn stderr_color() -> bool {
    anstream::AutoStream::choice(&std::io::stderr()) != anstream::ColorChoice::Never
}

/// Whether text written to standard output may be coloured, by the rules of
/// `anstream` (see [`stderr_color`]).
#[must_use]
pub fn stdout_color() -> bool {
    anstream::AutoStream::choice(&std::io::stdout()) != anstream::ColorChoice::Never
}

/// Writes `text`, which may carry escape sequences, to `raw` through
/// [`anstream::AutoStream`]: with [`anstream::ColorChoice::Never`] (or `Auto`
/// on a pipe, or with `NO_COLOR` set) the sequences are stripped, with
/// `Always` they pass.
///
/// # Errors
///
/// Returns the error of `raw`.
#[cfg(test)]
pub(crate) fn write_colored<W>(
    raw: W,
    choice: anstream::ColorChoice,
    text: impl Display,
) -> std::io::Result<()>
where
    W: anstream::stream::RawStream + anstream::stream::AsLockedWrite,
{
    use std::io::Write as _;
    let mut stream = anstream::AutoStream::new(raw, choice);
    write!(stream, "{text}")?;
    stream.flush()
}

/// Replaces every control character except newline and tab with U+FFFD.
///
/// Terminals act on escape sequences, so text that came from outside the
/// program (a page title, a server's error body) must not reach one as is.
#[must_use]
pub fn sanitize(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() && c != '\n' && c != '\t' {
                char::REPLACEMENT_CHARACTER
            } else {
                c
            }
        })
        .collect()
}

/// One of the sixteen ANSI colours, named as colorama names them
/// (`Fore.LIGHTRED_EX` is [`Color::LightRed`]).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Color {
    /// ANSI 30.
    Black,
    /// ANSI 31.
    Red,
    /// ANSI 32.
    Green,
    /// ANSI 33.
    Yellow,
    /// ANSI 34.
    Blue,
    /// ANSI 35.
    Magenta,
    /// ANSI 36.
    Cyan,
    /// ANSI 37.
    White,
    /// ANSI 90, a dark grey.
    LightBlack,
    /// ANSI 91.
    LightRed,
    /// ANSI 92.
    LightGreen,
    /// ANSI 93.
    LightYellow,
    /// ANSI 94.
    LightBlue,
    /// ANSI 95.
    LightMagenta,
    /// ANSI 96.
    LightCyan,
    /// ANSI 97.
    LightWhite,
}

impl Color {
    /// The colour as `owo_colors` names it.
    const fn owo(self) -> owo_colors::AnsiColors {
        use owo_colors::AnsiColors as A;
        match self {
            Self::Black => A::Black,
            Self::Red => A::Red,
            Self::Green => A::Green,
            Self::Yellow => A::Yellow,
            Self::Blue => A::Blue,
            Self::Magenta => A::Magenta,
            Self::Cyan => A::Cyan,
            Self::White => A::White,
            Self::LightBlack => A::BrightBlack,
            Self::LightRed => A::BrightRed,
            Self::LightGreen => A::BrightGreen,
            Self::LightYellow => A::BrightYellow,
            Self::LightBlue => A::BrightBlue,
            Self::LightMagenta => A::BrightMagenta,
            Self::LightCyan => A::BrightCyan,
            Self::LightWhite => A::BrightWhite,
        }
    }
}

/// A foreground, a background and the attributes bold, dim and underline.
///
/// Built from [`Style::PLAIN`] with the `const` builders, so a palette can be
/// made of constants:
///
/// ```
/// use seleniumbase_rs::common::color::{Color, Style};
///
/// const WARNING: Style = Style::PLAIN.fg(Color::Yellow).bold();
/// assert_eq!(WARNING.paint("slow", true), "\x1b[33;1mslow\x1b[0m");
/// assert_eq!(WARNING.paint("slow", false), "slow");
/// ```
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Style {
    fg: Option<Color>,
    bg: Option<Color>,
    bold: bool,
    dim: bool,
    underline: bool,
}

impl Style {
    /// No colour and no attribute: painting with it changes nothing.
    pub const PLAIN: Self = Self {
        fg: None,
        bg: None,
        bold: false,
        dim: false,
        underline: false,
    };

    /// This style with the foreground `color`.
    #[must_use]
    pub const fn fg(self, color: Color) -> Self {
        Self {
            fg: Some(color),
            ..self
        }
    }

    /// This style with the background `color`.
    #[must_use]
    pub const fn on(self, color: Color) -> Self {
        Self {
            bg: Some(color),
            ..self
        }
    }

    /// This style, bold.
    #[must_use]
    pub const fn bold(self) -> Self {
        Self { bold: true, ..self }
    }

    /// This style, dim (faint).
    #[must_use]
    pub const fn dim(self) -> Self {
        Self { dim: true, ..self }
    }

    /// This style, underlined.
    #[must_use]
    pub const fn underline(self) -> Self {
        Self {
            underline: true,
            ..self
        }
    }

    /// Whether the style has no colour and no attribute.
    #[must_use]
    pub const fn is_plain(self) -> bool {
        self.fg.is_none() && self.bg.is_none() && !self.bold && !self.dim && !self.underline
    }

    /// The escape sequence that starts the style (one sequence, such as
    /// `\x1b[34;106;1m`), or an empty string for [`Style::PLAIN`].
    #[must_use]
    pub fn escape(self) -> String {
        if self.is_plain() {
            return String::new();
        }
        let shown = "".style(self.owo()).to_string();
        shown.strip_suffix(RESET).unwrap_or(&shown).to_owned()
    }

    /// The same style as an [`owo_colors::Style`], which does the writing of
    /// the escape sequences. `"text".style(style.owo())` is the styled text.
    #[must_use]
    pub(crate) fn owo(self) -> owo_colors::Style {
        let mut style = owo_colors::Style::new();
        if self.bold {
            style = style.bold();
        }
        if self.dim {
            style = style.dimmed();
        }
        if self.underline {
            style = style.underline();
        }
        if let Some(color) = self.fg {
            style = style.color(color.owo());
        }
        if let Some(color) = self.bg {
            style = style.on_color(color.owo());
        }
        style
    }

    /// `text` in this style when `on` is set, else `text` as it is.
    ///
    /// `on` is the answer of [`use_color`] (or of a test). Nothing is
    /// sanitized: pass text that came from outside through [`sanitize`] first.
    #[must_use]
    pub fn paint(self, text: impl Display, on: bool) -> String {
        let mut out = String::new();
        if let Err(error) = self.write(&mut out, text, on) {
            tracing::error!(%error, "unexpected failure formatting colored output into String");
        }
        out
    }

    /// Writes `text` in this style to `out` when `on` is set, else as it is.
    ///
    /// # Errors
    ///
    /// Returns the error of `out`.
    pub fn write(self, out: &mut impl fmt::Write, text: impl Display, on: bool) -> fmt::Result {
        if on && !self.is_plain() {
            write!(out, "{}", text.style(self.owo()))
        } else {
            write!(out, "{text}")
        }
    }
}

/// The named styles.
///
/// The `BANNER_*` ones style banners across the CLI and recorder with clean,
/// modern foreground colours that adapt cleanly to dark and light terminal
/// themes; the rest colour the log lines and are for any message that means the
/// same thing.
pub mod palette {
    use super::{Color, Style};

    /// The label `* RECORDING initialized:`: bold cyan.
    pub const BANNER_LABEL: Style = Style::PLAIN.fg(Color::Cyan).bold();
    /// A file or target in a banner: bold green.
    pub const BANNER_FILE: Style = Style::PLAIN.fg(Color::Green).bold();
    /// The `>>>` and `***` that start a banner: bold yellow.
    pub const BANNER_MARK: Style = Style::PLAIN.fg(Color::Yellow).bold();
    /// Bold red emphasis used for fatal banner headers in terminal diagnostics.
    pub const BANNER_ERROR: Style = Style::PLAIN.fg(Color::Red).bold();
    /// The `>>` and `<<` around an invalid option: bold magenta.
    pub const BANNER_OPTION: Style = Style::PLAIN.fg(Color::Magenta).bold();

    /// Faint text that is context, not content: a time, a module path, a field name.
    pub const DIM: Style = Style::PLAIN.dim();
    /// A file or folder path.
    pub const PATH: Style = Style::PLAIN.fg(Color::Cyan);
    /// A test, a scenario or a step.
    pub const STEP: Style = Style::PLAIN.fg(Color::Magenta).bold();
    /// Something went wrong and the run stops.
    pub const ERROR: Style = Style::PLAIN.fg(Color::Red).bold();
    /// Something is wrong but the run goes on.
    pub const WARNING: Style = Style::PLAIN.fg(Color::Yellow).bold();
    /// Progress, or a result that was asked for.
    pub const SUCCESS: Style = Style::PLAIN.fg(Color::Green).bold();
    /// Detail that helps when something goes wrong.
    pub const DETAIL: Style = Style::PLAIN.fg(Color::Blue).bold();
    /// The finest detail.
    pub const TRACE: Style = Style::PLAIN.fg(Color::Magenta);
}

/// A banner as Python SeleniumBase prints it: `lead` in `lead_style`, then
/// `rest`, a space, and `subject` (a file name) in the file style.
///
/// ```text
/// >>> RECORDING SAVED as: recordings/login_rec.rs
/// ```
///
/// is `banner(">>>", palette::BANNER_MARK, " RECORDING SAVED as:", path, on)`:
/// only `>>>` and the path are coloured. With `on` unset the text is the
/// same without escape sequences.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::color::{banner, palette};
///
/// let plain = banner("***", palette::BANNER_MARK, " RECORDING COPIED to:", "x.rs", false);
/// assert_eq!(plain, "*** RECORDING COPIED to: x.rs");
/// ```
#[must_use]
pub fn banner(lead: &str, lead_style: Style, rest: &str, subject: &str, on: bool) -> String {
    format!(
        "{}{rest} {}",
        lead_style.paint(lead, on),
        palette::BANNER_FILE.paint(subject, on)
    )
}

static PANIC_HOOK_INSTALLED: std::sync::Once = std::sync::Once::new();

/// Installs a process-wide panic hook that formats the panic location and
/// `RUST_BACKTRACE=1` stack trace with syntax highlighting when standard error
/// supports colour (`stderr_color()`).
///
/// Safe to call multiple times: only the first call registers the hook. Control
/// characters in panic messages or frame symbols are scrubbed with [`sanitize`]
/// before reaching the terminal.
/// It replaces the hook installed before it, so a hook that must keep running (one that records
/// the panic message, as the `bdd` session's does) calls this first and then wraps it.
///
/// # Examples
///
/// ```no_run
/// seleniumbase_rs::install_panic_hook();
/// ```
pub fn install_panic_hook() {
    PANIC_HOOK_INSTALLED.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let color = stderr_color();
            eprintln!("{}", format_panic_info(info, color));
            let backtrace_on =
                std::env::var_os("RUST_BACKTRACE").is_some_and(|v| !v.is_empty() && v != "0");
            if backtrace_on {
                let backtrace = std::backtrace::Backtrace::capture();
                if backtrace.status() == std::backtrace::BacktraceStatus::Captured {
                    eprintln!("\n{}", format_backtrace(&backtrace.to_string(), color));
                }
            } else if color {
                eprintln!(
                    "\x1b[2mnote: run with `RUST_BACKTRACE=1` environment variable to display a \
                     backtrace\x1b[0m"
                );
            } else {
                eprintln!(
                    "note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace"
                );
            }
        }));
    });
}

/// Formats a raw Rust backtrace with ANSI syntax highlighting when `color` is
/// set, or returns plain sanitized text otherwise.
#[must_use]
pub fn format_backtrace(trace: &str, color: bool) -> String {
    let clean_trace = sanitize(trace);
    if !color {
        return clean_trace;
    }

    let mut out = String::with_capacity(clean_trace.len() + 512);
    for line in clean_trace.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("stack backtrace:") {
            out.push_str("\x1b[1;33mstack backtrace:\x1b[0m\n");
        } else if let Some(rest) = trimmed.strip_prefix("at ") {
            let indent_len = line.len() - trimmed.len();
            out.push_str(&line[..indent_len]);
            out.push_str("\x1b[2mat\x1b[0m ");
            format_location(rest, &mut out);
            out.push('\n');
        } else if let Some((frame_num, rest)) = parse_frame_line(trimmed) {
            let indent_len = line.len() - trimmed.len();
            out.push_str(&line[..indent_len]);
            out.push_str("\x1b[36m");
            out.push_str(frame_num);
            out.push_str(":\x1b[0m");

            let symbol_part = rest.trim_start();
            if let Some((addr, sym)) = parse_address_and_symbol(symbol_part) {
                out.push_str(" \x1b[2m");
                out.push_str(addr);
                out.push_str("\x1b[0m ");
                format_symbol(sym, &mut out);
            } else {
                out.push(' ');
                format_symbol(symbol_part, &mut out);
            }
            out.push('\n');
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !clean_trace.ends_with('\n') && out.ends_with('\n') {
        out.pop();
    }
    out
}

/// Formats a panic payload and source location, with ANSI styling when `color`
/// is set.
#[must_use]
pub fn format_panic_info(info: &std::panic::PanicHookInfo<'_>, color: bool) -> String {
    let raw_payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
        *s
    } else if let Some(s) = info.payload().downcast_ref::<String>() {
        s.as_str()
    } else {
        "Box<dyn Any>"
    };
    let payload = sanitize(raw_payload);
    let location = info
        .location()
        .map(|loc| sanitize(&format!("{}:{}:{}", loc.file(), loc.line(), loc.column())));

    if color {
        let mut msg = format!(
            "\x1b[1;31merror\x1b[0m\x1b[1m: the application panicked at \x1b[0m\x1b[1;37m'{payload}'\x1b[0m"
        );
        if let Some(loc) = location {
            msg.push_str("\n  \x1b[2mat\x1b[0m ");
            format_location(&loc, &mut msg);
        }
        msg
    } else {
        let mut msg = format!("error: the application panicked at '{payload}'");
        if let Some(loc) = location {
            msg.push_str("\n  at ");
            msg.push_str(&loc);
        }
        msg
    }
}

fn parse_frame_line(s: &str) -> Option<(&str, &str)> {
    let colon = s.find(':')?;
    let prefix = &s[..colon];
    if !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_digit()) {
        Some((prefix, &s[colon + 1..]))
    } else {
        None
    }
}

fn parse_address_and_symbol(s: &str) -> Option<(&str, &str)> {
    if s.starts_with("0x") || s.starts_with("0X") {
        let pos = s.find(" - ")?;
        return Some((&s[..pos + 2], &s[pos + 3..]));
    }
    None
}

fn format_symbol(sym: &str, out: &mut String) {
    if sym.contains("seleniumbase_rs") || sym.contains("sbrs") {
        out.push_str("\x1b[1;32m");
        out.push_str(sym);
        out.push_str("\x1b[0m");
    } else if sym.contains("tokio")
        || sym.contains("core::")
        || sym.contains("std::")
        || sym.contains("alloc::")
    {
        out.push_str("\x1b[2;34m");
        out.push_str(sym);
        out.push_str("\x1b[0m");
    } else if sym.contains("<unknown>") || sym.contains("???") {
        out.push_str("\x1b[2;37m");
        out.push_str(sym);
        out.push_str("\x1b[0m");
    } else {
        out.push_str("\x1b[37m");
        out.push_str(sym);
        out.push_str("\x1b[0m");
    }
}

fn format_location(loc: &str, out: &mut String) {
    let parts: Vec<&str> = loc.rsplitn(3, ':').collect();
    if parts.len() == 3
        && parts[0].chars().all(|c| c.is_ascii_digit())
        && parts[1].chars().all(|c| c.is_ascii_digit())
    {
        let file = parts[2];
        let line = parts[1];
        let col = parts[0];
        out.push_str("\x1b[4;36m");
        out.push_str(file);
        out.push_str("\x1b[0m");
        out.push_str("\x1b[1;33m:");
        out.push_str(line);
        out.push(':');
        out.push_str(col);
        out.push_str("\x1b[0m");
    } else if parts.len() >= 2 && parts[0].chars().all(|c| c.is_ascii_digit()) {
        let file = parts[1];
        let line = parts[0];
        out.push_str("\x1b[4;36m");
        out.push_str(file);
        out.push_str("\x1b[0m");
        out.push_str("\x1b[1;33m:");
        out.push_str(line);
        out.push_str("\x1b[0m");
    } else {
        out.push_str("\x1b[4;36m");
        out.push_str(loc);
        out.push_str("\x1b[0m");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A handle that is a file, never a terminal.
    fn not_a_terminal() -> std::fs::File {
        tempfile::tempfile().unwrap()
    }

    #[test]
    fn a_message_line_is_styled_when_forced_and_plain_otherwise() {
        let line = |on| {
            format!(
                "{} {}",
                palette::ERROR.paint("error:", on),
                palette::PATH.paint("x.rs", on)
            )
        };
        assert_eq!(line(true), "\x1b[31;1merror:\x1b[0m \x1b[36mx.rs\x1b[0m");
        assert_eq!(line(false), "error: x.rs");
    }

    #[test]
    fn a_style_is_one_escape_sequence_with_the_colours_first() {
        assert_eq!(palette::BANNER_LABEL.escape(), "\x1b[36;1m");
        assert_eq!(palette::BANNER_FILE.escape(), "\x1b[32;1m");
        assert_eq!(palette::BANNER_MARK.escape(), "\x1b[33;1m");
        assert_eq!(palette::BANNER_ERROR.escape(), "\x1b[31;1m");
        assert_eq!(palette::BANNER_OPTION.escape(), "\x1b[35;1m");
        assert_eq!(palette::STEP.escape(), "\x1b[35;1m");
        assert_eq!(palette::DIM.escape(), "\x1b[2m");
        let all = Style::PLAIN
            .bold()
            .dim()
            .underline()
            .fg(Color::LightWhite)
            .on(Color::Black);
        assert_eq!(all.escape(), "\x1b[97;40;1;2;4m");
    }

    #[test]
    fn the_plain_style_has_no_escape_and_paints_nothing() {
        assert!(Style::PLAIN.is_plain());
        assert_eq!(Style::PLAIN.escape(), "");
        assert_eq!(Style::PLAIN.paint("x", true), "x");
        assert_eq!(Style::default(), Style::PLAIN);
    }

    #[test]
    fn painting_off_gives_the_text_alone() {
        for style in [palette::BANNER_FILE, palette::ERROR, palette::DIM] {
            let plain = style.paint("text 42", false);
            assert_eq!(plain, "text 42");
            assert!(!plain.contains('\x1b'));
        }
    }

    #[test]
    fn painting_on_wraps_the_text_and_resets() {
        assert_eq!(palette::ERROR.paint("boom", true), "\x1b[31;1mboom\x1b[0m");
        assert_eq!(palette::PATH.paint(7, true), "\x1b[36m7\x1b[0m");
    }

    #[test]
    fn a_styled_text_written_through_anstream_keeps_escapes_only_when_colour_is_allowed() {
        let styled = palette::ERROR.paint("boom", true);
        assert!(styled.contains('\x1b'), "{styled:?}");
        let mut piped = Vec::new();
        write_colored(&mut piped, anstream::ColorChoice::Never, &styled).unwrap();
        assert_eq!(String::from_utf8(piped).unwrap(), "boom");
        let mut forced = Vec::new();
        write_colored(&mut forced, anstream::ColorChoice::Always, &styled).unwrap();
        assert_eq!(String::from_utf8(forced).unwrap(), styled);
    }

    #[test]
    fn a_style_is_written_by_owo_colors() {
        use owo_colors::OwoColorize as _;
        let style = palette::BANNER_FILE;
        assert_eq!(
            style.paint("x", true),
            "x".style(style.owo()).to_string(),
            "the text is what owo-colors writes for the same style"
        );
        assert!(style.paint("x", true).contains('\x1b'));
        assert_eq!(style.paint("x", false), "x");
    }

    #[test]
    fn colour_needs_a_terminal_and_no_opt_out() {
        let xterm = Some(OsStr::new("xterm-256color"));
        assert!(color_allowed(true, None, xterm));
        assert!(color_allowed(true, None, None));
        assert!(!color_allowed(false, None, xterm), "not a terminal");
        assert!(
            !color_allowed(true, Some(OsStr::new("1")), xterm),
            "NO_COLOR is set"
        );
        assert!(
            color_allowed(true, Some(OsStr::new("")), xterm),
            "an empty NO_COLOR does not count"
        );
        assert!(
            !color_allowed(true, None, Some(OsStr::new("dumb"))),
            "TERM=dumb"
        );
    }

    #[test]
    fn a_stream_that_is_not_a_terminal_never_gets_colour() {
        // Whatever NO_COLOR and TERM are in this process.
        assert!(!use_color(&not_a_terminal()));
    }

    #[test]
    fn control_characters_cannot_reach_a_terminal() {
        let hostile = "title\x1b]0;owned\x07 and \x1b[2J\nnext\tline";
        let clean = sanitize(hostile);
        assert!(
            !clean.contains('\x1b') && !clean.contains('\x07'),
            "{clean:?}"
        );
        assert!(clean.contains("\nnext\tline"), "{clean:?}");
    }

    #[test]
    fn a_banner_colours_the_lead_and_the_subject_only() {
        let painted = banner(
            ">>>",
            palette::BANNER_MARK,
            " RECORDING SAVED as:",
            "recordings/x_rec.rs",
            true,
        );
        assert_eq!(
            painted,
            "\x1b[33;1m>>>\x1b[0m RECORDING SAVED as: \x1b[32;1mrecordings/x_rec.rs\x1b[0m"
        );
        let plain = banner(
            ">>>",
            palette::BANNER_MARK,
            " RECORDING SAVED as:",
            "recordings/x_rec.rs",
            false,
        );
        assert_eq!(plain, ">>> RECORDING SAVED as: recordings/x_rec.rs");
    }

    #[test]
    fn the_initialized_banner_is_a_label_then_the_file() {
        let painted = banner(
            "* RECORDING initialized:",
            palette::BANNER_LABEL,
            "",
            "new_test.rs",
            true,
        );
        assert_eq!(
            painted,
            "\x1b[36;1m* RECORDING initialized:\x1b[0m \x1b[32;1mnew_test.rs\x1b[0m"
        );
    }

    #[test]
    fn backtrace_formatting_sanitizes_and_styles() {
        let sample = "stack backtrace:\n   0: 0x102345678 - seleniumbase_rs::run\n             at src/lib.rs:10:5\n   1: 0x102345890 - std::sys\n             at lib.rs:1:1\n\x1b]0;title\x07";
        let plain = format_backtrace(sample, false);
        assert!(!plain.contains('\x1b'));
        let colored = format_backtrace(sample, true);
        assert!(colored.contains("\x1b[1;33mstack backtrace:\x1b[0m"));
        assert!(colored.contains("\x1b[36m0:\x1b[0m"));
        assert!(colored.contains("\x1b[1;32mseleniumbase_rs::run\x1b[0m"));
        assert!(colored.contains("\x1b[4;36msrc/lib.rs\x1b[0m\x1b[1;33m:10:5\x1b[0m"));
        assert!(!colored.contains('\x07'));
    }
}
