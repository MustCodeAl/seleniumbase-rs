//! The translator's state: what it has written, the names in scope and the
//! diagnostics. The translation itself is in `expr`, `stmt` and `cdp`.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::ast::{Arg, Expr};
use super::table::{Fill, P};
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
pub(super) struct Bound<'e> {
    /// One slot per parameter.
    pub(super) slots: Vec<Option<&'e Expr>>,
    /// The positional arguments taken by a `*args` parameter.
    pub(super) rest: Vec<&'e Expr>,
}

/// Matches the arguments of a call with Python's parameters: positional ones
/// in order, keyword ones by name.
pub(super) fn bind<'e>(params: &[P], args: &'e [Arg]) -> TResult<Bound<'e>> {
    let mut slots: Vec<Option<&Expr>> = vec![None; params.len()];
    let mut rest = Vec::new();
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
                    .position(|param| param.name == name.as_str())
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

/// The state of one translation: one test.
pub(super) struct Tr<'a> {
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
    /// The names `sb_cdp` is imported under in `seleniumbase_rs::sb_cdp`.
    pub(super) imports: BTreeSet<&'static str>,
    /// The comments of the file.
    pub(super) comments: &'a [Comment],
    /// The lines that hold code.
    pub(super) code_lines: &'a HashSet<usize>,
    /// The comments up to this line are written or dropped.
    pub(super) comment_floor: usize,
    /// Comments are written (not in `setUp` and `tearDown`).
    pub(super) with_comments: bool,
    /// The Rust names taken by temporaries.
    pub(super) taken: HashSet<String>,
    /// The Python source, for messages.
    pub(super) source: &'a str,
    /// Warnings about the statement being translated (dropped arguments).
    pub(super) notes: Vec<String>,
    /// The Python names whose assignment was not converted, so a later use is
    /// a consequence and not a new error.
    pub(super) failed: HashSet<String>,
    /// Dispatcher for CDP-mode browser calls, injected at construction so `expr` need not import `cdp`.
    cdp_call_handler: fn(&mut Tr<'a>, &str, &[Arg]) -> TResult<Rendered>,
}

impl<'a> Tr<'a> {
    /// A translator with an empty scope.
    pub(super) fn new(
        diags: &'a mut Vec<ImportDiagnostic>,
        comments: &'a [Comment],
        code_lines: &'a HashSet<usize>,
        source: &'a str,
        cdp_call_handler: fn(&mut Tr<'a>, &str, &[Arg]) -> TResult<Rendered>,
    ) -> Self {
        Self {
            diags,
            out: Vec::new(),
            depth: 0,
            scopes: vec![HashMap::new()],
            cdp: false,
            receivers: ["self", "sb"]
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
            imports: BTreeSet::new(),
            comments,
            code_lines,
            comment_floor: 0,
            with_comments: true,
            taken: HashSet::new(),
            notes: Vec::new(),
            failed: HashSet::new(),

            source,
            cdp_call_handler,
        }
    }

    /// Dispatches a CDP-mode call through the injected handler.
    pub(super) fn call_cdp(&mut self, method: &str, args: &[Arg]) -> TResult<Rendered> {
        (self.cdp_call_handler)(self, method, args)
    }

    /// Configures whether this unit drives CDP mode and registers its receiver names.
    pub(super) fn configure_unit(&mut self, cdp: bool, receivers: &[String]) {
        self.cdp = cdp;
        for receiver in receivers {
            self.receivers.insert(receiver.clone());
        }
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
        if !self.with_comments || !self.code_lines.contains(&line) || line <= self.comment_floor {
            return;
        }
        let comments = self.comments;
        let first = comments.partition_point(|comment| comment.line < line);
        let Some(comment) = comments.get(first).filter(|comment| comment.line == line) else {
            return;
        };
        if let Some((_, text)) = self.out.last_mut() {
            text.push(' ');
            text.push_str(&comment_text(&comment.text));
        }
        self.comment_floor = self.comment_floor.max(line);
    }
}

/// A Python comment as a Rust one.
fn comment_text(text: &str) -> String {
    if text.is_empty() {
        "//".to_owned()
    } else {
        format!("// {text}")
    }
}

/// `text` on one line, without runs of spaces.
pub(super) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` cut to `max` characters, with `...` when it was longer.
fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        let head: String = text.chars().take(max).collect();
        format!("{head}...")
    }
}

/// A Rust string literal.
pub(super) fn quote(text: &str) -> String {
    format!("{text:?}")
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
    let mut ident: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if ident.chars().any(|c| c.is_ascii_uppercase())
        && ident
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    {
        ident = ident.to_ascii_lowercase();
    }
    if ident.is_empty() || ident.starts_with(|c: char| c.is_ascii_digit()) {
        ident.insert(0, '_');
    }
    if KEYWORDS.contains(&ident.as_str()) {
        ident.push('_');
    }
    ident
}

/// Python source for a simple expression, for a comment.
pub(super) fn py_repr(expr: &Expr) -> String {
    use super::ast::{Arg, BinOp, UnOp};
    let join = |items: &[Expr]| items.iter().map(py_repr).collect::<Vec<_>>().join(", ");
    match expr {
        Expr::Name(name) => name.clone(),
        Expr::Str(text) => format!("{text:?}"),
        Expr::FStr(_) => "f\"...\"".to_owned(),
        Expr::Num { text, .. } => text.clone(),
        Expr::Bool(true) => "True".to_owned(),
        Expr::Bool(false) => "False".to_owned(),
        Expr::None => "None".to_owned(),
        Expr::List(items) => format!("[{}]", join(items)),
        Expr::Tuple(items) => format!("({})", join(items)),
        Expr::Dict(_) => "{...}".to_owned(),
        Expr::Attr(base, name) => format!("{}.{name}", py_repr(base)),
        Expr::Call(func, args) => {
            let args: Vec<String> = args
                .iter()
                .map(|arg| match arg {
                    Arg::Pos(value) => py_repr(value),
                    Arg::Kw(name, value) => format!("{name}={}", py_repr(value)),
                    Arg::Spread(text) => text.clone(),
                })
                .collect();
            format!("{}({})", py_repr(func), args.join(", "))
        }
        Expr::Index(base, index) => format!("{}[{}]", py_repr(base), py_repr(index)),
        Expr::Unary(UnOp::Not, operand) => format!("not {}", py_repr(operand)),
        Expr::Unary(UnOp::Neg, operand) => format!("-{}", py_repr(operand)),
        Expr::Unary(UnOp::Pos, operand) => format!("+{}", py_repr(operand)),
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
            format!("{} {symbol} {}", py_repr(left), py_repr(right))
        }
        Expr::IfExp(test, then, orelse) => format!(
            "{} if {} else {}",
            py_repr(then),
            py_repr(test),
            py_repr(orelse)
        ),
        Expr::Other(text) => text.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::ast::{Arg, BinOp, FPart, UnOp};
    use super::*;

    fn name(text: &str) -> Expr {
        Expr::Name(text.to_owned())
    }

    fn string(text: &str) -> Expr {
        Expr::Str(text.to_owned())
    }

    fn num(text: &str) -> Expr {
        Expr::Num {
            text: text.to_owned(),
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
                Expr::FStr(vec![FPart::Lit("a".to_owned()), FPart::Expr(name("x"))]),
                "f\"...\"",
            ),
            (Expr::Dict(vec![(string("k"), num("1"))]), "{...}"),
            (Expr::Dict(Vec::new()), "{...}"),
            (Expr::Other("lambda: 1".to_owned()), "lambda: 1"),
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
            (
                Expr::Attr(Box::new(name("self")), "driver".to_owned()),
                "self.driver",
            ),
            (
                Expr::Attr(
                    Box::new(Expr::Attr(Box::new(name("sb")), "driver".to_owned())),
                    "title".to_owned(),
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
        let click = Expr::Attr(Box::new(name("sb")), "click".to_owned());
        let call = Expr::Call(
            Box::new(click.clone()),
            vec![
                Arg::Pos(string("#a")),
                Arg::Kw("timeout".to_owned(), num("5")),
                Arg::Spread("**options".to_owned()),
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
