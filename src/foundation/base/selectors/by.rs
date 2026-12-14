//! W3C WebDriver and Selenium locator strategies ([`By`]).

use crate::error::SeleniumBaseError;

/// The 8 locator strategies defined by W3C WebDriver and Selenium.
///
/// Matches Python Selenium's `selenium.webdriver.common.by.By` constants:
/// ```python
/// class By:
///     ID = "id"
///     NAME = "name"
///     XPATH = "xpath"
///     LINK_TEXT = "link text"
///     PARTIAL_LINK_TEXT = "partial link text"
///     TAG_NAME = "tag name"
///     CLASS_NAME = "class name"
///     CSS_SELECTOR = "css selector"
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum By {
    /// Select an element by id (`"id"`).
    #[serde(rename = "id")]
    Id,
    /// Select an element by name attribute (`"name"`).
    #[serde(rename = "name")]
    Name,
    /// Select an element by XPath expression (`"xpath"`).
    #[serde(rename = "xpath")]
    XPath,
    /// Select a link by exact text (`"link text"`).
    #[serde(rename = "link text")]
    LinkText,
    /// Select a link by partial text (`"partial link text"`).
    #[serde(rename = "partial link text")]
    PartialLinkText,
    /// Select an element by tag name (`"tag name"`).
    #[serde(rename = "tag name")]
    TagName,
    /// Select an element by class name (`"class name"`).
    #[serde(rename = "class name")]
    ClassName,
    /// Select an element by CSS selector (`"css selector"`).
    #[serde(rename = "css selector")]
    Css,
}

impl By {
    /// The string constant for ID (`"id"`).
    pub const ID: &'static str = "id";
    /// The string constant for NAME (`"name"`).
    pub const NAME: &'static str = "name";
    /// The string constant for XPATH (`"xpath"`).
    pub const XPATH: &'static str = "xpath";
    /// The string constant for LINK_TEXT (`"link text"`).
    pub const LINK_TEXT: &'static str = "link text";
    /// The string constant for PARTIAL_LINK_TEXT (`"partial link text"`).
    pub const PARTIAL_LINK_TEXT: &'static str = "partial link text";
    /// The string constant for TAG_NAME (`"tag name"`).
    pub const TAG_NAME: &'static str = "tag name";
    /// The string constant for CLASS_NAME (`"class name"`).
    pub const CLASS_NAME: &'static str = "class name";
    /// The string constant for CSS_SELECTOR (`"css selector"`).
    pub const CSS_SELECTOR: &'static str = "css selector";

    /// Returns the canonical Selenium strategy name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Id => Self::ID,
            Self::Name => Self::NAME,
            Self::XPath => Self::XPATH,
            Self::LinkText => Self::LINK_TEXT,
            Self::PartialLinkText => Self::PARTIAL_LINK_TEXT,
            Self::TagName => Self::TAG_NAME,
            Self::ClassName => Self::CLASS_NAME,
            Self::Css => Self::CSS_SELECTOR,
        }
    }
}

impl std::fmt::Display for By {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for By {
    type Err = SeleniumBaseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "id" => Ok(Self::Id),
            "name" => Ok(Self::Name),
            "xpath" => Ok(Self::XPath),
            "link text" | "link_text" | "link" => Ok(Self::LinkText),
            "partial link text" | "partial_link_text" | "partial link" | "partial_link" => {
                Ok(Self::PartialLinkText)
            }
            "tag name" | "tag_name" | "tag" => Ok(Self::TagName),
            "class name" | "class_name" | "class" => Ok(Self::ClassName),
            "css selector" | "css_selector" | "css" => Ok(Self::Css),
            other => Err(SeleniumBaseError::invalid_selector(format!(
                "unknown locator strategy: '{other}'"
            ))),
        }
    }
}
