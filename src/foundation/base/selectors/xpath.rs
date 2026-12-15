use super::escape::{css_quoted, write_css_quoted};
#[cfg(doc)]
use crate::error::ErrorKind;
use crate::error::SeleniumBaseError;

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
    fn read_quoted_literal(&mut self) -> Option<&'a str> {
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

    /// Appends `@name`, `@name='value'`, `contains(@name, 'value')` or
    /// `starts-with(@name, 'value')` as the equivalent CSS selector into `out`.
    fn write_test(&mut self, out: &mut String) -> Option<()> {
        if self.eat("@") {
            let name = self.name()?;
            let before_space = self.rest;
            self.skip_space();
            if !self.eat("=") {
                self.rest = before_space;
                out.push('[');
                out.push_str(name);
                out.push(']');
                return Some(());
            }
            self.skip_space();
            let value = self.read_quoted_literal()?;
            out.push('[');
            out.push_str(name);
            out.push('=');
            write_css_quoted(out, value, '\'');
            out.push(']');
            return Some(());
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
        let value = self
            .read_quoted_literal()
            .filter(|value| !value.is_empty())?;
        self.skip_space();
        if !self.eat(")") {
            return None;
        }
        out.push('[');
        out.push_str(name);
        out.push_str(operator);
        write_css_quoted(out, value, '\'');
        out.push(']');
        Some(())
    }

    /// Tests joined with `and`, as one run of CSS qualifiers.
    fn and_list(&mut self) -> Option<String> {
        let mut css = String::with_capacity(24);
        self.write_test(&mut css)?;
        loop {
            let before_space = self.rest;
            self.skip_space();
            if !self.eat_operator("and") {
                self.rest = before_space;
                return Some(css);
            }
            self.write_test(&mut css)?;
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
                .read_quoted_literal()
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

/// Zero-allocation iterator over top-level `|` union branches of an XPath expression.
struct XPathUnionBranches<'a> {
    xpath: &'a str,
    offset: usize,
    done: bool,
}

impl<'a> XPathUnionBranches<'a> {
    const fn new(xpath: &'a str) -> Self {
        Self {
            xpath,
            offset: 0,
            done: false,
        }
    }
}

impl<'a> Iterator for XPathUnionBranches<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let start = self.offset;
        let rest = &self.xpath[start..];
        let mut depth = 0_usize;
        let mut quote = None;
        for (rel, c) in rest.char_indices() {
            match (quote, c) {
                (Some(open), _) if c == open => quote = None,
                (Some(_), _) => {}
                (None, '\'' | '"') => quote = Some(c),
                (None, '[' | '(') => depth += 1,
                (None, ']' | ')') => depth = depth.saturating_sub(1),
                (None, '|') if depth == 0 => {
                    let end = start + rel;
                    self.offset = end + '|'.len_utf8();
                    return Some(&self.xpath[start..end]);
                }
                (None, _) => {}
            }
        }
        self.done = true;
        Some(rest)
    }
}

/// The branches of the XPath `xpath`: the pieces a `|` of the whole expression
/// joins, so `.//a | //b` is `.//a ` and ` //b`.
///
/// A `|` inside a string literal (`'x | y'`), a predicate (`a[b | c]`) or a
/// group (`(a | b)`) joins nothing of the expression itself and cuts nothing.
/// The pieces are not trimmed. An expression without such a `|` is one piece.
#[cfg(test)]
pub(crate) fn xpath_union_branches(xpath: &str) -> Vec<&str> {
    XPathUnionBranches::new(xpath).collect()
}

/// How many groups deep [`xpath_root_branch`] looks. A branch inside more groups than this
/// counts as starting at the root: the answer that keeps a search inside its element.
pub(super) const MAX_GROUP_DEPTH: usize = 64;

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
    XPathUnionBranches::new(xpath)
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
        return XPathUnionBranches::new(group)
            .map(str::trim)
            .any(|inner| branch_starts_at_the_root(inner, depth + 1));
    }
    branch.starts_with('/')
        || branch
            .strip_prefix("id")
            .is_some_and(|call| call.trim_start().starts_with('('))
}
