use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use crate::artifacts;
use crate::base::options::{BrowserSettings, SessionSettings};
use crate::base::plugins::{PLUGINS_ENV, PluginSelection};
use crate::base::run_settings::RunSettings;
use crate::base::test_settings::TestSettings;
use crate::config::env_vars::{EnvVars, Read};
use crate::config::layers::{self, Layer, Refused};
use crate::config::settings_file::SettingsFile;
use crate::core::test_run::{ReportSettings, RunKey, TestRun};
#[cfg(doc)]
use crate::error::ErrorKind;
use crate::error::{ResultExt, SeleniumBaseError};

/// The variable that names the fingerprint file to apply to every browser.
pub const FINGERPRINT_ENV: &str = "SB_FINGERPRINT";

/// The variable that names the page every browser opens first (Python's `--start-page`;
/// `--start-page`, `--url` and `--start_page` on `sbrs`).
pub const START_PAGE_ENV: &str = "SB_START_PAGE";

/// The variable that names the settings file to read instead of the global file of the
/// current folder (Python's `--settings-file`). A relative path is relative to the folder
/// the program runs in; `Settings::load` reads it.
pub const SETTINGS_FILE_ENV: &str = "SB_SETTINGS_FILE";

/// Directory name under the user configuration folder (`~/.config/seleniumbase-rs` or the
/// platform configuration directory) where user-level `sbase_config.toml` lives.
pub const USER_CONFIG_DIR_NAME: &str = "seleniumbase-rs";

/// Settings file names searched in a project or user configuration directory, in priority order.
const SETTINGS_FILE_NAMES: [&str; 3] = ["sbase_config.toml", ".sbase_config.toml", ".sbase_config"];

/// The `[fingerprint]` table of the settings file: which fingerprint file every browser
/// of the run presents (`SB_FINGERPRINT`, and `--fingerprint` on `sbrs`).
///
/// The file is the v2 `Fingerprint` JSON that `Fingerprint::save` and
/// `sbrs fingerprint capture` write. A relative path is relative to the folder the
/// program runs in. The command line wins over `SB_FINGERPRINT`, which wins over this
/// table.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::Settings;
///
/// let settings: Settings = toml::from_str(
///     r#"
///     headless = true
///
///     [fingerprint]
///     file = "profiles/real-chrome.json"
///     "#,
/// )?;
///
/// assert_eq!(
///     settings.fingerprint.file.as_deref(),
///     Some(std::path::Path::new("profiles/real-chrome.json"))
/// );
/// # Ok::<(), toml::de::Error>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FingerprintSettings {
    /// The fingerprint file to apply. `None` applies none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
}

impl FingerprintSettings {
    /// Whether no fingerprint file is named.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.file.is_none()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
/// Every setting of a run, in groups: what the browser starts, what a WebDriver session reads,
/// how the run behaves, the test data and debug modes, the reports, the fingerprint and the
/// plugins. `Settings` is what a settings file, the `SB_*` variables and the flags of `sbrs`
/// write; `to_browser_config` and
/// [`to_launch_options`](Self::to_launch_options) start a browser from it.
///
/// [`browser`](Self::browser), [`session`](Self::session) and [`run`](Self::run) are the very
/// types a [`BrowserConfig`](crate::BrowserConfig) holds, so a setting has one name in both. The
/// option table (`TEST_OPTIONS`) names the path of
/// each setting (`browser.proxy.server`, `session.grid.port`), its variable and its flag.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::Settings;
///
/// let mut settings = Settings::default();
/// settings.browser.headless = true;
/// settings.browser.proxy.server = Some("proxy.example.com:8080".to_owned());
/// settings.session.grid.port = Some(4445);
/// let config = settings.to_browser_config();
/// assert!(config.browser.headless);
/// ```
pub struct Settings {
    /// What both engines start: the browser, its window, proxy, profile and switches
    /// (`SB_BROWSER`, `SB_HEADLESS`, `SB_PROXY`, `SB_DARK_MODE`, ...). The file writes each
    /// setting as a flat key (`dark_mode = true`).
    pub browser: BrowserSettings,
    /// What only a WebDriver session reads: the driver mode, the server, the Grid, the reuse of
    /// browsers and the capabilities (`SB_MODE`, `SB_WEBDRIVER_URL`, `SB_SERVER`,
    /// `SB_REUSE_SESSION`, ...).
    pub session: SessionSettings,
    /// How a whole test run behaves: demo and slow mode, the default wait, the pauses, the
    /// highlights. It is the [`RunSettings`] of a `BaseCase` (feature `webdriver`) made from
    /// `to_browser_config`; the file may write each setting flat
    /// (`demo = true`) or in the table (`[run] demo_mode = true`).
    pub run: RunSettings,
    /// The `[test]` table: test data, debug modes, reruns and the number of threads.
    pub test: TestSettings,
    /// The `[report]` table, the one table of the reports, the evidence kept and the results
    /// database (`SB_HTML`, `SB_JUNIT_XML`, `SB_ALLURE_DIR`, `SB_DASHBOARD`, ...). The `[test]`
    /// table of a settings file still reads the report keys it held. See
    /// `ReportSettings::from_settings` for the results database.
    pub report: ReportSettings,
    /// The fingerprint file path (the `[fingerprint]` table, and `SB_FINGERPRINT`).
    /// Validate the configured path with [`check_fingerprint`](Self::check_fingerprint).
    #[serde(default, skip_serializing_if = "FingerprintSettings::is_empty")]
    pub fingerprint: FingerprintSettings,
    /// The browser plugins to turn on by name (the `[plugins]` table, and
    /// `SB_PLUGINS`, which replaces `enable`). A build without the feature
    /// `plugins` refuses a non-empty selection when it loads the settings. Turn
    /// it into plugins with `BrowserConfigBuilder::plugin_selection` or
    /// `LaunchOptionsBuilder::plugin_selection` (feature `plugins`).
    #[serde(default, skip_serializing_if = "PluginSelection::is_empty")]
    pub plugins: PluginSelection,
    /// The settings file the run reads (`SB_SETTINGS_FILE`, Python's `--settings-file`).
    /// It names the file, so it is never read from one.
    #[serde(skip)]
    pub settings_file: Option<PathBuf>,
}

/// The settings a command line asked for explicitly, and nothing else.
///
/// Each option is a pair of an `SB_*` variable and the text of its value, and there is one only
/// for an option the user passed. That
/// distinction matters: an option left at its default must not hide the value
/// from a config file or an `SB_*` variable, but an option that was passed
/// beats both: it is the highest layer of the settings. The same overrides can be applied to a
/// [`Settings`] directly
/// ([`try_apply`](Self::try_apply)) or handed to a child process, such as a test run,
/// as environment variables ([`env`](Self::env)).
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::config::settings::{Settings, SettingsOverrides};
///
/// let overrides = SettingsOverrides {
///     options: vec![("SB_HEADLESS", "true".to_owned()),
///         ("SB_PROXY", "proxy.example.com:8080".to_owned())],
///
/// };
///
/// let mut settings = Settings::default();
/// overrides.try_apply(&mut settings)?;
/// assert!(settings.browser.headless);
/// assert_eq!(settings.browser.proxy.server.as_deref(), Some("proxy.example.com:8080"));
///
/// let env = overrides.env();
/// assert!(env.contains(&("SB_HEADLESS", "true".to_owned())));
/// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
///
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsOverrides {
    /// The options, each as its `SB_*` variable and the text of its value (`--dark` is
    /// `("SB_DARK_MODE", "true")`, `--headed` is `("SB_HEADLESS", "false")`). They are read as the
    /// environment is read, so a blank value is no option and a value that does not parse is
    /// refused naming its variable and its flag; for one variable given twice, the last pair
    /// wins.
    pub options: Vec<(&'static str, String)>,
}

impl SettingsOverrides {
    /// The `SB_*` environment variables that carry these options to a child
    /// process, one for each option.
    ///
    /// A process that loads its settings with `Settings::load` sees them as
    /// the highest-priority overrides it can receive from outside. A proxy
    /// address may contain a password, so hand the result only to processes
    /// you trust with it.
    #[must_use]
    pub fn env(&self) -> Vec<(&'static str, String)> {
        self.options.clone()
    }
}

impl Settings {
    /// Creates settings with default values.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Checks what the values do not say by themselves: the window size.
    ///
    /// A browser, a mode and the rest are typed fields, refused where they are read.
    /// `from_file`, `load` and
    /// `from_env` call it, so a window with one side is an error there.
    /// Call it
    /// yourself on a `Settings` built by hand, before
    /// `to_browser_config`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] for a window width without a height
    /// (or the other way round)
    /// or one of zero pixels.
    pub fn validate(&self) -> Result<(), SeleniumBaseError> {
        // A lone side of the window is a size with a side of zero (`SB_WINDOW_WIDTH` read
        // before `SB_WINDOW_HEIGHT` may still come from a higher source).
        if let Some(size) = self.browser.window_size
            && (size.width == 0 || size.height == 0)
        {
            let side = |pixels: u32| (pixels > 0).then_some(pixels);
            return Err(SeleniumBaseError::invalid_config(format!(
                "window_width and window_height must both be set, and above zero: ({:?}, {:?})",
                side(size.width),
                side(size.height)
            )));
        }
        Ok(())
    }

    /// The fingerprint the `[fingerprint]` table or `SB_FINGERPRINT` names, read from its
    /// file; `None` when the settings name none.
    /// Checks that the fingerprint file the settings name, if any, exists and is a JSON object.
    ///
    /// Full fingerprint schema validation lives in `seleniumbase-rs-stealth`.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidConfig`] naming the file and the reason.
    pub fn check_fingerprint(&self) -> Result<(), SeleniumBaseError> {
        let Some(path) = self.fingerprint.file.as_deref() else {
            return Ok(());
        };
        let raw = fs::read_to_string(path).map_err(|error| {
            SeleniumBaseError::invalid_config(format!(
                "the fingerprint of the settings ({}): {error:#}",
                path.display()
            ))
            .with_source(error)
        })?;
        let parsed: serde_json::Value = serde_json::from_str(&raw).map_err(|error| {
            SeleniumBaseError::invalid_config(format!(
                "the fingerprint of the settings ({}): {error:#}",
                path.display()
            ))
            .with_source(error)
        })?;
        if !parsed.is_object() {
            return Err(SeleniumBaseError::invalid_config(format!(
                "the fingerprint of the settings ({}): expected a JSON object",
                path.display()
            )));
        }
        Ok(())
    }

    /// The settings of `layers`, the first layer lowest, deserialized.
    ///
    /// # Errors
    ///
    /// The figment error of the first value that is not a setting of its type; it carries the
    /// metadata of the layer the value came from and the path of the key.
    pub(crate) fn extract(
        layers: &[&crate::config::layers::Layer],
    ) -> Result<Self, Box<figment::Error>> {
        crate::config::layers::extract_with(layers, |settings: &mut Self, inputs| {
            settings.browser.switches.retain(|_, on| *on);
            settings.replay(inputs)
        })
    }

    /// Works out the settings that several variables write together from the variables of all the
    /// sources, each as the source nearest the top gave it.
    fn replay(&mut self, inputs: &crate::config::text::Inputs) -> Result<(), SeleniumBaseError> {
        use crate::config::text::{self, Given};

        let text = |variable: &str| match inputs.get(variable) {
            Some(Given::Text(text)) => Some(text.as_str()),
            _ => None,
        };
        let browser = &mut self.browser;
        let listed = text("SB_DISABLE_FEATURES");
        if listed.is_some() {
            browser.chromium.disable_features.clear();
        }
        match inputs.get("SB_CHROMIUM_ARG") {
            Some(Given::Text(switches)) => text::chromium_arg(browser, switches)?,
            Some(Given::Items(items)) => text::add_chromium_items(browser, items),
            None => {}
        }
        if let Some(list) = listed {
            text::disable_features(browser, list)?;
        }
        if let Some(on) = text("SB_XVFB") {
            text::xvfb(browser, on)?;
        }
        if let Some(size) = text("SB_XVFB_METRICS") {
            text::xvfb_metrics(browser, size)?;
        }
        let session = &mut self.session;
        if let Some(on) = text("SB_LOG_CDP_EVENTS") {
            text::log_cdp_events(session, on)?;
        }
        if let Some(on) = text("SB_UC_CDP_EVENTS") {
            text::uc_cdp_events(session, on)?;
        }
        Ok(())
    }
}

/// What `Settings::check` found.
#[derive(Debug)]
pub struct SettingsCheck {
    /// The settings file that was read: the one named, or the one found in the current
    /// folder. `None` when there is none.
    pub file: Option<PathBuf>,
    /// The settings: the file's, with the variables on top. A part that could not be read
    /// is at its default.
    pub settings: Settings,
    /// Everything `Settings::load_from` would refuse, in the order of the option table
    /// whichever source gave each (the first is the error `load_from` returns); empty
    /// when it would succeed.
    pub problems: Vec<SettingsProblem>,
}

pub use crate::config::layers::SettingsProblem;

/// The value that is the default of the setting at `path` of the serialized settings.
pub(crate) fn empty_at(path: &str) -> Option<figment::value::Value> {
    use crate::config::layers::{flag, no_items, nothing, probe_layer};

    [nothing(), no_items(), flag(/* on = */ false)]
        .into_iter()
        .find(|candidate| Settings::extract(&[&probe_layer(path, candidate.clone())]).is_ok())
}

impl ReportSettings {
    /// The settings of a run under `settings`, with the process environment
    /// on top.
    #[must_use]
    pub fn from_settings(settings: &Settings) -> Self {
        Self::from_settings_with(settings, |name| std::env::var(name).ok())
    }

    /// Like [`from_settings`](Self::from_settings), reading the variables
    /// `SB_HTML`, `SB_JUNIT_XML`, `SB_ALLURE_DIR` and `SB_REPORT_DB` from `var`.
    /// A blank value counts as unset.
    pub fn from_settings_with(settings: &Settings, var: impl Fn(&str) -> Option<String>) -> Self {
        let mut report = settings.report.clone();
        let chosen = var("SB_REPORT_DB")
            .filter(|value| !value.trim().is_empty())
            .map(|value| PathBuf::from(value.trim()))
            .or_else(|| report.db.clone())
            .or_else(|| {
                // `--database-env` picks one of the databases of the `[report.databases]` table.
                let name = report.database_env.as_ref()?;
                report.databases.get(name).cloned()
            });
        report.db = chosen;
        report
    }
}

/// The run of this process, or why it could not be made.
static CURRENT: OnceLock<std::result::Result<TestRun, Arc<SeleniumBaseError>>> = OnceLock::new();

fn absolute(root: PathBuf) -> std::io::Result<PathBuf> {
    if root.as_os_str().is_empty() {
        std::env::current_dir()
    } else {
        std::path::absolute(root)
    }
}

impl TestRun {
    /// The run of the calling process, made the first time it is asked for:
    /// from the settings file and the `SB_*` variables, the root in
    /// `SB_REPORT_ROOT` (the current folder when unset) and [`RunKey::detect`].
    ///
    /// # Errors
    ///
    /// Returns the error that made the run, every time: the settings could not
    /// be read, or the run folder could not be used.
    pub fn current() -> Result<Self, SeleniumBaseError> {
        CURRENT
            .get_or_init(|| {
                let settings = Settings::load().map_err(Arc::new)?;
                let root = absolute(artifacts::logs_root())
                    .sb_context("cannot find the folder of the run")
                    .map_err(Arc::new)?;
                Self::open(
                    root,
                    ReportSettings::from_settings(&settings),
                    RunKey::detect(),
                )
                .map_err(Arc::new)
            })
            .clone()
            .sb_context("cannot initialize test run")
    }
}

impl SettingsOverrides {
    /// Lays the options over `settings`, as the `SB_*` variables are laid over them (see
    /// [`Settings::apply_options`]), then checks the result with [`Settings::validate`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] for a value that does not parse (naming
    /// its variable) and for a result that is not valid.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::browser::options::LaunchSwitch;
    /// use seleniumbase_rs::config::settings::{Settings, SettingsOverrides};
    ///
    /// let overrides = SettingsOverrides {
    ///     options: vec![("SB_DARK_MODE", "true".to_owned())],
    /// };
    /// let mut settings = Settings::default();
    /// overrides.try_apply(&mut settings)?;
    /// assert!(settings.browser.has(LaunchSwitch::DarkMode));
    ///
    /// let wrong = SettingsOverrides {
    ///     options: vec![("SB_DEVICE_METRICS", "1,2".to_owned())],
    /// };
    /// assert!(wrong.try_apply(&mut Settings::default()).is_err());
    /// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
    /// ```
    pub fn try_apply(&self, settings: &mut Settings) -> Result<(), SeleniumBaseError> {
        settings.apply_options(&self.options)
    }
}

/// The part of a settings file that [`Settings::load_plugin_table`] reads. Every other key
/// is left alone, so a value that is wrong for a browser does not stop a program that
/// wants the plugins only.
#[derive(Deserialize)]
struct PluginsOnly {
    #[serde(default)]
    plugins: PluginSelection,
}

/// The part of a settings file that [`Settings::resolve_fingerprint_file`] reads.
#[derive(Deserialize)]
struct FingerprintOnly {
    #[serde(default)]
    fingerprint: FingerprintSettings,
}

/// Reads `path` as TOML (when `.toml`) or JSON and deserializes `T`.
fn parse_settings_table<T: serde::de::DeserializeOwned>(
    path: &Path,
) -> Result<T, SeleniumBaseError> {
    let content = fs::read_to_string(path).map_err(|e| {
        SeleniumBaseError::invalid_config(format!("failed to read settings: {e:#}")).with_source(e)
    })?;
    if path.extension().is_some_and(|ext| ext == "toml") {
        toml::from_str(&content).map_err(|e| {
            SeleniumBaseError::invalid_config(format!("failed to parse TOML settings: {e:#}"))
                .with_source(e)
        })
    } else {
        serde_json::from_str(&content).map_err(|e| {
            SeleniumBaseError::invalid_config(format!("failed to parse settings: {e:#}"))
                .with_source(e)
        })
    }
}

fn first_settings_file_in(dir: &Path) -> Option<PathBuf> {
    SETTINGS_FILE_NAMES
        .into_iter()
        .map(|name| {
            if dir.as_os_str().is_empty() {
                PathBuf::from(name)
            } else {
                dir.join(name)
            }
        })
        .find(|candidate| candidate.is_file())
}

fn nonempty_env(var: &dyn Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    var(name)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// Candidate user-level configuration directories in priority order, resolved purely
/// through `var` (never inspecting the process environment directly).
fn user_config_dirs_with(var: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    if let Some(xdg) = nonempty_env(var, "XDG_CONFIG_HOME") {
        return vec![PathBuf::from(xdg).join(USER_CONFIG_DIR_NAME)];
    }
    let mut dirs = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = nonempty_env(var, "APPDATA") {
            dirs.push(PathBuf::from(appdata).join(USER_CONFIG_DIR_NAME));
        }
        if let Some(profile) = nonempty_env(var, "USERPROFILE") {
            dirs.push(
                PathBuf::from(profile)
                    .join(".config")
                    .join(USER_CONFIG_DIR_NAME),
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = nonempty_env(var, "HOME") {
            let home_path = PathBuf::from(home);
            dirs.push(home_path.join(".config").join(USER_CONFIG_DIR_NAME));
            dirs.push(
                home_path
                    .join("Library")
                    .join("Application Support")
                    .join(USER_CONFIG_DIR_NAME),
            );
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(home) = nonempty_env(var, "HOME") {
            dirs.push(
                PathBuf::from(home)
                    .join(".config")
                    .join(USER_CONFIG_DIR_NAME),
            );
        }
    }
    dirs
}

/// The `[fingerprint]` table of the settings file `path` (TOML for a `.toml` name, JSON
/// otherwise), without checking the rest of the file.
fn parse_fingerprint_table(path: &Path) -> Result<FingerprintSettings, SeleniumBaseError> {
    Ok(parse_settings_table::<FingerprintOnly>(path)?.fingerprint)
}

/// The `[plugins]` table of the settings file `path` (TOML for a `.toml` name, JSON
/// otherwise), without checking the rest of the file.
fn parse_plugins_table(path: &Path) -> Result<PluginSelection, SeleniumBaseError> {
    Ok(parse_settings_table::<PluginsOnly>(path)?.plugins)
}

impl Settings {
    /// Reads settings from `path` (TOML when `.toml`, JSON otherwise), without
    /// reading environment variables on top.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if the file cannot be read or
    /// parsed, its values or fingerprint file are invalid, or it enables a
    /// plugin that this build does not support.
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self, SeleniumBaseError> {
        let settings = Self::parse_file(path)?;
        settings.plugins.ensure_supported()?;
        settings.check_fingerprint()?;
        Ok(settings)
    }

    /// Reads a settings file without checking that this build can run the
    /// plugins it names, so that [`load`](Self::load) can let `SB_PLUGINS`
    /// replace them first and check the result.
    fn parse_file<P: AsRef<Path>>(path: P) -> Result<Self, SeleniumBaseError> {
        let settings = Self::read_file(path)?;
        settings.validate()?;
        Ok(settings)
    }

    /// Reads and deserializes a settings file, without validating its values.
    fn read_file<P: AsRef<Path>>(path: P) -> Result<Self, SeleniumBaseError> {
        SettingsFile::read(path.as_ref())?.extract_with(|layer| Settings::extract(&[layer]))
    }

    /// The fingerprint file a command presents, without reading the rest of the settings:
    /// `flag` (the command line), else `SB_FINGERPRINT`, else the `[fingerprint]` table of
    /// the settings file `config` (the global file when `None`, as [`load`](Self::load)
    /// finds it).
    ///
    /// A command that starts a browser of its own (`sbrs devtools`) uses this, so that a
    /// value of the file that is wrong for a browser (`headless = "maybe"`) is not its
    /// problem. The file named is not read.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidConfig`] if the settings file cannot be read or its
    /// `[fingerprint]` table is not valid.
    pub fn resolve_fingerprint_file<P: AsRef<Path>>(
        config: Option<P>,
        flag: Option<&Path>,
    ) -> Result<Option<PathBuf>, SeleniumBaseError> {
        Self::fingerprint_file_with(config, flag, |name| std::env::var(name).ok())
    }

    /// [`resolve_fingerprint_file`](Self::resolve_fingerprint_file) with the variable
    /// taken from `var`.
    pub(super) fn fingerprint_file_with<P: AsRef<Path>>(
        config: Option<P>,
        flag: Option<&Path>,
        var: impl Fn(&str) -> Option<String>,
    ) -> Result<Option<PathBuf>, SeleniumBaseError> {
        if let Some(flag) = flag {
            return Ok(Some(flag.to_owned()));
        }
        if let Some(file) = EnvVars::new("environment variable", &var).text(FINGERPRINT_ENV) {
            return Ok(Some(PathBuf::from(file)));
        }
        let ordered = Self::ordered_config_files(config.as_ref().map(AsRef::as_ref), &var);
        let mut resolved = None;
        for path in ordered {
            if let Some(file) = parse_fingerprint_table(&path)?.file {
                resolved = Some(file);
            }
        }
        Ok(resolved)
    }

    /// Builds settings from defaults with `SB_*` environment variables applied on
    /// top.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if a variable cannot be parsed, the
    /// resulting settings or fingerprint file are invalid, or a requested plugin
    /// is not supported by this build.
    pub fn from_env() -> Result<Self, SeleniumBaseError> {
        Self::apply_overrides(Self::default(), |name| std::env::var(name).ok())
    }

    /// Loads the global config file if one exists.
    ///
    /// Searches, in order: `sbase_config.toml`, `.sbase_config.toml`, `.sbase_config`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] or [`ErrorKind::Plugin`] if the file
    /// cannot be read, parsed, or requests an unsupported plugin or invalid
    /// fingerprint.
    pub fn load_global() -> Result<Self, SeleniumBaseError> {
        let settings = Self::parse_global()?;
        settings.plugins.ensure_supported()?;
        settings.check_fingerprint()?;
        Ok(settings)
    }

    /// [`load_global`](Self::load_global) without the plugin support check.
    pub(super) fn parse_global() -> Result<Self, SeleniumBaseError> {
        match Self::global_file() {
            Some(candidate) => Self::parse_file(candidate),
            None => Ok(Self::default()),
        }
    }

    /// Primary directory for user-level configuration (`~/.config/seleniumbase-rs` on Unix,
    /// `$XDG_CONFIG_HOME/seleniumbase-rs` when set, or `%APPDATA%\seleniumbase-rs` on Windows).
    #[must_use]
    pub fn user_config_dir() -> Option<PathBuf> {
        Self::user_config_dir_with(|name| std::env::var(name).ok())
    }

    /// Injectable version of [`user_config_dir`](Self::user_config_dir) that reads environment
    /// variables only from `var` instead of the process environment.
    #[must_use]
    pub fn user_config_dir_with(var: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
        user_config_dirs_with(&var).into_iter().next()
    }

    /// Existing user-level settings file (`sbase_config.toml`, `.sbase_config.toml`, or
    /// `.sbase_config`) under the user configuration directory, if one exists.
    #[must_use]
    pub fn user_config_file() -> Option<PathBuf> {
        Self::user_config_file_with(|name| std::env::var(name).ok())
    }

    /// Injectable version of [`user_config_file`](Self::user_config_file) that reads
    /// environment variables only from `var` instead of the process environment.
    #[must_use]
    pub fn user_config_file_with(var: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
        for dir in user_config_dirs_with(&var) {
            if let Some(found) = first_settings_file_in(&dir) {
                return Some(found);
            }
        }
        None
    }

    /// Project-level settings file in the current working directory, if one exists.
    #[must_use]
    pub fn project_file() -> Option<PathBuf> {
        first_settings_file_in(Path::new(""))
    }

    /// The global settings file of the current folder, if there is one.
    fn global_file() -> Option<PathBuf> {
        Self::global_file_with(&|name| std::env::var(name).ok())
    }

    /// The settings file to read: the one `SB_SETTINGS_FILE` names (when `var` reports it
    /// and it is not blank), else the global file of the current folder if there is one.
    pub(super) fn global_file_with(var: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
        if let Some(path) = EnvVars::new("environment variable", var).text(SETTINGS_FILE_ENV) {
            return Some(PathBuf::from(path));
        }
        Self::project_file()
    }

    /// Resolves config files in precedence order (lowest first, highest last):
    /// - Auto-discovery: `[project_file, user_config_file]` (user overrides project)
    /// - Explicit `--config` / `SB_SETTINGS_FILE`: `[user_config_file, explicit_file]`
    fn ordered_config_files(
        explicit_path: Option<&Path>,
        var: &dyn Fn(&str) -> Option<String>,
    ) -> Vec<PathBuf> {
        let user_file = Self::user_config_file_with(var);
        let (explicit, primary) = match explicit_path {
            Some(path) => (true, Some(path.to_path_buf())),
            None => match EnvVars::new("environment variable", var).text(SETTINGS_FILE_ENV) {
                Some(path) => (true, Some(PathBuf::from(path))),
                None => (false, Self::project_file()),
            },
        };
        let mut files = Vec::new();
        if explicit {
            if let Some(user) = user_file
                && primary.as_ref() != Some(&user)
            {
                files.push(user);
            }
            if let Some(primary) = primary {
                files.push(primary);
            }
        } else {
            if let Some(project) = primary {
                files.push(project);
            }
            if let Some(user) = user_file
                && files.last() != Some(&user)
            {
                files.push(user);
            }
        }
        files
    }

    /// Loads the project and user-level config files if present (user overriding project),
    /// then applies the `SB_*` environment variables on top.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if a file cannot be read
    /// or parsed, or a variable or the result is not valid.
    pub fn load() -> Result<Self, SeleniumBaseError> {
        Self::load_with(None::<&Path>, |name| std::env::var(name).ok())
    }

    /// Loads settings from explicit `project` and `user` file paths (lowest to highest:
    /// defaults, `project`, `user`, `var`) without inspecting the process environment or `$HOME`.
    ///
    /// # Errors
    ///
    /// As [`load`](Self::load).
    pub fn load_with_layers<P: AsRef<Path>, U: AsRef<Path>>(
        project: Option<P>,
        user: Option<U>,
        var: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, SeleniumBaseError> {
        let mut files = Vec::new();
        if let Some(project) = project {
            files.push(project.as_ref().to_path_buf());
        }
        if let Some(user) = user {
            let user_path = user.as_ref().to_path_buf();
            if files.last() != Some(&user_path) {
                files.push(user_path);
            }
        }
        Self::load_from_file_layers(&files, var)
    }

    /// Loads the settings file `path` (TOML for a `.toml` name, JSON
    /// otherwise), layered over any user-level config file, then applies the `SB_*`
    /// environment variables on top. [`from_file`](Self::from_file) alone reads only `path`.
    ///
    /// # Errors
    ///
    /// As [`load`](Self::load).
    pub fn load_from<P: AsRef<Path>>(path: P) -> Result<Self, SeleniumBaseError> {
        Self::load_with(Some(path), |name| std::env::var(name).ok())
    }

    /// Loads only the plugin selection: the `[plugins]` tables of the settings
    /// file `path` (or project + user files when `None`, with user overriding project)
    /// and `SB_PLUGINS` on top, which is [`load`](Self::load)'s
    /// `plugins` without the rest of the settings.
    ///
    /// A command that starts a browser without needing the other settings
    /// (`sbrs devtools`, `sbrs plugin list`, `sbrs-mcp`) uses this, so that a
    /// value of the file that is wrong for a browser (`headless = "maybe"`) or
    /// an invalid `SB_HEADLESS` is not its problem: only the `[plugins]` table
    /// is read from the file. Whether this build can run the plugins is not
    /// checked here, because the command line adds to the selection first:
    /// call [`PluginSelection::ensure_supported`] on the result, or build it.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidConfig`] if a file cannot be read or is
    /// not valid TOML (JSON for a name that does not end in `.toml`), or its
    /// `[plugins]` table is not a plugin selection.
    pub fn load_plugin_selection<P: AsRef<Path>>(
        path: Option<P>,
    ) -> Result<PluginSelection, SeleniumBaseError> {
        Self::plugin_selection_with(path, |name| std::env::var(name).ok())
    }

    /// [`load_plugin_selection`](Self::load_plugin_selection) with the
    /// variable taken from `var`.
    pub(super) fn plugin_selection_with<P: AsRef<Path>>(
        path: Option<P>,
        var: impl Fn(&str) -> Option<String>,
    ) -> Result<PluginSelection, SeleniumBaseError> {
        let files = Self::ordered_config_files(path.as_ref().map(AsRef::as_ref), &var);
        let mut selection = PluginSelection::new();
        for file in files {
            selection.merge_over(&parse_plugins_table(&file)?);
        }
        // As in `apply_overrides`: the variable names the plugins, and an
        // empty one is an answer, not an unset variable.
        if let Some(list) = var(PLUGINS_ENV) {
            selection.set_enabled_from_list(&list);
        }
        Ok(selection)
    }

    /// The `[plugins]` table of the settings file `path` (the global file
    /// when `None`, as [`load`](Self::load) finds it) and nothing else of it:
    /// no other value of the file is checked, and `SB_PLUGINS` is not read.
    /// A folder without a settings file selects no plugin.
    ///
    /// A program that applies `SB_PLUGINS` and command-line flags itself uses
    /// this, and so can tell which plugins the file turned on.
    ///
    /// # Errors
    ///
    /// As [`load_plugin_selection`](Self::load_plugin_selection).
    pub fn load_plugin_table<P: AsRef<Path>>(
        path: Option<P>,
    ) -> Result<PluginSelection, SeleniumBaseError> {
        match path {
            Some(path) => parse_plugins_table(path.as_ref()),
            None => match Self::global_file() {
                Some(candidate) => parse_plugins_table(&candidate),
                None => Ok(PluginSelection::new()),
            },
        }
    }

    /// Reads only the `[plugins]` table of the explicit settings file at `path`.
    ///
    /// # Errors
    ///
    /// As [`load_plugin_selection`](Self::load_plugin_selection).
    pub fn load_plugin_table_from_path(path: &Path) -> Result<PluginSelection, SeleniumBaseError> {
        parse_plugins_table(path)
    }

    /// Reads the `[plugins]` table of the user-level config file if one exists, using `var`
    /// to resolve the user configuration directory.
    ///
    /// # Errors
    ///
    /// As [`load_plugin_selection`](Self::load_plugin_selection).
    pub fn load_user_plugin_table_with(
        var: impl Fn(&str) -> Option<String>,
    ) -> Result<Option<(PathBuf, PluginSelection)>, SeleniumBaseError> {
        let Some(path) = Self::user_config_file_with(var) else {
            return Ok(None);
        };
        let table = parse_plugins_table(&path)?;
        Ok(Some((path, table)))
    }

    /// [`load`](Self::load) and [`load_from`](Self::load_from) with the
    /// overrides taken from `var`.
    pub(super) fn load_with<P: AsRef<Path>>(
        path: Option<P>,
        var: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, SeleniumBaseError> {
        let files = Self::ordered_config_files(path.as_ref().map(AsRef::as_ref), &var);
        Self::load_from_file_layers(&files, var)
    }

    /// Loads `files` in order (lowest precedence first) with `var` applied on top.
    fn load_from_file_layers(
        files: &[PathBuf],
        var: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, SeleniumBaseError> {
        // The plugin support check waits for the variables, which may replace the file's
        // plugins (`SB_PLUGINS=` turns them off) before it runs.
        let mut refused = Vec::new();
        let mut file_layers = Vec::with_capacity(files.len());
        for path in files {
            let mut read = SettingsFile::read(path)?;
            refused.extend(read.check_with(|layer| Settings::extract(&[layer]).map(|_| ())));
            file_layers.push(read.into_layer());
        }
        let defaults = Layer::defaults();
        let below: Vec<&Layer> = if file_layers.is_empty() {
            vec![&defaults]
        } else {
            file_layers.iter().collect()
        };
        let (settings, from_variables) = Self::over_layers(
            &below,
            None,
            EnvVars::new("environment variable", var).read(),
        )?;
        refused.extend(from_variables);
        Self::finish(settings, refused)
    }

    /// Reads the settings as [`load_from`](Self::load_from) does (the file `path`, or the
    /// global and user files when `None`, then the `SB_*` variables), and reports everything it
    /// would refuse, not only the first thing: a file that cannot be read, each variable
    /// that does not parse, then the browser, the mode and the window size, and the plugins.
    ///
    /// A part that cannot be read is left at its default, so the rest is still checked and
    /// the returned settings are the ones a program would run with if it ignored the
    /// problems. Nothing is started.
    pub fn check<P: AsRef<Path>>(path: Option<P>) -> SettingsCheck {
        Self::check_with(path, |name| std::env::var(name).ok())
    }

    /// [`check`](Self::check) with the variables taken from `var`.
    pub fn check_with<P: AsRef<Path>>(
        path: Option<P>,
        var: impl Fn(&str) -> Option<String>,
    ) -> SettingsCheck {
        let file = match &path {
            Some(path) => Some(path.as_ref().to_path_buf()),
            None => Self::global_file_with(&var),
        };
        let ordered = Self::ordered_config_files(path.as_ref().map(AsRef::as_ref), &var);
        // Each source is read on its own, and what a source refuses is left out of it, so that
        // the rest of it is still read and checked.
        let mut refused: Vec<Refused> = Vec::new();
        let mut file_layers = Vec::with_capacity(ordered.len());
        for candidate in &ordered {
            match SettingsFile::read(candidate) {
                Ok(mut read) => {
                    refused
                        .extend(read.check_with(|layer| Settings::extract(&[layer]).map(|_| ())));
                    file_layers.push(read.into_layer());
                }
                // A file that cannot be read at all is left out whole.
                Err(error) => {
                    refused.push(Refused {
                        row: 0,
                        problem: SettingsProblem {
                            source: candidate.display().to_string(),
                            error,
                        },
                    });
                }
            }
        }
        let defaults = Layer::defaults();
        let below: Vec<&Layer> = if file_layers.is_empty() {
            vec![&defaults]
        } else {
            file_layers.iter().collect()
        };
        let env = EnvVars::new("environment variable", var).read();
        let (settings, from_variables) =
            Self::over_layers(&below, None, env).unwrap_or_else(|error| {
                let problem = SettingsProblem {
                    source: "settings".to_owned(),
                    error,
                };
                (
                    Self::default(),
                    vec![Refused {
                        row: usize::MAX,
                        problem,
                    }],
                )
            });
        refused.extend(from_variables);
        // The problems of the file and of the variables run in the order of the option table,
        // whichever source gave each.
        refused.sort_by_key(|refused| refused.row);
        let mut problems: Vec<SettingsProblem> =
            refused.into_iter().map(|refused| refused.problem).collect();
        if let Err(error) = settings.validate() {
            problems.push(SettingsProblem {
                source: "validation".to_owned(),
                error,
            });
        }
        if let Err(error) = settings.plugins.ensure_supported() {
            problems.push(SettingsProblem {
                source: "plugins".to_owned(),
                error,
            });
        }
        if let Err(error) = settings.check_fingerprint() {
            problems.push(SettingsProblem {
                source: "fingerprint".to_owned(),
                error,
            });
        }
        SettingsCheck {
            file,
            settings,
            problems,
        }
    }

    /// The settings of the layer `below` with the variables `env` laid over them, and the
    /// variables that are refused (named by their variable and flag): a refused variable is left
    /// out and the rest is read. `file` is the settings file the settings already name.
    pub(super) fn over(
        below: &Layer,
        file: Option<PathBuf>,
        env: Read,
    ) -> Result<(Self, Vec<Refused>), SeleniumBaseError> {
        Self::over_layers(&[below], file, env)
    }

    /// Like [`over`](Self::over), merging multiple file layers in order before `env`.
    fn over_layers(
        below: &[&Layer],
        file: Option<PathBuf>,
        env: Read,
    ) -> Result<(Self, Vec<Refused>), SeleniumBaseError> {
        let Read {
            layer,
            refused,
            plugins_named,
            settings_file,
        } = env;

        let mut layers = Vec::with_capacity(below.len() + 1);
        layers.extend_from_slice(below);
        layers.push(&layer);

        let mut settings = Self::extract(&layers)
            .map_err(|error| SeleniumBaseError::invalid_config(layers::describe(&error)))?;
        if below.len() > 1 {
            let mut merged_plugins = PluginSelection::new();
            for file_layer in below {
                match Self::extract(&[*file_layer]) {
                    Ok(single) => merged_plugins.merge_over(&single.plugins),
                    Err(error) => {
                        tracing::debug!(
                            %error,
                            "skipping partial settings file layer while merging plugin options"
                        );
                    }
                }
            }
            if plugins_named {
                // `SB_PLUGINS` replaces enabled names while retaining merged options for those kept.
                merged_plugins.set_enabled_from_list(&settings.plugins.to_list());
            }
            settings.plugins = merged_plugins;
        } else if plugins_named {
            // The variable names the plugins, so the options of the others go with them.
            settings.plugins.prune_unused();
        }
        settings.settings_file = settings_file.or(file);
        Ok((settings, refused))
    }

    /// `settings` if no value was refused, else the error of the first one in the order of the
    /// option table, whichever source gave it (the order `check` lists them in); then the checks
    /// of the whole: the window size, the plugins this build can run, and the fingerprint file.
    fn finish(settings: Self, mut refused: Vec<Refused>) -> Result<Self, SeleniumBaseError> {
        // The first in the order of the option table, whichever source gave it.
        refused.sort_by_key(|refused| refused.row);
        if let Some(refused) = refused.into_iter().next() {
            return Err(refused.problem.error);
        }
        settings.validate()?;
        // Plugins that cannot run are an error here, not a silent omission.
        settings.plugins.ensure_supported()?;
        // A fingerprint file that cannot be read is too, not a browser without it.
        settings.check_fingerprint()?;
        Ok(settings)
    }

    /// Applies the `SB_*` overrides that `var` reports on top of `settings`.
    ///
    /// `var` looks a variable up by name, so the overrides can come from the
    /// process environment or from any other source. A blank value (empty or
    /// whitespace only, as a CI matrix exports for an unset entry) counts as
    /// unset, as `SB_LOG_LEVEL` does in `RuntimeConfig`; `SB_PLUGINS` is the
    /// exception, where an empty value is an answer: no plugin at all.
    pub(super) fn apply_overrides(
        settings: Self,
        var: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, SeleniumBaseError> {
        let (settings, problems) = Self::apply_overrides_lenient(settings, var);
        Self::finish(
            settings,
            problems
                .into_iter()
                .map(|problem| Refused { row: 0, problem })
                .collect(),
        )
    }

    /// Writes options given as `SB_*` variables and the text of their values, the way
    /// [`load`](Self::load) writes the environment: the pairs of the same variable are read
    /// last one first, a blank value counts as unset, and a pair whose variable no option of
    /// the table reads (the shorthands) is ignored. `SB_PLUGINS` is read too, and names the
    /// plugins as the variable does: its list replaces the selection and drops the options of
    /// the plugins it leaves out, and an empty value turns them all off. The result is checked with
    /// [`validate`](Settings::validate).
    ///
    /// This is how the flags of `sbrs` that have no field of their own in
    /// [`SettingsOverrides`] reach the settings.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] for a value that does not parse (naming
    /// its variable) and for a result that is not valid.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::browser::options::LaunchSwitch;
    /// use seleniumbase_rs::Settings;
    ///
    ///
    /// let mut settings = Settings::default();
    /// settings.apply_options(&[
    ///     ("SB_DEVICE_METRICS", "360,640,2".to_owned()),
    ///     ("SB_BLOCK_IMAGES", "true".to_owned()),
    /// ])?;
    /// assert!(settings.browser.has(LaunchSwitch::BlockImages));
    /// assert!(settings.browser.device_metrics.is_some());
    /// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
    /// ```
    pub fn apply_options(&mut self, options: &[(&str, String)]) -> Result<(), SeleniumBaseError> {
        let (laid, problems) = Self::lay(std::mem::take(self), EnvVars::pairs(options).read());
        *self = laid;
        if let Some(problem) = problems.into_iter().next() {
            return Err(problem.error);
        }
        self.validate()
    }

    /// [`apply_overrides`](Self::apply_overrides) up to the checks: a variable that does
    /// not parse is left out and comes back in the list, in the order the variables are
    /// read, instead of ending the function. Nothing is validated.
    fn apply_overrides_lenient(
        settings: Self,
        var: impl Fn(&str) -> Option<String>,
    ) -> (Self, Vec<SettingsProblem>) {
        let env = EnvVars::new("environment variable", var).read();
        Self::lay(settings, env)
    }

    /// `settings` with the variables `env` laid over them, as [`over`](Self::over) does; the
    /// variables that are refused come back as problems, in the order of the option table.
    fn lay(settings: Self, env: Read) -> (Self, Vec<SettingsProblem>) {
        let laid = Layer::from_serializable("code", &settings)
            .and_then(|below| Self::over(&below, settings.settings_file.clone(), env));
        match laid {
            Ok((laid, refused)) => (
                laid,
                refused.into_iter().map(|refused| refused.problem).collect(),
            ),
            Err(error) => (
                settings,
                vec![SettingsProblem {
                    source: "settings".to_owned(),
                    error,
                }],
            ),
        }
    }
}

#[cfg(test)]
mod extract_tests {
    use figment::Metadata;
    use figment::value::{Dict, Empty, Tag, Value};

    use super::*;
    use crate::config::layers::{Layer, nothing, put};

    fn text(value: &str) -> Value {
        Value::String(Tag::Default, value.to_owned())
    }

    #[test]
    fn the_default_of_a_setting_the_serializer_leaves_out_is_the_value_its_type_accepts() {
        assert!(matches!(
            empty_at("browser.debugging_port"),
            Some(Value::Empty(_, Empty::None))
        ));
        assert!(matches!(
            empty_at("browser.extensions"),
            Some(Value::Array(_, items)) if items.is_empty()
        ));
        assert!(matches!(
            empty_at("report.dashboard"),
            Some(Value::Bool(_, false))
        ));
        assert!(matches!(
            empty_at("run.timeout_multiplier"),
            Some(Value::Empty(_, Empty::None))
        ));
        assert!(matches!(empty_at("test.runner"), Some(Value::Empty(..))));
        assert!(empty_at("run.no_such_field").is_none());
    }

    #[test]
    fn an_unset_value_over_a_number_or_a_name_leaves_the_default_of_the_setting() {
        let mut low = Dict::new();
        put(&mut low, "run.timeout_multiplier", Value::from(3_u32));
        put(&mut low, "test.runner", text("nextest"));
        let mut high = Dict::new();
        put(&mut high, "run.timeout_multiplier", nothing());
        put(&mut high, "test.runner", nothing());
        let low = Layer::new(Metadata::named("low"), low);
        let high = Layer::new(Metadata::named("high"), high);
        let over = Settings::extract(&[&low, &high]).expect("the layers are settings");
        let lone = Settings::extract(&[&low]).expect("the layer is settings");
        let seen = |settings: &Settings| {
            let whole = serde_json::to_value(settings).expect("the settings serialize");
            (
                whole["run"]["timeout_multiplier"].clone(),
                whole["test"]["runner"].clone(),
            )
        };
        let defaults = seen(&Settings::default());
        assert_ne!(seen(&lone), defaults, "the lower layer sets both");
        assert_eq!(seen(&over), defaults);
    }
}

#[cfg(test)]
mod file_tests {
    use std::path::Path;

    use super::*;
    use crate::base::options::{LaunchSwitch, PageLoadStrategy};

    fn parse_settings(path: &Path, content: &str) -> Result<Settings, SeleniumBaseError> {
        SettingsFile::parse(path, content)?.extract_with(|layer| Settings::extract(&[layer]))
    }

    #[test]
    fn the_recorder_switches_and_the_threads_are_read_flat_or_in_the_test_table() {
        let flat = toml_file("recorder = true\nrec_print = true\nthreads = 4\n")
            .expect("toml file should succeed");
        let table = toml_file("[test]\nrecorder = true\nrec-print = true\nthreads = 4\n")
            .expect("toml file should succeed");
        assert!(flat.browser.has(LaunchSwitch::RecorderMode));
        assert!(flat.browser.has(LaunchSwitch::RecPrint));
        assert!(!flat.browser.has(LaunchSwitch::RecGherkin));
        assert_eq!(flat.test.threads, Some(4));
        assert_eq!(flat, table);
        // Written twice, in the table and flat, it is one setting twice.
        let error = message(
            toml_file("threads = 4\n[test]\nthreads = 2\n").expect_err("toml file should fail"),
        );
        assert!(error.contains("are the same setting"), "{error}");
        let error = message(
            toml_file("recorder = true\n[test]\nrec = true\n").expect_err("toml file should fail"),
        );
        assert!(error.contains("are the same setting (recorder)"), "{error}");
    }

    #[test]
    fn a_value_the_file_gives_is_read_like_the_variable_and_not_repeated_when_refused() {
        let error =
            message(toml_file("window_size = \"hunter2\"\n").expect_err("toml file should fail"));
        assert!(error.contains("window_size"), "{error}");
        assert!(!error.contains("hunter2"), "{error}");
        // A number, a boolean and a null are texts too; a table is not.
        let settings = toml_file("port = 4445\nmobile = true\nuser_data_dir = \"\"\n")
            .expect("toml file should succeed");
        assert_eq!(settings.session.grid.port, Some(4445));
        assert!(settings.browser.mobile);
        assert!(toml_file("port = [1]\n").is_err());
        let json = parse_settings(Path::new("settings.json"), r#"{"locale": null}"#)
            .expect("parse settings should succeed");
        assert_eq!(json.browser.lang, None);
    }

    fn toml_file(content: &str) -> Result<Settings, SeleniumBaseError> {
        parse_settings(Path::new("sbase_config.toml"), content)
    }

    fn message(error: SeleniumBaseError) -> String {
        match error.into_kind() {
            crate::error::ErrorKind::InvalidConfig(message) => message,
            other => other.to_string(),
        }
    }

    #[test]
    fn a_file_may_spell_its_keys_with_dashes_and_aliases() {
        let settings = toml_file("block-images = true\ndark = true\ntimeout = 30\n")
            .expect("toml file should succeed");
        assert!(settings.browser.has(LaunchSwitch::BlockImages));
        assert!(settings.browser.has(LaunchSwitch::DarkMode));
        assert_eq!(
            settings.run.default_timeout,
            Some(std::time::Duration::from_secs(30))
        );
    }

    #[test]
    fn a_json_file_is_read_the_same_way() {
        let settings = parse_settings(
            Path::new("settings.json"),
            r#"{"block-images": true, "pls": "eager"}"#,
        )
        .expect("parse settings should succeed");
        assert!(settings.browser.has(LaunchSwitch::BlockImages));
        assert_eq!(
            settings.session.page_load_strategy,
            Some(PageLoadStrategy::Eager)
        );
    }

    #[test]
    fn an_unknown_key_is_refused_and_names_the_listing() {
        let error = message(toml_file("blok_images = true\n").expect_err("toml file should fail"));
        assert_eq!(
            error,
            "unknown setting \"blok_images\" in sbase_config.toml; \
             `sbrs options` lists the browser options"
        );
        let error = message(
            parse_settings(Path::new("/tmp/x/settings.json"), r#"{"nope": 1}"#)
                .expect_err("parse settings should fail"),
        );
        assert!(
            error.contains("unknown setting \"nope\" in settings.json"),
            "{error}"
        );
    }

    #[test]
    fn a_setting_written_twice_under_two_names_is_refused() {
        let error = message(
            toml_file("dark = true\ndark_mode = false\n").expect_err("toml file should fail"),
        );
        assert!(
            error.contains("are the same setting (dark_mode)"),
            "{error}"
        );
    }

    #[test]
    fn a_json_file_that_is_not_an_object_is_refused() {
        let error = message(
            parse_settings(Path::new("settings.json"), "[1]")
                .expect_err("parse settings should fail"),
        );
        assert!(error.contains("one object"), "{error}");
    }

    #[test]
    fn the_tables_of_the_file_are_kept() {
        let settings =
            toml_file("[test]\ndebug_on_fail = true\n").expect("toml file should succeed");
        assert!(settings.test.debug_on_fail);
    }

    #[test]
    fn chromium_arg_is_a_string_split_at_commas_or_an_array_that_is_not() {
        let text =
            toml_file("chromium_arg = \"--a=1, --b,--c\"\n").expect("toml file should succeed");
        assert_eq!(text.browser.chromium.args, ["--a=1", "--b", "--c"]);
        let array = toml_file(
            "chromium_arg = [\"--host-resolver-rules=MAP a b,EXCLUDE c\", \"--mute-audio\"]\n",
        )
        .expect("toml file should succeed");
        assert_eq!(
            array.browser.chromium.args,
            ["--host-resolver-rules=MAP a b,EXCLUDE c", "--mute-audio"]
        );
    }
}

#[cfg(test)]
mod user_config_tests {
    use std::fs;

    use super::*;

    #[test]
    fn user_config_dir_and_file_respect_xdg_config_home_exclusively() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let xdg = dir.path().join("xdg");
        let home = dir.path().join("home");
        let xdg_cfg = xdg.join(USER_CONFIG_DIR_NAME).join("sbase_config.toml");
        let home_cfg = home
            .join(".config")
            .join(USER_CONFIG_DIR_NAME)
            .join("sbase_config.toml");
        fs::create_dir_all(
            home_cfg
                .parent()
                .expect("path should have parent directory"),
        )
        .expect("create directory");
        fs::write(&home_cfg, "headless = false\n").expect("write test file");

        let xdg_str = xdg.display().to_string();
        let home_str = home.display().to_string();
        let var = |name: &str| match name {
            "XDG_CONFIG_HOME" => Some(xdg_str.clone()),
            "HOME" => Some(home_str.clone()),
            _ => None,
        };

        assert_eq!(
            Settings::user_config_dir_with(var),
            Some(xdg.join(USER_CONFIG_DIR_NAME))
        );
        // When XDG_CONFIG_HOME is set, lookup stays inside XDG and does not fall back to HOME.
        assert_eq!(Settings::user_config_file_with(var), None);

        fs::create_dir_all(xdg_cfg.parent().expect("path should have parent directory"))
            .expect("create directory");
        fs::write(&xdg_cfg, "headless = true\n").expect("write test file");
        assert_eq!(Settings::user_config_file_with(var), Some(xdg_cfg));
    }

    #[test]
    fn user_config_file_finds_dot_config_under_injected_home() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let home = dir.path().join("fake-home");
        let cfg = home
            .join(".config")
            .join(USER_CONFIG_DIR_NAME)
            .join("sbase_config.toml");
        fs::create_dir_all(cfg.parent().expect("path should have parent directory"))
            .expect("create directory");
        fs::write(&cfg, "headless = true\n").expect("write test file");

        let home_str = home.display().to_string();
        let var = |name: &str| match name {
            "HOME" | "USERPROFILE" => Some(home_str.clone()),
            _ => None,
        };
        assert_eq!(Settings::user_config_file_with(var), Some(cfg));
        assert_eq!(Settings::user_config_file_with(|_| None), None);
    }

    #[test]
    fn user_config_overrides_project_config_and_env_overrides_user() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let project = dir.path().join("project.toml");
        let user = dir.path().join("user.toml");
        fs::write(
            &project,
            "headless = false\nlocale = \"fr-FR\"\nproxy = \"proj.proxy:8080\"\n",
        )
        .expect("write test file");
        fs::write(&user, "headless = true\nproxy = \"user.proxy:9090\"\n")
            .expect("write test file");

        let merged = Settings::load_with_layers(Some(&project), Some(&user), |_| None)
            .expect("Settings::load_with_layers should succeed");
        assert!(merged.browser.headless, "user wins over project");
        assert_eq!(
            merged.browser.proxy.server.as_deref(),
            Some("user.proxy:9090"),
            "user wins over project"
        );
        assert_eq!(
            merged.browser.lang.as_deref(),
            Some("fr-FR"),
            "project setting untouched by user is preserved"
        );

        let with_env = Settings::load_with_layers(Some(&project), Some(&user), |name| match name {
            "SB_HEADLESS" => Some("false".to_owned()),
            "SB_PROXY" => Some("env.proxy:7070".to_owned()),
            _ => None,
        })
        .expect("Settings::load_with_layers should succeed");
        assert!(!with_env.browser.headless, "env wins over user");
        assert_eq!(
            with_env.browser.proxy.server.as_deref(),
            Some("env.proxy:7070"),
            "env wins over user"
        );
        assert_eq!(with_env.browser.lang.as_deref(), Some("fr-FR"));

        let mut with_cli = with_env;
        SettingsOverrides {
            options: vec![("SB_HEADLESS", "true".to_owned())],
        }
        .try_apply(&mut with_cli)
        .expect("try apply should succeed");
        assert!(with_cli.browser.headless, "CLI wins over env");
    }

    #[cfg(feature = "plugins")]
    #[test]
    fn user_and_project_plugins_merge_and_sb_plugins_replaces_both() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let project = dir.path().join("project.toml");
        let user = dir.path().join("user.toml");
        fs::write(
            &project,
            "[plugins]\nenable = [\"shield\", \"block-resources\"]\n\
             [plugins.shield]\nlevel = \"basic\"\nextra_block_hosts = [\"a.example\"]\n",
        )
        .expect("write test file");
        fs::write(
            &user,
            "[plugins]\nenable = [\"shield\", \"crx\"]\n\
             [plugins.shield]\nlevel = \"strict\"\n",
        )
        .expect("write test file");

        let merged = Settings::load_with_layers(Some(&project), Some(&user), |_| None)
            .expect("Settings::load_with_layers should succeed");
        assert_eq!(
            merged.plugins.enabled(),
            ["shield", "block-resources", "crx"]
        );
        assert_eq!(
            merged.plugins.options_of("shield"),
            Some(&serde_json::json!({
                "level": "strict",
                "extra_block_hosts": ["a.example"],
            }))
        );

        let env_replaced = Settings::load_with_layers(Some(&project), Some(&user), |name| {
            (name == PLUGINS_ENV).then(|| "shield".to_owned())
        })
        .expect("Settings::load_with_layers should succeed");
        assert_eq!(env_replaced.plugins.enabled(), ["shield"]);
        assert_eq!(
            env_replaced
                .plugins
                .options_of("shield")
                .expect("options of should succeed")["level"],
            "strict"
        );

        let env_off = Settings::load_with_layers(Some(&project), Some(&user), |name| {
            (name == PLUGINS_ENV).then(String::new)
        })
        .expect("Settings::load_with_layers should succeed");
        assert!(env_off.plugins.is_empty());
    }

    #[test]
    fn explicit_config_overrides_user_config_discovered_via_xdg() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let xdg = dir.path().join("xdg");
        let user_cfg = xdg.join(USER_CONFIG_DIR_NAME).join("sbase_config.toml");
        fs::create_dir_all(
            user_cfg
                .parent()
                .expect("path should have parent directory"),
        )
        .expect("create directory");
        fs::write(&user_cfg, "headless = true\nlocale = \"de-DE\"\n").expect("write test file");

        let explicit = dir.path().join("explicit.toml");
        fs::write(&explicit, "headless = false\n").expect("write test file");

        let xdg_str = xdg.display().to_string();
        let loaded = Settings::load_with(Some(&explicit), |name| {
            (name == "XDG_CONFIG_HOME").then(|| xdg_str.clone())
        })
        .expect("Settings::load_with should succeed");
        assert!(!loaded.browser.headless, "explicit --config wins over user");
        assert_eq!(
            loaded.browser.lang.as_deref(),
            Some("de-DE"),
            "user setting not overridden by --config stays"
        );
        assert_eq!(
            Settings::load_user_plugin_table_with(|name| {
                (name == "XDG_CONFIG_HOME").then(|| xdg_str.clone())
            })
            .expect("Settings::load_user_plugin_table_with should succeed")
            .map(|(path, _)| path),
            Some(user_cfg)
        );
    }
}
