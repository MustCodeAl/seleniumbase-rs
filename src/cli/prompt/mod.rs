//! `sbrs prompt`: one short line about the installed browser, for a shell
//! prompt.
//!
//! The line names the installed Chrome's major version and whether a
//! chromedriver of that version is already at hand, such as
//! `chrome 155 ✓driver`. A shell runs it before every command line, so it
//! starts no browser and opens no connection. Versions are read from files
//! where the system keeps them ([`major_without_running`]: the `Info.plist` of
//! a macOS app, the version folder beside `chrome.exe`). A version that only
//! running the program tells (`chromedriver --version`, Chrome on Linux) is
//! remembered in a [`VersionCache`] for [`CACHE_TTL`], together with the
//! program's size and modification time, so a new download is noticed at once.
//!
//! # Examples
//!
//! ```
//! use seleniumbase_rs::cli::prompt::{DriverStatus, Marks, PromptFormat, Segment};
//!
//! let segment = Segment {
//!     browser: "chrome".to_owned(),
//!     major: 155,
//!     driver: DriverStatus::Ready,
//! };
//! let format: PromptFormat = "{browser} {major} {driver}".parse()?;
//! assert_eq!(format.render(&segment, Marks::Unicode), "chrome 155 ✓driver");
//! assert_eq!(format.render(&segment, Marks::Ascii), "chrome 155 +driver");
//! # Ok::<(), seleniumbase_rs::cli::prompt::FormatError>(())
//! ```
//!
//! [`major_without_running`]: crate::browser::driver_version::major_without_running

mod cache;
mod probe;
#[cfg(test)]
mod tests;

use std::str::FromStr;
use std::time::Duration;

pub use cache::{FileStamp, VersionCache};
pub use probe::{
    BrowserLocation, Probe, locate_browser, locate_browser_for, probe, probe_browser,
    safari_app_binary,
};

/// The line `sbrs prompt` prints when no `--format` is given.
pub const DEFAULT_FORMAT: &str = "{browser} {major} {driver}";

/// The placeholders a format may use.
pub const PLACEHOLDERS: [&str; 5] = ["browser", "major", "driver", "mark", "driver_major"];

/// How long a version read by running a program is trusted.
pub const CACHE_TTL: Duration = Duration::from_secs(10 * 60);

/// How long `--version` may take before the prompt gives up on the program.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Whether the chromedriver at hand can drive the browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverStatus {
    /// A chromedriver of the browser's major version is there.
    Ready,
    /// A chromedriver is there, of another major version.
    Mismatch {
        /// The chromedriver's major version.
        driver: u32,
    },
    /// A chromedriver is there, but its version could not be read.
    Unknown,
    /// No chromedriver was found.
    Missing,
}

/// What the prompt line is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    /// A short name of the browser: `chrome` or `chromium`.
    pub browser: String,
    /// The browser's major version.
    pub major: u32,
    /// How the chromedriver relates to the browser.
    pub driver: DriverStatus,
}

impl Segment {
    /// The chromedriver's major version, when it is known.
    #[must_use]
    pub fn driver_major(&self) -> Option<u32> {
        match self.driver {
            DriverStatus::Ready => Some(self.major),
            DriverStatus::Mismatch { driver } => Some(driver),
            DriverStatus::Unknown | DriverStatus::Missing => None,
        }
    }
}

/// The characters that mark the driver's state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Marks {
    /// `✓` ready, `✗` missing or of another version, `?` unknown.
    #[default]
    Unicode,
    /// `+` ready, `-` missing or of another version, `?` unknown, for
    /// terminals and fonts without the check marks.
    Ascii,
}

impl Marks {
    /// Glyph rendered beside a single WebDriver check outcome.
    #[must_use]
    pub const fn mark(self, status: DriverStatus) -> &'static str {
        match (self, status) {
            (Self::Unicode, DriverStatus::Ready) => "✓",
            (Self::Ascii, DriverStatus::Ready) => "+",
            (Self::Unicode, DriverStatus::Mismatch { .. } | DriverStatus::Missing) => "✗",
            (Self::Ascii, DriverStatus::Mismatch { .. } | DriverStatus::Missing) => "-",
            (_, DriverStatus::Unknown) => "?",
        }
    }
}

/// A part of a [`PromptFormat`].
#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Text(String),
    Browser,
    Major,
    Driver,
    Mark,
    DriverMajor,
}

/// A `--format` template, such as `{browser} {major} {driver}`.
///
/// The placeholders are `{browser}` (`chrome` or `chromium`), `{major}` (the
/// browser's major version), `{driver}` (the mark and the word `driver`, as in
/// `✓driver`), `{mark}` (the mark alone) and `{driver_major}` (the
/// chromedriver's major version, empty when unknown or missing). `{{` and `}}`
/// stand for literal braces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptFormat {
    pieces: Vec<Piece>,
}

impl Default for PromptFormat {
    fn default() -> Self {
        Self {
            pieces: vec![
                Piece::Browser,
                Piece::Text(" ".to_owned()),
                Piece::Major,
                Piece::Text(" ".to_owned()),
                Piece::Driver,
            ],
        }
    }
}

/// Why a `--format` template was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FormatError {
    /// A placeholder that is not one of [`PLACEHOLDERS`].
    #[error(
        "unknown placeholder {{{0}}}; use {{browser}}, {{major}}, {{driver}}, {{mark}} or \
         {{driver_major}}, and {{{{ or }}}} for a brace"
    )]
    UnknownPlaceholder(String),
    /// A `{` without its `}`.
    #[error("a {{ is not closed; write {{{{ for a literal brace")]
    Unclosed,
    /// A `}` that closes nothing.
    #[error("a }} closes nothing; write }}}} for a literal brace")]
    StrayClose,
}

impl FromStr for PromptFormat {
    type Err = FormatError;

    fn from_str(template: &str) -> Result<Self, Self::Err> {
        let mut pieces = Vec::new();
        let mut text = String::new();
        let mut chars = template.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '{' | '}' if chars.peek() == Some(&c) => {
                    chars.next();
                    text.push(c);
                }
                '{' => {
                    let mut name = String::new();
                    loop {
                        match chars.next() {
                            Some('}') => break,
                            Some(c) => name.push(c),
                            None => return Err(FormatError::Unclosed),
                        }
                    }
                    let piece = match name.as_str() {
                        "browser" => Piece::Browser,
                        "major" => Piece::Major,
                        "driver" => Piece::Driver,
                        "mark" => Piece::Mark,
                        "driver_major" => Piece::DriverMajor,
                        _ => return Err(FormatError::UnknownPlaceholder(name)),
                    };
                    if !text.is_empty() {
                        pieces.push(Piece::Text(std::mem::take(&mut text)));
                    }
                    pieces.push(piece);
                }
                '}' => return Err(FormatError::StrayClose),
                c => text.push(c),
            }
        }
        if !text.is_empty() {
            pieces.push(Piece::Text(text));
        }
        Ok(Self { pieces })
    }
}

impl PromptFormat {
    /// The line for `segment`, with the driver marked by `marks`.
    #[must_use]
    pub fn render(&self, segment: &Segment, marks: Marks) -> String {
        let mark = marks.mark(segment.driver);
        let mut line = String::new();
        for piece in &self.pieces {
            match piece {
                Piece::Text(text) => line.push_str(text),
                Piece::Browser => line.push_str(&segment.browser),
                Piece::Major => line.push_str(&segment.major.to_string()),
                Piece::Driver => {
                    line.push_str(mark);
                    line.push_str("driver");
                }
                Piece::Mark => line.push_str(mark),
                Piece::DriverMajor => {
                    if let Some(major) = segment.driver_major() {
                        line.push_str(&major.to_string());
                    }
                }
            }
        }
        line
    }
}
