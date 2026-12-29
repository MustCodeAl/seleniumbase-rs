//! Multi-browser `sbrs drivers` (alias `driver`) management.

pub(crate) mod aliases;
pub(crate) mod archive;
pub(crate) mod config;
pub(crate) mod container;
pub(crate) mod logs;
pub(crate) mod ops;

use std::io;
use std::path::PathBuf;

use seleniumbase_rs::resources::assets;
use seleniumbase_rs::{Browser, SeleniumBaseError};

use config::{DriversConfig, default_config_dir};

/// All 11 browsers `sbrs drivers` inspects when no `--browser` / `SB_BROWSER` filter is set.
pub(crate) const INSPECTED_BROWSERS: [Browser; 11] = [
    Browser::Chrome,
    Browser::Chromium,
    Browser::Edge,
    Browser::Firefox,
    Browser::Safari,
    Browser::Brave,
    Browser::Opera,
    Browser::Vivaldi,
    Browser::Comet,
    Browser::ChromeForTesting,
    Browser::ChromeHeadlessShell,
];

/// Effective directories for driver downloads, PATH installs, logs, config, and global cache.
#[derive(Clone, Debug)]
pub(crate) struct DriverPaths {
    pub(crate) download_dir: PathBuf,
    pub(crate) install_dir: PathBuf,
    pub(crate) log_dir: PathBuf,
    pub(crate) config_dir: PathBuf,
    pub(crate) global_cache_dir: Option<PathBuf>,
}

impl DriverPaths {
    pub(crate) fn resolve(
        cli_download_dir: Option<&str>,
        cli_install_dir: Option<&str>,
        cli_log_dir: Option<&str>,
    ) -> Result<(Self, DriversConfig), SeleniumBaseError> {
        let config_dir = default_config_dir();
        let cfg = DriversConfig::load(&config_dir.join("drivers.toml"))?;

        let download_dir = cli_download_dir
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("SB_DRIVERS_DIR")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
            })
            .or_else(|| cfg.download_dir.as_deref().map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from(assets::DRIVERS_DIR));

        let install_dir = cli_install_dir
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("SB_DRIVER_PATH_DIR")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
            })
            .or_else(|| cfg.install_dir.as_deref().map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/usr/local/bin"));

        let log_dir = cli_log_dir
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("SB_DRIVER_LOG_DIR")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
            })
            .or_else(|| cfg.log_dir.as_deref().map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("latest_logs").join("drivers"));

        let global_cache_dir = assets::global_drivers_cache_dir();

        Ok((
            Self {
                download_dir,
                install_dir,
                log_dir,
                config_dir,
                global_cache_dir,
            },
            cfg,
        ))
    }
}

fn subcommand_dirs(cmd: &crate::DriversCommand) -> (Option<&str>, Option<&str>, Option<&str>) {
    match cmd {
        crate::DriversCommand::List(a) => {
            (a.download_dir.as_deref(), a.install_dir.as_deref(), None)
        }
        crate::DriversCommand::Sync(a) => {
            (a.download_dir.as_deref(), a.install_dir.as_deref(), None)
        }
        crate::DriversCommand::Update(a) => {
            (a.download_dir.as_deref(), a.install_dir.as_deref(), None)
        }
        crate::DriversCommand::Uninstall(a) => {
            (a.download_dir.as_deref(), a.install_dir.as_deref(), None)
        }
        crate::DriversCommand::Clean(a) => {
            (a.download_dir.as_deref(), a.install_dir.as_deref(), None)
        }
        crate::DriversCommand::Path(a) => {
            (a.download_dir.as_deref(), a.install_dir.as_deref(), None)
        }
        crate::DriversCommand::Doctor(a) => {
            (a.download_dir.as_deref(), a.install_dir.as_deref(), None)
        }
        crate::DriversCommand::Launch(a) => (
            a.download_dir.as_deref(),
            a.install_dir.as_deref(),
            a.log_dir.as_deref(),
        ),
        crate::DriversCommand::Logs(a) => (None, None, a.log_dir.as_deref()),
        crate::DriversCommand::Backup(a) => (a.download_dir.as_deref(), None, None),
        crate::DriversCommand::Import(a) => (a.download_dir.as_deref(), None, None),
        _ => (None, None, None),
    }
}

fn run_blocking_driver_cmd(
    cmd: crate::DriversCommand,
    paths: DriverPaths,
    cfg: DriversConfig,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let stdout = io::stdout();
    let mut out = stdout.lock();
    match &cmd {
        crate::DriversCommand::Uninstall(opts) => ops::run_uninstall(opts, &paths, &mut out),
        crate::DriversCommand::Clean(opts) => ops::run_clean(opts, &paths, &mut out),
        crate::DriversCommand::Patch(opts) => ops::run_patch(opts, &mut out),
        crate::DriversCommand::Alias(alias_args) => {
            aliases::run_alias(&alias_args.command, &paths, &mut out)
        }
        crate::DriversCommand::Backup(opts) => archive::run_backup(opts, &paths, &mut out),
        crate::DriversCommand::Import(opts) => archive::run_import(opts, &paths, &mut out),
        crate::DriversCommand::Clone(opts) => ops::run_clone(opts, &paths, &mut out),
        crate::DriversCommand::Config(cfg_args) => {
            config::run_config(&cfg_args.command, &paths, &mut out)
        }
        crate::DriversCommand::Env(opts) => {
            let format = if opts.json {
                config::EnvOutputFormat::Json
            } else {
                config::EnvOutputFormat::Shell
            };
            config::run_env(&opts.shell, format, &paths, &cfg, &mut out)
        }
        crate::DriversCommand::Logs(logs_args) => {
            logs::run_logs(&logs_args.command, &paths, &mut out)
        }
        crate::DriversCommand::Container(opts) => container::run_container(opts, &paths, &mut out),
        crate::DriversCommand::List(_)
        | crate::DriversCommand::Sync(_)
        | crate::DriversCommand::Update(_)
        | crate::DriversCommand::Doctor(_)
        | crate::DriversCommand::Path(_)
        | crate::DriversCommand::Launch(_) => Ok(()),
    }
}

/// Dispatches `sbrs drivers ...` (alias `sbrs driver ...`).
pub(crate) async fn run_drivers(
    drivers: &crate::DriversArgs,
    args: &crate::Cli,
) -> Result<(), Box<dyn std::error::Error>> {
    let selected = crate::commands_meta::selected_browser(args)?;
    let targets: Vec<Browser> = match selected {
        Some(browser) => vec![browser],
        None => INSPECTED_BROWSERS.to_vec(),
    };
    let (dl, inst, log) = subcommand_dirs(&drivers.command);
    let dl_owned = dl.map(str::to_owned);
    let inst_owned = inst.map(str::to_owned);
    let log_owned = log.map(str::to_owned);
    let (paths, cfg) = tokio::task::spawn_blocking(move || {
        DriverPaths::resolve(
            dl_owned.as_deref(),
            inst_owned.as_deref(),
            log_owned.as_deref(),
        )
    })
    .await
    .map_err(|e| {
        SeleniumBaseError::invalid_config("resolve driver paths task failed").with_source(e)
    })??;

    match &drivers.command {
        crate::DriversCommand::List(opts) => {
            let mut out = io::stdout();
            ops::run_list(&targets, opts, &paths, &mut out).await
        }
        crate::DriversCommand::Sync(opts) => {
            let mut out = io::stdout();
            ops::run_sync(&targets, opts, &paths, &mut out).await
        }
        crate::DriversCommand::Update(opts) => {
            let mut out = io::stdout();
            ops::run_update(&targets, opts, &paths, &mut out).await
        }
        crate::DriversCommand::Doctor(opts) => {
            let mut out = io::stdout();
            let mode = if opts.fix {
                ops::DoctorMode::Fix
            } else {
                ops::DoctorMode::CheckOnly
            };
            ops::run_doctor(&targets, mode, &paths, &mut out).await
        }
        crate::DriversCommand::Path(opts) => {
            let mut out = io::stdout();
            ops::run_path(opts.name.as_deref(), selected, &paths, &mut out).await
        }
        crate::DriversCommand::Launch(opts) => {
            let mut out = io::stdout();
            ops::run_launch(opts, &paths, &mut out).await
        }
        other => {
            let cmd = other.clone();
            tokio::task::spawn_blocking(move || run_blocking_driver_cmd(cmd, paths, cfg))
                .await
                .map_err(|e| -> Box<dyn std::error::Error> {
                    Box::new(
                        SeleniumBaseError::invalid_config("driver command task failed")
                            .with_source(e),
                    )
                })?
                .map_err(|e| -> Box<dyn std::error::Error> { e })
        }
    }
}
