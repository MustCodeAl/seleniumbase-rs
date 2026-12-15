//! Where the crate keeps the browser drivers it manages, and how it finds one.
//!
//! Python SeleniumBase installs drivers into a `drivers` folder next to the
//! package (`sbrs get chromedriver`). The Rust counterpart is
//! [`DRIVERS_DIR`], a folder in the current directory that `sbrs install`
//! fills and the local driver launcher reads. [`lookup_chromedriver`] answers
//! "which chromedriver would be used?" the same way everywhere.
//!
//! The lookup order is:
//!
//! 1. the file named by the `CHROMEDRIVER_PATH` environment variable, which
//!    wins when set, so a wrong value is reported instead of silently skipped;
//! 2. the driver in [`DRIVERS_DIR`];
//! 3. the first `chromedriver` on `PATH`.
//!
//! # Examples
//!
//! ```
//! use seleniumbase_rs::resources::assets::{chromedriver_path, DRIVERS_DIR};
//!
//! assert!(chromedriver_path().starts_with(DRIVERS_DIR));
//! ```

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::base::kind::Browser;

/// The folder, relative to the working directory, that holds downloaded
/// drivers.
pub const DRIVERS_DIR: &str = "downloaded_drivers";

/// The environment variable that names a chromedriver binary explicitly.
pub const CHROMEDRIVER_PATH_VAR: &str = "CHROMEDRIVER_PATH";

/// The environment variable that names a geckodriver binary explicitly.
pub const GECKODRIVER_PATH_VAR: &str = "GECKODRIVER_PATH";

/// The environment variable that names an msedgedriver binary explicitly.
pub const MSEDGEDRIVER_PATH_VAR: &str = "MSEDGEDRIVER_PATH";

/// The environment variable that names a safaridriver binary explicitly.
pub const SAFARIDRIVER_PATH_VAR: &str = "SAFARIDRIVER_PATH";

/// The folder downloaded drivers are kept in.
#[must_use]
pub fn drivers_dir() -> PathBuf {
    PathBuf::from(DRIVERS_DIR)
}

/// The file name of the chromedriver binary on this platform.
#[must_use]
pub const fn chromedriver_file_name() -> &'static str {
    if cfg!(windows) {
        "chromedriver.exe"
    } else {
        "chromedriver"
    }
}

/// Where a downloaded chromedriver is kept, whether or not it exists yet.
#[must_use]
pub fn chromedriver_path() -> PathBuf {
    drivers_dir().join(chromedriver_file_name())
}

/// The result of looking for a chromedriver.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DriverLookup {
    /// A chromedriver binary was found here.
    Found(PathBuf),
    /// `CHROMEDRIVER_PATH` is set but names no file.
    MissingConfigured(PathBuf),
    /// There is no chromedriver in any of the places searched.
    NotFound,
}

impl DriverLookup {
    /// The path of the binary, if one was found.
    #[must_use]
    pub fn found(&self) -> Option<&Path> {
        match self {
            Self::Found(path) => Some(path),
            _ => None,
        }
    }
}

/// Looks for a chromedriver using the process environment and the current
/// directory; see the [module documentation](self) for the order.
#[must_use]
pub fn lookup_chromedriver() -> DriverLookup {
    let cwd = std::env::current_dir().unwrap_or_default();
    lookup_chromedriver_in(
        std::env::var_os(CHROMEDRIVER_PATH_VAR).as_deref(),
        &cwd.join(drivers_dir()),
        std::env::var_os("PATH").as_deref(),
        &cwd,
    )
}

/// Looks for a chromedriver in the given places, without reading the
/// environment.
///
/// `configured` is the value of `CHROMEDRIVER_PATH` (an empty value counts as
/// unset), `drivers_dir` the folder of downloaded drivers, `path_var` a
/// `PATH`-style list of folders, and `cwd` what a relative `PATH` entry is
/// relative to.
#[must_use]
pub fn lookup_chromedriver_in(
    configured: Option<&OsStr>,
    drivers_dir: &Path,
    path_var: Option<&OsStr>,
    cwd: &Path,
) -> DriverLookup {
    if let Some(configured) = configured.filter(|value| !value.is_empty()) {
        let path = PathBuf::from(configured);
        return if path.is_file() {
            DriverLookup::Found(path)
        } else {
            DriverLookup::MissingConfigured(path)
        };
    }
    let downloaded = drivers_dir.join(chromedriver_file_name());
    if downloaded.is_file() {
        return DriverLookup::Found(downloaded);
    }
    if let Some(versioned) = newest_versioned_driver(
        drivers_dir,
        "chromedriver",
        &["chromedriver", "chromedriver.exe"],
    ) {
        return DriverLookup::Found(versioned);
    }
    path_var
        .and_then(|paths| which::which_in("chromedriver", Some(paths), cwd).ok())
        .map_or(DriverLookup::NotFound, DriverLookup::Found)
}

/// The environment variable that overrides the WebDriver executable for `browser`.
#[must_use]
pub const fn driver_path_var_for(browser: Browser) -> &'static str {
    match browser {
        Browser::Firefox => GECKODRIVER_PATH_VAR,
        Browser::Edge => MSEDGEDRIVER_PATH_VAR,
        Browser::Safari => SAFARIDRIVER_PATH_VAR,
        Browser::InternetExplorer => "IEDRIVER_PATH",
        _ => CHROMEDRIVER_PATH_VAR,
    }
}

/// The base executable stem for `browser`'s WebDriver binary (`chromedriver`,
/// `geckodriver`, `msedgedriver`, `safaridriver`, or `IEDriverServer`).
#[must_use]
pub const fn driver_stem_for(browser: Browser) -> &'static str {
    match browser {
        Browser::Firefox => "geckodriver",
        Browser::Edge => "msedgedriver",
        Browser::Safari => "safaridriver",
        Browser::InternetExplorer => "IEDriverServer",
        _ => "chromedriver",
    }
}

/// Candidate executable file names for `browser`'s WebDriver binary.
const fn driver_file_names_for(browser: Browser) -> &'static [&'static str] {
    match browser {
        Browser::Firefox => &["geckodriver", "geckodriver.exe"],
        Browser::Edge => &["msedgedriver", "msedgedriver.exe"],
        Browser::Safari => &["safaridriver"],
        Browser::InternetExplorer => &["IEDriverServer.exe", "IEDriverServer"],
        _ => &["chromedriver", "chromedriver.exe"],
    }
}

/// Looks for the WebDriver binary matching `browser` using the process
/// environment, `./downloaded_drivers/`, and `PATH`.
#[must_use]
pub fn lookup_driver_for(browser: Browser) -> DriverLookup {
    let cwd = std::env::current_dir().unwrap_or_default();
    let var = driver_path_var_for(browser);
    lookup_driver_for_in(
        browser,
        std::env::var_os(var).as_deref(),
        &cwd.join(drivers_dir()),
        std::env::var_os("PATH").as_deref(),
        &cwd,
    )
}

/// Looks for the WebDriver binary matching `browser` in the given places,
/// without reading the process environment.
#[must_use]
pub fn lookup_driver_for_in(
    browser: Browser,
    configured: Option<&OsStr>,
    drivers_dir: &Path,
    path_var: Option<&OsStr>,
    cwd: &Path,
) -> DriverLookup {
    if let Some(configured) = configured.filter(|value| !value.is_empty()) {
        let path = PathBuf::from(configured);
        return if path.is_file() {
            DriverLookup::Found(path)
        } else {
            DriverLookup::MissingConfigured(path)
        };
    }
    let stem = driver_stem_for(browser);
    let names = driver_file_names_for(browser);
    if let Some(flat) = names
        .iter()
        .map(|name| drivers_dir.join(name))
        .find(|path| path.is_file())
    {
        return DriverLookup::Found(flat);
    }
    if let Some(versioned) = newest_versioned_driver(drivers_dir, stem, names) {
        return DriverLookup::Found(versioned);
    }
    if let Some(on_path) = path_var.and_then(|paths| which::which_in(stem, Some(paths), cwd).ok()) {
        return DriverLookup::Found(on_path);
    }
    if browser == Browser::Safari {
        let system_safari = Path::new("/usr/bin/safaridriver");
        if system_safari.is_file() {
            return DriverLookup::Found(system_safari.to_path_buf());
        }
    }
    DriverLookup::NotFound
}

/// Finds the newest `<stem>-<version>/` driver binary inside `root`.
fn newest_versioned_driver(root: &Path, stem: &str, names: &[&str]) -> Option<PathBuf> {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            tracing::debug!(
                path = %root.display(),
                %err,
                "cannot scan versioned driver directory"
            );
            return None;
        }
    };
    let mut folders: Vec<(Vec<u32>, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let folder_name = entry.file_name();
            let text = folder_name.to_str()?;
            let rest = text.strip_prefix(stem)?.strip_prefix('-')?;
            let rest = rest.strip_prefix('v').unwrap_or(rest);
            let parsed: Vec<u32> = rest
                .split('.')
                .map(|part| part.parse::<u32>().ok())
                .collect::<Option<Vec<_>>>()?;
            Some((parsed, entry.path()))
        })
        .collect();
    folders.sort();
    folders.iter().rev().find_map(|(_, folder)| {
        names
            .iter()
            .map(|name| folder.join(name))
            .find(|path| path.is_file())
            .or_else(|| find_nested_driver(folder, names, 3))
    })
}

/// Walks at most `depth` directory levels below `dir` looking for a regular file in `names`.
fn find_nested_driver(dir: &Path, names: &[&str], depth: usize) -> Option<PathBuf> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            tracing::debug!(
                path = %dir.display(),
                %err,
                "cannot scan nested driver directory"
            );
            return None;
        }
    };
    let mut children: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    children.sort();
    for path in &children {
        if path.is_file()
            && path
                .file_name()
                .and_then(OsStr::to_str)
                .is_some_and(|name| names.contains(&name))
        {
            return Some(path.clone());
        }
    }
    if depth == 0 {
        return None;
    }
    children
        .into_iter()
        .filter(|path| path.is_dir())
        .find_map(|folder| find_nested_driver(&folder, names, depth - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, b"#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    #[test]
    fn the_downloaded_driver_lives_in_the_drivers_dir() {
        assert_eq!(
            chromedriver_path(),
            Path::new(DRIVERS_DIR).join(chromedriver_file_name())
        );
        assert_eq!(drivers_dir(), Path::new("downloaded_drivers"));
    }

    #[test]
    fn the_file_name_matches_the_platform() {
        if cfg!(windows) {
            assert_eq!(chromedriver_file_name(), "chromedriver.exe");
        } else {
            assert_eq!(chromedriver_file_name(), "chromedriver");
        }
    }

    #[test]
    fn nothing_anywhere_is_not_found() {
        let empty = tempfile::tempdir().unwrap();
        let found = lookup_chromedriver_in(
            None,
            empty.path(),
            Some(empty.path().as_os_str()),
            empty.path(),
        );
        assert_eq!(found, DriverLookup::NotFound);
        assert_eq!(found.found(), None);
    }

    #[test]
    fn a_downloaded_driver_is_found() {
        let drivers = tempfile::tempdir().unwrap();
        let driver = touch(drivers.path(), chromedriver_file_name());

        let found = lookup_chromedriver_in(None, drivers.path(), None, drivers.path());

        assert_eq!(found, DriverLookup::Found(driver.clone()));
        assert_eq!(found.found(), Some(driver.as_path()));
    }

    #[cfg(unix)]
    #[test]
    fn a_driver_on_the_path_is_found_when_none_was_downloaded() {
        let drivers = tempfile::tempdir().unwrap();
        let bin = tempfile::tempdir().unwrap();
        let driver = touch(bin.path(), "chromedriver");

        let found = lookup_chromedriver_in(
            None,
            drivers.path(),
            Some(bin.path().as_os_str()),
            drivers.path(),
        );

        assert_eq!(found, DriverLookup::Found(driver));
    }

    #[cfg(unix)]
    #[test]
    fn a_downloaded_driver_beats_one_on_the_path() {
        let drivers = tempfile::tempdir().unwrap();
        let bin = tempfile::tempdir().unwrap();
        let downloaded = touch(drivers.path(), "chromedriver");
        touch(bin.path(), "chromedriver");

        let found = lookup_chromedriver_in(
            None,
            drivers.path(),
            Some(bin.path().as_os_str()),
            drivers.path(),
        );

        assert_eq!(found, DriverLookup::Found(downloaded));
    }

    #[test]
    fn the_configured_path_beats_everything_else() {
        let drivers = tempfile::tempdir().unwrap();
        touch(drivers.path(), chromedriver_file_name());
        let elsewhere = tempfile::tempdir().unwrap();
        let chosen = touch(elsewhere.path(), "my-chromedriver");

        let found = lookup_chromedriver_in(
            Some(chosen.as_os_str()),
            drivers.path(),
            None,
            drivers.path(),
        );

        assert_eq!(found, DriverLookup::Found(chosen));
    }

    #[test]
    fn a_configured_path_that_names_nothing_is_reported_not_skipped() {
        let drivers = tempfile::tempdir().unwrap();
        touch(drivers.path(), chromedriver_file_name());
        let missing = drivers.path().join("no-such-driver");

        let found = lookup_chromedriver_in(
            Some(missing.as_os_str()),
            drivers.path(),
            None,
            drivers.path(),
        );

        assert_eq!(found, DriverLookup::MissingConfigured(missing));
    }

    #[test]
    fn an_empty_configured_path_counts_as_unset() {
        let drivers = tempfile::tempdir().unwrap();
        let driver = touch(drivers.path(), chromedriver_file_name());

        let found =
            lookup_chromedriver_in(Some(OsStr::new("")), drivers.path(), None, drivers.path());

        assert_eq!(found, DriverLookup::Found(driver));
    }

    #[test]
    fn lookup_driver_for_finds_versioned_geckodriver_and_msedgedriver() {
        let drivers = tempfile::tempdir().unwrap();
        let old_gecko = drivers.path().join("geckodriver-v0.35.0");
        let new_gecko = drivers.path().join("geckodriver-v0.37.1");
        std::fs::create_dir_all(&old_gecko).unwrap();
        std::fs::create_dir_all(&new_gecko).unwrap();
        touch(&old_gecko, "geckodriver");
        let newest_gecko = touch(&new_gecko, "geckodriver");

        let found_firefox =
            lookup_driver_for_in(Browser::Firefox, None, drivers.path(), None, drivers.path());
        assert_eq!(found_firefox, DriverLookup::Found(newest_gecko));

        let edge_dir = drivers.path().join("msedgedriver-159.0.3500.12");
        std::fs::create_dir_all(&edge_dir).unwrap();
        let edge_driver = touch(&edge_dir, "msedgedriver");
        let found_edge =
            lookup_driver_for_in(Browser::Edge, None, drivers.path(), None, drivers.path());
        assert_eq!(found_edge, DriverLookup::Found(edge_driver));

        let chrome_dir = drivers.path().join("chromedriver-159.0.8154.59");
        std::fs::create_dir_all(&chrome_dir).unwrap();
        let chrome_driver = touch(&chrome_dir, "chromedriver");
        let found_vivaldi =
            lookup_driver_for_in(Browser::Vivaldi, None, drivers.path(), None, drivers.path());
        assert_eq!(found_vivaldi, DriverLookup::Found(chrome_driver));
    }
}
