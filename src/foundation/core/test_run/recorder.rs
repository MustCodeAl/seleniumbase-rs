use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::thread::ThreadId;
#[cfg(feature = "testing")]
use std::time::Duration;

use super::run::TestRun;
use super::types::{EventRef, RunReopen, now_string};
use crate::artifacts::{self, LATEST_LOGS_DIR};
use crate::core::deadline::Stopwatch;
use crate::core::log_helper::{
    FailureInfoRef, PAGE_SOURCE_FILE, SCREENSHOT_FILE, TestId, log_page_source, log_screenshot,
    render_failure_info_now, render_skipped_info_now, write_basic_info_text,
    write_skip_reason_text,
};
use crate::core::report_helper::{FailureDetails, FinishedTest, TestResult, TestStatus};
use crate::error::Result;
use crate::error::ResultExt;
use crate::error::SeleniumBaseError;

/// What one test writes to its [`TestRun`]: its evidence, and its result.
///
/// Make one with [`TestRun::start`]. Call [`on_failure`](Self::on_failure) or
/// [`on_success`](Self::on_success) while the browser is still open, then
/// [`finish`](Self::finish). [`abandon`](Self::abandon) records the test as
/// unreported when it never reached an outcome. Dropping the recorder only
/// logs that the result was not written.
pub struct TestRecorder {
    run: TestRun,
    test: TestId,
    stopwatch: Stopwatch,
    finished: bool,
    log_dir: PathBuf,
    thread: ThreadId,
    failure: Option<FailureDetails>,
    browser: Option<String>,
    driver: Option<String>,
}

impl fmt::Debug for TestRecorder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestRecorder")
            .field("test", &self.test.display)
            .field("log_dir", &self.log_dir)
            .field("finished", &self.finished)
            .finish_non_exhaustive()
    }
}

impl TestRun {
    /// Records that `test` started and returns the recorder to finish it with.
    ///
    /// # Errors
    ///
    /// Returns an error if the run's files cannot be written.
    pub fn start(&self, test: TestId) -> Result<TestRecorder> {
        let at = now_string();
        self.record(&EventRef::Start {
            id: &test.id,
            display: &test.display,
            suite: &test.suite,
            pid: std::process::id(),
            at: &at,
        })?;
        for sink in self.sinks() {
            sink.started(&test);
        }
        let log_dir = self.logs_dir().join(&test.id);
        let thread = artifacts::activate_test_logs(&log_dir);
        Ok(TestRecorder::new(self.clone(), test, log_dir, thread))
    }
}

/// Whether the test's log directory exists on disk when building a [`TestResult`].
#[derive(Clone, Copy, Eq, PartialEq)]
enum LogDirPresence {
    Present,
    Missing,
}

/// How a test ended, borrowed from whoever ran it.
#[derive(Clone, Copy)]
enum Ended<'a> {
    Passed,
    Skipped(&'a str),
    Failed(&'a SeleniumBaseError),
}

impl TestRecorder {
    pub(super) fn new(run: TestRun, test: TestId, log_dir: PathBuf, thread: ThreadId) -> Self {
        Self {
            run,
            test,
            stopwatch: Stopwatch::start(),
            finished: false,
            log_dir,
            thread,
            failure: None,
            browser: None,
            driver: None,
        }
    }
    /// Which test this records.
    #[must_use]
    pub fn test_id(&self) -> &TestId {
        &self.test
    }

    /// The folder with this test's logs, `<root>/latest_logs/<id>`. It is made
    /// by the first file written to it.
    #[must_use]
    pub fn log_dir(&self) -> &Path {
        &self.log_dir
    }

    /// `latest_logs/<id>/<file>`, relative to the run's root.
    fn relative(&self, file: &str) -> String {
        format!("{LATEST_LOGS_DIR}/{}/{file}", self.test.id)
    }

    pub(crate) fn no_screenshot(&self) -> bool {
        self.run.settings().no_screenshot
    }

    pub(crate) fn wants_success_screenshot(&self) -> bool {
        let settings = self.run.settings();
        settings.save_screenshot && !settings.no_screenshot
    }

    async fn write_log_file<T, E, F>(&self, label: &'static str, write: F) -> bool
    where
        T: Send + 'static,
        E: std::fmt::Display + Send + 'static,
        F: FnOnce(&Path) -> std::result::Result<T, E> + Send + 'static,
    {
        let log_dir = self.log_dir.clone();
        match tokio::task::spawn_blocking(move || write(&log_dir)).await {
            Ok(Ok(_)) => true,
            Ok(Err(error)) => {
                tracing::warn!(%error, "{label} was not written");
                false
            }
            Err(error) => {
                tracing::warn!(%error, "{label} write task failed");
                false
            }
        }
    }

    pub(crate) async fn write_screenshot_async(&self, png: Vec<u8>) -> Option<String> {
        self.write_log_file("the screenshot", move |log_dir| {
            log_screenshot(log_dir, &png)
        })
        .await
        .then(|| self.relative(SCREENSHOT_FILE))
    }

    pub(crate) async fn write_page_source_async(
        &self,
        url: Option<String>,
        source: String,
    ) -> Option<String> {
        self.write_log_file("the page source", move |log_dir| {
            log_page_source(log_dir, url.as_deref(), &source)
        })
        .await
        .then(|| self.relative(PAGE_SOURCE_FILE))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "records all failure telemetry fields in one snapshot"
    )]
    pub(crate) async fn record_failure(
        &mut self,
        error: &SeleniumBaseError,
        url: Option<String>,
        title: Option<String>,
        browser: Option<String>,
        driver: Option<String>,
        screenshot: Option<String>,
        page_source: Option<String>,
    ) {
        self.browser = browser;
        self.driver = driver;
        let mut details = FailureDetails::from_error(error);
        details.url.clone_from(&url);
        details.title = title;
        details.screenshot = screenshot;
        details.page_source = page_source;
        self.write_info_async(error, &details).await;
        if self.run.settings().list_fail_page
            && let Some(url) = &url
        {
            self.run.write_console(&format!("\n=> Fail Page: {url}\n"));
        }
        self.failure = Some(details);
    }

    #[cfg(feature = "testing")]
    pub(crate) fn set_elapsed(&mut self, duration: Duration) {
        self.stopwatch = Stopwatch::fixed(duration);
    }

    #[cfg(feature = "testing")]
    pub(crate) async fn finish_passed_async(self) -> Result<()> {
        self.finish_with_async(Ended::Passed).await
    }

    #[cfg(feature = "testing")]
    pub(crate) async fn finish_skipped_async(self, reason: &str) -> Result<()> {
        self.finish_with_async(Ended::Skipped(reason)).await
    }

    #[cfg(feature = "testing")]
    pub(crate) async fn finish_failed_async(self, error: &SeleniumBaseError) -> Result<()> {
        self.finish_with_async(Ended::Failed(error)).await
    }
    /// Records the facts of a failure whose evidence the caller took itself:
    /// the screenshot and the page source are linked when they are already in
    /// the test's folder, and nothing is written or printed.
    pub fn note_failure(
        &mut self,
        error: &SeleniumBaseError,
        url: Option<String>,
        title: Option<String>,
    ) {
        let mut details = FailureDetails::from_error(error);
        details.url = url;
        details.title = title;
        let linked = |file: &str| {
            self.log_dir
                .join(file)
                .is_file()
                .then(|| self.relative(file))
        };
        details.screenshot = linked(SCREENSHOT_FILE);
        details.page_source = linked(PAGE_SOURCE_FILE);
        self.failure = Some(details);
    }

    fn render_failure_text(&self, error: &SeleniumBaseError, details: &FailureDetails) -> String {
        let exception = error.to_string();
        let info = FailureInfoRef {
            test_id: &self.test.display,
            last_page: details.url.as_deref(),
            duration: self.stopwatch.elapsed(),
            browser: self.browser.as_deref(),
            driver: self.driver.as_deref(),
            traceback: details.detail.as_deref(),
            exception: &exception,
        };
        render_failure_info_now(&info)
    }

    /// Writes `basic_test_info.txt` for a failure.
    fn write_info(&self, error: &SeleniumBaseError, details: &FailureDetails) {
        let text = self.render_failure_text(error, details);
        if let Err(error) = write_basic_info_text(&self.log_dir, &text) {
            tracing::warn!(%error, "basic_test_info.txt was not written");
        }
    }

    async fn write_info_async(&self, error: &SeleniumBaseError, details: &FailureDetails) {
        let text = self.render_failure_text(error, details);
        self.write_log_file("basic_test_info.txt", move |log_dir| {
            write_basic_info_text(log_dir, &text)
        })
        .await;
    }

    /// Records how the test ended and rewrites the outputs of the run.
    ///
    /// # Errors
    ///
    /// Returns an error if the run's files cannot be written. That never
    /// changes the test's own result: log it and go on.
    pub fn finish(self, outcome: &Result<()>) -> Result<()> {
        match outcome {
            Ok(()) => self.finish_with(&Ended::Passed),
            Err(error) => self.finish_with(&Ended::Failed(error)),
        }
    }

    /// Records a test that asked to skip with `reason`, writing `skip_reason.txt`.
    ///
    /// # Errors
    ///
    /// Returns an error if the run's files cannot be written.
    pub fn skip(self, reason: &str) -> Result<()> {
        self.finish_with(&Ended::Skipped(reason))
    }

    /// Like [`finish`](Self::finish), for an outcome that is only borrowed.
    fn finish_with(mut self, ended: &Ended<'_>) -> Result<()> {
        let (result, error) = match *ended {
            Ended::Passed => (self.result(TestStatus::Passed, "ok".to_owned(), None), None),
            Ended::Skipped(reason) => {
                self.write_skip(reason);
                (
                    self.result(TestStatus::Skipped, reason.to_owned(), None),
                    None,
                )
            }
            Ended::Failed(error) => {
                let details = self.failure.take().unwrap_or_else(|| {
                    // The caller took no evidence: the facts still belong in the folder.
                    let details = FailureDetails::from_error(error);
                    self.write_info(error, &details);
                    details
                });
                (
                    self.result(TestStatus::Failed, error.to_string(), Some(details)),
                    Some(error),
                )
            }
        };
        self.record(&result, error)
    }

    /// Async equivalent of [`finish`](Self::finish) for plugin hooks so report
    /// writes run on Tokio's blocking pool instead of stalling a runtime worker.
    pub(crate) async fn finish_async(self, outcome: &Result<()>) -> Result<()> {
        match outcome {
            Ok(()) => self.finish_with_async(Ended::Passed).await,
            Err(error) => self.finish_with_async(Ended::Failed(error)).await,
        }
    }

    /// Like [`finish_with`](Self::finish_with), offloading filesystem I/O onto
    /// Tokio's blocking pool for async finalizers.
    async fn finish_with_async(mut self, ended: Ended<'_>) -> Result<()> {
        let log_dir = self.log_dir_presence_async().await;
        let (result, error) = match ended {
            Ended::Passed => (
                self.result_with_log_dir(TestStatus::Passed, "ok".to_owned(), None, log_dir),
                None,
            ),
            Ended::Skipped(reason) => {
                self.write_skip_async(reason).await;
                (
                    self.result_with_log_dir(TestStatus::Skipped, reason.to_owned(), None, log_dir),
                    None,
                )
            }
            Ended::Failed(error) => {
                let details = if let Some(details) = self.failure.take() {
                    details
                } else {
                    let details = FailureDetails::from_error(error);
                    self.write_info_async(error, &details).await;
                    details
                };
                (
                    self.result_with_log_dir(
                        TestStatus::Failed,
                        error.to_string(),
                        Some(details),
                        log_dir,
                    ),
                    Some(error),
                )
            }
        };
        self.record_async(result, error).await
    }

    fn render_skip_text(&self, reason: &str) -> String {
        let info = FailureInfoRef {
            test_id: &self.test.display,
            last_page: None,
            duration: self.stopwatch.elapsed(),
            browser: None,
            driver: None,
            traceback: None,
            exception: reason,
        };
        render_skipped_info_now(&info, reason)
    }

    fn write_skip(&self, reason: &str) {
        let text = self.render_skip_text(reason);
        if let Err(error) = write_skip_reason_text(&self.log_dir, &text) {
            tracing::warn!(%error, "skip_reason.txt was not written");
        }
    }

    async fn write_skip_async(&self, reason: &str) {
        let text = self.render_skip_text(reason);
        self.write_log_file("skip_reason.txt", move |log_dir| {
            write_skip_reason_text(log_dir, &text)
        })
        .await;
    }

    async fn log_dir_presence_async(&self) -> LogDirPresence {
        match tokio::fs::metadata(&self.log_dir).await {
            Ok(meta) if meta.is_dir() => LogDirPresence::Present,
            Ok(_) => LogDirPresence::Missing,
            Err(error) if error.kind() == io::ErrorKind::NotFound => LogDirPresence::Missing,
            Err(error) => {
                tracing::debug!(%error, dir = %self.log_dir.display(), "could not inspect test log folder");
                LogDirPresence::Missing
            }
        }
    }

    fn result(
        &self,
        status: TestStatus,
        message: String,
        failure: Option<FailureDetails>,
    ) -> TestResult {
        let presence = if self.log_dir.is_dir() {
            LogDirPresence::Present
        } else {
            LogDirPresence::Missing
        };
        self.result_with_log_dir(status, message, failure, presence)
    }

    fn result_with_log_dir(
        &self,
        status: TestStatus,
        message: String,
        failure: Option<FailureDetails>,
        log_dir: LogDirPresence,
    ) -> TestResult {
        TestResult {
            name: self.test.display.clone(),
            status,
            duration_secs: self.stopwatch.elapsed().as_secs_f64(),
            message,
            failure,
            log_dir: (log_dir == LogDirPresence::Present)
                .then(|| format!("{LATEST_LOGS_DIR}/{}", self.test.id)),
        }
    }

    fn serialize_end_event(&self, result: &TestResult) -> Result<String> {
        let at = now_string();
        self.run.serialize_event(&EventRef::End {
            id: &self.test.id,
            result,
            browser: self.browser.as_deref(),
            driver: self.driver.as_deref(),
            at: &at,
        })
    }

    /// Appends the end event and tells the sinks.
    fn record(&mut self, result: &TestResult, error: Option<&SeleniumBaseError>) -> Result<()> {
        self.finished = true;
        artifacts::deactivate_test_logs(self.thread, &self.log_dir);
        let recorded = self
            .serialize_end_event(result)
            .and_then(|line| self.run.record_serialized(&line, RunReopen::Keep));
        let finished = FinishedTest {
            test: &self.test,
            result,
            error,
            browser: self.browser.as_deref(),
            driver: self.driver.as_deref(),
            log_dir: &self.log_dir,
        };
        for sink in self.run.sinks() {
            sink.finished(&finished);
        }
        recorded
    }

    async fn record_async(
        &mut self,
        result: TestResult,
        error: Option<&SeleniumBaseError>,
    ) -> Result<()> {
        self.finished = true;
        artifacts::deactivate_test_logs(self.thread, &self.log_dir);
        let recorded = match self.serialize_end_event(&result) {
            Ok(line) => {
                let run = self.run.clone();
                tokio::task::spawn_blocking(move || run.record_serialized(&line, RunReopen::Keep))
                    .await
                    .sb_context("test run record task failed")?
            }
            Err(err) => Err(err),
        };
        let finished = FinishedTest {
            test: &self.test,
            result: &result,
            error,
            browser: self.browser.as_deref(),
            driver: self.driver.as_deref(),
            log_dir: &self.log_dir,
        };
        for sink in self.run.sinks() {
            sink.finished(&finished);
        }
        recorded
    }
}

impl TestRecorder {
    /// Records the test as unreported, without writing `basic_test_info.txt`.
    ///
    /// Call this when a recorder is replaced, or dropped on purpose, and the
    /// test never reached [`finish`](Self::finish). Dropping a recorder only
    /// logs that the result was not written.
    ///
    /// # Errors
    ///
    /// Returns an error if the run's files cannot be written. That never
    /// changes the test's own result: log it and go on.
    pub fn abandon(mut self) -> Result<()> {
        let result = self.result(
            TestStatus::Unreported,
            "the test did not finish".to_owned(),
            None,
        );
        self.record(&result, None)
    }
}

impl Drop for TestRecorder {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        // A destructor must not write the reports. `finish` and `abandon` do.
        tracing::warn!(
            test = %self.test.display,
            panicked = std::thread::panicking(),
            "the test result was not written"
        );
    }
}
