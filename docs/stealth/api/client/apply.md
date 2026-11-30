---
title: "StealthLayer, StealthPlan & Extension Traits"
sidebarTitle: "Apply & StealthLayer"
description: "Complete API reference for seleniumbase_rs_stealth::client::apply: StealthLayer, StealthPlan, PageScriptTarget, LaunchOptionsFingerprintExt, BrowserConfigFingerprintExt, PageFingerprintExt, and BaseCaseFingerprintExt."
---

<Badge color="blue">Layer 2: client</Badge> <Badge color="green">Pure Rust (zero BoringSSL)</Badge> <Badge color="green">no unsafe</Badge>

`seleniumbase_rs_stealth::client::apply` (`src/client/apply.rs`) attaches Layer 1 identities (`Fingerprint`, `ProfileFingerprint`, `GeneratedFingerprint`) to pure CDP (`LaunchOptions`, `sb_cdp::Page`) and WebDriver/UC (`BrowserConfig`, `BaseCase`). Import its items from `seleniumbase_rs_stealth::client` or `seleniumbase_rs_stealth::client::apply`.

```rust
use seleniumbase_rs_stealth::client::{LaunchOptionsFingerprintExt, StealthLayer, StealthScriptOptions};
use seleniumbase_rs_stealth::identity::{Fingerprint, OsType};
use seleniumbase_rs_stealth::sb_cdp::LaunchOptions;

let balanced = StealthLayer::balanced(OsType::Macos, 42);
let strict = StealthLayer::strict(OsType::Windows, 7);
let minimal = StealthLayer::minimal(OsType::Linux, 9)
    .with_script_options(&StealthScriptOptions::balanced().canvas_noise(true));

let explicit = StealthLayer::new(Fingerprint::macos_desktop());

let options = LaunchOptions::builder()
    .headless(true)
    .build()?
    .with_stealth(&balanced)?;

assert!(!explicit.launch_args().is_empty() || explicit.plan().is_some());
# Ok::<(), seleniumbase_rs_stealth::SeleniumBaseError>(())
```

---

## `StealthLayer`

`StealthLayer` bundles deduplicated Chromium launch arguments, optional CDP overrides (`StealthPlan`), and a selective 42-surface JS script bundle (`StealthScriptBundle`). `StealthLayer::default()` returns a `balanced` layer matching the host OS (`Macos`, `Linux`, or `Windows`).

### Constructors, configuration & inspectors

| Signature | Behavior |
|---|---|
| `pub fn new(fingerprint: Fingerprint) -> Self` | Builds a layer from `Fingerprint`, precomputing its `StealthPlan`, `ProfileFingerprint`, and full `StealthScriptBundle`. |
| `pub fn from_profile(profile: ProfileFingerprint) -> Self` | Wraps a flat `ProfileFingerprint` (`plan()` and `fingerprint()` are `None`). |
| `pub fn from_generated(generated: GeneratedFingerprint) -> Self` | Wraps a `GeneratedFingerprint` from `FingerprintGenerator` or `BayesianSampler`. |
| `pub fn randomized(seed: u64) -> Self` | Builds a seeded Windows persona via `randomized_for(OsType::Windows, seed)`. |
| `pub fn randomized_for(os: OsType, seed: u64) -> Self` | Generates a seeded persona for `os` with full bundle. |
| `pub fn balanced(os: OsType, seed: u64) -> Self` | Builds `randomized_for(os, seed)` filtered by `StealthScriptOptions::balanced()`. |
| `pub fn strict(os: OsType, seed: u64) -> Self` | Builds `randomized_for(os, seed)` filtered by `StealthScriptOptions::strict()`. |
| `pub fn minimal(os: OsType, seed: u64) -> Self` | Builds `randomized_for(os, seed)` filtered by `StealthScriptOptions::minimal()`. |
| `pub fn with_script_options(mut self, options: &StealthScriptOptions) -> Self` | Recompiles `bundle` using `options`. |
| `pub const fn bundle(&self) -> &StealthScriptBundle` | Returns the compiled script bundle. |
| `pub const fn plan(&self) -> Option<&StealthPlan>` | Returns precomputed CDP plan for the core fingerprint, if present. |
| `pub const fn profile(&self) -> Option<&ProfileFingerprint>` | Returns active `ProfileFingerprint`, if available. |
| `pub const fn fingerprint(&self) -> Option<&Fingerprint>` | Returns core `Fingerprint`, if available. |
| `pub fn webrtc_policy(&self) -> Option<WebRtcPolicy>` | Active WebRTC IP handling policy from profile or core fingerprint. |
| `pub fn launch_args(&self) -> Vec<String>` | Deduplicated Chromium flags (`--disable-blink-features=AutomationControlled`, `--user-agent`, `--lang`, `--window-size`, switches). |
| `pub async fn inject_script<P: ?Sized + PageScriptTarget>(&self, page: &P) -> Result<(), SeleniumBaseError>` | Evaluates/installs `self.bundle().script()` on any `PageScriptTarget`. |

---

## `StealthPlan`

`StealthPlan` computes ordered CDP protocol commands (`Page.addScriptToEvaluateOnNewDocument` init script, `Network.enable`, `safe_cdp_overrides`, and context permissions) once per `Fingerprint` without holding a transport handle.

| Signature | Return / Behavior |
|---|---|
| `pub fn new(fingerprint: &Fingerprint) -> Self` | Builds the init script (`session_script`), `Network.enable`, sorted `safe_cdp_overrides`, and optional `Browser.grantPermissions` payload (excluding `Proxy-Authorization`). |
| `pub fn init_script(&self) -> &str` | JavaScript bootstrap installed before page scripts. |
| `pub fn commands(&self) -> impl ExactSizeIterator<Item = (&str, &Value)> + '_` | All tab-scoped `(method, &Value)` pairs in execution order. |
| `pub fn overrides(&self) -> impl ExactSizeIterator<Item = (&str, &Value)> + '_` | Protocol commands after the init script (`Network.enable` followed by sorted CDP overrides). |
| `pub fn permission_grant(&self, context: Option<&str>) -> Option<Value>` | Returns `Browser.grantPermissions` parameters for `context` (`None` for the default browser context) when permissions are granted. |

---

## `PageScriptTarget` & Engine Extension Traits

### `PageScriptTarget`

Implemented for `sb_cdp::Page` via `Page.addScriptToEvaluateOnNewDocument`:

```rust
pub trait PageScriptTarget {
    fn add_init_script(
        &self,
        script: &str,
    ) -> impl Future<Output = Result<(), SeleniumBaseError>> + Send;
}
```

### `LaunchOptionsFingerprintExt` & `BrowserConfigFingerprintExt`

Attach a `Fingerprint` or `StealthLayer` before launch (caller-set `user_agent`, `lang`, `timezone`, `geolocation`, and `platform` take precedence over defaults; disallowed switches are filtered automatically):

| Trait | Type | Methods |
|---|---|---|
| `LaunchOptionsFingerprintExt` | `sb_cdp::LaunchOptions` | `fn with_fingerprint(&self, fingerprint: &Fingerprint) -> Result<LaunchOptions, SeleniumBaseError>`<br/>`fn with_stealth(&self, layer: &StealthLayer) -> Result<LaunchOptions, SeleniumBaseError>` |
| `BrowserConfigFingerprintExt` | `BrowserConfig` | `fn with_fingerprint(&self, fingerprint: &Fingerprint) -> Result<BrowserConfig, SeleniumBaseError>`<br/>`fn with_stealth(&self, layer: &StealthLayer) -> Result<BrowserConfig, SeleniumBaseError>` |

### `PageFingerprintExt` & `BaseCaseFingerprintExt`

Both `sb_cdp::Page` (pure CDP) and `BaseCase` (WebDriver/UC) implement the same 7 async methods:

- `fn apply_fingerprint(&self, fingerprint: &Fingerprint) -> impl Future<Output = Result<(), SeleniumBaseError>> + Send` — installs CDP overrides (`Page`) and/or stealth script (`BaseCase`).
- `fn apply_profile(&self, profile: &ProfileFingerprint) -> impl Future<Output = Result<(), SeleniumBaseError>> + Send` — applies valid core overrides and installs `StealthScriptBundle::from_profile`.
- `fn apply_generated(&self, generated: &GeneratedFingerprint) -> impl Future<Output = Result<(), SeleniumBaseError>> + Send` — applies `generated.fingerprint` and installs `StealthScriptBundle::from_generated`.
- `fn apply_stealth(&self, bundle: &StealthScriptBundle) -> impl Future<Output = Result<(), SeleniumBaseError>> + Send` — installs `bundle.script()`.
- `fn apply_stealth_layer(&self, layer: &StealthLayer) -> impl Future<Output = Result<(), SeleniumBaseError>> + Send` — applies `layer.fingerprint()` (on `Page`) and `layer.bundle()`.
- `fn capture_fingerprint(&self) -> impl Future<Output = Result<CapturedFingerprint, SeleniumBaseError>> + Send` — runs the identity probe and parses `CapturedFingerprint`.
- `fn compare_fingerprint(&self, expected: &Fingerprint) -> impl Future<Output = Result<FingerprintComparison, SeleniumBaseError>> + Send` — captures live page values and compares them via `expected.compare_to(...)`.
