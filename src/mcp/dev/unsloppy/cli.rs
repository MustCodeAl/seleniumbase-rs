//! Argument parsing, CLI flag construction, and stdout filtering for `unsloppy_check`.

use std::path::{Component, Path};

use serde_json::{Value, json};

use crate::mcp::support::json_output;
use crate::mcp::tool::{Args, Output, ToolError};

/// Maximum number of file filters accepted in one `files` array.
pub(super) const MAX_FILES: usize = 50;

/// Supported output formats exposed by `unsloppy_check`.
pub(super) const ALLOWED_FORMATS: [&str; 2] = ["agent", "json"];

/// Supported `--tool` analyzers accepted by `unsloppy check`.
pub(super) const ALLOWED_TOOLS: [&str; 6] = [
    "unsloppy",
    "tokensave",
    "deslopfy",
    "deslop-please",
    "antislop",
    "custom-rule",
];

/// Output representation requested from `unsloppy check`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OutputFormat {
    Agent,
    Json,
}

impl OutputFormat {
    pub(super) const fn as_cli_arg(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Json => "json",
        }
    }
}

/// Whether to scan the full project or only git-changed files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScanScope {
    All,
    Changed,
}

/// Whether warnings trigger a failing exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StrictMode {
    WarnAllowed,
    Strict,
}

/// Whether to run only fast static D0 pre-commit checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FastMode {
    Full,
    PreCommitOnly,
}

/// Validated options for building an `unsloppy check` command line.
#[derive(Debug, Clone, Copy)]
pub(super) struct CheckOptions<'a> {
    pub(super) format: OutputFormat,
    pub(super) scope: ScanScope,
    pub(super) strict_mode: StrictMode,
    pub(super) fast_mode: FastMode,
    pub(super) tool: Option<&'a str>,
    pub(super) rule: Option<&'a str>,
    pub(super) files: &'a [String],
}

/// Returns `true` when `rule` is a safe `unsloppy` rule identifier (no flags or whitespace).
pub(super) fn is_valid_rule_id(rule: &str) -> bool {
    !rule.is_empty()
        && rule.len() <= 128
        && rule.as_bytes()[0].is_ascii_alphanumeric()
        && rule
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// Parses and validates an optional `files` array of relative file paths.
pub(super) fn parse_files(args: &Args) -> Result<Vec<String>, ToolError> {
    let Some(raw) = args.value("files") else {
        return Ok(Vec::new());
    };
    let Some(items) = raw.as_array() else {
        return Err(ToolError::invalid("files", "expected an array of strings"));
    };
    if items.len() > MAX_FILES {
        return Err(ToolError::invalid(
            "files",
            format!("at most {MAX_FILES} file paths may be given"),
        ));
    }
    let mut parsed = Vec::with_capacity(items.len());
    for item in items {
        let Some(text) = item.as_str() else {
            return Err(ToolError::invalid(
                "files",
                "every entry in `files` must be a string",
            ));
        };
        let trimmed = text.trim();
        let normalized = trimmed.strip_prefix("./").unwrap_or(trimmed);
        if normalized.is_empty() || normalized.starts_with('-') || normalized.contains('\0') {
            return Err(ToolError::invalid(
                "files",
                format!("invalid file path filter {text:?}"),
            ));
        }
        let path = Path::new(normalized);
        if path.is_absolute()
            || path
                .components()
                .any(|component| matches!(component, Component::ParentDir))
        {
            return Err(ToolError::invalid(
                "files",
                format!("file path {text:?} must stay relative to the project directory"),
            ));
        }
        parsed.push(normalized.to_owned());
    }
    Ok(parsed)
}

/// Validates options and builds the `unsloppy` CLI argument vector.
pub(super) fn build_cli_args(options: &CheckOptions<'_>) -> Result<Vec<String>, ToolError> {
    if options.files.len() > 1 && options.format == OutputFormat::Agent {
        return Err(ToolError::invalid(
            "files",
            "multiple `files` entries require `format: \"json\"`; pass one entry for \
             `format: \"agent\"`",
        ));
    }
    let mut cli_args = vec![
        String::from("check"),
        String::from("--format"),
        String::from(options.format.as_cli_arg()),
    ];
    if options.scope == ScanScope::Changed {
        cli_args.push(String::from("--changed"));
    }
    if options.strict_mode == StrictMode::Strict {
        cli_args.push(String::from("--strict"));
    }
    if options.fast_mode == FastMode::PreCommitOnly {
        cli_args.push(String::from("--stage"));
        cli_args.push(String::from("pre-commit"));
    }
    if let Some(selected) = options.tool {
        if !ALLOWED_TOOLS.contains(&selected) {
            return Err(ToolError::invalid(
                "tool",
                format!(
                    "unsupported analyzer '{selected}'; expected one of: {}",
                    ALLOWED_TOOLS.join(", ")
                ),
            ));
        }
        cli_args.push(String::from("--tool"));
        cli_args.push(selected.to_owned());
    }
    if let Some(rule) = options.rule {
        if !is_valid_rule_id(rule) {
            return Err(ToolError::invalid(
                "rule",
                format!("invalid rule ID {rule:?}; use letters, digits, `_` or `-`"),
            ));
        }
        cli_args.push(String::from("--rule"));
        cli_args.push(rule.to_owned());
    }
    if let [single_file] = options.files {
        cli_args.push(String::from("--file"));
        cli_args.push(single_file.clone());
    }
    Ok(cli_args)
}

/// Returns `true` when `path` equals `wanted` or ends with `wanted` on a path boundary.
fn matches_wanted_path(path: &str, wanted: &str) -> bool {
    let path = path.strip_prefix("./").unwrap_or(path);
    let wanted = wanted.strip_prefix("./").unwrap_or(wanted);
    path == wanted
        || path
            .strip_suffix(wanted)
            .is_some_and(|prefix| prefix.ends_with('/') || prefix.ends_with('\\'))
}

/// Filters `findings` in a parsed JSON report to entries matching any path in `files`.
pub(super) fn filter_json_findings(mut value: Value, files: &[String]) -> Value {
    if files.len() <= 1 {
        return value;
    }
    let Some(root) = value.as_object_mut() else {
        return value;
    };
    let counts = root
        .get_mut("findings")
        .and_then(Value::as_array_mut)
        .map(|findings| {
            findings.retain(|item| {
                let Some(path) = item.get("file").and_then(Value::as_str) else {
                    return false;
                };
                files
                    .iter()
                    .any(|wanted| matches_wanted_path(path, wanted.as_str()))
            });
            let mut errors = 0usize;
            let mut warnings = 0usize;
            let mut infos = 0usize;
            for item in findings.iter() {
                match item.get("severity").and_then(Value::as_str) {
                    Some("error") => errors += 1,
                    Some("warning") => warnings += 1,
                    Some("info") => infos += 1,
                    _ => {}
                }
            }
            (errors, warnings, infos, findings.len())
        });
    if let Some((errors, warnings, infos, total)) = counts
        && let Some(summary) = root.get_mut("summary").and_then(Value::as_object_mut)
    {
        summary.insert(String::from("errors"), json!(errors));
        summary.insert(String::from("warnings"), json!(warnings));
        if summary.contains_key("infos") {
            summary.insert(String::from("infos"), json!(infos));
        }
        if summary.contains_key("info") {
            summary.insert(String::from("info"), json!(infos));
        }
        if summary.contains_key("total") {
            summary.insert(String::from("total"), json!(total));
        }
    }
    root.insert(String::from("filtered_files"), json!(files));
    value
}

/// Parses `unsloppy check` stdout according to `format` and optional multi-file filter.
pub(super) fn parse_unsloppy_stdout(
    raw: &str,
    format: OutputFormat,
    files: &[String],
) -> Option<Result<Output, ToolError>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    match format {
        OutputFormat::Agent => Some(Ok(Output::Text(trimmed.to_owned()))),
        OutputFormat::Json => match serde_json::from_str::<Value>(trimmed) {
            Ok(value) => Some(json_output(filter_json_findings(value, files))),
            Err(error) => {
                tracing::debug!(%error, "unsloppy stdout was not JSON; returning raw output");
                None
            }
        },
    }
}
