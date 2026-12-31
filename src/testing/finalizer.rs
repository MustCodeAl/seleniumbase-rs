//! Finalizer implementation for recording test fixture attempts into [`TestRun`].

use std::sync::Mutex;
use std::time::Duration;
#[cfg(test)]
use std::{fs, path::Path};

use super::lifecycle::{AttemptEnd, Finalizer, Outcome};
use crate::common::debug_prompt::PromptPage;
use crate::core::log_helper::TestId;
#[cfg(test)]
use crate::core::report_helper::TestStatus;
#[cfg(test)]
use crate::core::test_run::{ReportSettings, RunKey};
use crate::core::test_run::{TestRecorder, TestRun};
#[cfg(test)]
use crate::error::{Result, SeleniumBaseError};

/// Records every test of the `sb` fixture in a run. The fixture registers it
/// with `Sb::finalizer` when reports are on.
///
/// - [`begin`](Finalizer::begin) starts the test in the run,
///   so a live dashboard shows it as untested while it runs;
/// - the last attempt (a pass, a skip, or a failure with no rerun left) ends
///   it with its result, and an attempt that failed and will be run again
///   records nothing;
/// - the fixture's lifecycle takes the evidence of a failure itself, so this
///   only links what is in the test's folder.
///
/// A finalizer that never heard `begin` starts the test when its last attempt
/// ends.
#[derive(Debug)]
pub struct RunFinalizer {
    run: TestRun,
    test: TestId,
    recorder: Mutex<Option<TestRecorder>>,
}

impl RunFinalizer {
    /// A finalizer that records the attempts of `test` in `run`. Make it where
    /// the test's id is read ([`TestId::current`] on the test's own thread).
    #[must_use]
    pub fn new(run: TestRun, test: TestId) -> Self {
        Self {
            run,
            test,
            recorder: Mutex::new(None),
        }
    }

    async fn start_async(&self) -> Option<TestRecorder> {
        let run = self.run.clone();
        let test = self.test.clone();
        match tokio::task::spawn_blocking(move || run.start(test)).await {
            Ok(Ok(recorder)) => Some(recorder),
            Ok(Err(error)) => {
                tracing::warn!(%error, test = %self.test.display, "the test was not recorded");
                None
            }
            Err(error) => {
                tracing::warn!(%error, test = %self.test.display, "the test start task failed");
                None
            }
        }
    }

    /// Ends the test with how `end` ended, looking at `page` when there is one.
    async fn settle(&self, end: &AttemptEnd<'_>, page: Option<&dyn PromptPage>) {
        // An attempt that failed and will be run again is not the test's result.
        if matches!(end.outcome, Outcome::Failed(_)) && end.attempt < end.attempts {
            return;
        }
        let begun = crate::common::poison::locked(&self.recorder).take();
        let mut recorder = if let Some(recorder) = begun {
            recorder
        } else {
            let Some(mut recorder) = self.start_async().await else {
                return;
            };
            // The attempt took `end.duration`; the recorder only just started.
            recorder.set_elapsed(end.duration);
            recorder
        };
        let finished = match &end.outcome {
            Outcome::Failed(error) => {
                let (url, title) = match page {
                    Some(page) => (within(page.url()).await, within(page.title()).await),
                    None => (None, None),
                };
                recorder.note_failure(error, url, title);
                recorder.finish_failed_async(error).await
            }
            Outcome::Skipped(reason) => recorder.finish_skipped_async(reason).await,
            _ => recorder.finish_passed_async().await,
        };
        if let Err(error) = finished {
            tracing::warn!(%error, test = %self.test.display, "the test was not recorded");
        }
    }
}

/// What `ask` gives within 5 seconds, or `None`.
async fn within<T>(ask: impl std::future::Future<Output = crate::error::Result<T>>) -> Option<T> {
    tokio::time::timeout(Duration::from_secs(5), ask)
        .await
        .ok()?
        .ok()
}

#[async_trait::async_trait]
impl Finalizer for RunFinalizer {
    async fn begin(&self, _test_id: &str) {
        let recorder = self.start_async().await;
        let previous = crate::common::poison::locked(&self.recorder).take();
        // A handle that runs its test twice starts it again. The recorder of
        // the first run, if it is still here, is recorded as unreported.
        if let Some(previous) = previous {
            match tokio::task::spawn_blocking(move || previous.abandon()).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    tracing::warn!(
                        %error,
                        test = %self.test.display,
                        "the previous test was not recorded"
                    );
                }
                Err(error) => {
                    tracing::warn!(
                        %error,
                        test = %self.test.display,
                        "the previous test abandon task failed"
                    );
                }
            }
        }
        *crate::common::poison::locked(&self.recorder) = recorder;
    }

    async fn finish(&self, end: &AttemptEnd<'_>, page: &dyn PromptPage) {
        self.settle(end, Some(page)).await;
    }

    async fn launch_failed(&self, end: &AttemptEnd<'_>) {
        self.settle(end, None).await;
    }
}

/// Streams a test's final outcome directly to a [`ResultStorePlugin`](crate::plugins::reports::ResultStorePlugin)
/// for `Sb` / `SbCdp` fixtures (`with_db_reporting` / `database_env`).
///
/// Intermediate failed attempts that will be rerun are ignored so each test
/// writes one final verdict via `ResultStore::record_outcome`.
#[cfg(feature = "turso")]
#[derive(Debug)]
pub struct ResultStoreFinalizer {
    plugin: tokio::sync::Mutex<crate::plugins::reports::ResultStorePlugin>,
    test: TestId,
}

#[cfg(feature = "turso")]
impl ResultStoreFinalizer {
    /// Creates a finalizer backed by an already-opened [`ResultStorePlugin`](crate::plugins::reports::ResultStorePlugin).
    #[must_use]
    pub fn new(plugin: crate::plugins::reports::ResultStorePlugin, test: TestId) -> Self {
        Self {
            plugin: tokio::sync::Mutex::new(plugin),
            test,
        }
    }

    /// Opens a [`ResultStoreFinalizer`] from `report` under `root` when
    /// `report.with_db_reporting` is enabled, returning `Ok(None)` when disabled.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`ReportSettings::result_store_plugin_in`](crate::core::test_run::ReportSettings::result_store_plugin_in).
    pub async fn open(
        report: &crate::core::test_run::ReportSettings,
        root: impl AsRef<std::path::Path>,
        test: TestId,
    ) -> crate::error::Result<Option<Self>> {
        let Some(plugin) = report.result_store_plugin_in(root).await? else {
            return Ok(None);
        };
        Ok(Some(Self::new(plugin, test)))
    }

    async fn record_final(&self, end: &AttemptEnd<'_>) {
        use crate::plugins::observer::TestPlugin as _;

        if matches!(end.outcome, Outcome::Failed(_)) && end.attempt < end.attempts {
            return;
        }
        let outcome: crate::error::Result<()> = match &end.outcome {
            Outcome::Failed(error) => Err(crate::error::SeleniumBaseError::assertion_failed(
                error.to_string(),
            )),
            Outcome::Passed | Outcome::Skipped(_) => Ok(()),
        };
        let mut plugin = self.plugin.lock().await;
        if let Err(error) = plugin
            .test_finished(&self.test.display, end.duration, &outcome)
            .await
        {
            tracing::warn!(%error, test = %self.test.display, "result store finalizer failed to record outcome");
        }
    }
}

#[cfg(feature = "turso")]
#[async_trait::async_trait]
impl Finalizer for ResultStoreFinalizer {
    async fn finish(&self, end: &AttemptEnd<'_>, _page: &dyn PromptPage) {
        self.record_final(end).await;
    }

    async fn launch_failed(&self, end: &AttemptEnd<'_>) {
        self.record_final(end).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;
    use async_trait::async_trait;
    use serde_json::Value;

    struct Fake;

    #[async_trait]
    impl PromptPage for Fake {
        async fn url(&self) -> Result<String> {
            Ok("https://a.test/".to_owned())
        }
        async fn title(&self) -> Result<String> {
            Ok("A".to_owned())
        }
        async fn screenshot_png(&self) -> Result<Vec<u8>> {
            Err(SeleniumBaseError::unsupported(
                "the finalizer takes no screenshot",
            ))
        }
        async fn page_source(&self) -> Result<String> {
            Err(SeleniumBaseError::unsupported(
                "the finalizer takes no page source",
            ))
        }
        async fn evaluate(&self, _expression: &str) -> Result<Value> {
            Ok(Value::Null)
        }
    }

    fn run(root: &Path) -> TestRun {
        TestRun::open(root, ReportSettings::default(), RunKey::new("finalizer"))
            .expect("open file or resource")
    }

    fn end(outcome: Outcome<'_>) -> AttemptEnd<'_> {
        AttemptEnd {
            test_id: "f.test",
            attempt: 1,
            attempts: 1,
            outcome,
            duration: Duration::from_millis(1500),
        }
    }

    #[tokio::test]
    async fn the_finalizer_records_how_an_attempt_ended() {
        let root = tempfile::tempdir().expect("create temp directory");
        let run = run(root.path());
        let error = SeleniumBaseError::assertion_failed("title".to_owned());
        let cases = [
            ("f::passes", Outcome::Passed),
            ("f::fails", Outcome::Failed(&error)),
            ("f::skips", Outcome::Skipped("no browser")),
        ];
        for (name, outcome) in cases {
            let finalizer = RunFinalizer::new(run.clone(), TestId::named(name));
            finalizer.finish(&end(outcome), &Fake).await;
        }

        let results = run.snapshot().expect("snapshot should succeed").results;
        let seen: Vec<(&str, TestStatus)> = results
            .iter()
            .map(|result| (result.name.as_str(), result.status))
            .collect();
        assert_eq!(
            seen,
            [
                ("f::passes", TestStatus::Passed),
                ("f::fails", TestStatus::Failed),
                ("f::skips", TestStatus::Skipped)
            ]
        );
        assert!(
            results[0].duration_secs >= 1.5,
            "{}",
            results[0].duration_secs
        );
        let failure = results[1].failure.as_ref().expect("expected Some value");
        assert_eq!(failure.url.as_deref(), Some("https://a.test/"));
        assert_eq!(failure.title.as_deref(), Some("A"));
        assert_eq!(results[2].message, "no browser");
    }

    #[tokio::test]
    async fn a_started_test_is_untested_until_its_last_attempt_ends() {
        let root = tempfile::tempdir().expect("create temp directory");
        let run = run(root.path());
        let finalizer = RunFinalizer::new(run.clone(), TestId::named("f::flaky"));
        finalizer.begin("f.flaky").await;
        let status = || run.snapshot().expect("snapshot should succeed").results[0].status;
        assert_eq!(status(), TestStatus::Untested);

        let error = SeleniumBaseError::assertion_failed("flaky".to_owned());
        let first = AttemptEnd {
            attempt: 1,
            attempts: 2,
            ..end(Outcome::Failed(&error))
        };
        finalizer.finish(&first, &Fake).await;
        assert_eq!(
            status(),
            TestStatus::Untested,
            "a failed attempt with a rerun left is not the result"
        );
        let second = AttemptEnd {
            attempt: 2,
            attempts: 2,
            ..end(Outcome::Passed)
        };
        finalizer.finish(&second, &Fake).await;
        assert_eq!(status(), TestStatus::Passed);
        assert_eq!(
            run.snapshot()
                .expect("snapshot should succeed")
                .results
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn a_browser_that_did_not_start_ends_the_test_as_failed() {
        let root = tempfile::tempdir().expect("create temp directory");
        let run = run(root.path());
        let finalizer = RunFinalizer::new(run.clone(), TestId::named("f::no_browser"));
        finalizer.begin("f.no_browser").await;
        let error = SeleniumBaseError::from(ErrorKind::BrowserLaunch {
            binary: "chrome".to_owned(),
            reason: "no display".to_owned(),
        });
        finalizer.launch_failed(&end(Outcome::Failed(&error))).await;

        let results = run.snapshot().expect("snapshot should succeed").results;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, TestStatus::Failed);
        assert!(results[0].message.contains("no display"), "{results:?}");
    }

    #[test]
    fn a_test_that_starts_after_the_run_was_finalized_reopens_it() {
        let root = tempfile::tempdir().expect("create temp directory");
        let run = run(root.path());
        run.finalize().expect("finalize should succeed");
        assert!(run.snapshot().expect("snapshot should succeed").finished);
        let recorder = run
            .start(TestId::named("f::late"))
            .expect("start session or service");
        assert!(!run.snapshot().expect("snapshot should succeed").finished);
        recorder.finish(&Ok(())).expect("finish writer");
    }

    #[tokio::test]
    async fn the_evidence_the_lifecycle_took_is_linked_not_taken_again() {
        let root = tempfile::tempdir().expect("create temp directory");
        let run = run(root.path());
        let folder = root.path().join("latest_logs/f.fails");
        fs::create_dir_all(&folder).expect("create directory");
        fs::write(folder.join("screenshot.png"), b"taken by the lifecycle")
            .expect("write test file");
        let error = SeleniumBaseError::assertion_failed("title".to_owned());

        RunFinalizer::new(run.clone(), TestId::named("f::fails"))
            .finish(&end(Outcome::Failed(&error)), &Fake)
            .await;

        let failure = run
            .snapshot()
            .expect("snapshot should succeed")
            .results
            .remove(0)
            .failure
            .expect("failure should succeed");
        assert_eq!(
            failure.screenshot.as_deref(),
            Some("latest_logs/f.fails/screenshot.png")
        );
        assert_eq!(failure.page_source, None, "there was none");
        assert_eq!(
            fs::read(folder.join("screenshot.png")).expect("read file bytes"),
            b"taken by the lifecycle"
        );
    }

    #[cfg(feature = "turso")]
    #[tokio::test]
    async fn result_store_finalizer_records_only_final_attempt() {
        use std::collections::BTreeMap;
        use std::path::PathBuf;

        use crate::storage::ResultStore;

        let root = tempfile::tempdir().expect("create temp directory");
        let report = ReportSettings {
            with_db_reporting: true,
            dash_title: Some("Fixture_DB".to_owned()),
            database_env: Some("staging".to_owned()),
            databases: BTreeMap::from([("staging".to_owned(), PathBuf::from("db/fixture.db"))]),
            ..ReportSettings::default()
        };
        let finalizer = ResultStoreFinalizer::open(&report, root.path(), TestId::named("f::flaky"))
            .await
            .expect("open file or resource")
            .expect("with_db_reporting is on");

        let error = SeleniumBaseError::assertion_failed("transient".to_owned());
        let retry_attempt = AttemptEnd {
            attempt: 1,
            attempts: 2,
            ..end(Outcome::Failed(&error))
        };
        finalizer.finish(&retry_attempt, &Fake).await;
        let passing_attempt = AttemptEnd {
            attempt: 2,
            attempts: 2,
            ..end(Outcome::Passed)
        };
        finalizer.finish(&passing_attempt, &Fake).await;

        let store = ResultStore::open(root.path().join("db/fixture.db"))
            .await
            .expect("open file or resource");
        let runs = store.runs(5).await.expect("runs should succeed");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].label, "Fixture DB");
        assert_eq!(runs[0].environment, "staging");
        assert_eq!((runs[0].passed, runs[0].failed), (1, 0));
        let results = store
            .results(runs[0].id)
            .await
            .expect("results should succeed");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "f::flaky");
    }
}
