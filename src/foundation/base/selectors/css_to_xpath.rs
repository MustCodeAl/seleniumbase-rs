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

/// Where a converted CSS selector's XPath expression begins.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum XPathRoot {
    /// From the root of the document (`//...`).
    #[cfg(any(feature = "webdriver", test))]
    Document,
    /// From the context node (`.//...`), staying inside an element.
    ContextNode,
}

/// Reads one CSS selector list from a string.
struct CssParser<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    root: XPathRoot,

    source: &'a str,
}

impl<'a> CssParser<'a> {
    fn new(source: &'a str, root: XPathRoot) -> Self {
        Self {
            chars: source.chars().peekable(),
            root,
            source,
        }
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
    fn ident(&mut self) -> String {
        let mut ident = String::new();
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
    fn value(&mut self) -> Result<String, SeleniumBaseError> {
        match self.chars.peek().copied() {
            Some(quote @ ('"' | '\'')) => {
                self.chars.next();
                let mut value = String::new();
                loop {
                    match self.chars.next() {
                        Some(ch) if ch == quote => return Ok(value),
                        Some('\\') => value.extend(self.chars.next()),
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
    fn attribute(&mut self) -> Result<String, SeleniumBaseError> {
        self.skip_whitespace();
        let name = self.ident();
        if name.is_empty() {
            return Err(self.conversion_error("expected an attribute name"));
        }
        self.skip_whitespace();
        let operator = match self.chars.next() {
            Some(']') => return Ok(format!("@{name}")),
            Some('=') => "=".to_owned(),
            Some(op @ ('~' | '|' | '^' | '$' | '*')) => {
                if self.chars.next() != Some('=') {
                    return Err(self.conversion_error("expected '=' in an attribute selector"));
                }
                format!("{op}=")
            }
            _ => return Err(self.conversion_error("malformed attribute selector")),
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
                return Err(self.conversion_error(&format!(":{pseudo} needs an element name")));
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
                    _ => Err(self.conversion_error(&format!("unsupported position '{argument}'"))),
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
            _ => return Err(self.conversion_error(&format!("unsupported pseudo-class ':{pseudo}'"))),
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
                        return Err(self.conversion_error("expected an id after '#'"));
                    }
                    predicates.push(format!("@id={}", xpath_literal(&id)));
                }
                Some('.') => {
                    self.chars.next();
                    let class = self.ident();
                    if class.is_empty() {
                        return Err(self.conversion_error("expected a class after '.'"));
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
            return Err(self.conversion_error("expected a selector"));
        }
        Ok(CssStep { name, predicates })
    }

    /// One complex selector, as an XPath path: absolute (`//a`), or from the
    /// context node (`.//a`) when `self.root` is [`XPathRoot::ContextNode`].
    fn complex(&mut self) -> Result<String, SeleniumBaseError> {
        let mut path = match self.root {
            XPathRoot::ContextNode => ".".to_owned(),
            #[cfg(any(feature = "webdriver", test))]
            XPathRoot::Document => String::new(),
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
