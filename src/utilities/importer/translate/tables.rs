use std::borrow::Cow;
use std::collections::HashMap;

use super::super::ImportDiagnostic;
use super::super::emit::{Line, Needs};
use super::super::parser::{Arg, Expr};

/// How the generated code names the match `exact` (Playwright's own word for it) asks for.
pub(super) fn text_matching(exact: bool) -> &'static str {
    if exact {
        "TextMatching::Exact"
    } else {
        "TextMatching::Contains"
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum ElementReadTarget {
    Single,
    List,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum AssertionPolarity {
    Positive,
    Negated,
}

impl AssertionPolarity {
    pub(super) fn from_negated(negated: bool) -> Self {
        if negated {
            Self::Negated
        } else {
            Self::Positive
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum DefaultMatchMode {
    Contains,
    Exact,
}

/// Which tool's API the statements are written against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::utilities::importer) enum Flavor {
    Playwright,
    Puppeteer,
}

/// The Rust type of a value read from the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::utilities::importer) enum Ty {
    /// Owned UTF-8 string (`String`).
    Str,
    /// `Option<String>` (an attribute).
    OptStr,
    /// Boolean value (`bool`).
    Bool,
    /// `usize` (a count).
    Count,
    /// `serde_json::Value` (what `evaluate` returns).
    Json,
}

/// A literal value from the source.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::utilities::importer) enum Lit {
    Str(String),
    Num(f64),
    Bool(bool),
    Null,
    Regex { pattern: String, flags: String },
}

/// Objects that are not the page: the launcher module, the browser, ...
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::utilities::importer) enum Obj {
    /// `puppeteer`, `chromium`, `playwright` and `sync_playwright()`.
    Launcher,
    Browser,
    Context,
    /// A `puppeteer-extra` plugin.
    Plugin,
    /// Any other module.
    Module,
    Console,
    Promise,
    /// Node's `assert`.
    Assert,
    /// Playwright's `test`.
    Test,
    /// `expect` used as an object (`expect.soft`).
    Expect,
    /// Python's `re`.
    Re,
    /// Python's `time`.
    Time,
    /// Python's `asyncio`.
    Asyncio,
}

/// What a name stands for.
#[derive(Clone, Debug)]
pub(in crate::utilities::importer) enum Var {
    Page,
    Object(Obj),
    Locator {
        rust: String,
        list: bool,
    },
    Value {
        rust: String,
        ty: Ty,
    },
    Const(Lit),
    /// Declared without a value yet (`let page;`).
    Declared,
}

/// What an expression evaluates to.
#[derive(Clone, Debug)]
pub(super) enum Ev {
    Page,
    Object(Obj),
    /// A locator, as Rust code.
    Locator(String),
    /// The elements `$$` found, as a locator.
    List(String),
    Keyboard,
    Mouse,
    /// A value read from the page: Rust code that yields it, and its type.
    Value(String, Ty),
    Lit(Lit),
    /// Something done: the lines that do it.
    Lines(Vec<Line>),
    /// A wait, then the locator waited for.
    Waited(Vec<Line>, String),
    Expect(Expectation),
    /// Something dropped on purpose (closing the browser, timeouts).
    Nothing,
}

#[derive(Clone, Debug)]
pub(super) struct Expectation {
    pub(super) subject: Subject,
    pub(super) negate: bool,
}

#[derive(Clone, Debug)]
pub(super) enum Subject {
    Page,
    Locator(String),
    List(String),
    Value(String, Ty),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Matcher {
    Eq,
    Contains,
    Match,
    Truthy,
    Null,
    Gt,
    Lt,
    Ge,
    Le,
    Len,
}

pub(super) type TResult<T> = Result<T, String>;

/// Converts the call arguments into positional and keyword arguments.
#[derive(Clone)]
pub(super) struct Args<'e> {
    pub(super) pos: Vec<&'e Expr>,
    pub(super) kw: Vec<(Cow<'e, str>, &'e Expr)>,
}

impl<'e> Args<'e> {
    pub(super) fn new(args: &'e [Arg]) -> TResult<Self> {
        let mut out = Self {
            pos: Vec::with_capacity(args.len()),
            kw: Vec::new(),
        };
        for arg in args {
            match arg {
                Arg::Pos(expr) => out.pos.push(expr),
                Arg::Kw(name, expr) => out.kw.push((camel(name), expr)),
                Arg::Spread => return Err("a spread argument is not converted".to_owned()),
            }
        }
        Ok(out)
    }

    pub(super) fn get(&self, index: usize) -> Option<&'e Expr> {
        self.pos.get(index).copied()
    }

    pub(super) fn need(&self, index: usize, what: &str) -> TResult<&'e Expr> {
        self.get(index)
            .ok_or_else(|| format!("{what} is missing, which is not converted"))
    }

    /// The arguments after the first `count` positional ones.
    pub(super) fn skip(&self, count: usize) -> Self {
        Self {
            pos: self.pos.iter().skip(count).copied().collect(),
            kw: self.kw.clone(),
        }
    }

    /// The options: the keyword arguments and the object literal at
    /// position `at`, if there is one. More positional arguments are refused.
    pub(super) fn options(&self, at: usize) -> TResult<Vec<(Cow<'e, str>, &'e Expr)>> {
        let mut options = self.kw.clone();
        if let Some(expr) = self.pos.get(at) {
            match expr {
                Expr::Object(entries) => {
                    options.reserve(entries.len());
                    for (key, value) in entries {
                        if key == "..." {
                            return Err("computed or spread options are not converted".to_owned());
                        }
                        options.push((Cow::Borrowed(key.as_str()), value));
                    }
                }
                Expr::Undefined | Expr::Null => {}
                _ => {
                    return Err(
                        "options that are not an object literal are not converted".to_owned()
                    );
                }
            }
        }
        if self.pos.len() > at + 1 {
            return Err("more arguments than the importer reads".to_owned());
        }
        Ok(options)
    }
}

pub(super) fn option<'e>(options: &[(Cow<'e, str>, &'e Expr)], key: &str) -> Option<&'e Expr> {
    options
        .iter()
        .find(|(k, _)| k.as_ref() == key)
        .map(|(_, v)| *v)
}

pub(super) fn check_options(
    method: &str,
    options: &[(Cow<'_, str>, &Expr)],
    allowed: &[&str],
) -> TResult<()> {
    match options
        .iter()
        .find(|(key, _)| !allowed.contains(&key.as_ref()))
    {
        Some((key, _)) => Err(format!(
            "the `{key}` option of `{method}()` is not converted"
        )),
        None => Ok(()),
    }
}

/// A Python name in camel case: `get_by_role` is `getByRole`, and keyword
/// arguments such as `has_text` become `hasText`.
pub(super) fn camel(name: &str) -> Cow<'_, str> {
    if !name.contains('_') || name.starts_with('_') {
        return Cow::Borrowed(name);
    }
    let mut out = String::with_capacity(name.len());
    let mut upper = false;
    for ch in name.chars() {
        if ch == '_' {
            upper = true;
        } else if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    Cow::Owned(out)
}

fn strip_await(expr: &Expr) -> &Expr {
    match expr {
        Expr::Await(inner) => strip_await(inner),
        other => other,
    }
}

/// The module a `require('...')` or `import('...')` loads.
pub(super) fn required_module(expr: &Expr) -> Option<&str> {
    match strip_await(expr) {
        Expr::Call { callee, args } => match (callee.as_ref(), args.as_slice()) {
            (Expr::Ident(name), [Arg::Pos(Expr::Str(module))])
                if name == "require" || name == "import" =>
            {
                Some(module.as_str())
            }
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn module_object(module: &str) -> Obj {
    match module {
        "puppeteer"
        | "puppeteer-core"
        | "puppeteer-extra"
        | "playwright"
        | "playwright-core"
        | "playwright-chromium"
        | "@playwright/test" => Obj::Launcher,
        "assert" | "node:assert" | "assert/strict" | "node:assert/strict" => Obj::Assert,
        pkg if pkg.starts_with("puppeteer-extra-plugin") => Obj::Plugin,
        _ => Obj::Module,
    }
}

/// The method name of a call on `page` (`page.waitForNavigation()`).
pub(super) fn page_call_name(expr: &Expr) -> Option<Cow<'_, str>> {
    match strip_await(expr) {
        Expr::Call { callee, .. } => match callee.as_ref() {
            Expr::Member { property, .. } => Some(camel(property)),
            _ => None,
        },
        _ => None,
    }
}

/// Parsed keyboard action: either a special key press or literal text to type.
pub(super) enum KeyPress {
    Named(&'static str),
    Text(String),
}

pub(super) fn key_press(key: &str) -> TResult<KeyPress> {
    let named = match key {
        "Enter" => "Enter",
        "Tab" => "Tab",
        "Escape" => "Escape",
        "Backspace" => "Backspace",
        "Delete" => "Delete",
        "ArrowUp" => "ArrowUp",
        "ArrowDown" => "ArrowDown",
        "ArrowLeft" => "ArrowLeft",
        "ArrowRight" => "ArrowRight",
        "Home" => "Home",
        "End" => "End",
        "PageUp" => "PageUp",
        "PageDown" => "PageDown",
        "Space" => return Ok(KeyPress::Text(" ".to_owned())),
        single if single.chars().count() == 1 => return Ok(KeyPress::Text(single.to_owned())),
        combo if combo.contains('+') => {
            return Err(format!("the key combination {combo:?} is not converted"));
        }
        other => return Err(format!("the key {other:?} is not converted")),
    };
    Ok(KeyPress::Named(named))
}

/// A regular expression that is plain text, as that text and whether it is
/// anchored at both ends (`^...$`, an exact match) or not (a contains check).
pub(super) fn regex_text(pattern: &str, flags: &str) -> TResult<(String, bool)> {
    if flags.contains('i') {
        return Err("a case-insensitive regular expression is not converted".to_owned());
    }
    let mut body = pattern;
    let mut start = false;
    let mut end = false;
    if let Some(rest) = body.strip_prefix('^') {
        start = true;
        body = rest;
    }
    if body.ends_with('$') && !body.ends_with("\\$") {
        end = true;
        body = &body[..body.len() - 1];
    }
    if let Some(rest) = body.strip_prefix(".*") {
        start = false;
        body = rest;
    }
    if let Some(rest) = body.strip_suffix(".*")
        && !rest.ends_with('\\')
    {
        end = false;
        body = rest;
    }
    let mut text = String::new();
    let mut chars = body.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some(next) if !next.is_ascii_alphanumeric() => text.push(next),
                _ => {
                    return Err(format!(
                        "the regular expression /{pattern}/ is not plain text"
                    ));
                }
            },
            '.' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '^' | '$' => {
                return Err(format!(
                    "the regular expression /{pattern}/ is not plain text"
                ));
            }
            literal => text.push(literal),
        }
    }
    if text.is_empty() {
        return Err(format!(
            "the regular expression /{pattern}/ matches anything"
        ));
    }
    Ok((text, start && end))
}

/// The translator of one file. It is reset for every test.
pub(crate) struct Translator<'s> {
    pub(super) flavor: Flavor,
    pub(super) python: bool,
    pub(super) source: &'s str,
    pub(super) needs: Needs,
    pub(super) diagnostics: Vec<ImportDiagnostic>,
    pub(super) scope: HashMap<String, Var>,
    pub(super) lines: Vec<Line>,
    pub(super) page_bound: bool,
    /// The statement being translated: line, start and end.
    pub(super) current: (usize, usize, usize),
}

pub(super) const VALUE_MATCHERS: &[(&str, Matcher, bool)] = &[
    ("toBe", Matcher::Eq, false),
    ("toEqual", Matcher::Eq, false),
    ("toStrictEqual", Matcher::Eq, false),
    ("equal", Matcher::Eq, false),
    ("equals", Matcher::Eq, false),
    ("eq", Matcher::Eq, false),
    ("eql", Matcher::Eq, false),
    ("eqls", Matcher::Eq, false),
    ("toContain", Matcher::Contains, false),
    ("include", Matcher::Contains, false),
    ("includes", Matcher::Contains, false),
    ("contain", Matcher::Contains, false),
    ("contains", Matcher::Contains, false),
    ("toMatch", Matcher::Match, false),
    ("match", Matcher::Match, false),
    ("matches", Matcher::Match, false),
    ("toBeTruthy", Matcher::Truthy, false),
    ("toBeFalsy", Matcher::Truthy, true),
    ("toBeNull", Matcher::Null, false),
    ("toBeUndefined", Matcher::Null, false),
    ("toBeDefined", Matcher::Null, true),
    ("toBeGreaterThan", Matcher::Gt, false),
    ("above", Matcher::Gt, false),
    ("gt", Matcher::Gt, false),
    ("greaterThan", Matcher::Gt, false),
    ("toBeLessThan", Matcher::Lt, false),
    ("below", Matcher::Lt, false),
    ("lt", Matcher::Lt, false),
    ("lessThan", Matcher::Lt, false),
    ("toBeGreaterThanOrEqual", Matcher::Ge, false),
    ("least", Matcher::Ge, false),
    ("gte", Matcher::Ge, false),
    ("toBeLessThanOrEqual", Matcher::Le, false),
    ("most", Matcher::Le, false),
    ("lte", Matcher::Le, false),
    ("toHaveLength", Matcher::Len, false),
    ("lengthOf", Matcher::Len, false),
];

pub(super) const NODE_ASSERT_MATCHERS: &[(&str, Matcher, bool)] = &[
    ("ok", Matcher::Truthy, false),
    ("equal", Matcher::Eq, false),
    ("strictEqual", Matcher::Eq, false),
    ("deepEqual", Matcher::Eq, false),
    ("deepStrictEqual", Matcher::Eq, false),
    ("notEqual", Matcher::Eq, true),
    ("notStrictEqual", Matcher::Eq, true),
    ("notDeepEqual", Matcher::Eq, true),
    ("notDeepStrictEqual", Matcher::Eq, true),
    ("match", Matcher::Match, false),
    ("doesNotMatch", Matcher::Match, true),
];

pub(super) const NULL_CHECKS: &[(Ty, &str)] = &[(Ty::OptStr, "is_none"), (Ty::Json, "is_null")];

pub(super) const ORDER_OPS: &[(Matcher, &str)] = &[
    (Matcher::Gt, ">"),
    (Matcher::Lt, "<"),
    (Matcher::Ge, ">="),
    (Matcher::Le, "<="),
];

pub(super) const PAGE_TEXT_MATCHERS: &[(&str, &str, &str)] = &[
    ("toHaveTitle", "to_have_title", "to_contain_title"),
    ("toHaveURL", "to_have_url", "to_contain_url"),
    ("toHaveUrl", "to_have_url", "to_contain_url"),
];

#[derive(Clone, Copy)]
pub(super) enum JestPageAction {
    MatchElement,
    Click,
    Fill,
    Select,
    UploadFile,
}

pub(super) type JestPageSpec = (&'static str, usize, bool, JestPageAction);

pub(super) const JEST_PAGE_MATCHERS: &[JestPageSpec] = &[
    ("toMatchElement", 1, true, JestPageAction::MatchElement),
    ("toClick", 1, false, JestPageAction::Click),
    ("toFill", 2, false, JestPageAction::Fill),
    ("toSelect", 2, false, JestPageAction::Select),
    ("toUploadFile", 2, false, JestPageAction::UploadFile),
];

pub(super) const BODY_TEXT_MATCHERS: &[&str] = &["toMatchTextContent", "toMatch"];

pub(super) const LOCATOR_STATE_MATCHERS: &[(&str, &str, &str)] = &[
    ("toBeVisible", "visible", "to_be_visible"),
    ("toBeHidden", "hidden", "to_be_hidden"),
    ("toBeAttached", "attached", "to_exist"),
    ("toBeChecked", "checked", "to_be_checked"),
];

pub(super) fn lookup_matcher(
    table: &[(&str, Matcher, bool)],
    name: &str,
) -> Option<(Matcher, bool)> {
    table
        .iter()
        .find_map(|&(key, matcher, negate)| (key == name).then_some((matcher, negate)))
}

pub(super) fn not_converted() -> String {
    "comparing these values is not converted".to_owned()
}

pub(super) fn not_modifier(negate: bool) -> &'static str {
    if negate { ".not()" } else { "" }
}

pub(super) fn assert_truthy_line(subject: &str, ty: Ty, negate: bool) -> TResult<String> {
    let condition = match ty {
        Ty::Bool => subject.to_owned(),
        Ty::Str => format!("!{subject}.is_empty()"),
        Ty::OptStr => format!("{subject}.is_some()"),
        Ty::Count => format!("{subject} > 0"),
        Ty::Json => return Err(not_converted()),
    };
    Ok(assert_line(&condition, negate))
}

pub(super) fn assert_null_line(subject: &str, ty: Ty, negate: bool) -> TResult<String> {
    let method = NULL_CHECKS
        .iter()
        .find_map(|&(kind, method)| (kind == ty).then_some(method))
        .ok_or_else(not_converted)?;
    Ok(assert_line(&format!("{subject}.{method}()"), negate))
}

pub(super) fn code(line: String) -> Ev {
    Ev::Lines(vec![Line::Code(line)])
}

pub(super) fn code_line(line: String) -> Ev {
    code(line)
}

/// `assert!(condition)`, or `assert!(!(condition))` when `negate`.
pub(super) fn assert_line(condition: &str, negate: bool) -> String {
    if negate {
        format!("assert!(!({condition}));")
    } else {
        format!("assert!({condition});")
    }
}

/// `assert_eq!` or, when `negate`, `assert_ne!`.
pub(super) fn eq_line(actual: &str, expected: &str, negate: bool) -> String {
    let check = if negate { "assert_ne" } else { "assert_eq" };
    format!("{check}!({actual}, {expected});")
}

/// Renames `let x = ...;` to `let _x = ...;` when nothing after it uses `x`.
pub(super) fn mark_unused(lines: &mut [Line]) {
    for index in 0..lines.len() {
        let Line::Code(code) = &lines[index] else {
            continue;
        };
        let Some(rest) = code.strip_prefix("let ") else {
            continue;
        };
        let Some((name, _)) = rest.split_once(" = ") else {
            continue;
        };
        if name == "page" || name.starts_with('_') {
            continue;
        }
        let name = name.to_owned();
        let used = lines[index + 1..].iter().any(|line| match line {
            Line::Code(later) => super::super::emit::mentions(later, &name),
            _ => false,
        });
        if !used && let Line::Code(code) = &mut lines[index] {
            *code = format!("let _{}", &code["let ".len()..]);
        }
    }
}
