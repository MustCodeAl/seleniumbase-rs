//! Persistent named Pure CDP browser sessions (`sbrs session`).
//!
//! Each `sbrs session open` launches a detached Chromium instance (or attaches to
//! an existing DevTools port) and persists its endpoint metadata atomically in
//! `~/.cache/sbrs/sessions.json` (or `$SBRS_SESSION_DIR/sessions.json`). Subsequent
//! `snapshot`, `click`, `fill`, `eval`, `list`, and `close` calls reconnect over
//! Pure CDP without restarting the browser.

mod launch;
mod model;
mod ops;
pub(crate) mod registry;
mod snapshot;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use crate::Cli;
use crate::args::session::{SessionArgs, SessionCommand};
use crate::commands_meta::selected_browser;
use crate::devtools::resolve_proxy;

/// Dispatches `sbrs session <subcommand>`.
pub(crate) async fn run(args: &SessionArgs, cli: &Cli) -> Result<(), Box<dyn std::error::Error>> {
    let registry_path = registry::default_registry_path();
    match &args.command {
        SessionCommand::Open(open_args) => {
            let cfg = build_launch_config(cli, open_args.port)?;
            ops::open(open_args, &cfg, &registry_path).await
        }
        SessionCommand::List(list_args) => ops::list(list_args, &registry_path).await,
        SessionCommand::Snapshot(snap_args) => ops::snapshot_cmd(snap_args, &registry_path).await,
        SessionCommand::Click(click_args) => ops::click(click_args, &registry_path).await,
        SessionCommand::Fill(fill_args) => ops::fill(fill_args, &registry_path).await,
        SessionCommand::Eval(eval_args) => ops::eval(eval_args, &registry_path).await,
        SessionCommand::Close(close_args) => ops::close(close_args, &registry_path).await,
    }
}

fn build_launch_config(
    cli: &Cli,
    port: Option<u16>,
) -> Result<launch::SessionLaunchConfig, Box<dyn std::error::Error>> {
    let headless = if cli.headless {
        Some(true)
    } else if cli.headed {
        Some(false)
    } else {
        None
    };
    Ok(launch::SessionLaunchConfig {
        browser: selected_browser(cli)?,
        headless,
        port,
        user_data_dir: cli.user_data_dir.as_deref().map(PathBuf::from),
        proxy: resolve_proxy(cli.proxy.as_deref(), cli.proxy_list.as_deref())?,
        user_agent: cli.user_agent.clone().or_else(|| cli.agent.clone()),
        locale: cli.locale.clone(),
        ad_block: cli.ad_block,
        extension_dir: cli.extension_dir.as_deref().map(PathBuf::from),
    })
}
