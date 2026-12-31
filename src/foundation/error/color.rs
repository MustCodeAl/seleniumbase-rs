//! Terminal colour for the crate's own output: one decision and one palette.
//!
//! Everything that writes coloured text for a person to read asks this module
//! two questions: the log lines of `tracing_util`, the
//! recorder's banners, the messages of `sbrs`, and later the debug prompts.
//!
//! 1. **May I colour?** [`color_allowed`], [`color_allowed_with_env`],
//!    [`use_color`], and [`UseColor`] say yes only when the destination is a
//!    terminal, `NO_COLOR` is unset or empty (<https://no-color.org>),
//!    `CLICOLOR` is not `0`, and `TERM` is not `dumb` (with `CLICOLOR_FORCE`
//!    overriding TTY checks when `NO_COLOR` is unset). A pipe, a file, a CI
//!    capture and JSON logs (`SB_LOG_FORMAT=json`) therefore get plain text.
//! 2. **With what?** A [`Style`] holds optional foreground and background
//!    colours from the user's standard 16-colour terminal ANSI palette
//!    ([`Color`]) plus systematic text attributes: bold, dim, italic,
//!    underline, strikethrough, and curly underline (`\x1b[4:3m`). No RGB or
//!    theme-specific palette is hardcoded, so every colour adapts natively to
//!    the user's own terminal theme. The semantic constructors on [`Style`]
//!    (`keyword`, `singleton`, `global_var`, `inferred`, `invalid_expr`,
//!    `reassigned`, `deprecated`) and [`SemanticRole`] keep visual hierarchy
//!    consistent across library diagnostics and `sbrs`.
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

mod bat;
mod caps;
mod code_highlight;
mod highlight;
mod prose;

pub use bat::{
    BatHighlighter, SB_NO_BAT_ENV, SyntaxLanguage, find_bat, find_bat_with, format_numbered_code,
    highlight_snippet_auto, is_bat_disabled_env,
};
pub use caps::{Color, ColorLevel, TerminalCaps, ansi256_to_ansi16, rgb_to_ansi16, rgb_to_ansi256};
pub(crate) use code_highlight::scan_number;
pub use code_highlight::{highlight_gherkin, highlight_rust};
pub use highlight::{
    format_json_styled, highlight_json, highlight_markup, highlight_xml, strip_ansi,
    write_json_styled, write_styled,
};
pub use prose::{highlight_cli_prose, write_cli_prose_highlighted};

use owo_colors::OwoColorize as _;
use std::ffi::OsStr;
use std::fmt::{self, Display};
use std::io::IsTerminal;

/// The escape sequence that resets every attribute.
pub const RESET: &str = "\x1b[0m";

/// The SGR curly-underline escape sequence (`4:3`) used for invalid
/// expressions, malformed selectors, and syntax errors.
///
/// Modern terminals (Kitty, Ghostty, WezTerm, iTerm2, VTE, Windows Terminal)
/// render a curly underline in the active foreground or underline colour;
/// terminals without `4:3` support ignore this sequence while keeping the
/// surrounding error colour, and `anstream` strips it cleanly when colour is
/// disabled.
pub const UNDERCURL: &str = "\x1b[4:3m";

/// The SGR sequence (`59`) that resets an explicit underline colour back to the
/// terminal default.
pub const UNDERLINE_COLOR_RESET: &str = "\x1b[59m";

/// Policy controlling whether ANSI terminal styling is emitted.
///
/// Follows standard terminal conventions: `NO_COLOR`
/// (<https://no-color.org>), `CLICOLOR`, `CLICOLOR_FORCE`, `TERM=dumb`, and
/// TTY detection via [`anstream`].
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::color::UseColor;
///
/// assert!(UseColor::Always.resolve_stdout());
/// assert!(!UseColor::Never.resolve_stdout());
/// assert_eq!(UseColor::default(), UseColor::Auto);
/// ```
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum UseColor {
    /// Enable colour only when the destination stream is a terminal and the
    /// environment allows colour.
    #[default]
    Auto,
    /// Always emit ANSI styling sequences regardless of stream or environment.
    Always,
    /// Never emit ANSI styling sequences; degrade completely to plain text.
    Never,
}

impl UseColor {
    /// Resolves this policy against `stream`.
    #[must_use]
    pub fn resolve(self, stream: &impl IsTerminal) -> bool {
        match self {
            Self::Auto => use_color(stream),
            Self::Always => true,
            Self::Never => false,
        }
    }

    /// Resolves this policy for standard output using `anstream`'s rules.
    #[must_use]
    pub fn resolve_stdout(self) -> bool {
        match self {
            Self::Auto => stdout_color(),
            Self::Always => true,
            Self::Never => false,
        }
    }

    /// Resolves this policy for standard error using `anstream`'s rules.
    #[must_use]
    pub fn resolve_stderr(self) -> bool {
        match self {
            Self::Auto => stderr_color(),
            Self::Always => true,
            Self::Never => false,
        }
    }

    /// Converts this policy to the matching [`anstream::ColorChoice`].
    #[must_use]
    pub const fn to_anstream(self) -> anstream::ColorChoice {
        match self {
            Self::Auto => anstream::ColorChoice::Auto,
            Self::Always => anstream::ColorChoice::Always,
            Self::Never => anstream::ColorChoice::Never,
        }
    }
}

impl From<UseColor> for anstream::ColorChoice {
    fn from(choice: UseColor) -> Self {
        choice.to_anstream()
    }
}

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

/// Decides whether colour may be used across the full standard environment
/// variable matrix (`NO_COLOR`, `CLICOLOR`, `CLICOLOR_FORCE`, `TERM`).
///
/// Precedence matches `anstream` and <https://no-color.org>:
/// 1. Non-empty `NO_COLOR` always disables colour.
/// 2. Non-empty `CLICOLOR_FORCE` other than `"0"` enables colour even on pipes.
/// 3. `CLICOLOR=0` disables colour even on a terminal.
/// 4. Otherwise falls back to [`color_allowed`].
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::color::color_allowed_with_env;
///
/// assert!(!color_allowed_with_env(true, Some("1".as_ref()), None, Some("1".as_ref()), None));
/// assert!(color_allowed_with_env(false, None, None, Some("1".as_ref()), None));
/// assert!(!color_allowed_with_env(true, None, Some("0".as_ref()), None, None));
/// ```
#[must_use]
pub fn color_allowed_with_env(
    is_terminal: bool,
    no_color: Option<&OsStr>,
    clicolor: Option<&OsStr>,
    clicolor_force: Option<&OsStr>,
    term: Option<&OsStr>,
) -> bool {
    if no_color.is_some_and(|v| !v.is_empty()) {
        return false;
    }
    if clicolor_force.is_some_and(|v| !v.is_empty() && v != OsStr::new("0")) {
        return true;
    }
    if clicolor.is_some_and(|v| v == OsStr::new("0")) {
        return false;
    }
    color_allowed(is_terminal, no_color, term)
}

/// Whether text written to `stream` should be coloured right now: it is a
/// terminal and the environment (`NO_COLOR`, `CLICOLOR`, `CLICOLOR_FORCE`,
/// `TERM`) allows colour.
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
    let clicolor = std::env::var_os("CLICOLOR");
    let clicolor_force = std::env::var_os("CLICOLOR_FORCE");
    let term = std::env::var_os("TERM");
    color_allowed_with_env(
        stream.is_terminal(),
        no_color.as_deref(),
        clicolor.as_deref(),
        clicolor_force.as_deref(),
        term.as_deref(),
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

fn has_disallowed_control(text: &str) -> bool {
    // Unicode `Cc` control characters are U+0000..=U+001F, U+007F, and U+0080..=U+009F
    // (UTF-8 prefix `0xC2` followed by `0x80..=0x9F`).
    let bytes = text.as_bytes();
    let mut idx = 0;
    while idx < bytes.len() {
        let byte = bytes[idx];
        if byte < 0x20 {
            if byte != b'\n' && byte != b'\t' {
                return true;
            }
        } else if byte == 0x7f {
            return true;
        } else if byte == 0xc2
            && let Some(&next) = bytes.get(idx + 1)
            && (0x80..=0x9f).contains(&next)
        {
            return true;
        }
        idx += 1;
    }
    false
}

/// Replaces every control character except newline and tab with U+FFFD.
///
/// Terminals act on escape sequences, so text that came from outside the
/// program (a page title, a server's error body) must not reach one as is.
#[must_use]
pub fn sanitize(text: &str) -> String {
    if !has_disallowed_control(text) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() + 8);
    let mut clean_start = 0;
    for (idx, ch) in text.char_indices() {
        if ch.is_control() && ch != '\n' && ch != '\t' {
            out.push_str(&text[clean_start..idx]);
            out.push(char::REPLACEMENT_CHARACTER);
            clean_start = idx + ch.len_utf8();
        }
    }
    out.push_str(&text[clean_start..]);
    out
}

/// Semantic role for terminal text styling, mapping intent to systematic
/// typographic attributes and the user's standard terminal ANSI palette.
///
/// Use [`SemanticRole::style`] or [`Style::for_role`] instead of passing raw
/// style flags or ad-hoc escape strings.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::color::{SemanticRole, Style};
///
/// assert_eq!(SemanticRole::Keyword.style(), Style::keyword());
/// assert_eq!(SemanticRole::Deprecated.paint("--old-flag", true), "\x1b[9m--old-flag\x1b[0m");
/// assert_eq!(SemanticRole::Deprecated.paint("--old-flag", false), "--old-flag");
/// ```
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum SemanticRole {
    /// Primary commands, section headers, and action keywords (bold).
    Keyword,
    /// Canonical singletons such as browser, driver, profile, or plugin IDs (bold).
    Singleton,
    /// Global/static keys and `SB_*` environment variables (bold + italic).
    GlobalVar,
    /// Auto-detected or inferred values (standard ANSI foreground + subtle background).
    Inferred,
    /// Invalid expressions, malformed selectors, and syntax errors (ANSI red + undercurl).
    InvalidExpr,
    /// Reassigned or overridden settings (underline).
    Reassigned,
    /// Deprecated flags, legacy options, and removed items (strikethrough).
    Deprecated,
}

impl SemanticRole {
    /// Returns the canonical [`Style`] for this semantic role.
    #[must_use]
    pub const fn style(self) -> Style {
        match self {
            Self::Keyword => Style::keyword(),
            Self::Singleton => Style::singleton(),
            Self::GlobalVar => Style::global_var(),
            Self::Inferred => Style::inferred(),
            Self::InvalidExpr => Style::invalid_expr(),
            Self::Reassigned => Style::reassigned(),
            Self::Deprecated => Style::deprecated(),
        }
    }

    /// Paints `text` with this role's [`Style`] when `on` is `true`, or returns
    /// `text` unmodified when `on` is `false`.
    #[must_use]
    pub fn paint(self, text: impl Display, on: bool) -> String {
        self.style().paint(text, on)
    }
}

/// A foreground, a background, and text emphasis attributes (bold, dim,
/// italic, underline, strikethrough, and curly underline) using the user's
/// standard terminal ANSI palette.
///
/// Built from [`Style::PLAIN`] with the `const` builders or from the semantic
/// constructors ([`Style::keyword`], [`Style::singleton`],
/// [`Style::global_var`], [`Style::inferred`], [`Style::invalid_expr`],
/// [`Style::reassigned`], [`Style::deprecated`], or [`Style::for_role`]):
///
/// ```
/// use seleniumbase_rs::common::color::{Color, Style};
///
/// const WARNING: Style = Style::PLAIN.fg(Color::Yellow).bold();
/// assert_eq!(WARNING.paint("slow", true), "\x1b[33;1mslow\x1b[0m");
/// assert_eq!(WARNING.paint("slow", false), "slow");
///
/// assert!(Style::invalid_expr().paint("div[", true).contains("\x1b[4:3m"));
/// assert_eq!(Style::invalid_expr().paint("div[", false), "div[");
/// assert_eq!(Style::deprecated().paint("--legacy", true), "\x1b[9m--legacy\x1b[0m");
/// ```
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Style {
    fg: Option<Color>,
    bg: Option<Color>,
    underline_color: Option<Color>,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    strikethrough: bool,
    undercurl: bool,
}

impl Style {
    /// No colour and no attribute: painting with it changes nothing.
    pub const PLAIN: Self = Self {
        fg: None,
        bg: None,
        underline_color: None,
        bold: false,
        dim: false,
        italic: false,
        underline: false,
        strikethrough: false,
        undercurl: false,
    };

    /// Returns the canonical semantic style for `role`.
    #[must_use]
    pub const fn for_role(role: SemanticRole) -> Self {
        role.style()
    }

    /// Semantic style for primary commands, section headers, and action
    /// keywords: bold using the terminal's standard ANSI yellow.
    #[must_use]
    pub const fn keyword() -> Self {
        Self::PLAIN.fg(Color::Yellow).bold()
    }

    /// Semantic style for canonical singletons (browser names, driver names,
    /// profile and plugin IDs): bold using the terminal's standard ANSI cyan.
    /// Chain `.fg(...)` to preserve bold emphasis with another ANSI colour.
    #[must_use]
    pub const fn singleton() -> Self {
        Self::PLAIN.fg(Color::Cyan).bold()
    }

    /// Semantic style for global/static identifiers and `SB_*` environment
    /// variables: bold + italic using the terminal's standard ANSI magenta.
    /// Chain `.fg(...)` to preserve bold+italic emphasis with another ANSI colour.
    #[must_use]
    pub const fn global_var() -> Self {
        Self::PLAIN.fg(Color::Magenta).bold().italic()
    }

    /// Semantic style for auto-detected or inferred values (detected browser,
    /// matched driver milestone, auto-selected BiDi/CDP mode, fallback
    /// defaults): high-contrast foreground on subtle ANSI bright-black
    /// background, adapting natively to the user's terminal palette.
    #[must_use]
    pub const fn inferred() -> Self {
        Self::PLAIN.fg(Color::LightWhite).on(Color::LightBlack)
    }

    /// Semantic style for invalid expressions, malformed CSS/XPath selectors,
    /// and bad flags: standard ANSI red with SGR curly underline (`\x1b[4:3m`),
    /// stripped cleanly when colour is disabled.
    #[must_use]
    pub const fn invalid_expr() -> Self {
        Self::PLAIN.fg(Color::Red).undercurl()
    }

    /// Semantic style for reassigned or overridden settings (for example a CLI
    /// flag overriding an environment variable or `sbase_config.toml`):
    /// underlined on the terminal's default foreground. Chain `.fg(...)` to
    /// keep a semantic colour alongside the underline.
    #[must_use]
    pub const fn reassigned() -> Self {
        Self::PLAIN.underline()
    }

    /// Semantic style for deprecated flags, legacy options, and removed items:
    /// strikethrough (`\x1b[9m`) on the terminal's default foreground. Chain
    /// `.dim()` or `.fg(...)` to adjust prominence.
    #[must_use]
    pub const fn deprecated() -> Self {
        Self::PLAIN.strikethrough()
    }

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

    /// This style, italic.
    #[must_use]
    pub const fn italic(self) -> Self {
        Self {
            italic: true,
            ..self
        }
    }

    /// This style, underlined.
    #[must_use]
    pub const fn underline(self) -> Self {
        Self {
            underline: true,
            ..self
        }
    }

    /// This style, struck through (SGR `9`).
    #[must_use]
    pub const fn strikethrough(self) -> Self {
        Self {
            strikethrough: true,
            ..self
        }
    }

    /// This style, curly-underlined (`\x1b[4:3m`).
    #[must_use]
    pub const fn undercurl(self) -> Self {
        Self {
            undercurl: true,
            ..self
        }
    }

    /// Sets an explicit underline / undercurl colour (`\x1b[58;...m`, reset
    /// with `\x1b[59m`). Automatically downgrades or drops on terminals without
    /// coloured-undercurl support when painted with [`Self::paint_for`].
    #[must_use]
    pub const fn underline_color(self, color: Color) -> Self {
        Self {
            underline_color: Some(color),
            ..self
        }
    }

    /// Whether the style has no colour and no attribute.
    #[must_use]
    pub const fn is_plain(self) -> bool {
        self.fg.is_none()
            && self.bg.is_none()
            && self.underline_color.is_none()
            && !self.bold
            && !self.dim
            && !self.italic
            && !self.underline
            && !self.strikethrough
            && !self.undercurl
    }

    /// Whether any attribute other than `undercurl`, `underline`, or
    /// `underline_color` is set.
    const fn has_base_style(self) -> bool {
        self.fg.is_some()
            || self.bg.is_some()
            || self.bold
            || self.dim
            || self.italic
            || self.strikethrough
    }

    /// Adapts this style to the detected [`TerminalCaps`], downgrading RGB and
    /// 256-colour values to the supported [`ColorLevel`], degrading undercurl
    /// to standard underline when unsupported, and dropping underline colour
    /// when unsupported. Returns `None` when colour is disallowed.
    #[must_use]
    pub fn adapt(self, caps: TerminalCaps) -> Option<Self> {
        let level = caps.level();
        if matches!(level, ColorLevel::None) || self.is_plain() {
            return None;
        }
        let fg = self.fg.and_then(|c| c.downgrade(level));
        let bg = self.bg.and_then(|c| c.downgrade(level));
        let (underline, undercurl) = if self.undercurl {
            if caps.supports_undercurl() {
                (false, true)
            } else {
                (true, false)
            }
        } else {
            (self.underline, false)
        };
        let underline_color = if caps.supports_colored_undercurl() && (underline || undercurl) {
            self.underline_color.and_then(|c| c.downgrade(level))
        } else {
            None
        };
        let adapted = Self {
            fg,
            bg,
            underline_color,
            bold: self.bold,
            dim: self.dim,
            italic: self.italic,
            underline,
            strikethrough: self.strikethrough,
            undercurl,
        };
        (!adapted.is_plain()).then_some(adapted)
    }

    /// The escape sequence that starts the style (such as `\x1b[34;106;1m` or
    /// `\x1b[31m\x1b[4:3m`), or an empty string for [`Style::PLAIN`].
    #[must_use]
    pub fn escape(self) -> String {
        if self.is_plain() {
            return String::new();
        }
        if !self.undercurl && self.underline_color.is_none() {
            return Self::owo_escape(self.owo());
        }
        let mut seq = if self.has_base_style() || (self.underline && !self.undercurl) {
            Self::owo_escape(self.owo())
        } else {
            String::new()
        };
        if self.undercurl {
            seq.push_str(UNDERCURL);
        }
        if let Some(ul_color) = self.underline_color {
            seq.push_str(&ul_color.underline_sgr());
        }
        seq
    }

    /// The escape sequence that starts this style after adapting to `caps`, or
    /// an empty string when colour is disabled.
    #[must_use]
    pub fn escape_for(self, caps: TerminalCaps) -> String {
        self.adapt(caps).map_or_else(String::new, Self::escape)
    }

    fn owo_escape(owo: owo_colors::Style) -> String {
        let shown = "".style(owo).to_string();
        shown.strip_suffix(RESET).unwrap_or(&shown).to_owned()
    }

    /// The same style as an [`owo_colors::Style`], which does the writing of
    /// standard SGR escape sequences. `"text".style(style.owo())` is the styled
    /// text for styles without [`undercurl`](Self::undercurl) or
    /// [`underline_color`](Self::underline_color).
    #[must_use]
    pub(crate) fn owo(self) -> owo_colors::Style {
        let mut style = self.owo_without_underline();
        if self.underline && !self.undercurl {
            style = style.underline();
        }
        style
    }

    fn owo_without_underline(self) -> owo_colors::Style {
        let mut style = owo_colors::Style::new();
        if self.bold {
            style = style.bold();
        }
        if self.dim {
            style = style.dimmed();
        }
        if self.italic {
            style = style.italic();
        }
        if self.strikethrough {
            style = style.strikethrough();
        }
        if let Some(color) = self.fg {
            style = color.apply_fg(style);
        }
        if let Some(color) = self.bg {
            style = color.apply_bg(style);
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

    /// Formats `text` with ANSI escape sequences unconditionally enabled.
    #[must_use]
    pub fn paint_ansi(self, text: impl Display) -> String {
        let mut out = String::new();
        if let Err(error) = self.write(&mut out, text, /* on = */ true) {
            tracing::error!(%error, "unexpected failure formatting colored output into String");
        }
        out
    }

    /// `text` painted according to detected [`TerminalCaps`], automatically
    /// downgrading True Color RGB and coloured undercurls for the terminal.
    #[must_use]
    pub fn paint_for(self, text: impl Display, caps: TerminalCaps) -> String {
        let mut out = String::new();
        if let Err(error) = self.write_for(&mut out, text, caps) {
            tracing::error!(%error, "unexpected failure formatting capability-adapted output");
        }
        out
    }

    /// Writes `text` in this style to `out` when `on` is set, else as it is.
    ///
    /// # Errors
    ///
    /// Returns the error of `out`.
    pub fn write(self, out: &mut impl fmt::Write, text: impl Display, on: bool) -> fmt::Result {
        if !on || self.is_plain() {
            return write!(out, "{text}");
        }
        if !self.undercurl && self.underline_color.is_none() {
            return write!(out, "{}", text.style(self.owo()));
        }
        let prefix = self.escape();
        if self.underline_color.is_some() {
            write!(out, "{prefix}{text}{UNDERLINE_COLOR_RESET}{RESET}")
        } else {
            write!(out, "{prefix}{text}{RESET}")
        }
    }

    /// Writes `text` adapted to `caps` into `out`.
    ///
    /// # Errors
    ///
    /// Returns the error of `out`.
    pub fn write_for(
        self,
        out: &mut impl fmt::Write,
        text: impl Display,
        caps: TerminalCaps,
    ) -> fmt::Result {
        match self.adapt(caps) {
            Some(adapted) => adapted.write(out, text, true),
            None => write!(out, "{text}"),
        }
    }
}

/// The named styles, built strictly from the user's standard 16-colour
/// terminal ANSI palette and text attributes so every colour adapts natively
/// to dark and light terminal themes.
///
/// The `BANNER_*` constants style banners across the CLI and recorder. The
/// semantic emphasis constants (`KEYWORD`, `SINGLETON`, `GLOBAL_VAR`,
/// `INFERRED`, `INVALID_EXPR`, `REASSIGNED`, `DEPRECATED`) establish
/// typographic hierarchy across diagnostics, while `JSON_*` and `MARKUP_*`
/// highlight structured output without overpowering bold keyword or error
/// emphasis.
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

    /// Primary commands, section headers, and action keywords: bold ANSI yellow.
    pub const KEYWORD: Style = Style::keyword();
    /// Canonical singletons (browser names, driver names, profile/plugin IDs): bold ANSI cyan.
    pub const SINGLETON: Style = Style::singleton();
    /// Global/static keys and `SB_*` environment variables: bold italic ANSI magenta.
    pub const GLOBAL_VAR: Style = Style::global_var();
    /// Auto-detected or inferred values: standard ANSI bright white on subtle
    /// ANSI bright-black background, adapting natively to the terminal palette.
    pub const INFERRED: Style = Style::inferred();
    /// Invalid expressions, malformed selectors, and bad flags: standard ANSI
    /// red with curly underline (`\x1b[4:3m`).
    pub const INVALID_EXPR: Style = Style::invalid_expr();
    /// Reassigned or overridden settings: underlined on the terminal's default foreground.
    pub const REASSIGNED: Style = Style::reassigned();
    /// Deprecated flags, legacy options, and removed items: strikethrough (`\x1b[9m`).
    pub const DEPRECATED: Style = Style::deprecated();

    /// JSON object property keys (JS-object-derived): ANSI magenta.
    pub const JSON_KEY: Style = Style::PLAIN.fg(Color::Magenta);
    /// JSON string values: ANSI green.
    pub const JSON_STRING: Style = Style::PLAIN.fg(Color::Green);
    /// JSON numeric literals: ANSI cyan.
    pub const JSON_NUMBER: Style = Style::PLAIN.fg(Color::Cyan);
    /// JSON boolean literals (`true`, `false`): bold ANSI yellow keyword style.
    pub const JSON_BOOL: Style = KEYWORD;
    /// JSON `null` literal: italic ANSI yellow so it distinguishes cleanly from booleans.
    pub const JSON_NULL: Style = Style::PLAIN.fg(Color::Yellow).italic();
    /// JSON structural punctuation (`{`, `}`, `[`, `]`, `:`, `,`): dim.
    pub const JSON_PUNCTUATION: Style = DIM;

    /// XML/HTML tag names: un-bolded ANSI yellow so markup never overpowers bold keywords.
    pub const MARKUP_TAG: Style = Style::PLAIN.fg(Color::Yellow);
    /// XML/HTML attribute names: un-bolded ANSI cyan.
    pub const MARKUP_ATTR: Style = Style::PLAIN.fg(Color::Cyan);
    /// XML/HTML attribute values: un-bolded ANSI green.
    pub const MARKUP_VALUE: Style = Style::PLAIN.fg(Color::Green);
    /// XML/HTML delimiters (`<`, `>`, `</`, `/>`, `=`): dim.
    pub const MARKUP_PUNCTUATION: Style = DIM;
    /// XML/HTML comments, DOCTYPE, and declarations: dim italic.
    pub const MARKUP_COMMENT: Style = Style::PLAIN.dim().italic();
    /// XML/HTML character entities (`&amp;`, `&#39;`): un-bolded ANSI magenta.
    pub const MARKUP_ENTITY: Style = Style::PLAIN.fg(Color::Magenta);
}

/// Formats a deprecated flag, option, or symbol with [`Style::deprecated`]
/// strikethrough and an optional replacement hint.
///
/// All inputs are scrubbed with [`sanitize`].
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::color::format_deprecated;
///
/// assert_eq!(
///     format_deprecated("--legacy-mode", Some("--mode"), false),
///     "--legacy-mode (deprecated, use --mode)"
/// );
/// assert_eq!(
///     format_deprecated("--legacy-mode", None, false),
///     "--legacy-mode (deprecated)"
/// );
/// ```
#[must_use]
pub fn format_deprecated(item: &str, replacement: Option<&str>, color: bool) -> String {
    let clean_item = sanitize(item);
    let struck = Style::deprecated().paint(&clean_item, color);
    match replacement {
        Some(next) => {
            let clean_next = sanitize(next);
            format!(
                "{struck} {}",
                palette::DIM.paint(format!("(deprecated, use {clean_next})"), color),
            )
        }
        None => format!("{struck} {}", palette::DIM.paint("(deprecated)", color)),
    }
}

/// Formats a setting override diagnostic line, marking the key as a global
/// variable (when uppercase such as `SB_*`) or keyword, underlining the active
/// overridden value, and dimming the replaced value.
///
/// All inputs are scrubbed with [`sanitize`] so untrusted values cannot inject
/// escape sequences.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::color::format_setting_override;
///
/// assert_eq!(
///     format_setting_override("SB_HEADLESS", "false", "true", false),
///     "SB_HEADLESS: true (overrides false)"
/// );
/// ```
#[must_use]
pub fn format_setting_override(key: &str, previous: &str, active: &str, color: bool) -> String {
    let clean_key = sanitize(key);
    let clean_prev = sanitize(previous);
    let clean_active = sanitize(active);
    let key_style = if is_env_var_name(&clean_key) {
        Style::global_var()
    } else {
        Style::keyword()
    };
    format!(
        "{}: {} {}",
        key_style.paint(&clean_key, color),
        Style::reassigned().paint(&clean_active, color),
        palette::DIM.paint(format!("(overrides {clean_prev})"), color),
    )
}

/// Formats an auto-detected or inferred diagnostic value (`label: value`)
/// using [`Style::keyword`] for the label and [`Style::inferred`] for the
/// inferred value.
///
/// All inputs are scrubbed with [`sanitize`].
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::color::format_inferred_value;
///
/// assert_eq!(
///     format_inferred_value("browser", "chrome 134", false),
///     "browser: chrome 134"
/// );
/// ```
#[must_use]
pub fn format_inferred_value(label: &str, value: &str, color: bool) -> String {
    let clean_label = sanitize(label);
    let clean_value = sanitize(value);
    format!(
        "{}: {}",
        Style::keyword().paint(&clean_label, color),
        Style::inferred().paint(&clean_value, color),
    )
}

/// Formats an invalid expression diagnostic (`label: expr`) with bold error
/// emphasis on the label and curly-underlined [`Style::invalid_expr`] on the
/// offending expression.
///
/// All inputs are scrubbed with [`sanitize`].
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::color::format_invalid_expression;
///
/// assert_eq!(
///     format_invalid_expression("invalid selector", "div[id=", false),
///     "invalid selector: div[id="
/// );
/// ```
#[must_use]
pub fn format_invalid_expression(label: &str, expr: &str, color: bool) -> String {
    let clean_label = sanitize(label);
    let clean_expr = sanitize(expr);
    format!(
        "{}: {}",
        palette::ERROR.paint(&clean_label, color),
        Style::invalid_expr().paint(&clean_expr, color),
    )
}

/// Returns `true` when `token` looks like an uppercase environment variable
/// name such as `SB_HEADLESS` or `RUST_BACKTRACE`.
pub(crate) fn is_env_var_name(token: &str) -> bool {
    let mut chars = token.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_uppercase()
        && token.contains('_')
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

const fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_highlighted_env_var(token: &str) -> bool {
    (token.starts_with("SB_") || token.starts_with("RUST_")) && is_env_var_name(token)
}

/// Splits `text` into segments paired with whether each segment is a highlighted
/// `SB_*` or `RUST_*` environment variable name.
fn visit_env_segments<E>(
    text: &str,
    mut on_segment: impl FnMut(&str, bool) -> Result<(), E>,
) -> Result<(), E> {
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
            if is_highlighted_env_var(token) {
                if seg_start < i {
                    on_segment(&text[seg_start..i], false)?;
                }
                on_segment(token, true)?;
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
        on_segment(&text[seg_start..], false)?;
    }
    Ok(())
}

/// Writes `text` into `out`, painting surrounding segments with `base` and
/// highlighting `SB_*` and `RUST_*` environment variable names with
/// [`Style::global_var`] (bold + italic), adapted to `caps`.
///
/// # Errors
///
/// Returns any formatting error from writing to `out`.
pub fn write_env_highlighted_with(
    out: &mut impl fmt::Write,
    text: &str,
    base: Style,
    caps: TerminalCaps,
) -> fmt::Result {
    if !caps.supports_color() {
        return out.write_str(text);
    }
    visit_env_segments(text, |segment, is_env| {
        let style = if is_env { Style::global_var() } else { base };
        style.write_for(out, segment, caps)
    })
}

/// Appends `text` into `out`, painting surrounding segments with `base` and
/// highlighting `SB_*` and `RUST_*` environment variable names with
/// [`Style::global_var`] (bold + italic), adapted to `caps`.
pub fn push_env_highlighted_with(out: &mut String, text: &str, base: Style, caps: TerminalCaps) {
    if !caps.supports_color() {
        out.push_str(text);
        return;
    }
    let Ok(()) = visit_env_segments::<std::convert::Infallible>(text, |segment, is_env| {
        let style = if is_env { Style::global_var() } else { base };
        out.push_str(&style.paint_for(segment, caps));
        Ok(())
    });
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
            use std::io::Write as _;

            let color = stderr_color();
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(stderr, "{}", format_panic_info(info, color));
            let backtrace_on =
                std::env::var_os("RUST_BACKTRACE").is_some_and(|v| !v.is_empty() && v != "0");
            if backtrace_on {
                let backtrace = std::backtrace::Backtrace::capture();
                if backtrace.status() == std::backtrace::BacktraceStatus::Captured {
                    let _ = writeln!(
                        stderr,
                        "\n{}",
                        format_backtrace(&backtrace.to_string(), color)
                    );
                }
            } else if color {
                let _ = writeln!(
                    stderr,
                    "\x1b[2mnote: run with `RUST_BACKTRACE=1` environment variable to display a \
                     backtrace\x1b[0m"
                );
            } else {
                let _ = writeln!(
                    stderr,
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
        tempfile::tempfile().expect("create temp file")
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
        write_colored(&mut piped, anstream::ColorChoice::Never, &styled)
            .expect("write colored should succeed");
        assert_eq!(String::from_utf8(piped).expect("decode UTF-8"), "boom");
        let mut forced = Vec::new();
        write_colored(&mut forced, anstream::ColorChoice::Always, &styled)
            .expect("write colored should succeed");
        assert_eq!(String::from_utf8(forced).expect("decode UTF-8"), styled);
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

    #[test]
    fn semantic_styles_emit_expected_ansi_attributes_and_degrade_to_plain() {
        // Keyword: bold standard ANSI yellow.
        assert_eq!(
            Style::keyword().paint("doctor", true),
            "\x1b[33;1mdoctor\x1b[0m"
        );
        assert_eq!(Style::keyword().paint("doctor", false), "doctor");

        // Singleton: bold standard ANSI cyan, composable with any ANSI colour.
        assert_eq!(
            Style::singleton().paint("chrome", true),
            "\x1b[36;1mchrome\x1b[0m"
        );
        assert_eq!(
            Style::singleton().fg(Color::Green).paint("shield", true),
            "\x1b[32;1mshield\x1b[0m"
        );
        assert_eq!(Style::singleton().paint("chrome", false), "chrome");

        // Global / static / env var: bold + italic standard ANSI magenta, composable.
        assert_eq!(
            Style::global_var().paint("SB_HEADLESS", true),
            "\x1b[35;1;3mSB_HEADLESS\x1b[0m"
        );
        assert_eq!(
            Style::global_var().fg(Color::Blue).paint("SB_PORT", true),
            "\x1b[34;1;3mSB_PORT\x1b[0m"
        );
        assert_eq!(
            Style::global_var().paint("SB_HEADLESS", false),
            "SB_HEADLESS"
        );

        // Inferred value: standard terminal ANSI bright white on subtle ANSI bright-black bg.
        let inferred = Style::inferred().paint("auto-cdp", true);
        assert_eq!(inferred, "\x1b[97;100mauto-cdp\x1b[0m");
        assert_eq!(Style::inferred().paint("auto-cdp", false), "auto-cdp");

        // Invalid expression: standard ANSI red + SGR 4:3 curly underline.
        let invalid = Style::invalid_expr().paint("div[id=", true);
        assert_eq!(invalid, "\x1b[31m\x1b[4:3mdiv[id=\x1b[0m");
        assert_eq!(Style::invalid_expr().escape(), "\x1b[31m\x1b[4:3m");
        assert_eq!(Style::invalid_expr().paint("div[id=", false), "div[id=");

        // Standalone undercurl without foreground colour.
        assert_eq!(Style::PLAIN.undercurl().escape(), UNDERCURL);
        assert_eq!(
            Style::PLAIN.undercurl().paint("x", true),
            "\x1b[4:3mx\x1b[0m"
        );
        assert!(!Style::PLAIN.undercurl().is_plain());
        assert!(!Style::PLAIN.italic().is_plain());
        assert!(!Style::PLAIN.strikethrough().is_plain());

        // Reassigned / overridden value: underline, composable with fg.
        assert_eq!(
            Style::reassigned().paint("headed", true),
            "\x1b[4mheaded\x1b[0m"
        );
        assert_eq!(
            Style::reassigned().fg(Color::Cyan).paint("headed", true),
            "\x1b[36;4mheaded\x1b[0m"
        );
        assert_eq!(Style::reassigned().paint("headed", false), "headed");

        // Deprecated flag / legacy item: strikethrough (SGR 9), composable with dim/fg.
        assert_eq!(
            Style::deprecated().paint("--old-flag", true),
            "\x1b[9m--old-flag\x1b[0m"
        );
        assert_eq!(
            Style::deprecated().dim().paint("--old-flag", true),
            "\x1b[2;9m--old-flag\x1b[0m"
        );
        assert_eq!(Style::deprecated().paint("--old-flag", false), "--old-flag");

        // Typed SemanticRole dispatch matches constructors.
        assert_eq!(Style::for_role(SemanticRole::Keyword), Style::keyword());
        assert_eq!(Style::for_role(SemanticRole::Singleton), Style::singleton());
        assert_eq!(
            Style::for_role(SemanticRole::GlobalVar),
            Style::global_var()
        );
        assert_eq!(Style::for_role(SemanticRole::Inferred), Style::inferred());
        assert_eq!(
            Style::for_role(SemanticRole::InvalidExpr),
            Style::invalid_expr()
        );
        assert_eq!(
            Style::for_role(SemanticRole::Reassigned),
            Style::reassigned()
        );
        assert_eq!(
            Style::for_role(SemanticRole::Deprecated),
            Style::deprecated()
        );
        assert_eq!(
            SemanticRole::Deprecated.paint("--legacy", true),
            "\x1b[9m--legacy\x1b[0m"
        );
    }

    #[test]
    fn anstream_strips_undercurl_strikethrough_and_ansi_bg_when_never() {
        let combined = format!(
            "{} {} {} {} {} {} {}",
            Style::keyword().paint("cmd", true),
            Style::singleton().paint("chromium", true),
            Style::global_var().paint("SB_BROWSER", true),
            Style::inferred().paint("bidi", true),
            Style::invalid_expr().paint("div[", true),
            Style::reassigned().paint("true", true),
            Style::deprecated().paint("--old", true),
        );
        assert!(combined.contains(UNDERCURL), "{combined:?}");
        assert!(combined.contains("\x1b[97;100m"), "{combined:?}");
        assert!(combined.contains("\x1b[9m"), "{combined:?}");

        let mut stripped = Vec::new();
        write_colored(&mut stripped, UseColor::Never.to_anstream(), &combined)
            .expect("write colored should succeed");
        assert_eq!(
            String::from_utf8(stripped).expect("decode UTF-8"),
            "cmd chromium SB_BROWSER bidi div[ true --old"
        );

        let mut kept = Vec::new();
        write_colored(&mut kept, UseColor::Always.to_anstream(), &combined)
            .expect("write colored should succeed");
        assert_eq!(String::from_utf8(kept).expect("decode UTF-8"), combined);
    }

    #[test]
    fn use_color_and_env_matrix_respect_no_color_clicolor_and_force() {
        let xterm = Some(OsStr::new("xterm-256color"));
        let one = Some(OsStr::new("1"));
        let zero = Some(OsStr::new("0"));
        let empty = Some(OsStr::new(""));

        // NO_COLOR beats CLICOLOR_FORCE and TTY.
        assert!(!color_allowed_with_env(true, one, None, one, xterm));
        // Empty NO_COLOR does not disable colour.
        assert!(color_allowed_with_env(true, empty, None, None, xterm));
        // CLICOLOR_FORCE=1 forces colour on pipes; CLICOLOR_FORCE=0 does not.
        assert!(color_allowed_with_env(false, None, None, one, xterm));
        assert!(!color_allowed_with_env(false, None, None, zero, xterm));
        // CLICOLOR=0 turns colour off on a terminal.
        assert!(!color_allowed_with_env(true, None, zero, None, xterm));
        // TERM=dumb disables colour when not forced.
        assert!(!color_allowed_with_env(
            true,
            None,
            None,
            None,
            Some(OsStr::new("dumb"))
        ));

        // UseColor policy resolution against a non-terminal handle.
        let file = not_a_terminal();
        assert!(UseColor::Always.resolve(&file));
        assert!(!UseColor::Never.resolve(&file));
        assert!(UseColor::Always.resolve_stdout());
        assert!(!UseColor::Never.resolve_stdout());
        assert!(UseColor::Always.resolve_stderr());
        assert!(!UseColor::Never.resolve_stderr());
        assert_eq!(
            anstream::ColorChoice::from(UseColor::Never),
            anstream::ColorChoice::Never
        );
        assert_eq!(
            anstream::ColorChoice::from(UseColor::Always),
            anstream::ColorChoice::Always
        );
        assert_eq!(
            anstream::ColorChoice::from(UseColor::Auto),
            anstream::ColorChoice::Auto
        );
    }

    #[test]
    fn semantic_diagnostic_helpers_sanitize_and_style() {
        let override_colored = format_setting_override("SB_HEADLESS", "false", "true", true);
        assert!(override_colored.contains("\x1b[35;1;3mSB_HEADLESS\x1b[0m"));
        assert!(override_colored.contains("\x1b[4mtrue\x1b[0m"));
        assert!(override_colored.contains("\x1b[2m(overrides false)\x1b[0m"));
        assert_eq!(
            format_setting_override("SB_HEADLESS", "false", "true", false),
            "SB_HEADLESS: true (overrides false)"
        );

        let flag_override = format_setting_override("headless", "false", "true", true);
        assert!(flag_override.contains("\x1b[33;1mheadless\x1b[0m"));

        let inferred_colored = format_inferred_value("driver", "chromedriver 134", true);
        assert!(inferred_colored.contains("\x1b[33;1mdriver\x1b[0m"));
        assert!(inferred_colored.contains("\x1b[97;100mchromedriver 134\x1b[0m"));
        assert_eq!(
            format_inferred_value("driver", "chromedriver 134", false),
            "driver: chromedriver 134"
        );

        let deprecated_colored = format_deprecated("--old", Some("--new"), true);
        assert!(deprecated_colored.contains("\x1b[9m--old\x1b[0m"));
        assert!(deprecated_colored.contains("\x1b[2m(deprecated, use --new)\x1b[0m"));
        assert_eq!(
            format_deprecated("--old", Some("--new"), false),
            "--old (deprecated, use --new)"
        );
        assert_eq!(
            format_deprecated("--old", None, false),
            "--old (deprecated)"
        );

        let invalid_colored = format_invalid_expression("selector", "div[id=\x1b[2J", true);
        assert!(invalid_colored.contains(UNDERCURL));
        assert!(!invalid_colored.contains("\x1b[2J"));
        assert_eq!(
            format_invalid_expression("selector", "div[id=", false),
            "selector: div[id="
        );
    }

    #[test]
    fn truecolor_rgb_and_colored_undercurl_degrade_gracefully_across_terminal_caps() {
        let rich = Style::PLAIN
            .fg(Color::Rgb(255, 85, 85))
            .on(Color::Rgb(30, 40, 50))
            .undercurl()
            .underline_color(Color::Rgb(255, 85, 85));

        // True Color terminal: emits 24-bit fg, 24-bit bg, 4:3 undercurl, 58;2 underline colour, and 59 reset.
        let tc = rich.paint_for("div[", TerminalCaps::TRUECOLOR);
        assert!(tc.contains("38;2;255;85;85"), "{tc:?}");
        assert!(tc.contains("48;2;30;40;50"), "{tc:?}");
        assert!(tc.contains(UNDERCURL), "{tc:?}");
        assert!(tc.contains("\x1b[58;2;255;85;85m"), "{tc:?}");
        assert!(tc.ends_with("\x1b[59m\x1b[0m"), "{tc:?}");
        assert_eq!(strip_ansi(&tc), "div[");

        // 256-colour terminal without undercurl: downgrades RGB to 256-colour and undercurl to plain underline.
        let c256 = rich.paint_for("div[", TerminalCaps::ANSI256);
        assert!(c256.contains("38;5;"), "{c256:?}");
        assert!(c256.contains("48;5;"), "{c256:?}");
        assert!(!c256.contains("38;2;"), "{c256:?}");
        assert!(!c256.contains(UNDERCURL), "{c256:?}");
        assert!(!c256.contains("\x1b[58;"), "{c256:?}");
        assert_eq!(strip_ansi(&c256), "div[");

        // Basic 16-colour ANSI terminal: downgrades RGB to 16-colour ANSI + standard underline.
        let c16 = rich.paint_for("div[", TerminalCaps::ANSI16);
        assert!(c16.contains("\x1b["), "{c16:?}");
        assert!(!c16.contains("38;2;") && !c16.contains("38;5;"), "{c16:?}");
        assert!(!c16.contains(UNDERCURL), "{c16:?}");
        assert_eq!(strip_ansi(&c16), "div[");

        // Plain / piped / NO_COLOR: zero escape sequences.
        let plain = rich.paint_for("div[", TerminalCaps::PLAIN);
        assert_eq!(plain, "div[");
        assert!(!plain.contains('\x1b'));

        // anstream strips 24-bit RGB and coloured undercurl sequences cleanly when Never.
        let mut stripped = Vec::new();
        write_colored(&mut stripped, anstream::ColorChoice::Never, &tc)
            .expect("write colored should succeed");
        assert_eq!(String::from_utf8(stripped).expect("decode UTF-8"), "div[");
    }

    #[test]
    fn write_env_highlighted_with_emphasizes_sb_and_rust_vars() {
        let mut plain = String::new();
        write_env_highlighted_with(
            &mut plain,
            "invalid SB_BROWSER and RUST_LOG=debug",
            Style::PLAIN,
            TerminalCaps::PLAIN,
        )
        .expect("write env highlighted with should succeed");
        assert_eq!(plain, "invalid SB_BROWSER and RUST_LOG=debug");

        let mut colored = String::new();
        write_env_highlighted_with(
            &mut colored,
            "invalid SB_BROWSER and RUST_LOG=debug",
            Style::PLAIN,
            TerminalCaps::ANSI16,
        )
        .expect("write env highlighted with should succeed");
        assert!(
            colored.contains("\x1b[35;1;3mSB_BROWSER\x1b[0m"),
            "{colored:?}"
        );
        assert!(
            colored.contains("\x1b[35;1;3mRUST_LOG\x1b[0m"),
            "{colored:?}"
        );
        assert_eq!(
            strip_ansi(&colored),
            "invalid SB_BROWSER and RUST_LOG=debug"
        );
    }
}
