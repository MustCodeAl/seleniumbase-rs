//! `unsloppy_check` tool for `seleniumbase-dev`.
//!
//! Runs `unsloppy check --format json` confined to a directory inside the current
//! workspace when `unsloppy` is installed on `PATH`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::process::Command;

use super::NoBrowser;
use crate::error::SeleniumBaseError;
use crate::mcp::ctx::ToolDef;
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::support::{json_output, nonempty};
use crate::mcp::tool::{Args, Effect, Output, ToolError};

/// Maximum execution time for one `unsloppy` invocation.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);

/// Maximum stdout/stderr bytes decoded from the child process.
const MAX_OUTPUT_BYTES: usize = 256 * 1024;

/// Supported `--tool` analyzers accepted by `unsloppy check`.
const ALLOWED_TOOLS: [&str; 6] = [
    "unsloppy",
    "tokensave",
    "deslopfy",
    "deslop-please",
    "antislop",
    "custom-rule",
];

/// Returns the `unsloppy_check` tool definition for `seleniumbase-dev`.
pub(super) fn tools() -> Vec<ToolDef<NoBrowser>> {
    vec![ToolDef::new(
        "unsloppy_check",
        "Run Unsloppy Check",
        "Run `unsloppy check --format json` on a workspace or crate inside the current working \
         directory and return structured JSON findings (read-only; fails cleanly if `unsloppy` \
         is not installed).",
        Effect::Inspect,
        Schema::new()
            .optional(
                "project",
                Prop::string(
                    "Workspace or crate directory inside the current working directory \
                     (defaults to `.`)",
                ),
            )
            .optional(
                "changed",
                Prop::boolean("Scan only git-changed and untracked files (`--changed`)")
                    .default(false),
            )
            .optional(
                "strict",
                Prop::boolean("Treat warnings as failing exit code (`--strict`)").default(false),
            )
            .optional(
                "tool",
                Prop::choice(
                    &ALLOWED_TOOLS,
                    "Filter findings to one analyzer (`--tool <name>`)",
                ),
            ),
        |_, args| unsloppy_check(args),
    )]
}

/// Whether to scan the full project or only git-changed files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanScope {
    All,
    Changed,
}

/// Whether warnings trigger a failing exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StrictMode {
    WarnAllowed,
    Strict,
}

/// Validates options and builds the `unsloppy` CLI argument vector.
fn build_cli_args(
    scope: ScanScope,
    strict_mode: StrictMode,
    tool: Option<&str>,
) -> Result<Vec<String>, ToolError> {
    let mut cli_args = vec![
        String::from("check"),
        String::from("--format"),
        String::from("json"),
    ];
    if scope == ScanScope::Changed {
        cli_args.push(String::from("--changed"));
    }
    if strict_mode == StrictMode::Strict {
        cli_args.push(String::from("--strict"));
    }
    if let Some(selected) = tool {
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
    Ok(cli_args)
}

/// Resolves `project` relative to `base_dir` and ensures it stays inside `base_dir`.
async fn resolve_confined_project(
    base_dir: &Path,
    project: Option<&str>,
) -> Result<PathBuf, ToolError> {
    let canonical_base = tokio::fs::canonicalize(base_dir).await.map_err(|err| {
        ToolError::Failed(
            SeleniumBaseError::mcp(
                "unsloppy_check",
                format!(
                    "failed to resolve workspace root {}: {err:#}",
                    base_dir.display()
                ),
            )
            .with_source(err),
        )
    })?;

    let candidate = match project {
        Some(raw) => base_dir.join(raw),
        None => canonical_base.clone(),
    };

    let canonical_target = match tokio::fs::canonicalize(&candidate).await {
        Ok(path) => path,
        Err(err) => {
            tracing::debug!(path = %candidate.display(), %err, "cannot resolve project directory");
            return Err(ToolError::invalid(
                "project",
                format!("cannot resolve directory {}", candidate.display()),
            ));
        }
    };

    if !canonical_target.starts_with(&canonical_base) {
        return Err(ToolError::invalid(
            "project",
            "must stay inside the current workspace directory",
        ));
    }

    let check_dir = canonical_target.clone();
    let (is_dir, has_manifest) = tokio::task::spawn_blocking(move || {
        (
            check_dir.is_dir(),
            check_dir.join("Cargo.toml").is_file() || check_dir.join("unsloppy.toml").is_file(),
        )
    })
    .await
    .map_err(|err| {
        ToolError::Failed(
            SeleniumBaseError::mcp("unsloppy_check", format!("directory check failed: {err:#}"))
                .with_source(err),
        )
    })?;
    if !is_dir {
        return Err(ToolError::invalid("project", "must be a directory"));
    }
    if !has_manifest {
        return Err(ToolError::invalid(
            "project",
            "must contain a Cargo.toml or unsloppy.toml manifest",
        ));
    }

    Ok(canonical_target)
}

/// Parses `unsloppy check --format json` stdout into structured JSON output.
fn parse_unsloppy_stdout(raw: &str) -> Option<Result<Output, ToolError>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str::<Value>(trimmed).ok().map(json_output)
}

/// Handles the `unsloppy_check` MCP tool call.
async fn unsloppy_check(args: Args) -> Result<Output, ToolError> {
    let scope = match args.opt_bool("changed")? {
        Some(true) => ScanScope::Changed,
        Some(false) | None => ScanScope::All,
    };
    let strict_mode = match args.opt_bool("strict")? {
        Some(true) => StrictMode::Strict,
        Some(false) | None => StrictMode::WarnAllowed,
    };
    let tool = args.opt_str("tool")?;
    let cli_args = build_cli_args(scope, strict_mode, tool)?;
    let project = nonempty(&args, "project")?;

    let cwd = std::env::current_dir().map_err(|err| {
        ToolError::Failed(
            SeleniumBaseError::mcp(
                "unsloppy_check",
                format!("failed to read current working directory: {err:#}"),
            )
            .with_source(err),
        )
    })?;
    let project_dir = resolve_confined_project(&cwd, project).await?;

    let unsloppy_bin = tokio::task::spawn_blocking(|| which::which("unsloppy"))
        .await
        .map_err(|err| {
            ToolError::Failed(
                SeleniumBaseError::mcp(
                    "unsloppy_check",
                    format!("failed to look up `unsloppy` on PATH: {err:#}"),
                )
                .with_source(err),
            )
        })?
        .map_err(|err| {
            ToolError::Failed(
                SeleniumBaseError::mcp(
                    "unsloppy_check",
                    format!(
                        "`unsloppy` was not found on PATH ({err:#}); install it (for example \
                         `cargo install --git https://github.com/MustCodeAl/unsloppy.git --locked \
                         cli-app`) before running `unsloppy_check`"
                    ),
                )
                .with_source(err),
            )
        })?;

    run_unsloppy(&unsloppy_bin, &project_dir, &cli_args).await
}

/// Executes `unsloppy_bin` in `project_dir` with `cli_args` and returns structured JSON.
async fn run_unsloppy(
    unsloppy_bin: &Path,
    project_dir: &Path,
    cli_args: &[String],
) -> Result<Output, ToolError> {
    let mut proc = Command::new(unsloppy_bin);
    proc.args(cli_args)
        .current_dir(project_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let output = tokio::time::timeout(COMMAND_TIMEOUT, proc.output())
        .await
        .map_err(|_elapsed| {
            let secs = COMMAND_TIMEOUT.as_secs();
            ToolError::Failed(SeleniumBaseError::mcp(
                "unsloppy_check",
                format!("`unsloppy` timed out after {secs} seconds"),
            ))
        })?
        .map_err(|err| {
            ToolError::Failed(
                SeleniumBaseError::mcp(
                    "unsloppy_check",
                    format!("failed to run {}: {err:#}", unsloppy_bin.display()),
                )
                .with_source(err),
            )
        })?;

    let stdout = super::bounded_utf8(&output.stdout, MAX_OUTPUT_BYTES);
    if let Some(parsed) = parse_unsloppy_stdout(&stdout) {
        return parsed;
    }

    if !output.status.success() {
        let stderr = super::bounded_utf8(&output.stderr, MAX_OUTPUT_BYTES);
        let detail = stderr.trim();
        let status = output.status;
        let message = if detail.is_empty() {
            format!("`unsloppy` exited with {status}")
        } else {
            format!("`unsloppy` exited with {status}: {detail}")
        };
        return Err(ToolError::Failed(SeleniumBaseError::mcp(
            "unsloppy_check",
            message,
        )));
    }

    json_output(json!({ "output": stdout.trim() }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn build_cli_args_handles_defaults_and_flags() {
        assert_eq!(
            build_cli_args(ScanScope::All, StrictMode::WarnAllowed, None).unwrap(),
            vec!["check", "--format", "json"]
        );
        assert_eq!(
            build_cli_args(ScanScope::Changed, StrictMode::Strict, Some("unsloppy")).unwrap(),
            vec![
                "check",
                "--format",
                "json",
                "--changed",
                "--strict",
                "--tool",
                "unsloppy",
            ]
        );
    }

    #[test]
    fn build_cli_args_accepts_all_allowed_tools() {
        for tool in ALLOWED_TOOLS {
            let args = build_cli_args(ScanScope::All, StrictMode::WarnAllowed, Some(tool)).unwrap();
            assert_eq!(args, vec!["check", "--format", "json", "--tool", tool]);
        }
    }

    #[test]
    fn build_cli_args_rejects_unknown_tool_and_flag_injection() {
        for bad in ["unknown", "", "--exec=evil"] {
            let err =
                build_cli_args(ScanScope::All, StrictMode::WarnAllowed, Some(bad)).unwrap_err();
            assert!(
                matches!(err, ToolError::InvalidArgument { ref name, .. } if name == "tool"),
                "{bad:?}: {err}"
            );
        }
    }

    #[tokio::test]
    async fn resolve_confined_project_rejects_escape_outside_workspace() {
        let base = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let err = resolve_confined_project(base.path(), outside.path().to_str())
            .await
            .unwrap_err();
        assert!(
            matches!(err, ToolError::InvalidArgument { ref name, .. } if name == "project"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn resolve_confined_project_accepts_cargo_crate_inside_workspace() {
        let base = tempfile::tempdir().unwrap();
        let sub = base.path().join("crate_a");
        tokio::fs::create_dir_all(&sub).await.unwrap();
        tokio::fs::write(sub.join("Cargo.toml"), "[package]\nname = \"a\"\n")
            .await
            .unwrap();

        let resolved = resolve_confined_project(base.path(), Some("crate_a"))
            .await
            .unwrap();
        assert_eq!(resolved, tokio::fs::canonicalize(&sub).await.unwrap());
    }

    #[tokio::test]
    async fn resolve_confined_project_accepts_unsloppy_config_inside_workspace() {
        let base = tempfile::tempdir().unwrap();
        let sub = base.path().join("ts_pkg");
        tokio::fs::create_dir_all(&sub).await.unwrap();
        tokio::fs::write(sub.join("unsloppy.toml"), "languages = [\"typescript\"]\n")
            .await
            .unwrap();

        let resolved = resolve_confined_project(base.path(), Some("ts_pkg"))
            .await
            .unwrap();
        assert_eq!(resolved, tokio::fs::canonicalize(&sub).await.unwrap());
    }

    #[tokio::test]
    async fn resolve_confined_project_rejects_directory_without_manifest() {
        let base = tempfile::tempdir().unwrap();
        let sub = base.path().join("empty_dir");
        tokio::fs::create_dir_all(&sub).await.unwrap();

        let err = resolve_confined_project(base.path(), Some("empty_dir"))
            .await
            .unwrap_err();
        assert!(
            matches!(err, ToolError::InvalidArgument { ref name, .. } if name == "project"),
            "{err}"
        );
    }

    #[test]
    fn parse_unsloppy_stdout_returns_structured_json() {
        let out = parse_unsloppy_stdout(r#"{"summary":{"errors":0,"warnings":0},"findings":[]}"#)
            .unwrap()
            .unwrap();
        assert_eq!(
            out.as_json(),
            Some(&json!({ "summary": { "errors": 0, "warnings": 0 }, "findings": [] }))
        );
    }

    #[tokio::test]
    async fn unsloppy_check_rejects_invalid_tool_argument() {
        let map = serde_json::Map::from_iter([(String::from("tool"), json!("bogus"))]);
        let err = unsloppy_check(Args::new(map)).await.unwrap_err();
        assert!(
            matches!(err, ToolError::InvalidArgument { ref name, .. } if name == "tool"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn run_unsloppy_reports_missing_binary_cleanly() {
        let missing = Path::new("/nonexistent/unsloppy-missing-bin");
        let dir = tempfile::tempdir().unwrap();
        let args = vec![
            String::from("check"),
            String::from("--format"),
            String::from("json"),
        ];
        let err = run_unsloppy(missing, dir.path(), &args).await.unwrap_err();
        assert!(err.to_string().contains("failed to run"), "{err}");
    }
}
