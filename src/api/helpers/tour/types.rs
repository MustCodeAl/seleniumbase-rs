//! Tour theme, alignment, step, and `IntroJS` color data types.

use std::str::FromStr;
use std::time::Duration;

use super::{DEFAULT_HOVER_COLOR, DEFAULT_THEME_COLOR};
use crate::error::SeleniumBaseError;

/// The look of a Shepherd tour or of one of its steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShepherdTheme {
    /// Python's `"light"`, also called `"arrows"`: the default.
    #[default]
    Light,
    /// Python's `"dark"`.
    Dark,
    /// Python's `"default"`, which is Shepherd's own plain theme. It is not
    /// what [`ShepherdTheme::default`] returns.
    Default,
    /// Python's `"square"`.
    Square,
    /// Python's `"square-dark"`.
    SquareDark,
}

impl ShepherdTheme {
    /// Python's second name for [`Light`](Self::Light).
    pub const ARROWS: Self = Self::Light;

    /// The CSS class Shepherd 1.8 gives a tour or a step of this theme.
    #[must_use]
    pub const fn css_class(self) -> &'static str {
        match self {
            Self::Light => "shepherd-theme-arrows",
            Self::Dark => "shepherd-theme-dark",
            Self::Default => "shepherd-theme-default",
            Self::Square => "shepherd-theme-square",
            Self::SquareDark => "shepherd-theme-square-dark",
        }
    }
}

impl FromStr for ShepherdTheme {
    type Err = SeleniumBaseError;

    /// Reads Python's name of a Shepherd theme (`light`, `arrows`, `dark`,
    /// `default`, `square`, `square-dark`), in any case.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.to_ascii_lowercase().as_str() {
            "light" | "arrows" => Ok(Self::Light),
            "dark" => Ok(Self::Dark),
            "default" => Ok(Self::Default),
            "square" => Ok(Self::Square),
            "square-dark" => Ok(Self::SquareDark),
            _ => Err(SeleniumBaseError::invalid_config(format!(
                "{text:?} is not a Shepherd theme (expected light, arrows, dark, default, \
                 square or square-dark)"
            ))),
        }
    }
}

/// The library a tour is shown with, which is Python's `theme` of
/// `create_tour`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TourTheme {
    /// Bootstrap Tour.
    Bootstrap,
    /// Driver.js highlighted overlay engine (`theme="driverjs"`).
    DriverJs,
    /// `LinkedIn` Hopscotch callout tour library (`theme="hopscotch"`).
    Hopscotch,
    /// `IntroJS`, which Python uses when no theme is given.
    #[default]
    IntroJs,
    /// Shepherd, with one of its looks.
    Shepherd(ShepherdTheme),
}

impl From<ShepherdTheme> for TourTheme {
    fn from(theme: ShepherdTheme) -> Self {
        Self::Shepherd(theme)
    }
}

impl FromStr for TourTheme {
    type Err = SeleniumBaseError;

    /// Reads the names Python's `create_tour(theme=...)` takes, in any case:
    /// `bootstrap`, `hopscotch`, `intro` or `introjs`, `driver` or `driverjs`,
    /// `shepherd`, and the Shepherd looks `light`, `arrows`, `dark`,
    /// `default`, `square` and `square-dark`. (Python falls back to `IntroJS`
    /// for any other text; this reports it.)
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.to_ascii_lowercase().as_str() {
            "bootstrap" => Ok(Self::Bootstrap),
            "hopscotch" => Ok(Self::Hopscotch),
            "intro" | "introjs" => Ok(Self::IntroJs),
            "driver" | "driverjs" => Ok(Self::DriverJs),
            "shepherd" => Ok(Self::Shepherd(ShepherdTheme::Light)),
            other => ShepherdTheme::from_str(other)
                .map(Self::Shepherd)
                .map_err(|_err| {
                    SeleniumBaseError::invalid_config(format!(
                        "{text:?} is not a tour theme (expected bootstrap, driverjs, hopscotch, \
                     introjs, shepherd, or a Shepherd look: light, arrows, dark, default, \
                     square, square-dark)"
                    ))
                }),
        }
    }
}

/// Where a step sits next to its element (Python's `alignment`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TourAlignment {
    /// Above the element (Python's default, except for `DriverJS` and Hopscotch).
    Top,
    /// Below the element (the default of `DriverJS` and Hopscotch).
    Bottom,
    /// To the left of the element.
    Left,
    /// To the right of the element.
    Right,
}

impl TourAlignment {
    /// Python's name of the alignment.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

impl FromStr for TourAlignment {
    type Err = SeleniumBaseError;

    /// Reads `top`, `bottom`, `left` or `right`, in any case.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.to_ascii_lowercase().as_str() {
            "top" => Ok(Self::Top),
            "bottom" => Ok(Self::Bottom),
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            _ => Err(SeleniumBaseError::invalid_config(format!(
                "{text:?} is not an alignment (expected top, bottom, left or right)"
            ))),
        }
    }
}

/// One step of a tour, with the arguments of Python's `add_tour_step`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TourStep {
    /// The text of the step, as HTML.
    pub message: String,
    /// The CSS selector of the element the step attaches to. `None` (and the
    /// empty text) is `html`, a step that points at nothing.
    pub selector: Option<String>,
    /// A heading above the message.
    pub title: Option<String>,
    /// The look of this step (Shepherd tours only).
    pub theme: Option<ShepherdTheme>,
    /// Where the step sits next to its element; `None` is the library's
    /// default.
    pub alignment: Option<TourAlignment>,
    /// How long the step is shown before the tour goes on by itself (Bootstrap
    /// tours only).
    pub duration: Option<Duration>,
}

impl TourStep {
    /// A step that shows `message` and points at nothing.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            ..Self::default()
        }
    }

    /// The selector the step attaches to: `html` when it has none.
    #[must_use]
    pub fn selector_or_html(&self) -> &str {
        match self.selector.as_deref() {
            None | Some("") => "html",
            Some(selector) => selector,
        }
    }
}

/// The colours of `IntroJS` buttons, as Python's `set_introjs_colors` sets them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntroJsColors {
    theme_color: String,
    hover_color: String,
}

impl Default for IntroJsColors {
    fn default() -> Self {
        Self {
            theme_color: DEFAULT_THEME_COLOR.to_owned(),
            hover_color: DEFAULT_HOVER_COLOR.to_owned(),
        }
    }
}

/// Whether `text` is a hex colour: `#` and three or six hex digits.
fn is_hex_color(text: &str) -> bool {
    text.strip_prefix('#').is_some_and(|digits| {
        matches!(digits.len(), 3 | 6) && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

impl IntroJsColors {
    /// The colours for `theme_color` and `hover_color`; a colour that is
    /// `None` is the default.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) with Python's text,
    /// `Expecting a hex value color that starts with "#"!`, for a colour that
    /// is not `#` and three or six hex digits.
    pub fn try_new(
        theme_color: Option<&str>,
        hover_color: Option<&str>,
    ) -> Result<Self, SeleniumBaseError> {
        let pick = |color: Option<&str>, default: &str| match color {
            Some(color) if !color.is_empty() => {
                if is_hex_color(color) {
                    Ok(color.to_owned())
                } else {
                    Err(SeleniumBaseError::invalid_config(
                        "Expecting a hex value color that starts with \"#\"!".to_owned(),
                    ))
                }
            }
            _ => Ok(default.to_owned()),
        };
        Ok(Self {
            theme_color: pick(theme_color, DEFAULT_THEME_COLOR)?,
            hover_color: pick(hover_color, DEFAULT_HOVER_COLOR)?,
        })
    }

    /// The colour of the buttons.
    #[must_use]
    pub fn theme_color(&self) -> &str {
        &self.theme_color
    }

    /// The colour of the buttons under the mouse, and of their border.
    #[must_use]
    pub fn hover_color(&self) -> &str {
        &self.hover_color
    }

    /// The style sheet that gives `IntroJS` these colours.
    pub(crate) fn style(&self) -> String {
        let (theme, hover) = (&self.theme_color, &self.hover_color);
        format!(
            "\
.introjs-button.introjs-nextbutton,
.introjs-button.introjs-donebutton {{
    color: #fff !important;
    background-color: {theme} !important;
    border: 1px solid {hover} !important;
    text-shadow: none;
    box-shadow: none;
}}
.introjs-button.introjs-nextbutton:hover,
.introjs-button.introjs-donebutton:hover {{
    color: #fff !important;
    background-color: {hover} !important;
    border: 1px solid {hover} !important;
}}
.introjs-button {{
    box-sizing: content-box;
    text-decoration: none;
}}
.introjs-button.introjs-skipbutton {{
    color: {theme};
}}
.introjs-tooltip, .introjs-floating {{
    box-sizing: content-box;
    position: absolute;
}}
"
        )
    }
}
