//! Browser discovery and driver readiness probing for `sbrs prompt`.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::base::binaries;
use crate::base::kind::Browser;
use crate::browser::driver_version::{
    VersionFormat, major_without_running, major_without_running_for, version_flag_major_for,
};
use crate::resources::assets::{DRIVERS_DIR, DriverLookup, driver_path_var_for, driver_stem_for};
use crate::undetected::patcher::find_system_chrome;

use super::{DriverStatus, FileStamp, PROBE_TIMEOUT, Segment, VersionCache};

/// Where the browser for the prompt was looked for, and what was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserLocation {
    /// A path that was given, by the option or variable `source` names.
    Given {
        /// The path, whether or not a file is there.
        path: PathBuf,
        /// `--browser-path` or `SB_CHROME_BIN`.
        source: &'static str,
    },
    /// Found where Chrome or Chromium is usually installed, or on the `PATH`.
    Found(PathBuf),
    /// None given and none found.
    NotFound,
}

/// The browser to report on: `flag` (`--browser-path`) first, then
/// `configured` (the value of `SB_CHROME_BIN`; empty counts as unset), then
/// what `search` finds. A given path is used even when no file is there, so a
/// wrong one is reported instead of silently replaced.
pub fn locate_browser(
    flag: Option<&Path>,
    configured: Option<&OsStr>,
    search: impl FnOnce() -> Option<PathBuf>,
) -> BrowserLocation {
    if let Some(path) = flag {
        return BrowserLocation::Given {
            path: path.to_path_buf(),
            source: "--browser-path",
        };
    }
    if let Some(path) = configured.filter(|value| !value.is_empty()) {
        return BrowserLocation::Given {
            path: PathBuf::from(path),
            source: "SB_CHROME_BIN",
        };
    }
    search().map_or(BrowserLocation::NotFound, BrowserLocation::Found)
}

/// Locates the executable for `target` browser on this machine: `flag`
/// (`--browser-path`) first, then `configured` (`SB_CHROME_BIN`, for Chromium
/// browsers when set), then the vendor install paths and `PATH`.
#[must_use]
pub fn locate_browser_for(
    target: Browser,
    flag: Option<&Path>,
    configured: Option<&OsStr>,
) -> BrowserLocation {
    if let Some(path) = flag {
        return BrowserLocation::Given {
            path: path.to_path_buf(),
            source: "--browser-path",
        };
    }
    if target == Browser::Chrome
        && let Some(path) = configured.filter(|value| !value.is_empty())
    {
        return BrowserLocation::Given {
            path: PathBuf::from(path),
            source: "SB_CHROME_BIN",
        };
    }
    let found = match target {
        Browser::Chrome => find_system_chrome(),
        Browser::Safari => safari_app_binary(),
        other => binaries::locate(other),
    };
    found.map_or(BrowserLocation::NotFound, BrowserLocation::Found)
}

/// The Safari app binary on macOS, when installed (used to read its `Info.plist`
/// version without launching Safari).
///
/// Delegates to [`crate::base::binaries::safari_app_binary`].
#[must_use]
pub fn safari_app_binary() -> Option<PathBuf> {
    binaries::safari_app_binary()
}

/// A short display name for the browser binary (e.g. `chrome`, `chromium`,
/// `firefox`, `edge`, `safari`, `brave`, `opera`, `vivaldi`, `comet`).
fn browser_label(target: Browser, binary: &Path) -> &'static str {
    let name = binary
        .file_name()
        .map(|entry| entry.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.contains("firefox") {
        "firefox"
    } else if name.contains("edge") {
        "edge"
    } else if name.contains("safari") {
        "safari"
    } else if name.contains("brave") {
        "brave"
    } else if name.contains("opera") {
        "opera"
    } else if name.contains("vivaldi") {
        "vivaldi"
    } else if name.contains("comet") {
        "comet"
    } else if name.contains("chromium") {
        "chromium"
    } else if name.contains("chrome") {
        "chrome"
    } else {
        target.as_str()
    }
}

/// Whether `target`'s WebDriver binary must match the browser's exact major
/// version (`chromedriver` and `msedgedriver` do; `geckodriver` and
/// `safaridriver` cover ranges of browser releases).
const fn requires_matching_major(target: Browser) -> bool {
    !matches!(
        target,
        Browser::Firefox | Browser::Safari | Browser::InternetExplorer
    )
}

/// The `sbrs install` target name for `target`, when downloadable.
const fn install_hint_for(target: Browser) -> Option<&'static str> {
    match target {
        Browser::Firefox => Some("sbrs install geckodriver"),
        Browser::Edge => Some("sbrs install edgedriver"),
        Browser::Safari | Browser::InternetExplorer => None,
        _ => Some("sbrs install chromedriver"),
    }
}

/// `155`, or `none` for a program that printed no version.
fn shown(major: Option<u32>) -> String {
    major.map_or_else(|| "none".to_owned(), |major| major.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProbeTarget {
    Browser(Browser),
    Driver(Browser),
}

impl ProbeTarget {
    const fn label(self) -> &'static str {
        match self {
            Self::Browser(_) => "browser",
            Self::Driver(_) => "driver",
        }
    }

    const fn browser(self) -> Browser {
        match self {
            Self::Browser(browser) | Self::Driver(browser) => browser,
        }
    }

    const fn format(self) -> VersionFormat {
        match self {
            Self::Browser(Browser::Vivaldi | Browser::Opera) => VersionFormat::EmbeddedChromiumOnly,
            Self::Browser(Browser::Firefox | Browser::Safari)
            | Self::Driver(Browser::Firefox | Browser::Safari) => VersionFormat::AllowTwoPart,
            Self::Browser(_) | Self::Driver(_) => VersionFormat::ThreePartOnly,
        }
    }

    fn major_without_running(self, path: &Path) -> Option<u32> {
        match self {
            Self::Browser(browser) => major_without_running_for(path, browser),
            Self::Driver(_) => major_without_running(path),
        }
    }
}

/// The major version of `program`: from its files, else from `cache`, else from
/// `program --version`, which `cache` then remembers. Safari never runs
/// `--version` because invoking `Safari --version` launches the GUI app on
/// macOS. A program that cannot be started or does not answer in time gives
/// `None`, and that is not remembered, so the next prompt tries again.
async fn program_major(
    program: &Path,
    target: ProbeTarget,
    cache: &mut VersionCache,
    now: SystemTime,
    notes: &mut Vec<String>,
) -> Option<u32> {
    let what = target.label();
    let format = target.format();
    let probe_path = program.to_path_buf();
    let (bundle_major, stamp) = tokio::task::spawn_blocking(move || {
        let major = target.major_without_running(&probe_path);
        let stamp = if major.is_none() {
            FileStamp::of(&probe_path)
        } else {
            None
        };
        (major, stamp)
    })
    .await
    .unwrap_or((None, None));
    if let Some(major) = bundle_major {
        notes.push(format!("{what} version {major}: read from its files"));
        return Some(major);
    }
    if target.browser() == Browser::Safari {
        notes.push(format!(
            "{what}: skipping `{} --version` for Safari",
            program.display()
        ));
        return None;
    }
    if let Some(major) = stamp.and_then(|stamp| cache.get(program, stamp, now)) {
        notes.push(format!("{what} version {}: from the cache", shown(major)));
        return major;
    }
    match version_flag_major_for(program, PROBE_TIMEOUT, format).await {
        Ok(major) => {
            if let Some(stamp) = stamp {
                cache.put(program, stamp, major, now);
            }
            notes.push(format!(
                "{what} version {}: from `{} --version`",
                shown(major),
                program.display()
            ));
            major
        }
        Err(error) => {
            notes.push(format!(
                "{what}: `{} --version` failed: {error}",
                program.display()
            ));
            None
        }
    }
}

/// What `sbrs prompt` found, with notes on how, for `--verbose`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    /// What the line is made of; `None` when no browser version was found,
    /// and the prompt then prints nothing.
    pub segment: Option<Segment>,
    /// One line per step: which programs were found and how each version was
    /// read.
    pub notes: Vec<String>,
}

/// Reads the versions of Chrome at `browser` and the chromedriver `driver`
/// names, from files, from `cache`, or by running `--version` (which `cache`
/// then remembers), and compares them.
pub async fn probe(
    browser: &BrowserLocation,
    driver: &DriverLookup,
    cache: &mut VersionCache,
    now: SystemTime,
) -> Probe {
    probe_browser(Browser::Chrome, browser, driver, cache, now).await
}

/// Reads the versions of `target` browser at `browser` and its matching driver
/// (`chromedriver`, `msedgedriver`, `geckodriver`, or `safaridriver`) and
/// checks whether the driver is ready for that browser.
pub async fn probe_browser(
    target: Browser,
    browser: &BrowserLocation,
    driver: &DriverLookup,
    cache: &mut VersionCache,
    now: SystemTime,
) -> Probe {
    let mut notes = Vec::new();
    let binary = match browser {
        BrowserLocation::Given { path, source } if matches!(tokio::fs::metadata(path).await, Ok(meta) if meta.is_file()) =>
        {
            notes.push(format!("browser: {} (from {source})", path.display()));
            path
        }
        BrowserLocation::Given { path, source } => {
            notes.push(format!(
                "browser: {source} names {}, which is not a file; printing nothing",
                path.display()
            ));
            return Probe {
                segment: None,
                notes,
            };
        }
        BrowserLocation::Found(path) => {
            notes.push(format!("browser: {}", path.display()));
            path
        }
        BrowserLocation::NotFound => {
            let missing_note = if target == Browser::Chrome {
                "browser: no Chrome or Chromium found (SB_CHROME_BIN, CHROME_BIN, \
                 CHROMIUM_BIN, the usual install folders, PATH); printing nothing"
                    .to_owned()
            } else {
                format!(
                    "browser: no {} found (usual install folders, PATH); printing nothing",
                    target.as_str()
                )
            };
            notes.push(missing_note);
            return Probe {
                segment: None,
                notes,
            };
        }
    };
    let Some(major) =
        program_major(binary, ProbeTarget::Browser(target), cache, now, &mut notes).await
    else {
        notes.push("browser: its version could not be read; printing nothing".to_owned());
        return Probe {
            segment: None,
            notes,
        };
    };
    let driver_var = driver_path_var_for(target);
    let driver_stem = driver_stem_for(target);
    let install_hint = install_hint_for(target);
    let driver = match driver {
        DriverLookup::Found(path) => {
            notes.push(format!("driver: {}", path.display()));
            let detected =
                program_major(path, ProbeTarget::Driver(target), cache, now, &mut notes).await;
            if requires_matching_major(target) {
                match detected {
                    Some(driver_major) if driver_major == major => DriverStatus::Ready,
                    Some(driver_major) => {
                        let hint = install_hint.unwrap_or("sbrs install");
                        notes.push(format!(
                            "driver: {driver_major} cannot drive browser {major}; `{hint}` fetches the matching one"
                        ));
                        DriverStatus::Mismatch {
                            driver: driver_major,
                        }
                    }
                    None => DriverStatus::Unknown,
                }
            } else if detected.is_some() || target == Browser::Safari {
                DriverStatus::Ready
            } else {
                DriverStatus::Unknown
            }
        }
        DriverLookup::MissingConfigured(path) => {
            notes.push(format!(
                "driver: {driver_var} names {}, which is not a file",
                path.display()
            ));
            DriverStatus::Missing
        }
        DriverLookup::NotFound => {
            let suffix = install_hint
                .map(|hint| format!("; run `{hint}`"))
                .unwrap_or_default();
            notes.push(format!(
                "driver: no {driver_stem} in {driver_var}, {DRIVERS_DIR}/ or on PATH{suffix}"
            ));
            DriverStatus::Missing
        }
    };
    let segment = Segment {
        browser: browser_label(target, binary).to_owned(),
        major,
        driver,
    };
    Probe {
        segment: Some(segment),
        notes,
    }
}
