//! `sbrs drivers doctor`, `patch`, `launch`, and `clone` subcommand handlers.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use seleniumbase_rs::{
    Browser, ChromeBinaryPatcher, ChromedriverPatcher, PatchPreset, SeleniumBaseError,
};

use super::super::DriverPaths;
use super::super::aliases::AliasStore;
use super::super::logs::log_file_for;
use super::discovery::{
    CandidateScope, browser_for_stem, inspect_browsers, resolve_driver_for_stem,
};
use super::relocate::copy_dir_recursive;
#[cfg(unix)]
use super::relocate::copy_unix_permissions;
use super::{metadata_is_symlink, normalize_driver_stem};

/// Whether `sbrs drivers doctor` only reports problems or attempts repairs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DoctorMode {
    CheckOnly,
    Fix,
}

pub(crate) async fn run_doctor(
    targets: &[Browser],
    mode: DoctorMode,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let fix = mode == DoctorMode::Fix;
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

pub(crate) async fn run_launch(
    options: &crate::DriversLaunchArgs,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let config_path = paths.config_dir.join("driver_aliases.toml");
    let target_name = options.target.clone();
    let (driver_ref, alias_port, alias_flags, alias_env, direct_file) =
        tokio::task::spawn_blocking(move || {
            let store = AliasStore::load(&config_path)?;
            let (driver_ref, alias_port, alias_flags, alias_env) =
                if let Some(alias) = store.aliases.get(&target_name) {
                    (
                        alias.driver.clone(),
                        alias.port,
                        alias.flags.clone(),
                        alias.env.clone(),
                    )
                } else {
                    (target_name, None, Vec::new(), BTreeMap::new())
                };
            let direct_file = Path::new(&driver_ref)
                .is_file()
                .then(|| PathBuf::from(&driver_ref));
            Ok::<_, SeleniumBaseError>((
                driver_ref,
                alias_port,
                alias_flags,
                alias_env,
                direct_file,
            ))
        })
        .await
        .map_err(|e| {
            SeleniumBaseError::invalid_config("alias lookup task failed").with_source(e)
        })??;

    let binary = if let Some(path) = direct_file {
        path
    } else {
        let stem = normalize_driver_stem(&driver_ref)?;
        let browser = browser_for_stem(stem, None);
        resolve_driver_for_stem(stem, browser, None, paths, CandidateScope::ManagedThenCache)
            .await
            .map(|(path, _)| path)
            .ok_or_else(|| format!("driver `{driver_ref}` not found"))?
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
    let target_owned = options.target.clone();
    let binary_for_spawn = binary.clone();
    let (status_code, success, log_path) = tokio::task::spawn_blocking(move || {
        fs::create_dir_all(&log_dir)?;
        let log_path = log_file_for(&log_dir, Some(&target_owned));
        let log_file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?;

        let mut cmd = Command::new(&binary_for_spawn);
        cmd.args(&final_flags);
        cmd.envs(&alias_env);
        cmd.stdout(log_file.try_clone()?);
        cmd.stderr(log_file);

        let output = cmd.output()?;
        Ok::<_, std::io::Error>((
            output.status.code().unwrap_or(1),
            output.status.success(),
            log_path,
        ))
    })
    .await
    .map_err(|e| SeleniumBaseError::invalid_config("launch driver task failed").with_source(e))??;

    writeln!(
        out,
        "Launched {} (exit {status_code}), log at {}",
        binary.display(),
        log_path.display()
    )?;
    if !success {
        return Err(format!(
            "driver `{}` exited with status {status_code}",
            binary.display()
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
