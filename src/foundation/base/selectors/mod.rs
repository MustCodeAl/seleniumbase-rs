//! Element selectors: telling CSS, XPath and link text apart.
//!
//! Every method that takes a selector accepts a plain string, and the kind is
//! worked out from how the string begins, the same way Python SeleniumBase does
//! it:
//!
//! | Begins with | Kind |
//! |---|---|
//! | `/`, `./`, `../`, `(`, or an XPath axis such as `parent::` | XPath |
//! | `link=`, `link_text=`, `text=` | link text, exactly |
//! | `partial_link=`, `partial_link_text=`, `partial_text=`, `p_link=`, `p_link_text=`, `p_text=` | link text, containing |
//! | anything else | CSS |
//!
//! A selector that crosses shadow roots, such as `my-app::shadow button`, is
//! CSS as a whole, whatever its first piece looks like: the engines cut it at
//! each `::shadow` (see `utils::shadow`) and read the
//! first piece as any selector, and the others as CSS inside the shadow root
//! of the element before them. One that ends on `::shadow` is refused.

//!
//! [`SelectorRef`] borrows the string, [`Selector`] owns it and is what the
//! Pure CDP engine (`sb_cdp`) sends to the page already
//! tagged with its kind. Use the explicit constructors ([`Selector::css`],
//! [`Selector::xpath`]) when a string would be misread: the guess never
//! applies to them.
//!
//! `From` (what a method does with the string it is given) never fails and keeps
//! the text as written. The strict form for text that crosses an external
//! boundary is [`FromStr`] (`"#a".parse::<Selector>()`),
//! which also runs [`Selector::check`], the one place the rule of what no
//! engine accepts is written (empty or blank text, CSS that ends on `::shadow`).
//! SeleniumBase's `:contains("text")` pseudo-class is not CSS: the selector
//! keeps it, and [`Selector::lookup_form`] is the one place it becomes XPath,
//! when an engine looks the element up.

use std::borrow::Cow;
use std::str::FromStr;

#[cfg(feature = "webdriver")]
use thirtyfour::By as WebDriverBy;

use crate::base::shadow::{is_shadow_selector, shadow_chain};
#[cfg(doc)]
use crate::error::ErrorKind;
use crate::error::SeleniumBaseError;
#[cfg(any(feature = "mcp-server", test, doc))]
pub(crate) use crate::error::selector::is_lookup_selector;
use crate::error::selector::{AutoKind, classify_auto};
pub use crate::error::selector::{
    is_link_text_selector, is_partial_link_text_selector, is_xpath_selector,
};

mod css_to_xpath;
#[cfg(test)]
mod tests;
mod xpath;

pub(crate) use css_to_xpath::css_to_relative_xpath;
#[cfg(any(feature = "webdriver", test))]
pub(crate) use css_to_xpath::css_to_xpath;
pub(crate) use xpath::xpath_root_branch;
pub use xpath::xpath_to_css;
#[cfg(test)]
pub(super) use xpath::xpath_union_branches;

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

    /// Builds an owned [`Selector`] using this strategy and the given value.
    #[must_use]
    pub fn selector(self, value: impl Into<String>) -> Selector {
        match self {
            Self::Id => Selector::Id(value.into()),
            Self::Name => Selector::Name(value.into()),
            Self::XPath => Selector::XPath(value.into()),
            Self::LinkText => Selector::LinkText(value.into()),
            Self::PartialLinkText => Selector::PartialLinkText(value.into()),
            Self::TagName => Selector::TagName(value.into()),
            Self::ClassName => Selector::ClassName(value.into()),
            Self::Css => Selector::Css(value.into()),
        }
    }

    /// Builds a borrowed [`SelectorRef`] using this strategy and the given value.
    #[must_use]
    pub const fn selector_ref<'a>(self, value: &'a str) -> SelectorRef<'a> {
        match self {
            Self::Id => SelectorRef::Id(value),
            Self::Name => SelectorRef::Name(value),
            Self::XPath => SelectorRef::XPath(value),
            Self::LinkText => SelectorRef::LinkText(value),
            Self::PartialLinkText => SelectorRef::PartialLinkText(value),
            Self::TagName => SelectorRef::TagName(value),
            Self::ClassName => SelectorRef::ClassName(value),
            Self::Css => SelectorRef::Css(value),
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

/// A selector that borrows its text, with its kind decided.
///
/// [`SelectorRef::auto`] decides the kind from the text; build a variant
/// yourself to skip the guess.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SelectorRef<'a> {
    /// A link whose text is exactly this (`By::LINK_TEXT`).
    LinkText(&'a str),
    /// A link whose text contains this (`By::PARTIAL_LINK_TEXT`).
    PartialLinkText(&'a str),
    /// A CSS selector (`By::CSS_SELECTOR`).
    Css(&'a str),
    /// An XPath expression (`By::XPATH`).
    XPath(&'a str),
    /// An element id (`By::ID`). Unlike `Css("#id")` it needs no escaping, whatever
    /// characters the id contains.
    Id(&'a str),
    /// An element name attribute (`By::NAME`).
    Name(&'a str),
    /// An element tag name (`By::TAG_NAME`).
    TagName(&'a str),
    /// An element class name (`By::CLASS_NAME`).
    ClassName(&'a str),
}

/// SeleniumBase's own `:contains("text")` pseudo-class. It is not CSS, so a
/// browser's `querySelector` rejects it; SeleniumBase rewrites it as XPath.
const CONTAINS_PSEUDO: &str = ":contains(";

/// What separates the pieces of a chain in the name of an element found from
/// another one (`#cart >> .row`), as `Locator`'s `Display` writes it.
#[cfg(any(feature = "webdriver", test))]
pub(crate) const CHAIN_SEPARATOR: &str = " >> ";

/// What an element found by position is called: `element at (10, 20)`.
///
/// It is a description, not a selector (see [`is_lookup_selector`]).
#[cfg(any(feature = "webdriver", test))]
pub(crate) fn point_name(x: i64, y: i64) -> String {
    format!("{POINT_NAME}{x}, {y})")
}

/// The start of [`point_name`].
#[cfg(any(feature = "webdriver", test))]
const POINT_NAME: &str = "element at (";

/// Whether `name`, as an error or an element carries it, is a selector the page
/// can be asked about.
///
/// The XPath for a CSS selector that uses `:contains()`, written from the
/// context node (`.//p[...]`) so that a search from an element stays inside it
/// and a search from the page still matches the same elements, or `None` when the
/// selector is more than the converter understands (it is then left as CSS and
/// the browser reports the problem).
pub(super) fn contains_to_xpath(css: &str) -> Option<String> {
    match css_to_relative_xpath(css) {
        Ok(xpath) => Some(xpath),
        Err(error) => {
            tracing::debug!(
                selector = css,
                error = %error,
                "leaving unsupported :contains() selector as CSS"
            );
            None
        }
    }
}

/// The error for a selector with nothing in it, whatever its kind.
fn empty_selector() -> SeleniumBaseError {
    SeleniumBaseError::invalid_selector("selector value cannot be empty".to_owned())
}

/// `text` as an XPath string literal, quoted so that any content is safe.
pub(super) fn xpath_string_literal(text: &str) -> String {
    if !text.contains('\'') {
        format!("'{text}'")
    } else if !text.contains('"') {
        format!("\"{text}\"")
    } else {
        let parts: Vec<String> = text.split('\'').map(|part| format!("'{part}'")).collect();
        format!("concat({})", parts.join(", \"'\", "))
    }
}

impl<'a> SelectorRef<'a> {
    /// Detects the lookup strategy for `selector` the way SeleniumBase does,
    /// so callers can pass CSS, XPath, or a prefixed link-text selector to the
    /// same method.
    ///
    /// Detection order matches the upstream framework: partial link text, then
    /// link text, then XPath, then CSS as the fallback. The prefixes do not
    /// overlap, so the order only matters for the fallback. Everything after
    /// a link-text prefix is the text, even if it looks like another kind of
    /// selector (`text=//div` is a link whose text is `//div`).
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::utils::selectors::SelectorRef;
    ///
    /// assert_eq!(SelectorRef::auto("#submit"), SelectorRef::Css("#submit"));
    /// assert_eq!(SelectorRef::auto("[name=q]"), SelectorRef::Css("[name=q]"));
    /// assert_eq!(SelectorRef::auto("//div[@id='x']"), SelectorRef::XPath("//div[@id='x']"));
    /// assert_eq!(SelectorRef::auto("parent::div"), SelectorRef::XPath("parent::div"));
    /// assert_eq!(SelectorRef::auto("link=Home"), SelectorRef::LinkText("Home"));
    /// assert_eq!(SelectorRef::auto("p_text=Hom"), SelectorRef::PartialLinkText("Hom"));
    /// ```
    #[must_use]
    pub fn auto(selector: &'a str) -> Self {
        match classify_auto(selector) {
            (AutoKind::PartialLinkText, rest) => Self::PartialLinkText(rest),
            (AutoKind::LinkText, rest) => Self::LinkText(rest),
            (AutoKind::XPath, value) => Self::XPath(value),
            (AutoKind::Css, value) => Self::Css(value),
        }
    }

    /// Creates an ID selector (`By::ID`).
    #[must_use]
    pub const fn id(id: &'a str) -> Self {
        Self::Id(id)
    }

    /// Creates a Name selector (`By::NAME`).
    #[must_use]
    pub const fn name(name: &'a str) -> Self {
        Self::Name(name)
    }

    /// Creates an XPath selector (`By::XPATH`).
    #[must_use]
    pub const fn xpath(expression: &'a str) -> Self {
        Self::XPath(expression)
    }

    /// Creates a Link Text selector (`By::LINK_TEXT`).
    #[must_use]
    pub const fn link_text(text: &'a str) -> Self {
        Self::LinkText(text)
    }

    /// Creates a Partial Link Text selector (`By::PARTIAL_LINK_TEXT`).
    #[must_use]
    pub const fn partial_link_text(text: &'a str) -> Self {
        Self::PartialLinkText(text)
    }

    /// Creates a Tag Name selector (`By::TAG_NAME`).
    #[must_use]
    pub const fn tag_name(tag: &'a str) -> Self {
        Self::TagName(tag)
    }

    /// Alias for [`tag_name`](Self::tag_name).
    #[must_use]
    pub const fn tag(tag: &'a str) -> Self {
        Self::tag_name(tag)
    }

    /// Creates a Class Name selector (`By::CLASS_NAME`).
    #[must_use]
    pub const fn class_name(class: &'a str) -> Self {
        Self::ClassName(class)
    }

    /// Alias for [`class_name`](Self::class_name).
    #[must_use]
    pub const fn class(class: &'a str) -> Self {
        Self::class_name(class)
    }

    /// Creates a CSS selector (`By::CSS_SELECTOR`), taken literally with no detection.
    #[must_use]
    pub const fn css(selector: &'a str) -> Self {
        Self::Css(selector)
    }

    /// Returns the locator strategy of this selector.
    #[must_use]
    pub const fn by(&self) -> By {
        match self {
            Self::Id(_) => By::Id,
            Self::Name(_) => By::Name,
            Self::XPath(_) => By::XPath,
            Self::LinkText(_) => By::LinkText,
            Self::PartialLinkText(_) => By::PartialLinkText,
            Self::TagName(_) => By::TagName,
            Self::ClassName(_) => By::ClassName,
            Self::Css(_) => By::Css,
        }
    }

    /// Returns the canonical Selenium strategy string (`"id"`, `"name"`, `"xpath"`, `"link text"`, `"partial link text"`, `"tag name"`, `"class name"`, `"css selector"`).
    #[must_use]
    pub const fn strategy_name(&self) -> &'static str {
        self.by().as_str()
    }

    /// The text of the selector, without the prefix that names its kind.
    #[must_use]
    pub const fn as_str(self) -> &'a str {
        match self {
            Self::Css(value)
            | Self::XPath(value)
            | Self::LinkText(value)
            | Self::PartialLinkText(value)
            | Self::Id(value)
            | Self::Name(value)
            | Self::TagName(value)
            | Self::ClassName(value) => value,
        }
    }

    /// Converts an auto-detected selector straight into a `By` locator.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) when `selector` is empty
    /// or contains only whitespace.
    #[cfg(feature = "webdriver")]
    pub(crate) fn auto_by(selector: &'a str) -> Result<WebDriverBy, SeleniumBaseError> {
        Self::auto(selector).to_by()
    }

    /// Converts this selector into a WebDriver locator.
    ///
    /// A CSS selector that uses SeleniumBase's `:contains("text")` pseudo-class,
    /// which is not CSS and which browsers reject, becomes the equivalent XPath
    /// expression, as it does in SeleniumBase.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) when the text is empty
    /// or contains only whitespace.
    #[cfg(feature = "webdriver")]
    pub(crate) fn to_by(self) -> Result<WebDriverBy, SeleniumBaseError> {
        match self {
            // An id needs no escaping, so it keeps the locator that names it.
            Self::Id(value) if !value.trim().is_empty() => Ok(WebDriverBy::Id(value.to_owned())),
            Self::Id(_) => Err(empty_selector()),
            Self::Name(value) if !value.trim().is_empty() => {
                Ok(WebDriverBy::Name(value.to_owned()))
            }
            Self::Name(_) => Err(empty_selector()),
            Self::TagName(value) if !value.trim().is_empty() => {
                Ok(WebDriverBy::Tag(value.to_owned()))
            }
            Self::TagName(_) => Err(empty_selector()),
            Self::ClassName(value) if !value.trim().is_empty() => {
                Ok(WebDriverBy::ClassName(value.to_owned()))
            }
            Self::ClassName(_) => Err(empty_selector()),
            // The rule and the rewrite are `Selector`'s, once for every engine.
            other => Selector::from(other).to_by(),
        }
    }
}

/// An owned element selector, the `String` to [`SelectorRef`]'s `&str`.
///
/// Strings convert into a `Selector` with the same rules SeleniumBase
/// uses, so `"#login"`, `"//form/button"` and `"link=Sign in"` all work. The
/// kind is decided once, here, and sent to the page already tagged.
///
/// The XPath that [`containing_text`](Self::containing_text), [`text`](Self::text),
/// [`label`](Self::label) and [`role`](Self::role) write starts at the context node
/// (`.//`). From a page that is the whole document, as `//` would be; from an
/// `Element` it stays inside the element, where
/// `Element::find` refuses a path from the root of the page.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::utils::selectors::Selector;
///
/// assert_eq!(Selector::from("#login"), Selector::css("#login"));
/// assert_eq!(Selector::from("//form/button"), Selector::xpath("//form/button"));
/// assert_eq!(Selector::from("link=Sign in"), Selector::link_text("Sign in"));
///
/// // Name the kind to skip the guessing.
/// assert!(matches!(Selector::css("//not-really"), Selector::Css(_)));
/// ```
///
/// The list of kinds is closed here and open to the future: the enum is
/// `#[non_exhaustive]`, so a `match` in another crate needs a `_` arm and a
/// new kind (a test id, an accessibility role) is not a breaking change.
/// Inside this crate every `match` is exhaustive, so a new kind fails to
/// compile where it is not handled.
///
/// A string is read as a selector by [`From`], which never fails and keeps
/// the text as written (a `p:contains("x")` selector included: the rewrite
/// that browsers need happens at [`lookup_form`](Self::lookup_form), when
/// an engine looks the element up). Text that crosses an external boundary
/// (an MCP argument, the command line, a saved file) takes the strict form,
/// [`FromStr`], which is [`From`] followed by [`check`](Self::check).
///
/// `Display` is the human form, not a round trip: `Selector::css("//x")`
/// displays as `//x`, which the guess reads as XPath. The lossless form is
/// the serde one, `{"kind": "css", "value": "//x"}`.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Selector {
    /// A CSS selector (`By::CSS_SELECTOR`).
    Css(String),
    /// An XPath expression (`By::XPATH`).
    #[serde(rename = "xpath")]
    XPath(String),
    /// A link whose text is exactly this (`By::LINK_TEXT`).
    LinkText(String),
    /// A link whose text contains this (`By::PARTIAL_LINK_TEXT`).
    PartialLinkText(String),
    /// An element id (`By::ID`).
    Id(String),
    /// An element name attribute (`By::NAME`).
    Name(String),
    /// An element tag name (`By::TAG_NAME`).
    TagName(String),
    /// An element class name (`By::CLASS_NAME`).
    ClassName(String),
}

impl Selector {
    /// Creates a CSS selector (`By::CSS_SELECTOR`), taken literally with no detection.
    #[must_use]
    pub fn css(selector: impl Into<String>) -> Self {
        Self::Css(selector.into())
    }

    /// Creates an XPath selector (`By::XPATH`), taken literally with no detection.
    #[must_use]
    pub fn xpath(expression: impl Into<String>) -> Self {
        Self::XPath(expression.into())
    }

    /// Creates an ID selector (`By::ID`).
    #[must_use]
    pub fn id(id: impl Into<String>) -> Self {
        Self::Id(id.into())
    }

    /// Creates a Name selector (`By::NAME`).
    #[must_use]
    pub fn name(name: impl Into<String>) -> Self {
        Self::Name(name.into())
    }

    /// Creates a selector for a link with exactly this text (`By::LINK_TEXT`).
    #[must_use]
    pub fn link_text(text: impl Into<String>) -> Self {
        Self::LinkText(text.into())
    }

    /// Creates a selector for a link whose text contains this (`By::PARTIAL_LINK_TEXT`).
    #[must_use]
    pub fn partial_link_text(text: impl Into<String>) -> Self {
        Self::PartialLinkText(text.into())
    }

    /// Creates a Tag Name selector (`By::TAG_NAME`).
    #[must_use]
    pub fn tag_name(tag: impl Into<String>) -> Self {
        Self::TagName(tag.into())
    }

    /// Alias for [`tag_name`](Self::tag_name).
    #[must_use]
    pub fn tag(tag: impl Into<String>) -> Self {
        Self::tag_name(tag)
    }

    /// Creates a Class Name selector (`By::CLASS_NAME`).
    #[must_use]
    pub fn class_name(class: impl Into<String>) -> Self {
        Self::ClassName(class.into())
    }

    /// Alias for [`class_name`](Self::class_name).
    #[must_use]
    pub fn class(class: impl Into<String>) -> Self {
        Self::class_name(class)
    }

    /// Tag-only [`SelectorRef`] with empty payload for `const` variant delegation.
    const fn tag_ref(&self) -> SelectorRef<'static> {
        match self {
            Self::Css(_) => SelectorRef::Css(""),
            Self::XPath(_) => SelectorRef::XPath(""),
            Self::LinkText(_) => SelectorRef::LinkText(""),
            Self::PartialLinkText(_) => SelectorRef::PartialLinkText(""),
            Self::Id(_) => SelectorRef::Id(""),
            Self::Name(_) => SelectorRef::Name(""),
            Self::TagName(_) => SelectorRef::TagName(""),
            Self::ClassName(_) => SelectorRef::ClassName(""),
        }
    }

    /// Returns the locator strategy of this selector.
    #[must_use]
    pub const fn by(&self) -> By {
        self.tag_ref().by()
    }

    /// Returns the canonical Selenium strategy string (`"id"`, `"name"`, `"xpath"`, `"link text"`, `"partial link text"`, `"tag name"`, `"class name"`, `"css selector"`).
    #[must_use]
    pub const fn strategy_name(&self) -> &'static str {
        self.by().as_str()
    }

    /// The text of the selector, without the prefix that names its kind:
    /// `Home` for the link text `link=Home`, the expression for an XPath.
    ///
    /// ```
    /// use seleniumbase_rs::utils::selectors::Selector;
    ///
    /// assert_eq!(Selector::from("link=Home").as_str(), "Home");
    /// assert_eq!(Selector::from("#login").as_str(), "#login");
    /// ```
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.as_selector_ref().as_str()
    }

    /// Checks that no engine will refuse this selector before it can match.
    ///
    /// This is the one place the rule is written: a selector is refused when
    /// its text is empty or only white space, or when it is CSS that crosses a
    /// shadow root and ends on one (`my-app ::shadow`), which cannot be cut
    /// into pieces. [`FromStr`] runs it; the engines run it before a wait
    /// starts, so a selector that can never match fails at once, not after the
    /// timeout.
    ///
    /// ```
    /// use seleniumbase_rs::utils::selectors::Selector;
    ///
    /// assert!(Selector::from("#login").check().is_ok());
    /// assert!(Selector::css("  ").check().is_err());
    /// assert!(Selector::css("my-app ::shadow").check().is_err());
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) when the rule above refuses it.
    pub fn check(&self) -> Result<(), SeleniumBaseError> {
        if self.as_str().trim().is_empty() {
            return Err(empty_selector());
        }
        if let Self::Css(css) = self
            && is_shadow_selector(css)
        {
            shadow_chain(css)?;
        }
        Ok(())
    }

    /// The selector as an engine looks it up: the one place a selector is
    /// rewritten.
    ///
    /// SeleniumBase's `:contains("text")` pseudo-class is not CSS, so a
    /// browser's `querySelector` rejects it: a CSS selector that uses it
    /// becomes the equivalent XPath, written from the context node
    /// (`.//p[...]`) so that a search from an element stays inside it. Any
    /// other selector is returned as it is, borrowed, and so is one that
    /// crosses a shadow root (it is cut into pieces first) and one the
    /// converter does not understand (the browser then reports the problem).
    ///
    /// A selector keeps the text it was written with: `Display`, the
    /// recorder and generated test code show `p:contains("x")`, and only
    /// what is sent to the browser is this form.
    ///
    /// ```
    /// use seleniumbase_rs::utils::selectors::Selector;
    ///
    /// let selector = Selector::from("p:contains('x')");
    /// assert_eq!(selector.to_string(), "p:contains('x')");
    /// assert_eq!(
    ///     selector.lookup_form().into_owned(),
    ///     Selector::xpath(".//p[contains(., 'x')]"),
    /// );
    /// ```
    #[must_use]
    pub fn lookup_form(&self) -> Cow<'_, Self> {
        match self {
            Self::Css(css) if css.contains(CONTAINS_PSEUDO) && !is_shadow_selector(css) => {
                contains_to_xpath(css)
                    .map_or(Cow::Borrowed(self), |xpath| Cow::Owned(Self::XPath(xpath)))
            }
            Self::Css(_)
            | Self::XPath(_)
            | Self::LinkText(_)
            | Self::PartialLinkText(_)
            | Self::Id(_)
            | Self::Name(_)
            | Self::TagName(_)
            | Self::ClassName(_) => Cow::Borrowed(self),
        }
    }

    /// The WebDriver locator that finds this selector: [`check`](Self::check),
    /// then [`lookup_form`](Self::lookup_form), then the locator of its kind.
    ///
    /// A CSS selector that crosses a shadow root stays whole, for the session to
    /// cut and follow root by root.
    ///
    /// # Errors
    ///
    /// As [`check`](Self::check).
    #[cfg(feature = "webdriver")]
    pub(crate) fn to_by(&self) -> Result<WebDriverBy, SeleniumBaseError> {
        self.check()?;
        Ok(match &*self.lookup_form() {
            Self::Css(value) => WebDriverBy::Css(value.clone()),
            Self::XPath(value) => WebDriverBy::XPath(value.clone()),
            Self::LinkText(value) => WebDriverBy::LinkText(value.clone()),
            Self::PartialLinkText(value) => WebDriverBy::PartialLinkText(value.clone()),
            Self::Id(value) => WebDriverBy::Id(value.clone()),
            Self::Name(value) => WebDriverBy::Name(value.clone()),
            Self::TagName(value) => WebDriverBy::Tag(value.clone()),
            Self::ClassName(value) => WebDriverBy::ClassName(value.clone()),
        })
    }

    /// Creates a selector for elements that contain `text`, the way
    /// SeleniumBase's `find_element_by_text` finds them.
    ///
    /// With a `tag`, that is every `tag` element whose text contains `text`,
    /// which is what `tag:contains("text")` means in SeleniumBase. Without one it
    /// is the innermost elements that hold the text themselves, so a page's
    /// `<html>` and `<body>` do not match just because they contain everything.
    /// Runs of white space in `text` and in the page count as one space.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::utils::selectors::Selector;
    ///
    /// assert_eq!(
    ///     Selector::containing_text("Sign in", Some("button")),
    ///     Selector::xpath(".//button[contains(normalize-space(.), 'Sign in')]"),
    /// );
    /// ```
    pub fn containing_text(text: impl AsRef<str>, tag: Option<&str>) -> Self {
        let wanted = text
            .as_ref()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let literal = xpath_string_literal(&wanted);
        let tag = tag
            .map(str::trim)
            .filter(|tag| {
                !tag.is_empty()
                    && tag
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '*'))
            })
            .map(str::to_owned);
        match tag {
            Some(tag) => Self::XPath(format!(".//{tag}[contains(normalize-space(.), {literal})]")),
            None => Self::XPath(format!(
                ".//*[text()[contains(normalize-space(.), {literal})]]"
            )),
        }
    }

    /// Borrows this selector as a [`SelectorRef`].
    #[must_use]
    pub fn as_selector(&self) -> SelectorRef<'_> {
        self.as_selector_ref()
    }

    /// Borrows this selector as a [`SelectorRef`].
    #[must_use]
    pub fn as_selector_ref(&self) -> SelectorRef<'_> {
        match self {
            Self::Css(value) => SelectorRef::Css(value),
            Self::XPath(value) => SelectorRef::XPath(value),
            Self::LinkText(value) => SelectorRef::LinkText(value),
            Self::PartialLinkText(value) => SelectorRef::PartialLinkText(value),
            Self::Id(value) => SelectorRef::Id(value),
            Self::Name(value) => SelectorRef::Name(value),
            Self::TagName(value) => SelectorRef::TagName(value),
            Self::ClassName(value) => SelectorRef::ClassName(value),
        }
    }

    /// Elements that show `text`, the way Playwright's `getByText` finds them:
    /// the innermost elements whose text contains `text`, ignoring ASCII case,
    /// or ([`TextMatching::Exact`]) whose whole text is `text`, case and all. Buttons made
    /// with `<input type="submit">` (and `button`, `reset`) match by their
    /// value. Runs of white space count as one space, and `<script>` and
    /// `<style>` never match, nor does anything in the `<head>`.
    ///
    /// This is an approximation written in XPath 1.0: only ASCII letters are
    /// folded for the case-insensitive match.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::utils::selectors::{Selector, TextMatching};
    ///
    /// let Selector::XPath(xpath) = Selector::text("Sign in", TextMatching::Exact) else {
    ///     unreachable!()
    /// };
    /// assert!(xpath.contains("normalize-space(.)='Sign in'"));
    /// ```
    pub fn text(text: impl AsRef<str>, matching: TextMatching) -> Self {
        let text = text.as_ref();
        let content = text_match(".", text, matching);
        let value = text_match("@value", text, matching);
        Self::XPath(format!(
            ".//*[not(ancestor-or-self::head)]\
             [not(self::script or self::style or self::noscript or self::template)]\
             [({content} and not(.//*[{content}])) or \
             (self::input and (@type='button' or @type='submit' or @type='reset') and {value})]"
        ))
    }

    /// The element itself when its text contains `text`, ignoring ASCII case:
    /// Playwright's `filter({ hasText })`. As a step after another selector
    /// (`page.locator("li").locator(Selector::has_text("Shoes"))`) it keeps
    /// the matches of that selector whose text contains `text`.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::utils::selectors::Selector;
    ///
    /// assert!(matches!(Selector::has_text("Shoes"), Selector::XPath(x) if x.starts_with("self::*[")));
    /// ```
    pub fn has_text(text: impl AsRef<str>) -> Self {
        Self::XPath(format!(
            "self::*[{}]",
            text_match(".", text.as_ref(), TextMatching::Contains)
        ))
    }

    /// Form controls labelled `text`, the way Playwright's `getByLabel` finds
    /// them: by a `<label for>` that names the control's id, by a `<label>`
    /// around the control, or by its `aria-label`. The label matches as in
    /// [`text`](Self::text): containing `text` with ASCII case ignored, or the
    /// whole label for [`TextMatching::Exact`]. `aria-labelledby` is not followed.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::utils::selectors::{Selector, TextMatching};
    ///
    /// let Selector::XPath(xpath) = Selector::label("Email", TextMatching::Contains) else {
    ///     unreachable!()
    /// };
    /// assert!(xpath.contains("//label["));
    /// ```
    pub fn label(text: impl AsRef<str>, matching: TextMatching) -> Self {
        let text = text.as_ref();
        let by_label = text_match(".", text, matching);
        let by_aria = text_match("@aria-label", text, matching);
        Self::XPath(format!(
            ".//*[(self::input and not(@type='hidden')) or self::textarea or self::select or \
             self::button or self::meter or self::output or self::progress or \
             @role='textbox' or @role='combobox' or @role='checkbox' or @role='radio' or \
             @role='switch' or @role='slider' or @role='spinbutton' or @role='listbox']\
             [(@id and @id=//label[{by_label}]/@for) or ancestor::label[{by_label}] or \
             (@aria-label and {by_aria})]"
        ))
    }

    /// Elements with the ARIA `role`, and with `name` as their accessible name
    /// when one is given: an approximation of Playwright's `getByRole` (and of
    /// Puppeteer's `aria/` selectors) in XPath, for engines without an
    /// accessibility tree query.
    ///
    /// An element has the role when its `role` attribute says so, or when it
    /// has no `role` attribute and is the native element for it: `<button>`
    /// and `<input type="submit">` for `button`, `<a href>` for `link`,
    /// `<input type="checkbox">` for `checkbox`, `<h1>` to `<h6>` for
    /// `heading`, `<select>` for `combobox`, and so on for the common roles.
    /// An empty `role` matches any element.
    ///
    /// The name matches the `aria-label`, the text, the `value`, the `title` or
    /// the `alt` of the element, or the text of its `<label>`: containing
    /// `name` with ASCII case ignored, or the whole of it for [`TextMatching::Exact`]. With no
    /// role, the text match takes the innermost element, so the page's
    /// `<body>` does not match because it contains everything.
    ///
    /// Not covered: `aria-labelledby`, hidden elements being skipped, roles
    /// that depend on context (a `<header>` inside an `<article>` is not a
    /// banner), and states such as `checked` or `level`.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::utils::selectors::{Selector, TextMatching};
    ///
    /// let Selector::XPath(xpath) = Selector::role("button", Some("Sign in"), TextMatching::Contains) else {
    ///     unreachable!()
    /// };
    /// assert!(xpath.starts_with(".//*[@role='button' or (not(@role) and (self::button"));
    /// assert!(xpath.contains("'sign in'"));
    /// ```
    #[must_use]
    pub fn role(role: &str, name: Option<&str>, matching: TextMatching) -> Self {
        let role = role.trim();
        let mut xpath = String::from(".//*");
        if !role.is_empty() {
            let explicit = format!("@role={}", xpath_string_literal(role));
            match implicit_role(role) {
                Some(native) => {
                    xpath.push_str(&format!("[{explicit} or (not(@role) and ({native}))]"));
                }
                None => xpath.push_str(&format!("[{explicit}]")),
            }
        }
        if let Some(name) = name {
            let by = |value: &str| text_match(value, name, matching);
            let content = by(".");
            let content = if role.is_empty() {
                format!("({content} and not(.//*[{content}]))")
            } else {
                content
            };
            xpath.push_str(&format!(
                "[{} or {content} or {} or {} or {} or (@id and @id=//label[{}]/@for) or \
                 ancestor::label[{}]]",
                by("@aria-label"),
                by("@value"),
                by("@title"),
                by("@alt"),
                by("."),
                by("."),
            ));
        }
        Self::XPath(xpath)
    }
}

/// How [`Selector::text`], [`Selector::label`] and [`Selector::role`]
/// compare the text they are given with the text of the page: Playwright's
/// `exact` option of `getByText`, `getByLabel` and `getByRole`, as a name.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::utils::selectors::{Selector, TextMatching};
///
/// let Selector::XPath(xpath) = Selector::label("Email", TextMatching::Exact) else {
///     unreachable!()
/// };
/// assert!(xpath.contains("normalize-space(.)='Email'"));
/// assert_eq!(TextMatching::default(), TextMatching::Contains);
/// ```
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TextMatching {
    /// The text of the page contains the text, ASCII case ignored. The default.
    #[default]
    Contains,
    /// The whole text of the page is the text, case and all.
    Exact,
}

/// The ASCII capitals and their lower-case forms, for XPath's `translate()`:
/// XPath 1.0 has no `lower-case()`, so case-insensitive matching folds ASCII
/// letters only.
const XPATH_UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
/// See [`XPATH_UPPER`].
const XPATH_LOWER: &str = "abcdefghijklmnopqrstuvwxyz";

/// An XPath test that the string of `value` (an XPath expression such as `.`
/// or `@title`) matches `text`, white space collapsed on both sides: equal
/// for [`TextMatching::Exact`], else containing `text` with ASCII case ignored.
fn text_match(value: &str, text: &str, matching: TextMatching) -> String {
    let wanted = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match matching {
        TextMatching::Exact => {
            format!("normalize-space({value})={}", xpath_string_literal(&wanted))
        }
        TextMatching::Contains => format!(
            "contains(translate(normalize-space({value}), '{XPATH_UPPER}', '{XPATH_LOWER}'), {})",
            xpath_string_literal(&wanted.to_ascii_lowercase())
        ),
    }
}

/// The XPath test, on the element itself, for the native elements that have
/// `role` without a `role` attribute, or `None` for a role no native element
/// has.
fn implicit_role(role: &str) -> Option<&'static str> {
    Some(match role {
        "article" => "self::article",
        "banner" => "self::header",
        "button" => {
            "self::button or self::summary or (self::input and (@type='button' or \
             @type='submit' or @type='reset' or @type='image'))"
        }
        "cell" => "self::td",
        "checkbox" => "self::input and @type='checkbox'",
        "columnheader" => "self::th",
        "combobox" => {
            "(self::select and not(@multiple) and not(@size > 1)) or (self::input and @list)"
        }
        "complementary" => "self::aside",
        "contentinfo" => "self::footer",
        "definition" => "self::dd",
        "dialog" => "self::dialog",
        "figure" => "self::figure",
        "form" => "self::form",
        "group" => "self::fieldset or self::details or self::optgroup",
        "heading" => "self::h1 or self::h2 or self::h3 or self::h4 or self::h5 or self::h6",
        "img" => "self::img and not(@alt='')",
        "link" => "(self::a or self::area) and @href",
        "list" => "self::ul or self::ol or self::menu",
        "listbox" => "(self::select and (@multiple or @size > 1)) or self::datalist",
        "listitem" => "self::li",
        "main" => "self::main",
        "meter" => "self::meter",
        "navigation" => "self::nav",
        "option" => "self::option",
        "progressbar" => "self::progress",
        "radio" => "self::input and @type='radio'",
        "region" => "self::section",
        "row" => "self::tr",
        "rowgroup" => "self::thead or self::tbody or self::tfoot",
        "searchbox" => "self::input and @type='search'",
        "separator" => "self::hr",
        "slider" => "self::input and @type='range'",
        "spinbutton" => "self::input and @type='number'",
        "status" => "self::output",
        "table" => "self::table",
        "term" => "self::dt or self::dfn",
        "textbox" => {
            "self::textarea or (self::input and (not(@type) or @type='' or @type='text' or \
             @type='email' or @type='tel' or @type='url' or @type='password'))"
        }
        _ => return None,
    })
}

impl From<SelectorRef<'_>> for Selector {
    fn from(selector: SelectorRef<'_>) -> Self {
        match selector {
            SelectorRef::Css(value) => Self::Css(value.to_owned()),
            SelectorRef::XPath(value) => Self::XPath(value.to_owned()),
            SelectorRef::LinkText(value) => Self::LinkText(value.to_owned()),
            SelectorRef::PartialLinkText(value) => Self::PartialLinkText(value.to_owned()),
            SelectorRef::Id(value) => Self::Id(value.to_owned()),
            SelectorRef::Name(value) => Self::Name(value.to_owned()),
            SelectorRef::TagName(value) => Self::TagName(value.to_owned()),
            SelectorRef::ClassName(value) => Self::ClassName(value.to_owned()),
        }
    }
}

impl From<&str> for Selector {
    /// Classifies `selector` like SeleniumBase does, and never fails: the
    /// text is kept as written, `:contains("text")` included. That is not CSS,
    /// so [`lookup_form`](Selector::lookup_form) rewrites it as XPath, the
    /// way SeleniumBase runs it, when an engine looks the element up.
    /// [`FromStr`] is the strict form.
    fn from(selector: &str) -> Self {
        SelectorRef::auto(selector).into()
    }
}

impl FromStr for Selector {
    type Err = SeleniumBaseError;

    /// The strict form of `From<&str>`: the same
    /// classification, then [`check`](Selector::check), for text that crosses an
    /// external boundary (an MCP argument, the command line, a saved file).
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the text is empty or blank, or is
    /// CSS that ends on a `::shadow` combinator.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let selector = Self::from(text);
        selector.check()?;
        Ok(selector)
    }
}

impl From<String> for Selector {
    fn from(selector: String) -> Self {
        Self::from(selector.as_str())
    }
}

impl From<&String> for Selector {
    fn from(selector: &String) -> Self {
        Self::from(selector.as_str())
    }
}

impl From<&Selector> for Selector {
    /// A copy, so that a method that takes `impl Into<Selector>` also takes a
    /// selector it only borrows, and the kind (explicit or guessed) is kept.
    fn from(selector: &Selector) -> Self {
        selector.clone()
    }
}

impl std::fmt::Display for Selector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.as_selector_ref(), f)
    }
}

impl std::fmt::Display for SelectorRef<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Css(value) | Self::XPath(value) => f.write_str(value),
            Self::LinkText(value) => write!(f, "link={value}"),
            Self::PartialLinkText(value) => write!(f, "partial_link={value}"),
            Self::Id(value) => write!(f, "id={value}"),
            Self::Name(value) => write!(f, "name={value}"),
            Self::TagName(value) => write!(f, "tag={value}"),
            Self::ClassName(value) => write!(f, "class={value}"),
        }
    }
}

impl<S: Into<String>> From<(By, S)> for Selector {
    fn from((by, val): (By, S)) -> Self {
        by.selector(val)
    }
}

impl<'a> From<(By, &'a str)> for SelectorRef<'a> {
    fn from((by, val): (By, &'a str)) -> Self {
        by.selector_ref(val)
    }
}

impl<'a> From<(&'a str, &'a str)> for SelectorRef<'a> {
    fn from((by_str, val): (&'a str, &'a str)) -> Self {
        if let Ok(by) = by_str.parse::<By>() {
            by.selector_ref(val)
        } else {
            Self::auto(val)
        }
    }
}

impl<S: Into<String>> From<(&str, S)> for Selector {
    fn from((by_str, val): (&str, S)) -> Self {
        if let Ok(by) = by_str.parse::<By>() {
            by.selector(val)
        } else {
            Self::from(format!("{by_str}={}", val.into()))
        }
    }
}

/// `value` as a quoted CSS string, safe inside an attribute selector.
///
/// Backslashes, the quote character and line breaks are escaped, so no value
/// can end the string early and change the selector around it.
pub(crate) fn css_quoted(value: &str, quote: char) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push(quote);
    for c in value.chars() {
        match c {
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\a "),
            '\r' => quoted.push_str("\\d "),
            '\u{c}' => quoted.push_str("\\c "),
            '\0' => quoted.push('\u{fffd}'),
            c if c == quote => {
                quoted.push('\\');
                quoted.push(c);
            }
            c => quoted.push(c),
        }
    }
    quoted.push(quote);
    quoted
}

/// Kani proofs, run by the GitLab `kani` job (`cargo kani`); a normal build never compiles them.
#[cfg(kani)]
mod proofs {
    use super::{
        SelectorRef, is_link_text_selector, is_partial_link_text_selector, is_xpath_selector,
    };

    /// The longest selector the proofs explore: every UTF-8 text of up to this many bytes.
    const MAX_SELECTOR_BYTES: usize = 6;

    fn any_str(bytes: &[u8; MAX_SELECTOR_BYTES]) -> Option<&str> {
        let len: usize = kani::any();
        kani::assume(len <= MAX_SELECTOR_BYTES);
        std::str::from_utf8(&bytes[..len]).ok()
    }

    /// Reading any selector text classifies it without panicking (Kani checks every panic,
    /// overflow and out-of-bounds index on the way).
    #[kani::proof]
    #[kani::unwind(8)]
    fn any_selector_text_is_classified_without_panicking() {
        let bytes: [u8; MAX_SELECTOR_BYTES] = kani::any();
        let Some(text) = any_str(&bytes) else { return };
        let _ = SelectorRef::auto(text);
        let _ = is_xpath_selector(text);
        let _ = is_link_text_selector(text);
        let _ = is_partial_link_text_selector(text);
    }
}
