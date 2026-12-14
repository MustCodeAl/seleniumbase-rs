//! Semantic XPath builders for text, label, and ARIA role matching.

use super::escape::xpath_string_literal;

/// How [`Selector::text`](super::Selector::text), [`Selector::label`](super::Selector::label) and
/// [`Selector::role`](super::Selector::role) compare the text they are given with the text of the
/// page: Playwright's `exact` option of `getByText`, `getByLabel` and `getByRole`, as a name.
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
pub(super) fn text_match(value: &str, text: &str, matching: TextMatching) -> String {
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

/// Builds the XPath expression for [`Selector::containing_text`](super::Selector::containing_text).
pub(super) fn containing_text_xpath(text: &str, tag: Option<&str>) -> String {
    let wanted = text.split_whitespace().collect::<Vec<_>>().join(" ");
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
        Some(tag) => format!(".//{tag}[contains(normalize-space(.), {literal})]"),
        None => format!(".//*[text()[contains(normalize-space(.), {literal})]]"),
    }
}

/// Builds the XPath expression for [`Selector::text`](super::Selector::text).
pub(super) fn text_xpath(text: &str, matching: TextMatching) -> String {
    let content = text_match(".", text, matching);
    let value = text_match("@value", text, matching);
    format!(
        ".//*[not(ancestor-or-self::head)]\
         [not(self::script or self::style or self::noscript or self::template)]\
         [({content} and not(.//*[{content}])) or \
         (self::input and (@type='button' or @type='submit' or @type='reset') and {value})]"
    )
}

/// Builds the XPath expression for [`Selector::has_text`](super::Selector::has_text).
pub(super) fn has_text_xpath(text: &str) -> String {
    format!("self::*[{}]", text_match(".", text, TextMatching::Contains))
}

/// Builds the XPath expression for [`Selector::label`](super::Selector::label).
pub(super) fn label_xpath(text: &str, matching: TextMatching) -> String {
    let by_label = text_match(".", text, matching);
    let by_aria = text_match("@aria-label", text, matching);
    format!(
        ".//*[(self::input and not(@type='hidden')) or self::textarea or self::select or \
         self::button or self::meter or self::output or self::progress or \
         @role='textbox' or @role='combobox' or @role='checkbox' or @role='radio' or \
         @role='switch' or @role='slider' or @role='spinbutton' or @role='listbox']\
         [(@id and @id=//label[{by_label}]/@for) or ancestor::label[{by_label}] or \
         (@aria-label and {by_aria})]"
    )
}

/// Builds the XPath expression for [`Selector::role`](super::Selector::role).
pub(super) fn role_xpath(role: &str, name: Option<&str>, matching: TextMatching) -> String {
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
    xpath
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
