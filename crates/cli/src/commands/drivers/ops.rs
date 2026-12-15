//! Core driver operations: `list`, `sync`, `update`, `uninstall`, `clean`, `path`,
//! `doctor`, `patch`, `launch`, and `clone`.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use seleniumbase_rs::browser::driver_version::binary_major_for;
use seleniumbase_rs::cli::prompt;
use seleniumbase_rs::cli::scripts::sb_install;
use seleniumbase_rs::resources::assets;
use seleniumbase_rs::{
    Browser, ChromeBinaryPatcher, ChromedriverPatcher, PatchPreset, ResultExt as _,
    SeleniumBaseError,
};
use serde_json::{Value, json};

use super::DriverPaths;
use super::aliases::AliasStore;
use super::logs::log_file_for;
use crate::args_install;

/// Channel/version metadata persisted as `.sbrs-driver-meta.json` inside driver folders.
#[derive(Clone, Debug)]
pub(crate) struct DriverMeta {
    pub(crate) driver: String,
    pub(crate) version: String,
    pub(crate) channel: String,
    pub(crate) browser: Option<String>,
}

pub(crate) fn write_driver_meta(
    entry_dir: &Path,
    meta: &DriverMeta,
) -> Result<(), SeleniumBaseError> {
    let path = entry_dir.join(".sbrs-driver-meta.json");
    let mut obj = serde_json::Map::new();
    obj.insert("driver".to_owned(), json!(meta.driver));
    obj.insert("version".to_owned(), json!(meta.version));
    obj.insert("channel".to_owned(), json!(meta.channel));
    if let Some(browser) = &meta.browser {
        obj.insert("browser".to_owned(), json!(browser));
    }
    let data = serde_json::to_vec_pretty(&Value::Object(obj)).sb_context("serialize meta")?;
    fs::write(&path, data).sb_context(format!("write {}", path.display()))
}

pub(crate) fn read_driver_meta(entry_dir: &Path) -> Option<DriverMeta> {
    let path = entry_dir.join(".sbrs-driver-meta.json");
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::debug!(path = %path.display(), %error, "failed to read driver metadata");
            return None;
        }
    };
    let val: Value = match serde_json::from_slice(&bytes) {
        Ok(val) => val,
        Err(error) => {
            tracing::debug!(path = %path.display(), %error, "failed to parse driver metadata");
            return None;
        }
    };
    Some(DriverMeta {
        driver: val.get("driver")?.as_str()?.to_owned(),
        version: val.get("version")?.as_str()?.to_owned(),
        channel: val.get("channel")?.as_str()?.to_owned(),
        browser: val
            .get("browser")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

/// Normalizes a driver name alias (`firefoxdriver`, `uc`, `edge`, etc.) to its canonical stem.
pub(crate) fn normalize_driver_stem(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "chrome" | "chromedriver" => Ok("chromedriver"),
        "uc" | "uc_driver" | "uc-driver" => Ok("uc_driver"),
        "edge" | "edgedriver" | "msedgedriver" => Ok("msedgedriver"),
        "firefox" | "gecko" | "geckodriver" | "firefoxdriver" => Ok("geckodriver"),
        other => Err(format!(
            "unknown driver `{other}`; expected chromedriver, uc_driver, msedgedriver (edgedriver), or geckodriver"
        )),
    }
}

fn driver_name_from_stem(stem: &str) -> Option<sb_install::DriverName> {
    match stem {
        "chromedriver" => Some(sb_install::DriverName::Chromedriver),
        "uc_driver" => Some(sb_install::DriverName::UcDriver),
        "msedgedriver" => Some(sb_install::DriverName::Msedgedriver),
        "geckodriver" => Some(sb_install::DriverName::Geckodriver),
        _ => None,
    }
}

#[cfg(unix)]
fn copy_unix_permissions(src: &Path, dst: &Path) {
    match fs::metadata(src) {
        Ok(meta) => {
            if let Err(error) = fs::set_permissions(dst, meta.permissions()) {
                tracing::debug!(path = %dst.display(), %error, "failed to copy file permissions");
            }
        }
        Err(error) => {
            tracing::debug!(path = %src.display(), %error, "failed to read source file permissions");
        }
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), SeleniumBaseError> {
    fs::create_dir_all(dst).sb_context(format!("mkdir {}", dst.display()))?;
    let entries = fs::read_dir(src).sb_context(format!("readdir {}", src.display()))?;
    for entry in entries.flatten() {
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            fs::copy(&from, &to).sb_context(format!("copy {}", from.display()))?;
            #[cfg(unix)]
            copy_unix_permissions(&from, &to);
        }
    }
    Ok(())
}

fn relocate_if_needed(
    installed: &sb_install::Installed,
    driver_stem: &str,
    channel: &str,
    browser: Option<Browser>,
    paths: &DriverPaths,
    copy_to_path: bool,
) -> Result<PathBuf, SeleniumBaseError> {
    let default_root = Path::new(assets::DRIVERS_DIR);
    let target_bin = if paths.download_dir != default_root {
        let ver = installed.version.as_deref().unwrap_or("latest");
        let dest_dir = paths.download_dir.join(format!("{driver_stem}-{ver}"));
        if let Some(src_dir) = installed.path.parent() {
            copy_dir_recursive(src_dir, &dest_dir)?;
        }
        let bin_name = installed
            .path
            .file_name()
            .unwrap_or_else(|| std::ffi::OsStr::new(driver_stem));
        dest_dir.join(bin_name)
    } else {
        installed.path.clone()
    };

    if let Some(entry_dir) = target_bin.parent()
        && let Err(error) = write_driver_meta(
            entry_dir,
            &DriverMeta {
                driver: driver_stem.to_owned(),
                version: installed
                    .version
                    .clone()
                    .unwrap_or_else(|| "unknown".to_owned()),
                channel: channel.to_owned(),
                browser: browser.map(|b| b.as_str().to_owned()),
            },
        )
    {
        tracing::debug!(dir = %entry_dir.display(), %error, "failed to write driver metadata");
    }

    if copy_to_path {
        fs::create_dir_all(&paths.install_dir)
            .sb_context(format!("cannot create {}", paths.install_dir.display()))?;
        let bin_name = target_bin
            .file_name()
            .unwrap_or_else(|| std::ffi::OsStr::new(driver_stem));
        let dest = paths.install_dir.join(bin_name);
        if fs::symlink_metadata(&dest).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(SeleniumBaseError::invalid_config(format!(
                "refusing to overwrite symlink `{}`",
                dest.display()
            )));
        }
        fs::copy(&target_bin, &dest)
            .sb_context(format!("cannot copy driver to {}", dest.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mut perms = fs::metadata(&dest)
                .sb_context(format!("cannot stat {}", dest.display()))?
                .permissions();
            perms.set_mode(0o755);
            if let Err(error) = fs::set_permissions(&dest, perms) {
                tracing::debug!(path = %dest.display(), %error, "failed to set driver permissions");
            }
        }
    }
    Ok(target_bin)
}

/// Status snapshot for one browser inspected by `sbrs drivers`.
pub(crate) struct BrowserDriverRow {
    pub(crate) browser: Browser,
    pub(crate) browser_path: Option<PathBuf>,
    pub(crate) browser_major: Option<u32>,
    pub(crate) driver_stem: &'static str,
    pub(crate) driver_path: Option<PathBuf>,
    pub(crate) driver_major: Option<u32>,
    pub(crate) channel: Option<String>,
    pub(crate) status: &'static str,
    pub(crate) ready: bool,
}

fn driver_requires_matching_major(browser: Browser) -> bool {
    !matches!(
        browser,
        Browser::Firefox | Browser::Safari | Browser::InternetExplorer | Browser::Remote
    )
}

fn active_driver_for_paths(browser: Browser, paths: &DriverPaths) -> Option<PathBuf> {
    let stem = assets::driver_stem_for(browser);
    let suffix = std::env::consts::EXE_SUFFIX;
    let bin = format!("{stem}{suffix}");
    let in_install = paths.install_dir.join(&bin);
    if in_install.is_file() {
        return Some(in_install);
    }
    if let Ok(downloaded) = sb_install::list_downloaded_drivers(&paths.download_dir)
        && let Some(found) = downloaded.into_iter().find(|d| d.name.to_string() == stem)
    {
        return Some(found.executable);
    }
    assets::lookup_driver_for(browser)
        .found()
        .map(Path::to_path_buf)
}

pub(crate) async fn inspect_browsers(
    targets: &[Browser],
    paths: &DriverPaths,
) -> Vec<BrowserDriverRow> {
    let chrome_bin_env =
        seleniumbase_rs::config::env_vars::text("SB_CHROME_BIN").map(std::ffi::OsString::from);
    let targets_owned = targets.to_vec();
    let paths_owned = paths.clone();
    let probed = match tokio::task::spawn_blocking(move || {
        let cache_path = prompt::VersionCache::default_path();
        let mut cache =
            cache_path.map_or_else(prompt::VersionCache::disabled, prompt::VersionCache::open);
        let now = std::time::SystemTime::now();
        let mut discovered = Vec::with_capacity(targets_owned.len());
        for browser in targets_owned {
            let driver_stem = assets::driver_stem_for(browser);
            let location = prompt::locate_browser_for(browser, None, chrome_bin_env.as_deref());
            let browser_path = match &location {
                prompt::BrowserLocation::Found(path) => Some(path.clone()),
                prompt::BrowserLocation::Given { path, .. } if path.is_file() => Some(path.clone()),
                _ => None,
            };
            let driver_path = active_driver_for_paths(browser, &paths_owned);
            let channel = driver_path
                .as_ref()
                .and_then(|p| p.parent())
                .and_then(read_driver_meta)
                .map(|m| m.channel);
            discovered.push((browser, driver_stem, browser_path, driver_path, channel));
        }
        if let Err(error) = cache.save(now) {
            tracing::debug!(%error, "failed to save driver version cache");
        }
        discovered
    })
    .await
    {
        Ok(discovered) => discovered,
        Err(error) => {
            tracing::debug!(%error, "browser inspection task failed");
            return Vec::new();
        }
    };

    let mut rows = Vec::with_capacity(probed.len());
    for (browser, driver_stem, browser_path, driver_path, channel) in probed {
        let (browser_major, driver_major) = tokio::join!(
            async {
                match &browser_path {
                    Some(path) => binary_major_for(path, browser).await,
                    None => None,
                }
            },
            async {
                match &driver_path {
                    Some(path) => binary_major_for(path, browser).await,
                    None => None,
                }
            }
        );

        let (status, ready) = match (&browser_path, &driver_path, browser_major, driver_major) {
            (None, _, _, _) => ("not installed", false),
            (Some(_), None, _, _) => ("no driver", false),
            (Some(_), Some(_), Some(bm), Some(dm)) => {
                if !driver_requires_matching_major(browser) || bm == dm {
                    ("ready", true)
                } else {
                    ("mismatch", false)
                }
            }
            (Some(_), Some(_), _, _) => ("ready", true),
        };

        rows.push(BrowserDriverRow {
            browser,
            browser_path,
            browser_major,
            driver_stem,
            driver_path,
            driver_major,
            channel,
            status,
            ready,
        });
    }
    rows
}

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
    let mut synced_keys: std::collections::BTreeSet<(String, Option<u32>)> =
        std::collections::BTreeSet::new();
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
            let copy_to_path = options.path;
            tokio::task::spawn_blocking(move || {
                relocate_if_needed(
                    &installed_owned,
                    &stem_owned,
                    &channel_owned,
                    browser_val,
                    &paths_owned,
                    copy_to_path,
                )
            })
            .await
            .map_err(|e| {
                SeleniumBaseError::invalid_config("relocate driver task failed").with_source(e)
            })??;
            writeln!(
                out,
                "Synced {}: {}",
                row.browser.as_str(),
                args_install::report(driver_name, &installed)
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
        let mut request = sb_install::InstallRequest::new(driver_name);
        request = request.version(requested_ver);
        let installed = sb_install::install_for_browser(&request, None).await?;
        let stem_owned = stem.to_owned();
        let channel_owned = channel.to_owned();
        let paths_owned = paths.clone();
        let copy_to_path = options.path;
        let final_path = tokio::task::spawn_blocking(move || {
            relocate_if_needed(
                &installed,
                &stem_owned,
                &channel_owned,
                None,
                &paths_owned,
                copy_to_path,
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

pub(crate) fn run_uninstall(
    options: &crate::DriversUninstallArgs,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let stem = normalize_driver_stem(&options.name)?;
    let downloaded = sb_install::list_downloaded_drivers(&paths.download_dir)?;
    let mut removed = 0usize;

    for item in downloaded {
        if item.name.to_string() != stem {
            continue;
        }
        let meta = read_driver_meta(&item.entry_path)
            .or_else(|| item.entry_path.parent().and_then(read_driver_meta));
        let ver_match = options
            .version
            .as_deref()
            .is_none_or(|v| item.version.as_deref() == Some(v));
        let ch_match = options
            .channel
            .as_deref()
            .is_none_or(|c| meta.as_ref().is_some_and(|m| m.channel == c));
        if options.all || (ver_match && ch_match) {
            if item.entry_path.is_dir() {
                fs::remove_dir_all(&item.entry_path)?;
            } else if item.entry_path.exists() {
                fs::remove_file(&item.entry_path)?;
            }
            writeln!(
                out,
                "Removed {stem} ({}) from {}",
                item.version.as_deref().unwrap_or("unversioned"),
                item.entry_path.display()
            )?;
            removed += 1;
        }
    }

    if options.all {
        let suffix = std::env::consts::EXE_SUFFIX;
        let installed_bin = paths.install_dir.join(format!("{stem}{suffix}"));
        if installed_bin.is_file() {
            fs::remove_file(&installed_bin)?;
            writeln!(out, "Removed {}", installed_bin.display())?;
            removed += 1;
        }
    }

    if removed == 0 {
        writeln!(out, "No matching {stem} installations found to remove.")?;
    }
    Ok(())
}

pub(crate) fn run_clean(
    options: &crate::DriversCleanArgs,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if let Some(ch) = &options.channel {
        let downloaded = sb_install::list_downloaded_drivers(&paths.download_dir)?;
        let mut by_driver: BTreeMap<String, Vec<sb_install::DownloadedDriver>> = BTreeMap::new();
        for item in downloaded {
            let meta = read_driver_meta(&item.entry_path);
            if meta.as_ref().is_some_and(|m| m.channel == *ch) {
                by_driver
                    .entry(item.name.to_string())
                    .or_default()
                    .push(item);
            }
        }
        let keep = if options.all { 0 } else { options.keep };
        let mut removed = 0usize;
        for (_, mut items) in by_driver {
            items.sort_by(|a, b| b.version.cmp(&a.version));
            for item in items.into_iter().skip(keep) {
                if options.dry_run {
                    writeln!(
                        out,
                        "Would remove {} (channel={ch})",
                        item.entry_path.display()
                    )?;
                } else {
                    if item.entry_path.is_dir() {
                        fs::remove_dir_all(&item.entry_path)?;
                    } else if item.entry_path.exists() {
                        fs::remove_file(&item.entry_path)?;
                    }
                    writeln!(out, "Removed {} (channel={ch})", item.entry_path.display())?;
                }
                removed += 1;
            }
        }
        writeln!(
            out,
            "Summary: {removed} driver(s) processed for channel {ch}."
        )?;
        return Ok(());
    }

    let keep = if options.all { 0 } else { options.keep };
    let report = sb_install::clean_downloaded_drivers(&paths.download_dir, keep, options.dry_run)?;
    if report.removed.is_empty() {
        writeln!(
            out,
            "No stale downloaded drivers to remove in {}/ ({} kept).",
            paths.download_dir.display(),
            report.kept.len()
        )?;
        return Ok(());
    }
    let verb = if options.dry_run {
        "Would remove"
    } else {
        "Removed"
    };
    for item in &report.removed {
        let version = item.version.as_deref().unwrap_or("unversioned");
        writeln!(
            out,
            "{verb} {} ({version}): {}",
            item.name,
            item.entry_path.display()
        )?;
    }
    writeln!(
        out,
        "Summary: {} {}, {} kept.",
        report.removed.len(),
        if options.dry_run {
            "would be removed"
        } else {
            "removed"
        },
        report.kept.len()
    )?;
    Ok(())
}

pub(crate) fn run_path(
    name: Option<&str>,
    selected: Option<Browser>,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let stem = match name {
        Some(raw) => normalize_driver_stem(raw)?,
        None => assets::driver_stem_for(selected.unwrap_or(Browser::Chrome)),
    };
    let suffix = std::env::consts::EXE_SUFFIX;
    let bin_name = format!("{stem}{suffix}");
    let installed = paths.install_dir.join(&bin_name);
    if installed.is_file() {
        writeln!(out, "{}", installed.display())?;
        return Ok(());
    }
    let downloaded = sb_install::list_downloaded_drivers(&paths.download_dir)?;
    if let Some(found) = downloaded.into_iter().find(|d| d.name.to_string() == stem) {
        writeln!(out, "{}", found.executable.display())?;
        return Ok(());
    }
    if let Some(b) = selected.or(Some(Browser::Chrome))
        && let Some(found) = assets::lookup_driver_for(b).found()
    {
        writeln!(out, "{}", found.display())?;
        return Ok(());
    }
    Err(format!("no active or downloaded binary found for `{stem}`").into())
}

pub(crate) async fn run_doctor(
    targets: &[Browser],
    fix: bool,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut issues = 0usize;
    let mut fixed = 0usize;

    for (label, dir) in [
        ("download_dir", &paths.download_dir),
        ("log_dir", &paths.log_dir),
        ("config_dir", &paths.config_dir),
    ] {
        let exists = match tokio::fs::try_exists(dir).await {
            Ok(exists) => exists,
            Err(error) => {
                tracing::debug!(path = %dir.display(), %error, "failed to check directory existence");
                false
            }
        };
        if !exists {
            if fix {
                tokio::fs::create_dir_all(dir).await?;
                writeln!(out, "[fixed] created missing {label}: {}", dir.display())?;
                fixed += 1;
            } else {
                writeln!(out, "[warn] missing {label}: {}", dir.display())?;
                issues += 1;
            }
        }
    }

    match tokio::fs::read_dir(&paths.install_dir).await {
        Ok(mut entries) => loop {
            match entries.next_entry().await {
                Ok(Some(entry)) => {
                    let p = entry.path();
                    match tokio::fs::symlink_metadata(&p).await {
                        Ok(meta) if metadata_is_symlink(&meta) => {
                            match tokio::fs::metadata(&p).await {
                                Ok(_) => {}
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                                    if fix {
                                        tokio::fs::remove_file(&p).await?;
                                        writeln!(
                                            out,
                                            "[fixed] removed broken symlink {}",
                                            p.display()
                                        )?;
                                        fixed += 1;
                                    } else {
                                        writeln!(out, "[issue] broken symlink {}", p.display())?;
                                        issues += 1;
                                    }
                                }
                                Err(error) => {
                                    tracing::debug!(path = %p.display(), %error, "failed to stat symlink target");
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(error) => {
                            tracing::debug!(path = %p.display(), %error, "failed to stat install_dir entry");
                        }
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    tracing::debug!(dir = %paths.install_dir.display(), %error, "failed to read install_dir entry");
                    break;
                }
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            tracing::debug!(dir = %paths.install_dir.display(), %error, "failed to open install_dir");
        }
    }

    let rows = inspect_browsers(targets, paths).await;
    for row in &rows {
        if row.browser_path.is_none() {
            continue;
        }
        if let Some(drv) = &row.driver_path {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                match tokio::fs::metadata(drv).await {
                    Ok(meta) if (meta.permissions().mode() & 0o111) == 0 => {
                        if fix {
                            let mut perms = meta.permissions();
                            perms.set_mode(0o755);
                            tokio::fs::set_permissions(drv, perms).await?;
                            writeln!(out, "[fixed] restored +x permission on {}", drv.display())?;
                            fixed += 1;
                        } else {
                            writeln!(out, "[issue] driver not executable: {}", drv.display())?;
                            issues += 1;
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        tracing::debug!(path = %drv.display(), %error, "failed to inspect driver permissions");
                    }
                }
            }
            if !row.ready {
                writeln!(
                    out,
                    "[warn] {} ({:?}) vs {} ({:?}): {}",
                    row.browser.as_str(),
                    row.browser_major,
                    row.driver_stem,
                    row.driver_major,
                    row.status
                )?;
                issues += 1;
            }
        } else {
            writeln!(
                out,
                "[warn] {} installed but {} not found",
                row.browser.as_str(),
                row.driver_stem
            )?;
            issues += 1;
        }
    }

    writeln!(
        out,
        "Doctor summary: {} issue(s) found, {} fixed.",
        issues, fixed
    )?;
    Ok(())
}

pub(crate) fn run_patch(
    options: &crate::DriversPatchArgs,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let target = Path::new(&options.target);
    if !target.exists() {
        return Err(format!("patch target `{}` does not exist", target.display()).into());
    }
    let preset = options.preset.map(PatchPreset::from);
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let is_driver = file_name.contains("chromedriver") || file_name.contains("uc_driver");

    let output_path = if options.in_place {
        target.to_path_buf()
    } else if let Some(out_p) = &options.out {
        PathBuf::from(out_p)
    } else {
        target.with_extension("patched")
    };
    if output_path != target {
        if let Some(parent) = output_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        fs::copy(target, &output_path)?;
    }

    if is_driver {
        let chosen = preset.unwrap_or(PatchPreset::All);
        let patcher = ChromedriverPatcher::new(&output_path);
        patcher.patch(chosen.to_patch())?;
        writeln!(
            out,
            "Patched chromedriver {} -> {} (preset={chosen})",
            target.display(),
            output_path.display()
        )?;
    } else {
        let chosen = preset.unwrap_or(PatchPreset::ChromeBinary);
        let cache_dir = output_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(".sbrs-patch-cache");
        let patcher = ChromeBinaryPatcher::new(&output_path).cache_dir(cache_dir);
        let patched_path = patcher.patch(chosen.to_patch())?;
        if patched_path != output_path {
            fs::copy(&patched_path, &output_path)?;
        }
        writeln!(
            out,
            "Patched chrome binary {} -> {} (preset={chosen})",
            target.display(),
            output_path.display()
        )?;
    }
    Ok(())
}

pub(crate) fn run_launch(
    options: &crate::DriversLaunchArgs,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let store = AliasStore::load(&paths.config_dir.join("driver_aliases.toml"))?;
    let (driver_ref, alias_port, alias_flags, alias_env) =
        if let Some(alias) = store.aliases.get(&options.target) {
            (
                alias.driver.clone(),
                alias.port,
                alias.flags.clone(),
                alias.env.clone(),
            )
        } else {
            (options.target.clone(), None, Vec::new(), BTreeMap::new())
        };

    let binary = if Path::new(&driver_ref).is_file() {
        PathBuf::from(&driver_ref)
    } else {
        let stem = normalize_driver_stem(&driver_ref)?;
        let suffix = std::env::consts::EXE_SUFFIX;
        let in_install = paths.install_dir.join(format!("{stem}{suffix}"));
        if in_install.is_file() {
            in_install
        } else {
            let downloaded = sb_install::list_downloaded_drivers(&paths.download_dir)?;
            downloaded
                .into_iter()
                .find(|d| d.name.to_string() == stem)
                .map(|d| d.executable)
                .ok_or_else(|| format!("driver `{driver_ref}` not found"))?
        }
    };

    let mut final_flags = alias_flags;
    if let Some(port) = options.port.or(alias_port) {
        final_flags.push(format!("--port={port}"));
    }
    final_flags.extend(options.flags.iter().cloned());

    let log_dir = options
        .log_dir
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| paths.log_dir.clone());
    fs::create_dir_all(&log_dir)?;
    let log_path = log_file_for(&log_dir, Some(&options.target));
    let log_file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;

    let mut cmd = Command::new(&binary);
    cmd.args(&final_flags);
    cmd.envs(&alias_env);
    cmd.stdout(log_file.try_clone()?);
    cmd.stderr(log_file);

    let output = cmd.output()?;
    writeln!(
        out,
        "Launched {} (exit {}), log at {}",
        binary.display(),
        output.status.code().unwrap_or(1),
        log_path.display()
    )?;
    if !output.status.success() {
        return Err(format!(
            "driver `{}` exited with status {}",
            binary.display(),
            output.status.code().unwrap_or(1)
        )
        .into());
    }
    Ok(())
}

pub(crate) fn run_clone(
    options: &crate::DriversCloneArgs,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let store_path = paths.config_dir.join("driver_aliases.toml");
    let mut store = AliasStore::load(&store_path)?;
    if let Some(existing_alias) = store.aliases.get(&options.source).cloned() {
        store.aliases.insert(options.dest.clone(), existing_alias);
        store.save(&store_path)?;
        writeln!(
            out,
            "Cloned alias `{}` -> `{}`",
            options.source, options.dest
        )?;
        return Ok(());
    }

    let src = Path::new(&options.source);
    let dst = Path::new(&options.dest);
    if !src.exists() {
        return Err(format!("clone source `{}` does not exist", src.display()).into());
    }
    if src.is_dir() {
        copy_dir_recursive(src, dst)?;
        writeln!(
            out,
            "Cloned directory {} -> {}",
            src.display(),
            dst.display()
        )?;
        return Ok(());
    }
    if let Some(parent) = dst.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    if options.patch {
        if let Some(parent) = dst.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        fs::copy(src, dst)?;
        let patcher = ChromedriverPatcher::new(dst);
        patcher.patch(PatchPreset::All.to_patch())?;
        writeln!(
            out,
            "Cloned and patched {} -> {}",
            src.display(),
            dst.display()
        )?;
    } else {
        fs::copy(src, dst)?;
        #[cfg(unix)]
        copy_unix_permissions(src, dst);
        writeln!(out, "Cloned {} -> {}", src.display(), dst.display())?;
    }
    Ok(())
}

/// Checks an already-loaded `Metadata` value without touching the filesystem.
pub(crate) fn metadata_is_symlink(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}
