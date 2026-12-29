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

mod metadata;
mod probe;
#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

use crate::base::kind::Browser;

use metadata::{
    embedded_chromium_major_from_bundle, embedded_chromium_major_from_install_dir,
    major_from_bundle, major_from_install_dir,
};

#[cfg(feature = "cli")]
pub(crate) use probe::version_flag_major_for;
pub use probe::{binary_major, binary_major_for, driver_major_for, version_flag_major};
pub(crate) use probe::{binary_major_for_sync, binary_major_sync};

/// How long a `--version` query may take.
///
/// Both programs answer at once. The limit covers a first run on macOS, where
/// the system checks a freshly downloaded binary before it starts.
pub(crate) const VERSION_TIMEOUT: Duration = Duration::from_secs(10);

/// Minimum major version considered a plausible modern Chromium milestone when
/// scanning Vivaldi/Opera framework folders or `--version` output.
pub(super) const FORK_CHROMIUM_MILESTONE_FLOOR: u32 = 100;

/// How `--version` output is parsed when probing a browser or driver binary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum VersionFormat {
    /// Require at least three dot-separated numbers (Chrome, Edge, chromedriver, msedgedriver).
    ThreePartOnly,
    /// Accept three-part versions or two-part `M.N` versions (Firefox, Safari, geckodriver).
    AllowTwoPart,
    /// Extract only an explicit `Chromium`/`Chrome` token from fork output (Vivaldi, Opera).
    EmbeddedChromiumOnly,
}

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
    output.split_whitespace().find_map(|word| {
        let mut parts = word.split('.');
        let major = parts.next()?.parse::<u32>().ok()?;
        let rest: Vec<&str> = parts.collect();
        let numeric = |part: &&str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        (rest.len() >= 2 && rest.iter().all(numeric)).then_some(major)
    })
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
pub(super) const fn uses_marketing_version(browser: Browser) -> bool {
    matches!(browser, Browser::Vivaldi | Browser::Opera)
}

/// Detects Vivaldi or Opera from a binary path so path-only callers (such as
/// [`major_without_running`] and [`binary_major`]) avoid returning marketing
/// versions when given a Vivaldi or Opera bundle/executable path.
pub(super) fn infer_fork_from_path(binary: &Path) -> Option<Browser> {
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

/// The four numbers of a folder name like `154.0.8037.98`, and nothing else.
pub(super) fn version_parts(name: &str) -> Option<[u32; 4]> {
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
