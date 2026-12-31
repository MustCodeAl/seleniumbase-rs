//! Shared cancellation state and Tauri IPC command handlers for Script Studio
//! (`preview_steps`, `export_steps_to_rust`, `run_steps`, `run_ts_script`, `stop_script`).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use seleniumbase_rs_converter::Step;
use tauri::{AppHandle, Emitter, Runtime, State, command};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::error::DesktopError;
use crate::script_events::{
    LogLevel, PreviewStepsRequest, RunStepsRequest, RunTsScriptRequest, ScriptFinishedEvent,
    ScriptLogEvent, StepProgressEvent,
};
use crate::step_runner::{self, ExportTarget, PreviewStepsResponse};
use crate::ts_runner;

/// Manages the currently running Script Studio execution and its cancellation token.
#[derive(Debug, Default)]
pub struct ScriptRunnerState {
    next_id: AtomicU64,
    active: Mutex<Option<ActiveScript>>,
}

#[derive(Debug)]
struct ActiveScript {
    run_id: u64,
    cancel: CancellationToken,
}

impl ScriptRunnerState {
    async fn begin(&self) -> Result<(u64, CancellationToken), DesktopError> {
        let mut guard = self.active.lock().await;
        if guard.is_some() {
            return Err(DesktopError::InvalidRequest(
                "a Script Studio run is already in progress; stop it before starting another"
                    .to_owned(),
            ));
        }
        let run_id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let cancel = CancellationToken::new();
        *guard = Some(ActiveScript {
            run_id,
            cancel: cancel.clone(),
        });
        Ok((run_id, cancel))
    }

    async fn finish(&self, run_id: u64) {
        let mut guard = self.active.lock().await;
        if guard.as_ref().is_some_and(|run| run.run_id == run_id) {
            *guard = None;
        }
    }

    /// Cancels the currently active Script Studio run, returning `true` when one was active.
    pub async fn stop(&self) -> bool {
        let guard = self.active.lock().await;
        if let Some(active) = guard.as_ref() {
            active.cancel.cancel();
            true
        } else {
            false
        }
    }
}

fn elapsed_millis(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn emit_finished<R: Runtime>(
    app: &AppHandle<R>,
    run_id: u64,
    started: Instant,
    cancelled: bool,
    outcome: Result<(), String>,
) {
    let (ok, error) = match outcome {
        Ok(()) => (!cancelled, None),
        Err(message) => (false, Some(message)),
    };
    let event = ScriptFinishedEvent {
        run_id,
        ok,
        cancelled,
        elapsed_ms: elapsed_millis(started),
        error,
    };
    if let Err(err) = app.emit("script-finished", event) {
        eprintln!("sbrs-desktop: failed to emit script-finished event: {err}");
    }
}

/// Parses Recorder JSON, `.side`, Playwright, or Python SeleniumBase into canonical `Step`s.
#[command]
pub fn preview_steps(request: PreviewStepsRequest) -> Result<PreviewStepsResponse, DesktopError> {
    step_runner::parse_and_preview_steps(&request.source, request.format)
        .map_err(DesktopError::InvalidRequest)
}

/// Exports edited canonical `Step`s into idiomatic Rust (`BaseCase` or `sb_cdp`).
#[command]
pub fn export_steps_to_rust(steps: Vec<Step>, target: ExportTarget) -> String {
    step_runner::export_steps_to_rust(&steps, target)
}

/// Runs canonical `Step`s live against `sb_cdp`, streaming `"step-progress"`, `"script-log"`,
/// and `"script-finished"` events.
#[command]
pub async fn run_steps<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, Arc<ScriptRunnerState>>,
    request: RunStepsRequest,
) -> Result<u64, DesktopError> {
    let runner_state = Arc::clone(state.inner());
    let (run_id, cancel) = runner_state.begin().await?;
    let started = Instant::now();

    tokio::spawn(async move {
        let log_app = app.clone();
        let emit_progress = move |event: StepProgressEvent| {
            if let Err(err) = log_app.emit("step-progress", event) {
                eprintln!("sbrs-desktop: failed to emit step-progress event: {err}");
            }
        };
        let outcome = step_runner::run_steps(
            run_id,
            request.steps,
            request.options,
            cancel.clone(),
            emit_progress,
        )
        .await;
        let cancelled = cancel.is_cancelled();
        runner_state.finish(run_id).await;
        emit_finished(&app, run_id, started, cancelled, outcome);
    });

    Ok(run_id)
}

/// Transpiles and executes a TypeScript/JavaScript automation script in a sandboxed runtime,
/// streaming `"script-log"` and `"script-finished"` events.
#[command]
pub async fn run_ts_script<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, Arc<ScriptRunnerState>>,
    request: RunTsScriptRequest,
) -> Result<u64, DesktopError> {
    let runner_state = Arc::clone(state.inner());
    let (run_id, cancel) = runner_state.begin().await?;
    let started = Instant::now();
    let filename = request.filename.unwrap_or_else(|| "script.ts".to_owned());

    tokio::spawn(async move {
        let log_app = app.clone();
        let emit_log = move |event: ScriptLogEvent| {
            if let Err(err) = log_app.emit("script-log", event) {
                eprintln!("sbrs-desktop: failed to emit script-log event: {err}");
            }
        };
        let outcome = ts_runner::run_ts_script(
            run_id,
            &request.source,
            &filename,
            request.options,
            cancel.clone(),
            emit_log,
        )
        .await;
        if let Err(ref message) = outcome
            && let Err(err) = app.emit(
                "script-log",
                ScriptLogEvent {
                    run_id,
                    level: LogLevel::Error,
                    message: message.clone(),
                },
            )
        {
            eprintln!("sbrs-desktop: failed to emit script-log event: {err}");
        }
        let cancelled = cancel.is_cancelled();
        runner_state.finish(run_id).await;
        emit_finished(&app, run_id, started, cancelled, outcome);
    });

    Ok(run_id)
}

/// Cancels any active Script Studio run (Step Replay or TypeScript/JS).
#[command]
pub async fn stop_script(state: State<'_, Arc<ScriptRunnerState>>) -> Result<bool, DesktopError> {
    Ok(state.stop().await)
}
