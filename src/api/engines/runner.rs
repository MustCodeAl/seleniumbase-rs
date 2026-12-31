//! Rust-native browser test lifecycle helpers.
//!
//! `run_browser_test` (feature `webdriver`) drives a WebDriver `BaseCase` and [`run_cdp_test`] a
//! Pure CDP [`Page`]. Both take an async closure and share one lifecycle (see
//! `drive`): the test runs, a failure is handed to whoever wants evidence, the
//! browser is closed whatever happened, and a panic in the test is re-raised
//! only after that.

use std::any::Any;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::path::{Path, PathBuf};
use std::time::Instant;

use futures_util::FutureExt;

use crate::config::settings::Settings;
use crate::core::log_helper::TestId;
use crate::core::test_run::ReportSettings;
use crate::sb_cdp::{Browser, LaunchOptions, Page};
#[cfg(feature = "webdriver")]
use crate::{BaseCase, BrowserConfig};
use crate::{Result, SeleniumBaseError};

#[derive(Clone, Copy)]
pub(crate) enum PanicHook {
    Install,
    #[cfg(test)]
    KeepExisting,
}

/// Loads active database reporting settings from the process configuration
/// on the blocking pool when `with_db_reporting` is turned on.
async fn active_db_report_async() -> Option<(ReportSettings, PathBuf)> {
    match tokio::task::spawn_blocking(active_db_report).await {
        Ok(found) => found,
        Err(error) => {
            tracing::warn!(%error, "skipping automatic DB reporting: settings task failed");
            None
        }
    }
}

/// Loads active database reporting settings from the process configuration
/// when `with_db_reporting` is turned on.
fn active_db_report() -> Option<(ReportSettings, PathBuf)> {
    let settings = match Settings::load() {
        Ok(settings) => settings,
        Err(error) => {
            tracing::debug!(%error, "skipping automatic DB reporting: settings could not be loaded");
            return None;
        }
    };
    let report = ReportSettings::from_settings(&settings);
    report
        .with_db_reporting
        .then(|| (report, crate::artifacts::logs_root()))
}

#[cfg(feature = "turso")]
struct DbRecorder {
    store: crate::storage::ResultStore,
    run: crate::storage::RunId,
}

#[cfg(feature = "turso")]
impl DbRecorder {
    async fn open(report: &ReportSettings, root: &Path) -> Option<Self> {
        if !report.with_db_reporting {
            return None;
        }
        match report.open_result_store_in(root).await {
            Ok(Some((store, run))) => Some(Self { store, run }),
            Ok(None) => None,
            Err(error) => {
                tracing::warn!(
                    %error,
                    root = %root.display(),
                    "with_db_reporting is on, but the results database could not be opened; running test without DB recording"
                );
                None
            }
        }
    }

    async fn record_finished(
        &self,
        name: &str,
        elapsed: std::time::Duration,
        outcome: &Result<()>,
    ) {
        if let Err(error) = self
            .store
            .record_outcome(self.run, name, elapsed, outcome)
            .await
        {
            tracing::warn!(
                %error,
                test = name,
                "failed to record test outcome in results database"
            );
        }
    }
}

#[cfg(not(feature = "turso"))]
struct DbRecorder;

#[cfg(not(feature = "turso"))]
impl DbRecorder {
    fn open(report: &ReportSettings, _root: &Path) -> std::future::Ready<Option<Self>> {
        if report.with_db_reporting {
            static WARNED: std::sync::Once = std::sync::Once::new();
            WARNED.call_once(|| {
                tracing::warn!(
                    "with_db_reporting is on, but seleniumbase-rs was built without the \"turso\" \
                     feature; add features = [\"turso\"] to its dependency"
                );
            });
        }
        std::future::ready(None)
    }

    #[expect(
        clippy::unused_self,
        reason = "matches async DbRecorder::record_finished method signature when turso is enabled"
    )]
    fn record_finished(
        &self,
        _name: &str,
        _elapsed: std::time::Duration,
        _outcome: &Result<()>,
    ) -> std::future::Ready<()> {
        std::future::ready(())
    }
}

async fn finish_with_db_recorder(
    recorder: Option<DbRecorder>,
    name: &str,
    started: Instant,
    ended: Ended,
) -> Result<()> {
    if let Some(recorder) = recorder.as_ref() {
        recorder
            .record_finished(name, started.elapsed(), ended.outcome())
            .await;
    }
    ended.finish()
}

/// Runs a browser test and always attempts to close its browser session.
///
/// The test is an async closure, `async |sb| { .. }`, or an `async fn` that
/// takes `&mut BaseCase`. This helper is useful for generated and handwritten
/// `#[tokio::test]` tests because `Drop` cannot await WebDriver cleanup.
///
/// ```no_run
/// use seleniumbase_rs::{run_browser_test, BrowserConfig, Result};
///
/// # async fn demo() -> Result<()> {
/// run_browser_test(BrowserConfig::default(), async |sb| {
///     sb.open("https://example.com").await?;
///     sb.assert_title("Example Domain").await
/// })
/// .await
/// # }
/// ```
///
/// The browser is closed when the test panics too, and the panic is then
/// raised again, so a failed `assert!` still fails the test.
///
/// A test that ends with [`BaseCase::skip_test`] counts as passed: libtest has
/// no way to report a skip, so the reason is logged and the test returns `Ok`.
///
/// The run settings of the configuration ([`run_settings`](crate::BrowserConfigBuilder::run_settings))
/// are the case's from the start, as they are for [`BaseCase::new`].
///
/// When `with_db_reporting` is enabled in the loaded settings or environment
/// (`SB_WITH_DB_REPORTING`, `SB_DATABASE_ENV`, `SB_REPORT_DB`) and the `turso`
/// feature is active, a `ResultStorePlugin`
/// is attached automatically to record the outcome.
///
/// # Errors
///
/// Returns the test's error, the browser's launch or cleanup error, or both
/// combined into [`ErrorKind::TestLifecycle`](crate::ErrorKind::TestLifecycle).
#[cfg(feature = "webdriver")]
pub async fn run_browser_test<F>(config: BrowserConfig, test: F) -> Result<()>
where
    F: AsyncFnOnce(&mut BaseCase) -> Result<()>,
{
    if let Some((report, root)) = active_db_report_async().await {
        let name = TestId::current().display;
        return run_browser_test_with_report(&name, config, &report, root, test).await;
    }
    crate::common::color::install_panic_hook();
    let mut sb = Box::pin(BaseCase::new(config)).await?;
    drive(&mut sb, test, no_evidence, close_browser)
        .await
        .finish()
}

/// Like [`run_browser_test`], attaching a `ResultStorePlugin`
/// from explicit `report` settings under `root` when `report.with_db_reporting`
/// is enabled (without reading the process environment).
///
/// # Errors
///
/// As [`run_browser_test`].
#[cfg(feature = "webdriver")]
pub async fn run_browser_test_with_report<F>(
    name: &str,
    config: BrowserConfig,
    report: &ReportSettings,
    root: impl AsRef<Path>,
    test: F,
) -> Result<()>
where
    F: AsyncFnOnce(&mut BaseCase) -> Result<()>,
{
    run_browser_test_with_report_inner(name, config, report, root.as_ref(), test).await
}

#[cfg(feature = "webdriver")]
async fn run_browser_test_with_report_inner<F>(
    name: &str,
    config: BrowserConfig,
    report: &ReportSettings,
    root: &Path,
    test: F,
) -> Result<()>
where
    F: AsyncFnOnce(&mut BaseCase) -> Result<()>,
{
    crate::common::color::install_panic_hook();
    let recorder = DbRecorder::open(report, root).await;
    let started = Instant::now();
    let mut sb = match Box::pin(BaseCase::new(config)).await {
        Ok(sb) => sb,
        Err(error) => {
            if let Some(recorder) = recorder.as_ref() {
                let outcome = Err(error);
                recorder
                    .record_finished(name, started.elapsed(), &outcome)
                    .await;
                return outcome;
            }
            return Err(error);
        }
    };
    let ended = drive(&mut sb, test, no_evidence, close_browser).await;
    finish_with_db_recorder(recorder, name, started, ended).await
}

/// Launches a Pure CDP browser, runs `test` on its first tab and always closes
/// the browser, the way `run_browser_test` does for WebDriver.
///
/// ```no_run
/// use seleniumbase_rs::api::runner::run_cdp_test;
/// use seleniumbase_rs::sb_cdp::LaunchOptions;
/// use seleniumbase_rs::Result;
///
/// # async fn demo() -> Result<()> {
/// run_cdp_test(LaunchOptions::default(), async |page| {
///     page.goto("https://example.com").await?;
///     page.locator("h1").click().await
/// })
/// .await
/// # }
/// ```
///
/// When `with_db_reporting` is enabled in the loaded settings or environment
/// (`SB_WITH_DB_REPORTING`, `SB_DATABASE_ENV`, `SB_REPORT_DB`) and the `turso`
/// feature is active, a `ResultStorePlugin`
/// is attached automatically to record the outcome.
///
/// # Errors
///
/// Returns the test's error, the browser's launch or close error, or both
/// combined into [`ErrorKind::TestLifecycle`](crate::ErrorKind::TestLifecycle).
pub async fn run_cdp_test<F>(options: LaunchOptions, test: F) -> Result<()>
where
    F: AsyncFnOnce(&Page) -> Result<()>,
{
    if let Some((report, root)) = active_db_report_async().await {
        let name = TestId::current().display;
        return run_cdp_test_with_report(&name, options, &report, root, test).await;
    }
    let browser = Browser::launch(options).await?;
    run_cdp_test_on(browser, PanicHook::Install, test).await
}

/// Like [`run_cdp_test`], attaching a `ResultStorePlugin`
/// from explicit `report` settings under `root` when `report.with_db_reporting`
/// is enabled (without reading the process environment).
///
/// # Errors
///
/// As [`run_cdp_test`].
pub async fn run_cdp_test_with_report<F>(
    name: &str,
    options: LaunchOptions,
    report: &ReportSettings,
    root: impl AsRef<Path>,
    test: F,
) -> Result<()>
where
    F: AsyncFnOnce(&Page) -> Result<()>,
{
    run_cdp_test_with_report_inner(name, options, report, root.as_ref(), test).await
}

async fn run_cdp_test_with_report_inner<F>(
    name: &str,
    options: LaunchOptions,
    report: &ReportSettings,
    root: &Path,
    test: F,
) -> Result<()>
where
    F: AsyncFnOnce(&Page) -> Result<()>,
{
    let recorder = DbRecorder::open(report, root).await;
    let started = Instant::now();
    let browser = match Browser::launch(options).await {
        Ok(browser) => browser,
        Err(error) => {
            if let Some(recorder) = recorder.as_ref() {
                let outcome = Err(error);
                recorder
                    .record_finished(name, started.elapsed(), &outcome)
                    .await;
                return outcome;
            }
            return Err(error);
        }
    };
    run_cdp_test_on_with_recorder(name, browser, recorder, started, PanicHook::Install, test).await
}

/// [`run_cdp_test_with_report`] on a browser that is already running (or mocked).
#[cfg(all(test, feature = "turso"))]
pub(crate) async fn run_cdp_test_on_with_report<F>(
    name: &str,
    browser: Browser,
    report: &ReportSettings,
    root: &Path,
    panic_hook: PanicHook,
    test: F,
) -> Result<()>
where
    F: AsyncFnOnce(&Page) -> Result<()>,
{
    let recorder = DbRecorder::open(report, root).await;
    let started = Instant::now();
    run_cdp_test_on_with_recorder(name, browser, recorder, started, panic_hook, test).await
}

async fn run_cdp_test_on_with_recorder<F>(
    name: &str,
    browser: Browser,
    recorder: Option<DbRecorder>,
    started: Instant,
    panic_hook: PanicHook,
    test: F,
) -> Result<()>
where
    F: AsyncFnOnce(&Page) -> Result<()>,
{
    if matches!(panic_hook, PanicHook::Install) {
        crate::common::color::install_panic_hook();
    }
    let mut case = match CdpCase::open(browser).await {
        Ok(case) => case,
        Err(error) => {
            if let Some(recorder) = recorder.as_ref() {
                let outcome = Err(error);
                recorder
                    .record_finished(name, started.elapsed(), &outcome)
                    .await;
                return outcome;
            }
            return Err(error);
        }
    };
    let ended = drive(
        &mut case,
        async |case: &mut CdpCase| test(&case.page).await,
        no_evidence,
        CdpCase::close_browser,
    )
    .await;
    finish_with_db_recorder(recorder, name, started, ended).await
}

/// [`run_cdp_test`] on a browser that is already running (or mocked).
pub(crate) async fn run_cdp_test_on<F>(
    browser: Browser,
    panic_hook: PanicHook,
    test: F,
) -> Result<()>
where
    F: AsyncFnOnce(&Page) -> Result<()>,
{
    if matches!(panic_hook, PanicHook::Install) {
        crate::common::color::install_panic_hook();
    }
    let mut case = CdpCase::open(browser).await?;
    drive(
        &mut case,
        async |case: &mut CdpCase| test(&case.page).await,
        no_evidence,
        CdpCase::close_browser,
    )
    .await
    .finish()
}

/// A Pure CDP browser and the tab a test runs on.
pub(crate) struct CdpCase {
    pub(crate) browser: Browser,
    pub(crate) page: Page,
}

impl CdpCase {
    #[cfg(all(feature = "testing", feature = "bdd"))]
    pub(crate) fn browser(&self) -> &Browser {
        &self.browser
    }

    #[cfg(all(feature = "testing", feature = "bdd"))]
    pub(crate) fn page(&self) -> &Page {
        &self.page
    }

    /// The first tab of `browser`; the browser is closed if there is none.
    pub(crate) async fn open(browser: Browser) -> Result<Self> {
        match browser.default_page().await {
            Ok(page) => Ok(Self { browser, page }),
            Err(error) => Err(match browser.close().await {
                Ok(()) => error,
                Err(cleanup) => SeleniumBaseError::test_lifecycle(format!(
                    "no tab to test: '{error}'; cleanup failed with '{cleanup}'"
                )),
            }),
        }
    }

    pub(crate) async fn close_browser(&mut self) -> Result<()> {
        self.browser.close().await
    }
}

#[cfg(feature = "webdriver")]
pub(crate) async fn close_browser(sb: &mut BaseCase) -> Result<()> {
    sb.quit().await
}

/// The hook for a runner that takes no evidence of a failure.
pub(crate) async fn no_evidence<C>(_case: &C, _error: &SeleniumBaseError) {}

/// How a test ended, after its browser was closed.
pub(crate) struct Ended {
    outcome: Result<()>,
    panic: Option<Box<dyn Any + Send>>,
}

impl Ended {
    /// The test's own result combined with the cleanup's. A test that panicked
    /// is an error here, so a caller can report it before re-raising.
    pub(crate) fn outcome(&self) -> &Result<()> {
        &self.outcome
    }

    /// The result, or the test's panic raised again. When the browser could
    /// not be closed after a panic, the cleanup error is logged first: the
    /// unwind can carry only the panic.
    pub(crate) fn finish(self) -> Result<()> {
        match self.panic {
            Some(payload) => {
                if let Err(error) = &self.outcome {
                    tracing::warn!(%error, "the test panicked; its lifecycle result is dropped by the unwind");
                }
                resume_unwind(payload)
            }
            None => self.outcome,
        }
    }
}

/// Cases whose execution can record a skip reason outside [`SeleniumBaseError`].
pub(crate) trait SkippableCase {
    /// Takes and clears any skip reason recorded on this case.
    fn take_skip_reason(&mut self) -> Option<String> {
        None
    }
}

#[cfg(feature = "webdriver")]
impl SkippableCase for BaseCase {
    fn take_skip_reason(&mut self) -> Option<String> {
        BaseCase::take_skip_reason(self)
    }
}

impl SkippableCase for CdpCase {
    fn take_skip_reason(&mut self) -> Option<String> {
        self.page.take_skip_reason()
    }
}

/// The one test lifecycle: runs `test` on `case`, hands a failure that is not
/// a skip to `evidence` while the browser is still open, then always runs
/// `close`.
///
/// A panic in `test` is caught so `close` still runs; it counts as a failure
/// for `evidence` and is raised again by [`Ended::finish`].
pub(crate) async fn drive_with<C: SkippableCase>(
    case: &mut C,
    test: impl AsyncFnOnce(&mut C) -> Result<()>,
    evidence: impl AsyncFnOnce(&C, &SeleniumBaseError),
    close: impl AsyncFnOnce(&mut C, &Result<()>, Option<&str>) -> Result<()>,
) -> Ended {
    // Each closure's future is boxed, so it is not laid out inside this one:
    // nested in a test's future they made rustc overflow its query depth limit.
    let running = Box::pin(test(&mut *case));
    #[expect(
        clippy::disallowed_methods,
        reason = "the runner records a panicking test, closes its browser, then raises the panic again"
    )]
    let (test_result, panic) = match AssertUnwindSafe(running).catch_unwind().await {
        Ok(result) => (result, None),
        Err(payload) => {
            let error = SeleniumBaseError::test_lifecycle(format!(
                "the test panicked: {}",
                panic_message(payload.as_ref())
            ));
            (Err(error), Some(payload))
        }
    };
    let skipped = if panic.is_none() && test_result.is_err() {
        case.take_skip_reason()
    } else {
        None
    };
    if let Err(error) = &test_result {
        // A skipped test did not fail: nothing to take evidence of.
        if skipped.is_none() {
            Box::pin(evidence(&*case, error)).await;
        }
    }
    let cleanup_result = Box::pin(close(&mut *case, &test_result, skipped.as_deref())).await;
    Ended {
        outcome: combine_outcomes(test_result, skipped.as_deref(), cleanup_result),
        panic,
    }
}

/// [`drive_with`] for a runner whose `close` does not look at how the test
/// ended.
pub(crate) async fn drive<C: SkippableCase>(
    case: &mut C,
    test: impl AsyncFnOnce(&mut C) -> Result<()>,
    evidence: impl AsyncFnOnce(&C, &SeleniumBaseError),
    close: impl AsyncFnOnce(&mut C) -> Result<()>,
) -> Ended {
    drive_with(
        case,
        test,
        evidence,
        async |case: &mut C, _ended: &Result<()>, _skipped: Option<&str>| close(case).await,
    )
    .await
}

/// The message of a panic payload, when it is text.
pub(crate) use crate::common::panic_message;

/// The result of a test whose browser was then closed: the test's own error if
/// only it failed, the cleanup error if only that failed, and both if both did.
/// A skip is not a failure; see `run_browser_test`.
pub(crate) fn combine_outcomes(
    test_result: Result<()>,
    skipped: Option<&str>,
    cleanup_result: Result<()>,
) -> Result<()> {
    match (test_result, skipped, cleanup_result) {
        (Err(_), Some(reason), Ok(())) => {
            tracing::info!(reason, "test skipped");
            Ok(())
        }
        (Ok(()), _, Ok(())) => Ok(()),
        (Err(test_error), _, Ok(())) => Err(test_error),
        (Ok(()), _, Err(cleanup_error)) => Err(cleanup_error),
        (Err(_), Some(reason), Err(cleanup_error)) => Err(SeleniumBaseError::test_lifecycle(
            format!("test skipped ({reason}); cleanup failed with '{cleanup_error}'"),
        )),
        (Err(test_error), None, Err(cleanup_error)) => Err(SeleniumBaseError::test_lifecycle(
            format!("test failed with '{test_error}'; cleanup failed with '{cleanup_error}'"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    fn failure(message: &str) -> Result<()> {
        Err(SeleniumBaseError::assertion_failed(message.to_owned()))
    }

    /// A case that only remembers what happened to it.
    #[derive(Default)]
    struct Log(Vec<&'static str>, Option<String>);

    impl SkippableCase for Log {
        fn take_skip_reason(&mut self) -> Option<String> {
            self.1.take()
        }
    }

    async fn closed(log: &mut Log) -> Result<()> {
        log.0.push("closed");
        Ok(())
    }

    async fn saw(_log: &Log, _error: &SeleniumBaseError) {
        EVIDENCE.with(|seen| *seen.borrow_mut() += 1);
    }

    thread_local! {
        static EVIDENCE: std::cell::RefCell<u32> = const { std::cell::RefCell::new(0) };
    }

    fn evidence_taken() -> u32 {
        EVIDENCE.with(|seen| std::mem::take(&mut *seen.borrow_mut()))
    }

    #[tokio::test]
    async fn a_passing_test_closes_the_browser_and_takes_no_evidence() {
        evidence_taken();
        let mut log = Log::default();
        let ended = drive(
            &mut log,
            async |log: &mut Log| {
                log.0.push("ran");
                Ok(())
            },
            saw,
            closed,
        )
        .await;
        assert!(ended.outcome().is_ok());
        assert_eq!(log.0, ["ran", "closed"]);
        assert_eq!(evidence_taken(), 0);
    }

    #[tokio::test]
    async fn a_failing_test_gives_evidence_before_the_browser_closes() {
        evidence_taken();
        let mut log = Log::default();
        let ended = drive(&mut log, async |_: &mut Log| failure("boom"), saw, closed).await;
        assert!(ended.outcome().is_err());
        assert_eq!(log.0, ["closed"]);
        assert_eq!(evidence_taken(), 1);
    }

    #[tokio::test]
    async fn a_skipped_test_is_ok_and_gives_no_evidence() {
        evidence_taken();
        let mut log = Log::default();
        let ended = drive(
            &mut log,
            async |log: &mut Log| {
                log.1 = Some("no browser".to_owned());
                failure("skipped")
            },
            saw,
            closed,
        )
        .await;
        assert!(ended.finish().is_ok());
        assert_eq!(log.0, ["closed"]);
        assert_eq!(evidence_taken(), 0);
    }

    #[tokio::test]
    async fn a_panicking_test_still_closes_the_browser_and_then_panics_again() {
        evidence_taken();
        let mut log = Log::default();
        let ended = drive(
            &mut log,
            async |_: &mut Log| -> Result<()> { panic!("assertion failed in the test") },
            saw,
            closed,
        )
        .await;
        assert_eq!(log.0, ["closed"], "the browser is closed first");
        assert_eq!(evidence_taken(), 1, "a panic is a failure for the plugins");
        let shown = ended
            .outcome()
            .as_ref()
            .expect_err("as ref should fail")
            .to_string();
        assert!(shown.contains("assertion failed in the test"), "{shown}");
        #[expect(
            clippy::disallowed_methods,
            reason = "the test checks that the runner raises the panic again"
        )]
        let raised = std::panic::catch_unwind(AssertUnwindSafe(|| ended.finish()));
        let payload = raised.expect_err("the panic is raised again");
        assert_eq!(
            panic_message(payload.as_ref()),
            "assertion failed in the test"
        );
    }

    #[tokio::test]
    async fn a_cdp_test_runs_on_the_first_tab_and_closes_the_browser() {
        let (browser, mock) = Browser::new_mocked();
        mock.reply(
            "Runtime.evaluate",
            serde_json::json!({ "result": { "value": "Example" } }),
        );
        let outcome = run_cdp_test_on(browser, PanicHook::KeepExisting, async |page: &Page| {
            assert_eq!(page.title().await?, "Example");
            Ok(())
        })
        .await;
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    #[tokio::test]
    async fn a_cdp_test_that_fails_returns_its_error() {
        let (browser, _mock) = Browser::new_mocked();
        let outcome = run_cdp_test_on(browser, PanicHook::KeepExisting, async |_: &Page| {
            failure("boom")
        })
        .await;
        assert!(
            matches!(
                outcome.as_ref().map_err(SeleniumBaseError::kind),
                Err(ErrorKind::AssertionFailed(_))
            ),
            "{outcome:?}"
        );
    }

    #[test]
    fn a_clean_test_and_cleanup_is_ok() {
        assert!(combine_outcomes(Ok(()), None, Ok(())).is_ok());
    }

    #[test]
    fn a_skipped_test_is_not_a_failure() {
        assert!(combine_outcomes(failure("skipped"), Some("no browser here"), Ok(())).is_ok());
    }

    #[test]
    fn a_skipped_test_whose_cleanup_failed_still_fails() {
        let error = combine_outcomes(
            failure("skipped"),
            Some("no browser here"),
            failure("stuck"),
        )
        .expect_err("combine outcomes should fail");
        assert!(error.to_string().contains("stuck"), "{error}");
    }

    #[test]
    fn the_test_error_wins_when_only_the_test_failed() {
        let error = combine_outcomes(failure("boom"), None, Ok(()))
            .expect_err("combine outcomes should fail");
        assert!(
            matches!(error.kind(), ErrorKind::AssertionFailed(_)),
            "{error}"
        );
    }

    #[test]
    fn the_cleanup_error_is_reported_when_only_cleanup_failed() {
        let error = combine_outcomes(Ok(()), None, failure("stuck"))
            .expect_err("combine outcomes should fail");
        assert!(error.to_string().contains("stuck"), "{error}");
    }

    #[test]
    fn both_errors_are_kept_when_both_failed() {
        let error = combine_outcomes(failure("boom"), None, failure("stuck"))
            .expect_err("combine outcomes should fail");
        let shown = error.to_string();
        assert!(
            matches!(error.kind(), ErrorKind::TestLifecycle(_)),
            "{shown}"
        );
        assert!(shown.contains("boom") && shown.contains("stuck"), "{shown}");
    }

    #[cfg(feature = "turso")]
    #[tokio::test]
    async fn cdp_runner_with_report_attaches_result_store_plugin_and_records_outcomes() {
        use std::collections::BTreeMap;

        use crate::storage::ResultStore;

        let dir = tempfile::tempdir().expect("create temp directory");
        let report = ReportSettings {
            with_db_reporting: true,
            dash_title: Some("Runner_DB".to_owned()),
            database_env: Some("qa".to_owned()),
            databases: BTreeMap::from([("qa".to_owned(), PathBuf::from("reports/qa.db"))]),
            ..ReportSettings::default()
        };

        let (browser, _mock) = Browser::new_mocked();
        run_cdp_test_on_with_report(
            "runner::passes",
            browser,
            &report,
            dir.path(),
            PanicHook::KeepExisting,
            async |_: &Page| Ok(()),
        )
        .await
        .expect("run cdp test on with report should succeed");

        let (browser, _mock) = Browser::new_mocked();
        let err = run_cdp_test_on_with_report(
            "runner::fails",
            browser,
            &report,
            dir.path(),
            PanicHook::KeepExisting,
            async |_: &Page| failure("expected title"),
        )
        .await
        .expect_err("run cdp test on with report should fail");
        assert!(matches!(err.kind(), ErrorKind::AssertionFailed(_)));

        let db_file = dir.path().join("reports/qa.db");
        assert!(db_file.is_file());
        let store = ResultStore::open(&db_file)
            .await
            .expect("open file or resource");
        let runs = store.runs(10).await.expect("runs should succeed");
        assert_eq!(runs.len(), 2);
        assert!(runs.iter().all(|run| run.environment == "qa"));
        assert!(runs.iter().all(|run| run.label == "Runner DB"));
        let total_passed: u32 = runs.iter().map(|run| run.passed).sum();
        let total_failed: u32 = runs.iter().map(|run| run.failed).sum();
        assert_eq!((total_passed, total_failed), (1, 1));
    }

    #[cfg(feature = "turso")]
    #[tokio::test]
    async fn cdp_runner_with_report_off_creates_no_database() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let report = ReportSettings {
            with_db_reporting: false,
            db: Some(PathBuf::from("reports/unused.db")),
            ..ReportSettings::default()
        };
        let (browser, _mock) = Browser::new_mocked();
        run_cdp_test_on_with_report(
            "runner::disabled",
            browser,
            &report,
            dir.path(),
            PanicHook::KeepExisting,
            async |_: &Page| Ok(()),
        )
        .await
        .expect("run cdp test on with report should succeed");
        assert!(!dir.path().join("reports/unused.db").exists());
    }
}
