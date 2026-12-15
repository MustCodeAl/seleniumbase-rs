//! `sbrs report history`: reading a results database from the command line.

use std::path::PathBuf;

use jiff::Timestamp;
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

    if flaky {
        let tests = store.flaky_tests(limit).await?;
        if json {
            crate::output::write_json_stdout(&flaky_json(&tests))?;
        } else {
            println!("{}", render_flaky(&tests, limit));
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
            println!("{}", render_run(&summary, &results));
        }
    } else {
        let runs = store.runs(limit).await?;
        if json {
            crate::output::write_json_stdout(&Value::Array(runs.iter().map(run_json).collect()))?;
        } else {
            println!("{}", render_runs(&runs));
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

fn render_runs(runs: &[RunSummary]) -> String {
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
        "{:>5}  {:<label_width$}  {:<env_width$}  {:<19}  {:>6}  {:>6}",
        "RUN", "LABEL", "ENV", "STARTED (UTC)", "PASSED", "FAILED"
    );
    for run in runs {
        out.push_str(&format!(
            "\n{:>5}  {:<label_width$}  {:<env_width$}  {:<19}  {:>6}  {:>6}",
            run.id,
            run.label,
            run.environment,
            run.started_at.strftime("%Y-%m-%d %H:%M:%S"),
            run.passed,
            run.failed,
        ));
    }
    out
}

fn render_run(run: &RunSummary, results: &[TestResult]) -> String {
    let mut out = format!(
        "Run {} \"{}\" on {}: {} passed, {} failed",
        run.id, run.label, run.environment, run.passed, run.failed
    );
    if results.is_empty() {
        out.push_str("\n(no results to show)");
    }
    for result in results {
        let status = if result.passed() { "PASS" } else { "FAIL" };
        out.push_str(&format!(
            "\n{status}  {:>8.3}s  {}",
            result.duration_secs, result.name
        ));
        if !result.passed() && !result.message.is_empty() {
            for line in result.message.lines() {
                out.push_str(&format!("\n          {line}"));
            }
        }
    }
    out
}

fn render_flaky(tests: &[FlakyTest], runs: usize) -> String {
    if tests.is_empty() {
        return format!("No flaky tests in the latest {runs} runs.");
    }
    let width = tests
        .iter()
        .map(|t| t.name.chars().count())
        .max()
        .unwrap_or(0)
        .max(4);
    let mut out = format!("{:<width$}  {:>8}  {:>8}", "TEST", "ATTEMPTS", "FAILURES");
    for test in tests {
        out.push_str(&format!(
            "\n{:<width$}  {:>8}  {:>8}",
            test.name, test.attempts, test.failures
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use seleniumbase_rs::storage::RunInfo;

    use super::*;

    async fn two_runs() -> (ResultStore, RunId, RunId) {
        let store = ResultStore::in_memory().await.unwrap();
        let first = store
            .start_run(&RunInfo::new("nightly").environment("staging"))
            .await
            .unwrap();
        let second = store.start_run(&RunInfo::new("hotfix")).await.unwrap();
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
                .unwrap();
        }
        (store, first, second)
    }

    #[tokio::test]
    async fn the_run_table_lists_every_run_with_its_counts() {
        let (store, _, _) = two_runs().await;

        let table = render_runs(&store.runs(10).await.unwrap());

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
        let summary = store.run(first).await.unwrap().unwrap();
        let results = store.results(first).await.unwrap();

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
        let summary = store.run(first).await.unwrap().unwrap();

        let value = run_json(&summary);

        assert_eq!(value["id"], 1);
        assert_eq!(value["label"], "nightly");
        assert_eq!(value["environment"], "staging");
        assert_eq!(
            (value["passed"].clone(), value["failed"].clone()),
            (json!(1), json!(1))
        );
        assert!(
            value["started_at"].as_str().unwrap().contains('T'),
            "RFC 3339"
        );
        assert_eq!(
            results_json(&store.results(first).await.unwrap())[1]["passed"],
            false
        );
    }

    #[tokio::test]
    async fn the_json_times_end_in_a_zero_offset_and_keep_the_milliseconds_they_have() {
        let (store, first, _) = two_runs().await;
        let summary = store.run(first).await.unwrap().unwrap();
        let shape =
            regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{3})?\+00:00$").unwrap();

        let value = run_json(&summary);

        let started = value["started_at"].as_str().unwrap();
        assert!(shape.is_match(started), "{started}");
        let last = value["last_result_at"].as_str().unwrap();
        assert!(shape.is_match(last), "{last}");
    }

    #[test]
    fn a_time_is_written_the_way_chronos_to_rfc3339_wrote_it() {
        let at = |ms: i64| Timestamp::from_millisecond(ms).unwrap();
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
        let micros = Timestamp::from_microsecond(1_700_000_000_000_007).unwrap();
        assert_eq!(rfc3339_utc(micros), "2023-11-14T22:13:20.000007+00:00");
    }

    #[tokio::test]

    async fn a_start_time_is_shown_in_utc_to_the_second() {
        let (store, _, _) = two_runs().await;

        let table = render_runs(&store.runs(1).await.unwrap());

        let shape = regex::Regex::new(r"\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}").unwrap();
        assert!(shape.is_match(&table), "{table}");
    }
}
