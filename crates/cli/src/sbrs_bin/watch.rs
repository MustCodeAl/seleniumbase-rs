//! Lightweight polling file watcher and affected-test selector for `sbrs test --watch`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Default poll interval between filesystem snapshots.
pub(crate) const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(500);

const IGNORED_DIRS: &[&str] = &[
    "target",
    ".git",
    "latest_logs",
    "mcp_output",
    "node_modules",
];
const WATCHED_EXTENSIONS: &[&str] = &["rs", "toml", "feature"];

/// Returns the default workspace roots to watch relative to `cwd`.
pub(crate) fn default_watch_roots(cwd: &Path) -> Vec<PathBuf> {
    ["src", "tests", "examples", "crates"]
        .iter()
        .map(|dir| cwd.join(dir))
        .filter(|path| path.exists())
        .collect()
}

/// Captures modification timestamps for watched source/test/config files under `roots`.
pub(crate) fn snapshot_tree(roots: &[PathBuf]) -> BTreeMap<PathBuf, SystemTime> {
    let mut out = BTreeMap::new();
    for root in roots {
        collect_dir(root, &mut out);
    }
    out
}

fn collect_dir(dir: &Path, out: &mut BTreeMap<PathBuf, SystemTime>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) => {
            tracing::debug!(?dir, %err, "watch: skipping unreadable directory");
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if path.is_dir() {
            if !IGNORED_DIRS.iter().any(|ignored| *ignored == name_str) {
                collect_dir(&path, out);
            }
            continue;
        }
        let is_watched = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| WATCHED_EXTENSIONS.contains(&ext));
        if is_watched
            && let Ok(meta) = entry.metadata()
            && let Ok(modified) = meta.modified()
        {
            out.insert(path, modified);
        }
    }
}

/// Returns sorted paths that were added or modified between `previous` and `current`.
pub(crate) fn diff_snapshots(
    previous: &BTreeMap<PathBuf, SystemTime>,
    current: &BTreeMap<PathBuf, SystemTime>,
) -> Vec<PathBuf> {
    let mut changed = Vec::new();
    for (path, mtime) in current {
        match previous.get(path) {
            None => changed.push(path.clone()),
            Some(prev_mtime) if prev_mtime != mtime => changed.push(path.clone()),
            Some(_) => {}
        }
    }
    changed
}

/// Derives an affected integration test name or filter when all changed files
/// map cleanly to a single test file under `tests/`. Returns `None` when a
/// library/manifest change or multi-target change requires running the full plan.
pub(crate) fn select_affected_test(changed: &[PathBuf]) -> Option<String> {
    if changed.is_empty() {
        return None;
    }
    let mut selected: Option<String> = None;
    for path in changed {
        let components: Vec<String> = path
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let tests_idx = components.iter().position(|c| c == "tests")?;
        let rest = &components[tests_idx + 1..];
        let candidate = match rest {
            [file] if file.ends_with(".rs") => file.strip_suffix(".rs")?.to_owned(),
            [subdir, ..] => subdir.clone(),
            [] => return None,
        };
        if candidate == "mod" || candidate == "support" {
            return None;
        }
        match &selected {
            None => selected = Some(candidate),
            Some(prev) if prev == &candidate => {}
            Some(_) => return None,
        }
    }
    selected
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn snapshot_and_diff_detect_created_and_modified_files() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let src = tmp.path().join("src");
        let target = tmp.path().join("target");
        fs::create_dir_all(&src).expect("src dir");
        fs::create_dir_all(&target).expect("target dir");

        let lib_rs = src.join("lib.rs");
        fs::write(&lib_rs, "pub fn one() {}\n").expect("write lib.rs");
        fs::write(target.join("ignored.rs"), "// ignored\n").expect("write target");

        let first = snapshot_tree(&[tmp.path().to_path_buf()]);
        assert_eq!(first.len(), 1);
        assert!(first.contains_key(&lib_rs));

        let added_rs = src.join("extra.rs");
        fs::write(&added_rs, "pub fn two() {}\n").expect("write extra.rs");

        let second = snapshot_tree(&[tmp.path().to_path_buf()]);
        let changed = diff_snapshots(&first, &second);
        assert_eq!(changed, vec![added_rs]);

        let updated_mtime = first[&lib_rs] + Duration::from_secs(2);
        fs::File::options()
            .write(true)
            .open(&lib_rs)
            .expect("open lib.rs")
            .set_modified(updated_mtime)
            .expect("set mtime");
        let third = snapshot_tree(&[tmp.path().to_path_buf()]);
        assert_eq!(diff_snapshots(&second, &third), vec![lib_rs]);
    }

    #[test]
    fn select_affected_test_narrows_single_test_and_falls_back_for_src() {
        assert_eq!(
            select_affected_test(&[PathBuf::from("tests/smoke.rs")]),
            Some("smoke".to_owned())
        );
        assert_eq!(
            select_affected_test(&[PathBuf::from("tests/offline/api_tests.rs")]),
            Some("offline".to_owned())
        );
        assert_eq!(select_affected_test(&[PathBuf::from("src/lib.rs")]), None);
        assert_eq!(
            select_affected_test(&[PathBuf::from("tests/a.rs"), PathBuf::from("tests/b.rs")]),
            None
        );
    }
}
