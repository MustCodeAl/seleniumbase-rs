//! Chrome's mobile device emulation.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fmt;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::base::kind::Browser;
use crate::error::SeleniumBaseError;

/// The offline fallback user agent a phone-emulating session reports when no
/// explicit user agent is given and no installed Chromium binary version can be
/// detected: Chrome on Android in its frozen format (release 10, model `K`).
///
/// When an installed Chromium browser is detected, mobile emulation builds the
/// matching user agent dynamically via [`mobile_user_agent_for_major`] so
/// sessions automatically track the latest installed browser version instead of
/// pinning to a stale release.
pub const MOBILE_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Mobile Safari/537.36";

/// Builds the default Android Chrome mobile user agent string for Chromium
/// `major` (for example `160` produces
/// `... Chrome/160.0.0.0 Mobile Safari/537.36`).
///
/// Uses Chromium's frozen Android UA format (`Linux; Android 10; K`) so mobile
/// emulation automatically tracks whichever Chromium major version is installed
/// on the host rather than lagging behind a hardcoded release.
#[must_use]
pub fn mobile_user_agent_for_major(major: u32) -> String {
    format!(
        "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) \
         Chrome/{major}.0.0.0 Mobile Safari/537.36"
    )
}

/// Resolves the default mobile user agent for the Chromium executable at
/// `binary`, reading its installed major version when available and falling
/// back to [`MOBILE_USER_AGENT`] when no binary or version can be determined.
#[must_use]
pub fn mobile_user_agent_for_binary(binary: Option<&Path>) -> String {
    binary
        .and_then(chromium_major_from_binary)
        .map_or_else(|| MOBILE_USER_AGENT.to_owned(), mobile_user_agent_for_major)
}

/// Resolves a system Chrome/Chromium binary without depending on `undetected`.
fn locate_system_chrome() -> Option<PathBuf> {
    for var in ["CHROME_BIN", "CHROMIUM_BIN"] {
        if let Ok(path) = std::env::var(var)
            && !path.trim().is_empty()
        {
            let candidate = PathBuf::from(path);
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    crate::base::binaries::locate(Browser::Chrome)
        .or_else(|| crate::base::binaries::locate(Browser::Chromium))
}

/// Resolves the default mobile user agent for the detected system Chromium
/// installation, falling back to [`MOBILE_USER_AGENT`] when no browser binary
/// or major version is found.
#[must_use]
pub fn default_mobile_user_agent() -> String {
    let detected = locate_system_chrome();
    mobile_user_agent_for_binary(detected.as_deref())
}

/// Resolves the default mobile user agent for `browser` (honoring
/// `explicit_binary` when provided, else locating `browser`), falling back to
/// [`MOBILE_USER_AGENT`] when no binary or Chromium version can be determined.
pub(crate) fn mobile_user_agent_for_browser(
    browser: Browser,
    explicit_binary: Option<&Path>,
) -> String {
    if let Some(binary) = explicit_binary {
        return mobile_user_agent_for_binary_of(browser, Some(binary));
    }
    let detected = match browser {
        Browser::Chrome => locate_system_chrome(),
        other if other.is_chromium_based() => crate::base::binaries::locate(other),
        _ => None,
    };
    mobile_user_agent_for_binary_of(browser, detected.as_deref())
}

fn mobile_user_agent_for_binary_of(browser: Browser, binary: Option<&Path>) -> String {
    binary
        .and_then(|path| chromium_major_from_binary_for(path, browser))
        .map_or_else(|| MOBILE_USER_AGENT.to_owned(), mobile_user_agent_for_major)
}

/// Minimum major version considered a plausible modern Chromium milestone when
/// resolving Vivaldi or Opera's embedded Chromium version (avoiding marketing
/// majors such as Vivaldi `7.x`).
const MIN_CHROMIUM_MILESTONE: u32 = 100;

/// Detects Vivaldi or Opera from a binary path so path-only callers avoid
/// returning marketing versions (`7.x`, `117.x`) as Chromium milestones.
fn infer_marketing_version_fork(binary: &Path) -> Option<Browser> {
    if let Some(name) = binary.file_name().and_then(OsStr::to_str) {
        let lower = name.to_ascii_lowercase();
        let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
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

/// Extracts an explicit Chromium major version from `--version` output for
/// marketing-versioned forks (`Vivaldi 7.3.3635.9 (Chromium 134.0.6998.178)`),
/// returning `None` when only the marketing version is printed.
fn parse_fork_chromium_major(output: &str) -> Option<u32> {
    for marker in ["Chromium/", "Chromium ", "Chrome/", "Chrome "] {
        if let Some((_, rest)) = output.split_once(marker) {
            let token = rest
                .split_whitespace()
                .next()
                .map(|word| word.trim_matches(|ch: char| !ch.is_ascii_digit() && ch != '.'));
            if let Some(major) = token.and_then(parse_chromium_major)
                && major >= MIN_CHROMIUM_MILESTONE
            {
                return Some(major);
            }
        }
    }
    None
}

/// Upper bound read from an app bundle `Info.plist`; Chrome's is around 20 KB.
pub(crate) const MAX_PLIST_BYTES: u64 = 1024 * 1024;

/// Reads the Chromium major version of `binary` without launching a browser
/// when static metadata exists (macOS `Info.plist`, Windows version directory),
/// falling back to a cached `--version` probe for standalone Unix executables.
fn chromium_major_from_binary(binary: &Path) -> Option<u32> {
    if let Some(browser) = infer_marketing_version_fork(binary) {
        return chromium_major_from_binary_for(binary, browser);
    }
    if let Some(major) = major_from_macos_bundle(binary).or_else(|| major_from_version_dir(binary))
    {
        return Some(major);
    }
    if is_macos_bundle_binary(binary) {
        return None;
    }
    probe_version_flag_cached(binary, VersionProbeKind::AnyChromium)
}

fn chromium_major_from_binary_for(binary: &Path, browser: Browser) -> Option<u32> {
    if matches!(browser, Browser::Vivaldi | Browser::Opera) {
        if let Some(major) = embedded_chromium_from_macos_bundle(binary, browser)
            .or_else(|| embedded_chromium_from_version_dir(binary))
        {
            return Some(major);
        }
        if is_macos_bundle_binary(binary) {
            return None;
        }
        return probe_version_flag_cached(binary, VersionProbeKind::EmbeddedForkChromium);
    }
    if let Some(major) = major_from_macos_bundle(binary).or_else(|| major_from_version_dir(binary))
    {
        return Some(major);
    }
    if is_macos_bundle_binary(binary) {
        return None;
    }
    probe_version_flag_cached(binary, VersionProbeKind::AnyChromium)
}

fn is_macos_bundle_binary(binary: &Path) -> bool {
    let Some(macos) = binary.parent() else {
        return false;
    };
    let Some(contents) = macos.parent() else {
        return false;
    };
    macos.file_name() == Some(OsStr::new("MacOS"))
        && contents.file_name() == Some(OsStr::new("Contents"))
}

fn read_plist(plist_path: &Path) -> Option<String> {
    let file = match std::fs::File::open(plist_path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::debug!(%error, path = %plist_path.display(), "could not open Info.plist");
            return None;
        }
    };
    let mut plist = String::new();
    if let Err(error) = file.take(MAX_PLIST_BYTES).read_to_string(&mut plist) {
        tracing::debug!(%error, path = %plist_path.display(), "could not read Info.plist");
        return None;
    }
    Some(plist)
}

/// The `<string>` that follows `<key>key</key>` in an XML property list.
fn plist_string_value<'a>(plist: &'a str, key: &str) -> Option<&'a str> {
    let key_open = format!("<key>{key}</key>");
    let tail = plist.split_once(&key_open)?.1.trim_start();
    let inner = tail.strip_prefix("<string>")?;
    Some(inner.split_once("</string>")?.0.trim())
}

fn major_from_macos_bundle(binary: &Path) -> Option<u32> {
    if !is_macos_bundle_binary(binary) {
        return None;
    }
    let plist_path = binary.parent()?.parent()?.join("Info.plist");
    let plist = read_plist(&plist_path)?;
    parse_chromium_major(plist_string_value(&plist, "CFBundleShortVersionString")?)
}

fn is_distinct_chromium_major(major: u32, outer_marketing: Option<u32>) -> bool {
    major >= MIN_CHROMIUM_MILESTONE && outer_marketing != Some(major)
}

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
            let parts = entry
                .file_name()
                .to_str()
                .and_then(parse_four_part_version)?;
            Some((parts, entry.path()))
        })
        .collect();
    dirs.sort_unstable_by_key(|(parts, _)| *parts);
    dirs
}

fn chromium_major_from_framework_dir(dir: &Path, outer_marketing: Option<u32>) -> Option<u32> {
    if !dir.is_dir() {
        return None;
    }
    for rel in ["Resources/Info.plist", "Info.plist"] {
        if let Some(plist) = read_plist(&dir.join(rel)) {
            for key in [
                "ChromiumVersion",
                "CFBundleShortVersionString",
                "CFBundleVersion",
            ] {
                if let Some(raw) = plist_string_value(&plist, key)
                    && let Some(major) = parse_chromium_major(raw)
                    && is_distinct_chromium_major(major, outer_marketing)
                {
                    return Some(major);
                }
            }
        }
    }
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
        .and_then(parse_four_part_version)
        .map(|parts| parts[0])
        .filter(|&major| is_distinct_chromium_major(major, outer_marketing))
}

fn embedded_chromium_from_macos_bundle(binary: &Path, browser: Browser) -> Option<u32> {
    if !is_macos_bundle_binary(binary) {
        return None;
    }
    let contents = binary.parent()?.parent()?;
    let outer_marketing = read_plist(&contents.join("Info.plist")).and_then(|plist| {
        plist_string_value(&plist, "CFBundleShortVersionString").and_then(parse_chromium_major)
    });
    let framework_name = match browser {
        Browser::Vivaldi => "Vivaldi Framework.framework",
        Browser::Opera => "Opera Framework.framework",
        _ => return None,
    };

    let fw_versions = contents
        .join("Frameworks")
        .join(framework_name)
        .join("Versions");
    if let Some(major) =
        chromium_major_from_framework_dir(&fw_versions.join("Current"), outer_marketing)
    {
        return Some(major);
    }
    let mut dirs = sorted_version_subdirs(&fw_versions);
    dirs.reverse();
    for (parts, path) in dirs {
        if let Some(major) = chromium_major_from_framework_dir(&path, outer_marketing) {
            return Some(major);
        }
        if is_distinct_chromium_major(parts[0], outer_marketing) {
            return Some(parts[0]);
        }
    }

    // Opera also packages frameworks under `Contents/Versions/<version>/Opera Framework.framework`.
    let mut content_dirs = sorted_version_subdirs(&contents.join("Versions"));
    content_dirs.reverse();
    for (parts, path) in content_dirs {
        let fw_dir = path.join(framework_name);
        if let Some(major) = chromium_major_from_framework_dir(&fw_dir, outer_marketing) {
            return Some(major);
        }
        if fw_dir.is_dir() && is_distinct_chromium_major(parts[0], outer_marketing) {
            return Some(parts[0]);
        }
    }
    None
}

fn chromium_major_from_manifests(dir: &Path, outer_marketing: Option<u32>) -> Option<u32> {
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
            let parts = parse_four_part_version(stem)?;
            is_distinct_chromium_major(parts[0], outer_marketing).then_some(parts)
        })
        .collect();
    versions.sort_unstable();
    versions.last().map(|parts| parts[0])
}

fn embedded_chromium_from_version_dir(binary: &Path) -> Option<u32> {
    let parent = binary.parent()?;
    if let Some(major) = chromium_major_from_manifests(parent, None) {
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
        if let Some(major) = chromium_major_from_manifests(&dir_path, Some(parts[0])) {
            return Some(major);
        }
    }
    None
}

fn major_from_version_dir(binary: &Path) -> Option<u32> {
    let parent = binary.parent()?;
    let entries = match std::fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::debug!(%error, dir = %parent.display(), "could not read browser install dir for mobile UA");
            return None;
        }
    };
    let mut versions: Vec<[u32; 4]> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().to_str().and_then(parse_four_part_version))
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

fn parse_four_part_version(name: &str) -> Option<[u32; 4]> {
    let mut parts = [0_u32; 4];
    let mut count = 0_usize;
    for part in name.split('.') {
        if count == parts.len() || part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        parts[count] = part.parse().ok()?;
        count += 1;
    }
    (count == parts.len()).then_some(parts)
}

pub(crate) fn parse_chromium_major(text: &str) -> Option<u32> {
    text.split_whitespace().find_map(|word| {
        let mut parts = word.split('.');
        let major = parts.next()?.parse::<u32>().ok()?;
        let rest: Vec<&str> = parts.collect();
        let numeric = |part: &&str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        (rest.len() >= 2 && rest.iter().all(numeric)).then_some(major)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum VersionProbeKind {
    AnyChromium,
    EmbeddedForkChromium,
}

type VersionCacheKey = (PathBuf, u64, u64, VersionProbeKind);

fn version_probe_cache() -> &'static Mutex<HashMap<VersionCacheKey, Option<u32>>> {
    static CACHE: OnceLock<Mutex<HashMap<VersionCacheKey, Option<u32>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn probe_version_flag_cached(binary: &Path, kind: VersionProbeKind) -> Option<u32> {
    let metadata = match std::fs::metadata(binary) {
        Ok(meta) if meta.is_file() => meta,
        _ => return None,
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if metadata.permissions().mode() & 0o111 == 0 {
            return None;
        }
    }
    #[cfg(windows)]
    {
        // Windows Chrome/Edge print nothing to stdout on `--version` and are
        // already read from their sibling version folder above.
        let _ = kind;
        return None;
    }
    let mtime = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let key = (binary.to_path_buf(), metadata.len(), mtime, kind);
    match version_probe_cache().lock() {
        Ok(guard) => {
            if let Some(&cached) = guard.get(&key) {
                return cached;
            }
        }
        Err(error) => {
            tracing::warn!(%error, "mobile UA version cache lock was poisoned");
        }
    }
    let major = match std::process::Command::new(binary)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .output()
    {
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stdout);
            match kind {
                VersionProbeKind::EmbeddedForkChromium => parse_fork_chromium_major(&text),
                VersionProbeKind::AnyChromium => parse_chromium_major(&text),
            }
        }
        Err(error) => {
            tracing::debug!(%error, path = %binary.display(), "could not query --version for mobile UA");
            None
        }
    };
    match version_probe_cache().lock() {
        Ok(mut guard) => {
            guard.insert(key, major);
        }
        Err(error) => {
            tracing::warn!(%error, "could not store mobile UA version in poisoned cache");
        }
    }
    major
}

/// The screen of the phone that Chrome emulates.
///
/// Python SeleniumBase takes it as `--metrics="CSS_Width,CSS_Height,Pixel_Ratio"`
/// (also `--device-metrics`), and as `d_width`, `d_height` and `d_p_r` in its
/// Python API. Giving it to a [`BrowserConfig`](crate::BrowserConfig) turns on
/// Chrome's mobile emulation: the page sees this viewport, a touch screen, and
/// this device pixel ratio.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::browser::options::DeviceMetrics;
///
/// let metrics: DeviceMetrics = "412,732,3".parse()?;
/// assert_eq!((metrics.width, metrics.height), (412, 732));
/// assert_eq!(metrics.pixel_ratio, 3.0);
/// assert_eq!(metrics.to_string(), "412,732,3");
/// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
/// ```
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct DeviceMetrics {
    /// Viewport width in CSS pixels (`d_width`).
    pub width: u32,
    /// Viewport height in CSS pixels (`d_height`).
    pub height: u32,
    /// Device pixels per CSS pixel (`d_p_r`).
    pub pixel_ratio: f64,
}

impl DeviceMetrics {
    /// A screen `width` by `height` CSS pixels at `pixel_ratio` device pixels
    /// per CSS pixel.
    #[must_use]
    pub const fn new(width: u32, height: u32, pixel_ratio: f64) -> Self {
        Self {
            width,
            height,
            pixel_ratio,
        }
    }

    /// The `mobileEmulation` experimental option of `goog:chromeOptions` for
    /// this screen, with `user_agent` as the browser's user agent when one is
    /// given.
    #[must_use]
    pub fn mobile_emulation(&self, user_agent: Option<&str>) -> Value {
        let mut emulation = json!({
            "deviceMetrics": {
                "width": self.width,
                "height": self.height,
                "pixelRatio": self.pixel_ratio,
            }
        });
        if let Some(user_agent) = user_agent {
            emulation["userAgent"] = json!(user_agent);
        }
        emulation
    }

    /// The DevTools commands that emulate this phone in one tab, for a session
    /// that cannot be given the `mobileEmulation` capability (the undetected
    /// mode, where the capability would show).
    ///
    /// They are `Emulation.setDeviceMetricsOverride` with `mobile: true`,
    /// `Emulation.setTouchEmulationEnabled` with five touch points and, when a
    /// `user_agent` is given, `Emulation.setUserAgentOverride` with client-hint
    /// metadata that says the same: an Android phone. The overrides belong to
    /// a tab, so they are sent again for each window a session switches to.
    #[must_use]
    pub fn emulation_commands(&self, user_agent: Option<&str>) -> Vec<(&'static str, Value)> {
        let mut commands = vec![
            (
                "Emulation.setDeviceMetricsOverride",
                json!({
                    "width": self.width,
                    "height": self.height,
                    "deviceScaleFactor": self.pixel_ratio,
                    "mobile": true,
                }),
            ),
            (
                "Emulation.setTouchEmulationEnabled",
                json!({ "enabled": true, "maxTouchPoints": 5 }),
            ),
        ];
        if let Some(user_agent) = user_agent {
            commands.push((
                "Emulation.setUserAgentOverride",
                json!({
                    "userAgent": user_agent,
                    "userAgentMetadata": {
                        "platform": "Android",
                        "platformVersion": "10",
                        "architecture": "",
                        "model": "K",
                        "mobile": true,
                    },
                }),
            ));
        }
        commands
    }
}

/// Whether mobile phone emulation was explicitly requested for a session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MobileEmulation {
    Disabled,
    Enabled,
}

/// The phone a session emulates, and the user agent it reports, from the
/// settings that ask for one.
///
/// `metrics` name the screen; [`MobileEmulation::Enabled`] alone gets [`DeviceMetrics::default`].
/// The agent is `user_agent` when the caller chose one, else dynamically
/// resolved for `browser` / `explicit_binary` (falling back to
/// [`MOBILE_USER_AGENT`]) when `mobile` is enabled, else none (the metrics were
/// given alone, and the browser keeps its own agent). `None` when neither
/// asks for a phone.
pub(crate) fn emulated_phone_for(
    mobile: MobileEmulation,
    metrics: Option<DeviceMetrics>,
    user_agent: Option<&str>,
    browser: Browser,
    explicit_binary: Option<&Path>,
) -> Option<(DeviceMetrics, Option<String>)> {
    let enabled = mobile == MobileEmulation::Enabled;
    let screen = metrics.or_else(|| enabled.then(DeviceMetrics::default))?;
    let resolved_agent = user_agent
        .map(str::to_owned)
        .or_else(|| enabled.then(|| mobile_user_agent_for_browser(browser, explicit_binary)));
    Some((screen, resolved_agent))
}

impl Default for DeviceMetrics {
    /// 390 by 715 at a ratio of 3 (Python's `constants.Mobile`), on both engines, used when
    /// it is asked for a mobile device and given no metrics.
    fn default() -> Self {
        Self::new(390, 715, 3.0)
    }
}

impl fmt::Display for DeviceMetrics {
    /// Formats as `WIDTH,HEIGHT,RATIO`, the form `--metrics` takes.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{},{}", self.width, self.height, self.pixel_ratio)
    }
}

impl FromStr for DeviceMetrics {
    type Err = SeleniumBaseError;

    /// Reads `WIDTH,HEIGHT,RATIO`; the ratio may be fractional (`2.625`).
    /// Every part must be above zero.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || SeleniumBaseError::parse(text, "WIDTH,HEIGHT,PIXEL_RATIO, all above zero");
        let parts: Vec<&str> = text.split(',').map(str::trim).collect();
        let [width, height, ratio] = parts.as_slice() else {
            return Err(invalid());
        };
        let width: u32 = width
            .parse()
            .map_err(|error| invalid().with_source(error))?;
        let height: u32 = height
            .parse()
            .map_err(|error| invalid().with_source(error))?;
        let pixel_ratio: f64 = ratio
            .parse()
            .map_err(|error| invalid().with_source(error))?;
        if width == 0 || height == 0 || !pixel_ratio.is_finite() || pixel_ratio <= 0.0 {
            return Err(invalid());
        }
        Ok(Self::new(width, height, pixel_ratio))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_metrics_python_documents_are_read() {
        assert_eq!(
            "412,732,3".parse::<DeviceMetrics>().unwrap(),
            DeviceMetrics::new(412, 732, 3.0)
        );
        assert_eq!(
            " 360 , 640 , 2.625 ".parse::<DeviceMetrics>().unwrap(),
            DeviceMetrics::new(360, 640, 2.625)
        );
    }

    #[test]
    fn metrics_that_are_not_three_positive_numbers_are_refused() {
        for text in [
            "",
            "412",
            "412,732",
            "412,732,3,1",
            "a,b,c",
            "0,732,3",
            "412,0,3",
            "412,732,0",
            "412,732,-1",
            "412,732,nan",
            "412,732,inf",
            "-5,732,3",
        ] {
            assert!(
                text.parse::<DeviceMetrics>().is_err(),
                "{text:?} was accepted"
            );
        }
    }

    #[test]
    fn the_default_is_the_screen_python_emulates() {
        assert_eq!(DeviceMetrics::default(), DeviceMetrics::new(390, 715, 3.0));
    }

    #[test]
    fn display_round_trips() {
        for metrics in [DeviceMetrics::default(), DeviceMetrics::new(360, 640, 2.5)] {
            assert_eq!(
                metrics.to_string().parse::<DeviceMetrics>().unwrap(),
                metrics
            );
        }
    }

    #[test]
    fn the_emulation_option_has_the_shape_chromedriver_expects() {
        let metrics = DeviceMetrics::new(412, 732, 3.0);
        assert_eq!(
            metrics.mobile_emulation(None),
            json!({ "deviceMetrics": { "width": 412, "height": 732, "pixelRatio": 3.0 } })
        );
        assert_eq!(
            metrics.mobile_emulation(Some("Agent/1")),
            json!({
                "deviceMetrics": { "width": 412, "height": 732, "pixelRatio": 3.0 },
                "userAgent": "Agent/1"
            })
        );
    }

    #[test]
    fn the_emulation_commands_make_a_touch_phone_with_the_given_agent() {
        let metrics = DeviceMetrics::new(360, 640, 2.0);
        let commands = metrics.emulation_commands(None);
        assert_eq!(
            commands,
            vec![
                (
                    "Emulation.setDeviceMetricsOverride",
                    json!({
                        "width": 360, "height": 640, "deviceScaleFactor": 2.0, "mobile": true
                    })
                ),
                (
                    "Emulation.setTouchEmulationEnabled",
                    json!({ "enabled": true, "maxTouchPoints": 5 })
                ),
            ]
        );

        let with_agent = metrics.emulation_commands(Some("Agent/1"));
        assert_eq!(with_agent.len(), 3);
        assert_eq!(with_agent[2].0, "Emulation.setUserAgentOverride");
        assert_eq!(with_agent[2].1["userAgent"], "Agent/1");
        assert_eq!(with_agent[2].1["userAgentMetadata"]["mobile"], true);
        assert_eq!(with_agent[2].1["userAgentMetadata"]["platform"], "Android");
    }

    #[test]
    fn the_mobile_user_agent_is_an_android_phone() {
        assert!(MOBILE_USER_AGENT.contains("Android"));
        assert!(MOBILE_USER_AGENT.contains("Chrome/159.0.0.0"));
        assert!(MOBILE_USER_AGENT.contains("Mobile Safari"));
    }

    #[test]
    fn mobile_user_agent_for_major_adapts_dynamically_to_any_browser_major() {
        assert_eq!(
            mobile_user_agent_for_major(160),
            "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/160.0.0.0 Mobile Safari/537.36"
        );
        assert_eq!(
            mobile_user_agent_for_major(165),
            "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/165.0.0.0 Mobile Safari/537.36"
        );
        assert_eq!(mobile_user_agent_for_major(159), MOBILE_USER_AGENT);
    }

    #[test]
    fn mobile_user_agent_resolves_from_bundle_version_dir_and_falls_back_offline() {
        let dir = tempfile::tempdir().unwrap();

        // macOS app bundle Info.plist (major 160 and major 165).
        for major in [160_u32, 165] {
            let contents = dir.path().join(format!("Chrome{major}.app/Contents"));
            std::fs::create_dir_all(contents.join("MacOS")).unwrap();
            std::fs::write(
                contents.join("Info.plist"),
                format!(
                    "<dict><key>CFBundleShortVersionString</key><string>{major}.0.9000.12</string></dict>"
                ),
            )
            .unwrap();
            let bin = contents.join("MacOS/Google Chrome");
            std::fs::write(&bin, b"").unwrap();
            assert_eq!(
                mobile_user_agent_for_binary(Some(&bin)),
                mobile_user_agent_for_major(major)
            );
        }

        // Windows-style version directory beside executable (major 162).
        let win_dir = dir.path().join("win-chrome");
        std::fs::create_dir_all(win_dir.join("162.0.8400.7")).unwrap();
        let win_bin = win_dir.join("chrome.exe");
        std::fs::write(&win_bin, b"").unwrap();
        assert_eq!(
            mobile_user_agent_for_binary(Some(&win_bin)),
            mobile_user_agent_for_major(162)
        );

        // Missing or unreadable binary falls back to MOBILE_USER_AGENT.
        assert_eq!(mobile_user_agent_for_binary(None), MOBILE_USER_AGENT);
        assert_eq!(
            mobile_user_agent_for_binary(Some(&dir.path().join("missing-chrome"))),
            MOBILE_USER_AGENT
        );

        // Explicit user agent always overrides dynamic resolution.
        let explicit = emulated_phone_for(
            MobileEmulation::Enabled,
            None,
            Some("ExplicitAgent/1.0"),
            Browser::Chrome,
            Some(&win_bin),
        );
        assert_eq!(
            explicit,
            Some((
                DeviceMetrics::default(),
                Some("ExplicitAgent/1.0".to_owned())
            ))
        );
    }

    #[test]
    fn mobile_user_agent_for_vivaldi_and_opera_uses_embedded_chromium_major_never_marketing() {
        let dir = tempfile::tempdir().unwrap();

        // Vivaldi bundle with marketing 7.3.3635.9 and framework Chromium 134.0.6998.178.
        let vivaldi_contents = dir.path().join("Vivaldi.app/Contents");
        std::fs::create_dir_all(vivaldi_contents.join("MacOS")).unwrap();
        std::fs::write(
            vivaldi_contents.join("Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>7.3.3635.9</string></dict>",
        )
        .unwrap();
        let vivaldi_bin = vivaldi_contents.join("MacOS/Vivaldi");
        std::fs::write(&vivaldi_bin, b"").unwrap();

        // Without framework Chromium metadata, must fall back to MOBILE_USER_AGENT (never Chrome/7.0.0.0).
        let fallback_ua = mobile_user_agent_for_browser(Browser::Vivaldi, Some(&vivaldi_bin));
        assert_eq!(fallback_ua, MOBILE_USER_AGENT);
        assert!(!fallback_ua.contains("Chrome/7.0.0.0"), "{fallback_ua}");

        // With framework Chromium metadata, must use Chromium 134.
        let fw_resources = vivaldi_contents
            .join("Frameworks/Vivaldi Framework.framework/Versions/134.0.6998.178/Resources");
        std::fs::create_dir_all(&fw_resources).unwrap();
        std::fs::write(
            fw_resources.join("Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>134.0.6998.178</string></dict>",
        )
        .unwrap();
        assert_eq!(
            mobile_user_agent_for_browser(Browser::Vivaldi, Some(&vivaldi_bin)),
            mobile_user_agent_for_major(134)
        );

        // Opera bundle with marketing 117.0.5408.53 and framework Chromium 132.0.6834.160.
        let opera_contents = dir.path().join("Opera.app/Contents");
        std::fs::create_dir_all(opera_contents.join("MacOS")).unwrap();
        std::fs::write(
            opera_contents.join("Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>117.0.5408.53</string></dict>",
        )
        .unwrap();
        let opera_bin = opera_contents.join("MacOS/Opera");
        std::fs::write(&opera_bin, b"").unwrap();

        // Without embedded Chromium info, Opera must NOT emit Chrome/117.0.0.0 (marketing).
        assert_eq!(
            mobile_user_agent_for_browser(Browser::Opera, Some(&opera_bin)),
            MOBILE_USER_AGENT
        );

        let opera_fw = opera_contents
            .join("Frameworks/Opera Framework.framework/Versions/132.0.6834.160/Resources");
        std::fs::create_dir_all(&opera_fw).unwrap();
        std::fs::write(
            opera_fw.join("Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>132.0.6834.160</string></dict>",
        )
        .unwrap();
        assert_eq!(
            mobile_user_agent_for_browser(Browser::Opera, Some(&opera_bin)),
            mobile_user_agent_for_major(132)
        );
    }
}
