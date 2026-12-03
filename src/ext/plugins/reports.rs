//! Plugins that record how each test went.

use std::path::{Path, PathBuf};

use std::time::Duration;

use async_trait::async_trait;

use crate::core::dashboard::{PageOptions, write_html_report_async};
use crate::core::log_helper::TestId;
use crate::core::test_run::{TestRecorder, TestRun};

use super::observer::{PageEvidence, TestPlugin, write_evidence};
use crate::core::report_helper::{
    FailureDetails, RunSnapshot, TestResult, TestStatus, write_json_report_async,
};
use crate::error::{Result, ResultExt, SeleniumBaseError};

/// How long a failing page may take to give its URL, title, screenshot or
/// source; a report must not hang on a page that has.
const PAGE_WAIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy)]
enum Format {
    Json,
    Html,
}

/// Writes a JSON or HTML report of every test it has seen.
///
/// The file is rewritten after each test, so it is complete and valid even if
/// the run is interrupted later. Results are kept in memory for the life of the
/// plugin, so use one plugin per run.
///
/// A failed test is reported with its [`FailureDetails`]: the kind of error,
/// the hint, and the page's URL and title when it failed. With
/// [`evidence`](Self::evidence) the plugin also saves a screenshot
/// and the page source next to the report and links them from it.
#[derive(Debug, Clone)]
pub struct ReportPlugin {
    path: PathBuf,
    format: Format,
    results: Vec<TestResult>,
    evidence: bool,
    /// What `test_failed` learned, for `test_finished` to report.
    pending: Option<(String, FailureDetails)>,
}

impl ReportPlugin {
    /// A JSON report at `path`.
    #[must_use]
    pub fn json(path: impl Into<PathBuf>) -> Self {
        Self::new(path.into(), Format::Json)
    }

    /// An HTML report at `path`.
    #[must_use]
    pub fn html(path: impl Into<PathBuf>) -> Self {
        Self::new(path.into(), Format::Html)
    }

    fn new(path: PathBuf, format: Format) -> Self {
        Self {
            path,
            format,
            results: Vec::new(),
            evidence: false,
            pending: None,
        }
    }

    /// Also saves a screenshot and the page source of each failing test in
    /// the report's folder, and links them from the report.
    #[must_use]
    pub fn evidence(mut self) -> Self {
        self.evidence = true;
        self
    }

    /// The folder the report is written to, where evidence goes too.
    fn folder(&self) -> &Path {
        self.path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
    }

    /// Saves one piece of evidence in the report's folder and returns its
    /// name there, or `None` if the page could not give it in time.
    async fn save(&self, test: &str, extension: &str, bytes: Option<Vec<u8>>) -> Option<String> {
        let bytes = bytes?;
        match write_evidence(self.folder(), test, extension, &bytes).await {
            Ok(path) => path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned()),
            Err(error) => {
                tracing::warn!(%error, test, extension, "the plugin evidence was not written");
                None
            }
        }
    }

    /// The results seen so far as a finished run whose folder is the report's.
    fn snapshot(&self) -> RunSnapshot {
        let mut run =
            RunSnapshot::from_results("SeleniumBase Rust Test Report", self.results.clone());
        run.root = self.folder().to_path_buf();
        run
    }

    /// How the report page is rendered: links to evidence are made from the
    /// report's own folder.
    fn page(&self) -> PageOptions {
        PageOptions {
            page_dir: self.folder().to_path_buf(),
            ..PageOptions::default()
        }
    }

    /// The results seen so far, in the order the tests finished.
    #[must_use]
    pub fn results(&self) -> &[TestResult] {
        &self.results
    }
}

#[async_trait]
impl TestPlugin for ReportPlugin {
    async fn test_failed(
        &mut self,
        test: &str,
        error: &SeleniumBaseError,
        page: &dyn PageEvidence,
    ) -> Result<()> {
        let mut details = FailureDetails::from_error(error);
        details.url = within(page.current_url()).await;
        details.title = within(page.page_title()).await;
        if self.evidence {
            let png = within(page.screenshot_png()).await;
            details.screenshot = self.save(test, "png", png).await;
            let source = within(page.page_source()).await.map(String::into_bytes);
            details.page_source = self.save(test, "html", source).await;
        }
        self.pending = Some((test.to_owned(), details));
        Ok(())
    }

    async fn test_finished(
        &mut self,
        test: &str,
        elapsed: Duration,
        outcome: &Result<()>,
    ) -> Result<()> {
        let mut result = to_result(test, elapsed, outcome);
        if let Err(error) = outcome {
            result.failure = Some(match self.pending.take() {
                Some((failed, details)) if failed == test => details,
                _ => FailureDetails::from_error(error),
            });
        }
        self.results.push(result);
        if let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            tokio::fs::create_dir_all(parent).await?;
        }
        match self.format {
            Format::Json => write_json_report_async(&self.path, &self.results).await,
            Format::Html => {
                write_html_report_async(&self.path, &self.snapshot(), &self.page()).await
            }
        }
        .map_err(SeleniumBaseError::from)
    }
}

fn to_result(test: &str, elapsed: Duration, outcome: &Result<()>) -> TestResult {
    TestResult {
        name: test.to_owned(),
        status: status_of(outcome),
        duration_secs: elapsed.as_secs_f64(),
        message: match outcome {
            Ok(()) => "ok".to_owned(),
            Err(error) => error.to_string(),
        },
        failure: None,
        log_dir: None,
    }
}

/// How `outcome` ended.
fn status_of(outcome: &Result<()>) -> TestStatus {
    match outcome {
        Ok(()) => TestStatus::Passed,
        Err(_) => TestStatus::Failed,
    }
}

/// Records every test in the shared [`TestRun`]: the dashboard, the HTML
/// report and the JUnit XML that are turned on (`SB_DASHBOARD`, `SB_HTML`,
/// `SB_JUNIT_XML`), and `latest_logs/<test>/` with the evidence of a failure.
///
/// Unlike [`ReportPlugin`], which keeps the results of one plugin, this one
/// shares a run with the other processes of the same `cargo test`; see
/// [`core::test_run`](crate::core::test_run).
#[derive(Debug)]
pub struct RunReporterPlugin {
    run: TestRun,
    recorder: Option<TestRecorder>,
}

impl RunReporterPlugin {
    /// A plugin that records into the run of this process
    /// ([`TestRun::current`]).
    ///
    /// # Errors
    ///
    /// Returns the error that made the run: the settings could not be read or
    /// the run folder could not be used.
    pub fn try_new() -> Result<Self> {
        Ok(Self::with_run(TestRun::current()?))
    }

    /// A plugin that records into `run`.
    #[must_use]
    pub fn with_run(run: TestRun) -> Self {
        Self {
            run,
            recorder: None,
        }
    }
}

#[async_trait]
impl TestPlugin for RunReporterPlugin {
    async fn test_started(&mut self, test: &str) -> Result<()> {
        if let Some(previous) = self.recorder.take() {
            match tokio::task::spawn_blocking(move || previous.abandon()).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    tracing::warn!(%error, "the previous test's result could not be written");
                }
                Err(error) => {
                    tracing::warn!(%error, "the previous test abandon task failed");
                }
            }
        }
        let run = self.run.clone();
        let id = TestId::named(test);
        let recorder = tokio::task::spawn_blocking(move || run.start(id))
            .await
            .sb_context("test run start task failed")??;
        self.recorder = Some(recorder);
        Ok(())
    }

    async fn test_failed(
        &mut self,
        _test: &str,
        error: &SeleniumBaseError,
        page: &dyn PageEvidence,
    ) -> Result<()> {
        if let Some(recorder) = self.recorder.as_mut() {
            recorder.on_failure(error, page).await;
        }
        Ok(())
    }

    async fn test_finished(
        &mut self,
        _test: &str,
        _elapsed: Duration,
        outcome: &Result<()>,
    ) -> Result<()> {
        match self.recorder.take() {
            Some(recorder) => recorder.finish_async(outcome).await,
            None => Ok(()),
        }
    }
}

/// What `ask` gives within [`PAGE_WAIT`], or `None`.
async fn within<T>(ask: impl std::future::Future<Output = Result<T>>) -> Option<T> {
    tokio::time::timeout(PAGE_WAIT, ask).await.ok()?.ok()
}

/// What a label call gives within [`PAGE_WAIT`], or `None`.
async fn within_label(ask: impl std::future::Future<Output = Option<String>>) -> Option<String> {
    tokio::time::timeout(PAGE_WAIT, ask).await.ok().flatten()
}

impl TestRecorder {
    /// Takes the evidence of a failed test from `page`, while its browser is
    /// still open: `basic_test_info.txt`, `screenshot.png` (unless
    /// `no_screenshot`) and `page_source.html` in the test's folder. Each item
    /// is given at most five seconds, and one that fails is left out. With
    /// `list_fail_page` it prints `=> Fail Page: <url>`.
    pub async fn on_failure(&mut self, error: &SeleniumBaseError, page: &dyn PageEvidence) {
        let url = within(page.current_url()).await;
        let title = within(page.page_title()).await;
        let browser = within_label(page.browser_label()).await;
        let driver = within_label(page.driver_label()).await;
        let screenshot = if !self.no_screenshot()
            && let Some(png) = within(page.screenshot_png()).await
        {
            self.write_screenshot_async(png).await
        } else {
            None
        };
        let page_source = if let Some(source) = within(page.page_source()).await {
            self.write_page_source_async(url.clone(), source).await
        } else {
            None
        };
        self.record_failure(error, url, title, browser, driver, screenshot, page_source)
            .await;
    }

    /// Takes the screenshot of a passing test when `save_screenshot` is on and
    /// `no_screenshot` is not.
    pub async fn on_success(&mut self, page: &dyn PageEvidence) {
        if !self.wants_success_screenshot() {
            return;
        }
        if let Some(png) = within(page.screenshot_png()).await {
            let _: Option<String> = self.write_screenshot_async(png).await;
        }
    }
}

/// Records every test in a [`ResultStore`](crate::storage::ResultStore), for
/// trends across runs and `sbrs report`.
#[cfg(feature = "turso")]
#[derive(Debug, Clone)]
pub struct ResultStorePlugin {
    store: crate::storage::ResultStore,
    run: crate::storage::RunId,
}

#[cfg(feature = "turso")]
impl ResultStorePlugin {
    /// Records into `run`, which must have been started in `store`.
    #[must_use]
    pub fn new(store: crate::storage::ResultStore, run: crate::storage::RunId) -> Self {
        Self { store, run }
    }
}

#[cfg(feature = "turso")]
#[async_trait]
impl TestPlugin for ResultStorePlugin {
    async fn test_finished(
        &mut self,
        test: &str,
        elapsed: Duration,
        outcome: &Result<()>,
    ) -> Result<()> {
        self.store
            .record_outcome(self.run, test, elapsed, outcome)
            .await
    }
}
