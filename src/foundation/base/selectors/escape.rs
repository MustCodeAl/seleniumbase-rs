//! Leaf quoting and error helpers shared by selector parsers and builders.

use crate::error::SeleniumBaseError;

/// The error for a selector with nothing in it, whatever its kind.
pub(super) fn empty_selector() -> SeleniumBaseError {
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
