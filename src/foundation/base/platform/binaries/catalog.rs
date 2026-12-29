//! Per-platform browser install locations, `PATH` executable names, and downloaded
//! archive executable names.

use std::path::PathBuf;

use crate::base::kind::Browser;

/// An operating system whose install locations are known.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Platform {
    /// Apple macOS (`/Applications/...` app bundle layout).
    MacOs,
    /// Microsoft Windows (`LOCALAPPDATA` / `PROGRAMFILES` layout).
    Windows,
    /// Linux (`/usr/bin`, `/opt`, or `/snap/bin` layout).
    Linux,
}

impl Platform {
    /// The system this program runs on, if it is one of the three.
    #[must_use]
    pub const fn current() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Some(Self::MacOs)
        } else if cfg!(target_os = "windows") {
            Some(Self::Windows)
        } else if cfg!(target_os = "linux") {
            Some(Self::Linux)
        } else {
            None
        }
    }
}

/// Where `browser` is installed on `platform`, most likely place first.
///
/// `env` looks an environment variable up; Windows paths are built from
/// `LOCALAPPDATA`, `PROGRAMFILES` and `PROGRAMFILES(X86)`, and macOS user
/// installs check `HOME`. The list is empty for a browser that has no install
/// location to find: Safari and Internet Explorer are started by their driver,
/// and Chrome for Testing and `chrome-headless-shell` are downloaded (see
/// [`super::downloaded_executable`]).
#[must_use]
pub fn install_locations(
    browser: Browser,
    platform: Platform,
    env: &dyn Fn(&str) -> Option<String>,
) -> Vec<PathBuf> {
    let windows = |relative: &str| -> Vec<PathBuf> {
        ["LOCALAPPDATA", "PROGRAMFILES", "PROGRAMFILES(X86)"]
            .iter()
            .filter_map(|variable| env(variable))
            .filter(|root| !root.is_empty())
            .map(|root| PathBuf::from(root).join(relative))
            .collect()
    };
    let paths = |list: &[&str]| list.iter().map(PathBuf::from).collect::<Vec<_>>();
    match (browser, platform) {
        (Browser::Chrome, Platform::MacOs) => {
            let mut list = paths(&[
                "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
                "/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary",
            ]);
            if let Some(home) = env("HOME").filter(|value| !value.trim().is_empty()) {
                list.push(
                    PathBuf::from(home)
                        .join("Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
                );
            }
            list
        }
        (Browser::Chrome, Platform::Windows) => {
            let mut list = windows(r"Google\Chrome\Application\chrome.exe");
            for fallback in [
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
            ] {
                let candidate = PathBuf::from(fallback);
                if !list.contains(&candidate) {
                    list.push(candidate);
                }
            }
            list
        }
        (Browser::Chrome, Platform::Linux) => {
            paths(&["/usr/bin/google-chrome", "/usr/bin/google-chrome-stable"])
        }
        (Browser::Brave, Platform::MacOs) => {
            paths(&["/Applications/Brave Browser.app/Contents/MacOS/Brave Browser"])
        }
        (Browser::Brave, Platform::Windows) => {
            windows(r"BraveSoftware\Brave-Browser\Application\brave.exe")
        }
        (Browser::Brave, Platform::Linux) => paths(&[
            "/usr/bin/brave-browser",
            "/usr/bin/brave",
            "/opt/brave.com/brave/brave-browser",
            "/snap/bin/brave",
            "/var/lib/flatpak/exports/bin/com.brave.Browser",
        ]),
        (Browser::Opera, Platform::MacOs) => paths(&[
            "/Applications/Opera.app/Contents/MacOS/Opera",
            "/Applications/Opera GX.app/Contents/MacOS/Opera",
        ]),
        (Browser::Opera, Platform::Windows) => windows(r"Programs\Opera\opera.exe")
            .into_iter()
            .chain(windows(r"Opera\opera.exe"))
            .collect(),
        (Browser::Opera, Platform::Linux) => paths(&[
            "/usr/bin/opera",
            "/usr/bin/opera-stable",
            "/usr/bin/opera-beta",
            "/snap/bin/opera",
            "/usr/lib/x86_64-linux-gnu/opera/opera",
        ]),
        (Browser::Vivaldi, Platform::MacOs) => {
            paths(&["/Applications/Vivaldi.app/Contents/MacOS/Vivaldi"])
        }
        (Browser::Vivaldi, Platform::Windows) => windows(r"Vivaldi\Application\vivaldi.exe"),
        (Browser::Vivaldi, Platform::Linux) => paths(&[
            "/usr/bin/vivaldi",
            "/usr/bin/vivaldi-stable",
            "/opt/vivaldi/vivaldi",
            "/snap/bin/vivaldi",
        ]),
        (Browser::Firefox, Platform::MacOs) => paths(&[
            "/Applications/Firefox.app/Contents/MacOS/firefox",
            "/Applications/Firefox Developer Edition.app/Contents/MacOS/firefox",
            "/Applications/Firefox Nightly.app/Contents/MacOS/firefox",
        ]),
        (Browser::Firefox, Platform::Windows) => windows(r"Mozilla Firefox\firefox.exe")
            .into_iter()
            .chain(windows(r"Firefox Developer Edition\firefox.exe"))
            .chain(windows(r"Firefox Nightly\firefox.exe"))
            .collect(),
        (Browser::Firefox, Platform::Linux) => paths(&[
            "/usr/bin/firefox",
            "/usr/bin/firefox-esr",
            "/opt/firefox/firefox",
            "/snap/bin/firefox",
            "/var/lib/flatpak/exports/bin/org.mozilla.firefox",
        ]),
        (Browser::Comet, Platform::MacOs) => {
            paths(&["/Applications/Comet.app/Contents/MacOS/Comet"])
        }
        (Browser::Comet, Platform::Windows) => windows(r"Perplexity\Comet\Application\comet.exe"),
        (Browser::Comet, Platform::Linux) => paths(&["/usr/bin/comet"]),
        (Browser::Edge, Platform::MacOs) => {
            paths(&["/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"])
        }
        (Browser::Edge, Platform::Windows) => windows(r"Microsoft\Edge\Application\msedge.exe"),
        (Browser::Edge, Platform::Linux) => paths(&[
            "/usr/bin/microsoft-edge",
            "/usr/bin/microsoft-edge-stable",
            "/opt/microsoft/msedge/msedge",
            "/var/lib/flatpak/exports/bin/com.microsoft.Edge",
        ]),
        (Browser::Chromium, Platform::MacOs) => {
            paths(&["/Applications/Chromium.app/Contents/MacOS/Chromium"])
        }
        (Browser::Chromium, Platform::Windows) => windows(r"Chromium\Application\chrome.exe"),
        (Browser::Chromium, Platform::Linux) => paths(&[
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
            "/snap/bin/chromium",
            "/var/lib/flatpak/exports/bin/org.chromium.Chromium",
        ]),
        _ => Vec::new(),
    }
}

/// The names `browser` goes by on the `PATH`.
#[must_use]
pub fn path_names(browser: Browser) -> &'static [&'static str] {
    match browser {
        Browser::Chrome => &["google-chrome-stable", "google-chrome"],
        Browser::Brave => &["brave-browser", "brave"],
        Browser::Opera => &["opera", "opera-stable", "opera-beta"],
        Browser::Vivaldi => &["vivaldi", "vivaldi-stable"],
        Browser::Firefox => &["firefox", "firefox-esr"],
        Browser::Comet => &["comet"],
        Browser::Edge => &["microsoft-edge", "microsoft-edge-stable", "msedge"],
        Browser::Chromium => &["chromium", "chromium-browser"],
        Browser::ChromeHeadlessShell => &["chrome-headless-shell"],
        _ => &[],
    }
}

/// The file names the executable of a downloaded Chrome build can have.
pub(super) fn downloaded_names(browser: Browser) -> &'static [&'static str] {
    match browser {
        Browser::ChromeForTesting => &[
            "Google Chrome for Testing",
            "chrome",
            "chrome.exe",
            "Chromium",
        ],
        Browser::Chromium => &["Chromium", "chrome", "chrome.exe"],
        Browser::ChromeHeadlessShell => &["chrome-headless-shell", "chrome-headless-shell.exe"],
        _ => &[],
    }
}
