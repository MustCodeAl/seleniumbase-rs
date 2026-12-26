//! Telling whether a chromedriver can drive the installed Chrome.
//!
//! A chromedriver only drives the Chrome of its own major version. Pairing a
//! driver 151 with a Chrome 155 does not crash; every session just fails with
//! "session not created", which looks like a broken driver. The launcher reads
//! both versions with `--version`, and [`fit`] says whether they agree so a
//! stale driver is replaced instead of reused.
//!
//! # Examples
//!
//! ```
//! use seleniumbase_rs::browser::driver_version::{fit, major_version, Fit};
//!
//! let driver = major_version("ChromeDriver 151.0.7922.71 (ef35003457e9-refs/branch-heads)");
//! let browser = major_version("Google Chrome 155.0.8059.40 ");
//! assert_eq!(fit(driver, browser), Fit::Mismatch { driver: 151, browser: 155 });
//! ```

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use crate::base::kind::Browser;
use tokio::process::Command;

/// How long a `--version` query may take.
///
/// Both programs answer at once. The limit covers a first run on macOS, where
/// the system checks a freshly downloaded binary before it starts.
pub(crate) const VERSION_TIMEOUT: Duration = Duration::from_secs(10);

/// Whether a driver and a browser can work together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Fit {
    /// Both have the same major version.
    Matches,
    /// Both versions are known and differ.
    Mismatch {
        /// The driver's major version.
        driver: u32,
        /// The browser's major version.
        browser: u32,
    },
    /// At least one version could not be read, so nothing can be said.
    Unknown,
}

/// The major version in the output of `--version`, such as `155` from
/// `Google Chrome 155.0.8059.40` or `ChromeDriver 155.0.8059.40 (cfaadc5...)`.
///
/// The first word that looks like a version (at least three dot-separated
/// numbers) counts.
#[must_use]
pub fn major_version(output: &str) -> Option<u32> {
    crate::base::options::parse_chromium_major(output)
}

/// Compares the major versions of a driver and a browser.
#[must_use]
pub fn fit(driver: Option<u32>, browser: Option<u32>) -> Fit {
    match (driver, browser) {
        (Some(driver), Some(browser)) if driver == browser => Fit::Matches,
        (Some(driver), Some(browser)) => Fit::Mismatch { driver, browser },
        _ => Fit::Unknown,
    }
}

/// The major version of the program at `binary`, read from files only, without
/// starting it; `None` when the files do not tell.
///
/// The `Info.plist` of the macOS app bundle the program is in comes first
/// (`Google Chrome.app/Contents/MacOS/Google Chrome` has its version in
/// `Google Chrome.app/Contents/Info.plist`), then the version folder beside the
/// program that [`binary_major`] also reads. For Vivaldi and Opera bundles/installs
/// whose outer metadata records a marketing version (`7.x` or `117.x`) instead of
/// the underlying Chromium milestone, embedded framework metadata is checked first
/// so callers never mistake a marketing major for a Chromium milestone.
/// Reading a file takes well under a millisecond, where starting Chrome to ask it
/// takes tens of milliseconds, so a shell prompt (`sbrs prompt`) asks this first.
#[must_use]
pub fn major_without_running(binary: &Path) -> Option<u32> {
    if let Some(browser) = infer_fork_from_path(binary) {
        return major_without_running_for(binary, browser);
    }
    major_from_bundle(binary).or_else(|| major_from_install_dir(binary))
}

/// The major version of `binary` for `browser`, read from static metadata files
/// only without launching the program.
///
/// For Vivaldi and Opera (whose outer `Info.plist` / install folder carries a
/// marketing version such as `7.x` or `117.x` rather than the embedded Chromium
/// milestone), resolves the embedded Chromium major from the macOS framework
/// bundle (`Vivaldi Framework.framework` / `Opera Framework.framework`) or from
/// a Chromium manifest/metadata file beside the binary, returning `None` when
/// only a marketing version is present.
#[must_use]
pub fn major_without_running_for(binary: &Path, browser: Browser) -> Option<u32> {
    if uses_marketing_version(browser) {
        return embedded_chromium_major_from_bundle(binary, browser)
            .or_else(|| embedded_chromium_major_from_install_dir(binary));
    }
    major_from_bundle(binary).or_else(|| major_from_install_dir(binary))
}

/// Whether `browser` ships an independent marketing version (`7.x` for Vivaldi,
/// `117.x`/`139.x` for Opera) distinct from its embedded Chromium milestone.
const fn uses_marketing_version(browser: Browser) -> bool {
    matches!(browser, Browser::Vivaldi | Browser::Opera)
}

/// Minimum major version considered a plausible modern Chromium milestone when
/// scanning Vivaldi/Opera framework folders or `--version` output.
const FORK_CHROMIUM_MILESTONE_FLOOR: u32 = 100;

/// Detects Vivaldi or Opera from a binary path so path-only callers (such as
/// [`major_without_running`] and [`binary_major`]) avoid returning marketing
/// versions when given a Vivaldi or Opera bundle/executable path.
fn infer_fork_from_path(binary: &Path) -> Option<Browser> {
    let lower_name = binary
        .file_name()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase);
    if let Some(name) = lower_name.as_deref() {
        let stem = name.strip_suffix(".exe").unwrap_or(name);
        if stem == "vivaldi" || stem == "vivaldi-bin" || stem.starts_with("vivaldi-") {
            return Some(Browser::Vivaldi);
        }
        if stem == "opera" || stem == "opera-stable" || stem.starts_with("opera-") {
            return Some(Browser::Opera);
        }
    }
    for component in binary.components() {
        let Some(text) = component.as_os_str().to_str() else {
            continue;
        };
        let lower = text.to_ascii_lowercase();
        if lower.starts_with("vivaldi") && lower.ends_with(".app") {
            return Some(Browser::Vivaldi);
        }
        if lower.starts_with("opera") && lower.ends_with(".app") {
            return Some(Browser::Opera);
        }
    }
    None
}

/// Reads an `Info.plist` file up to `MAX_PLIST_BYTES`.
fn read_plist_file(plist_path: &Path) -> Option<String> {
    let file = match std::fs::File::open(plist_path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::debug!(%error, path = %plist_path.display(), "could not open Info.plist");
            return None;
        }
    };
    let mut plist = String::new();
    if let Err(error) = file
        .take(crate::base::options::MAX_PLIST_BYTES)
        .read_to_string(&mut plist)
    {
        tracing::debug!(%error, path = %plist_path.display(), "could not read Info.plist");
        return None;
    }
    Some(plist)
}

/// Returns the macOS app bundle `Contents/` directory when `binary` lives in
/// `<App>.app/Contents/MacOS/<executable>`.
fn bundle_contents_dir(binary: &Path) -> Option<&Path> {
    let macos = binary.parent()?;
    let contents = macos.parent()?;
    (macos.file_name() == Some(OsStr::new("MacOS"))
        && contents.file_name() == Some(OsStr::new("Contents")))
    .then_some(contents)
}

/// The major version in the `Info.plist` of the macOS app bundle whose
/// `Contents/MacOS/` folder holds `binary`.
fn major_from_bundle(binary: &Path) -> Option<u32> {
    let contents = bundle_contents_dir(binary)?;
    let plist = read_plist_file(&contents.join("Info.plist"))?;
    bundle_major_version(plist_string(&plist, "CFBundleShortVersionString")?)
}

/// Resolves the embedded Chromium major version for a Vivaldi or Opera macOS
/// app bundle (`Contents/Frameworks/<Name> Framework.framework/Versions/...`
/// and `Contents/Versions/<chromium-version>/...`).
///
/// Never falls back to the outer bundle's marketing `CFBundleShortVersionString`.
fn embedded_chromium_major_from_bundle(binary: &Path, browser: Browser) -> Option<u32> {
    let contents = bundle_contents_dir(binary)?;
    let outer_marketing = read_plist_file(&contents.join("Info.plist")).and_then(|plist| {
        plist_string(&plist, "CFBundleShortVersionString").and_then(major_version)
    });
    let framework_names: &[&str] = match browser {
        Browser::Vivaldi => &["Vivaldi Framework.framework"],
        Browser::Opera => &["Opera Framework.framework"],
        _ => return None,
    };

    for framework_name in framework_names {
        let versions_dir = contents
            .join("Frameworks")
            .join(framework_name)
            .join("Versions");
        if let Some(major) = chromium_major_from_framework_versions(&versions_dir, outer_marketing)
        {
            return Some(major);
        }
    }

    // Opera also packages frameworks under `Contents/Versions/<version>/Opera Framework.framework`.
    let versions_dir = contents.join("Versions");
    chromium_major_from_contents_versions(&versions_dir, framework_names, outer_marketing)
}

/// Inspects `<Framework>.framework/Versions/` (checking `Current` first, then
/// newest versioned subdirectory) for an embedded Chromium milestone.
fn chromium_major_from_framework_versions(
    versions_dir: &Path,
    outer_marketing: Option<u32>,
) -> Option<u32> {
    let current = versions_dir.join("Current");
    if let Some(major) = chromium_major_from_framework_version_dir(&current, outer_marketing) {
        return Some(major);
    }
    let mut dirs = sorted_version_subdirs(versions_dir);
    dirs.reverse();
    for (parts, dir_path) in dirs {
        if let Some(major) = chromium_major_from_framework_version_dir(&dir_path, outer_marketing) {
            return Some(major);
        }
        if is_distinct_chromium_major(parts[0], outer_marketing) {
            return Some(parts[0]);
        }
    }
    None
}

/// Inspects `Contents/Versions/<version>/<Framework>.framework` entries.
fn chromium_major_from_contents_versions(
    versions_dir: &Path,
    framework_names: &[&str],
    outer_marketing: Option<u32>,
) -> Option<u32> {
    let mut dirs = sorted_version_subdirs(versions_dir);
    dirs.reverse();
    for (parts, dir_path) in dirs {
        for framework_name in framework_names {
            let fw_dir = dir_path.join(framework_name);
            if let Some(major) = chromium_major_from_framework_version_dir(&fw_dir, outer_marketing)
            {
                return Some(major);
            }
            if fw_dir.is_dir() && is_distinct_chromium_major(parts[0], outer_marketing) {
                return Some(parts[0]);
            }
        }
    }
    None
}

/// Reads embedded Chromium version metadata from a framework version directory
/// (`Resources/Info.plist`, `Info.plist`, or resolved symlink directory name).
fn chromium_major_from_framework_version_dir(
    dir: &Path,
    outer_marketing: Option<u32>,
) -> Option<u32> {
    if !dir.is_dir() {
        return None;
    }
    for rel in ["Resources/Info.plist", "Info.plist"] {
        if let Some(plist) = read_plist_file(&dir.join(rel)) {
            for key in [
                "ChromiumVersion",
                "CFBundleShortVersionString",
                "CFBundleVersion",
            ] {
                if let Some(raw) = plist_string(&plist, key)
                    && let Some(major) = major_version(raw)
                    && is_distinct_chromium_major(major, outer_marketing)
                {
                    return Some(major);
                }
            }
        }
    }
    // Check canonicalized folder name (resolves `Current -> 134.0.6998.178`).
    let resolved = match std::fs::canonicalize(dir) {
        Ok(path) => path,
        Err(error) => {
            tracing::debug!(%error, dir = %dir.display(), "could not canonicalize framework version dir");
            dir.to_path_buf()
        }
    };
    resolved
        .file_name()
        .and_then(OsStr::to_str)
        .and_then(version_parts)
        .map(|parts| parts[0])
        .filter(|&major| is_distinct_chromium_major(major, outer_marketing))
}

/// Returns `true` when `major` looks like a Chromium milestone rather than a
/// browser's own marketing version (e.g. Vivaldi `7` or Opera `117` matching
/// the outer bundle's marketing major).
fn is_distinct_chromium_major(major: u32, outer_marketing: Option<u32>) -> bool {
    major >= FORK_CHROMIUM_MILESTONE_FLOOR && outer_marketing != Some(major)
}

/// Resolves embedded Chromium version metadata for Windows/Linux Vivaldi/Opera
/// install directories without mistaking the marketing folder (`7.3.3635.9` or
/// `117.0.5408.53`) for Chromium's milestone.
fn embedded_chromium_major_from_install_dir(binary: &Path) -> Option<u32> {
    let parent = binary.parent()?;
    if let Some(major) = chromium_major_from_manifests_in(parent, None) {
        return Some(major);
    }
    let mut subdirs = sorted_version_subdirs(parent);
    let update_waiting = binary
        .file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| binary.with_file_name(format!("new_{name}")).exists());
    if update_waiting && subdirs.len() > 1 {
        subdirs.pop();
    }
    subdirs.reverse();
    for (parts, dir_path) in subdirs {
        if let Some(major) = chromium_major_from_manifests_in(&dir_path, Some(parts[0])) {
            return Some(major);
        }
    }
    None
}

/// Looks for a `<M.m.b.p>.manifest` file in `dir` whose version represents an
/// embedded Chromium build (major >= `FORK_CHROMIUM_MILESTONE_FLOOR` and
/// distinct from `outer_marketing`).
fn chromium_major_from_manifests_in(dir: &Path, outer_marketing: Option<u32>) -> Option<u32> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::debug!(%error, dir = %dir.display(), "could not read manifest directory");
            return None;
        }
    };
    let mut versions: Vec<[u32; 4]> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name();
            let stem = name.to_str()?.strip_suffix(".manifest")?;
            let parts = version_parts(stem)?;
            is_distinct_chromium_major(parts[0], outer_marketing).then_some(parts)
        })
        .collect();
    versions.sort_unstable();
    versions.last().map(|parts| parts[0])
}

/// Lists direct subdirectories of `dir` whose names are four-part version
/// strings (`M.m.b.p`), sorted ascending.
fn sorted_version_subdirs(dir: &Path) -> Vec<([u32; 4], PathBuf)> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            tracing::debug!(%error, dir = %dir.display(), "could not read version directory");
            return Vec::new();
        }
    };
    let mut dirs: Vec<([u32; 4], PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let parts = entry.file_name().to_str().and_then(version_parts)?;
            Some((parts, entry.path()))
        })
        .collect();
    dirs.sort_unstable_by_key(|(parts, _)| *parts);
    dirs
}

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

/// Parses a bare version string from an app bundle's `Info.plist` (such as
/// `159.0.8154.59`, `148.0`, or `26.2`), where two or more numeric parts are valid.
fn bundle_major_version(value: &str) -> Option<u32> {
    major_version(value).or_else(|| two_part_major(value))
}

/// Parses a two-part numeric version token (`148.0`, `26.2`) for browsers whose
/// `--version` or bundle metadata omits a patch number (Firefox, Safari).
pub(crate) fn two_part_major(output: &str) -> Option<u32> {
    output.split_whitespace().find_map(|word| {
        let mut parts = word.split('.');
        let major = parts.next()?.parse::<u32>().ok()?;
        let minor = parts.next()?;
        let numeric =
            |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
        (parts.next().is_none() && numeric(minor)).then_some(major)
    })
}

/// The `<string>` that follows `<key>key</key>` in an XML property list.
fn plist_string<'a>(plist: &'a str, key: &str) -> Option<&'a str> {
    let marker = format!("<key>{key}</key>");
    let after = &plist[plist.find(&marker)? + marker.len()..];
    let value = after.trim_start().strip_prefix("<string>")?;
    Some(value[..value.find("</string>")?].trim())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum VersionFormat {
    ThreePartOnly,
    AllowTwoPart,
    EmbeddedChromiumOnly,
}

/// The major version `binary --version` prints, `None` when it prints none.
///
/// # Errors
///
/// When the program cannot be started, or has not ended within `timeout`
/// ([`std::io::ErrorKind::TimedOut`]; the program is then killed).
pub async fn version_flag_major(binary: &Path, timeout: Duration) -> std::io::Result<Option<u32>> {
    version_flag_major_inner(binary, timeout, VersionFormat::ThreePartOnly).await
}

/// Like [`version_flag_major`], optionally accepting two-part `M.N` version strings
/// for browsers such as Firefox (`Mozilla Firefox 148.0`) and Safari.
pub(crate) async fn version_flag_major_for(
    binary: &Path,
    timeout: Duration,
    allow_two_part: bool,
) -> std::io::Result<Option<u32>> {
    let format = if allow_two_part {
        VersionFormat::AllowTwoPart
    } else {
        VersionFormat::ThreePartOnly
    };
    version_flag_major_inner(binary, timeout, format).await
}

async fn version_flag_major_inner(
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
    Ok(match format {
        VersionFormat::EmbeddedChromiumOnly => chromium_major_from_fork_version_output(&text),
        VersionFormat::AllowTwoPart => major_version(&text).or_else(|| two_part_major(&text)),
        VersionFormat::ThreePartOnly => major_version(&text),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct VersionCacheKey {
    path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
    format: VersionFormat,
}

fn version_cache() -> &'static Mutex<HashMap<VersionCacheKey, u32>> {
    static CACHE: OnceLock<Mutex<HashMap<VersionCacheKey, u32>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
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
    let modified = match meta.modified() {
        Ok(time) => Some(time),
        Err(error) => {
            tracing::debug!(%error, path = %binary.display(), "could not read mtime for version cache");
            None
        }
    };
    Some(VersionCacheKey {
        path: binary.to_path_buf(),
        modified,
        len: meta.len(),
        format,
    })
}

fn cached_major(key: Option<&VersionCacheKey>) -> Option<u32> {
    let key = key?;
    version_cache().lock().ok()?.get(key).copied()
}

fn store_cached_major(key: Option<VersionCacheKey>, major: Option<u32>) {
    if let (Some(key), Some(major)) = (key, major)
        && let Ok(mut guard) = version_cache().lock()
    {
        guard.insert(key, major);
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
    if let Some(major) = cached_major(key.as_ref()) {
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
    let major = match version_flag_major(binary, VERSION_TIMEOUT).await {
        Ok(major) => major,
        Err(error) => {
            tracing::debug!(%error, path = %binary.display(), "could not query --version");
            None
        }
    };
    store_cached_major(key, major);
    major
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
        let owned = binary.to_path_buf();
        match tokio::task::spawn_blocking(move || major_without_running_for(&owned, browser)).await
        {
            Ok(Some(major)) => return Some(major),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, path = %binary.display(), %browser, "major_without_running_for task failed");
            }
        }
        let key = cache_key_for(binary, VersionFormat::EmbeddedChromiumOnly).await;
        if let Some(major) = cached_major(key.as_ref()) {
            return Some(major);
        }
        let major = match version_flag_major_inner(
            binary,
            VERSION_TIMEOUT,
            VersionFormat::EmbeddedChromiumOnly,
        )
        .await
        {
            Ok(major) => major,
            Err(error) => {
                tracing::debug!(%error, path = %binary.display(), %browser, "could not query --version");
                None
            }
        };
        store_cached_major(key, major);
        return major;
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
    let allow_two_part = matches!(browser, Browser::Firefox);
    let format = if allow_two_part {
        VersionFormat::AllowTwoPart
    } else {
        VersionFormat::ThreePartOnly
    };
    let key = cache_key_for(binary, format).await;
    if let Some(major) = cached_major(key.as_ref()) {
        return Some(major);
    }
    let major = match version_flag_major_for(binary, VERSION_TIMEOUT, allow_two_part).await {
        Ok(major) => major,
        Err(error) => {
            tracing::debug!(%error, path = %binary.display(), %browser, "could not query --version");
            None
        }
    };
    store_cached_major(key, major);
    major
}

/// The product version Windows records in the program file itself: the browser
/// that really starts. While an update waits for a restart, its folder is
/// already there but `chrome.exe` is still the old one. Read through
/// PowerShell, given the path in a variable so it is never parsed as code.
async fn windows_product_major(binary: &Path) -> Option<u32> {
    let output = tokio::time::timeout(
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
    .await
    .ok()?
    .ok()?;
    major_version(&String::from_utf8_lossy(&output.stdout))
}

/// The major version of the newest folder beside `binary` whose name is a
/// whole version such as `154.0.8037.98`. When an update waits for a restart
/// (`new_chrome.exe` beside `chrome.exe`), the newest folder is the update's,
/// so the one before it counts.
fn major_from_install_dir(binary: &Path) -> Option<u32> {
    let parent = binary.parent()?;
    let entries = match std::fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::debug!(%error, dir = %parent.display(), "could not read install directory");
            return None;
        }
    };
    let mut versions: Vec<[u32; 4]> = entries
        .filter_map(|entry| match entry {
            Ok(entry) => Some(entry),
            Err(error) => {
                tracing::debug!(%error, dir = %parent.display(), "could not read install directory entry");
                None
            }
        })
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().to_str().and_then(version_parts))
        .collect();
    versions.sort_unstable();
    let update_waiting = binary
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| binary.with_file_name(format!("new_{name}")).exists());
    let newest = versions.len().checked_sub(1)?;
    let index = if update_waiting {
        newest.saturating_sub(1)
    } else {
        newest
    };
    versions.get(index).map(|parts| parts[0])
}

/// The four numbers of a folder name like `154.0.8037.98`, and nothing else.
fn version_parts(name: &str) -> Option<[u32; 4]> {
    let mut parts = [0_u32; 4];
    let mut count = 0;
    for part in name.split('.') {
        if count == parts.len() || part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        parts[count] = part.parse().ok()?;
        count += 1;
    }
    (count == parts.len()).then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_major_version_is_read_from_real_output() {
        let cases = [
            ("Google Chrome 155.0.8059.40 \n", Some(155)),
            (
                "ChromeDriver 155.0.8059.40 (cfaadc5a132d-refs/branch-heads/8059@{#936})",
                Some(155),
            ),
            (
                "Chromium 120.0.6099.224 built on Debian 12.5, running on Debian 12.5",
                Some(120),
            ),
            ("Google Chrome for Testing 156.0.8100.0", Some(156)),
            ("Google Chrome", None),
            ("", None),
            ("version 12 of 3.4", None),
            ("1.2", None),
            ("x.155.0.1", None),
        ];
        for (text, expected) in cases {
            assert_eq!(major_version(text), expected, "{text:?}");
        }
    }

    #[test]
    fn fit_needs_both_versions_to_judge() {
        assert_eq!(fit(Some(155), Some(155)), Fit::Matches);
        assert_eq!(
            fit(Some(151), Some(155)),
            Fit::Mismatch {
                driver: 151,
                browser: 155
            }
        );
        assert_eq!(fit(None, Some(155)), Fit::Unknown);
        assert_eq!(fit(Some(155), None), Fit::Unknown);
        assert_eq!(fit(None, None), Fit::Unknown);
    }

    #[cfg(unix)]
    fn stand_in(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        // The first run of a freshly written script can be slow on macOS.
        let _ = std::process::Command::new(&path).arg("--version").output();
        path
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_that_prints_a_version_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let driver = stand_in(
            dir.path(),
            "driver",
            "echo 'ChromeDriver 155.0.8059.40 (abc)'",
        );
        assert_eq!(binary_major(&driver).await, Some(155));
    }

    #[test]
    fn only_whole_four_part_versions_name_an_install_folder() {
        assert_eq!(version_parts("154.0.8037.98"), Some([154, 0, 8037, 98]));
        for name in [
            "154.0.8037",
            "154.0.8037.98.1",
            "v154.0.8037.98",
            "msedgedriver-155.0.4283.45",
            "Locales",
            "1..2.3",
        ] {
            assert_eq!(version_parts(name), None, "{name}");
        }
    }

    /// Chrome on Windows: `chrome.exe --version` prints nothing, and the
    /// version is the name of the folder beside it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_silent_browser_is_known_by_the_newest_version_folder_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let chrome = stand_in(dir.path(), "chrome", "exit 0");
        for folder in ["153.0.7999.12", "154.0.8037.98", "Locales", "SetupMetrics"] {
            std::fs::create_dir(dir.path().join(folder)).unwrap();
        }
        assert_eq!(binary_major(&chrome).await, Some(154));
    }

    /// Chrome on Windows with an update waiting: the 155 folder and
    /// `new_chrome.exe` are there, but `chrome.exe` is still 154.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_waiting_update_does_not_count_until_it_replaces_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let chrome = stand_in(dir.path(), "chrome", "exit 0");
        for folder in ["154.0.8037.98", "155.0.8059.40"] {
            std::fs::create_dir(dir.path().join(folder)).unwrap();
        }
        std::fs::write(dir.path().join("new_chrome"), b"").unwrap();
        assert_eq!(binary_major(&chrome).await, Some(154));
        std::fs::remove_file(dir.path().join("new_chrome")).unwrap();
        assert_eq!(binary_major(&chrome).await, Some(155));
    }

    /// The start of Chrome's own `Info.plist`, with the build number
    /// (`CFBundleVersion`) before the version so the wrong key would show.
    const CHROME_PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleExecutable</key>
	<string>Google Chrome</string>
	<key>CFBundleVersion</key>
	<string>8059.40</string>
	<key>CFBundleShortVersionString</key>
	<string>155.0.8059.40</string>
</dict>
</plist>
"#;

    /// `<dir>/<app>/Contents/MacOS/<name>`, a file that is no program, with
    /// `plist` as the bundle's `Info.plist` when given.
    fn app_bundle(dir: &Path, app: &str, name: &str, plist: Option<&str>) -> std::path::PathBuf {
        let contents = dir.join(app).join("Contents");
        std::fs::create_dir_all(contents.join("MacOS")).unwrap();
        let binary = contents.join("MacOS").join(name);
        std::fs::write(&binary, b"not a program").unwrap();
        if let Some(plist) = plist {
            std::fs::write(contents.join("Info.plist"), plist).unwrap();
        }
        binary
    }

    #[test]
    fn a_macos_app_is_known_by_its_info_plist_without_running_it() {
        let dir = tempfile::tempdir().unwrap();
        let chrome = app_bundle(
            dir.path(),
            "Google Chrome.app",
            "Google Chrome",
            Some(CHROME_PLIST),
        );
        assert_eq!(major_without_running(&chrome), Some(155));

        // Spacing between the key and its value does not matter.
        let spaced = CHROME_PLIST.replace("</key>\n\t<string>155", "</key>\n\n   <string> 155");
        let chromium = app_bundle(dir.path(), "Chromium.app", "Chromium", Some(&spaced));
        assert_eq!(major_without_running(&chromium), Some(155));
    }

    #[test]
    fn files_that_do_not_tell_give_none() {
        let dir = tempfile::tempdir().unwrap();
        // A bundle without an Info.plist, and one without the version key.
        let bare = app_bundle(dir.path(), "Bare.app", "Bare", None);
        assert_eq!(major_without_running(&bare), None);
        let keyless = CHROME_PLIST.replace("CFBundleShortVersionString", "CFBundleName");
        let unnamed = app_bundle(dir.path(), "Unnamed.app", "Unnamed", Some(&keyless));
        assert_eq!(major_without_running(&unnamed), None);
        // A plist next to a program that is not in a bundle's MacOS folder.
        let loose = dir.path().join("loose");
        std::fs::create_dir_all(&loose).unwrap();
        std::fs::write(loose.join("Info.plist"), CHROME_PLIST).unwrap();
        std::fs::write(loose.join("chromedriver"), b"x").unwrap();
        assert_eq!(major_without_running(&loose.join("chromedriver")), None);
        // Nothing there at all.
        assert_eq!(major_without_running(&dir.path().join("missing")), None);
    }

    #[test]
    fn the_version_folder_beside_a_program_is_read_without_running_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("chrome.exe"), b"x").unwrap();
        std::fs::create_dir(dir.path().join("154.0.8037.98")).unwrap();
        assert_eq!(
            major_without_running(&dir.path().join("chrome.exe")),
            Some(154)
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_version_flag_is_read_with_a_time_limit() {
        let dir = tempfile::tempdir().unwrap();
        let limit = Duration::from_secs(5);
        let driver = stand_in(
            dir.path(),
            "driver",
            "echo 'ChromeDriver 155.0.8059.40 (abc)'",
        );
        assert_eq!(version_flag_major(&driver, limit).await.unwrap(), Some(155));
        let silent = stand_in(dir.path(), "silent", "exit 0");
        assert_eq!(version_flag_major(&silent, limit).await.unwrap(), None);
        assert!(
            version_flag_major(&dir.path().join("missing"), limit)
                .await
                .is_err()
        );

        // A program that hangs is given up on, not waited for.
        let slow = stand_in(
            dir.path(),
            "slow",
            r#"if [ -e "$0.hang" ]; then exec sleep 30; fi"#,
        );
        std::fs::write(dir.path().join("slow.hang"), b"").unwrap();
        let error = tokio::time::timeout(
            Duration::from_secs(10),
            version_flag_major(&slow, Duration::from_millis(200)),
        )
        .await
        .expect("version_flag_major timed out before the 30 s hang ended")
        .expect_err("it hangs");
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_with_no_version_or_no_file_gives_none() {
        let dir = tempfile::tempdir().unwrap();
        let silent = stand_in(dir.path(), "silent", "exit 0");
        let noisy = stand_in(dir.path(), "noisy", "echo 'usage: noisy [options]'");
        assert_eq!(binary_major(&silent).await, None);
        assert_eq!(binary_major(&noisy).await, None);
        assert_eq!(binary_major(&dir.path().join("missing")).await, None);
    }

    #[test]
    fn bundle_and_two_part_versions_support_firefox_and_safari() {
        let dir = tempfile::tempdir().unwrap();
        let firefox_bin = dir.path().join("Firefox.app/Contents/MacOS/firefox");
        std::fs::create_dir_all(firefox_bin.parent().unwrap()).unwrap();
        std::fs::write(&firefox_bin, b"").unwrap();
        std::fs::write(
            dir.path().join("Firefox.app/Contents/Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>148.0</string></dict>",
        )
        .unwrap();
        assert_eq!(major_without_running(&firefox_bin), Some(148));
        assert_eq!(two_part_major("Mozilla Firefox 148.0\n"), Some(148));
        assert_eq!(
            two_part_major("Included with Safari 26.2 (21620.1.16.11.6)"),
            Some(26)
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn binary_major_caches_and_invalidates_when_binary_changes() {
        let dir = tempfile::tempdir().unwrap();
        let counter = dir.path().join("invocations");
        let body = format!(
            "echo x >> '{}' && echo 'ChromeDriver 155.0.8059.40 (abc)'",
            counter.display()
        );
        let driver = stand_in(dir.path(), "cached-driver", &body);
        // `stand_in` runs the script once on macOS to warm it; reset the log.
        std::fs::write(&counter, b"").unwrap();

        assert_eq!(binary_major(&driver).await, Some(155));
        assert_eq!(binary_major(&driver).await, Some(155));
        let runs = std::fs::read_to_string(&counter).unwrap().lines().count();
        assert_eq!(runs, 1, "second binary_major hit the metadata cache");

        // Replacing the script changes file size/mtime and invalidates the cache.
        let updated = format!(
            "echo x >> '{}' && echo 'ChromeDriver 156.0.8078.149 (def-updated)'",
            counter.display()
        );
        let driver = stand_in(dir.path(), "cached-driver", &updated);
        std::fs::write(&counter, b"").unwrap();
        assert_eq!(binary_major(&driver).await, Some(156));
        let runs = std::fs::read_to_string(&counter).unwrap().lines().count();
        assert_eq!(runs, 1, "rewritten binary bypassed stale cache entry");
    }

    #[test]
    fn vivaldi_and_opera_macos_bundles_resolve_embedded_chromium_major() {
        let dir = tempfile::tempdir().unwrap();

        // Vivaldi.app: outer Info.plist has marketing version 7.3.3635.9, while
        // the embedded Chromium version lives in Vivaldi Framework.framework.
        let vivaldi = app_bundle(
            dir.path(),
            "Vivaldi.app",
            "Vivaldi",
            Some("<dict><key>CFBundleShortVersionString</key><string>7.3.3635.9</string></dict>"),
        );
        let vivaldi_fw_versions = dir.path().join(
            "Vivaldi.app/Contents/Frameworks/Vivaldi Framework.framework/Versions/134.0.6998.178/Resources",
        );
        std::fs::create_dir_all(&vivaldi_fw_versions).unwrap();
        std::fs::write(
            vivaldi_fw_versions.join("Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>134.0.6998.178</string></dict>",
        )
        .unwrap();
        assert_eq!(
            major_without_running_for(&vivaldi, Browser::Vivaldi),
            Some(134),
            "Vivaldi bundle must resolve Chromium 134, not marketing 7"
        );
        assert_eq!(
            major_without_running(&vivaldi),
            Some(134),
            "generic bundle lookup on Vivaldi.app must not return marketing 7"
        );

        // Vivaldi bundle without embedded Chromium metadata must return None (not 7).
        let vivaldi_bare = app_bundle(
            dir.path(),
            "VivaldiBare.app",
            "Vivaldi",
            Some("<dict><key>CFBundleShortVersionString</key><string>7.3.3635.9</string></dict>"),
        );
        assert_eq!(
            major_without_running_for(&vivaldi_bare, Browser::Vivaldi),
            None
        );

        // Opera.app: outer Info.plist has marketing version 117.0.5408.53, while
        // Opera Framework.framework carries the embedded Chromium milestone 132.
        let opera = app_bundle(
            dir.path(),
            "Opera.app",
            "Opera",
            Some(
                "<dict><key>CFBundleShortVersionString</key><string>117.0.5408.53</string></dict>",
            ),
        );
        let opera_fw_resources = dir.path().join(
            "Opera.app/Contents/Frameworks/Opera Framework.framework/Versions/132.0.6834.160/Resources",
        );
        std::fs::create_dir_all(&opera_fw_resources).unwrap();
        std::fs::write(
            opera_fw_resources.join("Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>132.0.6834.160</string></dict>",
        )
        .unwrap();
        assert_eq!(
            major_without_running_for(&opera, Browser::Opera),
            Some(132),
            "Opera bundle must resolve Chromium 132, not Opera marketing 117"
        );
        assert_eq!(major_without_running(&opera), Some(132));

        // Opera bundle with Contents/Versions/<chromium> layout.
        let opera_alt = app_bundle(
            dir.path(),
            "OperaAlt.app",
            "Opera",
            Some(
                "<dict><key>CFBundleShortVersionString</key><string>118.0.5461.41</string></dict>",
            ),
        );
        std::fs::create_dir_all(
            dir.path()
                .join("OperaAlt.app/Contents/Versions/133.0.6943.98/Opera Framework.framework"),
        )
        .unwrap();
        assert_eq!(
            major_without_running_for(&opera_alt, Browser::Opera),
            Some(133)
        );
    }

    #[test]
    fn vivaldi_and_opera_install_dir_manifest_resolves_chromium_major_over_marketing() {
        let dir = tempfile::tempdir().unwrap();

        // Windows/Linux Vivaldi: marketing folder `7.3.3635.9` sits beside vivaldi.exe,
        // while `7.3.3635.9/7.3.3635.9.manifest` or `chromium_version` or sibling Chromium dir
        // holds the real Chromium milestone.
        let vivaldi_dir = dir.path().join("vivaldi");
        std::fs::create_dir_all(vivaldi_dir.join("7.3.3635.9")).unwrap();
        let vivaldi_bin = vivaldi_dir.join("vivaldi.exe");
        std::fs::write(&vivaldi_bin, b"x").unwrap();
        // Without a real Chromium milestone, marketing `7` must NOT be returned.
        assert_eq!(
            major_without_running_for(&vivaldi_bin, Browser::Vivaldi),
            None
        );

        // When a Chromium version manifest file is present, resolve its Chromium major.
        std::fs::write(
            vivaldi_dir.join("7.3.3635.9/134.0.6998.178.manifest"),
            "<assembly/>",
        )
        .unwrap();
        assert_eq!(
            major_without_running_for(&vivaldi_bin, Browser::Vivaldi),
            Some(134)
        );

        // Opera Windows layout: `117.0.5408.53/` beside `opera.exe`, with a Chromium
        // manifest `132.0.6834.160.manifest` inside the Opera version directory.
        let opera_dir = dir.path().join("opera");
        std::fs::create_dir_all(opera_dir.join("117.0.5408.53")).unwrap();
        let opera_bin = opera_dir.join("opera.exe");
        std::fs::write(&opera_bin, b"x").unwrap();
        std::fs::write(
            opera_dir.join("117.0.5408.53/132.0.6834.160.manifest"),
            "<assembly/>",
        )
        .unwrap();
        assert_eq!(
            major_without_running_for(&opera_bin, Browser::Opera),
            Some(132)
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn vivaldi_and_opera_version_flag_never_returns_marketing_milestone_7() {
        let dir = tempfile::tempdir().unwrap();
        let vivaldi = stand_in(dir.path(), "vivaldi", "echo 'Vivaldi 7.3.3635.9 stable'");
        assert_eq!(
            binary_major_for(&vivaldi, Browser::Vivaldi).await,
            None,
            "marketing version 7 from `vivaldi --version` must not be treated as Chromium milestone 7"
        );

        let vivaldi_with_chromium = stand_in(
            dir.path(),
            "vivaldi-chr",
            "echo 'Vivaldi 7.3.3635.9 (Chromium 134.0.6998.178)'",
        );
        assert_eq!(
            binary_major_for(&vivaldi_with_chromium, Browser::Vivaldi).await,
            Some(134)
        );

        let opera = stand_in(dir.path(), "opera", "echo '117.0.5408.53'");
        // Plain `opera --version` reports Opera's own version (117), unless Chromium is named.
        assert_eq!(binary_major_for(&opera, Browser::Opera).await, None);

        let opera_with_chromium = stand_in(
            dir.path(),
            "opera-chr",
            "echo 'Opera 117.0.5408.53 (Chromium 132.0.6834.160)'",
        );
        assert_eq!(
            binary_major_for(&opera_with_chromium, Browser::Opera).await,
            Some(132)
        );
    }
}
