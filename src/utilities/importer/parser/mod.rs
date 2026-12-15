//! The parser the front ends share: statements and expressions for the subset
//! of JavaScript, TypeScript and Python that browser tests are written in.
//!
//! It reads call chains (`await page.getByRole('button', { name: 'Go' }).click()`),
//! declarations and assignments, arrow and named functions, object and array
//! literals, Python keyword arguments, `with` blocks and decorators. TypeScript
//! type annotations, `as` casts, non-null assertions and generic arguments on
//! calls are read past. Anything else (loops, conditionals, classes, `try`) is
//! kept as one [`StmtKind::Unsupported`] statement with its source span, so the
//! translator can leave it in the output as an unconverted placeholder comment.
//!
//! Recursion is bounded by [`MAX_DEPTH`]: a statement nested deeper than that
//! becomes `Unsupported` instead of exhausting the stack. Skipping a statement
//! is a loop, never recursion.

mod ast;
mod cursor;
#[cfg(test)]
mod tests;

use std::alloc::Allocator;

use super::lexer::{Dialect, Lexed, Tok};
pub(in crate::utilities::importer) use ast::{
    Arg, Expr, FnBody, Function, Param, Pattern, Stmt, StmtKind, format_number,
};
use ast::{
    ArrowBoundary, AsyncMode, BlockDelimiter, COMPOUND_ASSIGN, Declarator, JS_LEVELS, PY_LEVELS,
    TypeSyntax, continues_line, describe_keyword, is_main_check,
};
use cursor::{PResult, Parser};

/// Parses `lexed` into statements. Never fails: what cannot be read becomes
/// [`StmtKind::Unsupported`].
pub(super) fn parse<A: Allocator>(lexed: &Lexed<'_, A>, dialect: Dialect) -> Vec<Stmt> {
    let mut parser = Parser {
        toks: &lexed.tokens,
        pos: 0,
        comments: &lexed.comments,
        cpos: 0,
        dialect,
        depth: 0,
    };
    let mut out = Vec::new();
    match dialect {
        Dialect::Js => parser.js_block(&mut out, BlockDelimiter::Eof),
        Dialect::Python => {
            let indent = parser.peek().map_or(0, |t| t.col);
            parser.py_block(&mut out, indent);
        }
    }
    parser.drain_comments(usize::MAX, &mut out);
    out
}

/// Parses the whole input as one JavaScript expression: a JSON document.
pub(super) fn parse_value<A: Allocator>(lexed: &Lexed<'_, A>) -> Result<Expr, String> {
    let mut parser = Parser {
        toks: &lexed.tokens,
        pos: 0,
        comments: &lexed.comments,
        cpos: 0,
        dialect: Dialect::Js,
        depth: 0,
    };
    let value = parser.expr()?;
    if !parser.at_end() {
        return Err(format!("unexpected {} after the value", parser.describe()));
    }
    Ok(value)
}

impl Parser<'_, '_> {
    fn js_block(&mut self, out: &mut Vec<Stmt>, delimiter: BlockDelimiter) {
        loop {
            let next_start = self.peek().map_or(usize::MAX, |t| t.start);
            self.drain_comments(next_start, out);
            let Some(token) = self.peek() else { break };
            if delimiter == BlockDelimiter::ClosingBrace && token.tok == Tok::Punct("}") {
                break;
            }
            let (line, start) = (token.line, token.start);
            let start_pos = self.pos;
            let kept = out.len();
            if let Err(message) = self.guarded(|p| p.js_statement(out)) {
                out.truncate(kept);
                self.pos = start_pos;
                self.skip_js_statement();
                out.push(Stmt {
                    line,
                    start,
                    end: self.prev_end().max(start),
                    kind: StmtKind::Unsupported(format!(
                        "could not read this statement: {message}"
                    )),
                });
            }
            if self.pos == start_pos {
                self.bump();
            }
            let end = self.prev_end();
            self.skip_comments(end);
        }
    }

    fn js_statement(&mut self, out: &mut Vec<Stmt>) -> PResult<()> {
        let Some(token) = self.peek() else {
            return Ok(());
        };
        let (line, start) = (token.line, token.start);
        // `export` (and `export default`) in front of a statement changes
        // nothing here. A loop, so a run of them cannot recurse.
        while self.is_ident("export") {
            self.bump();
            if self.is_ident("default") {
                self.bump();
            }
            if self.is_punct("{") || self.is_punct("*") {
                self.skip_js_statement();
                out.push(Stmt {
                    line,
                    start,
                    end: self.prev_end(),
                    kind: StmtKind::Ignored,
                });
                return Ok(());
            }
        }
        let Some(token) = self.peek() else {
            return Ok(());
        };
        let kind = match &token.tok {
            Tok::Punct(";") => {
                self.bump();
                return Ok(());
            }
            Tok::Punct("{") => {
                self.bump();
                self.js_block(out, BlockDelimiter::ClosingBrace);
                return self.expect_punct("}");
            }
            Tok::Ident(word) => match *word {
                "import" if !self.is_punct_at(1, "(") && !self.is_punct_at(1, ".") => {
                    self.skip_js_statement();
                    StmtKind::Ignored
                }
                "const" | "let" | "var"
                    if matches!(
                        self.peek_at(1).map(|t| &t.tok),
                        Some(Tok::Ident(_) | Tok::Punct("{" | "["))
                    ) =>
                {
                    self.js_declaration()?
                }
                "function" => {
                    self.bump();
                    self.js_function_decl(start)?
                }
                "async"
                    if self.is_ident_at(1, "function")
                        && !self.peek_at(1).is_some_and(|t| t.nl_before) =>
                {
                    self.bump();
                    self.bump();
                    self.js_function_decl(start)?
                }
                "return" => {
                    self.bump();
                    let value = if self.js_at_statement_end() {
                        None
                    } else {
                        Some(self.expr()?)
                    };
                    self.js_end_statement()?;
                    StmtKind::Return(value)
                }
                "if" | "for" | "while" | "do" | "switch" | "try" | "class" | "with" => {
                    let kw = *word;
                    self.skip_js_compound();
                    StmtKind::Unsupported(describe_keyword(kw).to_owned())
                }
                "throw" | "break" | "continue" | "debugger" => {
                    let kw = *word;
                    self.skip_js_statement();
                    StmtKind::Unsupported(describe_keyword(kw).to_owned())
                }
                "interface" | "enum" | "declare" | "namespace" | "abstract"
                    if matches!(
                        self.peek_at(1).map(|t| &t.tok),
                        Some(Tok::Ident(_) | Tok::Punct("{"))
                    ) =>
                {
                    self.skip_js_compound();
                    StmtKind::Ignored
                }
                "type"
                    if matches!(self.peek_at(1).map(|t| &t.tok), Some(Tok::Ident(_)))
                        && (self.is_punct_at(2, "=") || self.is_punct_at(2, "<")) =>
                {
                    self.skip_js_statement();
                    StmtKind::Ignored
                }
                _ => self.js_expression_statement()?,
            },
            _ => self.js_expression_statement()?,
        };
        let end = self.prev_end();
        out.push(Stmt {
            line,
            start,
            end,
            kind,
        });
        Ok(())
    }

    fn js_at_statement_end(&self) -> bool {
        match self.peek() {
            None => true,
            Some(token) => token.nl_before || matches!(token.tok, Tok::Punct(";" | "}")),
        }
    }

    fn js_end_statement(&mut self) -> PResult<()> {
        if self.is_punct(";") {
            self.bump();
            Ok(())
        } else if self.js_at_statement_end() {
            Ok(())
        } else {
            Err(format!(
                "expected the end of the statement but found {}",
                self.describe()
            ))
        }
    }

    fn js_expression_statement(&mut self) -> PResult<StmtKind> {
        let expr = self.expr()?;
        if self.is_punct("=") {
            self.bump();
            let value = self.expr()?;
            if self.is_punct("=") {
                return Err("chained assignments are not read".to_owned());
            }
            self.js_end_statement()?;
            return Ok(StmtKind::Assign {
                target: expr,
                value,
            });
        }
        if let Some(Tok::Punct(op)) = self.tok() {
            let op = *op;
            if COMPOUND_ASSIGN.contains(&op) {
                self.skip_js_statement();
                return Ok(StmtKind::Unsupported(format!("a `{op}` assignment")));
            }
        }
        self.js_end_statement()?;
        Ok(StmtKind::Expr(expr))
    }

    fn js_declaration(&mut self) -> PResult<StmtKind> {
        self.bump();
        let mut declarators = Vec::new();
        loop {
            let pattern = self.binding_pattern()?;
            if self.is_punct("!") {
                self.bump();
            }
            if self.is_punct(":") {
                self.bump();
                self.skip_type(ArrowBoundary::IncludeArrow);
            }
            let init = if self.is_punct("=") {
                self.bump();
                Some(self.expr()?)
            } else {
                None
            };
            declarators.push(Declarator { pattern, init });
            if self.is_punct(",") {
                self.bump();
                continue;
            }
            break;
        }
        self.js_end_statement()?;
        Ok(StmtKind::Decl(declarators))
    }

    /// A name, or the names an object or array pattern binds.
    fn binding_pattern(&mut self) -> PResult<Pattern> {
        if self.is_punct("{") || self.is_punct("[") {
            let mut names = Vec::new();
            self.collect_pattern_names(&mut names)?;
            Ok(Pattern::Destructure(names))
        } else {
            Ok(Pattern::Name(self.expect_ident()?))
        }
    }

    fn collect_pattern_names(&mut self, names: &mut Vec<String>) -> PResult<()> {
        self.guarded(|parser| {
            let object = parser.is_punct("{");
            let close = if object { "}" } else { "]" };
            parser.bump();
            loop {
                if parser.is_punct(close) {
                    parser.bump();
                    return Ok(());
                }
                if parser.is_punct(",") {
                    parser.bump();
                    continue;
                }
                if parser.is_punct("...") {
                    parser.bump();
                }
                if parser.is_punct("{") || parser.is_punct("[") {
                    parser.collect_pattern_names(names)?;
                } else {
                    let key = match parser.tok() {
                        Some(Tok::Ident(name)) => (*name).to_owned(),
                        Some(Tok::Str(name)) => name.as_ref().to_owned(),
                        _ => return Err(format!("unexpected {} in a pattern", parser.describe())),
                    };
                    parser.bump();
                    if object && parser.is_punct(":") {
                        parser.bump();
                        if parser.is_punct("{") || parser.is_punct("[") {
                            parser.collect_pattern_names(names)?;
                        } else {
                            names.push(parser.expect_ident()?);
                        }
                    } else {
                        names.push(key);
                    }
                }
                if parser.is_punct("=") {
                    parser.bump();
                    parser.expr()?;
                }
                if !parser.is_punct(",") && !parser.is_punct(close) {
                    return Err(format!("unexpected {} in a pattern", parser.describe()));
                }
            }
        })
    }

    fn js_function_decl(&mut self, start: usize) -> PResult<StmtKind> {
        let first = self.pos;
        if self.is_punct("*") {
            return Err("generator functions are not read".to_owned());
        }
        let name = self.expect_ident()?;
        let func = self.js_function_rest(start, first)?;
        Ok(StmtKind::FuncDef {
            name,
            func,
            decorators: Vec::new(),
        })
    }

    /// Parameters, an optional return type and a `{}` body.
    fn js_function_rest(&mut self, start: usize, first: usize) -> PResult<Function> {
        if self.is_punct("<") {
            self.skip_angles();
        }
        let (params, mut typescript) = self.js_params()?;
        if self.is_punct(":") {
            self.bump();
            self.skip_type(ArrowBoundary::IncludeArrow);
            typescript = true;
        }
        if !self.is_punct("{") {
            return Err(format!(
                "expected a function body but found {}",
                self.describe()
            ));
        }
        self.bump();
        let mut body = Vec::new();
        self.js_block(&mut body, BlockDelimiter::ClosingBrace);
        self.expect_punct("}")?;
        Ok(self.function(
            params,
            FnBody::Block(body),
            start,
            first,
            TypeSyntax::from_has_types(typescript),
        ))
    }

    fn function(
        &self,
        params: Vec<Param>,
        body: FnBody,
        start: usize,
        first: usize,
        syntax: TypeSyntax,
    ) -> Function {
        let mut names = Vec::new();
        let mut typescript = syntax == TypeSyntax::TypeScript;
        let tokens = &self.toks[first.min(self.pos)..self.pos];
        for (index, token) in tokens.iter().enumerate() {
            if let Tok::Ident(name) = &token.tok {
                let after_dot =
                    index > 0 && matches!(tokens[index - 1].tok, Tok::Punct("." | "?."));
                if !after_dot {
                    if matches!(*name, "as" | "satisfies") && self.dialect == Dialect::Js {
                        typescript = true;
                    }
                    names.push((*name).to_owned());
                }
            }
        }
        Function {
            params,
            body,
            start,
            end: self.prev_end(),
            names,
            typescript,
        }
    }

    /// `( params )`; also says whether a parameter has a type annotation.
    fn js_params(&mut self) -> PResult<(Vec<Param>, bool)> {
        self.expect_punct("(")?;
        let mut params = Vec::new();
        let mut typescript = false;
        loop {
            if self.is_punct(")") {
                self.bump();
                return Ok((params, typescript));
            }
            if self.is_punct("...") {
                self.bump();
            }
            let param = match self.binding_pattern()? {
                Pattern::Name(name) => Param {
                    name: Some(name),
                    fields: Vec::new(),
                },
                Pattern::Destructure(fields) => Param { name: None, fields },
            };
            params.push(param);
            if self.is_punct("?") {
                self.bump();
                typescript = true;
            }
            if self.is_punct(":") {
                self.bump();
                self.skip_type(ArrowBoundary::IncludeArrow);
                typescript = true;
            }
            if self.is_punct("=") {
                self.bump();
                self.expr()?;
            }
            if self.is_punct(",") {
                self.bump();
            } else if !self.is_punct(")") {
                return Err(format!("unexpected {} in parameters", self.describe()));
            }
        }
    }

    /// Skips one statement: to a `;`, or a line break that is not followed
    /// by a continuation, at the outer bracket level. Always moves forward.
    fn skip_js_statement(&mut self) {
        let first = self.pos;
        let mut open: Vec<&'static str> = Vec::new();
        let mut closed = true;
        while let Some(token) = self.peek() {
            if self.pos > first && open.is_empty() && token.nl_before && !continues_line(&token.tok)
            {
                break;
            }
            match token.tok {
                Tok::Punct("(") => open.push(")"),
                Tok::Punct("[") => open.push("]"),
                Tok::Punct("{") => open.push("}"),
                Tok::Punct(closer @ (")" | "]" | "}")) => match open.last() {
                    // The end of the block around the statement.
                    None => break,
                    Some(expected) if *expected == closer => {
                        open.pop();
                    }
                    // A bracket that does not match: the statement is broken
                    // here, so do not let it swallow the enclosing block.
                    Some(_) => {
                        closed = false;
                        break;
                    }
                },
                Tok::Punct(";") if open.is_empty() => {
                    self.bump();
                    break;
                }
                _ => {}
            }
            self.bump();
            closed = open.is_empty();
        }
        if !closed {
            // Brackets that never close: skip the first line only, rather
            // than the rest of the file.
            self.pos = first;
            self.bump();
            while self.peek().is_some_and(|t| !t.nl_before) {
                self.bump();
            }
        }
        if self.pos == first {
            self.bump();
        }
    }

    /// Skips a compound statement: its header, a `{}` body (or a body that
    /// ends at `;`), and any `else`, `catch` or `finally` parts.
    fn skip_js_compound(&mut self) {
        let is_do = self.is_ident("do");
        loop {
            let first = self.pos;
            let mut depth = 0_usize;
            while let Some(token) = self.peek() {
                match token.tok {
                    Tok::Punct("{") if depth == 0 => {
                        self.skip_balanced();
                        break;
                    }
                    Tok::Punct("(" | "[" | "{") => depth += 1,
                    Tok::Punct(")" | "]" | "}") => {
                        if depth == 0 {
                            break;
                        }
                        depth -= 1;
                    }
                    Tok::Punct(";") if depth == 0 => {
                        self.bump();
                        break;
                    }
                    _ => {}
                }
                self.bump();
            }
            if self.pos == first {
                self.bump();
            }
            if self.is_ident("else") || self.is_ident("catch") || self.is_ident("finally") {
                continue;
            }
            if is_do && self.is_ident("while") {
                self.skip_js_statement();
            }
            break;
        }
    }

    fn py_block(&mut self, out: &mut Vec<Stmt>, indent: usize) {
        while let Some(token) = self.peek() {
            if token.col < indent && token.line_start {
                break;
            }
            let (line, start) = (token.line, token.start);
            self.drain_comments(start, out);
            let start_pos = self.pos;
            let kept = out.len();
            if let Err(message) = self.guarded(|p| p.py_statement(out, indent)) {
                out.truncate(kept);
                self.pos = start_pos;
                self.skip_py_compound(indent);
                out.push(Stmt {
                    line,
                    start,
                    end: self.prev_end().max(start),
                    kind: StmtKind::Unsupported(format!(
                        "could not read this statement: {message}"
                    )),
                });
            }
            if self.pos == start_pos {
                self.bump();
            }
            let end = self.prev_end();
            self.skip_comments(end);
        }
    }

    fn py_statement(&mut self, out: &mut Vec<Stmt>, indent: usize) -> PResult<()> {
        let Some(token) = self.peek() else {
            return Ok(());
        };
        let (line, start) = (token.line, token.start);
        let word = match &token.tok {
            Tok::Ident(word) => *word,
            Tok::Punct("@") => "@",
            _ => "",
        };
        let kind = match word {
            "import" | "from" => {
                self.skip_py_line();
                StmtKind::Ignored
            }
            "@" => {
                let mut decorators = Vec::new();
                while self.is_punct("@") {
                    self.bump();
                    decorators.push(self.expr()?);
                    if !self.at_line_end() {
                        return Err("expected the end of a decorator line".to_owned());
                    }
                }
                if self.is_ident("def") {
                    self.py_def(decorators, indent, start)?
                } else if self.is_ident("async") && self.is_ident_at(1, "def") {
                    self.bump();
                    self.py_def(decorators, indent, start)?
                } else {
                    self.skip_py_compound(indent);
                    StmtKind::Unsupported("a decorated class".to_owned())
                }
            }
            "def" => self.py_def(Vec::new(), indent, start)?,
            "async" if self.is_ident_at(1, "def") => {
                self.bump();
                self.py_def(Vec::new(), indent, start)?
            }
            "async" if self.is_ident_at(1, "with") => {
                self.bump();
                self.py_with(indent)?
            }
            "with" => self.py_with(indent)?,
            "if" => {
                let save = self.pos;
                self.bump();
                let condition = self.expr();
                if condition.as_ref().is_ok_and(is_main_check) && self.is_punct(":") {
                    self.bump();
                    StmtKind::IfMain(self.py_suite(indent)?)
                } else {
                    self.pos = save;
                    self.skip_py_compound(indent);
                    StmtKind::Unsupported("an if statement".to_owned())
                }
            }
            "class" | "for" | "while" | "try" | "match" | "async"
                if word != "match" || !self.is_punct_at(1, "=") =>
            {
                self.skip_py_compound(indent);
                StmtKind::Unsupported(describe_keyword(word).to_owned())
            }
            "assert" => {
                self.bump();
                let test = self.expr()?;
                if self.is_punct(",") {
                    self.bump();
                    self.expr()?;
                }
                StmtKind::Assert(test)
            }
            "return" => {
                self.bump();
                let value = if self.at_line_end() || self.is_punct(";") {
                    None
                } else {
                    Some(self.expr()?)
                };
                StmtKind::Return(value)
            }
            "pass" => {
                self.bump();
                StmtKind::Ignored
            }
            "raise" | "del" | "global" | "nonlocal" | "break" | "continue" | "yield" => {
                self.skip_py_line();
                StmtKind::Unsupported(describe_keyword(word).to_owned())
            }
            _ => self.py_simple_statement()?,
        };
        let end = self.prev_end();
        out.push(Stmt {
            line,
            start,
            end,
            kind,
        });
        if self.is_punct(";") {
            self.bump();
            if !self.at_line_end() {
                // `a; b` on one line: the rest of the line is read by the
                // block loop as the next statement.
                return Ok(());
            }
        }
        if !self.at_line_end() {
            return Err(format!(
                "expected the end of the line but found {}",
                self.describe()
            ));
        }
        Ok(())
    }

    fn py_simple_statement(&mut self) -> PResult<StmtKind> {
        let expr = self.expr()?;
        if self.is_punct("=") {
            self.bump();
            let value = self.expr()?;
            if self.is_punct("=") {
                return Err("chained assignments are not read".to_owned());
            }
            return Ok(StmtKind::Assign {
                target: expr,
                value,
            });
        }
        if self.is_punct(":") {
            // An annotated assignment: `x: int = 1`.
            self.bump();
            let mut depth = 0_usize;
            while let Some(tok) = self.tok() {
                if depth == 0 && (self.at_line_end() || matches!(tok, Tok::Punct("="))) {
                    break;
                }
                match tok {
                    Tok::Punct("(" | "[" | "{") => depth += 1,
                    Tok::Punct(")" | "]" | "}") => depth = depth.saturating_sub(1),
                    _ => {}
                }
                self.bump();
            }
            if self.is_punct("=") {
                self.bump();
                let value = self.expr()?;
                return Ok(StmtKind::Assign {
                    target: expr,
                    value,
                });
            }
            return Ok(StmtKind::Ignored);
        }
        if let Some(Tok::Punct(op)) = self.tok()
            && COMPOUND_ASSIGN.contains(op)
        {
            let op = *op;
            self.skip_py_line();
            return Ok(StmtKind::Unsupported(format!("a `{op}` assignment")));
        }
        Ok(StmtKind::Expr(expr))
    }

    fn py_def(&mut self, decorators: Vec<Expr>, indent: usize, start: usize) -> PResult<StmtKind> {
        let first = self.pos;
        self.bump();
        let name = self.expect_ident()?;
        let params = self.py_params()?;
        if self.is_punct("->") {
            self.bump();
            while !self.at_end() && !self.is_punct(":") && !self.at_line_end() {
                if self.is_punct("[") || self.is_punct("(") {
                    self.skip_balanced();
                } else {
                    self.bump();
                }
            }
        }
        self.expect_punct(":")?;
        let body = self.py_suite(indent)?;
        let func = self.function(params, FnBody::Block(body), start, first, TypeSyntax::Plain);
        Ok(StmtKind::FuncDef {
            name,
            func,
            decorators,
        })
    }

    fn py_params(&mut self) -> PResult<Vec<Param>> {
        self.expect_punct("(")?;
        let mut params = Vec::new();
        loop {
            if self.is_punct(")") {
                self.bump();
                return Ok(params);
            }
            if self.is_punct("*") || self.is_punct("**") || self.is_punct("/") {
                self.bump();
                if self.is_punct(",") || self.is_punct(")") {
                    if self.is_punct(",") {
                        self.bump();
                    }
                    continue;
                }
            }
            let name = self.expect_ident()?;
            params.push(Param {
                name: Some(name),
                fields: Vec::new(),
            });
            if self.is_punct(":") {
                self.bump();
                let mut depth = 0_usize;
                while let Some(tok) = self.tok() {
                    match tok {
                        Tok::Punct("," | ")" | "=") if depth == 0 => break,
                        Tok::Punct("(" | "[" | "{") => depth += 1,
                        Tok::Punct(")" | "]" | "}") => depth = depth.saturating_sub(1),
                        _ => {}
                    }
                    self.bump();
                }
            }
            if self.is_punct("=") {
                self.bump();
                self.expr()?;
            }
            if self.is_punct(",") {
                self.bump();
            } else if !self.is_punct(")") {
                return Err(format!("unexpected {} in parameters", self.describe()));
            }
        }
    }

    fn py_with(&mut self, indent: usize) -> PResult<StmtKind> {
        self.bump();
        let mut items = Vec::new();
        loop {
            let item = self.expr()?;
            let name = if self.is_ident("as") {
                self.bump();
                Some(self.expect_ident()?)
            } else {
                None
            };
            items.push((item, name));
            if self.is_punct(",") {
                self.bump();
                continue;
            }
            break;
        }
        self.expect_punct(":")?;
        let body = self.py_suite(indent)?;
        Ok(StmtKind::With { items, body })
    }

    /// The body after a `:`: the rest of the line, or an indented block.
    fn py_suite(&mut self, header_indent: usize) -> PResult<Vec<Stmt>> {
        let mut body = Vec::new();
        if !self.at_line_end() {
            self.py_statement(&mut body, header_indent)?;
            return Ok(body);
        }
        let Some(token) = self.peek() else {
            return Ok(body);
        };
        if token.col <= header_indent {
            return Ok(body);
        }
        let indent = token.col;
        self.py_block(&mut body, indent);
        Ok(body)
    }

    /// Skips to the start of the next logical line, moving at least one token.
    fn skip_py_line(&mut self) {
        self.bump();
        while !self.at_line_end() {
            self.bump();
        }
    }

    /// Skips a statement with its indented block and any `elif`, `else`,
    /// `except` or `finally` parts.
    fn skip_py_compound(&mut self, indent: usize) {
        loop {
            self.skip_py_line();
            while self.peek().is_some_and(|t| t.col > indent) {
                self.skip_py_line();
            }
            let continues = self.peek().is_some_and(|t| t.col == indent)
                && ["elif", "else", "except", "finally", "case"]
                    .iter()
                    .any(|word| self.is_ident(word));
            if !continues {
                break;
            }
        }
    }

    fn expr(&mut self) -> PResult<Expr> {
        self.guarded(Self::conditional)
    }

    fn conditional(&mut self) -> PResult<Expr> {
        if self.python() && self.is_ident("lambda") {
            while !self.at_end() && !self.is_punct(":") {
                self.bump();
            }
            self.expect_punct(":")?;
            self.expr()?;
            return Ok(Expr::Opaque);
        }
        let test = self.binary(0)?;
        if !self.python() && self.is_punct("?") {
            self.bump();
            self.expr()?;
            self.expect_punct(":")?;
            self.expr()?;
            return Ok(Expr::Opaque);
        }
        if self.python() && !self.at_line_end() && self.is_ident("if") {
            self.bump();
            self.binary(0)?;
            if !self.is_ident("else") {
                return Err("expected `else` in a conditional expression".to_owned());
            }
            self.bump();
            self.expr()?;
            return Ok(Expr::Opaque);
        }
        Ok(test)
    }

    fn binary(&mut self, level: usize) -> PResult<Expr> {
        let levels = if self.python() { PY_LEVELS } else { JS_LEVELS };
        if level >= levels.len() {
            return self.unary();
        }
        if self.python() && level == 2 {
            if self.is_ident("not") && !self.at_line_end() {
                self.bump();
                let operand = self.guarded(|parser| parser.binary(level))?;
                return Ok(Expr::Unary {
                    op: "not",
                    operand: Box::new(operand),
                });
            }
            return self.binary(level + 1);
        }
        let mut left = self.binary(level + 1)?;
        loop {
            if self.python() && self.at_line_end() {
                break;
            }
            let Some(op) = self.binary_op(levels[level]) else {
                break;
            };
            let right = self.binary(level + 1)?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    /// Consumes a binary operator of this level, if one is next.
    fn binary_op(&mut self, ops: &[&'static str]) -> Option<&'static str> {
        let word = match self.tok()? {
            Tok::Punct(punct) => *punct,
            Tok::Ident(name) => match *name {
                "in" => "in",
                "instanceof" => "instanceof",
                "or" => "or",
                "and" => "and",
                "is" => "is",
                "not" if self.python() && self.is_ident_at(1, "in") => "not in",
                _ => return None,
            },
            _ => return None,
        };
        let op = ops.iter().copied().find(|op| {
            *op == word || (*op == "is not" && word == "is" && self.is_ident_at(1, "not"))
        })?;
        match op {
            "not in" | "is not" => {
                self.bump();
                self.bump();
            }
            _ => self.bump(),
        }
        Some(op)
    }

    fn unary(&mut self) -> PResult<Expr> {
        self.guarded(|parser| {
            let op = match parser.tok() {
                Some(Tok::Punct(op @ ("!" | "-" | "+" | "~")))
                    if !(parser.python() && *op == "!") =>
                {
                    Some(*op)
                }
                Some(Tok::Ident(word)) if !parser.python() => match *word {
                    "typeof" => Some("typeof"),
                    "void" => Some("void"),
                    "delete" => Some("delete"),
                    _ => None,
                },
                _ => None,
            };
            if let Some(op) = op {
                parser.bump();
                let operand = parser.unary()?;
                return Ok(Expr::Unary {
                    op,
                    operand: Box::new(operand),
                });
            }
            if parser.is_ident("await") {
                parser.bump();
                return Ok(Expr::Await(Box::new(parser.unary()?)));
            }
            if !parser.python() && (parser.is_punct("++") || parser.is_punct("--")) {
                parser.bump();
                parser.unary()?;
                return Ok(Expr::Opaque);
            }
            if !parser.python() && parser.is_ident("new") {
                parser.bump();
                let callee = parser.primary()?;
                let mut callee = callee;
                while parser.is_punct(".") {
                    parser.bump();
                    let property = parser.expect_ident()?;
                    callee = Expr::Member {
                        object: Box::new(callee),
                        property,
                    };
                }
                let args = if parser.is_punct("(") {
                    parser.call_args()?
                } else {
                    Vec::new()
                };
                let made = Expr::New {
                    callee: Box::new(callee),
                    args,
                };
                return parser.postfix_from(made);
            }
            let primary = parser.primary()?;
            parser.postfix_from(primary)
        })
    }

    fn postfix_from(&mut self, mut expr: Expr) -> PResult<Expr> {
        loop {
            if self.python() && self.at_line_end() {
                break;
            }
            let Some(token) = self.peek() else { break };
            match &token.tok {
                Tok::Punct("." | "?.") => {
                    self.bump();
                    if self.is_punct("(") {
                        let args = self.call_args()?;
                        expr = Expr::Call {
                            callee: Box::new(expr),
                            args,
                        };
                    } else if self.is_punct("[") {
                        expr = self.index(expr)?;
                    } else {
                        let property = match self.tok() {
                            Some(Tok::Ident(name)) => *name,
                            _ => {
                                return Err(format!(
                                    "expected a property name but found {}",
                                    self.describe()
                                ));
                            }
                        };
                        self.bump();
                        expr = Expr::Member {
                            object: Box::new(expr),
                            property: property.to_owned(),
                        };
                    }
                }
                Tok::Punct("(") => {
                    let args = self.call_args()?;
                    expr = Expr::Call {
                        callee: Box::new(expr),
                        args,
                    };
                }
                Tok::Punct("[") if !token.nl_before || self.python() => {
                    expr = self.index(expr)?;
                }
                Tok::Punct("!") if !self.python() && !token.nl_before => {
                    // A TypeScript non-null assertion.
                    self.bump();
                }
                Tok::Punct("++" | "--") if !self.python() && !token.nl_before => {
                    self.bump();
                    expr = Expr::Opaque;
                }
                Tok::Ident(word)
                    if !self.python()
                        && !token.nl_before
                        && matches!(*word, "as" | "satisfies") =>
                {
                    self.bump();
                    self.skip_type(ArrowBoundary::IncludeArrow);
                }
                Tok::Punct("<") if !self.python() => match self.generic_call_end() {
                    Some(open) => self.pos = open,
                    None => break,
                },
                _ => break,
            }
        }
        Ok(expr)
    }

    fn index(&mut self, object: Expr) -> PResult<Expr> {
        self.expect_punct("[")?;
        let index = self.expr()?;
        if !self.is_punct("]") {
            return Err(format!("expected `]` but found {}", self.describe()));
        }
        self.bump();
        Ok(Expr::Index {
            object: Box::new(object),
            index: Box::new(index),
        })
    }

    fn call_args(&mut self) -> PResult<Vec<Arg>> {
        self.expect_punct("(")?;
        let mut args = Vec::new();
        loop {
            if self.is_punct(")") {
                self.bump();
                return Ok(args);
            }
            let spread = if self.python() {
                self.is_punct("*") || self.is_punct("**")
            } else {
                self.is_punct("...")
            };
            if spread {
                self.bump();
                self.expr()?;
                args.push(Arg::Spread);
            } else if self.python()
                && matches!(self.tok(), Some(Tok::Ident(_)))
                && self.is_punct_at(1, "=")
            {
                let name = self.expect_ident()?;
                self.bump();
                args.push(Arg::Kw(name, self.expr()?));
            } else {
                args.push(Arg::Pos(self.expr()?));
            }
            if self.python() && self.is_ident("for") {
                return Err("generator expressions are not read".to_owned());
            }
            if self.is_punct(",") {
                self.bump();
            } else if !self.is_punct(")") {
                return Err(format!("expected `,` or `)` but found {}", self.describe()));
            }
        }
    }

    fn primary(&mut self) -> PResult<Expr> {
        let Some(token) = self.peek() else {
            return Err("unexpected end of the file".to_owned());
        };
        let start = token.start;
        match &token.tok {
            Tok::Ident(name) => {
                let name = *name;
                self.ident_primary(name, start)
            }
            Tok::Str(value) => {
                let value = value.as_ref().to_owned();
                self.bump();
                Ok(Expr::Str(value))
            }
            Tok::Interpolated(_) => {
                self.bump();
                Ok(Expr::Interpolated)
            }
            Tok::Num(value) => {
                let value = *value;
                self.bump();
                Ok(Expr::Num(value))
            }
            Tok::Regex { pattern, flags } => {
                let pattern = (*pattern).to_owned();
                let flags = (*flags).to_owned();
                self.bump();
                Ok(Expr::Regex { pattern, flags })
            }
            Tok::Punct("(") => {
                if !self.python() && self.is_arrow_parens(self.pos) {
                    return self.arrow(AsyncMode::Sync, start);
                }
                self.bump();
                if self.is_punct(")") {
                    self.bump();
                    return Ok(Expr::Opaque);
                }
                let inner = self.expr()?;
                if self.is_punct(",") {
                    // A tuple or a comma expression.
                    while !self.at_end() && !self.is_punct(")") {
                        if self.is_punct("(") || self.is_punct("[") || self.is_punct("{") {
                            self.skip_balanced();
                        } else {
                            self.bump();
                        }
                    }
                    self.expect_punct(")")?;
                    return Ok(Expr::Opaque);
                }
                if self.python() && self.is_ident("for") {
                    return Err("generator expressions are not read".to_owned());
                }
                self.expect_punct(")")?;
                Ok(inner)
            }
            Tok::Punct("[") => self.array(),
            Tok::Punct("{") => {
                if self.python() {
                    self.dict()
                } else {
                    self.object()
                }
            }
            _ => Err(format!("unexpected {}", self.describe())),
        }
    }

    fn ident_primary(&mut self, name: &str, start: usize) -> PResult<Expr> {
        let js = !self.python();
        let literal = match name {
            "true" if js => Some(Expr::Bool(true)),
            "false" if js => Some(Expr::Bool(false)),
            "null" if js => Some(Expr::Null),
            "undefined" if js => Some(Expr::Undefined),
            "True" if !js => Some(Expr::Bool(true)),
            "False" if !js => Some(Expr::Bool(false)),
            "None" if !js => Some(Expr::Null),
            _ => None,
        };
        if let Some(literal) = literal {
            self.bump();
            return Ok(literal);
        }
        if js {
            if name == "function" {
                let first = self.pos;
                self.bump();
                if matches!(self.tok(), Some(Tok::Ident(_))) {
                    self.bump();
                }
                let func = self.js_function_rest(start, first)?;
                return Ok(Expr::Function(Box::new(func)));
            }
            if name == "async" {
                let next_same_line = self.peek_at(1).is_some_and(|t| !t.nl_before);
                if next_same_line && self.is_ident_at(1, "function") {
                    let first = self.pos;
                    self.bump();
                    self.bump();
                    if matches!(self.tok(), Some(Tok::Ident(_))) {
                        self.bump();
                    }
                    let func = self.js_function_rest(start, first)?;
                    return Ok(Expr::Function(Box::new(func)));
                }
                if next_same_line
                    && (self.is_arrow_parens(self.pos + 1)
                        || (matches!(self.peek_at(1).map(|t| &t.tok), Some(Tok::Ident(_)))
                            && self.is_punct_at(2, "=>")))
                {
                    return self.arrow(AsyncMode::Async, start);
                }
            }
            if self.is_punct_at(1, "=>") {
                return self.arrow(AsyncMode::Sync, start);
            }
            if name == "class" {
                return Err("class expressions are not read".to_owned());
            }
        }
        self.bump();
        Ok(Expr::Ident(name.to_owned()))
    }

    /// Whether the `(` at `open` starts the parameters of an arrow function.
    fn is_arrow_parens(&self, open: usize) -> bool {
        if !matches!(self.toks.get(open).map(|t| &t.tok), Some(Tok::Punct("("))) {
            return false;
        }
        let Some(close) = self.matching_close(open) else {
            return false;
        };
        match self.toks.get(close + 1).map(|t| &t.tok) {
            Some(Tok::Punct("=>")) => true,
            Some(Tok::Punct(":")) => {
                // Bound lookahead so malformed return-type annotations cannot scan the whole file.
                const ARROW_RETURN_TYPE_LOOKAHEAD: usize = 64;
                let mut depth = 0_usize;
                for token in self
                    .toks
                    .iter()
                    .skip(close + 2)
                    .take(ARROW_RETURN_TYPE_LOOKAHEAD)
                {
                    match token.tok {
                        Tok::Punct("=>") if depth == 0 => return true,
                        Tok::Punct("(" | "[" | "{" | "<") => depth += 1,
                        Tok::Punct(")" | "]" | "}" | ">") => match depth.checked_sub(1) {
                            Some(next_depth) => depth = next_depth,
                            None => return false,
                        },
                        Tok::Punct(";" | ",") if depth == 0 => return false,
                        _ => {}
                    }
                }
                false
            }
            _ => false,
        }
    }

    fn arrow(&mut self, async_mode: AsyncMode, start: usize) -> PResult<Expr> {
        let first = self.pos;
        if async_mode == AsyncMode::Async {
            self.bump();
        }
        let (params, mut typescript) = if self.is_punct("(") {
            self.js_params()?
        } else {
            let name = self.expect_ident()?;
            (
                vec![Param {
                    name: Some(name),
                    fields: Vec::new(),
                }],
                false,
            )
        };
        if self.is_punct(":") {
            self.bump();
            self.skip_type(ArrowBoundary::StopAtArrow);
            typescript = true;
        }
        self.expect_punct("=>")?;
        let body = if self.is_punct("{") {
            self.bump();
            let mut body = Vec::new();
            self.js_block(&mut body, BlockDelimiter::ClosingBrace);
            self.expect_punct("}")?;
            FnBody::Block(body)
        } else {
            FnBody::Expr(Box::new(self.expr()?))
        };
        let func = self.function(
            params,
            body,
            start,
            first,
            TypeSyntax::from_has_types(typescript),
        );
        Ok(Expr::Function(Box::new(func)))
    }

    fn array(&mut self) -> PResult<Expr> {
        self.expect_punct("[")?;
        let mut items = Vec::new();
        loop {
            if self.is_punct("]") {
                self.bump();
                return Ok(Expr::Array(items));
            }
            if self.is_punct(",") {
                self.bump();
                items.push(Expr::Undefined);
                continue;
            }
            if self.is_punct("...") || (self.python() && self.is_punct("*")) {
                self.bump();
                self.expr()?;
                items.push(Expr::Opaque);
            } else {
                items.push(self.expr()?);
            }
            if self.python() && self.is_ident("for") {
                return Err("list comprehensions are not read".to_owned());
            }
            if self.is_punct(",") {
                self.bump();
            } else if !self.is_punct("]") {
                return Err(format!("expected `,` or `]` but found {}", self.describe()));
            }
        }
    }

    fn object(&mut self) -> PResult<Expr> {
        self.expect_punct("{")?;
        let mut entries = Vec::new();
        loop {
            if self.is_punct("}") {
                self.bump();
                return Ok(Expr::Object(entries));
            }
            if self.is_punct("...") {
                self.bump();
                self.expr()?;
                entries.push(("...".to_owned(), Expr::Opaque));
            } else {
                // `get x() {}`, `async x() {}`: a method with a modifier.
                let modifier = matches!(self.tok(), Some(Tok::Ident(w)) if matches!(*w, "get" | "set" | "async"))
                    && matches!(
                        self.peek_at(1).map(|t| &t.tok),
                        Some(Tok::Ident(_) | Tok::Str(_))
                    );
                if modifier {
                    self.bump();
                }
                let key = match self.tok() {
                    Some(Tok::Ident(name)) => {
                        let key = (*name).to_owned();
                        self.bump();
                        key
                    }
                    Some(Tok::Str(name)) => {
                        let key = name.as_ref().to_owned();
                        self.bump();
                        key
                    }
                    Some(Tok::Num(num)) => {
                        let key = format_number(*num);
                        self.bump();
                        key
                    }
                    Some(Tok::Punct("[")) => {
                        self.skip_balanced();
                        "...".to_owned()
                    }
                    _ => return Err(format!("unexpected {} in an object", self.describe())),
                };
                if self.is_punct(":") {
                    self.bump();
                    let value = self.expr()?;
                    entries.push((key, value));
                } else if self.is_punct("(") {
                    let start = self.peek().map_or(0, |t| t.start);
                    let first = self.pos;
                    self.js_function_rest(start, first)?;
                    entries.push((key, Expr::Opaque));
                } else if self.is_punct(",") || self.is_punct("}") {
                    entries.push((key.clone(), Expr::Ident(key)));
                } else {
                    return Err(format!("unexpected {} in an object", self.describe()));
                }
            }
            if self.is_punct(",") {
                self.bump();
            } else if !self.is_punct("}") {
                return Err(format!(
                    "expected `,` or `}}` but found {}",
                    self.describe()
                ));
            }
        }
    }

    fn dict(&mut self) -> PResult<Expr> {
        self.expect_punct("{")?;
        let mut entries = Vec::new();
        loop {
            if self.is_punct("}") {
                self.bump();
                return Ok(Expr::Object(entries));
            }
            if self.is_punct("**") {
                self.bump();
                self.expr()?;
                entries.push(("...".to_owned(), Expr::Opaque));
            } else {
                let key = self.expr()?;
                if self.is_ident("for") {
                    return Err("dict comprehensions are not read".to_owned());
                }
                if !self.is_punct(":") {
                    // A set literal.
                    while !self.at_end() && !self.is_punct("}") {
                        self.bump();
                    }
                    self.expect_punct("}")?;
                    return Ok(Expr::Opaque);
                }
                self.bump();
                let value = self.expr()?;
                let key = match key {
                    Expr::Str(key) => key,
                    _ => "...".to_owned(),
                };
                entries.push((key, value));
            }
            if self.is_punct(",") {
                self.bump();
            } else if !self.is_punct("}") {
                return Err(format!(
                    "expected `,` or `}}` but found {}",
                    self.describe()
                ));
            }
        }
    }
}
