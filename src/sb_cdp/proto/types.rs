//! Plain data and small enums shared across the Pure CDP API.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use crate::base::net::{Point, Rect, SelectBy};

/// The colour scheme a page's `prefers-color-scheme` media query reports.
///
/// Chrome's own setting decides it unless
/// `Emulation::color_scheme` or `Browser::set_color_scheme` overrides it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum ColorScheme {
    /// Light color scheme (`prefers-color-scheme: light`).
    Light,
    /// Dark color scheme (`prefers-color-scheme: dark`).
    Dark,
    /// No preference (`prefers-color-scheme: no-preference`, clears override).
    #[default]
    NoPreference,
}

impl ColorScheme {
    /// The CSS `prefers-color-scheme` media feature value, or `""` to clear.
    #[must_use]
    pub const fn media_value(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::NoPreference => "",
        }
    }

    /// A preload script that makes `matchMedia("(prefers-color-scheme: ...)")`
    /// report this scheme, for browsers with no emulation command (`BiDi`).
    ///
    /// Returns `None` for [`ColorScheme::NoPreference`], which leaves the
    /// browser's own setting alone.
    #[must_use]
    pub fn preload_script(self) -> Option<String> {
        let value = self.media_value();
        if value.is_empty() {
            return None;
        }
        Some(format!(
            "(() => {{ const real = window.matchMedia.bind(window); const want = '{value}'; \
             window.matchMedia = (query) => {{ const found = /prefers-color-scheme\\s*:\\s*(light|dark)/.exec(String(query)); \
             const list = real(query); if (!found) return list; \
             return new Proxy(list, {{ get(target, key) {{ if (key === 'matches') return found[1] === want; \
             const value = Reflect.get(target, key); return typeof value === 'function' ? value.bind(target) : value; }} }}); }}; }})();"
        ))
    }
}

/// The display a page is shown on (`window.screen`), in CSS pixels.
///
/// This describes the monitor, not the browser window: for a window, see
/// `Window`. For an element's rectangle in screen
/// coordinates, see `Locator::screen_rect`.
///
/// Python's `sb.cdp.get_screen_rect()`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ScreenRect {
    /// The width of the display.
    pub width: f64,
    /// The height of the display.
    pub height: f64,
    /// The width left over by taskbars and docks.
    pub avail_width: f64,
    /// The height left over by taskbars and docks.
    pub avail_height: f64,
    /// The left edge of the usable area.
    pub avail_left: f64,
    /// The top edge of the usable area.
    pub avail_top: f64,
    /// Bits per pixel of colour.
    pub color_depth: u32,
    /// Bits per pixel of the display.
    pub pixel_depth: u32,
}

/// A snapshot of a DOM element at the moment it was queried.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ElementInfo {
    /// Lower-case tag name, such as `div`.
    pub tag: String,
    /// Rendered text (`innerText`).
    pub text: String,
    /// The element's outer HTML.
    pub html: String,
    /// Every attribute, by name.
    pub attributes: BTreeMap<String, String>,
    /// Position and size in the document.
    pub rect: Rect,
    /// Whether the element is rendered and takes up space.
    pub visible: bool,
}

/// An open browser tab.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageInfo {
    /// The DevTools target id, which identifies the tab.
    pub id: String,
    /// The tab's current URL.
    pub url: String,
    /// The tab's title.
    pub title: String,
}

/// A condition an element can be waited on to reach.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::sb_cdp::State;
///
/// // `Hidden` is satisfied by an element that is missing altogether;
/// // `Absent` additionally requires that it is gone from the DOM.
/// assert_ne!(State::Hidden, State::Absent);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum State {
    /// At least one match exists in the DOM, visible or not.
    Present,
    /// At least one match exists and is rendered with a non-zero size.
    Visible,
    /// No match is visible; matches that do exist may be hidden.
    Hidden,
    /// No match exists in the DOM.
    Absent,
}

impl State {
    /// A phrase for error messages, such as "to be visible".
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Self::Present => "to be present",
            Self::Visible => "to be visible",
            Self::Hidden => "to be hidden",
            Self::Absent => "to be absent",
        }
    }
}

/// The point of an element that an offset click counts from.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::sb_cdp::OffsetFrom;
///
/// // `TopLeft` is Python's default (`center=False`).
/// assert_eq!(OffsetFrom::default(), OffsetFrom::TopLeft);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum OffsetFrom {
    /// The element's top-left corner, as Python's `center=False` does.
    #[default]
    TopLeft,
    /// The element's centre, as Python's `center=True` does.
    Center,
}

/// Where to scroll the page.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Scroll {
    /// To the top of the page.
    Top,
    /// To the bottom of the page.
    Bottom,
    /// To an absolute vertical offset in pixels.
    To(f64),
    /// By a number of pixels; negative scrolls up.
    By(f64),
    /// Down by a percentage of the viewport height.
    PageDown(f64),
    /// Up by a percentage of the viewport height.
    PageUp(f64),
}

/// A browser permission that can be granted without a prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Permission {
    /// Location.
    Geolocation,
    /// Desktop notifications.
    Notifications,
    /// Access to audio capture devices (`microphone`).
    Microphone,
    /// Access to video capture devices (`camera`).
    Camera,
    /// Reading from and writing to the clipboard.
    Clipboard,
    /// MIDI devices.
    Midi,
    /// Motion and orientation sensors.
    Sensors,
    /// One-shot background synchronization when connectivity returns (`background-sync`).
    BackgroundSync,
    /// Long-running background downloads managed by service workers (`background-fetch`).
    BackgroundFetch,
    /// Writing sanitised content to the clipboard.
    ClipboardSanitizedWrite,
    /// Capturing a screen, window or tab.
    DisplayCapture,
    /// Storage that the browser does not clear under pressure.
    DurableStorage,
    /// Detecting when the user is idle.
    IdleDetection,
    /// Listing the fonts installed on the machine.
    LocalFonts,
    /// MIDI system-exclusive messages.
    MidiSysex,
    /// Near-field communication.
    Nfc,
    /// Web Payment Handler registration for processing web payments (`payment-handler`).
    PaymentHandler,
    /// Recurring background updates scheduled by service workers (`periodic-background-sync`).
    PeriodicBackgroundSync,
    /// Storage access for embedded content.
    StorageAccess,
    /// Storage access requested by a top-level site for its embedded content.
    TopLevelStorageAccess,
    /// Keeping the screen awake.
    WakeLockScreen,
    /// Keeping the system awake.
    WakeLockSystem,
    /// Placing windows on any screen.
    WindowManagement,
}

impl Permission {
    /// Every permission Python's `grant_all_permissions` grants.
    pub const ALL: [Self; 23] = [
        Self::Geolocation,
        Self::Notifications,
        Self::Microphone,
        Self::Camera,
        Self::Clipboard,
        Self::Midi,
        Self::Sensors,
        Self::BackgroundSync,
        Self::BackgroundFetch,
        Self::ClipboardSanitizedWrite,
        Self::DisplayCapture,
        Self::DurableStorage,
        Self::IdleDetection,
        Self::LocalFonts,
        Self::MidiSysex,
        Self::Nfc,
        Self::PaymentHandler,
        Self::PeriodicBackgroundSync,
        Self::StorageAccess,
        Self::TopLevelStorageAccess,
        Self::WakeLockScreen,
        Self::WakeLockSystem,
        Self::WindowManagement,
    ];

    /// The name the DevTools Protocol uses for this permission, such as
    /// `audioCapture` for [`Microphone`](Self::Microphone).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Geolocation => "geolocation",
            Self::Notifications => "notifications",
            Self::Microphone => "audioCapture",
            Self::Camera => "videoCapture",
            Self::Clipboard => "clipboardReadWrite",
            Self::Midi => "midi",
            Self::Sensors => "sensors",
            Self::BackgroundSync => "backgroundSync",
            Self::BackgroundFetch => "backgroundFetch",
            Self::ClipboardSanitizedWrite => "clipboardSanitizedWrite",
            Self::DisplayCapture => "displayCapture",
            Self::DurableStorage => "durableStorage",
            Self::IdleDetection => "idleDetection",
            Self::LocalFonts => "localFonts",
            Self::MidiSysex => "midiSysex",
            Self::Nfc => "nfc",
            Self::PaymentHandler => "paymentHandler",
            Self::PeriodicBackgroundSync => "periodicBackgroundSync",
            Self::StorageAccess => "storageAccess",
            Self::TopLevelStorageAccess => "topLevelStorageAccess",
            Self::WakeLockScreen => "wakeLockScreen",
            Self::WakeLockSystem => "wakeLockSystem",
            Self::WindowManagement => "windowManagement",
        }
    }
}

/// The page helper library, injected into every document.
pub(crate) const HELPER_JS: &str = include_str!("helper.js");

/// How long interactions wait for an element, from SeleniumBase's `SMALL_TIMEOUT`.
pub(crate) const DEFAULT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(7);

/// Makes every `RTCPeerConnection` relay-only and drops its STUN servers.
pub(crate) const RELAY_ONLY_SHIM: &str = r"(() => {
  if (window.__sbWebRtcShield || !window.RTCPeerConnection) return;
  window.__sbWebRtcShield = true;
  const Native = window.RTCPeerConnection;
  const isRelay = (server) => [].concat(server.urls || server.url || [])
    .every((url) => /^turns?:/i.test(url));
  function Shielded(config, constraints) {
    const given = config || {};
    const shielded = Object.assign({}, given, {
      iceTransportPolicy: 'relay',
      iceServers: (given.iceServers || []).filter(isRelay),
    });
    return new Native(shielded, constraints);
  }
  Shielded.prototype = Native.prototype;
  Object.setPrototypeOf(Shielded, Native);
  if (Native.generateCertificate) Shielded.generateCertificate = Native.generateCertificate.bind(Native);
  for (const name of ['RTCPeerConnection', 'webkitRTCPeerConnection']) {
    if (name in window) {
      Object.defineProperty(window, name, { value: Shielded, writable: true, configurable: true });
    }
  }
})();";

/// Whether an error just means a navigation replaced the page mid-command.
pub(super) fn is_navigation_race(message: &str) -> bool {
    message.contains("Execution context was destroyed")
        || message.contains("Cannot find context")
        || message.contains("Inspected target navigated")
        || message.contains("Target closed")
}

/// A JavaScript modal dialog (`alert`, `confirm`, `prompt`) opened while
/// dispatching input on a tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PendingDialog {
    pub(super) kind: String,
    pub(super) default_prompt: String,
    pub(super) typed: Option<String>,
}

impl PendingDialog {
    pub(super) fn from_event(params: &serde_json::Value) -> Self {
        Self {
            kind: params["type"].as_str().unwrap_or("alert").to_owned(),
            default_prompt: params["defaultPrompt"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            typed: None,
        }
    }
}

/// `path` without the `\\?\` prefix `canonicalize` gives on Windows
/// (`\\?\C:\x` becomes `C:\x`).
pub(crate) fn plain_path(path: std::path::PathBuf) -> std::path::PathBuf {
    match path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with(r"UNC\") => std::path::PathBuf::from(rest),
        _ => path,
    }
}

/// The most characters of a console text, selector or error that are kept in a trace.
pub(super) const MAX_TEXT_CHARS: usize = 2000;

/// The most characters of a URL that are kept in a trace.
pub(super) const MAX_URL_CHARS: usize = 2048;

/// `text`, cut to `max` characters with `...` marking the cut.
pub(super) fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_owned(),
    }
}

/// `url` without a user name or password, and cut to a bounded length.
pub(super) fn plain_url(url: &str) -> String {
    let parsed = url::Url::parse(url).or_else(|error| {
        if url.contains("://") {
            Err(error)
        } else {
            url::Url::parse(&format!("https://{url}"))
        }
    });
    match parsed {
        Ok(mut parsed) => {
            let _ = parsed.set_username("");
            let _ = parsed.set_password(None);
            cut(&without_credentials(&parsed), MAX_URL_CHARS)
        }
        Err(_) => "[address not recorded]".to_owned(),
    }
}

fn without_credentials(address: &url::Url) -> String {
    if address.cannot_be_a_base() {
        redact_credentials(address.as_str())
    } else {
        address.as_str().to_owned()
    }
}

fn ends_authority(c: char) -> bool {
    c.is_whitespace() || matches!(c, '/' | '\\' | '?' | '#' | '"' | '\'' | '<' | '>' | '`')
}

fn ends_user_info(c: char) -> bool {
    ends_authority(c) || matches!(c, '(' | ')' | ',' | ';' | '=' | '{' | '}')
}

/// `text` without the user name and password of any address in it.
pub(super) fn redact_credentials(text: &str) -> String {
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    for (at, _) in text.match_indices("://") {
        let start = at + 3;
        let rest = &text[start..];
        let end = rest.find(ends_authority).unwrap_or(rest.len());
        if let Some(last) = rest[..end].rfind('@') {
            cuts.push((start, start + last + 1));
        }
    }
    for (at, _) in text.match_indices('@') {
        let before = &text[..at];
        let start = before
            .char_indices()
            .rev()
            .find(|&(_, c)| ends_user_info(c))
            .map_or(0, |(index, c)| index + c.len_utf8());
        if before[start..].contains(':') {
            cuts.push((start, at + 1));
        }
    }
    cuts.sort_unstable();
    let mut clean = String::with_capacity(text.len());
    let mut copied = 0;
    for (start, end) in cuts {
        if end > copied {
            clean.push_str(&text[copied..start.max(copied)]);
            copied = end;
        }
    }
    clean.push_str(&text[copied..]);
    clean
}

/// Normalizes a locale or comma-separated `Accept-Language` list into BCP 47
/// `(accept_language, primary_locale)`.
pub(crate) fn normalize_locale(locale: &str) -> (String, String) {
    let mut formatted = Vec::new();
    for raw in locale.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let normalized = raw.replace('_', "-");
        let parts: Vec<&str> = normalized.split('-').collect();
        let tag = match parts.as_slice() {
            [lang] => lang.to_ascii_lowercase(),
            [lang, region] => {
                let lang = lang.to_ascii_lowercase();
                if region.len() == 2 {
                    format!("{lang}-{}", region.to_ascii_uppercase())
                } else if region.len() == 3 && region.bytes().all(|b| b.is_ascii_digit()) {
                    format!("{lang}-{region}")
                } else {
                    let mut chars = region.chars();
                    let cap = chars.next().map_or_else(String::new, |first| {
                        format!(
                            "{}{}",
                            first.to_ascii_uppercase(),
                            chars.as_str().to_ascii_lowercase()
                        )
                    });
                    format!("{lang}-{cap}")
                }
            }
            _ => normalized,
        };
        formatted.push(tag);
    }
    let primary = formatted.first().cloned().unwrap_or_default();
    (formatted.join(","), primary)
}

fn extract_ua_token<'a>(user_agent: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = user_agent.split_once(prefix)?.1;
    let token = rest.split_whitespace().next()?;
    (!token.is_empty()).then_some(token)
}

fn detect_ua_platform(user_agent: &str, override_platform: Option<&str>) -> (&'static str, String) {
    if let Some(p) = override_platform {
        let label = match p {
            "MacIntel" | "macOS" => "macOS",
            "Win32" | "Win64" | "Windows" => "Windows",
            "Linux x86_64" | "Linux aarch64" | "Linux" => "Linux",
            _ => return ("", String::new()),
        };
        return (label, detect_os_version(user_agent));
    }
    if user_agent.contains("Macintosh") || user_agent.contains("Mac OS") {
        ("macOS", detect_os_version(user_agent))
    } else if user_agent.contains("Windows") {
        ("Windows", detect_os_version(user_agent))
    } else if user_agent.contains("Linux") {
        ("Linux", detect_os_version(user_agent))
    } else {
        ("", String::new())
    }
}

fn detect_os_version(user_agent: &str) -> String {
    if let Some(rest) = user_agent.split_once("Mac OS X ").map(|(_, r)| r) {
        let ver: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '_' || *c == '.')
            .map(|c| if c == '_' { '.' } else { c })
            .collect();
        if !ver.is_empty() {
            return ver;
        }
    }
    for marker in ["Windows NT ", "Windows ", "Linux "] {
        if let Some(rest) = user_agent.split_once(marker).map(|(_, r)| r) {
            let ver: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if !ver.is_empty() {
                return ver;
            }
        }
    }
    String::new()
}

/// Builds CDP `userAgentMetadata` (Client Hints) from a desktop/Chromium `User-Agent` string.
pub(crate) fn build_user_agent_metadata(
    user_agent: &str,
    platform_override: Option<&str>,
) -> Option<serde_json::Value> {
    let (brand_name, full_ver, chromium_full_ver) =
        if let Some(v) = extract_ua_token(user_agent, "Edg/") {
            ("Microsoft Edge", v, v)
        } else if let Some(v) = extract_ua_token(user_agent, "OPR/") {
            let chromium = extract_ua_token(user_agent, "Chrome/").unwrap_or(v);
            ("Opera", v, chromium)
        } else if let Some(v) = extract_ua_token(user_agent, "Chromium/") {
            ("Chromium", v, v)
        } else {
            let v = extract_ua_token(user_agent, "Chrome/")?;
            ("Google Chrome", v, v)
        };
    let major = full_ver.split('.').next().unwrap_or(full_ver);
    let chromium_major = chromium_full_ver
        .split('.')
        .next()
        .unwrap_or(chromium_full_ver);
    let (ua_platform, platform_version) = detect_ua_platform(user_agent, platform_override);
    let architecture = if user_agent.contains("Macintosh")
        || cfg!(any(target_arch = "aarch64", target_arch = "arm"))
    {
        "arm"
    } else {
        "x86"
    };
    let bitness = if user_agent.contains("WOW64")
        || user_agent.contains("Win64")
        || user_agent.contains("x86_64")
        || user_agent.to_ascii_lowercase().contains("arm64")
        || cfg!(target_pointer_width = "64")
    {
        "64"
    } else {
        "32"
    };
    let is_mobile = user_agent.contains("Mobile");
    let mut brands = vec![
        serde_json::json!({ "brand": "Not.A/Brand", "version": "24" }),
        serde_json::json!({ "brand": "Chromium", "version": chromium_major }),
    ];
    let mut full_list = vec![
        serde_json::json!({ "brand": "Not.A/Brand", "version": "24.0.0.0" }),
        serde_json::json!({ "brand": "Chromium", "version": chromium_full_ver }),
    ];
    if brand_name != "Chromium" {
        brands.push(serde_json::json!({ "brand": brand_name, "version": major }));
        full_list.push(serde_json::json!({ "brand": brand_name, "version": full_ver }));
    }
    Some(serde_json::json!({
        "brands": brands,
        "fullVersion": full_ver,
        "fullVersionList": full_list,
        "platform": ua_platform,
        "platformVersion": platform_version,
        "architecture": architecture,
        "model": "",
        "mobile": is_mobile,
        "bitness": bitness,
        "wow64": false,
        "formFactors": [if is_mobile { "Mobile" } else { "Desktop" }],
    }))
}

#[cfg(test)]
mod plain_path_tests {
    use crate::sb_cdp::types::*;
    use std::path::PathBuf;

    #[test]
    fn the_windows_verbatim_prefix_is_dropped_from_a_drive_path_only() {
        assert_eq!(
            plain_path(PathBuf::from(r"\\?\C:\Users\a\dl")),
            PathBuf::from(r"C:\Users\a\dl")
        );
        assert_eq!(
            plain_path(PathBuf::from(r"\\?\UNC\srv\share")),
            PathBuf::from(r"\\?\UNC\srv\share")
        );
        assert_eq!(
            plain_path(PathBuf::from("/private/var/x")),
            PathBuf::from("/private/var/x")
        );
    }

    #[test]
    fn build_user_agent_metadata_recognizes_opera_client_hints() {
        let ua = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/132.0.6834.160 Safari/537.36 OPR/117.0.5408.53";
        let meta = build_user_agent_metadata(ua, None).expect("opera metadata");
        let brands = meta["brands"].as_array().expect("brands array");
        assert!(
            brands
                .iter()
                .any(|b| b["brand"] == "Opera" && b["version"] == "117"),
            "expected Opera 117 brand in {brands:?}"
        );
        assert!(
            brands
                .iter()
                .any(|b| b["brand"] == "Chromium" && b["version"] == "132"),
            "expected Chromium 132 brand in {brands:?}"
        );
        assert!(
            !brands.iter().any(|b| b["brand"] == "Google Chrome"),
            "Opera UA must not emit Google Chrome brand: {brands:?}"
        );
        let full_list = meta["fullVersionList"]
            .as_array()
            .expect("fullVersionList array");
        assert!(
            full_list
                .iter()
                .any(|b| b["brand"] == "Opera" && b["version"] == "117.0.5408.53"),
            "expected Opera full version in {full_list:?}"
        );
        assert!(
            full_list
                .iter()
                .any(|b| b["brand"] == "Chromium" && b["version"] == "132.0.6834.160"),
            "expected Chromium full version in {full_list:?}"
        );
        assert_eq!(meta["fullVersion"], "117.0.5408.53");

        // Opera UA without an explicit Chrome/ token still produces Opera hints.
        let opr_only = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 OPR/117.0.0.0";
        let meta_only = build_user_agent_metadata(opr_only, None).expect("opera-only metadata");
        let brands_only = meta_only["brands"].as_array().expect("brands array");
        assert!(
            brands_only
                .iter()
                .any(|b| b["brand"] == "Opera" && b["version"] == "117")
        );
        assert!(!brands_only.iter().any(|b| b["brand"] == "Google Chrome"));
    }
}
