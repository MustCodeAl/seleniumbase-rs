//! Pure-Rust test script converter and step code generator for `seleniumbase-rs`.
//!
//! Converts Selenium IDE (`.side`), Playwright (JS/TS), Puppeteer / Chrome DevTools
//! Recorder JSON, and Python SeleniumBase scripts into canonical [`Step`] sequences,
//! and emits `seleniumbase-rs` `BaseCase`, `sb_cdp`, or Chrome DevTools Recorder JSON.
//!
//! Zero async runtime or networking dependencies — compiles cleanly to native targets
//! and `wasm32-unknown-unknown` (used by `seleniumbase-rs-companion`).

#![forbid(unsafe_code)]

pub mod codegen;
pub mod detect;
pub mod escape;
pub mod parsers;
pub mod rust_fmt;
mod step_type;
pub mod steps;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use codegen::{
    BasecaseStatements, CdpStatements, Entry, ProgramOptions, ReplayOptions, ReplayRecording,
    SecretNote, Viewport, basecase_program, basecase_statements, cdp_program, cdp_statements,
    from_replay, to_replay,
};
pub use detect::{DetectedFormat, ExportFormat, SourceFormat, TargetFormat, detect_format};
pub use escape::{css_escape, css_string, normalize_space, xpath_literal};
pub use parsers::{parse_playwright, parse_puppeteer, parse_python_sb, parse_selenium_ide};
pub use rust_fmt::{comment_text, env_name, fn_ident, rust_str, test_ident};
pub use steps::{
    Candidate, SelectorSyntax, Step, StepType, Target, pick_selector, selector_syntax, target_of,
};

/// Errors produced during test script conversion or code export.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ConverterError {
    /// Input script was empty or contained only whitespace.
    #[error("input script is empty")]
    EmptySource,
    /// JSON input failed to parse.
    #[error("Invalid {format} JSON: {source}")]
    InvalidJson {
        /// Human-readable format label (`Selenium IDE`, `DevTools Recorder`).
        format: &'static str,
        /// Underlying JSON syntax error.
        #[source]
        source: serde_json::Error,
    },
    /// Parsed JSON did not match the expected document structure.
    #[error("{0}")]
    InvalidStructure(String),
    /// Unknown source script format name.
    #[error("unknown source format {0:?}")]
    UnknownSourceFormat(String),
    /// Unknown conversion target format name.
    #[error("unknown target format {0:?}")]
    UnknownTargetFormat(String),
    /// Unknown codegen export format name.
    #[error("unknown export format {0:?}")]
    UnknownExportFormat(String),
}

/// Intermediate result of parsing a script into canonical [`Step`]s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParsedScript {
    /// Extracted or fallback test title.
    pub title: String,
    /// Parsed steps.
    pub steps: Vec<Step>,
    /// Non-fatal conversion warnings (unsupported commands, combined tests, etc.).
    pub warnings: Vec<String>,
}

/// Options accepted by [`convert_script`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertOptions {
    /// Source format override (`auto` by default).
    #[serde(default)]
    pub format: Option<SourceFormat>,
    /// Desired output target (`basecase` by default).
    #[serde(default)]
    pub target: Option<TargetFormat>,
    /// Optional test/file name override.
    #[serde(default)]
    pub name: Option<String>,
    /// Rust entry-point kind (`test` by default).
    #[serde(default)]
    pub entry: Option<Entry>,
}

/// Options accepted by [`generate`] and [`generate_by_name`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GenerateOptions {
    /// Test/file name or recording title.
    #[serde(default)]
    pub name: Option<String>,
    /// Rust entry-point kind (`test` by default).
    #[serde(default)]
    pub entry: Option<Entry>,
    /// Initial viewport for DevTools Replay JSON export.
    #[serde(default)]
    pub viewport: Option<Viewport>,
}

/// A generated output file ready for display, clipboard copy, or download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedFile {
    /// Suggested file name (e.g. `login_suite.rs`).
    pub filename: String,
    /// MIME type (`text/x-rust` or `application/json`).
    pub mime: String,
    /// Generated file contents.
    pub text: String,
}

/// Full output returned by [`convert_script`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConvertResult {
    /// Resolved input format.
    #[serde(rename = "detectedFormat")]
    pub detected_format: DetectedFormat,
    /// Output target format.
    pub target: TargetFormat,
    /// Effective test/recording title.
    pub title: String,
    /// Canonical converted steps.
    pub steps: Vec<Step>,
    /// Non-fatal conversion warnings.
    pub warnings: Vec<String>,
    /// Generated Rust or DevTools Replay file.
    pub output: ExportedFile,
}

/// Parses `source` using the specified concrete [`DetectedFormat`].
///
/// # Errors
///
/// Returns [`ConverterError`] if JSON-based formats (`.side` or DevTools Recorder)
/// are malformed or lack required fields.
pub fn parse_script(format: DetectedFormat, source: &str) -> Result<ParsedScript, ConverterError> {
    match format {
        DetectedFormat::SeleniumIde => parse_selenium_ide(source),
        DetectedFormat::Playwright => Ok(parse_playwright(source)),
        DetectedFormat::Puppeteer => parse_puppeteer(source),
        DetectedFormat::PythonSb => Ok(parse_python_sb(source)),
    }
}

/// Exports `steps` in the requested [`ExportFormat`].
#[must_use]
pub fn generate(format: ExportFormat, steps: &[Step], options: &GenerateOptions) -> ExportedFile {
    let ident = test_ident(options.name.as_deref().unwrap_or(""), "recorded_test");
    let prog_opts = ProgramOptions {
        entry: options.entry,
        name: Some(ident.clone()),
    };
    match format {
        ExportFormat::Cdp => ExportedFile {
            filename: format!("{ident}.rs"),
            mime: String::from("text/x-rust"),
            text: cdp_program(steps, &prog_opts),
        },
        ExportFormat::Basecase => ExportedFile {
            filename: format!("{ident}.rs"),
            mime: String::from("text/x-rust"),
            text: basecase_program(steps, &prog_opts),
        },
        ExportFormat::Devtools => {
            let title = options
                .name
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("Recording")
                .to_owned();
            let replay = to_replay(
                steps,
                &ReplayOptions {
                    title: Some(title),
                    viewport: options.viewport,
                },
            );
            let mut text =
                serde_json::to_string_pretty(&replay).unwrap_or_else(|_| String::from("{}"));
            text.push('\n');
            ExportedFile {
                filename: format!("{ident}.json"),
                mime: String::from("application/json"),
                text,
            }
        }
    }
}

/// Exports `steps` using a string export format identifier (`"cdp"`, `"basecase"`, `"devtools"`).
///
/// # Errors
///
/// Returns [`ConverterError::UnknownExportFormat`] if `format` is not recognized.
pub fn generate_by_name(
    format: &str,
    steps: &[Step],
    options: &GenerateOptions,
) -> Result<ExportedFile, ConverterError> {
    let parsed = match format {
        "cdp" => ExportFormat::Cdp,
        "basecase" => ExportFormat::Basecase,
        "devtools" => ExportFormat::Devtools,
        other => return Err(ConverterError::UnknownExportFormat(other.to_owned())),
    };
    Ok(generate(parsed, steps, options))
}

/// Auto-detects or parses `source` into [`Step`]s and emits the requested output target.
///
/// # Errors
///
/// Returns [`ConverterError::EmptySource`] when `source` is blank, or a parser error
/// for malformed Selenium IDE / DevTools Recorder JSON.
pub fn convert_script(
    source: &str,
    options: &ConvertOptions,
) -> Result<ConvertResult, ConverterError> {
    if source.trim().is_empty() {
        return Err(ConverterError::EmptySource);
    }
    let detected_format = match options.format.unwrap_or(SourceFormat::Auto) {
        SourceFormat::Auto => detect_format(source),
        SourceFormat::SeleniumIde => DetectedFormat::SeleniumIde,
        SourceFormat::Playwright => DetectedFormat::Playwright,
        SourceFormat::Puppeteer => DetectedFormat::Puppeteer,
        SourceFormat::PythonSb => DetectedFormat::PythonSb,
    };
    let target = options.target.unwrap_or(TargetFormat::Basecase);
    let parsed = parse_script(detected_format, source)?;
    let title = options
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| (!parsed.title.is_empty()).then_some(parsed.title.as_str()))
        .unwrap_or("converted_test")
        .to_owned();

    let output = generate(
        target.to_export_format(),
        &parsed.steps,
        &GenerateOptions {
            name: Some(title.clone()),
            entry: Some(options.entry.unwrap_or(Entry::Test)),
            viewport: None,
        },
    );

    Ok(ConvertResult {
        detected_format,
        target,
        title,
        steps: parsed.steps,
        warnings: parsed.warnings,
        output,
    })
}
