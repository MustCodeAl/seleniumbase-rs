//! Optional `tokensave_query` tool for `seleniumbase-dev` (feature `mcp-tokensave`).
//!
//! Runs read-only graph queries via the external `tokensave` CLI (`tokensave tool ... --json`)
//! when installed on `PATH`, without adding any crate dependency.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::process::Command;

use super::NoBrowser;
use crate::error::SeleniumBaseError;
use crate::mcp::ctx::{Ctx, ToolDef};
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::support::{json_output, nonempty};
use crate::mcp::tool::{Args, Effect, Output, ToolError};

/// Maximum execution time for one `tokensave tool` invocation.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(15);

/// Maximum stdout/stderr bytes decoded from the child process.
const MAX_OUTPUT_BYTES: usize = 128 * 1024;

/// Read-only `tokensave tool` subcommands exposed through MCP.
const ALLOWED_COMMANDS: [&str; 11] = [
    "status", "search", "context", "callers", "callees", "impact", "read", "files", "health",
    "affected", "diff",
];

/// Returns the `tokensave_query` tool definition for `seleniumbase-dev`.
pub(super) fn tools() -> Vec<ToolDef<NoBrowser>> {
    vec![ToolDef::new(
        "tokensave_query",
        "Query TokenSave Graph",
        "Run a read-only TokenSave code-intelligence query (`status`, `search`, `context`, \
         `callers`, `callees`, `impact`, `read`, `files`, `health`, `affected`, `diff`) via the \
         local `tokensave` CLI when installed on PATH.",
        Effect::Inspect,
        Schema::new()
            .required(
                "command",
                Prop::choice(
                    &ALLOWED_COMMANDS,
                    "Read-only TokenSave tool subcommand to run",
                ),
            )
            .optional(
                "args",
                Prop::object(
                    "JSON arguments forwarded to `tokensave tool <command> --args <json>` \
                     (for example `{\"query\": \"BaseCase\", \"limit\": 10}`)",
                ),
            )
            .optional(
                "project",
                Prop::string(
                    "Path to an indexed project directory (defaults to the current directory)",
                ),
            ),
        |_, args| tokensave_query(args),
    )]
}

/// Validates input arguments and returns the CLI argument vector for `tokensave`.
fn build_cli_args(
    command: &str,
    args_value: Option<&Value>,
    project: Option<&str>,
) -> Result<Vec<String>, ToolError> {
    if !ALLOWED_COMMANDS.contains(&command) {
        return Err(ToolError::invalid(
            "command",
            format!(
                "unsupported tokensave command '{command}'; expected one of: {}",
                ALLOWED_COMMANDS.join(", ")
            ),
        ));
    }

    let mut cli_args = vec![
        String::from("tool"),
        command.to_owned(),
        String::from("--json"),
    ];

    if let Some(dir) = project {
        cli_args.push(String::from("--project"));
        cli_args.push(dir.to_owned());
    }

    if let Some(raw_args) = args_value {
        if !raw_args.is_object() {
            return Err(ToolError::invalid(
                "args",
                "must be a JSON object of TokenSave tool parameters",
            ));
        }
        let encoded = serde_json::to_string(raw_args).map_err(SeleniumBaseError::from)?;
        cli_args.push(String::from("--args"));
        cli_args.push(encoded);
    }

    Ok(cli_args)
}

/// Decodes at most `MAX_OUTPUT_BYTES` from `bytes` without splitting UTF-8 sequences.
fn bounded_utf8(bytes: &[u8]) -> String {
    let slice = if bytes.len() > MAX_OUTPUT_BYTES {
        let mut end = MAX_OUTPUT_BYTES;
        while end > 0 && (bytes[end] & 0xc0) == 0x80 {
            end -= 1;
        }
        &bytes[..end]
    } else {
        bytes
    };
    String::from_utf8_lossy(slice).into_owned()
}

/// Parses `tokensave tool ... --json` stdout into JSON or structured text.
fn parse_tool_stdout(raw: &str) -> Result<Output, ToolError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return json_output(json!({ "output": "" }));
    }
    if let Ok(envelope) = serde_json::from_str::<Value>(trimmed) {
        if let Some(text) = envelope
            .get("content")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str)
        {
            if let Ok(inner) = serde_json::from_str::<Value>(text) {
                return json_output(inner);
            }
            return Ok(Output::Text(text.to_owned()));
        }
        return json_output(envelope);
    }
    Ok(Output::Text(trimmed.to_owned()))
}

/// Handles the `tokensave_query` MCP tool call.
async fn tokensave_query(args: Args) -> Result<Output, ToolError> {
    let binary = which::which("tokensave").map_err(|err| {
        ToolError::Failed(
            SeleniumBaseError::mcp(
                "tokensave_query",
                format!(
                    "tokensave CLI was not found on PATH ({err:#}); install with \
                 `cargo binstall tokensave` or see https://github.com/aovestdipaperino/tokensave"
                ),
            )
            .with_source(err),
        )
    })?;
    run_tokensave(&binary, &args).await
}

/// Executes `binary` with arguments parsed from `args`.
async fn run_tokensave(binary: &Path, args: &Args) -> Result<Output, ToolError> {
    let command = args.str("command")?;
    let project = nonempty(args, "project")?;
    let cli_args = build_cli_args(command, args.value("args"), project)?;

    let bin_buf: PathBuf = binary.to_path_buf();
    let mut proc = Command::new(&bin_buf);
    proc.args(&cli_args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let output = tokio::time::timeout(COMMAND_TIMEOUT, proc.output())
        .await
        .map_err(|_elapsed| {
            ToolError::Failed(SeleniumBaseError::mcp(
                "tokensave_query",
                format!(
                    "`tokensave tool {command}` timed out after {} seconds",
                    COMMAND_TIMEOUT.as_secs()
                ),
            ))
        })?
        .map_err(|err| {
            ToolError::Failed(
                SeleniumBaseError::mcp(
                    "tokensave_query",
                    format!("failed to run {}: {err:#}", bin_buf.display()),
                )
                .with_source(err),
            )
        })?;

    if !output.status.success() {
        let stderr = bounded_utf8(&output.stderr);
        let detail = stderr.trim();
        let message = if detail.is_empty() {
            format!("`tokensave tool {command}` exited with {}", output.status)
        } else {
            format!(
                "`tokensave tool {command}` exited with {}: {detail}",
                output.status
            )
        };
        return Err(ToolError::Failed(SeleniumBaseError::mcp(
            "tokensave_query",
            message,
        )));
    }

    parse_tool_stdout(&bounded_utf8(&output.stdout))
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, json};

    use super::*;

    fn make_args(v: Value) -> Args {
        let Value::Object(map) = v else {
            panic!("expected JSON object");
        };
        Args::new(map)
    }

    #[test]
    fn build_cli_args_rejects_disallowed_or_write_commands() {
        let err = build_cli_args("str_replace", None, None).unwrap_err();
        assert!(matches!(
            err,
            ToolError::InvalidArgument { ref name, .. } if name == "command"
        ));
    }

    #[test]
    fn build_cli_args_rejects_non_object_args() {
        let not_obj = json!("oops");
        let err = build_cli_args("status", Some(&not_obj), None).unwrap_err();
        assert!(matches!(
            err,
            ToolError::InvalidArgument { ref name, .. } if name == "args"
        ));
    }

    #[test]
    fn build_cli_args_formats_project_and_json_args() {
        let params = json!({ "query": "BaseCase", "limit": 5 });
        let built = build_cli_args("search", Some(&params), Some("/tmp/repo")).unwrap();
        assert_eq!(built[0], "tool");
        assert_eq!(built[1], "search");
        assert_eq!(built[2], "--json");
        assert_eq!(built[3], "--project");
        assert_eq!(built[4], "/tmp/repo");
        assert_eq!(built[5], "--args");
        let parsed: Value = serde_json::from_str(&built[6]).unwrap();
        assert_eq!(parsed, params);
    }

    #[test]
    fn parse_tool_stdout_unwraps_mcp_json_envelope() {
        let wrapped = r#"{"content":[{"type":"text","text":"{\"node_count\":42}"}]}"#;
        let out = parse_tool_stdout(wrapped).unwrap();
        assert_eq!(out.as_json(), Some(&json!({ "node_count": 42 })));
    }

    #[test]
    fn parse_tool_stdout_keeps_plain_text_results() {
        let wrapped = r#"{"content":[{"type":"text","text":"2 matches in src/lib.rs"}]}"#;
        let out = parse_tool_stdout(wrapped).unwrap();
        assert_eq!(out.as_text(), Some("2 matches in src/lib.rs"));
    }

    #[tokio::test]
    async fn run_tokensave_reports_missing_binary_cleanly() {
        let missing = Path::new("/nonexistent/tokensave-missing-bin");
        let args = make_args(json!({ "command": "status" }));
        let err = run_tokensave(missing, &args).await.unwrap_err();
        assert!(err.to_string().contains("failed to run"), "{err}");
    }

    #[test]
    fn empty_args_map_fails_on_missing_command() {
        let args = Args::new(Map::new());
        assert!(args.str("command").is_err());
    }
}
