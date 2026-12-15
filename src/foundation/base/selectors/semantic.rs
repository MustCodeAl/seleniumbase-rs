//! Semantic XPath builders for text, label, and ARIA role matching.

use std::alloc::Allocator;

use super::escape::write_xpath_string_literal;
use crate::common::arena::{ArenaText, ScratchArena};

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

/// Whether [`normalized_literal_in`] folds ASCII capitals to lower case.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LiteralCase {
    Preserve,
    Lowercase,
}

impl LiteralCase {
    const fn for_matching(matching: TextMatching) -> Self {
        match matching {
            TextMatching::Contains => Self::Lowercase,
            TextMatching::Exact => Self::Preserve,
        }
    }
}

/// Collapses runs of whitespace into single spaces, optionally ASCII-lowercasing,
/// and writes the XPath string literal into an arena-backed text buffer.
fn normalized_literal_in<A: Allocator + Copy>(
    text: &str,
    case: LiteralCase,
    alloc: A,
) -> ArenaText<A> {
    let mut collapsed = ArenaText::with_capacity_in(text.len(), alloc);
    for (idx, word) in text.split_whitespace().enumerate() {
        if idx > 0 {
            collapsed.push(' ');
        }
        match case {
            LiteralCase::Lowercase => {
                for ch in word.chars() {
                    collapsed.push(ch.to_ascii_lowercase());
                }
            }
            LiteralCase::Preserve => collapsed.push_str(word),
        }
    }
    let mut literal = ArenaText::with_capacity_in(collapsed.len() + 2, alloc);
    write_xpath_string_literal(&mut literal, collapsed.as_str());
    literal
}

fn write_text_match_literal(out: &mut String, value: &str, literal: &str, matching: TextMatching) {
    match matching {
        TextMatching::Exact => {
            out.push_str("normalize-space(");
            out.push_str(value);
            out.push_str(")=");
            out.push_str(literal);
        }
        TextMatching::Contains => {
            out.push_str("contains(translate(normalize-space(");
            out.push_str(value);
            out.push_str("), '");
            out.push_str(XPATH_UPPER);
            out.push_str("', '");
            out.push_str(XPATH_LOWER);
            out.push_str("'), ");
            out.push_str(literal);
            out.push(')');
        }
    }
}

/// An XPath test that the string of `value` (an XPath expression such as `.`
/// or `@title`) matches `text`, white space collapsed on both sides: equal
/// for [`TextMatching::Exact`], else containing `text` with ASCII case ignored.
#[cfg(test)]
pub(super) fn text_match(value: &str, text: &str, matching: TextMatching) -> String {
    let scratch = ScratchArena::<512>::new();
    let literal = normalized_literal_in(
        text,
        LiteralCase::for_matching(matching),
        scratch.allocator(),
    );
    let mut out = String::with_capacity(literal.len() + value.len() + 96);
    write_text_match_literal(&mut out, value, literal.as_str(), matching);
    out
}

/// Builds the XPath expression for [`Selector::containing_text`](super::Selector::containing_text).
pub(super) fn containing_text_xpath(text: &str, tag: Option<&str>) -> String {
    let scratch = ScratchArena::<512>::new();
    let literal = normalized_literal_in(text, LiteralCase::Preserve, scratch.allocator());
    let valid_tag = tag.map(str::trim).filter(|tag| {
        !tag.is_empty()
            && tag
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '*'))
    });
    let mut out = String::with_capacity(literal.len() + 48);
    if let Some(tag) = valid_tag {
        out.push_str(".//");
        out.push_str(tag);
        out.push_str("[contains(normalize-space(.), ");
        out.push_str(literal.as_str());
        out.push_str(")]");
    } else {
        out.push_str(".//*[text()[contains(normalize-space(.), ");
        out.push_str(literal.as_str());
        out.push_str(")]]");
    }
    out
}

/// Builds the XPath expression for [`Selector::text`](super::Selector::text).
pub(super) fn text_xpath(text: &str, matching: TextMatching) -> String {
    let scratch = ScratchArena::<512>::new();
    let literal = normalized_literal_in(
        text,
        LiteralCase::for_matching(matching),
        scratch.allocator(),
    );
    let mut out = String::with_capacity(literal.len() * 3 + 384);
    out.push_str(
        ".//*[not(ancestor-or-self::head)]\
         [not(self::script or self::style or self::noscript or self::template)][(",
    );
    write_text_match_literal(&mut out, ".", literal.as_str(), matching);
    out.push_str(" and not(.//*[");
    write_text_match_literal(&mut out, ".", literal.as_str(), matching);
    out.push_str(
        "])) or (self::input and (@type='button' or @type='submit' or @type='reset') and ",
    );
    write_text_match_literal(&mut out, "@value", literal.as_str(), matching);
    out.push_str(")]");
    out
}

/// Builds the XPath expression for [`Selector::has_text`](super::Selector::has_text).
pub(super) fn has_text_xpath(text: &str) -> String {
    let scratch = ScratchArena::<512>::new();
    let literal = normalized_literal_in(text, LiteralCase::Lowercase, scratch.allocator());
    let mut out = String::with_capacity(literal.len() + 112);
    out.push_str("self::*[");
    write_text_match_literal(&mut out, ".", literal.as_str(), TextMatching::Contains);
    out.push(']');
    out
}

/// Builds the XPath expression for [`Selector::label`](super::Selector::label).
pub(super) fn label_xpath(text: &str, matching: TextMatching) -> String {
    let scratch = ScratchArena::<512>::new();
    let literal = normalized_literal_in(
        text,
        LiteralCase::for_matching(matching),
        scratch.allocator(),
    );
    let mut out = String::with_capacity(literal.len() * 3 + 512);
    out.push_str(
        ".//*[(self::input and not(@type='hidden')) or self::textarea or self::select or \
         self::button or self::meter or self::output or self::progress or \
         @role='textbox' or @role='combobox' or @role='checkbox' or @role='radio' or \
         @role='switch' or @role='slider' or @role='spinbutton' or @role='listbox']\
         [(@id and @id=//label[",
    );
    write_text_match_literal(&mut out, ".", literal.as_str(), matching);
    out.push_str("]/@for) or ancestor::label[");
    write_text_match_literal(&mut out, ".", literal.as_str(), matching);
    out.push_str("] or (@aria-label and ");
    write_text_match_literal(&mut out, "@aria-label", literal.as_str(), matching);
    out.push_str(")]");
    out
}

/// Builds the XPath expression for [`Selector::role`](super::Selector::role).
pub(super) fn role_xpath(role: &str, name: Option<&str>, matching: TextMatching) -> String {
    let role = role.trim();
    let mut xpath = String::with_capacity(if name.is_some() { 768 } else { 192 });
    xpath.push_str(".//*");
    if !role.is_empty() {
        xpath.push_str("[@role=");
        write_xpath_string_literal(&mut xpath, role);
        if let Some(native) = implicit_role(role) {
            xpath.push_str(" or (not(@role) and (");
            xpath.push_str(native);
            xpath.push_str("))");
        }
        xpath.push(']');
    }
    if let Some(name) = name {
        let scratch = ScratchArena::<512>::new();
        let literal = normalized_literal_in(
            name,
            LiteralCase::for_matching(matching),
            scratch.allocator(),
        );
        let lit = literal.as_str();
        xpath.push('[');
        write_text_match_literal(&mut xpath, "@aria-label", lit, matching);
        xpath.push_str(" or ");
        if role.is_empty() {
            xpath.push('(');
            write_text_match_literal(&mut xpath, ".", lit, matching);
            xpath.push_str(" and not(.//*[");
            write_text_match_literal(&mut xpath, ".", lit, matching);
            xpath.push_str("]))");
        } else {
            write_text_match_literal(&mut xpath, ".", lit, matching);
        }
        xpath.push_str(" or ");
        write_text_match_literal(&mut xpath, "@value", lit, matching);
        xpath.push_str(" or ");
        write_text_match_literal(&mut xpath, "@title", lit, matching);
        xpath.push_str(" or ");
        write_text_match_literal(&mut xpath, "@alt", lit, matching);
        xpath.push_str(" or (@id and @id=//label[");
        write_text_match_literal(&mut xpath, ".", lit, matching);
        xpath.push_str("]/@for) or ancestor::label[");
        write_text_match_literal(&mut xpath, ".", lit, matching);
        xpath.push_str("]]");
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
