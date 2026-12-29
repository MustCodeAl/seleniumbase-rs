//! Browser inspection and best-matching driver candidate resolution.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use seleniumbase_rs::Browser;
use seleniumbase_rs::browser::driver_version::{binary_major_for, driver_major_for};
use seleniumbase_rs::cli::prompt;
use seleniumbase_rs::cli::scripts::sb_install;
use seleniumbase_rs::resources::assets;

use super::super::DriverPaths;
use super::{read_driver_meta, read_driver_meta_async};

/// Status snapshot for one browser inspected by `sbrs drivers`.
pub(crate) struct BrowserDriverRow {
    pub(crate) browser: Browser,
    pub(crate) browser_path: Option<PathBuf>,
    pub(crate) browser_major: Option<u32>,
    pub(crate) driver_stem: &'static str,
    pub(crate) driver_path: Option<PathBuf>,
    pub(crate) driver_major: Option<u32>,
    pub(crate) channel: Option<String>,
    pub(crate) status: &'static str,
    pub(crate) ready: bool,
}

pub(super) fn driver_requires_matching_major(browser: Browser) -> bool {
    !matches!(
        browser,
        Browser::Firefox | Browser::Safari | Browser::InternetExplorer | Browser::Remote
    )
}

/// Which candidate sources to scan when resolving a driver binary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CandidateScope {
    /// Inspect `install_dir`, `download_dir`, `PATH`, `global_cache_dir`, and OS fallbacks together.
    AllSources,
    /// Inspect `install_dir` and `download_dir` first, falling back to `PATH` and `global_cache_dir`
    /// only when managed directories hold no matching binary.
    ManagedThenFallback,
    /// Inspect `install_dir` and `download_dir` first, falling back to `global_cache_dir` only.
    ManagedThenCache,
}

#[derive(Clone, Debug)]
pub(super) struct DriverCandidate {
    pub(super) path: PathBuf,
    pub(super) parsed_version: Vec<u32>,
    pub(super) source_rank: u8,
}

pub(super) fn parse_numeric_version(version: &str) -> Vec<u32> {
    let trimmed = version.trim().trim_start_matches('v');
    let mut parts = Vec::new();
    for segment in trimmed.split('.') {
        match segment.parse::<u32>() {
            Ok(num) => parts.push(num),
            Err(_) => break,
        }
    }
    parts
}

pub(super) fn browser_for_stem(stem: &str, selected: Option<Browser>) -> Browser {
    if let Some(browser) = selected {
        return browser;
    }
    match stem {
        "geckodriver" => Browser::Firefox,
        "msedgedriver" => Browser::Edge,
        "safaridriver" => Browser::Safari,
        _ => Browser::Chrome,
    }
}

fn push_candidate(
    candidates: &mut Vec<DriverCandidate>,
    seen: &mut BTreeSet<PathBuf>,
    path: PathBuf,
    parsed_version: Vec<u32>,
    source_rank: u8,
) {
    if !path.is_file() {
        return;
    }
    let key = match fs::canonicalize(&path) {
        Ok(canonical) => canonical,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            tracing::debug!(
                path = %path.display(),
                %error,
                "failed to canonicalize driver candidate; skipping unresolved path"
            );
            return;
        }
    };
    if seen.insert(key) {
        candidates.push(DriverCandidate {
            path,
            parsed_version,
            source_rank,
        });
    }
}

fn collect_downloaded_candidates(
    root: &Path,
    stem: &str,
    source_rank: u8,
    candidates: &mut Vec<DriverCandidate>,
    seen: &mut BTreeSet<PathBuf>,
) {
    let downloaded = match sb_install::list_downloaded_drivers(root) {
        Ok(entries) => entries,
        Err(error) => {
            tracing::debug!(dir = %root.display(), %error, "failed to scan driver directory");
            return;
        }
    };
    for entry in downloaded {
        if entry.name.to_string() != stem {
            continue;
        }
        let parsed_version = entry
            .version
            .as_deref()
            .map(parse_numeric_version)
            .filter(|parts| !parts.is_empty())
            .or_else(|| {
                entry
                    .executable
                    .parent()
                    .and_then(read_driver_meta)
                    .map(|meta| parse_numeric_version(&meta.version))
                    .filter(|parts| !parts.is_empty())
            })
            .unwrap_or_default();
        push_candidate(
            candidates,
            seen,
            entry.executable,
            parsed_version,
            source_rank,
        );
    }
}

pub(super) fn collect_driver_candidates_in(
    stem: &str,
    browser: Option<Browser>,
    paths: &DriverPaths,
    configured: Option<&OsStr>,
    path_var: Option<&OsStr>,
    cwd: &Path,
    scope: CandidateScope,
) -> Vec<DriverCandidate> {
    let mut candidates = Vec::new();
    let mut seen = BTreeSet::new();

    if let Some(configured) = configured.filter(|value| !value.is_empty()) {
        let path = PathBuf::from(configured);
        if path.is_file() {
            let parsed_version = path
                .parent()
                .and_then(read_driver_meta)
                .map(|meta| parse_numeric_version(&meta.version))
                .unwrap_or_default();
            push_candidate(&mut candidates, &mut seen, path, parsed_version, 0);
        }
        return candidates;
    }

    let suffix = std::env::consts::EXE_SUFFIX;
    let in_install = paths.install_dir.join(format!("{stem}{suffix}"));
    push_candidate(&mut candidates, &mut seen, in_install, Vec::new(), 0);
    collect_downloaded_candidates(&paths.download_dir, stem, 1, &mut candidates, &mut seen);

    let include_fallbacks = match scope {
        CandidateScope::AllSources => true,
        CandidateScope::ManagedThenFallback | CandidateScope::ManagedThenCache => {
            candidates.is_empty()
        }
    };
    if include_fallbacks {
        if scope != CandidateScope::ManagedThenCache
            && let Some(on_path) =
                path_var.and_then(|value| which::which_in(stem, Some(value), cwd).ok())
        {
            push_candidate(&mut candidates, &mut seen, on_path, Vec::new(), 2);
        }
        if let Some(cache_dir) = paths.global_cache_dir.as_deref()
            && cache_dir != paths.download_dir.as_path()
        {
            collect_downloaded_candidates(cache_dir, stem, 3, &mut candidates, &mut seen);
        }
        if scope != CandidateScope::ManagedThenCache
            && (browser == Some(Browser::Safari) || stem == "safaridriver")
        {
            let system_safari = PathBuf::from("/usr/bin/safaridriver");
            push_candidate(&mut candidates, &mut seen, system_safari, Vec::new(), 4);
        }
    }
    candidates
}

pub(super) async fn select_best_driver_candidate(
    browser: Browser,
    browser_major: Option<u32>,
    candidates: Vec<DriverCandidate>,
) -> Option<(PathBuf, Option<u32>)> {
    if candidates.is_empty() {
        return None;
    }
    let require_match = driver_requires_matching_major(browser);
    struct RankedCandidate {
        rank: (bool, Vec<u32>, Reverse<u8>),
        path: PathBuf,
        major: Option<u32>,
    }
    let mut best: Option<RankedCandidate> = None;

    for candidate in candidates {
        let detected_major = driver_major_for(&candidate.path, browser).await;
        let effective_major = detected_major.or_else(|| candidate.parsed_version.first().copied());
        let effective_version = match detected_major {
            Some(major) => {
                if candidate.parsed_version.first().copied() == Some(major) {
                    candidate.parsed_version
                } else {
                    vec![major]
                }
            }
            None => candidate.parsed_version,
        };
        let matches_browser = matches!(
            (require_match, browser_major, effective_major),
            (true, Some(bm), Some(dm)) if bm == dm
        );
        let rank = (
            matches_browser,
            effective_version,
            Reverse(candidate.source_rank),
        );
        let should_replace = best.as_ref().is_none_or(|prev| rank > prev.rank);
        if should_replace {
            best = Some(RankedCandidate {
                rank,
                path: candidate.path,
                major: effective_major,
            });
        }
    }

    best.map(|entry| (entry.path, entry.major))
}

pub(super) async fn resolve_driver_for_stem(
    stem: &'static str,
    browser: Browser,
    browser_major: Option<u32>,
    paths: &DriverPaths,
    scope: CandidateScope,
) -> Option<(PathBuf, Option<u32>)> {
    let configured = (stem == assets::driver_stem_for(browser))
        .then(|| std::env::var_os(assets::driver_path_var_for(browser)))
        .flatten();
    let path_var = std::env::var_os("PATH");
    let paths_owned = paths.clone();
    let candidates = match tokio::task::spawn_blocking(move || {
        let cwd = std::env::current_dir().unwrap_or_default();
        collect_driver_candidates_in(
            stem,
            Some(browser),
            &paths_owned,
            configured.as_deref(),
            path_var.as_deref(),
            &cwd,
            scope,
        )
    })
    .await
    {
        Ok(candidates) => candidates,
        Err(error) => {
            tracing::debug!(%error, "driver candidate scan task failed");
            return None;
        }
    };
    select_best_driver_candidate(browser, browser_major, candidates).await
}

async fn active_driver_for_paths(
    browser: Browser,
    browser_major: Option<u32>,
    paths: &DriverPaths,
) -> Option<(PathBuf, Option<u32>)> {
    resolve_driver_for_stem(
        assets::driver_stem_for(browser),
        browser,
        browser_major,
        paths,
        CandidateScope::AllSources,
    )
    .await
}

pub(crate) async fn inspect_browsers(
    targets: &[Browser],
    paths: &DriverPaths,
) -> Vec<BrowserDriverRow> {
    let chrome_bin_env =
        seleniumbase_rs::config::env_vars::text("SB_CHROME_BIN").map(std::ffi::OsString::from);
    let targets_owned = targets.to_vec();
    let probed = match tokio::task::spawn_blocking(move || {
        let mut discovered = Vec::with_capacity(targets_owned.len());
        for browser in targets_owned {
            let driver_stem = assets::driver_stem_for(browser);
            let location = prompt::locate_browser_for(browser, None, chrome_bin_env.as_deref());
            let browser_path = match &location {
                prompt::BrowserLocation::Found(path) => Some(path.clone()),
                prompt::BrowserLocation::Given { path, .. } if path.is_file() => Some(path.clone()),
                _ => None,
            };
            discovered.push((browser, driver_stem, browser_path));
        }
        discovered
    })
    .await
    {
        Ok(discovered) => discovered,
        Err(error) => {
            tracing::debug!(%error, "browser inspection task failed");
            return Vec::new();
        }
    };

    let mut rows = Vec::with_capacity(probed.len());
    for (browser, driver_stem, browser_path) in probed {
        let browser_major = match &browser_path {
            Some(path) => binary_major_for(path, browser).await,
            None => None,
        };
        let (driver_path, driver_major) =
            match active_driver_for_paths(browser, browser_major, paths).await {
                Some((path, major)) => (Some(path), major),
                None => (None, None),
            };
        let channel = match driver_path.as_deref().and_then(Path::parent) {
            Some(dir) => read_driver_meta_async(dir).await.map(|m| m.channel),
            None => None,
        };

        let (status, ready) = match (&browser_path, &driver_path, browser_major, driver_major) {
            (None, _, _, _) => ("not installed", false),
            (Some(_), None, _, _) => ("no driver", false),
            (Some(_), Some(_), Some(bm), Some(dm)) => {
                if !driver_requires_matching_major(browser) || bm == dm {
                    ("ready", true)
                } else {
                    ("mismatch", false)
                }
            }
            (Some(_), Some(_), _, _) => ("ready", true),
        };

        rows.push(BrowserDriverRow {
            browser,
            browser_path,
            browser_major,
            driver_stem,
            driver_path,
            driver_major,
            channel,
            status,
            ready,
        });
    }
    rows
}
