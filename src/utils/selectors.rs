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
//! each `::shadow` (see [`utils::shadow`](crate::utils::shadow)) and read the
//! first piece as any selector, and the others as CSS inside the shadow root
//! of the element before them. One that ends on `::shadow` is refused.

//!
//! [`SelectorRef`] borrows the string, [`Selector`] owns it and is what the
//! Pure CDP engine ([`sb_cdp`](crate::sb_cdp)) sends to the page already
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

use crate::error::SeleniumBaseError;
use crate::utils::shadow::{is_shadow_selector, shadow_chain};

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

/// XPath axis names that may introduce an expression, per the XPath
/// specification. A selector beginning with one of these followed by `::` is
/// an XPath expression rather than CSS. CSS pseudo-elements such as
/// `div::before` never begin with an axis name, so they are not misread.
const XPATH_AXES: [&str; 13] = [
    "ancestor-or-self",
    "ancestor",
    "attribute",
    "child",
    "descendant-or-self",
    "descendant",
    "following-sibling",
    "following",
    "namespace",
    "parent",
    "preceding-sibling",
    "preceding",
    "self",
];

/// Prefixes that mark a selector as link text, matching SeleniumBase.
const LINK_TEXT_PREFIXES: [&str; 3] = ["link=", "link_text=", "text="];

/// Prefixes that mark a selector as partial link text, matching SeleniumBase.
const PARTIAL_LINK_TEXT_PREFIXES: [&str; 6] = [
    "partial_link_text=",
    "partial_link=",
    "partial_text=",
    "p_link_text=",
    "p_link=",
    "p_text=",
];

/// SeleniumBase's own `:contains("text")` pseudo-class. It is not CSS, so a
/// browser's `querySelector` rejects it; SeleniumBase rewrites it as XPath.
const CONTAINS_PSEUDO: &str = ":contains(";

/// What separates the pieces of a chain in the name of an element found from
/// another one (`#cart >> .row`), as `Locator`'s `Display` writes it.
pub(crate) const CHAIN_SEPARATOR: &str = " >> ";

/// What an element found by position is called: `element at (10, 20)`.
///
/// It is a description, not a selector (see [`is_lookup_selector`]).
#[cfg(any(feature = "webdriver", test))]
pub(crate) fn point_name(x: i64, y: i64) -> String {
    format!("{POINT_NAME}{x}, {y})")
}

/// The start of [`point_name`].
const POINT_NAME: &str = "element at (";

/// Whether `name`, as an error or an element carries it, is a selector the page
/// can be asked about.
///
/// An element found from another one is called by the chain that led to it
/// (`#cart >> .row`), and one found by position by a description
/// (`element at (10, 20)`). Those say where an element came from; neither is a
/// selector, and a tool that looks the name up (a diagnosis of the page, a line
/// of the test to point at) skips them.
pub(crate) fn is_lookup_selector(name: &str) -> bool {
    !name.contains(CHAIN_SEPARATOR) && !name.starts_with(POINT_NAME)
}

/// The XPath for a CSS selector that uses `:contains()`, written from the
/// context node (`.//p[...]`) so that a search from an element stays inside it
/// and a search from the page still matches the same elements, or `None` when the
/// selector is more than the converter understands (it is then left as CSS and
/// the browser reports the problem).
fn contains_to_xpath(css: &str) -> Option<String> {
    css_to_relative_xpath(css).ok()
}

/// The error for a selector with nothing in it, whatever its kind.
fn empty_selector() -> SeleniumBaseError {
    SeleniumBaseError::invalid_selector("selector value cannot be empty".to_owned())
}

/// `text` as an XPath string literal, quoted so that any content is safe.
fn xpath_string_literal(text: &str) -> String {
    if !text.contains('\'') {
        format!("'{text}'")
    } else if !text.contains('"') {
        format!("\"{text}\"")
    } else {
        let parts: Vec<String> = text.split('\'').map(|part| format!("'{part}'")).collect();
        format!("concat({})", parts.join(", \"'\", "))
    }
}

/// Returns `true` when `selector` is an XPath expression.
///
/// This mirrors SeleniumBase's `page_utils.is_xpath_selector`, which treats a
/// selector starting with `/`, `./`, or `(` as XPath, and additionally accepts
/// a leading XPath axis such as `parent::` or `ancestor::`, and the parent
/// step `..` (`../div`). None of these can begin a valid CSS selector.
/// Whitespace before the first character is ignored.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::utils::selectors::is_xpath_selector;
///
/// assert!(is_xpath_selector("//div[@id='x']"));
/// assert!(is_xpath_selector("(//a)[2]"));
/// assert!(is_xpath_selector("parent::section"));
/// assert!(!is_xpath_selector("div > a"));
/// assert!(!is_xpath_selector("[name=q]"));
/// ```
#[must_use]
pub fn is_xpath_selector(selector: &str) -> bool {
    let trimmed = selector.trim_start();
    if trimmed.starts_with('/')
        || trimmed.starts_with("./")
        || trimmed.starts_with("../")
        || trimmed == ".."
        || trimmed.starts_with('(')
    {
        return true;
    }
    XPATH_AXES.iter().any(|axis| {
        trimmed
            .strip_prefix(axis)
            .is_some_and(|rest| rest.starts_with("::"))
    })
}

/// Returns `true` when `selector` uses a link-text prefix.
///
/// The prefix is matched exactly: `LINK=Home` and ` link=Home` are CSS.
#[must_use]
pub fn is_link_text_selector(selector: &str) -> bool {
    LINK_TEXT_PREFIXES
        .iter()
        .any(|prefix| selector.starts_with(prefix))
}

/// Returns `true` when `selector` uses a partial-link-text prefix.
#[must_use]
pub fn is_partial_link_text_selector(selector: &str) -> bool {
    PARTIAL_LINK_TEXT_PREFIXES
        .iter()
        .any(|prefix| selector.starts_with(prefix))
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
        for prefix in PARTIAL_LINK_TEXT_PREFIXES {
            if let Some(rest) = selector.strip_prefix(prefix) {
                return Self::PartialLinkText(rest);
            }
        }
        for prefix in LINK_TEXT_PREFIXES {
            if let Some(rest) = selector.strip_prefix(prefix) {
                return Self::LinkText(rest);
            }
        }
        // The engines cut a selector that crosses a shadow root into pieces
        // when they look the element up, and read each piece's kind then: the
        // first may be XPath, the others are CSS.
        if is_shadow_selector(selector) {
            return Self::Css(selector);
        }

        if is_xpath_selector(selector) {
            return Self::XPath(selector);
        }
        Self::Css(selector)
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

    /// Creates a CSS selector (`By::CSS_SELECTOR`).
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

/// The most selectors one XPath may fan out to when it uses `or`.
const MAX_XPATH_ALTERNATIVES: usize = 16;

/// Reads the XPath forms [`xpath_to_css`] converts. Every method returns
/// `None` for a form it does not convert, and the whole conversion then fails.
struct XPathReader<'a> {
    rest: &'a str,
}

impl<'a> XPathReader<'a> {
    fn skip_space(&mut self) {
        self.rest = self.rest.trim_start();
    }

    /// Consumes `token` if the text begins with it.
    fn eat(&mut self, token: &str) -> bool {
        match self.rest.strip_prefix(token) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    /// Consumes an operator word such as `and`, which must be followed by
    /// white space.
    fn eat_operator(&mut self, word: &str) -> bool {
        match self.rest.strip_prefix(word) {
            Some(rest) if rest.starts_with(char::is_whitespace) => {
                self.rest = rest.trim_start();
                true
            }
            _ => false,
        }
    }

    /// An element or attribute name.
    fn name(&mut self) -> Option<&'a str> {
        let len = self
            .rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(self.rest.len());
        let (name, rest) = self.rest.split_at(len);
        if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
            return None;
        }
        self.rest = rest;
        Some(name)
    }

    /// A quoted string, without its quotes.
    fn literal(&mut self) -> Option<&'a str> {
        let quote = self
            .rest
            .chars()
            .next()
            .filter(|c| matches!(c, '\'' | '"'))?;
        let inner = &self.rest[1..];
        let end = inner.find(quote)?;
        self.rest = &inner[end + 1..];
        Some(&inner[..end])
    }

    /// A whole number.
    fn number(&mut self) -> Option<usize> {
        let len = self
            .rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(self.rest.len());
        let number = self.rest[..len].parse().ok()?;
        self.rest = &self.rest[len..];
        Some(number)
    }

    /// `@name`, `@name='value'`, `contains(@name, 'value')` or
    /// `starts-with(@name, 'value')`, as the CSS that tests the same.
    fn test(&mut self) -> Option<String> {
        if self.eat("@") {
            let name = self.name()?;
            let before_space = self.rest;
            self.skip_space();
            if !self.eat("=") {
                self.rest = before_space;
                return Some(format!("[{name}]"));
            }
            self.skip_space();
            return Some(format!("[{name}={}]", css_quoted(self.literal()?, '\'')));
        }
        let operator = if self.eat("contains(") {
            "*="
        } else if self.eat("starts-with(") {
            "^="
        } else {
            return None;
        };
        self.skip_space();
        if !self.eat("@") {
            return None;
        }
        let name = self.name()?;
        self.skip_space();
        if !self.eat(",") {
            return None;
        }
        self.skip_space();
        // XPath finds the empty string in every string; `[a*='']` matches
        // nothing.
        let value = self.literal().filter(|value| !value.is_empty())?;
        self.skip_space();
        if !self.eat(")") {
            return None;
        }
        Some(format!("[{name}{operator}{}]", css_quoted(value, '\'')))
    }

    /// Tests joined with `and`, as one run of CSS qualifiers.
    fn and_list(&mut self) -> Option<String> {
        let mut css = self.test()?;
        loop {
            let before_space = self.rest;
            self.skip_space();
            if !self.eat_operator("and") {
                self.rest = before_space;
                return Some(css);
            }
            css.push_str(&self.test()?);
        }
    }

    /// `and` lists joined with `or`: one CSS qualifier run for each.
    fn or_list(&mut self) -> Option<Vec<String>> {
        let mut alternatives = vec![self.and_list()?];
        loop {
            let before_space = self.rest;
            self.skip_space();
            if !self.eat_operator("or") {
                self.rest = before_space;
                return Some(alternatives);
            }
            alternatives.push(self.and_list()?);
        }
    }

    /// One step, `tag[position][tests]...`, as the compound selectors it
    /// stands for (several when a test uses `or`), with its tag.
    fn step(&mut self) -> Option<(&'a str, Vec<String>)> {
        let tag = if self.eat("*") { "*" } else { self.name()? };
        let mut position = None;
        let mut variants = vec![String::new()];
        let mut first = true;
        while self.eat("[") {
            self.skip_space();
            let before_number = self.rest;
            if let Some(number) = self.number() {
                // `tag[n]` is the nth element of the tag among its siblings,
                // which is `:nth-of-type`. After another test it would be the
                // nth of the elements that passed it, which CSS cannot say.
                if !first || number == 0 {
                    return None;
                }
                position = Some(number);
            } else {
                self.rest = before_number;
                let alternatives = self.or_list()?;
                variants = variants
                    .iter()
                    .flat_map(|variant| {
                        alternatives
                            .iter()
                            .map(move |alternative| format!("{variant}{alternative}"))
                    })
                    .collect();
                if variants.len() > MAX_XPATH_ALTERNATIVES {
                    return None;
                }
            }
            self.skip_space();
            if !self.eat("]") {
                return None;
            }
            first = false;
        }
        let pseudo = match position {
            None => String::new(),
            Some(number) if tag == "*" => format!(":nth-child({number})"),
            Some(number) => format!(":nth-of-type({number})"),
        };
        let compounds = variants
            .into_iter()
            .map(|variant| format!("{tag}{variant}{pseudo}"))
            .collect();
        Some((tag, compounds))
    }

    /// The whole expression.
    fn path(&mut self) -> Option<String> {
        // Each step with whether a `/` (child) rather than a `//` (descendant)
        // joins it to the step before.
        let mut steps: Vec<(bool, Vec<String>)> = Vec::new();
        if self.eat("id(") {
            self.skip_space();
            let id = self
                .literal()
                .filter(|id| !id.contains(char::is_whitespace))?;
            self.skip_space();
            if !self.eat(")") {
                return None;
            }
            steps.push((false, vec![format!("[id={}]", css_quoted(id, '\''))]));
        } else {
            let from_root = if self.eat(".//") || self.eat("//") {
                false
            } else if self.eat("/") {
                true
            } else {
                return None;
            };
            let (tag, compounds) = self.step()?;
            // Only `html` is certain to be the root, as CSS `html` is.
            if from_root && tag != "html" {
                return None;
            }
            steps.push((false, compounds));
        }
        while !self.rest.is_empty() {
            let child = if self.eat("//") {
                false
            } else if self.eat("/") {
                true
            } else {
                return None;
            };
            let (_, compounds) = self.step()?;
            steps.push((child, compounds));
        }
        let mut selectors = vec![String::new()];
        for (index, (child, compounds)) in steps.iter().enumerate() {
            let joint = match (index, child) {
                (0, _) => "",
                (_, true) => " > ",
                (_, false) => " ",
            };
            selectors = selectors
                .iter()
                .flat_map(|prefix| {
                    compounds
                        .iter()
                        .map(move |compound| format!("{prefix}{joint}{compound}"))
                })
                .collect();
            if selectors.len() > MAX_XPATH_ALTERNATIVES {
                return None;
            }
        }
        Some(selectors.join(", "))
    }
}

/// Converts an XPath expression to the equivalent CSS selector.
///
/// Only the forms that have an exact CSS equivalent are converted:
///
/// | XPath | CSS |
/// |---|---|
/// | `//div` | `div` |
/// | `//*[@id='x']` | `*[id='x']` |
/// | `//input[@type="text" and @name='q']` | `input[type='text'][name='q']` |
/// | `//a[@href][@target='_blank']` | `a[href][target='_blank']` |
/// | `//form//input`, `//ul/li` | `form input`, `ul > li` |
/// | `/html/body/div` | `html > body > div` |
/// | `//li[2]`, `//*[2]` | `li:nth-of-type(2)`, `*:nth-child(2)` |
/// | `//a[contains(@href,'x')]` | `a[href*='x']` |
/// | `//a[starts-with(@href,'x')]` | `a[href^='x']` |
/// | `id('x')` | `[id='x']` |
/// | `//a[@x='1' or @y='2']` | `a[x='1'], a[y='2']` |
///
/// A position converts only when it is the first test of its step
/// (`li[2][@class='x']`, not `li[@class='x'][2]`: the second counts only the
/// elements that passed the first test, which CSS cannot say). An `or` becomes
/// a comma-separated list, and is refused when the list would pass
/// sixteen selectors. A leading `.//` is accepted, and a leading `/` only
/// before `html`. `starts-with()` is an addition of this crate: Python
/// SeleniumBase has no such form.
///
/// Everything else (`text()`, `contains(.,...)`, `not()`, `last()`, other
/// axes such as `parent::`, unions, a position after another test) is
/// refused: a CSS selector that quietly left part of the XPath out would
/// match other elements than the XPath does. Python SeleniumBase converts
/// some of those to a `:contains()` pseudo-class that is not CSS.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) when `xpath` is empty or is
/// not one of the forms above.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::utils::selectors::xpath_to_css;
///
/// assert_eq!(xpath_to_css("//div[@id='x']")?, "div[id='x']");
/// assert_eq!(xpath_to_css("//ul/li[2]")?, "ul > li:nth-of-type(2)");
/// assert!(xpath_to_css("//div[text()='x']").is_err());
/// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
/// ```
pub fn xpath_to_css(xpath: &str) -> Result<String, SeleniumBaseError> {
    let trimmed = xpath.trim();
    if trimmed.is_empty() {
        return Err(SeleniumBaseError::invalid_selector(
            "empty xpath".to_owned(),
        ));
    }
    XPathReader { rest: trimmed }
        .path()
        .ok_or_else(|| SeleniumBaseError::invalid_selector(format!("unsupported xpath: {xpath}")))
}

/// The branches of the XPath `xpath`: the pieces a `|` of the whole expression
/// joins, so `.//a | //b` is `.//a ` and ` //b`.
///
/// A `|` inside a string literal (`'x | y'`), a predicate (`a[b | c]`) or a
/// group (`(a | b)`) joins nothing of the expression itself and cuts nothing.
/// The pieces are not trimmed. An expression without such a `|` is one piece.
pub(crate) fn xpath_union_branches(xpath: &str) -> Vec<&str> {
    let mut branches = Vec::new();
    let mut depth = 0_usize;
    let mut quote = None;
    let mut start = 0;
    for (at, c) in xpath.char_indices() {
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '[' | '(') => depth += 1,
            (None, ']' | ')') => depth = depth.saturating_sub(1),
            (None, '|') if depth == 0 => {
                branches.push(&xpath[start..at]);
                start = at + '|'.len_utf8();
            }
            (None, _) => {}
        }
    }
    branches.push(&xpath[start..]);
    branches
}

/// How many groups deep [`xpath_root_branch`] looks. A branch inside more groups than this
/// counts as starting at the root: the answer that keeps a search inside its element.
const MAX_GROUP_DEPTH: usize = 64;

/// The first branch of the XPath `xpath` (trimmed) that starts at the root of
/// the document, or `None` if every branch starts at the context node.
///
/// A branch starts at the root when it begins with `/` (`//td`, `/html/body`),
/// with a call of `id()`, which selects from the whole document, or with a
/// group that holds such a branch (`(//td)[1]`, `(.//a | //b)`). A search from an
/// element evaluates these from the root of the page whatever element it starts
/// from, so they match outside it. A `//` or a `|` inside a predicate or a
/// string does not count: `.//a[//b]` and `.//a[@title='x | //y']` start at the
/// context node.
///
/// A branch nested in more than [`MAX_GROUP_DEPTH`] groups counts as starting at the root,
/// so a hostile selector costs linear time and a bounded stack.
pub(crate) fn xpath_root_branch(xpath: &str) -> Option<&str> {
    xpath_union_branches(xpath)
        .into_iter()
        .map(str::trim)
        .find(|branch| branch_starts_at_the_root(branch, 0))
}

/// Whether `branch`, trimmed, starts at the root of the document (see
/// [`xpath_root_branch`]); `depth` is the number of groups around it.
fn branch_starts_at_the_root(branch: &str, depth: usize) -> bool {
    if let Some(group) = branch.strip_prefix('(') {
        if depth >= MAX_GROUP_DEPTH {
            return true;
        }
        return xpath_union_branches(group)
            .into_iter()
            .map(str::trim)
            .any(|inner| branch_starts_at_the_root(inner, depth + 1));
    }
    branch.starts_with('/')
        || branch
            .strip_prefix("id")
            .is_some_and(|call| call.trim_start().starts_with('('))
}

/// Kani proofs, run by the GitLab `kani` job (`cargo kani`); a normal build never compiles them.
#[cfg(kani)]
mod proofs {
    use super::{
        SelectorRef, is_link_text_selector, is_partial_link_text_selector, is_xpath_selector,
    };

    /// The longest selector the proofs explore: every UTF-8 text of up to this many bytes.
    const MAX_BYTES: usize = 6;

    fn any_str(bytes: &[u8; MAX_BYTES]) -> Option<&str> {
        let len: usize = kani::any();
        kani::assume(len <= MAX_BYTES);
        std::str::from_utf8(&bytes[..len]).ok()
    }

    /// Reading any selector text classifies it without panicking (Kani checks every panic,
    /// overflow and out-of-bounds index on the way).
    #[kani::proof]
    #[kani::unwind(8)]
    fn any_selector_text_is_classified_without_panicking() {
        let bytes: [u8; MAX_BYTES] = kani::any();
        let Some(text) = any_str(&bytes) else { return };
        let _ = SelectorRef::auto(text);
        let _ = is_xpath_selector(text);
        let _ = is_link_text_selector(text);
        let _ = is_partial_link_text_selector(text);
    }
}

#[cfg(test)]
mod tests_xpath_branches {
    use super::*;

    #[test]
    fn a_union_is_cut_at_the_pipes_outside_strings_predicates_and_groups() {
        assert_eq!(xpath_union_branches(".//a | //b"), [".//a ", " //b"]);
        assert_eq!(
            xpath_union_branches("./a|/html/body"),
            ["./a", "/html/body"]
        );
        assert_eq!(xpath_union_branches(".//a | .//b | .//c").len(), 3);
        assert_eq!(xpath_union_branches(".//a"), [".//a"]);
        assert_eq!(xpath_union_branches(""), [""]);
        assert_eq!(xpath_union_branches("a |"), ["a ", ""]);
        // A `|` in a string, a predicate or a group is no branch of the whole.
        for xpath in [
            ".//a[@title='x | //y']",
            ".//a[@title=\"x | //y\"]",
            ".//a[@x=\"it's | //y\"]",
            ".//a[b | c]",
            ".//a[b[c | d]]",
            "(.//a | .//b)[1]",
            "((.//a | .//b) | .//c)",
            "count(.//a | .//b)",
        ] {
            assert_eq!(xpath_union_branches(xpath), [xpath], "{xpath}");
        }
        // Quotes of the other kind inside a string do not end it, and text that is not
        // ASCII does not upset the cut.
        assert_eq!(
            xpath_union_branches(".//a[@x=\"it's\"] | .//b[@y='say \"hi\"']"),
            [".//a[@x=\"it's\"] ", " .//b[@y='say \"hi\"']"]
        );
        assert_eq!(
            xpath_union_branches(".//a[.='日本語'] | .//b"),
            [".//a[.='日本語'] ", " .//b"]
        );
    }

    #[test]
    fn the_root_branch_is_the_first_that_starts_with_a_slash_or_a_call_of_id() {
        for (xpath, branch) in [
            ("//td", "//td"),
            ("  /html/body ", "/html/body"),
            (".//a | //b", "//b"),
            ("./a|/html/body", "/html/body"),
            ("//a | //b", "//a"),
            ("(//td)[1]", "(//td)[1]"),
            ("( ( //td))", "( ( //td))"),
            ("(.//a | //b)", "(.//a | //b)"),
            ("((.//a) | ( //b))", "((.//a) | ( //b))"),
            ("id('x')//a", "id('x')//a"),
            ("id ( 'x' )", "id ( 'x' )"),
            (".//a | id(\"x\")", "id(\"x\")"),
            (".//a[@x='|'] | //b", "//b"),
        ] {
            assert_eq!(xpath_root_branch(xpath), Some(branch), "{xpath}");
        }
        for xpath in [
            "",
            ".//td",
            "./td",
            "(.//td)[1]",
            ".//a | .//b",
            "./a|./b",
            "(.//a | (.//b))",
            ".//a[@title='x | //y']",
            ".//a[@title=\"x | //y\"]",
            ".//a[.//b]",
            ".//a[//b]",
            ".//a[@href='/x']",
            "parent::div",
            "..",
            "self::a[id('x')]",
            // A name that begins with `id` is not a call of `id()`.
            "id/a",
            "idx/a",
            "identity",
        ] {
            assert_eq!(xpath_root_branch(xpath), None, "{xpath}");
        }
    }

    #[test]
    fn ten_thousand_nested_groups_are_read_on_a_small_stack() {
        let deep = |inner: &str| format!("{}{inner}{}", "(".repeat(10_000), ")".repeat(10_000));
        let (root, relative) = (deep("//a"), deep(".//a"));
        let answers = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || {
                (
                    xpath_root_branch(&root).map(str::len),
                    xpath_root_branch(&relative).map(str::len),
                )
            })
            .expect("a thread")
            .join()
            .expect("the check returns");
        // Past the bound a branch counts as starting at the root, the answer that confines.
        assert_eq!(answers, (Some(20_003), Some(20_004)));
    }

    #[test]
    fn a_branch_in_more_groups_than_the_bound_counts_as_starting_at_the_root() {
        let nested = |depth: usize| format!("{}.//a{}", "(".repeat(depth), ")".repeat(depth));
        assert_eq!(xpath_root_branch(&nested(MAX_GROUP_DEPTH)), None);
        assert!(xpath_root_branch(&nested(MAX_GROUP_DEPTH + 1)).is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    #[cfg(feature = "webdriver")]
    fn variant_name(by: WebDriverBy) -> String {
        format!("{by:?}")
    }

    /// The kind and text `SelectorRef::auto` finds in `selector`.
    fn classify(selector: &str) -> (&'static str, String) {
        match SelectorRef::auto(selector) {
            SelectorRef::Css(v) => ("css", v.to_owned()),
            SelectorRef::XPath(v) => ("xpath", v.to_owned()),
            SelectorRef::LinkText(v) => ("link", v.to_owned()),
            SelectorRef::PartialLinkText(v) => ("partial", v.to_owned()),
            SelectorRef::Id(v) => ("id", v.to_owned()),
            SelectorRef::Name(v) => ("name", v.to_owned()),
            SelectorRef::TagName(v) => ("tag", v.to_owned()),
            SelectorRef::ClassName(v) => ("class", v.to_owned()),
        }
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn css_selector_to_by() {
        let by = SelectorRef::Css("#id").to_by().unwrap();
        assert!(variant_name(by).contains("Css"));
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn xpath_selector_to_by() {
        let by = SelectorRef::XPath("//div").to_by().unwrap();
        assert!(variant_name(by).contains("XPath"));
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn id_selector_to_by() {
        let by = SelectorRef::Id("user").to_by().unwrap();
        assert!(variant_name(by).contains("Id"));
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn name_selector_to_by() {
        let by = SelectorRef::Name("username").to_by().unwrap();
        assert_eq!(
            format!("{by:?}"),
            format!("{:?}", WebDriverBy::Name("username".to_owned()))
        );
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn tag_name_selector_to_by() {
        let by = SelectorRef::TagName("input").to_by().unwrap();
        assert_eq!(
            format!("{by:?}"),
            format!("{:?}", WebDriverBy::Tag("input".to_owned()))
        );
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn class_name_selector_to_by() {
        let by = SelectorRef::ClassName("btn").to_by().unwrap();
        assert_eq!(
            format!("{by:?}"),
            format!("{:?}", WebDriverBy::ClassName("btn".to_owned()))
        );
    }

    #[test]
    fn by_constants_and_enum() {
        assert_eq!(By::ID, "id");
        assert_eq!(By::NAME, "name");
        assert_eq!(By::XPATH, "xpath");
        assert_eq!(By::LINK_TEXT, "link text");
        assert_eq!(By::PARTIAL_LINK_TEXT, "partial link text");
        assert_eq!(By::TAG_NAME, "tag name");
        assert_eq!(By::CLASS_NAME, "class name");
        assert_eq!(By::CSS_SELECTOR, "css selector");

        assert_eq!(By::Id.as_str(), "id");
        assert_eq!(By::Name.as_str(), "name");
        assert_eq!(By::XPath.as_str(), "xpath");
        assert_eq!(By::LinkText.as_str(), "link text");
        assert_eq!(By::PartialLinkText.as_str(), "partial link text");
        assert_eq!(By::TagName.as_str(), "tag name");
        assert_eq!(By::ClassName.as_str(), "class name");
        assert_eq!(By::Css.as_str(), "css selector");

        assert_eq!("id".parse::<By>().unwrap(), By::Id);
        assert_eq!("name".parse::<By>().unwrap(), By::Name);
        assert_eq!("xpath".parse::<By>().unwrap(), By::XPath);
        assert_eq!("link text".parse::<By>().unwrap(), By::LinkText);
        assert_eq!(
            "partial link text".parse::<By>().unwrap(),
            By::PartialLinkText
        );
        assert_eq!("tag name".parse::<By>().unwrap(), By::TagName);
        assert_eq!("class name".parse::<By>().unwrap(), By::ClassName);
        assert_eq!("css selector".parse::<By>().unwrap(), By::Css);
    }

    #[test]
    fn tuple_conversions() {
        assert_eq!(
            Selector::from((By::Id, "submit")),
            Selector::Id("submit".to_owned())
        );
        assert_eq!(
            Selector::from((By::ID, "submit")),
            Selector::Id("submit".to_owned())
        );
        assert_eq!(
            Selector::from((By::Name, "q")),
            Selector::Name("q".to_owned())
        );
        assert_eq!(
            Selector::from((By::NAME, "q")),
            Selector::Name("q".to_owned())
        );
        assert_eq!(
            Selector::from((By::XPath, "//div")),
            Selector::XPath("//div".to_owned())
        );
        assert_eq!(
            Selector::from((By::XPATH, "//div")),
            Selector::XPath("//div".to_owned())
        );
        assert_eq!(
            Selector::from((By::LinkText, "Home")),
            Selector::LinkText("Home".to_owned())
        );
        assert_eq!(
            Selector::from((By::LINK_TEXT, "Home")),
            Selector::LinkText("Home".to_owned())
        );
        assert_eq!(
            Selector::from((By::PartialLinkText, "Hom")),
            Selector::PartialLinkText("Hom".to_owned())
        );
        assert_eq!(
            Selector::from((By::PARTIAL_LINK_TEXT, "Hom")),
            Selector::PartialLinkText("Hom".to_owned())
        );
        assert_eq!(
            Selector::from((By::TagName, "button")),
            Selector::TagName("button".to_owned())
        );
        assert_eq!(
            Selector::from((By::TAG_NAME, "button")),
            Selector::TagName("button".to_owned())
        );
        assert_eq!(
            Selector::from((By::ClassName, "active")),
            Selector::ClassName("active".to_owned())
        );
        assert_eq!(
            Selector::from((By::CLASS_NAME, "active")),
            Selector::ClassName("active".to_owned())
        );
        assert_eq!(
            Selector::from((By::Css, ".btn")),
            Selector::Css(".btn".to_owned())
        );
        assert_eq!(
            Selector::from((By::CSS_SELECTOR, ".btn")),
            Selector::Css(".btn".to_owned())
        );

        assert_eq!(
            SelectorRef::from((By::Id, "submit")),
            SelectorRef::Id("submit")
        );
        assert_eq!(
            SelectorRef::from((By::ID, "submit")),
            SelectorRef::Id("submit")
        );
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn link_text_selector_to_by() {
        let by = SelectorRef::LinkText("Home").to_by().unwrap();
        assert!(variant_name(by).contains("LinkText"));
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn partial_link_text_selector_to_by() {
        let by = SelectorRef::PartialLinkText("Hom").to_by().unwrap();
        assert!(variant_name(by).contains("PartialLinkText"));
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn empty_selector_fails() {
        assert!(SelectorRef::Css("  ").to_by().is_err());
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn css_with_contains_runs_as_xpath_for_the_driver() {
        let by = SelectorRef::auto("button:contains(\"Go on\")")
            .to_by()
            .unwrap();
        assert_eq!(
            variant_name(by),
            variant_name(WebDriverBy::XPath(
                ".//button[contains(., 'Go on')]".to_owned()
            ))
        );
    }

    #[test]
    fn contains_css_the_converter_cannot_read_stays_css() {
        // An unterminated string is not something it can turn into XPath.
        #[cfg(feature = "webdriver")]
        {
            let by = SelectorRef::Css("a:contains(\"open").to_by().unwrap();
            assert!(variant_name(by).contains("Css"));
        }
        assert_eq!(
            Selector::from("a:contains(\"open"),
            Selector::css("a:contains(\"open")
        );
    }

    #[test]
    fn a_selector_that_crosses_a_shadow_root_is_css_and_stays_whole() {
        for selector in [
            "my-app::shadow button",
            "my-app ::shadow .form ::shadow input",
            // The first piece may be XPath: the pieces are read when the
            // element is looked up.
            "//my-app::shadow button",
            "button:contains(\"Go\")::shadow a",
        ] {
            assert_eq!(SelectorRef::auto(selector), SelectorRef::Css(selector));
            assert_eq!(Selector::from(selector), Selector::css(selector));
            #[cfg(feature = "webdriver")]
            {
                let by = SelectorRef::auto(selector).to_by().unwrap();
                assert_eq!(format!("{by}"), format!("CSS({selector})"));
            }
        }
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn a_selector_that_ends_on_a_shadow_root_is_refused_by_every_method() {
        for selector in [
            "my-app ::shadow",
            "my-app::shadow",
            "a ::shadow b ::shadow  ",
        ] {
            let error = SelectorRef::auto(selector).to_by().unwrap_err();
            assert!(
                matches!(error.kind(), ErrorKind::InvalidSelector(m)
                if m.contains("cannot end on a shadow root")),
                "{selector:?}: {error}"
            );
        }
    }

    #[test]
    fn a_name_that_only_starts_with_shadow_is_no_shadow_selector() {
        assert_eq!(
            SelectorRef::auto("//a/parent::shadow-host"),
            SelectorRef::XPath("//a/parent::shadow-host")
        );
        assert_eq!(
            SelectorRef::auto("a::shadowed"),
            SelectorRef::Css("a::shadowed")
        );
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn every_kind_refuses_an_empty_or_blank_value() {
        for selector in [
            SelectorRef::Css(""),
            SelectorRef::XPath(" \t"),
            SelectorRef::Id(""),
            SelectorRef::Name(""),
            SelectorRef::TagName(" \t"),
            SelectorRef::ClassName(""),
            SelectorRef::LinkText(" "),
            SelectorRef::PartialLinkText(""),
        ] {
            let error = selector.to_by().unwrap_err();
            assert!(
                matches!(error.kind(), ErrorKind::InvalidSelector(_)),
                "{selector:?}"
            );
        }
        assert!(SelectorRef::auto_by("link=").is_err());
        assert!(SelectorRef::auto_by("p_text=  ").is_err());
    }

    #[test]
    fn a_shadow_selector_with_contains_after_the_combinator_stays_css() {
        // `:contains(..)` is rewritten as XPath, which cannot be cut at a
        // shadow root: the shadow check comes first, as in `SelectorRef::to_by`.
        for selector in [
            "app::shadow a:contains(\"Go\")",
            "app ::shadow .row:contains('x') ::shadow b",
            "div > app::shadow li:contains(\"Two\")",
        ] {
            assert_eq!(
                Selector::from(selector),
                Selector::css(selector),
                "{selector}"
            );
            #[cfg(feature = "webdriver")]
            {
                let by = SelectorRef::auto(selector).to_by().unwrap();
                assert_eq!(format!("{by}"), format!("CSS({selector})"), "{selector}");
            }
        }
    }

    #[test]
    fn contains_becomes_an_xpath_that_starts_at_the_context_node() {
        // An absolute `//p[..]` ignores where a search starts: from an element it
        // finds the matches of the whole document. `.//p[..]` stays inside.
        assert_eq!(
            Selector::from("p:contains('x')").lookup_form().into_owned(),
            Selector::xpath(".//p[contains(., 'x')]")
        );
        assert_eq!(
            Selector::from("div > a:contains(\"Go\"), td:contains('x')")
                .lookup_form()
                .into_owned(),
            Selector::xpath(".//div/a[contains(., 'Go')] | .//td[contains(., 'x')]"),
            "every path of the union starts at the context node"
        );
        #[cfg(feature = "webdriver")]
        {
            let by = SelectorRef::auto("p:contains('x')").to_by().unwrap();
            assert_eq!(format!("{by}"), "XPath(.//p[contains(., 'x')])");
        }
        // The converter that `BaseCase::convert_css_to_xpath` offers is unchanged.
        assert_eq!(
            css_to_xpath("p:contains('x')").unwrap(),
            "//p[contains(., 'x')]"
        );
    }

    #[test]
    fn what_an_element_is_called_is_not_always_a_selector() {
        for selector in [
            "#a",
            "div > .row",
            "//a[@x='1']",
            "link=Edit",
            "a:contains('>>')",
            "li:nth-child(2)",
        ] {
            assert!(is_lookup_selector(selector), "{selector}");
        }
        // The chain of an element found from another, and an element found by position.
        for name in [
            "#cart >> .row",
            "a >> b >> c",
            "#a >> ..",
            point_name(10, -20).as_str(),
        ] {
            assert!(!is_lookup_selector(name), "{name}");
        }
        assert_eq!(point_name(10, -20), "element at (10, -20)");
    }

    /// Python SeleniumBase's rules, written as a table: input, kind, text.
    #[test]
    fn classification_follows_the_python_rules() {
        let table = [
            // XPath: a leading slash, ./ or an opening parenthesis.
            ("//div", "xpath", "//div"),
            ("/html/body", "xpath", "/html/body"),
            ("./span", "xpath", "./span"),
            (".//span", "xpath", ".//span"),
            ("(//a)[1]", "xpath", "(//a)[1]"),
            ("((//a)[1])[last()]", "xpath", "((//a)[1])[last()]"),
            ("(", "xpath", "("),
            ("  //div", "xpath", "  //div"),
            // XPath: the parent step and the axes.
            ("../div", "xpath", "../div"),
            ("..", "xpath", ".."),
            ("parent::div", "xpath", "parent::div"),
            ("ancestor-or-self::*", "xpath", "ancestor-or-self::*"),
            (
                "following-sibling::td[1]",
                "xpath",
                "following-sibling::td[1]",
            ),
            ("self::a", "xpath", "self::a"),
            // CSS that merely looks like something else.
            ("[name=q]", "css", "[name=q]"),
            ("[name=\"q\"]", "css", "[name=\"q\"]"),
            ("input[name='q']", "css", "input[name='q']"),
            ("[data-x='//y']", "css", "[data-x='//y']"),
            ("a[href^='/docs']", "css", "a[href^='/docs']"),
            (".parent", "css", ".parent"),
            ("parent", "css", "parent"),
            ("parent > child", "css", "parent > child"),
            ("div::before", "css", "div::before"),
            ("::selection", "css", "::selection"),
            ("*", "css", "*"),
            (":root", "css", ":root"),
            ("#a:not(.b) > c", "css", "#a:not(.b) > c"),
            ("a:nth-child(2n + 1)", "css", "a:nth-child(2n + 1)"),
            ("textarea", "css", "textarea"),
            ("text", "css", "text"),
            ("..parent", "css", "..parent"),
            ("", "css", ""),
            // Link text.
            ("link=Home", "link", "Home"),
            ("link_text=Home", "link", "Home"),
            ("text=Home", "link", "Home"),
            ("link=a=b", "link", "a=b"),
            ("link=", "link", ""),
            ("text=//div", "link", "//div"),
            ("link=link=x", "link", "link=x"),
            ("link= padded ", "link", " padded "),
            // Partial link text, every spelling.
            ("partial_link=Hom", "partial", "Hom"),
            ("partial_link_text=Hom", "partial", "Hom"),
            ("partial_text=Hom", "partial", "Hom"),
            ("p_link=Hom", "partial", "Hom"),
            ("p_link_text=Hom", "partial", "Hom"),
            ("p_text=Hom", "partial", "Hom"),
            // Prefixes are exact: case and leading space matter.
            ("LINK=Home", "css", "LINK=Home"),
            ("Text=Home", "css", "Text=Home"),
            (" link=Home", "css", " link=Home"),
            ("link =Home", "css", "link =Home"),
            // Unicode.
            ("link=Главная", "link", "Главная"),
            ("link=日本語", "link", "日本語"),
            ("p_text=Приват", "partial", "Приват"),
            ("ссылка=x", "css", "ссылка=x"),
            ("#日本語", "css", "#日本語"),
            ("//a[text()='日本語']", "xpath", "//a[text()='日本語']"),
        ];
        for (input, kind, text) in table {
            assert_eq!(classify(input), (kind, text.to_owned()), "input {input:?}");
        }
    }

    #[test]
    fn auto_prefers_partial_prefix_over_link_prefix() {
        // "partial_link_text=" must not be truncated by the shorter
        // "partial_link=" match, and neither may be read as link text.
        assert_eq!(
            SelectorRef::auto("partial_link_text=Check"),
            SelectorRef::PartialLinkText("Check")
        );
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn auto_by_produces_matching_locators() {
        assert!(variant_name(SelectorRef::auto_by("//div").unwrap()).contains("XPath"));
        assert!(variant_name(SelectorRef::auto_by("parent::div").unwrap()).contains("XPath"));
        assert!(variant_name(SelectorRef::auto_by("#id").unwrap()).contains("Css"));
        assert!(variant_name(SelectorRef::auto_by("link=Home").unwrap()).contains("LinkText"));
        assert!(
            variant_name(SelectorRef::auto_by("p_link=Hom").unwrap()).contains("PartialLinkText")
        );
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn auto_by_rejects_empty_selector() {
        assert!(SelectorRef::auto_by("   ").is_err());
    }

    #[test]
    fn the_predicate_functions_agree_with_auto() {
        assert!(is_xpath_selector("//a[text()='Home']"));
        assert!(!is_link_text_selector("//a[text()='Home']"));
        assert!(is_link_text_selector("text=Home"));
        assert!(!is_link_text_selector("partial_text=Home"));
        assert!(is_partial_link_text_selector("p_text=Hom"));
        assert!(!is_partial_link_text_selector("text=Hom"));
        assert!(!is_xpath_selector("[name=q]"));
        assert!(!is_xpath_selector("a/b"));
    }

    #[test]
    fn a_selector_buf_agrees_with_selector_auto() {
        let expected = [
            ("#login", Selector::css("#login")),
            ("[name=q]", Selector::css("[name=q]")),
            ("//form/button", Selector::xpath("//form/button")),
            ("(//a)[1]", Selector::xpath("(//a)[1]")),
            ("parent::div", Selector::xpath("parent::div")),
            ("link=Sign in", Selector::link_text("Sign in")),
            ("text=Sign in", Selector::link_text("Sign in")),
            ("partial_link=Sign", Selector::partial_link_text("Sign")),
            ("p_text=Sign", Selector::partial_link_text("Sign")),
            ("link=日本語", Selector::link_text("日本語")),
        ];
        for (input, buf) in expected {
            assert_eq!(Selector::from(input), buf, "{input:?}");
            assert_eq!(Selector::from(input.to_owned()), buf);
            assert_eq!(Selector::from(&input.to_owned()), buf);
            assert_eq!(buf.as_selector(), SelectorRef::auto(input), "{input:?}");
        }
    }

    #[test]
    fn a_selector_buf_serializes_with_its_kind_for_the_page() {
        let cases = [
            (Selector::css("a"), r#"{"kind":"css","value":"a"}"#),
            (Selector::xpath("//a"), r#"{"kind":"xpath","value":"//a"}"#),
            (
                Selector::link_text("Hi"),
                r#"{"kind":"link_text","value":"Hi"}"#,
            ),
            (
                Selector::partial_link_text("Hi"),
                r#"{"kind":"partial_link_text","value":"Hi"}"#,
            ),
        ];
        for (buf, json) in cases {
            assert_eq!(serde_json::to_string(&buf).unwrap(), json);
        }
    }

    #[test]
    fn serde_round_trip_keeps_the_kind() {
        for buf in [
            Selector::css("a"),
            // The explicit form survives, where the text form would be guessed as XPath.
            Selector::css("//not-really"),
            Selector::xpath("//a"),
            Selector::link_text("Hi"),
            Selector::partial_link_text("Hi"),
            Selector::id("usr"),
            Selector::name("field"),
            Selector::tag_name("button"),
            Selector::class_name("btn"),
            Selector::css("p:contains('x')"),
        ] {
            let json = serde_json::to_string(&buf).unwrap();
            assert_eq!(serde_json::from_str::<Selector>(&json).unwrap(), buf);
        }
        assert!(serde_json::from_str::<Selector>(r#"{"kind":"unknown","value":"a"}"#).is_err());
        assert!(serde_json::from_str::<Selector>("\"#a\"").is_err());
    }

    #[test]
    fn from_str_refuses_a_blank_selector() {
        for text in ["", "   ", "\t\n", "link=", "p_text=  "] {
            let error = text.parse::<Selector>().unwrap_err();
            assert!(
                matches!(error.kind(), ErrorKind::InvalidSelector(_)),
                "{text:?}"
            );
        }
    }

    #[test]
    fn from_str_refuses_a_selector_that_ends_on_shadow() {
        for text in [
            "my-app ::shadow",
            "my-app::shadow",
            "a ::shadow b ::shadow  ",
        ] {
            let error = text.parse::<Selector>().unwrap_err();
            assert!(
                matches!(error.kind(), ErrorKind::InvalidSelector(m)
                if m.contains("cannot end on a shadow root")),
                "{text:?}: {error}"
            );
        }
    }

    #[test]
    fn from_str_agrees_with_from_str_slice() {
        for text in [
            "#login",
            "//form/button",
            "link=Sign in",
            "p_text=Sign",
            "app::shadow a",
            "p:contains('x')",
        ] {
            assert_eq!(
                text.parse::<Selector>().unwrap(),
                Selector::from(text),
                "{text:?}"
            );
        }
    }

    #[test]
    fn check_holds_the_one_rule_for_every_kind() {
        for selector in [
            Selector::css(""),
            Selector::css(" \t"),
            Selector::xpath(" "),
            Selector::link_text(""),
            Selector::partial_link_text("\n"),
            Selector::css("app ::shadow"),
        ] {
            assert!(
                matches!(
                    selector.check().map_err(SeleniumBaseError::into_kind),
                    Err(ErrorKind::InvalidSelector(_))
                ),
                "{selector:?}"
            );
        }
        for selector in [
            Selector::css("#a"),
            Selector::xpath("//a"),
            Selector::link_text("Go"),
            Selector::partial_link_text("G"),
            Selector::css("app::shadow a"),
            // Only CSS is cut at `::shadow`: this is the text of a link.
            Selector::link_text("app ::shadow"),
        ] {
            assert!(selector.check().is_ok(), "{selector:?}");
        }
    }

    #[test]
    fn as_str_is_the_text_without_a_prefix() {
        assert_eq!(Selector::css("a > b").as_str(), "a > b");
        assert_eq!(Selector::xpath("//a").as_str(), "//a");
        assert_eq!(Selector::link_text("Hi").as_str(), "Hi");
        assert_eq!(Selector::partial_link_text("Hi").as_str(), "Hi");
    }

    #[test]
    fn a_contains_selector_keeps_its_text_until_lookup() {
        let written = "p:contains('x')";
        let selector = Selector::from(written);
        // Construction keeps the text, so `Display` and what is recorded stay
        // on what the user wrote.
        assert_eq!(selector, Selector::css(written));
        assert_eq!(selector.to_string(), written);
        // The one rewrite is the lookup step, and it is today's XPath.
        assert_eq!(
            selector.lookup_form().into_owned(),
            Selector::xpath(".//p[contains(., 'x')]")
        );
        assert_eq!(
            Selector::from("div > a:contains(\"Go\"), td:contains('x')")
                .lookup_form()
                .into_owned(),
            Selector::xpath(".//div/a[contains(., 'Go')] | .//td[contains(., 'x')]")
        );
        // An explicit CSS selector is read the same way: `:contains()` is not CSS.
        assert_eq!(Selector::css(written).lookup_form(), selector.lookup_form());
    }

    #[test]
    fn every_other_selector_is_looked_up_as_it_is() {
        for selector in [
            Selector::css("div.card > a"),
            Selector::xpath("//p[contains(., 'x')]"),
            // The converter cannot read an unterminated string: it stays CSS.
            Selector::css("a:contains(\"open"),
            // A selector that crosses a shadow root stays whole.
            Selector::css("app::shadow a:contains(\"Go\")"),
            // The text of a link is not CSS.
            Selector::link_text("a:contains('x')"),
            Selector::partial_link_text("a:contains('x')"),
        ] {
            assert!(
                matches!(selector.lookup_form(), Cow::Borrowed(form) if *form == selector),
                "{selector:?}"
            );
        }
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn a_selector_becomes_the_locator_of_its_lookup_form() {
        let by = |selector: Selector| format!("{:?}", selector.to_by().unwrap());
        assert_eq!(
            by(Selector::css("#a")),
            format!("{:?}", WebDriverBy::Css("#a".to_owned()))
        );
        assert_eq!(
            by(Selector::from("button:contains(\"Go on\")")),
            format!(
                "{:?}",
                WebDriverBy::XPath(".//button[contains(., 'Go on')]".to_owned())
            )
        );
        assert_eq!(
            by(Selector::css("button:contains(\"Go on\")")),
            format!(
                "{:?}",
                WebDriverBy::XPath(".//button[contains(., 'Go on')]".to_owned())
            )
        );
        assert!(Selector::css("").to_by().is_err());
        assert!(Selector::css("app ::shadow").to_by().is_err());
    }

    #[test]
    fn a_selector_buf_keeps_the_kind_of_a_selector() {
        // The borrowed and the owned view agree, kind for kind.
        for selector in [
            SelectorRef::Css("#a"),
            SelectorRef::XPath("//a"),
            SelectorRef::LinkText("Go"),
            SelectorRef::PartialLinkText("G"),
            SelectorRef::Id("user"),
            SelectorRef::Name("username"),
            SelectorRef::TagName("input"),
            SelectorRef::ClassName("btn"),
        ] {
            assert_eq!(Selector::from(selector).as_selector(), selector);
        }
    }

    #[test]
    fn a_selector_buf_displays_the_way_it_was_written() {
        assert_eq!(Selector::css("a > b").to_string(), "a > b");
        assert_eq!(Selector::xpath("//a").to_string(), "//a");
        assert_eq!(Selector::link_text("Hi").to_string(), "link=Hi");
        assert_eq!(
            Selector::partial_link_text("Hi").to_string(),
            "partial_link=Hi"
        );
        assert_eq!(Selector::id("usr").to_string(), "id=usr");
        assert_eq!(Selector::name("field").to_string(), "name=field");
        assert_eq!(Selector::tag_name("button").to_string(), "tag=button");
        assert_eq!(Selector::class_name("active").to_string(), "class=active");
    }

    #[test]
    fn an_id_becomes_an_attribute_selector_that_no_id_can_break() {
        let id = |value| format!("[id={}]", css_quoted(value, '"'));

        assert_eq!(id("user"), "[id=\"user\"]");
        assert_eq!(id("a\"b"), "[id=\"a\\\"b\"]");
        // A trailing backslash must not escape the closing quote.
        assert_eq!(id("a\\"), "[id=\"a\\\\\"]");
        assert_eq!(id("x\ny"), "[id=\"x\\a y\"]");
        assert_eq!(id("日本語"), "[id=\"日本語\"]");
    }

    #[test]
    fn css_quoting_escapes_the_quote_it_uses_and_nothing_else() {
        assert_eq!(css_quoted("it's", '\''), "'it\\'s'");
        assert_eq!(css_quoted("it's", '"'), "\"it's\"");
        assert_eq!(css_quoted("say \"hi\"", '"'), "\"say \\\"hi\\\"\"");
        assert_eq!(css_quoted("", '\''), "''");
        assert_eq!(css_quoted("a\0b", '\''), "'a\u{fffd}b'");
    }

    #[test]
    fn xpath_to_css_converts_what_has_an_exact_equivalent() {
        let table = [
            ("//div", "div"),
            ("//*", "*"),
            (".//span", "span"),
            ("  //p  ", "p"),
            ("//div[@id='x']", "div[id='x']"),
            ("//a[@class='link']", "a[class='link']"),
            ("//a[@class=\"btn primary\"]", "a[class='btn primary']"),
            ("//*[@id='x']", "*[id='x']"),
            (
                "//input[@type='text' and @name='q']",
                "input[type='text'][name='q']",
            ),
            (
                "//input[@type = 'text'  and  @name = \"q\"]",
                "input[type='text'][name='q']",
            ),
            ("//a[@href]", "a[href]"),
            ("//a[@href][@target='_blank']", "a[href][target='_blank']"),
            ("//a[@data-id='7']", "a[data-id='7']"),
            ("//a[@title=\"it's\"]", "a[title='it\\'s']"),
            ("//a[@title='back\\slash']", "a[title='back\\\\slash']"),
            ("//a[@title='日本語']", "a[title='日本語']"),
            ("//my-element[@x='1']", "my-element[x='1']"),
            ("//h1", "h1"),
            // Paths of several steps: `/` is a child, `//` a descendant.
            ("//div/span", "div > span"),
            ("//div//span", "div span"),
            (
                "//form[@id='f']//input[@name='q']",
                "form[id='f'] input[name='q']",
            ),
            (".//ul/li", "ul > li"),
            ("/html/body/div", "html > body > div"),
            // A position that comes before the other tests of its step.
            ("//div[2]", "div:nth-of-type(2)"),
            ("//ul/li[1]", "ul > li:nth-of-type(1)"),
            ("//*[3]", "*:nth-child(3)"),
            ("//li[2][@class='x']", "li[class='x']:nth-of-type(2)"),
            // contains() and starts-with() on an attribute.
            ("//a[contains(@href,'x')]", "a[href*='x']"),
            ("//a[contains( @class , \"it's\" )]", "a[class*='it\\'s']"),
            ("//a[starts-with(@href, '/x')]", "a[href^='/x']"),
            (
                "//a[@rel='x' and contains(@class,'b')]",
                "a[rel='x'][class*='b']",
            ),
            // id() and `or`.
            ("id('main')", "[id='main']"),
            ("id(\"main\")//a", "[id='main'] a"),
            ("//div[@id='a' or @id='b']", "div[id='a'], div[id='b']"),
            (
                "//div[@a='1' and @b='2' or @c]",
                "div[a='1'][b='2'], div[c]",
            ),
            ("//div[@a or @b]/span", "div[a] > span, div[b] > span"),
            (
                "//div[@a or @b][@c or @d]",
                "div[a][c], div[a][d], div[b][c], div[b][d]",
            ),
        ];
        for (xpath, css) in table {
            assert_eq!(xpath_to_css(xpath).unwrap(), css, "{xpath:?}");
        }
    }

    #[test]
    fn xpath_to_css_refuses_what_css_would_change_the_meaning_of() {
        for xpath in [
            "",
            "   ",
            "//",
            "//[@id='x']",
            "//a[text()='Home']",
            "//a[contains(@class,'')]",
            "//a[starts-with(@class,'')]",
            "//a[contains(@class,x)]",
            "//a[contains(text(),'x')]",
            "//div[last()]",
            // A position after another test counts among the elements that
            // passed it; `:nth-of-type` counts every sibling of the tag.
            "//div[@id='a'][2]",
            "//div[2][3]",
            "//div[0]",
            "//div[@id='a' or 2]",
            "//div[@id='a' and 1=1]",
            "//div[@id='a'and@x='b']",
            "//div[@id=a]",
            "//div[@id='a]",
            "//div[@id='a'",
            "//div[@id='a']junk",
            "//div[@1abc='a']",
            "//div[@a:b='c']",
            "//div | //span",
            "/div",
            "/div/span",
            "//div/",
            "//div/@id",
            "//div/..",
            "id('a b')",
            "id('a')x",
            "div",
            "(//div)[1]",
            "//1div",
            "//div[@id='a'] [",
            "parent::div",
            "//a[not(@href)]",
            "//a[@href!='x']",
        ] {
            let error = xpath_to_css(xpath).unwrap_err();
            assert!(
                matches!(error.kind(), ErrorKind::InvalidSelector(_)),
                "{xpath:?} -> {error:?}"
            );
        }
    }

    #[test]
    fn xpath_to_css_refuses_an_or_that_fans_out_too_far() {
        let sixteen = format!("//a[{}]", vec!["@x"; 16].join(" or "));
        assert_eq!(xpath_to_css(&sixteen).unwrap().matches(", ").count(), 15);
        let seventeen = format!("//a[{}]", vec!["@x"; 17].join(" or "));
        assert!(xpath_to_css(&seventeen).is_err());
    }

    #[test]
    fn xpath_to_css_names_the_xpath_it_could_not_convert() {
        let message = xpath_to_css("//a[text()='Home']").unwrap_err().to_string();
        assert!(message.contains("unsupported xpath"), "{message}");
        assert!(message.contains("//a[text()='Home']"), "{message}");
        let empty = xpath_to_css("").unwrap_err().to_string();
        assert!(empty.contains("empty xpath"), "{empty}");
    }

    fn xpath_of(selector: Selector) -> String {
        match selector {
            Selector::XPath(xpath) => xpath,
            other => panic!("not XPath: {other:?}"),
        }
    }

    #[test]
    fn text_matches_ignore_ascii_case_unless_exact() {
        assert_eq!(
            text_match(".", "  Sign   In ", TextMatching::Contains),
            "contains(translate(normalize-space(.), 'ABCDEFGHIJKLMNOPQRSTUVWXYZ', \
             'abcdefghijklmnopqrstuvwxyz'), 'sign in')"
        );
        assert_eq!(
            text_match("@title", "Sign In", TextMatching::Exact),
            "normalize-space(@title)='Sign In'"
        );
    }

    #[test]
    fn a_quote_in_the_text_cannot_end_the_xpath_string() {
        let xpath = xpath_of(Selector::text(r#"it's "quoted"']"#, TextMatching::Exact));
        assert!(
            xpath.contains(r#"concat('it', "'", 's "quoted"', "'", ']')"#),
            "{xpath}"
        );
        let xpath = xpath_of(Selector::role(
            "x'] | //script[('",
            Some("n"),
            TextMatching::Contains,
        ));
        assert!(
            xpath.starts_with(r#".//*[@role="x'] | //script[('"]["#),
            "{xpath}"
        );
    }

    #[test]
    fn a_quote_in_the_text_cannot_add_a_branch_to_the_xpath() {
        for selector in [
            Selector::role(
                "x'] | //script[('",
                Some("n'] | //b['"),
                TextMatching::Contains,
            ),
            Selector::containing_text("x'] | //b['", Some("p")),
            Selector::containing_text("x'] | //b['", None),
            Selector::text("x\"] | //b[\"", TextMatching::Contains),
            Selector::label("x'] | //b['", TextMatching::Exact),
        ] {
            let xpath = xpath_of(selector);
            assert_eq!(xpath_union_branches(&xpath), [xpath.as_str()]);
            assert_eq!(xpath_root_branch(&xpath), None, "{xpath}");
        }
    }

    #[test]
    fn every_xpath_builder_starts_at_the_context_node() {
        // A search from an element evaluates a path from the root of the page whatever
        // element it starts from, so `Element::find` refuses one: the builders write
        // `.//`, which finds the same elements from the page and stays inside an element.
        for selector in [
            Selector::containing_text("Save", Some("button")),
            Selector::containing_text("Save", None),
            Selector::text("Save", TextMatching::Contains),
            Selector::text("Save", TextMatching::Exact),
            Selector::has_text("Save"),
            Selector::label("Email", TextMatching::Contains),
            Selector::role("button", Some("Save"), TextMatching::Contains),
            Selector::role("button", None, TextMatching::Exact),
            Selector::role("tab", None, TextMatching::Contains),
            Selector::role("", Some("Save"), TextMatching::Exact),
            Selector::role("", None, TextMatching::Contains),
        ] {
            let xpath = xpath_of(selector);
            assert_eq!(xpath_root_branch(&xpath), None, "{xpath}");
            assert!(
                xpath.starts_with(".//") || xpath.starts_with("self::"),
                "{xpath}"
            );
        }
    }

    #[test]
    fn the_label_that_names_a_control_is_looked_for_in_the_whole_page() {
        // A `<label for>` may sit anywhere in the document, outside the element
        // that is searched too: that part of the path stays absolute.
        for xpath in [
            xpath_of(Selector::label("Email", TextMatching::Contains)),
            xpath_of(Selector::role(
                "textbox",
                Some("Email"),
                TextMatching::Contains,
            )),
            xpath_of(Selector::role("", Some("Email"), TextMatching::Exact)),
        ] {
            assert!(xpath.starts_with(".//*["), "{xpath}");
            assert!(xpath.contains("@id=//label["), "{xpath}");
        }
    }

    #[test]
    fn text_takes_the_innermost_element_and_input_buttons() {
        let xpath = xpath_of(Selector::text("Go", TextMatching::Contains));
        assert!(
            xpath.starts_with(".//*[not(ancestor-or-self::head)]"),
            "{xpath}"
        );
        assert!(xpath.contains("and not(.//*[contains("), "{xpath}");
        assert!(xpath.contains("@type='submit'"), "{xpath}");
        assert!(xpath.contains("normalize-space(@value)"), "{xpath}");
    }

    #[test]
    fn has_text_tests_the_element_itself() {
        assert_eq!(
            xpath_of(Selector::has_text("Shoes")),
            "self::*[contains(translate(normalize-space(.), 'ABCDEFGHIJKLMNOPQRSTUVWXYZ', \
             'abcdefghijklmnopqrstuvwxyz'), 'shoes')]"
        );
        assert!(matches!(
            SelectorRef::auto(&xpath_of(Selector::has_text("x"))),
            SelectorRef::XPath(_)
        ));
    }

    #[test]
    fn label_follows_for_wrapping_labels_and_aria_label() {
        let xpath = xpath_of(Selector::label("Email", TextMatching::Exact));
        assert!(
            xpath.contains("@id=//label[normalize-space(.)='Email']/@for"),
            "{xpath}"
        );
        assert!(
            xpath.contains("ancestor::label[normalize-space(.)='Email']"),
            "{xpath}"
        );
        assert!(
            xpath.contains("normalize-space(@aria-label)='Email'"),
            "{xpath}"
        );
        assert!(xpath.contains("not(@type='hidden')"), "{xpath}");
    }

    #[test]
    fn role_uses_the_role_attribute_or_the_native_element() {
        let button = xpath_of(Selector::role("button", None, TextMatching::Contains));
        assert_eq!(
            button,
            ".//*[@role='button' or (not(@role) and (self::button or self::summary or \
             (self::input and (@type='button' or @type='submit' or @type='reset' or \
             @type='image'))))]"
        );
        let custom = xpath_of(Selector::role("tab", None, TextMatching::Contains));
        assert_eq!(custom, ".//*[@role='tab']");
        let any = xpath_of(Selector::role("", Some("Sign in"), TextMatching::Exact));
        assert!(any.starts_with(".//*[normalize-space(@aria-label)='Sign in' or (normalize-space(.)='Sign in' and not(.//*["), "{any}");
    }

    #[test]
    fn role_names_match_text_label_value_title_and_alt() {
        let xpath = xpath_of(Selector::role(
            "link",
            Some("About"),
            TextMatching::Contains,
        ));
        for source in ["@aria-label", ".", "@value", "@title", "@alt"] {
            assert!(
                xpath.contains(&format!("normalize-space({source})")),
                "{source}: {xpath}"
            );
        }
        assert!(xpath.contains("ancestor::label["), "{xpath}");
        assert!(
            xpath.contains("(self::a or self::area) and @href"),
            "{xpath}"
        );
    }

    #[test]
    fn every_role_helper_xpath_is_read_as_xpath() {
        for selector in [
            Selector::text("a", TextMatching::Contains),
            Selector::label("a", TextMatching::Contains),
            Selector::role("button", Some("a"), TextMatching::Contains),
            Selector::role("", None, TextMatching::Contains),
        ] {
            let xpath = xpath_of(selector);
            assert!(
                matches!(SelectorRef::auto(&xpath), SelectorRef::XPath(_)),
                "{xpath}"
            );
        }
    }
}

// -------------------------------------------------------------------------
// CSS selector -> XPath
// -------------------------------------------------------------------------

/// `s` as an XPath string literal, quoted so that any content is safe.
fn xpath_literal(s: &str) -> String {
    if !s.contains('\'') {
        format!("'{s}'")
    } else if !s.contains('"') {
        format!("\"{s}\"")
    } else {
        let parts: Vec<String> = s.split('\'').map(|part| format!("'{part}'")).collect();
        format!("concat({})", parts.join(", \"'\", "))
    }
}

/// How a CSS combinator relates a compound selector to the one before it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum CssCombinator {
    Descendant,
    Child,
    NextSibling,
    LaterSibling,
}

/// One compound selector (`tag#id.class[attr]:pseudo`) as an XPath step.
struct CssStep {
    /// Element name, or `*`.
    name: String,
    /// XPath predicates the element must satisfy.
    predicates: Vec<String>,
}

impl CssStep {
    fn render(&self) -> String {
        self.predicates
            .iter()
            .fold(self.name.clone(), |step, predicate| {
                format!("{step}[{predicate}]")
            })
    }
}

/// Reads one CSS selector list from a string.
struct CssParser<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    /// Every path starts at the context node (`.//p`), not at the root of the
    /// document (`//p`).
    relative: bool,

    source: &'a str,
}

impl<'a> CssParser<'a> {
    fn new(source: &'a str, relative: bool) -> Self {
        Self {
            chars: source.chars().peekable(),
            relative,
            source,
        }
    }

    fn error(&self, reason: &str) -> SeleniumBaseError {
        SeleniumBaseError::invalid_selector(format!(
            "cannot convert CSS selector '{}' to XPath: {reason}",
            self.source
        ))
    }

    fn skip_whitespace(&mut self) -> bool {
        let mut skipped = false;
        while self.chars.next_if(|c| c.is_whitespace()).is_some() {
            skipped = true;
        }
        skipped
    }

    fn is_ident_char(c: char) -> bool {
        c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()
    }

    /// An identifier; a backslash makes the next character literal.
    fn ident(&mut self) -> String {
        let mut ident = String::new();
        loop {
            match self.chars.peek() {
                Some('\\') => {
                    self.chars.next();
                    if let Some(c) = self.chars.next() {
                        ident.push(c);
                    }
                }
                Some(&c) if Self::is_ident_char(c) => {
                    ident.push(c);
                    self.chars.next();
                }
                _ => return ident,
            }
        }
    }

    /// A quoted string or a bare identifier or number.
    fn value(&mut self) -> Result<String, SeleniumBaseError> {
        match self.chars.peek().copied() {
            Some(quote @ ('"' | '\'')) => {
                self.chars.next();
                let mut value = String::new();
                loop {
                    match self.chars.next() {
                        Some(c) if c == quote => return Ok(value),
                        Some('\\') => value.extend(self.chars.next()),
                        Some(c) => value.push(c),
                        None => return Err(self.error("unterminated string")),
                    }
                }
            }
            _ => {
                let value = self.ident();
                if value.is_empty() {
                    Err(self.error("expected a value"))
                } else {
                    Ok(value)
                }
            }
        }
    }

    fn expect(&mut self, expected: char) -> Result<(), SeleniumBaseError> {
        self.skip_whitespace();
        match self.chars.next() {
            Some(c) if c == expected => Ok(()),
            _ => Err(self.error(&format!("expected '{expected}'"))),
        }
    }

    /// `[name]`, `[name=value]` and the other attribute forms.
    fn attribute(&mut self) -> Result<String, SeleniumBaseError> {
        self.skip_whitespace();
        let name = self.ident();
        if name.is_empty() {
            return Err(self.error("expected an attribute name"));
        }
        self.skip_whitespace();
        let operator = match self.chars.next() {
            Some(']') => return Ok(format!("@{name}")),
            Some('=') => "=".to_owned(),
            Some(c @ ('~' | '|' | '^' | '$' | '*')) => {
                if self.chars.next() != Some('=') {
                    return Err(self.error("expected '=' in an attribute selector"));
                }
                format!("{c}=")
            }
            _ => return Err(self.error("malformed attribute selector")),
        };
        self.skip_whitespace();
        let value = self.value()?;
        self.skip_whitespace();
        self.expect(']')?;
        let attr = format!("@{name}");
        let literal = xpath_literal(&value);
        let empty_or_blank = value.is_empty();
        Ok(match operator.as_str() {
            "=" => format!("{attr}={literal}"),
            // The value of `~=` is a whole word, so it cannot be empty or hold a space.
            "~=" if empty_or_blank || value.contains(char::is_whitespace) => "false()".to_owned(),
            "~=" => format!(
                "contains(concat(' ', normalize-space({attr}), ' '), {})",
                xpath_literal(&format!(" {value} "))
            ),
            "|=" => format!(
                "({attr}={literal} or starts-with({attr}, {}))",
                xpath_literal(&format!("{value}-"))
            ),
            // These three match nothing when the value is empty.
            "^=" | "$=" | "*=" if empty_or_blank => "false()".to_owned(),
            "^=" => format!("starts-with({attr}, {literal})"),
            "$=" => format!(
                "substring({attr}, string-length({attr}) - string-length({literal}) + 1) = {literal}"
            ),
            _ => format!("contains({attr}, {literal})"),
        })
    }

    /// `:pseudo` and `:pseudo(argument)`.
    fn pseudo(&mut self, name: &str) -> Result<Vec<String>, SeleniumBaseError> {
        let pseudo = self.ident().to_ascii_lowercase();
        let argument = if self.chars.next_if_eq(&'(').is_some() {
            self.skip_whitespace();
            let argument = if matches!(self.chars.peek(), Some('"' | '\'')) {
                self.value()?
            } else {
                let mut raw = String::new();
                while let Some(c) = self.chars.next_if(|c| *c != ')') {
                    raw.push(c);
                }
                raw.trim().to_owned()
            };
            self.expect(')')?;
            Some(argument)
        } else {
            None
        };
        let same_name = |preceding: bool| -> Result<String, SeleniumBaseError> {
            if name == "*" {
                return Err(self.error(&format!(":{pseudo} needs an element name")));
            }
            let axis = if preceding { "preceding" } else { "following" };
            Ok(format!("not({axis}-sibling::{name})"))
        };
        let position = |argument: &str, counted: &str| -> Result<String, SeleniumBaseError> {
            let before = format!("count(preceding-sibling::{counted})");
            match argument.to_ascii_lowercase().as_str() {
                "odd" => Ok(format!("{before} mod 2 = 0")),
                "even" => Ok(format!("{before} mod 2 = 1")),
                number => match number.parse::<u32>() {
                    Ok(n) if n >= 1 => Ok(format!("{before} = {}", n - 1)),
                    _ => Err(self.error(&format!("unsupported position '{argument}'"))),
                },
            }
        };
        let predicate = match (pseudo.as_str(), argument.as_deref()) {
            ("first-child", None) => "not(preceding-sibling::*)".to_owned(),
            ("last-child", None) => "not(following-sibling::*)".to_owned(),
            ("only-child", None) => {
                "not(preceding-sibling::*) and not(following-sibling::*)".to_owned()
            }
            ("first-of-type", None) => same_name(true)?,
            ("last-of-type", None) => same_name(false)?,
            ("empty", None) => "not(node())".to_owned(),
            ("nth-child", Some(n)) => position(n, "*")?,
            ("nth-of-type", Some(n)) if name != "*" => position(n, name)?,
            ("contains", Some(text)) => format!("contains(., {})", xpath_literal(text)),
            _ => return Err(self.error(&format!("unsupported pseudo-class ':{pseudo}'"))),
        };
        Ok(vec![predicate])
    }

    /// One compound selector.
    fn compound(&mut self) -> Result<CssStep, SeleniumBaseError> {
        let (name, named) = if self.chars.next_if_eq(&'*').is_some() {
            ("*".to_owned(), true)
        } else {
            let tag = self.ident().to_ascii_lowercase();
            if tag.is_empty() {
                ("*".to_owned(), false)
            } else {
                (tag, true)
            }
        };
        let mut predicates = Vec::new();
        loop {
            match self.chars.peek().copied() {
                Some('#') => {
                    self.chars.next();
                    let id = self.ident();
                    if id.is_empty() {
                        return Err(self.error("expected an id after '#'"));
                    }
                    predicates.push(format!("@id={}", xpath_literal(&id)));
                }
                Some('.') => {
                    self.chars.next();
                    let class = self.ident();
                    if class.is_empty() {
                        return Err(self.error("expected a class after '.'"));
                    }
                    predicates.push(format!(
                        "contains(concat(' ', normalize-space(@class), ' '), {})",
                        xpath_literal(&format!(" {class} "))
                    ));
                }
                Some('[') => {
                    self.chars.next();
                    predicates.push(self.attribute()?);
                }
                Some(':') => {
                    self.chars.next();
                    predicates.extend(self.pseudo(&name)?);
                }
                _ => break,
            }
        }
        if !named && predicates.is_empty() {
            return Err(self.error("expected a selector"));
        }
        Ok(CssStep { name, predicates })
    }

    /// One complex selector, as an XPath path: absolute (`//a`), or from the
    /// context node (`.//a`) when the parser is `relative`.
    fn complex(&mut self) -> Result<String, SeleniumBaseError> {
        let mut path = if self.relative {
            ".".to_owned()
        } else {
            String::new()
        };
        let mut combinator = CssCombinator::Descendant;
        loop {
            let step = self.compound()?;
            path.push_str(&match combinator {
                CssCombinator::Descendant => format!("//{}", step.render()),
                CssCombinator::Child => format!("/{}", step.render()),
                CssCombinator::NextSibling => {
                    let tail = CssStep {
                        name: "*".to_owned(),
                        predicates: Vec::new(),
                    };
                    let own = CssStep {
                        name: format!("self::{}", step.name),
                        predicates: step.predicates,
                    };
                    format!("/following-sibling::{}[1]/{}", tail.render(), own.render())
                }
                CssCombinator::LaterSibling => format!("/following-sibling::{}", step.render()),
            });
            let spaced = self.skip_whitespace();
            combinator = match self.chars.peek().copied() {
                None | Some(',') => return Ok(path),
                Some('>') => CssCombinator::Child,
                Some('+') => CssCombinator::NextSibling,
                Some('~') => CssCombinator::LaterSibling,
                Some(_) if spaced => CssCombinator::Descendant,
                Some(c) => return Err(self.error(&format!("unexpected '{c}'"))),
            };
            if combinator != CssCombinator::Descendant {
                self.chars.next();
                self.skip_whitespace();
            }
        }
    }

    /// A comma-separated list of complex selectors.
    fn list(&mut self) -> Result<String, SeleniumBaseError> {
        let mut paths = Vec::new();
        self.skip_whitespace();
        loop {
            paths.push(self.complex()?);
            if self.chars.next_if_eq(&',').is_none() {
                return Ok(paths.join(" | "));
            }
            self.skip_whitespace();
        }
    }
}

/// Converts the CSS selector `css` to an XPath expression.
#[cfg(any(feature = "webdriver", test))]
pub(crate) fn css_to_xpath(css: &str) -> Result<String, SeleniumBaseError> {
    convert(css, false)
}

/// Converts the CSS selector `css` to an XPath expression whose every path
/// starts at the context node (`.//p[...]`) where [`css_to_xpath`] starts at
/// the root of the document (`//p[...]`).
///
/// A search from an element evaluates a leading `//` from the root of the
/// page, so the absolute form finds elements outside the one searched; this
/// form finds only what is inside it. From the page the two match the same
/// elements.
pub(crate) fn css_to_relative_xpath(css: &str) -> Result<String, SeleniumBaseError> {
    convert(css, true)
}

/// The work of [`css_to_xpath`] and [`css_to_relative_xpath`].
fn convert(css: &str, relative: bool) -> Result<String, SeleniumBaseError> {
    if css.trim().is_empty() {
        return Err(SeleniumBaseError::invalid_selector(
            "cannot convert an empty CSS selector to XPath".to_owned(),
        ));
    }
    CssParser::new(css, relative).list()
}

#[cfg(test)]
mod tests_css_to_xpath {
    use super::*;
    use crate::error::ErrorKind;

    fn xpath(css: &str) -> String {
        css_to_xpath(css).unwrap_or_else(|e| panic!("{css}: {e}"))
    }

    #[test]
    fn xpath_literal_quotes_whatever_it_is_given() {
        assert_eq!(xpath_literal("plain"), "'plain'");
        assert_eq!(xpath_literal("it's"), "\"it's\"");
        assert_eq!(xpath_literal(r#"a'b"c"#), r#"concat('a', "'", 'b"c')"#);
        // Not HTML-escaped: `&` is just a character in an XPath string.
        assert_eq!(xpath_literal("a&b"), "'a&b'");
    }

    #[test]
    fn simple_selectors() {
        assert_eq!(xpath("div"), "//div");
        assert_eq!(xpath("*"), "//*");
        assert_eq!(xpath("#main"), "//*[@id='main']");
        assert_eq!(xpath("input#user"), "//input[@id='user']");
        assert_eq!(
            xpath("a.nav.big"),
            "//a[contains(concat(' ', normalize-space(@class), ' '), ' nav ')]\
             [contains(concat(' ', normalize-space(@class), ' '), ' big ')]"
        );
        assert_eq!(
            xpath("DIV"),
            "//div",
            "type selectors are case-insensitive in HTML"
        );
    }

    #[test]
    fn combinators_become_path_steps() {
        assert_eq!(xpath("div a"), "//div//a");
        assert_eq!(xpath("div > a"), "//div/a");
        assert_eq!(xpath("form>input"), "//form/input");
        assert_eq!(xpath("h1 + p"), "//h1/following-sibling::*[1]/self::p");
        assert_eq!(xpath("h1 ~ p"), "//h1/following-sibling::p");
        assert_eq!(xpath("ul, ol"), "//ul | //ol");
    }

    #[test]
    fn attribute_selectors() {
        assert_eq!(xpath("[disabled]"), "//*[@disabled]");
        assert_eq!(xpath("input[name='q']"), "//input[@name='q']");
        assert_eq!(xpath("input[name=q]"), "//input[@name='q']");
        assert_eq!(xpath(r#"a[title="it's"]"#), r#"//a[@title="it's"]"#);
        assert_eq!(xpath("a[href^='/x']"), "//a[starts-with(@href, '/x')]");
        assert_eq!(xpath("a[href*=x]"), "//a[contains(@href, 'x')]");
        assert_eq!(xpath("a[href^='']"), "//a[false()]");
        assert_eq!(
            xpath("a[rel~='nofollow']"),
            "//a[contains(concat(' ', normalize-space(@rel), ' '), ' nofollow ')]"
        );
        assert_eq!(
            xpath("a[lang|=en]"),
            "//a[(@lang='en' or starts-with(@lang, 'en-'))]"
        );
    }

    #[test]
    fn pseudo_classes() {
        assert_eq!(xpath("li:first-child"), "//li[not(preceding-sibling::*)]");
        assert_eq!(xpath("li:last-child"), "//li[not(following-sibling::*)]");
        assert_eq!(
            xpath("li:nth-child(2)"),
            "//li[count(preceding-sibling::*) = 1]"
        );
        assert_eq!(
            xpath("li:nth-of-type(odd)"),
            "//li[count(preceding-sibling::li) mod 2 = 0]"
        );
        assert_eq!(
            xpath("li:first-of-type"),
            "//li[not(preceding-sibling::li)]"
        );
        assert_eq!(
            xpath("button:contains(\"Go on\")"),
            "//button[contains(., 'Go on')]"
        );
        assert_eq!(xpath("td:empty"), "//td[not(node())]");
    }

    #[test]
    fn escaped_identifiers_are_taken_literally() {
        assert_eq!(xpath(r"#a\:b"), "//*[@id='a:b']");
    }

    #[test]
    fn what_cannot_be_converted_is_an_error_not_a_broken_xpath() {
        for css in [
            "",
            "   ",
            "a:hover",
            "a::before",
            "li:nth-child(2n+1)",
            "*:first-of-type",
            "[",
            "a[b=",
            "div >",
            "a[b!=c]",
            "#",
            ".",
            "a,",
        ] {
            let result = css_to_xpath(css);
            assert!(
                matches!(
                    result.as_ref().map_err(SeleniumBaseError::kind),
                    Err(ErrorKind::InvalidSelector(_))
                ),
                "{css:?} should be rejected, got {result:?}"
            );
        }
    }
}
