use super::super::lexer::Tok;

/// How deeply statements and expressions may nest before a statement is given
/// up as too deep.
pub(super) const MAX_DEPTH: usize = 100;

/// A statement and where it is.
#[derive(Clone, Debug)]
pub(in crate::utilities::importer) struct Stmt {
    /// 1-based line of its first token.
    pub(in crate::utilities::importer) line: usize,
    /// Byte span in the source.
    pub(in crate::utilities::importer) start: usize,
    pub(in crate::utilities::importer) end: usize,
    pub(in crate::utilities::importer) kind: StmtKind,
}

/// What a statement is.
#[derive(Clone, Debug)]
pub(in crate::utilities::importer) enum StmtKind {
    /// A comment on its own, between statements.
    Comment(String),
    /// An import, a type declaration or `pass`: nothing to convert.
    Ignored,
    /// An expression statement.
    Expr(Expr),
    /// `const`, `let` or `var`.
    Decl(Vec<Declarator>),
    /// `target = value` (and every Python binding).
    Assign { target: Expr, value: Expr },
    /// A named function: `function f() {}` or Python's `def f():`.
    FuncDef {
        name: String,
        func: Function,
        decorators: Vec<Expr>,
    },
    /// Python's `with a as b:`.
    With {
        items: Vec<(Expr, Option<String>)>,
        body: Vec<Stmt>,
    },
    /// Python's `assert`.
    Assert(Expr),
    /// Return statement with an optional value.
    Return(Option<Expr>),
    /// Python's `if __name__ == "__main__":`.
    IfMain(Vec<Stmt>),
    /// A statement the importer does not read, and what it is.
    Unsupported(String),
}

/// One name (or pattern) of a declaration and its value.
#[derive(Clone, Debug)]
pub(in crate::utilities::importer) struct Declarator {
    pub(in crate::utilities::importer) pattern: Pattern,
    pub(in crate::utilities::importer) init: Option<Expr>,
}

/// What a declaration binds.
#[derive(Clone, Debug)]
pub(in crate::utilities::importer) enum Pattern {
    /// Single identifier binding.
    Name(String),
    /// `{ a, b }` or `[a, b]`: the names bound.
    Destructure(Vec<String>),
}

/// An arrow function, a function expression or a named function.
#[derive(Clone, Debug)]
pub(in crate::utilities::importer) struct Function {
    pub(in crate::utilities::importer) params: Vec<Param>,
    pub(in crate::utilities::importer) body: FnBody,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "recorded by the parser and read by its tests; every emitted test is async"
        )
    )]
    pub(in crate::utilities::importer) is_async: bool,
    /// Byte span of the whole function in the source.
    pub(in crate::utilities::importer) start: usize,
    pub(in crate::utilities::importer) end: usize,
    /// Every name the function's code mentions, except property names after
    /// a `.`, for telling whether it uses variables from outside.
    pub(in crate::utilities::importer) names: Vec<String>,
    /// TypeScript-only syntax appears in it (a type annotation or `as`).
    pub(in crate::utilities::importer) typescript: bool,
}

/// Body of a parsed JS/TS or Python function.
#[derive(Clone, Debug)]
pub(in crate::utilities::importer) enum FnBody {
    /// `=> expression`.
    Expr(Box<Expr>),
    /// `{ statements }` or an indented Python block.
    Block(Vec<Stmt>),
}

/// A parameter: a name, or the fields of a destructured object.
#[derive(Clone, Debug)]
pub(in crate::utilities::importer) struct Param {
    pub(in crate::utilities::importer) name: Option<String>,
    pub(in crate::utilities::importer) fields: Vec<String>,
}

/// An expression.
#[derive(Clone, Debug)]
pub(in crate::utilities::importer) enum Expr {
    Ident(String),
    Str(String),
    /// A template literal with `${}` or an f-string with placeholders: its
    /// text is never read.
    Interpolated,
    Num(f64),
    Bool(bool),
    /// `null` or `None`.
    Null,
    Undefined,
    Regex {
        pattern: String,
        flags: String,
    },
    Array(Vec<Expr>),
    /// Keys decoded; computed keys and spreads have the key `"..."`.
    Object(Vec<(String, Expr)>),
    Member {
        object: Box<Expr>,
        property: String,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Arg>,
    },
    New {
        callee: Box<Expr>,
        args: Vec<Arg>,
    },
    Await(Box<Expr>),
    Unary {
        op: &'static str,
        operand: Box<Expr>,
    },
    Binary {
        op: &'static str,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Function(Box<Function>),
    /// Something read but not represented (a conditional, a comprehension, ...).
    Opaque,
}

/// A call argument.
#[derive(Clone, Debug)]
pub(in crate::utilities::importer) enum Arg {
    Pos(Expr),
    /// A Python keyword argument.
    Kw(String, Expr),
    /// `...x`, `*x` or `**x`: not converted, so only its place is kept.
    Spread,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum BlockDelimiter {
    Eof,
    ClosingBrace,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum AsyncMode {
    Sync,
    Async,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum TypeSyntax {
    Plain,
    TypeScript,
}

impl TypeSyntax {
    pub(super) fn from_has_types(has_types: bool) -> Self {
        if has_types {
            Self::TypeScript
        } else {
            Self::Plain
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum ArrowBoundary {
    IncludeArrow,
    StopAtArrow,
}

/// JavaScript binary operators by precedence, loosest first.
pub(super) const JS_LEVELS: &[&[&str]] = &[
    &["??", "||"],
    &["&&"],
    &["|"],
    &["^"],
    &["&"],
    &["==", "!=", "===", "!=="],
    &["<", ">", "<=", ">=", "instanceof", "in"],
    &["<<", ">>", ">>>"],
    &["+", "-"],
    &["*", "/", "%"],
    &["**"],
];

/// Python binary operators by precedence, loosest first. Level 2 is `not`.
pub(super) const PY_LEVELS: &[&[&str]] = &[
    &["or"],
    &["and"],
    &[],
    &[
        "==", "!=", "<", ">", "<=", ">=", "in", "not in", "is", "is not",
    ],
    &["|"],
    &["^"],
    &["&"],
    &["<<", ">>"],
    &["+", "-"],
    &["*", "/", "//", "%", "@"],
    &["**"],
];

/// Assignment operators other than `=`.
pub(super) const COMPOUND_ASSIGN: &[&str] = &[
    "+=", "-=", "*=", "/=", "%=", "**=", "<<=", ">>=", ">>>=", "&=", "|=", "^=", "&&=", "||=",
    "??=", "//=", "@=",
];

pub(super) fn continues_line(tok: &Tok) -> bool {
    matches!(
        tok,
        Tok::Punct(
            "." | "?."
                | "&&"
                | "||"
                | "??"
                | "=>"
                | ","
                | "+"
                | "*"
                | "/"
                | "="
                | "?"
                | ":"
                | ")"
                | "]"
        )
    )
}

/// `__name__ == "__main__"`, either way round.
pub(super) fn is_main_check(expr: &Expr) -> bool {
    match expr {
        Expr::Binary {
            op: "==",
            left,
            right,
        } => matches!(
            (left.as_ref(), right.as_ref()),
            (Expr::Ident(name), Expr::Str(value)) | (Expr::Str(value), Expr::Ident(name))
                if name == "__name__" && value == "__main__"
        ),
        _ => false,
    }
}

/// What a statement keyword introduces, for a diagnostic.
pub(super) fn describe_keyword(word: &str) -> &'static str {
    match word {
        "if" => "an if statement",
        "for" => "a for loop",
        "while" => "a while loop",
        "do" => "a do-while loop",
        "switch" => "a switch statement",
        "match" => "a match statement",
        "try" => "a try statement",
        "class" => "a class",
        "with" => "a with statement",
        "throw" | "raise" => "throwing an exception",
        "break" => "a break statement",
        "continue" => "a continue statement",
        "async" => "an async loop or block",
        "del" => "a del statement",
        "global" | "nonlocal" => "a global declaration",
        "yield" => "a yield statement",
        _ => "a statement",
    }
}

/// A number as a key or a name: whole numbers without a decimal point.
pub(in crate::utilities::importer) fn format_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.0}")
    } else {
        format!("{n}")
    }
}

/// At most 40 characters of `text`, for an error message.
pub(super) fn short(text: &str) -> String {
    let mut out: String = text.chars().take(40).collect();
    if text.chars().count() > 40 {
        out.push_str("...");
    }
    out
}
