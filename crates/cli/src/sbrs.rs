#![recursion_limit = "1024"]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use seleniumbase_rs::api::recorder::{RecordedAction, RecorderSession};
use seleniumbase_rs::api::scenario::{Scenario, run_scenario, write_dashboard};
use seleniumbase_rs::artifacts::{artifact_path, ensure_latest_logs_dir};
use seleniumbase_rs::browser::driver_version::binary_major_for;
#[cfg(feature = "pdf")]
use seleniumbase_rs::cli::commands::looks_like_pdf;
use seleniumbase_rs::cli::commands::{
    DeferredResult, DeferredSpec, blank_file_input_page, download_file_name,
    format_deferred_summary, html_data_url, parse_deferred_spec_json, parse_deferred_specs,
};
use seleniumbase_rs::cli::devtools::{
    DEFAULT_DEVTOOLS_PORT, DevtoolsRequest, ensure_port_is_free, ready_message,
};
use seleniumbase_rs::cli::plugin_cmd::{self, PluginChoice};
use seleniumbase_rs::cli::prompt;
use seleniumbase_rs::cli::scaffold::{Scaffold, ScaffoldError};
#[cfg(feature = "tui")]
use seleniumbase_rs::cli::scripts::{
    behave_gui_tui, caseplans_tui, feature_files, recorder_tui, sb_commander,
};
use seleniumbase_rs::cli::scripts::{
    behave_options, logo_helper, rich_helper, sb_behave_gui, sb_caseplans, sb_grid, sb_install,
    sb_recorder,
};
use seleniumbase_rs::common::encryption::{decrypt_with_passphrase, encrypt_with_passphrase};
use seleniumbase_rs::common::shutdown::{
    Outcome, Shutdown, cleanup_within, drain_cleanups, run_until_shutdown, timeout_from_env,
};
use seleniumbase_rs::config::plugins::PluginSelection;
use seleniumbase_rs::config::proxy_list::ProxyList;
use seleniumbase_rs::config::settings::{
    FINGERPRINT_ENV, START_PAGE_ENV, Settings, SettingsOverrides,
};
use seleniumbase_rs::resources::assets;
use seleniumbase_rs::undetected::patcher::find_system_chrome;
use seleniumbase_rs::utilities::grid_server::{GridRole, default_state_dir};
use seleniumbase_rs::utilities::importer::{
    ScriptImportOptions, ScriptLanguage, import_playwright, import_puppeteer,
};
use seleniumbase_rs::{
    BaseCase, Browser, BrowserConfig, ChromeBinaryPatcher, ChromedriverPatcher, DriverMode,
    ImportOptions, ImportSeverity, PatchPreset, PythonSource, RuntimeConfig, import_python,
    init_tracing_from_runtime,
};
use serde_json::{Value, json};

#[path = "sbrs_bin/output.rs"]
mod output;
mod style;

// The sources name the parser crate `usage`; the dependency is `usage-rs`, which is the name
// the derives of usage 7 write their code against (see its entry in `Cargo.toml`).
extern crate usage_rs as usage;

mod args;
#[path = "args/doctor.rs"]
mod args_doctor;
#[path = "args/install.rs"]
mod args_install;

#[path = "spec/completion.rs"]
mod completion;
#[path = "commands/crypto.rs"]
mod crypto;
#[path = "commands/drivers/mod.rs"]
mod drivers;

mod diagnostic;

#[path = "commands/failure.rs"]
mod failure;

#[path = "spec/fig.rs"]
mod fig;
#[path = "commands/har.rs"]
mod har;
#[path = "commands/info.rs"]
mod info;

#[path = "spec/plugin_catalog.rs"]
mod plugin_catalog;
#[path = "flags/plugin_flags.rs"]
mod plugin_flags;
#[path = "commands/proxy.rs"]
mod proxy;
#[path = "flags/recorder_flags.rs"]
mod recorder_flags;

#[path = "flags/browser_flags.rs"]
mod browser_flags;
#[cfg(feature = "turso")]
#[path = "commands/history.rs"]
mod history;
#[cfg(all(test, not(feature = "turso")))]
mod man;
#[cfg(all(test, not(feature = "turso")))]
#[path = "spec/reference.rs"]
mod reference;
#[path = "commands/report.rs"]
mod report;
#[path = "spec/runtime_values.rs"]
mod runtime_values;
mod self_upgrade;
#[path = "commands/session/mod.rs"]
mod session;
#[path = "spec/strict.rs"]
mod strict;
#[path = "commands/trace.rs"]
mod trace;
#[path = "commands/upgrade.rs"]
mod upgrade;

#[path = "flags/test_args.rs"]
mod test_args;
#[path = "flags/test_session.rs"]
mod test_session;
#[path = "sbrs_bin/watch.rs"]
mod watch;

use failure::ArgumentError;
use recorder_flags::RecorderFlags;
use test_args::TestArgs;

/// What `sbrs --version` prints after the program name. It names the library
/// package, as it did when the binary was part of it, not this crate
/// (`seleniumbase-rs-cli`), so the line is the same as before the split.
pub(crate) const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (seleniumbase-rs)");

#[path = "sbrs_bin/args_types.rs"]
mod args_types;
#[path = "sbrs_bin/commands.rs"]
mod commands;
#[path = "sbrs_bin/commands_meta.rs"]
mod commands_meta;
#[path = "sbrs_bin/devtools.rs"]
mod devtools;
#[path = "sbrs_bin/dispatch.rs"]
mod dispatch;
#[path = "sbrs_bin/handlers/mod.rs"]
mod handlers;
#[path = "sbrs_bin/runner.rs"]
mod runner;
#[cfg(test)]
#[path = "sbrs_bin/tests.rs"]
mod tests;

pub(crate) use args_types::*;
use commands::Commands;
#[cfg(not(feature = "pdf"))]
use commands_meta::no_pdf_support;
#[cfg(not(feature = "tui"))]
use commands_meta::no_terminal_ui;
#[cfg(feature = "pdf")]
use commands_meta::resolve_pdf;
#[cfg(feature = "tui")]
use commands_meta::run_recorder_app;
use commands_meta::{
    DoctorPalette, PageEnd, check_page_arguments, command_name, context, encryption_passphrase,
    ensure_parent_dir, file_len_or_zero, here, http_download, navigable_url_async, report_created,
    run_doctor, run_download, run_grid, run_prompt, selected_browser, solve_captcha_and_expect,
    start_page_url, text_or_stdin, write_creating_parent, wrong_passphrase,
};
pub(crate) use devtools::{patch_cache_dir, resolve_proxy, run_devtools};
use dispatch::run_command;
#[cfg(feature = "pdf")]
use handlers::run_pdf_text_cmd;
#[cfg(feature = "tui")]
use handlers::run_tui_or_exit;
use handlers::{
    CompletionFormat, PreparedRun, plugin_choice, prepare_browser_run, run_choose_file_cmd,
    run_deferred_cmd, run_download_file_cmd, run_mkrec_cmd, run_page_action, run_patch_chrome_cmd,
    run_patch_chromedriver_cmd, run_print_pdf_cmd, run_replay_cmd, run_scenario_cmd, run_test_cmd,
    try_run_offline_command,
};
use runner::run;

#[derive(Debug, usage::Cli)]
#[usage(
    bin = "sbrs",
    name = "sbrs",
    version = VERSION,
    about = "SeleniumBaseRust CLI",
    long_about = "A Rust port of the Python SeleniumBase testing framework. Provides browser automation, stealth/undetected modes, and a command-line helper.",
    repository = env!("CARGO_PKG_REPOSITORY"),
    logo = logo_helper::LOGO,
    completion,
    unknown_flags = "error",
    args_override_self = false
)]
pub(crate) struct Cli {
    #[usage(
        long,
        global,
        value_name = "URL",
        value_hint = usage::ValueHint::Url,
        help = "WebDriver server URL (default: SB_WEBDRIVER_URL, else http://localhost:4444)"
    )]
    webdriver: Option<String>,
    #[usage(
        long,
        global,
        value_enum,
        help = "Browser engine to launch (SB_BROWSER; default: chrome, or the config file's)"
    )]
    pub(crate) browser: Option<BrowserArg>,
    #[usage(long, global, bool_value, help = "Use Vivaldi (SB_BROWSER=vivaldi)")]
    pub(crate) vivaldi: bool,
    #[usage(long, global, aliases = ["gui"], bool_value, help = "Run the browser in headed mode (SB_HEADLESS=false)")]
    pub(crate) headed: bool,
    #[usage(long, global, aliases = ["headless2"], bool_value, help = "Run the browser in headless mode (SB_HEADLESS)")]
    pub(crate) headless: bool,
    #[usage(
        long,
        global,
        bool_value,
        help = "Enable Chrome DevTools Protocol mode (SB_MODE=cdp)"
    )]
    cdp: bool,
    #[usage(
        long,
        global,
        bool_value,
        aliases = ["undetected", "undetectable"],

        help = "Enable undetected-chromedriver style evasions (SB_MODE=uc)"
    )]
    uc: bool,
    #[usage(long, global, value_hint = usage::ValueHint::Other, help = "Override the default user agent string (SB_USER_AGENT)")]
    pub(crate) user_agent: Option<String>,
    #[usage(short = 'a', long, global, value_hint = usage::ValueHint::Other, help = "Alias for --user-agent (SB_USER_AGENT)")]
    agent: Option<String>,
    #[usage(long, global, value_hint = usage::ValueHint::Other, help = "Locale string for the browser context (SB_LOCALE)")]
    locale: Option<String>,
    /// Page the browser opens first, Python's --start-page (SB_START_PAGE; aliases --url and --start_page)
    ///
    /// Every command starts its own browser and closes it at the end, so a command that
    /// acts on a page (text, click, screenshot, assert-element, ...) acts on this one:
    /// `sbrs --url https://example.com text --css p`. A bare host gets `https://` and
    /// a local file becomes a `file://` URL. The command line wins over SB_START_PAGE, which
    /// wins over the `start_page` key of the settings file. Commands that open a URL of
    /// their own (open, smoke, download-file, print-pdf, pdf-text, assert-pdf-text, record)
    /// refuse it.
    #[usage(
        long = "start-page",
        global,
        visible_aliases = ["url", "start_page"],
        value_name = "URL",
        value_hint = usage::ValueHint::Url
    )]
    start_page: Option<String>,
    /// Save a screenshot to latest_logs/ just before the browser closes, and print its path (SB_SAVE_SCREENSHOT)
    ///
    /// Python's `--save-screenshot`. A command that acts on the page (click, type, ...) also
    /// prints where it ended up as `Now at: <url> (<title>)`.
    #[usage(
        long = "save-screenshot",
        global,
        visible_alias = "save_screenshot",
        bool_value
    )]
    save_screenshot: bool,
    #[usage(
        long,
        global,
        bool_value,
        aliases = ["adblock", "block-ads"],

        help = "Refuse the requests of ad and tracker hosts (SB_AD_BLOCK; Chromium WebDriver sessions)"
    )]
    ad_block: bool,
    #[usage(
        long,
        global,
        aliases = ["proxy-server", "proxy-string"],
        value_hint = usage::ValueHint::Other, help = "Proxy (SB_PROXY; host:port or scheme://host:port); with --proxy-list, a name from the list"
    )]
    pub(crate) proxy: Option<String>,
    #[usage(
        long,
        global,
        value_name = "FILE",
        value_hint = usage::ValueHint::FilePath, help = "File of proxies to choose from; without --proxy a random one is used (SB_PROXY_LIST)"
    )]
    pub(crate) proxy_list: Option<String>,
    #[usage(long, global, aliases = ["pac-url"], value_hint = usage::ValueHint::Url, help = "URL to a proxy auto-config (PAC) file (SB_PROXY_PAC_URL)")]
    proxy_pac_url: Option<String>,
    #[usage(
        long,
        global,
        value_hint = usage::ValueHint::DirPath, help = "Path to a persistent browser user-data directory (SB_USER_DATA_DIR)"
    )]
    user_data_dir: Option<String>,
    #[usage(long, global, value_hint = usage::ValueHint::DirPath, help = "Path to an unpacked extension directory (SB_EXTENSION_DIR)")]
    extension_dir: Option<String>,
    #[usage(
        long = "reuse-session",
        global,
        visible_aliases = ["reuse_session", "rs"],
        bool_value,
        help = "Share browsers among the tests of the run (SB_REUSE_SESSION)"
    )]
    pub(crate) reuse_session: bool,
    #[usage(
        long = "rcs",
        global,
        visible_aliases = ["reuse-class-session", "reuse_class_session"],
        bool_value,
        help = "Share a browser among the tests of one Rust module (SB_REUSE_CLASS_SESSION)"
    )]
    reuse_class_session: bool,
    #[usage(
        long,
        global,
        bool_value,
        aliases = ["mobile-emulator"],

        help = "Use a mobile device emulation profile (SB_MOBILE)"
    )]
    mobile: bool,
    #[usage(
        long = "esc-end",
        global,
        visible_aliases = ["esc_end", "ee"],
        bool_value,
        help = "End the current test when ESC is pressed in the browser (SB_ESC_END)"
    )]
    pub(crate) esc_end: bool,
    #[usage(
        long = "rec-sb-cdp",
        global,
        visible_alias = "rec_sb_cdp",
        bool_value,
        help = "Write recordings as pure CDP code (SB_REC_SB_CDP; sb_cdp Page and Locator calls)"
    )]
    rec_sb_cdp: bool,
    #[usage(short = 'c', long, global, aliases = ["settings-file", "settings"], value_hint = usage::ValueHint::FilePath, extensions("toml", "json"), help = "Path to a TOML/JSON settings file (SB_SETTINGS_FILE)")]
    config: Option<String>,
    /// Make every browser the command starts present the fingerprint in FILE (SB_FINGERPRINT)
    ///
    /// The file is a fingerprint JSON file (for example, exported by seleniumbase-rs-stealth).
    /// Chromium browsers (including Edge, Brave, Opera, and Vivaldi) auto-select CDP mode unless
    /// --uc or another mode is given, while Firefox automatically enables WebDriver BiDi. The
    /// command line wins over SB_FINGERPRINT, which wins over the `[fingerprint]` table of the
    /// settings file. The user agent, language and proxy named by their own options win over the
    /// fingerprint's.
    #[usage(long, global, value_name = "FILE", value_hint = usage::ValueHint::AnyPath)]
    pub(crate) fingerprint: Option<PathBuf>,
    /// Turn on a built-in plugin in the browsers the command starts (SB_PLUGINS; repeatable)
    ///
    /// Adds to the plugins the settings file (the [plugins] table) and SB_PLUGINS turn on.
    /// Precedence, highest first: the command line, then SB_PLUGINS (which replaces the names
    /// the file enables), then the settings file. `sbrs plugin list` shows the plugins this
    /// build has. `sbrs test` passes the names on to the tests as SB_PLUGINS.
    #[expect(
        rustdoc::broken_intra_doc_links,
        reason = "`[plugins]` is a TOML table in help text, not a link"
    )]
    // The flag is declared in `PluginFlags`: a completer needs an `Args` struct of its own.
    #[usage(flatten)]
    pub(crate) plugin_flags: plugin_flags::PluginFlags,
    /// Set one option of a plugin, NAME.KEY=VALUE with a TOML VALUE (repeatable)
    ///
    /// Quote the whole option so the shell keeps the quotes of a string:
    /// --plugin-opt 'shield.level="strict"'. An option given here replaces the same option
    /// from SB_PLUGINS or the settings file and keeps the plugin's other options, so the
    /// precedence is the command line, then SB_PLUGINS, then the file. The plugin must be
    /// turned on by --plugin, SB_PLUGINS or the file. Not available for `sbrs test`: put
    /// the options in the [plugins.NAME] table of the settings file.
    #[usage(long, global, value_name = "NAME.KEY=VALUE", value_hint = usage::ValueHint::Other)]
    pub(crate) plugin_opt: Vec<String>,
    /// The options of the browser and the page, one flag for each row of the option table
    /// (`sbrs options` lists them): `--dark`, `--metrics 360,640,2`, `--block-images`, ...
    #[usage(flatten, next_help_heading = "Browser options")]
    pub(crate) browser_flags: browser_flags::BrowserFlags,
    /// The options of Recorder Mode, Python's `--rec` and its companions.
    #[usage(flatten, next_help_heading = "Recorder options")]
    pub(crate) recorder: RecorderFlags,

    #[usage(subcommand)]
    pub(crate) command: Commands,
}

/// The stack `sbrs` runs on. Building the parser for every command and
/// matching them needs more than the 1 MB a main thread gets on Windows (a
/// debug build overflowed it before printing anything), so `sbrs` runs on a
/// thread of its own with a stack of a known size on every system.
const STACK_BYTES: usize = 16 * 1024 * 1024;

fn main() -> std::process::ExitCode {
    let worker = std::thread::Builder::new()
        .name("sbrs".to_owned())
        .stack_size(STACK_BYTES)
        .spawn(run_command);
    match worker.map(std::thread::JoinHandle::join) {
        Ok(Ok(code)) => code,
        // The thread panicked; the panic message has been printed already.
        Ok(Err(_)) => std::process::ExitCode::FAILURE,
        Err(error) => {
            style::eprint_error(format!("could not start sbrs: {error}"));
            std::process::ExitCode::FAILURE
        }
    }
}

/// Parses `argv`, whose first word is the program name, as `parse_command_line` does: the
/// checks of [`strict`] first, then the parser. A request for help is an error here, with
/// nothing to say.
#[cfg(test)]
fn try_parse_checked(argv: &[&str]) -> Result<Cli, String> {
    let argv: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsStr::new).collect();
    let words = argv.get(1..).unwrap_or_default();
    strict::check(Cli::spec(), Cli::command(), words)
        .and_then(|()| Cli::parse_from_argv(&argv))
        .map_err(|error| Cli::render_failure(words, &error))
}
