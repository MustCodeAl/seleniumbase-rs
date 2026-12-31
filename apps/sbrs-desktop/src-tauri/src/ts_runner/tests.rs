//! Offline unit tests for TypeScript transpilation, sandbox isolation, console capture,
//! async execution, and cancellation / infinite-loop interruption.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::{run_ts_script, transpile_ts_to_js};
use crate::script_events::{LogLevel, ScriptBrowserOptions, ScriptLogEvent};

fn collect_logs() -> (
    Arc<Mutex<Vec<ScriptLogEvent>>>,
    impl Fn(ScriptLogEvent) + Send + Sync + 'static,
) {
    let logs = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&logs);
    let emit = move |event: ScriptLogEvent| {
        sink.lock()
            .expect("test log buffer lock poisoned")
            .push(event);
    };
    (logs, emit)
}

#[test]
fn transpiles_typescript_types_and_interfaces() {
    let ts = r#"
        interface User {
            name: string;
            score: number;
        }
        const x: number = 42;
        const user: User = { name: "Ada", score: x };
        console.log(user.name, user.score);
    "#;

    let js = transpile_ts_to_js(ts, "sample.ts").expect("valid TypeScript should transpile");
    assert!(
        !js.contains("interface User"),
        "interface declaration should be stripped: {js}"
    );
    assert!(
        !js.contains(": number"),
        "type annotations should be stripped: {js}"
    );
    assert!(
        js.contains("const x = 42"),
        "runtime assignment should remain intact: {js}"
    );
}

#[test]
fn transpile_wraps_top_level_await_in_async_iife() {
    let ts = r#"
        const delayMs: number = 5;
        await sbrs.sleep(delayMs);
    "#;

    let js = transpile_ts_to_js(ts, "top_level.ts")
        .expect("top-level await TypeScript should transpile");
    assert!(
        js.starts_with("(async () => {"),
        "top-level await should be wrapped in an async IIFE: {js}"
    );
    assert!(
        js.contains("await sbrs.sleep(delayMs)"),
        "await call should be preserved inside wrapper: {js}"
    );
}

#[test]
fn transpile_syntax_error_reports_line_and_column() {
    let broken = "const ok: number = 1;\nconst broken: number = ;\n";
    let err = transpile_ts_to_js(broken, "broken.ts")
        .expect_err("syntax error should fail transpilation");

    assert!(
        err.contains("broken.ts:2:"),
        "diagnostic should include filename and 1-based line number, got: {err}"
    );
    let location = err
        .split_once("broken.ts:2:")
        .map(|(_, rest)| rest)
        .expect("diagnostic should contain `broken.ts:2:` prefix");
    let col_digits: String = location.chars().take_while(char::is_ascii_digit).collect();
    let col: usize = col_digits
        .parse()
        .expect("diagnostic should include a numeric 1-based column");
    assert!(
        col >= 20,
        "column should point near the missing expression on line 2, got col {col} in: {err}"
    );
}

#[tokio::test]
async fn captures_console_log_warn_and_error_with_typescript_stripping() {
    let (logs, emit) = collect_logs();
    let source = r#"
        const total: number = 20 + 22;
        console.log("answer", total);
        console.warn("caution", { retries: 2 });
        console.error("failure", false);
    "#;

    run_ts_script(
        7,
        source,
        "console_test.ts",
        ScriptBrowserOptions::default(),
        CancellationToken::new(),
        emit,
    )
    .await
    .expect("pure TS script should succeed offline without launching Chrome");

    let recorded = logs.lock().expect("test log buffer lock poisoned");
    assert_eq!(recorded.len(), 3, "expected 3 console events: {recorded:?}");
    assert_eq!(recorded[0].run_id, 7);
    assert_eq!(recorded[0].level, LogLevel::Info);
    assert_eq!(recorded[0].message, "answer 42");
    assert_eq!(recorded[1].level, LogLevel::Warn);
    assert_eq!(recorded[1].message, "caution {\"retries\":2}");
    assert_eq!(recorded[2].level, LogLevel::Error);
    assert_eq!(recorded[2].message, "failure false");
}

#[tokio::test]
async fn executes_top_level_await_with_sbrs_sleep() {
    let (logs, emit) = collect_logs();
    let source = r#"
        const label: string = "done";
        await sbrs.sleep(10);
        console.log(label);
    "#;

    run_ts_script(
        11,
        source,
        "async_sleep.ts",
        ScriptBrowserOptions::default(),
        CancellationToken::new(),
        emit,
    )
    .await
    .expect("top-level await sbrs.sleep should complete cleanly");

    let recorded = logs.lock().expect("test log buffer lock poisoned");
    assert_eq!(recorded.len(), 1, "expected single log line: {recorded:?}");
    assert_eq!(recorded[0].message, "done");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interrupts_infinite_loop_via_cancellation_token() {
    let (_logs, emit) = collect_logs();
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        trigger.cancel();
    });

    let err = run_ts_script(
        19,
        "while (true) {}",
        "infinite.ts",
        ScriptBrowserOptions {
            timeout_secs: Some(5),
            ..ScriptBrowserOptions::default()
        },
        cancel,
        emit,
    )
    .await
    .expect_err("infinite loop should be interrupted by cancellation");

    assert!(
        err.to_lowercase().contains("cancel") || err.to_lowercase().contains("interrupt"),
        "error should indicate cancellation or interruption, got: {err}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interrupts_infinite_loop_via_timeout() {
    let (_logs, emit) = collect_logs();
    let err = run_ts_script(
        23,
        "while (true) {}",
        "timeout.ts",
        ScriptBrowserOptions {
            timeout_secs: Some(1),
            ..ScriptBrowserOptions::default()
        },
        CancellationToken::new(),
        emit,
    )
    .await
    .expect_err("infinite loop should fail when timeout expires");

    assert!(
        err.to_lowercase().contains("timed out") || err.to_lowercase().contains("interrupt"),
        "error should mention timeout, got: {err}"
    );
}

#[tokio::test]
async fn sandbox_exposes_no_node_deno_or_filesystem_globals() {
    let (logs, emit) = collect_logs();
    let source = r#"
        const checks: Array<[string, boolean]> = [
            ["require", typeof require === "undefined"],
            ["process", typeof process === "undefined"],
            ["Deno", typeof Deno === "undefined"],
            ["Bun", typeof Bun === "undefined"],
            ["sbrs", typeof sbrs === "object" && typeof sbrs.sleep === "function"],
        ];
        for (const [name, ok] of checks) {
            if (!ok) {
                throw new Error(`sandbox check failed for ${name}`);
            }
        }
        console.log("sandbox-ok");
    "#;

    run_ts_script(
        29,
        source,
        "sandbox.ts",
        ScriptBrowserOptions::default(),
        CancellationToken::new(),
        emit,
    )
    .await
    .expect("sandbox isolation assertions should pass");

    let recorded = logs.lock().expect("test log buffer lock poisoned");
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].message, "sandbox-ok");
}
