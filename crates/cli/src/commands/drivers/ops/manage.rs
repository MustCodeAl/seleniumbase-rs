//! `sbrs drivers uninstall`, `clean`, `path`, and force-purge helpers.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

use seleniumbase_rs::cli::scripts::sb_install;
use seleniumbase_rs::resources::assets;
use seleniumbase_rs::{Browser, ResultExt as _, SeleniumBaseError};

use super::super::DriverPaths;
use super::discovery::{
    CandidateScope, browser_for_stem, parse_numeric_version, resolve_driver_for_stem,
};
use super::{normalize_driver_stem, read_driver_meta};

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

fn remove_path_no_follow(path: &Path) -> Result<(), SeleniumBaseError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).sb_context(format!("lstat {}", path.display())),
    };
    if meta.file_type().is_symlink() || meta.is_file() {
        fs::remove_file(path).sb_context(format!("remove file {}", path.display()))?;
    } else if meta.is_dir() {
        fs::remove_dir_all(path).sb_context(format!("remove dir {}", path.display()))?;
    }
    Ok(())
}

fn force_entry_matches(
    item: &sb_install::DownloadedDriver,
    requested_version: Option<&str>,
    channel: &str,
) -> bool {
    let meta = read_driver_meta(&item.entry_path)
        .or_else(|| item.entry_path.parent().and_then(read_driver_meta));
    match requested_version.map(str::trim).filter(|v| !v.is_empty()) {
        Some(ver) if ver.as_bytes().first().is_some_and(u8::is_ascii_digit) => {
            let prefix = format!("{ver}.");
            item.version
                .as_deref()
                .is_none_or(|iv| iv == ver || iv.starts_with(&prefix))
        }
        Some(keyword) if matches!(keyword, "stable" | "beta" | "dev" | "canary") => {
            meta.as_ref().is_none_or(|m| m.channel == keyword)
        }
        Some(_) => true,
        None => meta.as_ref().is_none_or(|m| m.channel == channel),
    }
}

pub(super) fn purge_existing_for_force(
    default_dir: &Path,
    custom_dir: Option<&Path>,
    stem: &str,
    requested_version: Option<&str>,
    channel: &str,
) -> Result<usize, SeleniumBaseError> {
    let mut removed = 0usize;
    let dirs = [Some(default_dir), custom_dir];
    for dir in dirs.into_iter().flatten() {
        if !dir.is_dir() {
            continue;
        }
        let downloaded = sb_install::list_downloaded_drivers(dir)?;
        for item in downloaded {
            if item.name.to_string() != stem {
                continue;
            }
            if force_entry_matches(&item, requested_version, channel) {
                remove_path_no_follow(&item.entry_path)?;
                removed += 1;
            }
        }
    }
    Ok(removed)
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
            let meta = read_driver_meta(&item.entry_path)
                .or_else(|| item.entry_path.parent().and_then(read_driver_meta));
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
            items.sort_by(|a, b| {
                let a_ver = a.version.as_deref().map(parse_numeric_version);
                let b_ver = b.version.as_deref().map(parse_numeric_version);
                b_ver.cmp(&a_ver).then_with(|| b.version.cmp(&a.version))
            });
            for item in items.into_iter().skip(keep) {
                if options.dry_run {
                    writeln!(
                        out,
                        "Would remove {} (channel={ch})",
                        item.entry_path.display()
                    )?;
                } else {
                    remove_path_no_follow(&item.entry_path)?;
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
    let mode = sb_install::CleanMode::from_dry_run(options.dry_run);
    let report = sb_install::clean_downloaded_drivers(&paths.download_dir, keep, mode)?;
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

pub(crate) async fn run_path(
    name: Option<&str>,
    selected: Option<Browser>,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let stem = match name {
        Some(raw) => normalize_driver_stem(raw)?,
        None => assets::driver_stem_for(selected.unwrap_or(Browser::Chrome)),
    };
    let browser = browser_for_stem(stem, selected);
    if let Some((found, _)) = resolve_driver_for_stem(
        stem,
        browser,
        None,
        paths,
        CandidateScope::ManagedThenFallback,
    )
    .await
    {
        writeln!(out, "{}", found.display())?;
        return Ok(());
    }
    Err(format!("no active or downloaded binary found for `{stem}`").into())
}
