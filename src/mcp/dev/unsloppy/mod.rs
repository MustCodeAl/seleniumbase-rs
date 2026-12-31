//! `unsloppy_check` tool for `seleniumbase-dev`.
//!
//! Runs `unsloppy check` confined to a directory inside the current workspace
//! when `unsloppy` is installed on `PATH`.

mod cli;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::json;
use tokio::process::Command;

use cli::{
    ALLOWED_FORMATS, ALLOWED_TOOLS, CheckOptions, FastMode, OutputFormat, ScanScope, StrictMode,
    build_cli_args, parse_files, parse_unsloppy_stdout,
};

use super::NoBrowser;
use crate::error::SeleniumBaseError;
use crate::mcp::ToolDef;
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::support::{json_output, nonempty};
use crate::mcp::tool::{Args, Effect, Output, ToolError};

/// Maximum execution time for one `unsloppy` invocation.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);

/// Maximum stdout/stderr bytes decoded from the child process.
const MAX_OUTPUT_BYTES: usize = 256 * 1024;

/// Returns the `unsloppy_check` tool definition for `seleniumbase-dev`.
pub(super) fn tools() -> Vec<ToolDef<NoBrowser>> {
    vec![ToolDef::new(
        "unsloppy_check",
        "Run Unsloppy Check",
        "Run `unsloppy check` on a workspace or crate inside the current working directory and \
         return structured JSON or compact agent findings (read-only; fails cleanly if `unsloppy` \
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
                "format",
                Prop::choice(
                    &ALLOWED_FORMATS,
                    "Output format (`--format agent` or `--format json`; defaults to `json`)",
                )
                .default("json"),
            )
            .optional(
                "changed",
                Prop::boolean("Scan only git-changed and untracked files (`--changed`)")
                    .default(false),
            )
            .optional(
                "hunks_only",
                Prop::boolean(
                    "Limit scanning to git-changed files (`--changed`; `unsloppy` filters at \
                     changed-file granularity)",
                )
                .default(false),
            )
            .optional(
                "fast",
                Prop::boolean(
                    "Run fast static D0 pre-commit checks only (`--stage pre-commit`), skipping \
                     post-build companions",
                )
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
            )
            .optional(
                "rule",
                Prop::string("Filter findings to an exact rule ID (`--rule <RULE_ID>`)"),
            )
            .optional(
                "files",
                Prop::string_array(
                    "Optional project-relative file paths to scope findings to (one path passes \
                     `--file <path>`; multiple paths filter JSON findings)",
                ),
            ),
        |_, args| unsloppy_check(args),
    )]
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

/// Handles the `unsloppy_check` MCP tool call.
async fn unsloppy_check(args: Args) -> Result<Output, ToolError> {
    let format = match args.choice("format", &ALLOWED_FORMATS, "json")? {
        "agent" => OutputFormat::Agent,
        _ => OutputFormat::Json,
    };
    let changed = args.bool_or("changed", /* default = */ false)?
        || args.bool_or("hunks_only", /* default = */ false)?;
    let scope = if changed {
        ScanScope::Changed
    } else {
        ScanScope::All
    };
    let strict_mode = if args.bool_or("strict", /* default = */ false)? {
        StrictMode::Strict
    } else {
        StrictMode::WarnAllowed
    };
    let fast_mode = if args.bool_or("fast", /* default = */ false)? {
        FastMode::PreCommitOnly
    } else {
        FastMode::Full
    };
    let tool = args.opt_str("tool")?;
    let rule = nonempty(&args, "rule")?;
    let files = parse_files(&args)?;
    let options = CheckOptions {
        format,
        scope,
        strict_mode,
        fast_mode,
        tool,
        rule,
        files: &files,
    };
    let cli_args = build_cli_args(&options)?;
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

    run_unsloppy(&unsloppy_bin, &project_dir, &cli_args, format, &files).await
}

/// Executes `unsloppy_bin` in `project_dir` with `cli_args` and formats the output.
async fn run_unsloppy(
    unsloppy_bin: &Path,
    project_dir: &Path,
    cli_args: &[String],
    format: OutputFormat,
    files: &[String],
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
    if let Some(parsed) = parse_unsloppy_stdout(&stdout, format, files) {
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

    match format {
        OutputFormat::Agent => Ok(Output::Text(stdout.trim().to_owned())),
        OutputFormat::Json => json_output(json!({ "output": stdout.trim() })),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn default_options<'a>() -> CheckOptions<'a> {
        CheckOptions {
            format: OutputFormat::Json,
            scope: ScanScope::All,
            strict_mode: StrictMode::WarnAllowed,
            fast_mode: FastMode::Full,
            tool: None,
            rule: None,
            files: &[],
        }
    }

    fn args_from(value: Value) -> Args {
        let Value::Object(map) = value else {
            panic!("expected JSON object");
        };
        Args::new(map)
    }

    #[test]
    fn build_cli_args_handles_defaults_and_flags() {
        assert_eq!(
            build_cli_args(&default_options()).expect("build cli args should succeed"),
            vec!["check", "--format", "json"]
        );
        let files = vec![String::from("src/lib.rs")];
        let opts = CheckOptions {
            format: OutputFormat::Agent,
            scope: ScanScope::Changed,
            strict_mode: StrictMode::Strict,
            fast_mode: FastMode::PreCommitOnly,
            tool: Some("unsloppy"),
            rule: Some("CORE_LARGE_FILE"),
            files: &files,
        };
        assert_eq!(
            build_cli_args(&opts).expect("build cli args should succeed"),
            vec![
                "check",
                "--format",
                "agent",
                "--changed",
                "--strict",
                "--stage",
                "pre-commit",
                "--tool",
                "unsloppy",
                "--rule",
                "CORE_LARGE_FILE",
                "--file",
                "src/lib.rs",
            ]
        );
    }

    #[test]
    fn build_cli_args_accepts_all_allowed_tools() {
        for tool in ALLOWED_TOOLS {
            let mut opts = default_options();
            opts.tool = Some(tool);
            let args = build_cli_args(&opts).expect("build cli args should succeed");
            assert_eq!(args, vec!["check", "--format", "json", "--tool", tool]);
        }
    }

    #[test]
    fn build_cli_args_rejects_unknown_tool_rule_and_multi_file_agent_mode() {
        for bad in ["unknown", "", "--exec=evil"] {
            let mut opts = default_options();
            opts.tool = Some(bad);
            let err = build_cli_args(&opts).expect_err("build cli args should fail");
            assert!(
                matches!(err, ToolError::InvalidArgument { ref name, .. } if name == "tool"),
                "{bad:?}: {err}"
            );
        }
        for bad_rule in ["", "--exec=evil", "RULE WITH SPACES", "../bad"] {
            let mut opts = default_options();
            opts.rule = Some(bad_rule);
            let err = build_cli_args(&opts).expect_err("build cli args should fail");
            assert!(
                matches!(err, ToolError::InvalidArgument { ref name, .. } if name == "rule"),
                "{bad_rule:?}: {err}"
            );
        }
        let many = vec![String::from("src/a.rs"), String::from("src/b.rs")];
        let mut opts = default_options();
        opts.format = OutputFormat::Agent;
        opts.files = &many;
        let err = build_cli_args(&opts).expect_err("build cli args should fail");
        assert!(
            matches!(err, ToolError::InvalidArgument { ref name, .. } if name == "files"),
            "{err}"
        );
    }

    #[test]
    fn parse_files_normalizes_and_rejects_unsafe_paths() {
        let ok = parse_files(&args_from(json!({ "files": ["./src/a.rs", "src/b.rs"] })))
            .expect("parse files should succeed");
        assert_eq!(ok, vec!["src/a.rs", "src/b.rs"]);

        for bad in [
            json!({ "files": "src/a.rs" }),
            json!({ "files": [123] }),
            json!({ "files": [""] }),
            json!({ "files": ["--flag"] }),
            json!({ "files": ["../escape.rs"] }),
            json!({ "files": ["/etc/passwd"] }),
        ] {
            let err = parse_files(&args_from(bad.clone())).expect_err("parse files should fail");
            assert!(
                matches!(err, ToolError::InvalidArgument { ref name, .. } if name == "files"),
                "{bad}: {err}"
            );
        }
    }

    #[tokio::test]
    async fn resolve_confined_project_rejects_escape_outside_workspace() {
        let base = tempfile::tempdir().expect("create temp directory");
        let outside = tempfile::tempdir().expect("create temp directory");
        let err = resolve_confined_project(base.path(), outside.path().to_str())
            .await
            .expect_err("resolve confined project should fail");
        assert!(
            matches!(err, ToolError::InvalidArgument { ref name, .. } if name == "project"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn resolve_confined_project_accepts_cargo_crate_inside_workspace() {
        let base = tempfile::tempdir().expect("create temp directory");
        let sub = base.path().join("crate_a");
        tokio::fs::create_dir_all(&sub)
            .await
            .expect("create directory");
        tokio::fs::write(sub.join("Cargo.toml"), "[package]\nname = \"a\"\n")
            .await
            .expect("write test file");

        let resolved = resolve_confined_project(base.path(), Some("crate_a"))
            .await
            .expect("resolve confined project should succeed");
        assert_eq!(
            resolved,
            tokio::fs::canonicalize(&sub)
                .await
                .expect("canonicalize path")
        );
    }

    #[tokio::test]
    async fn resolve_confined_project_accepts_unsloppy_config_inside_workspace() {
        let base = tempfile::tempdir().expect("create temp directory");
        let sub = base.path().join("ts_pkg");
        tokio::fs::create_dir_all(&sub)
            .await
            .expect("create directory");
        tokio::fs::write(sub.join("unsloppy.toml"), "languages = [\"typescript\"]\n")
            .await
            .expect("write test file");

        let resolved = resolve_confined_project(base.path(), Some("ts_pkg"))
            .await
            .expect("resolve confined project should succeed");
        assert_eq!(
            resolved,
            tokio::fs::canonicalize(&sub)
                .await
                .expect("canonicalize path")
        );
    }

    #[tokio::test]
    async fn resolve_confined_project_rejects_directory_without_manifest() {
        let base = tempfile::tempdir().expect("create temp directory");
        let sub = base.path().join("empty_dir");
        tokio::fs::create_dir_all(&sub)
            .await
            .expect("create directory");

        let err = resolve_confined_project(base.path(), Some("empty_dir"))
            .await
            .expect_err("resolve confined project should fail");
        assert!(
            matches!(err, ToolError::InvalidArgument { ref name, .. } if name == "project"),
            "{err}"
        );
    }

    #[test]
    fn parse_unsloppy_stdout_handles_json_agent_and_multi_file_filtering() {
        let out = parse_unsloppy_stdout(
            r#"{"summary":{"errors":0,"warnings":0},"findings":[]}"#,
            OutputFormat::Json,
            &[],
        )
        .expect("parse unsloppy stdout should succeed")
        .expect("inner value should be present");
        assert_eq!(
            out.as_json(),
            Some(&json!({ "summary": { "errors": 0, "warnings": 0 }, "findings": [] }))
        );

        let agent = parse_unsloppy_stdout(
            "UNSLOPPY_REPORT v1 | verdict=PASS\n",
            OutputFormat::Agent,
            &[],
        )
        .expect("parse unsloppy stdout should succeed")
        .expect("inner value should be present");
        assert_eq!(agent.as_text(), Some("UNSLOPPY_REPORT v1 | verdict=PASS"));

        let filtered = parse_unsloppy_stdout(
            r#"{"summary":{"errors":1,"warnings":2},"findings":[{"file":"src/a.rs","severity":"error"},{"file":"src/b.rs","severity":"warning"},{"file":"src/c.rs","severity":"warning"}]}"#,
            OutputFormat::Json,
            &[String::from("src/a.rs"), String::from("src/c.rs")],
        )
        .expect("parse unsloppy stdout should succeed")
        .expect("inner value should be present");
        let payload = filtered.as_json().expect("as json should succeed");
        assert_eq!(payload["summary"]["errors"], 1);
        assert_eq!(payload["summary"]["warnings"], 1);
        assert_eq!(
            payload["findings"]
                .as_array()
                .expect("JSON value should be an array")
                .len(),
            2
        );
        assert_eq!(payload["filtered_files"], json!(["src/a.rs", "src/c.rs"]));

        let boundary = parse_unsloppy_stdout(
            r#"{"summary":{"errors":3,"warnings":2,"total":5},"findings":[{"file":"src/a.rs","severity":"error"},{"file":"/repo/src/c.rs","severity":"warning"},{"file":"my_src/a.rs","severity":"error"},{"file":"src/a.rs.bak","severity":"error"},{"file":"src/c.rs/extra.rs","severity":"warning"}]}"#,
            OutputFormat::Json,
            &[String::from("src/a.rs"), String::from("src/c.rs")],
        )
        .expect("JSON output parsed")
        .expect("filtered output ok");
        let boundary_payload = boundary.as_json().expect("JSON payload");
        assert_eq!(boundary_payload["summary"]["errors"], 1);
        assert_eq!(boundary_payload["summary"]["warnings"], 1);
        assert_eq!(boundary_payload["summary"]["total"], 2);
        assert_eq!(
            boundary_payload["findings"]
                .as_array()
                .expect("findings array")
                .len(),
            2
        );
    }

    #[tokio::test]
    async fn unsloppy_check_rejects_invalid_tool_and_format_arguments() {
        let map = serde_json::Map::from_iter([(String::from("tool"), json!("bogus"))]);
        let err = unsloppy_check(Args::new(map))
            .await
            .expect_err("unsloppy check should fail");
        assert!(
            matches!(err, ToolError::InvalidArgument { ref name, .. } if name == "tool"),
            "{err}"
        );

        let map = serde_json::Map::from_iter([(String::from("format"), json!("xml"))]);
        let err = unsloppy_check(Args::new(map))
            .await
            .expect_err("unsloppy check should fail");
        assert!(
            matches!(err, ToolError::InvalidArgument { ref name, .. } if name == "format"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn run_unsloppy_reports_missing_binary_cleanly() {
        let missing = Path::new("/nonexistent/unsloppy-missing-bin");
        let dir = tempfile::tempdir().expect("create temp directory");
        let args = vec![
            String::from("check"),
            String::from("--format"),
            String::from("json"),
        ];
        let err = run_unsloppy(missing, dir.path(), &args, OutputFormat::Json, &[])
            .await
            .expect_err("run unsloppy should fail");
        assert!(err.to_string().contains("failed to run"), "{err}");
    }
}
