---
title: "42-Surface Script Bundle & 34 Evasion Providers"
sidebarTitle: "Scripts & providers"
description: "Complete API reference for seleniumbase_rs_stealth::client::{script, providers}: StealthScriptBundle, all 43 StealthScriptOptions setters, EvasionProvider, EvasionRegistry, EvasionContext, EvasionConfig, default_registry, session_registry, and 34 built-in providers."
---

<Badge color="blue">Layer 2: client</Badge> <Badge color="green">Pure Rust (zero BoringSSL)</Badge> <Badge color="green">no unsafe</Badge>

`client::script` and `client::providers` assemble self-contained IIFE stealth scripts with native `Function.prototype.toString` masking and deterministic per-seed noise.

```rust
use seleniumbase_rs_stealth::client::{StealthScriptBundle, StealthScriptOptions};
use seleniumbase_rs_stealth::identity::{FingerprintGenerator, OsType};

let generated = FingerprintGenerator::new(42).os(OsType::Macos).generate();
let opts = StealthScriptOptions::balanced().canvas_noise(true);
let bundle = StealthScriptBundle::from_generated_with(&generated, &opts);

assert!(!bundle.script().is_empty());
let owned_js: String = bundle.into_script();
assert!(owned_js.contains("navigator"));
```

---

## `StealthScriptBundle` (`client::script`)

| Signature | Behavior |
|---|---|
| `pub fn new(fingerprint: &Fingerprint) -> Self` | Compiles a full bundle (`StealthScriptOptions::all()`) from a core `Fingerprint`. |
| `pub fn from_generated(generated: &GeneratedFingerprint) -> Self` | Compiles a full bundle (`StealthScriptOptions::all()`) from a `GeneratedFingerprint`. |
| `pub fn from_generated_with(generated: &GeneratedFingerprint, options: &StealthScriptOptions) -> Self` | Compiles a `GeneratedFingerprint` bundle filtered by `options`. |
| `pub fn from_profile(profile: &ProfileFingerprint) -> Self` | Compiles a full bundle from a flat `ProfileFingerprint`. |
| `pub fn from_profile_with(profile: &ProfileFingerprint, options: &StealthScriptOptions) -> Self` | Compiles a `ProfileFingerprint` bundle filtered by `options`. |
| `pub fn script(&self) -> &str` | Borrows the generated self-contained JavaScript IIFE. |
| `pub fn into_script(self) -> String` | Consumes the bundle and returns the owned JavaScript string. |
| `pub fn to_script(&self) -> String` | Returns a cloned owned JavaScript string (alias for callers keeping the bundle). |

---

## `StealthScriptOptions` (`client::script`)

### Presets

| Constructor | Enabled surfaces | Notes |
|---|---|---|
| `pub const fn minimal() -> Self` | 4 core surfaces | Enables `webdriver`, `chrome_runtime`, `permissions`, `error_stack_scrub`. |
| `pub const fn balanced() -> Self` | 35 surfaces | Enables all non-lossy surfaces; keeps `canvas_noise`, `offscreen_canvas`, `canvas_toblob_guard`, `audio_noise`, `dom_rect_noise`, `svg_noise`, `performance_jitter`, and `beacon_guard` disabled. |
| `pub const fn strict() -> Self` | 42 surfaces | Enables every surface except opt-in `beacon_guard`. |
| `pub const fn all() -> Self` | 42 surfaces | Equivalent to `strict()`. |
| `pub const fn new() -> Self` | 42 surfaces | `Default::default()`, equivalent to `strict()`. |

### Builder setters (`pub const fn <field>(mut self, enabled: bool) -> Self`)

All 43 surface toggles are `const fn` builder methods matching field names:

- **Core, runtime & navigator**: `webdriver`, `chrome_runtime`, `permissions`, `plugins_mime`, `client_hints`, `navigator_extras`, `error_stack_scrub`, `hardware_apis`, `storage_quota`, `battery`, `speech_voices`
- **Graphics & noise**: `webgl`, `webgl_shader_precision`, `webgpu`, `canvas_noise`, `offscreen_canvas`, `canvas_toblob_guard`, `audio_noise`, `dom_rect_noise`, `svg_noise`, `performance_jitter`
- **Display, geometry & media**: `screen_geometry`, `window_geometry`, `css_media_queries`, `fonts`, `media_devices`, `codec_support`, `media_capabilities`, `keyboard_layout`, `pointer_capabilities`
- **Workers, frames, network & guards**: `worker_spoofing`, `iframe_content_window`, `iframe_srcdoc_guard`, `intl_timezone`, `timezone_offset`, `webrtc_guard`, `visibility_guard`, `console_debug_guard`, `mouse_coord_guard`, `history_length_guard`, `clipboard_guard`, `fullscreen_guard`, `beacon_guard`

---

## Pluggable evasion passes (`client::providers`)

```rust
use seleniumbase_rs_stealth::client::providers::{default_registry, EvasionContext};
use seleniumbase_rs_stealth::identity::Fingerprint;

let fp = Fingerprint::windows_desktop();
let ctx = EvasionContext::new(&fp);
let registry = default_registry();
let script = registry.bootstrap(&ctx);
assert!(registry.provider_names().contains(&"webdriver".to_owned()));
assert!(script.contains("webdriver"));
```

### `EvasionProvider` trait, `EvasionContext`, `EvasionConfig` & `SB_PREAMBLE`

```rust
pub trait EvasionProvider: Send + Sync {
    fn name(&self) -> &str;
    fn priority(&self) -> i32 { 100 }
    fn applies(&self, fingerprint: &Fingerprint) -> bool { true }
    fn script(&self, ctx: &EvasionContext) -> Option<String>;
}
```

| Type / const | Methods & fields |
|---|---|
| `EvasionConfig` | `{ pub isolate_failures: bool, pub annotate: bool }` (`Default`: both `true`). |
| `EvasionContext<'a>` | `{ pub fingerprint: &'a Fingerprint, pub seed: u64, pub config: EvasionConfig }` |
| `EvasionContext::new` | `pub fn new(fingerprint: &'a Fingerprint) -> Self` |
| `EvasionContext::with_config` | `pub fn with_config(fingerprint: &'a Fingerprint, config: EvasionConfig) -> Self` |
| `EvasionContext::escape` | `pub fn escape(value: &str) -> String` (escapes `'`, `\`, line breaks, U+2028/U+2029 for single-quoted JS literals). |
| `EvasionContext::number` | `pub fn number(value: f64) -> String` (valid finite JS numeric formatting). |
| `SB_PREAMBLE` | `pub const SB_PREAMBLE: &str` — puts `sb.native`, `sb.ctor`, and `sb.getter` in snippet scope. |

### `EvasionRegistry` & factory functions

| Signature | Behavior |
|---|---|
| `pub fn empty() -> Self` | Creates an empty provider registry. |
| `pub fn register_provider(&mut self, provider: Box<dyn EvasionProvider>) -> &mut Self` | Registers a custom provider and returns `&mut Self` for chaining. |
| `pub fn ordered(&self) -> Vec<&dyn EvasionProvider>` | Returns registered providers stably sorted by ascending `priority()`. |
| `pub fn provider_names(&self) -> Vec<String>` | Returns priority-ordered names of all registered providers. |
| `pub fn applicable_names(&self, fingerprint: &Fingerprint) -> Vec<String>` | Returns ordered names of providers where `applies(fingerprint)` is `true`. |
| `pub fn scripts(&self, ctx: &EvasionContext) -> Vec<(String, String)>` | Builds `(name, snippet)` pairs for applicable providers returning `Some(snippet)`. |
| `pub fn bootstrap(&self, ctx: &EvasionContext) -> String` | Wraps ordered scripts in an isolated strict IIFE with shared `__sb` native helpers. |
| `pub fn default_registry() -> EvasionRegistry` | Registry holding all 34 built-in providers (`builtin::all()`). |
| `pub fn session_registry(_fingerprint: &Fingerprint) -> EvasionRegistry` | Session registry omitting `SESSION_OMITTED_PROVIDERS` (`["plugins", "connection"]`) so a real Chrome uses its native `navigator.plugins`, `mimeTypes`, `pdfViewerEnabled`, and `navigator.connection`. |

### Built-in providers (`client::providers::builtin::all()`)

`pub fn all() -> Vec<Box<dyn EvasionProvider>>` returns these 34 built-in `EvasionProvider` structs in priority order:

- **Core & protocol**: `NativeToStringProvider`, `WebdriverProvider`, `CdpMarkerProvider`, `ChromeRuntimeProvider`, `PrepareStackTraceProvider`
- **Navigator & Client Hints**: `NavigatorPropsProvider`, `PermissionsProvider`, `PluginsProvider`, `ApiPresenceProvider`, `ClientHintsProvider`, `KeyboardLayoutProvider`
- **Graphics & media noise**: `WebglProvider`, `WebGpuProvider`, `CanvasNoiseProvider`, `DomRectProvider`, `AudioNoiseProvider`, `MediaDevicesProvider`, `FontsProvider`, `SpeechProvider`, `MediaCodecsProvider`, `HairlineProvider`
- **Environment & sensors**: `WindowGeometryProvider`, `WebRtcProvider`, `BatteryProvider`, `ConnectionProvider`, `BluetoothProvider`, `HeadlessProvider`, `TimezoneProvider`, `LocalizationProvider`, `GeolocationProvider`, `StorageQuotaProvider`
- **DOM & frames**: `IframeProvider`, `AttachShadowProvider`, `TrackerBlockProvider`
