//! Automatic source format detection for test scripts.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ConverterError;

/// Requested input format (`auto` or an explicit source format).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum SourceFormat {
    /// Detect the input format automatically.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    /// Selenium IDE `.side` JSON.
    #[serde(rename = "selenium-ide")]
    SeleniumIde,
    /// Playwright JS/TS test script.
    #[serde(rename = "playwright")]
    Playwright,
    /// Puppeteer JS/TS or Chrome DevTools Recorder JSON.
    #[serde(rename = "puppeteer")]
    Puppeteer,
    /// Python SeleniumBase (`BaseCase` or `sb.cdp`).
    #[serde(rename = "python-sb")]
    PythonSb,
}

impl SourceFormat {
    /// Canonical kebab-case wire identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::SeleniumIde => "selenium-ide",
            Self::Playwright => "playwright",
            Self::Puppeteer => "puppeteer",
            Self::PythonSb => "python-sb",
        }
    }
}

impl fmt::Display for SourceFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SourceFormat {
    type Err = ConverterError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "selenium-ide" | "side" => Ok(Self::SeleniumIde),
            "playwright" | "pw" => Ok(Self::Playwright),
            "puppeteer" | "devtools" | "replay" => Ok(Self::Puppeteer),
            "python-sb" | "python" | "seleniumbase" => Ok(Self::PythonSb),
            other => Err(ConverterError::UnknownSourceFormat(other.to_owned())),
        }
    }
}

/// Concrete source format resolved from input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DetectedFormat {
    /// Selenium IDE `.side` JSON.
    #[serde(rename = "selenium-ide")]
    SeleniumIde,
    /// Playwright JS/TS test script.
    #[serde(rename = "playwright")]
    Playwright,
    /// Puppeteer JS/TS or Chrome DevTools Recorder JSON.
    #[serde(rename = "puppeteer")]
    Puppeteer,
    /// Python SeleniumBase (`BaseCase` or `sb.cdp`).
    #[serde(rename = "python-sb")]
    PythonSb,
}

impl DetectedFormat {
    /// Canonical kebab-case wire identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SeleniumIde => "selenium-ide",
            Self::Playwright => "playwright",
            Self::Puppeteer => "puppeteer",
            Self::PythonSb => "python-sb",
        }
    }
}

impl fmt::Display for DetectedFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for DetectedFormat {
    type Err = ConverterError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "selenium-ide" | "side" => Ok(Self::SeleniumIde),
            "playwright" | "pw" => Ok(Self::Playwright),
            "puppeteer" | "devtools" | "replay" => Ok(Self::Puppeteer),
            "python-sb" | "python" | "seleniumbase" => Ok(Self::PythonSb),
            other => Err(ConverterError::UnknownSourceFormat(other.to_owned())),
        }
    }
}

/// Output format produced by `convert_script`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum TargetFormat {
    /// `seleniumbase-rs` WebDriver `BaseCase` Rust source.
    #[default]
    #[serde(rename = "basecase")]
    Basecase,
    /// `seleniumbase-rs` pure CDP `sb_cdp` Rust source.
    #[serde(rename = "cdp")]
    Cdp,
    /// Chrome DevTools Recorder `@puppeteer/replay` JSON.
    #[serde(rename = "replay")]
    Replay,
}

impl fmt::Display for TargetFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Basecase => "basecase",
            Self::Cdp => "cdp",
            Self::Replay => "replay",
        })
    }
}

impl FromStr for TargetFormat {
    type Err = ConverterError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "basecase" | "webdriver" => Ok(Self::Basecase),
            "cdp" | "sb_cdp" => Ok(Self::Cdp),
            "replay" | "devtools" => Ok(Self::Replay),
            other => Err(ConverterError::UnknownTargetFormat(other.to_owned())),
        }
    }
}

/// Export format accepted by `generate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ExportFormat {
    /// `seleniumbase-rs` pure CDP Rust source.
    #[serde(rename = "cdp")]
    Cdp,
    /// `seleniumbase-rs` WebDriver `BaseCase` Rust source.
    #[serde(rename = "basecase")]
    Basecase,
    /// Chrome DevTools Recorder JSON.
    #[serde(rename = "devtools")]
    Devtools,
}

impl ExportFormat {
    /// Canonical kebab-case wire identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cdp => "cdp",
            Self::Basecase => "basecase",
            Self::Devtools => "devtools",
        }
    }
}

impl fmt::Display for ExportFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ExportFormat {
    type Err = ConverterError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cdp" | "sb_cdp" => Ok(Self::Cdp),
            "basecase" | "webdriver" => Ok(Self::Basecase),
            "devtools" | "replay" => Ok(Self::Devtools),
            other => Err(ConverterError::UnknownExportFormat(other.to_owned())),
        }
    }
}

impl TargetFormat {
    /// Converts a converter target format to a codegen export format.
    #[must_use]
    pub const fn to_export_format(self) -> ExportFormat {
        match self {
            Self::Basecase => ExportFormat::Basecase,
            Self::Cdp => ExportFormat::Cdp,
            Self::Replay => ExportFormat::Devtools,
        }
    }
}

/// Infers the source script format from JSON shape or framework API markers.
#[must_use]
pub fn detect_format(source: &str) -> DetectedFormat {
    let trimmed = source.trim();
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(parsed) = serde_json::from_str::<Value>(trimmed)
    {
        if let Some(obj) = parsed.as_object() {
            if obj.get("tests").is_some_and(Value::is_array)
                || obj.get("commands").is_some_and(Value::is_array)
            {
                return DetectedFormat::SeleniumIde;
            }
            if obj.get("steps").is_some_and(Value::is_array) {
                return DetectedFormat::Puppeteer;
            }
        } else if let Some(arr) = parsed.as_array()
            && arr
                .first()
                .and_then(Value::as_object)
                .is_some_and(|first| first.contains_key("command"))
        {
            return DetectedFormat::SeleniumIde;
        }
    }

    let mut py_score: u32 = 0;
    let mut pw_score: u32 = 0;
    let mut pup_score: u32 = 0;

    if has_python_header_marker(trimmed) {
        py_score += 5;
    }
    if has_python_sb_call(trimmed) {
        py_score += 4;
    }

    if has_playwright_import(trimmed) {
        pw_score += 5;
    }
    if has_playwright_call(trimmed) {
        pw_score += 4;
    }
    if has_word_call(trimmed, "expect") {
        pw_score += 3;
    }

    if has_puppeteer_import(trimmed) {
        pup_score += 5;
    }
    if has_puppeteer_call(trimmed) {
        pup_score += 3;
    }
    if has_page_method_call(trimmed, "type") && !has_page_method_call(trimmed, "fill") {
        pup_score += 2;
    }

    if py_score >= pw_score && py_score >= pup_score && py_score > 0 {
        return DetectedFormat::PythonSb;
    }
    if pup_score > pw_score && pup_score > 0 {
        return DetectedFormat::Puppeteer;
    }
    DetectedFormat::Playwright
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_word_boundary_before(haystack: &[u8], idx: usize) -> bool {
    idx == 0 || !is_ident_byte(haystack[idx - 1])
}

fn is_word_boundary_after(haystack: &[u8], end: usize) -> bool {
    end >= haystack.len() || !is_ident_byte(haystack[end])
}

fn skip_spaces(bytes: &[u8], mut idx: usize) -> usize {
    while idx < bytes.len() && matches!(bytes[idx], b' ' | b'\t' | b'\r' | b'\n') {
        idx += 1;
    }
    idx
}

fn scan_ident(bytes: &[u8], start: usize) -> usize {
    let mut idx = start;
    while idx < bytes.len() && is_ident_byte(bytes[idx]) {
        idx += 1;
    }
    idx
}

fn has_word_call(text: &str, name: &str) -> bool {
    let bytes = text.as_bytes();
    let needle = name.as_bytes();
    let mut offset = 0;
    while let Some(pos) = text[offset..].find(name) {
        let start = offset + pos;
        let end = start + needle.len();
        if is_word_boundary_before(bytes, start) {
            let after = skip_spaces(bytes, end);
            if bytes.get(after) == Some(&b'(') {
                return true;
            }
        }
        offset = start + 1;
    }
    false
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ImportSyntax {
    FromKeyword,
    RequireCall,
}

fn has_quoted_module(text: &str, keyword: &str, module: &str, syntax: ImportSyntax) -> bool {
    let bytes = text.as_bytes();
    let mut offset = 0;
    while let Some(pos) = text.get(offset..).and_then(|s| s.find(keyword)) {
        let start = offset + pos;
        let mut idx = start + keyword.len();
        if syntax == ImportSyntax::RequireCall {
            if bytes.get(idx) != Some(&b'(') {
                offset = start + 1;
                continue;
            }
            idx = skip_spaces(bytes, idx + 1);
        } else {
            let next = skip_spaces(bytes, idx);
            if next == idx {
                offset = start + 1;
                continue;
            }
            idx = next;
        }
        if let Some(&q @ (b'\'' | b'"')) = bytes.get(idx)
            && let Some(rest) = text.get(idx + 1..)
            && rest.starts_with(module)
            && rest.as_bytes().get(module.len()) == Some(&q)
        {
            if syntax == ImportSyntax::FromKeyword {
                return true;
            }
            let after = skip_spaces(bytes, idx + 1 + module.len() + 1);
            if bytes.get(after) == Some(&b')') {
                return true;
            }
        }
        offset = start + 1;
    }
    false
}

fn has_python_header_marker(text: &str) -> bool {
    let bytes = text.as_bytes();
    // `from seleniumbase`
    let mut offset = 0;
    while let Some(pos) = text[offset..].find("from") {
        let start = offset + pos;
        if is_word_boundary_before(bytes, start) {
            let after = skip_spaces(bytes, start + 4);
            if after > start + 4
                && text[after..].starts_with("seleniumbase")
                && is_word_boundary_after(bytes, after + "seleniumbase".len())
            {
                return true;
            }
        }
        offset = start + 1;
    }
    // `class Foo(BaseCase)`
    offset = 0;
    while let Some(pos) = text[offset..].find("class") {
        let start = offset + pos;
        if is_word_boundary_before(bytes, start) {
            let after_kw = skip_spaces(bytes, start + 5);
            let name_end = scan_ident(bytes, after_kw);
            if after_kw > start + 5 && name_end > after_kw {
                let open = skip_spaces(bytes, name_end);
                if bytes.get(open) == Some(&b'(') {
                    let base = skip_spaces(bytes, open + 1);
                    if text[base..].starts_with("BaseCase") {
                        let close = skip_spaces(bytes, base + "BaseCase".len());
                        if bytes.get(close) == Some(&b')') {
                            return true;
                        }
                    }
                }
            }
        }
        offset = start + 1;
    }
    // `def test_...`
    offset = 0;
    while let Some(pos) = text[offset..].find("def") {
        let start = offset + pos;
        if is_word_boundary_before(bytes, start) {
            let after = skip_spaces(bytes, start + 3);
            if after > start + 3 && text[after..].starts_with("test_") {
                let end = scan_ident(bytes, after + 5);
                if end > after + 5 {
                    return true;
                }
            }
        }
        offset = start + 1;
    }
    // `with SB(`
    offset = 0;
    while let Some(pos) = text[offset..].find("with") {
        let start = offset + pos;
        if is_word_boundary_before(bytes, start) {
            let after = skip_spaces(bytes, start + 4);
            if after > start + 4 && text[after..].starts_with("SB") {
                let open = skip_spaces(bytes, after + 2);
                if bytes.get(open) == Some(&b'(') {
                    return true;
                }
            }
        }
        offset = start + 1;
    }
    false
}

fn has_python_sb_call(text: &str) -> bool {
    const METHODS: &[&str] = &[
        "open",
        "click",
        "double_click",
        "update_text",
        "press_keys",
        "assert_text",
        "assert_exact_text",
        "assert_element",
        "assert_title",
        "wait_for_element",
        "save_screenshot",
        "check_if_unchecked",
        "uncheck_if_checked",
        "sleep",
    ];
    let bytes = text.as_bytes();
    for receiver in ["self.", "sb."] {
        let mut offset = 0;
        while let Some(pos) = text[offset..].find(receiver) {
            let start = offset + pos;
            if is_word_boundary_before(bytes, start) {
                let mut method_start = start + receiver.len();
                if text[method_start..].starts_with("cdp.") {
                    method_start += 4;
                }
                let method_end = scan_ident(bytes, method_start);
                let method = &text[method_start..method_end];
                let after = skip_spaces(bytes, method_end);
                if bytes.get(after) == Some(&b'(')
                    && (METHODS.contains(&method)
                        || (method.starts_with("select_option_by_")
                            && method.len() > "select_option_by_".len()))
                {
                    return true;
                }
            }
            offset = start + 1;
        }
    }
    false
}

fn has_playwright_import(text: &str) -> bool {
    has_quoted_module(text, "from", "@playwright/test", ImportSyntax::FromKeyword)
        || has_quoted_module(
            text,
            "require",
            "@playwright/test",
            ImportSyntax::RequireCall,
        )
        || has_quoted_module(text, "from", "playwright", ImportSyntax::FromKeyword)
}

fn has_page_method_call(text: &str, method: &str) -> bool {
    let bytes = text.as_bytes();
    let mut offset = 0;
    while let Some(pos) = text[offset..].find("page.") {
        let start = offset + pos;
        if is_word_boundary_before(bytes, start) {
            let m_start = start + 5;
            let m_end = scan_ident(bytes, m_start);
            if &text[m_start..m_end] == method {
                let after = skip_spaces(bytes, m_end);
                if bytes.get(after) == Some(&b'(') {
                    return true;
                }
            }
        }
        offset = start + 1;
    }
    false
}

fn has_playwright_call(text: &str) -> bool {
    const METHODS: &[&str] = &[
        "fill",
        "locator",
        "getByRole",
        "getByText",
        "getByLabel",
        "getByPlaceholder",
        "getByTestId",
        "selectOption",
        "waitForTimeout",
        "waitForLoadState",
        "check",
        "uncheck",
        "dblclick",
        "press",
    ];
    METHODS.iter().any(|m| has_page_method_call(text, m))
}

fn has_puppeteer_import(text: &str) -> bool {
    has_quoted_module(text, "require", "puppeteer", ImportSyntax::RequireCall)
        || has_quoted_module(text, "from", "puppeteer", ImportSyntax::FromKeyword)
        || has_word_call(text, "puppeteer.launch")
}

fn has_puppeteer_call(text: &str) -> bool {
    ["waitForNavigation", "select", "setViewport"]
        .iter()
        .any(|m| has_page_method_call(text, m))
        || has_word_call(text, "page.keyboard.press")
}
