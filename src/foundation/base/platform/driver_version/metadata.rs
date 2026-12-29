//! Static metadata inspection for browser bundles and install directories.

use std::ffi::OsStr;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use crate::base::kind::Browser;

use super::{FORK_CHROMIUM_MILESTONE_FLOOR, major_version, two_part_major, version_parts};

/// Upper bound read from an app bundle `Info.plist`; Chrome's is around 20 KB.
const MAX_PLIST_BYTES: u64 = 1024 * 1024;

/// Reads an `Info.plist` file up to `MAX_PLIST_BYTES`.
fn read_plist_file(plist_path: &Path) -> Option<String> {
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

/// Returns the macOS app bundle `Contents/` directory when `binary` lives in
/// `<App>.app/Contents/MacOS/<executable>`.
fn bundle_contents_dir(binary: &Path) -> Option<&Path> {
    let macos = binary.parent()?;
    let contents = macos.parent()?;
    (macos.file_name() == Some(OsStr::new("MacOS"))
        && contents.file_name() == Some(OsStr::new("Contents")))
    .then_some(contents)
}

/// Returns `true` when `binary` sits inside a macOS `<App>.app/Contents/MacOS/` bundle.
pub(super) fn is_macos_bundle_binary(binary: &Path) -> bool {
    bundle_contents_dir(binary).is_some()
}

/// The major version in the `Info.plist` of the macOS app bundle whose
/// `Contents/MacOS/` folder holds `binary`.
pub(super) fn major_from_bundle(binary: &Path) -> Option<u32> {
    let contents = bundle_contents_dir(binary)?;
    let plist = read_plist_file(&contents.join("Info.plist"))?;
    bundle_major_version(plist_string(&plist, "CFBundleShortVersionString")?)
}

/// Resolves the embedded Chromium major version for a Vivaldi or Opera macOS
/// app bundle (`Contents/Frameworks/<Name> Framework.framework/Versions/...`
/// and `Contents/Versions/<chromium-version>/...`).
///
/// Never falls back to the outer bundle's marketing `CFBundleShortVersionString`.
pub(super) fn embedded_chromium_major_from_bundle(binary: &Path, browser: Browser) -> Option<u32> {
    let contents = bundle_contents_dir(binary)?;
    let outer_marketing = read_plist_file(&contents.join("Info.plist")).and_then(|plist| {
        plist_string(&plist, "CFBundleShortVersionString").and_then(major_version)
    });
    let framework_names: &[&str] = match browser {
        Browser::Vivaldi => &["Vivaldi Framework.framework"],
        Browser::Opera => &["Opera Framework.framework"],
        _ => return None,
    };

    for framework_name in framework_names {
        let versions_dir = contents
            .join("Frameworks")
            .join(framework_name)
            .join("Versions");
        if let Some(major) = chromium_major_from_framework_versions(&versions_dir, outer_marketing)
        {
            return Some(major);
        }
    }

    // Opera also packages frameworks under `Contents/Versions/<version>/Opera Framework.framework`.
    let versions_dir = contents.join("Versions");
    chromium_major_from_contents_versions(&versions_dir, framework_names, outer_marketing)
}

/// Inspects `<Framework>.framework/Versions/` (checking `Current` first, then
/// newest versioned subdirectory) for an embedded Chromium milestone.
fn chromium_major_from_framework_versions(
    versions_dir: &Path,
    outer_marketing: Option<u32>,
) -> Option<u32> {
    let current = versions_dir.join("Current");
    if let Some(major) = chromium_major_from_framework_version_dir(&current, outer_marketing) {
        return Some(major);
    }
    let mut dirs = sorted_version_subdirs(versions_dir);
    dirs.reverse();
    for (parts, dir_path) in dirs {
        if let Some(major) = chromium_major_from_framework_version_dir(&dir_path, outer_marketing) {
            return Some(major);
        }
        if is_distinct_chromium_major(parts[0], outer_marketing) {
            return Some(parts[0]);
        }
    }
    None
}

/// Inspects `Contents/Versions/<version>/<Framework>.framework` entries.
fn chromium_major_from_contents_versions(
    versions_dir: &Path,
    framework_names: &[&str],
    outer_marketing: Option<u32>,
) -> Option<u32> {
    let mut dirs = sorted_version_subdirs(versions_dir);
    dirs.reverse();
    for (parts, dir_path) in dirs {
        for framework_name in framework_names {
            let fw_dir = dir_path.join(framework_name);
            if let Some(major) = chromium_major_from_framework_version_dir(&fw_dir, outer_marketing)
            {
                return Some(major);
            }
            if fw_dir.is_dir() && is_distinct_chromium_major(parts[0], outer_marketing) {
                return Some(parts[0]);
            }
        }
    }
    None
}

/// Reads embedded Chromium version metadata from a framework version directory
/// (`Resources/Info.plist`, `Info.plist`, or resolved symlink directory name).
fn chromium_major_from_framework_version_dir(
    dir: &Path,
    outer_marketing: Option<u32>,
) -> Option<u32> {
    if !dir.is_dir() {
        return None;
    }
    for rel in ["Resources/Info.plist", "Info.plist"] {
        if let Some(plist) = read_plist_file(&dir.join(rel)) {
            for key in [
                "ChromiumVersion",
                "CFBundleShortVersionString",
                "CFBundleVersion",
            ] {
                if let Some(raw) = plist_string(&plist, key)
                    && let Some(major) = major_version(raw)
                    && is_distinct_chromium_major(major, outer_marketing)
                {
                    return Some(major);
                }
            }
        }
    }
    // Check canonicalized folder name (resolves `Current -> 134.0.6998.178`).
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
        .and_then(version_parts)
        .map(|parts| parts[0])
        .filter(|&major| is_distinct_chromium_major(major, outer_marketing))
}

/// Returns `true` when `major` looks like a Chromium milestone rather than a
/// browser's own marketing version (e.g. Vivaldi `7` or Opera `117` matching
/// the outer bundle's marketing major).
fn is_distinct_chromium_major(major: u32, outer_marketing: Option<u32>) -> bool {
    major >= FORK_CHROMIUM_MILESTONE_FLOOR && outer_marketing != Some(major)
}

/// Resolves embedded Chromium version metadata for Windows/Linux Vivaldi/Opera
/// install directories without mistaking the marketing folder (`7.3.3635.9` or
/// `117.0.5408.53`) for Chromium's milestone.
pub(super) fn embedded_chromium_major_from_install_dir(binary: &Path) -> Option<u32> {
    let parent = binary.parent()?;
    if let Some(major) = chromium_major_from_manifests_in(parent, None) {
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
        if let Some(major) = chromium_major_from_manifests_in(&dir_path, Some(parts[0])) {
            return Some(major);
        }
    }
    None
}

/// Looks for a `<M.m.b.p>.manifest` file in `dir` whose version represents an
/// embedded Chromium build (major >= `FORK_CHROMIUM_MILESTONE_FLOOR` and
/// distinct from `outer_marketing`).
fn chromium_major_from_manifests_in(dir: &Path, outer_marketing: Option<u32>) -> Option<u32> {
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
            let parts = version_parts(stem)?;
            is_distinct_chromium_major(parts[0], outer_marketing).then_some(parts)
        })
        .collect();
    versions.sort_unstable();
    versions.last().map(|parts| parts[0])
}

/// Lists direct subdirectories of `dir` whose names are four-part version
/// strings (`M.m.b.p`), sorted ascending.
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
            let parts = entry.file_name().to_str().and_then(version_parts)?;
            Some((parts, entry.path()))
        })
        .collect();
    dirs.sort_unstable_by_key(|(parts, _)| *parts);
    dirs
}

/// Parses a bare version string from an app bundle's `Info.plist` (such as
/// `159.0.8154.59`, `148.0`, or `26.2`), where two or more numeric parts are valid.
fn bundle_major_version(value: &str) -> Option<u32> {
    major_version(value).or_else(|| two_part_major(value))
}

/// The `<string>` that follows `<key>key</key>` in an XML property list.
fn plist_string<'a>(plist: &'a str, key: &str) -> Option<&'a str> {
    let marker = format!("<key>{key}</key>");
    let after = &plist[plist.find(&marker)? + marker.len()..];
    let value = after.trim_start().strip_prefix("<string>")?;
    Some(value[..value.find("</string>")?].trim())
}

/// The major version of the newest folder beside `binary` whose name is a
/// whole version such as `154.0.8037.98`. When an update waits for a restart
/// (`new_chrome.exe` beside `chrome.exe`), the newest folder is the update's,
/// so the one before it counts.
pub(super) fn major_from_install_dir(binary: &Path) -> Option<u32> {
    let parent = binary.parent()?;
    let entries = match std::fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::debug!(%error, dir = %parent.display(), "could not read install directory");
            return None;
        }
    };
    let mut versions: Vec<[u32; 4]> = entries
        .filter_map(|entry| match entry {
            Ok(entry) => Some(entry),
            Err(error) => {
                tracing::debug!(%error, dir = %parent.display(), "could not read install directory entry");
                None
            }
        })
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().to_str().and_then(version_parts))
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
