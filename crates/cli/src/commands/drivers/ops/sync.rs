//! `sbrs drivers list`, `sync`, and `update` subcommand handlers.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::PathBuf;

use seleniumbase_rs::cli::scripts::sb_install;
use seleniumbase_rs::resources::assets;
use seleniumbase_rs::{Browser, SeleniumBaseError};
use serde_json::{Value, json};

use super::super::DriverPaths;
use super::discovery::{BrowserDriverRow, driver_requires_matching_major, inspect_browsers};
use super::manage::purge_existing_for_force;
use super::relocate::{PathInstallMode, is_same_dir, relocate_if_needed};
use super::{DriverMeta, driver_name_from_stem, normalize_driver_stem, read_driver_meta};
use crate::args_install;

pub(crate) async fn run_list(
    targets: &[Browser],
    options: &crate::DriversListArgs,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let rows = inspect_browsers(targets, paths).await;
    let dl_dir = paths.download_dir.clone();
    let downloaded_with_meta = tokio::task::spawn_blocking(move || {
        let downloaded = sb_install::list_downloaded_drivers(&dl_dir)?;
        let entries: Vec<(sb_install::DownloadedDriver, Option<DriverMeta>)> = downloaded
            .into_iter()
            .map(|item| {
                let meta = item
                    .entry_path
                    .parent()
                    .and_then(read_driver_meta)
                    .or_else(|| read_driver_meta(&item.entry_path));
                (item, meta)
            })
            .collect();
        Ok::<_, SeleniumBaseError>(entries)
    })
    .await
    .map_err(|e| SeleniumBaseError::invalid_config("list drivers task failed").with_source(e))??;
    let filtered: Vec<&BrowserDriverRow> = rows
        .iter()
        .filter(|row| !options.installed_only || row.browser_path.is_some())
        .collect();

    if options.json {
        let browsers_json: Vec<Value> = filtered
            .iter()
            .map(|row| {
                json!({
                    "browser": row.browser.as_str(),
                    "installed": row.browser_path.is_some(),
                    "browser_path": row.browser_path.as_ref().map(|p| p.display().to_string()),
                    "browser_major": row.browser_major,
                    "driver": row.driver_stem,
                    "driver_path": row.driver_path.as_ref().map(|p| p.display().to_string()),
                    "driver_major": row.driver_major,
                    "channel": row.channel,
                    "status": row.status,
                })
            })
            .collect();
        let downloaded_json: Vec<Value> = downloaded_with_meta
            .iter()
            .map(|(item, meta)| {
                json!({
                    "driver": item.name.to_string(),
                    "version": item.version,
                    "channel": meta.as_ref().map(|m| m.channel.as_str()),
                    "executable": item.executable.display().to_string(),
                    "entry_path": item.entry_path.display().to_string(),
                })
            })
            .collect();
        writeln!(
            out,
            "{}",
            serde_json::to_string_pretty(&json!({
                "download_dir": paths.download_dir.display().to_string(),
                "install_dir": paths.install_dir.display().to_string(),
                "browsers": browsers_json,
                "downloaded_drivers": downloaded_json,
            }))?
        )?;
        return Ok(());
    }

    writeln!(out, "Browsers and active drivers")?;
    writeln!(
        out,
        "{:<10} {:<7} {:<14} {:<14} {:<8} {:<8} PATH",
        "BROWSER", "MAJOR", "STATUS", "DRIVER", "DRV_MAJ", "CHANNEL"
    )?;
    for row in &filtered {
        let major = row
            .browser_major
            .map_or_else(|| "-".to_owned(), |m| m.to_string());
        let drv_major = row
            .driver_major
            .map_or_else(|| "-".to_owned(), |m| m.to_string());
        let ch = row.channel.as_deref().unwrap_or("-");
        let path = row
            .browser_path
            .as_ref()
            .map_or_else(|| "-".to_owned(), |p| p.display().to_string());
        writeln!(
            out,
            "{:<10} {:<7} {:<14} {:<14} {:<8} {:<8} {}",
            row.browser.as_str(),
            major,
            row.status,
            row.driver_stem,
            drv_major,
            ch,
            path
        )?;
    }

    writeln!(out)?;
    writeln!(
        out,
        "Downloaded drivers ({}/)",
        paths.download_dir.display()
    )?;
    if downloaded_with_meta.is_empty() {
        writeln!(out, "  (none)")?;
    } else {
        writeln!(out, "{:<14} {:<18} PATH", "DRIVER", "VERSION")?;
        for (item, _) in &downloaded_with_meta {
            let version = item.version.as_deref().unwrap_or("(unversioned)");
            writeln!(
                out,
                "{:<14} {:<18} {}",
                item.name,
                version,
                item.executable.display()
            )?;
        }
    }
    Ok(())
}

pub(crate) async fn run_sync(
    targets: &[Browser],
    options: &crate::DriversSyncArgs,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let rows = inspect_browsers(targets, paths).await;
    let channel = options.channel.as_deref().unwrap_or("stable");
    let mut synced_keys: BTreeSet<(String, Option<u32>)> = BTreeSet::new();
    let mut any_detected = false;

    for row in &rows {
        if row.browser_path.is_none() {
            continue;
        }
        any_detected = true;
        let Some(driver_name) = sb_install::DriverName::for_browser(row.browser) else {
            writeln!(
                out,
                "{}: uses OS-bundled {} (skip)",
                row.browser.as_str(),
                row.driver_stem
            )?;
            continue;
        };
        if row.ready {
            let path_text = row
                .driver_path
                .as_ref()
                .map_or_else(String::new, |p| format!(" ({})", p.display()));
            writeln!(
                out,
                "{}: {} already ready{path_text}",
                row.browser.as_str(),
                driver_name
            )?;
            continue;
        }
        let target_major = if driver_requires_matching_major(row.browser) {
            row.browser_major
        } else {
            None
        };
        let key = (driver_name.to_string(), target_major);
        if !synced_keys.insert(key) {
            continue;
        }
        let mut request = sb_install::InstallRequest::new(driver_name);
        if let Some(major) = target_major {
            request = request.version(major.to_string());
        } else if options.channel.is_some() {
            request = request.version(channel.to_owned());
        }
        if options.dry_run {
            let version_label = request.version.as_deref().unwrap_or("latest");
            writeln!(
                out,
                "Would install {} ({version_label}, channel={channel}) for {} into {}",
                driver_name,
                row.browser.as_str(),
                paths.download_dir.display()
            )?;
        } else {
            let installed = sb_install::install_for_browser(&request, Some(row.browser)).await?;
            let installed_owned = installed.clone();
            let stem_owned = row.driver_stem.to_owned();
            let channel_owned = channel.to_owned();
            let browser_val = Some(row.browser);
            let paths_owned = paths.clone();
            let path_install = if options.path {
                PathInstallMode::CopyToPath
            } else {
                PathInstallMode::DownloadOnly
            };
            let final_path = tokio::task::spawn_blocking(move || {
                relocate_if_needed(
                    &installed_owned,
                    &stem_owned,
                    &channel_owned,
                    browser_val,
                    &paths_owned,
                    path_install,
                )
            })
            .await
            .map_err(|e| {
                SeleniumBaseError::invalid_config("relocate driver task failed").with_source(e)
            })??;
            let mut reported = installed;
            reported.path = final_path;
            writeln!(
                out,
                "Synced {}: {}",
                row.browser.as_str(),
                args_install::report(driver_name, &reported)
            )?;
        }
    }
    if !any_detected {
        writeln!(out, "No matching browsers detected on this machine.")?;
    }
    Ok(())
}

pub(crate) async fn run_update(
    targets: &[Browser],
    options: &crate::DriversUpdateArgs,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let channel = options.channel.as_deref().unwrap_or("stable");
    let driver_names: Vec<&'static str> = if let Some(name) = &options.name {
        vec![normalize_driver_stem(name)?]
    } else {
        let mut set = Vec::new();
        for b in targets {
            let stem = assets::driver_stem_for(*b);
            if driver_name_from_stem(stem).is_some() && !set.contains(&stem) {
                set.push(stem);
            }
        }
        set
    };
    for stem in driver_names {
        let Some(driver_name) = driver_name_from_stem(stem) else {
            continue;
        };
        let requested_ver = options
            .version
            .clone()
            .unwrap_or_else(|| channel.to_owned());
        if options.dry_run {
            writeln!(
                out,
                "Would update {stem} to {requested_ver} (channel={channel}, force={}) in {}",
                options.force,
                paths.download_dir.display()
            )?;
            continue;
        }
        if options.force {
            let default_dir = PathBuf::from(assets::DRIVERS_DIR);
            let download_dir = paths.download_dir.clone();
            let stem_owned = stem.to_owned();
            let version_owned = options.version.clone();
            let channel_owned = channel.to_owned();
            tokio::task::spawn_blocking(move || {
                let custom_dir =
                    (!is_same_dir(&download_dir, &default_dir)).then_some(download_dir);
                purge_existing_for_force(
                    &default_dir,
                    custom_dir.as_deref(),
                    &stem_owned,
                    version_owned.as_deref(),
                    &channel_owned,
                )
            })
            .await
            .map_err(|e| {
                SeleniumBaseError::invalid_config("force purge task failed").with_source(e)
            })??;
        }
        let mut request = sb_install::InstallRequest::new(driver_name);
        request = request.version(requested_ver);
        let installed = sb_install::install_for_browser(&request, None).await?;
        let stem_owned = stem.to_owned();
        let channel_owned = channel.to_owned();
        let paths_owned = paths.clone();
        let path_install = if options.path {
            PathInstallMode::CopyToPath
        } else {
            PathInstallMode::DownloadOnly
        };
        let final_path = tokio::task::spawn_blocking(move || {
            relocate_if_needed(
                &installed,
                &stem_owned,
                &channel_owned,
                None,
                &paths_owned,
                path_install,
            )
        })
        .await
        .map_err(|e| {
            SeleniumBaseError::invalid_config("relocate driver task failed").with_source(e)
        })??;
        writeln!(out, "Updated {stem} at {}", final_path.display())?;
    }
    Ok(())
}
