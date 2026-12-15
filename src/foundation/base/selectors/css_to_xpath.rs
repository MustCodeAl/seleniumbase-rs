use std::alloc::Allocator;

use super::escape::write_xpath_string_literal;
#[cfg(test)]
use super::escape::xpath_string_literal as xpath_literal;
use crate::common::arena::{ArenaText, ScratchArena};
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

/// One compound selector (`tag#id.class[attr]:pseudo`) as an XPath step backed by an arena.
struct CssStep<A: Allocator> {
    /// Element name, or `*`.
    name: ArenaText<A>,
    /// XPath predicates the element must satisfy.
    predicates: Vec<ArenaText<A>, A>,
}

impl<A: Allocator> CssStep<A> {
    fn write_to(&self, out: &mut String, prefix: &str) {
        out.push_str(prefix);
        out.push_str(self.name.as_str());
        for predicate in &self.predicates {
            out.push('[');
            out.push_str(predicate.as_str());
            out.push(']');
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

/// Reads one CSS selector list from a string using an arena for intermediate predicates.
struct CssParser<'a, A: Allocator + Copy> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    root: XPathRoot,
    source: &'a str,
    alloc: A,
}

impl<'a, A: Allocator + Copy> CssParser<'a, A> {
    fn new(source: &'a str, root: XPathRoot, alloc: A) -> Self {
        Self {
            chars: source.chars().peekable(),
            root,
            source,
            alloc,
        }
    }

    fn text_from(&self, text: &str) -> ArenaText<A> {
        let mut buf = ArenaText::with_capacity_in(text.len(), self.alloc);
        buf.push_str(text);
        buf
    }

    fn conversion_error(&self, reason: &str) -> SeleniumBaseError {
        SeleniumBaseError::invalid_selector(format!(
            "cannot convert CSS selector '{}' to XPath: {reason}",
            self.source
        ))
    }

    fn skip_whitespace(&mut self) -> bool {
        let mut skipped = false;
        while self.chars.next_if(|ch| ch.is_whitespace()).is_some() {
            skipped = true;
        }
        skipped
    }

    fn is_ident_char(ch: char) -> bool {
        ch.is_alphanumeric() || ch == '-' || ch == '_' || !ch.is_ascii()
    }

    /// An identifier; a backslash makes the next character literal.
    fn ident(&mut self) -> ArenaText<A> {
        let mut ident = ArenaText::new_in(self.alloc);
        loop {
            match self.chars.peek() {
                Some('\\') => {
                    self.chars.next();
                    if let Some(ch) = self.chars.next() {
                        ident.push(ch);
                    }
                }
                Some(&ch) if Self::is_ident_char(ch) => {
                    ident.push(ch);
                    self.chars.next();
                }
                _ => return ident,
            }
        }
    }

    /// A quoted string or a bare identifier or number.
    fn value(&mut self) -> Result<ArenaText<A>, SeleniumBaseError> {
        match self.chars.peek().copied() {
            Some(quote @ ('"' | '\'')) => {
                self.chars.next();
                let mut value = ArenaText::new_in(self.alloc);
                loop {
                    match self.chars.next() {
                        Some(ch) if ch == quote => return Ok(value),
                        Some('\\') => {
                            if let Some(escaped) = self.chars.next() {
                                value.push(escaped);
                            }
                        }
                        Some(ch) => value.push(ch),
                        None => return Err(self.conversion_error("unterminated string")),
                    }
                }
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
        match self.chars.next() {
            Some(ch) if ch == expected => Ok(()),
            _ => Err(self.conversion_error(&format!("expected '{expected}'"))),
        }
    }

    /// `[name]`, `[name=value]` and the other attribute forms.
    fn attribute(&mut self) -> Result<ArenaText<A>, SeleniumBaseError> {
        use std::fmt::Write as _;
        self.skip_whitespace();
        let name = self.ident();
        if name.is_empty() {
            return Err(self.conversion_error("expected an attribute name"));
        }
        self.skip_whitespace();
        let operator: &'static str = match self.chars.next() {
            Some(']') => {
                let mut pred = ArenaText::with_capacity_in(name.len() + 1, self.alloc);
                pred.push('@');
                pred.push_str(name.as_str());
                return Ok(pred);
            }
            Some('=') => "=",
            Some(op @ ('~' | '|' | '^' | '$' | '*')) => {
                if self.chars.next() != Some('=') {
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
        let name_str = name.as_str();
        let val_str = value.as_str();
        let empty_or_blank = val_str.is_empty();
        let mut pred = ArenaText::with_capacity_in(name_str.len() + val_str.len() + 48, self.alloc);
        match operator {
            "=" => {
                pred.push('@');
                pred.push_str(name_str);
                pred.push('=');
                write_xpath_string_literal(&mut pred, val_str);
            }
            // The value of `~=` is a whole word, so it cannot be empty or hold a space.
            "~=" if empty_or_blank || val_str.contains(char::is_whitespace) => {
                pred.push_str("false()");
            }
            "~=" => {
                let mut padded = ArenaText::with_capacity_in(val_str.len() + 2, self.alloc);
                padded.push(' ');
                padded.push_str(val_str);
                padded.push(' ');
                let _ = write!(
                    pred,
                    "contains(concat(' ', normalize-space(@{name_str}), ' '), "
                );
                write_xpath_string_literal(&mut pred, padded.as_str());
                pred.push(')');
            }
            "|=" => {
                let mut dashed = ArenaText::with_capacity_in(val_str.len() + 1, self.alloc);
                dashed.push_str(val_str);
                dashed.push('-');
                pred.push_str("(@");
                pred.push_str(name_str);
                pred.push('=');
                write_xpath_string_literal(&mut pred, val_str);
                let _ = write!(pred, " or starts-with(@{name_str}, ");
                write_xpath_string_literal(&mut pred, dashed.as_str());
                pred.push_str("))");
            }
            // These three match nothing when the value is empty.
            "^=" | "$=" | "*=" if empty_or_blank => pred.push_str("false()"),
            "^=" => {
                let _ = write!(pred, "starts-with(@{name_str}, ");
                write_xpath_string_literal(&mut pred, val_str);
                pred.push(')');
            }
            "$=" => {
                let mut lit = ArenaText::with_capacity_in(val_str.len() + 2, self.alloc);
                write_xpath_string_literal(&mut lit, val_str);
                let lit_str = lit.as_str();
                let _ = write!(
                    pred,
                    "substring(@{name_str}, string-length(@{name_str}) - string-length({lit_str}) + 1) = {lit_str}"
                );
            }
            _ => {
                let _ = write!(pred, "contains(@{name_str}, ");
                write_xpath_string_literal(&mut pred, val_str);
                pred.push(')');
            }
        }
        Ok(pred)
    }

    /// `:pseudo` and `:pseudo(argument)`.
    fn pseudo(&mut self, name: &str) -> Result<ArenaText<A>, SeleniumBaseError> {
        use std::fmt::Write as _;
        let raw_pseudo = self.ident();
        let mut pseudo = ArenaText::with_capacity_in(raw_pseudo.len(), self.alloc);
        for ch in raw_pseudo.as_str().chars() {
            pseudo.push(ch.to_ascii_lowercase());
        }
        let argument = if self.chars.next_if_eq(&'(').is_some() {
            self.skip_whitespace();
            let argument = if matches!(self.chars.peek(), Some('"' | '\'')) {
                self.value()?
            } else {
                let mut raw = ArenaText::new_in(self.alloc);
                while let Some(c) = self.chars.next_if(|c| *c != ')') {
                    raw.push(c);
                }
                self.text_from(raw.as_str().trim())
            };
            self.expect(')')?;
            Some(argument)
        } else {
            None
        };
        let pseudo_str = pseudo.as_str();
        let same_name = |preceding: bool| -> Result<ArenaText<A>, SeleniumBaseError> {
            if name == "*" {
                return Err(self.conversion_error(&format!(":{pseudo_str} needs an element name")));
            }
            let axis = if preceding { "preceding" } else { "following" };
            let mut pred = ArenaText::with_capacity_in(name.len() + 24, self.alloc);
            let _ = write!(pred, "not({axis}-sibling::{name})");
            Ok(pred)
        };
        let position = |argument: &str, counted: &str| -> Result<ArenaText<A>, SeleniumBaseError> {
            let trimmed = argument.trim();
            let mut pred = ArenaText::with_capacity_in(counted.len() + 40, self.alloc);
            if trimmed.eq_ignore_ascii_case("odd") {
                let _ = write!(pred, "count(preceding-sibling::{counted}) mod 2 = 0");
                Ok(pred)
            } else if trimmed.eq_ignore_ascii_case("even") {
                let _ = write!(pred, "count(preceding-sibling::{counted}) mod 2 = 1");
                Ok(pred)
            } else {
                match trimmed.parse::<u32>() {
                    Ok(n) if n >= 1 => {
                        let _ = write!(pred, "count(preceding-sibling::{counted}) = {}", n - 1);
                        Ok(pred)
                    }
                    _ => Err(self.conversion_error(&format!("unsupported position '{argument}'"))),
                }
            }
        };
        let predicate = match (pseudo_str, argument.as_ref().map(ArenaText::as_str)) {
            ("first-child", None) => self.text_from("not(preceding-sibling::*)"),
            ("last-child", None) => self.text_from("not(following-sibling::*)"),
            ("only-child", None) => {
                self.text_from("not(preceding-sibling::*) and not(following-sibling::*)")
            }
            ("first-of-type", None) => same_name(true)?,
            ("last-of-type", None) => same_name(false)?,
            ("empty", None) => self.text_from("not(node())"),
            ("nth-child", Some(n)) => position(n, "*")?,
            ("nth-of-type", Some(n)) if name != "*" => position(n, name)?,
            ("contains", Some(text)) => {
                let mut pred = ArenaText::with_capacity_in(text.len() + 16, self.alloc);
                pred.push_str("contains(., ");
                write_xpath_string_literal(&mut pred, text);
                pred.push(')');
                pred
            }
            _ => {
                return Err(
                    self.conversion_error(&format!("unsupported pseudo-class ':{pseudo_str}'"))
                );
            }
        };
        Ok(predicate)
    }

    /// One compound selector.
    fn compound(&mut self) -> Result<CssStep<A>, SeleniumBaseError> {
        let (name, named) = if self.chars.next_if_eq(&'*').is_some() {
            (self.text_from("*"), true)
        } else {
            let raw_tag = self.ident();
            if raw_tag.is_empty() {
                (self.text_from("*"), false)
            } else {
                let mut tag = ArenaText::with_capacity_in(raw_tag.len(), self.alloc);
                for ch in raw_tag.as_str().chars() {
                    tag.push(ch.to_ascii_lowercase());
                }
                (tag, true)
            }
        };
        let mut predicates = Vec::new_in(self.alloc);
        loop {
            match self.chars.peek().copied() {
                Some('#') => {
                    self.chars.next();
                    let id = self.ident();
                    if id.is_empty() {
                        return Err(self.conversion_error("expected an id after '#'"));
                    }
                    let mut pred = ArenaText::with_capacity_in(id.len() + 8, self.alloc);
                    pred.push_str("@id=");
                    write_xpath_string_literal(&mut pred, id.as_str());
                    predicates.push(pred);
                }
                Some('.') => {
                    self.chars.next();
                    let class = self.ident();
                    if class.is_empty() {
                        return Err(self.conversion_error("expected a class after '.'"));
                    }
                    let mut padded = ArenaText::with_capacity_in(class.len() + 2, self.alloc);
                    padded.push(' ');
                    padded.push_str(class.as_str());
                    padded.push(' ');
                    let mut pred = ArenaText::with_capacity_in(class.len() + 64, self.alloc);
                    pred.push_str("contains(concat(' ', normalize-space(@class), ' '), ");
                    write_xpath_string_literal(&mut pred, padded.as_str());
                    pred.push(')');
                    predicates.push(pred);
                }
                Some('[') => {
                    self.chars.next();
                    predicates.push(self.attribute()?);
                }
                Some(':') => {
                    self.chars.next();
                    predicates.push(self.pseudo(name.as_str())?);
                }
                _ => break,
            }
        }
        if !named && predicates.is_empty() {
            return Err(self.conversion_error("expected a selector"));
        }
        Ok(CssStep { name, predicates })
    }

    /// Writes one complex selector into `out`, as an XPath path: absolute (`//a`),
    /// or from the context node (`.//a`) when `self.root` is [`XPathRoot::ContextNode`].
    fn write_complex(&mut self, out: &mut String) -> Result<(), SeleniumBaseError> {
        if matches!(self.root, XPathRoot::ContextNode) {
            out.push('.');
        }
        let mut combinator = CssCombinator::Descendant;
        loop {
            let step = self.compound()?;
            match combinator {
                CssCombinator::Descendant => step.write_to(out, "//"),
                CssCombinator::Child => step.write_to(out, "/"),
                CssCombinator::NextSibling => step.write_to(out, "/following-sibling::*[1]/self::"),
                CssCombinator::LaterSibling => step.write_to(out, "/following-sibling::"),
            }
            let spaced = self.skip_whitespace();
            combinator = match self.chars.peek().copied() {
                None | Some(',') => return Ok(()),
                Some('>') => CssCombinator::Child,
                Some('+') => CssCombinator::NextSibling,
                Some('~') => CssCombinator::LaterSibling,
                Some(_) if spaced => CssCombinator::Descendant,
                Some(c) => return Err(self.conversion_error(&format!("unexpected '{c}'"))),
            };
            if combinator != CssCombinator::Descendant {
                self.chars.next();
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
            if self.chars.next_if_eq(&',').is_none() {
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
    let scratch = ScratchArena::<2048>::new();
    CssParser::new(css, root, scratch.allocator()).list()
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
