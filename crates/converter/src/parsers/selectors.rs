//! Selector builders shared by the Selenium IDE and Playwright script parsers.

use crate::escape::{css_escape, css_string, xpath_literal};

/// Match precision for text, label, and role XPath locators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MatchMode {
    Contains,
    Exact,
}

fn is_simple_css_ident(id: &str) -> bool {
    let mut bytes = id.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Converts Selenium IDE target prefixes (`id=`, `css=`, `name=`, `xpath=`, `linkText=`)
/// into `seleniumbase-rs` selectors.
pub(crate) fn convert_side_target(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(id) = trimmed.strip_prefix("id=") {
        return if is_simple_css_ident(id) {
            format!("#{}", css_escape(id))
        } else {
            format!("[id={}]", css_string(id))
        };
    }
    if let Some(css) = trimmed.strip_prefix("css=") {
        return css.to_owned();
    }
    if let Some(name) = trimmed.strip_prefix("name=") {
        return format!("[name={}]", css_string(name));
    }
    if let Some(xpath) = trimmed.strip_prefix("xpath=") {
        return xpath.to_owned();
    }
    if let Some(link) = trimmed.strip_prefix("linkText=") {
        return format!("link={link}");
    }
    if let Some(partial) = trimmed.strip_prefix("partialLinkText=") {
        return format!("partial_link={partial}");
    }
    trimmed.to_owned()
}

/// Builds an XPath selector for Playwright's `getByRole(role, { name, exact })`.
pub(crate) fn role_selector(role: &str, name: Option<&str>, mode: MatchMode) -> String {
    let lower = role.to_ascii_lowercase();
    let r = xpath_literal(&lower);
    let base_tag = match lower.as_str() {
        "button" => format!(
            "(@role={r} or self::button or (self::input and (@type=\"button\" or @type=\"submit\" or @type=\"reset\")))"
        ),
        "link" => format!("(@role={r} or self::a[@href])"),
        "textbox" => format!(
            "(@role={r} or self::textarea or (self::input and (not(@type) or @type=\"text\" or @type=\"email\" or @type=\"search\" or @type=\"url\" or @type=\"tel\" or @type=\"password\")))"
        ),
        "checkbox" => format!("(@role={r} or (self::input and @type=\"checkbox\"))"),
        "radio" => format!("(@role={r} or (self::input and @type=\"radio\"))"),
        "combobox" => format!("(@role={r} or self::select)"),
        _ => format!("@role={r}"),
    };
    let Some(expected) = name.filter(|s| !s.is_empty()) else {
        return format!("//*[{base_tag}]");
    };
    let lit = xpath_literal(expected);
    let name_match = match mode {
        MatchMode::Exact => {
            format!("(@aria-label={lit} or normalize-space(.)={lit} or @value={lit})")
        }
        MatchMode::Contains => format!(
            "(contains(@aria-label, {lit}) or contains(normalize-space(.), {lit}) or contains(@value, {lit}))"
        ),
    };
    format!("//*[{base_tag} and {name_match}]")
}

/// Builds an XPath selector for Playwright's `getByText(text, { exact })`.
pub(crate) fn text_selector(text: &str, mode: MatchMode) -> String {
    let lit = xpath_literal(text);
    match mode {
        MatchMode::Exact => format!("//*[normalize-space(.)={lit}]"),
        MatchMode::Contains => format!("//*[contains(normalize-space(.), {lit})]"),
    }
}

/// Builds an XPath selector for Playwright's `getByLabel(label, { exact })`.
pub(crate) fn label_selector(label: &str, mode: MatchMode) -> String {
    let lit = xpath_literal(label);
    match mode {
        MatchMode::Exact => {
            format!("//*[@aria-label={lit} or @id=(//label[normalize-space(.)={lit}]/@for)]")
        }
        MatchMode::Contains => format!(
            "//*[contains(@aria-label, {lit}) or @id=(//label[contains(normalize-space(.), {lit})]/@for)]"
        ),
    }
}
