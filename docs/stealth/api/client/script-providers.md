---
title: "42-Surface Script Bundle & 34 Evasion Providers"
sidebarTitle: "Scripts & providers"
description: "API reference for seleniumbase_rs_stealth::client::{script, providers}: StealthScriptBundle, StealthScriptOptions, EvasionProvider, EvasionRegistry, EvasionContext, default_registry, and session_registry."
---

<Badge color="green">Pure Rust (zero BoringSSL)</Badge> <Badge color="green">no unsafe</Badge>

`client::script` and `client::providers` give fine-grained control over every JavaScript surface injected into pages and Web Workers.

## 42-surface bundle (`client::script`)

`StealthScriptBundle` compiles one self-contained IIFE script with shared native `Function.prototype.toString` helpers and deterministic seeds derived from the identity:

| Constructor | Source type | Selective filter |
|---|---|---|
| `StealthScriptBundle::new(&fp)` / `new_with(&fp, &opts)` | `identity::Fingerprint` | Defaults to `all()` unless `opts` is passed |
| `from_profile(&profile)` / `from_profile_with(&profile, &opts)` | `identity::ProfileFingerprint` | Toggles any of the 43 surfaces |
| `from_generated(&gen)` / `from_generated_with(&gen, &opts)` | `identity::GeneratedFingerprint` | Pairs full GPU/WebGPU/Audio tables with `opts` |

`StealthScriptOptions` presets (43 boolean setters matching field names):

- `StealthScriptOptions::minimal()` — 4 core surfaces (`webdriver`, `chrome_runtime`, `permissions`, `error_stack_scrub`)
- `StealthScriptOptions::balanced()` — 35 surfaces (keeps `canvas_noise`, `offscreen_canvas`, `canvas_toblob_guard`, `audio_noise`, `dom_rect_noise`, `svg_noise`, `performance_jitter`, and `beacon_guard` off for lossless rendering)
- `StealthScriptOptions::strict()` / `all()` / `new()` — all 42 WebIDL/JS surfaces enabled (`beacon_guard` remains opt-in via `.beacon_guard(true)`)

Available boolean setters on `StealthScriptOptions`: `webdriver`, `chrome_runtime`, `permissions`, `plugins_mime`, `webgl`, `webgpu`, `canvas_noise`, `offscreen_canvas`, `audio_noise`, `dom_rect_noise`, `screen_geometry`, `client_hints`, `media_devices`, `iframe_content_window`, `error_stack_scrub`, `battery`, `speech_voices`, `navigator_extras`, `css_media_queries`, `performance_jitter`, `worker_spoofing`, `fonts`, `intl_timezone`, `webrtc_guard`, `svg_noise`, `window_geometry`, `storage_quota`, `hardware_apis`, `visibility_guard`, `console_debug_guard`, `mouse_coord_guard`, `codec_support`, `timezone_offset`, `iframe_srcdoc_guard`, `history_length_guard`, `canvas_toblob_guard`, `webgl_shader_precision`, `media_capabilities`, `keyboard_layout`, `clipboard_guard`, `fullscreen_guard`, `pointer_capabilities`, `beacon_guard`.

```rust
use seleniumbase_rs_stealth::client::{StealthScriptBundle, StealthScriptOptions};
use seleniumbase_rs_stealth::identity::{FingerprintGenerator, OsType};

let generated = FingerprintGenerator::new(42).os(OsType::Macos).generate();
let opts = StealthScriptOptions::balanced().canvas_noise(true);
let bundle = StealthScriptBundle::from_generated_with(&generated, &opts);

assert!(!bundle.script().is_empty());
```

## Pluggable passes (`client::providers`)

| Symbol | Purpose |
|---|---|
| `EvasionProvider` trait | Custom evasion unit implementing `name()`, optional `priority()` (default `100`), `applies(&fp)`, and `script(&EvasionContext)` |
| `EvasionRegistry` | Ordered registry supporting `register_provider(provider)`, `ordered()`, `provider_names()`, `applicable_names(&fp)`, `scripts(&ctx)`, and `bootstrap(&ctx)` |
| `default_registry()` | Registry holding all 34 built-in providers (`builtin::all()`) |
| `session_registry(&fp)` | Session-focused registry omitting `SESSION_OMITTED_PROVIDERS` (`["plugins", "connection"]`) so a real Chrome keeps its native `plugins` and `connection` getters |
| `EvasionContext` & `EvasionConfig` | Escape/numeric helpers (`escape`, `number`), `EvasionContext::new(&fp)` / `EvasionContext::with_config(&fp, config)`, fingerprint and seed context |
| `SB_PREAMBLE` | Prelude constant placing `sb.native`, `sb.ctor`, and `sb.getter` in provider scope |

### Built-in providers (`client::providers::builtin`)

`builtin::all()` registers these 34 `EvasionProvider` structs in priority order:

- Core & protocol: `NativeToStringProvider`, `WebdriverProvider`, `CdpMarkerProvider`, `ChromeRuntimeProvider`, `PrepareStackTraceProvider`
- Navigator & Client Hints: `NavigatorPropsProvider`, `PermissionsProvider`, `PluginsProvider`, `ApiPresenceProvider`, `ClientHintsProvider`, `KeyboardLayoutProvider`
- Graphics & media noise: `WebglProvider`, `WebGpuProvider`, `CanvasNoiseProvider`, `DomRectProvider`, `AudioNoiseProvider`, `MediaDevicesProvider`, `FontsProvider`, `SpeechProvider`, `MediaCodecsProvider`, `HairlineProvider`
- Environment & sensors: `WindowGeometryProvider`, `WebRtcProvider`, `BatteryProvider`, `ConnectionProvider`, `BluetoothProvider`, `HeadlessProvider`, `TimezoneProvider`, `LocalizationProvider`, `GeolocationProvider`, `StorageQuotaProvider`
- DOM & frames: `IframeProvider`, `AttachShadowProvider`, `TrackerBlockProvider`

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
