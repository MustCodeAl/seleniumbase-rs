use std::borrow::Cow;
use std::fmt::Write as _;

use super::escape::write_xpath_string_literal;
#[cfg(test)]
use super::escape::xpath_string_literal as xpath_literal;
#[cfg(doc)]
use crate::error::ErrorKind;
use crate::error::SeleniumBaseError;

/// How a CSS combinator relates a compound selector to the one before it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum CssCombinator {
    Descendant,
    Child,
    NextSibling,
    LaterSibling,
}

impl CssCombinator {
    const fn prefix(self) -> &'static str {
        match self {
            Self::Descendant => "//",
            Self::Child => "/",
            Self::NextSibling => "/following-sibling::*[1]/self::",
            Self::LaterSibling => "/following-sibling::",
        }
    }
}

/// Where a converted CSS selector's XPath expression begins.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum XPathRoot {
    /// From the root of the document (`//...`).
    #[cfg(any(feature = "webdriver", test))]
    Document,
    /// From the context node (`.//...`), staying inside an element.
    ContextNode,
}

/// Streaming CSS-to-XPath parser writing directly into the output `String`.
struct CssParser<'a> {
    source: &'a str,
    pos: usize,
    root: XPathRoot,
}

fn write_padded_xpath_literal(out: &mut String, text: &str) {
    if !text.contains('\'') {
        out.push_str("' ");
        out.push_str(text);
        out.push_str(" '");
    } else if !text.contains('"') {
        out.push_str("\" ");
        out.push_str(text);
        out.push_str(" \"");
    } else {
        let mut padded = String::with_capacity(text.len() + 2);
        padded.push(' ');
        padded.push_str(text);
        padded.push(' ');
        write_xpath_string_literal(out, &padded);
    }
}

fn write_dashed_xpath_literal(out: &mut String, text: &str) {
    if !text.contains('\'') {
        out.push('\'');
        out.push_str(text);
        out.push_str("-'");
    } else if !text.contains('"') {
        out.push('"');
        out.push_str(text);
        out.push_str("-\"");
    } else {
        let mut dashed = String::with_capacity(text.len() + 1);
        dashed.push_str(text);
        dashed.push('-');
        write_xpath_string_literal(out, &dashed);
    }
}

fn ascii_lower_cow(text: Cow<'_, str>) -> Cow<'_, str> {
    if text.bytes().all(|b| !b.is_ascii_uppercase()) {
        text
    } else {
        Cow::Owned(text.to_ascii_lowercase())
    }
}

impl<'a> CssParser<'a> {
    fn new(source: &'a str, root: XPathRoot) -> Self {
        Self {
            source,
            pos: 0,
            root,
        }
    }

    fn peek(&self) -> Option<char> {
        self.source[self.pos..].chars().next()
    }

    fn next_char(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn eat(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.pos += expected.len_utf8();
            true
        } else {
            false
        }
    }

    fn conversion_error(&self, reason: &str) -> SeleniumBaseError {
        SeleniumBaseError::invalid_selector(format!(
            "cannot convert CSS selector '{}' to XPath: {reason}",
            self.source
        ))
    }

    fn skip_whitespace(&mut self) -> bool {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if !ch.is_whitespace() {
                break;
            }
            self.pos += ch.len_utf8();
        }
        self.pos > start
    }

    fn is_ident_char(ch: char) -> bool {
        ch.is_alphanumeric() || ch == '-' || ch == '_' || !ch.is_ascii()
    }

    /// An identifier; borrows directly when unescaped, allocating only on `\`.
    fn ident(&mut self) -> Cow<'a, str> {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if ch == '\\' {
                let mut owned = self.source[start..self.pos].to_owned();
                loop {
                    match self.peek() {
                        Some('\\') => {
                            self.pos += 1;
                            if let Some(escaped) = self.next_char() {
                                owned.push(escaped);
                            }
                        }
                        Some(c) if Self::is_ident_char(c) => {
                            owned.push(c);
                            self.pos += c.len_utf8();
                        }
                        _ => return Cow::Owned(owned),
                    }
                }
            }
            if Self::is_ident_char(ch) {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
        Cow::Borrowed(&self.source[start..self.pos])
    }

    /// A quoted string or a bare identifier or number.
    fn value(&mut self) -> Result<Cow<'a, str>, SeleniumBaseError> {
        match self.peek() {
            Some(quote @ ('"' | '\'')) => {
                self.pos += 1;
                let start = self.pos;
                while let Some(ch) = self.next_char() {
                    if ch == quote {
                        return Ok(Cow::Borrowed(&self.source[start..self.pos - 1]));
                    }
                    if ch == '\\' {
                        let mut owned = self.source[start..self.pos - 1].to_owned();
                        if let Some(escaped) = self.next_char() {
                            owned.push(escaped);
                        }
                        loop {
                            match self.next_char() {
                                Some(c) if c == quote => return Ok(Cow::Owned(owned)),
                                Some('\\') => {
                                    if let Some(escaped) = self.next_char() {
                                        owned.push(escaped);
                                    }
                                }
                                Some(c) => owned.push(c),
                                None => return Err(self.conversion_error("unterminated string")),
                            }
                        }
                    }
                }
                Err(self.conversion_error("unterminated string"))
            }
            _ => {
                let value = self.ident();
                if value.is_empty() {
                    Err(self.conversion_error("expected a value"))
                } else {
                    Ok(value)
                }
            }
        }
    }

    fn expect(&mut self, expected: char) -> Result<(), SeleniumBaseError> {
        self.skip_whitespace();
        if self.eat(expected) {
            Ok(())
        } else {
            Err(self.conversion_error(&format!("expected '{expected}'")))
        }
    }

    /// Writes `[name]`, `[name=value]` and the other attribute predicates directly into `out`.
    fn write_attribute(&mut self, out: &mut String) -> Result<(), SeleniumBaseError> {
        self.skip_whitespace();
        let name = self.ident();
        if name.is_empty() {
            return Err(self.conversion_error("expected an attribute name"));
        }
        self.skip_whitespace();
        let operator: &'static str = match self.next_char() {
            Some(']') => {
                out.push_str("[@");
                out.push_str(&name);
                out.push(']');
                return Ok(());
            }
            Some('=') => "=",
            Some(op @ ('~' | '|' | '^' | '$' | '*')) => {
                if !self.eat('=') {
                    return Err(self.conversion_error("expected '=' in an attribute selector"));
                }
                match op {
                    '~' => "~=",
                    '|' => "|=",
                    '^' => "^=",
                    '$' => "$=",
                    _ => "*=",
                }
            }
            _ => return Err(self.conversion_error("malformed attribute selector")),
        };
        self.skip_whitespace();
        let value = self.value()?;
        self.skip_whitespace();
        self.expect(']')?;
        let name_str = name.as_ref();
        let val_str = value.as_ref();
        let empty_or_blank = val_str.is_empty();
        out.push('[');
        match operator {
            "=" => {
                out.push('@');
                out.push_str(name_str);
                out.push('=');
                write_xpath_string_literal(out, val_str);
            }
            // The value of `~=` is a whole word, so it cannot be empty or hold a space.
            "~=" if empty_or_blank || val_str.contains(char::is_whitespace) => {
                out.push_str("false()");
            }
            "~=" => {
                let _ = write!(
                    out,
                    "contains(concat(' ', normalize-space(@{name_str}), ' '), "
                );
                write_padded_xpath_literal(out, val_str);
                out.push(')');
            }
            "|=" => {
                out.push_str("(@");
                out.push_str(name_str);
                out.push('=');
                write_xpath_string_literal(out, val_str);
                let _ = write!(out, " or starts-with(@{name_str}, ");
                write_dashed_xpath_literal(out, val_str);
                out.push_str("))");
            }
            // These three match nothing when the value is empty.
            "^=" | "$=" | "*=" if empty_or_blank => out.push_str("false()"),
            "^=" => {
                let _ = write!(out, "starts-with(@{name_str}, ");
                write_xpath_string_literal(out, val_str);
                out.push(')');
            }
            "$=" => {
                let _ = write!(
                    out,
                    "substring(@{name_str}, string-length(@{name_str}) - string-length("
                );
                write_xpath_string_literal(out, val_str);
                out.push_str(") + 1) = ");
                write_xpath_string_literal(out, val_str);
            }
            _ => {
                let _ = write!(out, "contains(@{name_str}, ");
                write_xpath_string_literal(out, val_str);
                out.push(')');
            }
        }
        out.push(']');
        Ok(())
    }

    /// Writes `:pseudo` and `:pseudo(argument)` predicates directly into `out`.
    fn write_pseudo(&mut self, out: &mut String, name: &str) -> Result<(), SeleniumBaseError> {
        let pseudo = ascii_lower_cow(self.ident());
        let argument = if self.eat('(') {
            self.skip_whitespace();
            let argument = if matches!(self.peek(), Some('"' | '\'')) {
                self.value()?
            } else {
                let start = self.pos;
                while let Some(ch) = self.peek() {
                    if ch == ')' {
                        break;
                    }
                    self.pos += ch.len_utf8();
                }
                Cow::Borrowed(self.source[start..self.pos].trim())
            };
            self.expect(')')?;
            Some(argument)
        } else {
            None
        };
        let pseudo_str = pseudo.as_ref();
        let write_same_name = |out: &mut String,
                               preceding: bool|
         -> Result<(), SeleniumBaseError> {
            if name == "*" {
                return Err(self.conversion_error(&format!(":{pseudo_str} needs an element name")));
            }
            let axis = if preceding { "preceding" } else { "following" };
            let _ = write!(out, "[not({axis}-sibling::{name})]");
            Ok(())
        };
        let write_position = |out: &mut String,
                              argument: &str,
                              counted: &str|
         -> Result<(), SeleniumBaseError> {
            let trimmed = argument.trim();
            if trimmed.eq_ignore_ascii_case("odd") {
                let _ = write!(out, "[count(preceding-sibling::{counted}) mod 2 = 0]");
                Ok(())
            } else if trimmed.eq_ignore_ascii_case("even") {
                let _ = write!(out, "[count(preceding-sibling::{counted}) mod 2 = 1]");
                Ok(())
            } else {
                match trimmed.parse::<u32>() {
                    Ok(n) if n >= 1 => {
                        let _ = write!(out, "[count(preceding-sibling::{counted}) = {}]", n - 1);
                        Ok(())
                    }
                    _ => Err(self.conversion_error(&format!("unsupported position '{argument}'"))),
                }
            }
        };
        match (pseudo_str, argument.as_deref()) {
            ("first-child", None) => out.push_str("[not(preceding-sibling::*)]"),
            ("last-child", None) => out.push_str("[not(following-sibling::*)]"),
            ("only-child", None) => {
                out.push_str("[not(preceding-sibling::*) and not(following-sibling::*)]");
            }
            ("first-of-type", None) => write_same_name(out, true)?,
            ("last-of-type", None) => write_same_name(out, false)?,
            ("empty", None) => out.push_str("[not(node())]"),
            ("nth-child", Some(n)) => write_position(out, n, "*")?,
            ("nth-of-type", Some(n)) if name != "*" => write_position(out, n, name)?,
            ("contains", Some(text)) => {
                out.push_str("[contains(., ");
                write_xpath_string_literal(out, text);
                out.push_str(")]");
            }
            _ => {
                return Err(
                    self.conversion_error(&format!("unsupported pseudo-class ':{pseudo_str}'"))
                );
            }
        }
        Ok(())
    }

    /// Writes one compound selector (`tag#id.class[attr]:pseudo`) directly into `out`.
    fn write_compound(&mut self, out: &mut String, prefix: &str) -> Result<(), SeleniumBaseError> {
        out.push_str(prefix);
        let (name, named) = if self.eat('*') {
            out.push('*');
            (Cow::Borrowed("*"), true)
        } else {
            let raw_tag = self.ident();
            if raw_tag.is_empty() {
                out.push('*');
                (Cow::Borrowed("*"), false)
            } else {
                let tag = ascii_lower_cow(raw_tag);
                out.push_str(&tag);
                (tag, true)
            }
        };
        let mut has_predicate = false;
        loop {
            match self.peek() {
                Some('#') => {
                    self.pos += 1;
                    let id = self.ident();
                    if id.is_empty() {
                        return Err(self.conversion_error("expected an id after '#'"));
                    }
                    out.push_str("[@id=");
                    write_xpath_string_literal(out, &id);
                    out.push(']');
                    has_predicate = true;
                }
                Some('.') => {
                    self.pos += 1;
                    let class = self.ident();
                    if class.is_empty() {
                        return Err(self.conversion_error("expected a class after '.'"));
                    }
                    out.push_str("[contains(concat(' ', normalize-space(@class), ' '), ");
                    write_padded_xpath_literal(out, &class);
                    out.push_str(")]");
                    has_predicate = true;
                }
                Some('[') => {
                    self.pos += 1;
                    self.write_attribute(out)?;
                    has_predicate = true;
                }
                Some(':') => {
                    self.pos += 1;
                    self.write_pseudo(out, &name)?;
                    has_predicate = true;
                }
                _ => break,
            }
        }
        if !named && !has_predicate {
            return Err(self.conversion_error("expected a selector"));
        }
        Ok(())
    }

    /// Writes one complex selector into `out`, as an XPath path: absolute (`//a`),
    /// or from the context node (`.//a`) when `self.root` is [`XPathRoot::ContextNode`].
    fn write_complex(&mut self, out: &mut String) -> Result<(), SeleniumBaseError> {
        if matches!(self.root, XPathRoot::ContextNode) {
            out.push('.');
        }
        let mut combinator = CssCombinator::Descendant;
        loop {
            self.write_compound(out, combinator.prefix())?;
            let spaced = self.skip_whitespace();
            combinator = match self.peek() {
                None | Some(',') => return Ok(()),
                Some('>') => CssCombinator::Child,
                Some('+') => CssCombinator::NextSibling,
                Some('~') => CssCombinator::LaterSibling,
                Some(_) if spaced => CssCombinator::Descendant,
                Some(c) => return Err(self.conversion_error(&format!("unexpected '{c}'"))),
            };
            if combinator != CssCombinator::Descendant {
                self.next_char();
                self.skip_whitespace();
            }
        }
    }

    /// A comma-separated list of complex selectors.
    fn list(&mut self) -> Result<String, SeleniumBaseError> {
        let mut out = String::with_capacity(self.source.len() * 2 + 16);
        self.skip_whitespace();
        let mut first = true;
        loop {
            if !first {
                out.push_str(" | ");
            }
            first = false;
            self.write_complex(&mut out)?;
            if !self.eat(',') {
                return Ok(out);
            }
            self.skip_whitespace();
        }
    }
}

/// Converts the CSS selector `css` to an XPath expression.
#[cfg(any(feature = "webdriver", test))]
pub(crate) fn css_to_xpath(css: &str) -> Result<String, SeleniumBaseError> {
    convert(css, XPathRoot::Document)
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
    convert(css, XPathRoot::ContextNode)
}

/// The work of [`css_to_xpath`] and [`css_to_relative_xpath`].
fn convert(css: &str, root: XPathRoot) -> Result<String, SeleniumBaseError> {
    if css.trim().is_empty() {
        return Err(SeleniumBaseError::invalid_selector(
            "cannot convert an empty CSS selector to XPath".to_owned(),
        ));
    }
    CssParser::new(css, root).list()
}

#[cfg(test)]
mod tests_css_to_xpath {
    use super::super::*;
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
