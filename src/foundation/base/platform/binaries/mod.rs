//! Locating installed and downloaded browser and WebDriver binaries.
//!
//! Google Chrome, Chromium, Brave, Comet, Opera, Vivaldi, Edge, Firefox, Chrome
//! for Testing, and `chrome-headless-shell` share one discovery table here.
//! [`locate`] checks `CHROME_BIN` / `CHROMIUM_BIN` overrides (for Chrome /
//! Chromium), downloaded builds in `downloaded_drivers`, well-known vendor
//! install paths, and `PATH`. [`find_system_chrome`] checks `CHROME_BIN`,
//! `CHROMIUM_BIN`, Chrome and Chromium vendor paths, and `PATH`.

mod catalog;
#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::base::kind::Browser;

use catalog::downloaded_names;
pub use catalog::{Platform, install_locations, path_names};

/// The folder the driver and browser downloads go in, relative to the working
/// directory.
pub const DOWNLOADS_DIR: &str = "downloaded_drivers";

/// The folder a Chrome for Testing download is unpacked into.
pub const CHROME_FOR_TESTING_DIR: &str = "cft";

/// The folder a `chrome-headless-shell` download is unpacked into.
pub const CHROME_HEADLESS_SHELL_DIR: &str = "chs";

/// The folder a Chromium snapshot download is unpacked into.
pub const CHROMIUM_DIR: &str = "chromium";

/// Looks for the executable of a downloaded build in `root` and the folders
/// under it, at most six levels down.
///
/// `root` is the folder `sbrs get cft` or `sbrs get chs` unpacked a build
/// into; the build's own folder name (`chrome-mac-arm64`, ...) depends on the
/// platform, so every folder is searched. A directory that happens to carry
/// the executable's name (the `Google Chrome for Testing.app` bundle's folder
/// is not one, but `chrome` the resource folder can be) is not an executable.
#[must_use]
pub fn downloaded_executable(browser: Browser, root: &Path) -> Option<PathBuf> {
    let names = downloaded_names(browser);
    if names.is_empty() {
        return None;
    }
    find_file(root, names, 6)
}

fn read_sorted_entries(dir: &Path) -> Vec<fs::DirEntry> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            tracing::warn!(%error, dir = %dir.display(), "could not read download directory");
            return Vec::new();
        }
    };
    let mut sorted: Vec<_> = entries
        .filter_map(|entry| match entry {
            Ok(entry) => Some(entry),
            Err(error) => {
                tracing::warn!(%error, dir = %dir.display(), "could not read directory entry");
                None
            }
        })
        .collect();
    // A stable order, so the same folder always gives the same answer.
    sorted.sort_by_key(fs::DirEntry::file_name);
    sorted
}

fn matches_named_file(entry: &fs::DirEntry, names: &[&str]) -> Option<PathBuf> {
    if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
        return None;
    }
    let path = entry.path();
    path.file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|n| names.contains(&n))
        .then_some(path)
}

fn find_file(dir: &Path, names: &[&str], depth: usize) -> Option<PathBuf> {
    let mut folders = Vec::new();
    for entry in read_sorted_entries(dir) {
        if let Some(found) = matches_named_file(&entry, names) {
            return Some(found);
        }
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            folders.push(entry.path());
        }
    }
    if depth == 0 {
        return None;
    }
    folders
        .into_iter()
        .find_map(|folder| find_file(&folder, names, depth - 1))
}

/// Async wrapper around [`downloaded_executable`] for callers on a Tokio runtime.
#[cfg(feature = "webdriver")]
pub(crate) async fn downloaded_executable_async(
    browser: Browser,
    root: PathBuf,
) -> Option<PathBuf> {
    match tokio::task::spawn_blocking(move || downloaded_executable(browser, &root)).await {
        Ok(found) => found,
        Err(error) => {
            tracing::warn!(%error, task = "downloaded_executable", "binary discovery task failed");
            None
        }
    }
}

/// Looks for a file called one of `names` in `dir` and the folders under it, at
/// most six levels down. Folders are never matched.
#[cfg(feature = "webdriver")]
pub(crate) fn find_executable(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    find_file(dir, names, 6)
}

/// Async wrapper around [`find_executable`] for callers on a Tokio runtime.
#[cfg(feature = "webdriver")]
pub(crate) async fn find_executable_async(
    dir: PathBuf,
    names: &'static [&'static str],
) -> Option<PathBuf> {
    match tokio::task::spawn_blocking(move || find_executable(&dir, names)).await {
        Ok(found) => found,
        Err(error) => {
            tracing::warn!(%error, task = "find_executable", "binary discovery task failed");
            None
        }
    }
}

/// Async wrapper around [`locate`] that runs on Tokio's blocking thread pool.
#[cfg(feature = "webdriver")]
pub(crate) async fn locate_async(browser: Browser) -> Option<PathBuf> {
    match tokio::task::spawn_blocking(move || locate(browser)).await {
        Ok(found) => found,
        Err(error) => {
            tracing::warn!(%error, task = "locate", "binary discovery task failed");
            None
        }
    }
}

fn env_override(
    var: &str,
    env: &dyn Fn(&str) -> Option<String>,
    is_file: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let raw = env(var)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = PathBuf::from(trimmed);
    is_file(&candidate).then_some(candidate)
}

/// The Safari app binary on macOS, when installed (used to inspect its
/// `Info.plist` version without launching Safari).
#[must_use]
pub fn safari_app_binary() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    [
        "/System/Cryptexes/App/System/Applications/Safari.app/Contents/MacOS/Safari",
        "/Applications/Safari.app/Contents/MacOS/Safari",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|path| path.is_file())
}

/// Attempts to locate a system Chrome or Chromium binary.
///
/// Calls [`find_system_chrome_with`] using [`std::env::var`].
#[must_use]
pub fn find_system_chrome() -> Option<PathBuf> {
    find_system_chrome_with(|name| std::env::var(name).ok())
}

/// Attempts to locate a system Chrome or Chromium binary, reading environment
/// variables through `lookup`.
///
/// Checks, in order:
/// * `CHROME_BIN` and `CHROMIUM_BIN` environment overrides returned by `lookup`.
/// * Well-known platform install locations for Chrome and Chromium.
/// * `PATH` executables (`google-chrome-stable`, `google-chrome`, `chromium`, `chromium-browser`).
#[must_use]
pub fn find_system_chrome_with(lookup: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let is_file = |path: &Path| path.is_file();
    if let Some(path) = env_override("CHROME_BIN", &lookup, &is_file)
        .or_else(|| env_override("CHROMIUM_BIN", &lookup, &is_file))
    {
        return Some(path);
    }
    let env_with_home = |var: &str| {
        lookup(var).or_else(|| {
            (var == "HOME")
                .then(dirs::home_dir)
                .flatten()
                .map(|home| home.to_string_lossy().into_owned())
        })
    };
    if let Some(platform) = Platform::current() {
        for browser in [Browser::Chrome, Browser::Chromium] {
            if let Some(found) = install_locations(browser, platform, &env_with_home)
                .into_iter()
                .find(|path| is_file(path))
            {
                return Some(found);
            }
        }
    }
    for browser in [Browser::Chrome, Browser::Chromium] {
        for name in path_names(browser) {
            if let Ok(found) = which::which(name) {
                return Some(found);
            }
        }
    }
    None
}

/// The program of `browser` on this machine, if it can be found.
///
/// Checks `CHROME_BIN` (for [`Browser::Chrome`]) and `CHROMIUM_BIN` (for
/// [`Browser::Chromium`]), then downloaded builds, well-known install
/// locations, and `PATH`. Returns `None` for Safari and Internet Explorer,
/// which need no program path, and for browsers that are not installed.
#[must_use]
pub fn locate(browser: Browser) -> Option<PathBuf> {
    locate_with(
        browser,
        Platform::current(),
        &|name| std::env::var(name).ok(),
        Path::new(DOWNLOADS_DIR),
        &|path| path.is_file(),
        &|name| which::which(name).ok(),
    )
}

/// [`locate`] with the machine's facts passed in, so it can be tried against
/// any layout.
pub(crate) fn locate_with(
    browser: Browser,
    platform: Option<Platform>,
    env: &dyn Fn(&str) -> Option<String>,
    downloads: &Path,
    is_file: &dyn Fn(&Path) -> bool,
    on_path: &dyn Fn(&str) -> Option<PathBuf>,
) -> Option<PathBuf> {
    match browser {
        Browser::Chrome => {
            if let Some(found) = env_override("CHROME_BIN", env, is_file) {
                return Some(found);
            }
        }
        Browser::Chromium => {
            if let Some(found) = env_override("CHROMIUM_BIN", env, is_file) {
                return Some(found);
            }
            // A Chromium that `sbrs get chromium` downloaded is the one asked for, so it comes
            // before the system's.
            if let Some(found) = downloaded_executable(browser, &downloads.join(CHROMIUM_DIR)) {
                return Some(found);
            }
        }
        Browser::ChromeForTesting => {
            return downloaded_executable(browser, &downloads.join(CHROME_FOR_TESTING_DIR));
        }
        Browser::ChromeHeadlessShell => {
            return downloaded_executable(browser, &downloads.join(CHROME_HEADLESS_SHELL_DIR));
        }
        _ => {}
    }
    platform
        .into_iter()
        .flat_map(|platform| install_locations(browser, platform, env))
        .find(|path| is_file(path))
        .or_else(|| path_names(browser).iter().find_map(|name| on_path(name)))
}

/// The driver `program` (named by `stem` and `names`) that `root` holds: a file
/// right in it, else the one in the newest `<stem>-<version>/` folder.
#[cfg(feature = "webdriver")]
pub(crate) fn downloaded_driver(root: &Path, stem: &str, names: &[&str]) -> Option<PathBuf> {
    if let Some(flat) = names
        .iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file())
    {
        return Some(flat);
    }
    collect_versioned_folders(root, stem)
        .iter()
        .rev()
        .find_map(|(_, folder)| find_executable(folder, names))
}

#[cfg(feature = "webdriver")]
fn collect_versioned_folders(root: &Path, stem: &str) -> Vec<(Vec<u32>, PathBuf)> {
    let mut folders: Vec<(Vec<u32>, PathBuf)> = read_sorted_entries(root)
        .into_iter()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let version = folder_version(entry.file_name().to_str()?, stem)?;
            Some((version, entry.path()))
        })
        .collect();
    folders.sort();
    folders
}

/// Async wrapper around [`downloaded_driver`] for callers on a Tokio runtime.
#[cfg(feature = "webdriver")]
pub(crate) async fn downloaded_driver_async(
    root: PathBuf,
    stem: &'static str,
    names: &'static [&'static str],
) -> Option<PathBuf> {
    match tokio::task::spawn_blocking(move || downloaded_driver(&root, stem, names)).await {
        Ok(found) => found,
        Err(error) => {
            tracing::warn!(%error, task = "downloaded_driver", "binary discovery task failed");
            None
        }
    }
}

/// A version of a driver's folder name, as numbers, for picking the newest:
/// `geckodriver-v0.37.1` gives `[0, 37, 1]`.
#[cfg(feature = "webdriver")]
fn folder_version(name: &str, stem: &str) -> Option<Vec<u32>> {
    let rest = name.strip_prefix(stem)?.strip_prefix('-')?;
    let rest = rest.strip_prefix('v').unwrap_or(rest);
    rest.split('.').map(|part| part.parse().ok()).collect()
}
