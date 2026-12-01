---
title: "Mimic Specimens & Persona Synthesis"
sidebarTitle: "Mimic & randomize"
description: "Complete API reference for seleniumbase_rs_stealth::identity::fingerprint::{mimic, randomize}: Specimen, Build, Machine, Place, Rendering, Provenance, UnknownSpecimen, KNOWN_FULL_VERSIONS, Locale, and deterministic UA/Client Hints tables."
---

<Badge color="blue">Layer 1: identity</Badge> <Badge color="green">Pure Rust (zero BoringSSL)</Badge> <Badge color="green">no unsafe</Badge>

`identity::fingerprint::mimic` exposes catalogued browser, machine, place, and rendering specimens resolved via `Spoof::Mimic(Specimen)` when building a `Fingerprint`. `identity::fingerprint::randomize` holds the Chromium/Edge/Firefox user-agent, Client Hints, and locale synthesis tables used by `Fingerprint::randomized` and custom builders.

## Recorded specimens (`identity::fingerprint::mimic`)

```rust
use seleniumbase_rs_stealth::identity::fingerprint::mimic::{
    Build, Machine, Place, Specimen,
};
use seleniumbase_rs_stealth::identity::fingerprint::spoof::Spoof;
use seleniumbase_rs_stealth::identity::Fingerprint;

let build = Build::named("chrome-156-windows")?;
let machine = Machine::named("windows-uhd-620")?;
let place = Place::named("de-de-berlin")?;

let fp = Fingerprint::builder()
    .user_agent(Spoof::mimic(build))
    .webgl(Spoof::mimic(machine))
    .timezone(Spoof::mimic(place))
    .build()?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

### `Specimen` (`#[non_exhaustive]`)

Variants: `Specimen::Build(Build)`, `Specimen::Machine(Machine)`, `Specimen::Place(Place)`, `Specimen::Rendering(Rendering)`. Implements `From<Build>`, `From<Machine>`, `From<Place>`, `From<Rendering>`, `FromStr`, `Display`, `Serialize`, `Deserialize`.

| Signature | Behavior |
|---|---|
| `pub fn named(name: &str) -> Result<Self, UnknownSpecimen>` | Looks up a build, machine, place, or rendering by kebab-case name. |
| `pub fn all() -> impl Iterator<Item = Self>` | Iterates all shipped builds, machines, places, and renderings. |
| `pub const fn name(self) -> &'static str` | Canonical kebab-case specimen name. |
| `pub const fn kind(self) -> &'static str` | Returns `"build"`, `"machine"`, `"place"`, or `"rendering"`. |

### `Build`, `Machine`, `Place`, `Rendering` & `Provenance`

| Type | Methods & fields |
|---|---|
| `Build` | `pub fn named(name: &str) -> Result<Self, UnknownSpecimen>` (accepts catalogued builds plus dynamic `chrome-<major>-<os>` and `edge-<major>-<os>` names on `windows`/`macos`/`linux`/`android`), `pub fn all() -> impl Iterator<Item = Self>`, `pub const fn name(self) -> &'static str`, `pub fn browser(self) -> BrowserType`, `pub fn os(self) -> OsType`, `pub fn major(self) -> u32`. |
| `Machine` | `pub fn named(name: &str) -> Result<Self, UnknownSpecimen>` (e.g. `"macbook-13-m1"`, `"windows-uhd-620"`), `pub fn all() -> impl Iterator<Item = Self>`, `pub const fn name(self) -> &'static str`, `pub fn os(self) -> OsType`, `pub fn webgl(self) -> WebGl`. |
| `Place` | `pub fn named(name: &str) -> Result<Self, UnknownSpecimen>` (e.g. `"de-de-berlin"`), `pub fn all() -> impl Iterator<Item = Self>`, `pub const fn name(self) -> &'static str`, `pub fn locale(self) -> &'static Locale`. |
| `Rendering` | `pub fn named(name: &str) -> Result<Self, UnknownSpecimen>`, `pub fn all() -> impl Iterator<Item = Self>`, `pub const fn name(self) -> &'static str`, `pub fn build(self) -> Build`, `pub fn machine(self) -> Machine`, `pub fn provenance(self) -> &'static Provenance`. Note: no pre-recorded renderings are shipped yet (`all()` is empty; `build()`, `machine()`, and `provenance()` are unimplemented until recordings land). |
| `Provenance` | `pub recorded: String`, `pub tool: String`, `pub browser: String`, `pub headless: bool`, `pub host: String`. |
| `UnknownSpecimen` | `thiserror::Error` type with `pub fn name(&self) -> &str` and `pub fn kind(&self) -> Option<&'static str>`. |

---

## Deterministic synthesis tables (`identity::fingerprint::randomize`)

### Version constants & `KnownFullVersion`

| Item | Type / Definition | Description |
|---|---|---|
| `CURRENT_STABLE_MAJOR` | `pub const CURRENT_STABLE_MAJOR: u32 = 157` | Current Chromium stable major targeted by generated personas. |
| `PRESET_CHROMIUM_MAJOR` | `pub const PRESET_CHROMIUM_MAJOR: u32` | Chromium major shared across `Fingerprint` fixed presets (`157`). |
| `KNOWN_FULL_VERSIONS` | `pub const KNOWN_FULL_VERSIONS: [KnownFullVersion; 4]` | Verified milestone builds (`154.0.8037.100`, `155.0.8059.40`, `156.0.8078.35`, `157.0.8103.39`). |
| `FullVersionSource` | `MeasuredOnMac \| GooglePublished` | Provenance of a `KNOWN_FULL_VERSIONS` row. |
| `KnownFullVersion` | `{ pub major: u32, pub full_version: &'static str, pub source: FullVersionSource }` | Row returned by `known_full_version`. |
| `known_full_version` | `pub fn known_full_version(major: u32) -> Option<&'static KnownFullVersion>` | Finds the known full version string for `major`. |

### `Locale` & header helpers

- **`Locale`**: `{ pub tag: &'static str, pub country: &'static str, pub languages: &'static [&'static str], pub timezone: &'static str, pub latitude: f64, pub longitude: f64 }`
  - `pub fn accept_language(&self) -> String` — formats `Accept-Language` with descending `q=0.9..=0.1` weights.
  - `pub fn accept_language_list<S: AsRef<str>>(languages: &[S]) -> Option<String>` — builds a Chrome-style `Accept-Language` header from up to 10 language tags.
- `pub fn locale_of_timezone(timezone: &str) -> Option<&'static Locale>` — maps an IANA timezone to the first matching `Locale` row.

### User-Agent & Client Hints generators

| Signature | Description |
|---|---|
| `pub fn chromium_user_agent_for_os(os: OsType, major: u32) -> String` | Chromium User-Agent string for `Windows`, `Macos`, `Linux`, `Android`, or `Ios` (`CriOS/`). |
| `pub fn edge_user_agent(platform: &str, major: u32) -> String` | Desktop Edge User-Agent appending `Edg/{major}.0.0.0` to Chrome's UA template. |
| `pub fn edge_user_agent_for_os(os: OsType, major: u32) -> String` | Edge User-Agent across desktop (`Edg/`), Android (`EdgA/`), and iOS (`EdgiOS/`). |
| `pub fn firefox_user_agent(os: OsType, major: u32) -> String` | Firefox User-Agent across desktop (`Gecko/20100101`), Android, and iOS (`FxiOS/`). |
| `pub const fn gecko_oscpu(os: OsType) -> Option<&'static str>` | `navigator.oscpu` for desktop/Android Firefox (`None` on `OsType::Ios`). |
| `pub const fn gecko_build_id() -> &'static str` | Frozen Firefox `navigator.buildID` (`"20181001000000"`). |
| `pub fn chromium_hints(major: u32) -> ClientHints` | Brand list (`Not?A?Brand` GREASE + `Chromium` + `Google Chrome`) and known full version for `major`. |
| `pub fn edge_hints(major: u32) -> ClientHints` | Microsoft Edge `ClientHints` renaming `Google Chrome` to `Microsoft Edge` with `{major}.0.0.0` full version. |
