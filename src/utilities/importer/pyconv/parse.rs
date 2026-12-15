//! A Python parser for the statements and expressions of a test file.
//!
//! It reads the tokens of the importers' shared lexer (`Dialect::Python`),
//! follows the indentation of the logical lines and builds the small tree of
//! [`super::ast`] inside an arena allocator. A statement it cannot read becomes
//! [`StmtKind::Unsupported`] with its source, so one odd line never stops the
//! file. The input is untrusted: nesting is bounded.

use std::alloc::Allocator;
#[cfg(test)]
use std::alloc::Global;
use std::borrow::Cow;

use super::ast::{
    Arg, BinOp, ClassDef, Expr, FPart, FuncDef, Handler, MatchCase, Param, Stmt, StmtKind, UnOp,
};
use crate::utilities::importer::lexer::{Comment, Dialect, LexError, Tok, Token, tokenize_in};

/// The deepest nesting of brackets and blocks the parser follows.
const MAX_DEPTH: usize = 60;

/// Words that cannot be a name.
const RESERVED: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif",
    "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda",
    "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
];

/// Assignment operators that update a target.
const AUG_ASSIGN: &[&str] = &[
    "+=", "-=", "*=", "/=", "//=", "%=", "**=", "&=", "|=", "^=", ">>=", "<<=", "@=",
];

type PResult<T> = Result<T, String>;

/// A parsed file whose AST nodes, comments, and line index live in `A`.
pub(super) struct Module<'src, A: Allocator> {
    /// Its statements.
    pub(super) stmts: Vec<Stmt<'src, A>, A>,
    /// Comments extracted alongside statements, in source order.
    pub(super) comments: Vec<Comment<'src>, A>,
    /// Sorted, deduplicated line numbers that hold at least one token (a comment
    /// on one of them is a trailing comment).
    pub(super) code_lines: Vec<usize, A>,
}

/// Reads `source` as a Python module using the global allocator (used by tests).
#[cfg(test)]
pub(super) fn parse_module(source: &str) -> Result<Module<'_, Global>, LexError> {
    parse_module_in(source, Global)
}

/// Reads `source` as a Python module, placing tokens, comments, and AST nodes in `alloc`.
///
/// # Errors
///
/// The lexer's error when a string or bracket is never closed.
pub(super) fn parse_module_in<'src, A: Allocator + Copy>(
    source: &'src str,
    alloc: A,
) -> Result<Module<'src, A>, LexError> {
    let lexed = tokenize_in(source, Dialect::Python, alloc)?;
    let mut code_lines = Vec::with_capacity_in(lexed.tokens.len() / 4 + 1, alloc);
    for token in &lexed.tokens {
        if code_lines.last().copied() != Some(token.line) {
            code_lines.push(token.line);
        }
    }
    let mut parser = Parser {
        src: source,
        toks: lexed.tokens,
        pos: 0,
        depth: 0,
        alloc,
    };
    let mut stmts = Vec::new_in(alloc);
    while let Some(first) = parser.peek() {
        let col = first.col;
        let before = parser.pos;
        stmts.extend(parser.block(col));
        if parser.pos == before {
            parser.pos += 1;
        }
    }
    Ok(Module {
        stmts,
        comments: lexed.comments,
        code_lines,
    })
}

/// Reads `text` as one expression (the inside of an f-string brace).
fn parse_expression<'src, A: Allocator + Copy>(
    text: &'src str,
    depth: usize,
    alloc: A,
) -> PResult<Expr<'src, A>> {
    let lexed = tokenize_in(text, Dialect::Python, alloc).map_err(|error| error.message)?;
    let mut parser = Parser {
        src: text,
        toks: lexed.tokens,
        pos: 0,
        depth: depth + 1,
        alloc,
    };
    if parser.depth > MAX_DEPTH {
        return Err("nested too deeply".to_owned());
    }
    let value = parser.testlist()?;
    if parser.peek().is_some() {
        return Err(format!("unexpected {}", parser.describe()));
    }
    Ok(value)
}

struct Parser<'src, A: Allocator + Copy> {
    src: &'src str,
    toks: Vec<Token<'src>, A>,
    pos: usize,
    depth: usize,
    alloc: A,
}

impl<'src, A: Allocator + Copy> Parser<'src, A> {
    fn boxed(&self, expr: Expr<'src, A>) -> Box<Expr<'src, A>, A> {
        Box::new_in(expr, self.alloc)
    }

    fn peek(&self) -> Option<&Token<'src>> {
        self.toks.get(self.pos)
    }

    fn peek_at(&self, offset: usize) -> Option<&Token<'src>> {
        self.toks.get(self.pos + offset)
    }

    fn tok(&self) -> Option<&Tok<'src>> {
        self.peek().map(|token| &token.tok)
    }

    /// The token at the cursor, unless it starts a new logical line: an
    /// operator there begins the next statement and cannot continue the
    /// expression before it.
    fn op_tok(&self) -> Option<&Tok<'src>> {
        if self.at_line_end() { None } else { self.tok() }
    }

    fn is_punct(&self, punct: &str) -> bool {
        self.peek().is_some_and(|token| token.is_punct(punct))
    }

    fn is_kw(&self, word: &str) -> bool {
        matches!(self.tok(), Some(Tok::Ident(ident)) if *ident == word)
    }

    fn is_kw_at(&self, offset: usize, word: &str) -> bool {
        matches!(self.peek_at(offset).map(|token| &token.tok), Some(Tok::Ident(ident)) if *ident == word)
    }

    /// The next token starts a new logical line (or there is none).
    fn at_line_end(&self) -> bool {
        self.peek().is_none_or(|token| token.line_start)
    }

    fn describe(&self) -> String {
        match self.tok() {
            None => "the end of the file".to_owned(),
            Some(Tok::Ident(word)) => format!("`{word}`"),
            Some(Tok::Punct(punct)) => format!("`{punct}`"),
            Some(Tok::Str(_) | Tok::Interpolated(_)) => "a string".to_owned(),
            Some(Tok::Num(_)) => "a number".to_owned(),
            Some(Tok::Regex { .. }) => "a regular expression".to_owned(),
        }
    }

    fn expect_punct(&mut self, punct: &str) -> PResult<()> {
        if self.is_punct(punct) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("expected `{punct}` but found {}", self.describe()))
        }
    }

    fn expect_kw(&mut self, word: &str) -> PResult<()> {
        if self.is_kw(word) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("expected `{word}` but found {}", self.describe()))
        }
    }

    fn expect_name(&mut self) -> PResult<&'src str> {
        match self.tok() {
            Some(Tok::Ident(word)) if !RESERVED.contains(word) => {
                let word = *word;
                self.pos += 1;
                Ok(word)
            }
            _ => Err(format!("expected a name but found {}", self.describe())),
        }
    }

    /// The end offset of the token before the cursor.
    fn prev_end(&self) -> usize {
        self.pos
            .checked_sub(1)
            .and_then(|index| self.toks.get(index))
            .map_or(0, |token| token.end)
    }

    /// The line of the token before the cursor.
    fn prev_line(&self) -> usize {
        self.pos
            .checked_sub(1)
            .and_then(|index| self.toks.get(index))
            .map_or(1, |token| token.line)
    }

    /// The source from token `from` to the token before the cursor.
    fn source_since(&self, from: usize) -> &'src str {
        let start = self.toks.get(from).map_or(0, |token| token.start);
        self.src
            .get(start..self.prev_end().max(start))
            .unwrap_or_default()
    }

    fn guarded<T>(&mut self, read: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        if self.depth >= MAX_DEPTH {
            return Err("nested too deeply".to_owned());
        }
        self.depth += 1;
        let result = read(self);
        self.depth -= 1;
        result
    }

    /// The next token is `word` at the start of a line indented `col`.
    fn at_clause(&self, col: usize, word: &str) -> bool {
        self.peek().is_some_and(|token| {
            token.line_start && token.col == col && matches!(token.tok, Tok::Ident(w) if w == word)
        })
    }

    /// The statements of a block whose lines are indented `col`.
    fn block(&mut self, col: usize) -> Vec<Stmt<'src, A>, A> {
        let mut out = Vec::new_in(self.alloc);
        while let Some(token) = self.peek() {
            if token.line_start && token.col < col {
                break;
            }
            let before = self.pos;
            self.statement(col, &mut out);
            if self.pos == before {
                self.pos += 1;
            }
        }
        out
    }

    /// One statement (or several joined by `;`), or an `Unsupported` stand-in.
    fn statement(&mut self, col: usize, out: &mut Vec<Stmt<'src, A>, A>) {
        let kept = out.len();
        let first = self.pos;
        let Some(token) = self.peek() else {
            return;
        };
        let (line, start) = (token.line, token.start);
        if let Err(message) = self.guarded(|p| p.statement_inner(col, out)) {
            out.truncate(kept);
            self.pos = first;
            let end = self.skip_statement(col);
            let source = self.src.get(start..end).unwrap_or_default();
            out.push(Stmt {
                line,
                end_line: self.prev_line(),
                span: (start, end),
                kind: StmtKind::Unsupported(format!("{message}: {}", first_line(source))),
            });
        }
    }

    /// Skips the statement at the cursor with its block and its `elif`,
    /// `else`, `except` and `finally` parts; returns where it ends.
    fn skip_statement(&mut self, col: usize) -> usize {
        self.pos += 1;
        loop {
            while self
                .peek()
                .is_some_and(|token| !token.line_start || token.col > col)
            {
                self.pos += 1;
            }
            let continues = ["elif", "else", "except", "finally"]
                .iter()
                .any(|word| self.at_clause(col, word));
            if !continues {
                break;
            }
            self.pos += 1;
        }
        self.prev_end()
    }

    fn statement_inner(&mut self, col: usize, out: &mut Vec<Stmt<'src, A>, A>) -> PResult<()> {
        let Some(token) = self.peek() else {
            return Ok(());
        };
        let (line, start) = (token.line, token.start);
        let word = match token.tok {
            Tok::Ident(word) => word,
            Tok::Punct("@") => "@",
            _ => "",
        };
        let compound = match word {
            "if" => Some(self.if_stmt(col)?),
            "while" => Some(self.while_stmt(col)?),
            "for" => Some(self.for_stmt(col)?),
            "try" => Some(self.try_stmt(col)?),
            "with" => Some(self.with_stmt(col)?),
            "def" => Some(StmtKind::FuncDef(
                self.func_def(col, Vec::new_in(self.alloc))?,
            )),
            "class" => Some(self.class_def(col)?),
            "match"
                if self
                    .peek_at(1)
                    .is_some_and(|t| !matches!(t.tok, Tok::Punct("=" | "("))) =>
            {
                Some(self.match_stmt(col)?)
            }
            "@" => Some(self.decorated(col)?),
            "async" if ["def", "with", "for"].iter().any(|w| self.is_kw_at(1, w)) => {
                self.pos += 1;
                return self.statement_inner(col, out);
            }
            _ => None,
        };
        if let Some(kind) = compound {
            out.push(Stmt {
                line,
                end_line: self.prev_line(),
                span: (start, self.prev_end()),
                kind,
            });
            return Ok(());
        }
        self.simple_line(out)
    }

    /// `a; b; c` on one logical line.
    fn simple_line(&mut self, out: &mut Vec<Stmt<'src, A>, A>) -> PResult<()> {
        loop {
            let Some(token) = self.peek() else {
                return Ok(());
            };
            let (line, start) = (token.line, token.start);
            let kind = self.simple_statement()?;
            out.push(Stmt {
                line,
                end_line: self.prev_line(),
                span: (start, self.prev_end()),
                kind,
            });
            if self.is_punct(";") {
                self.pos += 1;
                if self.at_line_end() {
                    return Ok(());
                }
                continue;
            }
            break;
        }
        if self.at_line_end() {
            Ok(())
        } else {
            Err(format!(
                "unexpected {} at the end of a statement",
                self.describe()
            ))
        }
    }

    fn simple_statement(&mut self) -> PResult<StmtKind<'src, A>> {
        let word = match self.tok() {
            Some(Tok::Ident(word)) => *word,
            _ => "",
        };
        match word {
            "pass" => {
                self.pos += 1;
                Ok(StmtKind::Pass)
            }
            "break" => {
                self.pos += 1;
                Ok(StmtKind::Break)
            }
            "continue" => {
                self.pos += 1;
                Ok(StmtKind::Continue)
            }
            "return" => {
                self.pos += 1;
                if self.at_line_end() || self.is_punct(";") {
                    Ok(StmtKind::Return(None))
                } else {
                    Ok(StmtKind::Return(Some(self.testlist()?)))
                }
            }
            "assert" => {
                self.pos += 1;
                let test = self.expr()?;
                let message = if self.is_punct(",") {
                    self.pos += 1;
                    Some(self.expr()?)
                } else {
                    None
                };
                Ok(StmtKind::Assert { test, message })
            }
            "raise" => {
                self.pos += 1;
                if self.at_line_end() || self.is_punct(";") {
                    return Ok(StmtKind::Raise(None));
                }
                let value = self.expr()?;
                if self.is_kw("from") {
                    self.pos += 1;
                    self.expr()?;
                }
                Ok(StmtKind::Raise(Some(value)))
            }
            // PEP 810 (Python 3.15): `lazy import` and `lazy from ... import`. `lazy` is a soft
            // keyword, so it stays a name everywhere else.
            "lazy" if self.is_kw_at(1, "import") || self.is_kw_at(1, "from") => {
                self.pos += 1;
                let from = self.pos;
                self.skip_line();
                Ok(StmtKind::Import(self.source_since(from)))
            }
            "import" | "from" => {
                let from = self.pos;
                self.skip_line();
                Ok(StmtKind::Import(self.source_since(from)))
            }
            // PEP 695 (Python 3.12+): `type Name = Value` or `type Name[T] = Value`.
            // `type` is a soft keyword, so `type(x)` and `type = 1` stay expressions.
            "type" if self.is_type_alias() => self.type_alias(),
            "global" | "nonlocal" | "del" => {
                let from = self.pos;
                self.skip_line();
                Ok(StmtKind::Other(self.source_since(from)))
            }
            _ => self.expression_statement(),
        }
    }

    fn type_params_end_offset(&self, start_offset: usize) -> usize {
        if !self
            .peek_at(start_offset)
            .is_some_and(|token| token.is_punct("["))
        {
            return start_offset;
        }
        let mut offset = start_offset;
        let mut depth = 0usize;
        while let Some(token) = self.peek_at(offset) {
            if token.is_punct("[") {
                depth += 1;
            } else if token.is_punct("]") {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return offset + 1;
                }
            }
            offset += 1;
        }
        offset
    }

    fn is_type_alias(&self) -> bool {
        let Some(Tok::Ident(name)) = self.peek_at(1).map(|token| &token.tok) else {
            return false;
        };
        if RESERVED.contains(name) {
            return false;
        }
        let eq_offset = self.type_params_end_offset(2);
        self.peek_at(eq_offset)
            .is_some_and(|token| token.is_punct("="))
    }

    fn type_alias(&mut self) -> PResult<StmtKind<'src, A>> {
        self.pos += 1;
        let name = self.expect_name()?;
        self.pos += self.type_params_end_offset(0);
        self.expect_punct("=")?;
        let value_start = self.pos;
        while !self.at_line_end() && !self.is_punct(";") {
            self.pos += 1;
        }
        let value = self.source_since(value_start).trim();
        Ok(StmtKind::TypeAlias { name, value })
    }

    /// Skips the rest of the logical line.
    fn skip_line(&mut self) {
        self.pos += 1;
        while !self.at_line_end() && !self.is_punct(";") {
            self.pos += 1;
        }
    }

    fn expression_statement(&mut self) -> PResult<StmtKind<'src, A>> {
        let first = self.testlist()?;
        if self.is_punct("=") {
            let mut targets = Vec::with_capacity_in(1, self.alloc);
            targets.push(first);
            let mut value;
            loop {
                self.pos += 1;
                value = self.testlist()?;
                if self.is_punct("=") {
                    targets.push(value);
                } else {
                    break;
                }
            }
            return Ok(StmtKind::Assign { targets, value });
        }
        if let Some(Tok::Punct(op)) = self.tok()
            && AUG_ASSIGN.contains(op)
        {
            let op = *op;
            self.pos += 1;
            let value = self.testlist()?;
            return Ok(StmtKind::AugAssign {
                target: first,
                op,
                value,
            });
        }
        if self.is_punct(":") {
            self.pos += 1;
            self.expr()?;
            let value = if self.is_punct("=") {
                self.pos += 1;
                Some(self.testlist()?)
            } else {
                None
            };
            return Ok(StmtKind::AnnAssign {
                target: first,
                value,
            });
        }
        Ok(StmtKind::Expr(first))
    }

    /// The indented block (or the rest of the line) after a `:`.
    fn suite(&mut self, header_col: usize) -> PResult<Vec<Stmt<'src, A>, A>> {
        self.expect_punct(":")?;
        if !self.at_line_end() {
            let mut body = Vec::new_in(self.alloc);
            self.simple_line(&mut body)?;
            return Ok(body);
        }
        let Some(token) = self.peek() else {
            return Ok(Vec::new_in(self.alloc));
        };
        if token.col <= header_col {
            return Err("expected an indented block".to_owned());
        }
        let col = token.col;
        Ok(self.block(col))
    }

    fn if_stmt(&mut self, col: usize) -> PResult<StmtKind<'src, A>> {
        self.pos += 1;
        let test = self.expr()?;
        let body = self.suite(col)?;
        let orelse = if self.at_clause(col, "elif") {
            let token = self.peek().map(|t| (t.line, t.start));
            let (line, start) = token.unwrap_or((1, 0));
            let nested = self.if_stmt(col)?;
            let mut branch = Vec::with_capacity_in(1, self.alloc);
            branch.push(Stmt {
                line,
                end_line: self.prev_line(),
                span: (start, self.prev_end()),
                kind: nested,
            });
            branch
        } else {
            self.else_clause(col)?
        };
        Ok(StmtKind::If { test, body, orelse })
    }

    /// An `else:` part, if there is one.
    fn else_clause(&mut self, col: usize) -> PResult<Vec<Stmt<'src, A>, A>> {
        if self.at_clause(col, "else") {
            self.pos += 1;
            self.suite(col)
        } else {
            Ok(Vec::new_in(self.alloc))
        }
    }

    fn while_stmt(&mut self, col: usize) -> PResult<StmtKind<'src, A>> {
        self.pos += 1;
        let test = self.expr()?;
        let body = self.suite(col)?;
        let orelse = self.else_clause(col)?;
        Ok(StmtKind::While { test, body, orelse })
    }

    fn match_stmt(&mut self, col: usize) -> PResult<StmtKind<'src, A>> {
        self.pos += 1;
        let subject = self.expr()?;
        self.expect_punct(":")?;
        let Some(token) = self.peek() else {
            return Ok(StmtKind::Match {
                subject,
                cases: Vec::new_in(self.alloc),
            });
        };
        if token.col <= col {
            return Err("expected an indented block for match".to_owned());
        }
        let block_col = token.col;
        let mut cases = Vec::new_in(self.alloc);
        while self.at_clause(block_col, "case") {
            self.pos += 1;
            let from = self.pos;
            let mut pattern = self.or_test()?;
            if self.is_kw("as") && !self.at_line_end() {
                self.pos += 1;
                let name = self.expect_name()?;
                let pat_source = self.source_since(from);
                pattern = Expr::Other(Cow::Owned(format!("{name} @ {pat_source}")));
            }
            let guard = if self.is_kw("if") && !self.at_line_end() {
                self.pos += 1;
                Some(self.expr()?)
            } else {
                None
            };
            let body = self.suite(block_col)?;
            cases.push(MatchCase {
                pattern,
                guard,
                body,
            });
        }
        Ok(StmtKind::Match { subject, cases })
    }

    fn for_stmt(&mut self, col: usize) -> PResult<StmtKind<'src, A>> {
        self.pos += 1;
        let target = self.target_list()?;
        self.expect_kw("in")?;
        let iter = self.testlist()?;
        let body = self.suite(col)?;
        let orelse = self.else_clause(col)?;
        Ok(StmtKind::For {
            target,
            iter,
            body,
            orelse,
        })
    }

    /// The names a `for` or `with` binds: postfix expressions joined by commas.
    fn target_list(&mut self) -> PResult<Expr<'src, A>> {
        let first = self.postfix()?;
        if !self.is_punct(",") {
            return Ok(first);
        }
        let mut items = Vec::with_capacity_in(2, self.alloc);
        items.push(first);
        while self.is_punct(",") {
            self.pos += 1;
            if self.is_kw("in") || self.is_punct(":") {
                break;
            }
            items.push(self.postfix()?);
        }
        Ok(Expr::Tuple(items))
    }

    /// The types an `except` clause names: one expression, or several separated by commas
    /// without parentheses (PEP 758, Python 3.14), read as a tuple.
    fn except_types(&mut self) -> PResult<Expr<'src, A>> {
        let first = self.expr()?;
        if !self.is_punct(",") {
            return Ok(first);
        }
        let mut types = Vec::with_capacity_in(2, self.alloc);
        types.push(first);
        while self.is_punct(",") {
            self.pos += 1;
            types.push(self.expr()?);
        }
        Ok(Expr::Tuple(types))
    }

    fn try_stmt(&mut self, col: usize) -> PResult<StmtKind<'src, A>> {
        self.pos += 1;
        let body = self.suite(col)?;
        let mut handlers = Vec::new_in(self.alloc);
        while self.at_clause(col, "except") {
            self.pos += 1;
            if self.is_punct("*") {
                self.pos += 1;
            }
            let ty = if self.is_punct(":") {
                None
            } else {
                Some(self.except_types()?)
            };
            let name = if self.is_kw("as") {
                self.pos += 1;
                Some(self.expect_name()?)
            } else {
                None
            };
            let handler_body = self.suite(col)?;
            handlers.push(Handler {
                ty,
                name,
                body: handler_body,
            });
        }
        let orelse = self.else_clause(col)?;
        let finalbody = if self.at_clause(col, "finally") {
            self.pos += 1;
            self.suite(col)?
        } else {
            Vec::new_in(self.alloc)
        };
        Ok(StmtKind::Try {
            body,
            handlers,
            orelse,
            finalbody,
        })
    }

    fn with_stmt(&mut self, col: usize) -> PResult<StmtKind<'src, A>> {
        self.pos += 1;
        let mut items = Vec::with_capacity_in(1, self.alloc);
        loop {
            let context = self.expr()?;
            let target = if self.is_kw("as") {
                self.pos += 1;
                Some(self.postfix()?)
            } else {
                None
            };
            items.push((context, target));
            if self.is_punct(",") {
                self.pos += 1;
            } else {
                break;
            }
        }
        let body = self.suite(col)?;
        Ok(StmtKind::With { items, body })
    }

    fn decorated(&mut self, col: usize) -> PResult<StmtKind<'src, A>> {
        let mut decorators = Vec::with_capacity_in(1, self.alloc);
        while self.is_punct("@") {
            self.pos += 1;
            decorators.push(self.expr()?);
            if !self.at_line_end() {
                return Err("expected the end of a decorator line".to_owned());
            }
        }
        if self.is_kw("async") && self.is_kw_at(1, "def") {
            self.pos += 1;
        }
        if self.is_kw("def") {
            Ok(StmtKind::FuncDef(self.func_def(col, decorators)?))
        } else if self.is_kw("class") {
            self.class_def(col)
        } else {
            Err("a decorator must be followed by a def or a class".to_owned())
        }
    }

    fn func_def(
        &mut self,
        col: usize,
        decorators: Vec<Expr<'src, A>, A>,
    ) -> PResult<FuncDef<'src, A>> {
        self.pos += 1;
        let name = self.expect_name()?;
        self.expect_punct("(")?;
        let mut params = Vec::new_in(self.alloc);
        loop {
            if self.is_punct(")") {
                self.pos += 1;
                break;
            }
            let starred = self.is_punct("*") || self.is_punct("**");
            if starred || self.is_punct("/") {
                self.pos += 1;
                if self.is_punct(",") || self.is_punct(")") {
                    if self.is_punct(",") {
                        self.pos += 1;
                    }
                    continue;
                }
            }
            let param = self.expect_name()?;
            if self.is_punct(":") {
                self.pos += 1;
                self.expr()?;
            }
            let default = if self.is_punct("=") {
                self.pos += 1;
                Some(self.expr()?)
            } else {
                None
            };
            params.push(Param {
                name: param,
                default,
                starred,
            });
            if self.is_punct(",") {
                self.pos += 1;
            } else if !self.is_punct(")") {
                return Err(format!("unexpected {} in parameters", self.describe()));
            }
        }
        if self.is_punct("->") {
            self.pos += 1;
            self.expr()?;
        }
        let body = self.suite(col)?;
        Ok(FuncDef {
            name,
            params,
            decorators,
            body,
        })
    }

    fn class_def(&mut self, col: usize) -> PResult<StmtKind<'src, A>> {
        self.pos += 1;
        let name = self.expect_name()?;
        let mut bases = Vec::new_in(self.alloc);
        if self.is_punct("(") {
            self.pos += 1;
            for arg in self.arguments()? {
                if let Arg::Pos(base) = arg {
                    bases.push(base);
                }
            }
        }
        let body = self.suite(col)?;
        Ok(StmtKind::ClassDef(ClassDef { name, bases, body }))
    }

    /// `a, b` without brackets (a tuple) or a single expression.
    fn testlist(&mut self) -> PResult<Expr<'src, A>> {
        let first = self.expr()?;
        if !self.is_punct(",") {
            return Ok(first);
        }
        let mut items = Vec::with_capacity_in(2, self.alloc);
        items.push(first);
        while self.is_punct(",") {
            self.pos += 1;
            if self.at_line_end() || self.is_punct("=") || self.is_punct(")") {
                break;
            }
            items.push(self.expr()?);
        }
        Ok(Expr::Tuple(items))
    }

    fn expr(&mut self) -> PResult<Expr<'src, A>> {
        self.guarded(|parser| {
            if parser.is_kw("lambda") {
                return parser.lambda();
            }
            let body = parser.or_test()?;
            if parser.is_kw("if") && !parser.at_line_end() {
                parser.pos += 1;
                let test = parser.or_test()?;
                parser.expect_kw("else")?;
                let orelse = parser.expr()?;
                return Ok(Expr::IfExp(
                    parser.boxed(test),
                    parser.boxed(body),
                    parser.boxed(orelse),
                ));
            }
            Ok(body)
        })
    }

    fn lambda(&mut self) -> PResult<Expr<'src, A>> {
        let from = self.pos;
        self.pos += 1;
        let mut depth = 0_usize;
        while let Some(tok) = self.tok() {
            match tok {
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") => depth = depth.saturating_sub(1),
                Tok::Punct(":") if depth == 0 => break,
                _ => {}
            }
            if self.at_line_end() && depth == 0 {
                break;
            }
            self.pos += 1;
        }
        self.expect_punct(":")?;
        self.expr()?;
        Ok(Expr::Other(Cow::Borrowed(self.source_since(from))))
    }

    fn or_test(&mut self) -> PResult<Expr<'src, A>> {
        let mut left = self.and_test()?;
        while self.is_kw("or") && !self.at_line_end() {
            self.pos += 1;
            let right = self.and_test()?;
            left = Expr::Binary(self.boxed(left), BinOp::Or, self.boxed(right));
        }
        Ok(left)
    }

    fn and_test(&mut self) -> PResult<Expr<'src, A>> {
        let mut left = self.not_test()?;
        while self.is_kw("and") && !self.at_line_end() {
            self.pos += 1;
            let right = self.not_test()?;
            left = Expr::Binary(self.boxed(left), BinOp::And, self.boxed(right));
        }
        Ok(left)
    }

    fn not_test(&mut self) -> PResult<Expr<'src, A>> {
        if self.is_kw("not") {
            self.pos += 1;
            let operand = self.guarded(Self::not_test)?;
            return Ok(Expr::Unary(UnOp::Not, self.boxed(operand)));
        }
        self.comparison()
    }

    fn comparison(&mut self) -> PResult<Expr<'src, A>> {
        let mut left = self.bitwise()?;
        loop {
            let (op, width) = match self.op_tok() {
                Some(Tok::Punct("==")) => (BinOp::Eq, 1),
                Some(Tok::Punct("!=")) => (BinOp::Ne, 1),
                Some(Tok::Punct("<")) => (BinOp::Lt, 1),
                Some(Tok::Punct("<=")) => (BinOp::Le, 1),
                Some(Tok::Punct(">")) => (BinOp::Gt, 1),
                Some(Tok::Punct(">=")) => (BinOp::Ge, 1),
                Some(Tok::Ident("in")) => (BinOp::In, 1),
                Some(Tok::Ident("not")) if self.is_kw_at(1, "in") => (BinOp::NotIn, 2),
                Some(Tok::Ident("is")) if self.is_kw_at(1, "not") => (BinOp::IsNot, 2),
                Some(Tok::Ident("is")) => (BinOp::Is, 1),
                _ => break,
            };
            self.pos += width;
            let right = self.bitwise()?;
            left = Expr::Binary(self.boxed(left), op, self.boxed(right));
        }
        Ok(left)
    }

    /// `| ^ & << >>`: read, but kept as source.
    fn bitwise(&mut self) -> PResult<Expr<'src, A>> {
        let from = self.pos;
        let mut left = self.arith()?;
        while matches!(
            self.op_tok(),
            Some(Tok::Punct("|" | "^" | "&" | "<<" | ">>"))
        ) {
            self.pos += 1;
            self.arith()?;
            left = Expr::Other(Cow::Borrowed(self.source_since(from)));
        }
        Ok(left)
    }

    fn arith(&mut self) -> PResult<Expr<'src, A>> {
        let mut left = self.term()?;
        loop {
            let op = match self.op_tok() {
                Some(Tok::Punct("+")) => BinOp::Add,
                Some(Tok::Punct("-")) => BinOp::Sub,
                _ => break,
            };
            self.pos += 1;
            let right = self.term()?;
            left = Expr::Binary(self.boxed(left), op, self.boxed(right));
        }
        Ok(left)
    }

    fn term(&mut self) -> PResult<Expr<'src, A>> {
        let from = self.pos;
        let mut left = self.factor()?;
        loop {
            let op = match self.op_tok() {
                Some(Tok::Punct("*")) => BinOp::Mul,
                Some(Tok::Punct("/")) => BinOp::Div,
                Some(Tok::Punct("//")) => BinOp::FloorDiv,
                Some(Tok::Punct("%")) => BinOp::Mod,
                Some(Tok::Punct("@")) => BinOp::Other,
                _ => break,
            };
            self.pos += 1;
            let right = self.factor()?;
            left = if op == BinOp::Other {
                Expr::Other(Cow::Borrowed(self.source_since(from)))
            } else {
                Expr::Binary(self.boxed(left), op, self.boxed(right))
            };
        }
        Ok(left)
    }

    fn factor(&mut self) -> PResult<Expr<'src, A>> {
        let op = match self.tok() {
            Some(Tok::Punct("-")) => Some(UnOp::Neg),
            Some(Tok::Punct("+")) => Some(UnOp::Pos),
            Some(Tok::Punct("~")) => None,
            _ => return self.power(),
        };
        let from = self.pos;
        self.pos += 1;
        let operand = self.guarded(Self::factor)?;
        Ok(match op {
            Some(op) => Expr::Unary(op, self.boxed(operand)),
            None => Expr::Other(Cow::Borrowed(self.source_since(from))),
        })
    }

    fn power(&mut self) -> PResult<Expr<'src, A>> {
        let from = self.pos;
        if self.is_kw("await") {
            self.pos += 1;
        }
        let base = self.postfix()?;
        if matches!(self.op_tok(), Some(Tok::Punct("**"))) {
            self.pos += 1;
            self.guarded(Self::factor)?;
            return Ok(Expr::Other(Cow::Borrowed(self.source_since(from))));
        }
        Ok(base)
    }

    /// An atom with its attribute, call and subscript trailers.
    fn postfix(&mut self) -> PResult<Expr<'src, A>> {
        let from = self.pos;
        let mut value = self.atom()?;
        loop {
            if self.is_punct(".") {
                self.pos += 1;
                let name = match self.tok() {
                    Some(Tok::Ident(word)) => *word,
                    _ => return Err(format!("expected a name but found {}", self.describe())),
                };
                self.pos += 1;
                value = Expr::Attr(self.boxed(value), name);
            } else if self.is_punct("(") && !self.at_line_end() {
                self.pos += 1;
                let args = self.guarded(Self::arguments)?;
                value = Expr::Call(self.boxed(value), args);
            } else if self.is_punct("[") && !self.at_line_end() {
                self.pos += 1;
                value = self.guarded(|p| p.subscript(value, from))?;
            } else {
                break;
            }
        }
        Ok(value)
    }

    /// The inside of `value[...]`; the `[` is read.
    fn subscript(&mut self, value: Expr<'src, A>, from: usize) -> PResult<Expr<'src, A>> {
        let index = self.slice_or_expr()?;
        if self.is_punct(":") {
            self.skip_to_close();
            self.expect_punct("]")?;
            return Ok(Expr::Other(Cow::Borrowed(self.source_since(from))));
        }
        let index = if self.is_punct(",") {
            let mut items = Vec::with_capacity_in(2, self.alloc);
            items.push(index);
            while self.is_punct(",") {
                self.pos += 1;
                if self.is_punct("]") {
                    break;
                }
                items.push(self.slice_or_expr()?);
            }
            Expr::Tuple(items)
        } else {
            index
        };
        if self.is_punct(":") {
            self.skip_to_close();
        }
        self.expect_punct("]")?;
        Ok(Expr::Index(self.boxed(value), self.boxed(index)))
    }

    /// An index, or nothing before a `:` of a slice.
    fn slice_or_expr(&mut self) -> PResult<Expr<'src, A>> {
        if self.is_punct(":") {
            return Ok(Expr::Other(Cow::Borrowed("")));
        }
        self.expr()
    }

    /// Skips to the bracket that closes the one the cursor is inside.
    fn skip_to_close(&mut self) {
        let mut depth = 0_usize;
        while let Some(tok) = self.tok() {
            match tok {
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                }
                _ => {}
            }
            self.pos += 1;
        }
    }

    /// The arguments of a call; the `(` is read, the `)` is read here.
    fn arguments(&mut self) -> PResult<Vec<Arg<'src, A>, A>> {
        let mut args = Vec::new_in(self.alloc);
        loop {
            if self.is_punct(")") {
                self.pos += 1;
                return Ok(args);
            }
            let from = self.pos;
            if self.is_punct("*") || self.is_punct("**") {
                self.pos += 1;
                self.expr()?;
                args.push(Arg::Spread(self.source_since(from)));
            } else if matches!(self.tok(), Some(Tok::Ident(_)))
                && self.peek_at(1).is_some_and(|token| token.is_punct("="))
            {
                let name = self.expect_name()?;
                self.pos += 1;
                let value = self.expr()?;
                args.push(Arg::Kw(name, value));
            } else {
                let value = self.expr()?;
                if self.is_kw("for") || self.is_kw("async") {
                    self.skip_to_close();
                    args.push(Arg::Pos(Expr::Other(Cow::Borrowed(
                        self.source_since(from),
                    ))));
                } else {
                    args.push(Arg::Pos(value));
                }
            }
            if self.is_punct(",") {
                self.pos += 1;
            } else if !self.is_punct(")") {
                return Err(format!(
                    "expected `,` or `)` in a call but found {}",
                    self.describe()
                ));
            }
        }
    }

    fn atom(&mut self) -> PResult<Expr<'src, A>> {
        let Some(token) = self.peek() else {
            return Err("expected an expression but found the end of the file".to_owned());
        };
        let (start, end) = (token.start, token.end);
        let from = self.pos;
        match &token.tok {
            Tok::Ident(word) => match *word {
                "True" => {
                    self.pos += 1;
                    Ok(Expr::Bool(true))
                }
                "False" => {
                    self.pos += 1;
                    Ok(Expr::Bool(false))
                }
                "None" => {
                    self.pos += 1;
                    Ok(Expr::None)
                }
                word if RESERVED.contains(&word) => {
                    Err(format!("expected an expression but found `{word}`"))
                }
                word => {
                    self.pos += 1;
                    Ok(Expr::Name(word))
                }
            },
            Tok::Num(_) => {
                let raw = self.src.get(start..end).unwrap_or_default();
                let text = if raw.contains('_') {
                    Cow::Owned(raw.replace('_', ""))
                } else {
                    Cow::Borrowed(raw)
                };
                self.pos += 1;
                let bytes = text.as_bytes();
                let is_hex =
                    bytes.len() >= 2 && bytes[0] == b'0' && matches!(bytes[1], b'x' | b'X');
                let float = !is_hex && bytes.iter().any(|b| matches!(b, b'.' | b'e' | b'E'));
                Ok(Expr::Num { text, float })
            }
            Tok::Str(_) | Tok::Interpolated(_) => self.string(),
            Tok::Punct("(") => {
                self.pos += 1;
                self.guarded(|p| p.parenthesized(from))
            }
            Tok::Punct("[") => {
                self.pos += 1;
                self.guarded(|p| p.list(from))
            }
            Tok::Punct("{") => {
                self.pos += 1;
                self.guarded(|p| p.dict(from))
            }
            Tok::Punct("...") => {
                self.pos += 1;
                Ok(Expr::Other(Cow::Borrowed("...")))
            }
            _ => Err(format!("unexpected {}", self.describe())),
        }
    }

    fn parenthesized(&mut self, from: usize) -> PResult<Expr<'src, A>> {
        if self.is_punct(")") {
            self.pos += 1;
            return Ok(Expr::Tuple(Vec::new_in(self.alloc)));
        }
        let first = self.expr()?;
        if self.is_kw("for") || self.is_kw("async") {
            self.skip_to_close();
            self.expect_punct(")")?;
            return Ok(Expr::Other(Cow::Borrowed(self.source_since(from))));
        }
        if self.is_punct(",") {
            let mut items = Vec::with_capacity_in(2, self.alloc);
            items.push(first);
            while self.is_punct(",") {
                self.pos += 1;
                if self.is_punct(")") {
                    break;
                }
                items.push(self.expr()?);
            }
            self.expect_punct(")")?;
            return Ok(Expr::Tuple(items));
        }
        self.expect_punct(")")?;
        Ok(first)
    }

    fn list(&mut self, from: usize) -> PResult<Expr<'src, A>> {
        let mut items = Vec::new_in(self.alloc);
        loop {
            if self.is_punct("]") {
                self.pos += 1;
                return Ok(Expr::List(items));
            }
            items.push(self.expr()?);
            if self.is_kw("for") || self.is_kw("async") {
                self.skip_to_close();
                self.expect_punct("]")?;
                return Ok(Expr::Other(Cow::Borrowed(self.source_since(from))));
            }
            if self.is_punct(",") {
                self.pos += 1;
            } else if !self.is_punct("]") {
                return Err(format!("unexpected {} in a list", self.describe()));
            }
        }
    }

    fn dict(&mut self, from: usize) -> PResult<Expr<'src, A>> {
        let mut pairs = Vec::new_in(self.alloc);
        loop {
            if self.is_punct("}") {
                self.pos += 1;
                return Ok(Expr::Dict(pairs));
            }
            if self.is_punct("**") {
                self.skip_to_close();
                self.expect_punct("}")?;
                return Ok(Expr::Other(Cow::Borrowed(self.source_since(from))));
            }
            let key = self.expr()?;
            if !self.is_punct(":") {
                // A set display: kept as source.
                self.skip_to_close();
                self.expect_punct("}")?;
                return Ok(Expr::Other(Cow::Borrowed(self.source_since(from))));
            }
            self.pos += 1;
            let value = self.expr()?;
            if self.is_kw("for") || self.is_kw("async") {
                self.skip_to_close();
                self.expect_punct("}")?;
                return Ok(Expr::Other(Cow::Borrowed(self.source_since(from))));
            }
            pairs.push((key, value));
            if self.is_punct(",") {
                self.pos += 1;
            } else if !self.is_punct("}") {
                return Err(format!("unexpected {} in a dict", self.describe()));
            }
        }
    }

    /// One or more adjacent string literals, plain or f-strings.
    fn string(&mut self) -> PResult<Expr<'src, A>> {
        // Fast path: a single plain string literal without adjacent literals needs zero allocations.
        if let Some(Tok::Str(text)) = self.tok() {
            let next_adjacent = self.peek_at(1).is_some_and(|next| {
                !next.line_start && matches!(next.tok, Tok::Str(_) | Tok::Interpolated(_))
            });
            if !next_adjacent {
                let text = text.clone();
                self.pos += 1;
                return Ok(Expr::Str(text));
            }
        }
        let mut parts: Vec<FPart<'src, A>, A> = Vec::new_in(self.alloc);
        let mut formatted = false;
        let mut first = true;
        while let Some(token) = self.peek() {
            if !first && token.line_start {
                break;
            }
            match &token.tok {
                Tok::Str(text) => push_lit(&mut parts, text.clone()),
                Tok::Interpolated(raw) => {
                    let raw = *raw;
                    formatted = true;
                    for part in parse_fstring(raw, self.depth, self.alloc)? {
                        match part {
                            FPart::Lit(text) => push_lit(&mut parts, text),
                            expr @ FPart::Expr(_) => parts.push(expr),
                        }
                    }
                }
                _ => break,
            }
            first = false;
            self.pos += 1;
        }
        if formatted {
            return Ok(Expr::FStr(parts));
        }
        if parts.len() == 1
            && let Some(FPart::Lit(only)) = parts.pop()
        {
            return Ok(Expr::Str(only));
        }
        let total_len: usize = parts
            .iter()
            .map(|part| match part {
                FPart::Lit(piece) => piece.len(),
                FPart::Expr(_) => 0,
            })
            .sum();
        let mut text = String::with_capacity(total_len);
        for part in parts {
            if let FPart::Lit(piece) = part {
                text.push_str(&piece);
            }
        }
        Ok(Expr::Str(Cow::Owned(text)))
    }
}

/// Appends literal text, joining it to a literal before it.
fn push_lit<'src, A: Allocator>(parts: &mut Vec<FPart<'src, A>, A>, text: Cow<'src, str>) {
    if let Some(FPart::Lit(last)) = parts.last_mut() {
        last.to_mut().push_str(&text);
    } else {
        parts.push(FPart::Lit(text));
    }
}

/// The first line of `source`, for a message.
fn first_line(source: &str) -> &str {
    source.lines().next().unwrap_or_default().trim()
}

/// Splits the source text of an f-string (prefix and quotes included) into
/// literal text and expressions.
fn parse_fstring<'src, A: Allocator + Copy>(
    raw: &'src str,
    depth: usize,
    alloc: A,
) -> PResult<Vec<FPart<'src, A>, A>> {
    const MULTILINE_QUOTE_COUNT: usize = 3;
    const MULTILINE_DELIMITERS_MIN_LEN: usize = MULTILINE_QUOTE_COUNT * 2;
    let quote_at = raw
        .find(['\'', '"'])
        .ok_or_else(|| "an f-string without a quote".to_owned())?;
    let is_raw = raw[..quote_at]
        .bytes()
        .any(|b| b.to_ascii_lowercase() == b'r');
    let rest = &raw[quote_at..];
    let quote = rest.as_bytes().first().copied().unwrap_or(b'"');
    let triple = if quote == b'"' { "\"\"\"" } else { "'''" };
    let width = if rest.starts_with(triple) && rest.len() >= MULTILINE_DELIMITERS_MIN_LEN {
        MULTILINE_QUOTE_COUNT
    } else {
        1
    };
    let body = rest
        .get(width..rest.len().saturating_sub(width))
        .ok_or_else(|| "an f-string that is not closed".to_owned())?;
    let mut parts = Vec::new_in(alloc);
    let mut literal = String::new();
    let bytes = body.as_bytes();
    let mut index = 0;
    while index < body.len() {
        let ch = body[index..].chars().next().unwrap_or_default();
        let ch_len = ch.len_utf8();
        match ch {
            '{' if bytes.get(index + 1) == Some(&b'{') => {
                literal.push('{');
                index += 2;
            }
            '}' if bytes.get(index + 1) == Some(&b'}') => {
                literal.push('}');
                index += 2;
            }
            '{' => {
                if !literal.is_empty() {
                    parts.push(FPart::Lit(Cow::Owned(decode_literal(&literal, is_raw))));
                    literal.clear();
                }
                let (end, text) = brace_expression(body, index + 1)?;
                parts.push(FPart::Expr(parse_expression(text.trim(), depth, alloc)?));
                index = end;
            }
            '\\' if !is_raw => {
                literal.push(ch);
                index += 1;
                if let Some(next) = body[index..].chars().next() {
                    literal.push(next);
                    index += next.len_utf8();
                }
            }
            _ => {
                literal.push(ch);
                index += ch_len;
            }
        }
    }
    if !literal.is_empty() {
        parts.push(FPart::Lit(Cow::Owned(decode_literal(&literal, is_raw))));
    }
    Ok(parts)
}

/// The expression slice of a brace that starts at byte offset `start` (after `{`)
/// and the byte index after the closing `}`. A `!conversion` or `:spec` is skipped.
fn brace_expression(body: &str, start: usize) -> PResult<(usize, &str)> {
    let bytes = body.as_bytes();
    let mut depth = 0_usize;
    let mut index = start;
    let mut expr_end: Option<usize> = None;
    let mut quote: Option<u8> = None;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(open) = quote {
            if byte == open {
                quote = None;
            }
            index += 1;
            continue;
        }
        match byte {
            b'\'' | b'"' => quote = Some(byte),
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b'}' if depth > 0 => depth -= 1,
            b'}' => {
                let end = expr_end.unwrap_or(index);
                return Ok((index + 1, &body[start..end]));
            }
            b'!' if depth == 0 && bytes.get(index + 1) != Some(&b'=') && expr_end.is_none() => {
                expr_end = Some(index);
            }
            b':' if depth == 0 && expr_end.is_none() => expr_end = Some(index),
            _ => {}
        }
        index += 1;
    }
    Err("an f-string brace is never closed".to_owned())
}

/// The text of a literal piece of an f-string with its escapes decoded.
fn decode_literal(text: &str, is_raw: bool) -> String {
    if is_raw || !text.contains('\\') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('0') => out.push('\0'),
            Some('\\') => out.push('\\'),
            Some('\'') => out.push('\''),
            Some('"') => out.push('"'),
            Some('\n') | None => {}
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    out
}
