//! Unit tests for browser binary discovery.

use super::*;

fn no_env(_: &str) -> Option<String> {
    None
}

fn windows_env(name: &str) -> Option<String> {
    match name {
        "LOCALAPPDATA" => Some(r"C:\Users\me\AppData\Local".to_owned()),
        "PROGRAMFILES" => Some(r"C:\Program Files".to_owned()),
        _ => None,
    }
}

#[test]
fn the_install_locations_are_the_vendors_defaults() {
    let first = |browser, platform| {
        install_locations(browser, platform, &no_env)
            .first()
            .cloned()
    };
    assert_eq!(
        first(Browser::Brave, Platform::MacOs),
        Some("/Applications/Brave Browser.app/Contents/MacOS/Brave Browser".into())
    );
    assert_eq!(
        first(Browser::Opera, Platform::MacOs),
        Some("/Applications/Opera.app/Contents/MacOS/Opera".into())
    );
    assert_eq!(
        first(Browser::Comet, Platform::MacOs),
        Some("/Applications/Comet.app/Contents/MacOS/Comet".into())
    );
    assert_eq!(
        first(Browser::Brave, Platform::Linux),
        Some("/usr/bin/brave-browser".into())
    );
    assert_eq!(
        first(Browser::Opera, Platform::Linux),
        Some("/usr/bin/opera".into())
    );
    // Edge is found so its version picks the msedgedriver to run.
    assert_eq!(
        first(Browser::Edge, Platform::MacOs),
        Some("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge".into())
    );
    assert_eq!(
        first(Browser::Edge, Platform::Linux),
        Some("/usr/bin/microsoft-edge".into())
    );
    assert_eq!(
        install_locations(Browser::Edge, Platform::Windows, &windows_env)[0],
        PathBuf::from(r"C:\Users\me\AppData\Local").join(r"Microsoft\Edge\Application\msedge.exe")
    );
    assert_eq!(
        first(Browser::Vivaldi, Platform::MacOs),
        Some("/Applications/Vivaldi.app/Contents/MacOS/Vivaldi".into())
    );
    assert_eq!(
        first(Browser::Vivaldi, Platform::Linux),
        Some("/usr/bin/vivaldi".into())
    );
    assert_eq!(
        install_locations(Browser::Vivaldi, Platform::Windows, &windows_env)[0],
        PathBuf::from(r"C:\Users\me\AppData\Local").join(r"Vivaldi\Application\vivaldi.exe")
    );
    assert_eq!(
        first(Browser::Firefox, Platform::MacOs),
        Some("/Applications/Firefox.app/Contents/MacOS/firefox".into())
    );
    assert_eq!(
        first(Browser::Firefox, Platform::Linux),
        Some("/usr/bin/firefox".into())
    );
    assert_eq!(
        install_locations(Browser::Firefox, Platform::Windows, &windows_env)[0],
        PathBuf::from(r"C:\Users\me\AppData\Local").join(r"Mozilla Firefox\firefox.exe")
    );
    assert_eq!(path_names(Browser::Vivaldi), ["vivaldi", "vivaldi-stable"]);
    assert_eq!(path_names(Browser::Firefox), ["firefox", "firefox-esr"]);
}

#[test]
fn windows_locations_are_built_from_the_environment() {
    let brave = install_locations(Browser::Brave, Platform::Windows, &windows_env);
    assert_eq!(
        brave,
        [
            PathBuf::from(r"C:\Users\me\AppData\Local")
                .join(r"BraveSoftware\Brave-Browser\Application\brave.exe"),
            PathBuf::from(r"C:\Program Files")
                .join(r"BraveSoftware\Brave-Browser\Application\brave.exe"),
        ]
    );
    // With no variables set there is nowhere to look.
    assert!(install_locations(Browser::Opera, Platform::Windows, &no_env).is_empty());
}

#[test]
fn browsers_with_nothing_to_find_have_no_locations() {
    for browser in [
        Browser::Safari,
        Browser::InternetExplorer,
        Browser::ChromeForTesting,
        Browser::ChromeHeadlessShell,
    ] {
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            assert!(
                install_locations(browser, platform, &windows_env).is_empty(),
                "{browser:?} on {platform:?}"
            );
        }
    }
}

#[test]
fn chrome_locations_and_env_overrides_are_consolidated() {
    let mac_env = |var: &str| (var == "HOME").then(|| "/Users/tester".to_owned());
    let mac = install_locations(Browser::Chrome, Platform::MacOs, &mac_env);
    assert_eq!(
        mac[0],
        PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
    );
    assert!(mac.contains(&PathBuf::from(
        "/Users/tester/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
    )));
    assert_eq!(
        install_locations(Browser::Chrome, Platform::Linux, &no_env)[0],
        PathBuf::from("/usr/bin/google-chrome")
    );
    assert_eq!(
        install_locations(Browser::Chrome, Platform::Windows, &windows_env)[0],
        PathBuf::from(r"C:\Users\me\AppData\Local").join(r"Google\Chrome\Application\chrome.exe")
    );
    assert_eq!(
        path_names(Browser::Chrome),
        ["google-chrome-stable", "google-chrome"]
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let custom_chrome = dir.path().join("custom-chrome");
    let custom_chromium = dir.path().join("custom-chromium");
    fs::write(&custom_chrome, b"bin").expect("write custom chrome");
    fs::write(&custom_chromium, b"bin").expect("write custom chromium");

    assert_eq!(
        find_system_chrome_with(|var| match var {
            "CHROME_BIN" => Some(custom_chrome.to_string_lossy().into_owned()),
            "CHROMIUM_BIN" => Some(custom_chromium.to_string_lossy().into_owned()),
            _ => None,
        }),
        Some(custom_chrome.clone())
    );
    assert_eq!(
        find_system_chrome_with(|var| match var {
            "CHROME_BIN" => Some("   ".to_owned()),
            "CHROMIUM_BIN" => Some(custom_chromium.to_string_lossy().into_owned()),
            _ => None,
        }),
        Some(custom_chromium.clone())
    );
    assert_eq!(
        locate_with(
            Browser::Chrome,
            Some(Platform::Linux),
            &|var| (var == "CHROME_BIN").then(|| custom_chrome.to_string_lossy().into_owned()),
            dir.path(),
            &|p| p.is_file(),
            &|_| None,
        ),
        Some(custom_chrome)
    );
}

#[test]
fn an_installed_browser_wins_over_the_path_and_the_path_is_the_fallback() {
    let downloads = Path::new("/no/downloads");
    let installed = |path: &Path| path == Path::new("/usr/bin/brave");
    let on_path =
        |name: &str| (name == "brave-browser").then(|| PathBuf::from("/opt/x/brave-browser"));
    // The second Linux candidate exists, so the PATH is not consulted.
    assert_eq!(
        locate_with(
            Browser::Brave,
            Some(Platform::Linux),
            &no_env,
            downloads,
            &installed,
            &on_path
        ),
        Some("/usr/bin/brave".into())
    );
    // Nothing is installed in a known place: the PATH answers.
    assert_eq!(
        locate_with(
            Browser::Brave,
            Some(Platform::Linux),
            &no_env,
            downloads,
            &|_| false,
            &on_path
        ),
        Some("/opt/x/brave-browser".into())
    );
    // An unknown system still has the PATH.
    assert_eq!(
        locate_with(
            Browser::Brave,
            None,
            &no_env,
            downloads,
            &|_| false,
            &on_path
        ),
        Some("/opt/x/brave-browser".into())
    );
    assert_eq!(
        locate_with(
            Browser::Opera,
            Some(Platform::Linux),
            &no_env,
            downloads,
            &|_| false,
            &on_path
        ),
        None
    );
}

#[test]
fn a_downloaded_build_is_found_whatever_the_platform_folder_is_called() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cft = dir.path().join("cft");
    let exe = cft
        .join("chrome-mac-arm64")
        .join("Google Chrome for Testing.app/Contents/MacOS");
    fs::create_dir_all(&exe).expect("create cft dir");
    fs::write(exe.join("Google Chrome for Testing"), b"x").expect("write cft exe");
    fs::create_dir_all(
        cft.join("chrome-mac-arm64/Google Chrome for Testing.app/Contents/Frameworks"),
    )
    .expect("create cft frameworks dir");

    let chs = dir.path().join("chs/chrome-headless-shell-linux64");
    fs::create_dir_all(&chs).expect("create chs dir");
    fs::write(chs.join("chrome-headless-shell"), b"x").expect("write chs exe");

    let find = |browser| {
        locate_with(
            browser,
            Some(Platform::Linux),
            &no_env,
            dir.path(),
            &|_| false,
            &|_| None,
        )
    };
    assert_eq!(
        find(Browser::ChromeForTesting),
        Some(exe.join("Google Chrome for Testing"))
    );
    assert_eq!(
        find(Browser::ChromeHeadlessShell),
        Some(chs.join("chrome-headless-shell"))
    );
}

#[test]
fn nothing_downloaded_finds_nothing_and_a_folder_is_not_a_program() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(
        downloaded_executable(Browser::ChromeForTesting, &dir.path().join("cft")),
        None
    );
    // A folder named like the program is not the program.
    fs::create_dir_all(dir.path().join("cft/chrome")).expect("create folder named chrome");
    assert_eq!(
        downloaded_executable(Browser::ChromeForTesting, &dir.path().join("cft")),
        None
    );
    // And other browsers are never looked for in a downloads folder.
    assert_eq!(downloaded_executable(Browser::Brave, dir.path()), None);
}

#[test]
fn the_search_stops_at_a_bounded_depth() {
    let dir = tempfile::tempdir().expect("tempdir");
    let deep = dir.path().join("a/b/c/d/e/f/g");
    fs::create_dir_all(&deep).expect("create deep dir");
    fs::write(deep.join("chrome-headless-shell"), b"x").expect("write deep exe");
    assert_eq!(
        downloaded_executable(Browser::ChromeHeadlessShell, dir.path()),
        None
    );
    let shallow = dir.path().join("a/b/c");
    fs::write(shallow.join("chrome-headless-shell"), b"x").expect("write shallow exe");
    assert_eq!(
        downloaded_executable(Browser::ChromeHeadlessShell, dir.path()),
        Some(shallow.join("chrome-headless-shell"))
    );
}

#[cfg(feature = "webdriver")]
#[test]
fn the_folder_version_is_read_as_numbers() {
    assert_eq!(
        folder_version("geckodriver-v0.37.1", "geckodriver"),
        Some(vec![0, 37, 1])
    );
    assert_eq!(
        folder_version("msedgedriver-155.0.4283.45", "msedgedriver"),
        Some(vec![155, 0, 4283, 45])
    );
    assert_eq!(folder_version("geckodriver-old", "geckodriver"), None);
    assert_eq!(folder_version("chromedriver-1.2.3.4", "geckodriver"), None);
}
