use std::path::PathBuf;

use seleniumbase_rs::cli::prompt;
use seleniumbase_rs::cli::scripts::sb_grid;
use seleniumbase_rs::cli::scripts::sb_install;
use seleniumbase_rs::utilities::importer::ScriptLanguage;
use seleniumbase_rs::{Browser, PatchPreset};

use super::usage;

#[derive(Clone, Copy, Debug, Eq, PartialEq, usage::ValueEnum)]
pub(crate) enum BrowserArg {
    Chrome,
    Chromium,
    Edge,
    Firefox,
    /// Brave, run with chromedriver.
    Brave,
    /// Perplexity's Comet, run with chromedriver.
    Comet,
    /// Opera, run with operadriver.
    Opera,
    /// Vivaldi, run with chromedriver.
    Vivaldi,
    /// Safari, run with safaridriver (macOS).
    Safari,
    /// Internet Explorer, run with IEDriverServer (Windows).
    Ie,
    /// Chrome for Testing, downloaded when missing.
    Cft,
    /// chrome-headless-shell, downloaded when missing.
    Chs,
}

#[derive(Clone, Copy, Debug, usage::ValueEnum)]
pub(crate) enum GridActionArg {
    /// Start it and wait until it is ready.
    Start,
    /// Shut down a running hub and release its bound port.
    Stop,
    /// Stop it if it is running, then start it.
    Restart,
    /// Say whether it is running and ready.
    Status,
}

impl From<GridActionArg> for sb_grid::GridAction {
    fn from(value: GridActionArg) -> Self {
        match value {
            GridActionArg::Start => Self::Start,
            GridActionArg::Stop => Self::Stop,
            GridActionArg::Restart => Self::Restart,
            GridActionArg::Status => Self::Status,
        }
    }
}

/// Named binary patching presets accepted by `sbrs patch-chromedriver` and `sbrs patch-chrome`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, usage::ValueEnum)]
pub(crate) enum PatchPresetArg {
    /// Conservative patches (`cdc_` properties, prefixes, core `__webdriver` globals) with `.orig` backup.
    Balanced,
    /// Full standard set of driver and browser markers with `.orig` backup.
    All,
    /// Maximum scrubbing including embedded `sourceURL` comments and DOM automation flags.
    Aggressive,
    /// Preset tuned for cloning and patching Chrome/Chromium binaries in cache.
    #[usage(name = "chrome-binary")]
    ChromeBinary,
}

impl From<PatchPresetArg> for PatchPreset {
    fn from(value: PatchPresetArg) -> Self {
        match value {
            PatchPresetArg::Balanced => Self::Balanced,
            PatchPresetArg::All => Self::All,
            PatchPresetArg::Aggressive => Self::Aggressive,
            PatchPresetArg::ChromeBinary => Self::ChromeBinary,
        }
    }
}

impl std::str::FromStr for PatchPresetArg {
    type Err = seleniumbase_rs::SeleniumBaseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.parse::<PatchPreset>()? {
            PatchPreset::Balanced => Ok(Self::Balanced),
            PatchPreset::All => Ok(Self::All),
            PatchPreset::Aggressive => Ok(Self::Aggressive),
            PatchPreset::ChromeBinary => Ok(Self::ChromeBinary),
            _ => Err(seleniumbase_rs::SeleniumBaseError::patcher(
                s,
                format!("unsupported patch preset '{s}'"),
            )),
        }
    }
}

/// The drivers `sbrs install` (and `sbrs get`) fetches.
#[derive(Clone, Copy, Debug, Eq, PartialEq, usage::ValueEnum)]
pub(crate) enum DriverArg {
    /// chromedriver, for Chrome.
    Chromedriver,
    /// geckodriver, for Firefox.
    #[usage(alias = "firefoxdriver")]
    Geckodriver,
    /// msedgedriver, for Microsoft Edge.
    #[usage(alias = "msedgedriver")]
    Edgedriver,
    /// chromedriver patched for the UC mode, kept as downloaded_drivers/uc_driver-VERSION/uc_driver.
    #[usage(name = "uc_driver", aliases("uc-driver", "ucdriver"))]
    UcDriver,
    /// Chrome for Testing, the browser, in downloaded_drivers/cft/.
    Cft,
    /// chrome-headless-shell, the headless-only browser, in downloaded_drivers/chs/.
    Chs,
    /// A Chromium snapshot build (see --revision), in downloaded_drivers/chromium/.
    Chromium,
}

impl From<DriverArg> for sb_install::DriverName {
    fn from(value: DriverArg) -> Self {
        match value {
            DriverArg::Chromedriver => Self::Chromedriver,
            DriverArg::Geckodriver => Self::Geckodriver,
            DriverArg::Edgedriver => Self::Msedgedriver,
            DriverArg::UcDriver => Self::UcDriver,
            DriverArg::Cft => Self::Cft,
            DriverArg::Chs => Self::Chs,
            DriverArg::Chromium => Self::Chromium,
        }
    }
}

/// The words `sbrs install DRIVER <Tab>` offers for the version, each one a spelling
/// `DriverVersion` reads (a test keeps it so). A major version such as `126` or a full build
/// is accepted as well, but there are too many to list.
pub(crate) const INSTALL_VERSIONS: [(&str, &str); 9] = [
    ("browser", "the driver for the installed browser"),
    ("stable", "the newest stable release"),
    ("latest", "the newest stable release"),
    ("beta", "the newest beta release"),
    ("dev", "the newest dev release"),
    ("canary", "the newest canary release"),
    (
        "previous",
        "the newest release of the major version before the stable one",
    ),
    (
        "mlatest",
        "the newest build of the installed browser's major version",
    ),
    (
        "keep",
        "the driver already downloaded, else the one for the installed browser",
    ),
];

/// The completer of `sbrs install DRIVER VERSION`: the words of [`INSTALL_VERSIONS`].
#[expect(
    unused_variables,
    reason = "parameter types required by #[usage(complete = ...)] callback"
)]
pub(crate) fn install_version_candidates<P>(
    partial: &P,
    ctx: &usage::complete::CompleteCtx<'_>,
) -> Vec<usage::complete::Candidate<'static>> {
    INSTALL_VERSIONS
        .iter()
        .map(|&(word, about)| usage::complete::Candidate::described(word, about))
        .collect()
}

// The options of `sbrs prompt`.
//
// A struct of their own, not fields of the `Prompt` variant: the parser builds each
// struct's arguments in a function of its own, which keeps the one that builds
// every subcommand small enough for a test thread's stack in a debug build. (Plain
// comments, not docs: a doc comment on this struct would be help text.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct PromptArgs {
    #[usage(
        long,
        value_name = "TEMPLATE",
        default = "{browser} {major} {driver}",
        value_hint = usage::ValueHint::Other, help = "The line to print; placeholders {browser} {major} {driver} {mark} {driver_major}, {{ and }} for braces"
    )]
    pub(crate) format: prompt::PromptFormat,
    #[usage(long, bool_value, help = "Mark the driver with + - ? instead of ✓ ✗ ?")]
    pub(crate) ascii: bool,
    #[usage(
        long,
        value_name = "PATH",
        value_hint = usage::ValueHint::AnyPath,
        help = "Browser executable to report on (default: browser selected by --browser / SB_BROWSER, or SB_CHROME_BIN / Chrome)"
    )]
    pub(crate) browser_path: Option<PathBuf>,
    #[usage(
        long,
        bool_value,
        help = "Run --version again instead of using the versions cached in the user cache folder"
    )]
    pub(crate) no_cache: bool,
    #[usage(
        long,
        bool_value,
        help = "Explain on standard error what was found and how"
    )]
    pub(crate) verbose: bool,
}

// The options of `sbrs doctor`. (A struct of its own for the reason `PromptArgs` is one; plain
// comments, not docs: a doc comment on this struct would be help text.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct DoctorArgs {
    #[usage(
        long,
        bool_value,
        help = "Print the problems found but exit with 0 (the default exits with 1 when the browser is missing or its driver does not match it)"
    )]
    pub(crate) warn_only: bool,
    #[usage(
        long,
        bool_value,
        help = "Apply the fixes doctor already knows how to do: install a missing or mismatched driver for the selected browser, and create a missing patch-cache directory for Chromium browsers. Does not install a browser or patch binaries"
    )]
    pub(crate) fix: bool,
}

// The `plugin` command: it holds only its own subcommands. (Plain comments, not docs: a
// doc comment on this struct would be help text.)
#[derive(Debug, usage::Args)]
pub(crate) struct PluginArgs {
    #[usage(subcommand)]
    pub(crate) command: PluginCommand,
}

#[derive(Debug, usage::Subcommands)]
pub(crate) enum PluginCommand {
    /// List the built-in and installed plugins, and whether they are enabled.
    ///
    /// Prints each built-in plugin's name, category and summary, and `yes` under ENABLED when the
    /// settings file, SB_PLUGINS or the global --plugin option turns it on, followed by any user
    /// plugins installed in the plugin directory.
    #[usage(alias = "ls")]
    #[usage(example = "sbrs plugin list")]
    #[usage(example = "sbrs plugin ls")]
    List,
    /// Show what one plugin declares and what it may do.
    ///
    /// Prints the plugin's category, phase, capabilities (with their risk, and whether the
    /// host enforces them), what it needs, its place among the other plugins and the options
    /// it was given. Exits with status 2 and lists the known names when there is no such
    /// plugin.
    #[usage(example = "sbrs plugin info shield")]
    Info(PluginInfoArgs),
    /// Run the task of a plugin on a browser it starts, and write its results as JSON lines.
    ///
    /// Only plugins that offer a task can be run, and the named plugin is turned on for this
    /// run without --plugin. The task reads its input from --input (a JSON file, or `-` for
    /// standard input; `{}` when there is none) and writes one JSON value per line to --out
    /// (default: standard output). Its summary goes to standard error. The global options
    /// --plugin, --plugin-opt, --headless, --proxy and the like shape the browser and the other
    /// plugins. Ctrl-C stops the task, closes the browser and exits with status 130. Exits with
    /// status 2 and lists the plugins that have a task when the name is not one of them.
    #[usage(example = "sbrs plugin run crawler --input crawl.json --out found.jsonl")]
    Run(PluginRunArgs),
    /// Install a plugin from a local directory, git URL, GitHub `owner/repo`, or catalog name.
    #[usage(alias = "add")]
    #[usage(example = "sbrs plugin install ./my-plugin")]
    #[usage(example = "sbrs plugin install owasp")]
    Install(PluginInstallArgs),
    /// Uninstall an installed plugin from the user plugin directory.
    #[usage(alias = "remove")]
    #[usage(alias = "rm")]
    #[usage(example = "sbrs plugin uninstall my-plugin")]
    Uninstall(PluginNameArg),
    /// Upgrade one installed plugin, or all installed plugins when NAME is omitted.
    #[usage(alias = "update")]
    #[usage(example = "sbrs plugin upgrade")]
    Upgrade(PluginUpgradeArgs),
    /// Search built-in, community catalog, and installed plugins.
    #[usage(example = "sbrs plugin search owasp")]
    Search(PluginSearchArgs),
    /// Enable a plugin in the user plugin store.
    #[usage(example = "sbrs plugin enable my-plugin")]
    Enable(PluginNameArg),
    /// Disable a plugin in the user plugin store.
    #[usage(example = "sbrs plugin disable my-plugin")]
    Disable(PluginNameArg),
    /// Print (and optionally initialize) the user plugins directory.
    #[usage(alias = "dir")]
    #[usage(example = "sbrs plugin directory")]
    Directory(PluginDirectoryArgs),
    /// Verify installed plugins and active plugin configuration integrity.
    ///
    /// Checks the active built-in plugin selection and verifies that installed user plugins
    /// have intact manifests and source trees with no untracked directories. Exits with
    /// status 1 when any integrity check fails.
    #[usage(example = "sbrs plugin verify")]
    #[usage(example = "sbrs plugin verify --json")]
    Verify(PluginVerifyArgs),
    /// Synchronize the user plugin registry with installed directories and origins.
    ///
    /// Refreshes local or remote installed plugins, restores missing copies when their
    /// origin is still available, and registers untracked plugin folders (or removes them
    /// with --prune).
    #[usage(example = "sbrs plugin sync")]
    #[usage(example = "sbrs plugin sync --prune")]
    Sync(PluginSyncArgs),
    /// Audit capabilities, risk tiers, seals, and trust origins of plugins.
    ///
    /// Shows each plugin's declared capabilities, risk level, enforcement status, and whether
    /// any untrusted project file requests operator-only capabilities.
    #[usage(example = "sbrs plugin audit")]
    #[usage(example = "sbrs plugin audit --all --json")]
    Audit(PluginAuditArgs),
    // The task of a plugin as a command of its own (`sbrs plugin crawler --input crawl.json`):
    // the plugins that have a task depend on the build, so the words are met by the catalog of
    // `plugin_catalog.rs`, which makes them `plugin run`. (Plain comments, not docs.)
    #[usage(external_subcommand)]
    External(Vec<std::ffi::OsString>),
}

// The argument of `plugin info`. (Plain comments, not docs: a doc comment on this struct
// would be help text.)
#[derive(Debug, usage::Args)]
pub(crate) struct PluginInfoArgs {
    /// The plugin's name, as `sbrs plugin list` shows it.
    #[usage(complete = crate::runtime_values::plugin_candidates)]
    pub(crate) name: String,
}

// The arguments of `plugin run`. (Plain comments, not docs: a doc comment on this struct would
// be help text.)
#[derive(Debug, usage::Args)]
pub(crate) struct PluginRunArgs {
    /// The plugin whose task to run, as `sbrs plugin list` shows it.
    #[usage(complete = crate::runtime_values::task_plugin_candidates)]
    pub(crate) name: String,
    /// A JSON file with the task's input, or `-` to read it from standard input.
    #[usage(long, value_name = "FILE", value_hint = usage::ValueHint::AnyPath)]
    pub(crate) input: Option<String>,
    /// Write the results to this file, one JSON value per line (default: standard output).
    #[usage(long, value_name = "FILE", value_hint = usage::ValueHint::AnyPath)]
    pub(crate) out: Option<PathBuf>,
}

// The arguments of `plugin install`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
pub(crate) struct PluginInstallArgs {
    /// Local directory, git URL, `owner/repo`, or community catalog name.
    #[usage(value_hint = usage::ValueHint::AnyPath)]
    pub(crate) source: String,
    /// Override the installed plugin name.
    #[usage(long, value_hint = usage::ValueHint::Other)]
    pub(crate) name: Option<String>,
    /// Reinstall even when the plugin already exists in the store.
    #[usage(long, bool_value)]
    pub(crate) force: bool,
}

// Single plugin name argument for `uninstall`, `enable`, and `disable`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
pub(crate) struct PluginNameArg {
    /// Plugin name.
    #[usage(value_hint = usage::ValueHint::Other)]
    pub(crate) name: String,
}

// The arguments of `plugin upgrade`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
pub(crate) struct PluginUpgradeArgs {
    /// Specific plugin to upgrade (upgrades all installed plugins when omitted).
    #[usage(value_hint = usage::ValueHint::Other)]
    pub(crate) name: Option<String>,
}

// The arguments of `plugin search`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
pub(crate) struct PluginSearchArgs {
    /// Search term matching name, category, or summary (lists all when omitted).
    #[usage(value_hint = usage::ValueHint::Other)]
    pub(crate) query: Option<String>,
}

// The arguments of `plugin directory`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
pub(crate) struct PluginDirectoryArgs {
    /// Create the plugins directory and registry file if they do not exist.
    #[usage(long, bool_value)]
    pub(crate) ensure: bool,
}

// The arguments of `plugin verify`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct PluginVerifyArgs {
    /// Specific plugin name to verify (verifies all when omitted).
    #[usage(value_hint = usage::ValueHint::Other)]
    pub(crate) name: Option<String>,
    /// Emit machine-readable JSON instead of text.
    #[usage(long, bool_value)]
    pub(crate) json: bool,
}

// The arguments of `plugin sync`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct PluginSyncArgs {
    /// Specific installed plugin to synchronize (synchronizes all when omitted).
    #[usage(value_hint = usage::ValueHint::Other)]
    pub(crate) name: Option<String>,
    /// Remove broken registry entries and untracked folders in the store.
    #[usage(long, bool_value)]
    pub(crate) prune: bool,
    /// Emit machine-readable JSON instead of text.
    #[usage(long, bool_value)]
    pub(crate) json: bool,
}

// The arguments of `plugin audit`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct PluginAuditArgs {
    /// Specific built-in plugin to audit.
    #[usage(complete = crate::runtime_values::plugin_candidates)]
    pub(crate) name: Option<String>,
    /// Audit every built-in plugin even when specific plugins are enabled.
    #[usage(long, bool_value)]
    pub(crate) all: bool,
    /// Emit machine-readable JSON instead of text.
    #[usage(long, bool_value)]
    pub(crate) json: bool,
}

// The `trace` command: it holds only its own subcommands. (Plain comments, not docs: a doc
// comment on this struct would be help text.)
#[derive(Debug, usage::Args)]
pub(crate) struct TraceArgs {
    #[usage(subcommand)]
    pub(crate) command: TraceCommand,
}

#[derive(Debug, usage::Subcommands)]
pub(crate) enum TraceCommand {
    /// Open the viewer of a trace folder in the system's default browser.
    ///
    /// FOLDER is the folder the trace was written to, or its index.html. The viewer loads
    /// nothing from the network, so no server is needed. Exits with status 2 when FOLDER is
    /// not a trace or its recording was not stopped (the viewer is written when it stops),
    /// and with status 1 when the browser cannot be started.
    #[usage(example = "sbrs trace show traces/checkout")]
    Show(TraceShowArgs),
}

// The arguments of `trace show`. (Plain comments, not docs: a doc comment on this struct would
// be help text.)
#[derive(Debug, usage::Args)]
pub(crate) struct TraceShowArgs {
    /// The trace folder, or its index.html.
    #[usage(value_hint = usage::ValueHint::DirPath)]
    pub(crate) folder: PathBuf,
    /// Print the viewer's path instead of opening it.
    #[usage(long, bool_value)]
    pub(crate) print: bool,
}

// The options `grid-hub` and `grid-node` share. (Plain comments, not docs: a doc
// comment on this struct would be help text.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct GridArgs {
    /// What to do with the Grid process.
    #[usage(value_enum)]
    pub(crate) action: GridActionArg,
    /// The Selenium Server jar (default: SB_SELENIUM_SERVER_JAR, else the newest in
    /// downloaded_drivers/).
    /// This command never downloads it.
    #[usage(long, value_name = "PATH", value_hint = usage::ValueHint::AnyPath)]
    pub(crate) jar: Option<PathBuf>,
    /// The Java executable (default: `java` on PATH).
    #[usage(long, value_name = "PATH", value_hint = usage::ValueHint::AnyPath)]
    pub(crate) java: Option<PathBuf>,
    /// The address to listen on.
    #[usage(long = "grid-host", value_name = "HOST", value_hint = usage::ValueHint::Hostname)]
    pub(crate) host: Option<String>,
    /// The port to listen on (default: 4444 for a hub, 5555 for a node).
    #[usage(long = "grid-port", value_name = "PORT", value_hint = usage::ValueHint::Other)]
    pub(crate) port: Option<u16>,
    /// For a node, the hub to register with: a host or a URL.
    #[usage(long, value_name = "HOST_OR_URL", value_hint = usage::ValueHint::Other)]
    pub(crate) hub: Option<String>,
    /// Close sessions that have been idle this many seconds.
    #[usage(long = "timeout", value_name = "SECONDS", value_hint = usage::ValueHint::Other)]
    pub(crate) session_timeout: Option<u64>,
    /// How many seconds `start` waits for the Grid to become ready.
    #[usage(long, value_name = "SECONDS", default = "60", value_hint = usage::ValueHint::Other)]
    pub(crate) wait: u64,
    /// Log at INFO instead of WARNING.
    #[usage(short = 'v', long = "verbose", bool_value)]
    pub(crate) verbose: bool,
    /// Start even if something already accepts connections on the port.
    #[usage(long, bool_value)]
    pub(crate) skip_port_check: bool,
    /// More arguments for the Selenium Server, after `--`.
    #[usage(double_dash = "required", value_hint = usage::ValueHint::Other)]
    pub(crate) extra_args: Vec<String>,
}

#[derive(Clone, Copy, Debug, usage::ValueEnum)]
pub(crate) enum ImportSourceArg {
    Auto,
    SeleniumBase,
    Selenium,
}

/// The languages `sbrs import-playwright` reads.
#[derive(Clone, Copy, Debug, usage::ValueEnum)]
pub(crate) enum PlaywrightLanguageArg {
    /// JavaScript.
    Js,
    /// TypeScript.
    Ts,
    /// Input script written with Python Playwright.
    Python,
}

impl From<PlaywrightLanguageArg> for ScriptLanguage {
    fn from(value: PlaywrightLanguageArg) -> Self {
        match value {
            PlaywrightLanguageArg::Js => ScriptLanguage::JavaScript,
            PlaywrightLanguageArg::Ts => ScriptLanguage::TypeScript,
            PlaywrightLanguageArg::Python => ScriptLanguage::Python,
        }
    }
}

/// The languages `sbrs import-puppeteer` reads.
#[derive(Clone, Copy, Debug, usage::ValueEnum)]
pub(crate) enum PuppeteerLanguageArg {
    /// JavaScript.
    Js,
    /// TypeScript.
    Ts,
    /// A Chrome DevTools Recorder JSON export.
    Json,
}

impl From<PuppeteerLanguageArg> for ScriptLanguage {
    fn from(value: PuppeteerLanguageArg) -> Self {
        match value {
            PuppeteerLanguageArg::Js => ScriptLanguage::JavaScript,
            PuppeteerLanguageArg::Ts => ScriptLanguage::TypeScript,
            PuppeteerLanguageArg::Json => ScriptLanguage::RecorderJson,
        }
    }
}

impl BrowserArg {
    /// The word that names the browser on the command line and in `SB_BROWSER`.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Chromium => "chromium",
            Self::Edge => "edge",
            Self::Firefox => "firefox",
            Self::Brave => "brave",
            Self::Comet => "comet",
            Self::Opera => "opera",
            Self::Vivaldi => "vivaldi",
            Self::Safari => "safari",
            Self::Ie => "ie",
            Self::Cft => "cft",
            Self::Chs => "chs",
        }
    }
}

impl From<BrowserArg> for Browser {
    fn from(value: BrowserArg) -> Self {
        match value {
            BrowserArg::Chrome => Browser::Chrome,
            BrowserArg::Chromium => Browser::Chromium,
            BrowserArg::Edge => Browser::Edge,
            BrowserArg::Firefox => Browser::Firefox,
            BrowserArg::Brave => Browser::Brave,
            BrowserArg::Comet => Browser::Comet,
            BrowserArg::Opera => Browser::Opera,
            BrowserArg::Vivaldi => Browser::Vivaldi,
            BrowserArg::Safari => Browser::Safari,
            BrowserArg::Ie => Browser::InternetExplorer,
            BrowserArg::Cft => Browser::ChromeForTesting,
            BrowserArg::Chs => Browser::ChromeHeadlessShell,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Secret(secrecy::SecretString);

impl Secret {
    pub(crate) fn expose(&self) -> &str {
        use secrecy::ExposeSecret as _;
        self.0.expose_secret()
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl std::str::FromStr for Secret {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(secrecy::SecretString::from(s.to_owned())))
    }
}

// The `drivers` command: inspect installed browsers and drivers, sync matching
// drivers, or clean stale downloads. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
pub(crate) struct DriversArgs {
    #[usage(subcommand)]
    pub(crate) command: DriversCommand,
}

#[derive(Debug, usage::Subcommands)]
pub(crate) enum DriversCommand {
    /// List installed browsers, their major versions, active driver status, and downloaded drivers.
    ///
    /// Inspects Chrome, Chromium, Edge, Firefox, Safari, Brave, Opera, Vivaldi,
    /// Chrome for Testing (cft), and chrome-headless-shell (chs), or only the
    /// browser named by the global --browser option or SB_BROWSER.
    #[usage(alias = "ls")]
    #[usage(example = "sbrs drivers list")]
    #[usage(example = "sbrs drivers list --installed-only")]
    #[usage(example = "sbrs drivers list --json")]
    List(DriversListArgs),
    /// Download matching WebDriver binaries for detected browsers (or --browser).
    ///
    /// Skips browsers whose active driver already matches, and skips Safari
    /// (which uses macOS's built-in /usr/bin/safaridriver). Pass --dry-run to
    /// preview what would be downloaded without touching the network.
    #[usage(example = "sbrs drivers sync")]
    #[usage(example = "sbrs --browser brave drivers sync")]
    #[usage(example = "sbrs drivers sync --dry-run")]
    Sync(DriversSyncArgs),
    /// Remove stale downloaded driver versions from ./downloaded_drivers/.
    ///
    /// Keeps the newest versioned directory per driver family by default
    /// (--keep 1). Downloaded browsers (cft, chs, chromium) and Selenium Server
    /// jars are never removed.
    #[usage(example = "sbrs drivers clean")]
    #[usage(example = "sbrs drivers clean --keep 2 --dry-run")]
    #[usage(example = "sbrs drivers clean --all")]
    Clean(DriversCleanArgs),
}

// Arguments for `sbrs drivers list`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct DriversListArgs {
    /// Emit machine-readable JSON instead of a table.
    #[usage(long, bool_value)]
    pub(crate) json: bool,
    /// Show only browsers detected on this machine.
    #[usage(long, bool_value)]
    pub(crate) installed_only: bool,
}

// Arguments for `sbrs drivers sync`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct DriversSyncArgs {
    /// Preview which drivers would be installed without downloading anything.
    #[usage(long, bool_value)]
    pub(crate) dry_run: bool,
    /// Also copy each synced driver into SB_DRIVER_PATH_DIR (else /usr/local/bin).
    #[usage(short = 'p', long, bool_value)]
    pub(crate) path: bool,
}

// Arguments for `sbrs drivers clean`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct DriversCleanArgs {
    /// Number of newest versioned folders to keep per driver family (default: 1).
    #[usage(long, value_name = "COUNT", default = "1", value_hint = usage::ValueHint::Other)]
    pub(crate) keep: usize,
    /// Remove all downloaded driver versions and flat driver binaries (browsers and jars are kept).
    #[usage(long, bool_value)]
    pub(crate) all: bool,
    /// Show what would be removed without deleting anything.
    #[usage(long, bool_value)]
    pub(crate) dry_run: bool,
}
