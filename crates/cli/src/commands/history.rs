//! `sbrs report history`: reading a results database from the command line.

use std::path::PathBuf;

use jiff::Timestamp;
use seleniumbase_rs::common::color::{Style, TerminalCaps, palette};
use seleniumbase_rs::core::report_helper::TestResult;
use seleniumbase_rs::storage::{FlakyTest, ResultStore, RunId, RunSummary};
use serde_json::{Value, json};

/// Where results are read from when neither `--db` nor `SB_REPORT_DB` is set.
const DEFAULT_DB: &str = "reports/results.db";

const NANOS_PER_MILLI: i32 = 1_000_000;
const NANOS_PER_MICRO: i32 = 1_000;
const MILLI_DIGITS: usize = 3;
const MICRO_DIGITS: usize = 6;
const NANO_DIGITS: usize = 9;
const MIN_LABEL_WIDTH: usize = 5;
const MIN_ENV_WIDTH: usize = 3;

pub(crate) async fn run(
    db: Option<PathBuf>,
    run: Option<RunId>,
    failed: bool,
    flaky: bool,
    limit: usize,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let path = db
        .or_else(|| seleniumbase_rs::config::env_vars::text("SB_REPORT_DB").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from(DEFAULT_DB));
    // Opening would create an empty database, which would hide a typo in the path.
    match tokio::fs::try_exists(&path).await {
        Ok(true) => {}
        Ok(false) => {
            return Err(format!(
                "there is no results database at {}; pass --db or set SB_REPORT_DB",
                path.display()
            )
            .into());
        }
        Err(error) => {
            return Err(format!("cannot check {}: {error:#}", path.display()).into());
        }
    }
    let store = ResultStore::open(&path).await?;

    let caps = TerminalCaps::detect_stdout();

    if flaky {
        let tests = store.flaky_tests(limit).await?;
        if json {
            crate::output::write_json_stdout(&flaky_json(&tests))?;
        } else {
            let rendered = format!("{}\n", render_flaky_for(&tests, limit, caps));
            crate::output::write_stdout_for(caps, &rendered)?;
        }
    } else if let Some(id) = run {
        let summary = store
            .run(id)
            .await?
            .ok_or_else(|| format!("there is no run {id} in {}", path.display()))?;
        let mut results = store.results(id).await?;
        if failed {
            results.retain(|result| !result.passed());
        }
        if json {
            crate::output::write_json_stdout(
                &json!({ "run": run_json(&summary), "results": results_json(&results) }),
            )?;
        } else {
            let rendered = format!("{}\n", render_run_for(&summary, &results, caps));
            crate::output::write_stdout_for(caps, &rendered)?;
        }
    } else {
        let runs = store.runs(limit).await?;
        if json {
            crate::output::write_json_stdout(&Value::Array(runs.iter().map(run_json).collect()))?;
        } else {
            let rendered = format!("{}\n", render_runs_for(&runs, caps));
            crate::output::write_stdout_for(caps, &rendered)?;
        }
    }
    Ok(())
}

/// `time` as RFC 3339 in UTC, with the offset written `+00:00` and as many fractional digits as it
/// needs, in groups of three: `2026-10-22T15:24:01+00:00`, `2026-10-22T15:24:01.123+00:00`.
fn rfc3339_utc(time: Timestamp) -> String {
    let nanos = time.subsec_nanosecond();
    let (digits, divisor) = match nanos {
        0 => (0, 1),
        val if val % NANOS_PER_MILLI == 0 => (MILLI_DIGITS, NANOS_PER_MILLI),
        val if val % NANOS_PER_MICRO == 0 => (MICRO_DIGITS, NANOS_PER_MICRO),
        _ => (NANO_DIGITS, 1),
    };
    let fraction = if digits == 0 {
        String::new()
    } else {
        format!(".{:0digits$}", nanos / divisor)
    };
    format!("{}{fraction}+00:00", time.strftime("%Y-%m-%dT%H:%M:%S"))
}

fn run_json(run: &RunSummary) -> Value {
    json!({
        "id": run.id.get(),
        "label": run.label,
        "environment": run.environment,
        "started_at": rfc3339_utc(run.started_at),
        "last_result_at": run.last_result_at.map(rfc3339_utc),
        "passed": run.passed,
        "failed": run.failed,
    })
}

fn results_json(results: &[TestResult]) -> Value {
    Value::Array(
        results
            .iter()
            .map(|result| {
                json!({
                    "name": result.name,
                    "passed": result.passed(),
                    "duration_secs": result.duration_secs,
                    "message": result.message,
                })
            })
            .collect(),
    )
}

fn flaky_json(tests: &[FlakyTest]) -> Value {
    Value::Array(
        tests
            .iter()
            .map(|test| {
                json!({
                    "name": test.name,
                    "attempts": test.attempts,
                    "failures": test.failures,
                })
            })
            .collect(),
    )
}

#[cfg(test)]
fn render_runs(runs: &[RunSummary]) -> String {
    render_runs_for(runs, TerminalCaps::PLAIN)
}

fn render_runs_for(runs: &[RunSummary], caps: TerminalCaps) -> String {
    if runs.is_empty() {
        return "No runs recorded yet.".to_owned();
    }
    let label_width = runs
        .iter()
        .map(|run| run.label.chars().count())
        .max()
        .unwrap_or(0)
        .max(MIN_LABEL_WIDTH);
    let env_width = runs
        .iter()
        .map(|run| run.environment.chars().count())
        .max()
        .unwrap_or(0)
        .max(MIN_ENV_WIDTH);
    let mut out = format!(
        "{}  {}  {}  {}  {}  {}",
        Style::keyword().paint_for(format!("{:>5}", "RUN"), caps),
        Style::keyword().paint_for(format!("{:<label_width$}", "LABEL"), caps),
        Style::keyword().paint_for(format!("{:<env_width$}", "ENV"), caps),
        Style::keyword().paint_for(format!("{:<19}", "STARTED (UTC)"), caps),
        Style::keyword().paint_for(format!("{:>6}", "PASSED"), caps),
        Style::keyword().paint_for(format!("{:>6}", "FAILED"), caps),
    );
    for run in runs {
        let id_cell = palette::DIM.paint_for(format!("{:>5}", run.id), caps);
        let label_cell = Style::singleton().paint_for(format!("{:<label_width$}", run.label), caps);
        let env_cell =
            Style::inferred().paint_for(format!("{:<env_width$}", run.environment), caps);
        let passed_cell = palette::SUCCESS.paint_for(format!("{:>6}", run.passed), caps);
        let failed_cell = if run.failed > 0 {
            palette::ERROR.paint_for(format!("{:>6}", run.failed), caps)
        } else {
            palette::DIM.paint_for(format!("{:>6}", run.failed), caps)
        };
        out.push_str(&format!(
            "\n{id_cell}  {label_cell}  {env_cell}  {:<19}  {passed_cell}  {failed_cell}",
            run.started_at.strftime("%Y-%m-%d %H:%M:%S"),
        ));
    }
    out
}

#[cfg(test)]
fn render_run(run: &RunSummary, results: &[TestResult]) -> String {
    render_run_for(run, results, TerminalCaps::PLAIN)
}

fn render_run_for(run: &RunSummary, results: &[TestResult], caps: TerminalCaps) -> String {
    let mut out = format!(
        "{} \"{}\" on {}: {} passed, {} failed",
        Style::keyword().paint_for(format!("Run {}", run.id), caps),
        Style::singleton().paint_for(&run.label, caps),
        Style::inferred().paint_for(&run.environment, caps),
        palette::SUCCESS.paint_for(run.passed, caps),
        if run.failed > 0 {
            palette::ERROR.paint_for(run.failed, caps)
        } else {
            run.failed.to_string()
        },
    );
    if results.is_empty() {
        out.push_str("\n(no results to show)");
    }
    for result in results {
        let status = if result.passed() {
            palette::SUCCESS.paint_for("PASS", caps)
        } else {
            palette::ERROR.paint_for("FAIL", caps)
        };
        let duration_cell = palette::DIM.paint_for(format!("{:>8.3}s", result.duration_secs), caps);
        out.push_str(&format!("\n{status}  {duration_cell}  {}", result.name));
        if !result.passed() && !result.message.is_empty() {
            for line in result.message.lines() {
                out.push_str(&format!("\n          {line}"));
            }
        }
    }
    out
}

#[cfg(test)]
fn render_flaky(tests: &[FlakyTest], runs: usize) -> String {
    render_flaky_for(tests, runs, TerminalCaps::PLAIN)
}

fn render_flaky_for(tests: &[FlakyTest], runs: usize, caps: TerminalCaps) -> String {
    if tests.is_empty() {
        return format!("No flaky tests in the latest {runs} runs.");
    }
    let width = tests
        .iter()
        .map(|t| t.name.chars().count())
        .max()
        .unwrap_or(0)
        .max(4);
    let mut out = format!(
        "{}  {}  {}",
        Style::keyword().paint_for(format!("{:<width$}", "TEST"), caps),
        Style::keyword().paint_for(format!("{:>8}", "ATTEMPTS"), caps),
        Style::keyword().paint_for(format!("{:>8}", "FAILURES"), caps),
    );
    for test in tests {
        let fail_cell = palette::ERROR.paint_for(format!("{:>8}", test.failures), caps);
        out.push_str(&format!(
            "\n{:<width$}  {:>8}  {fail_cell}",
            test.name, test.attempts
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use seleniumbase_rs::storage::RunInfo;

    use super::*;

    async fn two_runs() -> (ResultStore, RunId, RunId) {
        let store = ResultStore::in_memory()
            .await
            .expect("ResultStore::in_memory should succeed");
        let first = store
            .start_run(&RunInfo::new("nightly").environment("staging"))
            .await
            .expect("start run should succeed");
        let second = store
            .start_run(&RunInfo::new("hotfix"))
            .await
            .expect("start run should succeed");
        for (run, name, passed) in [
            (first, "login", true),
            (first, "checkout", false),
            (second, "login", true),
        ] {
            store
                .record(
                    run,
                    &TestResult {
                        name: name.to_owned(),
                        status: if passed {
                            seleniumbase_rs::core::report_helper::TestStatus::Passed
                        } else {
                            seleniumbase_rs::core::report_helper::TestStatus::Failed
                        },
                        duration_secs: 1.25,
                        message: if passed {
                            "ok"
                        } else {
                            "no such element\nsecond line"
                        }
                        .to_owned(),
                        failure: None,
                        log_dir: None,
                    },
                )
                .await
                .expect("record entry");
        }
        (store, first, second)
    }

    #[tokio::test]
    async fn the_run_table_lists_every_run_with_its_counts() {
        let (store, _, _) = two_runs().await;

        let table = render_runs(&store.runs(10).await.expect("runs should succeed"));

        let lines: Vec<&str> = table.lines().collect();
        assert_eq!(lines.len(), 3, "a header and two runs:\n{table}");
        assert!(lines[0].contains("LABEL") && lines[0].contains("FAILED"));
        assert!(
            lines[1].contains("hotfix") && lines[1].contains("local"),
            "{}",
            lines[1]
        );
        assert!(
            lines[2].contains("nightly") && lines[2].contains("staging"),
            "{}",
            lines[2]
        );
    }

    #[test]
    fn an_empty_database_says_so_instead_of_printing_a_bare_header() {
        assert_eq!(render_runs(&[]), "No runs recorded yet.");
        assert_eq!(
            render_flaky(&[], 20),
            "No flaky tests in the latest 20 runs."
        );
    }

    #[tokio::test]
    async fn a_run_shows_failures_with_their_message_indented() {
        let (store, first, _) = two_runs().await;
        let summary = store
            .run(first)
            .await
            .expect("run operation")
            .expect("inner value should be present");
        let results = store.results(first).await.expect("results should succeed");

        let text = render_run(&summary, &results);

        assert!(
            text.starts_with("Run 1 \"nightly\" on staging: 1 passed, 1 failed"),
            "{text}"
        );
        assert!(text.contains("PASS") && text.contains("login"));
        assert!(text.contains("FAIL") && text.contains("checkout"));
        assert!(
            text.contains("\n          no such element\n          second line"),
            "{text}"
        );
        assert!(
            !text.contains("ok"),
            "a passing test's message is not repeated"
        );
    }

    #[tokio::test]
    async fn json_output_is_machine_readable() {
        let (store, first, _) = two_runs().await;
        let summary = store
            .run(first)
            .await
            .expect("run operation")
            .expect("inner value should be present");

        let value = run_json(&summary);

        assert_eq!(value["id"], 1);
        assert_eq!(value["label"], "nightly");
        assert_eq!(value["environment"], "staging");
        assert_eq!(
            (value["passed"].clone(), value["failed"].clone()),
            (json!(1), json!(1))
        );
        assert!(
            value["started_at"]
                .as_str()
                .expect("JSON value should be a string")
                .contains('T'),
            "RFC 3339"
        );
        assert_eq!(
            results_json(&store.results(first).await.expect("results should succeed"))[1]["passed"],
            false
        );
    }

    #[tokio::test]
    async fn the_json_times_end_in_a_zero_offset_and_keep_the_milliseconds_they_have() {
        let (store, first, _) = two_runs().await;
        let summary = store
            .run(first)
            .await
            .expect("run operation")
            .expect("inner value should be present");
        let shape = regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{3})?\+00:00$")
            .expect("compile regex");

        let value = run_json(&summary);

        let started = value["started_at"]
            .as_str()
            .expect("JSON value should be a string");
        assert!(shape.is_match(started), "{started}");
        let last = value["last_result_at"]
            .as_str()
            .expect("JSON value should be a string");
        assert!(shape.is_match(last), "{last}");
    }

    #[test]
    fn a_time_is_written_the_way_chronos_to_rfc3339_wrote_it() {
        let at = |ms: i64| {
            Timestamp::from_millisecond(ms).expect("Timestamp::from_millisecond should succeed")
        };
        // 2023-11-14T22:13:20Z.
        assert_eq!(
            rfc3339_utc(at(1_700_000_000_000)),
            "2023-11-14T22:13:20+00:00"
        );
        assert_eq!(
            rfc3339_utc(at(1_700_000_000_123)),
            "2023-11-14T22:13:20.123+00:00"
        );
        assert_eq!(
            rfc3339_utc(at(1_700_000_000_100)),
            "2023-11-14T22:13:20.100+00:00"
        );
        let micros = Timestamp::from_microsecond(1_700_000_000_000_007)
            .expect("Timestamp::from_microsecond should succeed");
        assert_eq!(rfc3339_utc(micros), "2023-11-14T22:13:20.000007+00:00");
    }

    #[tokio::test]

    async fn a_start_time_is_shown_in_utc_to_the_second() {
        let (store, _, _) = two_runs().await;

        let table = render_runs(&store.runs(1).await.expect("runs should succeed"));

        let shape =
            regex::Regex::new(r"\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}").expect("compile regex");
        assert!(shape.is_match(&table), "{table}");

        let colored = render_runs_for(
            &store.runs(1).await.expect("runs should succeed"),
            TerminalCaps::ANSI16,
        );
        assert!(colored.contains("\x1b["), "{colored:?}");
        assert_eq!(seleniumbase_rs::common::color::strip_ansi(&colored), table);
    }
}
