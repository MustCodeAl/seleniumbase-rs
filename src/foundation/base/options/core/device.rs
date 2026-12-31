//! Chrome's mobile device emulation.

use std::fmt;
use std::path::Path;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::base::binaries;
use crate::base::driver_version::{binary_major_for_sync, binary_major_sync};
use crate::base::kind::Browser;
use crate::error::SeleniumBaseError;

/// The offline fallback user agent a phone-emulating session reports when no
/// explicit user agent is given and no installed Chromium binary version can be
/// detected: Chrome on Android in its frozen format (release 10, model `K`).
///
/// When an installed Chromium browser is detected, mobile emulation builds the
/// matching user agent dynamically via [`mobile_user_agent_for_major`] so
/// sessions automatically track the latest installed browser version instead of
/// pinning to a stale release.
pub const MOBILE_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Mobile Safari/537.36";

/// Builds the default Android Chrome mobile user agent string for Chromium
/// `major` (for example `160` produces
/// `... Chrome/160.0.0.0 Mobile Safari/537.36`).
///
/// Uses Chromium's frozen Android UA format (`Linux; Android 10; K`) so mobile
/// emulation automatically tracks whichever Chromium major version is installed
/// on the host rather than lagging behind a hardcoded release.
#[must_use]
pub fn mobile_user_agent_for_major(major: u32) -> String {
    format!(
        "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) \
         Chrome/{major}.0.0.0 Mobile Safari/537.36"
    )
}

/// Resolves the default mobile user agent for the Chromium executable at
/// `binary`, reading its installed major version when available and falling
/// back to [`MOBILE_USER_AGENT`] when no binary or version can be determined.
#[must_use]
pub fn mobile_user_agent_for_binary(binary: Option<&Path>) -> String {
    binary
        .and_then(binary_major_sync)
        .map_or_else(|| MOBILE_USER_AGENT.to_owned(), mobile_user_agent_for_major)
}

/// Resolves the default mobile user agent for the detected system Chromium
/// installation, falling back to [`MOBILE_USER_AGENT`] when no browser binary
/// or major version is found.
#[must_use]
pub fn default_mobile_user_agent() -> String {
    let detected = binaries::find_system_chrome();
    mobile_user_agent_for_binary(detected.as_deref())
}

/// Resolves the default mobile user agent for `browser` (honoring
/// `explicit_binary` when provided, else locating `browser`), falling back to
/// [`MOBILE_USER_AGENT`] when no binary or Chromium version can be determined.
pub(crate) fn mobile_user_agent_for_browser(
    browser: Browser,
    explicit_binary: Option<&Path>,
) -> String {
    if let Some(binary) = explicit_binary {
        return mobile_user_agent_for_binary_of(browser, Some(binary));
    }
    let detected = match browser {
        Browser::Chrome => binaries::find_system_chrome(),
        other if other.is_chromium_based() => binaries::locate(other),
        _ => None,
    };
    mobile_user_agent_for_binary_of(browser, detected.as_deref())
}

fn mobile_user_agent_for_binary_of(browser: Browser, binary: Option<&Path>) -> String {
    binary
        .and_then(|path| binary_major_for_sync(path, browser))
        .map_or_else(|| MOBILE_USER_AGENT.to_owned(), mobile_user_agent_for_major)
}

/// The screen of the phone that Chrome emulates.
///
/// Python SeleniumBase takes it as `--metrics="CSS_Width,CSS_Height,Pixel_Ratio"`
/// (also `--device-metrics`), and as `d_width`, `d_height` and `d_p_r` in its
/// Python API. Giving it to a [`BrowserConfig`](crate::BrowserConfig) turns on
/// Chrome's mobile emulation: the page sees this viewport, a touch screen, and
/// this device pixel ratio.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::browser::options::DeviceMetrics;
///
/// let metrics: DeviceMetrics = "412,732,3".parse()?;
/// assert_eq!((metrics.width, metrics.height), (412, 732));
/// assert_eq!(metrics.pixel_ratio, 3.0);
/// assert_eq!(metrics.to_string(), "412,732,3");
/// # Ok::<(), seleniumbase_rs::SeleniumBaseError>(())
/// ```
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct DeviceMetrics {
    /// Viewport width in CSS pixels (`d_width`).
    pub width: u32,
    /// Viewport height in CSS pixels (`d_height`).
    pub height: u32,
    /// Device pixels per CSS pixel (`d_p_r`).
    pub pixel_ratio: f64,
}

impl DeviceMetrics {
    /// A screen `width` by `height` CSS pixels at `pixel_ratio` device pixels
    /// per CSS pixel.
    #[must_use]
    pub const fn new(width: u32, height: u32, pixel_ratio: f64) -> Self {
        Self {
            width,
            height,
            pixel_ratio,
        }
    }

    /// The `mobileEmulation` experimental option of `goog:chromeOptions` for
    /// this screen, with `user_agent` as the browser's user agent when one is
    /// given.
    #[must_use]
    pub fn mobile_emulation(&self, user_agent: Option<&str>) -> Value {
        let mut emulation = json!({
            "deviceMetrics": {
                "width": self.width,
                "height": self.height,
                "pixelRatio": self.pixel_ratio,
            }
        });
        if let Some(user_agent) = user_agent {
            emulation["userAgent"] = json!(user_agent);
        }
        emulation
    }

    /// The DevTools commands that emulate this phone in one tab, for a session
    /// that cannot be given the `mobileEmulation` capability (the undetected
    /// mode, where the capability would show).
    ///
    /// They are `Emulation.setDeviceMetricsOverride` with `mobile: true`,
    /// `Emulation.setTouchEmulationEnabled` with five touch points and, when a
    /// `user_agent` is given, `Emulation.setUserAgentOverride` with client-hint
    /// metadata that says the same: an Android phone. The overrides belong to
    /// a tab, so they are sent again for each window a session switches to.
    #[must_use]
    pub fn emulation_commands(&self, user_agent: Option<&str>) -> Vec<(&'static str, Value)> {
        let mut commands = vec![
            (
                "Emulation.setDeviceMetricsOverride",
                json!({
                    "width": self.width,
                    "height": self.height,
                    "deviceScaleFactor": self.pixel_ratio,
                    "mobile": true,
                }),
            ),
            (
                "Emulation.setTouchEmulationEnabled",
                json!({ "enabled": true, "maxTouchPoints": 5 }),
            ),
        ];
        if let Some(user_agent) = user_agent {
            commands.push((
                "Emulation.setUserAgentOverride",
                json!({
                    "userAgent": user_agent,
                    "userAgentMetadata": {
                        "platform": "Android",
                        "platformVersion": "10",
                        "architecture": "",
                        "model": "K",
                        "mobile": true,
                    },
                }),
            ));
        }
        commands
    }
}

/// Whether mobile phone emulation was explicitly requested for a session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MobileEmulation {
    Disabled,
    Enabled,
}

/// The phone a session emulates, and the user agent it reports, from the
/// settings that ask for one.
///
/// `metrics` name the screen; [`MobileEmulation::Enabled`] alone gets [`DeviceMetrics::default`].
/// The agent is `user_agent` when the caller chose one, else dynamically
/// resolved for `browser` / `explicit_binary` (falling back to
/// [`MOBILE_USER_AGENT`]) when `mobile` is enabled, else none (the metrics were
/// given alone, and the browser keeps its own agent). `None` when neither
/// asks for a phone.
pub(crate) fn emulated_phone_for(
    mobile: MobileEmulation,
    metrics: Option<DeviceMetrics>,
    user_agent: Option<&str>,
    browser: Browser,
    explicit_binary: Option<&Path>,
) -> Option<(DeviceMetrics, Option<String>)> {
    let enabled = mobile == MobileEmulation::Enabled;
    let screen = metrics.or_else(|| enabled.then(DeviceMetrics::default))?;
    let resolved_agent = user_agent
        .map(str::to_owned)
        .or_else(|| enabled.then(|| mobile_user_agent_for_browser(browser, explicit_binary)));
    Some((screen, resolved_agent))
}

impl Default for DeviceMetrics {
    /// 390 by 715 at a ratio of 3 (Python's `constants.Mobile`), on both engines, used when
    /// it is asked for a mobile device and given no metrics.
    fn default() -> Self {
        Self::new(390, 715, 3.0)
    }
}

impl fmt::Display for DeviceMetrics {
    /// Formats as `WIDTH,HEIGHT,RATIO`, the form `--metrics` takes.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{},{}", self.width, self.height, self.pixel_ratio)
    }
}

impl FromStr for DeviceMetrics {
    type Err = SeleniumBaseError;

    /// Reads `WIDTH,HEIGHT,RATIO`; the ratio may be fractional (`2.625`).
    /// Every part must be above zero.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || SeleniumBaseError::parse(text, "WIDTH,HEIGHT,PIXEL_RATIO, all above zero");
        let parts: Vec<&str> = text.split(',').map(str::trim).collect();
        let [width, height, ratio] = parts.as_slice() else {
            return Err(invalid());
        };
        let width: u32 = width
            .parse()
            .map_err(|error| invalid().with_source(error))?;
        let height: u32 = height
            .parse()
            .map_err(|error| invalid().with_source(error))?;
        let pixel_ratio: f64 = ratio
            .parse()
            .map_err(|error| invalid().with_source(error))?;
        if width == 0 || height == 0 || !pixel_ratio.is_finite() || pixel_ratio <= 0.0 {
            return Err(invalid());
        }
        Ok(Self::new(width, height, pixel_ratio))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_metrics_python_documents_are_read() {
        assert_eq!(
            "412,732,3".parse::<DeviceMetrics>().expect("parse value"),
            DeviceMetrics::new(412, 732, 3.0)
        );
        assert_eq!(
            " 360 , 640 , 2.625 "
                .parse::<DeviceMetrics>()
                .expect("parse value"),
            DeviceMetrics::new(360, 640, 2.625)
        );
    }

    #[test]
    fn metrics_that_are_not_three_positive_numbers_are_refused() {
        for text in [
            "",
            "412",
            "412,732",
            "412,732,3,1",
            "a,b,c",
            "0,732,3",
            "412,0,3",
            "412,732,0",
            "412,732,-1",
            "412,732,nan",
            "412,732,inf",
            "-5,732,3",
        ] {
            assert!(
                text.parse::<DeviceMetrics>().is_err(),
                "{text:?} was accepted"
            );
        }
    }

    #[test]
    fn the_default_is_the_screen_python_emulates() {
        assert_eq!(DeviceMetrics::default(), DeviceMetrics::new(390, 715, 3.0));
    }

    #[test]
    fn display_round_trips() {
        for metrics in [DeviceMetrics::default(), DeviceMetrics::new(360, 640, 2.5)] {
            assert_eq!(
                metrics
                    .to_string()
                    .parse::<DeviceMetrics>()
                    .expect("parse value"),
                metrics
            );
        }
    }

    #[test]
    fn the_emulation_option_has_the_shape_chromedriver_expects() {
        let metrics = DeviceMetrics::new(412, 732, 3.0);
        assert_eq!(
            metrics.mobile_emulation(None),
            json!({ "deviceMetrics": { "width": 412, "height": 732, "pixelRatio": 3.0 } })
        );
        assert_eq!(
            metrics.mobile_emulation(Some("Agent/1")),
            json!({
                "deviceMetrics": { "width": 412, "height": 732, "pixelRatio": 3.0 },
                "userAgent": "Agent/1"
            })
        );
    }

    #[test]
    fn the_emulation_commands_make_a_touch_phone_with_the_given_agent() {
        let metrics = DeviceMetrics::new(360, 640, 2.0);
        let commands = metrics.emulation_commands(None);
        assert_eq!(
            commands,
            vec![
                (
                    "Emulation.setDeviceMetricsOverride",
                    json!({
                        "width": 360, "height": 640, "deviceScaleFactor": 2.0, "mobile": true
                    })
                ),
                (
                    "Emulation.setTouchEmulationEnabled",
                    json!({ "enabled": true, "maxTouchPoints": 5 })
                ),
            ]
        );

        let with_agent = metrics.emulation_commands(Some("Agent/1"));
        assert_eq!(with_agent.len(), 3);
        assert_eq!(with_agent[2].0, "Emulation.setUserAgentOverride");
        assert_eq!(with_agent[2].1["userAgent"], "Agent/1");
        assert_eq!(with_agent[2].1["userAgentMetadata"]["mobile"], true);
        assert_eq!(with_agent[2].1["userAgentMetadata"]["platform"], "Android");
    }

    #[test]
    fn the_mobile_user_agent_is_an_android_phone() {
        assert!(MOBILE_USER_AGENT.contains("Android"));
        assert!(MOBILE_USER_AGENT.contains("Chrome/159.0.0.0"));
        assert!(MOBILE_USER_AGENT.contains("Mobile Safari"));
    }

    #[test]
    fn mobile_user_agent_for_major_adapts_dynamically_to_any_browser_major() {
        assert_eq!(
            mobile_user_agent_for_major(160),
            "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/160.0.0.0 Mobile Safari/537.36"
        );
        assert_eq!(
            mobile_user_agent_for_major(165),
            "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/165.0.0.0 Mobile Safari/537.36"
        );
        assert_eq!(mobile_user_agent_for_major(159), MOBILE_USER_AGENT);
    }

    #[test]
    fn mobile_user_agent_resolves_from_bundle_version_dir_and_falls_back_offline() {
        let dir = tempfile::tempdir().expect("create temp directory");

        // macOS app bundle Info.plist (major 160 and major 165).
        for major in [160_u32, 165] {
            let contents = dir.path().join(format!("Chrome{major}.app/Contents"));
            std::fs::create_dir_all(contents.join("MacOS")).expect("create directory");
            std::fs::write(
                contents.join("Info.plist"),
                format!(
                    "<dict><key>CFBundleShortVersionString</key><string>{major}.0.9000.12</string></dict>"
                ),
            )
            .expect("write test file");
            let bin = contents.join("MacOS/Google Chrome");
            std::fs::write(&bin, b"").expect("write test file");
            assert_eq!(
                mobile_user_agent_for_binary(Some(&bin)),
                mobile_user_agent_for_major(major)
            );
        }

        // Windows-style version directory beside executable (major 162).
        let win_dir = dir.path().join("win-chrome");
        std::fs::create_dir_all(win_dir.join("162.0.8400.7")).expect("create directory");
        let win_bin = win_dir.join("chrome.exe");
        std::fs::write(&win_bin, b"").expect("write test file");
        assert_eq!(
            mobile_user_agent_for_binary(Some(&win_bin)),
            mobile_user_agent_for_major(162)
        );

        // Missing or unreadable binary falls back to MOBILE_USER_AGENT.
        assert_eq!(mobile_user_agent_for_binary(None), MOBILE_USER_AGENT);
        assert_eq!(
            mobile_user_agent_for_binary(Some(&dir.path().join("missing-chrome"))),
            MOBILE_USER_AGENT
        );

        // Explicit user agent always overrides dynamic resolution.
        let explicit = emulated_phone_for(
            MobileEmulation::Enabled,
            None,
            Some("ExplicitAgent/1.0"),
            Browser::Chrome,
            Some(&win_bin),
        );
        assert_eq!(
            explicit,
            Some((
                DeviceMetrics::default(),
                Some("ExplicitAgent/1.0".to_owned())
            ))
        );
    }

    #[test]
    fn mobile_user_agent_for_vivaldi_and_opera_uses_embedded_chromium_major_never_marketing() {
        let dir = tempfile::tempdir().expect("create temp directory");

        // Vivaldi bundle with marketing 7.3.3635.9 and framework Chromium 134.0.6998.178.
        let vivaldi_contents = dir.path().join("Vivaldi.app/Contents");
        std::fs::create_dir_all(vivaldi_contents.join("MacOS")).expect("create directory");
        std::fs::write(
            vivaldi_contents.join("Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>7.3.3635.9</string></dict>",
        )
        .expect("write test file");
        let vivaldi_bin = vivaldi_contents.join("MacOS/Vivaldi");
        std::fs::write(&vivaldi_bin, b"").expect("write test file");

        // Without framework Chromium metadata, must fall back to MOBILE_USER_AGENT (never Chrome/7.0.0.0).
        let fallback_ua = mobile_user_agent_for_browser(Browser::Vivaldi, Some(&vivaldi_bin));
        assert_eq!(fallback_ua, MOBILE_USER_AGENT);
        assert!(!fallback_ua.contains("Chrome/7.0.0.0"), "{fallback_ua}");

        // With framework Chromium metadata, must use Chromium 134.
        let fw_resources = vivaldi_contents
            .join("Frameworks/Vivaldi Framework.framework/Versions/134.0.6998.178/Resources");
        std::fs::create_dir_all(&fw_resources).expect("create directory");
        std::fs::write(
            fw_resources.join("Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>134.0.6998.178</string></dict>",
        )
        .expect("write test file");
        assert_eq!(
            mobile_user_agent_for_browser(Browser::Vivaldi, Some(&vivaldi_bin)),
            mobile_user_agent_for_major(134)
        );

        // Opera bundle with marketing 117.0.5408.53 and framework Chromium 132.0.6834.160.
        let opera_contents = dir.path().join("Opera.app/Contents");
        std::fs::create_dir_all(opera_contents.join("MacOS")).expect("create directory");
        std::fs::write(
            opera_contents.join("Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>117.0.5408.53</string></dict>",
        )
        .expect("write test file");
        let opera_bin = opera_contents.join("MacOS/Opera");
        std::fs::write(&opera_bin, b"").expect("write test file");

        // Without embedded Chromium info, Opera must NOT emit Chrome/117.0.0.0 (marketing).
        assert_eq!(
            mobile_user_agent_for_browser(Browser::Opera, Some(&opera_bin)),
            MOBILE_USER_AGENT
        );

        let opera_fw = opera_contents
            .join("Frameworks/Opera Framework.framework/Versions/132.0.6834.160/Resources");
        std::fs::create_dir_all(&opera_fw).expect("create directory");
        std::fs::write(
            opera_fw.join("Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>132.0.6834.160</string></dict>",
        )
        .expect("write test file");
        assert_eq!(
            mobile_user_agent_for_browser(Browser::Opera, Some(&opera_bin)),
            mobile_user_agent_for_major(132)
        );
    }
}
