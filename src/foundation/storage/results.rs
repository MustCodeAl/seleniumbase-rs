//! A database of test runs, for trends no single report can show.
//!
//! A [`ResultStore`] keeps every run and every result in one embedded Turso
//! file, so a team can ask which tests are flaky, how a run compares with the
//! last one, or which tests fail only against staging, without parsing a pile of
//! JSON reports. It is the Rust counterpart of Python SeleniumBase's database
//! reporting; `sbrs report` reads it from the command line.
//!
//! # Examples
//!
//! ```
//! use seleniumbase_rs::core::report_helper::{TestResult, TestStatus};
//! use seleniumbase_rs::storage::{ResultStore, RunInfo};
//!
//! # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! let store = ResultStore::open("reports/results.db").await?;
//! let run = store.start_run(&RunInfo::new("nightly").environment("staging")).await?;
//!
//! store
//!     .record(run, &TestResult {
//!         name: "login_works".into(),
//!         status: TestStatus::Passed,
//!         duration_secs: 1.8,
//!         message: "ok".into(),
//!         failure: None,
//!         log_dir: None,

//!     })
//!     .await?;
//!
//! for run in store.runs(10).await? {
//!     println!("{} {}: {} passed, {} failed", run.id, run.label, run.passed, run.failed);
//! }
//! # Ok(())
//! # }
//! ```

use std::fmt;
use std::path::Path;
use std::time::Duration;

use jiff::Timestamp;
use turso::{Connection, Database};

use super::db;
use crate::core::report_helper::{RunId, TestResult, TestStatus};
use crate::core::test_run::{RunFinish, TestRun};
use crate::error::{Result, ResultExt, SeleniumBaseError};

const KIND: &str = "results";
const SCHEMA_VERSION: i64 = 1;
const SCHEMA: &str = "
CREATE TABLE runs (
    id INTEGER PRIMARY KEY,
    label TEXT NOT NULL,
    environment TEXT NOT NULL,
    started_ms INTEGER NOT NULL
);
CREATE TABLE results (
    id INTEGER PRIMARY KEY,
    run_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    passed INTEGER NOT NULL,
    duration_secs REAL NOT NULL,
    message TEXT NOT NULL,
    recorded_ms INTEGER NOT NULL
);
CREATE INDEX results_by_run ON results (run_id);
CREATE INDEX results_by_name ON results (name);
";

/// What a run is called and where it ran.
///
/// The environment plays the part of Python SeleniumBase's `--database_env`:
/// results from `staging` and `production` share a database but stay apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunInfo {
    label: String,
    environment: String,
}

impl RunInfo {
    /// Describes a run called `label`, in the `local` environment.
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            environment: "local".to_owned(),
        }
    }

    /// Sets the environment the run targets, such as `staging`.
    #[must_use]
    pub fn environment(mut self, environment: impl Into<String>) -> Self {
        self.environment = environment.into();
        self
    }

    /// The run's label.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The environment the run targets.
    #[must_use]
    pub fn target(&self) -> &str {
        &self.environment
    }
}

/// How a run stands: who ran it and how many tests passed.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct RunSummary {
    /// The run's number.
    pub id: RunId,
    /// The label it was started with.
    pub label: String,
    /// The environment it targeted.
    pub environment: String,
    /// When it started.
    pub started_at: Timestamp,
    /// When its latest result was recorded; `None` before the first one.
    pub last_result_at: Option<Timestamp>,
    /// Results that passed.
    pub passed: u32,
    /// Results that failed.
    pub failed: u32,
}

impl RunSummary {
    /// Results recorded so far.
    #[must_use]
    pub fn total(&self) -> u32 {
        self.passed + self.failed
    }

    /// Whether the run has results and none of them failed.
    #[must_use]
    pub fn all_passed(&self) -> bool {
        self.failed == 0 && self.passed > 0
    }
}

/// A test that has both passed and failed across recent runs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FlakyTest {
    /// The test's name.
    pub name: String,
    /// How many times it ran in the runs examined.
    pub attempts: u32,
    /// How many of those attempts failed.
    pub failures: u32,
}

/// Test runs and their results, in an embedded database.
///
/// Cloning a store is cheap and every clone shares the same database.
#[derive(Debug, Clone)]
pub struct ResultStore {
    conn: Connection,
    // Keeps the database open for as long as any clone of the store lives.
    _db: Database,
}

impl ResultStore {
    /// Opens the database at `path`, creating the file and its directory if
    /// they do not exist.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Database`](crate::ErrorKind::Database) if the file cannot be opened,
    /// is not a results database, or was written by a newer release, and
    /// [`ErrorKind::Io`](crate::ErrorKind::Io) if its directory cannot be created.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::on(db::open_file(path.as_ref()).await?).await
    }

    /// A store that is discarded when the last handle to it is dropped.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Database`](crate::ErrorKind::Database) if the database cannot start.
    pub async fn in_memory() -> Result<Self> {
        Self::on(db::open_memory().await?).await
    }

    async fn on(database: Database) -> Result<Self> {
        let conn = database.connect()?;
        db::prepare(&conn, KIND, SCHEMA_VERSION, SCHEMA).await?;
        Ok(Self {
            conn,
            _db: database,
        })
    }

    /// Begins a run and returns its number.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Database`](crate::ErrorKind::Database) if the run cannot be stored.
    pub async fn start_run(&self, info: &RunInfo) -> Result<RunId> {
        self.conn
            .execute(
                "INSERT INTO runs (label, environment, started_ms) VALUES (?1, ?2, ?3)",
                (info.label.as_str(), info.environment.as_str(), now_ms()),
            )
            .await?;
        Ok(RunId::from_raw(self.conn.last_insert_rowid()))
    }

    /// Adds one test's result to `run`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Database`](crate::ErrorKind::Database) if `run` does not exist or the
    /// result cannot be stored.
    pub async fn record(&self, run: RunId, result: &TestResult) -> Result<()> {
        if self.run(run).await?.is_none() {
            return Err(SeleniumBaseError::database(format!(
                "there is no run {run}"
            )));
        }
        // A skip is stored as a pass, and the message says it was one.
        let message = if result.status == TestStatus::Skipped {
            format!("skipped: {}", result.message)
        } else {
            result.message.clone()
        };

        // A NaN or infinite duration would not survive the database.
        let duration = if result.duration_secs.is_finite() {
            result.duration_secs
        } else {
            0.0
        };
        self.conn
            .execute(
                "INSERT INTO results (run_id, name, passed, duration_secs, message, recorded_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                (
                    run.get(),
                    result.name.as_str(),
                    i64::from(result.passed()),
                    duration,
                    message.as_str(),
                    now_ms(),
                ),
            )
            .await?;
        Ok(())
    }

    /// Records how a test went: a pass if `outcome` is `Ok`, otherwise a
    /// failure whose message is the error.
    ///
    /// This is the call to put after a test body, with the time it took:
    ///
    /// ```
    /// # use seleniumbase_rs::storage::{ResultStore, RunInfo};
    /// # async fn demo(store: ResultStore) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// # let run = store.start_run(&RunInfo::new("ci")).await?;
    /// let started = std::time::Instant::now();
    /// let outcome: Result<(), seleniumbase_rs::SeleniumBaseError> = Ok(());
    /// store.record_outcome(run, "login_works", started.elapsed(), &outcome).await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// As [`record`](Self::record).
    pub async fn record_outcome<E: fmt::Display>(
        &self,
        run: RunId,
        name: &str,
        elapsed: Duration,
        outcome: &std::result::Result<(), E>,
    ) -> Result<()> {
        self.record(run, &outcome_to_result(name, elapsed, outcome))
            .await
    }

    /// The run numbered `id`, or `None` if there is no such run.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Database`](crate::ErrorKind::Database) if the query fails.
    pub async fn run(&self, id: RunId) -> Result<Option<RunSummary>> {
        let mut found = self.summaries(Some(id), 1).await?;
        Ok(found.pop())
    }

    /// The latest `limit` runs, newest first.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Database`](crate::ErrorKind::Database) if the query fails.
    pub async fn runs(&self, limit: usize) -> Result<Vec<RunSummary>> {
        self.summaries(None, limit).await
    }

    async fn summaries(&self, only: Option<RunId>, limit: usize) -> Result<Vec<RunSummary>> {
        let mut rows = self
            .conn
            .query(
                "SELECT r.id, r.label, r.environment, r.started_ms, MAX(x.recorded_ms), \
                        COALESCE(SUM(CASE WHEN x.passed = 1 THEN 1 ELSE 0 END), 0), \
                        COALESCE(SUM(CASE WHEN x.passed = 0 THEN 1 ELSE 0 END), 0) \
                 FROM runs r LEFT JOIN results x ON x.run_id = r.id \
                 WHERE (?1 = 0 OR r.id = ?1) \
                 GROUP BY r.id ORDER BY r.id DESC LIMIT ?2",
                (only.map_or(0, RunId::get), saturating_i64(limit)),
            )
            .await?;
        const COL_STARTED_AT: usize = 3;
        const COL_LAST_RESULT_AT: usize = 4;
        const COL_PASSED: usize = 5;
        const COL_FAILED: usize = 6;
        let mut runs = Vec::new();
        while let Some(row) = rows.next().await? {
            runs.push(RunSummary {
                id: RunId::from_raw(db::integer(&row, 0)?),
                label: db::text(&row, 1)?,
                environment: db::text(&row, 2)?,
                started_at: from_ms(db::integer(&row, COL_STARTED_AT)?)?,
                last_result_at: db::optional_integer(&row, COL_LAST_RESULT_AT)?
                    .map(from_ms)
                    .transpose()?,
                passed: count(&row, COL_PASSED)?,
                failed: count(&row, COL_FAILED)?,
            });
        }
        Ok(runs)
    }

    /// Every result recorded in `run`, in the order they were recorded.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Database`](crate::ErrorKind::Database) if the query fails.
    pub async fn results(&self, run: RunId) -> Result<Vec<TestResult>> {
        const COL_MESSAGE: usize = 3;
        let mut rows = self
            .conn
            .query(
                "SELECT name, passed, duration_secs, message FROM results \
                 WHERE run_id = ?1 ORDER BY id",
                [run.get()],
            )
            .await?;
        let mut results = Vec::new();
        while let Some(row) = rows.next().await? {
            let message = db::text(&row, COL_MESSAGE)?;
            results.push(TestResult {
                name: db::text(&row, 0)?,
                status: stored_status(db::integer(&row, 1)? != 0, &message),
                duration_secs: db::real(&row, 2)?,
                message,
                // Stored rows omit structured failure diagnostics and keep only the message.
                failure: None,
                log_dir: None,
            });
        }
        Ok(results)
    }

    /// Tests that both passed and failed within the latest `runs` runs, the
    /// most often failing first.
    ///
    /// A test that always fails is broken, not flaky, and is left out.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Database`](crate::ErrorKind::Database) if the query fails.
    pub async fn flaky_tests(&self, runs: usize) -> Result<Vec<FlakyTest>> {
        let mut rows = self
            .conn
            .query(
                "SELECT name, COUNT(*), SUM(CASE WHEN passed = 0 THEN 1 ELSE 0 END) \
                 FROM results \
                 WHERE run_id IN (SELECT id FROM runs ORDER BY id DESC LIMIT ?1) \
                 GROUP BY name \
                 HAVING SUM(passed) > 0 AND SUM(passed) < COUNT(*) \
                 ORDER BY 3 DESC, name",
                [saturating_i64(runs)],
            )
            .await?;
        let mut flaky = Vec::new();
        while let Some(row) = rows.next().await? {
            flaky.push(FlakyTest {
                name: db::text(&row, 0)?,
                attempts: count(&row, 1)?,
                failures: count(&row, 2)?,
            });
        }
        Ok(flaky)
    }
}

/// Turns how a test went into the result to store.
fn outcome_to_result<E: fmt::Display>(
    name: &str,
    elapsed: Duration,
    outcome: &std::result::Result<(), E>,
) -> TestResult {
    TestResult {
        name: name.to_owned(),
        status: if outcome.is_ok() {
            TestStatus::Passed
        } else {
            TestStatus::Failed
        },
        duration_secs: elapsed.as_secs_f64(),
        message: match outcome {
            Ok(()) => "ok".to_owned(),
            Err(error) => error.to_string(),
        },
        failure: None,
        log_dir: None,
    }
}

/// The status of a stored result. The database keeps a pass or a failure, and
/// a skip as a pass whose message starts with `skipped: `.
fn stored_status(passed: bool, message: &str) -> TestStatus {
    if !passed {
        TestStatus::Failed
    } else if message.starts_with("skipped: ") {
        TestStatus::Skipped
    } else {
        TestStatus::Passed
    }
}

fn now_ms() -> i64 {
    Timestamp::now().as_millisecond()
}

fn from_ms(ms: i64) -> Result<Timestamp> {
    Timestamp::from_millisecond(ms).map_err(|error| {
        SeleniumBaseError::database(format!("{ms} is not a valid time")).with_source(error)
    })
}

fn saturating_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn count(row: &turso::Row, idx: usize) -> Result<u32> {
    u32::try_from(db::integer(row, idx)?)
        .ok()
        .ok_or_else(|| SeleniumBaseError::database(format!("column {idx} is not a valid count")))
}

impl TestRun {
    /// Records the results of the run in the results database (`ResultStore`)
    /// as one run, when `with_db_reporting` is on, and returns its number. Tests
    /// that have not finished are left out; a test that never reported is stored
    /// as failed, a skip as a pass whose message starts with `skipped: `.
    ///
    /// Call it once per run, after [`finalize`](Self::finalize), from one
    /// process: the database is never written by several processes at once.
    ///
    /// # Errors
    ///
    /// Returns an error if the run's files cannot be read or the database cannot
    /// be written.
    pub async fn record_to_database(&self) -> Result<Option<RunId>> {
        if !self.settings().with_db_reporting {
            return Ok(None);
        }
        let run = self.clone();
        let snapshot = tokio::task::spawn_blocking(move || run.snapshot())
            .await
            .sb_context("test run snapshot task failed")??;
        let path = self.root().join(self.settings().db_path());
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let store = ResultStore::open(&path).await?;
        let mut info = RunInfo::new(snapshot.title.clone());
        if let Some(environment) = &self.settings().database_env {
            info = info.environment(environment.clone());
        }
        let run = store.start_run(&info).await?;
        for result in &snapshot.results {
            if result.status != TestStatus::Untested {
                store.record(run, result).await?;
            }
        }
        Ok(Some(run))
    }

    /// Finishes the run: [`finalize`](Self::finalize), then, when
    /// `with_db_reporting` is on, the import of its results into the results
    /// database. The database is written here and nowhere else, so call this
    /// from the one process that ends the run (`sbrs test`, `sbrs report
    /// finish`).
    ///
    /// A database that cannot be written is a warning in the outcome, as a
    /// report that cannot be written is.
    ///
    /// # Errors
    ///
    /// As [`finalize`](Self::finalize).
    pub async fn finish(&self) -> Result<RunFinish> {
        let mut outcome = self.finalize_async().await?;
        let database_run = match self.record_to_database().await {
            Ok(run) => run,
            Err(error) => {
                outcome.warnings.push(format!("results database: {error}"));
                None
            }
        };
        Ok(RunFinish::from_parts(outcome, database_run))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    fn result(name: &str, passed: bool) -> TestResult {
        TestResult {
            name: name.to_owned(),
            status: if passed {
                TestStatus::Passed
            } else {
                TestStatus::Failed
            },
            duration_secs: 0.5,
            message: if passed { "ok" } else { "boom" }.to_owned(),
            failure: None,
            log_dir: None,
        }
    }

    #[test]
    fn a_run_number_parses_only_when_it_is_positive() {
        assert_eq!(
            "12".parse::<RunId>().expect("parse value").to_string(),
            "12"
        );
        assert_eq!(
            " 7 ".parse::<RunId>().expect("parse value").to_string(),
            "7"
        );
        for bad in ["0", "-3", "abc", "", "1.5"] {
            assert!(bad.parse::<RunId>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_stored_time_is_read_back_to_the_millisecond() {
        let time = from_ms(1_700_000_000_123).expect("from ms should succeed");
        assert_eq!(time.to_string(), "2023-11-14T22:13:20.123Z");
        assert_eq!(time.as_millisecond(), 1_700_000_000_123);
        assert!(now_ms() > 1_700_000_000_000);
    }

    #[test]
    fn a_time_no_calendar_holds_is_a_database_error() {
        let error = from_ms(i64::MAX).expect_err("from ms should fail");
        assert!(matches!(error.kind(), ErrorKind::Database(_)), "{error:?}");
        assert!(error.to_string().contains("is not a valid time"), "{error}");
    }

    #[test]

    fn an_outcome_becomes_a_pass_or_a_failure_with_the_error_as_message() {
        let ok: std::result::Result<(), String> = Ok(());
        let passed = outcome_to_result("a", Duration::from_millis(1500), &ok);
        assert!(passed.passed());
        assert_eq!(passed.message, "ok");
        assert!((passed.duration_secs - 1.5).abs() < 1e-9);

        let bad: std::result::Result<(), String> = Err("no such element".into());
        let failed = outcome_to_result("a", Duration::ZERO, &bad);
        assert!(!failed.passed());
        assert_eq!(failed.message, "no such element");
    }

    #[tokio::test]
    async fn results_come_back_as_they_were_recorded() {
        let store = ResultStore::in_memory()
            .await
            .expect("ResultStore::in_memory should succeed");
        let run = store
            .start_run(&RunInfo::new("ci"))
            .await
            .expect("start run should succeed");
        store
            .record(run, &result("first", true))
            .await
            .expect("record entry");
        store
            .record(run, &result("second", false))
            .await
            .expect("record entry");

        let back = store.results(run).await.expect("results should succeed");

        assert_eq!(
            back.iter()
                .map(|r| (r.name.as_str(), r.passed()))
                .collect::<Vec<_>>(),
            [("first", true), ("second", false)]
        );
        assert_eq!(back[1].message, "boom");
        assert!((back[0].duration_secs - 0.5).abs() < 1e-9);
    }

    #[tokio::test]
    async fn a_run_summary_counts_passes_and_failures() {
        let store = ResultStore::in_memory()
            .await
            .expect("ResultStore::in_memory should succeed");
        let run = store
            .start_run(&RunInfo::new("nightly").environment("staging"))
            .await
            .expect("start run should succeed");
        assert_eq!(
            store
                .run(run)
                .await
                .expect("run operation")
                .expect("inner value should be present")
                .total(),
            0
        );
        for (name, passed) in [("a", true), ("b", true), ("c", false)] {
            store
                .record(run, &result(name, passed))
                .await
                .expect("record entry");
        }

        let summary = store
            .run(run)
            .await
            .expect("run operation")
            .expect("inner value should be present");

        assert_eq!((summary.passed, summary.failed), (2, 1));
        assert_eq!(summary.total(), 3);
        assert!(!summary.all_passed());
        assert_eq!(summary.label, "nightly");
        assert_eq!(summary.environment, "staging");
        assert!(
            summary
                .last_result_at
                .expect("last result at should succeed")
                >= summary.started_at
        );
    }

    #[tokio::test]
    async fn an_empty_run_has_no_last_result_and_is_not_green() {
        let store = ResultStore::in_memory()
            .await
            .expect("ResultStore::in_memory should succeed");
        let run = store
            .start_run(&RunInfo::new("empty"))
            .await
            .expect("start run should succeed");

        let summary = store
            .run(run)
            .await
            .expect("run operation")
            .expect("inner value should be present");

        assert_eq!(summary.last_result_at, None);
        assert!(!summary.all_passed(), "nothing ran, so nothing passed");
    }

    #[tokio::test]
    async fn runs_are_listed_newest_first_and_limited() {
        let store = ResultStore::in_memory()
            .await
            .expect("ResultStore::in_memory should succeed");
        let mut ids = Vec::new();
        for label in ["one", "two", "three"] {
            ids.push(
                store
                    .start_run(&RunInfo::new(label))
                    .await
                    .expect("start run should succeed"),
            );
        }

        let latest = store.runs(2).await.expect("runs should succeed");

        assert_eq!(
            latest.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(),
            ["three", "two"]
        );
        assert_eq!(latest[0].id, ids[2]);
        assert_eq!(store.runs(0).await.expect("runs should succeed").len(), 0);
        assert_eq!(
            store
                .runs(usize::MAX)
                .await
                .expect("runs should succeed")
                .len(),
            3
        );
    }

    #[tokio::test]
    async fn results_stay_with_their_own_run() {
        let store = ResultStore::in_memory()
            .await
            .expect("ResultStore::in_memory should succeed");
        let run_a = store
            .start_run(&RunInfo::new("a"))
            .await
            .expect("start run should succeed");
        let run_b = store
            .start_run(&RunInfo::new("b"))
            .await
            .expect("start run should succeed");
        store
            .record(run_a, &result("only_in_a", true))
            .await
            .expect("record entry");
        store
            .record(run_b, &result("only_in_b", false))
            .await
            .expect("record entry");

        assert_eq!(
            store.results(run_a).await.expect("results should succeed")[0].name,
            "only_in_a"
        );
        assert_eq!(
            store.results(run_b).await.expect("results should succeed")[0].name,
            "only_in_b"
        );
        assert_eq!(
            store
                .run(run_a)
                .await
                .expect("run operation")
                .expect("inner value should be present")
                .failed,
            0
        );
        assert_eq!(
            store
                .run(run_b)
                .await
                .expect("run operation")
                .expect("inner value should be present")
                .passed,
            0
        );
    }

    #[tokio::test]
    async fn recording_into_a_run_that_does_not_exist_is_refused() {
        let store = ResultStore::in_memory()
            .await
            .expect("ResultStore::in_memory should succeed");

        let error = store
            .record("99".parse().expect("parse value"), &result("orphan", true))
            .await
            .expect_err("record should fail");

        assert!(matches!(error.kind(), ErrorKind::Database(_)), "{error}");
        assert!(error.to_string().contains("no run 99"), "{error}");
    }

    #[tokio::test]
    async fn only_tests_that_both_pass_and_fail_are_flaky() {
        let store = ResultStore::in_memory()
            .await
            .expect("ResultStore::in_memory should succeed");
        // `flaky` fails once in three, `broken` always fails, `steady` always
        // passes, `flaky_more` fails twice in three.
        let plan = [
            [
                ("flaky", true),
                ("broken", false),
                ("steady", true),
                ("flaky_more", true),
            ],
            [
                ("flaky", false),
                ("broken", false),
                ("steady", true),
                ("flaky_more", false),
            ],
            [
                ("flaky", true),
                ("broken", false),
                ("steady", true),
                ("flaky_more", false),
            ],
        ];
        for results in plan {
            let run = store
                .start_run(&RunInfo::new("r"))
                .await
                .expect("start run should succeed");
            for (name, passed) in results {
                store
                    .record(run, &result(name, passed))
                    .await
                    .expect("record entry");
            }
        }

        let flaky = store
            .flaky_tests(10)
            .await
            .expect("flaky tests should succeed");

        assert_eq!(
            flaky
                .iter()
                .map(|t| (t.name.as_str(), t.attempts, t.failures))
                .collect::<Vec<_>>(),
            [("flaky_more", 3, 2), ("flaky", 3, 1)],
            "most failures first; the always-failing and always-passing tests are not flaky"
        );
    }

    #[tokio::test]
    async fn flakiness_only_looks_at_the_latest_runs() {
        let store = ResultStore::in_memory()
            .await
            .expect("ResultStore::in_memory should succeed");
        // The failure is in the oldest run; the two newest runs both pass.
        for passed in [false, true, true] {
            let run = store
                .start_run(&RunInfo::new("r"))
                .await
                .expect("start run should succeed");
            store
                .record(run, &result("t", passed))
                .await
                .expect("record entry");
        }

        assert_eq!(
            store
                .flaky_tests(3)
                .await
                .expect("flaky tests should succeed")
                .len(),
            1
        );
        assert!(
            store
                .flaky_tests(2)
                .await
                .expect("flaky tests should succeed")
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_skipped_test_is_stored_as_a_pass_that_says_it_was_skipped() {
        let store = ResultStore::in_memory()
            .await
            .expect("ResultStore::in_memory should succeed");
        let run = store
            .start_run(&RunInfo::new("skips"))
            .await
            .expect("start run should succeed");
        let skipped = TestResult::new("later", TestStatus::Skipped, 0.0, "no browser");
        store.record(run, &skipped).await.expect("record entry");

        let back = store.results(run).await.expect("results should succeed");

        assert_eq!(back[0].message, "skipped: no browser");
        assert_eq!(back[0].status, TestStatus::Skipped);
        assert!(back[0].passed());
        assert_eq!(
            store
                .run(run)
                .await
                .expect("run operation")
                .expect("inner value should be present")
                .passed,
            1
        );
    }

    #[tokio::test]
    async fn a_message_with_quotes_and_unicode_survives() {
        let store = ResultStore::in_memory()
            .await
            .expect("ResultStore::in_memory should succeed");
        let run = store
            .start_run(&RunInfo::new("it's \"quoted\" ✓"))
            .await
            .expect("start run should succeed");
        let tricky = TestResult {
            name: "naïve; DROP TABLE results;--".to_owned(),
            status: TestStatus::Failed,
            duration_secs: 0.0,
            message: "expected 'a' but got \"b\"\nsecond line ✗".to_owned(),
            failure: None,
            log_dir: None,
        };
        store.record(run, &tricky).await.expect("record entry");

        let back = store.results(run).await.expect("results should succeed");

        assert_eq!(back[0].name, tricky.name);
        assert_eq!(back[0].message, tricky.message);
        assert_eq!(
            store
                .run(run)
                .await
                .expect("run operation")
                .expect("inner value should be present")
                .label,
            "it's \"quoted\" ✓"
        );
    }

    #[tokio::test]
    async fn a_duration_that_is_not_a_number_is_stored_as_zero() {
        let store = ResultStore::in_memory()
            .await
            .expect("ResultStore::in_memory should succeed");
        let run = store
            .start_run(&RunInfo::new("r"))
            .await
            .expect("start run should succeed");
        for duration_secs in [f64::NAN, f64::INFINITY] {
            let mut bad = result("t", true);
            bad.duration_secs = duration_secs;
            store.record(run, &bad).await.expect("record entry");
        }

        let back = store.results(run).await.expect("results should succeed");

        assert!(back.iter().all(|r| r.duration_secs == 0.0));
    }

    #[tokio::test]
    async fn a_database_on_disk_keeps_its_runs_across_reopening() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = dir.path().join("nested").join("results.db");
        let run = {
            let store = ResultStore::open(&path)
                .await
                .expect("open file or resource");
            let run = store
                .start_run(&RunInfo::new("kept"))
                .await
                .expect("start run should succeed");
            store
                .record(run, &result("t", true))
                .await
                .expect("record entry");
            run
        };

        let reopened = ResultStore::open(&path)
            .await
            .expect("open file or resource");

        assert_eq!(
            reopened
                .run(run)
                .await
                .expect("run operation")
                .expect("inner value should be present")
                .label,
            "kept"
        );
        assert_eq!(
            reopened
                .results(run)
                .await
                .expect("results should succeed")
                .len(),
            1
        );
        let next = reopened
            .start_run(&RunInfo::new("later"))
            .await
            .expect("start run should succeed");
        assert!(next > run, "run numbers keep counting up");
    }

    #[tokio::test]
    async fn clones_share_one_database() {
        let store = ResultStore::in_memory()
            .await
            .expect("ResultStore::in_memory should succeed");
        let clone = store.clone();
        let run = store
            .start_run(&RunInfo::new("shared"))
            .await
            .expect("start run should succeed");

        clone
            .record(run, &result("t", true))
            .await
            .expect("record entry");

        assert_eq!(
            store
                .results(run)
                .await
                .expect("results should succeed")
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn a_file_that_is_not_a_results_database_is_refused() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = dir.path().join("other.db");
        {
            let db = db::open_file(&path)
                .await
                .expect("db::open_file should succeed");
            let conn = db.connect().expect("connect to endpoint");
            db::prepare(&conn, "something-else", 1, "CREATE TABLE t (x INTEGER)")
                .await
                .expect("db::prepare should succeed");
        }

        let error = ResultStore::open(&path)
            .await
            .expect_err("ResultStore::open should fail");

        assert!(
            error
                .to_string()
                .contains("something-else database, not a results"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn a_database_from_a_newer_release_is_refused_not_misread() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = dir.path().join("future.db");
        {
            let db = db::open_file(&path)
                .await
                .expect("db::open_file should succeed");
            let conn = db.connect().expect("connect to endpoint");
            db::prepare(&conn, KIND, SCHEMA_VERSION + 1, SCHEMA)
                .await
                .expect("db::prepare should succeed");
        }

        let error = ResultStore::open(&path)
            .await
            .expect_err("ResultStore::open should fail");

        assert!(error.to_string().contains("upgrade"), "{error}");
    }
}
