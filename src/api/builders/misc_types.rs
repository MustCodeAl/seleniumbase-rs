//! Pure helper types shared between `misc_calls` and `base_case` without
//! referencing `BaseCase`.

use std::time::Duration;

/// What `BaseCase::load_cookies_with` does with the expiry of the cookies it
/// adds. Python's `expiry` argument of `load_cookies`, as a type.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CookieExpiry {
    /// Drop the expiry, so the cookies last for the browser session (Python's
    /// `expiry=False`). The default.
    #[default]
    Session,
    /// Expire the cookies 24 hours from now (Python's `expiry=True`).
    Day,
    /// Keep the expiry the cookies were saved with (Python's `expiry=-1`).
    Saved,
    /// Expire the cookies this many minutes from now (Python's
    /// `expiry=minutes`). Zero drops the expiry, like [`Session`](Self::Session).
    Minutes(u32),
}

impl From<bool> for CookieExpiry {
    /// Python's `expiry=False` is [`CookieExpiry::Session`] and `expiry=True` is
    /// [`CookieExpiry::Day`].
    fn from(expiry: bool) -> Self {
        if expiry { Self::Day } else { Self::Session }
    }
}

/// Which click a hover-and-click action makes after the hover.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HoverClick {
    /// `hover_and_double_click`.
    Double,
    /// `hover_and_js_click`.
    Js,
}

/// The arrow key pressed by arrow-key call builders.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Arrow {
    /// The Up arrow.
    Up,
    /// The Down arrow.
    Down,
    /// The Left arrow.
    Left,
    /// The Right arrow.
    Right,
}

/// How far a scroll of `percent` of a window `window_height` pixels high moves
/// the page: negative going up, as Python's `scroll_up` and `scroll_down` work
/// it out.
pub(crate) fn scroll_distance(window_height: f64, percent: f64, up: bool) -> f64 {
    let pixels = window_height * percent / 100.0;
    if up { -pixels } else { pixels }
}

/// The keyword arguments of `click_with_offset` and `double_click_with_offset`
/// that are not the selector and the offset.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OffsetOptions {
    /// Draw a dot at the click on a canvas; `None` is "on in demo mode".
    pub(crate) mark: Option<bool>,
    /// How long to wait for the element; `None` is the default timeout.
    pub(crate) timeout: Option<Duration>,
    /// Count the offset from the centre of the element; `None` is `false`.
    pub(crate) center: Option<bool>,
    /// Scroll to the element first.
    pub(crate) scroll: bool,
}

#[cfg(test)]
mod tests {
    use crate::api::misc_types::{CookieExpiry, scroll_distance};

    #[test]
    fn a_scroll_is_a_percentage_of_the_window_height() {
        assert_eq!(scroll_distance(800.0, 25.0, false), 200.0);
        assert_eq!(scroll_distance(800.0, 25.0, true), -200.0);
        assert_eq!(scroll_distance(1000.0, 100.0, false), 1000.0);
        assert_eq!(scroll_distance(800.0, 0.0, true), 0.0);
    }

    #[test]
    fn python_s_expiry_flag_is_a_cookie_expiry() {
        assert_eq!(CookieExpiry::from(false), CookieExpiry::Session);
        assert_eq!(CookieExpiry::from(true), CookieExpiry::Day);
    }
}
