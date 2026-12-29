//! Operator settings, server profiles, tool definitions and per-call context.

mod settings;
mod tool_def;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use tokio::sync::{Mutex, OwnedMappedMutexGuard, OwnedMutexGuard};

use super::journal::{CallRecord, Journal};
use super::progress::Progress;
use super::refs::RefTable;
use super::tool::ToolError;
use crate::config::plugins::PluginSelection;

pub use settings::{Closeable, OUTPUT_DIR_VAR, Profile, Settings, SettingsBuilder};
pub(crate) use tool_def::{Probe, ProbeFuture, RefVerify, mark_untrusted};
pub use tool_def::{ToolDef, ToolFuture};

/// Whether [`Ctx::start`] created the session or found one already running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Started {
    /// A new session was created.
    Created,
    /// A session already existed and was left as it is.
    AlreadyRunning,
}

/// Which cached page resource (`sbrs://page/text` vs `sbrs://page/snapshot`) to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageResourceKind {
    Text,
    Snapshot,
}

/// Whether `start_browser` requested Chromium explicitly or left the default browser selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChromiumPreference {
    Default,
    UseChromium,
}

/// A locked view of the running session.
///
/// Holding it keeps other tool calls waiting, which is what a single shared
/// browser needs: two clicks must not interleave. Access the active session
/// with [`inner`](Self::inner) or [`inner_mut`](Self::inner_mut).
pub struct Session<S> {
    guard: OwnedMappedMutexGuard<Option<S>, S>,
}

impl<S> Session<S> {
    /// Shared borrow of the active session.
    #[must_use]
    pub fn inner(&self) -> &S {
        &self.guard
    }

    /// Exclusive borrow of the active session.
    pub fn inner_mut(&mut self) -> &mut S {
        &mut self.guard
    }
}

impl<S> AsRef<S> for Session<S> {
    fn as_ref(&self) -> &S {
        self.inner()
    }
}

impl<S> AsMut<S> for Session<S> {
    fn as_mut(&mut self) -> &mut S {
        self.inner_mut()
    }
}

impl<S: fmt::Debug> fmt::Debug for Session<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.guard, f)
    }
}

/// What a tool handler gets: the shared session slot, the settings, and the
/// log of the calls made so far.
pub struct Ctx<S> {
    slot: Arc<Mutex<Option<S>>>,
    settings: Arc<Settings>,
    journal: Arc<std::sync::Mutex<Journal>>,
    progress: Progress,
    refs: Arc<std::sync::Mutex<RefTable>>,
}

impl<S> Clone for Ctx<S> {
    fn clone(&self) -> Self {
        Self {
            slot: Arc::clone(&self.slot),
            settings: Arc::clone(&self.settings),
            journal: Arc::clone(&self.journal),
            progress: self.progress.clone(),
            refs: Arc::clone(&self.refs),
        }
    }
}

impl<S> fmt::Debug for Ctx<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ctx")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

impl<S: Send + 'static> Ctx<S> {
    /// An empty slot: no browser yet.
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            slot: Arc::new(Mutex::new(None)),
            settings: Arc::new(settings),
            journal: Arc::default(),
            progress: Progress::default(),
            refs: Arc::default(),
        }
    }

    /// Adds a finished call to the log.
    pub(crate) fn record(&self, record: CallRecord) {
        crate::common::poison::locked(&self.journal).push(record);
    }

    /// The calls in the log, oldest first, and how many older ones were
    /// dropped to keep it bounded.
    pub(crate) fn calls(&self) -> (Vec<CallRecord>, usize) {
        let journal = crate::common::poison::locked(&self.journal);
        (journal.calls(), journal.dropped())
    }

    /// The refs of the last `page_snapshot`, and the page texts the
    /// `sbrs://page/...` resources serve.
    ///
    /// Do not hold the guard across an `.await`.
    pub(crate) fn refs(&self) -> std::sync::MutexGuard<'_, RefTable> {
        crate::common::poison::locked(&self.refs)
    }

    /// Where this call reports its progress.
    ///
    /// Reporting is always safe: without a client that asked for progress,
    /// [`Progress::report`] does nothing.
    #[must_use]
    pub fn progress(&self) -> Progress {
        self.progress.clone()
    }

    /// This context with `progress` as the report channel of one call.
    pub(crate) fn with_progress(&self, progress: Progress) -> Self {
        Self {
            progress,
            ..self.clone()
        }
    }

    /// Where tools may write files.
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Returns the configured output directory path.
    pub(crate) fn output_dir(&self) -> &Path {
        self.settings.output_dir()
    }

    /// Resolves a confined file path inside the configured output directory.
    pub(crate) fn output_path(
        &self,
        folder: Option<&str>,
        name: &str,
    ) -> Result<PathBuf, ToolError> {
        self.settings.output_path(folder, name)
    }

    /// Returns the configured output directory and a confined file path inside it.
    pub(crate) fn output_dir_and_path(&self, file: &str) -> Result<(PathBuf, PathBuf), ToolError> {
        Ok((
            self.settings.output_dir().to_path_buf(),
            self.settings.output_path(None, file)?,
        ))
    }

    /// Writes `bytes` to `path` confined inside the configured output directory.
    pub(crate) async fn write_output_file(
        &self,
        path: &Path,
        bytes: &[u8],
    ) -> Result<(), ToolError> {
        super::support::write_file(self.settings.output_dir(), path, bytes).await
    }

    /// Verifies `path` stays confined inside the configured output directory
    /// without following symlinks and creates missing parent directories.
    pub(crate) async fn ensure_confined_write_path(
        &self,
        path: &Path,
    ) -> Result<PathBuf, ToolError> {
        super::support::ensure_confined_write_path(self.settings.output_dir(), path).await
    }

    /// Resolves a cookie file inside the configured `saved_cookies/` directory.
    pub(crate) fn cookie_file(&self, requested: &str) -> Result<(PathBuf, String), ToolError> {
        self.settings.cookie_file(requested)
    }

    /// Records the text returned by `read_page_text` and builds its structured summary payload.
    pub(crate) fn record_page_text(&self, page: &Value) -> (String, Value) {
        self.refs().record_page_text(page)
    }

    /// Reads the cached text for `sbrs://page/text` or `sbrs://page/snapshot`.
    pub(crate) fn page_resource(&self, kind: PageResourceKind) -> (Option<String>, &'static str) {
        let table = self.refs();
        let (text, tool) = table.cached_resource(kind == PageResourceKind::Text);
        (text.map(str::to_owned), tool)
    }

    /// Lists configured plugins for the `list_plugins` tool.
    pub(crate) fn list_plugins(&self) -> String {
        crate::cli::plugin_cmd::list(self.settings.plugin_selection())
    }

    /// Returns detailed plugin information for `name`.
    pub(crate) fn plugin_info(&self, name: &str) -> Result<String, ToolError> {
        crate::cli::plugin_cmd::info(name, self.settings.plugin_selection())
            .map_err(|error| ToolError::invalid("name", format!("{error:#}")))
    }

    /// Runs `f` against the operator's configured plugin selection.
    pub(crate) fn with_plugins<R>(&self, f: impl FnOnce(&PluginSelection) -> R) -> R {
        f(self.settings.plugin_selection())
    }

    /// Applies the operator's browser executable and plugins to a CDP launch builder.
    pub(crate) fn configure_cdp_launch(
        &self,
        mut options: crate::sb_cdp::LaunchOptionsBuilder,
        chromium: ChromiumPreference,
        browser: Option<crate::base::kind::Browser>,
    ) -> Result<crate::sb_cdp::LaunchOptions, ToolError> {
        if let Some(path) = self.settings.browser_binary() {
            if chromium == ChromiumPreference::UseChromium {
                return Err(ToolError::invalid(
                    "use_chromium",
                    "the operator set the browser executable (SB_CHROME_BIN), so use_chromium \
                     cannot change it",
                ));
            }
            if browser.is_some() {
                return Err(ToolError::invalid(
                    "browser",
                    "the operator set the browser executable (SB_CHROME_BIN), so browser \
                     cannot change it",
                ));
            }
            options = options.executable_path(path);
        }
        let plugins = self.settings.plugin_selection();
        plugins.ensure_supported()?;
        #[cfg(feature = "plugins")]
        let options = options.plugin_selection(plugins);
        Ok(options.build()?)
    }

    /// Applies the operator's plugin selection to a WebDriver configuration builder.
    pub(crate) fn configure_webdriver_build(
        &self,
        builder: crate::browser::config::BrowserConfigBuilder,
    ) -> Result<crate::browser::config::BrowserConfig, ToolError> {
        let plugins = self.settings.plugin_selection();
        plugins.ensure_supported()?;
        #[cfg(feature = "plugins")]
        let builder = builder.plugin_selection(plugins);
        Ok(builder.build()?)
    }

    /// Runs `check` against the configured output directory and returns its display path alongside the check result.
    pub(crate) async fn with_output_dir<F, Fut, R>(&self, check: F) -> (String, R)
    where
        F: FnOnce(PathBuf) -> Fut,
        Fut: Future<Output = R>,
    {
        let dir = self.settings.output_dir().to_path_buf();
        let display = dir.display().to_string();
        (display, check(dir).await)
    }

    /// The running session, locked for the caller.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::NoBrowser`] if none has been started.
    pub async fn session(&self) -> Result<Session<S>, ToolError> {
        self.try_session().await.ok_or(ToolError::NoBrowser)
    }

    /// The running session, or `None` if there is not one.
    pub async fn try_session(&self) -> Option<Session<S>> {
        let guard = Arc::clone(&self.slot).lock_owned().await;
        OwnedMutexGuard::try_map(guard, Option::as_mut)
            .ok()
            .map(|guard| Session { guard })
    }

    /// Creates the session with `create` unless one is already running.
    ///
    /// The slot stays locked while `create` runs, so two racing calls cannot
    /// both launch a browser.
    ///
    /// # Errors
    ///
    /// Returns whatever `create` returns.
    pub async fn start<F>(&self, create: F) -> Result<Started, ToolError>
    where
        F: Future<Output = Result<S, ToolError>>,
    {
        let mut slot = self.slot.lock().await;
        if slot.is_some() {
            return Ok(Started::AlreadyRunning);
        }
        *slot = Some(create.await?);
        self.refs().clear();
        Ok(Started::Created)
    }

    /// Removes the session from the slot, leaving the server without one.
    pub async fn take(&self) -> Option<S> {
        self.refs().clear();
        self.slot.lock().await.take()
    }
}
