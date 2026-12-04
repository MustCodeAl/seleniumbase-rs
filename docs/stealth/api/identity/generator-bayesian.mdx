---
title: "Generators, Bayesian Sampling & Audits"
sidebarTitle: "Generators & Bayesian"
description: "Complete API reference for seleniumbase_rs_stealth::identity::fingerprint::{profile, generator, bayesian, compare, consistency}: ProfileFingerprint, FingerprintGenerator, FingerprintOptions, BayesianSampler, HeaderGenerator, FingerprintConverter, audit_coherence, and Contradiction."
---

<Badge color="blue">Layer 1: identity</Badge> <Badge color="green">Pure Rust (zero BoringSSL)</Badge> <Badge color="green">no unsafe</Badge>

These submodules under `seleniumbase_rs_stealth::identity::fingerprint` provide flat JSON profiles, deterministic persona synthesis with rich WebGL/WebGPU/Audio/Font metadata, Bayesian joint-distribution sampling, HTTP header and protocol conversion, and multi-surface consistency audits.

---

## Flat profile model (`identity::fingerprint::profile`)

`ProfileFingerprint` is a flat JSON-serializable persona structure covering both core `Fingerprint` settings and extended script-level options (`canvas_noise_amplitude`, `audio_noise_amplitude`, `dom_rect_jitter`, `font_metrics_jitter`, `webgpu_enabled`, `performance_jitter_ms`, `worker_spoofing`, `canvas_seed`, `audio_seed`, `storage_quota_gb`, `outer_chrome_height`, `history_min_length`, `do_not_track`, `pdf_viewer_enabled`, `color_scheme`, `reduced_motion`, `screen_orientation`).

### `ProfileFingerprint` methods

| Signature | Behavior |
|---|---|
| `pub fn to_fingerprint(&self) -> Result<Fingerprint, FingerprintError>` | Converts fields into a validated v2 `Fingerprint`. |
| `pub fn from_fingerprint(fp: &Fingerprint) -> Self` | Extracts a flat `ProfileFingerprint` from a core `Fingerprint`. |
| `pub fn to_json(&self) -> Result<String, serde_json::Error>` | Serializes as formatted JSON. |
| `pub fn from_json(json: &str) -> Result<Self, serde_json::Error>` | Deserializes JSON (`languages` accepts arrays or comma-separated strings). |

### Hardware, WebGPU & Client Hints metadata types

| Type | Helpers / fields |
|---|---|
| `HdrMode` | Type alias for `DynamicRange` (`Standard \| High`). |
| `ReducedMotion` | `NoPreference \| Reduce`; `pub const fn as_str(self) -> &'static str`. |
| `ScreenOrientationType` | `LandscapePrimary \| PortraitPrimary \| LandscapeSecondary \| PortraitSecondary`; `pub const fn as_str(self) -> &'static str`. |
| `ScreenOrientation` | `{ pub orientation_type: ScreenOrientationType, pub angle: u32 }`. |
| `DisplayMetadata` | `{ width, height, avail_width, avail_height, pixel_ratio, color_depth, color_gamut, hdr, orientation }`. |
| `AudioDynamicsCompressor` | `{ pub threshold: f32, pub knee: f32, pub ratio: f32, pub attack: f32, pub release: f32 }`. |
| `AudioMetadata` | `{ pub sample_rate: u32, pub max_channel_count: u32, pub output_latency: f64, pub base_latency: f64, pub compressor: AudioDynamicsCompressor }`. |
| `WebGlParameters` | 28 WebGL 1/2 limits and vendor/renderer fields; `pub fn for_gpu(os: OsType, unmasked_vendor: &str, unmasked_renderer: &str) -> Self`, `pub fn for_gpu_with_max_texture(os: OsType, unmasked_vendor: &str, unmasked_renderer: &str, max_texture_size: Option<u32>) -> Self`. |
| `GpuMetadata` | `{ pub vendor: String, pub renderer: String, pub extensions: Vec<String>, pub parameters: WebGlParameters }`. |
| `WebGpuLimits` | Standard 28-field WebGPU `GPUSupportedLimits` struct. |
| `WebGpuMetadata` | `{ vendor, architecture, device, description, features, limits }`; `pub fn for_gpu(os: OsType, vendor: &str, renderer: &str) -> Self`. |
| `MediaDeviceInfo` | `{ pub device_id: String, pub kind: String, pub label: String, pub group_id: String }`. |
| `MediaDeviceMetadata` | `{ pub devices: Vec<MediaDeviceInfo> }`; `pub fn synthetic(seed: u64, os: OsType) -> Self`. |
| `BatteryMetadata` | `{ pub charging: bool, pub charging_time: f64, pub discharging_time: f64, pub level: f64 }`. |
| `NetworkMetadata` | `{ pub downlink: f64, pub effective_type: String, pub rtt: u32, pub save_data: bool }`. |
| `ClientHintsHighEntropy` | `brands`, `architecture`, `bitness`, `model`, `platform`, `platform_version`, `ua_full_version`, `full_version_list`, `mobile`, `wow64`, `form_factors`. Constructors/converters: `from_core(&CoreClientHints)`, `to_core(&self)`, `for_os(os, major)`, `for_browser(os, is_edge, major)`, `for_safari(os)`. |

---

## Seeded & constrained generator (`identity::fingerprint::generator`)

### `GeneratedFingerprint`

Returned by `FingerprintGenerator::generate`, `FingerprintGenerator::generate_with`, and `BayesianSampler::sample`:

Fields: `profile: ProfileFingerprint`, `fingerprint: Fingerprint`, `headers: BTreeMap<String, String>`, `client_hints: ClientHintsHighEntropy`, `audio: AudioMetadata`, `gpu: GpuMetadata`, `webgpu: WebGpuMetadata`, `display: DisplayMetadata`, `media_devices: MediaDeviceMetadata`, `battery: BatteryMetadata`, `network: NetworkMetadata`, `fonts: Vec<String>`.

### `FingerprintGenerator`

| Signature | Behavior |
|---|---|
| `pub fn new(seed: u64) -> Self` | Creates a Windows/Chrome major-157 generator seeded by `seed`. |
| `pub const fn os(mut self, os: OsType) -> Self` | Sets target OS persona. |
| `pub const fn browser(mut self, browser: BrowserType) -> Self` | Sets target browser family. |
| `pub const fn major(mut self, major: u32) -> Self` | Pins Chromium major version. |
| `pub const fn color_gamut(mut self, gamut: ColorGamut) -> Self` | Overrides display color gamut. |
| `pub const fn hdr(mut self, hdr: bool) -> Self` | Sets display HDR capability. |
| `pub const fn audio_sample_rate(mut self, rate: u32) -> Self` | Overrides `AudioContext.sampleRate`. |
| `pub fn fonts(mut self, fonts: Vec<String>) -> Self` | Replaces the default OS font list. |
| `pub const fn canvas_noise(mut self, noise: CanvasNoise) -> Self` | Sets `CanvasNoise` mode. |
| `pub const fn audio_noise(mut self, noise: AudioNoise) -> Self` | Sets `AudioNoise` mode. |
| `pub const fn webrtc_policy(mut self, policy: WebRtcPolicy) -> Self` | Sets `WebRtcPolicy`. |
| `pub fn generate(&self) -> GeneratedFingerprint` | Synthesizes a complete `GeneratedFingerprint`. |
| `pub fn generate_with(options: &FingerprintOptions) -> GeneratedFingerprint` | Synthesizes a bundle constrained by `FingerprintOptions`. |

### Constraint structs & `FingerprintOptionsBuilder`

- **`ScreenConstraints`**: `pub const fn new() -> Self`, `min_width(u32)`, `max_width(u32)`, `device_pixel_ratio(f64)`, `hdr_mode(HdrMode)`, `color_depth(u32)`.
- **`ConnectionOverride`**: `pub fn new(effective_type: impl Into<String>, rtt_ms: u32, downlink_mbps: f64) -> Self`, `pub const fn save_data(mut self, enabled: bool) -> Self`.
- **`BatteryOverride`**: `pub fn new(charging: bool, level: f64) -> Self`.
- **`FingerprintOptions`** presets: `builder()`, `windows_chrome()`, `macos_chrome()`, `linux_chrome()`, `android_chrome()`, `ios_safari()`.
- **`FingerprintOptionsBuilder`** (`new()` + 44 chainable setters + `pub fn build(self) -> Result<FingerprintOptions, FingerprintError>`):
  `os(OsType)`, `browser(BrowserType)`, `user_agent(impl Into<String>)`, `platform(impl Into<String>)`, `window_size(u32, u32)`, `custom_header(impl Into<String>, impl Into<String>)`, `min_version(u32)`, `max_version(u32)`, `locales(Vec<String>)`, `timezone(impl Into<String>)`, `geolocation(Geolocation)`, `screen(ScreenConstraints)`, `webgl_override(impl Into<String>, impl Into<String>)`, `webgpu_enabled(bool)`, `hardware_concurrency(u32)`, `device_memory(u32)`, `canvas_noise_amplitude(f64)`, `audio_noise_amplitude(f64)`, `audio_sample_rate(u32)`, `dom_rect_jitter(f64)`, `font_metrics_jitter(f64)`, `webrtc_policy(WebRtcPolicy)`, `connection(ConnectionOverride)`, `media_devices(u32, u32, u32)`, `seed(u64)`, `fonts(Vec<String>)`, `battery(BatteryOverride)`, `speech_voices(Vec<SpeechVoice>)`, `max_touch_points(u32)`, `do_not_track(impl Into<String>)`, `pdf_viewer_enabled(bool)`, `color_scheme(ColorScheme)`, `reduced_motion(ReducedMotion)`, `color_gamut(ColorGamut)`, `hdr_mode(HdrMode)`, `performance_jitter_ms(f64)`, `worker_spoofing(bool)`, `webgl_params(WebGlParameters)`, `audio_compressor(AudioDynamicsCompressor)`, `webgl_extensions(Vec<String>)`, `canvas_seed(u64)`, `audio_seed(u64)`, `storage_quota_gb(u64)`, `outer_chrome_height(u32)`, `history_min_length(u32)`.

---

## Bayesian sampler, headers & converters (`identity::fingerprint::bayesian`)

### `DeviceCategory`, `RequestContext` & `SampleConstraints`

- **`DeviceCategory`**: `Desktop \| Mobile`
- **`RequestContext`**: `Navigation \| Fetch \| Subresource \| CrossOriginApi`
- **`SampleConstraints`** fields & builders:
  `pub fn new() -> Self`, `pub fn os(mut self, os: impl IntoIterator<Item = OsType>) -> Self`, `pub fn browsers(mut self, browsers: impl IntoIterator<Item = BrowserType>) -> Self`, `pub const fn device(mut self, device: DeviceCategory) -> Self`, `pub const fn version_range(mut self, min: u32, max: u32) -> Self`, `pub fn locales(mut self, locales: Vec<String>) -> Self`, `pub const fn screen(mut self, screen: ScreenConstraints) -> Self`, `pub const fn seed(mut self, seed: u64) -> Self`, `pub const fn strict(mut self, strict: bool) -> Self`.

### Samplers, converters & coherence audit

| Type / function | Methods & signatures |
|---|---|
| `BayesianSampler` | `pub fn sample(constraints: &SampleConstraints) -> Result<GeneratedFingerprint, FingerprintError>`<br/>`pub fn sample_batch(constraints: &SampleConstraints, count: usize) -> Result<Vec<GeneratedFingerprint>, FingerprintError>`<br/>`pub fn sample_with_headers(constraints: &SampleConstraints, context: RequestContext) -> Result<(GeneratedFingerprint, Vec<(String, String)>), FingerprintError>` |
| `HeaderGenerator` | `pub fn generate(fp: &GeneratedFingerprint, context: RequestContext, referer: Option<&str>) -> Vec<(String, String)>` |
| `FingerprintConverter` | `pub fn to_cdp_commands(fp: &GeneratedFingerprint) -> Vec<(String, Value)>`<br/>`pub fn to_chromium_launch_args(fp: &GeneratedFingerprint) -> Vec<String>`<br/>`pub fn to_playwright_context_options(fp: &GeneratedFingerprint) -> Value`<br/>`pub fn to_json_pretty(fp: &GeneratedFingerprint) -> Result<String, serde_json::Error>` |
| `CoherenceAudit` | `{ pub score: u8, pub issues: Vec<String> }`; `pub fn is_clean(&self) -> bool` |
| `audit_coherence` | `pub fn audit_coherence(fp: &GeneratedFingerprint) -> CoherenceAudit` |

---

## Comparison & self-consistency rules (`compare` / `consistency`)

| Type / method | Signatures & behavior |
|---|---|
| `Fingerprint::claimed_settings` | `pub fn claimed_settings(&self) -> Vec<&'static str>` |
| `Fingerprint::diff` | `pub fn diff(&self, other: &Self) -> Vec<SettingDiff>` |
| `Fingerprint::compare_to` | `pub fn compare_to(&self, observed: &Self) -> FingerprintComparison` |
| `SettingDiff` | `{ pub setting: &'static str, pub expected: Value, pub actual: Value }` |
| `FingerprintComparison` | `{ pub differences: Vec<SettingDiff>, pub unverifiable: Vec<&'static str>, pub matched: Vec<&'static str> }`; `presents(&self) -> bool`, `is_verified(&self) -> bool` |
| `CapturedFingerprint::contradictions` | `pub fn contradictions(&self) -> Vec<Contradiction>` — checks the 35 cross-surface rules in `Contradiction::RULES` against a captured probe. |
| `Contradiction` | `{ pub rule: &'static str, pub severity: Severity, pub surfaces: [String; 2], pub values: [Value; 2], pub persona: String, pub reason: String }`; `Contradiction::RULES: [&'static str; 35]` |
| `Severity` | `Low \| Medium \| High`; `pub const fn as_str(self) -> &'static str` |
