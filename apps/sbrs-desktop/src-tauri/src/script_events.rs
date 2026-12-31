//! Shared IPC request and streaming event contracts for `sbrs-desktop` Script Studio
//! (both live `Step` IR replay and embedded TypeScript/JavaScript execution).

use seleniumbase_rs_converter::{SourceFormat, Step};
use serde::{Deserialize, Serialize};

/// Log severity emitted from `console.log` / `warn` / `error` or runner lifecycle events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// Informational message (`console.log` / runner status).
    Info,
    /// Warning message (`console.warn` / unsupported step skipped).
    Warn,
    /// Error message (`console.error` / assertion or runtime error).
    Error,
}

/// Event emitted on `"script-log"` while a script or step replay is running.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptLogEvent {
    /// Monotonic run identifier.
    pub run_id: u64,
    /// Severity level.
    pub level: LogLevel,
    /// Human-readable log line.
    pub message: String,
}

/// Lifecycle state of one step during live `Step` IR replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    /// Currently executing.
    Running,
    /// Completed successfully.
    Passed,
    /// Skipped with a warning (unsupported/unknown step).
    Skipped,
    /// Failed with an error.
    Failed,
}

/// Event emitted on `"step-progress"` during `Step` IR replay.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepProgressEvent {
    /// Monotonic run identifier.
    pub run_id: u64,
    /// Zero-based index into the step list.
    pub index: usize,
    /// Canonical step type wire name (e.g. `"click"`, `"navigate"`).
    pub step_type: String,
    /// Current step status.
    pub status: StepStatus,
    /// Chosen CSS/XPath selector (if applicable).
    pub selector: Option<String>,
    /// Elapsed milliseconds for this step.
    pub elapsed_ms: u64,
    /// Optional warning or error detail.
    pub message: Option<String>,
}

/// Event emitted on `"script-finished"` once a script or replay completes or is cancelled.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptFinishedEvent {
    /// Monotonic run identifier.
    pub run_id: u64,
    /// True when the run completed without error or cancellation.
    pub ok: bool,
    /// True when stopped by the user via `stop_script`.
    pub cancelled: bool,
    /// Total elapsed milliseconds.
    pub elapsed_ms: u64,
    /// Optional terminal error summary.
    pub error: Option<String>,
}

/// Browser launch preferences shared by `Step` replay and TypeScript/JS runs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptBrowserOptions {
    /// Launch browser in headless mode.
    #[serde(default)]
    pub headless: bool,
    /// Optional browser name (`"chrome"`, `"edge"`, `"brave"`, etc.).
    #[serde(default)]
    pub browser: Option<String>,
    /// Overall run timeout in seconds (defaults to 120s).
    #[serde(default)]
    pub timeout_secs: Option<u64>,
}

/// Request payload for `preview_steps`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewStepsRequest {
    /// Raw script text (Recorder JSON, `.side`, Playwright, or Python SeleniumBase).
    pub source: String,
    /// Optional explicit format override (`None` = auto-detect).
    #[serde(default)]
    pub format: Option<SourceFormat>,
}

/// Request payload for `run_steps`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunStepsRequest {
    /// Canonical steps to execute live.
    pub steps: Vec<Step>,
    /// Browser and timeout options.
    #[serde(default)]
    pub options: ScriptBrowserOptions,
}

/// Request payload for `run_ts_script`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunTsScriptRequest {
    /// TypeScript or JavaScript source code.
    pub source: String,
    /// Virtual filename for diagnostics (e.g. `"script.ts"`).
    #[serde(default)]
    pub filename: Option<String>,
    /// Browser and timeout options.
    #[serde(default)]
    pub options: ScriptBrowserOptions,
}
