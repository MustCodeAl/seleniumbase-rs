//! Shared zip-slip-safe archive unpacking helpers.
//!
//! Centralizes `zip::ZipArchive` opening, entry-path confinement
//! (`enclosed_name()`), size-capped extraction, and single-file extraction so
//! extensions, browser bundles, and driver downloaders all enforce the same
//! safety guarantees.

use std::fs::{self, File};
use std::io::{self, Cursor, Read as _};
use std::path::Path;

use zip::ZipArchive;

use crate::error::{ErrorKind, SeleniumBaseError};

/// How errors from a ZIP operation are reported to callers.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ZipErrorDomain<'a> {
    /// Configuration/asset archive (maps to [`ErrorKind::InvalidConfig`]).
    Config { label: &'a str },
    /// Downloaded archive (maps to [`ErrorKind::Download`]).
    #[cfg(feature = "webdriver")]
    Download { url: &'a str },
}

impl ZipErrorDomain<'_> {
    fn open_failed(self, error: zip::result::ZipError) -> SeleniumBaseError {
        match self {
            Self::Config { label } => SeleniumBaseError::new(
                ErrorKind::InvalidConfig(format!("the {label} is not a readable zip")),
                error,
            ),
            #[cfg(feature = "webdriver")]
            Self::Download { url } => SeleniumBaseError::new(
                ErrorKind::Download {
                    url: url.to_owned(),
                    reason: "failed to open ZIP archive".to_owned(),
                },
                error,
            ),
        }
    }

    fn entry_failed(self, index: usize, error: zip::result::ZipError) -> SeleniumBaseError {
        match self {
            Self::Config { label } => SeleniumBaseError::new(
                ErrorKind::InvalidConfig(format!("entry {index} of the {label} could not be read")),
                error,
            ),
            #[cfg(feature = "webdriver")]
            Self::Download { url } => SeleniumBaseError::new(
                ErrorKind::Download {
                    url: url.to_owned(),
                    reason: format!("failed to read ZIP entry {index}"),
                },
                error,
            ),
        }
    }

    #[cfg(feature = "webdriver")]
    fn extract_failed(self, error: zip::result::ZipError) -> SeleniumBaseError {
        match self {
            Self::Config { label } => SeleniumBaseError::new(
                ErrorKind::InvalidConfig(format!("cannot unpack the {label}")),
                error,
            ),
            Self::Download { url } => SeleniumBaseError::new(
                ErrorKind::Download {
                    url: url.to_owned(),
                    reason: "cannot unpack the archive".to_owned(),
                },
                error,
            ),
        }
    }

    fn path_escape(self, entry_name: String) -> SeleniumBaseError {
        match self {
            Self::Config { label } => SeleniumBaseError::invalid_config(format!(
                "the {label} has an entry that leaves its folder: {entry_name}"
            )),
            #[cfg(feature = "webdriver")]
            Self::Download { url } => SeleniumBaseError::download(
                url,
                format!("ZIP entry escapes target folder: {entry_name}"),
            ),
        }
    }

    fn size_exceeded(self, limit: u64) -> SeleniumBaseError {
        match self {
            Self::Config { label } => SeleniumBaseError::invalid_config(format!(
                "the {label} unpacks to more than {limit} bytes"
            )),
            #[cfg(feature = "webdriver")]
            Self::Download { url } => {
                SeleniumBaseError::download(url, format!("ZIP unpacks to more than {limit} bytes"))
            }
        }
    }
}

/// Opens an in-memory ZIP archive with domain-appropriate error mapping.
pub(crate) fn open_zip<'a>(
    archive: &'a [u8],
    domain: ZipErrorDomain<'_>,
) -> Result<ZipArchive<Cursor<&'a [u8]>>, SeleniumBaseError> {
    ZipArchive::new(Cursor::new(archive)).map_err(|error| domain.open_failed(error))
}

/// Unpacks every entry of `archive` into `dest`, enforcing `enclosed_name()`
/// path confinement, skipping entries where `skip(&relative)` returns `true`,
/// and bounding total uncompressed output to `max_bytes`.
pub(crate) fn unpack_zip_bounded(
    archive: &[u8],
    dest: &Path,
    max_bytes: u64,
    domain: ZipErrorDomain<'_>,
    mut skip: impl FnMut(&Path) -> bool,
) -> Result<(), SeleniumBaseError> {
    let mut zip = open_zip(archive, domain)?;
    fs::create_dir_all(dest)?;
    let mut written: u64 = 0;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|error| domain.entry_failed(index, error))?;
        let Some(relative) = entry.enclosed_name() else {
            let name = entry.name().map_or_else(
                |error| format!("<unreadable name: {error}>"),
                std::borrow::Cow::into_owned,
            );
            return Err(domain.path_escape(name));
        };
        if skip(&relative) {
            continue;
        }
        let target = dest.join(&relative);
        if entry.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        // Read at most one byte past what is left, so a lying size header
        // cannot get past the limit.
        let room = max_bytes.saturating_sub(written);
        let copied = io::copy(
            &mut (&mut entry).take(room.saturating_add(1)),
            &mut File::create(&target)?,
        )?;
        written = written.saturating_add(copied);
        if written > max_bytes {
            return Err(domain.size_exceeded(max_bytes));
        }
    }
    Ok(())
}

/// Unpacks a browser or driver bundle ZIP into `dest`, preserving Unix
/// permissions and symlinks while enforcing zip-slip confinement via
/// [`ZipArchive::extract`].
#[cfg(feature = "webdriver")]
pub(crate) fn unpack_zip_preserving_metadata(
    archive: &[u8],
    dest: &Path,
    domain: ZipErrorDomain<'_>,
) -> Result<(), SeleniumBaseError> {
    let mut zip = open_zip(archive, domain)?;
    fs::create_dir_all(dest)?;
    // `extract` refuses entries that climb out of `dest` and keeps the unix
    // permissions and symbolic links, which a browser bundle needs.
    zip.extract(dest)
        .map_err(|error| domain.extract_failed(error))
}

/// Maximum uncompressed size allowed when extracting a single binary from a ZIP archive.
///
/// Generously above real driver binaries (typically 15–30 MiB) while stopping zip bombs.
#[cfg(feature = "webdriver")]
const MAX_SINGLE_FILE_BYTES: u64 = 512 * 1024 * 1024;

/// Finds the first confined non-directory entry whose file name matches
/// `matches_file_name`, removes any existing target file first (important for
/// macOS code-signature cache invalidation), and writes up to
/// [`MAX_SINGLE_FILE_BYTES`] into `dest_dir`.
#[cfg(feature = "webdriver")]
pub(crate) fn extract_single_zip_file(
    archive: &[u8],
    dest_dir: &Path,
    domain: ZipErrorDomain<'_>,
    matches_file_name: impl FnMut(&std::ffi::OsStr) -> bool,
) -> Result<Option<std::path::PathBuf>, SeleniumBaseError> {
    extract_single_zip_file_bounded(
        archive,
        dest_dir,
        MAX_SINGLE_FILE_BYTES,
        domain,
        matches_file_name,
    )
}

#[cfg(feature = "webdriver")]
fn extract_single_zip_file_bounded(
    archive: &[u8],
    dest_dir: &Path,
    max_bytes: u64,
    domain: ZipErrorDomain<'_>,
    mut matches_file_name: impl FnMut(&std::ffi::OsStr) -> bool,
) -> Result<Option<std::path::PathBuf>, SeleniumBaseError> {
    let mut zip = open_zip(archive, domain)?;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|error| domain.entry_failed(index, error))?;
        if entry.is_dir() {
            continue;
        }
        let Some(file_name) = entry
            .enclosed_name()
            .and_then(|path| path.file_name().map(ToOwned::to_owned))
        else {
            continue;
        };
        if !matches_file_name(&file_name) {
            continue;
        }
        let dest_path = dest_dir.join(&file_name);
        // Replace the file instead of overwriting it in place: macOS caches
        // a binary's signature per file, and a new binary written into the
        // same file is killed for not matching it.
        match fs::remove_file(&dest_path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
        let copied = {
            let mut outfile = File::create(&dest_path)?;
            io::copy(
                &mut (&mut entry).take(max_bytes.saturating_add(1)),
                &mut outfile,
            )?
        };
        if copied > max_bytes {
            if let Err(err) = fs::remove_file(&dest_path) {
                tracing::debug!(
                    path = %dest_path.display(),
                    %err,
                    "could not remove oversized extracted ZIP entry"
                );
            }
            return Err(domain.size_exceeded(max_bytes));
        }
        return Ok(Some(dest_path));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use zip::write::SimpleFileOptions;

    use super::*;

    fn zip_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            for (name, bytes) in entries {
                writer
                    .start_file(*name, SimpleFileOptions::default())
                    .expect("start zip entry");
                writer.write_all(bytes).expect("write zip entry");
            }
            writer.finish().expect("finish zip");
        }
        cursor.into_inner()
    }

    #[test]
    fn unpack_zip_bounded_enforces_size_limit_and_skip_filter() {
        let bytes = zip_with(&[
            ("keep.txt", b"hello"),
            ("__MACOSX/junk.txt", b"ignored"),
            ("nested/file.txt", b"world"),
        ]);
        let dir = tempfile::tempdir().expect("tempdir");
        unpack_zip_bounded(
            &bytes,
            dir.path(),
            64,
            ZipErrorDomain::Config { label: "archive" },
            |rel| {
                rel.components()
                    .next()
                    .is_some_and(|c| c.as_os_str() == "__MACOSX")
            },
        )
        .expect("bounded unpack");
        assert_eq!(
            fs::read_to_string(dir.path().join("keep.txt")).expect("keep.txt"),
            "hello"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("nested/file.txt")).expect("nested/file.txt"),
            "world"
        );
        assert!(!dir.path().join("__MACOSX").exists());

        let tiny = tempfile::tempdir().expect("tempdir");
        let err = unpack_zip_bounded(
            &bytes,
            tiny.path(),
            4,
            ZipErrorDomain::Config { label: "archive" },
            |_| false,
        )
        .expect_err("oversized zip must fail");
        assert!(err.to_string().contains("more than 4 bytes"), "{err}");
    }

    #[test]
    fn unpack_zip_bounded_rejects_zip_slip_entries() {
        let bytes = zip_with(&[("../escape.txt", b"bad")]);
        let dir = tempfile::tempdir().expect("tempdir");
        let err = unpack_zip_bounded(
            &bytes,
            dir.path(),
            64,
            ZipErrorDomain::Config { label: "archive" },
            |_| false,
        )
        .expect_err("path traversal must fail");
        assert!(err.to_string().contains("leaves its folder"), "{err}");
    }

    #[test]
    fn unpack_zip_bounded_handles_u64_max_limit_without_overflow() {
        let bytes = zip_with(&[("ok.txt", b"data")]);
        let dir = tempfile::tempdir().expect("tempdir");
        unpack_zip_bounded(
            &bytes,
            dir.path(),
            u64::MAX,
            ZipErrorDomain::Config { label: "archive" },
            |_| false,
        )
        .expect("u64::MAX limit must not overflow");
        assert_eq!(
            fs::read_to_string(dir.path().join("ok.txt")).expect("ok.txt"),
            "data"
        );
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn extract_single_zip_file_skips_matching_directory_entry() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            writer
                .add_directory("chromedriver/", SimpleFileOptions::default())
                .expect("add directory entry");
            writer
                .start_file("chromedriver/chromedriver", SimpleFileOptions::default())
                .expect("start driver binary entry");
            writer
                .write_all(b"real-chromedriver-bytes")
                .expect("write driver binary");
            writer.finish().expect("finish zip");
        }
        let bytes = cursor.into_inner();
        let dir = tempfile::tempdir().expect("tempdir");
        let extracted = extract_single_zip_file(
            &bytes,
            dir.path(),
            ZipErrorDomain::Download {
                url: "https://example.test/chromedriver.zip",
            },
            |name| name == "chromedriver",
        )
        .expect("extract single file")
        .expect("matching file entry must be found");
        assert_eq!(extracted, dir.path().join("chromedriver"));
        assert_eq!(
            fs::read(&extracted).expect("read extracted driver"),
            b"real-chromedriver-bytes"
        );
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn extract_single_zip_file_bounded_enforces_size_limit_and_saturates_max() {
        let bytes = zip_with(&[("chromedriver/chromedriver", b"0123456789")]);
        let dir = tempfile::tempdir().expect("tempdir");
        let err = extract_single_zip_file_bounded(
            &bytes,
            dir.path(),
            4,
            ZipErrorDomain::Download {
                url: "https://example.test/chromedriver.zip",
            },
            |name| name == "chromedriver",
        )
        .expect_err("oversized single entry must fail");
        assert!(err.to_string().contains("more than 4 bytes"), "{err}");
        assert!(
            !dir.path().join("chromedriver").exists(),
            "partial oversized file must be removed"
        );

        let extracted = extract_single_zip_file_bounded(
            &bytes,
            dir.path(),
            u64::MAX,
            ZipErrorDomain::Download {
                url: "https://example.test/chromedriver.zip",
            },
            |name| name == "chromedriver",
        )
        .expect("u64::MAX limit must not overflow")
        .expect("matching file entry");
        assert_eq!(fs::read(&extracted).expect("read extracted"), b"0123456789");
    }
}
