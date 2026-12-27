use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use jiff::Timestamp;

#[cfg(not(feature = "turso"))]
use super::types::RunFinish;
use super::types::{
    Console, DASHBOARD_FILE, EventRef, FinalizeOutcome, RESULTS_FILE, RUN_DIR, RUN_FILE, RunFile,
    RunKey, RunReopen, Written, append_event_line, fold, io_error, lock, now_string, read_events,
    read_run_file, seconds_since, serialize_event, stderr_console, write_run_file,
};
use super::types::{PPID_REUSE_SECONDS, RECENT_SECONDS, ReportSettings};
use crate::artifacts::LATEST_LOGS_DIR;
use crate::core::dashboard::{PageOptions, write_dashboard, write_html_report};
use crate::core::junit::write_junit_xml;
use crate::core::log_helper::{OldFiles, archive_logs_if_set, clear_empty_logs, log_folder_setup};
use crate::core::report_helper::{RunSink, RunSnapshot};
use crate::error::{Result, ResultExt, SeleniumBaseError};

/// A run of tests, possibly across processes. See [the module documentation](crate::core::test_run).
#[derive(Clone)]
pub struct TestRun {
    state: Arc<RunState>,
}

/// The state a [`TestRun`] handle shares.
struct RunState {
    root: PathBuf,
    settings: ReportSettings,
    key: RunKey,
    console: Console,
    sinks: Mutex<Vec<Arc<dyn RunSink>>>,
}

impl fmt::Debug for TestRun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestRun")
            .field("root", &self.state.root)
            .field("key", &self.state.key)
            .field("settings", &self.state.settings)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for RunState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunState")
            .field("root", &self.root)
            .field("key", &self.key)
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

impl TestRun {
    /// Opens the run of `key` under `root`: joins it when one with that key
    /// is there, otherwise starts a new run.
    ///
    /// Starting a run clears `latest_logs` of `root`, or archives it when the
    /// new run or the previous one asked for it. `root` should be an absolute
    /// path.
    ///
    /// # Errors
    ///
    /// Returns an error if the run folder cannot be used, if `latest_logs` is a
    /// symbolic link (nothing is deleted then), or if the files of the run were
    /// written by a newer version.
    pub fn open(root: impl Into<PathBuf>, settings: ReportSettings, key: RunKey) -> Result<Self> {
        Self::open_with_console(root, settings, key, stderr_console())
    }

    /// Like [`open`](Self::open), printing through `console` instead of
    /// stderr.
    ///
    /// # Errors
    ///
    /// As [`open`](Self::open).
    pub fn open_with_console(
        root: impl Into<PathBuf>,
        settings: ReportSettings,
        key: RunKey,
        console: Console,
    ) -> Result<Self> {
        let run = Self {
            state: Arc::new(RunState {
                root: root.into(),
                settings,
                key,
                console,
                sinks: Mutex::new(Vec::new()),
            }),
        };
        run.begin()?;
        // Allure is a sink like any other; a folder that cannot be used is logged there.
        #[cfg(feature = "allure")]
        if let Some(sink) =
            crate::core::allure_sink::attach_dir(run.settings().allure_dir.as_deref(), run.root())
        {
            run.add_sink(sink);
        }

        Ok(run)
    }

    /// Opens the run that is already under `root`, whatever its key, to finish it
    /// afterwards (`sbrs report finish`). The settings are the ones saved in the
    /// run, or `settings` when given. Nothing is cleared or started.
    ///
    /// # Errors
    ///
    /// Returns an error naming the folder if there is no run in `root`, or if
    /// its files cannot be read.
    pub fn resume(root: impl Into<PathBuf>, settings: Option<ReportSettings>) -> Result<Self> {
        let root = root.into();
        let state = root.join(RUN_DIR);
        let Some(run) = read_run_file(&state)? else {
            return Err(SeleniumBaseError::invalid_config(format!(
                "there is no test run in {} (looked for {}); run tests that use the sb fixture first",
                root.display(),
                state.join(RUN_FILE).display()
            )));
        };
        Ok(Self {
            state: Arc::new(RunState {
                root,
                settings: settings.unwrap_or(run.settings),
                key: RunKey::new(run.key),
                console: stderr_console(),
                sinks: Mutex::new(Vec::new()),
            }),
        })
    }

    /// The folder the run's files are under.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.state.root
    }

    /// The settings of this process's side of the run.
    #[must_use]
    pub fn settings(&self) -> &ReportSettings {
        &self.state.settings
    }

    /// The folder with the logs of the run.
    #[must_use]
    pub fn logs_dir(&self) -> PathBuf {
        self.state.root.join(LATEST_LOGS_DIR)
    }

    fn state_dir(&self) -> PathBuf {
        self.state.root.join(RUN_DIR)
    }

    /// Hears about every test that starts or ends from now on.
    pub fn add_sink(&self, sink: impl RunSink + 'static) {
        crate::common::poison::locked(&self.state.sinks).push(Arc::new(sink));
    }

    pub(super) fn sinks(&self) -> Vec<Arc<dyn RunSink>> {
        crate::common::poison::locked(&self.state.sinks).clone()
    }

    fn joins(&self, run: &RunFile) -> bool {
        if let Some(key) = self.state.key.as_str() {
            // A process id comes round again after a while: an old run is not this one.
            let age = seconds_since(&run.updated_at);
            run.key == key && (!key.starts_with("cargo-ppid-") || age < PPID_REUSE_SECONDS)
        } else {
            let age = seconds_since(&run.updated_at);
            run.finalized_at.is_none() && age < RECENT_SECONDS
        }
    }

    /// Joins the run on disk or starts a new one.
    fn begin(&self) -> Result<()> {
        let dir = self.state_dir();
        let _lock = lock(&dir)?;
        let existing = read_run_file(&dir)?;
        if let Some(mut run) = existing.clone().filter(|run| self.joins(run)) {
            // A finalized run that gets another test is a run that went on.
            run.finalized_at = None;
            run.updated_at = now_string();
            return write_run_file(&dir, &run);
        }
        let asked_before = existing
            .as_ref()
            .is_some_and(|previous| previous.settings.archive_logs && !previous.archived);
        let archive = OldFiles::archive_if(self.state.settings.archive_logs || asked_before);
        let archived = log_folder_setup(&self.state.root, archive)
            .map_err(|error| io_error("cannot prepare", &self.logs_dir(), &error))?;
        if let Some(target) = &archived {
            // The state of the run those logs belong to goes with them.
            for name in [RUN_FILE, RESULTS_FILE] {
                let src = dir.join(name);
                if let Err(error) = fs::copy(&src, target.join(name))
                    && error.kind() != io::ErrorKind::NotFound
                {
                    tracing::warn!(%error, file = %src.display(), "could not archive run state file");
                }
            }
        }
        let results = dir.join(RESULTS_FILE);
        fs::write(&results, b"").map_err(|error| io_error("cannot write", &results, &error))?;
        let now = now_string();
        let mut run = RunFile {
            v: 1,
            key: self.state.key.as_str().map_or_else(
                || format!("recent-{}", Timestamp::now().as_millisecond()),
                str::to_owned,
            ),
            title: self.state.settings.title(),
            started_at: now.clone(),
            updated_at: now,
            finalized_at: None,
            archived: false,
            settings: self.state.settings.clone(),
            warnings: Vec::new(),
        };
        if self.state.settings.allure_dir.is_some() && !cfg!(feature = "allure") {
            run.warnings.push(
                "SB_ALLURE_DIR is set, but seleniumbase-rs was built without the \"allure\" \
                 feature; add features = [\"allure\"] to its dependency"
                    .to_owned(),
            );
        }
        let snapshot = fold(&run, &[], &self.state.root);
        let written = self.write_outputs(&snapshot);
        merge_warnings(&mut run.warnings, written.warnings);
        write_run_file(&dir, &run)
    }

    /// Writes every output that is turned on from `snapshot`. A failure is a
    /// warning: reports never change a test's result.
    fn write_outputs(&self, snapshot: &RunSnapshot) -> Written {
        let mut written = Written::default();
        let options = |path: &Path| {
            let page_dir = if let Some(parent) = path.parent() {
                parent.to_path_buf()
            } else {
                tracing::debug!(path = %path.display(), "report output has no parent; using run root");
                self.state.root.clone()
            };
            PageOptions {
                title: snapshot.title.clone(),
                live: false,
                pie: self.state.settings.dashboard,
                page_dir,
            }
        };
        let settings = &self.state.settings;
        let mut put = |name: &str,
                       path: PathBuf,
                       write: &dyn Fn(&Path) -> io::Result<()>,
                       slot: &mut Option<PathBuf>| {
            let made = if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).and_then(|()| write(&path))
            } else {
                tracing::debug!(path = %path.display(), "report output has no parent folder");
                write(&path)
            };
            match made {
                Ok(()) => *slot = Some(path),
                Err(error) => written.warnings.push(format!("{name}: {error}")),
            }
        };
        let mut dashboard = None;
        let mut html = None;
        let mut junit = None;
        if settings.dashboard {
            let path = self.state.root.join(DASHBOARD_FILE);
            let page = options(&path);
            put(
                "dashboard",
                path,
                &|path| write_dashboard(path, snapshot, &page),
                &mut dashboard,
            );
        }
        // When the report is the dashboard's file, the dashboard stays: it becomes the final page.
        if let Some(file) = settings.html.as_ref().filter(|file| {
            !settings.dashboard
                || self.state.root.join(file) != self.state.root.join(DASHBOARD_FILE)
        }) {
            let path = self.state.root.join(file);
            let page = options(&path);
            put(
                "HTML report",
                path,
                &|path| write_html_report(path, snapshot, &page),
                &mut html,
            );
        }
        if let Some(file) = &settings.junit_xml {
            let path = self.state.root.join(file);
            put(
                "JUnit XML",
                path,
                &|path| write_junit_xml(path, snapshot),
                &mut junit,
            );
        }
        written.dashboard = dashboard;
        written.html = html;
        written.junit_xml = junit;
        written
    }

    /// Appends `event` to the run, then rewrites the outputs. Everything
    /// happens under the lock of the run.
    pub(super) fn serialize_event(&self, event: &EventRef<'_>) -> Result<String> {
        serialize_event(&self.state_dir(), event)
    }

    pub(super) fn record(&self, event: &EventRef<'_>) -> Result<()> {
        let line = self.serialize_event(event)?;
        let reopen = match event {
            EventRef::Start { .. } => RunReopen::Reopen,
            EventRef::End { .. } => RunReopen::Keep,
        };
        self.record_serialized(&line, reopen)
    }

    pub(super) fn record_serialized(&self, line: &str, reopen: RunReopen) -> Result<()> {
        let dir = self.state_dir();
        let _lock = lock(&dir)?;
        let Some(mut run) = read_run_file(&dir)? else {
            return Err(self.no_run());
        };
        if reopen == RunReopen::Reopen {
            // A test that starts after the run was finalized takes the run up again.
            run.finalized_at = None;
        }
        append_event_line(&dir, line)?;
        run.updated_at = now_string();
        let snapshot = fold(&run, &read_events(&dir)?, &self.state.root);
        let written = self.write_outputs(&snapshot);
        merge_warnings(&mut run.warnings, written.warnings);
        write_run_file(&dir, &run)
    }

    fn no_run(&self) -> SeleniumBaseError {
        SeleniumBaseError::invalid_config(format!(
            "there is no test run in {} (looked for {}); the folder was removed during the run",
            self.state.root.display(),
            self.state_dir().join(RUN_FILE).display()
        ))
    }

    /// The run as it stands.
    ///
    /// # Errors
    ///
    /// Returns an error if the run's files cannot be read.
    pub fn snapshot(&self) -> Result<RunSnapshot> {
        let dir = self.state_dir();
        let _lock = lock(&dir)?;
        let Some(run) = read_run_file(&dir)? else {
            return Err(self.no_run());
        };
        Ok(fold(&run, &read_events(&dir)?, &self.state.root))
    }

    /// Runs [`finalize`](Self::finalize) on Tokio's blocking pool.
    pub(crate) async fn finalize_async(&self) -> Result<FinalizeOutcome> {
        let run = self.clone();
        tokio::task::spawn_blocking(move || run.finalize())
            .await
            .sb_context("test run finalize task failed")?
    }

    /// Finishes the run: [`finalize`](Self::finalize), then, when
    /// `with_db_reporting` is on, notes a warning that the `turso` feature
    /// is disabled.
    ///
    /// # Errors
    ///
    /// As [`finalize`](Self::finalize).
    #[cfg(not(feature = "turso"))]
    pub async fn finish(&self) -> Result<RunFinish> {
        let mut outcome = self.finalize_async().await?;
        if self.state.settings.with_db_reporting {
            outcome.warnings.push(
                "with_db_reporting is on, but seleniumbase-rs was built without the \"turso\" \
                 feature; add features = [\"turso\"] to its dependency"
                    .to_owned(),
            );
        }
        Ok(RunFinish { outcome })
    }

    pub(super) fn write_console(&self, text: &str) {
        (self.state.console)(text);
    }

    /// Ends the run: tests that started and never ended become unreported, the
    /// outputs are written a last time, and the logs are archived when asked
    /// and empty folders removed.
    ///
    /// It can be called again, and a test that starts after it re-opens the
    /// run.
    ///
    /// # Errors
    ///
    /// Returns an error if the run's files cannot be read or written. A
    /// report that cannot be written is a warning in the outcome instead.
    pub fn finalize(&self) -> Result<FinalizeOutcome> {
        let dir = self.state_dir();
        let _lock = lock(&dir)?;
        let Some(mut run) = read_run_file(&dir)? else {
            return Err(self.no_run());
        };
        run.finalized_at.get_or_insert_with(now_string);
        run.updated_at = now_string();
        let snapshot = fold(&run, &read_events(&dir)?, &self.state.root);
        let written = self.write_outputs(&snapshot);
        merge_warnings(&mut run.warnings, written.warnings);
        let mut archived = None;
        if (run.settings.archive_logs || self.state.settings.archive_logs) && !run.archived {
            match archive_logs_if_set(&self.state.root, OldFiles::Archive) {
                Ok(Some(target)) => {
                    for name in [RUN_FILE, RESULTS_FILE] {
                        let src = dir.join(name);
                        if let Err(error) = fs::copy(&src, target.join(name))
                            && error.kind() != io::ErrorKind::NotFound
                        {
                            tracing::warn!(%error, file = %src.display(), "could not archive run state file");
                        }
                    }
                    run.archived = true;
                    archived = Some(target);
                }
                Ok(None) => {}
                Err(error) => {
                    let warning = format!("archived_logs: {error}");
                    merge_warnings(&mut run.warnings, vec![warning]);
                }
            }
        }
        if let Err(error) = clear_empty_logs(&self.state.root) {
            let warning = format!("latest_logs: {error}");
            merge_warnings(&mut run.warnings, vec![warning]);
        }
        write_run_file(&dir, &run)?;
        Ok(FinalizeOutcome {
            summary: snapshot.summary(),
            dashboard: written.dashboard.clone(),
            html: written.html.or_else(|| {
                // A report in the dashboard's file is that file, as the final page.
                let same_file = self.state.settings.html.as_ref().is_some_and(|file| {
                    self.state.root.join(file) == self.state.root.join(DASHBOARD_FILE)
                });
                written.dashboard.filter(|_| same_file)
            }),
            junit_xml: written.junit_xml,
            archived,
            logs_dir: self.logs_dir(),
            warnings: run.warnings,
        })
    }
}

/// Adds the warnings of `new` that `warnings` does not have yet.
pub(super) fn merge_warnings(warnings: &mut Vec<String>, new: Vec<String>) {
    for warning in new {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
}
