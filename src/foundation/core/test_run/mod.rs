//! A test run shared by processes, and the recorder each test writes to it.
//!
//! `cargo test` starts one process per test binary, and `cargo nextest` one per
//! test, and the standard test harness has no hook for the start or the end of
//! a session. So a run is a folder of files that every process appends to,
//! under a file lock:
//!
//! ```text
//! <root>/.sbrs_run/run.json       the run: its key, title, settings and warnings
//! <root>/.sbrs_run/results.jsonl  one `start` or `end` line per test event
//! <root>/.sbrs_run/lock           the lock every read-modify-write takes
//! ```
//!
//! The root is `SB_REPORT_ROOT`, or the current folder. Which processes belong
//! to one run is decided by a [`RunKey`]: `SB_RUN_ID` (what `sbrs test` sets),
//! the id of a nextest run, or the process that started the test binary (the
//! `cargo test` process, on Unix). A process with the key of the run joins it; a
//! process with another key starts a new run, which clears `latest_logs` (or
//! archives it, with `--archive-logs`) like Python's session start does.
//!
//! # How a test uses it
//!
//! ```no_run
//! use seleniumbase_rs::core::log_helper::TestId;
//! use seleniumbase_rs::core::test_run::TestRun;
//!
//! # async fn demo(outcome: seleniumbase_rs::Result<()>) -> seleniumbase_rs::Result<()> {
//! let run = TestRun::current()?;
//! let recorder = run.start(TestId::current())?;
//! // ... the test runs; on a failure, `recorder.on_failure(&error, &page).await` ...
//! recorder.finish(&outcome)?;
//! # Ok(())
//! # }
//! ```
//!
//! Every [`finish`](TestRecorder::finish) rewrites the outputs that are turned on
//! (the dashboard, the HTML report, the `JUnit` XML), so they are complete after
//! each test. [`TestRun::finalize`] ends the run: tests that started and never
//! finished become unreported, the logs are archived when asked, and the
//! outputs are written a last time. It can be called again.
//!
//! A test that panics or whose process is killed leaves a `start` line and no
//! `end` line until something records it. Dropping a recorder only logs that
//! the result was not written. Call [`finish`](TestRecorder::finish) with the
//! outcome, or [`abandon`](TestRecorder::abandon) when the test never reached one.

mod recorder;
mod run;
#[cfg(test)]
mod tests;
mod types;

pub use recorder::TestRecorder;
pub use run::TestRun;
pub use types::{
    Console, DASHBOARD_FILE, DEFAULT_TITLE, FinalizeOutcome, FinishedTest, RUN_DIR, ReportSettings,
    RunFinish, RunKey, RunSink,
};
