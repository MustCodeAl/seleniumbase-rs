//! Unit tests for `sbrs prompt` formatting, caching, and probing.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::base::kind::Browser;
use crate::resources::assets::DriverLookup;

use super::*;

fn segment(driver: DriverStatus) -> Segment {
    Segment {
        browser: "chrome".to_owned(),
        major: 155,
        driver,
    }
}

fn render(template: &str, driver: DriverStatus, marks: Marks) -> String {
    let format: PromptFormat = template.parse().expect("a valid format");
    format.render(&segment(driver), marks)
}

#[test]
fn the_default_line_names_the_browser_its_major_and_the_driver() {
    let format = PromptFormat::default();
    assert_eq!(
        format.render(&segment(DriverStatus::Ready), Marks::Unicode),
        "chrome 155 ✓driver"
    );
    assert_eq!(
        format.render(&segment(DriverStatus::Missing), Marks::Unicode),
        "chrome 155 ✗driver"
    );
    assert_eq!(
        format.render(&segment(DriverStatus::Ready), Marks::Ascii),
        "chrome 155 +driver"
    );
    assert_eq!(
        format.render(&segment(DriverStatus::Missing), Marks::Ascii),
        "chrome 155 -driver"
    );
}

#[test]
fn every_placeholder_is_filled_for_every_driver_state() {
    let all = "{browser}|{major}|{driver}|{mark}|{driver_major}";
    let cases = [
        (
            DriverStatus::Ready,
            "chrome|155|✓driver|✓|155",
            "chrome|155|+driver|+|155",
        ),
        (
            DriverStatus::Mismatch { driver: 151 },
            "chrome|155|✗driver|✗|151",
            "chrome|155|-driver|-|151",
        ),
        (
            DriverStatus::Unknown,
            "chrome|155|?driver|?|",
            "chrome|155|?driver|?|",
        ),
        (
            DriverStatus::Missing,
            "chrome|155|✗driver|✗|",
            "chrome|155|-driver|-|",
        ),
    ];
    for (driver, unicode, ascii) in cases {
        assert_eq!(render(all, driver, Marks::Unicode), unicode, "{driver:?}");
        assert_eq!(render(all, driver, Marks::Ascii), ascii, "{driver:?}");
    }
}

#[test]
fn text_and_doubled_braces_are_kept_as_written() {
    assert_eq!(
        render(
            "[{browser}:{major}] {{x}} ",
            DriverStatus::Ready,
            Marks::Ascii
        ),
        "[chrome:155] {x} "
    );
    assert_eq!(render("", DriverStatus::Ready, Marks::Ascii), "");
    assert_eq!(
        render("{{{major}}}", DriverStatus::Ready, Marks::Ascii),
        "{155}"
    );
}

#[test]
fn a_wrong_format_is_refused_with_a_reason() {
    assert_eq!(
        "{browser} {version}".parse::<PromptFormat>(),
        Err(FormatError::UnknownPlaceholder("version".to_owned()))
    );
    assert_eq!("{major".parse::<PromptFormat>(), Err(FormatError::Unclosed));
    assert_eq!(
        "major}".parse::<PromptFormat>(),
        Err(FormatError::StrayClose)
    );
    let message = FormatError::UnknownPlaceholder("version".to_owned()).to_string();
    assert!(message.contains("{version}"), "{message}");
    for name in PLACEHOLDERS {
        assert!(
            message.contains(&format!("{{{name}}}")),
            "{name}: {message}"
        );
    }
}

fn stamp(len: u64) -> FileStamp {
    FileStamp::from_parts(len, 1_700_000_000, 5)
}

fn at(secs: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
}

#[test]
fn a_version_is_remembered_for_the_ttl_and_only_for_the_same_file() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let mut cache = VersionCache::open(dir.path().join("cache.json"));
    let driver = Path::new("/opt/drivers/chromedriver");
    let t0 = 1_800_000_000;
    assert_eq!(cache.get(driver, stamp(10), at(t0)), None);

    cache.put(driver, stamp(10), Some(155), at(t0));
    assert_eq!(cache.get(driver, stamp(10), at(t0)), Some(Some(155)));
    let last = t0 + CACHE_TTL.as_secs() - 1;
    assert_eq!(cache.get(driver, stamp(10), at(last)), Some(Some(155)));
    // Expired, replaced by another download, or a clock set back.
    assert_eq!(cache.get(driver, stamp(10), at(last + 1)), None);
    assert_eq!(cache.get(driver, stamp(11), at(t0)), None);
    assert_eq!(cache.get(driver, stamp(10), at(t0 - 1)), None);
    // Another program is another entry.
    assert_eq!(
        cache.get(Path::new("/opt/chromedriver"), stamp(10), at(t0)),
        None
    );

    // A program that printed no version is remembered as such.
    cache.put(driver, stamp(10), None, at(t0));
    assert_eq!(cache.get(driver, stamp(10), at(t0)), Some(None));
}

#[test]
fn the_cache_survives_in_its_file_without_the_expired_entries() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let path = dir.path().join("deeper").join("cache.json");
    let t0 = 1_800_000_000;
    let mut cache = VersionCache::open(path.clone());
    cache.put(Path::new("/a/old"), stamp(1), Some(150), at(t0));
    cache.put(
        Path::new("/a/new"),
        stamp(2),
        Some(155),
        at(t0 + CACHE_TTL.as_secs()),
    );
    cache
        .save(at(t0 + CACHE_TTL.as_secs()))
        .expect("save state or data");

    let reopened = VersionCache::open(path.clone());
    let now = at(t0 + CACHE_TTL.as_secs());
    assert_eq!(
        reopened.get(Path::new("/a/new"), stamp(2), now),
        Some(Some(155))
    );
    assert_eq!(reopened.entry_count(), 1, "the expired entry was dropped");

    // A damaged file is an empty cache, not an error.
    std::fs::write(&path, b"{ not json").expect("write test file");
    let damaged = VersionCache::open(path);
    assert_eq!(damaged.get(Path::new("/a/new"), stamp(2), now), None);
}

#[test]
fn nothing_is_written_without_news_or_when_the_cache_is_off() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let path = dir.path().join("cache.json");
    let mut untouched = VersionCache::open(path.clone());
    untouched.save(at(1)).expect("save state or data");
    assert!(!path.exists(), "a cache with nothing new writes no file");

    let mut off = VersionCache::disabled();
    off.put(Path::new("/a/driver"), stamp(1), Some(155), at(1));
    assert_eq!(off.get(Path::new("/a/driver"), stamp(1), at(1)), None);
    off.save(at(1)).expect("save state or data");
}

#[test]
fn a_files_stamp_changes_with_its_content() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let file = dir.path().join("chromedriver");
    assert_eq!(FileStamp::of(&file), None);
    std::fs::write(&file, b"one").expect("write test file");
    let first = FileStamp::of(&file).expect("a stamp");
    assert_eq!(FileStamp::of(&file), Some(first));
    std::fs::write(&file, b"three").expect("write test file");
    assert_ne!(FileStamp::of(&file), Some(first));
}

#[test]
fn the_option_beats_the_variable_and_the_variable_beats_the_search() {
    let never = || -> Option<PathBuf> { panic!("no search when a path is given") };
    assert_eq!(
        locate_browser(Some(Path::new("/opt/a")), Some(OsStr::new("/opt/b")), never),
        BrowserLocation::Given {
            path: "/opt/a".into(),
            source: "--browser-path",
        }
    );
    assert_eq!(
        locate_browser(None, Some(OsStr::new("/opt/b")), never),
        BrowserLocation::Given {
            path: "/opt/b".into(),
            source: "SB_CHROME_BIN",
        }
    );
    // An empty variable counts as unset.
    assert_eq!(
        locate_browser(None, Some(OsStr::new("")), || Some("/opt/c".into())),
        BrowserLocation::Found("/opt/c".into())
    );
    assert_eq!(
        locate_browser(None, None, || None),
        BrowserLocation::NotFound
    );
}

/// The start of a macOS app's `Info.plist`.
fn plist(version: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n<dict>\n\
         \t<key>CFBundleShortVersionString</key>\n\t<string>{version}</string>\n</dict>\n</plist>\n"
    )
}

/// A browser in a macOS app bundle whose program writes `ran` beside
/// itself if it is ever started, so a test can tell it was not.
fn bundled_browser(dir: &Path, app: &str, name: &str, version: &str) -> PathBuf {
    let contents = dir.join(app).join("Contents");
    std::fs::create_dir_all(contents.join("MacOS")).expect("create directory");
    std::fs::write(contents.join("Info.plist"), plist(version)).expect("write test file");
    let binary = contents.join("MacOS").join(name);
    std::fs::write(&binary, "#!/bin/sh\ntouch \"$0.ran\"\n").expect("write test file");
    binary
}

#[tokio::test]
async fn no_browser_gives_no_segment_and_says_why() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let mut cache = VersionCache::disabled();
    let now = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);

    let found = probe(
        &BrowserLocation::NotFound,
        &DriverLookup::NotFound,
        &mut cache,
        now,
    )
    .await;
    assert_eq!(found.segment, None);
    assert!(
        found.notes.join("\n").contains("no Chrome"),
        "{:?}",
        found.notes
    );

    let missing = dir.path().join("no-chrome");
    let given = BrowserLocation::Given {
        path: missing.clone(),
        source: "SB_CHROME_BIN",
    };
    let found = probe(&given, &DriverLookup::NotFound, &mut cache, now).await;
    assert_eq!(found.segment, None);
    let notes = found.notes.join("\n");
    assert!(
        notes.contains("SB_CHROME_BIN") && notes.contains(&missing.display().to_string()),
        "{notes}"
    );
}

#[tokio::test]
async fn a_bundled_browser_is_read_without_starting_it() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let chrome = bundled_browser(
        dir.path(),
        "Google Chrome.app",
        "Google Chrome",
        "155.0.8059.40",
    );
    let chromium = bundled_browser(dir.path(), "Chromium.app", "Chromium", "154.0.1.2");
    let mut cache = VersionCache::disabled();
    let now = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);

    let found = probe(
        &BrowserLocation::Found(chrome.clone()),
        &DriverLookup::NotFound,
        &mut cache,
        now,
    )
    .await;
    assert_eq!(found.segment, Some(segment(DriverStatus::Missing)));
    let found = probe(
        &BrowserLocation::Found(chromium.clone()),
        &DriverLookup::MissingConfigured(dir.path().join("nowhere")),
        &mut cache,
        now,
    )
    .await;
    assert_eq!(
        found.segment,
        Some(Segment {
            browser: "chromium".to_owned(),
            major: 154,
            driver: DriverStatus::Missing,
        })
    );
    assert!(
        found.notes.join("\n").contains("CHROMEDRIVER_PATH"),
        "{:?}",
        found.notes
    );
    for binary in [chrome, chromium] {
        let mut ran = binary.into_os_string();
        ran.push(".ran");
        assert!(!Path::new(&ran).exists(), "the browser was started");
    }
}

/// An executable script at `dir/name` that prints `output` for
/// `--version`, run once so macOS's first-run check is out of the way.
#[cfg(unix)]
fn driver_script(dir: &Path, name: &str, output: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\necho '{output}'\n")).expect("write test file");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .expect("set file permissions");
    let _ = std::process::Command::new(&path).arg("--version").output();
    path
}

#[cfg(unix)]
#[tokio::test]
async fn the_driver_is_ready_only_at_the_browsers_major() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let chrome = bundled_browser(
        dir.path(),
        "Google Chrome.app",
        "Google Chrome",
        "155.0.8059.40",
    );
    let browser = BrowserLocation::Found(chrome);
    let now = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let cases = [
        (
            "match",
            "ChromeDriver 155.0.8059.40 (abc)",
            DriverStatus::Ready,
        ),
        (
            "older",
            "ChromeDriver 151.0.7922.71 (abc)",
            DriverStatus::Mismatch { driver: 151 },
        ),
        ("silent", "", DriverStatus::Unknown),
    ];
    for (name, output, expected) in cases {
        let driver = driver_script(dir.path(), name, output);
        let mut cache = VersionCache::disabled();
        let found = probe(&browser, &DriverLookup::Found(driver), &mut cache, now).await;
        assert_eq!(
            found.segment,
            Some(segment(expected)),
            "{name}: {:?}",
            found.notes
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_driver_version_read_by_running_it_is_cached_and_reused() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let chrome = bundled_browser(
        dir.path(),
        "Google Chrome.app",
        "Google Chrome",
        "155.0.8059.40",
    );
    let browser = BrowserLocation::Found(chrome);
    let driver = driver_script(
        dir.path(),
        "chromedriver",
        "ChromeDriver 155.0.8059.40 (abc)",
    );
    let lookup = DriverLookup::Found(driver.clone());
    let now = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let mut cache = VersionCache::open(dir.path().join("cache.json"));

    let found = probe(&browser, &lookup, &mut cache, now).await;
    assert_eq!(found.segment, Some(segment(DriverStatus::Ready)));
    let stamp = FileStamp::of(&driver).expect("FileStamp::of should succeed");
    assert_eq!(cache.get(&driver, stamp, now), Some(Some(155)));

    // What the cache says wins while the file is unchanged: an entry that
    // says 151 shows that the driver was not run again.
    cache.put(&driver, stamp, Some(151), now);
    let found = probe(&browser, &lookup, &mut cache, now).await;
    assert_eq!(
        found.segment,
        Some(segment(DriverStatus::Mismatch { driver: 151 }))
    );
    assert!(
        found.notes.join("\n").contains("cache"),
        "{:?}",
        found.notes
    );
}

#[cfg(unix)]
#[tokio::test]
async fn probe_browser_supports_firefox_edge_and_brave() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let now = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let mut cache = VersionCache::disabled();

    let firefox = bundled_browser(dir.path(), "Firefox.app", "firefox", "148.0");
    let geckodriver = driver_script(dir.path(), "geckodriver", "geckodriver 0.37.1 (abc)");
    let ff_probe = probe_browser(
        Browser::Firefox,
        &BrowserLocation::Found(firefox),
        &DriverLookup::Found(geckodriver),
        &mut cache,
        now,
    )
    .await;
    assert_eq!(
        ff_probe.segment,
        Some(Segment {
            browser: "firefox".to_owned(),
            major: 148,
            driver: DriverStatus::Ready,
        })
    );

    let edge = bundled_browser(
        dir.path(),
        "Microsoft Edge.app",
        "Microsoft Edge",
        "159.0.3500.12",
    );
    let old_edgedriver = driver_script(dir.path(), "msedgedriver", "MSEdgeDriver 158.0.3400.10");
    let edge_probe = probe_browser(
        Browser::Edge,
        &BrowserLocation::Found(edge),
        &DriverLookup::Found(old_edgedriver),
        &mut cache,
        now,
    )
    .await;
    assert_eq!(
        edge_probe.segment,
        Some(Segment {
            browser: "edge".to_owned(),
            major: 159,
            driver: DriverStatus::Mismatch { driver: 158 },
        })
    );
    assert!(
        edge_probe
            .notes
            .join("\n")
            .contains("sbrs install edgedriver"),
        "{:?}",
        edge_probe.notes
    );

    let brave = bundled_browser(
        dir.path(),
        "Brave Browser.app",
        "Brave Browser",
        "159.1.78.10",
    );
    let chromedriver = driver_script(dir.path(), "chromedriver", "ChromeDriver 159.0.8154.59");
    let brave_probe = probe_browser(
        Browser::Brave,
        &BrowserLocation::Found(brave),
        &DriverLookup::Found(chromedriver),
        &mut cache,
        now,
    )
    .await;
    assert_eq!(
        brave_probe.segment,
        Some(Segment {
            browser: "brave".to_owned(),
            major: 159,
            driver: DriverStatus::Ready,
        })
    );
}

#[cfg(unix)]
#[tokio::test]
async fn probe_browser_skips_safari_version_flag_and_uses_embedded_chromium_for_vivaldi_opera() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().expect("temp dir");
    let now = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let mut cache = VersionCache::disabled();

    // Safari binary without an Info.plist must never be invoked with `--version`.
    let safari_marker = dir.path().join("safari-ran");
    let fake_safari = dir.path().join("Safari");
    std::fs::write(
        &fake_safari,
        format!(
            "#!/bin/sh\ntouch '{}'\necho 'Safari 18.0'\n",
            safari_marker.display()
        ),
    )
    .expect("write fake safari script");
    std::fs::set_permissions(&fake_safari, std::fs::Permissions::from_mode(0o755))
        .expect("chmod fake safari");
    let safari_probe = probe_browser(
        Browser::Safari,
        &BrowserLocation::Found(fake_safari),
        &DriverLookup::NotFound,
        &mut cache,
        now,
    )
    .await;
    assert_eq!(safari_probe.segment, None);
    assert!(
        !safari_marker.exists(),
        "Safari --version must never be executed"
    );

    // Vivaldi reports marketing version 7.x alongside embedded Chromium 134.x.
    let vivaldi = driver_script(
        dir.path(),
        "vivaldi",
        "Vivaldi 7.3.3635.9 (Chromium 134.0.6998.178)",
    );
    let chromedriver = driver_script(dir.path(), "chromedriver", "ChromeDriver 134.0.6998.178");
    let vivaldi_probe = probe_browser(
        Browser::Vivaldi,
        &BrowserLocation::Found(vivaldi),
        &DriverLookup::Found(chromedriver),
        &mut cache,
        now,
    )
    .await;
    assert_eq!(
        vivaldi_probe.segment,
        Some(Segment {
            browser: "vivaldi".to_owned(),
            major: 134,
            driver: DriverStatus::Ready,
        })
    );

    // Opera with marketing version only must not leak 117 as a Chromium milestone.
    let opera = driver_script(dir.path(), "opera", "Opera 117.0.5408.53");
    let opera_probe = probe_browser(
        Browser::Opera,
        &BrowserLocation::Found(opera),
        &DriverLookup::NotFound,
        &mut cache,
        now,
    )
    .await;
    assert_eq!(opera_probe.segment, None);
}
