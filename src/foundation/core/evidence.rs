//! Shared page-evidence abstraction for reporting plugins and visual regression checks.

use async_trait::async_trait;

use crate::error::{Result, SeleniumBaseError};

/// What a plugin can look at when a test fails.
///
/// Implemented for `BaseCase` (feature `webdriver`) and for `sb_cdp::Page`,
/// so the same plugins work with either engine. Implement it for your own
/// page type to reuse them elsewhere.
#[async_trait]
pub trait PageEvidence: Sync {
    /// The current viewport as PNG bytes.
    ///
    /// # Errors
    ///
    /// Returns an error if capturing the viewport screenshot fails.
    async fn screenshot_png(&self) -> Result<Vec<u8>>;

    /// The current document's HTML.
    ///
    /// # Errors
    ///
    /// Returns an error if reading the document source from the page fails.
    async fn page_source(&self) -> Result<String>;

    /// The current page's URL.
    ///
    /// The default is an [`Unsupported`](crate::ErrorKind::Unsupported)
    /// error, for page types that cannot tell; reports then leave it out.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) by default,
    /// or an engine error if reading the current URL fails.
    async fn current_url(&self) -> Result<String> {
        Err(SeleniumBaseError::unsupported(
            "this page cannot report its URL",
        ))
    }

    /// The browser and its version, such as `Chrome 155.0.7000.1`, when the page
    /// can tell. The default is `None`, which reports print as an unknown
    /// browser.
    async fn browser_label(&self) -> Option<String> {
        None
    }

    /// What drives the browser, such as `WebDriver`, when the page can tell. The
    /// default is `None`, which reports print as an unknown driver.
    async fn driver_label(&self) -> Option<String> {
        None
    }

    /// The current page's title. The default is an error, as for
    /// [`current_url`](Self::current_url).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) by default,
    /// or an engine error if reading the page title fails.
    async fn page_title(&self) -> Result<String> {
        Err(SeleniumBaseError::unsupported(
            "this page cannot report its title",
        ))
    }
}

/// Extracts the dotted version following `token` in `agent` (e.g. `Chrome/155.0.7000.1`).
#[must_use]
fn version_after_token(agent: &str, token: &str) -> Option<String> {
    let (_, rest) = agent.split_once(token)?;
    let version: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    (!version.is_empty()).then_some(version)
}

/// Extracts the product version for `browser` (`edge`, `firefox`, or Chromium
/// browsers) from `agent`.
#[must_use]
#[cfg(feature = "testing")]
pub(crate) fn version_from_user_agent(agent: &str, browser: &str) -> Option<String> {
    let token = match browser {
        "edge" => "Edg/",
        "firefox" => "Firefox/",
        _ => "Chrome/",
    };
    version_after_token(agent, token)
}

/// Formats a browser label such as `Chrome 155.0.7000.1 / headless` from a
/// browser display name, optional version, and headless flag.
#[must_use]
pub(crate) fn format_browser_label(browser: &str, version: Option<&str>, headless: bool) -> String {
    let mut letters = browser.chars();
    let name = match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    };
    let suffix = if headless { " / headless" } else { "" };
    match version.filter(|v| !v.is_empty()) {
        Some(version) => format!("{name} {version}{suffix}"),
        None => format!("{name}{suffix}"),
    }
}

/// `Chrome 155.0.7000.1` (or `Edge`, `Firefox`) from a browser's user agent;
/// ` / headless` is added for a headless Chrome. `None` for an agent that names
/// none of them.
#[must_use]
pub(crate) fn label_from_user_agent(agent: &str) -> Option<String> {
    let (name, token) = [
        ("Edge", "Edg/"),
        ("Firefox", "Firefox/"),
        ("Chrome", "Chrome/"),
    ]
    .into_iter()
    .find(|(_, token)| agent.contains(token))?;
    let version = version_after_token(agent, token);
    let headless = agent.contains("HeadlessChrome");
    Some(format_browser_label(name, version.as_deref(), headless))
}

#[cfg(test)]
mod label_tests {
    use super::label_from_user_agent;

    #[test]
    fn a_user_agent_gives_the_browser_and_its_version() {
        let chrome = "Mozilla/5.0 (Macintosh) AppleWebKit/537.36 Chrome/155.0.7000.1 Safari/537.36";
        assert_eq!(
            label_from_user_agent(chrome).as_deref(),
            Some("Chrome 155.0.7000.1")
        );
        let headless = "Mozilla/5.0 AppleWebKit/537.36 HeadlessChrome/155.0.7000.1 Safari/537.36";
        assert_eq!(
            label_from_user_agent(headless).as_deref(),
            Some("Chrome 155.0.7000.1 / headless")
        );
        let edge = "Mozilla/5.0 Chrome/155.0.7000.1 Safari/537.36 Edg/155.0.2000.3";
        assert_eq!(
            label_from_user_agent(edge).as_deref(),
            Some("Edge 155.0.2000.3")
        );
        let firefox = "Mozilla/5.0 (X11; Linux) Gecko/20100101 Firefox/140.0";
        assert_eq!(
            label_from_user_agent(firefox).as_deref(),
            Some("Firefox 140.0")
        );
        assert_eq!(label_from_user_agent("curl/8.0"), None);
    }
}
