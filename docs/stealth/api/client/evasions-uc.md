---
title: "Low-Level Evasions, UC Script & Core Re-exports"
sidebarTitle: "Evasions, UC & core"
description: "Complete API reference for seleniumbase_rs_stealth::client::{evasions, uc} and Layer-0 re-exports (patcher, dprocess, reactor, behavior, humanize, cdp)."
---

<Badge color="blue">Layer 2: client</Badge> <Badge color="green">Pure Rust (zero BoringSSL)</Badge> <Badge color="green">no unsafe</Badge>

For custom Chromium launchers, embedded webviews, and raw `CdpClient` sessions that assemble flags, CDP commands, or scripts directly, `seleniumbase_rs_stealth::client` exposes `evasions`, `uc`, and core Layer-0 utilities.

## Script, flag & CDP builders (`client::evasions`)

`client::evasions` also re-exports `permitted_switch` and `switches_to_args` from `identity::profile_payloads::switches`.

| Item | Signature | Role |
|---|---|---|
| `bootstrap_script` | `pub fn bootstrap_script(fp: &Fingerprint) -> String` | Default per-document JS IIFE from `default_registry()` for browsers lacking native `plugins`/`connection`. |
| `session_script` | `pub fn session_script(fp: &Fingerprint) -> String` | Session init script from `session_registry(fp)` (omits `plugins`/`connection` overrides for real Chrome; used by `StealthPlan`). |
| `cdc_scrub` | `pub fn cdc_scrub() -> String` | Self-contained snippet removing `^[a-z]{3}_[a-zA-Z0-9]{22}_.*` chromedriver markers from `window` and its prototype chain. |
| `window_size` | `pub fn window_size(fp: &Fingerprint) -> Option<(u32, u32)>` | Maximized browser window size accounting for taskbar and desktop frame height, or exact screen on mobile. |
| `pdf_viewer_enabled` | `pub fn pdf_viewer_enabled(fp: &Fingerprint) -> bool` | `true` except for masked mobile OS personas (`Android` / `Ios`). |
| `launch_args` | `pub fn launch_args(fp: &Fingerprint) -> Vec<String>` | Chromium switches for stealth flags, UA, `--lang`, `--window-size`, WebRTC policy, proxy, QUIC mode, and filtered `cmd_params`. |
| `safe_cdp_overrides` | `pub fn safe_cdp_overrides(fp: &Fingerprint) -> Vec<(String, serde_json::Value)>` | Sorted Emulation / Page / Network CDP calls matching `fp`, stripping `CREDENTIAL_HEADER_METHOD` so proxy credentials never leak to origins. |
| `CREDENTIAL_HEADER_METHOD` | `pub const CREDENTIAL_HEADER_METHOD: &str = "Network.setExtraHTTPHeaders"` | CDP method excluded by `safe_cdp_overrides`. |

```rust
use seleniumbase_rs_stealth::client::evasions;
use seleniumbase_rs_stealth::identity::{Fingerprint, OsType};

let fp = Fingerprint::randomized(OsType::Macos, 7);
let args = evasions::launch_args(&fp);
let overrides = evasions::safe_cdp_overrides(&fp);
let init = evasions::session_script(&fp);

assert!(!init.is_empty());
assert!(!args.is_empty() || !overrides.is_empty());
```

---

## Undetected-Chrome CDP helpers & script (`client::uc`)

`client::uc` pairs undetected-Chrome JavaScript initialization scripts with async `CdpClient` helpers:

| Item | Signature | Purpose |
|---|---|---|
| `UC_STEALTH_SCRIPT` | `pub const UC_STEALTH_SCRIPT: &str` | 11-section init script (`Function.prototype.toString` proxy, `cdc_` cleanup, prototype `navigator.webdriver = false`, locale/hardware defaults, `PluginArray`, `window.chrome`, permissions, WebGL, iframe `contentWindow`, `console.debug` leak guard). |
| `CLEAR_CDC_SCRIPT` | `pub const CLEAR_CDC_SCRIPT: &str` | Function-wrapped inline script deleting `cdc_...` properties across `window` prototypes (idempotent across repeated evaluations). |
| `apply_uc_stealth` | `pub async fn apply_uc_stealth(cdp: &CdpClient) -> Result<(), SeleniumBaseError>` | Installs `UC_STEALTH_SCRIPT` via `cdp.add_init_script(...)`. |
| `override_user_agent` | `pub async fn override_user_agent(cdp: &CdpClient, user_agent: &str, locale: Option<&str>) -> Result<(), SeleniumBaseError>` | Sends `Network.setUserAgentOverride` (and optional `acceptLanguage`). |
| `override_timezone` | `pub async fn override_timezone(cdp: &CdpClient, timezone_id: &str) -> Result<(), SeleniumBaseError>` | Sends `Emulation.setTimezoneOverride`. |
| `override_geolocation` | `pub async fn override_geolocation(cdp: &CdpClient, latitude: f64, longitude: f64, accuracy: f64) -> Result<(), SeleniumBaseError>` | Sends `Emulation.setGeolocationOverride`. |
| `clear_cdc_properties` | `pub async fn clear_cdc_properties(cdp: &CdpClient) -> Result<(), SeleniumBaseError>` | Evaluates `CLEAR_CDC_SCRIPT` via `Runtime.evaluate`, returning an `ErrorKind::CdpDriver` error on failure. |

---

## Core Layer-0 re-exports under `client`

`seleniumbase_rs_stealth::client` re-exports core's Layer-0 utilities ([Stealth API: core](/stealth/api/core/overview)) alongside `apply`, `script`, `providers`, `evasions`, and `uc`:

| Alias in `client` | Underlying module in `seleniumbase_rs` | Purpose |
|---|---|---|
| `client::patcher` | `seleniumbase_rs::undetected::patcher` | `ChromeBinaryPatcher`, `ChromedriverPatcher`, `EnginePatch`, `PatchPreset`, `PatchedBrowserBundle`, `engine_spoofing_args`, `find_system_chrome`, `find_system_chrome_with` |
| `client::dprocess` | `seleniumbase_rs::undetected::dprocess` | Detached browser process spawning and reaping (`start_detached`, `start_chromedriver`, `kill_process`) |
| `client::reactor` | `seleniumbase_rs::undetected::reactor` | Background `CdpReactor` intercepting `Fetch.requestPaused` to mutate headers |
| `client::behavior` / `humanize` | `seleniumbase_rs::sb_cdp::human::{behavior, humanize}` | Minimum-jerk Bézier mouse trajectories, `Behavior`, `Humanizer`, and Gaussian typing delays |
| `client::cdp` | `seleniumbase_rs::browser::devtools` | Low-level `CdpClient` (without enabling detectable domains) |
