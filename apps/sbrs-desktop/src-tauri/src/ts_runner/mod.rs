//! Sandboxed TypeScript/JavaScript script runner built on `oxc` and `rquickjs`.
//!
//! Transpiles TypeScript in pure Rust, executes the resulting script inside a memory- and
//! stack-bounded QuickJS runtime with no filesystem or process globals, and lazily launches
//! Pure CDP Chromium only when a script invokes a browser operation on `sbrs`.

#![forbid(unsafe_code)]

mod bindings;
mod bridge;
mod transpile;

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::{Duration, Instant};

use rquickjs::context::EvalOptions;
use rquickjs::{
    AsyncContext, AsyncRuntime, CatchResultExt, CaughtError, Coerced, Ctx, Exception, Promise,
    Value,
};
use tokio_util::sync::CancellationToken;

use crate::script_events::{ScriptBrowserOptions, ScriptLogEvent};
use bindings::install_globals;
use bridge::{LogEmitter, ScriptBridge};
pub use transpile::transpile_ts_to_js;

/// Maximum heap allocation allowed for a single script execution (64 MiB).
const SCRIPT_MEMORY_LIMIT_BYTES: usize = 64 * 1024 * 1024;
/// Maximum JavaScript call stack size allowed for a single script execution (1 MiB).
const SCRIPT_MAX_STACK_BYTES: usize = 1024 * 1024;
/// Default script execution timeout when `ScriptBrowserOptions::timeout_secs` is omitted.
const DEFAULT_SCRIPT_TIMEOUT_SECS: u64 = 120;

/// Transpiles and executes a TypeScript or JavaScript script inside a sandboxed QuickJS runtime.
///
/// Logs emitted via `console.log`, `console.warn`, and `console.error` are forwarded through
/// `emit_log`. Any Pure CDP browser launched lazily via `sbrs.*` is always closed before
/// returning, including on error, cancellation, or timeout.
///
/// # Errors
///
/// Returns an error description if TypeScript transpilation fails, QuickJS throws an unhandled
/// JavaScript exception, a `sbrs.*` browser operation fails, or execution is cancelled/timed out.
pub async fn run_ts_script<F>(
    run_id: u64,
    source: &str,
    filename: &str,
    options: ScriptBrowserOptions,
    cancel: CancellationToken,
    emit_log: F,
) -> Result<(), String>
where
    F: Fn(ScriptLogEvent) + Send + Sync + 'static,
{
    let js_code = transpile_ts_to_js(source, filename)?;
    let timeout_secs = options.timeout_secs.unwrap_or(DEFAULT_SCRIPT_TIMEOUT_SECS);
    let timeout = Duration::from_secs(timeout_secs);
    let deadline = Instant::now() + timeout;

    let emitter: LogEmitter = Arc::new(emit_log);
    let bridge = Arc::new(ScriptBridge::new(run_id, options, cancel.clone(), emitter));

    let run_result = execute_sandboxed(
        js_code,
        filename.to_owned(),
        Arc::clone(&bridge),
        cancel,
        timeout,
        deadline,
    )
    .await;

    bridge.shutdown().await;
    run_result
}

async fn execute_sandboxed(
    js_code: String,
    filename: String,
    bridge: Arc<ScriptBridge>,
    cancel: CancellationToken,
    timeout: Duration,
    deadline: Instant,
) -> Result<(), String> {
    // Wait briefly for QuickJS to unwind after interrupt; abort if a native call is stuck.
    let worker_bridge = Arc::clone(&bridge);
    let worker_cancel = cancel.clone();
    let mut handle = tokio::spawn(async move {
        let runtime = AsyncRuntime::new()
            .map_err(|err| format!("failed to initialize QuickJS runtime: {err}"))?;
        runtime.set_memory_limit(SCRIPT_MEMORY_LIMIT_BYTES).await;
        runtime.set_max_stack_size(SCRIPT_MAX_STACK_BYTES).await;

        let interrupt_cancel = worker_cancel.clone();
        runtime
            .set_interrupt_handler(Some(Box::new(move || {
                interrupt_cancel.is_cancelled() || Instant::now() >= deadline
            })))
            .await;

        let context = AsyncContext::full(&runtime)
            .await
            .map_err(|err| format!("failed to initialize QuickJS context: {err}"))?;

        let eval_outcome = run_in_context(
            &context,
            js_code,
            filename,
            worker_bridge,
            worker_cancel.clone(),
            deadline,
        )
        .await;

        if eval_outcome.is_ok() {
            drain_pending_jobs(&runtime, &context, &worker_cancel, deadline).await?;
        }

        eval_outcome
    });

    tokio::select! {
        joined = &mut handle => {
            joined.map_err(|err| format!("script execution task failed: {err}"))?
        }
        () = cancel.cancelled() => {
            settle_interrupted_worker(&mut handle, &bridge).await;
            Err("script cancelled".to_owned())
        }
        () = tokio::time::sleep(timeout) => {
            cancel.cancel();
            settle_interrupted_worker(&mut handle, &bridge).await;
            Err(format!("script timed out after {}s", timeout.as_secs()))
        }
    }
}

async fn settle_interrupted_worker(
    handle: &mut tokio::task::JoinHandle<Result<(), String>>,
    bridge: &ScriptBridge,
) {
    match tokio::time::timeout(Duration::from_millis(500), &mut *handle).await {
        Ok(Ok(_)) => {}
        Ok(Err(join_err)) => {
            bridge.emit(
                crate::script_events::LogLevel::Warn,
                format!("script worker terminated abruptly: {join_err}"),
            );
        }
        Err(_) => {
            handle.abort();
        }
    }
}

async fn run_in_context(
    context: &AsyncContext,
    js_code: String,
    filename: String,
    bridge: Arc<ScriptBridge>,
    cancel: CancellationToken,
    deadline: Instant,
) -> Result<(), String> {
    let mut eval_options = EvalOptions::default();
    eval_options.global = true;
    eval_options.strict = true;
    eval_options.filename = Some(filename);

    let eval_result = context
        .async_with(async |ctx| {
            install_globals(&ctx, &bridge)
                .catch(&ctx)
                .map_err(|err| format_caught_error(&ctx, err, &cancel, deadline))?;

            let evaluated: Value<'_> = ctx
                .eval_with_options(js_code, eval_options)
                .catch(&ctx)
                .map_err(|err| format_caught_error(&ctx, err, &cancel, deadline))?;

            if let Some(promise) = evaluated.into_promise() {
                await_promise(&ctx, promise, &cancel, deadline).await?;
            }
            Ok::<(), String>(())
        })
        .await;

    match eval_result {
        Ok(inner) => inner,
        Err(job_err) => Err(format_job_error(context, job_err, &cancel, deadline).await),
    }
}

async fn await_promise<'js>(
    ctx: &Ctx<'js>,
    promise: Promise<'js>,
    cancel: &CancellationToken,
    deadline: Instant,
) -> Result<(), String> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    let fut = promise.into_future::<Value<'js>>();

    let settled = tokio::select! {
        res = fut => res,
        () = cancel.cancelled() => return Err("script cancelled".to_owned()),
        () = tokio::time::sleep(remaining) => {
            return Err("script timed out while awaiting promise".to_owned());
        }
    };

    settled
        .catch(ctx)
        .map(|_| ())
        .map_err(|err| format_caught_error(ctx, err, cancel, deadline))
}

async fn drain_pending_jobs(
    runtime: &AsyncRuntime,
    context: &AsyncContext,
    cancel: &CancellationToken,
    deadline: Instant,
) -> Result<(), String> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    let idle_result = tokio::select! {
        res = runtime.idle() => res,
        () = cancel.cancelled() => return Err("script cancelled".to_owned()),
        () = tokio::time::sleep(remaining) => {
            return Err("script timed out while draining pending jobs".to_owned());
        }
    };

    match idle_result {
        Ok(()) => Ok(()),
        Err(job_err) => Err(format_job_error(context, job_err, cancel, deadline).await),
    }
}

async fn format_job_error(
    context: &AsyncContext,
    job_err: rquickjs::JobError,
    cancel: &CancellationToken,
    deadline: Instant,
) -> String {
    if cancel.is_cancelled() {
        return "script cancelled".to_owned();
    }
    if Instant::now() >= deadline {
        return "script timed out".to_owned();
    }
    context
        .with(|ctx| match job_err.into_value(&ctx) {
            Ok(value) => format_thrown_value(&ctx, value),
            Err(err) => format!("background job error: {err}"),
        })
        .await
}

fn format_caught_error<'js>(
    ctx: &Ctx<'js>,
    err: CaughtError<'js>,
    cancel: &CancellationToken,
    deadline: Instant,
) -> String {
    if cancel.is_cancelled() {
        return "script cancelled".to_owned();
    }
    if Instant::now() >= deadline {
        return "script timed out".to_owned();
    }
    match err {
        CaughtError::Exception(exc) => format_exception(&exc),
        CaughtError::Value(value) => format_thrown_value(ctx, value),
        CaughtError::Error(inner) => format!("JavaScript runtime error: {inner}"),
    }
}

fn format_exception(exc: &Exception<'_>) -> String {
    let message = exc.message().unwrap_or_else(|| "Error".to_owned());
    match exc.stack().filter(|stack| !stack.trim().is_empty()) {
        Some(stack) => format!("{message}\n{stack}"),
        None => message,
    }
}

fn format_thrown_value<'js>(ctx: &Ctx<'js>, value: Value<'js>) -> String {
    if let Some(exc) = value
        .as_object()
        .and_then(|obj| Exception::from_object(obj.clone()))
    {
        return format_exception(&exc);
    }
    if let Ok(Coerced(text)) = <Coerced<String> as rquickjs::FromJs<'js>>::from_js(ctx, value) {
        return format!("uncaught error: {text}");
    }
    "uncaught JavaScript exception".to_owned()
}
