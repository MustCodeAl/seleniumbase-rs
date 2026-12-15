//! The Python syntax the converter reads: a small tree of the statements and
//! expressions a SeleniumBase test is made of. Anything else is kept as its
//! source text ([`Expr::Other`], [`StmtKind::Unsupported`]) so the converter
//! can say what it did not read.

use std::alloc::{Allocator, Global};
use std::borrow::Cow;

/// A Python expression, borrowing text from the source and allocating child nodes in `A`.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Expr<'src, A: Allocator = Global> {
    /// A name: `sb`, `self`, `checkbox`.
    Name(&'src str),
    /// A string literal, decoded (adjacent literals are joined).
    Str(Cow<'src, str>),
    /// An f-string: its literal pieces and the expressions in its braces.
    FStr(Vec<FPart<'src, A>, A>),
    /// A number, as written, and whether it is a float.
    Num { text: Cow<'src, str>, float: bool },
    /// `True` or `False` boolean literal.
    Bool(bool),
    /// Python `None` singleton literal.
    None,
    /// `[a, b]`.
    List(Vec<Expr<'src, A>, A>),
    /// `(a, b)` or `a, b`.
    Tuple(Vec<Expr<'src, A>, A>),
    /// `{k: v}`.
    Dict(Vec<(Expr<'src, A>, Expr<'src, A>), A>),
    /// `value.name`.
    Attr(Box<Expr<'src, A>, A>, &'src str),
    /// `func(args)`.
    Call(Box<Expr<'src, A>, A>, Vec<Arg<'src, A>, A>),
    /// `value[index]` (a slice is [`Expr::Other`]).
    Index(Box<Expr<'src, A>, A>, Box<Expr<'src, A>, A>),
    /// `not x`, `-x`.
    Unary(UnOp, Box<Expr<'src, A>, A>),
    /// `a + b`, `a and b`, `a == b`, `a in b`.
    Binary(Box<Expr<'src, A>, A>, BinOp, Box<Expr<'src, A>, A>),
    /// `a if test else b`, held as `(test, a, b)`.
    IfExp(
        Box<Expr<'src, A>, A>,
        Box<Expr<'src, A>, A>,
        Box<Expr<'src, A>, A>,
    ),
    /// Source the converter does not read (a lambda, a comprehension, a slice).
    Other(Cow<'src, str>),
}

/// A piece of an f-string.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum FPart<'src, A: Allocator = Global> {
    /// Literal text, decoded.
    Lit(Cow<'src, str>),
    /// A `{expression}`; a conversion or format spec is dropped.
    Expr(Expr<'src, A>),
}

/// An argument of a call.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Arg<'src, A: Allocator = Global> {
    /// Positional argument passed without a keyword name.
    Pos(Expr<'src, A>),
    /// Keyword argument (`name=value`).
    Kw(&'src str, Expr<'src, A>),
    /// `*value` or `**value`, as source text.
    Spread(&'src str),
}

/// A unary operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UnOp {
    /// Logical negation (`not x`).
    Not,
    /// Arithmetic negation (`-`).
    Neg,
    /// Unary plus (`+`).
    Pos,
}

/// A binary operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BinOp {
    /// `+`.
    Add,
    /// `-`.
    Sub,
    /// `*`.
    Mul,
    /// `/`.
    Div,
    /// `//`.
    FloorDiv,
    /// `%`.
    Mod,
    /// Short-circuit logical conjunction (`a and b`).
    And,
    /// Short-circuit logical disjunction (`a or b`).
    Or,
    /// `==`.
    Eq,
    /// `!=`.
    Ne,
    /// `<`.
    Lt,
    /// `<=`.
    Le,
    /// `>`.
    Gt,
    /// `>=`.
    Ge,
    /// Membership test (`a in b`).
    In,
    /// Negated membership test (`a not in b`).
    NotIn,
    /// Object identity comparison (`a is b`).
    Is,
    /// Negated object identity comparison (`a is not b`).
    IsNot,
    /// Any other operator (`**`, `|`, `&`, `<<`, `@`): kept as source.
    Other,
}

/// A statement and where it is in the source.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stmt<'src, A: Allocator = Global> {
    /// 1-based line of its first token.
    pub(super) line: usize,
    /// 1-based line of its last token.
    pub(super) end_line: usize,
    /// Byte range of its source.
    pub(super) span: (usize, usize),
    /// What it is.
    pub(super) kind: StmtKind<'src, A>,
}

/// What a statement is.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum StmtKind<'src, A: Allocator = Global> {
    /// An expression statement, a call most of the time.
    Expr(Expr<'src, A>),
    /// `a = b = value`: the targets and the value.
    Assign {
        targets: Vec<Expr<'src, A>, A>,
        value: Expr<'src, A>,
    },
    /// Compound in-place update (`a += value`).
    AugAssign {
        target: Expr<'src, A>,
        op: &'static str,
        value: Expr<'src, A>,
    },
    /// `a: int = value` (the annotation is dropped).
    AnnAssign {
        target: Expr<'src, A>,
        value: Option<Expr<'src, A>>,
    },
    /// No-op placeholder statement (`pass`).
    Pass,
    /// Exits the innermost enclosing loop (`break`).
    Break,
    /// Advances to the next iteration of the enclosing loop (`continue`).
    Continue,
    /// Returns from the enclosing function with an optional value.
    Return(Option<Expr<'src, A>>),
    /// Runtime assertion (`assert test, message`).
    Assert {
        test: Expr<'src, A>,
        message: Option<Expr<'src, A>>,
    },
    /// Raises an exception (`raise value`).
    Raise(Option<Expr<'src, A>>),
    /// `if` with its `elif` chain folded into `orelse`.
    If {
        test: Expr<'src, A>,
        body: Vec<Stmt<'src, A>, A>,
        orelse: Vec<Stmt<'src, A>, A>,
    },
    /// Conditional loop (`while test: ...`).
    While {
        test: Expr<'src, A>,
        body: Vec<Stmt<'src, A>, A>,
        orelse: Vec<Stmt<'src, A>, A>,
    },
    /// Iterator loop (`for target in iter: ...`).
    For {
        target: Expr<'src, A>,
        iter: Expr<'src, A>,
        body: Vec<Stmt<'src, A>, A>,
        orelse: Vec<Stmt<'src, A>, A>,
    },
    /// Exception-handling block with optional `except`, `else`, and `finally` clauses.
    Try {
        body: Vec<Stmt<'src, A>, A>,
        handlers: Vec<Handler<'src, A>, A>,
        orelse: Vec<Stmt<'src, A>, A>,
        finalbody: Vec<Stmt<'src, A>, A>,
    },
    /// `with item as target, ...:`.
    With {
        items: Vec<(Expr<'src, A>, Option<Expr<'src, A>>), A>,
        body: Vec<Stmt<'src, A>, A>,
    },
    /// Function definition (`def name(...):`).
    FuncDef(FuncDef<'src, A>),
    /// Class definition (`class Name(...):`).
    ClassDef(ClassDef<'src, A>),
    /// `import x` or `from x import y`: the text after the keyword.
    Import(&'src str),
    /// `match subject: case pattern: ...`.
    Match {
        subject: Expr<'src, A>,
        cases: Vec<MatchCase<'src, A>, A>,
    },
    /// `type Name = Type` (PEP 695).
    TypeAlias { name: &'src str, value: &'src str },
    /// `global`, `nonlocal`, `del`: kept as source.
    Other(&'src str),
    /// A statement that could not be read: its source.
    Unsupported(String),
}

/// A `case` arm of a `match` statement.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct MatchCase<'src, A: Allocator = Global> {
    /// The pattern to match against.
    pub(super) pattern: Expr<'src, A>,
    /// An optional `if` guard.
    pub(super) guard: Option<Expr<'src, A>>,
    /// The body of the case arm.
    pub(super) body: Vec<Stmt<'src, A>, A>,
}

/// An `except` clause.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Handler<'src, A: Allocator = Global> {
    /// The exception type, `None` for a bare `except:`.
    pub(super) ty: Option<Expr<'src, A>>,
    /// Variable bound via `as <name>`, if present.
    pub(super) name: Option<&'src str>,
    /// The handler body.
    pub(super) body: Vec<Stmt<'src, A>, A>,
}

/// Parameter of a Python `def` signature.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Param<'src, A: Allocator = Global> {
    pub(super) name: &'src str,
    /// Its default, if it has one.
    pub(super) default: Option<Expr<'src, A>>,
    /// `*args` or `**kwargs`.
    pub(super) starred: bool,
}

/// Parsed Python `def` function definition.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FuncDef<'src, A: Allocator = Global> {
    pub(super) name: &'src str,
    /// Its parameters.
    pub(super) params: Vec<Param<'src, A>, A>,
    /// Its decorators, without the `@`.
    pub(super) decorators: Vec<Expr<'src, A>, A>,
    pub(super) body: Vec<Stmt<'src, A>, A>,
}

/// Parsed Python `class` definition.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ClassDef<'src, A: Allocator = Global> {
    pub(super) name: &'src str,
    /// Its base classes.
    pub(super) bases: Vec<Expr<'src, A>, A>,
    pub(super) body: Vec<Stmt<'src, A>, A>,
}

impl<'src, A: Allocator> Expr<'src, A> {
    /// Returns `true` when this expression is a pure dotted chain matching `path` exactly.
    pub(super) fn dotted_eq(&self, path: &[&str]) -> bool {
        match (self, path) {
            (Self::Name(name), [only]) => *name == *only,
            (Self::Attr(base, attr), [head @ .., last]) if !head.is_empty() => {
                *attr == *last && base.dotted_eq(head)
            }
            _ => false,
        }
    }

    /// Returns `true` when this expression is a pure dotted chain whose final segment is `last`.
    pub(super) fn dotted_ends_with(&self, last: &str) -> bool {
        match self {
            Self::Name(name) => *name == last,
            Self::Attr(base, attr) => *attr == last && base.dotted_root().is_some(),
            _ => false,
        }
    }

    /// Returns the leftmost identifier of a pure dotted chain (`a.b.c` -> `Some("a")`).
    pub(super) fn dotted_root(&self) -> Option<&'src str> {
        let mut cursor = self;
        loop {
            match cursor {
                Self::Name(name) => return Some(*name),
                Self::Attr(base, _) => cursor = base,
                _ => return None,
            }
        }
    }
}
