//! `sbrs-mcp install`, `uninstall`, `clients`, `repair`, `upgrade` and `audit`: register this
//! server with 46 MCP clients via `mcp-dock-lib-rs`, remove the registration again, fix what is
//! broken in it (`repair`, in `repair.rs`), bring it up to date with the program (`upgrade`, in
//! `upgrade.rs`), and audit all client configurations (`audit`).
//!
//! One install registers two servers, which is what an assistant wants: the browser server as
//! `NAME` (default `seleniumbase`, `--server cdp|driver|sb`) and the development server as
//! `NAME-dev` (`--server dev`, no browser). `--only` registers just one of them.
//!
//! The registered command is the absolute path of the running binary, because a desktop app
//! does not have the user's shell `PATH`. Each client is changed the way that client allows:
//!
//! - Claude Code through `claude mcp add-json` and `claude mcp remove`, never by writing
//!   `~/.claude.json`, which the CLI owns.
//! - Codex through `codex mcp add` and `codex mcp remove` when the installed `codex` has them,
//!   else through the tables `[mcp_servers.NAME]` of `config.toml`, edited so that comments
//!   and other tables stay.
//! - The other clients through their JSON file: only the one key that holds the servers
//!   changes. A file with comments is not rewritten; the snippet to add by hand is printed.
//!
//! `install`, `repair` and `upgrade` all register [`registration_binary`], not the resolved path:
//! under Homebrew that is the link `PREFIX/bin/NAME`, because `brew upgrade` deletes the Cellar
//! folder that the resolved path points into.
//!

//! Before a file is changed it is copied to `FILE.bak-mcp-install`, and the new content replaces
//! it atomically with the old permissions. Every location derives from an [`Env`], which a
//! test sets to a temporary folder.

mod args;
mod entry;
mod repair;
mod upgrade;

#[cfg(test)]
mod tests;

use std::fs;
use std::io::{self, IsTerminal, Write};

use mcp_dock_lib_rs::{
    Client, ClientReport, DockAction, Env, InstallPlan, ReportMode, Scope, absolute,
    audit_all_clients, check_name, execute, exit_code, parse_clients, print_reports, registered,
    registration_binary, verify_install,
};
use seleniumbase_rs::SeleniumBaseError;
use seleniumbase_rs::cli::plugin_cmd::check_selection;
use seleniumbase_rs::config::plugins::PluginSelection;

pub use args::{
    AuditArgs, AuditRequest, ClientsArgs, ClientsRequest, InstallArgs, InstallRequest, RepairArgs,
    UninstallArgs, UninstallRequest, UpgradeArgs,
};

/// One of the commands of this module, as `mcp_cmd::Command` hands it over.
#[derive(Debug)]
pub enum Action {
    /// Register MCP server entries into matching client configurations.
    Install(InstallArgs),
    /// Remove registered MCP server entries from matching client configurations.
    Uninstall(UninstallArgs),
    /// Print supported MCP clients and their current configuration paths.
    Clients(ClientsArgs),
    /// Inspect and fix malformed or stale MCP server configurations.
    Repair(RepairArgs),
    /// Update recorded binary paths across existing MCP client configurations.
    Upgrade(UpgradeArgs),
    /// Audit MCP client configurations for broken binaries, syntax errors, secrets, and skew.
    Audit(AuditArgs),
}

use entry::{Only, PlanInput, names, plan};
use repair::repair;
use upgrade::upgrade;

/// Runs the subcommand and returns the exit status of the program.
pub fn run(action: Action) -> i32 {
    let env = match Env::detect() {
        Ok(env) => env,
        Err(message) => {
            eprintln!("sbrs-mcp: {message}");
            return 1;
        }
    };
    let stdout = io::stdout();
    let stderr = io::stderr();
    let (mut out, mut err) = (stdout.lock(), stderr.lock());
    match action {
        Action::Install(args) => {
            let exe = match registration_binary() {
                Ok(exe) => exe,
                Err(message) => {
                    let _ = writeln!(err, "sbrs-mcp: {message}");
                    return 1;
                }
            };
            let mut request = args.into_request(exe);
            if let Err(status) = ask_if_needed(
                &env,
                &request.clients,
                request.all,
                &mut request.choice,
                &mut err,
            ) {
                return status;
            }
            install(&env, &request, &mut out, &mut err)
        }
        Action::Uninstall(args) => {
            let mut request = args.into_request();
            if let Err(status) = ask_if_needed(
                &env,
                &request.clients,
                request.all,
                &mut request.choice,
                &mut err,
            ) {
                return status;
            }
            uninstall(&env, &request, &mut out, &mut err)
        }
        Action::Clients(args) => clients(&env, &args.into_request(), &mut out, &mut err),
        Action::Repair(args) => match registration_binary() {
            Ok(exe) => repair(&env, &args.into_request(exe), &mut out, &mut err),
            Err(message) => {
                let _ = writeln!(err, "sbrs-mcp: {message}");
                1
            }
        },
        Action::Upgrade(args) => match registration_binary() {
            Ok(exe) => upgrade(&env, &args.into_request(exe), &mut out, &mut err),
            Err(message) => {
                let _ = writeln!(err, "sbrs-mcp: {message}");
                1
            }
        },
        Action::Audit(args) => audit(&env, &args.into_request(), &mut out, &mut err),
    }
}

/// When no client was named and this is a terminal, list the installed clients and
/// read one line. Otherwise leave `choice` alone.
fn ask_if_needed(
    env: &Env,
    clients: &[String],
    all: bool,
    choice: &mut Option<String>,
    err: &mut dyn Write,
) -> Result<(), i32> {
    if all || !clients.is_empty() || !io::stdin().is_terminal() {
        return Ok(());
    }
    let detected = detected_list(env);
    write_installed(&detected, err);
    let _ = writeln!(err, "Which clients? numbers, names, or all:");
    let mut line = String::new();
    if io::stdin().read_line(&mut line).is_err() {
        let _ = writeln!(err, "sbrs-mcp: could not read the choice");
        return Err(2);
    }
    *choice = Some(line);
    Ok(())
}

fn detected_list(env: &Env) -> Vec<Client> {
    Client::ALL
        .into_iter()
        .filter(|client| client.detected(env))
        .collect()
}

fn write_installed(detected: &[Client], err: &mut dyn Write) {
    let _ = writeln!(err, "installed clients:");
    if detected.is_empty() {
        let _ = writeln!(err, "  (none)");
        return;
    }
    for (index, client) in detected.iter().enumerate() {
        let _ = writeln!(err, "  {}  {}", index + 1, client.id());
    }
}

/// `--all`, the names on the command line, or the line a person typed.
fn select_clients(
    requested: &[String],
    all: bool,
    choice: Option<&str>,
    env: &Env,
    err: &mut dyn Write,
) -> Result<Vec<Client>, i32> {
    if all && !requested.is_empty() {
        let _ = writeln!(err, "sbrs-mcp: --all takes no client names");
        return Err(2);
    }
    if all {
        return detected_or_skip(env, err);
    }
    if !requested.is_empty() {
        return parse_clients(requested, err);
    }
    match choice {
        None => {
            let _ = writeln!(
                err,
                "sbrs-mcp: name at least one client; the known clients are: {}",
                Client::known_ids()
            );
            Err(2)
        }
        Some(line) => parse_choice(line, &detected_list(env), err),
    }
}

fn detected_or_skip(env: &Env, err: &mut dyn Write) -> Result<Vec<Client>, i32> {
    let mut found = Vec::new();
    for client in Client::ALL {
        if client.detected(env) {
            found.push(client);
        } else {
            let _ = writeln!(err, "{}: not found, skipped", client.id());
        }
    }
    if found.is_empty() {
        let _ = writeln!(
            err,
            "sbrs-mcp: no installed client was found; the known clients are: {}",
            Client::known_ids()
        );
        return Err(2);
    }
    Ok(found)
}

fn parse_choice(line: &str, detected: &[Client], err: &mut dyn Write) -> Result<Vec<Client>, i32> {
    let line = line.trim();
    if line.is_empty() {
        let _ = writeln!(err, "sbrs-mcp: no client chosen");
        return Err(2);
    }
    if line.eq_ignore_ascii_case("all") {
        if detected.is_empty() {
            let _ = writeln!(err, "sbrs-mcp: no installed client was found");
            return Err(2);
        }
        return Ok(detected.to_vec());
    }
    let mut chosen = Vec::new();
    for word in line
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|word| !word.is_empty())
    {
        if let Ok(number) = word.parse::<usize>() {
            let Some(client) = number.checked_sub(1).and_then(|index| detected.get(index)) else {
                let _ = writeln!(err, "sbrs-mcp: {word} is not one of the installed clients");
                return Err(2);
            };
            if !chosen.contains(client) {
                chosen.push(*client);
            }
            continue;
        }
        match Client::from_id(word) {
            Some(client) if detected.contains(&client) => {
                if !chosen.contains(&client) {
                    chosen.push(client);
                }
            }
            Some(client) => {
                let _ = writeln!(err, "sbrs-mcp: {} is not installed", client.id());
                return Err(2);
            }
            None => {
                let _ = writeln!(
                    err,
                    "sbrs-mcp: unknown client `{word}`; the known clients are: {}",
                    Client::known_ids()
                );
                return Err(2);
            }
        }
    }
    if chosen.is_empty() {
        let _ = writeln!(err, "sbrs-mcp: no client chosen");
        return Err(2);
    }
    Ok(chosen)
}

/// Checks the plugin flags the way the server will at start, so that a mistake is reported
/// now and not by a client that cannot start the server.
fn check_plugins(plugins: &[String], options: &[String]) -> Result<(), SeleniumBaseError> {
    if plugins.is_empty() && options.is_empty() {
        return Ok(());
    }
    let mut selection = PluginSelection::from_list("");
    selection.apply_flags(plugins, options)?;
    check_selection(&selection)
}

/// Registers the servers with the requested clients; returns the exit status: 0 when every
/// entry is added, replaced or already the same, 2 when a client was refused or a different
/// entry was left alone, 1 when something failed.
pub fn install(
    env: &Env,
    request: &InstallRequest,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let clients = match select_clients(
        &request.clients,
        request.all,
        request.choice.as_deref(),
        env,
        err,
    ) {
        Ok(clients) => clients,
        Err(status) => return status,
    };
    if let Err(status) = check_name(&request.name, err) {
        return status;
    }
    if request.only == Only::Dev && (!request.plugins.is_empty() || !request.plugin_opts.is_empty())
    {
        let _ = writeln!(
            err,
            "sbrs-mcp: --plugin and --plugin-opt are for the browser server, which --only dev \
             leaves out"
        );
        return 2;
    }
    if let Err(error) = check_plugins(&request.plugins, &request.plugin_opts) {
        let _ = writeln!(err, "sbrs-mcp: {error}");
        return 2;
    }
    let output_dir = absolute(
        &request
            .output_dir
            .clone()
            .unwrap_or_else(|| env.data_dir.join("sbrs-mcp")),
        &env.cwd,
    );
    let (Some(exe), Some(output)) = (request.exe.to_str(), output_dir.to_str()) else {
        let _ = writeln!(
            err,
            "sbrs-mcp: the program path and the output folder must be valid UTF-8"
        );
        return 2;
    };
    if request.dry_run {
        let _ = writeln!(err, "dry run: nothing is written or run");
    } else if let Err(e) = fs::create_dir_all(&output_dir) {
        let _ = writeln!(
            err,
            "sbrs-mcp: cannot create the output folder {}: {e}",
            output_dir.display()
        );
        return 1;
    }
    let entries = plan(&PlanInput {
        exe,
        name: &request.name,
        browser: &request.browser,
        output_dir: output,
        plugins: &request.plugins,
        plugin_opts: &request.plugin_opts,
        only: request.only,
    });
    let job = InstallPlan {
        env,
        scope: request.scope,
        dry_run: request.dry_run,
    };
    let task = DockAction::Install {
        entries: &entries,
        force: request.force,
    };
    if request.all && !request.dry_run {
        show_preview(&job, &clients, &task, out);
    }
    let reports: Vec<ClientReport> = clients
        .iter()
        .map(|client| execute(&job, *client, &task))
        .collect();
    let mode = if request.dry_run {
        ReportMode::DryRun
    } else {
        ReportMode::Applied
    };
    print_reports(&reports, mode, out, err);
    if !request.dry_run {
        verify_installed_clients(env, &reports, request.scope, &entries, err);
    }
    exit_code(&reports)
}

/// Runs post-install verification for each client that succeeded, writing any failed check to `err`.
fn verify_installed_clients(
    env: &Env,
    reports: &[ClientReport],
    scope: Scope,
    entries: &[entry::Entry],
    err: &mut dyn Write,
) {
    for report in reports {
        if report.problem.is_none() && report.exit_code() == 0 {
            let verification = verify_install(env, report.client, scope, entries);
            if !verification.verified {
                for check in verification.checks.iter().filter(|check| !check.passed) {
                    let _ = writeln!(
                        err,
                        "warning: {}: verification check `{}`: {}",
                        report.client.id(),
                        check.check,
                        check.detail
                    );
                }
            }
        }
    }
}

/// Removes the entries `install` made; returns the exit status as [`install`] does.
pub fn uninstall(
    env: &Env,
    request: &UninstallRequest,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let clients = match select_clients(
        &request.clients,
        request.all,
        request.choice.as_deref(),
        env,
        err,
    ) {
        Ok(clients) => clients,
        Err(status) => return status,
    };
    if let Err(status) = check_name(&request.name, err) {
        return status;
    }
    if request.dry_run {
        let _ = writeln!(err, "dry run: nothing is written or run");
    }
    let names = names(&request.name, request.only);
    let job = InstallPlan {
        env,
        scope: request.scope,
        dry_run: request.dry_run,
    };
    let task = DockAction::Uninstall { names: &names };
    if request.all && !request.dry_run {
        show_preview(&job, &clients, &task, out);
    }
    let reports: Vec<ClientReport> = clients
        .iter()
        .map(|client| execute(&job, *client, &task))
        .collect();
    let mode = if request.dry_run {
        ReportMode::DryRun
    } else {
        ReportMode::Applied
    };
    print_reports(&reports, mode, out, err);
    exit_code(&reports)
}

/// The config file `task` will change, before anything is written.
fn config_path(job: &InstallPlan<'_>, client: Client) -> Option<std::path::PathBuf> {
    match job.scope {
        Scope::User => client.user_path(job.env),
        Scope::Project => client.project_path(job.env),
    }
}

/// Prints the planned changes, one line per entry: client, config file, add or remove.
/// Called before [`execute`] so the list is on the screen before any file changes.
fn show_preview(
    job: &InstallPlan<'_>,
    clients: &[Client],
    task: &DockAction<'_>,
    out: &mut dyn Write,
) {
    let (verb, entry_names): (&str, Vec<&str>) = match task {
        DockAction::Install { entries, .. } => (
            "add",
            entries.iter().map(|entry| entry.name.as_str()).collect(),
        ),
        DockAction::Uninstall { names } => ("remove", names.iter().map(String::as_str).collect()),
        DockAction::Repair { write, remove } => (
            "repair",
            write
                .iter()
                .map(|entry| entry.name.as_str())
                .chain(remove.iter().map(String::as_str))
                .collect(),
        ),
    };
    let _ = writeln!(out, "plan:");
    for client in clients {
        let Some(path) = config_path(job, *client) else {
            let _ = writeln!(out, "  {}  no config file", client.id());
            continue;
        };
        for name in &entry_names {
            let _ = writeln!(out, "  {}  {}  {verb} {name}", client.id(), path.display());
        }
    }
}

/// Lists the clients: where each keeps its config, whether the config and the client's program
/// are on this machine, and which of the two entries are registered.
pub fn clients(
    env: &Env,
    request: &ClientsRequest,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    if let Err(status) = check_name(&request.name, err) {
        return status;
    }
    let wanted = names(&request.name, Only::Both);
    for client in Client::ALL {
        // A closed pipe is the reader's choice.
        if let Err(error) = write_client(env, client, &wanted, out)
            && error.kind() != std::io::ErrorKind::BrokenPipe
        {
            tracing::warn!(%error, "failed to write client listing");
        }
    }
    0
}

fn found(exists: bool) -> &'static str {
    if exists { "found" } else { "not found" }
}

fn write_client(
    env: &Env,
    client: Client,
    wanted: &[String],
    out: &mut dyn Write,
) -> io::Result<()> {
    writeln!(out, "{}  {}", client.id(), client.title())?;
    match client.user_path(env) {
        Some(path) => writeln!(
            out,
            "  config      {} ({})",
            path.display(),
            found(path.exists())
        )?,
        None => writeln!(out, "  config      not supported on this system")?,
    }
    match client.project_path(env) {
        Some(path) => writeln!(
            out,
            "  project     {} ({})",
            path.display(),
            found(path.exists())
        )?,
        None => writeln!(out, "  project     none")?,
    }
    if let Some(program) = client.program() {
        match env.find_program(program) {
            Some(path) => writeln!(out, "  program     {program} (found: {})", path.display())?,
            None => writeln!(out, "  program     {program} (not found on PATH)")?,
        }
    }
    writeln!(out, "  writes      {}", client.how())?;
    let mut places = Vec::new();
    for (scope, word) in [(Scope::User, "user"), (Scope::Project, "project")] {
        let present = match registered(env, client, scope) {
            Ok(existing) => {
                let mut present: Vec<&str> = wanted
                    .iter()
                    .filter(|name| existing.contains_key(*name))
                    .map(String::as_str)
                    .collect();
                if present.is_empty() {
                    present.push("none");
                }
                present.join(", ")
            }
            Err(message) => format!("unreadable ({message})"),
        };
        let has_location = match scope {
            Scope::User => client.user_path(env).is_some(),
            Scope::Project => client.project_path(env).is_some(),
        };
        if has_location {
            places.push(format!("{word}: {present}"));
        }
    }
    writeln!(out, "  registered  {}", places.join("; "))?;
    writeln!(out, "  docs        {}", client.docs())
}

/// Audits MCP client configurations for broken binaries, malformed files, wrong root keys,
/// plaintext secrets, insecure URLs, and cross-client skew.
///
/// Returns `0` when no critical or high-severity errors are found, `1` when errors are found
/// (or JSON serialization fails), and `2` when an unknown client is requested.
pub fn audit(env: &Env, request: &AuditRequest, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let clients = if request.clients.is_empty() {
        Client::ALL.to_vec()
    } else {
        match parse_clients(&request.clients, err) {
            Ok(clients) => clients,
            Err(status) => return status,
        }
    };
    let report = audit_all_clients(env, &clients);
    let write_res = if request.json {
        match serde_json::to_string_pretty(&report) {
            Ok(text) => writeln!(out, "{text}"),
            Err(error) => {
                let _ = writeln!(err, "sbrs-mcp: failed to serialize audit report: {error}");
                return 1;
            }
        }
    } else {
        write!(out, "{}", report.format_human())
    };
    if let Err(error) = write_res
        && error.kind() != io::ErrorKind::BrokenPipe
    {
        tracing::warn!(%error, "failed to write audit report");
    }
    if report.is_healthy() { 0 } else { 1 }
}
