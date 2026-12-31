//! Unit tests for driver operations, candidate ranking, caching, and relocation.

use std::fs;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;

use seleniumbase_rs::Browser;
use seleniumbase_rs::cli::scripts::sb_install;
use seleniumbase_rs::resources::assets;

use super::super::DriverPaths;
use super::discovery::{
    CandidateScope, DriverCandidate, collect_driver_candidates_in, select_best_driver_candidate,
};
use super::manage::purge_existing_for_force;
use super::relocate::{
    PathInstallMode, copy_dir_recursive, copy_driver_into_cache,
    relocate_if_needed_with_default_root,
};
use super::*;

fn test_paths(root: &Path, global_cache_dir: Option<PathBuf>) -> DriverPaths {
    DriverPaths {
        download_dir: root.join("downloaded_drivers"),
        install_dir: root.join("install_bin"),
        log_dir: root.join("logs"),
        config_dir: root.join("config"),
        global_cache_dir,
    }
}

#[cfg(unix)]
fn write_version_script(path: &Path, version_output: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create script parent dir");
    }
    fs::write(path, format!("#!/bin/sh\necho '{version_output}'\n")).expect("write version script");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod version script");
    // Warm up newly written script on macOS so timed version probes stay fast.
    let _ = Command::new(path).arg("--version").output();
    path.to_path_buf()
}

#[cfg(unix)]
#[tokio::test]
async fn matching_159_binary_beats_older_versioned_subfolders() {
    let dir = tempfile::tempdir().expect("tempdir");
    let empty_path = dir.path().join("empty_path");
    fs::create_dir_all(&empty_path).expect("empty path dir");
    let paths = test_paths(dir.path(), None);

    let drv_156 = write_version_script(
        &paths
            .download_dir
            .join("chromedriver-156.0.7000.12")
            .join("chromedriver"),
        "ChromeDriver 156.0.7000.12 (abc)",
    );
    let drv_158 = write_version_script(
        &paths
            .download_dir
            .join("chromedriver-158.0.8127.36")
            .join("chromedriver"),
        "ChromeDriver 158.0.8127.36 (def)",
    );
    let drv_159 = write_version_script(
        &paths.download_dir.join("chromedriver"),
        "ChromeDriver 159.0.8154.59 (ghi)",
    );
    let _ = drv_156;

    let candidates = collect_driver_candidates_in(
        "chromedriver",
        Some(Browser::Chrome),
        &paths,
        None,
        Some(empty_path.as_os_str()),
        dir.path(),
        CandidateScope::AllSources,
    );
    assert_eq!(candidates.len(), 3);

    let chosen_159 = select_best_driver_candidate(Browser::Chrome, Some(159), candidates.clone())
        .await
        .expect("should pick 159 driver");
    assert_eq!(chosen_159, (drv_159.clone(), Some(159)));

    // Without a known browser major, the highest detected major (159) still beats 158/156.
    let chosen_newest = select_best_driver_candidate(Browser::Chrome, None, candidates.clone())
        .await
        .expect("should pick newest driver");
    assert_eq!(chosen_newest, (drv_159, Some(159)));

    // When targeting a Chromium-family browser on major 158, the matching 158 binary wins.
    let chosen_158 = select_best_driver_candidate(Browser::Brave, Some(158), candidates)
        .await
        .expect("should pick matching 158 driver");
    assert_eq!(chosen_158, (drv_158, Some(158)));
}

#[cfg(unix)]
#[tokio::test]
async fn global_cache_fallback_finds_driver_when_local_dirs_are_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let empty_path = dir.path().join("empty_path");
    fs::create_dir_all(&empty_path).expect("empty path dir");
    let global_cache = dir.path().join("global_cache");
    let paths = test_paths(dir.path(), Some(global_cache.clone()));

    let cached_159 = write_version_script(
        &global_cache
            .join("chromedriver-159.0.8154.59")
            .join("chromedriver"),
        "ChromeDriver 159.0.8154.59 (cached)",
    );

    let candidates = collect_driver_candidates_in(
        "chromedriver",
        Some(Browser::Chrome),
        &paths,
        None,
        Some(empty_path.as_os_str()),
        dir.path(),
        CandidateScope::AllSources,
    );
    let chosen = select_best_driver_candidate(Browser::Chrome, Some(159), candidates)
        .await
        .expect("should resolve cached driver");
    assert_eq!(chosen, (cached_159, Some(159)));
}

#[test]
fn copy_driver_into_cache_copies_versioned_driver_and_metadata() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src_dir = dir
        .path()
        .join("downloaded_drivers")
        .join("chromedriver-159.0.8154.59");
    fs::create_dir_all(&src_dir).expect("create src dir");
    let src_bin = src_dir.join(assets::chromedriver_file_name());
    fs::write(&src_bin, b"fake-driver-bytes").expect("write fake driver");

    let cache_dir = dir.path().join("global_cache");
    let installed = sb_install::Installed {
        path: src_bin,
        version: Some("159.0.8154.59".to_owned()),
        driver: None,
        copied_to: None,
    };

    let cached = copy_driver_into_cache(
        &installed,
        sb_install::DriverName::Chromedriver,
        "stable",
        Some(Browser::Chrome),
        &cache_dir,
    )
    .expect("mirror into cache");

    assert_eq!(
        cached,
        cache_dir
            .join("chromedriver-159.0.8154.59")
            .join(assets::chromedriver_file_name())
    );
    assert_eq!(
        fs::read(&cached).expect("read cached"),
        b"fake-driver-bytes"
    );
    let meta = read_driver_meta(cached.parent().expect("parent")).expect("cached meta");
    assert_eq!(meta.driver, "chromedriver");
    assert_eq!(meta.version, "159.0.8154.59");
    assert_eq!(meta.channel, "stable");
    assert_eq!(meta.browser.as_deref(), Some("chrome"));
}

#[cfg(unix)]
#[tokio::test]
async fn vivaldi_and_opera_match_chromedriver_major_and_return_effective_major() {
    let dir = tempfile::tempdir().expect("tempdir");
    let empty_path = dir.path().join("empty_path");
    fs::create_dir_all(&empty_path).expect("empty path dir");
    let paths = test_paths(dir.path(), None);

    let drv_134 = write_version_script(
        &paths
            .download_dir
            .join("chromedriver-134.0.6998.178")
            .join("chromedriver"),
        "ChromeDriver 134.0.6998.178 (abc)",
    );
    let _drv_156 = write_version_script(
        &paths
            .download_dir
            .join("chromedriver-156.0.7000.12")
            .join("chromedriver"),
        "ChromeDriver 156.0.7000.12 (def)",
    );

    for browser in [Browser::Vivaldi, Browser::Opera] {
        let candidates = collect_driver_candidates_in(
            "chromedriver",
            Some(browser),
            &paths,
            None,
            Some(empty_path.as_os_str()),
            dir.path(),
            CandidateScope::AllSources,
        );
        let chosen = select_best_driver_candidate(browser, Some(134), candidates)
            .await
            .expect("should resolve matching 134 chromedriver");
        assert_eq!(chosen, (drv_134.clone(), Some(134)), "browser={browser:?}");
    }

    // Even when --version produces no parseable output, effective_major falls back to folder version.
    let unprobed = paths
        .download_dir
        .join("chromedriver-135.0.7010.1")
        .join("chromedriver");
    fs::create_dir_all(unprobed.parent().expect("parent")).expect("mkdir");
    fs::write(&unprobed, b"not-a-script").expect("write");
    let fallback_only = vec![DriverCandidate {
        path: unprobed.clone(),
        parsed_version: vec![135, 0, 7010, 1],
        source_rank: 1,
    }];
    let chosen = select_best_driver_candidate(Browser::Vivaldi, Some(135), fallback_only)
        .await
        .expect("should return folder-derived effective major");
    assert_eq!(chosen, (unprobed, Some(135)));
}

#[test]
fn run_clean_channel_sorts_versions_numerically_keeping_newest() {
    let dir = tempfile::tempdir().expect("tempdir");
    let paths = test_paths(dir.path(), None);
    let old_dir = paths.download_dir.join("chromedriver-99.0.4844.51");
    let new_dir = paths.download_dir.join("chromedriver-136.0.7100.4");
    fs::create_dir_all(&old_dir).expect("mkdir old");
    fs::create_dir_all(&new_dir).expect("mkdir new");
    fs::write(old_dir.join(assets::chromedriver_file_name()), b"old").expect("write old");
    fs::write(new_dir.join(assets::chromedriver_file_name()), b"new").expect("write new");
    write_driver_meta(
        &old_dir,
        &DriverMeta {
            driver: "chromedriver".to_owned(),
            version: "99.0.4844.51".to_owned(),
            channel: "stable".to_owned(),
            browser: Some("chrome".to_owned()),
        },
    )
    .expect("write old meta");
    write_driver_meta(
        &new_dir,
        &DriverMeta {
            driver: "chromedriver".to_owned(),
            version: "136.0.7100.4".to_owned(),
            channel: "stable".to_owned(),
            browser: Some("chrome".to_owned()),
        },
    )
    .expect("write new meta");

    let opts = crate::DriversCleanArgs {
        keep: 1,
        channel: Some("stable".to_owned()),
        all: false,
        dry_run: false,
        download_dir: None,
        install_dir: None,
    };
    let mut buf = Vec::new();
    run_clean(&opts, &paths, &mut buf).expect("run_clean");
    assert!(
        new_dir.exists(),
        "136.0.7100.4 must be kept over 99.0.4844.51"
    );
    assert!(!old_dir.exists(), "99.0.4844.51 must be removed");
}

#[cfg(unix)]
#[test]
fn copy_dir_recursive_refuses_symlinks_and_relocate_copies_only_binary_from_default_root() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("src_dir");
    let outside = dir.path().join("outside");
    fs::create_dir_all(&src).expect("mkdir src");
    fs::create_dir_all(&outside).expect("mkdir outside");
    fs::write(outside.join("secret.txt"), b"secret").expect("write secret");
    symlink(&outside, src.join("escape")).expect("symlink");

    let dst = dir.path().join("dst_dir");
    let err = copy_dir_recursive(&src, &dst).expect_err("copy dir recursive should fail");
    assert!(err.to_string().contains("symlink"), "{err}");

    // When installed.path sits directly in default_root, only the binary is relocated.
    let default_root = dir.path().join("default_drivers");
    fs::create_dir_all(&default_root).expect("mkdir default");
    let bin = default_root.join(assets::chromedriver_file_name());
    fs::write(&bin, b"driver-159").expect("write bin");
    fs::write(default_root.join("unrelated_sibling"), b"do-not-copy").expect("write sibling");

    let custom_dir = dir.path().join("custom_drivers");
    let mut paths = test_paths(dir.path(), None);
    paths.download_dir = custom_dir.clone();
    let installed = sb_install::Installed {
        path: bin,
        version: Some("159.0.8154.59".to_owned()),
        driver: None,
        copied_to: None,
    };
    let relocated = relocate_if_needed_with_default_root(
        &installed,
        "chromedriver",
        "stable",
        Some(Browser::Chrome),
        &paths,
        PathInstallMode::DownloadOnly,
        &default_root,
    )
    .expect("relocate binary");
    assert_eq!(
        relocated,
        custom_dir
            .join("chromedriver-159.0.8154.59")
            .join(assets::chromedriver_file_name())
    );
    assert!(relocated.is_file());
    assert!(
        !custom_dir
            .join("chromedriver-159.0.8154.59")
            .join("unrelated_sibling")
            .exists(),
        "relocating an unversioned binary must not copy unrelated siblings"
    );
}

#[test]
fn purge_existing_for_force_removes_matching_channel_and_preserves_other_channels() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stable_dir = dir.path().join("chromedriver-158.0.8127.36");
    let canary_dir = dir.path().join("chromedriver-160.0.8200.1");
    fs::create_dir_all(&stable_dir).expect("mkdir stable");
    fs::create_dir_all(&canary_dir).expect("mkdir canary");
    fs::write(stable_dir.join(assets::chromedriver_file_name()), b"s").expect("write stable");
    fs::write(canary_dir.join(assets::chromedriver_file_name()), b"c").expect("write canary");
    write_driver_meta(
        &stable_dir,
        &DriverMeta {
            driver: "chromedriver".to_owned(),
            version: "158.0.8127.36".to_owned(),
            channel: "stable".to_owned(),
            browser: Some("chrome".to_owned()),
        },
    )
    .expect("meta stable");
    write_driver_meta(
        &canary_dir,
        &DriverMeta {
            driver: "chromedriver".to_owned(),
            version: "160.0.8200.1".to_owned(),
            channel: "canary".to_owned(),
            browser: Some("chrome".to_owned()),
        },
    )
    .expect("meta canary");

    let removed =
        purge_existing_for_force(dir.path(), None, "chromedriver", None, "stable").expect("purge");
    assert_eq!(removed, 1);
    assert!(!stable_dir.exists());
    assert!(canary_dir.exists());
}
