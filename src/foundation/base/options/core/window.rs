//! The size and position of the browser window.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::SeleniumBaseError;

/// Delimiters accepted between the two numbers of a window dimension or position.
#[derive(Clone, Copy, Eq, PartialEq)]
enum PairSeparator {
    CommaOnly,
    CommaOrX,
}

/// Splits `text` at a comma (or an `x`, when [`PairSeparator::CommaOrX`]) into
/// exactly two numbers.
fn two_numbers<T>(
    text: &str,
    expected: &str,
    separator: PairSeparator,
) -> Result<(T, T), SeleniumBaseError>
where
    T: FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    let invalid = || SeleniumBaseError::parse(text, expected);
    let allow_x = separator == PairSeparator::CommaOrX;
    let mut parts = text.split(|c: char| c == ',' || (allow_x && c.eq_ignore_ascii_case(&'x')));
    let (Some(first), Some(second), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(invalid());
    };
    let first = first
        .trim()
        .parse()
        .map_err(|error| invalid().with_source(error))?;
    let second = second
        .trim()
        .parse()
        .map_err(|error| invalid().with_source(error))?;
    Ok((first, second))
}

/// The size of the browser window in pixels.
///
/// Python SeleniumBase takes it as `--window-size=WIDTH,HEIGHT` (and `size=` in
/// its Python API); [`FromStr`] reads the same text, and also `WIDTHxHEIGHT`.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::browser::options::WindowSize;
///
/// let size: WindowSize = "1920,1080".parse()?;
/// assert_eq!(size, WindowSize::new(1920, 1080));
/// assert_eq!(size.to_string(), "1920,1080");
/// assert!("0,600".parse::<WindowSize>().is_err());
/// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
/// ```
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct WindowSize {
    /// Width in pixels.
    #[serde(default)]
    pub width: u32,
    /// Height in pixels.
    #[serde(default)]
    pub height: u32,
}

impl WindowSize {
    /// A window `width` pixels wide and `height` pixels high.
    #[must_use]
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }
}

impl fmt::Display for WindowSize {
    /// Formats as `WIDTH,HEIGHT`, the value of Chrome's `--window-size`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{}", self.width, self.height)
    }
}

impl FromStr for WindowSize {
    type Err = SeleniumBaseError;

    /// Reads `WIDTH,HEIGHT` or `WIDTHxHEIGHT`. A side of zero is refused.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (width, height): (u32, u32) =
            two_numbers(text, "WIDTH,HEIGHT in pixels", PairSeparator::CommaOrX)?;
        if width == 0 || height == 0 {
            return Err(SeleniumBaseError::parse(
                text,
                "a window size whose sides are at least one pixel",
            ));
        }
        Ok(Self { width, height })
    }
}

/// The position of the browser window's top-left corner on the screen.
///
/// Python SeleniumBase takes it as `--window-position=X,Y` (and `position=`).
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::browser::options::WindowPosition;
///
/// let position: WindowPosition = "10,-20".parse()?;
/// assert_eq!(position, WindowPosition::new(10, -20));
/// assert_eq!(position.to_string(), "10,-20");
/// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
/// ```
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct WindowPosition {
    /// Distance from the left edge of the screen; negative on a second screen
    /// placed to the left.
    pub x: i32,
    /// Distance from the top edge of the screen.
    pub y: i32,
}

impl WindowPosition {
    /// A window whose top-left corner is at `(x, y)`.
    #[must_use]
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

impl fmt::Display for WindowPosition {
    /// Formats as `X,Y`, the value of Chrome's `--window-position`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{}", self.x, self.y)
    }
}

impl FromStr for WindowPosition {
    type Err = SeleniumBaseError;

    /// Reads `X,Y`.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (x, y) = two_numbers(text, "X,Y in pixels", PairSeparator::CommaOnly)?;
        Ok(Self { x, y })
    }
}

/// Position and size of a browser window in screen pixels.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct WindowRect {
    /// Distance from the left edge of the screen.
    pub x: i64,
    /// Distance from the top edge of the screen.
    pub y: i64,
    /// Width in pixels.
    pub width: i64,
    /// Height in pixels.
    pub height: i64,
}

impl WindowRect {
    /// Creates a window rectangle at `(x, y)` with dimensions `width` x `height`.
    #[must_use]
    pub const fn new(x: i64, y: i64, width: i64, height: i64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns the window's `(width, height)` clamped to non-negative `u32` pixels.
    #[must_use]
    pub fn size(self) -> WindowSize {
        WindowSize::new(
            u32::try_from(self.width).unwrap_or(0),
            u32::try_from(self.height).unwrap_or(0),
        )
    }

    /// Returns the window's top-left corner clamped to `i32` screen coordinates.
    #[must_use]
    pub fn position(self) -> WindowPosition {
        WindowPosition::new(
            i32::try_from(self.x).unwrap_or(if self.x < 0 { i32::MIN } else { i32::MAX }),
            i32::try_from(self.y).unwrap_or(if self.y < 0 { i32::MIN } else { i32::MAX }),
        )
    }
}

/// Dimensions of an OS display in pixels.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct ScreenSize {
    /// Width in pixels.
    pub width: i32,
    /// Height in pixels.
    pub height: i32,
}

impl ScreenSize {
    /// Creates a screen size of `width` x `height` pixels.
    #[must_use]
    pub const fn new(width: i32, height: i32) -> Self {
        Self { width, height }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_read_from_the_text_python_takes() {
        assert_eq!(
            "1280,720".parse::<WindowSize>().expect("parse value"),
            WindowSize::new(1280, 720)
        );
        assert_eq!(
            " 800 , 600 ".parse::<WindowSize>().expect("parse value"),
            WindowSize::new(800, 600)
        );
        assert_eq!(
            "1024x768".parse::<WindowSize>().expect("parse value"),
            WindowSize::new(1024, 768)
        );
        assert_eq!(
            "1024X768".parse::<WindowSize>().expect("parse value"),
            WindowSize::new(1024, 768)
        );
    }

    #[test]
    fn a_size_that_is_not_two_positive_numbers_is_refused() {
        for text in [
            "",
            "800",
            "800,",
            "800,600,400",
            "a,b",
            "-1,600",
            "0,600",
            "800,0",
        ] {
            assert!(text.parse::<WindowSize>().is_err(), "{text:?} was accepted");
        }
    }

    #[test]
    fn a_position_may_be_negative_and_is_not_split_on_x() {
        assert_eq!(
            "0,0".parse::<WindowPosition>().expect("parse value"),
            WindowPosition::new(0, 0)
        );
        assert_eq!(
            "-1920,40".parse::<WindowPosition>().expect("parse value"),
            WindowPosition::new(-1920, 40)
        );
        assert!("10x20".parse::<WindowPosition>().is_err());
        assert!("10".parse::<WindowPosition>().is_err());
    }

    #[test]
    fn display_gives_the_chrome_flag_value() {
        assert_eq!(WindowSize::new(1, 2).to_string(), "1,2");
        assert_eq!(WindowPosition::new(-3, 4).to_string(), "-3,4");
    }
}
