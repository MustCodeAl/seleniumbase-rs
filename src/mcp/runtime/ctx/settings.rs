//! Server profiles, session closing trait, and operator settings.

use std::path::{Component, Path, PathBuf};

use crate::config::plugins::PluginSelection;
use crate::error::SeleniumBaseError;
use crate::mcp::tool::ToolError;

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
