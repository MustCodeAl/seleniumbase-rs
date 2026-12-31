//! Downloading Chrome for Testing: the chromedriver of a chosen version, and the
//! `cft` and `chs` browser builds.
//!
//! [Chrome for Testing] is Google's build of Chrome made for automation. It is
//! published per version, together with the chromedriver of the same version
//! and a headless-only `chrome-headless-shell`, and its JSON listings say which
//! version each release channel and each Chrome major version has.
//!
//! The downloads go through an HTTP client that can use a proxy, which is what
//! Python SeleniumBase's `--proxy-driver` asks for.
//!
//! On a terminal each archive shows a progress bar. A pipe prints nothing.
//!
//! [Chrome for Testing]: https://googlechromelabs.github.io/chrome-for-testing/

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::Client;
use serde_json::Value;

use crate::base::binaries::{CHROME_FOR_TESTING_DIR, CHROME_HEADLESS_SHELL_DIR, DOWNLOADS_DIR};
use crate::base::driver_access::{CodeSignature, make_runnable_async};
use crate::base::kind::Browser;
use crate::base::options::{DriverVersion, ReleaseChannel};
use crate::browser::binary_async::{
    downloaded_driver_async, downloaded_executable_async, find_executable_async,
};
use crate::browser::download_progress::{DownloadProgress, archive_name, platform_label};
use crate::error::{ErrorKind, SeleniumBaseError};

/// The listing of the newest build of every release channel.
const LAST_KNOWN_GOOD: &str = "https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json";

/// The listing of the newest build of every Chrome major version.
pub(crate) const MILESTONE_LISTING: &str = "https://googlechromelabs.github.io/chrome-for-testing/latest-versions-per-milestone-with-downloads.json";

/// Where every published build lives, by version and platform.
const STORAGE_ROOT: &str = "https://storage.googleapis.com/chrome-for-testing-public";

/// Where the listings and the archives are: the published addresses ([`Sources::PUBLISHED`]), or a
/// mock server in a test.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sources<'a> {
    /// The listing of the newest build of every release channel.
    pub(crate) last_known_good: &'a str,
    /// The listing of the newest build of every Chrome major version.
    pub(crate) milestone_listing: &'a str,
    /// Where every published build lives, by version and platform.
    pub(crate) storage_root: &'a str,
}

impl Sources<'static> {
    /// The addresses Google publishes.
    pub(crate) const PUBLISHED: Self = Self {
        last_known_good: LAST_KNOWN_GOOD,
        milestone_listing: MILESTONE_LISTING,
        storage_root: STORAGE_ROOT,
    };
}

/// The names a chromedriver executable goes by.
pub(crate) const CHROMEDRIVER_NAMES: [&str; 2] = ["chromedriver", "chromedriver.exe"];

/// A program that Chrome for Testing publishes.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Artifact {
    /// The driver.
    Chromedriver,
    /// The browser.
    Chrome,
    /// The headless-only browser.
    ChromeHeadlessShell,
}

impl Artifact {
    /// The name the listings and the archive file names give it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Chromedriver => "chromedriver",
            Self::Chrome => "chrome",
            Self::ChromeHeadlessShell => "chrome-headless-shell",
        }
    }
}

/// One downloadable build.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Build {
    /// The full version, such as `126.0.6478.126`.
    pub version: String,
    /// The URL of the archive for this platform.
    pub url: String,
}

/// The URL of the archive of `artifact` at `version` for `platform` (such as
/// `linux64` or `mac-arm64`).
#[must_use]
pub fn archive_url(artifact: Artifact, version: &str, platform: &str) -> String {
    archive_url_in(STORAGE_ROOT, artifact, version, platform)
}

/// [`archive_url`] with the address the builds live under given.
fn archive_url_in(storage_root: &str, artifact: Artifact, version: &str, platform: &str) -> String {
    let name = artifact.as_str();
    format!("{storage_root}/{version}/{platform}/{name}-{platform}.zip")
}

/// A proxy URL from the form Python SeleniumBase takes, `SERVER:PORT` or
/// `USER:PASS@SERVER:PORT`: it is an HTTP proxy unless a scheme says otherwise.
#[must_use]
pub fn proxy_url(spec: &str) -> String {
    if spec.contains("://") {
        spec.to_owned()
    } else {
        format!("http://{spec}")
    }
}

/// How long a download may take to reach the server, or the proxy.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a download may wait for its next bytes before it is given up.
///
/// It ends a stalled transfer, not a slow one: a large archive keeps going as
/// long as data arrives.
pub const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// An HTTP client for the downloads, going through `proxy` when one is given.
///
/// A server or proxy that cannot be reached within [`CONNECT_TIMEOUT`], or a
/// transfer that sends nothing for [`READ_TIMEOUT`], ends the download with an
/// error instead of waiting forever.
///
/// # Errors
///
/// Returns an error if the proxy is not a URL the client accepts.
pub fn http_client(proxy: Option<&str>) -> Result<Client, SeleniumBaseError> {
    http_client_with(proxy, READ_TIMEOUT)
}

/// [`http_client`] that gives up on a transfer silent for `read_timeout`.
///
/// # Errors
///
/// Returns an error if the proxy is not a URL the client accepts.
fn http_client_with(
    proxy: Option<&str>,
    read_timeout: Duration,
) -> Result<Client, SeleniumBaseError> {
    crate::install_tls_provider();
    let mut builder = Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(read_timeout);
    if let Some(proxy) = proxy {
        let url = proxy_url(proxy);
        let proxy = reqwest::Proxy::all(&url).map_err(|error| {
            // The text can hold a password, so the URL is left out.
            SeleniumBaseError::new(
                ErrorKind::InvalidConfig("the proxy for downloads is not valid".to_owned()),
                error,
            )
        })?;
        builder = builder.proxy(proxy);
    }
    builder.build().map_err(|error| {
        SeleniumBaseError::new(
            ErrorKind::Download {
                url: "(client)".to_owned(),
                reason: "failed to build HTTP client".to_owned(),
            },
            error,
        )
    })
}

/// Fetches `url` and reads it as JSON.
async fn fetch_json(client: &Client, url: &str) -> Result<Value, SeleniumBaseError> {
    let response = client.get(url).send().await.map_err(|error| {
        SeleniumBaseError::new(
            ErrorKind::Download {
                url: url.to_owned(),
                reason: "download request failed".to_owned(),
            },
            error,
        )
    })?;
    if !response.status().is_success() {
        return Err(SeleniumBaseError::network(
            url,
            response.status().as_u16(),
            response.status().to_string(),
        ));
    }
    response.json().await.map_err(|error| {
        SeleniumBaseError::new(
            ErrorKind::Download {
                url: url.to_owned(),
                reason: "invalid JSON in download response".to_owned(),
            },
            error,
        )
    })
}

/// Fetches `url` and returns its bytes, refusing a body of more than
/// `max_bytes` when a limit is given.
pub(crate) async fn fetch_bytes(
    client: &Client,
    url: &str,
    max_bytes: Option<u64>,
) -> Result<Vec<u8>, SeleniumBaseError> {
    read_body(client, url, max_bytes, DownloadProgress::quiet()).await
}

/// Reads the body of `url`, drawing `progress` as the bytes arrive.
///
/// A body larger than `max_bytes` is refused when a limit is given, including
/// one that grows past the length the server announced.
async fn read_body(
    client: &Client,
    url: &str,
    max_bytes: Option<u64>,
    progress: DownloadProgress,
) -> Result<Vec<u8>, SeleniumBaseError> {
    let mut response = client.get(url).send().await.map_err(|error| {
        SeleniumBaseError::new(
            ErrorKind::Download {
                url: url.to_owned(),
                reason: "download request failed".to_owned(),
            },
            error,
        )
    })?;
    if !response.status().is_success() {
        return Err(SeleniumBaseError::network(
            url,
            response.status().as_u16(),
            response.status().to_string(),
        ));
    }
    let too_big = |limit: u64| {
        SeleniumBaseError::download(url, format!("the download is larger than {limit} bytes"))
    };
    let length = response.content_length();
    if let (Some(limit), Some(announced)) = (max_bytes, length)
        && announced > limit
    {
        return Err(too_big(limit));
    }
    progress.start(length);
    let mut bytes = Vec::new();
    // Read piece by piece, so a server that sends more than it announced is
    // stopped at the limit instead of filling the memory.
    while let Some(chunk) = response.chunk().await.map_err(|error| {
        SeleniumBaseError::new(
            ErrorKind::Download {
                url: url.to_owned(),
                reason: "failed while reading response body".to_owned(),
            },
            error,
        )
    })? {
        bytes.extend_from_slice(&chunk);
        progress.advance(chunk.len() as u64);
        if let Some(limit) = max_bytes
            && bytes.len() as u64 > limit
        {
            progress.finish();
            return Err(too_big(limit));
        }
    }
    progress.finish();
    Ok(bytes)
}

/// The URL of `artifact` for `platform` in the `downloads` object of a listing.
fn listed_url(downloads: &Value, artifact: Artifact, platform: &str) -> Option<String> {
    downloads
        .get(artifact.as_str())?
        .as_array()?
        .iter()
        .find(|download| download["platform"].as_str() == Some(platform))
        .and_then(|download| download["url"].as_str())
        .map(str::to_owned)
}

/// The build a release channel has, from the last-known-good listing.
///
/// # Errors
///
/// Returns an error if the listing has no such channel, or no archive of
/// `artifact` for `platform`.
pub fn channel_build(
    listing: &Value,
    channel: ReleaseChannel,
    artifact: Artifact,
    platform: &str,
) -> Result<Build, SeleniumBaseError> {
    let name = channel.listing_name();
    let entry = &listing["channels"][name];
    build_of(entry, artifact, platform, &format!("the {name} channel"))
}

/// The newest build of Chrome `major`, from the per-milestone listing.
///
/// # Errors
///
/// Returns an error if the listing has no such milestone, or no archive of
/// `artifact` for `platform`.
pub fn milestone_build(
    listing: &Value,
    major: u32,
    artifact: Artifact,
    platform: &str,
) -> Result<Build, SeleniumBaseError> {
    let entry = &listing["milestones"][major.to_string().as_str()];
    build_of(entry, artifact, platform, &format!("Chrome {major}"))
}

fn build_of(
    entry: &Value,
    artifact: Artifact,
    platform: &str,
    what: &str,
) -> Result<Build, SeleniumBaseError> {
    let version = entry["version"].as_str().ok_or_else(|| {
        SeleniumBaseError::unsupported(format!("Chrome for Testing lists no build for {what}"))
    })?;
    let url = listed_url(&entry["downloads"], artifact, platform).ok_or_else(|| {
        SeleniumBaseError::unsupported(format!(
            "Chrome for Testing has no {} for {what} on {platform}",
            artifact.as_str()
        ))
    })?;
    Ok(Build {
        version: version.to_owned(),
        url,
    })
}

/// Works out which build `version` means for `artifact`.
///
/// `browser_major` is the major version of the installed browser, which is what
/// [`DriverVersion::MatchBrowser`] follows; without it the stable build is used.
///
/// # Errors
///
/// Returns an error if a listing cannot be fetched or has no such build.
pub async fn resolve_build(
    client: &Client,
    version: &DriverVersion,
    artifact: Artifact,
    platform: &str,
    browser_major: Option<u32>,
) -> Result<Build, SeleniumBaseError> {
    resolve_build_from(
        &Sources::PUBLISHED,
        client,
        version,
        artifact,
        platform,
        browser_major,
    )
    .await
}

/// Minimum Chromium major version published in Chrome for Testing's milestone
/// listing (Chrome 113 was the first CfT release). Versions below this — such
/// as Vivaldi's marketing version `7.x` — are never CfT milestones.
const MIN_CFT_MILESTONE: u32 = 113;

/// [`resolve_build`] with the addresses of the listings and the archives given.
pub(crate) async fn resolve_build_from(
    sources: &Sources<'_>,
    client: &Client,
    version: &DriverVersion,
    artifact: Artifact,
    platform: &str,
    browser_major: Option<u32>,
) -> Result<Build, SeleniumBaseError> {
    match version {
        DriverVersion::Exact(exact) => Ok(Build {
            version: exact.clone(),
            url: archive_url_in(sources.storage_root, artifact, exact, platform),
        }),
        DriverVersion::Channel(channel) => {
            let listing = fetch_json(client, sources.last_known_good).await?;
            channel_build(&listing, *channel, artifact, platform)
        }
        DriverVersion::Milestone(major) => {
            let listing = fetch_json(client, sources.milestone_listing).await?;
            milestone_build(&listing, *major, artifact, platform)
        }
        DriverVersion::Previous => {
            let listing = fetch_json(client, sources.last_known_good).await?;
            let stable = channel_build(&listing, ReleaseChannel::Stable, artifact, platform)?;
            let major = DriverVersion::major_before(&stable.version)?;
            let listing = fetch_json(client, sources.milestone_listing).await?;
            milestone_build(&listing, major, artifact, platform)
        }
        // A driver kept on disk is looked for before this is asked; the one
        // that is downloaded when none is there follows the browser.
        DriverVersion::MatchBrowser | DriverVersion::Keep => match browser_major {
            Some(major) if major >= MIN_CFT_MILESTONE => {
                let listing = fetch_json(client, sources.milestone_listing).await?;
                match milestone_build(&listing, major, artifact, platform) {
                    Ok(build) => Ok(build),
                    Err(error) if matches!(error.kind(), ErrorKind::Unsupported(_)) => {
                        tracing::warn!(
                            major,
                            %error,
                            "browser milestone is not in Chrome for Testing; falling back to stable build"
                        );
                        let stable = fetch_json(client, sources.last_known_good).await?;
                        channel_build(&stable, ReleaseChannel::Stable, artifact, platform)
                    }
                    Err(error) => Err(error),
                }
            }
            Some(major) => {
                tracing::warn!(
                    major,
                    min_milestone = MIN_CFT_MILESTONE,
                    "detected browser major {major} is below Chrome for Testing's earliest milestone; using the stable build"
                );
                let listing = fetch_json(client, sources.last_known_good).await?;
                channel_build(&listing, ReleaseChannel::Stable, artifact, platform)
            }
            None => {
                tracing::warn!(
                    "the installed browser's version could not be read; using the stable build"
                );
                let listing = fetch_json(client, sources.last_known_good).await?;
                channel_build(&listing, ReleaseChannel::Stable, artifact, platform)
            }
        },
    }
}

/// The most a gzip-compressed tar archive may unpack to.
const MAX_UNPACKED_TAR_BYTES: u64 = 512 * 1024 * 1024;

/// Unpacks a zip archive, or a gzip-compressed tar archive (geckodriver's form
/// on Linux and macOS), into `dest`, which must not exist yet.
fn unpack(archive: &[u8], dest: &Path) -> Result<(), SeleniumBaseError> {
    if archive.starts_with(&[0x1f, 0x8b]) {
        return unpack_tar_gz(archive, dest);
    }
    crate::common::zip_util::unpack_zip_preserving_metadata(
        archive,
        dest,
        crate::common::zip_util::ZipErrorDomain::Download { url: "(archive)" },
    )
}

/// Unpacks a gzip-compressed tar archive into `dest`.
///
/// `tar` skips an entry whose path holds `..` and never writes outside `dest`;
/// the unpacked size is capped at [`MAX_UNPACKED_TAR_BYTES`], so a small
/// archive cannot fill the disk.
fn unpack_tar_gz(archive: &[u8], dest: &Path) -> Result<(), SeleniumBaseError> {
    use std::io::Read as _;
    fs::create_dir_all(dest)?;
    let decoder = flate2::read::GzDecoder::new(archive).take(MAX_UNPACKED_TAR_BYTES);
    let mut tar = tar::Archive::new(decoder);
    tar.set_overwrite(true);
    tar.unpack(dest).map_err(|error| {
        SeleniumBaseError::new(
            ErrorKind::Download {
                url: "(archive)".to_owned(),
                reason: "cannot unpack the archive".to_owned(),
            },
            error,
        )
    })
}

/// How archive installation behaves when `dest` already exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnpackConflict {
    /// Keep an existing `dest` untouched (safe for concurrent installs of versioned folders).
    KeepExisting,
    /// Atomically move an existing `dest` aside and replace it with the freshly unpacked folder.
    ReplaceExisting,
}

/// A path next to `path` whose file name has `suffix` added.
#[cfg(test)]
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

fn is_dest_occupied(error: &std::io::Error, dest: &Path) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::DirectoryNotEmpty
    ) || (error.kind() == std::io::ErrorKind::PermissionDenied && dest.exists())
}

/// Unpacks `archive` into a unique sibling staging directory and publishes it to `dest`.
///
/// Concurrent callers never collide on a shared `.partial` path. Under
/// [`UnpackConflict::KeepExisting`], a racing winner's `dest` is left untouched;
/// under [`UnpackConflict::ReplaceExisting`], any previous `dest` is swapped out
/// atomically via a unique backup directory so bad archives leave `dest` intact.
pub(crate) fn unpack_into_dest(
    archive: &[u8],
    dest: &Path,
    conflict: UnpackConflict,
) -> Result<(), SeleniumBaseError> {
    let parent = dest
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let staging = tempfile::Builder::new()
        .prefix(".partial-")
        .tempdir_in(parent)?;
    unpack(archive, staging.path())?;
    match conflict {
        UnpackConflict::KeepExisting => publish_keep_existing(staging, dest),
        UnpackConflict::ReplaceExisting => publish_replace_existing(staging, parent, dest),
    }
}

fn publish_keep_existing(staging: tempfile::TempDir, dest: &Path) -> Result<(), SeleniumBaseError> {
    match fs::rename(staging.path(), dest) {
        Ok(()) => {
            let _ = staging.keep();
            Ok(())
        }
        Err(error) if is_dest_occupied(&error, dest) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn publish_replace_existing(
    staging: tempfile::TempDir,
    parent: &Path,
    dest: &Path,
) -> Result<(), SeleniumBaseError> {
    const MAX_ATTEMPTS: usize = 32;
    let mut last_error = None;
    for _ in 0..MAX_ATTEMPTS {
        match fs::rename(staging.path(), dest) {
            Ok(()) => {
                let _ = staging.keep();
                return Ok(());
            }
            Err(error) if is_dest_occupied(&error, dest) => {
                last_error = Some(error);
                let backup = tempfile::Builder::new()
                    .prefix(".replaced-")
                    .tempdir_in(parent)?;
                let backup_slot = backup.path().join("prev");
                match fs::rename(dest, &backup_slot) {
                    Ok(()) => match fs::rename(staging.path(), dest) {
                        Ok(()) => {
                            let _ = staging.keep();
                            return Ok(());
                        }
                        Err(race_err) if is_dest_occupied(&race_err, dest) => {
                            last_error = Some(race_err);
                            std::thread::yield_now();
                        }
                        Err(other_err) => {
                            if let Err(restore_err) = fs::rename(&backup_slot, dest) {
                                tracing::warn!(
                                    %restore_err,
                                    dest = %dest.display(),
                                    "could not restore previous folder after unpack rename error",
                                );
                            }
                            return Err(other_err.into());
                        }
                    },
                    Err(move_err) if move_err.kind() == std::io::ErrorKind::NotFound => {
                        std::thread::yield_now();
                    }
                    Err(move_err) => return Err(move_err.into()),
                }
            }
            Err(error) => return Err(error.into()),
        }
    }
    Err(last_error
        .unwrap_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "concurrent replacement contention",
            )
        })
        .into())
}

/// Unpacks `archive` into `dest`, replacing what was there. The old folder goes
/// only after the new one unpacked completely.
#[cfg(test)]
pub(crate) fn replace_with_unpacked(archive: &[u8], dest: &Path) -> Result<(), SeleniumBaseError> {
    unpack_into_dest(archive, dest, UnpackConflict::ReplaceExisting)
}

/// Downloads the archive at `url`, at most `max_bytes` of it when a limit is
/// given, and unpacks it into `dest`.
///
/// On a terminal a progress bar shows the bytes. A pipe prints nothing.
pub(crate) async fn install_archive(
    client: &Client,
    url: &str,
    dest: &Path,
    max_bytes: Option<u64>,
    conflict: UnpackConflict,
) -> Result<(), SeleniumBaseError> {
    let progress = DownloadProgress::on_stdout(archive_name(url));
    let bytes = read_body(client, url, max_bytes, progress).await?;
    let dest = dest.to_owned();
    tokio::task::spawn_blocking(move || unpack_into_dest(&bytes, &dest, conflict))
        .await
        .map_err(|error| {
            SeleniumBaseError::new(
                ErrorKind::Download {
                    url: "(unpack)".to_owned(),
                    reason: "failed to join archive unpack task".to_owned(),
                },
                error,
            )
        })?
}

/// Async wrapper around [`downloaded_chromedriver_for_major`] for Tokio callers.
async fn downloaded_chromedriver_for_major_async(root: PathBuf, major: u32) -> Option<PathBuf> {
    downloaded_for_major_async(root, "chromedriver", major, &CHROMEDRIVER_NAMES).await
}

/// A driver of browser `major` already in `root`, if any: the newest folder
/// called `<stem>-<major>.<...>` that holds an executable called one of `names`.
pub(crate) fn downloaded_for_major(
    root: &Path,
    stem: &str,
    major: u32,
    names: &[&str],
) -> Option<PathBuf> {
    let prefix = format!("{stem}-{major}.");
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::warn!(%error, root = %root.display(), "could not read driver cache directory");
            return None;
        }
    };
    let mut folders: Vec<PathBuf> = entries
        .filter_map(|entry| match entry {
            Ok(entry) => Some(entry),
            Err(error) => {
                tracing::warn!(%error, root = %root.display(), "could not read driver cache entry");
                None
            }
        })
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(&prefix))
        })
        .map(|entry| entry.path())
        .collect();
    folders.sort();
    folders
        .iter()
        .rev()
        .find_map(|folder| crate::base::binaries::find_executable(folder, names))
}

/// Async wrapper around [`downloaded_for_major`] for callers on a Tokio runtime.
pub(crate) async fn downloaded_for_major_async(
    root: PathBuf,
    stem: &'static str,
    major: u32,
    names: &'static [&'static str],
) -> Option<PathBuf> {
    match tokio::task::spawn_blocking(move || downloaded_for_major(&root, stem, major, names)).await
    {
        Ok(found) => found,
        Err(error) => {
            tracing::warn!(%error, "downloaded_for_major task failed");
            None
        }
    }
}

/// Makes sure the chromedriver `version` means is in `downloaded_drivers/`, and
/// returns its path.
///
/// Each build has its own folder, `downloaded_drivers/chromedriver-<version>/`,
/// so drivers of different versions live side by side. A driver of the wanted
/// major version that is already there is used without asking the network.
/// `browser_major` is what [`DriverVersion::MatchBrowser`] follows. `proxy` is
/// a proxy for the downloads (`SERVER:PORT` or `USER:PASS@SERVER:PORT`).
///
/// # Errors
///
/// Returns an error if the build cannot be found or downloaded, or its archive
/// holds no chromedriver.
pub async fn install_chromedriver(
    version: &DriverVersion,
    browser_major: Option<u32>,
    proxy: Option<&str>,
) -> Result<PathBuf, SeleniumBaseError> {
    install_chromedriver_in(Path::new(DOWNLOADS_DIR), version, browser_major, proxy).await
}

pub(crate) async fn install_chromedriver_in(
    root: &Path,
    version: &DriverVersion,
    browser_major: Option<u32>,
    proxy: Option<&str>,
) -> Result<PathBuf, SeleniumBaseError> {
    install_chromedriver_from(&Sources::PUBLISHED, root, version, browser_major, proxy).await
}

/// [`install_chromedriver_in`] with the addresses of the listings and the archives given.
pub(crate) async fn install_chromedriver_from(
    sources: &Sources<'_>,
    root: &Path,
    version: &DriverVersion,
    browser_major: Option<u32>,
    proxy: Option<&str>,
) -> Result<PathBuf, SeleniumBaseError> {
    if *version == DriverVersion::Keep
        && let Some(found) =
            downloaded_driver_async(root.to_path_buf(), "chromedriver", &CHROMEDRIVER_NAMES).await
    {
        return Ok(found);
    }
    let known_major = match version {
        DriverVersion::Milestone(major) => Some(*major),
        DriverVersion::MatchBrowser | DriverVersion::Keep => browser_major,
        _ => None,
    };
    if let Some(major) = known_major
        && let Some(found) =
            downloaded_chromedriver_for_major_async(root.to_path_buf(), major).await
    {
        return Ok(found);
    }
    if let DriverVersion::Exact(exact) = version
        && let Some(found) = find_executable_async(
            root.join(format!("chromedriver-{exact}")),
            &CHROMEDRIVER_NAMES,
        )
        .await
    {
        return Ok(found);
    }

    let client = http_client(proxy)?;
    let build = resolve_build_from(
        sources,
        &client,
        version,
        Artifact::Chromedriver,
        platform_label()?,
        browser_major,
    )
    .await?;
    let folder = root.join(format!("chromedriver-{}", build.version));
    if let Some(found) = find_executable_async(folder.clone(), &CHROMEDRIVER_NAMES).await {
        return Ok(found);
    }
    install_archive(
        &client,
        &build.url,
        &folder,
        None,
        UnpackConflict::KeepExisting,
    )
    .await?;
    let executable = find_executable_async(folder, &CHROMEDRIVER_NAMES)
        .await
        .ok_or_else(|| {
            SeleniumBaseError::download(&build.url, "the archive holds no chromedriver")
        })?;
    make_runnable_async(executable.clone(), CodeSignature::Keep).await?;
    Ok(executable)
}

/// Downloads Chrome for Testing (`--cft`) into `downloaded_drivers/cft/`,
/// replacing an earlier download, and returns the browser's program.
///
/// # Errors
///
/// Returns an error if `version` is [`DriverVersion::MatchBrowser`], which names
/// no build, if the build cannot be found or downloaded, or its archive holds no
/// browser.
pub async fn install_chrome_for_testing(
    version: &DriverVersion,
    proxy: Option<&str>,
) -> Result<PathBuf, SeleniumBaseError> {
    install_browser_in(
        Path::new(DOWNLOADS_DIR),
        Browser::ChromeForTesting,
        version,
        proxy,
    )
    .await
}

/// Downloads `chrome-headless-shell` (`--chs`) into `downloaded_drivers/chs/`,
/// replacing an earlier download, and returns its program.
///
/// # Errors
///
/// Errors as [`install_chrome_for_testing`] does.
pub async fn install_chrome_headless_shell(
    version: &DriverVersion,
    proxy: Option<&str>,
) -> Result<PathBuf, SeleniumBaseError> {
    install_browser_in(
        Path::new(DOWNLOADS_DIR),
        Browser::ChromeHeadlessShell,
        version,
        proxy,
    )
    .await
}

pub(crate) async fn install_browser_in(
    root: &Path,
    browser: Browser,
    version: &DriverVersion,
    proxy: Option<&str>,
) -> Result<PathBuf, SeleniumBaseError> {
    install_browser_from(&Sources::PUBLISHED, root, browser, version, proxy).await
}

/// [`install_browser_in`] with the addresses of the listings and the archives given.
pub(crate) async fn install_browser_from(
    sources: &Sources<'_>,
    root: &Path,
    browser: Browser,
    version: &DriverVersion,
    proxy: Option<&str>,
) -> Result<PathBuf, SeleniumBaseError> {
    let (artifact, folder) = match browser {
        Browser::ChromeForTesting => (Artifact::Chrome, CHROME_FOR_TESTING_DIR),
        Browser::ChromeHeadlessShell => (Artifact::ChromeHeadlessShell, CHROME_HEADLESS_SHELL_DIR),
        other => {
            return Err(SeleniumBaseError::unsupported(format!(
                "Chrome for Testing does not publish {other}"
            )));
        }
    };
    if *version == DriverVersion::MatchBrowser {
        return Err(SeleniumBaseError::invalid_config(
            "a browser download needs a channel, a major version or a full version, not `browser`",
        ));
    }
    let client = http_client(proxy)?;
    let build =
        resolve_build_from(sources, &client, version, artifact, platform_label()?, None).await?;
    let dest = root.join(folder);
    install_archive(
        &client,
        &build.url,
        &dest,
        None,
        UnpackConflict::ReplaceExisting,
    )
    .await?;
    let executable = downloaded_executable_async(browser, dest.clone())
        .await
        .ok_or_else(|| {
            SeleniumBaseError::download(&build.url, "the archive holds no browser program")
        })?;
    make_runnable_async(executable.clone(), CodeSignature::Keep).await?;
    tracing::info!(version = %build.version, path = %executable.display(), "downloaded {browser}");
    Ok(executable)
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use serde_json::json;
    use zip::write::SimpleFileOptions;

    use super::*;

    /// A server that takes the connection and then says nothing ends the
    /// download with an error naming the URL once the read timeout passes,
    /// instead of hanging the launch that asked for the driver.
    #[tokio::test]
    async fn a_server_that_stops_answering_ends_the_download() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test TCP listener");
        let address = listener.local_addr().expect("read local socket address");
        let silent = tokio::spawn(async move {
            let (_stream, _) = listener.accept().await.expect("accept incoming connection");
            // Held open, never answered.
            std::future::pending::<()>().await;
        });

        let client = http_client_with(None, Duration::from_millis(300))
            .expect("http client with should succeed");
        let url = format!("http://{address}/listing.json");
        let fetched = tokio::time::timeout(Duration::from_secs(10), fetch_json(&client, &url))
            .await
            .expect("the read timeout ends the request");
        let error = fetched.expect_err("fetched should fail").to_string();
        assert!(error.contains(&url), "{error}");
        silent.abort();
    }

    // (the real network is never reached; the archives are named for this machine's platform)

    use httpmock::prelude::*;

    /// An archive of Chrome for Testing: the `program` in a folder of its own, as Google packs it.
    fn archive_with(program: &str) -> Vec<u8> {
        let platform = platform_label().expect("platform label should succeed");
        zip_of(&[(
            &format!("{program}-{platform}/{program}"),
            b"#!/bin/sh\n",
            0o755,
        )])
    }

    /// A listing of the newest stable build whose download of `artifact` is `url`.
    fn stable_listing_with(artifact: Artifact, version: &str, url: &str) -> Value {
        json!({
            "channels": { "Stable": { "version": version, "downloads": {
                artifact.as_str(): [{ "platform": platform_label().expect("platform label should succeed"), "url": url }]
            } } }
        })
    }

    #[test_log::test(tokio::test)]
    async fn an_exact_chromedriver_is_downloaded_from_the_storage_once() {
        let server = MockServer::start_async().await;
        let platform = platform_label().expect("platform label should succeed");
        let archive = server
            .mock_async(|when, then| {
                when.method(GET)
                    .path(format!("/126.0.1.1/{platform}/chromedriver-{platform}.zip"));
                then.status(200).body(archive_with("chromedriver"));
            })
            .await;
        let (base, unused) = (server.base_url(), server.url("/unused.json"));
        let sources = Sources {
            last_known_good: &unused,
            milestone_listing: &unused,
            storage_root: &base,
        };
        let root = tempfile::tempdir().expect("create temp directory");
        let version = DriverVersion::Exact("126.0.1.1".into());

        let found = install_chromedriver_from(&sources, root.path(), &version, None, None)
            .await
            .expect("install chromedriver from should succeed");
        let again = install_chromedriver_from(&sources, root.path(), &version, None, None)
            .await
            .expect("install chromedriver from should succeed");

        assert_eq!(
            found,
            root.path().join(format!(
                "chromedriver-126.0.1.1/chromedriver-{platform}/chromedriver"
            ))
        );
        assert_eq!(again, found, "the second call finds it on disk");
        archive.assert_calls_async(1).await;
    }

    #[test_log::test(tokio::test)]
    async fn a_channel_is_read_from_the_listing_and_its_archive_from_the_url_it_names() {
        let server = MockServer::start_async().await;
        let download = server.url("/stable/chromedriver.zip");
        let listing = server
            .mock_async(|when, then| {
                when.method(GET).path("/last-known-good.json");
                then.status(200).json_body(stable_listing_with(
                    Artifact::Chromedriver,
                    "126.0.6478.126",
                    &download,
                ));
            })
            .await;
        let archive = server
            .mock_async(|when, then| {
                when.method(GET).path("/stable/chromedriver.zip");
                then.status(200).body(archive_with("chromedriver"));
            })
            .await;
        let (last_known_good, unused) = (
            server.url("/last-known-good.json"),
            server.url("/unused.json"),
        );
        let sources = Sources {
            last_known_good: &last_known_good,
            milestone_listing: &unused,
            storage_root: &unused,
        };
        let root = tempfile::tempdir().expect("create temp directory");

        let found = install_chromedriver_from(
            &sources,
            root.path(),
            &DriverVersion::Channel(ReleaseChannel::Stable),
            None,
            None,
        )
        .await
        .expect("install chromedriver from should succeed");

        listing.assert_async().await;
        archive.assert_async().await;
        let platform = platform_label().expect("platform label should succeed");
        assert_eq!(
            found,
            root.path().join(format!(
                "chromedriver-126.0.6478.126/chromedriver-{platform}/chromedriver"
            ))
        );
    }

    #[test_log::test(tokio::test)]
    async fn the_driver_that_follows_the_browser_comes_from_the_milestone_listing() {
        let server = MockServer::start_async().await;
        let download = server.url("/m126/chromedriver.zip");
        let listing = server
            .mock_async(|when, then| {
                when.method(GET).path("/milestones.json");
                then.status(200).json_body(json!({
                    "milestones": { "126": { "version": "126.0.6478.182", "downloads": {
                        "chromedriver": [{
                            "platform": platform_label().expect("platform label should succeed"),
                            "url": download,
                        }]
                    } } }
                }));
            })
            .await;
        let archive = server
            .mock_async(|when, then| {
                when.method(GET).path("/m126/chromedriver.zip");
                then.status(200).body(archive_with("chromedriver"));
            })
            .await;
        let (milestones, unused) = (server.url("/milestones.json"), server.url("/unused.json"));
        let sources = Sources {
            last_known_good: &unused,
            milestone_listing: &milestones,
            storage_root: &unused,
        };
        let root = tempfile::tempdir().expect("create temp directory");

        // A browser of major 126, and nothing downloaded yet.
        let found = install_chromedriver_from(
            &sources,
            root.path(),
            &DriverVersion::MatchBrowser,
            Some(126),
            None,
        )
        .await
        .expect("install chromedriver from should succeed");

        listing.assert_async().await;
        archive.assert_async().await;
        assert!(
            found.starts_with(root.path().join("chromedriver-126.0.6478.182")),
            "{}",
            found.display()
        );
    }

    #[test_log::test(tokio::test)]
    async fn a_headless_shell_replaces_the_folder_of_the_earlier_one() {
        let server = MockServer::start_async().await;
        let platform = platform_label().expect("platform label should succeed");
        let archive = server
            .mock_async(|when, then| {
                when.method(GET).path(format!(
                    "/127.0.2.2/{platform}/chrome-headless-shell-{platform}.zip"
                ));
                then.status(200).body(archive_with("chrome-headless-shell"));
            })
            .await;
        let (base, unused) = (server.base_url(), server.url("/unused.json"));
        let sources = Sources {
            last_known_good: &unused,
            milestone_listing: &unused,
            storage_root: &base,
        };
        let root = tempfile::tempdir().expect("create temp directory");
        let old = root.path().join(CHROME_HEADLESS_SHELL_DIR).join("old.txt");
        fs::create_dir_all(old.parent().expect("path should have parent directory"))
            .expect("create directory");
        fs::write(&old, b"an earlier download").expect("write test file");

        let program = install_browser_from(
            &sources,
            root.path(),
            Browser::ChromeHeadlessShell,
            &DriverVersion::Exact("127.0.2.2".into()),
            None,
        )
        .await
        .expect("install browser from should succeed");

        archive.assert_async().await;
        assert_eq!(
            program,
            root.path().join(CHROME_HEADLESS_SHELL_DIR).join(format!(
                "chrome-headless-shell-{platform}/chrome-headless-shell"
            ))
        );
        assert!(!old.exists(), "the earlier download is gone");
    }

    #[test_log::test(tokio::test)]
    async fn chrome_for_testing_is_read_from_the_stable_listing_too() {
        let server = MockServer::start_async().await;
        let download = server.url("/stable/chrome.zip");
        server
            .mock_async(|when, then| {
                when.method(GET).path("/last-known-good.json");
                then.status(200).json_body(stable_listing_with(
                    Artifact::Chrome,
                    "126.0.6478.126",
                    &download,
                ));
            })
            .await;
        let archive = server
            .mock_async(|when, then| {
                when.method(GET).path("/stable/chrome.zip");
                then.status(200).body(archive_with("chrome"));
            })
            .await;
        let (last_known_good, unused) = (
            server.url("/last-known-good.json"),
            server.url("/unused.json"),
        );
        let sources = Sources {
            last_known_good: &last_known_good,
            milestone_listing: &unused,
            storage_root: &unused,
        };
        let root = tempfile::tempdir().expect("create temp directory");

        let program = install_browser_from(
            &sources,
            root.path(),
            Browser::ChromeForTesting,
            &DriverVersion::Channel(ReleaseChannel::Stable),
            None,
        )
        .await
        .expect("install browser from should succeed");

        archive.assert_async().await;
        assert!(program.starts_with(root.path().join(CHROME_FOR_TESTING_DIR)));
        assert_eq!(
            program.file_name().expect("path should have file name"),
            "chrome"
        );
    }

    #[test_log::test(tokio::test)]
    async fn a_listing_the_server_refuses_ends_the_install_with_an_error_that_names_it() {
        let server = MockServer::start_async().await;
        server
            .mock_async(|when, then| {
                when.method(GET).path("/last-known-good.json");
                then.status(503);
            })
            .await;
        let (last_known_good, unused) = (
            server.url("/last-known-good.json"),
            server.url("/unused.json"),
        );
        let sources = Sources {
            last_known_good: &last_known_good,
            milestone_listing: &unused,
            storage_root: &unused,
        };
        let root = tempfile::tempdir().expect("create temp directory");

        let error = install_chromedriver_from(
            &sources,
            root.path(),
            &DriverVersion::Channel(ReleaseChannel::Stable),
            None,
            None,
        )
        .await
        .expect_err("install chromedriver from should fail")
        .to_string();

        assert!(
            error.contains("/last-known-good.json") && error.contains("503"),
            "{error}"
        );
        assert_eq!(
            fs::read_dir(root.path()).expect("read directory").count(),
            0
        );
    }

    fn last_known_good() -> Value {
        json!({
            "channels": {
                "Stable": {
                    "channel": "Stable",
                    "version": "126.0.6478.126",
                    "downloads": {
                        "chromedriver": [
                            {"platform": "linux64", "url": "https://x.test/126/chromedriver-linux64.zip"},
                            {"platform": "mac-arm64", "url": "https://x.test/126/chromedriver-mac-arm64.zip"}
                        ],
                        "chrome": [
                            {"platform": "linux64", "url": "https://x.test/126/chrome-linux64.zip"}
                        ]
                    }
                },
                "Beta": { "version": "127.0.6533.5", "downloads": { "chrome": [] } }
            }
        })
    }

    fn milestones() -> Value {
        json!({
            "milestones": {
                "114": {
                    "version": "114.0.5735.90",
                    "downloads": {
                        "chromedriver": [
                            {"platform": "linux64", "url": "https://x.test/114/chromedriver-linux64.zip"}
                        ]
                    }
                }
            }
        })
    }

    #[test]
    fn an_exact_version_has_the_published_archive_url() {
        assert_eq!(
            archive_url(Artifact::Chromedriver, "126.0.6478.126", "mac-arm64"),
            "https://storage.googleapis.com/chrome-for-testing-public/126.0.6478.126/mac-arm64/chromedriver-mac-arm64.zip"
        );
        assert_eq!(
            archive_url(Artifact::Chrome, "126.0.6478.126", "linux64"),
            "https://storage.googleapis.com/chrome-for-testing-public/126.0.6478.126/linux64/chrome-linux64.zip"
        );
        assert_eq!(
            archive_url(Artifact::ChromeHeadlessShell, "1.2.3.4", "win64"),
            "https://storage.googleapis.com/chrome-for-testing-public/1.2.3.4/win64/chrome-headless-shell-win64.zip"
        );
    }

    #[test]
    fn a_channel_gives_its_version_and_the_platforms_archive() {
        let build = channel_build(
            &last_known_good(),
            ReleaseChannel::Stable,
            Artifact::Chromedriver,
            "mac-arm64",
        )
        .expect("channel build should succeed");
        assert_eq!(build.version, "126.0.6478.126");
        assert_eq!(build.url, "https://x.test/126/chromedriver-mac-arm64.zip");
    }

    #[test]
    fn a_missing_channel_artifact_or_platform_is_an_error_that_says_which() {
        let listing = last_known_good();
        let canary = channel_build(
            &listing,
            ReleaseChannel::Canary,
            Artifact::Chrome,
            "linux64",
        )
        .expect_err("channel build should fail");
        assert!(canary.to_string().contains("Canary"), "{canary}");
        let empty = channel_build(&listing, ReleaseChannel::Beta, Artifact::Chrome, "linux64")
            .expect_err("channel build should fail");
        assert!(empty.to_string().contains("Beta"), "{empty}");
        let platform = channel_build(&listing, ReleaseChannel::Stable, Artifact::Chrome, "win32")
            .expect_err("channel build should fail");
        assert!(platform.to_string().contains("win32"), "{platform}");
        let shell = channel_build(
            &listing,
            ReleaseChannel::Stable,
            Artifact::ChromeHeadlessShell,
            "linux64",
        )
        .expect_err("channel build should fail");
        assert!(
            shell.to_string().contains("chrome-headless-shell"),
            "{shell}"
        );
    }

    #[test]
    fn a_milestone_gives_its_newest_build() {
        let build = milestone_build(&milestones(), 114, Artifact::Chromedriver, "linux64")
            .expect("milestone build should succeed");
        assert_eq!(build.version, "114.0.5735.90");
        assert!(
            milestone_build(&milestones(), 99, Artifact::Chromedriver, "linux64")
                .expect_err("milestone build should fail")
                .to_string()
                .contains("Chrome 99")
        );
    }

    #[test]
    fn a_proxy_is_an_http_proxy_unless_a_scheme_says_otherwise() {
        assert_eq!(proxy_url("host:8080"), "http://host:8080");
        assert_eq!(proxy_url("u:p@host:8080"), "http://u:p@host:8080");
        assert_eq!(proxy_url("socks5://host:1080"), "socks5://host:1080");
    }

    #[test]
    fn a_proxy_the_client_cannot_use_is_an_error_that_hides_the_password() {
        let error =
            http_client(Some("http://user:hunter2@[bad")).expect_err("http client should fail");
        assert!(!error.to_string().contains("hunter2"), "{error}");
        assert!(http_client(None).is_ok());
        assert!(http_client(Some("127.0.0.1:3128")).is_ok());
    }

    fn zip_of(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data, mode) in entries {
            let options = SimpleFileOptions::default().unix_permissions(*mode);
            writer
                .start_file(*name, options)
                .expect("start archive entry");
            writer.write_all(data).expect("write bytes to stream");
        }
        writer.finish().expect("finish writer").into_inner()
    }

    #[test]
    fn unpacking_keeps_the_executable_bit_and_finds_the_driver() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let dest = dir.path().join("chromedriver-1.2.3.4");
        let archive = zip_of(&[
            ("chromedriver-linux64/chromedriver", b"#!/bin/sh\n", 0o755),
            (
                "chromedriver-linux64/LICENSE.chromedriver",
                b"license",
                0o644,
            ),
        ]);
        replace_with_unpacked(&archive, &dest).expect("replace with unpacked should succeed");

        let found = crate::base::binaries::find_executable(&dest, &CHROMEDRIVER_NAMES)
            .expect("binaries::find_executable should succeed");
        assert_eq!(found, dest.join("chromedriver-linux64/chromedriver"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&found)
                .expect("read file metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111, "{mode:o}");
        }
    }

    #[test]
    fn a_new_unpack_replaces_the_old_folder_and_a_bad_archive_leaves_it_alone() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let dest = dir.path().join("cft");
        replace_with_unpacked(&zip_of(&[("old.txt", b"old", 0o644)]), &dest)
            .expect("replace with unpacked should succeed");
        replace_with_unpacked(&zip_of(&[("new.txt", b"new", 0o644)]), &dest)
            .expect("replace with unpacked should succeed");
        assert!(!dest.join("old.txt").exists());
        assert!(dest.join("new.txt").is_file());
        assert!(!sibling(&dest, ".partial").exists());

        assert!(replace_with_unpacked(b"not a zip", &dest).is_err());
        assert!(dest.join("new.txt").is_file(), "the good copy survived");
        assert!(!sibling(&dest, ".partial").exists());
    }

    #[test]
    fn an_entry_that_climbs_out_of_the_folder_is_not_written_outside_it() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let dest = dir.path().join("inner");
        let archive = zip_of(&[("../escaped.txt", b"x", 0o644)]);
        if let Err(error) = replace_with_unpacked(&archive, &dest) {
            assert!(!error.to_string().is_empty());
        }
        assert!(!dir.path().join("escaped.txt").exists());
    }

    fn assert_no_unpack_temp_dirs(root: &Path) {
        let leftovers: Vec<String> = fs::read_dir(root)
            .expect("read temp root")
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.starts_with(".partial") || name.starts_with(".replaced"))
            .collect();
        assert!(leftovers.is_empty(), "leftover staging dirs: {leftovers:?}");
    }

    #[test]
    fn concurrent_keep_existing_unpacks_do_not_clobber_winner() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let dest = dir.path().join("chromedriver-159.0.0.1");
        let threads = 8usize;
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(threads));
        let handles: Vec<_> = (0..threads)
            .map(|worker| {
                let dest = dest.clone();
                let barrier = std::sync::Arc::clone(&barrier);
                let payload = format!("#!/bin/sh\n# worker-{worker}\n").into_bytes();
                let marker = format!("worker-{worker}").into_bytes();
                let archive = zip_of(&[
                    ("chromedriver-linux64/chromedriver", &payload, 0o755),
                    ("chromedriver-linux64/marker.txt", &marker, 0o644),
                ]);
                std::thread::spawn(move || {
                    barrier.wait();
                    unpack_into_dest(&archive, &dest, UnpackConflict::KeepExisting)
                })
            })
            .collect();

        for handle in handles {
            handle
                .join()
                .expect("worker thread should not panic")
                .expect("concurrent KeepExisting unpack must succeed");
        }

        let found = crate::base::binaries::find_executable(&dest, &CHROMEDRIVER_NAMES)
            .expect("driver executable must exist after concurrent unpack");
        let marker = fs::read_to_string(dest.join("chromedriver-linux64/marker.txt"))
            .expect("marker file should be intact");
        let driver_body = fs::read_to_string(&found).expect("driver file should be readable");
        assert!(
            driver_body.contains(&marker),
            "driver body {driver_body:?} and marker {marker:?} must come from the same winner"
        );
        assert_no_unpack_temp_dirs(dir.path());
    }

    #[test]
    fn concurrent_replace_with_unpacked_succeeds_without_errors_or_leftovers() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let dest = dir.path().join("cft");
        let threads = 8usize;
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(threads));
        let handles: Vec<_> = (0..threads)
            .map(|worker| {
                let dest = dest.clone();
                let barrier = std::sync::Arc::clone(&barrier);
                let payload = format!("#!/bin/sh\n# build-{worker}\n").into_bytes();
                let marker = format!("build-{worker}").into_bytes();
                let archive = zip_of(&[
                    ("chromedriver-linux64/chromedriver", &payload, 0o755),
                    ("chromedriver-linux64/marker.txt", &marker, 0o644),
                ]);
                std::thread::spawn(move || {
                    barrier.wait();
                    replace_with_unpacked(&archive, &dest)
                })
            })
            .collect();

        for handle in handles {
            handle
                .join()
                .expect("worker thread should not panic")
                .expect("concurrent replace_with_unpacked must succeed");
        }

        let found = crate::base::binaries::find_executable(&dest, &CHROMEDRIVER_NAMES)
            .expect("driver executable must exist after concurrent replace");
        let marker = fs::read_to_string(dest.join("chromedriver-linux64/marker.txt"))
            .expect("marker file should be intact");
        let driver_body = fs::read_to_string(&found).expect("driver file should be readable");
        assert!(
            driver_body.contains(&marker),
            "driver body {driver_body:?} and marker {marker:?} must come from the same archive"
        );
        assert_no_unpack_temp_dirs(dir.path());
    }

    #[test]
    fn a_driver_of_the_wanted_major_on_disk_is_found_newest_first() {
        let dir = tempfile::tempdir().expect("create temp directory");
        for version in ["126.0.1.1", "126.0.2.2", "127.0.0.1"] {
            let folder = dir.path().join(format!("chromedriver-{version}"));
            fs::create_dir_all(&folder).expect("create directory");
            fs::write(folder.join("chromedriver"), b"x").expect("write test file");
        }
        // A folder with no driver in it is passed over.
        fs::create_dir_all(dir.path().join("chromedriver-126.9.9.9")).expect("create directory");

        let found = downloaded_for_major(dir.path(), "chromedriver", 126, &CHROMEDRIVER_NAMES)
            .expect("downloaded for major should succeed");
        assert_eq!(
            found,
            dir.path().join("chromedriver-126.0.2.2/chromedriver")
        );
        assert_eq!(
            downloaded_for_major(dir.path(), "chromedriver", 125, &CHROMEDRIVER_NAMES),
            None
        );
        assert_eq!(
            downloaded_for_major(
                &dir.path().join("none"),
                "chromedriver",
                126,
                &CHROMEDRIVER_NAMES
            ),
            None
        );
    }

    #[tokio::test]
    async fn a_driver_that_is_already_downloaded_needs_no_network() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let folder = dir.path().join("chromedriver-126.0.1.1");
        fs::create_dir_all(&folder).expect("create directory");
        fs::write(folder.join("chromedriver"), b"x").expect("write test file");
        let expected = folder.join("chromedriver");

        // None of these may reach the network: an unroutable proxy would fail.
        let dead_proxy = Some("127.0.0.1:1");
        for (version, major) in [
            (DriverVersion::Milestone(126), None),
            (DriverVersion::MatchBrowser, Some(126)),
            (DriverVersion::Exact("126.0.1.1".into()), None),
        ] {
            let found = install_chromedriver_in(dir.path(), &version, major, dead_proxy)
                .await
                .expect("install chromedriver in should succeed");
            assert_eq!(found, expected, "{version}");
        }
    }

    #[tokio::test]
    async fn a_browser_download_needs_a_build_to_name() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let error = install_browser_in(
            dir.path(),
            Browser::ChromeForTesting,
            &DriverVersion::MatchBrowser,
            None,
        )
        .await
        .expect_err("install browser in should fail");
        assert!(error.to_string().contains("browser"), "{error}");
        let error = install_browser_in(
            dir.path(),
            Browser::Brave,
            &DriverVersion::Channel(ReleaseChannel::Stable),
            None,
        )
        .await
        .expect_err("install browser in should fail");
        assert!(error.to_string().contains("brave"), "{error}");
    }

    /// A listing fetched through a proxy: the proxy sees the whole URL and the
    /// credentials, and its answer is what the client reads.
    #[tokio::test]
    async fn downloads_go_through_the_proxy_with_its_credentials() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test TCP listener");
        let port = listener
            .local_addr()
            .expect("read local socket address")
            .port();
        let proxy = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept incoming connection");
            let mut seen = Vec::new();
            let mut chunk = [0_u8; 1024];
            while !seen.windows(4).any(|window| window == b"\r\n\r\n") {
                let read = stream.read(&mut chunk).await.expect("read from stream");
                assert!(read > 0, "the client hung up before sending a request");
                seen.extend_from_slice(&chunk[..read]);
            }
            let body = r#"{"channels":{"Stable":{"version":"9.9.9.9","downloads":{"chromedriver":[{"platform":"linux64","url":"https://x.test/d.zip"}]}}}}"#;
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream
                .write_all(reply.as_bytes())
                .await
                .expect("write bytes to stream");
            String::from_utf8_lossy(&seen).into_owned()
        });

        let client = http_client(Some(&format!("user:s3cret@127.0.0.1:{port}")))
            .expect("http client should succeed");
        let listing = fetch_json(&client, "http://listing.invalid/versions.json")
            .await
            .expect("fetch json should succeed");
        let build = channel_build(
            &listing,
            ReleaseChannel::Stable,
            Artifact::Chromedriver,
            "linux64",
        )
        .expect("channel build should succeed");
        assert_eq!(build.version, "9.9.9.9");

        let request = proxy.await.expect("proxy should succeed");
        assert!(
            request.starts_with("GET http://listing.invalid/versions.json HTTP/1.1"),
            "{request}"
        );
        // Basic credentials for `user:s3cret`.
        assert!(
            request.contains("dXNlcjpzM2NyZXQ="),
            "no Proxy-Authorization in:\n{request}"
        );
    }

    #[tokio::test]
    async fn keep_takes_the_newest_driver_that_is_downloaded_without_the_network() {
        let dir = tempfile::tempdir().expect("create temp directory");
        for folder in ["chromedriver-120.0.1.1", "chromedriver-126.0.1.1"] {
            fs::create_dir_all(dir.path().join(folder)).expect("create directory");
            fs::write(dir.path().join(folder).join("chromedriver"), b"x").expect("write test file");
        }
        // Whatever major the browser has, and with a proxy that would fail.
        let found = install_chromedriver_in(
            dir.path(),
            &DriverVersion::Keep,
            Some(99),
            Some("127.0.0.1:1"),
        )
        .await
        .expect("install chromedriver in should succeed");
        assert_eq!(
            found,
            dir.path().join("chromedriver-126.0.1.1/chromedriver")
        );
    }

    #[tokio::test]
    async fn keep_downloads_only_when_no_driver_is_there() {
        let dir = tempfile::tempdir().expect("create temp directory");
        // With nothing downloaded the build is asked for, and the dead proxy
        // refuses: the download was tried.
        let tried = install_chromedriver_in(
            dir.path(),
            &DriverVersion::Keep,
            Some(126),
            Some("127.0.0.1:1"),
        )
        .await;
        assert!(tried.is_err());
    }

    #[test_log::test(tokio::test)]
    async fn match_browser_falls_back_to_stable_when_milestone_is_missing_from_cft() {
        let server = MockServer::start_async().await;
        let download = server.url("/stable/chromedriver.zip");
        let milestones = server
            .mock_async(|when, then| {
                when.method(GET).path("/milestones.json");
                then.status(200).json_body(json!({
                    "milestones": {
                        "134": { "version": "134.0.6998.178", "downloads": {
                            "chromedriver": [{ "platform": platform_label().expect("platform label should succeed"), "url": "https://unused.invalid/134.zip" }]
                        } }
                    }
                }));
            })
            .await;
        let stable = server
            .mock_async(|when, then| {
                when.method(GET).path("/last-known-good.json");
                then.status(200).json_body(stable_listing_with(
                    Artifact::Chromedriver,
                    "134.0.6998.178",
                    &download,
                ));
            })
            .await;
        let (last_known_good, milestone_listing, unused) = (
            server.url("/last-known-good.json"),
            server.url("/milestones.json"),
            server.url("/unused.json"),
        );
        let sources = Sources {
            last_known_good: &last_known_good,
            milestone_listing: &milestone_listing,
            storage_root: &unused,
        };
        let client = http_client(None).expect("http client should succeed");

        // MatchBrowser with an unlisted/non-CfT milestone (e.g., 7 or 112) must
        // gracefully fall back to Stable instead of failing with Unsupported.
        let build = resolve_build_from(
            &sources,
            &client,
            &DriverVersion::MatchBrowser,
            Artifact::Chromedriver,
            platform_label().expect("platform label should succeed"),
            Some(7),
        )
        .await
        .expect("MatchBrowser should fall back to Stable for unlisted milestone");
        assert_eq!(build.version, "134.0.6998.178");
        stable.assert_async().await;
        // Milestone 7 is below CfT's minimum milestone (113), so it need not even hit milestones.json
        // or if it did, it fell back cleanly.
        let _ = milestones;

        // An explicit DriverVersion::Milestone(7) MUST still fail with Unsupported.
        let explicit = resolve_build_from(
            &sources,
            &client,
            &DriverVersion::Milestone(7),
            Artifact::Chromedriver,
            platform_label().expect("platform label should succeed"),
            None,
        )
        .await
        .expect_err("explicit milestone 7 must still error");
        assert!(
            explicit.to_string().contains("Chrome 7"),
            "unexpected error: {explicit}"
        );
    }
}
