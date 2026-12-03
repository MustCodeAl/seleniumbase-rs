use super::super::lexer::{Comment, Dialect, Tok, Token};
use super::ast::{ArrowBoundary, MAX_DEPTH, Stmt, StmtKind, short};

pub(super) type PResult<T> = Result<T, String>;

pub(super) struct Parser<'a> {
    pub(super) toks: &'a [Token],
    pub(super) pos: usize,
    pub(super) comments: &'a [Comment],
    pub(super) cpos: usize,
    pub(super) dialect: Dialect,
    pub(super) depth: usize,
}

impl Parser<'_> {
    // ------------------------------------------------------------------
    // Tokens
    // ------------------------------------------------------------------

    pub(super) fn peek(&self) -> Option<&Token> {
        self.toks.get(self.pos)
    }

    pub(super) fn peek_at(&self, offset: usize) -> Option<&Token> {
        self.toks.get(self.pos + offset)
    }

    pub(super) fn tok(&self) -> Option<&Tok> {
        self.peek().map(|t| &t.tok)
    }

    pub(super) fn is_punct(&self, p: &str) -> bool {
        matches!(self.tok(), Some(Tok::Punct(q)) if *q == p)
    }

    pub(super) fn is_punct_at(&self, offset: usize, p: &str) -> bool {
        matches!(self.peek_at(offset).map(|t| &t.tok), Some(Tok::Punct(q)) if *q == p)
    }

    pub(super) fn is_ident(&self, name: &str) -> bool {
        matches!(self.tok(), Some(Tok::Ident(n)) if n == name)
    }

    pub(super) fn is_ident_at(&self, offset: usize, name: &str) -> bool {
        matches!(self.peek_at(offset).map(|t| &t.tok), Some(Tok::Ident(n)) if n == name)
    }

    pub(super) fn bump(&mut self) {
        if self.pos < self.toks.len() {
            self.pos += 1;
        }
    }

    pub(super) fn at_end(&self) -> bool {
        self.pos >= self.toks.len()
    }

    /// Python: the logical line ends here.
    pub(super) fn at_line_end(&self) -> bool {
        self.peek().is_none_or(|t| t.line_start)
    }

    pub(super) fn python(&self) -> bool {
        self.dialect == Dialect::Python
    }

    pub(super) fn prev_end(&self) -> usize {
        self.pos
            .checked_sub(1)
            .and_then(|i| self.toks.get(i))
            .map_or(0, |t| t.end)
    }

    pub(super) fn expect_punct(&mut self, p: &str) -> PResult<()> {
        if self.is_punct(p) {
            self.bump();
            Ok(())
        } else {
            Err(format!("expected `{p}` but found {}", self.describe()))
        }
    }

    pub(super) fn expect_ident(&mut self) -> PResult<String> {
        match self.tok() {
            Some(Tok::Ident(name)) => {
                let name = name.clone();
                self.bump();
                Ok(name)
            }
            _ => Err(format!("expected a name but found {}", self.describe())),
        }
    }

    /// The current token, for an error message.
    pub(super) fn describe(&self) -> String {
        match self.tok() {
            None => "the end of the file".to_owned(),
            Some(Tok::Ident(name)) => format!("`{}`", short(name)),
            Some(Tok::Punct(p)) => format!("`{p}`"),
            Some(Tok::Str(_) | Tok::Interpolated(_)) => "a string".to_owned(),
            Some(Tok::Num(_)) => "a number".to_owned(),
            Some(Tok::Regex { .. }) => "a regular expression".to_owned(),
        }
    }

    /// Skips the bracketed group starting at the current opener. A loop with
    /// a counter, so any nesting is fine.
    pub(super) fn skip_balanced(&mut self) {
        let mut depth = 0_usize;
        while let Some(tok) = self.tok() {
            match tok {
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        self.bump();
                        return;
                    }
                }
                _ => {}
            }
            self.bump();
        }
    }

    /// The index of the token that closes the group opened at `open`.
    pub(super) fn matching_close(&self, open: usize) -> Option<usize> {
        let mut depth = 0_usize;
        for (index, token) in self.toks.iter().enumerate().skip(open) {
            match token.tok {
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(index);
                    }
                }
                _ => {}
            }
        }
        None
    }

    // ------------------------------------------------------------------
    // Comments
    // ------------------------------------------------------------------

    /// Turns the comments before byte `before` into statements.
    pub(super) fn drain_comments(&mut self, before: usize, out: &mut Vec<Stmt>) {
        while let Some(comment) = self.comments.get(self.cpos) {
            if comment.start >= before {
                break;
            }
            out.push(Stmt {
                line: comment.line,
                start: comment.start,
                end: comment.start,
                kind: StmtKind::Comment(comment.text.clone()),
            });
            self.cpos += 1;
        }
    }

    /// Drops the comments before byte `before`: they were inside a statement.
    pub(super) fn skip_comments(&mut self, before: usize) {
        while self
            .comments
            .get(self.cpos)
            .is_some_and(|comment| comment.start < before)
        {
            self.cpos += 1;
        }
    }

    // ------------------------------------------------------------------
    // Depth
    // ------------------------------------------------------------------

    pub(super) fn guarded<T>(&mut self, parse: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        self.depth += 1;
        let result = if self.depth > MAX_DEPTH {
            Err(format!("it is nested more than {MAX_DEPTH} levels deep"))
        } else {
            parse(self)
        };
        self.depth -= 1;
        result
    }

    // ------------------------------------------------------------------
    // JavaScript statements
    // ------------------------------------------------------------------

    /// Skips a TypeScript type. With [`ArrowBoundary::StopAtArrow`], a `=>` ends it (the
    /// return type of an arrow function).
    pub(super) fn skip_type(&mut self, boundary: ArrowBoundary) {
        let mut expect_operand = true;
        while let Some(tok) = self.tok() {
            match tok {
                Tok::Punct("(" | "[" | "{") if expect_operand => {
                    self.skip_balanced();
                    expect_operand = false;
                }
                Tok::Punct("[") => self.skip_balanced(),
                Tok::Punct("<") => {
                    self.skip_angles();
                    expect_operand = false;
                }
                Tok::Punct("=>") if boundary == ArrowBoundary::StopAtArrow => break,
                Tok::Punct("|" | "&" | "." | "=>" | "...") => {
                    self.bump();
                    expect_operand = true;
                }
                Tok::Punct("?") if !expect_operand => self.bump(),
                Tok::Punct("-") if expect_operand => self.bump(),
                Tok::Ident(word)
                    if matches!(
                        word.as_str(),
                        "is" | "extends" | "keyof" | "typeof" | "infer" | "readonly" | "unique"
                    ) =>
                {
                    self.bump();
                    expect_operand = true;
                }
                Tok::Ident(_) | Tok::Str(_) | Tok::Num(_) if expect_operand => {
                    self.bump();
                    expect_operand = false;
                }
                _ => break,
            }
        }
    }

    /// Skips `<...>` generic arguments, counting `>>` as two closers.
    pub(super) fn skip_angles(&mut self) {
        let mut depth = 0_i64;
        while let Some(tok) = self.tok() {
            match tok {
                Tok::Punct("<") => depth += 1,
                Tok::Punct(">") => depth -= 1,
                Tok::Punct(">>") => depth -= 2,
                Tok::Punct(">>>") => depth -= 3,
                Tok::Punct("(" | "[" | "{") => {
                    self.skip_balanced();
                    continue;
                }
                Tok::Punct(";" | ")" | "]" | "}") => return,
                _ => {}
            }
            self.bump();
            if depth <= 0 {
                return;
            }
        }
    }

    /// When `<` here opens generic arguments of a call (`f<T>(x)`), the index
    /// of the `(` after them.
    pub(super) fn generic_call_end(&self) -> Option<usize> {
        let mut depth = 0_i64;
        for (offset, token) in self.toks[self.pos..].iter().enumerate().take(64) {
            match &token.tok {
                Tok::Punct("<") => depth += 1,
                Tok::Punct(">") => depth -= 1,
                Tok::Punct(">>") => depth -= 2,
                Tok::Punct(
                    "," | "." | "[" | "]" | "|" | "&" | "{" | "}" | ":" | ";" | "?" | "=>" | "("
                    | ")",
                )
                | Tok::Ident(_)
                | Tok::Str(_)
                | Tok::Num(_) => {}
                _ => return None,
            }
            if depth == 0 {
                let next = self.pos + offset + 1;
                return self
                    .toks
                    .get(next)
                    .is_some_and(|t| t.tok == Tok::Punct("("))
                    .then_some(next);
            }
            if depth < 0 {
                return None;
            }
        }
        None
    }
}
