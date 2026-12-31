//! The translator's state: what it has written, the names in scope and the
//! diagnostics. The translation itself is in `expr`, `stmt` and `cdp`.

use std::alloc::Allocator;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use super::ast::{Arg, Expr};
use super::table::{Fill, P};
use crate::common::arena::ScratchArena;
use crate::utilities::importer::lexer::Comment;
use crate::utilities::importer::script_import_options::{ImportDiagnostic, ImportSeverity};

/// A call written in Rust.
pub(super) struct Rendered {
    /// The Rust expression, without a closing `;`.
    pub(super) code: String,
    /// What it gives back.
    pub(super) ty: Ty,
    /// It awaits, so it cannot sit inside the arguments of another call.
    pub(super) awaits: bool,
}

impl Rendered {
    /// A call that is not async.
    pub(super) fn plain(code: impl Into<String>, ty: Ty) -> Self {
        Self {
            code: code.into(),
            ty,
            awaits: false,
        }
    }

    /// A call that awaits.
    pub(super) fn awaiting(code: impl Into<String>, ty: Ty) -> Self {
        Self {
            code: code.into(),
            ty,
            awaits: true,
        }
    }
}

/// The arguments of a call matched with the Python parameters.
pub(super) struct Bound<'e, 'src, A: Allocator, BA: Allocator = std::alloc::Global> {
    /// One slot per parameter.
    pub(super) slots: Vec<Option<&'e Expr<'src, A>>, BA>,
    /// The positional arguments taken by a `*args` parameter.
    pub(super) rest: Vec<&'e Expr<'src, A>, BA>,
}

/// Matches the arguments of a call with Python's parameters inside `alloc`.
pub(super) fn bind_in<'e, 'src, A: Allocator, BA: Allocator + Copy>(
    params: &[P],
    args: &'e [Arg<'src, A>],
    alloc: BA,
) -> TResult<Bound<'e, 'src, A, BA>> {
    let mut slots = Vec::with_capacity_in(params.len(), alloc);
    slots.resize(params.len(), None);
    let mut rest = Vec::new_in(alloc);
    let mut next = 0;
    let rest_index = params.iter().position(|param| param.fill == Fill::Rest);
    for arg in args {
        match arg {
            Arg::Spread(text) => {
                return Err(Skip::error(format!(
                    "`{}` is not supported: write the arguments out",
                    one_line(text)
                )));
            }
            Arg::Pos(value) => {
                if rest_index.is_some_and(|index| next >= index) {
                    rest.push(value);
                    continue;
                }
                if next >= params.len() {
                    return Err(Skip::error("too many arguments"));
                }
                slots[next] = Some(value);
                next += 1;
            }
            Arg::Kw(name, value) => {
                let index = params
                    .iter()
                    .position(|param| param.name == *name)
                    .ok_or_else(|| {
                        Skip::error(format!("the argument '{name}' is not supported"))
                    })?;
                if slots[index].is_some() || Some(index) == rest_index {
                    return Err(Skip::error(format!("'{name}' is given twice")));
                }
                slots[index] = Some(value);
            }
        }
    }
    Ok(Bound { slots, rest })
}

/// The operand of a comparison that `assert_equal` takes.
pub(super) fn compare_operand(value: &Val) -> TResult<String> {
    match value.ty {
        Ty::Str => Ok(value.code.clone()),
        Ty::String => Ok(format!("{}.as_str()", value.operand())),
        Ty::Int | Ty::Float | Ty::Bool => Ok(value.code.clone()),
        Ty::List(_) => Ok(format!("&{}", value.operand())),
        _ => Err(Skip::warn(
            "these values cannot be compared by assert_equal",
        )),
    }
}

/// What the translator knows about the Rust type of a value.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Ty {
    /// A borrowed string (`&str`, or a `&String` that derefs to one).
    Str,
    /// An owned `String`.
    String,
    /// A whole number.
    Int,
    /// IEEE-754 floating-point type (`f64`).
    Float,
    /// Boolean type (`bool`).
    Bool,
    /// A `Vec` of the element type (as it is when iterated by reference).
    List(Box<Ty>),
    /// A fixed-arity tuple of typed elements.
    Tuple(Vec<Ty>),
    /// A pure CDP `Locator`.
    Locator,
    /// The alert `switch_to_alert` returns.
    Alert,
    /// Nothing.
    Unit,
    /// Not known.
    Unknown,
}

impl Ty {
    /// A string, owned or borrowed.
    pub(super) fn is_text(&self) -> bool {
        matches!(self, Self::Str | Self::String)
    }

    /// Whether this expression has a numeric type (`Int` or `Float`).
    pub(super) fn is_number(&self) -> bool {
        matches!(self, Self::Int | Self::Float)
    }
}

/// A translated expression.
#[derive(Clone, Debug)]
pub(super) struct Val {
    /// The Rust code.
    pub(super) code: String,
    /// Inferred Rust type of the translated expression.
    pub(super) ty: Ty,
    /// It needs brackets when it is an operand.
    pub(super) compound: bool,
}

impl Val {
    /// A value that is one term.
    pub(super) fn new(code: impl Into<String>, ty: Ty) -> Self {
        Self {
            code: code.into(),
            ty,
            compound: false,
        }
    }

    /// A value written with an operator.
    pub(super) fn compound(code: impl Into<String>, ty: Ty) -> Self {
        Self {
            code: code.into(),
            ty,
            compound: true,
        }
    }

    /// The code, in brackets when it is compound.
    pub(super) fn operand(&self) -> String {
        if self.compound {
            format!("({})", self.code)
        } else {
            self.code.clone()
        }
    }
}

/// Why a statement or expression was not translated.
#[derive(Clone, Debug)]
pub(super) struct Skip {
    /// An error (the call cannot be written as it is) or a warning (the
    /// converter does not read it).
    pub(super) error: bool,
    /// What is wrong.
    pub(super) message: String,
}

impl Skip {
    /// The converter does not read this.
    pub(super) fn warn(message: impl Into<String>) -> Self {
        Self {
            error: false,
            message: message.into(),
        }
    }

    /// This cannot be written in Rust as it is.
    pub(super) fn error(message: impl Into<String>) -> Self {
        Self {
            error: true,
            message: message.into(),
        }
    }
}

/// A result that may be a [`Skip`].
pub(super) type TResult<T> = Result<T, Skip>;

/// A variable that was declared with `let`.
#[derive(Clone, Debug)]
pub(super) struct Var {
    /// Its Rust name.
    pub(super) rust: String,
    /// Inferred Rust type bound in scope.
    pub(super) ty: Ty,
    /// Where its `let` is in the output.
    pub(super) line_index: usize,
}

/// A locator produced by raw Selenium `driver.find_element(By.<STRATEGY>, <literal>)`.
#[derive(Clone, Debug)]
pub(super) enum SeleniumLocator {
    /// CSS or XPath selector accepted directly by `BaseCase`.
    Selector(String),
    /// Exact anchor text (`By.LINK_TEXT`).
    LinkText(String),
    /// Substring anchor text (`By.PARTIAL_LINK_TEXT`).
    PartialLinkText(String),
}

/// A translated Python helper method's Rust signature.
#[derive(Clone, Debug)]
pub(super) struct HelperSig {
    pub(super) rust_name: String,
    pub(super) params: Vec<Ty>,
    pub(super) ret: Ty,
}

/// Handler signature for translating CDP-mode browser calls cleanly without cyclic imports.
pub(super) type CdpCallHandler<'a, 'src, A> =
    fn(&mut Tr<'a, 'src, A>, &str, &[Arg<'src, A>]) -> TResult<Rendered>;

/// The state of one translation: one test.
pub(super) struct Tr<'a, 'src, A: Allocator> {
    /// Where diagnostics go.
    pub(super) diags: &'a mut Vec<ImportDiagnostic>,
    /// The output: indentation level and text of each line.
    pub(super) out: Vec<(usize, String)>,
    /// The current indentation level.
    pub(super) depth: usize,
    /// The variables in scope, innermost last.
    pub(super) scopes: Vec<HashMap<String, Var>>,
    /// The test drives the pure CDP engine.
    pub(super) cdp: bool,
    /// The Python names that mean the browser (`self`, `sb`).
    pub(super) receivers: HashSet<String>,
    /// Translated `BaseCase` helper methods in the current class.
    helpers: HashMap<&'src str, HelperSig>,
    /// Whether statements are currently translated inside a helper method.
    pub(super) in_helper: bool,
    /// Inferred return type from `return` statements inside a helper method.
    helper_ret: Option<Ty>,
    /// The names `sb_cdp` is imported under in `seleniumbase_rs::sb_cdp`.
    pub(super) imports: BTreeSet<&'static str>,
    /// The comments of the file.
    pub(super) comments: &'a [Comment<'src>],
    /// Sorted line numbers that hold code.
    pub(super) code_lines: &'a [usize],
    /// The comments up to this line are written or dropped.
    pub(super) comment_floor: usize,
    /// Comments are written (not in `setUp` and `tearDown`).
    pub(super) with_comments: bool,
    /// The Rust names taken by temporaries.
    pub(super) taken: HashSet<String>,
    /// The Python source, for messages.
    pub(super) source: &'src str,
    /// Warnings about the statement being translated (dropped arguments).
    pub(super) notes: Vec<String>,
    /// The Python names whose assignment was not converted, so a later use is
    /// a consequence and not a new error.
    pub(super) failed: HashSet<String>,
    /// Active iframe selector in pure CDP mode (`switch_to_frame` .. `switch_to_default_content`).
    pub(super) active_frame: Option<String>,
    /// Variables bound to a raw Selenium WebDriver constructor (`d = webdriver.Chrome()`).
    pub(super) selenium_drivers: HashSet<String>,
    /// Locators bound by raw Selenium `el = driver.find_element(By.*, ...)`.
    pub(super) selenium_elements: HashMap<String, SeleniumLocator>,
    /// Dispatcher for CDP-mode browser calls, injected at construction so `expr` need not import `cdp`.
    cdp_call_handler: CdpCallHandler<'a, 'src, A>,
}

impl<'a, 'src, A: Allocator> Tr<'a, 'src, A> {
    /// A translator with an empty scope.
    pub(super) fn new(
        diags: &'a mut Vec<ImportDiagnostic>,
        comments: &'a [Comment<'src>],
        code_lines: &'a [usize],
        source: &'src str,
        cdp_call_handler: CdpCallHandler<'a, 'src, A>,
    ) -> Self {
        let mut receivers = HashSet::with_capacity(4);
        receivers.insert("self".to_owned());
        receivers.insert("sb".to_owned());
        Self {
            diags,
            out: Vec::with_capacity(32),
            depth: 0,
            scopes: vec![HashMap::new()],
            cdp: false,
            receivers,
            helpers: HashMap::new(),
            in_helper: false,
            helper_ret: None,
            imports: BTreeSet::new(),
            comments,
            code_lines,
            comment_floor: 0,
            with_comments: true,
            taken: HashSet::new(),
            notes: Vec::new(),
            failed: HashSet::new(),
            active_frame: None,
            selenium_drivers: HashSet::new(),
            selenium_elements: HashMap::new(),
            source,
            cdp_call_handler,
        }
    }

    /// Dispatches a CDP-mode call through the injected handler.
    pub(super) fn call_cdp(&mut self, method: &str, args: &[Arg<'src, A>]) -> TResult<Rendered> {
        (self.cdp_call_handler)(self, method, args)
    }

    /// Configures whether this unit drives CDP mode and registers its receiver names.
    pub(super) fn configure_unit(&mut self, cdp: bool, receivers: &[&str]) {
        self.cdp = cdp;
        for &receiver in receivers {
            self.receivers.insert(receiver.to_owned());
        }
    }

    /// Registers translated helper method signatures for `self.helper(...)` calls.
    pub(super) fn register_helpers<'h>(
        &mut self,
        entries: impl IntoIterator<Item = (&'src str, &'h HelperSig)>,
    ) {
        self.helpers.clear();
        for (name, sig) in entries {
            self.helpers.insert(name, sig.clone());
        }
    }

    /// Looks up a registered class helper method by Python name.
    pub(super) fn lookup_helper(&self, name: &str) -> Option<HelperSig> {
        self.helpers.get(name).cloned()
    }

    /// Records the return type inferred for the helper currently being translated.
    pub(super) fn record_helper_return_ty(&mut self, ty: Ty) -> Result<(), ()> {
        match &self.helper_ret {
            None => {
                self.helper_ret = Some(ty);
                Ok(())
            }
            Some(prev) if *prev == ty => Ok(()),
            Some(_) => Err(()),
        }
    }

    /// Consumes the translator state after translating a helper body, returning its inferred return type.
    pub(super) fn finish_helper(self) -> (Vec<(usize, String)>, BTreeSet<&'static str>, Ty) {
        let ret = self.helper_ret.unwrap_or(Ty::Unit);
        (self.out, self.imports, ret)
    }

    /// Enables helper-function translation mode for `return` statements.
    pub(super) fn enter_helper(&mut self) {
        self.in_helper = true;
    }

    /// Stops emitting source comments for the following section.
    pub(super) fn disable_comments(&mut self) {
        self.with_comments = false;
    }

    /// Enables emitting source comments starting at `floor` for the following section.
    pub(super) fn enable_comments(&mut self, floor: usize) {
        self.with_comments = true;
        self.comment_floor = floor;
    }

    /// Consumes the translator state and returns generated lines and CDP imports.
    pub(super) fn finish(self) -> (Vec<(usize, String)>, BTreeSet<&'static str>) {
        (self.out, self.imports)
    }

    /// Writes one line at the current indentation.
    pub(super) fn emit(&mut self, text: impl Into<String>) {
        self.out.push((self.depth, text.into()));
    }

    /// Records a diagnostic.
    pub(super) fn diag(
        &mut self,
        line: usize,
        severity: ImportSeverity,
        message: impl Into<String>,
    ) {
        self.diags.push(ImportDiagnostic {
            line,
            severity,
            message: message.into(),
        });
    }

    /// Emits a placeholder comment for `skip` and records its diagnostic.
    pub(super) fn todo(&mut self, line: usize, skip: &Skip, python: &str) {
        let message = one_line(&skip.message);
        let severity = if skip.error {
            ImportSeverity::Error
        } else {
            ImportSeverity::Warning
        };
        self.diag(line, severity, message.clone());
        self.emit(format!("// TODO(source line {line}): {message}"));
        let python = one_line(python);
        if !python.is_empty() {
            self.emit(format!("//     {}", truncate(&python, 90)));
        }
    }

    /// The variable `name`, innermost scope first.
    pub(super) fn var(&self, name: &str) -> Option<&Var> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    /// Declares `name` in the innermost scope; the caller writes the `let`
    /// as the next line. Returns the Rust name.
    pub(super) fn declare(&mut self, name: &str, ty: Ty) -> String {
        let rust = rust_ident(name);
        let line_index = self.out.len();
        self.taken.insert(rust.clone());
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(
                name.to_owned(),
                Var {
                    rust: rust.clone(),
                    ty,
                    line_index,
                },
            );
        }
        rust
    }

    /// Makes the `let` of a variable `let mut`.
    pub(super) fn make_mutable(&mut self, line_index: usize) {
        if let Some((_, text)) = self.out.get_mut(line_index)
            && let Some(rest) = text.strip_prefix("let ")
            && !rest.starts_with("mut ")
        {
            *text = format!("let mut {rest}");
        }
    }

    /// A fresh Rust name that starts like `hint`.
    pub(super) fn temp(&mut self, hint: &str) -> String {
        let base = rust_ident(hint);
        let mut name = base.clone();
        let mut count = 1;
        while self.taken.contains(&name) || self.var_named(&name) {
            count += 1;
            name = format!("{base}_{count}");
        }
        self.taken.insert(name.clone());
        name
    }

    fn var_named(&self, rust: &str) -> bool {
        self.scopes
            .iter()
            .any(|scope| scope.values().any(|var| var.rust == rust))
    }

    /// Writes the comments that come before `line` (own-line comments first,
    /// then the ones that trail code a statement before).
    pub(super) fn flush_comments(&mut self, before: usize) {
        if !self.with_comments {
            return;
        }
        let comments = self.comments;
        // The comments are in line order: skip to the first one past the floor.
        let first = comments.partition_point(|comment| comment.line <= self.comment_floor);
        for comment in &comments[first..] {
            if comment.line >= before {
                break;
            }
            let text = comment_text(&comment.text);
            self.emit(text);
        }
        self.comment_floor = self.comment_floor.max(before.saturating_sub(1));
    }

    /// Appends the comment that trails code on `line` to the last line written.
    pub(super) fn trailing_comment(&mut self, line: usize) {
        if !self.with_comments
            || self.code_lines.binary_search(&line).is_err()
            || line <= self.comment_floor
        {
            return;
        }
        let comments = self.comments;
        let first = comments.partition_point(|comment| comment.line < line);
        let Some(comment) = comments.get(first).filter(|comment| comment.line == line) else {
            return;
        };
        if let Some((_, text)) = self.out.last_mut() {
            text.push(' ');
            push_comment_text(text, &comment.text);
        }
        self.comment_floor = self.comment_floor.max(line);
    }
}

/// Appends a Python comment as a Rust `//` comment into `out`.
fn push_comment_text(out: &mut String, text: &str) {
    if text.is_empty() {
        out.push_str("//");
    } else {
        out.push_str("// ");
        out.push_str(text);
    }
}

/// A Python comment as a Rust one.
fn comment_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 3);
    push_comment_text(&mut out, text);
    out
}

/// `text` on one line, without runs of spaces.
pub(super) fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (idx, word) in text.split_whitespace().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// `text` cut to `max` characters, with `...` when it was longer.
fn truncate(text: &str, max: usize) -> String {
    let mut chars = text.chars();
    let mut end_byte = 0;
    for _ in 0..max {
        let Some(ch) = chars.next() else {
            return text.to_owned();
        };
        end_byte += ch.len_utf8();
    }
    if chars.next().is_none() {
        return text.to_owned();
    }
    let mut cut = String::with_capacity(end_byte + 3);
    cut.push_str(&text[..end_byte]);
    cut.push_str("...");
    cut
}

/// A Rust string literal.
pub(super) fn quote(text: &str) -> String {
    if text
        .bytes()
        .all(|b| matches!(b, 0x20..=0x7e) && b != b'"' && b != b'\\')
    {
        let mut out = String::with_capacity(text.len() + 2);
        out.push('"');
        out.push_str(text);
        out.push('"');
        return out;
    }
    let mut out = String::with_capacity(text.len() + 6);
    let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{text:?}"));
    out
}

/// A Rust identifier made from a Python name.
pub(super) fn rust_ident(name: &str) -> String {
    const KEYWORDS: &[&str] = &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
        "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move",
        "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait",
        "true", "type", "unsafe", "use", "where", "while", "abstract", "become", "box", "do",
        "final", "macro", "override", "priv", "try", "typeof", "unsized", "virtual", "yield",
        "gen", "sb", "page", "sb_cdp",
    ];
    let scratch = ScratchArena::<512>::new();
    let mut sanitized = scratch.text_with_capacity(name.len());
    let mut all_upper_alnum = true;
    let mut has_upper = false;
    for c in name.chars() {
        let ch = if c.is_ascii_alphanumeric() || c == '_' {
            c
        } else {
            '_'
        };
        if ch.is_ascii_uppercase() {
            has_upper = true;
        } else if ch != '_' && !ch.is_ascii_digit() {
            all_upper_alnum = false;
        }
        sanitized.push(ch);
    }
    let raw = sanitized.as_str();
    let needs_prefix = raw.is_empty() || raw.starts_with(|c: char| c.is_ascii_digit());
    let mut ident = String::with_capacity(raw.len() + 2);
    if needs_prefix {
        ident.push('_');
    }
    if has_upper && all_upper_alnum {
        for c in raw.chars() {
            ident.push(c.to_ascii_lowercase());
        }
    } else {
        ident.push_str(raw);
    }
    if KEYWORDS.contains(&ident.as_str()) {
        ident.push('_');
    }
    ident
}

/// Python source for a simple expression, for a comment.
pub(super) fn py_repr<A: Allocator>(expr: &Expr<'_, A>) -> String {
    let mut out = String::with_capacity(32);
    write_py_repr(&mut out, expr);
    out
}

fn write_py_repr<A: Allocator>(out: &mut String, expr: &Expr<'_, A>) {
    use super::ast::{Arg, BinOp, UnOp};
    match expr {
        Expr::Name(name) => out.push_str(name),
        Expr::Str(text) => {
            let _ = write!(out, "{:?}", text.as_ref());
        }
        Expr::FStr(_) => out.push_str("f\"...\""),
        Expr::Num { text, .. } => out.push_str(text),
        Expr::Bool(true) => out.push_str("True"),
        Expr::Bool(false) => out.push_str("False"),
        Expr::None => out.push_str("None"),
        Expr::List(items) => {
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                write_py_repr(out, item);
            }
            out.push(']');
        }
        Expr::Tuple(items) => {
            out.push('(');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                write_py_repr(out, item);
            }
            out.push(')');
        }
        Expr::Dict(_) => out.push_str("{...}"),
        Expr::Attr(base, name) => {
            write_py_repr(out, base);
            out.push('.');
            out.push_str(name);
        }
        Expr::Call(func, args) => {
            write_py_repr(out, func);
            out.push('(');
            for (idx, arg) in args.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                match arg {
                    Arg::Pos(value) => write_py_repr(out, value),
                    Arg::Kw(name, value) => {
                        out.push_str(name);
                        out.push('=');
                        write_py_repr(out, value);
                    }
                    Arg::Spread(text) => out.push_str(text),
                }
            }
            out.push(')');
        }
        Expr::Index(base, index) => {
            write_py_repr(out, base);
            out.push('[');
            write_py_repr(out, index);
            out.push(']');
        }
        Expr::Unary(UnOp::Not, operand) => {
            out.push_str("not ");
            write_py_repr(out, operand);
        }
        Expr::Unary(UnOp::Neg, operand) => {
            out.push('-');
            write_py_repr(out, operand);
        }
        Expr::Unary(UnOp::Pos, operand) => {
            out.push('+');
            write_py_repr(out, operand);
        }
        Expr::Binary(left, op, right) => {
            let symbol = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::FloorDiv => "//",
                BinOp::Mod => "%",
                BinOp::And => "and",
                BinOp::Or => "or",
                BinOp::Eq => "==",
                BinOp::Ne => "!=",
                BinOp::Lt => "<",
                BinOp::Le => "<=",
                BinOp::Gt => ">",
                BinOp::Ge => ">=",
                BinOp::In => "in",
                BinOp::NotIn => "not in",
                BinOp::Is => "is",
                BinOp::IsNot => "is not",
                BinOp::Other => "?",
            };
            write_py_repr(out, left);
            out.push(' ');
            out.push_str(symbol);
            out.push(' ');
            write_py_repr(out, right);
        }
        Expr::IfExp(test, then, orelse) => {
            write_py_repr(out, then);
            out.push_str(" if ");
            write_py_repr(out, test);
            out.push_str(" else ");
            write_py_repr(out, orelse);
        }
        Expr::Other(text) => out.push_str(text),
    }
}

#[cfg(test)]
mod tests {
    use std::alloc::Global;
    use std::borrow::Cow;

    use super::super::ast::{Arg, BinOp, FPart, UnOp};
    use super::*;

    fn name(text: &str) -> Expr<'_, Global> {
        Expr::Name(text)
    }

    fn string(text: &str) -> Expr<'_, Global> {
        Expr::Str(Cow::Borrowed(text))
    }

    fn num(text: &str) -> Expr<'_, Global> {
        Expr::Num {
            text: Cow::Borrowed(text),
            float: text.contains('.'),
        }
    }

    #[test]
    fn names_literals_and_the_forms_it_does_not_expand() {
        for (expr, expected) in [
            (name("sb"), "sb"),
            (string("plain"), r#""plain""#),
            // A string is printed with Rust's escapes, so a quote and a newline stay on one line.
            (string("say \"hi\"\n"), r#""say \"hi\"\n""#),
            (string(""), r#""""#),
            (num("42"), "42"),
            (num("3.14"), "3.14"),
            (Expr::Bool(true), "True"),
            (Expr::Bool(false), "False"),
            (Expr::None, "None"),
            (
                Expr::FStr(vec![FPart::Lit(Cow::Borrowed("a")), FPart::Expr(name("x"))]),
                "f\"...\"",
            ),
            (Expr::Dict(vec![(string("k"), num("1"))]), "{...}"),
            (Expr::Dict(Vec::new()), "{...}"),
            (Expr::Other(Cow::Borrowed("lambda: 1")), "lambda: 1"),
        ] {
            assert_eq!(py_repr(&expr), expected, "{expr:?}");
        }
    }

    #[test]
    fn lists_tuples_attributes_and_indexes() {
        for (expr, expected) in [
            (Expr::List(Vec::new()), "[]"),
            (
                Expr::List(vec![num("1"), string("a"), name("x")]),
                r#"[1, "a", x]"#,
            ),
            (Expr::Tuple(Vec::new()), "()"),
            (Expr::Tuple(vec![name("a"), name("b")]), "(a, b)"),
            (Expr::Attr(Box::new(name("self")), "driver"), "self.driver"),
            (
                Expr::Attr(
                    Box::new(Expr::Attr(Box::new(name("sb")), "driver")),
                    "title",
                ),
                "sb.driver.title",
            ),
            (
                Expr::Index(Box::new(name("xs")), Box::new(num("0"))),
                "xs[0]",
            ),
        ] {
            assert_eq!(py_repr(&expr), expected, "{expr:?}");
        }
    }

    #[test]
    fn calls_print_positional_keyword_and_spread_arguments_in_order() {
        let click = Expr::Attr(Box::new(name("sb")), "click");
        let call = Expr::Call(
            Box::new(click.clone()),
            vec![
                Arg::Pos(string("#a")),
                Arg::Kw("timeout", num("5")),
                Arg::Spread("**options"),
            ],
        );
        assert_eq!(py_repr(&call), r##"sb.click("#a", timeout=5, **options)"##);
        assert_eq!(
            py_repr(&Expr::Call(Box::new(click), Vec::new())),
            "sb.click()"
        );

        let nested = Expr::Call(
            Box::new(name("len")),
            vec![Arg::Pos(Expr::Call(
                Box::new(name("sb.find_all")),
                Vec::new(),
            ))],
        );
        assert_eq!(py_repr(&nested), "len(sb.find_all())");
    }

    #[test]
    fn unary_operators() {
        for (op, expected) in [
            (UnOp::Not, "not ready"),
            (UnOp::Neg, "-ready"),
            (UnOp::Pos, "+ready"),
        ] {
            let expr = Expr::Unary(op, Box::new(name("ready")));
            assert_eq!(py_repr(&expr), expected);
        }
    }

    #[test]
    fn every_binary_operator_prints_its_python_symbol() {
        for (op, symbol) in [
            (BinOp::Add, "+"),
            (BinOp::Sub, "-"),
            (BinOp::Mul, "*"),
            (BinOp::Div, "/"),
            (BinOp::FloorDiv, "//"),
            (BinOp::Mod, "%"),
            (BinOp::And, "and"),
            (BinOp::Or, "or"),
            (BinOp::Eq, "=="),
            (BinOp::Ne, "!="),
            (BinOp::Lt, "<"),
            (BinOp::Le, "<="),
            (BinOp::Gt, ">"),
            (BinOp::Ge, ">="),
            (BinOp::In, "in"),
            (BinOp::NotIn, "not in"),
            (BinOp::Is, "is"),
            (BinOp::IsNot, "is not"),
            // An operator the converter does not read.
            (BinOp::Other, "?"),
        ] {
            let expr = Expr::Binary(Box::new(name("a")), op, Box::new(name("b")));
            assert_eq!(py_repr(&expr), format!("a {symbol} b"));
        }
    }

    #[test]
    fn a_conditional_expression_prints_the_value_first_then_the_test() {
        // `IfExp` holds `(test, then, orelse)`; Python writes `then if test else orelse`.
        let expr = Expr::IfExp(Box::new(name("ok")), Box::new(num("1")), Box::new(num("2")));
        assert_eq!(py_repr(&expr), "1 if ok else 2");
    }
}
