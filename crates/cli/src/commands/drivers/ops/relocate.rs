//! Driver file relocation, symlink-safe copying, and global cache mirroring.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use seleniumbase_rs::cli::scripts::sb_install;
use seleniumbase_rs::resources::assets;
use seleniumbase_rs::{Browser, ResultExt as _, SeleniumBaseError};

use super::super::DriverPaths;
use super::{DriverMeta, driver_name_from_stem, write_driver_meta};

/// Whether a relocated driver should also be copied into the PATH install directory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PathInstallMode {
    DownloadOnly,
    CopyToPath,
}

#[cfg(unix)]
pub(super) fn copy_unix_permissions(src: &Path, dst: &Path) {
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

fn try_canonicalize(path: &Path) -> Option<PathBuf> {
    match fs::canonicalize(path) {
        Ok(canonical) => Some(canonical),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            tracing::debug!(path = %path.display(), %error, "failed to canonicalize path");
            None
        }
    }
}

pub(super) fn is_same_dir(left: &Path, right: &Path) -> bool {
    left == right
        || try_canonicalize(left)
            .zip(try_canonicalize(right))
            .is_some_and(|(lhs, rhs)| lhs == rhs)
}

fn is_same_canonical_file(left: &Path, right: &Path) -> bool {
    right.exists()
        && try_canonicalize(left)
            .zip(try_canonicalize(right))
            .is_some_and(|(lhs, rhs)| lhs == rhs)
}

pub(super) fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), SeleniumBaseError> {
    let src_meta = fs::symlink_metadata(src).sb_context(format!("lstat {}", src.display()))?;
    if src_meta.file_type().is_symlink() {
        return Err(SeleniumBaseError::invalid_config(format!(
            "refusing to follow symlink `{}`",
            src.display()
        )));
    }
    let src_canon = fs::canonicalize(src).sb_context(format!("canonicalize {}", src.display()))?;
    fs::create_dir_all(dst).sb_context(format!("mkdir {}", dst.display()))?;
    let dst_canon = fs::canonicalize(dst).sb_context(format!("canonicalize {}", dst.display()))?;
    if dst_canon.starts_with(&src_canon) {
        return Err(SeleniumBaseError::invalid_config(format!(
            "refusing to copy `{}` into its own subdirectory `{}`",
            src.display(),
            dst.display()
        )));
    }
    let entries = fs::read_dir(src).sb_context(format!("readdir {}", src.display()))?;
    for entry_result in entries {
        let entry = entry_result.sb_context(format!("readdir entry in {}", src.display()))?;
        let from = entry.path();
        let file_type = entry
            .file_type()
            .sb_context(format!("stat entry {}", from.display()))?;
        if file_type.is_symlink() {
            return Err(SeleniumBaseError::invalid_config(format!(
                "refusing to follow symlink `{}`",
                from.display()
            )));
        }
        let to = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else if file_type.is_file() {
            fs::copy(&from, &to).sb_context(format!("copy {}", from.display()))?;
            #[cfg(unix)]
            copy_unix_permissions(&from, &to);
        }
    }
    Ok(())
}

fn copy_single_driver_binary(
    src: &Path,
    dest_dir: &Path,
    driver_stem: &str,
) -> Result<PathBuf, SeleniumBaseError> {
    let src_meta = fs::symlink_metadata(src).sb_context(format!("lstat {}", src.display()))?;
    if src_meta.file_type().is_symlink() {
        return Err(SeleniumBaseError::invalid_config(format!(
            "refusing to follow symlink `{}`",
            src.display()
        )));
    }
    fs::create_dir_all(dest_dir).sb_context(format!("mkdir {}", dest_dir.display()))?;
    let bin_name = src.file_name().unwrap_or_else(|| OsStr::new(driver_stem));
    let dest_bin = dest_dir.join(bin_name);
    if fs::symlink_metadata(&dest_bin).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(SeleniumBaseError::invalid_config(format!(
            "refusing to overwrite symlink `{}`",
            dest_bin.display()
        )));
    }
    if !is_same_canonical_file(src, &dest_bin) {
        fs::copy(src, &dest_bin).sb_context(format!("copy {}", src.display()))?;
        #[cfg(unix)]
        copy_unix_permissions(src, &dest_bin);
    }
    Ok(dest_bin)
}

pub(super) fn relocate_if_needed(
    installed: &sb_install::Installed,
    driver_stem: &str,
    channel: &str,
    browser: Option<Browser>,
    paths: &DriverPaths,
    path_install: PathInstallMode,
) -> Result<PathBuf, SeleniumBaseError> {
    relocate_if_needed_with_default_root(
        installed,
        driver_stem,
        channel,
        browser,
        paths,
        path_install,
        Path::new(assets::DRIVERS_DIR),
    )
}

pub(super) fn relocate_if_needed_with_default_root(
    installed: &sb_install::Installed,
    driver_stem: &str,
    channel: &str,
    browser: Option<Browser>,
    paths: &DriverPaths,
    path_install: PathInstallMode,
    default_root: &Path,
) -> Result<PathBuf, SeleniumBaseError> {
    let target_bin = if !is_same_dir(&paths.download_dir, default_root) {
        let ver = installed.version.as_deref().unwrap_or("latest");
        let dest_dir = paths.download_dir.join(format!("{driver_stem}-{ver}"));
        let copy_whole_dir = installed.path.parent().is_some_and(|src_dir| {
            !is_same_dir(src_dir, default_root) && !dest_dir.starts_with(src_dir)
        });
        if copy_whole_dir && let Some(src_dir) = installed.path.parent() {
            copy_dir_recursive(src_dir, &dest_dir)?;
            let bin_name = installed
                .path
                .file_name()
                .unwrap_or_else(|| OsStr::new(driver_stem));
            dest_dir.join(bin_name)
        } else {
            copy_single_driver_binary(&installed.path, &dest_dir, driver_stem)?
        }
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

    if path_install == PathInstallMode::CopyToPath {
        fs::create_dir_all(&paths.install_dir)
            .sb_context(format!("cannot create {}", paths.install_dir.display()))?;
        let bin_name = target_bin
            .file_name()
            .unwrap_or_else(|| OsStr::new(driver_stem));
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
    if let Some(driver_name) = driver_name_from_stem(driver_stem) {
        let origin = if paths.download_dir == default_root {
            DownloadDirOrigin::Default
        } else {
            DownloadDirOrigin::Custom
        };
        mirror_driver_to_global_cache(installed, driver_name, channel, browser, paths, origin);
    }
    Ok(target_bin)
}

/// Whether a driver install targeted the default `downloaded_drivers/` folder
/// or an explicit custom download directory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DownloadDirOrigin {
    Default,
    Custom,
}

/// Mirrors an installed WebDriver binary into the shared per-user global cache
/// (`paths.global_cache_dir`) when appropriate.
///
/// Browser bundles (`cft`, `chs`, `chromium`) are skipped. Mirroring runs only
/// when either `SB_DRIVERS_CACHE_DIR` is explicitly set to a non-empty path or
/// the default `downloaded_drivers/` directory is used, preventing isolated
/// custom-directory tests from polluting the host user's cache.
pub(crate) fn mirror_driver_to_global_cache(
    installed: &sb_install::Installed,
    driver_name: sb_install::DriverName,
    channel: &str,
    browser: Option<Browser>,
    paths: &DriverPaths,
    origin: DownloadDirOrigin,
) {
    if driver_name.is_browser() {
        return;
    }
    let Some(cache_dir) = paths.global_cache_dir.as_deref() else {
        return;
    };
    let explicit_cache_env =
        std::env::var_os(assets::DRIVERS_CACHE_DIR_VAR).is_some_and(|value| !value.is_empty());
    let default_download_dir = origin == DownloadDirOrigin::Default
        && paths.download_dir == Path::new(assets::DRIVERS_DIR);
    if !explicit_cache_env && !default_download_dir {
        return;
    }
    if cache_dir == paths.download_dir.as_path() {
        return;
    }
    if let Err(error) = copy_driver_into_cache(installed, driver_name, channel, browser, cache_dir)
    {
        tracing::debug!(
            cache = %cache_dir.display(),
            %error,
            "failed to mirror installed driver into global cache"
        );
    }
}

pub(super) fn copy_driver_into_cache(
    installed: &sb_install::Installed,
    driver_name: sb_install::DriverName,
    channel: &str,
    browser: Option<Browser>,
    cache_dir: &Path,
) -> Result<PathBuf, SeleniumBaseError> {
    let stem = driver_name.to_string();
    let version = installed
        .version
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let dest_dir = match version {
        Some(ver) => cache_dir.join(format!("{stem}-{ver}")),
        None => cache_dir.to_path_buf(),
    };
    fs::create_dir_all(&dest_dir).sb_context(format!("cannot create {}", dest_dir.display()))?;
    let bin_name = installed
        .path
        .file_name()
        .unwrap_or_else(|| OsStr::new(&stem));
    let dest_bin = dest_dir.join(bin_name);
    let final_path = if is_same_canonical_file(&installed.path, &dest_bin) {
        dest_bin
    } else {
        sb_install::copy_to_path_dir(&installed.path, &dest_dir)?
    };
    if let Some(ver) = version {
        let meta = DriverMeta {
            driver: stem,
            version: ver.to_owned(),
            channel: channel.to_owned(),
            browser: browser.map(|b| b.as_str().to_owned()),
        };
        if let Err(error) = write_driver_meta(&dest_dir, &meta) {
            tracing::debug!(
                dir = %dest_dir.display(),
                %error,
                "failed to write cached driver metadata"
            );
        }
    }
    Ok(final_path)
}
