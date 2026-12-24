//! The command line of `sbrs-mcp install`, `uninstall`, `clients`, `repair`, `upgrade` and `audit`.

use std::path::PathBuf;

use mcp_dock_lib_rs::Scope;

use super::entry::Only;
use super::repair::RepairRequest;
use super::upgrade::UpgradeRequest;

/// What `install` was asked for.
#[derive(Clone, Debug)]
pub struct InstallRequest {
    /// The client names, as typed.
    pub clients: Vec<String>,
    /// The program to register: the running binary.
    pub exe: PathBuf,
    /// The name of the browser entry.
    pub name: String,
    /// The browser toolset: `cdp`, `driver` or `sb`.
    pub browser: String,
    /// The folder for `SB_MCP_OUTPUT_DIR`; a folder of the user's data folder when `None`.
    pub output_dir: Option<PathBuf>,
    /// `--plugin` values.
    pub plugins: Vec<String>,
    /// `--plugin-opt` values.
    pub plugin_opts: Vec<String>,
    /// User or project config.
    pub scope: Scope,
    /// Which entries.
    pub only: Only,
    /// Show and change nothing.
    pub dry_run: bool,
    /// Replace a different entry of the same name.
    pub force: bool,
    /// Install into every client that `Client::detected` finds.
    pub all: bool,
    /// The line a person typed when no client was named on a terminal.
    /// `None` when this is not a terminal, or when names or `--all` were given.
    pub choice: Option<String>,
}

/// What `uninstall` was asked for.
#[derive(Clone, Debug)]
pub struct UninstallRequest {
    /// The client names, as typed.
    pub clients: Vec<String>,
    /// The name of the browser entry.
    pub name: String,
    /// User or project config.
    pub scope: Scope,
    /// Which entries.
    pub only: Only,
    /// Show and change nothing.
    pub dry_run: bool,
    /// Remove the registration from every client that `Client::detected` finds.
    pub all: bool,
    /// The line a person typed when no client was named on a terminal.
    /// `None` when this is not a terminal, or when names or `--all` were given.
    pub choice: Option<String>,
}

/// What `clients` was asked for.
#[derive(Clone, Debug)]
pub struct ClientsRequest {
    /// The name of the browser entry, to look for it and for `NAME-dev`.
    pub name: String,
}

/// What `audit` was asked for.
#[derive(Clone, Debug)]
pub struct AuditRequest {
    /// The client names, as typed; every supported client when empty.
    pub clients: Vec<String>,
    /// Print the audit report as JSON instead of human-readable text.
    pub json: bool,
}

/// The browser toolsets `install` can register.
#[derive(Clone, Copy, Debug, usage::ValueEnum)]
pub enum BrowserServer {
    /// Chrome over the DevTools Protocol, no WebDriver (the lightest).
    Cdp,
    /// The `Driver()` toolset over WebDriver.
    Driver,
    /// The broader `SB()` toolset over WebDriver, plus the stealth tools.
    Sb,
}

impl BrowserServer {
    fn word(self) -> &'static str {
        match self {
            Self::Cdp => "cdp",
            Self::Driver => "driver",
            Self::Sb => "sb",
        }
    }
}

/// Where `install` and `uninstall` work.
#[derive(Clone, Copy, Debug, usage::ValueEnum)]
pub enum ScopeArg {
    /// The user's own config, for every project.
    User,
    /// The config file in the current folder.
    Project,
}

impl From<ScopeArg> for Scope {
    fn from(value: ScopeArg) -> Self {
        match value {
            ScopeArg::User => Self::User,
            ScopeArg::Project => Self::Project,
        }
    }
}

/// The entries `--only` can pick.
#[derive(Clone, Copy, Debug, usage::ValueEnum)]
pub enum OnlyArg {
    /// Just the browser server (NAME).
    Browser,
    /// Just the development server (NAME-dev).
    Dev,
}

fn only(arg: Option<OnlyArg>) -> Only {
    match arg {
        None => Only::Both,
        Some(OnlyArg::Browser) => Only::Browser,
        Some(OnlyArg::Dev) => Only::Dev,
    }
}

// The options of `install`. (Plain comments, not docs: a doc comment on this struct would be
// help text.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub struct InstallArgs {
    /// The clients to register with.
    #[usage(value_name = "CLIENT")]
    clients: Vec<String>,
    /// Which browser toolset to register: cdp, driver or sb.
    #[usage(long, value_enum, default = "cdp")]
    server: BrowserServer,
    /// The name of the browser entry; the development entry is NAME-dev.
    #[usage(long, value_name = "NAME", default = "seleniumbase")]
    name: String,
    /// The folder the tools write their files to (SB_MCP_OUTPUT_DIR; default: sbrs-mcp in your data folder).
    ///
    /// Registered as SB_MCP_OUTPUT_DIR and created now.
    #[usage(long, value_name = "DIR", value_hint = usage::ValueHint::AnyPath)]
    output_dir: Option<PathBuf>,
    /// Give every browser the server starts a built-in plugin (repeatable)
    ///
    /// Added to the browser server's arguments as --plugin NAME; the development server
    /// starts no browser and gets none. Checked now against the plugins this build has.
    #[usage(long, value_name = "NAME")]
    plugin: Vec<String>,
    /// Set one option of a plugin, NAME.KEY=VALUE with a TOML VALUE (repeatable)
    ///
    /// Added as --plugin-opt. Quote the whole option so the shell keeps the quotes of a
    /// string: --plugin-opt 'shield.level="strict"'.
    #[usage(long, value_name = "NAME.KEY=VALUE")]
    plugin_opt: Vec<String>,
    /// Register in your own config (user) or in the one in this folder (project).
    ///
    /// Project works for clients with project config support (claude, cursor, vscode,
    /// gemini, opencode, copilot, etc.). The other clients refuse it with exit status 2.
    #[usage(long, value_enum, default = "user")]
    scope: ScopeArg,
    /// Register just the browser server or just the development server.
    #[usage(long, value_enum)]
    only: Option<OnlyArg>,
    /// Show what would be written or run, and write and run nothing.
    #[usage(long)]
    print: bool,
    /// Replace an entry of the same name that starts something different.
    #[usage(long)]
    force: bool,
    /// Install into every client that is installed on this machine.
    ///
    /// A client counts as installed when its config file or its own config folder
    /// is there, or when its program is on PATH. Clients that are not installed
    /// are skipped, and that is said. What will change is printed before anything
    /// is written.
    #[usage(long)]
    all: bool,
}

impl InstallArgs {
    /// The request these arguments make, for the program at `exe`.
    pub fn into_request(self, exe: PathBuf) -> InstallRequest {
        InstallRequest {
            clients: self.clients,
            exe,
            name: self.name,
            browser: self.server.word().to_owned(),
            output_dir: self.output_dir,
            plugins: self.plugin,
            plugin_opts: self.plugin_opt,
            scope: self.scope.into(),
            only: only(self.only),
            dry_run: self.print,
            force: self.force,
            all: self.all,
            choice: None,
        }
    }
}

// The options of `uninstall`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub struct UninstallArgs {
    /// The clients to remove the registration from.
    #[usage(value_name = "CLIENT")]
    clients: Vec<String>,
    /// The name of the browser entry; the development entry is NAME-dev.
    #[usage(long, value_name = "NAME", default = "seleniumbase")]
    name: String,
    /// Remove from your own config (user) or from the one in this folder (project).
    #[usage(long, value_enum, default = "user")]
    scope: ScopeArg,
    /// Remove just the browser server or just the development server.
    #[usage(long, value_enum)]
    only: Option<OnlyArg>,
    /// Show what would be removed, and remove nothing.
    #[usage(long)]
    print: bool,
    /// Remove the registration from every client that is installed on this machine.
    ///
    /// The same detection as `install --all`: a config file, the client's own
    /// config folder, or its program on PATH. Clients that are not installed are
    /// skipped. What will change is printed before anything is removed.
    #[usage(long)]
    all: bool,
}

impl UninstallArgs {
    /// The request these arguments make.
    pub fn into_request(self) -> UninstallRequest {
        UninstallRequest {
            clients: self.clients,
            name: self.name,
            scope: self.scope.into(),
            only: only(self.only),
            dry_run: self.print,
            all: self.all,
            choice: None,
        }
    }
}

// The options of `repair`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub struct RepairArgs {
    /// Check only this client (repeatable); default: every client that has a config here.
    #[usage(long, value_name = "CLIENT")]
    client: Vec<String>,
    /// The name of the browser entry; the development entry is NAME-dev.
    #[usage(long, value_name = "NAME", default = "seleniumbase")]
    name: String,
    /// Report what is wrong and what would be fixed, and change nothing.
    #[usage(long)]
    dry_run: bool,
}

impl RepairArgs {
    /// The request these arguments make, for the program at `exe`.
    pub fn into_request(self, exe: PathBuf) -> RepairRequest {
        RepairRequest {
            clients: self.client,
            exe,
            name: self.name,
            dry_run: self.dry_run,
        }
    }
}

// The options of `upgrade`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub struct UpgradeArgs {
    /// Rewrite only this client (repeatable); default: every client that has a config here.
    #[usage(long, value_name = "CLIENT")]
    client: Vec<String>,
    /// The name of the browser entry; the development entry is NAME-dev.
    #[usage(long, value_name = "NAME", default = "seleniumbase")]
    name: String,
    /// Show what would be rewritten and which command would upgrade this program, and do nothing.
    #[usage(long)]
    dry_run: bool,
    /// Run the command that upgrades this program (brew or cargo), instead of printing it.
    ///
    /// Without it nothing is started: the command is printed for you to run.
    #[usage(long)]
    run: bool,
}

impl UpgradeArgs {
    /// The request these arguments make, for the program at `exe`.
    pub fn into_request(self, exe: PathBuf) -> UpgradeRequest {
        UpgradeRequest {
            clients: self.client,
            exe,
            name: self.name,
            dry_run: self.dry_run,
            run: self.run,
        }
    }
}

// The options of `clients`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub struct ClientsArgs {
    /// The name of the browser entry to look for; the development entry is NAME-dev.
    #[usage(long, value_name = "NAME", default = "seleniumbase")]
    name: String,
}

impl ClientsArgs {
    /// The request these arguments make.
    pub fn into_request(self) -> ClientsRequest {
        ClientsRequest { name: self.name }
    }
}

// The options of `audit`. (Plain comments, not docs.)
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub struct AuditArgs {
    /// Audit only this client (repeatable); default: every supported client.
    #[usage(long, value_name = "CLIENT")]
    client: Vec<String>,
    /// Print the audit report as JSON.
    #[usage(long)]
    json: bool,
}

impl AuditArgs {
    /// The request these arguments make.
    pub fn into_request(self) -> AuditRequest {
        AuditRequest {
            clients: self.client,
            json: self.json,
        }
    }
}
