use std::fs::{self, File};
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};

use reqwest::Client;
use zip::ZipArchive;

use crate::base::driver_access::{CodeSignature, make_runnable};
pub(crate) use crate::browser::download_progress::platform_label;
use crate::browser::download_progress::{DownloadProgress, archive_name};
use crate::error::{ErrorKind, SeleniumBaseError};

/// The Chrome for Testing listing of the newest stable build.
const STABLE_LISTING: &str = "https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json";

/// The Chrome for Testing listing of the newest build of every milestone.
const MILESTONE_LISTING: &str = "https://googlechromelabs.github.io/chrome-for-testing/latest-versions-per-milestone-with-downloads.json";

/// The two listings the chromedriver download reads: the published ones are [`LISTINGS`], and the
/// tests point them at a mock server.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Listings<'a> {
    /// The newest stable build.
    pub(crate) stable: &'a str,
    /// The newest build of every milestone.
    pub(crate) milestone: &'a str,
}

/// The listings Google publishes.
pub(crate) const LISTINGS: Listings<'static> = Listings {
    stable: STABLE_LISTING,
    milestone: MILESTONE_LISTING,
};

/// Download and extract the latest stable chromedriver for the current platform.
///
/// A chromedriver only drives the Chrome of its own major version, so prefer
/// [`download_chrome_driver_for`] when the installed Chrome is known.
///
/// On a terminal the archive shows a progress bar. A pipe prints nothing.
///
/// # Errors
///
/// Returns the errors of [`download_chrome_driver_for`].
pub async fn download_chrome_driver() -> Result<PathBuf, SeleniumBaseError> {
    download_chrome_driver_for(None).await
}

/// Download and extract the chromedriver for Chrome `major` (the newest build of
/// that milestone), or the latest stable one when `major` is `None`.
///
/// # Errors
///
/// Returns an error when the listing cannot be fetched, when no chromedriver is
/// published for `major` on this platform, or when the archive cannot be read.
pub async fn download_chrome_driver_for(major: Option<u32>) -> Result<PathBuf, SeleniumBaseError> {
    let platform = platform_label()?;
    crate::install_tls_provider();
    // Timeouts on connecting and on a stalled transfer, so a dead network
    // ends the download with an error instead of hanging it.
    let client = crate::browser::chrome_for_testing::http_client(None)?;
    download_chrome_driver_from(
        &client,
        &LISTINGS,
        platform,
        major,
        Path::new("downloaded_drivers"),
    )
    .await
}

/// [`download_chrome_driver_for`] with the listings, the platform and the folder given: the seam
/// the tests point at a mock server.
pub(crate) async fn download_chrome_driver_from(
    client: &Client,
    listings: &Listings<'_>,
    platform: &str,
    major: Option<u32>,
    dest_dir: &Path,
) -> Result<PathBuf, SeleniumBaseError> {
    let download_url = match major {
        None => {
            let listing = fetch_version_info(client, listings.stable).await?;
            chromedriver_download_url(&listing, platform)?
        }
        Some(major) => {
            let listing = fetch_version_info(client, listings.milestone).await?;
            chromedriver_milestone_url(&listing, major, platform)?
        }
    };

    tokio::fs::create_dir_all(dest_dir).await?;

    extract_chromedriver(client, &download_url, dest_dir).await
}

async fn fetch_version_info(
    client: &Client,
    url: &str,
) -> Result<serde_json::Value, SeleniumBaseError> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| map_download_error(url, e))?;
    if !response.status().is_success() {
        return Err(map_network_error(url, response));
    }
    response
        .json()
        .await
        .map_err(|e| map_download_error(url, e))
}

fn chromedriver_download_url(
    version_info: &serde_json::Value,
    platform: &str,
) -> Result<String, SeleniumBaseError> {
    let stable = &version_info["channels"]["Stable"];
    let downloads = stable["downloads"]["chromedriver"]
        .as_array()
        .ok_or_else(|| {
            SeleniumBaseError::unsupported("invalid chromedriver download metadata".to_owned())
        })?;

    downloads
        .iter()
        .find(|download| download["platform"].as_str() == Some(platform))
        .and_then(|download| download["url"].as_str())
        .map(ToOwned::to_owned)
        .ok_or_else(|| {
            SeleniumBaseError::unsupported(format!(
                "no chromedriver download found for platform: {platform}"
            ))
        })
}

/// The download URL of the chromedriver for Chrome `major`, from the
/// per-milestone listing.
fn chromedriver_milestone_url(
    listing: &serde_json::Value,
    major: u32,
    platform: &str,
) -> Result<String, SeleniumBaseError> {
    let downloads = listing["milestones"][major.to_string().as_str()]["downloads"]["chromedriver"]
        .as_array()
        .ok_or_else(|| {
            SeleniumBaseError::unsupported(format!(
                "no chromedriver is published for Chrome {major}"
            ))
        })?;

    downloads
        .iter()
        .find(|download| download["platform"].as_str() == Some(platform))
        .and_then(|download| download["url"].as_str())
        .map(ToOwned::to_owned)
        .ok_or_else(|| {
            SeleniumBaseError::unsupported(format!(
                "no chromedriver for Chrome {major} is published for platform: {platform}"
            ))
        })
}

async fn extract_chromedriver(
    client: &Client,
    download_url: &str,
    dest_dir: &Path,
) -> Result<PathBuf, SeleniumBaseError> {
    let mut response = client
        .get(download_url)
        .send()
        .await
        .map_err(|e| map_download_error(download_url, e))?;
    if !response.status().is_success() {
        return Err(map_network_error(download_url, response));
    }
    let progress = DownloadProgress::on_stdout(archive_name(download_url));
    progress.start(response.content_length());
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| map_download_error(download_url, e))?
    {
        bytes.extend_from_slice(&chunk);
        progress.advance(chunk.len() as u64);
    }
    progress.finish();
    let dest_dir = dest_dir.to_owned();
    let url = download_url.to_owned();
    tokio::task::spawn_blocking(move || unpack_chromedriver(&bytes, &dest_dir, &url))
        .await
        .map_err(|err| {
            SeleniumBaseError::new(
                ErrorKind::Download {
                    url: download_url.to_owned(),
                    reason: "failed to join chromedriver unpack task".to_owned(),
                },
                err,
            )
        })?
}

fn unpack_chromedriver(
    bytes: &[u8],
    dest_dir: &Path,
    download_url: &str,
) -> Result<PathBuf, SeleniumBaseError> {
    let reader = Cursor::new(bytes);
    let mut archive = ZipArchive::new(reader).map_err(|e| {
        SeleniumBaseError::new(
            ErrorKind::Download {
                url: download_url.to_owned(),
                reason: "failed to open ZIP archive".to_owned(),
            },
            e,
        )
    })?;

    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(|e| {
            SeleniumBaseError::new(
                ErrorKind::Download {
                    url: download_url.to_owned(),
                    reason: "failed to read ZIP entry".to_owned(),
                },
                e,
            )
        })?;
        let file_name = file
            .enclosed_name()
            .and_then(|path| path.file_name().map(ToOwned::to_owned));

        let Some(file_name) = file_name else {
            continue;
        };

        if file_name == "chromedriver" || file_name == "chromedriver.exe" {
            let dest_path = dest_dir.join(&file_name);
            // Replace the file instead of overwriting it in place: macOS caches
            // a binary's signature per file, and a new binary written into the
            // same file is killed for not matching it.
            match fs::remove_file(&dest_path) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err.into()),
            }
            let mut outfile = File::create(&dest_path)?;
            io::copy(&mut file, &mut outfile)?;
            // Executable, and free of the macOS quarantine flag if the archive had one.
            make_runnable(&dest_path, CodeSignature::Keep)?;
            return Ok(dest_path);
        }
    }

    Err(SeleniumBaseError::download(
        download_url,
        "chromedriver executable not found in ZIP archive",
    ))
}

fn map_download_error<E: std::error::Error + Send + Sync + 'static>(
    url: impl Into<String>,
    err: E,
) -> SeleniumBaseError {
    SeleniumBaseError::new(
        ErrorKind::Download {
            url: url.into(),
            reason: "download request failed".to_owned(),
        },
        err,
    )
}

fn map_network_error(url: impl Into<String>, response: reqwest::Response) -> SeleniumBaseError {
    let status = response.status().as_u16();
    SeleniumBaseError::network(url, status, response.status().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- the download itself, against a mock of Google's listings and storage -------------------
    // (the real network is never reached; the platform is named, so the machine does not matter)

    use std::io::Write as _;

    use httpmock::prelude::*;

    fn http_client(_proxy: Option<&str>) -> Result<Client, SeleniumBaseError> {
        Client::builder().no_proxy().build().map_err(|error| {
            SeleniumBaseError::new(
                ErrorKind::BrowserLaunch {
                    binary: "http".to_owned(),
                    reason: "failed to build test HTTP client".to_owned(),
                },
                error,
            )
        })
    }

    /// A zip archive that holds these files.
    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    /// The archive Chrome for Testing serves: the driver in a folder of its own.
    fn driver_archive() -> Vec<u8> {
        zip_of(&[
            ("chromedriver-linux64/LICENSE.chromedriver", b"license"),
            ("chromedriver-linux64/chromedriver", b"#!/bin/sh\n"),
        ])
    }

    /// The listing of the newest stable build, naming `download` as the Linux driver.
    fn stable_listing(download: &str) -> serde_json::Value {
        serde_json::json!({
            "channels": { "Stable": { "version": "155.0.1.1", "downloads": {
                "chromedriver": [{ "platform": "linux64", "url": download }]
            } } }
        })
    }

    /// The listing of the newest build of every milestone, naming `download` for Chrome 155.
    fn milestone_listing(download: &str) -> serde_json::Value {
        serde_json::json!({
            "milestones": { "155": { "version": "155.0.8059.39", "downloads": {
                "chromedriver": [{ "platform": "linux64", "url": download }]
            } } }
        })
    }

    #[test_log::test(tokio::test)]
    async fn the_stable_driver_is_downloaded_unpacked_and_made_runnable() {
        let server = MockServer::start_async().await;
        let download = server.url("/driver.zip");
        let listing = server
            .mock_async(|when, then| {
                when.method(GET).path("/stable.json");
                then.status(200).json_body(stable_listing(&download));
            })
            .await;
        let archive = server
            .mock_async(|when, then| {
                when.method(GET).path("/driver.zip");
                then.status(200).body(driver_archive());
            })
            .await;
        let (stable, milestone) = (server.url("/stable.json"), server.url("/milestones.json"));
        let dest = tempfile::tempdir().unwrap();

        let path = download_chrome_driver_from(
            &http_client(None).unwrap(),
            &Listings {
                stable: &stable,
                milestone: &milestone,
            },
            "linux64",
            None,
            dest.path(),
        )
        .await
        .unwrap();

        listing.assert_async().await;
        archive.assert_async().await;
        assert_eq!(path, dest.path().join("chromedriver"));
        assert_eq!(std::fs::read(&path).unwrap(), b"#!/bin/sh\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_ne!(mode & 0o100, 0, "the owner can run it: {mode:o}");
        }
    }

    #[test_log::test(tokio::test)]
    async fn the_driver_of_a_chrome_milestone_comes_from_the_milestone_listing() {
        let server = MockServer::start_async().await;
        let download = server.url("/driver-155.zip");
        let listing = server
            .mock_async(|when, then| {
                when.method(GET).path("/milestones.json");
                then.status(200).json_body(milestone_listing(&download));
            })
            .await;
        let archive = server
            .mock_async(|when, then| {
                when.method(GET).path("/driver-155.zip");
                then.status(200).body(driver_archive());
            })
            .await;
        let (stable, milestone) = (server.url("/stable.json"), server.url("/milestones.json"));
        let dest = tempfile::tempdir().unwrap();

        // Nothing is mocked at `/stable.json`: asking for it would be a 404 and an error.
        let path = download_chrome_driver_from(
            &http_client(None).unwrap(),
            &Listings {
                stable: &stable,
                milestone: &milestone,
            },
            "linux64",
            Some(155),
            dest.path(),
        )
        .await
        .unwrap();

        listing.assert_async().await;
        archive.assert_async().await;
        assert_eq!(path, dest.path().join("chromedriver"));
    }

    #[test_log::test(tokio::test)]
    async fn a_listing_the_server_refuses_is_an_error_that_names_it() {
        let server = MockServer::start_async().await;
        let listing = server
            .mock_async(|when, then| {
                when.method(GET).path("/stable.json");
                then.status(503);
            })
            .await;
        let (stable, milestone) = (server.url("/stable.json"), server.url("/milestones.json"));
        let dest = tempfile::tempdir().unwrap();

        let error = download_chrome_driver_from(
            &http_client(None).unwrap(),
            &Listings {
                stable: &stable,
                milestone: &milestone,
            },
            "linux64",
            None,
            dest.path(),
        )
        .await
        .unwrap_err()
        .to_string();

        listing.assert_async().await;
        assert!(
            error.contains("/stable.json") && error.contains("503"),
            "{error}"
        );
        assert!(
            !dest.path().join("chromedriver").exists(),
            "nothing is written when the listing fails"
        );
    }

    #[test_log::test(tokio::test)]
    async fn an_archive_with_no_driver_in_it_is_an_error() {
        let server = MockServer::start_async().await;
        let download = server.url("/driver.zip");
        server
            .mock_async(|when, then| {
                when.method(GET).path("/stable.json");
                then.status(200).json_body(stable_listing(&download));
            })
            .await;
        server
            .mock_async(|when, then| {
                when.method(GET).path("/driver.zip");
                then.status(200).body(zip_of(&[(
                    "chromedriver-linux64/LICENSE.chromedriver",
                    b"x",
                )]));
            })
            .await;
        let (stable, milestone) = (server.url("/stable.json"), server.url("/milestones.json"));
        let dest = tempfile::tempdir().unwrap();

        let error = download_chrome_driver_from(
            &http_client(None).unwrap(),
            &Listings {
                stable: &stable,
                milestone: &milestone,
            },
            "linux64",
            None,
            dest.path(),
        )
        .await
        .unwrap_err()
        .to_string();

        assert!(
            error.contains("chromedriver executable not found in ZIP archive"),
            "{error}"
        );
    }

    #[test_log::test(tokio::test)]
    async fn a_download_that_is_not_a_zip_is_an_error_that_says_so() {
        let server = MockServer::start_async().await;
        let download = server.url("/driver.zip");
        server
            .mock_async(|when, then| {
                when.method(GET).path("/stable.json");
                then.status(200).json_body(stable_listing(&download));
            })
            .await;
        server
            .mock_async(|when, then| {
                when.method(GET).path("/driver.zip");
                then.status(200).body("<html>an error page</html>");
            })
            .await;
        let (stable, milestone) = (server.url("/stable.json"), server.url("/milestones.json"));
        let dest = tempfile::tempdir().unwrap();

        let error = download_chrome_driver_from(
            &http_client(None).unwrap(),
            &Listings {
                stable: &stable,
                milestone: &milestone,
            },
            "linux64",
            None,
            dest.path(),
        )
        .await
        .unwrap_err()
        .to_string();

        assert!(error.contains("failed to open ZIP archive"), "{error}");
    }

    fn listing() -> serde_json::Value {
        serde_json::json!({
            "milestones": {
                "155": {
                    "version": "155.0.8059.39",
                    "downloads": {
                        "chromedriver": [
                            { "platform": "linux64", "url": "https://example.test/155/linux64.zip" },
                            { "platform": "mac-arm64", "url": "https://example.test/155/mac-arm64.zip" }
                        ]
                    }
                },
                "140": { "version": "140.0.1.2", "downloads": { "chrome": [] } }
            }
        })
    }

    #[test]
    fn the_milestone_listing_gives_the_driver_for_that_chrome_and_platform() {
        let url = chromedriver_milestone_url(&listing(), 155, "mac-arm64").unwrap();
        assert_eq!(url, "https://example.test/155/mac-arm64.zip");
    }

    #[test]
    fn a_milestone_or_platform_with_no_driver_is_an_error_that_names_it() {
        let missing_milestone =
            chromedriver_milestone_url(&listing(), 99, "mac-arm64").unwrap_err();
        assert!(
            missing_milestone.to_string().contains("Chrome 99"),
            "{missing_milestone}"
        );
        let no_driver_listed =
            chromedriver_milestone_url(&listing(), 140, "mac-arm64").unwrap_err();
        assert!(
            no_driver_listed.to_string().contains("Chrome 140"),
            "{no_driver_listed}"
        );
        let wrong_platform = chromedriver_milestone_url(&listing(), 155, "win32").unwrap_err();
        assert!(
            wrong_platform.to_string().contains("win32"),
            "{wrong_platform}"
        );
    }
}
