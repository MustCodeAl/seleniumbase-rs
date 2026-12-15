//! Browser and driver mode identifiers shared across browser configuration and
//! launch modules.

use serde::{Deserialize, Serialize};

use crate::error::SeleniumBaseError;

/// Supported browser types.
///
/// The names Python SeleniumBase uses for them (`--brave`, `--cft`, `--chs`,
/// `--ie`, ...) are read by [`FromStr`] and written by [`Display`].
///
/// [`FromStr`]: std::str::FromStr
/// [`Display`]: std::fmt::Display
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, Hash)]
#[non_exhaustive]
pub enum Browser {
    /// Google Chrome, driven via `chromedriver` or Pure CDP.
    #[default]
    Chrome,
    /// Open-source Chromium build, driven via `chromedriver` or Pure CDP.
    Chromium,
    /// Microsoft Edge (Chromium-based), driven via `msedgedriver` or Pure CDP.
    Edge,
    /// Mozilla Firefox, driven via `geckodriver`.
    Firefox,
    /// Brave, a Chromium browser run with chromedriver.
    Brave,
    /// Perplexity's Comet, a Chromium browser run with chromedriver.
    Comet,
    /// Opera, a Chromium browser run with operadriver.
    Opera,
    /// Vivaldi, a Chromium browser run with chromedriver.
    Vivaldi,
    /// Safari, run with `safaridriver` (macOS only).
    Safari,
    /// Internet Explorer, run with `IEDriverServer` (Windows only).
    InternetExplorer,
    /// Chrome for Testing: Google's build of Chrome made for automation, run
    /// with chromedriver (`--cft`).
    ChromeForTesting,
    /// `chrome-headless-shell`, the headless-only Chrome, run with chromedriver
    /// (`--chs`). It cannot run the undetected (UC) mode.
    ChromeHeadlessShell,
    /// A WebDriver server that already runs the browser, such as a Selenium
    /// Grid or a cloud provider (`--browser=remote`). The session asks for
    /// nothing but the capabilities of
    /// [`capabilities`](crate::BrowserConfigBuilder::capabilities) (`--cap-file`,
    /// `--cap-string`), so the other browser options (mobile mode, switches,
    /// window geometry) do not apply to it. It needs a server that is not the
    /// local default: see [`webdriver_url`](crate::BrowserConfigBuilder::webdriver_url)
    /// and [`grid`](crate::BrowserConfigBuilder::grid).
    Remote,
}

impl Browser {
    /// Whether the browser is Chromium-based, which is what the CDP and UC modes
    /// and the Chrome launch arguments need.
    #[must_use]
    pub const fn is_chromium_based(self) -> bool {
        !matches!(
            self,
            Self::Firefox | Self::Safari | Self::InternetExplorer | Self::Remote
        )
    }

    /// The name Python SeleniumBase gives the browser (`--browser=NAME`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Chromium => "chromium",
            Self::Edge => "edge",
            Self::Firefox => "firefox",
            Self::Brave => "brave",
            Self::Comet => "comet",
            Self::Opera => "opera",
            Self::Vivaldi => "vivaldi",
            Self::Safari => "safari",
            Self::InternetExplorer => "ie",
            Self::ChromeForTesting => "cft",
            Self::ChromeHeadlessShell => "chs",
            Self::Remote => "remote",
        }
    }
}

impl std::fmt::Display for Browser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Browser {
    type Err = SeleniumBaseError;

    /// Reads a Python `--browser` name, in any letter case. `ie` also answers
    /// to `internet explorer`, `cft` to `chrome-for-testing`, and `chs` to
    /// `chrome-headless-shell`.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(match text.trim().to_ascii_lowercase().as_str() {
            "chrome" => Self::Chrome,
            "chromium" => Self::Chromium,
            "edge" => Self::Edge,
            "firefox" => Self::Firefox,
            "brave" => Self::Brave,
            "comet" => Self::Comet,
            "opera" => Self::Opera,
            "vivaldi" => Self::Vivaldi,
            "safari" => Self::Safari,
            "ie" | "internet explorer" | "internet-explorer" => Self::InternetExplorer,
            "cft" | "chrome-for-testing" => Self::ChromeForTesting,
            "chs" | "chrome-headless-shell" => Self::ChromeHeadlessShell,
            "remote" => Self::Remote,
            _ => {
                return Err(SeleniumBaseError::parse(
                    text,
                    "a browser: chrome, chromium, edge, firefox, brave, comet, opera, vivaldi, \
                     safari, ie, cft, chs or remote",
                ));
            }
        })
    }
}

/// Driver execution mode.
///
/// The names `webdriver`, `cdp` and `uc` are read by [`FromStr`] and written by
/// [`Display`].
///
/// [`FromStr`]: std::str::FromStr
/// [`Display`]: std::fmt::Display
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
#[derive(Hash)]
#[non_exhaustive]
pub enum DriverMode {
    // The names in a file are lower case; the capitalized names of an older file are read too.
    /// Classic W3C WebDriver protocol routed through a local or remote driver binary.
    #[default]
    #[serde(alias = "WebDriver")]
    WebDriver,
    /// Direct Chrome DevTools Protocol over WebSocket without a WebDriver process.
    #[serde(alias = "Cdp")]
    Cdp,
    /// Undetected-chrome mode with patched driver, CDC scrubbing, and CDP stealth hooks.
    #[serde(alias = "Uc")]
    Uc,
}

impl DriverMode {
    /// The name `Settings::mode`, `SB_MODE` and `sbrs` use for the mode.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WebDriver => "webdriver",
            Self::Cdp => "cdp",
            Self::Uc => "uc",
        }
    }
}

impl std::fmt::Display for DriverMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for DriverMode {
    type Err = SeleniumBaseError;

    /// Reads `webdriver`, `cdp` or `uc`, in any letter case.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.trim().to_ascii_lowercase().as_str() {
            "webdriver" => Ok(Self::WebDriver),
            "cdp" => Ok(Self::Cdp),
            "uc" => Ok(Self::Uc),
            _ => Err(SeleniumBaseError::parse(
                text,
                "a driver mode: webdriver, cdp or uc",
            )),
        }
    }
}
