---
title: "Fingerprint API (v2 Identity Model)"
sidebarTitle: "Fingerprint API"
description: "Complete API reference for seleniumbase_rs_stealth::identity::fingerprint: Fingerprint, FingerprintBuilder, presets, accessors, setters, JSON/file I/O, validation, diffing, Dimension, and supporting types."
---

<Badge color="blue">Layer 1: identity</Badge> <Badge color="green">Pure Rust (zero BoringSSL)</Badge> <Badge color="green">no unsafe</Badge>

`seleniumbase_rs_stealth::identity::fingerprint` (`src/identity/fingerprint/mod.rs`, `compare.rs`, `file.rs`) defines `Fingerprint`, its immutable v2 configuration model, `FingerprintBuilder`, cross-field validation (`validate()`), comparison (`diff()`, `compare_to()`), JSON file persistence (`from_json()`, `to_json_pretty()`, `load()`, `save()`), and all top-level persona types.

<RequestExample>

```rust Build, inspect, edit, validate, and save a Fingerprint
use seleniumbase_rs_stealth::identity::fingerprint::{
    CanvasNoise, Dimension, Fingerprint, Spoof, StealthPolicy,
};
use seleniumbase_rs_stealth::identity::OsType;

let random = Fingerprint::randomized(OsType::Macos, 42);
assert!(random.validate().is_coherent());
assert!(random.is_masked(Dimension::Graphics));

let custom = random
    .to_builder()
    .timezone("Europe/Berlin")
    .geolocation(Spoof::Random)
    .canvas_noise(CanvasNoise::Low)
    .build()?;

assert_eq!(custom.timezone().as_str(), Some("Europe/Berlin"));
let diffs = random.diff(&custom);
assert!(!diffs.is_empty());
# Ok::<(), seleniumbase_rs_stealth::identity::fingerprint::FingerprintError>(())
```

</RequestExample>

## `Fingerprint`

`Fingerprint` is immutable after construction (`to_builder()` starts a new `FingerprintBuilder` from an existing instance). `Fingerprint::default()` returns an all-`Natural` profile equivalent to `Fingerprint::builder().build()`.

### Constructors & presets

| Signature | Behavior |
|---|---|
| `pub fn builder() -> FingerprintBuilder` | Starts an empty builder with every `Spoof` setting set to `Spoof::Natural`. |
| `pub fn randomized(os: OsType, seed: u64) -> Self` | Generates a deterministic, coherent persona for `os` from `seed` with `StealthPolicy::balanced()`. Claims a weighted Chromium major (`154..=157`) on Chromium or Safari `18.1..=26.0` on iOS. |
| `pub fn randomized_with_major(os: OsType, seed: u64, major: u32) -> Self` | Same as `randomized`, pinning the Chromium major version to `major` (ignored on `OsType::Ios`). |
| `pub fn windows_desktop() -> Self` | Windows 10/11 desktop Chrome preset (`1920x1080`, 8 cores, `8.0` GiB, `America/New_York`, NVIDIA WebGL, `StealthPolicy::balanced()`). |
| `pub fn edge_desktop() -> Self` | Windows desktop Microsoft Edge preset using `edge_user_agent` and `StealthPolicy::balanced()`. |
| `pub fn macos_desktop() -> Self` | macOS desktop Chrome preset (`MacIntel`, Apple Metal GPU, `en-US`, `StealthPolicy::balanced()`). |
| `pub fn linux_desktop() -> Self` | Linux desktop Chrome preset (`X11; Linux x86_64`, NVIDIA/Mesa WebGL, `America/Chicago`, `StealthPolicy::balanced()`). |
| `pub fn android_mobile() -> Self` | Android mobile Chrome preset (`412x915`, DPR `3.0`, 5 touch points, Adreno GPU, `StealthPolicy::balanced()`). |
| `pub fn ios_mobile_safari() -> Self` | iPhone Mobile Safari 26.0 preset (`390x844`, DPR `3.0`, Apple GPU, `client_hints`/`battery`/`connection`/`bluetooth` set to `Spoof::Off`). |

### Editing, serialization & file I/O

| Signature | Behavior |
|---|---|
| `pub fn to_builder(&self) -> FingerprintBuilder` | Clones this fingerprint's fields and policy into a mutable builder. |
| `pub fn from_json(text: &str) -> Result<Self, SeleniumBaseError>` | Deserializes and validates JSON (`Random` values resolved, unknown fields rejected). |
| `pub fn to_json_pretty(&self) -> Result<String, SeleniumBaseError>` | Serializes the fingerprint as pretty-printed JSON. |
| `pub fn load(path: impl AsRef<Path>) -> Result<Self, SeleniumBaseError>` | Reads a JSON file from disk and parses it via `from_json`. |
| `pub fn save(&self, path: impl AsRef<Path>) -> Result<(), SeleniumBaseError>` | Atomically writes `to_json_pretty()` to `path` (creates missing parent directories). |

### Inspection, validation & comparison

| Signature | Behavior |
|---|---|
| `pub const fn browser_type(&self) -> BrowserType` | Active browser persona (`Chromium`, `Firefox`, `MobileSafari`). |
| `pub const fn os_type(&self) -> OsType` | Active OS persona (`Windows`, `Macos`, `Linux`, `Android`, `Ios`). |
| `pub const fn core_version(&self) -> Option<u32>` | Claimed Chromium major version, if explicitly set or drawn. |
| `pub fn seed(&self) -> u64` | Deterministic noise/draw seed (`DEFAULT_SEED` if unset on an all-`Natural` fingerprint). |
| `pub const fn local_storage(&self) -> bool` | Whether profile `localStorage` is persisted across sessions. |
| `pub const fn save_service_worker(&self) -> bool` | Whether service workers are persisted across sessions. |
| `pub fn tracker_hosts(&self) -> Vec<String>` | Custom `policy.blocked_trackers` if non-empty, else `default_tracker_hosts()`. |
| `pub fn webgl_vendor(&self) -> Option<&str>` | Convenience accessor for `webgl().value().and_then(\|gl\| gl.vendor.as_deref())`. |
| `pub fn webgl_renderer(&self) -> Option<&str>` | Convenience accessor for `webgl().value().and_then(\|gl\| gl.renderer.as_deref())`. |
| `pub const fn canvas_noise(&self) -> CanvasNoise` | Active `policy().canvas_noise`. |
| `pub const fn audio_noise(&self) -> AudioNoise` | Active `policy().audio_noise`. |
| `pub const fn webrtc_policy(&self) -> Option<WebRtcPolicy>` | Active `policy().webrtc_policy`. |
| `pub const fn audio_sample_rate(&self) -> Option<u32>` | Configured Web Audio sample rate in Hz, if set. |
| `pub fn is_masked(&self, dimension: Dimension) -> bool` | Predicate checked by script providers, launch args, and CDP overrides. Returns `true` when any setting or policy toggle for `dimension` is active. |
| `pub fn validate(&self) -> CoherenceReport` | Checks cross-field consistency (OS vs `platform`, OS vs UA, mobile UA vs `max_touch_points`, locale vs `languages`, `timezone` vs `geolocation`, display `color_gamut`/`forced_colors`, keyboard layout vs locale, WebGL renderer vs OS, Client Hints consistency). |
| `pub fn claimed_settings(&self) -> Vec<&'static str>` | Lists setting names whose state is not `Spoof::Natural` in canonical field order. |
| `pub fn diff(&self, other: &Self) -> Vec<SettingDiff>` | Returns field-by-field differences between `self` and `other`. |
| `pub fn compare_to(&self, observed: &Self) -> FingerprintComparison` | Compares claimed settings against a captured/observed `Fingerprint`, splitting results into `matched`, `differences`, and `unverifiable`. |

### `Fingerprint` setting accessors (`accessors!`)

Every setting field on `Fingerprint` exposes a `#[must_use] pub const fn` reference getter:

| Group | Method | Return type |
|---|---|---|
| **Navigator** | `user_agent(&self)` | `&Spoof<String>` |
| | `platform(&self)` | `&Spoof<String>` |
| | `hardware_concurrency(&self)` | `&Spoof<u32>` |
| | `device_memory(&self)` | `&Spoof<f64>` |
| | `max_touch_points(&self)` | `&Spoof<u32>` |
| | `vendor(&self)` | `&Spoof<String>` |
| | `oscpu(&self)` | `&Spoof<String>` |
| | `product_sub(&self)` | `&Spoof<String>` |
| | `build_id(&self)` | `&Spoof<String>` |
| | `app_version(&self)` | `&Spoof<String>` |
| **Localization & Time** | `locale(&self)` | `&Spoof<String>` |
| | `languages(&self)` | `&Spoof<String>` |
| | `accept_languages(&self)` | `&Spoof<String>` |
| | `timezone(&self)` | `&Spoof<String>` |
| | `keyboard_layout(&self)` | `&Spoof<KeyboardLayout>` |
| **Screen & Media** | `screen(&self)` | `&Spoof<ScreenSize>` |
| | `avail_screen(&self)` | `&Spoof<ScreenSize>` |
| | `pixel_ratio(&self)` | `&Spoof<f64>` |
| | `color_depth(&self)` | `&Spoof<u32>` |
| | `media_features(&self)` | `&Spoof<MediaFeatures>` |
| **Hardware, Network & APIs** | `webgl(&self)` | `&Spoof<WebGl>` |
| | `media_devices(&self)` | `&Spoof<MediaDevices>` |
| | `geolocation(&self)` | `&Spoof<Geolocation>` |
| | `fonts(&self)` | `&Spoof<Vec<String>>` |
| | `proxy(&self)` | `&Spoof<ProxyConfig>` |
| | `webrtc(&self)` | `&Spoof<WebRtcAddresses>` |
| | `battery(&self)` | `&Spoof<BatteryProfile>` |
| | `connection(&self)` | `&Spoof<ConnectionProfile>` |
| | `storage_quota(&self)` | `&Spoof<u64>` |
| | `speech_voices(&self)` | `&Spoof<Vec<SpeechVoice>>` |
| | `bluetooth(&self)` | `&Spoof<bool>` |
| | `client_hints(&self)` | `&Spoof<ClientHints>` |
| **Policy & Launch** | `policy(&self)` | `&StealthPolicy` |
| | `humanize(&self)` | `&HumanizeConfig` |
| | `custom_start_urls(&self)` | `&Vec<String>` |
| | `cmd_params(&self)` | `&HashMap<String, String>` |

---

## `FingerprintBuilder`

Start from `Fingerprint::builder()` or `fp.to_builder()`, chain setters, and call `.build()`.

### Persona, policy & convenience methods

| Signature | Behavior |
|---|---|
| `pub fn browser_type(mut self, v: BrowserType) -> Self` | Sets browser persona (`Chromium`, `Firefox`, `MobileSafari`). |
| `pub fn os_type(mut self, v: OsType) -> Self` | Sets OS persona (defaults to UA-detected OS, else `OsType::Windows`). |
| `pub fn core_version(mut self, v: u32) -> Self` | Sets Chromium major version claimed by random UA/Client Hints. |
| `pub fn seed(mut self, v: u64) -> Self` | Sets deterministic RNG seed for `Spoof::Random` draws and canvas/audio noise. |
| `pub fn screen(mut self, width: u32, height: u32) -> Self` | Shorthand setting `screen` to `Spoof::Value(ScreenSize::new(width, height))`. |
| `pub fn screen_spoof(mut self, value: impl Into<Spoof<ScreenSize>>) -> Self` | Sets `screen` from any `Spoof<ScreenSize>` (`Natural`, `Random`, `Mimic`, `Value`). |
| `pub fn media_device_counts(self, audio_in: u32, audio_out: u32, video_in: u32) -> Self` | Shorthand setting `media_devices` to `MediaDevices::counts(...)`. |
| `pub fn languages_list(self, langs: &[impl AsRef<str>]) -> Self` | Joins language tags with `,` and sets `languages`. |
| `pub fn webgl_vendor(mut self, vendor: impl Into<String>) -> Self` | Sets `webgl.vendor` while keeping other `WebGl` fields intact. |
| `pub fn webgl_renderer(mut self, renderer: impl Into<String>) -> Self` | Sets `webgl.renderer` while keeping other `WebGl` fields intact. |
| `pub fn audio_sample_rate(mut self, rate: u32) -> Self` | Sets Web Audio `AudioContext.sampleRate` in Hz. |
| `pub fn local_storage(mut self, v: bool) -> Self` | Sets whether `localStorage` persists across sessions. |
| `pub fn save_service_worker(mut self, v: bool) -> Self` | Sets whether service workers persist across sessions. |
| `pub fn custom_start_urls(mut self, v: Vec<String>) -> Self` | Sets profile start URLs. |
| `pub fn cmd_params(mut self, v: HashMap<String, String>) -> Self` | Sets extra CLI parameters passed through switch allowlisting. |
| `pub fn humanize(mut self, v: HumanizeConfig) -> Self` | Sets humanized input timing configuration. |
| `pub fn policy(mut self, base: StealthPolicy) -> Self` | Sets the base `StealthPolicy` applied before `change_policy`/shortcuts. |
| `pub fn change_policy(mut self, change: impl Fn(StealthPolicy) -> StealthPolicy + Send + Sync + 'static) -> Self` | Appends a transform run in call order on top of `base`. |
| `pub fn webrtc_policy(self, policy: impl Into<Option<WebRtcPolicy>>) -> Self` | Shortcut modifying `policy.webrtc_policy`. |
| `pub fn canvas_noise(self, noise: CanvasNoise) -> Self` | Shortcut modifying `policy.canvas_noise`. |
| `pub fn audio_noise(self, noise: AudioNoise) -> Self` | Shortcut modifying `policy.audio_noise`. |
| `pub fn native_spoofing(self, on: bool) -> Self` | Shortcut modifying `policy.native_spoofing`. |
| `pub fn grant_permissions(self, on: bool) -> Self` | Shortcut modifying `policy.grant_permissions`. |
| `pub fn block_trackers(self, on: bool) -> Self` | Shortcut modifying `policy.block_trackers`. |
| `pub fn blocked_trackers(self, hosts: Vec<String>) -> Self` | Shortcut setting custom blocked tracker hosts. |
| `pub fn blocked_ports(self, ports: Vec<u16>) -> Self` | Shortcut setting loopback blocked ports. |
| `pub fn disable_csp(self, on: bool) -> Self` | Shortcut modifying `policy.disable_csp`. |
| `pub fn quic(self, mode: QuicMode) -> Self` | Shortcut modifying `policy.quic`. |
| `pub fn build(self) -> Result<Fingerprint, FingerprintError>` | Validates `Off`/`Random` rules, resolves `Spoof::Random` and `Spoof::Mimic`, derives default `languages`/`platform`/`keyboard_layout`, applies `StealthPolicy`, and returns `Fingerprint`. |

### `FingerprintBuilder` setting setters (`setters!`)

Each macro-generated setter has signature `pub fn <name>(mut self, value: impl Into<Spoof<T>>) -> Self` (accepts plain values, tuples where supported, `Spoof::Random`, `Spoof::Natural`, `Spoof::Mimic(...)`, or `Spoof::Off` where valid):

| Group | Setter methods & value types `T` |
|---|---|
| **Navigator** | `user_agent(String)`, `platform(String)`, `hardware_concurrency(u32)`, `device_memory(f64)`, `max_touch_points(u32)`, `vendor(String)`, `oscpu(String)`, `product_sub(String)`, `build_id(String)`, `app_version(String)` |
| **Localization & Time** | `locale(String)`, `languages(String)`, `accept_languages(String)`, `timezone(String)`, `keyboard_layout(KeyboardLayout)` |
| **Screen & Media** | `avail_screen(ScreenSize)` (`(w, h)` accepted), `pixel_ratio(f64)`, `color_depth(u32)`, `media_features(MediaFeatures)` |
| **Hardware, Network & APIs** | `webgl(WebGl)` (`(vendor, renderer)` accepted), `media_devices(MediaDevices)` (`(in, out, cam)` or `Vec<MediaDeviceSpec>` accepted; `Off` valid), `geolocation(Geolocation)` (`(lat, lon)` accepted; `Off` valid), `fonts(Vec<String>)`, `proxy(ProxyConfig)`, `webrtc(WebRtcAddresses)` (`(pub_ip, local_ip)` accepted; `Off` valid), `battery(BatteryProfile)` (`Off` valid), `connection(ConnectionProfile)` (`Off` valid), `storage_quota(u64)`, `speech_voices(Vec<SpeechVoice>)` (`Off` valid), `bluetooth(bool)` (`Off` valid), `client_hints(ClientHints)` (`Off` valid) |

---

## Core enums, errors & supporting structs

### `BrowserType`, `OsType`, `Dimension`, `FingerprintError`, `CoherenceReport`

- **`BrowserType`** (`#[non_exhaustive]`): `Chromium` (`#[default]`, serde `"chromium"`), `Firefox` (`"firefox"`), `MobileSafari` (`"mobile_safari"`, alias `"safari"`).
- **`OsType`** (`#[non_exhaustive]`): `Windows` (`#[default]`), `Macos`, `Linux`, `Android`, `Ios` (serde `"ios"`, alias `"ipados"`).
  - `pub fn platform(&self) -> &'static str` (`"Win32"`, `"MacIntel"`, `"Linux x86_64"`, `"Linux armv8l"`, `"iPhone"`).
  - `pub fn default_screen(&self) -> (u32, u32)` (`(1920, 1080)` desktop, `(412, 732)` Android, `(390, 844)` iOS).
  - `pub fn is_mobile(&self) -> bool` (`true` for `Android | Ios`).
- **`Dimension`** (`#[non_exhaustive]`): `Navigator`, `Localization`, `Timezone`, `Keyboard`, `Screen`, `MediaFeatures`, `Graphics`, `Fonts`, `MediaDevices`, `Geolocation`, `WebRtc`, `Canvas`, `Audio`, `Battery`, `Connection`, `Storage`, `Speech`, `ClientHints`, `Proxy`, `Ports`, `Trackers`, `Bluetooth`, `ChromeRuntime`, `Headless`, `NativeToString`.
- **`FingerprintError`** (`#[non_exhaustive]`, converts into `SeleniumBaseError::Stealth`):
  - `OffNotAvailable { setting: &'static str }` — only `geolocation`, `webrtc`, `media_devices`, `battery`, `bluetooth`, `speech_voices`, `connection`, and `client_hints` permit `Spoof::Off`.
  - `NoRandomValue { setting: &'static str }` — `Spoof::Random` used where no table exists (e.g., `oscpu`, `build_id`, `proxy`).
  - `Incoherent { setting: &'static str, reason: String }` — e.g., empty `proxy.host`, or unsolvable constraint combination.
- **`CoherenceReport`**: `{ pub errors: Vec<String>, pub warnings: Vec<String> }` with `pub fn is_coherent(&self) -> bool` (`errors.is_empty()`).

### Client Hints, media devices, proxy & humanize structs

| Type | Fields / methods |
|---|---|
| `BrandVersion` | `pub brand: String`, `pub version: String`; `pub fn new(brand: impl Into<String>, version: impl Into<String>) -> Self`. |
| `ClientHints` | `brands: Vec<BrandVersion>`, `full_version_list: Vec<BrandVersion>`, `platform: String`, `platform_version: String`, `architecture: String`, `bitness: String`, `model: String`, `ua_full_version: String`, `mobile: bool`, `wow64: bool`, `form_factors: Vec<String>`. |
| `MediaDeviceSpec` | `pub kind: String`, `pub device_id: String`, `pub group_id: String`, `pub label: String`. |
| `ProxyConfig` | `pub r#type: String`, `pub host: String`, `pub port: u16`, `pub username: Option<String>`, `pub password: Option<String>`, `pub save_traffic: bool`; `Debug` redacts `password` as `"<redacted>"`. `pub fn to_url(&self) -> String`. |
| `HumanizeConfig` | `pub enabled: bool` (`false`), `pub min_keystroke_delay_ms: u64` (`40`), `pub max_keystroke_delay_ms: u64` (`180`), `pub mouse_steps: u32` (`24`). |
| `BatteryProfile` | `pub charging: bool`, `pub level: f64`, `pub charging_time: f64` (`f64::INFINITY` serialized as `null`), `pub discharging_time: f64`. |
| `ConnectionProfile` | `pub effective_type: String` (`"4g"`), `pub rtt: u32` (`50`), `pub downlink: f64` (`10.0`), `pub save_data: bool` (`false`). |
| `SpeechVoice` | `pub name: String`, `pub lang: String`, `pub default: bool`, `pub local_service: bool`, `pub voice_uri: String`; methods `new(name, lang)`, `default_set() -> Vec<Self>`, `defaults_for(os: OsType) -> Vec<Self>`. |
| `default_tracker_hosts` | `pub fn default_tracker_hosts() -> Vec<String>` — returns the 15 default tracker/fingerprinter domains. |
