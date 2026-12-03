use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::thread::ThreadId;
#[cfg(feature = "testing")]
use std::time::Duration;
use std::time::Instant;

use super::run::TestRun;
use super::types::{Event, now_string};
use crate::artifacts::{self, LATEST_LOGS_DIR};
use crate::core::log_helper::{
    FailureInfo, PAGE_SOURCE_FILE, SCREENSHOT_FILE, TestId, log_page_source, log_screenshot,
    log_skipped_test_data, log_test_failure_data,
};
use crate::core::report_helper::{FailureDetails, FinishedTest, TestResult, TestStatus};
use crate::error::Result;
use crate::error::ResultExt;
use crate::error::SeleniumBaseError;

// ---------------------------------------------------------------------------
// The recorder
// ---------------------------------------------------------------------------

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
    started: Instant,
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
        self.record(Event::Start {
            id: test.id.clone(),
            display: test.display.clone(),
            suite: test.suite.clone(),
            pid: std::process::id(),
            at: now_string(),
        })?;
        for sink in self.sinks() {
            sink.started(&test);
        }
        let log_dir = self.logs_dir().join(&test.id);
        let thread = artifacts::activate_test_logs(&log_dir);
        Ok(TestRecorder::new(self.clone(), test, log_dir, thread))
    }
}

/// How a test ended, borrowed from whoever ran it.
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
            started: Instant::now(),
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

    pub(crate) async fn write_screenshot_async(&self, png: Vec<u8>) -> Option<String> {
        let log_dir = self.log_dir.clone();
        match tokio::task::spawn_blocking(move || log_screenshot(&log_dir, &png)).await {
            Ok(Ok(_)) => Some(self.relative(SCREENSHOT_FILE)),
            Ok(Err(error)) => {
                tracing::warn!(%error, "the screenshot was not written");
                None
            }
            Err(error) => {
                tracing::warn!(%error, "the screenshot task failed");
                None
            }
        }
    }

    pub(crate) async fn write_page_source_async(
        &self,
        url: Option<String>,
        source: String,
    ) -> Option<String> {
        let log_dir = self.log_dir.clone();
        match tokio::task::spawn_blocking(move || {
            log_page_source(&log_dir, url.as_deref(), &source)
        })
        .await
        {
            Ok(Ok(_)) => Some(self.relative(PAGE_SOURCE_FILE)),
            Ok(Err(error)) => {
                tracing::warn!(%error, "the page source was not written");
                None
            }
            Err(error) => {
                tracing::warn!(%error, "the page source task failed");
                None
            }
        }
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
        self.started = Instant::now()
            .checked_sub(duration)
            .unwrap_or_else(Instant::now);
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

    fn failure_info(&self, error: &SeleniumBaseError, details: &FailureDetails) -> FailureInfo {
        FailureInfo {
            test_id: self.test.display.clone(),
            last_page: details.url.clone(),
            duration: self.started.elapsed(),
            browser: self.browser.clone(),
            driver: self.driver.clone(),
            traceback: details.detail.clone(),
            exception: error.to_string(),
        }
    }

    /// Writes `basic_test_info.txt` for a failure.
    fn write_info(&self, error: &SeleniumBaseError, details: &FailureDetails) {
        let info = self.failure_info(error, details);
        if let Err(error) = log_test_failure_data(&self.log_dir, &info) {
            tracing::warn!(%error, "basic_test_info.txt was not written");
        }
    }

    async fn write_info_async(&self, error: &SeleniumBaseError, details: &FailureDetails) {
        let log_dir = self.log_dir.clone();
        let info = self.failure_info(error, details);
        match tokio::task::spawn_blocking(move || log_test_failure_data(&log_dir, &info)).await {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => tracing::warn!(%error, "basic_test_info.txt was not written"),
            Err(error) => tracing::warn!(%error, "basic_test_info.txt write task failed"),
        }
    }

    /// Records how the test ended and rewrites the outputs of the run.
    ///
    /// # Errors
    ///
    /// Returns an error if the run's files cannot be written. That never
    /// changes the test's own result: log it and go on.
    pub fn finish(self, outcome: &Result<()>) -> Result<()> {
        match outcome {
            Ok(()) => self.finish_with(Ended::Passed),
            Err(error) => self.finish_with(Ended::Failed(error)),
        }
    }

    /// Records a test that asked to skip with `reason`, writing `skip_reason.txt`.
    ///
    /// # Errors
    ///
    /// Returns an error if the run's files cannot be written.
    pub fn skip(self, reason: &str) -> Result<()> {
        self.finish_with(Ended::Skipped(reason))
    }

    /// Like [`finish`](Self::finish), for an outcome that is only borrowed.
    fn finish_with(mut self, ended: Ended<'_>) -> Result<()> {
        let (result, error) = match ended {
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
        self.record(result, error)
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
        let log_dir_exists = self.log_dir_exists_async().await;
        let (result, error) = match ended {
            Ended::Passed => (
                self.result_with_log_dir(TestStatus::Passed, "ok".to_owned(), None, log_dir_exists),
                None,
            ),
            Ended::Skipped(reason) => {
                self.write_skip_async(reason).await;
                (
                    self.result_with_log_dir(
                        TestStatus::Skipped,
                        reason.to_owned(),
                        None,
                        log_dir_exists,
                    ),
                    None,
                )
            }
            Ended::Failed(error) => {
                let details = match self.failure.take() {
                    Some(details) => details,
                    None => {
                        let details = FailureDetails::from_error(error);
                        self.write_info_async(error, &details).await;
                        details
                    }
                };
                (
                    self.result_with_log_dir(
                        TestStatus::Failed,
                        error.to_string(),
                        Some(details),
                        log_dir_exists,
                    ),
                    Some(error),
                )
            }
        };
        self.record_async(result, error).await
    }

    fn skip_info(&self, reason: &str) -> FailureInfo {
        FailureInfo {
            test_id: self.test.display.clone(),
            duration: self.started.elapsed(),
            exception: reason.to_owned(),
            ..FailureInfo::default()
        }
    }

    fn write_skip(&self, reason: &str) {
        let info = self.skip_info(reason);
        if let Err(error) = log_skipped_test_data(&self.log_dir, &info, reason) {
            tracing::warn!(%error, "skip_reason.txt was not written");
        }
    }

    async fn write_skip_async(&self, reason: &str) {
        let log_dir = self.log_dir.clone();
        let info = self.skip_info(reason);
        let reason = reason.to_owned();
        match tokio::task::spawn_blocking(move || log_skipped_test_data(&log_dir, &info, &reason))
            .await
        {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => tracing::warn!(%error, "skip_reason.txt was not written"),
            Err(error) => tracing::warn!(%error, "skip_reason.txt write task failed"),
        }
    }

    async fn log_dir_exists_async(&self) -> bool {
        match tokio::fs::metadata(&self.log_dir).await {
            Ok(meta) => meta.is_dir(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => {
                tracing::debug!(%error, dir = %self.log_dir.display(), "could not inspect test log folder");
                false
            }
        }
    }

    fn result(
        &self,
        status: TestStatus,
        message: String,
        failure: Option<FailureDetails>,
    ) -> TestResult {
        self.result_with_log_dir(status, message, failure, self.log_dir.is_dir())
    }

    fn result_with_log_dir(
        &self,
        status: TestStatus,
        message: String,
        failure: Option<FailureDetails>,
        log_dir_exists: bool,
    ) -> TestResult {
        TestResult {
            name: self.test.display.clone(),
            status,
            duration_secs: self.started.elapsed().as_secs_f64(),
            message,
            failure,
            log_dir: log_dir_exists.then(|| format!("{LATEST_LOGS_DIR}/{}", self.test.id)),
        }
    }

    /// Appends the end event and tells the sinks.
    fn record(&mut self, result: TestResult, error: Option<&SeleniumBaseError>) -> Result<()> {
        self.finished = true;
        artifacts::deactivate_test_logs(self.thread, &self.log_dir);
        let recorded = self.run.record(Event::End {
            id: self.test.id.clone(),
            result: Box::new(result.clone()),
            browser: self.browser.clone(),
            driver: self.driver.clone(),
            at: now_string(),
        });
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

    async fn record_async(
        &mut self,
        result: TestResult,
        error: Option<&SeleniumBaseError>,
    ) -> Result<()> {
        self.finished = true;
        artifacts::deactivate_test_logs(self.thread, &self.log_dir);
        let run = self.run.clone();
        let event = Event::End {
            id: self.test.id.clone(),
            result: Box::new(result.clone()),
            browser: self.browser.clone(),
            driver: self.driver.clone(),
            at: now_string(),
        };
        let recorded = tokio::task::spawn_blocking(move || run.record(event))
            .await
            .sb_context("test run record task failed")?;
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
        self.record(result, None)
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
