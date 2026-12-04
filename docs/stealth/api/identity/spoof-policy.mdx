---
title: "Spoof States, Policy & Settings"
sidebarTitle: "Spoof, policy & settings"
description: "Complete API reference for seleniumbase_rs_stealth::identity::fingerprint::{spoof, policy, settings}: Spoof<T>, StealthPolicy, CanvasNoise, AudioNoise, QuicMode, WebRtcPolicy, and all typed dimension structs."
---

<Badge color="blue">Layer 1: identity</Badge> <Badge color="green">Pure Rust (zero BoringSSL)</Badge> <Badge color="green">no unsafe</Badge>

`spoof`, `policy`, and `settings` live under `seleniumbase_rs_stealth::identity::fingerprint`. Their types are also re-exported directly under `seleniumbase_rs_stealth::identity`.

## Five-state wrapper (`identity::fingerprint::spoof`)

Every overridable field on `Fingerprint` uses `Spoof<T>` (`Default` is `Spoof::Natural`). In JSON, `"natural"` (or `null`), `"random"`, `"off"` deserialize as keywords; any typed JSON value deserializes as `Spoof::Value(T)`.

```rust
use seleniumbase_rs_stealth::identity::fingerprint::mimic::{Machine, Specimen};
use seleniumbase_rs_stealth::identity::fingerprint::spoof::Spoof;

let zone: Spoof<String> = "Europe/Berlin".into();
assert_eq!(zone.as_str(), Some("Europe/Berlin"));

let mapped = zone.as_ref().map(String::len);
assert_eq!(mapped.value().copied(), Some(13));

let model = Specimen::Machine(Machine::named("macbook-13-m1")?);
let mimicked: Spoof<String> = Spoof::mimic(model);
assert!(mimicked.is_mimic());
# Ok::<(), seleniumbase_rs_stealth::identity::fingerprint::mimic::UnknownSpecimen>(())
```

### Variants & methods on `Spoof<T>`

| Item | Signature / Variant | Behavior |
|---|---|---|
| `Spoof::Natural` | Variant (`#[default]`) | Leaves the browser's own native value untouched. |
| `Spoof::Random` | Variant | Draws a coherent value from the builder's seed; `build()` resolves it to `Value(T)`. |
| `Spoof::Value(T)` | Variant | Uses the exact typed value `T` (`From<T>` converts to `Value(T)`). |
| `Spoof::Mimic(Specimen)` | Variant | Reads the value from a catalogued `Specimen`; `build()` resolves it to `Value(T)`. |
| `Spoof::Off` | Variant | Disables or denies the API (accepted only by `geolocation`, `webrtc`, `media_devices`, `battery`, `bluetooth`, `speech_voices`, `connection`, `client_hints`). |
| `is_natural` | `pub const fn is_natural(&self) -> bool` | `true` for `Spoof::Natural`. |
| `is_random` | `pub const fn is_random(&self) -> bool` | `true` for `Spoof::Random`. |
| `is_value` | `pub const fn is_value(&self) -> bool` | `true` for `Spoof::Value(_)`. |
| `is_mimic` | `pub const fn is_mimic(&self) -> bool` | `true` for `Spoof::Mimic(_)`. |
| `is_off` | `pub const fn is_off(&self) -> bool` | `true` for `Spoof::Off`. |
| `is_set` | `pub const fn is_set(&self) -> bool` | `true` when not `Spoof::Natural` (`Value`, `Off`, `Random`, or `Mimic`). |
| `specimen` | `pub const fn specimen(&self) -> Option<Specimen>` | Extracts the `Specimen` from `Spoof::Mimic(s)`. |
| `mimic` | `pub fn mimic(specimen: impl Into<Specimen>) -> Self` | Constructs `Spoof::Mimic(specimen.into())`. |
| `value` | `pub const fn value(&self) -> Option<&T>` | Borrows `&T` from `Spoof::Value(v)`. |
| `into_value` | `pub fn into_value(self) -> Option<T>` | Moves `T` out of `Spoof::Value(v)`. |
| `as_ref` | `pub const fn as_ref(&self) -> Spoof<&T>` | Converts `&Spoof<T>` to `Spoof<&T>`. |
| `map` | `pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Spoof<U>` | Transforms the inner value when `Value(v)`, preserving other variants. |
| `as_str` | `pub fn as_str(&self) -> Option<&str>` | Borrow helper on `Spoof<String>`. |

---

## Delivery & protection policy (`identity::fingerprint::policy`)

`StealthPolicy` (`#[non_exhaustive]`) specifies how claims are delivered and which standalone evasions run alongside `Spoof<T>` settings.

### `CanvasNoise` & `AudioNoise`

- **`CanvasNoise`** (`#[non_exhaustive]`): `Natural` (`#[default]`), `Persistent` (seeded deterministic noise), `Random` (fresh noise per generated script), `Low` (seeded sparse noise on 1 in 8 pixels).
  - `pub const fn adds_noise(self) -> bool`
  - `pub const fn density(self) -> u32` (`8` for `Low`, `1` otherwise)
- **`AudioNoise`** (`#[non_exhaustive]`): `Natural` (`#[default]`), `Persistent` (seeded deterministic noise), `Random` (fresh noise per generated script).
  - `pub const fn adds_noise(self) -> bool`
- **`QuicMode`** (`#[non_exhaustive]`, in `identity::fingerprint`): `Natural` (`#[default]`), `Disabled`, `Enabled`, `ForceHttp2`, `Auto`.
- **`WebRtcPolicy`** (`#[non_exhaustive]`, in `identity::fingerprint`): `DisableNonProxiedUdp` (`#[default]`), `PublicAndPrivateInterfaces`, `PublicInterfaceOnly` (converts `From`/`Into` `seleniumbase_rs::WebRtcPolicy`).

### `StealthPolicy` fields & presets

| Constructor | Field defaults |
|---|---|
| `StealthPolicy::default()` | `native_tostring: true`, `open_shadow_roots: true`; all noise `Natural`; `webrtc_policy: None`; `quic: QuicMode::Natural`; all other flags `false`, lists empty. |
| `StealthPolicy::balanced()` | Default + `webrtc_policy: Some(DisableNonProxiedUdp)`, `canvas_noise: Persistent`, `audio_noise: Persistent`, `chrome_runtime: true`, `headless_fixes: true`. |
| `StealthPolicy::native_only()` | Default + `webrtc_policy: Some(DisableNonProxiedUdp)`, `native_spoofing: true` (CDP/launch args only; JS stubs and canvas/audio noise off). |
| `StealthPolicy::max()` | `balanced()` + `grant_permissions: true`, `block_trackers: true`, `quic: QuicMode::Disabled`. |

Public fields & matching fluent setters (`pub fn <field>(mut self, ...) -> Self`) on `StealthPolicy`:

| Field / Setter | Type | Description |
|---|---|---|
| `webrtc_policy` | `Option<WebRtcPolicy>` (`impl Into<Option<WebRtcPolicy>>` in setter) | WebRTC IP handling launch policy (`--force-webrtc-ip-handling-policy`). |
| `canvas_noise` | `CanvasNoise` | Noise mode for `toDataURL`, `toBlob`, `getImageData`. |
| `audio_noise` | `AudioNoise` | Noise mode for `AudioBuffer` / `AnalyserNode`. |
| `native_spoofing` | `bool` | Deliver claims via CDP and launch args rather than JS prototype overrides where Chrome permits. |
| `native_tostring` | `bool` | Mask `Function.prototype.toString` so patched methods report `[native code]`. |
| `chrome_runtime` | `bool` | Install `window.chrome` stubs (`runtime`, `app`, `csi`, `loadTimes`). |
| `headless_fixes` | `bool` | Apply headless permissions, page visibility, and hairline fixes. |
| `grant_permissions` | `bool` | Pre-grant common browser permissions via `Browser.grantPermissions` to suppress prompts. |
| `block_trackers` | `bool` | Block tracker/fingerprinter domains listed in `blocked_trackers` or `default_tracker_hosts()`. |
| `blocked_trackers` | `Vec<String>` | Custom blocked tracker domain list. |
| `blocked_ports` | `Vec<u16>` | Loopback destination ports blocked in page context. |
| `quic` | `QuicMode` | QUIC protocol launch flag behavior (`--disable-quic`, `--enable-quic`). |
| `disable_csp` | `bool` | Bypass Content-Security-Policy for page execution context (`Page.setBypassCSP`). |
| `open_shadow_roots` | `bool` | Force closed shadow roots open so automation can query them (`false` avoids detection risk). |

---

## Typed dimension settings (`identity::fingerprint::settings`)

Every composite setting type converts from its natural tuple (`From<(A, B)>`) into both the struct and `Spoof<T>`.

| Type | Fields & Variants | Methods |
|---|---|---|
| `ScreenSize` | `pub width: u32`, `pub height: u32` (`From<(u32, u32)>`) | `pub const fn new(width: u32, height: u32) -> Self` |
| `DynamicRange` | `Standard` (`#[default]`), `High` | `pub const fn media_value(self) -> &'static str` (`"standard"` / `"high"`) |
| `ColorGamut` | `Srgb` (`#[default]`), `P3`, `Rec2020` | — |
| `ColorScheme` (`#[non_exhaustive]`) | `Light`, `Dark`, `NoPreference` | `pub const fn as_str(self) -> &'static str` |
| `Contrast` | `NoPreference` (`#[default]`), `More`, `Less`, `Custom` | — |
| `PointerType` | `Fine` (`#[default]`), `Coarse`, `None` | `pub const fn media_value(self) -> &'static str` (`"fine"` / `"coarse"` / `"none"`) |
| `HoverType` | `Hover` (`#[default]`), `None` | `pub const fn media_value(self) -> &'static str` (`"hover"` / `"none"`) |
| `MediaFeatures` | `color_gamut: ColorGamut`, `color_scheme: ColorScheme`, `reduced_motion: bool`, `reduced_transparency: bool`, `contrast: Contrast`, `forced_colors: bool`, `dynamic_range: DynamicRange`, `pointer: PointerType`, `hover: HoverType` | `pub const fn new(color_gamut: ColorGamut) -> Self` |
| `KeyboardLayout` | Variants for standard layouts (`Qwerty`, `Qwertz`, `Azerty`) | `pub fn for_locale(locale: &str) -> Option<Self>`, `pub const fn as_str(self) -> &'static str`, `pub const fn keys(self) -> &'static [(&'static str, &'static str); 48]` |
| `Geolocation` | `pub latitude: f64`, `pub longitude: f64`, `pub altitude: Option<f64>`, `pub accuracy: Option<f64>` (`From<(f64, f64)>`) | `pub const fn new(latitude: f64, longitude: f64) -> Self`, `pub const fn altitude(mut self, metres: f64) -> Self`, `pub const fn accuracy(mut self, metres: f64) -> Self` |
| `ShaderPrecision` | `pub range_min: i32`, `pub range_max: i32`, `pub precision: i32` | `pub const fn desktop_high_float() -> Self` (`127`, `127`, `23`) |
| `WebGl` | `vendor: Option<String>`, `renderer: Option<String>`, `vendor_id: Option<String>`, `renderer_id: Option<String>`, `extensions: Vec<String>`, `max_texture_size: Option<u32>`, `shader_precision: Option<ShaderPrecision>` (`From<(V, R)>`) | `new(vendor, renderer)`, `renderer_only(renderer)`, `vendor_only(vendor)`, `ids(mut self, vendor_id, renderer_id)`, `extensions(mut self, extensions)`, `max_texture_size(mut self, size: u32)`, `shader_precision(mut self, precision: ShaderPrecision)`, `is_empty(&self) -> bool` |
| `WebRtcAddresses` | `pub public_ip: Option<String>`, `pub local_ip: Option<String>` (`From<(P, L)>`) | `pub fn new(public_ip: impl Into<String>, local_ip: impl Into<String>) -> Self` |
| `MediaDevices` | `pub audio_inputs: u32`, `pub audio_outputs: u32`, `pub video_inputs: u32`, `pub labelled: Vec<MediaDeviceSpec>` (`From<(u32, u32, u32)>`, `From<Vec<MediaDeviceSpec>>`) | `pub fn counts(audio_inputs: u32, audio_outputs: u32, video_inputs: u32) -> Self`, `pub fn labelled(devices: Vec<MediaDeviceSpec>) -> Self` |
