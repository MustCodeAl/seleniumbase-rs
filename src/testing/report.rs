//! Reports for `cargo test`: what the fixtures hand to the run of the process.
//!
//! When the settings turn a report on (`--dashboard`, `--html`, `--junit-xml`,
//! `--alluredir`, `--with-db-reporting`, `--archive-logs`; the `[test]` and
//! `[report]` tables of the settings file and the `SB_*` variables), the `sb`
//! and `sb_cdp` fixtures and the Gherkin ones record every test in the
//! [`TestRun`] of the process, which every test binary of one `cargo test`
//! shares:
//!
//! - the test is **started** in the run before its browser launches, so a live
//!   `dashboard.html` shows it as untested while it runs;
//! - the **last attempt** ends it: a pass, a skip, or a failure with no rerun
//!   left. An attempt that failed and will be run again records nothing, and a
//!   browser that did not start is a failure;
//! - every end rewrites the outputs that are on (the dashboard, the HTML
//!   report, the `JUnit` XML), so they are complete after each test.
//!
//! The evidence of a failure (`latest_logs/<test id>/basic_test_info.txt`,
//! `screenshot.png`, `page_source.html`) is the lifecycle's; the run only links
//! it.
//!
//! # Who ends the run
//!
//! libtest has no hook for the end of a session, so a plain `cargo test` leaves
//! the dashboard **live**: it refreshes every twelve seconds, and a test that
//! started and never ended stays untested. [`TestRun::finish`] ends it (the
//! outputs are written a last time, the logs are archived when asked, and the
//! results are imported into the results database when `with_db_reporting` is
//! on); `sbrs test` calls it after cargo, and `sbrs report finish` calls it for
//! a run that was left live.
//!
//! # Cloud artifact uploads
//!
//! Legacy in-core S3 uploading (`S3LoggingPlugin` / feature `s3`) was retired
//! in favor of the standalone `seleniumbase-rs-plugin-cloud-logging` crate
//! (S3, Azure Blob Storage, and Google Cloud Storage) in
//! `seleniumbase-rs-plugins`. Setting `SB_WITH_S3_LOGGING` logs a migration
//! warning pointing to that plugin.

use std::path::Path;
use std::sync::Arc;

use super::finalizer::RunFinalizer;
use super::lifecycle::Finalizer;
use crate::config::settings::Settings;
use crate::core::log_helper::TestId;
use crate::core::test_run::{ReportSettings, TestRun};

/// Which run a test is recorded in.
#[derive(Clone, Debug, Default)]
pub(crate) enum Reporting {
    /// The run of the process, when the settings turn reports on.
    #[default]
    Auto,
    /// No run, whatever the settings say.
    Off,
    /// Record tests into an explicit run handle rather than the process-wide run.
    Run(TestRun),
}

/// Whether `settings` ask for anything a run does.
pub(crate) fn wants_a_run(settings: &ReportSettings) -> bool {
    settings.dashboard
        || settings.html.is_some()
        || settings.junit_xml.is_some()
        || settings.allure_dir.is_some()
        || settings.with_db_reporting
        || settings.archive_logs
}

/// The run a test is recorded in, if any. A run of the process that cannot be
/// made is logged, and the test runs without it.
pub(crate) fn run_for(reporting: &Reporting, settings: &Settings) -> Option<TestRun> {
    match reporting {
        Reporting::Off => None,
        Reporting::Run(run) => Some(run.clone()),
        Reporting::Auto => {
            if !wants_a_run(&ReportSettings::from_settings(settings)) {
                return None;
            }
            match TestRun::current() {
                Ok(run) => Some(run),
                Err(error) => {
                    tracing::warn!(%error, "the test run cannot be reported; the test runs without it");
                    None
                }
            }
        }
    }
}

/// The finalizers of a test: its record in `run` (when there is one).
/// `_logs_dir` is where the lifecycle writes the test's evidence.
pub(crate) fn finalizers(
    run: Option<&TestRun>,
    settings: &Settings,
    test: &TestId,
    _logs_dir: &Path,
) -> Vec<Arc<dyn Finalizer>> {
    let mut finalizers: Vec<Arc<dyn Finalizer>> = Vec::new();
    if let Some(run) = run {
        finalizers.push(Arc::new(RunFinalizer::new(run.clone(), test.clone())));
    }
    if settings.report.with_s3_logging {
        s3::warn_migrated_to_plugin();
    }
    #[cfg(not(feature = "turso"))]
    if settings.report.with_db_reporting {
        db::warn_missing_feature();
    }
    finalizers
}

#[cfg(not(feature = "turso"))]
mod db {
    use std::sync::Once;

    pub(super) fn warn_missing_feature() {
        static WARNED: Once = Once::new();
        WARNED.call_once(|| {
            tracing::warn!(
                "SB_WITH_DB_REPORTING is on, but seleniumbase-rs was built without the \"turso\" \
                 feature; add features = [\"turso\"] to its dependency"
            );
        });
    }
}

mod s3 {
    use std::sync::Once;

    pub(super) fn warn_migrated_to_plugin() {
        static WARNED: Once = Once::new();
        WARNED.call_once(|| {
            tracing::warn!(
                "SB_WITH_S3_LOGGING is set, but in-core S3 uploading was moved to \
                 seleniumbase-rs-plugin-cloud-logging (in seleniumbase-rs-plugins); \
                 enable the cloud-logging plugin for S3, Azure Blob, or GCS uploads"
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(change: impl FnOnce(&mut ReportSettings)) -> ReportSettings {
        let mut settings = ReportSettings::default();
        change(&mut settings);
        settings
    }

    #[test]
    fn a_report_that_is_on_wants_a_run_and_nothing_else_does() {
        assert!(!wants_a_run(&ReportSettings::default()));
        assert!(wants_a_run(&on(|s| s.dashboard = true)));
        assert!(wants_a_run(&on(|s| s.html = Some("r.html".into()))));
        assert!(wants_a_run(&on(|s| s.junit_xml = Some("r.xml".into()))));
        assert!(wants_a_run(&on(|s| s.allure_dir = Some("allure".into()))));
        assert!(wants_a_run(&on(|s| s.with_db_reporting = true)));
        assert!(wants_a_run(&on(|s| s.archive_logs = true)));
        // These only change what a failure leaves behind.
        assert!(!wants_a_run(&on(|s| s.no_screenshot = true)));
        assert!(!wants_a_run(&on(|s| s.list_fail_page = true)));
    }

    #[test]
    fn off_and_an_explicit_run_ignore_the_settings() {
        let dashboard = Settings {
            report: ReportSettings {
                dashboard: true,
                ..ReportSettings::default()
            },
            ..Settings::default()
        };
        assert!(run_for(&Reporting::Off, &dashboard).is_none());
        let root = tempfile::tempdir().expect("create temp dir");
        let run = TestRun::open(
            root.path(),
            ReportSettings::default(),
            crate::core::test_run::RunKey::new("report-unit"),
        )
        .expect("open test run");
        let chosen = run_for(&Reporting::Run(run.clone()), &Settings::default())
            .expect("explicit run is selected");
        assert_eq!(chosen.root(), run.root());
        let test = TestId::named("unit::test");
        assert_eq!(
            finalizers(Some(&run), &Settings::default(), &test, root.path()).len(),
            1
        );
        assert!(finalizers(None, &Settings::default(), &test, root.path()).is_empty());
    }

    #[test]
    fn auto_makes_no_run_when_no_report_is_on() {
        // No run is made, so no `latest_logs` is cleared.
        assert!(run_for(&Reporting::Auto, &Settings::default()).is_none());
    }
}
