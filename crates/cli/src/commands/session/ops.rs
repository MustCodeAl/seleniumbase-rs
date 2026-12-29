//! Command handlers for the 7 `sbrs session` subcommands.

use std::collections::BTreeMap;
use std::path::Path;

use seleniumbase_rs::SeleniumBaseError;
use seleniumbase_rs::sb_cdp::{Browser as CdpBrowser, Page};
use serde_json::{Value, json};

use super::launch::{
    CloseOutcome, EndpointProbe, PROBE_TIMEOUT, SessionLaunchConfig, abort_launched_session,
    cleanup_managed_profile, close_browser_endpoint, detach_cdp_handle, open_or_attach,
    probe_endpoint,
};
use super::registry::{
    DEFAULT_SESSION_NAME, SessionEntry, SessionRegistry, entry_to_json, load_registry, now_rfc3339,
    save_registry, validate_session_name,
};
use super::snapshot;
use crate::args::session::{
    SessionClickArgs, SessionCloseArgs, SessionEvalArgs, SessionFillArgs, SessionListArgs,
    SessionOpenArgs, SessionSnapshotArgs,
};

/// Live status report for one registered session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionStatus {
    pub(crate) entry: SessionEntry,
    pub(crate) is_default: bool,
    pub(crate) alive: bool,
    pub(crate) browser: Option<String>,
    pub(crate) reason: Option<String>,
}

impl SessionStatus {
    fn to_json(&self) -> Value {
        json!({
            "name": self.entry.name,
            "default": self.is_default,
            "alive": self.alive,
            "ws_url": self.entry.ws_url,
            "http_url": self.entry.http_url(),
            "host": self.entry.host,
            "port": self.entry.port,
            "pid": self.entry.pid,
            "active_url": self.entry.active_url,
            "created_at": self.entry.created_at,
            "managed": self.entry.managed,
            "browser": self.browser,
            "reason": self.reason,
        })
    }
}

/// Runs `sbrs session open <url> [--name <name>] [--headless] [--port <port>] [--json]`.
pub(crate) async fn open(
    args: &SessionOpenArgs,
    cfg: &SessionLaunchConfig,
    registry_path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let name = args.name.as_deref().unwrap_or(DEFAULT_SESSION_NAME);
    validate_session_name(name)?;
    let target_url = crate::commands_meta::start_page_url(&args.url)?;

    let mut existing_registry = load_registry_async(registry_path).await?;
    let existing_live_url = match existing_registry.sessions.get(name) {
        Some(existing) => {
            match probe_endpoint(&existing.host, existing.port, PROBE_TIMEOUT).await {
                EndpointProbe::Live { .. } => Some(existing.http_url()),
                EndpointProbe::Dead { .. } => None,
            }
        }
        None => None,
    };
    if let Some(url) = existing_live_url {
        return Err(format!(
            "session '{name}' is already running at {url}; close it first with \
             `sbrs session close --name {name}` or choose another `--name`"
        )
        .into());
    }
    if let Some(stale) = existing_registry.remove(name) {
        cleanup_managed_profile(&stale).await;
        save_registry_async(registry_path, existing_registry).await?;
    }

    let launched = open_or_attach(name, registry_path, cfg).await?;
    let active_url =
        match navigate_opened_session(&launched.host, launched.port, &target_url, cfg).await {
            Ok(url) => url,
            Err(error) => {
                abort_launched_session(&launched).await;
                return Err(error);
            }
        };

    let entry = SessionEntry {
        name: name.to_owned(),
        ws_url: launched.ws_url,
        host: launched.host,
        port: launched.port,
        pid: launched.pid,
        active_url,
        created_at: now_rfc3339(),
        profile_dir: launched.profile_dir,
        managed: launched.managed,
        refs: BTreeMap::new(),
    };

    let mut registry = load_registry_async(registry_path).await?;
    registry.upsert(entry.clone())?;
    save_registry_async(registry_path, registry).await?;

    if args.json {
        crate::output::write_json_stdout(&entry_to_json(&entry))?;
    } else {
        let mode = if entry.managed { "Opened" } else { "Attached" };
        println!("{mode} session '{}' at {}", entry.name, entry.active_url);
        println!("  Endpoint: {} ({})", entry.http_url(), entry.ws_url);
        if let Some(pid) = entry.pid {
            println!("  PID:      {pid}");
        }
    }
    Ok(())
}

/// Runs `sbrs session list [--json] [--prune]`.
pub(crate) async fn list(
    args: &SessionListArgs,
    registry_path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut registry = load_registry_async(registry_path).await?;
    let (statuses, pruned) = evaluate_and_prune_list(&mut registry, args.prune).await?;
    let default_session = registry.default_session.clone();
    if !pruned.is_empty() {
        save_registry_async(registry_path, registry).await?;
    }
    if args.json {
        let payload = json!({
            "default_session": default_session,
            "sessions": statuses.iter().map(SessionStatus::to_json).collect::<Vec<_>>(),
            "pruned": pruned,
        });
        crate::output::write_json_stdout(&payload)?;
    } else {
        print!("{}", format_list_text(&statuses, &pruned));
    }
    Ok(())
}

/// Runs `sbrs session snapshot [--name <name>] [--find <text>] [--full] [--json]`.
pub(crate) async fn snapshot_cmd(
    args: &SessionSnapshotArgs,
    registry_path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut registry = load_registry_async(registry_path).await?;
    let entry = registry.resolve(args.name.as_deref())?.clone();

    let browser = CdpBrowser::connect(&entry.host, entry.port).await?;
    let page = select_active_page(&browser, &entry.active_url).await?;
    let captured =
        snapshot::capture_snapshot(&page, &entry.name, args.full, args.find.as_deref()).await;
    detach_cdp_handle(&browser).await;
    let captured = captured?;

    let refs = snapshot::ref_map(&captured.elements);
    registry.update_snapshot_state(&entry.name, captured.url.clone(), refs);
    save_registry_async(registry_path, registry).await?;

    if args.json {
        crate::output::write_json_stdout(&snapshot::to_json(&captured))?;
    } else {
        print!("{}", snapshot::format_text(&captured));
    }
    Ok(())
}

/// Runs `sbrs session click <selector> [--name <name>]`.
pub(crate) async fn click(
    args: &SessionClickArgs,
    registry_path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut registry = load_registry_async(registry_path).await?;
    let entry = registry.resolve(args.name.as_deref())?.clone();
    let selector = entry
        .resolve_selector(&args.selector)
        .map_err(SeleniumBaseError::invalid_config)?;

    let browser = CdpBrowser::connect(&entry.host, entry.port).await?;
    let page = select_active_page(&browser, &entry.active_url).await?;
    let click_result = page.locator(selector.as_str()).click().await;
    let updated_url = if click_result.is_ok() {
        page.url().await.ok()
    } else {
        None
    };
    detach_cdp_handle(&browser).await;
    click_result?;

    if let Some(url) = updated_url {
        registry.update_active_url(&entry.name, url.clone());
        save_registry_async(registry_path, registry).await?;
        println!(
            "Clicked {} in session '{}' (now at {url})",
            args.selector, entry.name
        );
    } else {
        println!("Clicked {} in session '{}'", args.selector, entry.name);
    }
    Ok(())
}

/// Runs `sbrs session fill <selector> <value> [--name <name>]`.
pub(crate) async fn fill(
    args: &SessionFillArgs,
    registry_path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let registry = load_registry_async(registry_path).await?;
    let entry = registry.resolve(args.name.as_deref())?.clone();
    let selector = entry
        .resolve_selector(&args.selector)
        .map_err(SeleniumBaseError::invalid_config)?;

    let browser = CdpBrowser::connect(&entry.host, entry.port).await?;
    let page = select_active_page(&browser, &entry.active_url).await?;
    let fill_result = page.locator(selector.as_str()).fill(&args.value).await;
    detach_cdp_handle(&browser).await;
    fill_result?;

    println!("Filled {} in session '{}'", args.selector, entry.name);
    Ok(())
}

/// Runs `sbrs session eval <expr> [--name <name>] [--json]`.
pub(crate) async fn eval(
    args: &SessionEvalArgs,
    registry_path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let registry = load_registry_async(registry_path).await?;
    let entry = registry.resolve(args.name.as_deref())?.clone();

    let browser = CdpBrowser::connect(&entry.host, entry.port).await?;
    let page = select_active_page(&browser, &entry.active_url).await?;
    let value = page.evaluate(&args.expr).await;
    detach_cdp_handle(&browser).await;
    let value = value?;

    if args.json {
        crate::output::write_json_stdout(&value)?;
    } else {
        write_eval_human(&value)?;
    }
    Ok(())
}

/// Runs `sbrs session close [--name <name>] [--all] [--detach]`.
pub(crate) async fn close(
    args: &SessionCloseArgs,
    registry_path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut registry = load_registry_async(registry_path).await?;
    let targets = if args.all {
        registry.clear()
    } else {
        let resolved_name = registry.resolve(args.name.as_deref())?.name.clone();
        registry
            .remove(&resolved_name)
            .into_iter()
            .collect::<Vec<_>>()
    };

    if targets.is_empty() {
        println!("No active browser sessions to close.");
        return Ok(());
    }

    let mut results = Vec::with_capacity(targets.len());
    for entry in &targets {
        let outcome = close_browser_endpoint(entry, args.detach).await;
        results.push((entry.name.clone(), outcome));
    }
    save_registry_async(registry_path, registry).await?;

    for (name, outcome) in results {
        match outcome {
            CloseOutcome::Closed => println!("Closed session '{name}'."),
            CloseOutcome::Detached => {
                println!("Detached session '{name}' (browser left running).");
            }
            CloseOutcome::AlreadyDead => {
                println!("Removed unreachable session '{name}'.");
            }
            CloseOutcome::CloseFailed => {
                println!(
                    "Removed session '{name}' from registry, but `Browser.close` did not succeed \
                     (browser may still be running; profile directory preserved)."
                );
            }
        }
    }
    Ok(())
}

/// Probes all sessions in `registry` and removes dead ones when `prune` is enabled.
pub(crate) async fn evaluate_and_prune_list(
    registry: &mut SessionRegistry,
    prune: bool,
) -> Result<(Vec<SessionStatus>, Vec<String>), SeleniumBaseError> {
    let entries: Vec<SessionEntry> = registry.sessions.values().cloned().collect();

    let mut statuses = Vec::with_capacity(entries.len());
    let mut pruned = Vec::new();
    for mut entry in entries {
        match probe_endpoint(&entry.host, entry.port, PROBE_TIMEOUT).await {
            EndpointProbe::Live {
                ws_url,
                browser,
                active_url,
            } => {
                entry.ws_url = ws_url;
                if let Some(url) = active_url {
                    entry.active_url = url;
                }
                statuses.push(SessionStatus {
                    entry,
                    is_default: false,
                    alive: true,
                    browser,
                    reason: None,
                });
            }
            EndpointProbe::Dead { reason } => {
                if prune {
                    pruned.push(entry.name.clone());
                    if let Some(removed) = registry.remove(&entry.name) {
                        cleanup_managed_profile(&removed).await;
                    }
                } else {
                    statuses.push(SessionStatus {
                        entry,
                        is_default: false,
                        alive: false,
                        browser: None,
                        reason: Some(reason),
                    });
                }
            }
        }
    }
    let active_default = registry.default_session.as_deref();
    for status in &mut statuses {
        status.is_default = active_default == Some(status.entry.name.as_str());
    }
    Ok((statuses, pruned))
}

/// Formats session list entries as a human-readable summary table.
#[must_use]
pub(crate) fn format_list_text(statuses: &[SessionStatus], pruned: &[String]) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    if statuses.is_empty() {
        let _ = writeln!(out, "No active browser sessions.");
    } else {
        for status in statuses {
            let marker = if status.is_default { "*" } else { " " };
            let state = if status.alive { "alive" } else { "dead" };
            let pid_text = status
                .entry
                .pid
                .map_or_else(|| "-".to_owned(), |pid| pid.to_string());
            let _ = write!(
                out,
                "{marker} {:<16} [{:<5}] port={:<5} pid={:<7} {}",
                status.entry.name, state, status.entry.port, pid_text, status.entry.active_url
            );
            if let Some(reason) = &status.reason {
                let _ = write!(out, " ({reason})");
            }
            let _ = writeln!(out);
        }
    }
    if !pruned.is_empty() {
        let _ = writeln!(out, "Pruned unreachable sessions: {}", pruned.join(", "));
    }
    out
}

async fn navigate_opened_session(
    host: &str,
    port: u16,
    target_url: &str,
    cfg: &SessionLaunchConfig,
) -> Result<String, Box<dyn std::error::Error>> {
    let browser = CdpBrowser::connect(host, port).await?;
    if let Some(ext) = &cfg.extension_dir {
        browser.install_extension(ext).await?;
    }
    let page = browser.default_page().await?;
    if cfg.ad_block {
        let urls = seleniumbase_rs::config::ad_block_list::AdBlockList::builtin()
            .bounded_url_patterns()?;
        page.execute("Network.enable", json!({})).await?;
        page.execute("Network.setBlockedURLs", json!({ "urls": urls }))
            .await?;
    }
    let nav_result = page.goto(target_url).await;
    let active_url = if nav_result.is_ok() {
        page.url().await.unwrap_or_else(|_| target_url.to_owned())
    } else {
        target_url.to_owned()
    };
    detach_cdp_handle(&browser).await;
    nav_result?;
    Ok(active_url)
}

async fn select_active_page(
    browser: &CdpBrowser,
    active_url: &str,
) -> Result<Page, SeleniumBaseError> {
    if !active_url.is_empty()
        && let Ok(pages) = browser.list_pages().await
        && let Some(info) = pages.iter().find(|info| info.url == active_url)
    {
        return browser.page(&info.id).await;
    }
    browser.default_page().await
}

fn write_eval_human(value: &Value) -> std::io::Result<()> {
    match value {
        Value::String(text) => {
            println!("{text}");
            Ok(())
        }
        Value::Null => {
            println!("null");
            Ok(())
        }
        Value::Bool(flag) => {
            println!("{flag}");
            Ok(())
        }
        Value::Number(num) => {
            println!("{num}");
            Ok(())
        }
        Value::Array(_) | Value::Object(_) => crate::output::write_json_stdout(value),
    }
}

async fn load_registry_async(path: &Path) -> Result<SessionRegistry, Box<dyn std::error::Error>> {
    let owned = path.to_path_buf();
    tokio::task::spawn_blocking(move || load_registry(&owned))
        .await
        .map_err(|error| {
            SeleniumBaseError::invalid_config("session registry read task failed")
                .with_source(error)
        })?
        .map_err(Into::into)
}

async fn save_registry_async(
    path: &Path,
    registry: SessionRegistry,
) -> Result<(), Box<dyn std::error::Error>> {
    let owned = path.to_path_buf();
    tokio::task::spawn_blocking(move || save_registry(&owned, &registry))
        .await
        .map_err(|error| {
            SeleniumBaseError::invalid_config("session registry write task failed")
                .with_source(error)
        })?
        .map_err(Into::into)
}
