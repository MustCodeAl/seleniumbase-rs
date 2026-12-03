//! Pure selector strategy recognition shared between error diagnostics and `utils::selectors`.

/// XPath axis names that may introduce an expression, per the XPath
/// specification. A selector beginning with one of these followed by `::` is
/// an XPath expression rather than CSS. CSS pseudo-elements such as
/// `div::before` never begin with an axis name, so they are not misread.
pub(crate) const XPATH_AXES: [&str; 13] = [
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
pub(crate) const LINK_TEXT_PREFIXES: [&str; 3] = ["link=", "link_text=", "text="];

/// Prefixes that mark a selector as partial link text, matching SeleniumBase.
pub(crate) const PARTIAL_LINK_TEXT_PREFIXES: [&str; 6] = [
    "partial_link_text=",
    "partial_link=",
    "partial_text=",
    "p_link_text=",
    "p_link=",
    "p_text=",
];

/// The piercing combinator separating a shadow host from its inner selector.
pub(crate) const SHADOW_COMBINATOR: &str = "::shadow";

/// Classified selector kind when auto-detecting a raw selector string.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AutoKind {
    LinkText,
    PartialLinkText,
    XPath,
    Css,
}

/// Byte offsets of valid `::shadow` combinators in `selector`.
pub(crate) fn shadow_combinators(selector: &str) -> impl Iterator<Item = usize> + '_ {
    selector
        .match_indices(SHADOW_COMBINATOR)
        .filter_map(|(at, _)| {
            let after = selector[at + SHADOW_COMBINATOR.len()..].chars().next();
            after.is_none_or(char::is_whitespace).then_some(at)
        })
}

/// Whether `selector` crosses at least one shadow root via `::shadow`.
#[must_use]
pub(crate) fn has_shadow_combinator(selector: &str) -> bool {
    shadow_combinators(selector).next().is_some()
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

/// Detects the lookup strategy kind for `selector`, returning `(strategy_kind, stripped_value)`.
pub(crate) fn classify_auto(selector: &str) -> (AutoKind, &str) {
    for prefix in PARTIAL_LINK_TEXT_PREFIXES {
        if let Some(rest) = selector.strip_prefix(prefix) {
            return (AutoKind::PartialLinkText, rest);
        }
    }
    for prefix in LINK_TEXT_PREFIXES {
        if let Some(rest) = selector.strip_prefix(prefix) {
            return (AutoKind::LinkText, rest);
        }
    }
    if has_shadow_combinator(selector) {
        return (AutoKind::Css, selector);
    }
    if is_xpath_selector(selector) {
        return (AutoKind::XPath, selector);
    }
    (AutoKind::Css, selector)
}

/// An element found from another one is called by the chain that led to it
/// (`#cart >> .row`), and one found by position by a description
/// (`element at (10, 20)`). Those say where an element came from; neither is a
/// selector, and a tool that looks the name up (a diagnosis of the page, a line
/// of the test to point at) skips them.
pub(crate) fn is_lookup_selector(name: &str) -> bool {
    !name.contains(" >> ") && !name.starts_with("element at (")
}

/// The strategy a selector is looked up with, named for people.
pub(super) fn guess_strategy(selector: &str) -> &'static str {
    match classify_auto(selector).0 {
        AutoKind::LinkText => "link text",
        AutoKind::PartialLinkText => "partial link text",
        AutoKind::XPath => "xpath",
        AutoKind::Css => "css selector",
    }
}
