//! On-disk cache of browser and driver versions read via `--version`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::CACHE_TTL;

/// The name of the cache file in the user's cache folder.
const CACHE_FILE: &str = "prompt-versions.json";

/// The size and modification time of a program file. A download or an update
/// of the program changes at least one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileStamp {
    len: u64,
    modified_secs: u64,
    modified_nanos: u32,
}

impl FileStamp {
    #[cfg(test)]
    pub(super) const fn from_parts(len: u64, modified_secs: u64, modified_nanos: u32) -> Self {
        Self {
            len,
            modified_secs,
            modified_nanos,
        }
    }

    /// The stamp of the file at `path` (a link is followed), or `None` when it
    /// cannot be read.
    #[must_use]
    pub fn of(path: &Path) -> Option<Self> {
        let metadata = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(error) => {
                tracing::debug!(path = %path.display(), %error, "cannot stat program for version cache");
                return None;
            }
        };
        let modified = match metadata.modified() {
            Ok(modified) => modified,
            Err(error) => {
                tracing::debug!(path = %path.display(), %error, "cannot read modification time");
                return None;
            }
        };
        let duration = match modified.duration_since(UNIX_EPOCH) {
            Ok(duration) => duration,
            Err(error) => {
                tracing::debug!(path = %path.display(), %error, "modification time predates Unix epoch");
                return None;
            }
        };
        Some(Self {
            len: metadata.len(),
            modified_secs: duration.as_secs(),
            modified_nanos: duration.subsec_nanos(),
        })
    }
}

/// What the cache knows about one program.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct CacheEntry {
    stamp: FileStamp,
    major: Option<u32>,
    /// When the version was read, in seconds since the Unix epoch.
    checked: u64,
}

impl CacheEntry {
    /// Whether the entry still counts at `now` (seconds since the Unix epoch).
    /// An entry from the future, after the clock was set back, does not.
    fn fresh(&self, now: u64) -> bool {
        now.checked_sub(self.checked)
            .is_some_and(|age| age < CACHE_TTL.as_secs())
    }
}

/// `time` in whole seconds since the Unix epoch; 0 before it.
fn unix_secs(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The cache's name for `program`: its absolute path, so the same relative
/// path in two folders is two entries.
fn cache_key(program: &Path) -> String {
    let resolved = match std::path::absolute(program) {
        Ok(path) => path,
        Err(error) => {
            tracing::debug!(path = %program.display(), %error, "cannot absolutize path for version cache key");
            program.to_path_buf()
        }
    };
    resolved.to_string_lossy().into_owned()
}

/// Versions found by running programs, kept in a small JSON file in the user's
/// cache folder so the next prompt does not run them again.
///
/// An entry counts for [`CACHE_TTL`], and only while the program's
/// [`FileStamp`] is the one it was read with.
#[derive(Debug, Default)]
pub struct VersionCache {
    path: Option<PathBuf>,
    entries: BTreeMap<String, CacheEntry>,
    changed: bool,
}

impl VersionCache {
    #[cfg(test)]
    pub(super) fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// `prompt-versions.json` in the `seleniumbase-rs` folder of the user's
    /// cache folder (`~/Library/Caches` on macOS, `$XDG_CACHE_HOME` or
    /// `~/.cache` on Linux, `%LOCALAPPDATA%` on Windows), when there is one.
    #[must_use]
    pub fn default_path() -> Option<PathBuf> {
        dirs::cache_dir().map(|dir| dir.join("seleniumbase-rs").join(CACHE_FILE))
    }

    /// The cache kept in the file at `path`. A file that is missing or cannot
    /// be read is an empty cache.
    #[must_use]
    pub fn open(path: PathBuf) -> Self {
        let entries = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                tracing::warn!(%error, path = %path.display(), "ignoring corrupt CLI prompt version cache");
                BTreeMap::new()
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "failed to read CLI prompt version cache");
                BTreeMap::new()
            }
        };
        Self {
            path: Some(path),
            entries,
            changed: false,
        }
    }

    /// A cache that remembers nothing and writes no file (`--no-cache`).
    #[must_use]
    pub fn disabled() -> Self {
        Self::default()
    }

    /// The major version remembered for `program` (`Some(None)` when it printed
    /// none), if it was read less than [`CACHE_TTL`] before `now` from the file
    /// `stamp` describes.
    #[must_use]
    pub fn get(&self, program: &Path, stamp: FileStamp, now: SystemTime) -> Option<Option<u32>> {
        let entry = self.entries.get(&cache_key(program))?;
        (entry.stamp == stamp && entry.fresh(unix_secs(now))).then_some(entry.major)
    }

    /// Remembers that `program`, as `stamp` describes it, gave `major` at `now`.
    pub fn put(&mut self, program: &Path, stamp: FileStamp, major: Option<u32>, now: SystemTime) {
        if self.path.is_none() {
            return;
        }
        let entry = CacheEntry {
            stamp,
            major,
            checked: unix_secs(now),
        };
        self.entries.insert(cache_key(program), entry);
        self.changed = true;
    }

    /// Writes the cache back to its file when something was added, leaving out
    /// the entries that have expired at `now`. The file is replaced in one
    /// step, so a prompt in another shell never reads half of it.
    ///
    /// # Errors
    ///
    /// When the folder cannot be created or the file cannot be written.
    pub fn save(&mut self, now: SystemTime) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if !self.changed {
            return Ok(());
        }
        let now = unix_secs(now);
        self.entries.retain(|_, entry| entry.fresh(now));
        let folder = match path.parent() {
            Some(folder) if !folder.as_os_str().is_empty() => folder,
            _ => Path::new("."),
        };
        std::fs::create_dir_all(folder)?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        serde_json::to_writer(&mut file, &self.entries)?;
        file.persist(path).map_err(|error| error.error)?;
        self.changed = false;
        Ok(())
    }
}
