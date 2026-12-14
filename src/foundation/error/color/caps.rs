//! Terminal colour types, capability detection, and graceful degradation.
//!
//! Defines [`Color`], [`ColorLevel`], and [`TerminalCaps`] so styling adapts
//! natively to the user's standard 16-colour terminal ANSI palette while
//! supporting True Color (24-bit RGB), 256-colour, and curly-underline
//! extensions (`\x1b[4:3m`, `\x1b[58;...m`) on modern terminal emulators
//! (`iTerm2`, `Alacritty`, `WezTerm`, `Kitty`, `Ghostty`, `Warp`, `VS Code`,
//! `Windows Terminal`, `VTE`, and `COLORTERM=truecolor|24bit`).
//!
//! All detection routes through [`TerminalCaps::detect_with`], taking an
//! injectable environment lookup so tests remain pure and deterministic without
//! mutating process-wide environment variables.

use std::ffi::{OsStr, OsString};
use std::io::IsTerminal;

/// Maximum colour fidelity supported by a terminal stream.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[non_exhaustive]
pub enum ColorLevel {
    /// No ANSI escape sequences (pipe, `NO_COLOR`, `CLICOLOR=0`, `TERM=dumb`).
    #[default]
    None,
    /// Standard 16-colour ANSI palette (`30..37`, `90..97`, `40..47`, `100..107`).
    Ansi16,
    /// Extended 256-colour xterm palette (`38;5;n`, `48;5;n`, `58;5;n`).
    Ansi256,
    /// Full 24-bit True Color RGB (`38;2;r;g;b`, `48;2;r;g;b`, `58;2;r;g;b`).
    TrueColor,
}

/// A terminal colour: one of the sixteen standard theme-adaptive ANSI colours
/// (named as colorama names them, e.g. `Fore.LIGHTRED_EX` is
/// [`Color::LightRed`]), an xterm-256 index, or a 24-bit True Color RGB value.
///
/// Built-in semantic styles always use the 16 standard ANSI variants so colours
/// adapt natively to the user's terminal theme. Explicit [`Color::Rgb`] and
/// [`Color::Ansi256`] values downgrade automatically via [`Color::downgrade`]
/// on lower-capability terminals.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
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
    /// Extended xterm-256 palette index (`0..=255`).
    Ansi256(u8),
    /// 24-bit True Color RGB (`38;2;r;g;b`, `48;2;r;g;b`, `58;2;r;g;b`).
    Rgb(u8, u8, u8),
}

impl Color {
    /// Downgrades this colour to fit within `level`, returning `None` for
    /// [`ColorLevel::None`].
    ///
    /// Standard 16-colour ANSI variants pass through unchanged on every colour
    /// level so they always stay adapted to the user's terminal theme.
    #[must_use]
    pub fn downgrade(self, level: ColorLevel) -> Option<Self> {
        match level {
            ColorLevel::None => None,
            ColorLevel::TrueColor => Some(self),
            ColorLevel::Ansi256 => match self {
                Self::Rgb(r, g, b) => Some(Self::Ansi256(rgb_to_ansi256(r, g, b))),
                other => Some(other),
            },
            ColorLevel::Ansi16 => match self {
                Self::Rgb(r, g, b) => Some(rgb_to_ansi16(r, g, b)),
                Self::Ansi256(idx) => Some(ansi256_to_ansi16(idx)),
                other => Some(other),
            },
        }
    }

    /// Standard ANSI 0..=15 palette index, or `None` for `Ansi256` / `Rgb`.
    const fn ansi_index(self) -> Option<u8> {
        match self {
            Self::Black => Some(0),
            Self::Red => Some(1),
            Self::Green => Some(2),
            Self::Yellow => Some(3),
            Self::Blue => Some(4),
            Self::Magenta => Some(5),
            Self::Cyan => Some(6),
            Self::White => Some(7),
            Self::LightBlack => Some(8),
            Self::LightRed => Some(9),
            Self::LightGreen => Some(10),
            Self::LightYellow => Some(11),
            Self::LightBlue => Some(12),
            Self::LightMagenta => Some(13),
            Self::LightCyan => Some(14),
            Self::LightWhite => Some(15),
            Self::Ansi256(_) | Self::Rgb(_, _, _) => None,
        }
    }

    /// Applies this colour as foreground on an `owo_colors::Style`.
    pub(super) fn apply_fg(self, style: owo_colors::Style) -> owo_colors::Style {
        match self {
            Self::Ansi256(idx) => style.color(owo_colors::XtermColors::from(idx)),
            Self::Rgb(r, g, b) => style.truecolor(r, g, b),
            ansi => style.color(ansi.owo_ansi()),
        }
    }

    /// Applies this colour as background on an `owo_colors::Style`.
    pub(super) fn apply_bg(self, style: owo_colors::Style) -> owo_colors::Style {
        match self {
            Self::Ansi256(idx) => style.on_color(owo_colors::XtermColors::from(idx)),
            Self::Rgb(r, g, b) => style.on_truecolor(r, g, b),
            ansi => style.on_color(ansi.owo_ansi()),
        }
    }

    /// Formats this colour as an SGR underline-colour sequence (`\x1b[58;...m`).
    pub(super) fn underline_sgr(self) -> String {
        match self {
            Self::Rgb(r, g, b) => format!("\x1b[58;2;{r};{g};{b}m"),
            Self::Ansi256(idx) => format!("\x1b[58;5;{idx}m"),
            ansi => {
                let idx = ansi.ansi_index().unwrap_or(7);
                format!("\x1b[58;5;{idx}m")
            }
        }
    }

    /// The standard ANSI colour as `owo_colors` names it.
    const fn owo_ansi(self) -> owo_colors::AnsiColors {
        use owo_colors::AnsiColors as A;
        match self {
            Self::Black => A::Black,
            Self::Red => A::Red,
            Self::Green => A::Green,
            Self::Yellow => A::Yellow,
            Self::Blue => A::Blue,
            Self::Magenta => A::Magenta,
            Self::Cyan => A::Cyan,
            Self::White | Self::Ansi256(_) | Self::Rgb(_, _, _) => A::White,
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

/// Detected terminal styling capabilities for a stream.
///
/// Combines [`ColorLevel`] with curly-underline (`\x1b[4:3m`) and
/// coloured-undercurl (`\x1b[58;...m`) support so [`super::Style::paint_for`]
/// can downgrade True Color RGB and coloured undercurls cleanly on older
/// terminals while emitting rich styling on modern emulators.
///
/// # Examples
///
/// ```
/// use std::ffi::OsString;
/// use seleniumbase_rs::common::color::{ColorLevel, TerminalCaps};
///
/// let caps = TerminalCaps::detect_with(true, |key| match key {
///     "COLORTERM" => Some(OsString::from("truecolor")),
///     _ => None,
/// });
/// assert_eq!(caps.level(), ColorLevel::TrueColor);
/// assert!(caps.supports_truecolor());
/// assert!(caps.supports_colored_undercurl());
/// ```
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct TerminalCaps {
    level: ColorLevel,
    undercurl: bool,
    colored_undercurl: bool,
}

impl TerminalCaps {
    /// No colour or underline styling capability (plain text output).
    pub const PLAIN: Self = Self {
        level: ColorLevel::None,
        undercurl: false,
        colored_undercurl: false,
    };

    /// Standard 16-colour ANSI terminal without curly-underline extensions.
    pub const ANSI16: Self = Self {
        level: ColorLevel::Ansi16,
        undercurl: false,
        colored_undercurl: false,
    };

    /// 256-colour terminal without True Color or coloured-undercurl extensions.
    pub const ANSI256: Self = Self {
        level: ColorLevel::Ansi256,
        undercurl: false,
        colored_undercurl: false,
    };

    /// Full True Color terminal with curly-underline and coloured-undercurl support.
    pub const TRUECOLOR: Self = Self {
        level: ColorLevel::TrueColor,
        undercurl: true,
        colored_undercurl: true,
    };

    /// Constructs explicit terminal capabilities for tests or manual overrides.
    #[must_use]
    pub const fn new(level: ColorLevel, undercurl: bool, colored_undercurl: bool) -> Self {
        Self {
            level,
            undercurl,
            colored_undercurl,
        }
    }

    /// Maximum supported colour level.
    #[must_use]
    pub const fn level(self) -> ColorLevel {
        self.level
    }

    /// Whether any ANSI colour output is permitted.
    #[must_use]
    pub const fn supports_color(self) -> bool {
        !matches!(self.level, ColorLevel::None)
    }

    /// Whether 256-colour SGR sequences (`38;5;n` / `48;5;n`) are supported.
    #[must_use]
    pub const fn supports_256(self) -> bool {
        matches!(self.level, ColorLevel::Ansi256 | ColorLevel::TrueColor)
    }

    /// Whether 24-bit True Color RGB (`38;2;r;g;b` / `48;2;r;g;b`) is supported.
    #[must_use]
    pub const fn supports_truecolor(self) -> bool {
        matches!(self.level, ColorLevel::TrueColor)
    }

    /// Whether SGR curly underline (`\x1b[4:3m`) is supported.
    #[must_use]
    pub const fn supports_undercurl(self) -> bool {
        self.undercurl
    }

    /// Whether SGR underline colour (`\x1b[58;...m` / `\x1b[59m`) is supported.
    #[must_use]
    pub const fn supports_colored_undercurl(self) -> bool {
        self.colored_undercurl
    }

    /// Detects capabilities for `stream` using the current process environment.
    #[must_use]
    pub fn detect(stream: &impl IsTerminal) -> Self {
        Self::detect_with(stream.is_terminal(), |key| std::env::var_os(key))
    }

    /// Detects capabilities for standard output.
    #[must_use]
    pub fn detect_stdout() -> Self {
        Self::detect(&std::io::stdout())
    }

    /// Detects capabilities for standard error.
    #[must_use]
    pub fn detect_stderr() -> Self {
        Self::detect(&std::io::stderr())
    }

    /// Detects terminal capabilities from `is_terminal` and an injectable
    /// environment variable lookup `env`.
    ///
    /// Precedence matches <https://no-color.org> and `anstream`:
    /// 1. Non-empty `NO_COLOR` always yields [`TerminalCaps::PLAIN`].
    /// 2. Non-empty `CLICOLOR_FORCE` other than `"0"` forces colour on even for pipes.
    /// 3. `CLICOLOR=0` disables colour unless forced.
    /// 4. Non-TTY streams and `TERM=dumb` degrade to [`TerminalCaps::PLAIN`] unless forced.
    /// 5. Known True Color emulators (`iTerm.app`, `Alacritty`, `WezTerm`,
    ///    `Kitty`, `Ghostty`, `WarpTerminal`, `vscode`, `WT_SESSION`,
    ///    `VTE_VERSION`) and `COLORTERM=truecolor|24bit` yield
    ///    [`ColorLevel::TrueColor`] with undercurl support.
    /// 6. `TERM=*256color*` and `TERM_PROGRAM=Apple_Terminal` yield
    ///    [`ColorLevel::Ansi256`].
    /// 7. Any other live terminal falls back to [`ColorLevel::Ansi16`].
    #[must_use]
    pub fn detect_with<F>(is_terminal: bool, mut env: F) -> Self
    where
        F: FnMut(&str) -> Option<OsString>,
    {
        if is_non_empty(env("NO_COLOR").as_deref()) {
            return Self::PLAIN;
        }
        let forced = is_truthy_force(env("CLICOLOR_FORCE").as_deref());
        if !forced && env("CLICOLOR").as_deref() == Some(OsStr::new("0")) {
            return Self::PLAIN;
        }
        if !is_terminal && !forced {
            return Self::PLAIN;
        }
        let term = env_string(&mut env, "TERM");
        if !forced && term.as_deref() == Some("dumb") {
            return Self::PLAIN;
        }

        if has_truecolor_env(&mut env, term.as_deref()) {
            return Self::TRUECOLOR;
        }
        if has_256_color_env(&mut env, term.as_deref()) {
            return Self::ANSI256;
        }
        Self::ANSI16
    }
}

fn is_non_empty(val: Option<&OsStr>) -> bool {
    val.is_some_and(|v| !v.is_empty())
}

fn is_truthy_force(val: Option<&OsStr>) -> bool {
    val.is_some_and(|v| !v.is_empty() && v != OsStr::new("0"))
}

fn env_string<F>(env: &mut F, key: &str) -> Option<String>
where
    F: FnMut(&str) -> Option<OsString>,
{
    env(key).map(|v| v.to_string_lossy().into_owned())
}

fn has_truecolor_env<F>(env: &mut F, term: Option<&str>) -> bool
where
    F: FnMut(&str) -> Option<OsString>,
{
    if let Some(colorterm) = env_string(env, "COLORTERM") {
        let lower = colorterm.to_ascii_lowercase();
        if lower == "truecolor" || lower == "24bit" {
            return true;
        }
    }

    if let Some(program) = env_string(env, "TERM_PROGRAM") {
        let lower = program.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "iterm.app"
                | "wezterm"
                | "alacritty"
                | "ghostty"
                | "warpterminal"
                | "vscode"
                | "hyper"
                | "rio"
                | "tabby"
        ) {
            return true;
        }
    }

    for marker in [
        "ITERM_SESSION_ID",
        "ALACRITTY_WINDOW_ID",
        "ALACRITTY_SOCKET",
        "WEZTERM_EXECUTABLE",
        "WEZTERM_PANE",
        "KITTY_WINDOW_ID",
        "GHOSTTY_RESOURCES_DIR",
        "WT_SESSION",
        "VTE_VERSION",
    ] {
        if is_non_empty(env(marker).as_deref()) {
            return true;
        }
    }

    if let Some(term) = term {
        let lower = term.to_ascii_lowercase();
        if lower.contains("truecolor")
            || lower.contains("24bit")
            || lower.contains("direct")
            || lower.contains("kitty")
            || lower.contains("alacritty")
            || lower.contains("wezterm")
            || lower.contains("ghostty")
        {
            return true;
        }
    }

    false
}

fn has_256_color_env<F>(env: &mut F, term: Option<&str>) -> bool
where
    F: FnMut(&str) -> Option<OsString>,
{
    if let Some(program) = env_string(env, "TERM_PROGRAM")
        && program.eq_ignore_ascii_case("apple_terminal")
    {
        return true;
    }
    term.is_some_and(|t| t.to_ascii_lowercase().contains("256color"))
}

/// The 6-level xterm colour cube coordinates (`0..=5 -> channel value`).
const CUBE_LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

/// Canonical reference RGB coordinates for the 16 standard ANSI colours, used
/// only when downgrading explicit `Color::Rgb` or `Color::Ansi256` values on
/// terminals limited to 16 colours.
const ANSI16_TABLE: [(Color, [u8; 3]); 16] = [
    (Color::Black, [0, 0, 0]),
    (Color::Red, [128, 0, 0]),
    (Color::Green, [0, 128, 0]),
    (Color::Yellow, [128, 128, 0]),
    (Color::Blue, [0, 0, 128]),
    (Color::Magenta, [128, 0, 128]),
    (Color::Cyan, [0, 128, 128]),
    (Color::White, [192, 192, 192]),
    (Color::LightBlack, [128, 128, 128]),
    (Color::LightRed, [255, 0, 0]),
    (Color::LightGreen, [0, 255, 0]),
    (Color::LightYellow, [255, 255, 0]),
    (Color::LightBlue, [0, 0, 255]),
    (Color::LightMagenta, [255, 0, 255]),
    (Color::LightCyan, [0, 255, 255]),
    (Color::LightWhite, [255, 255, 255]),
];

fn rgb_dist_sq(a: [u8; 3], b: [u8; 3]) -> u32 {
    let dr = u32::from(a[0].abs_diff(b[0]));
    let dg = u32::from(a[1].abs_diff(b[1]));
    let db = u32::from(a[2].abs_diff(b[2]));
    dr * dr + dg * dg + db * db
}

fn nearest_cube_idx(channel: u8) -> u8 {
    let mut best_idx: u8 = 0;
    let mut best_diff = u8::MAX;
    for (idx, level) in CUBE_LEVELS.iter().enumerate() {
        let diff = channel.abs_diff(*level);
        if diff < best_diff {
            best_diff = diff;
            if let Ok(narrow) = u8::try_from(idx) {
                best_idx = narrow;
            }
        }
    }
    best_idx
}

/// Maps a 24-bit RGB colour to its nearest xterm-256 palette index (`16..=255`).
#[must_use]
pub fn rgb_to_ansi256(r: u8, g: u8, b: u8) -> u8 {
    let target = [r, g, b];
    let ri = nearest_cube_idx(r);
    let gi = nearest_cube_idx(g);
    let bi = nearest_cube_idx(b);
    let cube_rgb = [
        CUBE_LEVELS[usize::from(ri)],
        CUBE_LEVELS[usize::from(gi)],
        CUBE_LEVELS[usize::from(bi)],
    ];
    let cube_idx = 16 + 36 * ri + 6 * gi + bi;
    let cube_dist = rgb_dist_sq(target, cube_rgb);

    let avg = (u16::from(r) + u16::from(g) + u16::from(b)) / 3;
    let gray_step = avg.saturating_sub(8) / 10;
    let gray_k = u8::try_from(gray_step.min(23)).unwrap_or(23);
    let gray_level = 8 + 10 * gray_k;
    let gray_dist = rgb_dist_sq(target, [gray_level, gray_level, gray_level]);

    if gray_dist < cube_dist {
        232 + gray_k
    } else {
        cube_idx
    }
}

/// Maps a 24-bit RGB colour to its nearest standard 16-colour ANSI [`Color`].
#[must_use]
pub fn rgb_to_ansi16(r: u8, g: u8, b: u8) -> Color {
    let target = [r, g, b];
    let mut best_color = Color::White;
    let mut best_dist = u32::MAX;
    for (color, rgb) in ANSI16_TABLE {
        let dist = rgb_dist_sq(target, rgb);
        if dist < best_dist {
            best_dist = dist;
            best_color = color;
        }
    }
    best_color
}

/// Maps an xterm-256 colour index to its nearest standard 16-colour ANSI [`Color`].
#[must_use]
pub fn ansi256_to_ansi16(index: u8) -> Color {
    if let Some((color, _)) = ANSI16_TABLE.get(usize::from(index)) {
        return *color;
    }
    if index >= 232 {
        let gray = 8 + (index - 232) * 10;
        return rgb_to_ansi16(gray, gray, gray);
    }
    let offset = index - 16;
    let r = CUBE_LEVELS[usize::from(offset / 36)];
    let g = CUBE_LEVELS[usize::from((offset % 36) / 6)];
    let b = CUBE_LEVELS[usize::from(offset % 6)];
    rgb_to_ansi16(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detect(is_tty: bool, vars: &[(&str, &str)]) -> TerminalCaps {
        TerminalCaps::detect_with(is_tty, |key| {
            vars.iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| OsString::from(v))
        })
    }

    #[test]
    fn detects_iterm2_alacritty_wezterm_kitty_ghostty_warp_and_colorterm() {
        for case in [
            vec![("TERM_PROGRAM", "iTerm.app")],
            vec![("ITERM_SESSION_ID", "w0t0p0:123")],
            vec![("TERM_PROGRAM", "Alacritty")],
            vec![("ALACRITTY_WINDOW_ID", "42")],
            vec![("ALACRITTY_SOCKET", "/tmp/alacritty.sock")],
            vec![("TERM_PROGRAM", "WezTerm")],
            vec![("WEZTERM_EXECUTABLE", "/usr/bin/wezterm")],
            vec![("WEZTERM_PANE", "0")],
            vec![("KITTY_WINDOW_ID", "1")],
            vec![("TERM_PROGRAM", "ghostty")],
            vec![("GHOSTTY_RESOURCES_DIR", "/Applications/Ghostty.app")],
            vec![("TERM_PROGRAM", "WarpTerminal")],
            vec![("TERM_PROGRAM", "vscode")],
            vec![("WT_SESSION", "abc-123")],
            vec![("COLORTERM", "truecolor")],
            vec![("COLORTERM", "24bit")],
        ] {
            let caps = detect(true, &case);
            assert_eq!(caps.level(), ColorLevel::TrueColor, "{case:?}");
            assert!(caps.supports_truecolor(), "{case:?}");
            assert!(caps.supports_256(), "{case:?}");
            assert!(caps.supports_undercurl(), "{case:?}");
            assert!(caps.supports_colored_undercurl(), "{case:?}");
        }
    }

    #[test]
    fn detects_256_color_and_16_color_fallbacks() {
        let xterm256 = detect(true, &[("TERM", "xterm-256color")]);
        assert_eq!(xterm256.level(), ColorLevel::Ansi256);
        assert!(xterm256.supports_256());
        assert!(!xterm256.supports_truecolor());
        assert!(!xterm256.supports_colored_undercurl());

        let apple = detect(true, &[("TERM_PROGRAM", "Apple_Terminal")]);
        assert_eq!(apple.level(), ColorLevel::Ansi256);

        let basic = detect(true, &[("TERM", "xterm")]);
        assert_eq!(basic.level(), ColorLevel::Ansi16);
        assert!(basic.supports_color());
        assert!(!basic.supports_256());
        assert!(!basic.supports_truecolor());
    }

    #[test]
    fn respects_no_color_clicolor_clicolor_force_dumb_and_pipes() {
        assert_eq!(
            detect(true, &[("COLORTERM", "truecolor"), ("NO_COLOR", "1")]),
            TerminalCaps::PLAIN
        );
        assert_eq!(
            detect(true, &[("COLORTERM", "truecolor"), ("CLICOLOR", "0")]),
            TerminalCaps::PLAIN
        );
        assert_eq!(
            detect(false, &[("COLORTERM", "truecolor")]),
            TerminalCaps::PLAIN
        );
        assert_eq!(detect(true, &[("TERM", "dumb")]), TerminalCaps::PLAIN);

        // CLICOLOR_FORCE=1 enables colour on pipes, while NO_COLOR still wins.
        assert_eq!(
            detect(
                false,
                &[("CLICOLOR_FORCE", "1"), ("COLORTERM", "truecolor")]
            ),
            TerminalCaps::TRUECOLOR
        );
        assert_eq!(
            detect(
                false,
                &[
                    ("CLICOLOR_FORCE", "1"),
                    ("NO_COLOR", "1"),
                    ("COLORTERM", "truecolor")
                ]
            ),
            TerminalCaps::PLAIN
        );
    }

    #[test]
    fn downgrades_rgb_to_256_and_16_colors_cleanly() {
        assert_eq!(rgb_to_ansi256(255, 0, 0), 196);
        assert_eq!(rgb_to_ansi256(0, 255, 0), 46);
        assert_eq!(rgb_to_ansi256(0, 0, 255), 21);
        assert_eq!(rgb_to_ansi16(255, 40, 40), Color::LightRed);
        assert_eq!(rgb_to_ansi16(0, 220, 220), Color::LightCyan);
        assert_eq!(ansi256_to_ansi16(196), Color::LightRed);
        assert_eq!(ansi256_to_ansi16(2), Color::Green);
    }
}
