//! SeleniumBase MCP server.
//!
//! Serves one of four toolsets to an MCP client over stdio:
//!
//! - `cdp`: Chrome over the DevTools Protocol, with no WebDriver.
//! - `driver`: the `Driver()` toolset over WebDriver.
//! - `sb`: the broader `SB()` toolset over WebDriver, plus this crate's
//!   stealth tools (the default).
//! - `dev`: development, library, command-line and diagnostics tools; it starts
//!   no browser, so it runs next to one of the others.
//!
//! ```bash
//! cargo run --bin sbrs-mcp --features mcp-server -- --server cdp
//! ```
//!
//! Files the tools write go to `./mcp_output`, or to the directory named by
//! the `SB_MCP_OUTPUT_DIR` environment variable.
//!
//! The operator, not the model, chooses the built-in plugins every browser the
//! server starts gets: `--plugin NAME` (repeatable) and
//! `--plugin-opt NAME.KEY=VALUE`, added to the `[plugins]` table of the settings
//! file and `SB_PLUGINS`. A mistake in them stops the server before it listens.
//!
//! The server stops when the client disconnects, or on SIGINT or SIGTERM. Either
//! way it closes the browser first, waiting at most `SB_SHUTDOWN_TIMEOUT_SECS`
//! seconds (30 by default) for it to go.
//!
//! Streamable HTTP, next to stdio: `--listen ADDR` (or `--transport http`) serves the same
//! toolset at `http://ADDR/mcp`, with a browser for each MCP session. The default address is
//! loopback, `127.0.0.1:8931`; the server prints one line to standard error,
//! `sbrs-mcp: listening on http://127.0.0.1:PORT/mcp (server NAME)`, once it listens. The
//! `Host` and `Origin` of every request are checked (DNS rebinding), and an address that is
//! not loopback needs a bearer token of yours, read from `SB_MCP_TOKEN` or `--token-file FILE`, never
//! from the command line. A loopback listener given none gets a random token, printed once and written to `mcp-token` in the output folder, unless `--no-token` says to serve without.
//!
//! ```bash
//! sbrs-mcp --server cdp --listen 127.0.0.1:0
//! SB_MCP_TOKEN=secret sbrs-mcp --server sb --listen 0.0.0.0:8931 --allow-host mcp.example.com
//! ```
//!

//! With no command the program serves. `sbrs-mcp install CLIENT...` registers it with MCP
//! clients (`uninstall` removes the registration, `clients` lists them); see
//! [`mcp_install`]. The client commands `tools`, `call`, `batch`, `resources`, `read`, `prompts`
//! and `prompt` call the tools of a server, this one or another, from the command line (see
//! [`mcp_client`]); `sbrs-mcp call --server dev find_api '{"query":"click"}'` needs no setup.

use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::str::FromStr;

use seleniumbase_rs::cli::plugin_cmd::PluginChoice;
use seleniumbase_rs::common::shutdown::Shutdown;
use seleniumbase_rs::config::env_vars;
use seleniumbase_rs::mcp::{self, DEFAULT_LISTEN, HttpOptions, HttpServer, Profile, TOKEN_VAR};
use seleniumbase_rs::{RuntimeConfig, SeleniumBaseError, init_tracing_from_runtime};

// The sources name the parser crate `usage`; the dependency is `usage-rs`, which is the name
// the derives of usage 7 write their code against (see its entry in `Cargo.toml`).
extern crate usage_rs as usage;

mod diagnostic;
#[cfg(feature = "mcp-client")]
mod mcp_client;

#[cfg(test)]
mod man;
mod mcp_cmd;
mod mcp_install;
mod self_upgrade;

// The derive of `Cli` names the type of the subcommand field by its last path segment.
use mcp_cmd::Command;

#[derive(Debug, usage::Cli)]
// usage prints `bin` in `--version`, in help and in the `Usage:` line of an error, so the
// program is named for what it is (`tests/mcp_version.rs`).
#[usage(
    bin = "sbrs-mcp",
    name = "sbrs-mcp",
    version,
    about = "SeleniumBaseRust MCP server (stdio or streamable HTTP)",
    unknown_flags = "error",
    args_override_self = false,
    // `sbrs-mcp --server cdp install cursor` would drop the flag without a word.
    args_conflicts_with_subcommands
)]
struct Cli {
    /// Which toolset to serve: cdp, driver, sb (the default) or dev (development tools, no browser) (SB_MCP_SERVER)
    #[usage(long)]
    server: Option<Profile>,
    /// Give every browser the server starts a built-in plugin (SB_PLUGINS; repeatable)
    ///
    /// The operator chooses; no tool argument adds a plugin. Adds to the plugins the
    /// [plugins] table of the settings file (sbase_config.toml in the folder the server runs
    /// in) and SB_PLUGINS turn on. Precedence, highest first: the command line, then
    /// SB_PLUGINS (which replaces the names the file enables), then the settings file.
    /// `sbrs plugin list` shows the plugins this build has.
    #[expect(
        rustdoc::broken_intra_doc_links,
        reason = "`[plugins]` is a TOML table in help text, not a rustdoc link"
    )]
    #[usage(long, value_name = "NAME")]
    plugin: Vec<String>,
    /// Set one option of a plugin, NAME.KEY=VALUE with a TOML VALUE (repeatable)
    ///
    /// Quote the whole option so the shell keeps the quotes of a string:
    /// --plugin-opt 'shield.level="strict"'. An option given here replaces the same option
    /// from SB_PLUGINS or the settings file and keeps the plugin's other options. The plugin
    /// must be turned on by --plugin, SB_PLUGINS or the file.
    #[usage(long, value_name = "NAME.KEY=VALUE")]
    plugin_opt: Vec<String>,
    /// How to serve: stdio (the default) or http (streamable HTTP) (SB_MCP_TRANSPORT)
    ///
    /// With http, each MCP session gets a browser of its own and the server prints one line
    /// to standard error, `sbrs-mcp: listening on http://ADDR/PATH (server NAME)`. `--listen`
    /// alone implies http.
    #[usage(long, value_name = "stdio|http")]
    transport: Option<Transport>,
    /// Serve over HTTP on this IP address and port (default 127.0.0.1:8931; implies --transport http; SB_MCP_LISTEN)
    ///
    /// Port 0 picks a free port. Any address that is not loopback needs a token (SB_MCP_TOKEN or
    /// --token-file), and the server then logs a warning: it speaks plain HTTP, so put TLS in
    /// front of it.
    #[usage(long, value_name = "ADDR")]
    listen: Option<String>,
    /// The URL path of the HTTP endpoint (default /mcp; SB_MCP_PATH)
    #[usage(long, value_name = "PATH")]
    path: Option<String>,
    /// Read the bearer token for HTTP clients from this file (SB_MCP_TOKEN_FILE; default: SB_MCP_TOKEN)
    ///
    /// There is no flag that takes the token itself: a command line can be read by every user
    /// of the machine. The file wins over SB_MCP_TOKEN. Keep it readable by you only.
    #[usage(long, value_name = "FILE")]
    token_file: Option<String>,
    /// Serve HTTP without a bearer token, on a loopback address only (SB_MCP_NO_TOKEN)
    ///
    /// Without it, a loopback listener given no token gets a random one, printed once on
    /// standard error and written to mcp-token in the output folder (SB_MCP_OUTPUT_DIR),
    /// readable by you only. Addresses other machines can reach always need a token of yours.
    #[usage(long, bool_value)]
    no_token: bool,
    /// Let a browser page from this origin use the HTTP endpoint (SB_MCP_ALLOW_ORIGIN; repeatable)
    ///
    /// ORIGIN is scheme://host[:port]. Pages from localhost and requests that carry no Origin
    /// header (every client that is not a browser) are always let in.
    #[expect(
        rustdoc::broken_intra_doc_links,
        reason = "bracketed port text documents optional port input in CLI help"
    )]
    #[usage(long, value_name = "ORIGIN")]
    allow_origin: Vec<String>,
    /// Accept this name in the Host header of HTTP requests, besides localhost (SB_MCP_ALLOW_HOST; repeatable)
    ///
    /// HOST is a name or an IP address, optionally followed by :PORT. Needed when the server is
    /// reached by a name or from another machine.
    #[usage(long, value_name = "HOST")]
    allow_host: Vec<String>,
    /// The most MCP sessions, and so browsers, the HTTP server holds at once (default 4; SB_MCP_MAX_SESSIONS)
    #[usage(long, value_name = "N")]
    max_sessions: Option<usize>,

    #[usage(subcommand)]
    command: Option<Command>,
}

/// The plugins the operator chose: the `[plugins]` table of the settings file (only that
/// table is read) and `SB_PLUGINS`, with `--plugin` and `--plugin-opt` on top, checked now so
/// that a mistake stops the server before it listens, not at the first `start_browser`.
fn plugin_choice(cli: &Cli) -> Result<PluginChoice, SeleniumBaseError> {
    let choice = PluginChoice::load(None::<&Path>, &cli.plugin, &cli.plugin_opt)?;
    choice.check()?;
    Ok(choice)
}

/// The start of the code of every error report (`sbrs_mcp::invalid_config`).
const PROGRAM: &str = "sbrs_mcp";

/// Prints the report of `error` and ends the process with the status of its category.
fn exit_with(error: &SeleniumBaseError) -> ! {
    diagnostic::print(PROGRAM, error);
    std::process::exit(i32::from(error.exit_code()))
}

/// How the server talks to its client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Transport {
    /// Newline-delimited JSON-RPC on standard input and output.
    Stdio,
    /// MCP's streamable HTTP transport.
    Http,
}

impl FromStr for Transport {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "stdio" => Ok(Self::Stdio),
            "http" => Ok(Self::Http),
            _ => Err(format!(
                "unknown transport {name:?}; expected one of: stdio, http"
            )),
        }
    }
}

/// The HTTP options the command line asks for, or `None` to serve over stdio.
///
/// Checked now, so that a mistake stops the server before it listens and exits with
/// status 2 like every other mistake in what the operator typed.
fn http_options(cli: &Cli, environment: &Environment) -> Result<Option<Http>, SeleniumBaseError> {
    // A flag wins over its variable.
    let transport = cli.transport.or(environment.transport);
    let http = match transport {
        Some(Transport::Http) => true,
        Some(Transport::Stdio) => false,
        None => cli.listen.is_some() || environment.listen.is_some(),
    };
    if !http {
        // Only the flags of the command line count here: a variable set for the HTTP
        // transport must not stop the stdio one.
        let flags_of_http = cli.listen.is_some()
            || cli.path.is_some()
            || cli.token_file.is_some()
            || !cli.allow_origin.is_empty()
            || !cli.allow_host.is_empty()
            || cli.max_sessions.is_some()
            || cli.no_token;
        if flags_of_http {
            return Err(SeleniumBaseError::invalid_config(
                "--listen, --path, --token-file, --no-token, --allow-origin, --allow-host and --max-sessions \
                 are for the HTTP transport; add --transport http",
            ));
        }
        return Ok(None);
    }
    let mut options = HttpOptions::default();
    if let Some(listen) = &cli.listen {
        options.listen = parse_listen(listen)?;
    } else if let Some(listen) = environment.listen {
        options.listen = listen;
    }
    if let Some(path) = cli.path.as_ref().or(environment.path.as_ref()) {
        options.path.clone_from(path);
    }
    options.allow_origins = if cli.allow_origin.is_empty() {
        environment.allow_origin.clone()
    } else {
        cli.allow_origin.clone()
    };
    options.allow_hosts = if cli.allow_host.is_empty() {
        environment.allow_host.clone()
    } else {
        cli.allow_host.clone()
    };
    if let Some(max) = cli.max_sessions.or(environment.max_sessions) {
        options.max_sessions = max;
    }
    let token_file = cli
        .token_file
        .as_deref()
        .map(|file| (file, "--token-file"))
        .or_else(|| {
            environment
                .token_file
                .as_deref()
                .map(|file| (file, "SB_MCP_TOKEN_FILE"))
        });
    options.token = http_token(token_file)?;
    // A loopback listener given no token gets one made here; an address other
    // machines can reach needs the operator's own, and `validate` says so.
    let mut generated = None;
    if options.token.is_none() {
        if cli.no_token || environment.no_token {
            options.allow_no_token = true;
        } else if options.listen.ip().to_canonical().is_loopback() {
            let token = mcp::generate_token()?;
            options.token = Some(token.clone());
            generated = Some(token);
        }
    }
    options.validate()?;
    Ok(Some(Http { options, generated }))
}

/// `IP:PORT`, or an IP address alone for the default port.
fn parse_listen(text: &str) -> Result<SocketAddr, SeleniumBaseError> {
    socket_address(text).ok_or_else(|| {
        SeleniumBaseError::invalid_config(format!("--listen {text:?} is not {ADDRESS_HINT}"))
    })
}

/// The HTTP options the operator asked for, and the token this run made for a
/// loopback listener that was given none.
struct Http {
    options: HttpOptions,
    generated: Option<secrecy::SecretString>,
}

/// Prints a made token once and writes it to `mcp-token` in the output folder,
/// readable by the operator only. Standard error is the source of truth; the
/// file is for scripts.
fn announce_token(token: &str, output_dir: &std::path::Path) {
    let file = output_dir.join("mcp-token");
    match write_private(&file, token) {
        Ok(()) => eprintln!(
            "sbrs-mcp: HTTP bearer token: {token} (also in {}, readable by you only; send it as \
             `Authorization: Bearer`; --no-token serves a loopback listener without one)",
            file.display()
        ),
        Err(error) => eprintln!(
            "sbrs-mcp: HTTP bearer token: {token} (could not write {}: {error}; send it as \
             `Authorization: Bearer`)",
            file.display()
        ),
    }
}

/// Writes `text` and a newline to `file`, creating its folder, with mode 0600
/// where modes exist.
fn write_private(file: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    let mut handle = open.open(file)?;
    handle.write_all(text.as_bytes())?;
    handle.write_all(b"\n")
}

/// What `--listen` and `SB_MCP_LISTEN` take.
const ADDRESS_HINT: &str = "an IP address with a port, such as 127.0.0.1:8931 or [::1]:8931";

/// `IP:PORT`, or an IP address alone for the default port.
fn socket_address(text: &str) -> Option<SocketAddr> {
    if let Ok(addr) = text.parse::<SocketAddr>() {
        return Some(addr);
    }
    text.parse::<IpAddr>()
        .ok()
        .map(|ip| SocketAddr::new(ip, DEFAULT_LISTEN.port()))
}

/// The `SB_MCP_*` variables. Each stands for the flag of `sbrs-mcp` that it names, and the
/// command line wins over it.
#[derive(Debug, Default)]
struct Environment {
    server: Option<Profile>,
    transport: Option<Transport>,
    listen: Option<SocketAddr>,
    path: Option<String>,
    token_file: Option<String>,
    no_token: bool,
    allow_origin: Vec<String>,
    allow_host: Vec<String>,
    max_sessions: Option<usize>,
}

impl Environment {
    /// Reads the variables.
    ///
    /// # Errors
    ///
    /// A variable that cannot be used is an error that names it and its flag, so that the
    /// program ends with status 2 before it listens, like a mistake on the command line.
    fn read() -> Result<Self, SeleniumBaseError> {
        let listen = env_vars::text("SB_MCP_LISTEN")
            .map(|text| {
                socket_address(&text).ok_or_else(|| {
                    env_vars::refusal("SB_MCP_LISTEN", &text, &format!("not {ADDRESS_HINT}"))
                })
            })
            .transpose()?;
        Ok(Self {
            server: env_vars::parse("SB_MCP_SERVER")?,
            transport: env_vars::parse("SB_MCP_TRANSPORT")?,
            listen,
            path: env_vars::text("SB_MCP_PATH"),
            token_file: env_vars::text("SB_MCP_TOKEN_FILE"),
            no_token: env_vars::parse::<bool>("SB_MCP_NO_TOKEN")?.unwrap_or(false),
            allow_origin: env_vars::list("SB_MCP_ALLOW_ORIGIN"),
            allow_host: env_vars::list("SB_MCP_ALLOW_HOST"),
            max_sessions: env_vars::parse("SB_MCP_MAX_SESSIONS")?,
        })
    }
}

/// The bearer token: the first line of `--token-file`, else `SB_MCP_TOKEN`, else none.
fn http_token(
    file: Option<(&str, &str)>,
) -> Result<Option<secrecy::SecretString>, SeleniumBaseError> {
    use secrecy::{ExposeSecret as _, SecretString};
    // `how` is what named the file: the flag or its variable.
    if let Some((file, how)) = file {
        let text = SecretString::from(std::fs::read_to_string(file).map_err(|error| {
            SeleniumBaseError::invalid_config(format!("cannot read {how} {file}: {error:#}"))
                .with_source(error)
        })?);
        warn_if_shared(file);
        let token = text.expose_secret().trim();
        if token.is_empty() {
            return Err(SeleniumBaseError::invalid_config(format!(
                "{how} {file} is empty"
            )));
        }
        return Ok(Some(SecretString::from(token)));
    }
    match std::env::var(TOKEN_VAR).map(SecretString::from) {
        Ok(value) if !value.expose_secret().trim().is_empty() => {
            Ok(Some(SecretString::from(value.expose_secret().trim())))
        }
        Ok(_) | Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(SeleniumBaseError::invalid_config(format!(
            "{TOKEN_VAR} is not valid UTF-8"
        ))),
    }
}

/// Tells the operator when other users of the machine can read the token file.
#[cfg(unix)]
fn warn_if_shared(file: &str) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(metadata) = std::fs::metadata(file)
        && metadata.permissions().mode() & 0o077 != 0
    {
        eprintln!("sbrs-mcp: warning: {file} can be read by other users; run chmod 600 on it");
    }
}

#[cfg(not(unix))]
fn warn_if_shared(_file: &str) {}

async fn serve_cli_http(
    profile: Profile,
    settings: mcp::Settings,
    options: HttpOptions,
) -> Result<(), SeleniumBaseError> {
    options.validate()?;
    let mut signals = Shutdown::install()?;
    let server = HttpServer::bind(profile, settings, options).await?;
    if let Some(warning) = server.warning() {
        tracing::warn!("{warning}");
    }
    eprintln!(
        "sbrs-mcp: listening on {} (server {})",
        server.url(),
        server.name()
    );
    server
        .serve(async move {
            let signal = signals.recv().await;
            tracing::info!(%signal, "received a signal");
        })
        .await
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    diagnostic::install_panic_hook();
    let mut cli = Cli::parse();
    if let Some(command) = cli.command.take() {
        std::process::exit(mcp_cmd::run(command));
    }
    let choice = plugin_choice(&cli).unwrap_or_else(|error| {
        // The same report and exit status as `sbrs`: 2 for what the operator typed.
        diagnostic::print(PROGRAM, &error);
        std::process::exit(i32::from(error.exit_code()))
    });
    let environment = Environment::read().unwrap_or_else(|error| exit_with(&error));
    let server = cli.server.or(environment.server).unwrap_or(Profile::Sb);
    let http = http_options(&cli, &environment).unwrap_or_else(|error| exit_with(&error));
    let serving_http = http.is_some();
    let settings = mcp::Settings::from_env()
        .into_builder()
        .plugin_selection(choice.selection().clone())
        .build();
    if let Some(token) = http.as_ref().and_then(|http| http.generated.as_ref()) {
        use secrecy::ExposeSecret as _;
        announce_token(token.expose_secret(), settings.output_dir());
    }
    let runtime = tokio::runtime::Runtime::new()?;
    let outcome = runtime.block_on(async {
        // One bad SB_* variable must not drop the good ones, SB_LOG_LEVEL
        // among them; the bad ones are reported once logging works.
        let (config, problems) = RuntimeConfig::from_env_lenient();
        init_tracing_from_runtime(&config);
        for problem in &problems {
            tracing::warn!(%problem, "ignored an invalid SB_* variable, its default is used");
        }
        choice.log();
        match http {
            Some(http) => serve_cli_http(server, settings, http.options).await,
            None => mcp::serve_with(server, settings).await,
        }
    });
    // Standard input is read on a blocking thread that only a closed pipe can
    // end. Dropping the runtime would wait for it, so a server stopped by a
    // signal would hang until its client went away; abandon the thread.
    runtime.shutdown_background();
    if serving_http {
        // A port in use or a listener that failed is reported like any other error of the
        // command line, with the status of its category.
        if let Err(error) = &outcome {
            exit_with(error);
        }
    }
    // The same report as the errors above; the status stays 1, the one a `main` that returns an
    // error gives.
    if let Err(error) = &outcome {
        diagnostic::print(PROGRAM, error);
        std::process::exit(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use seleniumbase_rs::config::env_vars::{EXTRA_VARIABLES, flag_variable};

    use super::*;

    /// A flag of the usage spec of `sbrs-mcp`: the command path, its long spellings and its help.
    fn spec_flags() -> Vec<(String, Vec<String>, String)> {
        fn walk(
            path: &str,
            command: &usage_lib::SpecCommand,
            out: &mut Vec<(String, Vec<String>, String)>,
        ) {
            for flag in &command.flags {
                out.push((
                    path.to_owned(),
                    flag.long.clone(),
                    flag.help.clone().unwrap_or_default(),
                ));
            }
            for sub in command.subcommands.values() {
                walk(&format!("{path} {}", sub.name), sub, out);
            }
        }
        let spec: usage_lib::Spec = Cli::to_kdl().parse().expect("the usage spec parses");
        let mut out = Vec::new();
        walk(&spec.bin, &spec.cmd, &mut out);
        out
    }

    /// `man/man1/sbrs-mcp.1` is the usage spec of this program rendered as a man page
    /// (`man.rs`). `SB_UPDATE_COMPLETIONS=1` writes it again, as it does the files of `sbrs`.
    /// The page describes the default build, which has the client commands.
    #[cfg(feature = "mcp-client")]
    #[test]
    fn the_committed_man_page_matches_the_cli() {
        let spec: usage_lib::Spec = Cli::to_kdl().parse().expect("the usage spec parses");
        man::assert_current("man/man1/sbrs-mcp.1", &man::render(&spec));
    }

    /// The flag of a variable says so in its help, and every flag that the registry lists for
    /// `sbrs-mcp` exists.
    #[test]
    fn the_server_flags_with_a_variable_name_it_in_their_help() {
        let flags = spec_flags();
        let mut named = 0;
        for (path, longs, help) in &flags {
            for variable in longs.iter().filter_map(|long| flag_variable(path, long)) {
                assert!(
                    help.contains(variable),
                    "`{path} --{}` is set by {variable}, but its help does not say so: {help}",
                    longs.join("/--")
                );
                named += 1;
            }
        }
        assert!(named >= 9, "only {named} flags have a variable");
        for extra in EXTRA_VARIABLES {
            for spelled in extra
                .flags
                .iter()
                .filter(|spelled| spelled.starts_with("sbrs-mcp "))
            {
                let (path, long) = spelled.rsplit_once(' ').expect("a command and a flag");
                let long = long.trim_start_matches('-');
                assert!(
                    flags
                        .iter()
                        .any(|(known, longs, _)| known == path && longs.iter().any(|l| l == long)),
                    "{spelled} ({}) is no flag of the server",
                    extra.name
                );
            }
        }
    }

    /// Every flag of the server that decides how it serves has a variable.
    #[test]
    fn every_serving_flag_has_a_variable() {
        for (path, longs, _) in spec_flags()
            .iter()
            .filter(|(path, _, _)| path == "sbrs-mcp")
        {
            if longs
                .iter()
                .any(|l| l == "help" || l == "version" || l == "plugin-opt")
            {
                continue;
            }
            assert!(
                longs.iter().any(|long| flag_variable(path, long).is_some()),
                "--{} has no variable",
                longs.join("/--")
            );
        }
    }

    #[test]
    fn a_token_file_is_trimmed_and_kept_secret() {
        use secrecy::ExposeSecret as _;
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("token");
        std::fs::write(&file, "  abc-token\n").expect("write token");
        let path = file.to_str().expect("utf-8 path");
        let result = http_token(Some((path, "--token-file"))).expect("read token");
        assert_eq!(result.as_ref().expect("token").expose_secret(), "abc-token");
        let shown = format!("{result:?}");
        assert!(!shown.contains("abc-token"), "{shown}");
    }

    fn base_cli() -> Cli {
        Cli {
            server: None,
            plugin: Vec::new(),
            plugin_opt: Vec::new(),
            transport: None,
            listen: None,
            path: None,
            token_file: None,
            no_token: false,
            allow_origin: Vec::new(),
            allow_host: Vec::new(),
            max_sessions: None,
            command: None,
        }
    }

    #[test]
    fn http_options_rejects_http_flags_on_stdio_and_implies_http_for_listen() {
        let mut cli = base_cli();
        cli.listen = Some("127.0.0.1:0".to_owned());
        let http = http_options(&cli, &Environment::default())
            .expect("listen implies http")
            .expect("http config");
        assert_eq!(http.options.listen.port(), 0);
        assert!(http.generated.is_some());

        let mut stdio_cli = base_cli();
        stdio_cli.transport = Some(Transport::Stdio);
        stdio_cli.no_token = true;
        assert!(http_options(&stdio_cli, &Environment::default()).is_err());

        let mut implicit_stdio = base_cli();
        implicit_stdio.max_sessions = Some(2);
        assert!(http_options(&implicit_stdio, &Environment::default()).is_err());
    }

    #[test]
    fn http_options_prefers_cli_over_environment_and_parses_ipv6() {
        let mut cli = base_cli();
        cli.listen = Some("[::1]:9000".to_owned());
        cli.path = Some("/cli".to_owned());
        cli.max_sessions = Some(3);
        let env = Environment {
            transport: Some(Transport::Http),
            listen: Some("127.0.0.1:8080".parse().expect("addr")),
            path: Some("/env".to_owned()),
            max_sessions: Some(9),
            no_token: true,
            ..Environment::default()
        };
        let http = http_options(&cli, &env)
            .expect("cli wins")
            .expect("http config");
        assert_eq!(http.options.listen, "[::1]:9000".parse().expect("v6"));
        assert_eq!(http.options.path, "/cli");
        assert_eq!(http.options.max_sessions, 3);
        assert!(http.options.allow_no_token);
        assert!(parse_listen("not-an-ip:abc").is_err());
    }
}
