//! Subprocess `--version` probing (async and sync) with in-process metadata caching.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use tokio::process::Command;

use crate::base::kind::Browser;

use super::metadata::is_macos_bundle_binary;
use super::{
    FORK_CHROMIUM_MILESTONE_FLOOR, VERSION_TIMEOUT, VersionFormat, infer_fork_from_path,
    major_version, major_without_running, major_without_running_for, two_part_major,
    uses_marketing_version,
};

/// Extracts an explicit Chromium major version from `--version` output for
/// browsers like Vivaldi or Opera whose primary version token is a marketing
/// version (`Vivaldi 7.3.3635.9 (Chromium 134.0.6998.178)`).
///
/// Returns `None` when `--version` prints only a marketing version so callers
/// fall back safely (e.g. CfT Stable) instead of passing `7` as a Chrome
/// milestone.
fn chromium_major_from_fork_version_output(output: &str) -> Option<u32> {
    for marker in ["Chromium/", "Chromium ", "Chrome/", "Chrome "] {
        if let Some((_, rest)) = output.split_once(marker) {
            let token = rest
                .split_whitespace()
                .next()
                .map(|word| word.trim_matches(|ch: char| !ch.is_ascii_digit() && ch != '.'));
            if let Some(major) = token.and_then(major_version)
                && major >= FORK_CHROMIUM_MILESTONE_FLOOR
            {
                return Some(major);
            }
        }
    }
    None
}

fn parse_version_output(text: &str, format: VersionFormat) -> Option<u32> {
    match format {
        VersionFormat::EmbeddedChromiumOnly => chromium_major_from_fork_version_output(text),
        VersionFormat::AllowTwoPart => major_version(text).or_else(|| two_part_major(text)),
        VersionFormat::ThreePartOnly => major_version(text),
    }
}

/// The major version `binary --version` prints, `None` when it prints none.
///
/// # Errors
///
/// When the program cannot be started, or has not ended within `timeout`
/// ([`std::io::ErrorKind::TimedOut`]; the program is then killed).
pub async fn version_flag_major(binary: &Path, timeout: Duration) -> std::io::Result<Option<u32>> {
    version_flag_major_for(binary, timeout, VersionFormat::ThreePartOnly).await
}

/// Like [`version_flag_major`], parsing `--version` output according to `format`.
pub(crate) async fn version_flag_major_for(
    binary: &Path,
    timeout: Duration,
    format: VersionFormat,
) -> std::io::Result<Option<u32>> {
    let run = Command::new(binary)
        .arg("--version")
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(timeout, run)
        .await
        .map_err(|_elapsed| {
            std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("no answer within {timeout:?}"),
            )
        })??;
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(parse_version_output(&text, format))
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct VersionCacheKey {
    path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
    format: VersionFormat,
}

fn version_cache() -> &'static Mutex<HashMap<VersionCacheKey, Option<u32>>> {
    static CACHE: OnceLock<Mutex<HashMap<VersionCacheKey, Option<u32>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key_from_metadata(
    binary: &Path,
    meta: &std::fs::Metadata,
    format: VersionFormat,
) -> VersionCacheKey {
    let modified = match meta.modified() {
        Ok(time) => Some(time),
        Err(error) => {
            tracing::debug!(%error, path = %binary.display(), "could not read mtime for version cache");
            None
        }
    };
    VersionCacheKey {
        path: binary.to_path_buf(),
        modified,
        len: meta.len(),
        format,
    }
}

async fn cache_key_for(binary: &Path, format: VersionFormat) -> Option<VersionCacheKey> {
    let meta = match tokio::fs::metadata(binary).await {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::debug!(%error, path = %binary.display(), "could not stat binary for version cache");
            return None;
        }
    };
    Some(key_from_metadata(binary, &meta, format))
}

fn cached_entry(key: Option<&VersionCacheKey>) -> Option<Option<u32>> {
    let key = key?;
    crate::common::poison::locked(version_cache())
        .get(key)
        .copied()
}

fn store_cached_entry(key: Option<VersionCacheKey>, major: Option<u32>) {
    if let Some(key) = key {
        crate::common::poison::locked(version_cache()).insert(key, major);
    }
}

/// Synchronously reads the Chromium major version of `binary`, preferring static
/// metadata (`Info.plist`, version directories) and falling back to a cached
/// `--version` probe on Unix executables outside macOS `.app` bundles.
pub(crate) fn binary_major_sync(binary: &Path) -> Option<u32> {
    if let Some(browser) = infer_fork_from_path(binary) {
        return binary_major_for_sync(binary, browser);
    }
    if let Some(major) = major_without_running(binary) {
        return Some(major);
    }
    if is_macos_bundle_binary(binary) {
        return None;
    }
    probe_version_flag_sync(binary, VersionFormat::ThreePartOnly)
}

/// Synchronously reads the major version of `binary` for `browser`, preferring
/// static metadata and avoiding marketing-version leakage for Vivaldi/Opera.
pub(crate) fn binary_major_for_sync(binary: &Path, browser: Browser) -> Option<u32> {
    if let Some(major) = major_without_running_for(binary, browser) {
        return Some(major);
    }
    if is_macos_bundle_binary(binary) || browser == Browser::Safari {
        return None;
    }
    let format = if uses_marketing_version(browser) {
        VersionFormat::EmbeddedChromiumOnly
    } else if browser == Browser::Firefox {
        VersionFormat::AllowTwoPart
    } else {
        VersionFormat::ThreePartOnly
    };
    probe_version_flag_sync(binary, format)
}

#[cfg(windows)]
fn probe_version_flag_sync(_binary: &Path, _format: VersionFormat) -> Option<u32> {
    // Windows Chrome/Edge print nothing to stdout on `--version` and are
    // already read from their sibling version folder above.
    None
}

#[cfg(not(windows))]
fn probe_version_flag_sync(binary: &Path, format: VersionFormat) -> Option<u32> {
    let meta = match std::fs::metadata(binary) {
        Ok(meta) if meta.is_file() => meta,
        _ => return None,
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if meta.permissions().mode() & 0o111 == 0 {
            return None;
        }
    }
    let key = key_from_metadata(binary, &meta, format);
    if let Some(cached) = cached_entry(Some(&key)) {
        return cached;
    }
    match run_version_flag_sync(binary, VERSION_TIMEOUT) {
        Ok(Some(text)) => {
            let parsed = parse_version_output(&text, format);
            store_cached_entry(Some(key), parsed);
            parsed
        }
        Ok(None) => {
            tracing::debug!(
                path = %binary.display(),
                timeout = ?VERSION_TIMEOUT,
                "timed out querying --version"
            );
            None
        }
        Err(error) => {
            tracing::debug!(%error, path = %binary.display(), "could not query --version");
            None
        }
    }
}

#[cfg(not(windows))]
fn run_version_flag_sync(binary: &Path, timeout: Duration) -> std::io::Result<Option<String>> {
    use std::io::Read as _;
    use std::process::Stdio;

    let mut child = std::process::Command::new(binary)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if child.try_wait()?.is_some() {
            let mut stdout = Vec::new();
            if let Some(mut pipe) = child.stdout.take() {
                let _ = pipe.read_to_end(&mut stdout);
            }
            return Ok(Some(String::from_utf8_lossy(&stdout).into_owned()));
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The major version of the program at `binary`, or `None` when it cannot be
/// told.
///
/// Reads static metadata first (Windows product version, macOS `Info.plist`, or
/// Windows version folders) before falling back to `binary --version`.
/// Successful `--version` subprocess results are cached in-process keyed by
/// `(path, mtime, len)` so repeated launches do not re-spawn `chrome --version`
/// / `chromedriver --version`.
pub async fn binary_major(binary: &Path) -> Option<u32> {
    if let Some(browser) = infer_fork_from_path(binary) {
        return binary_major_for(binary, browser).await;
    }
    if cfg!(windows)
        && let Some(major) = windows_product_major(binary).await
    {
        return Some(major);
    }
    let key = cache_key_for(binary, VersionFormat::ThreePartOnly).await;
    if let Some(Some(major)) = cached_entry(key.as_ref()) {
        return Some(major);
    }
    let owned = binary.to_path_buf();
    match tokio::task::spawn_blocking(move || major_without_running(&owned)).await {
        Ok(Some(major)) => return Some(major),
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(%error, path = %binary.display(), "major_without_running task failed");
        }
    }
    match version_flag_major(binary, VERSION_TIMEOUT).await {
        Ok(major) => {
            if major.is_some() {
                store_cached_entry(key, major);
            }
            major
        }
        Err(error) => {
            tracing::debug!(%error, path = %binary.display(), "could not query --version");
            None
        }
    }
}

/// The major version of `binary` for `browser`, or `None` when it cannot be
/// determined.
///
/// Reads static metadata first (Windows product version, macOS `Info.plist`, or
/// Windows version folders) before falling back to `binary --version`. For
/// Vivaldi and Opera, resolves the embedded Chromium milestone from framework
/// or manifest metadata (or an explicit `Chromium`/`Chrome` token in
/// `--version` output) so marketing versions such as `7.x` or `117.x` are never
/// mistaken for Chromium milestones. Accepts two-part versions (`148.0`,
/// `26.2`) for Firefox and Safari, and never invokes `Safari --version` (which
/// launches the app on macOS).
pub async fn binary_major_for(binary: &Path, browser: Browser) -> Option<u32> {
    if uses_marketing_version(browser) {
        return probe_marketing_fork_major(binary, browser).await;
    }
    if cfg!(windows)
        && let Some(major) = windows_product_major(binary).await
    {
        return Some(major);
    }
    let owned = binary.to_path_buf();
    match tokio::task::spawn_blocking(move || major_without_running_for(&owned, browser)).await {
        Ok(Some(major)) => return Some(major),
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(%error, path = %binary.display(), "major_without_running task failed");
        }
    }
    if browser == Browser::Safari {
        return None;
    }
    let format = if browser == Browser::Firefox {
        VersionFormat::AllowTwoPart
    } else {
        VersionFormat::ThreePartOnly
    };
    probe_flag_cached_async(binary, browser, format, "could not query --version").await
}

async fn probe_marketing_fork_major(binary: &Path, browser: Browser) -> Option<u32> {
    let owned = binary.to_path_buf();
    match tokio::task::spawn_blocking(move || major_without_running_for(&owned, browser)).await {
        Ok(Some(major)) => return Some(major),
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(%error, path = %binary.display(), %browser, "major_without_running_for task failed");
        }
    }
    probe_flag_cached_async(
        binary,
        browser,
        VersionFormat::EmbeddedChromiumOnly,
        "could not query --version",
    )
    .await
}

/// The major version of a WebDriver `binary` (such as `chromedriver`,
/// `uc_driver`, `msedgedriver`, or `geckodriver`) for `browser`, or `None`
/// when it cannot be determined.
///
/// Unlike [`binary_major_for`], this probes the driver binary directly and
/// never applies browser-bundle marketing-version filters for Chromium forks
/// such as Vivaldi or Opera (`chromedriver --version` prints
/// `ChromeDriver <major>.<minor>.<build>.<patch>` directly). Accepts two-part
/// versions (`0.36`) for `geckodriver` (`Browser::Firefox`), requires
/// three-part versions for Chromium and Edge drivers, and returns `None` for
/// Safari (`safaridriver` has no milestone to match).
pub async fn driver_major_for(binary: &Path, browser: Browser) -> Option<u32> {
    if browser == Browser::Safari {
        return None;
    }
    let format = if browser == Browser::Firefox {
        VersionFormat::AllowTwoPart
    } else {
        VersionFormat::ThreePartOnly
    };
    probe_flag_cached_async(binary, browser, format, "could not query driver --version").await
}

async fn probe_flag_cached_async(
    binary: &Path,
    browser: Browser,
    format: VersionFormat,
    error_message: &'static str,
) -> Option<u32> {
    let key = cache_key_for(binary, format).await;
    if let Some(Some(major)) = cached_entry(key.as_ref()) {
        return Some(major);
    }
    match version_flag_major_for(binary, VERSION_TIMEOUT, format).await {
        Ok(major) => {
            if major.is_some() {
                store_cached_entry(key, major);
            }
            major
        }
        Err(error) => {
            tracing::debug!(%error, path = %binary.display(), %browser, "{error_message}");
            None
        }
    }
}

/// The product version Windows records in the program file itself: the browser
/// that really starts. While an update waits for a restart, its folder is
/// already there but `chrome.exe` is still the old one. Read through
/// PowerShell, given the path in a variable so it is never parsed as code.
async fn windows_product_major(binary: &Path) -> Option<u32> {
    let timed = tokio::time::timeout(
        VERSION_TIMEOUT,
        Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-Item -LiteralPath $env:SB_VERSION_OF).VersionInfo.ProductVersion",
            ])
            .env("SB_VERSION_OF", binary)
            .kill_on_drop(true)
            .output(),
    )
    .await;
    let output = match timed {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => {
            tracing::debug!(%error, path = %binary.display(), "powershell product version query failed");
            return None;
        }
        Err(_elapsed) => {
            tracing::debug!(path = %binary.display(), "powershell product version query timed out");
            return None;
        }
    };
    major_version(&String::from_utf8_lossy(&output.stdout))
}
