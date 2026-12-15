//! Core value types shared between engine configuration and browser helpers.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::SeleniumBaseError;

/// An HTTP or SOCKS proxy, with optional credentials.
///
/// Parsed from `SERVER:PORT` or `USER:PASS@SERVER:PORT`, optionally prefixed
/// with a scheme such as `socks5://`. Credentials are never shown by
/// [`Debug`](fmt::Debug) or [`Display`](fmt::Display).
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::sb_cdp::Proxy;
///
/// let proxy = Proxy::parse("alice:s3cret@proxy.example.com:8080")?;
/// assert_eq!(proxy.server(), "proxy.example.com:8080");
/// assert!(proxy.has_credentials());
/// assert!(!format!("{proxy:?}").contains("s3cret"));
/// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
/// ```
#[derive(Clone, PartialEq, Eq)]
pub struct Proxy {
    server: String,
    credentials: Option<(String, String)>,
}

impl Proxy {
    /// Parses a proxy specification.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if the server part is empty.
    pub fn parse(spec: &str) -> Result<Self, SeleniumBaseError> {
        // A scheme prefix such as "http://" stays on the server part.
        let (scheme, rest) = match spec.split_once("://") {
            Some((scheme, rest)) => (Some(scheme), rest),
            None => (None, spec),
        };
        let (credentials, host) = match rest.rsplit_once('@') {
            Some((auth, host)) => {
                let (user, pass) = auth.split_once(':').unwrap_or((auth, ""));
                (Some((user.to_owned(), pass.to_owned())), host)
            }
            None => (None, rest),
        };
        if host.trim().is_empty() {
            return Err(SeleniumBaseError::invalid_config(
                "a proxy needs a server, such as host:port",
            ));
        }
        let server = scheme.map_or_else(|| host.to_owned(), |scheme| format!("{scheme}://{host}"));
        Ok(Self {
            server,
            credentials,
        })
    }

    /// The `host:port` (with scheme, if one was given) Chrome connects to.
    #[must_use]
    pub fn server(&self) -> &str {
        &self.server
    }

    /// Whether the proxy requires a username and password.
    #[must_use]
    pub fn has_credentials(&self) -> bool {
        self.credentials.is_some()
    }

    /// The username and password, if the proxy has them. They are secrets: pass them on to the
    /// proxy, never print or log them.
    #[must_use]
    pub fn credentials(&self) -> Option<(&str, &str)> {
        self.credentials
            .as_ref()
            .map(|(user, pass)| (user.as_str(), pass.as_str()))
    }

    /// Formats the proxy specification with credentials embedded when present.
    ///
    /// Crate-internal so credentials are never accidentally printed through
    /// [`Display`](fmt::Display) or [`Debug`](fmt::Debug).
    #[must_use]
    pub(crate) fn to_spec(&self) -> String {
        let Some((user, pass)) = &self.credentials else {
            return self.server.clone();
        };
        let auth = if pass.is_empty() {
            user.clone()
        } else {
            format!("{user}:{pass}")
        };
        match self.server.split_once("://") {
            Some((scheme, host)) => format!("{scheme}://{auth}@{host}"),
            None => format!("{auth}@{}", self.server),
        }
    }
}

impl std::str::FromStr for Proxy {
    type Err = SeleniumBaseError;

    fn from_str(spec: &str) -> Result<Self, Self::Err> {
        Self::parse(spec)
    }
}

impl TryFrom<&str> for Proxy {
    type Error = SeleniumBaseError;

    fn try_from(spec: &str) -> Result<Self, Self::Error> {
        Self::parse(spec)
    }
}

impl fmt::Debug for Proxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Proxy")
            .field("server", &self.server)
            .field(
                "credentials",
                &self.credentials.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

impl fmt::Display for Proxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.server)
    }
}

/// A rectangle in CSS pixels.
///
/// For elements, `x` and `y` are measured from the top-left of the document,
/// not the viewport, so they stay stable as the page scrolls.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    /// Distance from the left edge.
    pub x: f64,
    /// Distance from the top edge.
    pub y: f64,
    /// Horizontal extent of the bounding box in CSS pixels.
    pub width: f64,
    /// Vertical extent of the bounding box in CSS pixels.
    pub height: f64,
}

/// A point in viewport coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// Horizontal position.
    pub x: f64,
    /// Vertical position.
    pub y: f64,
}

impl Point {
    /// A point at `(x, y)`.
    #[must_use]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// How to choose an option in a `<select>` dropdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SelectBy<'a> {
    /// The option whose visible text matches.
    Text(&'a str),
    /// The option whose `value` attribute matches.
    Value(&'a str),
    /// The option at this zero-based position.
    Index(usize),
}

/// A named key that is not typed as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Key {
    /// Submit / newline key (`Enter` / `Return`).
    Enter,
    /// Horizontal tab focus navigation key.
    Tab,
    /// Cancel / dismiss key (`Esc`).
    Escape,
    /// Deletes the character before the cursor.
    Backspace,
    /// Forward delete.
    Delete,
    /// Moves focus or cursor up one line/row.
    ArrowUp,
    /// Moves focus or cursor down one line/row.
    ArrowDown,
    /// Moves cursor left by one character.
    ArrowLeft,
    /// Moves cursor right by one character.
    ArrowRight,
    /// Jumps cursor or scroll position to the start.
    Home,
    /// Jumps cursor or scroll position to the finish.
    End,
    /// Scrolls or steps upward by one viewport page.
    PageUp,
    /// Scrolls or steps downward by one viewport page.
    PageDown,
    /// Toggles overtype / insert mode (`Ins`).
    Insert,
    /// Spacebar key (`" "`).
    Space,
    /// Break / suspend execution key (`Pause`).
    Pause,
    /// Modifier key for uppercase letters and range selection.
    Shift,
    /// Primary control modifier key (`Ctrl`).
    Control,
    /// Alt / Option.
    Alt,
    /// Meta / Command / Windows key.
    Meta,
    /// Function key F1.
    F1,
    /// Function key F2.
    F2,
    /// Function key F3.
    F3,
    /// Function key F4.
    F4,
    /// Function key F5.
    F5,
    /// Function key F6.
    F6,
    /// Function key F7.
    F7,
    /// Function key F8.
    F8,
    /// Function key F9.
    F9,
    /// Function key F10.
    F10,
    /// Function key F11.
    F11,
    /// Function key F12.
    F12,
    /// Numpad 0.
    NumPad0,
    /// Numpad 1.
    NumPad1,
    /// Numpad 2.
    NumPad2,
    /// Numpad 3.
    NumPad3,
    /// Numpad 4.
    NumPad4,
    /// Numpad 5.
    NumPad5,
    /// Numpad 6.
    NumPad6,
    /// Numpad 7.
    NumPad7,
    /// Numpad 8.
    NumPad8,
    /// Numpad 9.
    NumPad9,
    /// Numpad Multiply (*).
    Multiply,
    /// Numpad Add (+).
    Add,
    /// Numpad Subtract (-).
    Subtract,
    /// Numpad Decimal (.).
    Decimal,
    /// Numpad Divide (/).
    Divide,
}

impl Key {
    /// The `key`, `code` and Windows virtual key code the protocol expects.
    pub(crate) fn descriptor(self) -> (&'static str, &'static str, u32) {
        match self {
            Self::Enter => ("Enter", "Enter", 13),
            Self::Tab => ("Tab", "Tab", 9),
            Self::Escape => ("Escape", "Escape", 27),
            Self::Backspace => ("Backspace", "Backspace", 8),
            Self::Delete => ("Delete", "Delete", 46),
            Self::ArrowUp => ("ArrowUp", "ArrowUp", 38),
            Self::ArrowDown => ("ArrowDown", "ArrowDown", 40),
            Self::ArrowLeft => ("ArrowLeft", "ArrowLeft", 37),
            Self::ArrowRight => ("ArrowRight", "ArrowRight", 39),
            Self::Home => ("Home", "Home", 36),
            Self::End => ("End", "End", 35),
            Self::PageUp => ("PageUp", "PageUp", 33),
            Self::PageDown => ("PageDown", "PageDown", 34),
            Self::Insert => ("Insert", "Insert", 45),
            Self::Space => (" ", "Space", 32),
            Self::Pause => ("Pause", "Pause", 19),
            Self::Shift => ("Shift", "ShiftLeft", 16),
            Self::Control => ("Control", "ControlLeft", 17),
            Self::Alt => ("Alt", "AltLeft", 18),
            Self::Meta => ("Meta", "MetaLeft", 91),
            Self::F1 => ("F1", "F1", 112),
            Self::F2 => ("F2", "F2", 113),
            Self::F3 => ("F3", "F3", 114),
            Self::F4 => ("F4", "F4", 115),
            Self::F5 => ("F5", "F5", 116),
            Self::F6 => ("F6", "F6", 117),
            Self::F7 => ("F7", "F7", 118),
            Self::F8 => ("F8", "F8", 119),
            Self::F9 => ("F9", "F9", 120),
            Self::F10 => ("F10", "F10", 121),
            Self::F11 => ("F11", "F11", 122),
            Self::F12 => ("F12", "F12", 123),
            Self::NumPad0 => ("0", "Numpad0", 96),
            Self::NumPad1 => ("1", "Numpad1", 97),
            Self::NumPad2 => ("2", "Numpad2", 98),
            Self::NumPad3 => ("3", "Numpad3", 99),
            Self::NumPad4 => ("4", "Numpad4", 100),
            Self::NumPad5 => ("5", "Numpad5", 101),
            Self::NumPad6 => ("6", "Numpad6", 102),
            Self::NumPad7 => ("7", "Numpad7", 103),
            Self::NumPad8 => ("8", "Numpad8", 104),
            Self::NumPad9 => ("9", "Numpad9", 105),
            Self::Multiply => ("*", "NumpadMultiply", 106),
            Self::Add => ("+", "NumpadAdd", 107),
            Self::Subtract => ("-", "NumpadSubtract", 109),
            Self::Decimal => (".", "NumpadDecimal", 110),
            Self::Divide => ("/", "NumpadDivide", 111),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_parses_via_from_str_and_try_from_and_round_trips_spec() {
        let parsed: Proxy = "socks5://alice:s3cret@proxy.example.com:1080"
            .parse()
            .expect("valid proxy");
        assert_eq!(parsed.server(), "socks5://proxy.example.com:1080");
        assert_eq!(parsed.credentials(), Some(("alice", "s3cret")));
        assert_eq!(
            parsed.to_spec(),
            "socks5://alice:s3cret@proxy.example.com:1080"
        );
        assert!(!format!("{parsed:?}").contains("s3cret"));
        assert_eq!(parsed.to_string(), "socks5://proxy.example.com:1080");

        let from_ref = Proxy::try_from("proxy.example.com:8080").expect("host:port parses");
        assert_eq!(from_ref.server(), "proxy.example.com:8080");
        assert!(!from_ref.has_credentials());
        assert_eq!(from_ref.to_spec(), "proxy.example.com:8080");

        assert!(Proxy::try_from("alice:s3cret@").is_err());
    }
}
