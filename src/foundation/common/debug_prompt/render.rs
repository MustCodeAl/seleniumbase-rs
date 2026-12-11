//! What the `sbdb` debugger shows besides the page: where in the test's source
//! the pause happened, why it was reached, and a syntax-highlighted source listing.
//!
//! ```text
//! > tests/login.rs(11)
//!    ...
//!    9             sb.type_text("#user", "demo").await?;
//!   10             sb.click("#go").await?;
//!   11  ->         sb.breakpoint("look").await?;
//!   12             Ok(())
//! ```
//!
//! The listing is drawn from the test's own file. The place comes from
//! [`SourceSpot::caller`] (`std::panic::Location`), so it needs no debug
//! information and works for any build profile. A returned error carries no
//! position, so a post-mortem lists the test body and marks the lines that
//! name the selector or the address the error is about.

use std::fmt::Write as _;
use std::panic::Location;
use std::path::{Path, PathBuf};

use super::PromptKind;
use crate::common::color::{Color, Style, palette, sanitize};
use crate::error::selector::is_lookup_selector;
use crate::error::{ErrorRemediation, SeleniumBaseError};

/// Lines shown on each side of the line of a breakpoint.
const WINDOW: usize = 5;
/// The same for the `ll` command.
const LONG_WINDOW: usize = 30;
/// Lines of a test body shown at most.
const MAX_BODY_LINES: usize = 30;
/// The same for the `ll` command.
const MAX_LONG_BODY_LINES: usize = 80;
/// The biggest source file the listing reads.
const MAX_SOURCE_BYTES: u64 = 4 << 20;
/// The mark of a line that has been left out.
const DOTS: &str = "   ...";

/// A word of the code.
const KEYWORD: Style = Style::PLAIN.fg(Color::LightBlue);
/// A string or character literal.
const STRING: Style = Style::PLAIN.fg(Color::Green);
/// Muted tint for Rust `//` and `/* */` comments in source listings.
const COMMENT: Style = Style::PLAIN.fg(Color::LightBlack);
/// Magenta tint for numeric literals in Rust source listings.
const NUMBER: Style = Style::PLAIN.fg(Color::Magenta);
/// A macro name, such as `assert_eq!`.
const MACRO: Style = Style::PLAIN.fg(Color::Cyan);
/// The line numbers and the line of a header (cyan).
const LINE_NUMBER: Style = palette::PATH;
/// The file name in a header (magenta).
const FILE_NAME: Style = Style::PLAIN.fg(Color::Magenta);
/// The line the pause is at: bold cyan.
const CURRENT_BAR: Style = Style::PLAIN.fg(Color::Cyan).bold();
/// The line the pause is at after a failure: bold red.
const POST_MORTEM_BAR: Style = Style::PLAIN.fg(Color::Red).bold();
/// A line that names what failed: bold yellow.
const FAILING_BAR: Style = Style::PLAIN.fg(Color::Yellow).bold();

/// JSON object key.
const JSON_KEY: Style = Style::PLAIN.fg(Color::Cyan);
/// Green tint for quoted string values in JSON inspector output.
const JSON_STRING: Style = Style::PLAIN.fg(Color::Green);
/// JSON numeric value.
const JSON_NUMBER: Style = Style::PLAIN.fg(Color::Magenta);
/// JSON `true`, `false`, or `null` literal.
const JSON_LITERAL: Style = Style::PLAIN.fg(Color::Yellow);
/// JSON structural punctuation (`{`, `}`, `[`, `]`, `:`, `,`).
const JSON_PUNCT: Style = palette::DIM;

/// HTML tag delimiter or name.
const HTML_TAG: Style = Style::PLAIN.fg(Color::LightBlue);
/// HTML attribute name.
const HTML_ATTR_NAME: Style = Style::PLAIN.fg(Color::Yellow);
/// HTML attribute value.
const HTML_ATTR_VALUE: Style = Style::PLAIN.fg(Color::Green);
/// Dimmed style for `<!-- ... -->` comment nodes in HTML inspector output.
const HTML_COMMENT: Style = palette::DIM;

/// Unicode table header cell text.
const TABLE_HEADER: Style = Style::PLAIN.fg(Color::Cyan).bold();
/// Unicode table box-drawing borders.
const TABLE_BORDER: Style = palette::DIM;

/// A place in the source of a test: a file, a line and a column.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::debug_prompt::SourceSpot;
///
/// let here = SourceSpot::caller();
/// assert!(here.file().ends_with(".rs") || here.file().contains("doctest"));
/// assert!(here.line() > 0);
/// ```
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceSpot {
    file: String,
    line: u32,
    column: u32,
}

impl SourceSpot {
    /// A spot at `file`, `line` and `column`, counted from 1.
    #[must_use]
    pub fn new(file: impl Into<String>, line: u32, column: u32) -> Self {
        Self {
            file: file.into(),
            line,
            column,
        }
    }

    /// The place this function was called from.
    ///
    /// Like [`Location::caller`]: when a function marked `#[track_caller]`
    /// calls it, the place is where that function was called from. An `async
    /// fn` cannot be marked, so the calls that want their caller's place are
    /// plain functions that read it and return a future.
    #[must_use]
    #[track_caller]
    pub fn caller() -> Self {
        let location = Location::caller();
        Self::new(location.file(), location.line(), location.column())
    }

    /// The file, as the compiler was given it (relative to the workspace, or
    /// to the package).
    #[must_use]
    pub fn file(&self) -> &str {
        &self.file
    }

    /// The line, counted from 1.
    #[must_use]
    pub const fn line(&self) -> u32 {
        self.line
    }

    /// The column, counted from 1.
    #[must_use]
    pub const fn column(&self) -> u32 {
        self.column
    }
}

/// What went wrong, as far as a prompt can tell from the error.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::debug_prompt::Failure;
/// use seleniumbase_rs::SeleniumBaseError;
///
/// let failure = Failure::from_error(&SeleniumBaseError::stale_element("#go"));
/// assert_eq!(failure.label(), "stale element");
/// assert_eq!(failure.selector(), Some("#go"));
/// ```
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Failure {
    label: String,
    message: String,
    selector: Option<String>,
    url: Option<String>,
    hint: Option<String>,
    remediation: Option<ErrorRemediation>,
}

impl Failure {
    /// The failure `error` describes: its kind, its message, any selector or
    /// address it is about, its recovery hint, and its remediation class.
    #[must_use]
    pub fn from_error(error: &SeleniumBaseError) -> Self {
        // `#cart >> .row` says where an element came from; it is no text of the test.
        let selector = error
            .selector()
            .filter(|selector| is_lookup_selector(selector))
            .or_else(|| error.invalid_selector_reason())
            .map(str::to_owned);
        let url = error.url().map(str::to_owned);
        Self {
            label: error.category().replace('_', " "),
            message: error.to_string(),
            selector,
            url,
            hint: error.hint(),
            remediation: Some(error.remediation()),
        }
    }

    /// The kind of the error in words, such as `element not found`.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The error as it is shown.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The selector the error is about.
    #[must_use]
    pub fn selector(&self) -> Option<&str> {
        self.selector.as_deref()
    }

    /// The address the error is about.
    #[must_use]
    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    /// Actionable advice for diagnosing or fixing the failure, when available.
    #[must_use]
    pub fn hint(&self) -> Option<&str> {
        self.hint.as_deref()
    }

    /// Recommended recovery strategy for the failure, when available.
    #[must_use]
    pub const fn remediation(&self) -> Option<ErrorRemediation> {
        self.remediation
    }

    /// The texts that, found in a line of the test, suggest it is the line that failed.
    fn needles(&self) -> impl Iterator<Item = &str> {
        [self.selector(), self.url()]
            .into_iter()
            .flatten()
            .filter(|text| text.chars().count() > 1)
    }
}

/// Where a pause happened and why it was reached.
///
/// An empty scene (the default) gives the plain banner of a prompt that knows
/// nothing about the test's source.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::debug_prompt::{Scene, SourceSpot};
///
/// let scene = Scene::at(SourceSpot::new("tests/login.rs", 11, 9));
/// assert_eq!(scene.spot().map(SourceSpot::line), Some(11));
/// ```
#[derive(Clone, Debug, Default)]
pub struct Scene {
    spot: Option<SourceSpot>,
    failure: Option<Failure>,
}

impl Scene {
    /// A scene at `spot`.
    #[must_use]
    pub fn at(spot: SourceSpot) -> Self {
        Self {
            spot: Some(spot),
            failure: None,
        }
    }

    /// Starts building a scene: no spot and no failure.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::common::debug_prompt::{Scene, SourceSpot};
    ///
    /// let scene = Scene::builder()
    ///     .spot(SourceSpot::new("tests/login.rs", 11, 9))
    ///     .build();
    /// assert_eq!(scene.spot().map(SourceSpot::line), Some(11));
    /// assert!(scene.failure().is_none());
    /// ```
    pub fn builder() -> SceneBuilder {
        SceneBuilder::default()
    }

    /// Starts building from this scene, to change some of it: a failure is
    /// added with `scene.into_builder().failure(failure).build()`.
    pub fn into_builder(self) -> SceneBuilder {
        SceneBuilder { scene: self }
    }
}

impl Scene {
    /// The place in the test's source, when known.
    #[must_use]
    pub fn spot(&self) -> Option<&SourceSpot> {
        self.spot.as_ref()
    }

    /// The failure that led here, when there was one.
    #[must_use]
    pub fn failure(&self) -> Option<&Failure> {
        self.failure.as_ref()
    }
}

/// Builds a [`Scene`]: [`Scene::builder`] starts empty, [`Scene::into_builder`]
/// from a scene you hold. A setter takes the builder and gives it back;
/// [`build`](Self::build) returns the scene.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::debug_prompt::{Scene, SourceSpot};
///
/// let scene = Scene::at(SourceSpot::new("tests/login.rs", 11, 9))
///     .into_builder()
///     .build();
/// assert_eq!(scene.spot().map(SourceSpot::line), Some(11));
/// ```
#[derive(Clone, Debug, Default)]
#[must_use = "a builder does nothing until `build` is called"]
pub struct SceneBuilder {
    scene: Scene,
}

impl SceneBuilder {
    /// The place in the test's source where the pause happened.
    pub fn spot(mut self, spot: SourceSpot) -> Self {
        self.scene.spot = Some(spot);
        self
    }

    /// The failure that led to the pause.
    pub fn failure(mut self, failure: Failure) -> Self {
        self.scene.failure = Some(failure);
        self
    }

    /// Finalizes and returns the configured [`Scene`] ready for prompt rendering.
    #[must_use]
    pub fn build(self) -> Scene {
        self.scene
    }
}

/// The kind of a lexical token that gets a colour, or that the brace matcher needs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Keyword,
    Str,
    Comment,
    Number,
    Macro,
    Open,
    Close,
}

impl Kind {
    const fn style(self) -> Option<Style> {
        match self {
            Self::Keyword => Some(KEYWORD),
            Self::Str => Some(STRING),
            Self::Comment => Some(COMMENT),
            Self::Number => Some(NUMBER),
            Self::Macro => Some(MACRO),
            Self::Open | Self::Close => None,
        }
    }
}

/// A token of the source: its kind and its byte range in the whole text.
#[derive(Clone, Copy, Debug)]
struct Token {
    kind: Kind,
    start: usize,
    end: usize,
}

/// The words Rust reserves.
const KEYWORDS: [&str; 39] = [
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "yield",
];

/// Splits Rust source into the tokens worth colouring, and its braces.
///
/// A small scanner, not a parser: it knows comments, strings (raw ones too),
/// characters, numbers, keywords and macro names, which is what the listing
/// needs. Every token starts and ends at an ASCII byte or at the ends of the
/// text, so a range is always a valid slice.
fn lex(text: &str) -> Vec<Token> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let next = bytes.get(at + 1).copied();
        let (kind, end) = match byte {
            b'/' if next == Some(b'/') => (Some(Kind::Comment), line_end(bytes, at)),
            b'/' if next == Some(b'*') => (Some(Kind::Comment), block_comment_end(bytes, at + 2)),
            b'"' => (Some(Kind::Str), string_end(bytes, at + 1)),
            b'\'' => match char_literal_end(bytes, at) {
                Some(end) => (Some(Kind::Str), end),
                None => (None, at + 1),
            },
            b'{' => (Some(Kind::Open), at + 1),
            b'}' => (Some(Kind::Close), at + 1),
            b'0'..=b'9' => (Some(Kind::Number), number_end(bytes, at)),
            b'_' | b'a'..=b'z' | b'A'..=b'Z' => word(bytes, text, at),
            _ => (None, at + 1),
        };
        if let Some(kind) = kind {
            tokens.push(Token {
                kind,
                start: at,
                end,
            });
        }
        at = end;
    }
    tokens
}

/// The index of the line end after `from`, or the end of the text.
fn line_end(bytes: &[u8], from: usize) -> usize {
    bytes[from..]
        .iter()
        .position(|&byte| byte == b'\n')
        .map_or(bytes.len(), |offset| from + offset)
}

/// The index after the `*/` that closes a block comment whose body starts at `from`.
fn block_comment_end(bytes: &[u8], from: usize) -> usize {
    bytes
        .get(from..)
        .and_then(|rest| rest.windows(2).position(|pair| pair == b"*/"))
        .map_or(bytes.len(), |offset| from + offset + 2)
}

/// The index after the quote that closes a string whose body starts at `from`.
fn string_end(bytes: &[u8], from: usize) -> usize {
    let mut at = from;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\\' => at += 2,
            b'"' => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// The index after a character literal that starts at `at` (`'x'`, `'\n'`),
/// or `None` for a lifetime.
fn char_literal_end(bytes: &[u8], at: usize) -> Option<usize> {
    const ESCAPE_BODY_OFFSET: usize = 3;
    const SIMPLE_CHAR_LIT_LEN: usize = 3;
    match bytes.get(at + 1)? {
        b'\\' => {
            let close = bytes
                .get(at + ESCAPE_BODY_OFFSET..)?
                .iter()
                .take_while(|&&byte| byte != b'\n')
                .position(|&byte| byte == b'\'')?;
            Some(at + ESCAPE_BODY_OFFSET + close + 1)
        }
        b'\'' => None,
        _ => (bytes.get(at + 2) == Some(&b'\'')).then_some(at + SIMPLE_CHAR_LIT_LEN),
    }
}

/// The index after the number that starts at `at`.
fn number_end(bytes: &[u8], at: usize) -> usize {
    let mut end = at;
    while bytes
        .get(end)
        .is_some_and(|&byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        end += 1;
    }
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
        end += 1;
        while bytes
            .get(end)
            .is_some_and(|&byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            end += 1;
        }
    }
    end
}

/// The token the word at `at` is, and where it ends: a raw string, a macro
/// name, a keyword, or nothing.
fn word(bytes: &[u8], text: &str, at: usize) -> (Option<Kind>, usize) {
    let mut end = at;
    while bytes
        .get(end)
        .is_some_and(|&byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        end += 1;
    }
    let name = text.get(at..end).unwrap_or("");
    if matches!(name, "r" | "br")
        && let Some(raw_end) = raw_string_end(bytes, end)
    {
        return (Some(Kind::Str), raw_end);
    }
    if bytes.get(end) == Some(&b'!') && matches!(bytes.get(end + 1), Some(b'(' | b'[' | b'{')) {
        return (Some(Kind::Macro), end + 1);
    }
    if KEYWORDS.contains(&name) {
        (Some(Kind::Keyword), end)
    } else {
        (None, end)
    }
}

/// The index after a raw string whose `#`s and opening quote start at `from`
/// (`r#"..."#`), or `None` when no raw string starts there.
fn raw_string_end(bytes: &[u8], from: usize) -> Option<usize> {
    let hashes = bytes
        .get(from..)?
        .iter()
        .take_while(|&&byte| byte == b'#')
        .count();
    let body = from + hashes;
    if bytes.get(body) != Some(&b'"') {
        return None;
    }
    let mut closing = vec![b'"'];
    closing.extend(std::iter::repeat_n(b'#', hashes));
    let rest = bytes.get(body + 1..)?;
    Some(
        rest.windows(closing.len())
            .position(|window| window == closing.as_slice())
            .map_or(bytes.len(), |offset| body + 1 + offset + closing.len()),
    )
}

/// One line of source as the listing shows it: no control characters, tabs as
/// four spaces, no trailing white space.
fn clean(line: &str) -> String {
    sanitize(line).replace('\t', "    ").trim_end().to_owned()
}

/// The text of a source file and where its tokens are.
#[derive(Clone, Debug)]
pub(super) struct Source {
    path: PathBuf,
    lines: Vec<String>,
    /// The byte offset of the start of each line in the lines joined by `\n`.
    starts: Vec<usize>,
    tokens: Vec<Token>,
}

impl Source {
    /// A source of `lines`, named `path`.
    pub(super) fn from_lines(path: impl Into<PathBuf>, lines: Vec<String>) -> Self {
        let lines: Vec<String> = lines.iter().map(|line| clean(line)).collect();
        let mut starts = Vec::with_capacity(lines.len());
        let mut offset = 0;
        for line in &lines {
            starts.push(offset);
            offset += line.len() + 1;
        }
        let tokens = lex(&lines.join("\n"));
        Self {
            path: path.into(),
            lines,
            starts,
            tokens,
        }
    }

    /// The file `file` names: as it is when absolute, else under the first of
    /// `roots` that has it.
    pub(super) fn find_in(file: &str, roots: &[PathBuf]) -> Option<Self> {
        let given = Path::new(file);
        if given.is_absolute() {
            return Self::load(given.to_path_buf());
        }
        roots.iter().find_map(|root| Self::load(root.join(given)))
    }

    /// The source file of `spot`.
    ///
    /// The compiler records the path relative to the workspace (or the
    /// package) and a test runs in its package's folder, so the file is looked
    /// for under the working directory and under every folder above the
    /// package.
    pub(super) fn read(spot: &SourceSpot) -> Option<Self> {
        let mut roots = Vec::new();
        if let Ok(directory) = std::env::current_dir() {
            roots.push(directory);
        }
        if let Some(manifest) = std::env::var_os("CARGO_MANIFEST_DIR") {
            roots.extend(Path::new(&manifest).ancestors().map(Path::to_path_buf));
        }
        Self::find_in(spot.file(), &roots)
    }

    fn load(path: PathBuf) -> Option<Self> {
        let size = match std::fs::metadata(&path) {
            Ok(meta) => meta.len(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(error) => {
                tracing::debug!(path = %path.display(), %error, "source file metadata unavailable");
                return None;
            }
        };
        if size > MAX_SOURCE_BYTES {
            return None;
        }
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                tracing::debug!(path = %path.display(), %error, "source file could not be read");
                return None;
            }
        };
        Some(Self::from_lines(
            path,
            text.lines().map(str::to_owned).collect(),
        ))
    }

    /// Where the source was read from.
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Line `number` (from 1), cleaned for the screen.
    pub(super) fn line(&self, number: usize) -> Option<&str> {
        self.lines.get(number.checked_sub(1)?).map(String::as_str)
    }

    /// How many lines there are.
    pub(super) fn len(&self) -> usize {
        self.lines.len()
    }

    /// The line of the `}` that closes the first `{` found from line
    /// `start_line` on, skipping braces in strings, comments and characters.
    pub(super) fn body_end(&self, start_line: usize) -> Option<usize> {
        let from = *self.starts.get(start_line.checked_sub(1)?)?;
        let mut depth = 0_usize;
        for token in self.tokens.iter().filter(|token| token.start >= from) {
            match token.kind {
                Kind::Open => depth += 1,
                Kind::Close => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(self.starts.partition_point(|&start| start <= token.start));
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Line `number` with its tokens coloured when `color` is set.
    fn highlighted(&self, number: usize, color: bool) -> String {
        let Some(text) = self.line(number) else {
            return String::new();
        };
        if !color {
            return text.to_owned();
        }
        let start = number
            .checked_sub(1)
            .and_then(|index| self.starts.get(index))
            .copied()
            .unwrap_or(0);
        let end = start + text.len();
        let first = self.tokens.partition_point(|token| token.end <= start);
        let mut out = String::with_capacity(text.len() * 2);
        let mut at = start;
        for token in self.tokens.get(first..).unwrap_or_default() {
            if token.start >= end {
                break;
            }
            let Some(style) = token.kind.style() else {
                continue;
            };
            let from = token.start.max(at);
            let to = token.end.min(end);
            if from >= to {
                continue;
            }
            out.push_str(text.get(at - start..from - start).unwrap_or(""));
            out.push_str(&style.paint(
                text.get(from - start..to - start).unwrap_or(""),
                /* on = */ true,
            ));
            at = to;
        }
        out.push_str(text.get(at - start..).unwrap_or(""));
        out
    }
}

/// One line of Rust with its tokens coloured, or as it is when `color` is unset.
#[cfg(test)]
pub(super) fn highlight_rust(line: &str, color: bool) -> String {
    Source::from_lines("", vec![line.to_owned()]).highlighted(1, color)
}

/// Syntax category for one slice of a Rust source line in the TUI.
#[cfg(feature = "tui")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RustSpanKind {
    Plain,
    Keyword,
    Str,
    Comment,
    Number,
    Macro,
}

/// Splits one Rust source line into syntax-tagged slices for TUI rendering.
#[cfg(feature = "tui")]
#[must_use]
pub(crate) fn rust_line_spans(line: &str) -> Vec<(RustSpanKind, &str)> {
    let tokens = lex(line);
    let mut spans = Vec::new();
    let mut at = 0;
    for token in tokens {
        let kind = match token.kind {
            Kind::Keyword => RustSpanKind::Keyword,
            Kind::Str => RustSpanKind::Str,
            Kind::Comment => RustSpanKind::Comment,
            Kind::Number => RustSpanKind::Number,
            Kind::Macro => RustSpanKind::Macro,
            Kind::Open | Kind::Close => continue,
        };
        if token.start > at
            && let Some(plain) = line.get(at..token.start)
        {
            spans.push((RustSpanKind::Plain, plain));
        }
        if let Some(slice) = line.get(token.start..token.end) {
            spans.push((kind, slice));
        }
        at = token.end;
    }
    if at < line.len()
        && let Some(tail) = line.get(at..)
    {
        spans.push((RustSpanKind::Plain, tail));
    }
    spans
}

/// Sanitizes a table cell so control characters cannot reach the terminal and
/// embedded line breaks or tabs cannot distort column alignment.
fn clean_cell(raw: &str) -> String {
    sanitize(raw)
        .chars()
        .map(|c| match c {
            '\n' | '\r' | '\t' => ' ',
            other => other,
        })
        .collect()
}

/// Clamps `text` to at most `max_width` characters, appending `...` when truncated.
fn truncate_cell(text: &str, max_width: usize) -> String {
    const ELLIPSIS: &str = "...";
    let count = text.chars().count();
    if count <= max_width {
        return text.to_owned();
    }
    if max_width <= ELLIPSIS.len() {
        return text.chars().take(max_width).collect();
    }
    let mut out: String = text.chars().take(max_width - ELLIPSIS.len()).collect();
    out.push_str(ELLIPSIS);
    out
}

/// Truncates `text` to `width` characters and pads the right side with spaces.
fn pad_cell(text: &str, width: usize) -> String {
    let clamped = truncate_cell(text, width);
    let len = clamped.chars().count();
    let mut out = String::with_capacity(clamped.len() + width.saturating_sub(len));
    out.push_str(&clamped);
    for _ in len..width {
        out.push(' ');
    }
    out
}

/// Renders one horizontal Unicode box border (`┌─┬─┐`, `├─┼─┤`, or `└─┴─┘`).
fn table_border(left: char, mid: char, right: char, widths: &[usize], color: bool) -> String {
    let mut line = String::new();
    line.push(left);
    for (idx, &width) in widths.iter().enumerate() {
        if idx > 0 {
            line.push(mid);
        }
        for _ in 0..(width + 2) {
            line.push('─');
        }
    }
    line.push(right);
    TABLE_BORDER.paint(line, color)
}

/// Renders `rows` under `headers` as a Unicode box-drawing table.
///
/// Every header and cell is sanitized through [`sanitize`] and clamped to
/// `max_col_widths` with `...` truncation. Returns a clean empty-state line
/// when `headers` or `rows` is empty.
#[must_use]
pub(super) fn render_table(
    headers: &[&str],
    rows: &[Vec<String>],
    max_col_widths: &[usize],
    empty_message: &str,
    color: bool,
) -> String {
    if headers.is_empty() || rows.is_empty() {
        return palette::DIM.paint(format!("  {}", clean_cell(empty_message)), color);
    }

    let clean_headers: Vec<String> = headers.iter().map(|h| clean_cell(h)).collect();
    let clean_rows: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            (0..headers.len())
                .map(|col| {
                    row.get(col)
                        .map_or_else(String::new, |cell| clean_cell(cell))
                })
                .collect()
        })
        .collect();

    const DEFAULT_COL_MAX_WIDTH: usize = 40;
    let widths: Vec<usize> = (0..headers.len())
        .map(|col| {
            let cap = max_col_widths
                .get(col)
                .copied()
                .unwrap_or(DEFAULT_COL_MAX_WIDTH)
                .max(1);
            let mut width = clean_headers[col].chars().count().min(cap);
            for row in &clean_rows {
                width = width.max(row[col].chars().count().min(cap));
            }
            width.max(1)
        })
        .collect();

    let pipe = TABLE_BORDER.paint("│", color);
    let mut out = String::new();
    out.push_str(&table_border('┌', '┬', '┐', &widths, color));
    out.push('\n');

    out.push_str(&pipe);
    for (col, header) in clean_headers.iter().enumerate() {
        out.push(' ');
        out.push_str(&TABLE_HEADER.paint(pad_cell(header, widths[col]), color));
        out.push(' ');
        out.push_str(&pipe);
    }
    out.push('\n');

    out.push_str(&table_border('├', '┼', '┤', &widths, color));
    for row in &clean_rows {
        out.push('\n');
        out.push_str(&pipe);
        for (col, cell) in row.iter().enumerate() {
            out.push(' ');
            out.push_str(&pad_cell(cell, widths[col]));
            out.push(' ');
            out.push_str(&pipe);
        }
    }
    out.push('\n');
    out.push_str(&table_border('└', '┴', '┘', &widths, color));
    out
}

/// The index after a JSON number starting at `at`.
fn json_number_end(bytes: &[u8], at: usize) -> usize {
    let mut end = at;
    if bytes.get(end) == Some(&b'-') {
        end += 1;
    }
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        end += 1;
    }
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
        end += 1;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exp = end + 1;
        if matches!(bytes.get(exp), Some(b'+' | b'-')) {
            exp += 1;
        }
        if bytes.get(exp).is_some_and(u8::is_ascii_digit) {
            end = exp;
            while bytes.get(end).is_some_and(u8::is_ascii_digit) {
                end += 1;
            }
        }
    }
    end
}

/// The index after `true`, `false`, or `null` at `at` when bounded as a word.
fn json_literal_end(text: &str, at: usize) -> Option<usize> {
    let rest = text.get(at..)?;
    for word in ["true", "false", "null"] {
        if rest.starts_with(word) {
            let end = at + word.len();
            let boundary = text
                .as_bytes()
                .get(end)
                .is_none_or(|&b| !(b.is_ascii_alphanumeric() || b == b'_'));
            if boundary {
                return Some(end);
            }
        }
    }
    None
}

/// Writes `text` into `out` using `style`, logging any unexpected write failure.
fn push_styled(style: Style, out: &mut String, text: &str) {
    if let Err(error) = style.write(out, text, true) {
        tracing::warn!(%error, "syntax highlighting buffer write failed");
    }
}

/// Syntax-highlights JSON text using ANSI styles when `color` is enabled.
///
/// Input always passes through [`sanitize`] first so untrusted page data
/// cannot inject terminal escape sequences.
#[must_use]
pub(super) fn highlight_json(text: &str, color: bool) -> String {
    let clean = sanitize(text);
    if !color {
        return clean;
    }
    let bytes = clean.as_bytes();
    let mut out = String::with_capacity(clean.len().saturating_mul(2));
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'"' => {
                let end = string_end(bytes, at + 1);
                let mut next = end;
                while bytes
                    .get(next)
                    .is_some_and(|&b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
                {
                    next += 1;
                }
                let style = if bytes.get(next) == Some(&b':') {
                    JSON_KEY
                } else {
                    JSON_STRING
                };
                if let Some(slice) = clean.get(at..end) {
                    push_styled(style, &mut out, slice);
                }
                at = end;
            }
            b'{' | b'}' | b'[' | b']' | b':' | b',' => {
                if let Some(slice) = clean.get(at..at + 1) {
                    push_styled(JSON_PUNCT, &mut out, slice);
                }
                at += 1;
            }
            b'0'..=b'9' => {
                let end = json_number_end(bytes, at);
                if let Some(slice) = clean.get(at..end) {
                    push_styled(JSON_NUMBER, &mut out, slice);
                }
                at = end;
            }
            b'-' if bytes.get(at + 1).is_some_and(u8::is_ascii_digit) => {
                let end = json_number_end(bytes, at);
                if let Some(slice) = clean.get(at..end) {
                    push_styled(JSON_NUMBER, &mut out, slice);
                }
                at = end;
            }
            b't' | b'f' | b'n' => {
                if let Some(end) = json_literal_end(&clean, at) {
                    if let Some(slice) = clean.get(at..end) {
                        push_styled(JSON_LITERAL, &mut out, slice);
                    }
                    at = end;
                } else if let Some(ch) = clean.get(at..).and_then(|s| s.chars().next()) {
                    out.push(ch);
                    at += ch.len_utf8();
                } else {
                    break;
                }
            }
            _ => {
                if let Some(ch) = clean.get(at..).and_then(|s| s.chars().next()) {
                    out.push(ch);
                    at += ch.len_utf8();
                } else {
                    break;
                }
            }
        }
    }
    out
}

/// Highlights a quoted HTML attribute value starting at `at` with quote byte `quote`.
fn highlight_html_quoted(clean: &str, at: usize, quote: u8, out: &mut String) -> usize {
    let bytes = clean.as_bytes();
    let end = bytes
        .get(at + 1..)
        .and_then(|rest| rest.iter().position(|&b| b == quote))
        .map_or(bytes.len(), |offset| at + 1 + offset + 1);
    if let Some(val) = clean.get(at..end) {
        push_styled(HTML_ATTR_VALUE, out, val);
    }
    end
}

/// Highlights an HTML attribute value right after `=`, preserving leading spaces.
fn highlight_html_attr_value(clean: &str, at: usize, out: &mut String) -> usize {
    let bytes = clean.as_bytes();
    let mut pos = at;
    while bytes
        .get(pos)
        .is_some_and(|&b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
    {
        pos += 1;
    }
    if let Some(ws) = clean.get(at..pos) {
        out.push_str(ws);
    }
    match bytes.get(pos) {
        Some(&quote @ (b'"' | b'\'')) => highlight_html_quoted(clean, pos, quote, out),
        Some(&b'>') | None => pos,
        Some(_) => {
            let start = pos;
            while let Some(ch) = clean.get(pos..).and_then(|s| s.chars().next()) {
                if ch.is_ascii_whitespace() || ch == '>' {
                    break;
                }
                if ch == '/' && bytes.get(pos + 1) == Some(&b'>') {
                    break;
                }
                pos += ch.len_utf8();
            }
            if let Some(val) = clean.get(start..pos) {
                push_styled(HTML_ATTR_VALUE, out, val);
            }
            pos
        }
    }
}

/// Highlights one HTML tag starting at `at` (`<tag ...>`, `</tag>`, `<br/>`)
/// and returns the byte index immediately after the tag.
fn highlight_html_tag(clean: &str, at: usize, out: &mut String) -> usize {
    let bytes = clean.as_bytes();
    let mut pos = at + 1;
    if bytes.get(pos) == Some(&b'/') {
        pos += 1;
    }
    let mut name_end = pos;
    while bytes
        .get(name_end)
        .is_some_and(|&b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b':' | b'_'))
    {
        name_end += 1;
    }
    if let Some(head) = clean.get(at..name_end) {
        push_styled(HTML_TAG, out, head);
    }
    pos = name_end;

    while let Some(&byte) = bytes.get(pos) {
        match byte {
            b'>' => {
                push_styled(HTML_TAG, out, ">");
                return pos + 1;
            }
            b'/' if bytes.get(pos + 1) == Some(&b'>') => {
                push_styled(HTML_TAG, out, "/>");
                return pos + 2;
            }
            b' ' | b'\t' | b'\n' | b'\r' => {
                let start = pos;
                while bytes
                    .get(pos)
                    .is_some_and(|&b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
                {
                    pos += 1;
                }
                if let Some(ws) = clean.get(start..pos) {
                    out.push_str(ws);
                }
            }
            b'=' => {
                push_styled(palette::DIM, out, "=");
                pos += 1;
                pos = highlight_html_attr_value(clean, pos, out);
            }
            b'"' | b'\'' => {
                pos = highlight_html_quoted(clean, pos, byte, out);
            }
            b'/' => {
                push_styled(HTML_TAG, out, "/");
                pos += 1;
            }
            _ => {
                let start = pos;
                while let Some(ch) = clean.get(pos..).and_then(|s| s.chars().next()) {
                    if ch.is_ascii_whitespace() || matches!(ch, '=' | '>' | '/' | '"' | '\'') {
                        break;
                    }
                    pos += ch.len_utf8();
                }
                if pos == start {
                    break;
                }
                if let Some(attr) = clean.get(start..pos) {
                    push_styled(HTML_ATTR_NAME, out, attr);
                }
            }
        }
    }
    pos
}

/// Syntax-highlights HTML markup using ANSI styles when `color` is enabled.
///
/// Input always passes through [`sanitize`] first so untrusted page data
/// cannot inject terminal escape sequences.
#[must_use]
pub(super) fn highlight_html(text: &str, color: bool) -> String {
    let clean = sanitize(text);
    if !color {
        return clean;
    }
    let bytes = clean.as_bytes();
    let mut out = String::with_capacity(clean.len().saturating_mul(2));
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        if byte == b'<' {
            let rest = clean.get(at..).unwrap_or("");
            const HTML_COMMENT_OPEN: &str = "<!--";
            const HTML_COMMENT_CLOSE: &str = "-->";
            if rest.starts_with(HTML_COMMENT_OPEN) {
                let end = rest
                    .get(HTML_COMMENT_OPEN.len()..)
                    .and_then(|body| body.find(HTML_COMMENT_CLOSE))
                    .map_or(clean.len(), |offset| {
                        at + HTML_COMMENT_OPEN.len() + offset + HTML_COMMENT_CLOSE.len()
                    });
                if let Some(comment) = clean.get(at..end) {
                    push_styled(HTML_COMMENT, &mut out, comment);
                }
                at = end;
            } else if rest.starts_with("<!") {
                let end = rest.find('>').map_or(clean.len(), |offset| at + offset + 1);
                if let Some(decl) = clean.get(at..end) {
                    push_styled(HTML_TAG, &mut out, decl);
                }
                at = end;
            } else if bytes.get(at + 1).is_some_and(|&b| {
                b.is_ascii_alphabetic()
                    || (b == b'/' && bytes.get(at + 2).is_some_and(u8::is_ascii_alphabetic))
            }) {
                at = highlight_html_tag(&clean, at, &mut out);
            } else {
                out.push('<');
                at += 1;
            }
        } else {
            let next_lt = bytes
                .get(at..)
                .and_then(|rest| rest.iter().position(|&b| b == b'<'))
                .map_or(bytes.len(), |offset| at + offset);
            if let Some(plain) = clean.get(at..next_lt) {
                out.push_str(plain);
            }
            at = next_lt;
        }
    }
    out
}

/// What a marked line is marked for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MarkKind {
    /// Where the pause is (`->`).
    Current,
    /// A line that names what failed (`>>`).
    Failing,
}

/// A marked line of a listing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Mark {
    line: usize,
    kind: MarkKind,
}

/// Which lines of a source to show, and which of them to mark.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct View {
    first: usize,
    last: usize,
    marks: Vec<Mark>,
    /// Lines before `first` are left out.
    cut_before: bool,
    /// Lines after `last` are left out.
    cut_after: bool,
}

/// Whether the pause is before, after or around the whole body of a test
/// (`--debug-on-start`, `--sbdb`, `--debug-on-exit`), as opposed to a call in it.
const fn body_kind(kind: PromptKind) -> bool {
    matches!(
        kind,
        PromptKind::Trace | PromptKind::PostMortem | PromptKind::FinalTrace
    )
}

/// The lines to show for a pause of `kind` at `spot_line`.
///
/// A breakpoint shows a window around its line. The other kinds point at the
/// `run` call that holds the test, so they show the body, from that line to
/// its matching brace, cut to a window when it is long. After a failure the
/// lines that mention the failing selector or address are marked; with none
/// to mark, the `run` line is.
pub(super) fn view_for(
    source: &Source,
    kind: PromptKind,
    spot_line: usize,
    failure: Option<&Failure>,
    long: bool,
) -> View {
    let total = source.len();
    let spot = spot_line.clamp(1, total.max(1));
    if !body_kind(kind) {
        let radius = if long { LONG_WINDOW } else { WINDOW };
        let first = spot.saturating_sub(radius).max(1);
        let last = (spot + radius).min(total);
        return View {
            first,
            last,
            marks: vec![Mark {
                line: spot,
                kind: MarkKind::Current,
            }],
            cut_before: first > 1,
            cut_after: last < total,
        };
    }
    let end = source
        .body_end(spot)
        .unwrap_or_else(|| spot + 2 * WINDOW)
        .min(total);
    let mut marks: Vec<Mark> = Vec::new();
    if kind == PromptKind::PostMortem
        && let Some(failure) = failure
    {
        marks = (spot..=end)
            .filter(|&number| {
                source
                    .line(number)
                    .is_some_and(|text| failure.needles().any(|needle| text.contains(needle)))
            })
            .map(|line| Mark {
                line,
                kind: MarkKind::Failing,
            })
            .collect();
    }
    if marks.is_empty() {
        marks.push(Mark {
            line: spot,
            kind: MarkKind::Current,
        });
    }
    let most = if long {
        MAX_LONG_BODY_LINES
    } else {
        MAX_BODY_LINES
    };
    const FOCUS_CONTEXT_DIVISOR: usize = 3;
    let (mut first, mut last) = (spot, end);
    if last - first + 1 > most {
        let focus = marks.first().map_or(spot, |mark| mark.line);
        first = focus.saturating_sub(most / FOCUS_CONTEXT_DIVISOR).max(spot);
        last = first + most - 1;
        if last > end {
            last = end;
            first = (end + 1 - most).max(spot);
        }
    }
    View {
        first,
        last,
        marks,
        cut_before: first > spot,
        cut_after: last < end,
    }
}

/// The marker and the bar of a marked line.
const fn bar_for(mark: MarkKind, kind: PromptKind) -> (&'static str, Style) {
    match (mark, kind) {
        (MarkKind::Failing, _) => (">>", FAILING_BAR),
        (MarkKind::Current, PromptKind::PostMortem) => ("->", POST_MORTEM_BAR),
        (MarkKind::Current, _) => ("->", CURRENT_BAR),
    }
}

/// The numbered lines of `view`, one per line of text.
///
/// Layout: a right-aligned line number, then a two-character marker column,
/// then the code. With `color` the numbers are cyan, the code is coloured by
/// token, and a marked line is highlighted with its marker symbol.
pub(super) fn render_listing(
    source: &Source,
    view: &View,
    kind: PromptKind,
    color: bool,
) -> String {
    let mut out = String::new();
    if view.cut_before {
        let _ = writeln!(out, "{}", palette::DIM.paint(DOTS, color));
    }
    for number in view.first..=view.last {
        let Some(text) = source.line(number) else {
            break;
        };
        let shown = LINE_NUMBER.paint(format!("{number:>4}"), color);
        match view.marks.iter().find(|mark| mark.line == number) {
            Some(mark) => {
                let (symbol, bar) = bar_for(mark.kind, kind);
                let body = format!("{symbol} {text}");
                let _ = writeln!(out, "{shown}  {}", bar.paint(body, color));
            }
            None if text.is_empty() => {
                let _ = writeln!(out, "{shown}");
            }
            None => {
                let _ = writeln!(out, "{shown}     {}", source.highlighted(number, color));
            }
        }
    }
    if view.cut_after {
        let _ = writeln!(out, "{}", palette::DIM.paint(DOTS, color));
    }
    out
}

/// `> file(line)` and a newline, with the file magenta and the line cyan, and
/// ` test body` before the newline when the pause is the `run` call that holds
/// the test (the kinds that are not a breakpoint).
fn spot_header(kind: PromptKind, file: &str, line: u32, color: bool) -> String {
    format!(
        "> {}({}){}\n",
        FILE_NAME.paint(sanitize(file), color),
        LINE_NUMBER.paint(line, color),
        if body_kind(kind) { " test body" } else { "" }
    )
}

/// The header alone, for the `w` command: the file where it was found when it
/// can be read, else as the compiler recorded it.
pub(super) fn where_header(kind: PromptKind, spot: &SourceSpot, color: bool) -> String {
    let file = match Source::read(spot) {
        Some(source) => source.path().display().to_string(),
        None => {
            tracing::debug!(
                file = spot.file(),
                "source file unavailable; using recorded location"
            );
            spot.file().to_owned()
        }
    };
    spot_header(kind, &file, spot.line(), color)
}

/// The header and the listing of a pause, ending with a blank line; empty
/// when the scene has no spot.
///
/// The header is `> file(line)`, with the file magenta and the line cyan, and
/// ` test body` after it when the spot is the `run` call that holds the test.
/// With `long` the window is wider (the `ll` command).
pub(super) fn code_block(kind: PromptKind, scene: &Scene, long: bool, color: bool) -> String {
    let Some(spot) = scene.spot() else {
        return String::new();
    };
    let source = Source::read(spot);
    let file = source.as_ref().map_or_else(
        || sanitize(spot.file()),
        |source| sanitize(&source.path().display().to_string()),
    );
    let mut out = spot_header(kind, &file, spot.line(), color);
    match source {
        Some(source) => {
            let line = usize::try_from(spot.line()).unwrap_or(1);
            let view = view_for(&source, kind, line, scene.failure(), long);
            out.push_str(&render_listing(&source, &view, kind, color));
        }
        None => {
            let _ = writeln!(
                out,
                "{}",
                palette::DIM.paint("  (the source file is not here)", color)
            );
        }
    }
    out.push('\n');
    out
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
