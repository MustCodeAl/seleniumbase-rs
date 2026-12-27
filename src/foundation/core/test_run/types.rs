use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use serde::{Deserialize, Serialize};

#[cfg(feature = "turso")]
use crate::core::report_helper::RunId;
pub use crate::core::report_helper::{FinishedTest, RunSink};
use crate::core::report_helper::{
    ReportSummary, RunSnapshot, TestResult, TestStatus, write_atomically,
};
use crate::error::{Result, ResultExt, SeleniumBaseError};

/// The folder under a run's root where its state is kept.
pub const RUN_DIR: &str = ".sbrs_run";
/// The file name of the dashboard, under the run's root.
pub const DASHBOARD_FILE: &str = "dashboard.html";
/// The title of a dashboard that has none of its own.
pub const DEFAULT_TITLE: &str = "SeleniumBase Dashboard \u{1F4CA}";

pub(super) const RUN_FILE: &str = "run.json";
pub(super) const RESULTS_FILE: &str = "results.jsonl";
const LOCK_FILE: &str = "lock";
/// The version of the `run.json` and `results.jsonl` formats.
const FORMAT_VERSION: u32 = 1;
/// How recently a run must have changed for a process with no key to join it.
pub(super) const RECENT_SECONDS: i64 = 120;
/// How long a run keyed by a process id may sit unchanged and still be joined by
/// a process with that id. Process ids are reused; a test run that quiet is over.
pub(super) const PPID_REUSE_SECONDS: i64 = 6 * 60 * 60;

/// Where a recorder prints (the `=> Fail Page: <url>` line). A boxed closure, because the run stores it.
pub type Console = Arc<dyn Fn(&str) + Send + Sync>;

pub(super) fn stderr_console() -> Console {
    Arc::new(|text: &str| {
        if let Err(error) = io::stderr().write_all(text.as_bytes()) {
            tracing::debug!(%error, "could not write console output to stderr");
        }
    })
}

/// What a run writes and keeps: the `[report]` table of the settings file.
///
/// Configures reports, evidence and the results database (`Settings::report`). The `SB_*` variables
/// of its fields are read once by `Settings::load`; [`from_settings`](Self::from_settings) only
/// chooses the results database. It is saved in `run.json`.
///
/// | Field | Variable |
/// |---|---|
/// | `dashboard` | `SB_DASHBOARD` |
/// | `dash_title` | `SB_DASH_TITLE` |
/// | `html` | `SB_HTML` |
/// | `junit_xml` | `SB_JUNIT_XML` |
/// | `archive_logs` | `SB_ARCHIVE_LOGS` |
/// | `list_fail_page` | `SB_LIST_FAIL_PAGE` |
/// | `save_screenshot` | `SB_SAVE_SCREENSHOT` |
/// | `no_screenshot` | `SB_NO_SCREENSHOT` |
/// | `allure_dir` | `SB_ALLURE_DIR` |
/// | `with_db_reporting` | `SB_WITH_DB_REPORTING` |
/// | `db` | `SB_REPORT_DB` |
/// | `database_env` | `SB_DATABASE_ENV` |
///
/// The options that are also options of `sbrs test` (everything but `db`, `databases`) are rows
/// of the option table of `config::test_options`. A settings
/// file writes them in `[report]`; the `[test]` table still reads the keys it held before the
/// report moved here (`html`, `dashboard`, `databases`, ...).
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the independent report switches from Settings::report and run.json"
)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportSettings {
    /// Write the live dashboard (`dashboard.html`) (`SB_DASHBOARD`).
    pub dashboard: bool,
    /// The dashboard's title; `_` stands for a space (`SB_DASH_TITLE`).
    pub dash_title: Option<String>,
    /// Write an HTML report to this file (`SB_HTML`).
    pub html: Option<PathBuf>,
    /// Write a `JUnit` XML report to this file (`SB_JUNIT_XML`).
    pub junit_xml: Option<PathBuf>,
    /// Write Allure results to this folder (`SB_ALLURE_DIR`).
    pub allure_dir: Option<PathBuf>,
    /// Keep the logs of the run in `archived_logs/` instead of deleting them
    /// (`SB_ARCHIVE_LOGS`).
    pub archive_logs: bool,
    /// Keep the old `downloaded_files/` in `archived_files/` (`SB_ARCHIVE_DOWNLOADS`).
    pub archive_downloads: bool,
    /// Print `=> Fail Page: <url>` after a failing test (`SB_LIST_FAIL_PAGE`). A run saved by
    /// an earlier version wrote it as `list_fail_pages`.
    #[serde(alias = "list_fail_pages")]
    pub list_fail_page: bool,
    /// Save a screenshot of every test, not only of failures (`SB_SAVE_SCREENSHOT`).
    pub save_screenshot: bool,
    /// Save no screenshot of a failure. It wins over `save_screenshot`
    /// (`SB_NO_SCREENSHOT`).
    pub no_screenshot: bool,
    /// Record the run in the results database when it is finalized
    /// (`SB_WITH_DB_REPORTING`).
    pub with_db_reporting: bool,
    /// Which results database of `databases` to use (`SB_DATABASE_ENV`).
    pub database_env: Option<String>,
    /// The results database; `reports/results.db` when unset (`SB_REPORT_DB`).
    pub db: Option<PathBuf>,
    /// The results databases by environment name (`[report.databases]`).
    pub databases: BTreeMap<String, PathBuf>,
    /// Upload the logs of each test to S3 (`SB_WITH_S3_LOGGING`).
    pub with_s3_logging: bool,
}

impl ReportSettings {
    /// The dashboard's title: `dash_title` with its underscores read as
    /// spaces, or [`DEFAULT_TITLE`].
    #[must_use]
    pub fn title(&self) -> String {
        self.dash_title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .map_or_else(|| DEFAULT_TITLE.to_owned(), |title| title.replace('_', " "))
    }

    /// The results database: `db`, then the entry for `database_env` in
    /// `databases`, or `reports/results.db`.
    #[must_use]
    pub fn db_path(&self) -> PathBuf {
        self.db
            .clone()
            .or_else(|| {
                self.database_env
                    .as_deref()
                    .and_then(|name| self.databases.get(name).cloned())
            })
            .unwrap_or_else(|| PathBuf::from("reports/results.db"))
    }

    /// Opens a [`ResultStorePlugin`](crate::plugins::reports::ResultStorePlugin)
    /// under `root` when `with_db_reporting` is enabled, starting a run with
    /// [`title`](Self::title) and `database_env`.
    ///
    /// Returns `Ok(None)` when `with_db_reporting` is `false`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if the database parent
    /// directory cannot be created, or
    /// [`ErrorKind::Database`](crate::ErrorKind::Database) if the database
    /// cannot be opened or the run row cannot be inserted.
    #[cfg(feature = "turso")]
    pub async fn result_store_plugin_in(
        &self,
        root: impl AsRef<Path>,
    ) -> Result<Option<crate::plugins::reports::ResultStorePlugin>> {
        self.result_store_plugin_in_inner(root.as_ref()).await
    }

    #[cfg(feature = "turso")]
    pub(crate) async fn open_result_store_in(
        &self,
        root: &Path,
    ) -> Result<Option<(crate::storage::ResultStore, crate::storage::RunId)>> {
        if !self.with_db_reporting {
            return Ok(None);
        }
        let path = root.join(self.db_path());
        if let Some(parent) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            tokio::fs::create_dir_all(parent).await?;
        }
        let store = crate::storage::ResultStore::open(&path).await?;
        let mut info = crate::storage::RunInfo::new(self.title());
        if let Some(environment) = self
            .database_env
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            info = info.environment(environment);
        }
        let run = store.start_run(&info).await?;
        Ok(Some((store, run)))
    }

    #[cfg(feature = "turso")]
    async fn result_store_plugin_in_inner(
        &self,
        root: &Path,
    ) -> Result<Option<crate::plugins::reports::ResultStorePlugin>> {
        Ok(self
            .open_result_store_in(root)
            .await?
            .map(|(store, run)| crate::plugins::reports::ResultStorePlugin::new(store, run)))
    }

    /// Attaches a [`ResultStorePlugin`](crate::plugins::reports::ResultStorePlugin)
    /// to `plugins` when `with_db_reporting` is enabled, returning `plugins`
    /// unchanged when disabled.
    ///
    /// # Errors
    ///
    /// As [`result_store_plugin_in`](Self::result_store_plugin_in).
    #[cfg(feature = "turso")]
    pub async fn attach_result_store(
        &self,
        root: impl AsRef<Path>,
        plugins: crate::plugins::observer::Plugins,
    ) -> Result<crate::plugins::observer::Plugins> {
        match self.result_store_plugin_in(root).await? {
            Some(plugin) => Ok(plugins.with(plugin)),
            None => Ok(plugins),
        }
    }
}

/// Which processes belong to one run.
///
/// A process whose key equals the key of the run on disk joins it. A key made
/// by [`recent`](Self::recent) joins a run that is not finished and changed in
/// the last two minutes, which is the best that can be done on a platform where
/// a process cannot tell which process started it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RunKey(Option<String>);

impl RunKey {
    /// Creates an explicit key so separate test processes coordinate inside the same run directory.
    #[must_use]
    pub fn new(key: impl Into<String>) -> Self {
        Self(Some(key.into()))
    }

    /// The key that joins a recent run that is not finished.
    #[must_use]
    pub fn recent() -> Self {
        Self(None)
    }

    /// The key of the calling process, from the first of these that applies:
    /// `SB_RUN_ID`, `NEXTEST_RUN_ID`, the id of the parent process (Unix only:
    /// it is the `cargo test` process for every test binary it starts), or
    /// [`recent`](Self::recent).
    #[must_use]
    pub fn detect() -> Self {
        let var = |name: &str| std::env::var(name).ok();
        Self::from_sources(
            var("SB_RUN_ID").as_deref(),
            var("NEXTEST_RUN_ID").as_deref(),
            parent_process(),
        )
    }

    /// The key from the three sources, in order. A blank value counts as
    /// missing.
    #[must_use]
    pub(crate) fn from_sources(
        sb_run_id: Option<&str>,
        nextest: Option<&str>,
        parent: Option<u32>,
    ) -> Self {
        fn present(value: Option<&str>) -> Option<&str> {
            value.map(str::trim).filter(|v| !v.is_empty())
        }
        if let Some(id) = present(sb_run_id) {
            Self::new(id)
        } else if let Some(id) = present(nextest) {
            Self::new(format!("nextest-{id}"))
        } else if let Some(pid) = parent {
            Self::new(format!("cargo-ppid-{pid}"))
        } else {
            Self::recent()
        }
    }

    /// The key as text, or `None` for [`recent`](Self::recent).
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        self.0.as_deref()
    }
}

#[cfg_attr(
    unix,
    expect(clippy::unnecessary_wraps, reason = "non-unix targets return None")
)]
fn parent_process() -> Option<u32> {
    #[cfg(unix)]
    {
        Some(std::os::unix::process::parent_id())
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// `run.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct RunFile {
    pub(super) v: u32,
    pub(super) key: String,
    pub(super) title: String,
    pub(super) started_at: String,
    pub(super) updated_at: String,
    pub(super) finalized_at: Option<String>,
    pub(super) archived: bool,
    pub(super) settings: ReportSettings,
    pub(super) warnings: Vec<String>,
}

/// One line of `results.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Line {
    pub(super) v: u32,
    #[serde(flatten)]
    pub(super) event: Event,
}

#[derive(Serialize)]
struct LineRef<'a> {
    v: u32,
    #[serde(flatten)]
    event: &'a EventRef<'a>,
}

/// Borrowed event payload serialized into `results.jsonl` without cloning owned fields.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(super) enum EventRef<'a> {
    Start {
        id: &'a str,
        display: &'a str,
        suite: &'a str,
        pid: u32,
        at: &'a str,
    },
    End {
        id: &'a str,
        result: &'a TestResult,
        #[serde(skip_serializing_if = "Option::is_none")]
        browser: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        driver: Option<&'a str>,
        at: &'a str,
    },
}

/// Whether recording an event clears `finalized_at` on `run.json`.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum RunReopen {
    Reopen,
    Keep,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(super) enum Event {
    /// A test started.
    Start {
        id: String,
        display: String,
        suite: String,
        pid: u32,
        at: String,
    },
    /// Recorded once per finished attempt with its verdict, browser metadata, and optional failure snapshot.
    End {
        id: String,
        result: Box<TestResult>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        browser: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        driver: Option<String>,
        at: String,
    },
}

/// Just the version of a file or a line, to refuse a newer format before
/// reading the rest.
#[derive(Deserialize)]
struct Version {
    v: u32,
}

pub(super) fn now_string() -> String {
    ZonedDateTime::now()
        .strftime("%Y-%m-%dT%H:%M:%S%.3f%:z")
        .to_string()
}

pub(super) fn parse_time(text: &str) -> ZonedDateTime {
    match text.parse::<Timestamp>() {
        Ok(ts) => ts,
        Err(error) => {
            tracing::debug!(%error, text, "unreadable run timestamp; falling back to now");
            Timestamp::now()
        }
    }
    .to_zoned_datetime(TimeZone::system())
}

/// The whole seconds since `text`, a time [`now_string`] wrote; a text that cannot be read counts
/// as now.
pub(super) fn seconds_since(text: &str) -> i64 {
    Timestamp::now()
        .duration_since(parse_time(text).timestamp())
        .as_secs()
}

pub(super) fn io_error(what: &str, path: &Path, error: &io::Error) -> SeleniumBaseError {
    SeleniumBaseError::from(io::Error::new(
        error.kind(),
        format!("{what} {}: {error}", path.display()),
    ))
}

fn too_new(path: &Path, version: u32) -> SeleniumBaseError {
    SeleniumBaseError::invalid_config(format!(
        "{} is in format {version}, which this seleniumbase-rs (format {FORMAT_VERSION}) cannot \
         read; upgrade it or delete the folder {}",
        path.display(),
        path.parent().unwrap_or(path).display()
    ))
}

pub(super) fn read_run_file(dir: &Path) -> Result<Option<RunFile>> {
    let path = dir.join(RUN_FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error("cannot read", &path, &error)),
    };
    let broken = |error: serde_json::Error| {
        SeleniumBaseError::invalid_config(format!(
            "{} is not a run file ({error}); delete the folder {} to start a new run",
            path.display(),
            dir.display()
        ))
    };
    let version: Version = serde_json::from_str(&text).map_err(broken)?;
    if version.v > FORMAT_VERSION {
        return Err(too_new(&path, version.v));
    }
    serde_json::from_str(&text).map(Some).map_err(broken)
}

pub(super) fn write_run_file(dir: &Path, run: &RunFile) -> Result<()> {
    let path = dir.join(RUN_FILE);
    let text = serde_json::to_string(run).sb_context(format!("cannot write {}", path.display()))?;
    write_atomically(&path, text.as_bytes())
        .map_err(|error| io_error("cannot write", &path, &error))
}

pub(super) fn read_events(dir: &Path) -> Result<Vec<Line>> {
    let path = dir.join(RESULTS_FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error("cannot read", &path, &error)),
    };
    let mut events = Vec::new();
    for (number, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(Version { v }) = serde_json::from_str(line)
            && v > FORMAT_VERSION
        {
            return Err(too_new(&path, v));
        }
        match serde_json::from_str::<Line>(line) {
            Ok(event) => events.push(event),
            // A process killed in the middle of a write leaves half a line.
            Err(error) => {
                tracing::warn!(%error, line = number + 1, path = %path.display(), "a result line was skipped");
            }
        }
    }
    Ok(events)
}

pub(super) fn serialize_event(dir: &Path, event: &EventRef<'_>) -> Result<String> {
    let path = dir.join(RESULTS_FILE);
    let mut text = serde_json::to_string(&LineRef {
        v: FORMAT_VERSION,
        event,
    })
    .sb_context(format!("cannot write {}", path.display()))?;
    text.push('\n');
    Ok(text)
}

pub(super) fn append_event_line(dir: &Path, line: &str) -> Result<()> {
    let path = dir.join(RESULTS_FILE);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|error| io_error("cannot open", &path, &error))?;
    // One write, so a line is never split between two processes.
    file.write_all(line.as_bytes())
        .map_err(|error| io_error("cannot write", &path, &error))
}

/// Takes the exclusive lock of the run in `dir`; it is released when the
/// returned file is dropped.
pub(super) fn lock(dir: &Path) -> Result<fs::File> {
    fs::create_dir_all(dir).map_err(|error| io_error("cannot create", dir, &error))?;
    let path = dir.join(LOCK_FILE);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|error| io_error("cannot open", &path, &error))?;
    file.lock()
        .map_err(|error| io_error("cannot lock", &path, &error))?;
    Ok(file)
}

/// The events folded into one result per test, in the order the tests first
/// started. A test that started and has not ended is untested, or unreported
/// once the run is finalized.
pub(super) fn fold(run: &RunFile, events: &[Line], root: &Path) -> RunSnapshot {
    struct Row {
        display: String,
        result: Option<TestResult>,
    }
    let finished = run.finalized_at.is_some();
    let mut order: Vec<String> = Vec::new();
    let mut rows: HashMap<String, Row> = HashMap::new();
    for line in events {
        match &line.event {
            Event::Start { id, display, .. } => {
                if !rows.contains_key(id) {
                    order.push(id.clone());
                }
                let row = rows.entry(id.clone()).or_insert_with(|| Row {
                    display: display.clone(),
                    result: None,
                });
                // A rerun starts again: the earlier result stands aside.
                row.display.clone_from(display);
                row.result = None;
            }
            Event::End { id, result, .. } => {
                if !rows.contains_key(id) {
                    order.push(id.clone());
                }
                let row = rows.entry(id.clone()).or_insert_with(|| Row {
                    display: result.name.clone(),
                    result: None,
                });
                row.result = Some(TestResult::clone(result));
            }
        }
    }
    let results = order
        .iter()
        .filter_map(|id| rows.remove(id))
        .map(|row| match row.result {
            Some(result) => result,
            None if finished => TestResult::new(
                row.display,
                TestStatus::Unreported,
                0.0,
                "the test did not finish",
            ),
            None => TestResult::new(row.display, TestStatus::Untested, 0.0, ""),
        })
        .collect();
    RunSnapshot {
        title: run.title.clone(),
        started_at: parse_time(&run.started_at),
        updated_at: parse_time(&run.updated_at),
        finished,
        results,
        root: root.to_path_buf(),
    }
}

/// What [`TestRun::finalize`](super::TestRun::finalize) did.
#[derive(Debug, Clone)]
pub struct FinalizeOutcome {
    /// The counts of the finished run.
    pub summary: ReportSummary,
    /// The dashboard that was written, if the run has one.
    pub dashboard: Option<PathBuf>,
    /// The HTML report that was written, if the run has one.
    pub html: Option<PathBuf>,
    /// The `JUnit` XML that was written, if the run has one.
    pub junit_xml: Option<PathBuf>,
    /// The folder the logs were archived to, if they were.
    pub archived: Option<PathBuf>,
    /// The folder with the logs of the run.
    pub logs_dir: PathBuf,
    /// What could not be done, in words for a person. The run's own result
    /// does not change.
    pub warnings: Vec<String>,
}

/// What [`TestRun::finish`](super::TestRun::finish) did.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct RunFinish {
    /// What finalizing the run did; a database that could not be written is
    /// one of its warnings.
    pub outcome: FinalizeOutcome,
    /// The number of the run in the results database, when
    /// `with_db_reporting` wrote it.
    #[cfg(feature = "turso")]
    pub database_run: Option<RunId>,
}

/// The files one rewrite of the outputs produced.
#[derive(Default)]
pub(super) struct Written {
    pub(super) dashboard: Option<PathBuf>,
    pub(super) html: Option<PathBuf>,
    pub(super) junit_xml: Option<PathBuf>,
    pub(super) warnings: Vec<String>,
}

impl RunFinish {
    #[cfg(feature = "turso")]
    pub(crate) fn from_parts(outcome: FinalizeOutcome, database_run: Option<RunId>) -> Self {
        Self {
            outcome,
            database_run,
        }
    }
}
