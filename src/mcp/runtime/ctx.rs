//! Operator settings, server profiles, tool definitions and per-call context.

use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use rmcp::model::Tool;
use serde_json::{Map, Value};
use tokio::sync::{Mutex, OwnedMappedMutexGuard, OwnedMutexGuard};

use super::journal::{CallRecord, Journal};
use super::progress::Progress;
use super::refs::{RefEntry, RefFuture, RefTable};
use super::schema::Schema;
use super::tool::{Args, Effect, Output, ToolError};
use crate::config::plugins::PluginSelection;
use crate::error::SeleniumBaseError;

/// Environment variable naming the directory tools write files into.
pub const OUTPUT_DIR_VAR: &str = "SB_MCP_OUTPUT_DIR";

/// The variable that names the browser executable every `start_browser` of the
/// Pure CDP server spawns; unset, the installed Chrome (or Chromium) is used.
/// The operator's choice: no tool argument may name a program to run.
pub(crate) const BROWSER_BINARY_VAR: &str = "SB_CHROME_BIN";

/// The executable [`BROWSER_BINARY_VAR`] names, if it is set and not empty.
pub(crate) fn browser_binary_from_env() -> Option<PathBuf> {
    std::env::var_os(BROWSER_BINARY_VAR)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

const DEFAULT_OUTPUT_DIR: &str = "mcp_output";

/// Which server to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Profile {
    /// The Pure CDP engine: no WebDriver.
    Cdp,
    /// WebDriver with the `Driver()` toolset.
    Driver,
    /// WebDriver with the broader `SB()` toolset and the stealth tools.
    Sb,
    /// No browser: tools for developing with the library, using `sbrs` and
    /// diagnosing problems. Load it next to one of the others.
    Dev,
}

impl Profile {
    /// Every profile, in the order they are documented.
    pub const ALL: [Self; 4] = [Self::Cdp, Self::Driver, Self::Sb, Self::Dev];

    /// The name used on the command line.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Cdp => "cdp",
            Self::Driver => "driver",
            Self::Sb => "sb",
            Self::Dev => "dev",
        }
    }
}

impl std::str::FromStr for Profile {
    type Err = SeleniumBaseError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|profile| profile.name() == name)
            .ok_or_else(|| {
                let known: Vec<_> = Self::ALL.iter().map(|profile| profile.name()).collect();
                SeleniumBaseError::parse(
                    name,
                    format!("an MCP server profile: {}", known.join(", ")),
                )
            })
    }
}

/// A browser session the server owns and must release on shutdown.
pub trait Closeable: Send + 'static {
    /// Releases the session, ignoring failures: the server is going away.
    fn close(self) -> impl Future<Output = ()> + Send;
}

/// What the operator of the server decides: where tools may write files, and
/// which plugins every browser the server starts gets.
///
/// A model-supplied file name must never reach outside the output directory,
/// so every output path is built here and nowhere else. The plugins are the
/// operator's choice (`sbrs-mcp --plugin`): no tool argument adds one.
#[derive(Debug, Clone)]
pub struct Settings {
    output_dir: PathBuf,
    plugins: PluginSelection,
    browser_binary: Option<PathBuf>,
}

impl Settings {
    /// Writes into `output_dir`, and starts browsers without plugins.
    #[must_use]
    pub fn new(output_dir: impl Into<PathBuf>) -> Self {
        Self {
            output_dir: output_dir.into(),
            plugins: PluginSelection::new(),
            browser_binary: None,
        }
    }

    /// Starts building settings that write into `./mcp_output` and start
    /// browsers without plugins or a browser executable of the operator's.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::mcp::Settings;
    ///
    /// let settings = Settings::builder()
    ///     .output_dir("out")
    ///     .browser_binary("/opt/browsers/chrome")
    ///     .build();
    /// assert!(settings.output_dir().ends_with("out"));
    /// assert!(settings.browser_binary().is_some());
    /// ```
    pub fn builder() -> SettingsBuilder {
        SettingsBuilder {
            settings: Self::new(DEFAULT_OUTPUT_DIR),
        }
    }

    /// Starts building from these settings, to change some of them (what
    /// [`from_env`](Self::from_env) read, for one).
    pub fn into_builder(self) -> SettingsBuilder {
        SettingsBuilder { settings: self }
    }

    /// The plugins every browser the server starts gets.
    #[must_use]
    pub fn plugin_selection(&self) -> &PluginSelection {
        &self.plugins
    }

    /// The browser executable the operator chose, if any.
    #[must_use]
    pub fn browser_binary(&self) -> Option<&Path> {
        self.browser_binary.as_deref()
    }

    /// Reads [`OUTPUT_DIR_VAR`] (falling back to `./mcp_output`) and `BROWSER_BINARY_VAR`.
    #[must_use]
    pub fn from_env() -> Self {
        let dir = std::env::var_os(OUTPUT_DIR_VAR)
            .map_or_else(|| PathBuf::from(DEFAULT_OUTPUT_DIR), PathBuf::from);
        Self {
            browser_binary: browser_binary_from_env(),
            ..Self::new(dir)
        }
    }

    /// The directory output goes to.
    #[must_use]
    pub fn output_dir(&self) -> &Path {
        &self.output_dir
    }

    /// The path for `file`, optionally inside the sub-folder `folder`.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::Refused`] if either part is absolute or climbs out
    /// of the output directory, or if `file` is empty.
    pub fn output_path(&self, folder: Option<&str>, file: &str) -> Result<PathBuf, ToolError> {
        let mut path = self.output_dir.clone();
        if let Some(folder) = folder.filter(|folder| !folder.is_empty()) {
            path.push(confined(folder, "folder")?);
        }
        if file.is_empty() {
            return Err(ToolError::Refused("the file name is empty".to_owned()));
        }
        path.push(confined(file, "file name")?);
        Ok(path)
    }

    /// Where the cookie file called `requested` lives, and the name it is stored under.
    pub(crate) fn cookie_file(&self, requested: &str) -> Result<(PathBuf, String), ToolError> {
        let name = Path::new(requested)
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| ToolError::invalid("filename", "not a usable file name"))?;
        let name = if Path::new(name).extension().is_some_and(|ext| ext == "txt") {
            name.to_owned()
        } else {
            format!("{name}.txt")
        };
        let path = self.output_path(Some(crate::artifacts::SAVED_COOKIES_FOLDER), &name)?;
        Ok((path, name))
    }
}

/// Builds [`Settings`].
///
/// [`Settings::builder`] starts from the defaults,
/// [`Settings::into_builder`] from settings you hold (what
/// [`Settings::from_env`] read, for one). A setter takes the builder and gives
/// it back; [`build`](Self::build) returns the settings.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::config::plugins::PluginSelection;
/// use seleniumbase_rs::mcp::Settings;
///
/// let settings = Settings::from_env()
///     .into_builder()
///     .plugin_selection(PluginSelection::new().enable("shield"))
///     .build();
/// assert_eq!(settings.plugin_selection().enabled(), ["shield"]);
/// ```
#[derive(Debug, Clone)]
#[must_use = "a builder does nothing until `build` is called"]
pub struct SettingsBuilder {
    settings: Settings,
}

impl SettingsBuilder {
    /// Writes into `dir`.
    pub fn output_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.settings.output_dir = dir.into();
        self
    }

    /// Gives every browser the server starts the plugins `plugins` names
    /// (the `[plugins]` table, `SB_PLUGINS`, `--plugin` and `--plugin-opt`).
    ///
    /// A build without the feature `plugins` refuses a browser start when the
    /// selection is not empty; check it first with
    /// [`check_selection`](crate::cli::plugin_cmd::check_selection).
    pub fn plugin_selection(mut self, plugins: PluginSelection) -> Self {
        self.settings.plugins = plugins;
        self
    }

    /// Makes every browser the Pure CDP server starts the executable at `path`
    /// (`BROWSER_BINARY_VAR`). The operator's choice: no tool argument sets it.
    pub fn browser_binary(mut self, path: impl Into<PathBuf>) -> Self {
        self.settings.browser_binary = Some(path.into());
        self
    }

    /// Consumes the builder and returns the assembled server configuration.
    #[must_use]
    pub fn build(self) -> Settings {
        self.settings
    }
}

/// `relative` unchanged if it stays inside whatever directory it is joined to.
fn confined(relative: &str, what: &str) -> Result<PathBuf, ToolError> {
    let path = Path::new(relative);
    let stays_inside = path
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    if stays_inside {
        Ok(path.to_path_buf())
    } else {
        Err(ToolError::Refused(format!(
            "the {what} {relative:?} must be a relative path inside the output directory"
        )))
    }
}

/// Whether [`Ctx::start`] created the session or found one already running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Started {
    /// A new session was created.
    Created,
    /// A session already existed and was left as it is.
    AlreadyRunning,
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

    /// Resolves a cookie file inside the configured `saved_cookies/` directory.
    pub(crate) fn cookie_file(&self, requested: &str) -> Result<(PathBuf, String), ToolError> {
        self.settings.cookie_file(requested)
    }

    /// Records the text returned by `read_page_text` and builds its structured summary payload.
    pub(crate) fn record_page_text(&self, page: &Value) -> (String, Value) {
        self.refs().record_page_text(page)
    }

    /// Reads the cached text for `sbrs://page/text` or `sbrs://page/snapshot`.
    pub(crate) fn page_resource(&self, is_page_text: bool) -> (Option<String>, &'static str) {
        let table = self.refs();
        let (text, tool) = table.cached_resource(is_page_text);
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
        use_chromium: bool,
        browser: Option<crate::base::kind::Browser>,
    ) -> Result<crate::sb_cdp::LaunchOptions, ToolError> {
        if let Some(path) = self.settings.browser_binary() {
            if use_chromium {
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

/// The future a [`Probe`] returns: what the page looks like, or `None` when
/// there is no page to look at.
pub(crate) type ProbeFuture = Pin<Box<dyn Future<Output = Option<Value>> + Send>>;

/// Reads the page after a failed call, for the failure report. It is given
/// the selector the call was about, if any.
pub(crate) type Probe<S> = fn(Ctx<S>, Option<String>) -> ProbeFuture;

/// Looks in the page for the element of a ref. Set on a host with
/// `Host::with_refs`.
pub(crate) type RefVerify<S> = fn(Ctx<S>, RefEntry) -> RefFuture;

/// The future a tool handler returns. A boxed future, because handlers are stored as trait objects.
pub type ToolFuture = Pin<Box<dyn Future<Output = Result<Output, ToolError>> + Send>>;

type Handler<S> = Box<dyn Fn(Ctx<S>, Args) -> ToolFuture + Send + Sync>;

/// A tool: its description to clients, and what it does when called.
pub struct ToolDef<S> {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    effect: Effect,
    schema: Arc<Map<String, Value>>,
    handler: Handler<S>,
    output_schema: Option<Arc<Map<String, Value>>>,
    untrusted: bool,
}

impl<S> fmt::Debug for ToolDef<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToolDef")
            .field("name", &self.name)
            .field("effect", &self.effect)
            .finish_non_exhaustive()
    }
}

impl<S> ToolDef<S> {
    /// Defines a tool whose handler is an `async fn(Ctx<S>, Args)`.
    #[must_use]
    pub fn new<F, Fut>(
        name: &'static str,
        title: &'static str,
        description: &'static str,
        effect: Effect,
        schema: Schema,
        handler: F,
    ) -> Self
    where
        F: Fn(Ctx<S>, Args) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Output, ToolError>> + Send + 'static,
    {
        Self {
            name,
            title,
            description,
            effect,
            schema: schema.build(),
            handler: Box::new(move |ctx, args| Box::pin(handler(ctx, args))),
            output_schema: None,
            untrusted: false,
        }
    }

    /// The tool's name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// What the tool does to the world.
    #[must_use]
    pub fn effect(&self) -> Effect {
        self.effect
    }

    /// Declares the JSON Schema of the tool's structured result, which
    /// clients read as `outputSchema` in `tools/list`.
    ///
    /// A tool that declares a schema returns [`Output::Json`] with an object:
    /// that object is sent as the result's `structuredContent`. The root of
    /// a schema must be an object schema; one that is not a JSON object is
    /// ignored and logged. [`Schema`] stays the type of the input.
    #[must_use]
    pub fn declare_output_schema(mut self, schema: Value) -> Self {
        if let Value::Object(schema) = schema {
            self.output_schema = Some(Arc::new(schema));
        } else {
            tracing::error!(
                tool = self.name,
                "an output schema must be a JSON object; the tool declares none"
            );
        }
        self
    }

    /// Marks the tool's output as text taken from a page.
    ///
    /// What a page says can address the model as if it were an instruction.
    /// The result of an untrusted tool starts with a line that says the text
    /// below is data, and carries `_meta: {"sbrs/untrusted_content": true}`
    /// for clients that wrap or filter such content.
    #[must_use]
    pub fn untrusted(mut self) -> Self {
        self.untrusted = true;
        self
    }

    /// Whether the output is page text a client should not trust, see
    /// [`untrusted`](Self::untrusted).
    #[must_use]
    pub fn is_untrusted(&self) -> bool {
        self.untrusted
    }

    /// The JSON Schema of the structured result, if the tool declares one.
    #[must_use]
    pub fn output_schema(&self) -> Option<&Map<String, Value>> {
        self.output_schema.as_deref()
    }

    pub(crate) fn describe(&self) -> Tool {
        let mut tool = Tool::new(self.name, self.description, Arc::clone(&self.schema))
            .with_annotations(self.effect.annotations(self.title));
        tool.output_schema.clone_from(&self.output_schema);
        tool
    }

    pub(crate) fn call(&self, ctx: Ctx<S>, args: Args) -> ToolFuture {
        (self.handler)(ctx, args)
    }
}

/// `tools` with the ones called `names` marked [`untrusted`](ToolDef::untrusted):
/// the tools that return text a page wrote.
pub(crate) fn mark_untrusted<S>(tools: Vec<ToolDef<S>>, names: &[&str]) -> Vec<ToolDef<S>> {
    tools
        .into_iter()
        .map(|tool| {
            if names.contains(&tool.name()) {
                tool.untrusted()
            } else {
                tool
            }
        })
        .collect()
}
