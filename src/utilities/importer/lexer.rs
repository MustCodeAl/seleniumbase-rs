//! The tokenizer the JavaScript, TypeScript and Python front ends share.
//!
//! It reads the subset of each language that browser scripts are written in:
//! identifiers, every string form (JavaScript single, double and template
//! quotes; Python single, double and triple quotes with `r`, `b`, `u` and `f`
//! prefixes), numbers, regular-expression literals, punctuation and comments.
//! String literals are decoded here, once, so the rest of the importer only
//! ever sees their values. A template literal with `${}` or an f-string with
//! `{}` placeholders is kept as opaque text: it is never decoded or evaluated.
//!
//! The tokenizer is a loop over the input with no recursion, so no input can
//! exhaust the stack here; depth is bounded by the parser.

use std::alloc::{Allocator, Global};
use std::borrow::Cow;
use std::fmt;

/// Which language's rules to read with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Dialect {
    /// JavaScript and TypeScript.
    Js,
    /// Python Playwright scripts.
    Python,
}

/// What a token is.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Tok<'src> {
    /// A name or keyword.
    Ident(&'src str),
    /// A string literal, decoded (borrowed when no escape decoding was needed).
    Str(Cow<'src, str>),
    /// A template literal with `${}` substitutions or an f-string with
    /// placeholders: its source text, never decoded.
    Interpolated(&'src str),
    /// A number literal.
    Num(f64),
    /// A JavaScript regular-expression literal.
    Regex {
        pattern: &'src str,
        flags: &'src str,
    },
    /// Punctuation or an operator.
    Punct(&'static str),
}

/// A token and where it is.
#[derive(Clone, Debug)]
pub(super) struct Token<'src> {
    pub(super) tok: Tok<'src>,
    /// 1-based line of the first character.
    pub(super) line: usize,
    /// 0-based column of the first character, with tabs to the next multiple
    /// of 8 (Python's rule), for indentation.
    pub(super) col: usize,
    /// Byte offset of the first character.
    pub(super) start: usize,
    /// Byte offset after the last character.
    pub(super) end: usize,
    /// A line break comes between this token and the one before it.
    pub(super) nl_before: bool,
    /// Python only: this token starts a logical line (it follows a line break
    /// outside brackets that was not escaped with a backslash).
    pub(super) line_start: bool,
}

impl Token<'_> {
    pub(super) fn is_punct(&self, punct: &str) -> bool {
        matches!(self.tok, Tok::Punct(found) if found == punct)
    }

    pub(super) fn is_ident(&self, name: &str) -> bool {
        matches!(self.tok, Tok::Ident(found) if found == name)
    }
}

/// A comment and where it starts.
#[derive(Clone, Debug)]
pub(super) struct Comment<'src> {
    /// 1-based line.
    pub(super) line: usize,
    /// Byte offset of the comment marker.
    pub(super) start: usize,
    /// The text without the markers.
    pub(super) text: Cow<'src, str>,
}

/// The tokens and comments of a source file.
#[derive(Debug)]
pub(super) struct Lexed<'src, A: Allocator = Global> {
    pub(super) tokens: Vec<Token<'src>, A>,
    pub(super) comments: Vec<Comment<'src>, A>,
}

/// How many bytes of source one token takes, on average, when the token list is sized before
/// reading. Most of the golden Python files take 6 or more (the other five grow the list once),
/// where a list that starts empty grows five or six times for a file of that size.
const BYTES_PER_TOKEN: usize = 6;
const TAB_STOP_WIDTH: usize = 8;
const RADIX_OCTAL: u32 = 8;
const RADIX_DECIMAL: u32 = 10;
const RADIX_HEX: u32 = 16;
const UNICODE_SHORT_ESCAPE_DIGITS: usize = 4;
const UNICODE_LONG_ESCAPE_DIGITS: usize = 8;
const UNICODE_BRACED_MAX_DIGITS: usize = 8;
const UTF16_SURROGATE_ESCAPE_LEN: usize = 6;
const UTF16_SURROGATE_HEX_OFFSET: usize = 2;
const UTF16_HIGH_SURROGATE_START: u32 = 0xD800;
const UTF16_HIGH_SURROGATE_END: u32 = 0xDBFF;
const UTF16_LOW_SURROGATE_START: u32 = 0xDC00;
const UTF16_LOW_SURROGATE_END: u32 = 0xDFFF;
const UNICODE_SUPPLEMENTARY_BASE: u32 = 0x10000;
const UTF16_SURROGATE_SHIFT_BITS: u32 = 10;
const MULTILINE_QUOTE_COUNT: usize = 3;

impl<'src, A: Allocator + Copy> Lexed<'src, A> {
    /// An empty result whose token list has room for the tokens `source` is expected to hold, so
    /// the list is allocated once rather than doubled its way up.
    fn for_source_in(source: &str, alloc: A) -> Self {
        Self {
            tokens: Vec::with_capacity_in(source.len() / BYTES_PER_TOKEN, alloc),
            comments: Vec::new_in(alloc),
        }
    }
}

/// Underlying parse error preserved on [`LexError`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum LexErrorSource {
    Int(std::num::ParseIntError),
    Float(std::num::ParseFloatError),
}

impl fmt::Display for LexErrorSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(error) => error.fmt(f),
            Self::Float(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for LexErrorSource {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Int(error) => Some(error),
            Self::Float(error) => Some(error),
        }
    }
}

/// Why the source could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LexError {
    /// 1-based line where the problem starts.
    pub(super) line: usize,
    /// What is wrong.
    pub(super) message: String,
    /// Underlying numeric parse error when a number literal is malformed.
    pub(super) source: Option<LexErrorSource>,
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for LexError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source
            .as_ref()
            .map(|source| source as &(dyn std::error::Error + 'static))
    }
}

/// JavaScript punctuators, longest first so the first match is the longest.
const JS_PUNCT: &[&str] = &[
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=",
    "<=", ">=", "&&", "||", "??", "?.", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=",
    "**", "<<", ">>", "{", "}", "(", ")", "[", "]", ";", ",", "<", ">", "+", "-", "*", "/", "%",
    "&", "|", "^", "!", "~", "?", ":", "=", ".", "@", "#",
];

/// Python operators and delimiters, longest first.
const PY_PUNCT: &[&str] = &[
    "**=", "//=", ">>=", "<<=", "...", "->", ":=", "==", "!=", "<=", ">=", "**", "//", "<<", ">>",
    "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "@=", "{", "}", "(", ")", "[", "]", ";", ",",
    "<", ">", "+", "-", "*", "/", "%", "&", "|", "^", "~", ":", "=", ".", "@",
];

/// JavaScript keywords after which a `/` starts a regular expression.
const REGEX_KEYWORDS: &[&str] = &[
    "return",
    "typeof",
    "instanceof",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "throw",
    "case",
    "do",
    "else",
    "await",
    "yield",
];

/// Reads `source` into tokens and comments backed by [`Global`].
#[cfg(test)]
pub(super) fn tokenize(source: &str, dialect: Dialect) -> Result<Lexed<'_, Global>, LexError> {
    tokenize_in(source, dialect, Global)
}

/// Reads `source` into tokens and comments allocated in `alloc`.
pub(super) fn tokenize_in<A: Allocator + Copy>(
    source: &str,
    dialect: Dialect,
    alloc: A,
) -> Result<Lexed<'_, A>, LexError> {
    Lexer::new(source, dialect, alloc).run()
}

struct Lexer<'a, A: Allocator> {
    src: &'a str,
    pos: usize,
    line: usize,
    /// Byte offset where the current line starts.
    line_offset: usize,
    dialect: Dialect,
    out: Lexed<'a, A>,
    nl_pending: bool,
    /// Python: a logical line ends at the next line break.
    py_line_start_pending: bool,
    /// Python: open brackets, inside which line breaks do not end a line.
    depth: usize,
    /// JavaScript: whether a `/` here would start a regular expression.
    regex_allowed: bool,
}

impl<'a, A: Allocator + Copy> Lexer<'a, A> {
    fn new(src: &'a str, dialect: Dialect, alloc: A) -> Self {
        Self {
            src,
            pos: 0,
            line: 1,
            line_offset: 0,
            dialect,
            out: Lexed::for_source_in(src, alloc),
            nl_pending: true,
            py_line_start_pending: true,
            depth: 0,
            regex_allowed: true,
        }
    }

    fn error(&self, line: usize, message: impl Into<String>) -> LexError {
        LexError {
            line,
            message: message.into(),
            source: None,
        }
    }

    fn error_with_source(
        &self,
        line: usize,
        message: impl Into<String>,
        source: LexErrorSource,
    ) -> LexError {
        LexError {
            line,
            message: message.into(),
            source: Some(source),
        }
    }

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.src[self.pos..].chars().nth(offset)
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    /// Consumes one character, keeping the line count.
    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
            self.line_offset = self.pos;
        }
        Some(ch)
    }

    /// The column of byte offset `at` on the current line.
    fn column(&self, at: usize) -> usize {
        let mut col = 0;
        for ch in self.src[self.line_offset..at].chars() {
            col = if ch == '\t' {
                (col / TAB_STOP_WIDTH + 1) * TAB_STOP_WIDTH
            } else {
                col + 1
            };
        }
        col
    }

    fn run(mut self) -> Result<Lexed<'a, A>, LexError> {
        // Strip leading BOM and JS shebang because neither produces tokens.
        if self.rest().starts_with('\u{feff}') {
            self.pos += '\u{feff}'.len_utf8();
            self.line_offset = self.pos;
        }
        if self.dialect == Dialect::Js && self.rest().starts_with("#!") {
            while let Some(ch) = self.peek() {
                if ch == '\n' {
                    break;
                }
                self.bump();
            }
        }
        while let Some(ch) = self.peek() {
            match ch {
                '\n' => {
                    self.bump();
                    self.newline();
                }
                ch if ch.is_whitespace() => {
                    self.bump();
                }
                '\\' if self.dialect == Dialect::Python
                    && matches!(self.peek_at(1), Some('\n' | '\r')) =>
                {
                    self.bump();
                    if self.peek() == Some('\r') {
                        self.bump();
                    }
                    if self.peek() == Some('\n') {
                        self.bump();
                    }
                    self.nl_pending = true;
                }
                '#' if self.dialect == Dialect::Python => self.line_comment(1),
                '/' if self.dialect == Dialect::Js && self.peek_at(1) == Some('/') => {
                    self.line_comment(2);
                }
                '/' if self.dialect == Dialect::Js && self.peek_at(1) == Some('*') => {
                    self.block_comment()?;
                }
                _ => self.token()?,
            }
        }
        Ok(self.out)
    }

    fn newline(&mut self) {
        self.nl_pending = true;
        if self.dialect == Dialect::Python && self.depth == 0 {
            self.py_line_start_pending = true;
        }
    }

    fn line_comment(&mut self, marker: usize) {
        let start = self.pos;
        let line = self.line;
        for _ in 0..marker {
            self.bump();
        }
        let text_start = self.pos;
        while let Some(ch) = self.peek() {
            if ch == '\n' {
                break;
            }
            self.bump();
        }
        self.out.comments.push(Comment {
            line,
            start,
            text: Cow::Borrowed(self.src[text_start..self.pos].trim()),
        });
    }

    fn block_comment(&mut self) -> Result<(), LexError> {
        let start = self.pos;
        let line = self.line;
        self.bump();
        self.bump();
        let text_start = self.pos;
        loop {
            if self.rest().starts_with("*/") {
                let raw = &self.src[text_start..self.pos];
                self.bump();
                self.bump();
                let mut text = String::with_capacity(raw.len());
                for segment in raw
                    .lines()
                    .map(|l| l.trim().trim_start_matches('*').trim())
                    .filter(|l| !l.is_empty())
                {
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    text.push_str(segment);
                }
                self.out.comments.push(Comment {
                    line,
                    start,
                    text: Cow::Owned(text),
                });
                return Ok(());
            }
            match self.bump() {
                Some('\n') => self.nl_pending = true,
                Some(_) => {}
                None => return Err(self.error(line, "a /* comment is never closed")),
            }
        }
    }

    fn push(&mut self, tok: Tok<'a>, start: usize, line: usize, col: usize) {
        self.regex_allowed = match &tok {
            Tok::Ident(name) => REGEX_KEYWORDS.contains(name),
            Tok::Str(_) | Tok::Interpolated(_) | Tok::Num(_) | Tok::Regex { .. } => false,
            Tok::Punct(punct) => !matches!(*punct, ")" | "]" | "}"),
        };
        if let Tok::Punct(punct) = &tok {
            match *punct {
                "(" | "[" | "{" => self.depth += 1,
                ")" | "]" | "}" => self.depth = self.depth.saturating_sub(1),
                _ => {}
            }
        }
        let line_start = self.dialect == Dialect::Python && self.py_line_start_pending;
        self.out.tokens.push(Token {
            tok,
            line,
            col,
            start,
            end: self.pos,
            nl_before: self.nl_pending,
            line_start,
        });
        self.nl_pending = false;
        self.py_line_start_pending = false;
    }

    fn token(&mut self) -> Result<(), LexError> {
        let start = self.pos;
        let line = self.line;
        let col = self.column(start);
        let ch = self.peek().unwrap_or_default();

        if self.dialect == Dialect::Python
            && let Some((prefix_len, quote)) = self.python_string_start()
        {
            let tok = self.python_string(prefix_len, quote)?;
            self.push(tok, start, line, col);
            return Ok(());
        }
        if is_ident_start(ch, self.dialect) {
            while let Some(next_ch) = self.peek() {
                if is_ident_continue(next_ch, self.dialect) {
                    self.bump();
                } else {
                    break;
                }
            }
            let name = &self.src[start..self.pos];
            self.push(Tok::Ident(name), start, line, col);
            return Ok(());
        }
        if ch.is_ascii_digit()
            || (ch == '.' && self.peek_at(1).is_some_and(|digit| digit.is_ascii_digit()))
        {
            let value = self.number(line)?;
            self.push(Tok::Num(value), start, line, col);
            return Ok(());
        }
        match ch {
            '\'' | '"' if self.dialect == Dialect::Js => {
                let value = self.js_string(ch)?;
                self.push(Tok::Str(value), start, line, col);
                return Ok(());
            }
            '`' if self.dialect == Dialect::Js => {
                let tok = self.template()?;
                self.push(tok, start, line, col);
                return Ok(());
            }
            '/' if self.dialect == Dialect::Js && self.regex_allowed => {
                if let Some(tok) = self.regex() {
                    self.push(tok, start, line, col);
                    return Ok(());
                }
            }
            _ => {}
        }
        let table = match self.dialect {
            Dialect::Js => JS_PUNCT,
            Dialect::Python => PY_PUNCT,
        };
        if let Some(punct) = table.iter().find(|punct| self.rest().starts_with(**punct)) {
            self.pos += punct.len();
            self.push(Tok::Punct(punct), start, line, col);
            return Ok(());
        }
        Err(self.error(line, format!("unexpected character {ch:?}")))
    }

    fn number(&mut self, line: usize) -> Result<f64, LexError> {
        let start = self.pos;
        let radix = match (self.peek(), self.peek_at(1)) {
            (Some('0'), Some('x' | 'X')) => RADIX_HEX,
            (Some('0'), Some('o' | 'O')) => RADIX_OCTAL,
            (Some('0'), Some('b' | 'B')) => 2,
            _ => RADIX_DECIMAL,
        };
        if radix != RADIX_DECIMAL {
            self.bump();
            self.bump();
            let digits_start = self.pos;
            let mut has_underscore = false;
            while let Some(ch) = self.peek() {
                if ch.is_ascii_hexdigit() {
                    self.bump();
                } else if ch == '_' {
                    has_underscore = true;
                    self.bump();
                } else {
                    break;
                }
            }
            let raw = &self.src[digits_start..self.pos];
            if self.peek() == Some('n') {
                self.bump();
            }
            let parsed = if has_underscore {
                let digits: String = raw.chars().filter(|ch| *ch != '_').collect();
                u64::from_str_radix(&digits, radix)
            } else {
                u64::from_str_radix(raw, radix)
            };
            return parsed.map(|val| val as f64).map_err(|error| {
                self.error_with_source(
                    line,
                    "a number literal is malformed",
                    LexErrorSource::Int(error),
                )
            });
        }
        let mut seen_dot = false;
        let mut seen_exp = false;
        let mut has_underscore = false;
        while let Some(ch) = self.peek() {
            if ch.is_ascii_digit() {
                self.bump();
            } else if ch == '_' {
                has_underscore = true;
                self.bump();
            } else if ch == '.' && !seen_dot && !seen_exp {
                // Stop after one dot so `1..toString()` and `x.5` are not misread as floats.
                seen_dot = true;
                self.bump();
            } else if matches!(ch, 'e' | 'E')
                && !seen_exp
                && self
                    .peek_at(1)
                    .is_some_and(|digit| digit.is_ascii_digit() || digit == '+' || digit == '-')
            {
                seen_exp = true;
                self.bump();
                if matches!(self.peek(), Some('+' | '-')) {
                    self.bump();
                }
            } else {
                break;
            }
        }
        let raw = &self.src[start..self.pos];
        // Skip JS BigInt (`n`) or Python imaginary (`j`/`J`) suffix so parsing stays numeric.
        if matches!(self.peek(), Some('n' | 'j' | 'J')) {
            self.bump();
        }
        let parsed = if has_underscore {
            let text: String = raw.chars().filter(|ch| *ch != '_').collect();
            text.parse::<f64>()
        } else {
            raw.parse::<f64>()
        };
        parsed.map_err(|error| {
            self.error_with_source(
                line,
                "a number literal is malformed",
                LexErrorSource::Float(error),
            )
        })
    }

    fn js_string(&mut self, quote: char) -> Result<Cow<'a, str>, LexError> {
        let line = self.line;
        self.bump();
        let content_start = self.pos;
        let mut out: Option<String> = None;
        loop {
            let char_start = self.pos;
            match self.bump() {
                None | Some('\n') => {
                    return Err(self.error(line, "a string literal is never closed"));
                }
                Some(ch) if ch == quote => {
                    return Ok(match out {
                        Some(owned) => Cow::Owned(owned),
                        None => Cow::Borrowed(&self.src[content_start..char_start]),
                    });
                }
                Some('\\') => {
                    let buf =
                        out.get_or_insert_with(|| self.src[content_start..char_start].to_owned());
                    self.js_escape(buf, line)?;
                }
                Some(ch) => {
                    if let Some(buf) = &mut out {
                        buf.push(ch);
                    }
                }
            }
        }
    }

    /// Decodes one JavaScript escape (the backslash is already read).
    fn js_escape(&mut self, out: &mut String, line: usize) -> Result<(), LexError> {
        let Some(ch) = self.bump() else {
            return Err(self.error(line, "a string literal is never closed"));
        };
        match ch {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'v' => out.push('\u{b}'),
            '0' if !self.peek().is_some_and(|digit| digit.is_ascii_digit()) => out.push('\0'),
            'x' => {
                let code = self.hex_digits(2);
                out.push(code.and_then(char::from_u32).unwrap_or('\u{fffd}'));
            }
            'u' => {
                let code = if self.peek() == Some('{') {
                    self.bump();
                    let digits_start = self.pos;
                    while self.peek().is_some_and(|digit| digit.is_ascii_hexdigit()) {
                        self.bump();
                    }
                    let digits = &self.src[digits_start..self.pos];
                    let code = if self.peek() == Some('}')
                        && !digits.is_empty()
                        && digits.len() <= UNICODE_BRACED_MAX_DIGITS
                    {
                        u32::from_str_radix(digits, RADIX_HEX).ok()
                    } else {
                        None
                    };
                    if self.peek() == Some('}') {
                        self.bump();
                    }
                    code
                } else {
                    self.hex_digits(UNICODE_SHORT_ESCAPE_DIGITS)
                };
                match code {
                    // Combine UTF-16 surrogate escapes so supplementary-plane code points stay intact.
                    Some(high @ UTF16_HIGH_SURROGATE_START..=UTF16_HIGH_SURROGATE_END)
                        if self.rest().starts_with("\\u")
                            && self.rest().len() >= UTF16_SURROGATE_ESCAPE_LEN
                            && self.rest()
                                [UTF16_SURROGATE_HEX_OFFSET..UTF16_SURROGATE_ESCAPE_LEN]
                                .chars()
                                .all(|digit| digit.is_ascii_hexdigit()) =>
                    {
                        let digits =
                            &self.rest()[UTF16_SURROGATE_HEX_OFFSET..UTF16_SURROGATE_ESCAPE_LEN];
                        match u32::from_str_radix(digits, RADIX_HEX) {
                            Ok(low)
                                if (UTF16_LOW_SURROGATE_START..=UTF16_LOW_SURROGATE_END)
                                    .contains(&low) =>
                            {
                                for _ in 0..UTF16_SURROGATE_ESCAPE_LEN {
                                    self.bump();
                                }
                                let combined = UNICODE_SUPPLEMENTARY_BASE
                                    + ((high - UTF16_HIGH_SURROGATE_START)
                                        << UTF16_SURROGATE_SHIFT_BITS)
                                    + (low - UTF16_LOW_SURROGATE_START);
                                out.push(char::from_u32(combined).unwrap_or('\u{fffd}'));
                            }
                            Ok(_) => out.push('\u{fffd}'),
                            Err(error) => {
                                tracing::debug!(%error, digits, "invalid surrogate hex escape");
                                out.push('\u{fffd}');
                            }
                        }
                    }
                    Some(code) => out.push(char::from_u32(code).unwrap_or('\u{fffd}')),
                    None => out.push('\u{fffd}'),
                }
            }
            '\r' => {
                if self.peek() == Some('\n') {
                    self.bump();
                }
            }
            '\n' | '\u{2028}' | '\u{2029}' => {}
            other => out.push(other),
        }
        Ok(())
    }

    /// Reads exactly `count` hex digits, or none if they are not there.
    fn hex_digits(&mut self, count: usize) -> Option<u32> {
        let bytes = self.rest().as_bytes();
        if bytes.len() >= count && bytes[..count].iter().all(u8::is_ascii_hexdigit) {
            let digits = &self.src[self.pos..self.pos + count];
            self.pos += count;
            u32::from_str_radix(digits, RADIX_HEX).ok()
        } else {
            None
        }
    }

    fn template(&mut self) -> Result<Tok<'a>, LexError> {
        let line = self.line;
        let start = self.pos;
        self.bump();
        let content_start = self.pos;
        let mut out: Option<String> = None;
        let mut interpolated = false;
        let content_end;
        loop {
            let char_start = self.pos;
            match self.bump() {
                None => return Err(self.error(line, "a template literal is never closed")),
                Some('`') => {
                    content_end = char_start;
                    break;
                }
                Some('\\') => {
                    let buf =
                        out.get_or_insert_with(|| self.src[content_start..char_start].to_owned());
                    self.js_escape(buf, line)?;
                }
                Some('$') if self.peek() == Some('{') => {
                    interpolated = true;
                    self.bump();
                    self.skip_substitution(line)?;
                }
                Some(ch) => {
                    if let Some(buf) = &mut out {
                        buf.push(ch);
                    }
                }
            }
        }
        Ok(if interpolated {
            Tok::Interpolated(&self.src[start..self.pos])
        } else {
            match out {
                Some(owned) => Tok::Str(Cow::Owned(owned)),
                None => Tok::Str(Cow::Borrowed(&self.src[content_start..content_end])),
            }
        })
    }

    /// Skips a `${ ... }` substitution, strings inside it included.
    fn skip_substitution(&mut self, line: usize) -> Result<(), LexError> {
        let mut depth = 1_usize;
        while depth > 0 {
            match self.bump() {
                None => return Err(self.error(line, "a template literal is never closed")),
                Some('{') => depth += 1,
                Some('}') => depth -= 1,
                Some(quote @ ('\'' | '"' | '`')) => loop {
                    match self.bump() {
                        None => {
                            return Err(self.error(line, "a template literal is never closed"));
                        }
                        Some('\\') => {
                            self.bump();
                        }
                        Some(ch) if ch == quote => break,
                        Some(_) => {}
                    }
                },
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// A regular-expression literal, or `None` (with nothing consumed) when
    /// the `/` cannot start one on this line.
    fn regex(&mut self) -> Option<Tok<'a>> {
        let rest = self.rest();
        let mut chars = rest.char_indices().skip(1);
        let mut in_class = false;
        let mut end = None;
        while let Some((at, ch)) = chars.next() {
            match ch {
                '\n' | '\r' => return None,
                '\\' => {
                    if matches!(chars.next(), None | Some((_, '\n'))) {
                        return None;
                    }
                }
                '[' => in_class = true,
                ']' => in_class = false,
                '/' if !in_class => {
                    end = Some(at);
                    break;
                }
                _ => {}
            }
        }
        let end = end?;
        if end == 1 {
            // Reject empty `//` because line comments are lexed before regexes.
            return None;
        }
        let pattern = &rest[1..end];
        let flags_len = rest[end + 1..]
            .bytes()
            .take_while(u8::is_ascii_alphabetic)
            .count();
        let flags = &rest[end + 1..end + 1 + flags_len];
        self.pos += end + 1 + flags_len;
        Some(Tok::Regex { pattern, flags })
    }

    /// The prefix length and quote of a Python string starting here, if one does.
    fn python_string_start(&self) -> Option<(usize, char)> {
        let bytes = self.rest().as_bytes();
        let mut prefix_len = 0;
        while prefix_len < 2 && prefix_len < bytes.len() {
            match bytes[prefix_len].to_ascii_lowercase() {
                b'r' | b'b' | b'u' | b'f' | b't' => prefix_len += 1,
                _ => break,
            }
        }
        let quote = match bytes.get(prefix_len) {
            Some(b'\'') => '\'',
            Some(b'"') => '"',
            _ => return None,
        };
        let valid = match prefix_len {
            0 | 1 => true,
            2 => matches!(
                (bytes[0].to_ascii_lowercase(), bytes[1].to_ascii_lowercase()),
                (b'r', b'b' | b'f' | b't') | (b'b' | b'f' | b't', b'r')
            ),
            _ => false,
        };
        valid.then_some((prefix_len, quote))
    }

    fn python_string(&mut self, prefix_len: usize, quote: char) -> Result<Tok<'a>, LexError> {
        let line = self.line;
        let start = self.pos;
        let prefix_bytes = &self.rest().as_bytes()[..prefix_len];
        let raw = prefix_bytes.iter().any(|b| b.eq_ignore_ascii_case(&b'r'));
        // Include `t` because PEP 750 template strings share f-string placeholder syntax.
        let formatted = prefix_bytes
            .iter()
            .any(|b| matches!(b.to_ascii_lowercase(), b'f' | b't'));
        self.pos += prefix_len;
        let triple = if quote == '"' { "\"\"\"" } else { "'''" };
        let is_triple = self.rest().starts_with(triple);
        self.pos += if is_triple { MULTILINE_QUOTE_COUNT } else { 1 };
        let content_start = self.pos;
        let mut out: Option<String> = None;
        let mut placeholder = false;
        let content_end;
        loop {
            let char_start = self.pos;
            if is_triple && self.rest().starts_with(triple) {
                content_end = char_start;
                self.pos += MULTILINE_QUOTE_COUNT;
                break;
            }
            let Some(ch) = self.bump() else {
                return Err(self.error(line, "a string literal is never closed"));
            };
            match ch {
                ch if ch == quote && !is_triple => {
                    content_end = char_start;
                    break;
                }
                '\n' if !is_triple => {
                    return Err(self.error(line, "a string literal is never closed"));
                }
                '\\' if raw => {
                    // Keep the backslash because Python raw strings only use it to escape the delimiter.
                    if let Some(buf) = &mut out {
                        buf.push('\\');
                        if let Some(next) = self.bump() {
                            buf.push(next);
                        }
                    } else {
                        self.bump();
                    }
                }
                '\\' => {
                    let buf =
                        out.get_or_insert_with(|| self.src[content_start..char_start].to_owned());
                    self.python_escape(buf, line)?;
                }
                '{' if formatted => {
                    if self.peek() == Some('{') {
                        let buf = out
                            .get_or_insert_with(|| self.src[content_start..char_start].to_owned());
                        self.bump();
                        buf.push('{');
                    } else {
                        placeholder = true;
                        if let Some(buf) = &mut out {
                            buf.push('{');
                        }
                    }
                }
                '}' if formatted && self.peek() == Some('}') => {
                    let buf =
                        out.get_or_insert_with(|| self.src[content_start..char_start].to_owned());
                    self.bump();
                    buf.push('}');
                }
                ch => {
                    if let Some(buf) = &mut out {
                        buf.push(ch);
                    }
                }
            }
        }
        Ok(if placeholder {
            Tok::Interpolated(&self.src[start..self.pos])
        } else {
            match out {
                Some(owned) => Tok::Str(Cow::Owned(owned)),
                None => Tok::Str(Cow::Borrowed(&self.src[content_start..content_end])),
            }
        })
    }

    /// Decodes one Python escape (the backslash is already read).
    fn python_escape(&mut self, out: &mut String, line: usize) -> Result<(), LexError> {
        let Some(ch) = self.bump() else {
            return Err(self.error(line, "a string literal is never closed"));
        };
        match ch {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'a' => out.push('\u{7}'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'v' => out.push('\u{b}'),
            '\\' | '\'' | '"' => out.push(ch),
            '\n' => {}
            '\r' => {
                if self.peek() == Some('\n') {
                    self.bump();
                }
            }
            'x' => {
                let code = self.hex_digits(2);
                out.push(code.and_then(char::from_u32).unwrap_or('\u{fffd}'));
            }
            'u' => {
                let code = self.hex_digits(UNICODE_SHORT_ESCAPE_DIGITS);
                out.push(code.and_then(char::from_u32).unwrap_or('\u{fffd}'));
            }
            'U' => {
                let code = self.hex_digits(UNICODE_LONG_ESCAPE_DIGITS);
                out.push(code.and_then(char::from_u32).unwrap_or('\u{fffd}'));
            }
            '0'..='7' => {
                let mut code = ch.to_digit(RADIX_OCTAL).unwrap_or(0);
                for _ in 0..2 {
                    match self.peek().and_then(|digit| digit.to_digit(RADIX_OCTAL)) {
                        Some(digit) => {
                            self.bump();
                            code = code * RADIX_OCTAL + digit;
                        }
                        None => break,
                    }
                }
                out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
            }
            other => {
                // Preserve unrecognized escapes because Python retains the literal backslash.
                out.push('\\');
                out.push(other);
            }
        }
        Ok(())
    }
}

fn is_ident_start(ch: char, dialect: Dialect) -> bool {
    ch == '_' || (ch == '$' && dialect == Dialect::Js) || ch.is_alphabetic()
}

fn is_ident_continue(ch: char, dialect: Dialect) -> bool {
    is_ident_start(ch, dialect) || ch.is_alphanumeric()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(source: &str, dialect: Dialect) -> Vec<Tok<'_>> {
        tokenize(source, dialect)
            .unwrap_or_else(|e| panic!("{e}"))
            .tokens
            .into_iter()
            .map(|t| t.tok)
            .collect()
    }

    #[test]
    fn javascript_strings_are_decoded() {
        assert_eq!(
            toks(
                r#"'a\'b' "c\"d\n" `e${"}"}f` `g\u{41}\x42\u0043`"#,
                Dialect::Js
            ),
            vec![
                Tok::Str("a'b".into()),
                Tok::Str("c\"d\n".into()),
                Tok::Interpolated("`e${\"}\"}f`"),
                Tok::Str("gABC".into()),
            ]
        );
    }

    #[test]
    fn a_surrogate_pair_escape_is_one_character() {
        assert_eq!(
            toks(r#""\uD83D\uDE00 \uD83D""#, Dialect::Js),
            vec![Tok::Str("\u{1F600} \u{fffd}".into())]
        );
    }

    #[test]
    fn python_string_prefixes_and_triple_quotes() {
        assert_eq!(
            toks(
                "r'a\\b' b\"c\" f'{{x}}' f'{y}' '''multi\nline''' \"\\x41\\101\"",
                Dialect::Python
            ),
            vec![
                Tok::Str("a\\b".into()),
                Tok::Str("c".into()),
                Tok::Str("{x}".into()),
                Tok::Interpolated("f'{y}'"),
                Tok::Str("multi\nline".into()),
                Tok::Str("AA".into()),
            ]
        );
    }

    #[test]
    fn a_slash_is_a_regex_only_where_a_value_can_start() {
        assert_eq!(
            toks("a / b; x = /a\\/[/]b/gi;", Dialect::Js),
            vec![
                Tok::Ident("a"),
                Tok::Punct("/"),
                Tok::Ident("b"),
                Tok::Punct(";"),
                Tok::Ident("x"),
                Tok::Punct("="),
                Tok::Regex {
                    pattern: "a\\/[/]b",
                    flags: "gi"
                },
                Tok::Punct(";"),
            ]
        );
    }

    #[test]
    fn comments_are_kept_apart_from_tokens() {
        let lexed = tokenize("a // one\n/* two\n * three */ b # c", Dialect::Js);
        // `#` is a punctuator in JavaScript.
        let lexed = lexed.expect("lexed should succeed");
        let texts: Vec<_> = lexed.comments.iter().map(|c| c.text.as_ref()).collect();
        assert_eq!(texts, ["one", "two three"]);
        assert_eq!(lexed.comments[1].line, 2);
        let python = tokenize("a # it's\nb", Dialect::Python).expect("tokenize should succeed");
        assert_eq!(python.comments[0].text, "it's");
        assert_eq!(python.tokens.len(), 2);
    }

    #[test]
    fn python_logical_lines_ignore_breaks_inside_brackets_and_after_a_backslash() {
        let lexed = tokenize("f(a,\n  b)\nx = 1 + \\\n  2\ny", Dialect::Python)
            .expect("tokenize should succeed");
        let starts: Vec<_> = lexed
            .tokens
            .iter()
            .filter(|t| t.line_start)
            .map(|t| t.tok.clone())
            .collect();
        assert_eq!(
            starts,
            vec![Tok::Ident("f"), Tok::Ident("x"), Tok::Ident("y")]
        );
    }

    #[test]
    fn numbers_in_every_form() {
        assert_eq!(
            toks("1 2.5 .5 1e3 0x1F 1_000 10n", Dialect::Js),
            [1.0, 2.5, 0.5, 1000.0, 31.0, 1000.0, 10.0]
                .into_iter()
                .map(Tok::Num)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn unclosed_literals_name_their_line() {
        assert_eq!(
            tokenize("a\n'open", Dialect::Js)
                .expect_err("tokenize should fail")
                .line,
            2
        );
        assert!(tokenize("/* never", Dialect::Js).is_err());
        assert!(tokenize("'''never", Dialect::Python).is_err());
        assert!(tokenize("`never", Dialect::Js).is_err());
    }

    #[test]
    fn a_nul_and_other_control_characters_stay_inside_strings() {
        assert_eq!(
            toks("'a\\0b\u{0}c'", Dialect::Js),
            vec![Tok::Str("a\0b\0c".into())]
        );
    }

    #[test]
    fn columns_count_tabs_to_the_next_multiple_of_eight() {
        let lexed =
            tokenize("if x:\n\ty\n        z", Dialect::Python).expect("tokenize should succeed");
        let cols: Vec<_> = lexed.tokens.iter().map(|t| t.col).collect();
        assert_eq!(cols, [0, 3, 4, 8, 8]);
    }
}
