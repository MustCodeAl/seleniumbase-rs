//! Website tours, as Python's `create_tour`, `add_tour_step`, `play_tour`,
//! `export_tour` and `set_introjs_colors` have them.
//!
//! A tour is a list of steps shown with one of five JavaScript libraries:
//! IntroJS (the default), Shepherd, Bootstrap Tour, DriverJS and Hopscotch.
//! The libraries come from the same CDNs and at the same versions as in
//! Python, because the scripts below call their old APIs. This module holds
//! what needs no browser: the steps, the themes, the scripts that show a tour
//! and export it, and the clock of an autoplaying tour. The calls themselves
//! are on [`BaseCase`](crate::BaseCase): `create_tour`, `add_tour_step`,
//! `play_tour` and `export_tour`.
//!
//! The text of a step is HTML, as in Python. It is placed in a JavaScript
//! string, so quotes, backslashes, line separators, control characters, and
//! `</script` / `<!--` sequences in it are escaped here; Python escapes only
//! the quotes that are not escaped already. Step titles are plain text and are
//! HTML-escaped before they are inserted into step markup.

mod assets;
mod render;
#[cfg(test)]
mod tests;
mod types;

use std::time::Duration;

use tokio::time::Instant;

use crate::base::selectors::{is_xpath_selector, xpath_to_css};
use crate::error::SeleniumBaseError;

pub(crate) use assets::{Library, Resource};
pub use render::Tour;
pub(crate) use render::TourPlan;
pub use types::{IntroJsColors, ShepherdTheme, TourAlignment, TourStep, TourTheme};

/// The name a tour has when none is given.
pub const DEFAULT_NAME: &str = "default";

/// The file `export_tour` writes when none is named.
pub const DEFAULT_FILENAME: &str = "my_tour.js";

/// The folder `export_tour` writes into, below the working directory.
pub const EXPORT_FOLDER: &str = "tours_exported";

/// The colour of the IntroJS buttons (Python's `TourColor.theme_color`).
pub const DEFAULT_THEME_COLOR: &str = "#367be5";

/// The colour of the IntroJS buttons under the mouse and of their border
/// (Python's `TourColor.hover_color`).
pub const DEFAULT_HOVER_COLOR: &str = "#245ac0";

/// The shortest time an autoplaying tour shows a step (Python: 0.5 s).
pub const MIN_INTERVAL: Duration = Duration::from_millis(500);

/// The shortest time an autoplaying Bootstrap tour shows a step (Python: 1 s).
pub const MIN_BOOTSTRAP_INTERVAL: Duration = Duration::from_secs(1);

/// How long the element of the first step is waited for (Python's
/// `SMALL_TIMEOUT`).
pub(crate) const FIRST_STEP_TIMEOUT_SECS: u64 = 7;

/// `name` when it is a name, else [`DEFAULT_NAME`]. Python treats an empty name
/// as no name.
#[must_use]
pub(crate) fn name_or_default(name: Option<&str>) -> &str {
    match name {
        Some(name) if !name.is_empty() => name,
        _ => DEFAULT_NAME,
    }
}

/// The error for a tour name that nothing was created under.
pub(crate) fn missing_tour(name: &str) -> SeleniumBaseError {
    SeleniumBaseError::invalid_config(format!("Tour {{{name}}} does not exist!"))
}

/// The CSS selector a tour step attaches to for `selector`, as Python's
/// `add_tour_step` reads it: `name=q` (or `&q`) is `[name="q"]`, an XPath
/// that has a CSS equivalent is converted, anything else is CSS already.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) for an XPath that has no CSS
/// equivalent: the tour libraries take CSS only.
pub(crate) fn normalize_selector(selector: &str) -> Result<String, SeleniumBaseError> {
    if let Some(name) = selector
        .strip_prefix("name=")
        .or_else(|| selector.strip_prefix('&'))
    {
        let name = name.replace('\\', "\\\\").replace('"', "\\\"");
        return Ok(format!("[name=\"{name}\"]"));
    }
    if is_xpath_selector(selector) {
        return xpath_to_css(selector);
    }
    Ok(selector.to_owned())
}

/// The clock of an autoplaying tour: it tells when the step on show has been
/// there for the interval and the tour should go on.
///
/// It reads the Tokio clock, so a test that pauses the clock decides how much
/// time has passed.
#[derive(Debug)]
pub(crate) struct Autoplay {
    interval: Duration,
    key: Option<String>,
    deadline: Instant,
}

impl Autoplay {
    /// A clock for steps that each last `interval`.
    pub(crate) fn new(interval: Duration) -> Self {
        Self {
            interval,
            key: None,
            deadline: Instant::now() + interval,
        }
    }

    /// Notes which step is on show and returns whether it is time to go on.
    /// A step seen for the first time starts a new interval.
    pub(crate) fn observe(&mut self, key: &str) -> bool {
        if self.key.as_deref() == Some(key) {
            return Instant::now() >= self.deadline;
        }
        self.restart(key);
        false
    }

    /// Starts a new interval for the step `key`.
    pub(crate) fn restart(&mut self, key: &str) {
        self.key = Some(key.to_owned());
        self.deadline = Instant::now() + self.interval;
    }
}
