//! Canonical `Step` IR parsing, Rust code export, and live `sb_cdp` step replay.

#![forbid(unsafe_code)]

mod exec;
mod keys;
#[cfg(test)]
mod tests;

use std::time::{Duration, Instant};

use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions, Page};
use seleniumbase_rs_converter::{
    DetectedFormat, Entry, ProgramOptions, SourceFormat, Step, basecase_program, cdp_program,
    detect_format, parse_script, pick_selector,
};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::script_events::{ScriptBrowserOptions, StepProgressEvent, StepStatus};
use exec::{StepOutcome, build_launch_options, execute_step, is_skippable_step};

/// Default overall timeout for a live step replay when `options.timeout_secs` is unset.
const DEFAULT_RUN_TIMEOUT_SECS: u64 = 120;

/// Parsed canonical steps and conversion diagnostics returned to Script Studio.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewStepsResponse {
    /// Resolved input format (`selenium-ide`, `playwright`, `puppeteer`, or `python-sb`).
    pub format: SourceFormat,
    /// Canonical steps extracted from the source script.
    pub steps: Vec<Step>,
    /// Non-fatal conversion or parser warnings.
    pub warnings: Vec<String>,
}

/// Rust codegen target selectable when exporting canonical steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportTarget {
    /// WebDriver `BaseCase` Rust program.
    BaseCase,
    /// Pure CDP `sb_cdp` Rust program.
    Cdp,
}

/// Parses a recorded or written script into canonical [`Step`]s for preview and live replay.
///
/// When `format` is `None` or [`SourceFormat::Auto`], the source format is inferred automatically.
///
/// # Errors
///
/// Returns an error string when `source` is blank or when JSON-based formats fail to parse.
pub fn parse_and_preview_steps(
    source: &str,
    format: Option<SourceFormat>,
) -> Result<PreviewStepsResponse, String> {
    if source.trim().is_empty() {
        return Err(String::from("input script is empty"));
    }

    let detected = resolve_detected_format(source, format);
    let parsed = parse_script(detected, source).map_err(|err| err.to_string())?;

    Ok(PreviewStepsResponse {
        format: detected_to_source_format(detected),
        steps: parsed.steps,
        warnings: parsed.warnings,
    })
}

/// Exports canonical [`Step`]s into a standalone `seleniumbase-rs` Rust program.
#[must_use]
pub fn export_steps_to_rust(steps: &[Step], target: ExportTarget) -> String {
    let options = ProgramOptions {
        entry: Some(Entry::Test),
        name: None,
    };
    match target {
        ExportTarget::BaseCase => basecase_program(steps, &options),
        ExportTarget::Cdp => cdp_program(steps, &options),
    }
}

/// Resolves the preferred CSS/XPath/link selector for a canonical [`Step`], if any.
#[must_use]
pub fn resolve_step_selector(step: &Step) -> Option<&str> {
    pick_selector(step)
}

/// Executes canonical [`Step`]s live against a lazily launched `sb_cdp` Chromium browser.
///
/// Checks `cancel` before launching and before every step. If no runnable steps exist (for
/// example, an empty list or only `Unsupported`/`Unknown` steps), no browser is launched.
/// When a browser is launched, it is closed cleanly on completion, step failure, timeout, or
/// cancellation.
///
/// # Errors
///
/// Returns an error string if the run is cancelled, exceeds the configured timeout, fails to
/// launch Chrome, or fails any step.
pub async fn run_steps<F>(
    run_id: u64,
    steps: Vec<Step>,
    options: ScriptBrowserOptions,
    cancel: CancellationToken,
    emit: F,
) -> Result<(), String>
where
    F: Fn(StepProgressEvent) + Send + Sync + 'static,
{
    if cancel.is_cancelled() {
        return Err(String::from("step replay cancelled"));
    }
    if steps.is_empty() {
        return Ok(());
    }

    let timeout = Duration::from_secs(
        options
            .timeout_secs
            .filter(|&secs| secs > 0)
            .unwrap_or(DEFAULT_RUN_TIMEOUT_SECS),
    );
    let run_deadline = Instant::now() + timeout;

    let mut session: Option<(Browser, Page)> = None;
    let mut outcome: Result<(), String> = Ok(());

    for (index, step) in steps.iter().enumerate() {
        if cancel.is_cancelled() {
            outcome = Err(String::from("step replay cancelled"));
            break;
        }
        if Instant::now() >= run_deadline {
            outcome = Err(format!(
                "step replay timed out after {}s",
                timeout.as_secs()
            ));
            break;
        }

        let step_ctx = StepContext {
            run_id,
            index,
            step_type: step.step_type.as_str().to_owned(),
            selector: resolve_step_selector(step).map(str::to_owned),
            started: Instant::now(),
        };
        emit(step_ctx.event(StepStatus::Running, 0, None));

        if let Some(reason) = is_skippable_step(step) {
            emit(step_ctx.finished(StepStatus::Skipped, Some(reason)));
            continue;
        }

        let step_result = run_single_step(
            &mut session,
            step,
            step_ctx.selector.as_deref(),
            &options,
            &cancel,
            run_deadline,
            timeout,
        )
        .await;

        match step_result {
            Ok(StepOutcome::Passed) => emit(step_ctx.finished(StepStatus::Passed, None)),
            Ok(StepOutcome::Skipped(reason)) => {
                emit(step_ctx.finished(StepStatus::Skipped, Some(reason)));
            }
            Err(err) => {
                emit(step_ctx.finished(StepStatus::Failed, Some(err.clone())));
                outcome = Err(err);
                break;
            }
        }
    }

    if let Some((browser, _page)) = session
        && let Err(close_err) = browser.close().await
        && outcome.is_ok()
    {
        outcome = Err(format!("failed to close browser cleanly: {close_err}"));
    }

    outcome
}

struct StepContext {
    run_id: u64,
    index: usize,
    step_type: String,
    selector: Option<String>,
    started: Instant,
}

impl StepContext {
    fn event(
        &self,
        status: StepStatus,
        elapsed_ms: u64,
        message: Option<String>,
    ) -> StepProgressEvent {
        StepProgressEvent {
            run_id: self.run_id,
            index: self.index,
            step_type: self.step_type.clone(),
            status,
            selector: self.selector.clone(),
            elapsed_ms,
            message,
        }
    }

    fn finished(&self, status: StepStatus, message: Option<String>) -> StepProgressEvent {
        self.event(status, elapsed_ms(self.started), message)
    }
}

async fn run_single_step(
    session: &mut Option<(Browser, Page)>,
    step: &Step,
    selector: Option<&str>,
    options: &ScriptBrowserOptions,
    cancel: &CancellationToken,
    deadline: Instant,
    timeout: Duration,
) -> Result<StepOutcome, String> {
    let page = ensure_session(session, options, cancel, deadline).await?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(format!(
            "step replay timed out after {}s",
            timeout.as_secs()
        ));
    }

    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(String::from("step replay cancelled")),
        timed = tokio::time::timeout(remaining, execute_step(page, step, selector, cancel)) => {
            match timed {
                Ok(res) => res,
                Err(_) => Err(format!("step replay timed out after {}s", timeout.as_secs())),
            }
        }
    }
}

async fn ensure_session<'a>(
    session: &'a mut Option<(Browser, Page)>,
    options: &ScriptBrowserOptions,
    cancel: &CancellationToken,
    deadline: Instant,
) -> Result<&'a Page, String> {
    if session.is_none() {
        let launch_opts = build_launch_options(options)?;
        let launched = launch_browser_cancellable(launch_opts, cancel, deadline).await?;
        *session = Some(launched);
    }
    session
        .as_ref()
        .map(|(_browser, page)| page)
        .ok_or_else(|| String::from("browser session failed to initialize"))
}

async fn launch_browser_cancellable(
    launch_opts: LaunchOptions,
    cancel: &CancellationToken,
    deadline: Instant,
) -> Result<(Browser, Page), String> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(String::from("step replay timed out before browser launch"));
    }

    let browser = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(String::from("step replay cancelled")),
        timed = tokio::time::timeout(remaining, Browser::launch(launch_opts)) => {
            match timed {
                Ok(Ok(browser)) => browser,
                Ok(Err(err)) => return Err(format!("failed to launch browser: {err}")),
                Err(_) => return Err(String::from("timed out launching browser")),
            }
        }
    };

    let page_remaining = deadline.saturating_duration_since(Instant::now());
    if page_remaining.is_zero() {
        return Err(close_and_append_err(
            &browser,
            String::from("step replay timed out before opening tab"),
        )
        .await);
    }

    let page_result = tokio::select! {
        biased;
        () = cancel.cancelled() => Err(String::from("step replay cancelled")),
        timed = tokio::time::timeout(page_remaining, browser.default_page()) => {
            match timed {
                Ok(Ok(page)) => Ok(page),
                Ok(Err(err)) => Err(format!("failed to attach to default page: {err}")),
                Err(_) => Err(String::from("timed out attaching to default page")),
            }
        }
    };

    match page_result {
        Ok(page) => Ok((browser, page)),
        Err(err) => Err(close_and_append_err(&browser, err).await),
    }
}

fn resolve_detected_format(source: &str, requested: Option<SourceFormat>) -> DetectedFormat {
    match requested.unwrap_or(SourceFormat::Auto) {
        SourceFormat::Auto => detect_format(source),
        SourceFormat::SeleniumIde => DetectedFormat::SeleniumIde,
        SourceFormat::Playwright => DetectedFormat::Playwright,
        SourceFormat::Puppeteer => DetectedFormat::Puppeteer,
        SourceFormat::PythonSb => DetectedFormat::PythonSb,
        _ => detect_format(source),
    }
}

const fn detected_to_source_format(detected: DetectedFormat) -> SourceFormat {
    match detected {
        DetectedFormat::SeleniumIde => SourceFormat::SeleniumIde,
        DetectedFormat::Playwright => SourceFormat::Playwright,
        DetectedFormat::Puppeteer => SourceFormat::Puppeteer,
        DetectedFormat::PythonSb => SourceFormat::PythonSb,
        _ => SourceFormat::Auto,
    }
}

async fn close_and_append_err(browser: &Browser, primary: String) -> String {
    match browser.close().await {
        Ok(()) => primary,
        Err(close_err) => format!("{primary} (browser close failed: {close_err})"),
    }
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}
