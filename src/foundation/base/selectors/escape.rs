//! Leaf quoting and error helpers shared by selector parsers and builders.

use std::fmt;

use crate::error::SeleniumBaseError;

/// The error for a selector with nothing in it, whatever its kind.
pub(super) fn empty_selector() -> SeleniumBaseError {
    SeleniumBaseError::invalid_selector("selector value cannot be empty".to_owned())
}

/// Writes `text` as an XPath string literal into `out`, quoted so any content is safe.
pub(super) fn write_xpath_string_literal(out: &mut impl fmt::Write, text: &str) {
    if !text.contains('\'') {
        let _ = out.write_char('\'');
        let _ = out.write_str(text);
        let _ = out.write_char('\'');
    } else if !text.contains('"') {
        let _ = out.write_char('"');
        let _ = out.write_str(text);
        let _ = out.write_char('"');
    } else {
        let _ = out.write_str("concat(");
        for (idx, part) in text.split('\'').enumerate() {
            if idx > 0 {
                let _ = out.write_str(", \"'\", ");
            }
            let _ = out.write_char('\'');
            let _ = out.write_str(part);
            let _ = out.write_char('\'');
        }
        let _ = out.write_char(')');
    }
}

/// `text` as an XPath string literal, quoted so that any content is safe.
#[cfg(test)]
pub(super) fn xpath_string_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    write_xpath_string_literal(&mut out, text);
    out
}

/// Appends `value` as a quoted CSS string into `quoted`, safe inside an attribute selector.
pub(super) fn write_css_quoted(quoted: &mut String, value: &str, quote: char) {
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
}

/// `value` as a quoted CSS string, safe inside an attribute selector.
///
/// Backslashes, the quote character and line breaks are escaped, so no value
/// can end the string early and change the selector around it.
pub(crate) fn css_quoted(value: &str, quote: char) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    write_css_quoted(&mut quoted, value, quote);
    quoted
}
