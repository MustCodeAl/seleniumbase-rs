//! `deslopfy_check` tool for `seleniumbase-dev`.
//!
//! Runs `cargo deslopfy --format json` confined to a directory inside the current
//! workspace when `cargo-deslopfy` is installed on `PATH`.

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

/// Maximum execution time for one `cargo deslopfy` invocation.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);

/// Maximum stdout/stderr bytes decoded from the child process.
const MAX_OUTPUT_BYTES: usize = 256 * 1024;

/// Returns the `deslopfy_check` tool definition for `seleniumbase-dev`.
pub(super) fn tools() -> Vec<ToolDef<NoBrowser>> {
    vec![ToolDef::new(
        "deslopfy_check",
        "Run Deslopfy Check",
        "Run `cargo deslopfy --format json` on a Cargo workspace or crate inside the current \
         working directory and return structured JSON findings (read-only; fails cleanly if \
         `cargo-deslopfy` is not installed).",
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
                "changed_since",
                Prop::string(
                    "Optional git revision passed to `--changed-since <rev>` (for example \
                     `origin/main`)",
                ),
            ),
        |_, args| deslopfy_check(args),
    )]
}

/// Validates `changed_since` and builds the `cargo` CLI argument vector.
fn build_cli_args(changed_since: Option<&str>) -> Result<Vec<String>, ToolError> {
    let mut cli_args = vec![
        String::from("deslopfy"),
        String::from("--format"),
        String::from("json"),
    ];
    if let Some(rev) = changed_since {
        if rev.starts_with('-')
            || !rev.chars().all(|ch| {
                ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '/' | '~' | '^' | '-')
            })
        {
            return Err(ToolError::invalid(
                "changed_since",
                "must be a valid git revision without leading `-` or whitespace",
            ));
        }
        cli_args.push(String::from("--changed-since"));
        cli_args.push(rev.to_owned());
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
                "deslopfy_check",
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
        (check_dir.is_dir(), check_dir.join("Cargo.toml").is_file())
    })
    .await
    .map_err(|err| {
        ToolError::Failed(
            SeleniumBaseError::mcp("deslopfy_check", format!("directory check failed: {err:#}"))
                .with_source(err),
        )
    })?;
    if !is_dir {
        return Err(ToolError::invalid("project", "must be a directory"));
    }
    if !has_manifest {
        return Err(ToolError::invalid(
            "project",
            "must contain a Cargo.toml manifest",
        ));
    }

    Ok(canonical_target)
}

/// Parses `cargo deslopfy --format json` stdout into structured JSON output.
fn parse_deslopfy_stdout(raw: &str) -> Option<Result<Output, ToolError>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str::<Value>(trimmed).ok().map(json_output)
}

/// Handles the `deslopfy_check` MCP tool call.
async fn deslopfy_check(args: Args) -> Result<Output, ToolError> {
    which::which("cargo-deslopfy").map_err(|err| {
        ToolError::Failed(
            SeleniumBaseError::mcp(
                "deslopfy_check",
                format!(
                    "`cargo-deslopfy` was not found on PATH ({err:#}); install it before \
                     running `deslopfy_check`"
                ),
            )
            .with_source(err),
        )
    })?;
    let cargo_bin = which::which("cargo").map_err(|err| {
        ToolError::Failed(
            SeleniumBaseError::mcp(
                "deslopfy_check",
                format!("`cargo` was not found on PATH ({err:#})"),
            )
            .with_source(err),
        )
    })?;

    let cwd = std::env::current_dir().map_err(|err| {
        ToolError::Failed(
            SeleniumBaseError::mcp(
                "deslopfy_check",
                format!("failed to read current working directory: {err:#}"),
            )
            .with_source(err),
        )
    })?;
    let project_dir = resolve_confined_project(&cwd, nonempty(&args, "project")?).await?;
    let cli_args = build_cli_args(nonempty(&args, "changed_since")?)?;
    run_deslopfy(&cargo_bin, &project_dir, &cli_args).await
}

/// Executes `cargo_bin` in `project_dir` with `cli_args` and returns structured JSON.
async fn run_deslopfy(
    cargo_bin: &Path,
    project_dir: &Path,
    cli_args: &[String],
) -> Result<Output, ToolError> {
    let mut proc = Command::new(cargo_bin);
    proc.args(cli_args)
        .current_dir(project_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let output = tokio::time::timeout(COMMAND_TIMEOUT, proc.output())
        .await
        .map_err(|_elapsed| {
            ToolError::Failed(SeleniumBaseError::mcp(
                "deslopfy_check",
                format!(
                    "`cargo deslopfy` timed out after {} seconds",
                    COMMAND_TIMEOUT.as_secs()
                ),
            ))
        })?
        .map_err(|err| {
            ToolError::Failed(
                SeleniumBaseError::mcp(
                    "deslopfy_check",
                    format!("failed to run {}: {err:#}", cargo_bin.display()),
                )
                .with_source(err),
            )
        })?;

    let stdout = super::bounded_utf8(&output.stdout, MAX_OUTPUT_BYTES);
    if let Some(parsed) = parse_deslopfy_stdout(&stdout) {
        return parsed;
    }

    if !output.status.success() {
        let stderr = super::bounded_utf8(&output.stderr, MAX_OUTPUT_BYTES);
        let detail = stderr.trim();
        let message = if detail.is_empty() {
            format!("`cargo deslopfy` exited with {}", output.status)
        } else {
            format!("`cargo deslopfy` exited with {}: {detail}", output.status)
        };
        return Err(ToolError::Failed(SeleniumBaseError::mcp(
            "deslopfy_check",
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
    fn build_cli_args_accepts_default_and_valid_changed_since() {
        assert_eq!(
            build_cli_args(None).unwrap(),
            vec!["deslopfy", "--format", "json"]
        );
        assert_eq!(
            build_cli_args(Some("origin/main")).unwrap(),
            vec![
                "deslopfy",
                "--format",
                "json",
                "--changed-since",
                "origin/main"
            ]
        );
    }

    #[test]
    fn build_cli_args_rejects_flag_injection_or_whitespace() {
        assert!(build_cli_args(Some("--exec=evil")).is_err());
        assert!(build_cli_args(Some("main; rm -rf /")).is_err());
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
    async fn resolve_confined_project_accepts_crate_inside_workspace() {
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

    #[test]
    fn parse_deslopfy_stdout_returns_structured_json() {
        let out = parse_deslopfy_stdout(r#"{"findings":[],"disabled_core":[]}"#)
            .unwrap()
            .unwrap();
        assert_eq!(
            out.as_json(),
            Some(&json!({ "findings": [], "disabled_core": [] }))
        );
    }

    #[tokio::test]
    async fn run_deslopfy_reports_missing_binary_cleanly() {
        let missing = Path::new("/nonexistent/cargo-missing-bin");
        let dir = tempfile::tempdir().unwrap();
        let args = vec![String::from("deslopfy")];
        let err = run_deslopfy(missing, dir.path(), &args).await.unwrap_err();
        assert!(err.to_string().contains("failed to run"), "{err}");
    }
}
