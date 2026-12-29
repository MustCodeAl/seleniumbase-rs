//! Unit tests for browser and WebDriver version detection.

use std::path::Path;
use std::time::Duration;

use crate::base::kind::Browser;

use super::*;

#[test]
fn the_major_version_is_read_from_real_output() {
    let cases = [
        ("Google Chrome 155.0.8059.40 \n", Some(155)),
        (
            "ChromeDriver 155.0.8059.40 (cfaadc5a132d-refs/branch-heads/8059@{#936})",
            Some(155),
        ),
        (
            "Chromium 120.0.6099.224 built on Debian 12.5, running on Debian 12.5",
            Some(120),
        ),
        ("Google Chrome for Testing 156.0.8100.0", Some(156)),
        ("Google Chrome", None),
        ("", None),
        ("version 12 of 3.4", None),
        ("1.2", None),
        ("x.155.0.1", None),
    ];
    for (text, expected) in cases {
        assert_eq!(major_version(text), expected, "{text:?}");
    }
}

#[test]
fn fit_needs_both_versions_to_judge() {
    assert_eq!(fit(Some(155), Some(155)), Fit::Matches);
    assert_eq!(
        fit(Some(151), Some(155)),
        Fit::Mismatch {
            driver: 151,
            browser: 155
        }
    );
    assert_eq!(fit(None, Some(155)), Fit::Unknown);
    assert_eq!(fit(Some(155), None), Fit::Unknown);
    assert_eq!(fit(None, None), Fit::Unknown);
}

#[cfg(unix)]
fn stand_in(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write stand-in script");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .expect("chmod stand-in script");
    // The first run of a freshly written script can be slow on macOS.
    let _ = std::process::Command::new(&path).arg("--version").output();
    path
}

#[cfg(unix)]
#[tokio::test]
async fn a_program_that_prints_a_version_is_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    let driver = stand_in(
        dir.path(),
        "driver",
        "echo 'ChromeDriver 155.0.8059.40 (abc)'",
    );
    assert_eq!(binary_major(&driver).await, Some(155));
}

#[test]
fn only_whole_four_part_versions_name_an_install_folder() {
    assert_eq!(version_parts("154.0.8037.98"), Some([154, 0, 8037, 98]));
    for name in [
        "154.0.8037",
        "154.0.8037.98.1",
        "v154.0.8037.98",
        "msedgedriver-155.0.4283.45",
        "Locales",
        "1..2.3",
    ] {
        assert_eq!(version_parts(name), None, "{name}");
    }
}

/// Chrome on Windows: `chrome.exe --version` prints nothing, and the
/// version is the name of the folder beside it.
#[cfg(unix)]
#[tokio::test]
async fn a_silent_browser_is_known_by_the_newest_version_folder_beside_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let chrome = stand_in(dir.path(), "chrome", "exit 0");
    for folder in ["153.0.7999.12", "154.0.8037.98", "Locales", "SetupMetrics"] {
        std::fs::create_dir(dir.path().join(folder)).expect("create version dir");
    }
    assert_eq!(binary_major(&chrome).await, Some(154));
}

/// Chrome on Windows with an update waiting: the 155 folder and
/// `new_chrome.exe` are there, but `chrome.exe` is still 154.
#[cfg(unix)]
#[tokio::test]
async fn a_waiting_update_does_not_count_until_it_replaces_the_program() {
    let dir = tempfile::tempdir().expect("tempdir");
    let chrome = stand_in(dir.path(), "chrome", "exit 0");
    for folder in ["154.0.8037.98", "155.0.8059.40"] {
        std::fs::create_dir(dir.path().join(folder)).expect("create version dir");
    }
    std::fs::write(dir.path().join("new_chrome"), b"").expect("write update marker");
    assert_eq!(binary_major(&chrome).await, Some(154));
    std::fs::remove_file(dir.path().join("new_chrome")).expect("remove update marker");
    assert_eq!(binary_major(&chrome).await, Some(155));
}

/// The start of Chrome's own `Info.plist`, with the build number
/// (`CFBundleVersion`) before the version so the wrong key would show.
const CHROME_PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleExecutable</key>
	<string>Google Chrome</string>
	<key>CFBundleVersion</key>
	<string>8059.40</string>
	<key>CFBundleShortVersionString</key>
	<string>155.0.8059.40</string>
</dict>
</plist>
"#;

/// `<dir>/<app>/Contents/MacOS/<name>`, a file that is no program, with
/// `plist` as the bundle's `Info.plist` when given.
fn app_bundle(dir: &Path, app: &str, name: &str, plist: Option<&str>) -> std::path::PathBuf {
    let contents = dir.join(app).join("Contents");
    std::fs::create_dir_all(contents.join("MacOS")).expect("create MacOS dir");
    let binary = contents.join("MacOS").join(name);
    std::fs::write(&binary, b"not a program").expect("write dummy binary");
    if let Some(plist) = plist {
        std::fs::write(contents.join("Info.plist"), plist).expect("write Info.plist");
    }
    binary
}

#[test]
fn a_macos_app_is_known_by_its_info_plist_without_running_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let chrome = app_bundle(
        dir.path(),
        "Google Chrome.app",
        "Google Chrome",
        Some(CHROME_PLIST),
    );
    assert_eq!(major_without_running(&chrome), Some(155));

    // Spacing between the key and its value does not matter.
    let spaced = CHROME_PLIST.replace("</key>\n\t<string>155", "</key>\n\n   <string> 155");
    let chromium = app_bundle(dir.path(), "Chromium.app", "Chromium", Some(&spaced));
    assert_eq!(major_without_running(&chromium), Some(155));
}

#[test]
fn files_that_do_not_tell_give_none() {
    let dir = tempfile::tempdir().expect("tempdir");
    // A bundle without an Info.plist, and one without the version key.
    let bare = app_bundle(dir.path(), "Bare.app", "Bare", None);
    assert_eq!(major_without_running(&bare), None);
    let keyless = CHROME_PLIST.replace("CFBundleShortVersionString", "CFBundleName");
    let unnamed = app_bundle(dir.path(), "Unnamed.app", "Unnamed", Some(&keyless));
    assert_eq!(major_without_running(&unnamed), None);
    // A plist next to a program that is not in a bundle's MacOS folder.
    let loose = dir.path().join("loose");
    std::fs::create_dir_all(&loose).expect("create loose dir");
    std::fs::write(loose.join("Info.plist"), CHROME_PLIST).expect("write loose plist");
    std::fs::write(loose.join("chromedriver"), b"x").expect("write loose binary");
    assert_eq!(major_without_running(&loose.join("chromedriver")), None);
    // Nothing there at all.
    assert_eq!(major_without_running(&dir.path().join("missing")), None);
}

#[test]
fn the_version_folder_beside_a_program_is_read_without_running_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("chrome.exe"), b"x").expect("write chrome.exe");
    std::fs::create_dir(dir.path().join("154.0.8037.98")).expect("create version dir");
    assert_eq!(
        major_without_running(&dir.path().join("chrome.exe")),
        Some(154)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn the_version_flag_is_read_with_a_time_limit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let limit = Duration::from_secs(5);
    let driver = stand_in(
        dir.path(),
        "driver",
        "echo 'ChromeDriver 155.0.8059.40 (abc)'",
    );
    assert_eq!(
        version_flag_major(&driver, limit)
            .await
            .expect("query driver version"),
        Some(155)
    );
    let silent = stand_in(dir.path(), "silent", "exit 0");
    assert_eq!(
        version_flag_major(&silent, limit)
            .await
            .expect("query silent version"),
        None
    );
    assert!(
        version_flag_major(&dir.path().join("missing"), limit)
            .await
            .is_err()
    );

    // A program that hangs is given up on, not waited for.
    let slow = stand_in(
        dir.path(),
        "slow",
        r#"if [ -e "$0.hang" ]; then exec sleep 30; fi"#,
    );
    std::fs::write(dir.path().join("slow.hang"), b"").expect("write hang marker");
    let error = tokio::time::timeout(
        Duration::from_secs(10),
        version_flag_major(&slow, Duration::from_millis(200)),
    )
    .await
    .expect("version_flag_major timed out before the 30 s hang ended")
    .expect_err("it hangs");
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
}

#[cfg(unix)]
#[tokio::test]
async fn a_program_with_no_version_or_no_file_gives_none() {
    let dir = tempfile::tempdir().expect("tempdir");
    let silent = stand_in(dir.path(), "silent", "exit 0");
    let noisy = stand_in(dir.path(), "noisy", "echo 'usage: noisy [options]'");
    assert_eq!(binary_major(&silent).await, None);
    assert_eq!(binary_major(&noisy).await, None);
    assert_eq!(binary_major(&dir.path().join("missing")).await, None);
}

#[test]
fn bundle_and_two_part_versions_support_firefox_and_safari() {
    let dir = tempfile::tempdir().expect("tempdir");
    let firefox_bin = dir.path().join("Firefox.app/Contents/MacOS/firefox");
    std::fs::create_dir_all(firefox_bin.parent().expect("firefox parent"))
        .expect("create firefox bundle");
    std::fs::write(&firefox_bin, b"").expect("write firefox bin");
    std::fs::write(
        dir.path().join("Firefox.app/Contents/Info.plist"),
        "<dict><key>CFBundleShortVersionString</key><string>148.0</string></dict>",
    )
    .expect("write firefox plist");
    assert_eq!(major_without_running(&firefox_bin), Some(148));
    assert_eq!(two_part_major("Mozilla Firefox 148.0\n"), Some(148));
    assert_eq!(
        two_part_major("Included with Safari 26.2 (21620.1.16.11.6)"),
        Some(26)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn binary_major_caches_and_invalidates_when_binary_changes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let counter = dir.path().join("invocations");
    let body = format!(
        "echo x >> '{}' && echo 'ChromeDriver 155.0.8059.40 (abc)'",
        counter.display()
    );
    let driver = stand_in(dir.path(), "cached-driver", &body);
    // `stand_in` runs the script once on macOS to warm it; reset the log.
    std::fs::write(&counter, b"").expect("reset counter");

    assert_eq!(binary_major(&driver).await, Some(155));
    assert_eq!(binary_major(&driver).await, Some(155));
    let runs = std::fs::read_to_string(&counter)
        .expect("read counter")
        .lines()
        .count();
    assert_eq!(runs, 1, "second binary_major hit the metadata cache");

    // Replacing the script changes file size/mtime and invalidates the cache.
    let updated = format!(
        "echo x >> '{}' && echo 'ChromeDriver 156.0.8078.149 (def-updated)'",
        counter.display()
    );
    let driver = stand_in(dir.path(), "cached-driver", &updated);
    std::fs::write(&counter, b"").expect("reset counter after update");
    assert_eq!(binary_major(&driver).await, Some(156));
    let runs = std::fs::read_to_string(&counter)
        .expect("read counter after update")
        .lines()
        .count();
    assert_eq!(runs, 1, "rewritten binary bypassed stale cache entry");
}

#[test]
fn vivaldi_and_opera_macos_bundles_resolve_embedded_chromium_major() {
    let dir = tempfile::tempdir().expect("tempdir");

    // Vivaldi.app: outer Info.plist has marketing version 7.3.3635.9, while
    // the embedded Chromium version lives in Vivaldi Framework.framework.
    let vivaldi = app_bundle(
        dir.path(),
        "Vivaldi.app",
        "Vivaldi",
        Some("<dict><key>CFBundleShortVersionString</key><string>7.3.3635.9</string></dict>"),
    );
    let vivaldi_fw_versions = dir.path().join(
        "Vivaldi.app/Contents/Frameworks/Vivaldi Framework.framework/Versions/134.0.6998.178/Resources",
    );
    std::fs::create_dir_all(&vivaldi_fw_versions).expect("create vivaldi framework dir");
    std::fs::write(
        vivaldi_fw_versions.join("Info.plist"),
        "<dict><key>CFBundleShortVersionString</key><string>134.0.6998.178</string></dict>",
    )
    .expect("write vivaldi framework plist");
    assert_eq!(
        major_without_running_for(&vivaldi, Browser::Vivaldi),
        Some(134),
        "Vivaldi bundle must resolve Chromium 134, not marketing 7"
    );
    assert_eq!(
        major_without_running(&vivaldi),
        Some(134),
        "generic bundle lookup on Vivaldi.app must not return marketing 7"
    );

    // Vivaldi bundle without embedded Chromium metadata must return None (not 7).
    let vivaldi_bare = app_bundle(
        dir.path(),
        "VivaldiBare.app",
        "Vivaldi",
        Some("<dict><key>CFBundleShortVersionString</key><string>7.3.3635.9</string></dict>"),
    );
    assert_eq!(
        major_without_running_for(&vivaldi_bare, Browser::Vivaldi),
        None
    );

    // Opera.app: outer Info.plist has marketing version 117.0.5408.53, while
    // Opera Framework.framework carries the embedded Chromium milestone 132.
    let opera = app_bundle(
        dir.path(),
        "Opera.app",
        "Opera",
        Some("<dict><key>CFBundleShortVersionString</key><string>117.0.5408.53</string></dict>"),
    );
    let opera_fw_resources = dir.path().join(
        "Opera.app/Contents/Frameworks/Opera Framework.framework/Versions/132.0.6834.160/Resources",
    );
    std::fs::create_dir_all(&opera_fw_resources).expect("create opera framework dir");
    std::fs::write(
        opera_fw_resources.join("Info.plist"),
        "<dict><key>CFBundleShortVersionString</key><string>132.0.6834.160</string></dict>",
    )
    .expect("write opera framework plist");
    assert_eq!(
        major_without_running_for(&opera, Browser::Opera),
        Some(132),
        "Opera bundle must resolve Chromium 132, not Opera marketing 117"
    );
    assert_eq!(major_without_running(&opera), Some(132));

    // Opera bundle with Contents/Versions/<chromium> layout.
    let opera_alt = app_bundle(
        dir.path(),
        "OperaAlt.app",
        "Opera",
        Some("<dict><key>CFBundleShortVersionString</key><string>118.0.5461.41</string></dict>"),
    );
    std::fs::create_dir_all(
        dir.path()
            .join("OperaAlt.app/Contents/Versions/133.0.6943.98/Opera Framework.framework"),
    )
    .expect("create opera alt versions dir");
    assert_eq!(
        major_without_running_for(&opera_alt, Browser::Opera),
        Some(133)
    );
}

#[test]
fn vivaldi_and_opera_install_dir_manifest_resolves_chromium_major_over_marketing() {
    let dir = tempfile::tempdir().expect("tempdir");

    // Windows/Linux Vivaldi: marketing folder `7.3.3635.9` sits beside vivaldi.exe,
    // while `7.3.3635.9/134.0.6998.178.manifest` holds the real Chromium milestone.
    let vivaldi_dir = dir.path().join("vivaldi");
    std::fs::create_dir_all(vivaldi_dir.join("7.3.3635.9")).expect("create vivaldi dir");
    let vivaldi_bin = vivaldi_dir.join("vivaldi.exe");
    std::fs::write(&vivaldi_bin, b"x").expect("write vivaldi.exe");
    // Without a real Chromium milestone, marketing `7` must NOT be returned.
    assert_eq!(
        major_without_running_for(&vivaldi_bin, Browser::Vivaldi),
        None
    );

    // When a Chromium version manifest file is present, resolve its Chromium major.
    std::fs::write(
        vivaldi_dir.join("7.3.3635.9/134.0.6998.178.manifest"),
        "<assembly/>",
    )
    .expect("write vivaldi manifest");
    assert_eq!(
        major_without_running_for(&vivaldi_bin, Browser::Vivaldi),
        Some(134)
    );

    // Opera Windows layout: `117.0.5408.53/` beside `opera.exe`, with a Chromium
    // manifest `132.0.6834.160.manifest` inside the Opera version directory.
    let opera_dir = dir.path().join("opera");
    std::fs::create_dir_all(opera_dir.join("117.0.5408.53")).expect("create opera dir");
    let opera_bin = opera_dir.join("opera.exe");
    std::fs::write(&opera_bin, b"x").expect("write opera.exe");
    std::fs::write(
        opera_dir.join("117.0.5408.53/132.0.6834.160.manifest"),
        "<assembly/>",
    )
    .expect("write opera manifest");
    assert_eq!(
        major_without_running_for(&opera_bin, Browser::Opera),
        Some(132)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn vivaldi_and_opera_version_flag_never_returns_marketing_milestone_7() {
    let dir = tempfile::tempdir().expect("tempdir");
    let vivaldi = stand_in(dir.path(), "vivaldi", "echo 'Vivaldi 7.3.3635.9 stable'");
    assert_eq!(
        binary_major_for(&vivaldi, Browser::Vivaldi).await,
        None,
        "marketing version 7 from `vivaldi --version` must not be treated as Chromium milestone 7"
    );

    let vivaldi_with_chromium = stand_in(
        dir.path(),
        "vivaldi-chr",
        "echo 'Vivaldi 7.3.3635.9 (Chromium 134.0.6998.178)'",
    );
    assert_eq!(
        binary_major_for(&vivaldi_with_chromium, Browser::Vivaldi).await,
        Some(134)
    );

    let opera = stand_in(dir.path(), "opera", "echo '117.0.5408.53'");
    // Plain `opera --version` reports Opera's own version (117), unless Chromium is named.
    assert_eq!(binary_major_for(&opera, Browser::Opera).await, None);

    let opera_with_chromium = stand_in(
        dir.path(),
        "opera-chr",
        "echo 'Opera 117.0.5408.53 (Chromium 132.0.6834.160)'",
    );
    assert_eq!(
        binary_major_for(&opera_with_chromium, Browser::Opera).await,
        Some(132)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn driver_major_for_parses_chromedriver_for_vivaldi_opera_and_geckodriver_for_firefox() {
    let dir = tempfile::tempdir().expect("tempdir");
    let chromedriver = stand_in(
        dir.path(),
        "chromedriver",
        "echo 'ChromeDriver 134.0.6998.178 (abc)'",
    );
    assert_eq!(
        driver_major_for(&chromedriver, Browser::Vivaldi).await,
        Some(134)
    );
    assert_eq!(
        driver_major_for(&chromedriver, Browser::Opera).await,
        Some(134)
    );
    assert_eq!(
        driver_major_for(&chromedriver, Browser::Chrome).await,
        Some(134)
    );
    assert_eq!(driver_major_for(&chromedriver, Browser::Safari).await, None);

    let geckodriver = stand_in(dir.path(), "geckodriver", "echo 'geckodriver 0.36 (def)'");
    assert_eq!(
        driver_major_for(&geckodriver, Browser::Firefox).await,
        Some(0)
    );
}
