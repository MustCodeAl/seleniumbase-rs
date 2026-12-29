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
#[cfg(test)]
mod man;
#[cfg(test)]
#[path = "spec/reference.rs"]
mod reference;
#[path = "commands/report.rs"]
mod report;
#[path = "spec/runtime_values.rs"]
mod runtime_values;
mod self_upgrade;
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
#[path = "sbrs_bin/handlers.rs"]
mod handlers;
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

/// Runs the command on a Tokio runtime and turns its result into an exit status.
/// Whether `error`, or any error it was caused by, is a broken pipe.
fn is_broken_pipe(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut current = Some(error);
    while let Some(error) = current {
        if error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::BrokenPipe)
        {
            return true;
        }
        current = error.source();
    }
    false
}

fn run_command() -> std::process::ExitCode {
    diagnostic::install_panic_hook();
    // A completion request is answered before the runtime starts, with the commands of the
    // plugin catalog among the candidates; without a catalog `Cli::parse` answers it as usual.
    let argv: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(answer) = plugin_catalog::completion(&argv) {
        // A reader that went away is the end of a pipeline, not a failure.
        if let Err(error) = std::io::stdout().lock().write_all(answer.as_bytes())
            && error.kind() != std::io::ErrorKind::BrokenPipe
        {
            anstream::eprintln!("warning: could not write completion output: {error}");
        }
        return std::process::ExitCode::SUCCESS;
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            style::eprint_error(format!("could not start the async runtime: {error}"));
            return std::process::ExitCode::FAILURE;
        }
    };
    match runtime.block_on(execute()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        // The reader of standard output went away (`sbrs ... | head`): the
        // normal end of a pipeline, not a failure.
        Err(error) if is_broken_pipe(error.as_ref()) => std::process::ExitCode::SUCCESS,
        // An option the command refuses, said as a parse failure is, with no browser started.
        Err(error) if error.is::<ArgumentError>() => {
            eprint!("{}", failure::render_argument_error(error.as_ref()));
            std::process::ExitCode::from(2)
        }
        Err(error) => {
            // The report (a code, the message, its causes, a help line) and an exit status that
            // says which kind of failure it was (see `exit_code_for`).
            diagnostic::print("sbrs", error.as_ref());
            std::process::ExitCode::from(rich_helper::exit_code_for(error.as_ref()))
        }
    }
}

/// `sbrs test --settings-file FILE` is `sbrs -c FILE test`: the one setting names the file the
/// command and the tests it starts read.
fn with_settings_file(mut cli: Cli) -> Cli {
    if cli.config.is_none()
        && let Commands::Test(test) = &cli.command
    {
        cli.config = test.settings_file();
    }
    cli
}

/// `Cli::parse`, after the checks of [`strict`] that usage does not make itself. A command line that
/// does not parse prints the page of the command its words reached (see [`failure`]) and then the
/// error, on standard error, and exits with status 2. Help, version and completion requests are
/// answered by `Cli::parse` as before.
fn parse_command_line() -> Cli {
    let raw_args = match usage::response::expand(std::env::args_os().skip(1)) {
        Ok(expanded) => expanded,
        Err(error) => {
            style::eprint_error(format!("could not expand response file: {error}"));
            std::process::exit(2);
        }
    };
    let argv = test_args::python_spellings(raw_args);
    let words: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsString::as_os_str).collect();
    if words
        .first()
        .is_some_and(|word| *word == failure::COMPLETE_WORD)
    {
        return Cli::parse();
    }
    if let Err(error) = strict::check(Cli::spec(), Cli::command(), &words) {
        eprint!("{}", failure::render(&words, &error));
        std::process::exit(2);
    }
    match Cli::parse_from(&words) {
        Ok(cli) => match plugin_task_words(&cli) {
            Some(captured) => plugin_task(&words, captured),
            None => with_settings_file(cli),
        },
        Err(error) if failure::is_request(&error) => {
            print_catalog_help(&error);
            Cli::parse()
        }
        Err(error) => {
            eprint!("{}", failure::render(&words, &error));
            std::process::exit(2);
        }
    }
}

/// The words after `sbrs plugin` that the declarations do not know, when `cli` holds them: a
/// command of the catalog of [`plugin_catalog`], or a mistake.
fn plugin_task_words(cli: &Cli) -> Option<&[std::ffi::OsString]> {
    match &cli.command {
        Commands::Plugin(PluginArgs {
            command: PluginCommand::External(words),
        }) => Some(words),
        _ => None,
    }
}

/// `sbrs plugin NAME ...`, which the catalog of [`plugin_catalog`] judges: the options of the task
/// of the plugin `NAME` make `sbrs plugin run NAME ...`, a request for its page is answered on
/// standard output with status 0, and anything else is refused like a failed parse, with status 2.
/// `words` is the command line without the program name, and ends with `captured`.
fn plugin_task(words: &[&std::ffi::OsStr], captured: &[std::ffi::OsString]) -> Cli {
    match plugin_catalog::dispatch(captured) {
        plugin_catalog::Dispatch::Run => {
            let mut run = words.to_vec();
            run.insert(words.len() - captured.len(), std::ffi::OsStr::new("run"));
            match Cli::parse_from(&run) {
                Ok(cli) => with_settings_file(cli),
                Err(error) => {
                    eprint!("{}", failure::render(&run, &error));
                    std::process::exit(2);
                }
            }
        }
        plugin_catalog::Dispatch::Page(page) => {
            print!("{page}");
            std::process::exit(0);
        }
        plugin_catalog::Dispatch::Refused(message) => {
            let error = ArgumentError::new(plugin_catalog::PARENT, message);
            eprint!("{}", failure::render_argument_error(&error));
            std::process::exit(2);
        }
    }
}

/// The help page of `sbrs plugin` lists the plugins that have a task, which no declaration
/// holds: when `error` asks for that page, prints the page the catalog makes and exits with 0.
/// Any other request is left to `Cli::parse`.
fn print_catalog_help(error: &usage::Error<'_, '_>) {
    if let usage::Error::Help { cmd, long } = error
        && let Some((path, _)) = usage::help::find(Cli::spec(), cmd)
        && path[1..].join(" ") == plugin_catalog::PARENT
        && let Some(page) = plugin_catalog::help_page(plugin_catalog::PARENT, *long)
    {
        print!("{page}");
        std::process::exit(0);
    }
}

async fn execute() -> Result<(), Box<dyn std::error::Error>> {
    // One bad SB_* variable must not drop the good ones, SB_LOG_LEVEL among
    // them; the bad ones are reported once logging works.
    let (runtime, problems) = RuntimeConfig::from_env_lenient();
    init_tracing_from_runtime(&runtime);
    for problem in &problems {
        tracing::warn!(%problem, "ignored an invalid SB_* variable, its default is used");
    }

    let args = parse_command_line();
    let stops_itself = matches!(
        args.command,
        Commands::Mkrec { .. }
            | Commands::Recorder
            | Commands::Devtools { .. }
            | Commands::Proxy(_)
    );
    // `encrypt` and `decrypt` with no argument on a terminal prompt in a loop and handle
    // Ctrl-C themselves (`Exiting...`, status 0).
    let stops_itself = stops_itself
        || (matches!(
            args.command,
            Commands::Encrypt { text: None } | Commands::Decrypt { token: None }
        ) && crypto::prompts());

    // `proxy` stops itself on SIGINT or SIGTERM and ends with 0. `record` stops itself on
    // SIGINT or SIGTERM so that it can save what it
    // captured, and `devtools` so that it can close its browser and exit
    // with 0. A signal cancels any other command, which closes its browser.
    //
    // `run` holds the locals of every command, so its future is large. It is
    // boxed so that it lives on the heap: kept on the main thread's stack, and
    // copied again by the signal race, it overflowed the 8 MiB stack in debug
    // builds as soon as a command compiled a few regular expressions.
    let work = Box::pin(run(args));
    let outcome = if stops_itself {
        Outcome::Completed(work.await)
    } else {
        run_until_shutdown(work).await?
    };
    match outcome {
        Outcome::Completed(result) => {
            // Browsers dropped on the way out are closed in the background; wait.
            drain_cleanups(timeout_from_env()).await;
            result
        }
        Outcome::Interrupted(signal) => {
            eprintln!("\n{signal} received; stopping...");
            let grace = std::cmp::min(timeout_from_env(), Duration::from_secs(2));
            tokio::select! {
                _ = drain_cleanups(grace) => {}
                _ = tokio::signal::ctrl_c() => {
                    eprintln!("\nSecond signal received; force exiting.");
                    std::process::exit(signal.exit_code());
                }
            }
            eprintln!("{signal} received; stopped.");
            std::process::exit(signal.exit_code());
        }
    }
}

/// The proxy a command uses: `proxy` as given, or, with a proxy list, the
/// entry `proxy` names in it (a random entry when `proxy` is unset).
pub(crate) fn resolve_proxy(
    proxy: Option<&str>,
    proxy_list: Option<&str>,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    // The flag, else its variable.
    let proxy_list = proxy_list
        .map(str::to_owned)
        .or_else(|| seleniumbase_rs::config::env_vars::text("SB_PROXY_LIST"));
    let Some(path) = proxy_list.as_deref() else {
        return Ok(proxy.map(str::to_owned));
    };
    // With a list, the proxy may be the name that SB_PROXY gives.
    let proxy = proxy
        .map(str::to_owned)
        .or_else(|| seleniumbase_rs::config::env_vars::text("SB_PROXY"));
    let proxy = proxy.as_deref();
    let list = ProxyList::from_file(path)?;
    Ok(Some(match proxy {
        Some(name_or_proxy) => list.resolve(name_or_proxy)?,
        None => {
            let entry = list
                .random()
                .ok_or_else(|| format!("the proxy list {path} is empty"))?;
            rich_helper::print_notice(&format!("Using proxy {entry}"));
            entry.spec().to_owned()
        }
    }))
}

/// The cache base folder `sbrs patch-chrome` passes to `ChromeBinaryPatcher`:
/// `--cache-dir`, else `SB_PATCH_CACHE_DIR`, else the platform cache directory
/// (matching `ChromeBinaryPatcher`'s default `seleniumbase-rs/chrome-patches` layout).
pub(crate) fn patch_cache_dir(flag: Option<String>, variable: Option<String>) -> PathBuf {
    flag.or(variable)
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::cache_dir().unwrap_or_default())
}

/// The browser `sbrs devtools` launches: its binary (`None` to search for
/// Chrome), whether to search for Chromium instead, and its name.
pub(crate) fn devtools_browser(
    browser: Option<Browser>,
    browser_path: Option<&str>,
) -> Result<(Option<PathBuf>, bool, String), Box<dyn std::error::Error>> {
    if let Some(path) = browser_path {
        return Ok((
            Some(PathBuf::from(path)),
            false,
            format!("The browser at {path}"),
        ));
    }
    match browser {
        None | Some(Browser::Chrome) => Ok((None, false, "Google Chrome".to_owned())),
        Some(Browser::Chromium) => Ok((None, true, "Chromium".to_owned())),
        Some(Browser::Safari | Browser::InternetExplorer | Browser::Remote) => Err(
            "sbrs devtools launches Chromium browsers (Chrome, Chromium, Edge, Brave, Opera, Vivaldi, Comet, cft, chs) or Firefox; Safari and IE are not supported"
                .into(),
        ),
        Some(other) => {
            let name = match other {
                Browser::Edge => "Microsoft Edge".to_owned(),
                _ => format!("{other:?}"),
            };
            let path = seleniumbase_rs::browser::binaries::locate(other).ok_or_else(|| {
                format!("{name} was not found on this machine; install it or pass --browser-path")
            })?;
            Ok((Some(path), false, name))
        }
    }
}

fn is_firefox_target(browser: Option<Browser>, browser_path: Option<&str>) -> bool {
    browser == Some(Browser::Firefox)
        || browser_path.is_some_and(|p| p.to_ascii_lowercase().contains("firefox"))
}

struct DevtoolsTlsFlags {
    proxy_preset: Option<seleniumbase_rs::ProxyPreset>,
    ca_cert: Option<PathBuf>,
    accept_insecure_certs: bool,
}

fn resolve_devtools_tls_flags(args: &Cli) -> Result<DevtoolsTlsFlags, Box<dyn std::error::Error>> {
    let browser_opts = args
        .browser_flags
        .options()
        .map_err(|message| ArgumentError::new("devtools", message))?;
    let proxy_preset = browser_opts
        .iter()
        .rev()
        .find(|(opt, _)| *opt == "SB_PROXY_PRESET")
        .map(|(_, value)| value.parse::<seleniumbase_rs::ProxyPreset>())
        .transpose()?
        .or_else(|| {
            seleniumbase_rs::config::env_vars::text("SB_PROXY_PRESET")
                .and_then(|value| value.parse::<seleniumbase_rs::ProxyPreset>().ok())
        });
    let ca_cert = browser_opts
        .iter()
        .rev()
        .find(|(opt, _)| *opt == "SB_CA_CERT")
        .map(|(_, value)| PathBuf::from(value))
        .or_else(|| seleniumbase_rs::config::env_vars::text("SB_CA_CERT").map(PathBuf::from));
    let accept_insecure_certs = browser_opts
        .iter()
        .rev()
        .find(|(opt, _)| *opt == "SB_ACCEPT_INSECURE_CERTS")
        .map(|(_, value)| value == "true")
        .unwrap_or_else(|| {
            seleniumbase_rs::config::env_vars::text("SB_ACCEPT_INSECURE_CERTS").is_some_and(
                |value| {
                    matches!(
                        value.trim().to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "on"
                    )
                },
            )
        });
    Ok(DevtoolsTlsFlags {
        proxy_preset,
        ca_cert,
        accept_insecure_certs,
    })
}

fn firefox_devtools_proxy_prefs(
    proxy: Option<&str>,
    proxy_preset: Option<seleniumbase_rs::ProxyPreset>,
) -> Result<serde_json::Map<String, serde_json::Value>, Box<dyn std::error::Error>> {
    let mut prefs = serde_json::Map::new();
    let effective_proxy = proxy
        .map(str::to_owned)
        .or_else(|| proxy_preset.map(|preset| preset.default_server().to_owned()));
    if let Some(raw_proxy) = effective_proxy {
        let parsed: seleniumbase_rs::browser::options::ProxyAddress = raw_proxy.parse()?;
        let bypass = proxy_preset
            .map(seleniumbase_rs::ProxyPreset::proxy_bypass_list)
            .unwrap_or_default();
        prefs.extend(parsed.firefox_preferences(&bypass));
    }
    Ok(prefs)
}

async fn write_firefox_user_js(
    profile_dir: &Path,
    prefs: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), Box<dyn std::error::Error>> {
    use tokio::io::AsyncWriteExt;

    if prefs.is_empty() {
        return Ok(());
    }
    tokio::fs::create_dir_all(profile_dir).await?;
    let user_js_path = profile_dir.join("user.js");
    let mut lines = String::new();
    for (key, value) in prefs {
        let key_json = serde_json::to_string(key)?;
        let val_json = serde_json::to_string(value)?;
        lines.push_str(&format!("user_pref({key_json}, {val_json});\n"));
    }
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&user_js_path)
        .await?;
    file.write_all(lines.as_bytes()).await?;
    Ok(())
}

async fn run_firefox_devtools(
    args: &Cli,
    executable: Option<PathBuf>,
    name: &str,
    port: u16,
    json_mode: bool,
    page: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut shutdown = Shutdown::install()?;
    let bin = executable
        .or_else(|| seleniumbase_rs::browser::binaries::locate(Browser::Firefox))
        .ok_or("Firefox was not found on this machine; install it or pass --browser-path")?;
    let tls_flags = resolve_devtools_tls_flags(args)?;
    let proxy = resolve_proxy(args.proxy.as_deref(), args.proxy_list.as_deref())?;
    let proxy_prefs = firefox_devtools_proxy_prefs(proxy.as_deref(), tls_flags.proxy_preset)?;
    if let Some(cert) = &tls_flags.ca_cert {
        eprintln!(
            "note: Firefox CLI remote debugging does not accept a --ca-cert CLI flag; import {} into the Firefox profile or pass acceptInsecureCerts via WebDriver BiDi.",
            cert.display()
        );
    } else if tls_flags.accept_insecure_certs {
        eprintln!(
            "note: Firefox CLI remote debugging applies --accept-insecure-certs per WebDriver BiDi session capability (acceptInsecureCerts: true)."
        );
    }
    let actual_port = if port == 0 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        listener.local_addr()?.port()
    } else {
        ensure_port_is_free(port)?;
        port
    };
    let mut ephemeral_profile: Option<tempfile::TempDir> = None;
    let profile_dir = if let Some(profile) = &args.user_data_dir {
        let path = PathBuf::from(profile);
        write_firefox_user_js(&path, &proxy_prefs).await?;
        Some(path)
    } else if !proxy_prefs.is_empty() {
        let dir = tempfile::tempdir()?;
        write_firefox_user_js(dir.path(), &proxy_prefs).await?;
        let path = dir.path().to_path_buf();
        ephemeral_profile = Some(dir);
        Some(path)
    } else {
        None
    };
    let mut cmd = tokio::process::Command::new(&bin);
    cmd.arg(format!("--remote-debugging-port={actual_port}"));
    if args.headless {
        cmd.arg("--headless");
    }
    if let Some(profile) = &profile_dir {
        cmd.arg("--profile").arg(profile);
    }
    if let Some(start) = page {
        cmd.arg(start_page_url(start)?);
    }
    let mut child = cmd.spawn()?;
    let ws_url = format!("ws://127.0.0.1:{actual_port}/session");
    let http_url = format!("http://127.0.0.1:{actual_port}");
    if json_mode {
        output::write_json_compact_stdout(&json!({
            "browser": name,
            "protocol": "webdriver-bidi",
            "port": actual_port,
            "http_endpoint": http_url,
            "ws_endpoint": ws_url,
        }))?;
    } else {
        println!("{name} remote debugging / WebDriver BiDi listening:");
        println!("  HTTP endpoint: {http_url}");
        println!("  BiDi WebSocket: {ws_url}");
        println!("  sbrs-mcp (Firefox): sbrs-mcp --server sb --browser firefox");
    }
    tokio::select! {
        signal = shutdown.recv() => {
            eprintln!("{signal} received; closing Firefox.");
            if let Err(error) = child.kill().await {
                eprintln!("warning: could not stop Firefox: {error}");
            }
        }
        status = child.wait() => {
            let _ = status;
        }
    }
    drop(ephemeral_profile);
    Ok(())
}

/// `sbrs devtools`: launches a browser with an open DevTools endpoint, prints
/// how other tools attach to it, and keeps it running until Ctrl-C (or
/// SIGTERM), which closes it and exits with 0, or until its window is closed.
pub(crate) async fn run_devtools(args: &Cli) -> Result<(), Box<dyn std::error::Error>> {
    let Commands::Devtools {
        port,
        browser_path,
        json,
    } = &args.command
    else {
        return Err("run_devtools runs only for sbrs devtools".into());
    };
    let selected = selected_browser(args)?;
    let (executable, use_chromium, name) = devtools_browser(selected, browser_path.as_deref())?;
    let page = args.start_page.clone().or_else(|| {
        seleniumbase_rs::config::env_vars::text(seleniumbase_rs::config::settings::START_PAGE_ENV)
    });
    if is_firefox_target(selected, browser_path.as_deref()) {
        return run_firefox_devtools(args, executable, &name, *port, *json, page.as_deref()).await;
    }
    // Listen before the browser starts, so a Ctrl-C during the start is heard.
    let mut shutdown = Shutdown::install()?;
    let choice = plugin_choice(args)?;
    choice.check()?;
    choice.log();
    let browser_opts = args
        .browser_flags
        .options()
        .map_err(|message| ArgumentError::new("devtools", message))?;
    let proxy_preset = browser_opts
        .iter()
        .rev()
        .find(|(name, _)| *name == "SB_PROXY_PRESET")
        .map(|(_, value)| value.parse::<seleniumbase_rs::ProxyPreset>())
        .transpose()?
        .or_else(|| {
            seleniumbase_rs::config::env_vars::text("SB_PROXY_PRESET")
                .and_then(|value| value.parse::<seleniumbase_rs::ProxyPreset>().ok())
        });
    let ca_cert = browser_opts
        .iter()
        .rev()
        .find(|(name, _)| *name == "SB_CA_CERT")
        .map(|(_, value)| PathBuf::from(value))
        .or_else(|| seleniumbase_rs::config::env_vars::text("SB_CA_CERT").map(PathBuf::from));
    let accept_insecure_certs = browser_opts
        .iter()
        .rev()
        .find(|(name, _)| *name == "SB_ACCEPT_INSECURE_CERTS")
        .map(|(_, value)| value == "true")
        .unwrap_or_else(|| {
            seleniumbase_rs::config::env_vars::text("SB_ACCEPT_INSECURE_CERTS").is_some_and(
                |value| {
                    matches!(
                        value.trim().to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "on"
                    )
                },
            )
        });
    let trusted_ca_spkis = seleniumbase_rs::config::env_vars::text("SB_TRUSTED_CA_SPKIS")
        .map_or_default(|raw| {
            raw.split(|ch: char| ch == ',' || ch.is_whitespace())
                .map(str::trim)
                .filter(|pin| !pin.is_empty())
                .map(str::to_owned)
                .collect()
        });
    let request = DevtoolsRequest {
        headless: if args.headless {
            Some(true)
        } else if args.headed {
            Some(false)
        } else {
            None
        },
        port: *port,
        user_data_dir: args.user_data_dir.as_deref().map(PathBuf::from),
        proxy: resolve_proxy(args.proxy.as_deref(), args.proxy_list.as_deref())?,
        proxy_preset,
        ca_cert,
        trusted_ca_spkis,
        accept_insecure_certs,
        executable,
        use_chromium,
        user_agent: args.user_agent.clone().or_else(|| args.agent.clone()),
        locale: args.locale.clone(),
        ad_block: args.ad_block,
        extension_dir: args.extension_dir.as_deref().map(PathBuf::from),
        url: page.as_deref().map(start_page_url).transpose()?,
        plugins: choice.into_selection(),
    };
    if args.uc || args.cdp {
        rich_helper::print_notice(
            "sbrs devtools always uses the Pure CDP engine, with no chromedriver; --uc and --cdp change nothing",
        );
    }
    ensure_port_is_free(request.port)?;
    let options = request.launch_options()?;
    let browser = seleniumbase_rs::sb_cdp::Browser::launch(options).await?;
    let endpoint = browser.devtools_endpoint();
    if *json {
        let mut answer = endpoint.to_json();
        answer["browser"] = json!(name);
        output::write_json_compact_stdout(&answer)?;
    } else {
        let mut out = std::io::stdout();
        write!(out, "{}", ready_message(&endpoint, &name))?;
        out.flush()?;
    }

    loop {
        tokio::select! {
            signal = shutdown.recv() => {
                eprintln!("{signal} received; closing the browser.");
                break;
            }
            () = tokio::time::sleep(Duration::from_millis(500)) => {
                if !browser.is_connected() {
                    eprintln!("The browser was closed; exiting.");
                    return Ok(());
                }
            }
        }
    }
    let closed = cleanup_within(timeout_from_env(), async {
        if let Err(error) = browser.close().await {
            eprintln!("warning: closing the browser failed: {error}");
        }
    })
    .await;
    if !closed {
        eprintln!("warning: the browser did not close in time; it is being ended.");
    }
    Ok(())
}

async fn run(args: Cli) -> Result<(), Box<dyn std::error::Error>> {
    if try_run_offline_command(&args).await? {
        return Ok(());
    }
    let selected = selected_browser(&args)?;
    let prepared = prepare_browser_run(&args)?;
    if let Commands::Test(test) = args.command {
        return run_test_cmd(args.config.as_deref(), test, &prepared).await;
    }
    let PreparedRun {
        config,
        settings: _,
        overrides: _,
        after,
        selection: _,
        start_page_set,
        forward_plugins: _,
        plugins_dir: _,
    } = prepared;

    match args.command {
        Commands::PatchChromedriver {
            path,
            inspect,
            restore,
            preset,
        } => run_patch_chromedriver_cmd(&path, inspect, restore, preset)?,
        Commands::PatchChrome {
            path,
            cache_dir,
            inspect,
            preset,
            with_companions,
        } => run_patch_chrome_cmd(&path, cache_dir, inspect, preset, with_companions)?,
        Commands::Version => println!("sbrs {VERSION}"),
        Commands::Encrypt { text } => {
            use secrecy::ExposeSecret as _;
            let passphrase = encryption_passphrase()?;
            let text = secrecy::SecretString::from(text_or_stdin(text)?);
            println!(
                "{}",
                encrypt_with_passphrase(text.expose_secret(), passphrase.expose_secret())?
            );
        }
        Commands::Decrypt { token } => {
            use secrecy::ExposeSecret as _;
            let passphrase = encryption_passphrase()?;
            let token = text_or_stdin(token.map(|value| value.expose().to_owned()))?;
            let plain = decrypt_with_passphrase(&token, passphrase.expose_secret())
                .map_err(wrong_passphrase)?;
            println!("{plain}");
        }
        Commands::Doctor(options) => {
            run_doctor(&options, selected.unwrap_or(Browser::Chrome)).await?
        }
        Commands::SolveCaptcha {
            expect_text,
            expect_cookie,
            wait,
        } => {
            let mut sb = BaseCase::new(config).await?;
            let outcome = solve_captcha_and_expect(
                &sb,
                expect_text.as_deref(),
                expect_cookie.as_ref().map(Secret::expose),
                wait,
            )
            .await;
            after.finish(&mut sb).await?;
            outcome?;
        }
        Commands::Install {
            driver,
            version,
            path,
            revision,
            download_dir,
            install_dir,
        } => {
            let dl_owned = download_dir.clone();
            let inst_owned = install_dir.clone();
            let (paths, _) = tokio::task::spawn_blocking(move || {
                drivers::DriverPaths::resolve(dl_owned.as_deref(), inst_owned.as_deref(), None)
            })
            .await
            .map_err(|e| {
                seleniumbase_rs::SeleniumBaseError::invalid_config(
                    "resolve driver paths task failed",
                )
                .with_source(e)
            })??;
            let request =
                args_install::request(driver, version, path && install_dir.is_none(), revision)?;
            let effective_name = sb_install::resolve_driver_for_browser(request.name, selected)?;
            let installed = sb_install::install_for_browser(&request, selected).await?;
            let meta_dir = installed
                .path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf();
            let meta = drivers::ops::DriverMeta {
                driver: effective_name.to_string(),
                version: installed
                    .version
                    .clone()
                    .unwrap_or_else(|| "unknown".to_owned()),
                channel: "stable".to_owned(),
                browser: selected.map(|b| b.as_str().to_owned()),
            };
            match tokio::task::spawn_blocking(move || {
                drivers::ops::write_driver_meta(&meta_dir, &meta)
            })
            .await
            {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    tracing::debug!(%error, "failed to write driver metadata");
                }
                Err(error) => {
                    tracing::debug!(%error, "driver metadata task failed");
                }
            }
            if download_dir.is_some() && installed.path.parent().is_some() {
                let ver = installed.version.as_deref().unwrap_or("latest");
                let dest_dir = paths.download_dir.join(format!("{effective_name}-{ver}"));
                tokio::fs::create_dir_all(&dest_dir).await?;
                if let Some(name) = installed.path.file_name() {
                    tokio::fs::copy(&installed.path, dest_dir.join(name)).await?;
                }
            }
            if path && install_dir.is_some() {
                tokio::fs::create_dir_all(&paths.install_dir).await?;
                if let Some(name) = installed.path.file_name() {
                    let dest = paths.install_dir.join(name);
                    let is_symlink = match tokio::fs::symlink_metadata(&dest).await {
                        Ok(meta) => crate::drivers::ops::metadata_is_symlink(&meta),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                        Err(error) => return Err(error.into()),
                    };
                    if !is_symlink {
                        tokio::fs::copy(&installed.path, &dest).await?;
                    }
                }
            }
            println!("{}", args_install::report(effective_name, &installed));
        }
        #[cfg(feature = "tui")]
        Commands::Commander { path, filter } => run_tui_or_exit("commander", || {
            sb_commander::run_commander(path.as_deref().map(Path::new), filter.as_deref())
                .map_err(Into::into)
        }),
        #[cfg(not(feature = "tui"))]
        Commands::Commander { .. } => no_terminal_ui(),
        Commands::Caseplans { starter: true, .. } => {
            let path =
                sb_caseplans::run_caseplans().map_err(|e| context("generate case plans", e))?;
            println!("Generated {}", path.display());
        }
        #[cfg(feature = "tui")]
        Commands::Caseplans { path, filter, .. } => {
            let target = PathBuf::from(path.as_deref().unwrap_or("."));
            run_tui_or_exit("the case plans generator", || {
                caseplans_tui::run(&target, filter.as_deref()).map_err(Into::into)
            });
        }
        #[cfg(not(feature = "tui"))]
        Commands::Caseplans { .. } => no_terminal_ui(),
        Commands::Bdd { new: true, .. } => {
            let path =
                sb_behave_gui::run_gui().map_err(|e| context("create the BDD feature file", e))?;
            println!("Created BDD feature file at {}", path.display());
        }
        #[cfg(feature = "tui")]
        Commands::Bdd { path, .. } => {
            let target = PathBuf::from(path.as_deref().unwrap_or(feature_files::DEFAULT_FOLDER));
            run_tui_or_exit("the BDD runner", || {
                behave_gui_tui::run(&target).map_err(Into::into)
            });
        }
        #[cfg(not(feature = "tui"))]
        Commands::Bdd { .. } => no_terminal_ui(),
        Commands::Mkrec {
            file,
            overwrite,
            gherkin,
        } => run_mkrec_cmd(config, file, overwrite, gherkin, args.esc_end).await?,
        Commands::RunScenario { file, dashboard } => {
            run_scenario_cmd(config, after, file, dashboard).await?
        }
        Commands::DownloadFile {
            url,
            output,
            timeout,
        } => run_download_file_cmd(config, after, url, output, timeout).await?,
        Commands::PrintPdf { url, output } => {
            run_print_pdf_cmd(config, after, &url, &output).await?
        }
        #[cfg(not(feature = "pdf"))]
        Commands::PdfText { .. } | Commands::AssertPdfText { .. } => no_pdf_support(),
        #[cfg(feature = "pdf")]
        Commands::PdfText { url, save_pdf } => {
            run_pdf_text_cmd(config, after, &url, save_pdf.as_deref(), None).await?
        }
        #[cfg(feature = "pdf")]
        Commands::AssertPdfText {
            url,
            text,
            save_pdf,
        } => run_pdf_text_cmd(config, after, &url, save_pdf.as_deref(), Some(&text)).await?,
        Commands::ChooseFile { selector, file } => {
            run_choose_file_cmd(config, after, start_page_set, &selector, &file).await?
        }
        Commands::Deferred { asserts, spec } => {
            run_deferred_cmd(config, after, asserts, spec).await?
        }
        Commands::Replay { file } => run_replay_cmd(config, after, file).await?,
        other => {
            let mut sb = BaseCase::new(config).await?;
            run_page_action(other, &mut sb).await?;
            after.finish(&mut sb).await?;
        }
    }

    Ok(())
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
