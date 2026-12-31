//! `sbrs install` (also `sbrs get`): fetch a driver.
//!
//! Python SeleniumBase's `sbrs get` and `sbrs install` take a driver name and
//! a version; so does this one, for chromedriver, geckodriver and msedgedriver.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::browser::binaries::{
    CHROMIUM_DIR, DOWNLOADS_DIR, Platform, downloaded_driver, downloaded_executable,
    find_executable, locate,
};
use crate::browser::chrome_for_testing::{
    CHROMEDRIVER_NAMES, install_chrome_for_testing, install_chrome_headless_shell,
    install_chromedriver,
};
use crate::browser::chromium_snapshots::{
    check_revision, install_chromium_with_driver, installed_revision,
};
use crate::browser::config::Browser;
use crate::browser::downloader::download_chrome_driver_for;
use crate::browser::driver_access::{CodeSignature, make_runnable};
use crate::browser::driver_install::{
    GECKODRIVER_NAMES, MSEDGEDRIVER_NAMES, install_geckodriver, install_msedgedriver,
};
use crate::browser::driver_version::binary_major_for;
use crate::browser::options::{DriverVersion, ReleaseChannel};
use crate::error::SeleniumBaseError;
use crate::undetected::patcher::{find_system_chrome, patch_chromedriver};

/// A driver `sbrs install` can fetch.
///
/// The names Python SeleniumBase takes are read by [`FromStr`]: `chromedriver`,
/// `geckodriver` (also `firefoxdriver`), and `edgedriver` (also
/// `msedgedriver`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DriverName {
    /// chromedriver, for Chrome.
    Chromedriver,
    /// geckodriver, for Firefox.
    Geckodriver,
    /// msedgedriver, for Microsoft Edge.
    Msedgedriver,
    /// chromedriver patched for the UC mode (`uc_driver`), kept in
    /// `downloaded_drivers/uc_driver-<version>/`.
    UcDriver,
    /// Chrome for Testing (`cft`), the browser.
    Cft,
    /// `chrome-headless-shell` (`chs`), the headless-only browser.
    Chs,
    /// A Chromium snapshot build (`chromium`), the browser.
    Chromium,
}

impl fmt::Display for DriverName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Chromedriver => "chromedriver",
            Self::Geckodriver => "geckodriver",
            Self::Msedgedriver => "msedgedriver",
            Self::UcDriver => "uc_driver",
            Self::Cft => "cft",
            Self::Chs => "chs",
            Self::Chromium => "chromium",
        })
    }
}

impl FromStr for DriverName {
    type Err = SeleniumBaseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.trim().to_ascii_lowercase().as_str() {
            "chromedriver" => Ok(Self::Chromedriver),
            "geckodriver" | "firefoxdriver" => Ok(Self::Geckodriver),
            "edgedriver" | "msedgedriver" => Ok(Self::Msedgedriver),
            "uc_driver" | "uc-driver" | "ucdriver" => Ok(Self::UcDriver),
            "cft" => Ok(Self::Cft),
            "chs" => Ok(Self::Chs),
            "chromium" => Ok(Self::Chromium),

            _ => Err(SeleniumBaseError::parse(
                text,
                "a driver: chromedriver, uc_driver, geckodriver (firefoxdriver), edgedriver \
                 (msedgedriver), cft, chs or chromium",
            )),
        }
    }
}

/// The major version of `browser` at `program`, if it can be read.
async fn major_of_browser_binary(program: Option<PathBuf>, browser: Browser) -> Option<u32> {
    match program {
        Some(program) => binary_major_for(&program, browser).await,
        None => None,
    }
}

/// Locates the installed executable for `browser` on a blocking thread.
async fn locate_browser_binary(browser: Browser) -> Result<Option<PathBuf>, SeleniumBaseError> {
    tokio::task::spawn_blocking(move || match browser {
        Browser::Chrome => find_system_chrome(),
        other => locate(other),
    })
    .await
    .map_err(|error| {
        SeleniumBaseError::invalid_config(format!(
            "browser lookup panicked for {browser}: {error:#}"
        ))
        .with_source(error)
    })
}

/// The installed major version of `browser`, if found on this machine.
async fn installed_browser_major(browser: Browser) -> Result<Option<u32>, SeleniumBaseError> {
    let binary = locate_browser_binary(browser).await?;
    Ok(major_of_browser_binary(binary, browser).await)
}

/// Downloads driver `name` into `./downloaded_drivers/` and returns the path of
/// the executable.
///
/// `version` is what Python's `sbrs get NAME VERSION` takes. Without one,
/// chromedriver and msedgedriver are the drivers for the installed Chrome and
/// Edge (the latest stable ones when the browser is not found), and geckodriver
/// is the newest release. With one: `latest`, a major version (`155`) or a full
/// build for chromedriver and msedgedriver, and `latest` or a version such as
/// `0.36.0` for geckodriver. Needs network access unless that driver is in
/// `downloaded_drivers/` already.
///
/// # Errors
///
/// Fails on a version that names no driver, an unsupported platform, or a
/// listing or download that fails.
pub async fn install_driver(
    name: DriverName,
    version: Option<&str>,
) -> Result<PathBuf, SeleniumBaseError> {
    let mut request = InstallRequest::new(name);
    request.version = version.map(str::to_owned);
    Ok(install(&request).await?.path)
}

/// The environment variable that names the folder `--path` copies a driver to.
pub const PATH_DIR_VARIABLE: &str = "SB_DRIVER_PATH_DIR";

/// The folder `--path` copies a driver to when [`PATH_DIR_VARIABLE`] is not set.
const UNIX_PATH_DIR: &str = "/usr/local/bin";

/// What `sbrs install` is asked to fetch.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::cli::scripts::sb_install::{DriverName, InstallRequest};
///
/// let request = InstallRequest::new(DriverName::Chromium).revision(1_725_796);
/// assert_eq!(request.revision, Some(1_725_796));
/// assert!(!request.copy_to_path);
/// ```
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallRequest {
    /// Which program to fetch.
    pub name: DriverName,
    /// The version: a word (`stable`, `beta`, `dev`, `canary`, `latest`, `previous`, `mlatest`,
    /// `browser`, `keep`), a major version or a full build; geckodriver also reads `0.36.0`.
    /// `None` means the build for the installed browser.
    pub version: Option<String>,
    /// The snapshot revision of a Chromium (`--revision`); `chromium` only.
    pub revision: Option<u64>,
    /// Copy the driver into the folder `--path` names (see [`path_target_dir`]); drivers only.
    pub copy_to_path: bool,
}

impl InstallRequest {
    /// A request for `name`, for the installed browser.
    #[must_use]
    pub const fn new(name: DriverName) -> Self {
        Self {
            name,
            version: None,
            revision: None,
            copy_to_path: false,
        }
    }

    /// Asks for `version`.
    #[must_use]
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }

    /// Asks for a Chromium snapshot `revision`.
    #[must_use]
    pub const fn revision(mut self, revision: u64) -> Self {
        self.revision = Some(revision);
        self
    }

    /// Checks that the request asks for what its program can do; [`install`] does this first.
    ///
    /// # Errors
    ///
    /// Fails on a `revision` for anything but `chromium`, on a revision no snapshot can have,
    /// and on `copy_to_path` for a browser.
    pub fn validate(&self) -> Result<(), SeleniumBaseError> {
        check_request(self)
    }

    /// Asks for the driver to be copied into the `--path` folder.
    #[must_use]
    pub const fn copy_to_path(mut self, copy: bool) -> Self {
        self.copy_to_path = copy;
        self
    }
}

/// What an install left on disk.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Installed {
    /// The program: the driver, or the browser's executable.
    pub path: PathBuf,
    /// Its version, when its folder or the download names one (`141.0.7390.76`); a Chromium
    /// snapshot is `r1725796`.
    pub version: Option<String>,
    /// The chromedriver that came with a Chromium snapshot, of the same revision.
    pub driver: Option<PathBuf>,
    /// Where `--path` copied the driver.
    pub copied_to: Option<PathBuf>,
}

impl DriverName {
    /// Whether this is a browser (`cft`, `chs`, `chromium`), not a driver.
    #[must_use]
    pub const fn is_browser(self) -> bool {
        matches!(self, Self::Cft | Self::Chs | Self::Chromium)
    }

    /// The default downloadable WebDriver binary for `browser`, or `None` when
    /// the browser uses an OS-bundled driver or remote server (Safari, IE,
    /// Remote).
    #[must_use]
    pub const fn for_browser(browser: Browser) -> Option<Self> {
        match browser {
            Browser::Firefox => Some(Self::Geckodriver),
            Browser::Edge => Some(Self::Msedgedriver),
            Browser::Safari | Browser::InternetExplorer | Browser::Remote => None,
            _ => Some(Self::Chromedriver),
        }
    }
}

/// Resolves the effective [`DriverName`] to download for `name` when a target
/// `browser` is selected (for example `--browser edge` maps `chromedriver` to
/// `msedgedriver` and `--browser firefox` maps `chromedriver` to `geckodriver`).
///
/// # Errors
///
/// Fails when `browser` has no downloadable driver (Safari, Internet Explorer,
/// Remote) or when `uc_driver` is requested for a non-Chromium browser.
pub fn resolve_driver_for_browser(
    name: DriverName,
    browser: Option<Browser>,
) -> Result<DriverName, SeleniumBaseError> {
    let Some(target) = browser else {
        return Ok(name);
    };
    match (name, target) {
        (DriverName::Chromedriver, Browser::Edge) => Ok(DriverName::Msedgedriver),
        (DriverName::Chromedriver, Browser::Firefox) => Ok(DriverName::Geckodriver),
        (DriverName::Chromedriver, Browser::Safari) => Err(SeleniumBaseError::unsupported(
            "Safari uses macOS's built-in /usr/bin/safaridriver; run `safaridriver --enable` \
             instead of downloading a driver",
        )),
        (DriverName::Chromedriver, Browser::InternetExplorer) => {
            Err(SeleniumBaseError::unsupported(
                "IEDriverServer is not downloaded automatically by `sbrs install`",
            ))
        }
        (DriverName::Chromedriver, Browser::Remote) => Err(SeleniumBaseError::unsupported(
            "remote WebDriver sessions do not need a local driver download",
        )),
        (DriverName::UcDriver, other) if !other.is_chromium_based() => {
            Err(SeleniumBaseError::unsupported(format!(
                "uc_driver is for Chromium browsers only, not {other}"
            )))
        }
        (other, _) => Ok(other),
    }
}

/// Downloads what `request` asks for into `./downloaded_drivers/`, and copies the driver where
/// `--path` says when it is asked to.
///
/// One parser reads the version for `sbrs install` and for `--driver-version`
/// ([`DriverVersion`]); on top of it, `mlatest` here needs an installed browser to take the
/// milestone of, and says so when there is none. Needs network access unless the build is
/// already in `downloaded_drivers/`.
///
/// # Errors
///
/// Fails on a request that contradicts itself (a `--revision` for a driver, a `--path` for a
/// browser), a version that names no build, an unsupported platform, a download that fails, or
/// a `--path` folder that cannot be written (a symbolic link or a file that is not a regular
/// one is never replaced).
pub async fn install(request: &InstallRequest) -> Result<Installed, SeleniumBaseError> {
    install_for_browser(request, None).await
}

/// Downloads what `request` asks for into `./downloaded_drivers/`, adapting to
/// `browser` when one is selected.
///
/// - Chromium-family browsers (`brave`, `opera`, `vivaldi`, `chromium`, `comet`,
///   `cft`, `chs`, `chrome`) match `chromedriver` and `uc_driver` against that
///   browser's installed major version instead of always probing Google Chrome.
/// - `edge` redirects `chromedriver` requests to `msedgedriver` matched to
///   installed Microsoft Edge.
/// - `firefox` redirects `chromedriver` requests to `geckodriver`.
/// - `safari`, `ie`, and `remote` refuse `chromedriver` downloads with a clear
///   explanation.
///
/// # Errors
///
/// Fails on the same conditions as [`install`], or when `browser` has no
/// downloadable driver for the requested artifact.
pub async fn install_for_browser(
    request: &InstallRequest,
    browser: Option<Browser>,
) -> Result<Installed, SeleniumBaseError> {
    let effective_name = resolve_driver_for_browser(request.name, browser)?;
    let mut effective_request = request.clone();
    effective_request.name = effective_name;
    check_request(&effective_request)?;
    // The folder is settled before anything is downloaded, so a wrong setting costs no download.
    let target = if effective_request.copy_to_path {
        {
            let dir = path_target_dir(&|name| std::env::var(name).ok(), Platform::current())?;
            let dir_check = dir.clone();
            tokio::task::spawn_blocking(move || check_path_folder(&dir_check))
                .await
                .map_err(|error| {
                    SeleniumBaseError::invalid_config(format!("path check panicked: {error:#}"))
                        .with_source(error)
                })??;
            Some(dir)
        }
    } else {
        None
    };
    let mut installed = fetch_for(&effective_request, browser).await?;
    if let Some(dir) = target {
        let src = installed.path.clone();
        installed.copied_to = Some(
            tokio::task::spawn_blocking(move || copy_to_path_dir(&src, &dir))
                .await
                .map_err(|error| {
                    SeleniumBaseError::invalid_config(format!("copy task panicked: {error:#}"))
                        .with_source(error)
                })??,
        );
    }
    Ok(installed)
}

/// Refuses a request that asks for something its program cannot do.
fn check_request(request: &InstallRequest) -> Result<(), SeleniumBaseError> {
    if let Some(revision) = request.revision {
        if request.name != DriverName::Chromium {
            return Err(SeleniumBaseError::invalid_config(
                "--revision applies to chromium only",
            ));
        }
        check_revision(revision)?;
    }
    if request.copy_to_path && request.name.is_browser() {
        return Err(SeleniumBaseError::invalid_config(format!(
            "--path copies drivers, and {} is a browser",
            request.name
        )));
    }
    Ok(())
}

/// Refuses `mlatest` when no browser was found to take the milestone of.
fn needs_browser(text: Option<&str>, browser_major: Option<u32>) -> Result<(), SeleniumBaseError> {
    let mlatest = text.is_some_and(|text| text.trim().eq_ignore_ascii_case("mlatest"));
    if mlatest && browser_major.is_none() {
        return Err(SeleniumBaseError::invalid_config(
            "mlatest is the newest build of the installed browser's version, and no browser was \
             found; name a version, or use stable",
        ));
    }
    Ok(())
}

/// The version a program's folder is named after: `chromedriver-141.0.7390.76/chromedriver`
/// gives `141.0.7390.76`.
fn version_of(path: &Path, stem: &str) -> Option<String> {
    let prefix = format!("{stem}-");
    path.ancestors()
        .filter_map(|ancestor| ancestor.file_name()?.to_str())
        .find_map(|name| name.strip_prefix(&prefix))
        .map(str::to_owned)
}

/// What a chromedriver `text` asks for, downloaded: the driver for `browser`
/// (defaulting to Chrome) when no version is given.
async fn chromedriver_for(
    text: Option<&str>,
    browser: Browser,
) -> Result<PathBuf, SeleniumBaseError> {
    let Some(text) = text else {
        let major = installed_browser_major(browser).await?;
        return match download_chrome_driver_for(major).await {
            Err(error) if major.is_some() => {
                tracing::warn!(
                    %error,
                    %browser,
                    "no chromedriver for the installed browser; using the stable one"
                );
                download_chrome_driver_for(None).await
            }
            other => other,
        };
    };
    let version: DriverVersion = text.parse()?;
    let major = installed_browser_major(browser).await?;
    needs_browser(Some(text), major)?;
    install_chromedriver(&version, major, None).await
}

/// geckodriver: the newest release for `latest` and the words that mean it, the one already
/// downloaded for `keep`, else the version named (`0.36.0`).
async fn geckodriver(root: &Path, text: Option<&str>) -> Result<PathBuf, SeleniumBaseError> {
    let wanted = text.map(|text| text.trim().to_ascii_lowercase());
    match wanted.as_deref() {
        None | Some("" | "latest" | "stable" | "browser" | "mlatest") => {
            install_geckodriver(None, None).await
        }
        Some("keep") => {
            let root_owned = root.to_path_buf();
            let existing = tokio::task::spawn_blocking(move || {
                downloaded_driver(&root_owned, "geckodriver", &GECKODRIVER_NAMES)
            })
            .await
            .map_err(|error| {
                SeleniumBaseError::invalid_config(format!("driver lookup panicked: {error:#}"))
                    .with_source(error)
            })?;
            match existing {
                Some(found) => Ok(found),
                None => install_geckodriver(None, None).await,
            }
        }
        Some(_) => install_geckodriver(text, None).await,
    }
}

/// What a browser download takes from the version: `browser` and `keep` follow the installed
/// Chrome's major version, or the stable release when there is none.
fn browser_build(version: DriverVersion, chrome_major: Option<u32>) -> DriverVersion {
    match version {
        DriverVersion::MatchBrowser | DriverVersion::Keep => chrome_major.map_or(
            DriverVersion::Channel(ReleaseChannel::Stable),
            DriverVersion::Milestone,
        ),
        other => other,
    }
}

/// Whether a Chromium `text` is `keep`; a snapshot has no version, only a revision.
fn chromium_keeps(text: Option<&str>) -> Result<bool, SeleniumBaseError> {
    match text.map(|text| text.trim().to_ascii_lowercase()).as_deref() {
        None | Some("" | "latest" | "stable") => Ok(false),
        Some("keep") => Ok(true),
        Some(_) => Err(SeleniumBaseError::invalid_config(format!(
            "chromium has revisions, not versions: give --revision N, or latest or keep (not {})",
            text.unwrap_or_default().trim()
        ))),
    }
}

/// Downloads what `request` names for `target_browser`, without the checks of
/// [`install_for_browser`] and without `--path`.
async fn fetch_for(
    request: &InstallRequest,
    target_browser: Option<Browser>,
) -> Result<Installed, SeleniumBaseError> {
    let text = request.version.as_deref();
    let root = Path::new(DOWNLOADS_DIR);
    let chromium_target = target_browser
        .filter(|browser| browser.is_chromium_based() && *browser != Browser::Edge)
        .unwrap_or(Browser::Chrome);
    let plain = |path: PathBuf, stem: &str| Installed {
        version: version_of(&path, stem),
        path,
        driver: None,
        copied_to: None,
    };
    match request.name {
        DriverName::Chromedriver => Ok(plain(
            chromedriver_for(text, chromium_target).await?,
            "chromedriver",
        )),
        DriverName::UcDriver => {
            let chromedriver = chromedriver_for(text, chromium_target).await?;
            let version = version_of(&chromedriver, "chromedriver");
            let root_owned = root.to_path_buf();
            let version_owned = version.clone();
            let path = tokio::task::spawn_blocking(move || {
                make_uc_driver(
                    &root_owned,
                    &chromedriver,
                    version_owned.as_deref(),
                    &|path| {
                        patch_chromedriver(path)?;
                        // The patch changed the bytes, so macOS needs the signature made again.
                        make_runnable(path, CodeSignature::Resign).map(|_| ())
                    },
                )
            })
            .await
            .map_err(|error| {
                SeleniumBaseError::invalid_config(format!(
                    "uc_driver preparation panicked: {error:#}"
                ))
                .with_source(error)
            })??;
            Ok(Installed {
                path,
                version,
                driver: None,
                copied_to: None,
            })
        }
        DriverName::Geckodriver => Ok(plain(geckodriver(root, text).await?, "geckodriver")),
        DriverName::Msedgedriver => {
            let version: DriverVersion = match text {
                None => DriverVersion::MatchBrowser,
                Some(text) => text.parse()?,
            };
            let edge = installed_browser_major(Browser::Edge).await?;
            needs_browser(text, edge)?;
            let path = install_msedgedriver(&version, edge, None).await?;
            Ok(plain(path, "msedgedriver"))
        }
        DriverName::Cft | DriverName::Chs => {
            let version: DriverVersion = match text {
                None => DriverVersion::MatchBrowser,
                Some(text) => text.parse()?,
            };
            let browser = if request.name == DriverName::Cft {
                Browser::ChromeForTesting
            } else {
                Browser::ChromeHeadlessShell
            };
            if version == DriverVersion::Keep {
                let kept = locate_browser_binary(browser).await?;
                if let Some(path) = kept {
                    return Ok(plain(path, "cft"));
                }
            }
            let chrome = installed_browser_major(chromium_target).await?;
            needs_browser(text, chrome)?;
            let version = browser_build(version, chrome);
            let path = if browser == Browser::ChromeForTesting {
                install_chrome_for_testing(&version, None).await?
            } else {
                install_chrome_headless_shell(&version, None).await?
            };
            Ok(plain(path, "cft"))
        }
        DriverName::Chromium => {
            let keep = chromium_keeps(text)?;
            if keep && request.revision.is_none() {
                let root_owned = root.to_path_buf();
                let found = tokio::task::spawn_blocking(move || {
                    let path =
                        downloaded_executable(Browser::Chromium, &root_owned.join(CHROMIUM_DIR))?;
                    let revision = installed_revision(&root_owned).map(|r| format!("r{r}"));
                    Some((path, revision))
                })
                .await
                .map_err(|error| {
                    SeleniumBaseError::invalid_config(format!(
                        "chromium lookup panicked: {error:#}"
                    ))
                    .with_source(error)
                })?;
                if let Some((path, version)) = found {
                    return Ok(Installed {
                        path,
                        version,
                        driver: None,
                        copied_to: None,
                    });
                }
            }
            let snapshot = install_chromium_with_driver(request.revision, None).await?;
            Ok(Installed {
                path: snapshot.browser,
                version: Some(format!("r{}", snapshot.revision)),
                driver: snapshot.driver,
                copied_to: None,
            })
        }
    }
}

/// Checks that `dir`, where `--path` copies to, is a folder.
fn check_path_folder(dir: &Path) -> Result<(), SeleniumBaseError> {
    if dir.is_dir() {
        return Ok(());
    }
    Err(SeleniumBaseError::invalid_config(format!(
        "{} is not a folder; create it, or set {PATH_DIR_VARIABLE} to a folder on your PATH",
        dir.display()
    )))
}

/// Where `--path` copies a driver: the folder named by [`PATH_DIR_VARIABLE`], else
/// `/usr/local/bin`. `env` looks a variable up; `platform` is the system the program runs on
/// ([`Platform::current`]; `None` for one that is none of the three). Only Windows has no default.
///
/// # Errors
///
/// Returns an error on Windows when the variable is not set.
pub fn path_target_dir(
    env: &dyn Fn(&str) -> Option<String>,
    platform: Option<Platform>,
) -> Result<PathBuf, SeleniumBaseError> {
    match env(PATH_DIR_VARIABLE).filter(|dir| !dir.trim().is_empty()) {
        Some(dir) => Ok(PathBuf::from(dir)),
        None if platform == Some(Platform::Windows) => Err(SeleniumBaseError::invalid_config(
            format!("--path needs {PATH_DIR_VARIABLE} on Windows"),
        )),
        None => Ok(PathBuf::from(UNIX_PATH_DIR)),
    }
}

/// Copies `executable` into `dir` under its own name, and returns the copy's path.
///
/// Nothing is run with more privilege than the caller has: a folder that cannot be written
/// gives an error that says so, and `sudo` is never started. A symbolic link, a folder or any
/// other file that is not a regular one at the target is refused, never written through. The
/// copy is made beside the target and moved onto it, so a copy that fails leaves the old file.
///
/// # Errors
///
/// Returns an error when `dir` is not a folder, the target is not a regular file, or the copy
/// fails.
pub fn copy_to_path_dir(executable: &Path, dir: &Path) -> Result<PathBuf, SeleniumBaseError> {
    let name = executable.file_name().ok_or_else(|| {
        SeleniumBaseError::invalid_config(format!("{} names no file", executable.display()))
    })?;
    check_path_folder(dir)?;
    let target = dir.join(name);
    match fs::symlink_metadata(&target) {
        Ok(found) if found.file_type().is_symlink() => {
            return Err(SeleniumBaseError::invalid_config(format!(
                "{} is a symbolic link; it is not replaced",
                target.display()
            )));
        }
        Ok(found) if !found.is_file() => {
            return Err(SeleniumBaseError::invalid_config(format!(
                "{} is not a regular file; it is not replaced",
                target.display()
            )));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(not_written(dir, error)),
    }
    let mut temporary = name.to_os_string();
    temporary.push(".sbrs-copy");
    let temporary = dir.join(temporary);
    // A leftover of an earlier copy that was cut short.
    if let Err(error) = fs::remove_file(&temporary)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(path = %temporary.display(), %error, "could not remove stale temporary driver");
    }
    copy_then_move(executable, &temporary, &target).map_err(|error| {
        if let Err(rm_error) = fs::remove_file(&temporary)
            && rm_error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(path = %temporary.display(), error = %rm_error, "failed to remove temporary driver");
        }
        not_written(dir, error)
    })?;
    Ok(target)
}

/// Writes `from` to the new file `temporary` and moves it onto `target`.
fn copy_then_move(from: &Path, temporary: &Path, target: &Path) -> io::Result<()> {
    let mut input = fs::File::open(from)?;
    // `create_new` never opens an existing file, nor a link that is already there.
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temporary)?;
    io::copy(&mut input, &mut output)?;
    output.set_permissions(input.metadata()?.permissions())?;
    drop(output);
    make_runnable(temporary, CodeSignature::Keep).map_err(io::Error::other)?;
    fs::rename(temporary, target)
}

/// The error for a folder that could not be written.
fn not_written(dir: &Path, error: io::Error) -> SeleniumBaseError {
    if error.kind() == io::ErrorKind::PermissionDenied {
        SeleniumBaseError::invalid_config(format!(
            "cannot write into {}: {error}; run with sudo, or set {PATH_DIR_VARIABLE} to a folder \
             on your PATH",
            dir.display()
        ))
    } else {
        error.into()
    }
}

/// Makes `uc_driver-<version>/uc_driver`: a copy of `chromedriver`, patched by `patch`. One
/// that is already there is kept.
pub(crate) fn make_uc_driver(
    root: &Path,
    chromedriver: &Path,
    version: Option<&str>,
    patch: &dyn Fn(&Path) -> Result<(), SeleniumBaseError>,
) -> Result<PathBuf, SeleniumBaseError> {
    let name = if cfg!(windows) {
        "uc_driver.exe"
    } else {
        "uc_driver"
    };
    let folder = root.join(format!("uc_driver-{}", version.unwrap_or("local")));
    let target = folder.join(name);
    if target.is_file() {
        return Ok(target);
    }
    fs::create_dir_all(&folder)?;
    let partial = folder.join(format!("{name}.partial"));
    patched_copy(chromedriver, &partial, &target, patch).inspect_err(|_| {
        if let Err(rm_error) = fs::remove_file(&partial)
            && rm_error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(path = %partial.display(), error = %rm_error, "failed to remove partial patched driver");
        }
    })?;
    Ok(target)
}

/// Copies `from` to `partial`, patches it, and moves it onto `target`.
fn patched_copy(
    from: &Path,
    partial: &Path,
    target: &Path,
    patch: &dyn Fn(&Path) -> Result<(), SeleniumBaseError>,
) -> Result<(), SeleniumBaseError> {
    fs::copy(from, partial)?;
    patch(partial)?;

    fs::rename(partial, target)?;
    Ok(())
}

/// Downloads the chromedriver that matches the installed Chrome into
/// `./downloaded_drivers/` and returns the path of the executable.
///
/// A chromedriver only drives the Chrome of its own major version, so the driver
/// is the newest build of the installed Chrome's milestone, taken from Chrome for
/// Testing. When Chrome is not found, or Chrome for Testing lists no driver for
/// its version, the latest Stable driver is fetched instead. It only fetches
/// `chromedriver`; the CDP engine needs no driver at all. Needs network access.
///
/// # Errors
///
/// Fails if the platform is unsupported, the network request fails or the
/// archive cannot be unpacked.
///
/// ```no_run
/// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
/// let driver = seleniumbase_rs::cli::scripts::sb_install::install_drivers().await?;
/// println!("chromedriver is at {}", driver.display());
/// # Ok(())
/// # }
/// ```
pub async fn install_drivers() -> Result<PathBuf, SeleniumBaseError> {
    chromedriver_for(None, Browser::Chrome).await
}

/// One downloaded WebDriver artifact discovered inside a drivers directory
/// (such as `./downloaded_drivers/`).
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct DownloadedDriver {
    /// Driver family (`chromedriver`, `uc_driver`, `geckodriver`, or `msedgedriver`).
    pub name: DriverName,
    /// Version label from a versioned directory (`"159.0.8154.59"`, `"v0.37.1"`),
    /// or `None` for a flat executable directly under the drivers directory.
    pub version: Option<String>,
    /// Path to the executable inside the drivers directory.
    pub executable: PathBuf,
    /// Directory or file that owns this downloaded driver entry (removed by
    /// [`clean_downloaded_drivers`] when pruned).
    pub entry_path: PathBuf,
}

/// Summary of what [`clean_downloaded_drivers`] kept and removed.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub struct CleanReport {
    /// Entries removed from disk (or scheduled for removal when `dry_run` is `true`).
    pub removed: Vec<DownloadedDriver>,
    /// Entries left intact on disk.
    pub kept: Vec<DownloadedDriver>,
}

const UC_DRIVER_NAMES: [&str; 2] = ["uc_driver", "uc_driver.exe"];

/// Sort order for driver families in listings and clean reports.
const fn driver_sort_rank(name: DriverName) -> u8 {
    match name {
        DriverName::Chromedriver => 0,
        DriverName::UcDriver => 1,
        DriverName::Msedgedriver => 2,
        DriverName::Geckodriver => 3,
        DriverName::Cft => 4,
        DriverName::Chs => 5,
        DriverName::Chromium => 6,
    }
}

/// Sort key for a version label so newer numeric versions sort higher than older ones.
fn version_sort_key(version: Option<&str>) -> (u8, Vec<u32>, String) {
    let Some(text) = version else {
        return (0, Vec::new(), String::new());
    };
    let trimmed = text.strip_prefix('v').unwrap_or(text);
    let parsed: Option<Vec<u32>> = trimmed
        .split('.')
        .map(|part| part.parse::<u32>().ok())
        .collect();
    match parsed {
        Some(numbers) if !numbers.is_empty() => (2, numbers, text.to_owned()),
        _ => (1, Vec::new(), text.to_owned()),
    }
}

/// Matches a versioned driver directory name (for example `chromedriver-159.0.8154.59`)
/// to its driver family, candidate executable names, and version suffix.
fn parse_versioned_driver_dir(
    folder_name: &str,
) -> Option<(DriverName, &'static [&'static str], &str)> {
    const PREFIXES: [(&str, DriverName, &[&str]); 4] = [
        (
            "chromedriver-",
            DriverName::Chromedriver,
            &CHROMEDRIVER_NAMES,
        ),
        ("uc_driver-", DriverName::UcDriver, &UC_DRIVER_NAMES),
        ("geckodriver-", DriverName::Geckodriver, &GECKODRIVER_NAMES),
        (
            "msedgedriver-",
            DriverName::Msedgedriver,
            &MSEDGEDRIVER_NAMES,
        ),
    ];
    PREFIXES.iter().find_map(|&(prefix, name, executables)| {
        let version = folder_name.strip_prefix(prefix)?;
        (!version.is_empty()).then_some((name, executables, version))
    })
}

/// Matches a flat driver binary directly inside `downloaded_drivers/`.
fn parse_flat_driver_file(file_name: &str) -> Option<DriverName> {
    match file_name {
        "chromedriver" | "chromedriver.exe" => Some(DriverName::Chromedriver),
        "uc_driver" | "uc_driver.exe" => Some(DriverName::UcDriver),
        "geckodriver" | "geckodriver.exe" => Some(DriverName::Geckodriver),
        "msedgedriver" | "msedgedriver.exe" => Some(DriverName::Msedgedriver),
        _ => None,
    }
}

/// Lists downloaded WebDriver binaries under `root` (typically `./downloaded_drivers/`),
/// sorted by driver family and newest version first.
///
/// Browser downloads (`cft/`, `chs/`, `chromium/`) and Selenium Server jars are
/// excluded so driver listings and cleanups never touch them. Returns an empty
/// vector when `root` does not exist.
///
/// # Errors
///
/// Returns an I/O error if `root` exists but cannot be read.
pub fn list_downloaded_drivers(root: &Path) -> Result<Vec<DownloadedDriver>, SeleniumBaseError> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let path = entry.path();
        let name_os = entry.file_name();
        let Some(name_str) = name_os.to_str() else {
            continue;
        };
        if file_type.is_dir() {
            if let Some((driver_name, candidates, version)) = parse_versioned_driver_dir(name_str)
                && let Some(executable) = find_executable(&path, candidates)
            {
                found.push(DownloadedDriver {
                    name: driver_name,
                    version: Some(version.to_owned()),
                    executable,
                    entry_path: path,
                });
            }
        } else if file_type.is_file()
            && let Some(driver_name) = parse_flat_driver_file(name_str)
        {
            found.push(DownloadedDriver {
                name: driver_name,
                version: None,
                executable: path.clone(),
                entry_path: path,
            });
        }
    }
    found.sort_by(|left, right| {
        driver_sort_rank(left.name)
            .cmp(&driver_sort_rank(right.name))
            .then_with(|| {
                version_sort_key(right.version.as_deref())
                    .cmp(&version_sort_key(left.version.as_deref()))
            })
            .then_with(|| left.entry_path.cmp(&right.entry_path))
    });
    Ok(found)
}

/// Execution mode for [`clean_downloaded_drivers`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CleanMode {
    /// Remove pruned driver directories and files on disk.
    #[default]
    Execute,
    /// Preview which entries would be removed without deleting anything.
    DryRun,
}

impl CleanMode {
    /// Converts a boolean `--dry-run` flag into a [`CleanMode`].
    #[must_use]
    pub const fn from_dry_run(dry_run: bool) -> Self {
        if dry_run { Self::DryRun } else { Self::Execute }
    }

    /// Returns `true` when cleanup runs in preview-only mode.
    #[must_use]
    pub const fn is_dry_run(self) -> bool {
        matches!(self, Self::DryRun)
    }
}

/// Removes stale downloaded driver versions from `root`, keeping at most
/// `keep_per_driver` newest versioned directories for each driver family.
///
/// - When `keep_per_driver == 0`, every downloaded driver entry (both versioned
///   directories and flat driver binaries) is removed.
/// - When `keep_per_driver >= 1`, the newest `keep_per_driver` versioned
///   directories per driver family and any flat driver executable are kept, and
///   older versioned directories are removed.
/// - When `mode` is [`CleanMode::DryRun`], nothing is deleted and the returned
///   [`CleanReport`] shows what would be removed and kept.
/// - Downloaded browsers (`cft/`, `chs/`, `chromium/`) and Selenium Server jars
///   are never deleted. Symbolic links are refused rather than followed.
///
/// # Errors
///
/// Fails if `root` cannot be read, if a target entry is a symbolic link, or if
/// deleting an entry fails.
pub fn clean_downloaded_drivers(
    root: &Path,
    keep_per_driver: usize,
    mode: CleanMode,
) -> Result<CleanReport, SeleniumBaseError> {
    let listed = list_downloaded_drivers(root)?;
    let mut by_family: BTreeMap<u8, Vec<DownloadedDriver>> = BTreeMap::new();
    for item in listed {
        by_family
            .entry(driver_sort_rank(item.name))
            .or_default()
            .push(item);
    }

    let mut report = CleanReport::default();
    for entries in by_family.into_values() {
        if keep_per_driver == 0 {
            report.removed.extend(entries);
            continue;
        }
        let mut versioned_kept = 0_usize;
        for entry in entries {
            if entry.version.is_none() {
                report.kept.push(entry);
            } else if versioned_kept < keep_per_driver {
                versioned_kept += 1;
                report.kept.push(entry);
            } else {
                report.removed.push(entry);
            }
        }
    }

    if !mode.is_dry_run() {
        for entry in &report.removed {
            let meta = fs::symlink_metadata(&entry.entry_path)?;
            if meta.file_type().is_symlink() {
                return Err(SeleniumBaseError::invalid_config(format!(
                    "{} is a symbolic link; refusing to remove it",
                    entry.entry_path.display()
                )));
            }
            if meta.is_dir() {
                fs::remove_dir_all(&entry.entry_path)?;
            } else {
                fs::remove_file(&entry.entry_path)?;
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const EVERY_NAME: [DriverName; 7] = [
        DriverName::Chromedriver,
        DriverName::UcDriver,
        DriverName::Geckodriver,
        DriverName::Msedgedriver,
        DriverName::Cft,
        DriverName::Chs,
        DriverName::Chromium,
    ];

    #[test]
    fn the_programs_python_adds_are_read_and_read_back() {
        for (text, name) in [
            ("uc_driver", DriverName::UcDriver),
            ("uc-driver", DriverName::UcDriver),
            (" UCDRIVER ", DriverName::UcDriver),
            ("cft", DriverName::Cft),
            ("chs", DriverName::Chs),
            ("Chromium", DriverName::Chromium),
        ] {
            assert_eq!(
                text.parse::<DriverName>().expect("parse value"),
                name,
                "{text}"
            );
        }
        for name in EVERY_NAME {
            assert_eq!(
                name.to_string().parse::<DriverName>().expect("parse value"),
                name
            );
        }
        let browsers: Vec<_> = EVERY_NAME.into_iter().filter(|n| n.is_browser()).collect();
        assert_eq!(
            browsers,
            [DriverName::Cft, DriverName::Chs, DriverName::Chromium]
        );
        let error = "operadriver"
            .parse::<DriverName>()
            .expect_err("parse should fail")
            .to_string();
        for word in ["uc_driver", "cft", "chs", "chromium"] {
            assert!(error.contains(word), "{word} missing from {error}");
        }
    }

    #[test]
    fn a_request_asks_only_for_what_its_program_can_do() {
        assert!(
            InstallRequest::new(DriverName::Chromium)
                .revision(1_725_796)
                .validate()
                .is_ok()
        );
        for name in EVERY_NAME
            .into_iter()
            .filter(|n| *n != DriverName::Chromium)
        {
            let error = InstallRequest::new(name).revision(1).validate();
            let error = error.expect_err("error should fail").to_string();
            assert!(
                error.contains("--revision applies to chromium only"),
                "{name}: {error}"
            );
        }
        assert!(
            InstallRequest::new(DriverName::Chromium)
                .revision(0)
                .validate()
                .is_err()
        );
        for name in EVERY_NAME {
            let result = InstallRequest::new(name).copy_to_path(true).validate();
            assert_eq!(result.is_err(), name.is_browser(), "{name}");
        }
    }

    #[tokio::test]
    async fn a_contradiction_is_refused_before_anything_is_downloaded() {
        let request = InstallRequest::new(DriverName::Cft).copy_to_path(true);
        let error = install(&request)
            .await
            .expect_err("install should fail")
            .to_string();
        assert!(error.contains("--path copies drivers"), "{error}");
        let request = InstallRequest::new(DriverName::Chromedriver).revision(5);
        assert!(install(&request).await.is_err());
    }

    #[test]
    fn mlatest_needs_an_installed_browser_and_nothing_else_does() {
        for text in ["mlatest", " MLatest "] {
            let error = needs_browser(Some(text), None)
                .expect_err("needs browser should fail")
                .to_string();
            assert!(error.contains("no browser was found"), "{error}");
            assert!(needs_browser(Some(text), Some(150)).is_ok());
        }
        for text in [
            None,
            Some("browser"),
            Some("stable"),
            Some("keep"),
            Some("previous"),
        ] {
            assert!(needs_browser(text, None).is_ok(), "{text:?}");
        }
    }

    #[test]
    fn every_version_word_is_read_by_the_one_parser() {
        for word in [
            "stable",
            "beta",
            "dev",
            "canary",
            "latest",
            "previous",
            "latest-1",
            "mlatest",
            "browser",
            "keep",
            "150",
            "150.0.7500.0",
        ] {
            assert!(word.parse::<DriverVersion>().is_ok(), "{word}");
        }
    }

    #[test]
    fn a_browser_download_follows_the_installed_chrome_or_the_stable_release() {
        let stable = DriverVersion::Channel(ReleaseChannel::Stable);
        assert_eq!(
            browser_build(DriverVersion::MatchBrowser, Some(150)),
            DriverVersion::Milestone(150)
        );
        assert_eq!(browser_build(DriverVersion::Keep, None), stable);
        assert_eq!(browser_build(DriverVersion::MatchBrowser, None), stable);
        for kept in [
            DriverVersion::Previous,
            DriverVersion::Milestone(7),
            DriverVersion::Channel(ReleaseChannel::Beta),
        ] {
            assert_eq!(browser_build(kept.clone(), Some(150)), kept);
        }
    }

    #[test]
    fn chromium_has_revisions_so_only_latest_and_keep_are_versions() {
        for (text, keeps) in [
            (None, false),
            (Some("latest"), false),
            (Some("stable"), false),
            (Some(" KEEP "), true),
        ] {
            assert_eq!(
                chromium_keeps(text).expect("chromium keeps should succeed"),
                keeps,
                "{text:?}"
            );
        }
        for text in ["150", "beta", "mlatest"] {
            let error = chromium_keeps(Some(text))
                .expect_err("chromium keeps should fail")
                .to_string();
            assert!(error.contains("--revision"), "{error}");
        }
    }

    #[test]
    fn a_programs_version_is_the_one_its_folder_is_named_after() {
        let version = |path: &str, stem: &str| version_of(Path::new(path), stem);
        assert_eq!(
            version(
                "downloaded_drivers/chromedriver-141.0.7390.76/chromedriver",
                "chromedriver"
            )
            .as_deref(),
            Some("141.0.7390.76")
        );
        assert_eq!(
            version("d/geckodriver-v0.37.1/geckodriver", "geckodriver").as_deref(),
            Some("v0.37.1")
        );
        assert_eq!(
            version(
                "d/chromedriver-1.2.3.4/chromedriver_linux64/chromedriver",
                "chromedriver"
            )
            .as_deref(),
            Some("1.2.3.4")
        );
        assert_eq!(version("d/chromedriver", "chromedriver"), None);
        assert_eq!(version("d/cft/chrome", "cft"), None);
    }

    #[tokio::test]
    async fn keep_uses_the_newest_geckodriver_already_downloaded() {
        let root = tempfile::tempdir().expect("create temp directory");
        for tag in ["v0.36.0", "v0.37.1"] {
            let folder = root.path().join(format!("geckodriver-{tag}"));
            fs::create_dir_all(&folder).expect("create directory");
            fs::write(folder.join("geckodriver"), b"x").expect("write test file");
        }
        let found = geckodriver(root.path(), Some(" KEEP "))
            .await
            .expect("geckodriver should succeed");
        assert_eq!(
            found,
            root.path().join("geckodriver-v0.37.1").join("geckodriver")
        );
    }

    #[test]
    fn the_path_folder_comes_from_the_variable_else_usr_local_bin_and_windows_needs_it() {
        let set = |name: &str| (name == PATH_DIR_VARIABLE).then(|| "/opt/drivers".to_owned());
        let blank = |name: &str| (name == PATH_DIR_VARIABLE).then(|| "  ".to_owned());
        let unset = |_: &str| None::<String>;
        assert_eq!(
            path_target_dir(&set, Some(Platform::Linux)).expect("path target dir should succeed"),
            PathBuf::from("/opt/drivers")
        );
        assert_eq!(
            path_target_dir(&set, Some(Platform::Windows)).expect("path target dir should succeed"),
            PathBuf::from("/opt/drivers")
        );
        assert_eq!(
            path_target_dir(&unset, Some(Platform::MacOs)).expect("path target dir should succeed"),
            PathBuf::from("/usr/local/bin")
        );
        assert_eq!(
            path_target_dir(&blank, None).expect("path target dir should succeed"),
            PathBuf::from("/usr/local/bin")
        );
        for env in [&unset as &dyn Fn(&str) -> Option<String>, &blank] {
            let error = path_target_dir(env, Some(Platform::Windows))
                .expect_err("path target dir should fail")
                .to_string();
            assert!(
                error.contains("--path needs SB_DRIVER_PATH_DIR on Windows"),
                "{error}"
            );
        }
    }

    #[test]
    fn a_driver_is_copied_whole_and_an_older_copy_is_replaced() {
        let source = tempfile::tempdir().expect("create temp directory");
        let dest = tempfile::tempdir().expect("create temp directory");
        let driver = source.path().join("chromedriver");
        fs::write(&driver, b"first").expect("write test file");

        let copied =
            copy_to_path_dir(&driver, dest.path()).expect("copy to path dir should succeed");
        assert_eq!(copied, dest.path().join("chromedriver"));
        assert_eq!(fs::read(&copied).expect("read file bytes"), b"first");

        fs::write(&driver, b"second").expect("write test file");
        copy_to_path_dir(&driver, dest.path()).expect("copy to path dir should succeed");
        assert_eq!(fs::read(&copied).expect("read file bytes"), b"second");
        // No leftover of the copying remains beside it.
        let names: Vec<_> = fs::read_dir(dest.path())
            .expect("read directory")
            .map(|entry| entry.expect("entry should succeed").file_name())
            .collect();
        assert_eq!(names, ["chromedriver"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&copied)
                .expect("read file metadata")
                .permissions()
                .mode();
            assert_ne!(mode & 0o111, 0, "the copy can run: {mode:o}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_at_the_target_is_never_written_through() {
        let source = tempfile::tempdir().expect("create temp directory");
        let dest = tempfile::tempdir().expect("create temp directory");
        let elsewhere = tempfile::tempdir().expect("create temp directory");
        let driver = source.path().join("chromedriver");
        fs::write(&driver, b"new").expect("write test file");
        let precious = elsewhere.path().join("precious");
        fs::write(&precious, b"keep me").expect("write test file");
        let link = dest.path().join("chromedriver");

        std::os::unix::fs::symlink(&precious, &link).expect("fs::symlink should succeed");
        let error = copy_to_path_dir(&driver, dest.path())
            .expect_err("copy to path dir should fail")
            .to_string();
        assert!(error.contains("symbolic link"), "{error}");
        assert_eq!(fs::read(&precious).expect("read file bytes"), b"keep me");
        assert!(
            fs::symlink_metadata(&link)
                .expect("fs::symlink_metadata should succeed")
                .file_type()
                .is_symlink()
        );

        // A link that points nowhere is refused as well, not replaced.
        fs::remove_file(&link).expect("remove file");
        std::os::unix::fs::symlink(elsewhere.path().join("gone"), &link)
            .expect("fs::symlink should succeed");
        assert!(copy_to_path_dir(&driver, dest.path()).is_err());
        assert!(
            fs::symlink_metadata(&link)
                .expect("fs::symlink_metadata should succeed")
                .file_type()
                .is_symlink()
        );
        assert!(!elsewhere.path().join("gone").exists());
    }

    #[test]
    fn a_folder_that_is_missing_or_a_target_that_is_a_folder_is_refused() {
        let source = tempfile::tempdir().expect("create temp directory");
        let dest = tempfile::tempdir().expect("create temp directory");
        let driver = source.path().join("chromedriver");
        fs::write(&driver, b"x").expect("write test file");

        let error = copy_to_path_dir(&driver, &dest.path().join("nope"))
            .expect_err("copy to path dir should fail");
        assert!(error.to_string().contains("is not a folder"), "{error}");
        let error = copy_to_path_dir(&driver, &driver).expect_err("copy to path dir should fail");
        assert!(error.to_string().contains("is not a folder"), "{error}");

        fs::create_dir(dest.path().join("chromedriver")).expect("create directory");
        let error =
            copy_to_path_dir(&driver, dest.path()).expect_err("copy to path dir should fail");
        assert!(error.to_string().contains("not a regular file"), "{error}");
        assert!(dest.path().join("chromedriver").is_dir());
    }

    fn uc_name() -> &'static str {
        if cfg!(windows) {
            "uc_driver.exe"
        } else {
            "uc_driver"
        }
    }

    #[test]
    fn the_uc_driver_is_a_patched_copy_made_once() {
        let root = tempfile::tempdir().expect("create temp directory");
        let source = root.path().join("chromedriver-150.0.1.2");
        fs::create_dir_all(&source).expect("create directory");
        let source = source.join("chromedriver");
        fs::write(&source, b"driver cdc_").expect("write test file");
        let calls = AtomicUsize::new(0);
        let patch = |path: &Path| -> Result<(), SeleniumBaseError> {
            calls.fetch_add(1, Ordering::SeqCst);
            let mut bytes = fs::read(path)?;
            bytes.extend_from_slice(b"+patched");
            fs::write(path, bytes)?;
            Ok(())
        };

        let made = make_uc_driver(root.path(), &source, Some("150.0.1.2"), &patch)
            .expect("make uc driver should succeed");
        assert_eq!(
            made,
            root.path().join("uc_driver-150.0.1.2").join(uc_name())
        );
        assert_eq!(
            fs::read(&made).expect("read file bytes"),
            b"driver cdc_+patched"
        );
        assert_eq!(
            fs::read(&source).expect("read file bytes"),
            b"driver cdc_",
            "the original is untouched"
        );

        let again = make_uc_driver(root.path(), &source, Some("150.0.1.2"), &patch)
            .expect("make uc driver should succeed");
        assert_eq!(again, made);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "a driver that is there is kept"
        );
        let names: Vec<_> = fs::read_dir(made.parent().expect("path should have parent directory"))
            .expect("read directory")
            .map(|entry| entry.expect("entry should succeed").file_name())
            .collect();
        assert_eq!(names, [uc_name()]);

        let local = make_uc_driver(root.path(), &source, None, &patch)
            .expect("make uc driver should succeed");
        assert_eq!(local, root.path().join("uc_driver-local").join(uc_name()));
    }

    #[test]
    fn a_patch_that_fails_leaves_no_driver_behind() {
        let root = tempfile::tempdir().expect("create temp directory");
        let source = root.path().join("chromedriver");
        fs::write(&source, b"not a driver").expect("write test file");
        let patch = |_: &Path| -> Result<(), SeleniumBaseError> {
            Err(SeleniumBaseError::invalid_config("no marker to patch"))
        };
        let error = make_uc_driver(root.path(), &source, Some("1.2.3.4"), &patch)
            .expect_err("make uc driver should fail");
        assert!(error.to_string().contains("no marker to patch"), "{error}");
        let folder = root.path().join("uc_driver-1.2.3.4");
        assert_eq!(fs::read_dir(&folder).expect("read directory").count(), 0);
    }

    #[test]
    fn python_driver_names_are_read() {
        for (text, name) in [
            ("chromedriver", DriverName::Chromedriver),
            ("geckodriver", DriverName::Geckodriver),
            ("FirefoxDriver", DriverName::Geckodriver),
            ("edgedriver", DriverName::Msedgedriver),
            (" msedgedriver ", DriverName::Msedgedriver),
        ] {
            assert_eq!(
                text.parse::<DriverName>().expect("parse value"),
                name,
                "{text}"
            );
        }
        let error = "operadriver"
            .parse::<DriverName>()
            .expect_err("parse should fail");
        let text = error.to_string();
        assert!(
            text.contains("geckodriver") && text.contains("edgedriver"),
            "{text}"
        );
        assert_eq!(DriverName::Msedgedriver.to_string(), "msedgedriver");
    }

    #[tokio::test]
    async fn a_version_that_names_no_driver_is_refused_before_any_download() {
        for (name, version) in [
            (DriverName::Geckodriver, "v1"),
            (DriverName::Msedgedriver, "v155"),
            (DriverName::Chromedriver, "1.2.3"),
        ] {
            let error = install_driver(name, Some(version))
                .await
                .expect_err("install driver should fail");
            assert!(error.to_string().contains(version), "{name}: {error}");
        }
    }

    #[test]
    fn driver_resolution_adapts_to_selected_browser() {
        assert_eq!(
            DriverName::for_browser(Browser::Chrome),
            Some(DriverName::Chromedriver)
        );
        assert_eq!(
            DriverName::for_browser(Browser::Brave),
            Some(DriverName::Chromedriver)
        );
        assert_eq!(
            DriverName::for_browser(Browser::Opera),
            Some(DriverName::Chromedriver)
        );
        assert_eq!(
            DriverName::for_browser(Browser::Vivaldi),
            Some(DriverName::Chromedriver)
        );
        assert_eq!(
            DriverName::for_browser(Browser::Edge),
            Some(DriverName::Msedgedriver)
        );
        assert_eq!(
            DriverName::for_browser(Browser::Firefox),
            Some(DriverName::Geckodriver)
        );
        assert_eq!(DriverName::for_browser(Browser::Safari), None);
        assert_eq!(DriverName::for_browser(Browser::InternetExplorer), None);
        assert_eq!(DriverName::for_browser(Browser::Remote), None);

        assert_eq!(
            resolve_driver_for_browser(DriverName::Chromedriver, Some(Browser::Edge))
                .expect("resolve driver for browser should succeed"),
            DriverName::Msedgedriver
        );
        assert_eq!(
            resolve_driver_for_browser(DriverName::Chromedriver, Some(Browser::Firefox))
                .expect("resolve driver for browser should succeed"),
            DriverName::Geckodriver
        );
        for chromium in [
            Browser::Chrome,
            Browser::Chromium,
            Browser::Brave,
            Browser::Opera,
            Browser::Vivaldi,
        ] {
            assert_eq!(
                resolve_driver_for_browser(DriverName::Chromedriver, Some(chromium))
                    .expect("resolve driver for browser should succeed"),
                DriverName::Chromedriver
            );
            assert_eq!(
                resolve_driver_for_browser(DriverName::UcDriver, Some(chromium))
                    .expect("resolve driver for browser should succeed"),
                DriverName::UcDriver
            );
        }
        assert!(
            resolve_driver_for_browser(DriverName::Chromedriver, Some(Browser::Safari)).is_err()
        );
        assert!(resolve_driver_for_browser(DriverName::UcDriver, Some(Browser::Firefox)).is_err());
    }

    #[tokio::test]
    async fn install_for_browser_refuses_unsupported_browser_before_network() {
        let safari = install_for_browser(
            &InstallRequest::new(DriverName::Chromedriver),
            Some(Browser::Safari),
        )
        .await
        .expect_err("install for browser should fail");
        assert!(safari.to_string().contains("safaridriver"), "{safari}");

        let ff_uc = install_for_browser(
            &InstallRequest::new(DriverName::UcDriver),
            Some(Browser::Firefox),
        )
        .await
        .expect_err("install for browser should fail");
        assert!(ff_uc.to_string().contains("Chromium"), "{ff_uc}");
    }

    #[test]
    fn list_and_clean_downloaded_drivers_keep_newest_and_preserve_browsers() {
        let root = tempfile::tempdir().expect("create temp directory");
        assert!(
            list_downloaded_drivers(&root.path().join("missing"))
                .expect("list downloaded drivers should succeed")
                .is_empty()
        );

        let touch_in = |rel: &str| {
            let path = root.path().join(rel);
            fs::create_dir_all(path.parent().expect("path should have parent directory"))
                .expect("create directory");
            fs::write(&path, b"bin").expect("write test file");
            path
        };

        touch_in("chromedriver-157.0.7000.1/chromedriver");
        touch_in("chromedriver-159.0.8154.59/chromedriver-mac-arm64/chromedriver");
        touch_in("chromedriver-158.0.8000.10/chromedriver");
        touch_in("uc_driver-158.0.8000.10/uc_driver");
        touch_in("uc_driver-159.0.8154.59/uc_driver");
        touch_in("geckodriver-v0.35.0/geckodriver");
        touch_in("geckodriver-v0.37.1/geckodriver");
        touch_in("msedgedriver-158.0.3400.10/msedgedriver");
        touch_in("msedgedriver-159.0.3500.12/msedgedriver");
        touch_in("chromedriver");
        // Browsers and jars must never appear in driver listing or be removed.
        let cft = touch_in("cft/chrome");
        let jar = touch_in("selenium-server-4.51.0.jar");

        let listed =
            list_downloaded_drivers(root.path()).expect("list downloaded drivers should succeed");
        let summary: Vec<(DriverName, Option<&str>)> = listed
            .iter()
            .map(|entry| (entry.name, entry.version.as_deref()))
            .collect();
        assert_eq!(
            summary,
            vec![
                (DriverName::Chromedriver, Some("159.0.8154.59")),
                (DriverName::Chromedriver, Some("158.0.8000.10")),
                (DriverName::Chromedriver, Some("157.0.7000.1")),
                (DriverName::Chromedriver, None),
                (DriverName::UcDriver, Some("159.0.8154.59")),
                (DriverName::UcDriver, Some("158.0.8000.10")),
                (DriverName::Msedgedriver, Some("159.0.3500.12")),
                (DriverName::Msedgedriver, Some("158.0.3400.10")),
                (DriverName::Geckodriver, Some("v0.37.1")),
                (DriverName::Geckodriver, Some("v0.35.0")),
            ]
        );

        // Dry run predicts pruning without deleting anything.
        let dry = clean_downloaded_drivers(root.path(), 1, CleanMode::DryRun)
            .expect("clean downloaded drivers should succeed");
        assert_eq!(dry.removed.len(), 5);
        assert_eq!(dry.kept.len(), 5);
        assert!(root.path().join("chromedriver-157.0.7000.1").is_dir());

        // Real clean keeps newest 1 version per family plus flat chromedriver.
        let cleaned = clean_downloaded_drivers(root.path(), 1, CleanMode::Execute)
            .expect("clean downloaded drivers should succeed");
        assert_eq!(cleaned.removed.len(), 5);
        assert!(!root.path().join("chromedriver-157.0.7000.1").exists());
        assert!(!root.path().join("chromedriver-158.0.8000.10").exists());
        assert!(root.path().join("chromedriver-159.0.8154.59").is_dir());
        assert!(root.path().join("chromedriver").is_file());
        assert!(!root.path().join("geckodriver-v0.35.0").exists());
        assert!(root.path().join("geckodriver-v0.37.1").is_dir());
        assert!(cft.is_file(), "cft browser must stay untouched");
        assert!(jar.is_file(), "selenium-server jar must stay untouched");

        // keep_per_driver = 0 removes all remaining drivers (including flat binary),
        // still leaving browsers and jars intact.
        let wiped = clean_downloaded_drivers(root.path(), 0, CleanMode::Execute)
            .expect("clean downloaded drivers should succeed");
        assert_eq!(wiped.removed.len(), 5);
        assert!(wiped.kept.is_empty());
        assert!(
            list_downloaded_drivers(root.path())
                .expect("list downloaded drivers should succeed")
                .is_empty()
        );
        assert!(cft.is_file());
        assert!(jar.is_file());
    }
}
