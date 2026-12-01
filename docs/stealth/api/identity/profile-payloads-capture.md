---
title: "External Profile Payloads & Live Probe Capture"
sidebarTitle: "Payloads & capture"
description: "Complete API reference for seleniumbase_rs_stealth::identity::{profile_payloads, capture, js}: ProfileParams, Parameters, ProfileFlags, switches allowlist, CapturedFingerprint, ProbeInfo, and CAPTURE_JS."
---

<Badge color="blue">Layer 1: identity</Badge> <Badge color="green">Pure Rust (zero BoringSSL)</Badge> <Badge color="green">no unsafe</Badge>

`identity::profile_payloads` parses external profile creation JSON payloads into validated `Fingerprint`s and `BrowserConfig`s with strict command-line switch allowlisting, while `identity::capture` parses live browser probe results (`identity::js::capture_js::CAPTURE_JS`) back into a v2 `Fingerprint`.

---

## External profile payloads (`identity::profile_payloads`)

### Struct model

- **`ProfileParams`**: `name`, `browser_type`, `folder_id`, `os_type`, `automation`, `is_headless`, `core_version`, `core_minor_version`, `auto_update_core`, `tags`, `times`, `notes`, `parameters: Parameters`.
- **`Parameters`**: `flags: ProfileFlags`, `fingerprint: ProfileFingerprint`, `storage: StorageOptions`, `proxy: Option<ProfileProxy>`, `custom_start_urls: Vec<String>`.
- **`ProfileFlags`**: keyword strings (`"mask"`, `"natural"`, `"auto"`, or literals) for `webrtc_policy`, `proxy`, `geolocation_popup`, `audio_noise`, `canvas_noise`, `ports`, `navigator`, `localization`, `timezone`, `webgl`, `fonts`, `media_devices`, `screen`, `geolocation`, `quic_mode`, `startup_behavior`, optional `battery`, `connection`, `storage_quota`, `speech_voices`, `bluetooth`, `client_hints`, plus `disable_csp: bool`, `grant_permissions: bool`, `native_spoofing: bool`.
- **`StorageOptions`**: `{ pub is_local: bool, pub save_service_worker: bool }`.
- **`ProfileFingerprint`** (`profile_payloads`): nested/direct payload shape containing `navigator: Option<NavigatorFingerprint>`, `localization: Option<LocalizationFingerprint>`, `max_touch_points`, `timezone`, `webgl`, `webrtc`, `media_devices`, `screen`, `avail_screen`, `geolocation`, `ports`, `fonts`, `battery`, `connection`, `storage_quota`, `speech_voices`, `bluetooth`, `client_hints`, `keyboard_layout`, `media_features`, `cmd_params: CmdParams` (`Vec<CmdParam { flag, value }>`), plus direct convenience overrides (`user_agent`, `platform`, `languages`, `hardware_concurrency`, `device_memory`, `webgl_vendor`, `webgl_renderer`, `canvas_noise`, `audio_noise`, `webrtc_policy`, `audio_sample_rate`).
- **`ProfileProxy`**: `proxy_type` (`#[serde(rename = "type")]`), `host`, `port`, `username`, `password` (redacted in `Debug`), `save_traffic`.

### Methods on `ProfileParams`

| Signature | Behavior |
|---|---|
| `pub fn to_fingerprint(&self) -> Fingerprint` | Converts payload flags, `folder_id`/`name` seed, proxy, and fingerprint fields into a v2 `Fingerprint`. |
| `pub fn to_browser_config(&self, container_url: impl Into<String>) -> BrowserConfig` | Builds a launchable WebDriver/UC `BrowserConfig` (attaches the stealth hook when `feature = "client"` is enabled). |
| `pub fn browser(&self) -> Browser` | Maps `browser_type` (`"firefox"` / `"stealthfox"` -> `Browser::Firefox`, else `Browser::Chrome`). |
| `pub fn user_agent(&self) -> Option<String>` | Extracted payload User-Agent string, if set. |
| `pub fn locale(&self) -> Option<String>` | Extracted payload locale string, if set. |
| `pub fn proxy_string(&self) -> Option<String>` | Formats proxy as `type://[user:pass@]host:port`. |
| `pub fn user_data_dir(&self) -> Option<String>` | Returns sanitized `./profile-data/<folder_id>` path when `storage.is_local` is true. |
| `pub fn start_urls(&self) -> Vec<&str>` | Up to 5 valid `http://`/`https://` start URLs from `parameters.custom_start_urls`. |
| `pub fn extra_args(&self) -> Vec<String>` | Filters `cmd_params` through `switches::switches_to_args`. |
| `pub async fn apply_runtime_overrides(&self, sb: &mut BaseCase) -> Result<(), SeleniumBaseError>` | Applies CDP overrides (`UserAgentOverride`, timezone, geolocation, blocked URLs, window size) onto a running WebDriver `BaseCase`. |

### Command-line switch allowlist (`identity::profile_payloads::switches`)

- `pub fn permitted_switch(flag: &str, value: &str) -> bool` — allows only benign visual/fingerprint/locale switches and blocks switches that launch external commands, load extensions/code, disable web security, override proxy/host resolution, or expose debugging sockets.
- `pub fn switches_to_args<'a>(switches: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<String>` — formats permitted switches into `--flag` or `--flag=value` Chromium arguments.

```rust
use seleniumbase_rs_stealth::identity::profile_payloads::ProfileParams;
use seleniumbase_rs_stealth::json;

let raw = json::json!({
    "name": "worker-1",
    "browser_type": "chromium",
    "os_type": "windows",
    "parameters": {
        "flags": { "webrtc_policy": "mask", "canvas_noise": "persistent" },
        "fingerprint": {
            "navigator": { "platform": "Win32", "hardware_concurrency": 8 },
            "screen": { "width": 1920, "height": 1080, "pixel_ratio": 1 }
        }
    }
});

let params: ProfileParams = json::from_value(raw)?;
let fp = params.to_fingerprint();
assert!(fp.validate().is_coherent());
# Ok::<(), seleniumbase_rs_stealth::json::Error>(())
```

---

## Live browser probe capture (`identity::capture` & `identity::js`)

`capture` exposes the JS probe (`identity::js::capture_js::CAPTURE_JS`) and parses its output into `CapturedFingerprint`.

| Item | Signature | Role |
|---|---|---|
| `PROBE_VERSION` | `pub const PROBE_VERSION: u64 = 1` | Required `version` field on captured probe JSON. |
| `capture_expression` | `pub fn capture_expression() -> String` | Wraps `CAPTURE_JS` in an async IIFE for CDP `Runtime.evaluate` (`awaitPromise: true`). |
| `capture_async_script` | `pub fn capture_async_script() -> String` | Wraps `CAPTURE_JS` for WebDriver `execute_async_script` callbacks. |
| `ProbeInfo` | `{ pub url: String, pub captured_at: String, pub browser_version: Option<String> }` | URL, RFC 3339 timestamp, and version extracted from probe. |
| `CapturedFingerprint` | `{ pub fingerprint: Fingerprint, pub unmapped: Map<String, Value>, pub probe: ProbeInfo }` | Mapped settings + raw unmapped probe surfaces (`webgl_info`, `canvas_hash`, `audio_hash`, `codecs`, `worker`, `frame`, etc.). |
| `CapturedFingerprint::from_probe` | `pub fn from_probe(raw: &Value, captured_at: impl Into<String>) -> Result<Self, SeleniumBaseError>` | Validates `PROBE_VERSION` and parses probe JSON into `CapturedFingerprint`. |
| `CapturedFingerprint::unanswered` | `pub fn unanswered(&self) -> Vec<(&str, &str)>` | Returns `(setting, reason)` pairs that threw or could not be read in the page. |
| `CapturedFingerprint::contradictions` | `pub fn contradictions(&self) -> Vec<Contradiction>` | Evaluates all 35 rules in `Contradiction::RULES` against the capture. |

```rust
use seleniumbase_rs_stealth::identity::capture::CapturedFingerprint;
use seleniumbase_rs_stealth::json::json;

let readings = json!({
    "version": 1,
    "url": "https://example.test/",
    "secureContext": true,
    "navigator": {
        "userAgent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36",
        "platform": "Win32",
        "language": "en-US",
        "languages": ["en-US", "en"],
        "hardwareConcurrency": 8
    },
    "screen": { "width": 1920, "height": 1080, "devicePixelRatio": 1 },
    "intl": { "timeZone": "Europe/Berlin" }
});

let captured = CapturedFingerprint::from_probe(&readings, "2026-11-27T12:00:00Z")?;
assert_eq!(captured.fingerprint.timezone().as_str(), Some("Europe/Berlin"));
# Ok::<(), seleniumbase_rs_stealth::SeleniumBaseError>(())
```
