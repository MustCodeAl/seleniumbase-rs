---
title: "Binary Patching, Process Launch & Repair"
sidebarTitle: "Patcher & processes"
description: "API reference for seleniumbase_rs::undetected::patcher, seleniumbase_rs::undetected::dprocess, and seleniumbase_rs::browser::driver_access."
---

<Badge color="blue">Layer 0: core</Badge> <Badge color="green">Pure Rust</Badge>

`seleniumbase_rs::undetected::{patcher, dprocess}` and `seleniumbase_rs::browser::driver_access` scrub automation tell strings out of `chromedriver` and cached copies of Chrome/Chromium binaries, spawn detached processes cleanly, and restore execute permissions and macOS code signatures after in-place binary edits.

Also re-exported as `seleniumbase_rs_stealth::client::{patcher, dprocess}`.

---

## Binary inspection & patching (`undetected::patcher`)

### `PatchPreset` and `EnginePatch`

`PatchPreset` (`#[non_exhaustive]`, `Clone`, `Copy`, `Debug`, `Default`, `PartialEq`, `Eq`, `Hash`, `Display`, `FromStr`) selects a standard binary-scrubbing profile:

| Variant | CLI string | Behaviour |
|---|---|---|
| `PatchPreset::Balanced` | `"balanced"` | Core `cdc_` properties, `$cdc_` prefixes, and `__webdriver` globals; writes a `.orig` backup. |
| `PatchPreset::All` *(default)* | `"all"` | Full standard driver + browser marker set with `.orig` backup. |
| `PatchPreset::Aggressive` | `"aggressive"` | Everything in `All` plus `//# sourceURL=` comments, `domAutomation`, testing brand tells, software renderer tells, extended bindings, and CLI debug flag strings. |
| `PatchPreset::ChromeBinary` | `"chrome-binary"` | Preset for patching cached Chrome/Chromium copies without modifying source binaries or creating `.orig` backups. |

Construct or customize an `EnginePatch` (`Clone`, `Debug`, `Default`, `PartialEq`, `Eq`):

| Method / function | Signature | Role |
|---|---|---|
| `PatchPreset::as_str` | `pub const fn as_str(self) -> &'static str` | Canonical lowercase preset string. |
| `PatchPreset::to_patch` | `pub fn to_patch(self) -> EnginePatch` | Expands preset into an `EnginePatch`. |
| `EnginePatch::from_preset` | `pub fn from_preset(preset: PatchPreset) -> Self` | Builds from a `PatchPreset`. |
| `EnginePatch::balanced` / `all` / `aggressive` / `no_backup` | `pub fn <name>() -> Self` | Preset constructors for `chromedriver`. |
| `EnginePatch::chrome_binary` / `headless_chrome` / `stealth_browser` | `pub fn <name>() -> Self` | Preset constructors tailored to browser executables. |
| `EnginePatch::from_rules` | `pub fn from_rules(rules: impl IntoIterator<Item = BinaryPatchRule>) -> Self` | Builds a spec containing only custom equal-length rules. |
| `EnginePatch::custom_rule` / `custom_rules` | `pub fn custom_rule(self, rule: BinaryPatchRule) -> Self` | Appends user-defined `BinaryPatchRule`s. |

---

### Custom rules (`BinaryPatchRule`)

Every custom rule enforces equal byte lengths so binary offsets, relocations, and section sizes stay intact:

| Method | Signature | Role |
|---|---|---|
| `BinaryPatchRule::try_new` | `pub fn try_new(needle: impl Into<Vec<u8>>, replacement: impl Into<Vec<u8>>) -> Result<Self, SeleniumBaseError>` | Validates non-empty equal-length byte sequences. |
| `BinaryPatchRule::ascii` | `pub fn ascii(needle: &str, replacement: &str) -> Result<Self, SeleniumBaseError>` | Equal-length UTF-8/ASCII rule. |
| `BinaryPatchRule::neutralize` | `pub fn neutralize(needle: impl AsRef<[u8]>) -> Result<Self, SeleniumBaseError>` | Overwrites `needle` with ASCII spaces (`b' '`). |
| `BinaryPatchRule::neutralize_nul` | `pub fn neutralize_nul(needle: impl AsRef<[u8]>) -> Result<Self, SeleniumBaseError>` | Overwrites `needle` with `0x00` bytes (ideal for C strings in `.rodata`). |
| `BinaryPatchRule::from_hex` | `pub fn from_hex(needle_hex: &str, replacement_hex: &str) -> Result<Self, SeleniumBaseError>` | Builds from hex strings (whitespace and `_` ignored). |
| `needle` / `replacement` | `pub fn needle(&self) -> &[u8]` / `pub fn replacement(&self) -> &[u8]` | Accesses the byte patterns. |

---

### Inspecting binaries (`BinaryMarkerReport`, `MarkerCounts`, `BinaryFormat`)

`BinaryFormat` identifies `"ELF"`, `"Mach-O"`, `"Mach-O Universal"`, `"PE"`, or `"Unknown"` via `BinaryFormat::detect(bytes: &[u8])`.

| Item | Signature | Role |
|---|---|---|
| `BinaryMarkerReport::inspect` | `pub fn inspect(path: impl AsRef<Path>) -> Result<Self, SeleniumBaseError>` | Reads and scans a file on disk, returning format, SHA-256 digest, size, and `MarkerCounts`. |
| `BinaryMarkerReport::from_bytes` | `pub fn from_bytes(path: impl AsRef<Path>, content: &[u8]) -> Self` | Scans an in-memory binary buffer without touching disk. |
| `BinaryMarkerReport::has_markers` / `has_any_markers` | `pub const fn has_markers(&self) -> bool` | True if any tracked automation tell is present (`counts.total() > 0`). |
| `BinaryMarkerReport::needs_patch` | `pub const fn needs_patch(&self) -> bool` | True when core `cdc_` or WebDriver markers remain unpatched. |
| `BinaryMarkerReport::summary` | `pub fn summary(&self) -> String` | One-line diagnostic breakdown across marker families. |

---

### Patching drivers & browser binaries

| Type / function | Key methods & signatures | Role |
|---|---|---|
| `ChromedriverPatcher<P>` | `new(path)`, `path() -> &Path`, `backup_path() -> PathBuf`, `patch(spec: EnginePatch) -> Result<()>`, `restore() -> Result<()>` | Patches `chromedriver` in place (preserving `.orig` backup on first run) and re-signs ad hoc on macOS via [`make_runnable`](#detached-process-launch--binary-repair). |
| `ChromeBinaryPatcher` | `new(source)`, `cache_dir(dir)`, `source() -> &Path`, `patched_path() -> Result<PathBuf>`, `patched_path_for(&EnginePatch) -> Result<PathBuf>`, `inspect_bundle() -> Result<Vec<BinaryMarkerReport>>`, `patch(spec) -> Result<PathBuf>`, `patch_bundle(spec) -> Result<PatchedBrowserBundle>` | Copies the Chrome binary (and companion framework/DLL on macOS/Windows) to a SHA-256 content+mtime+spec cache key and patches only the copy, leaving the system browser untouched. |
| `PatchedBrowserBundle` | `pub executable: PathBuf`, `pub companion: Option<PathBuf>` | Paths returned by `ChromeBinaryPatcher::patch_bundle`. |
| `patch_chromedriver` | `pub fn patch_chromedriver<P: AsRef<Path>>(path: P) -> Result<(), SeleniumBaseError>` | Convenience shorthand for `ChromedriverPatcher::new(path).patch(EnginePatch::all())`. |
| `patch_bytes` | `pub fn patch_bytes(content: &[u8], spec: &EnginePatch) -> (Vec<u8>, usize)` | Pure in-memory patch returning patched bytes and replacement count. |
| `find_system_chrome` | `pub fn find_system_chrome() -> Option<PathBuf>` | Checks `SB_CHROME_BIN` and standard OS install paths. |
| `find_system_chrome_with` | `pub fn find_system_chrome_with(lookup: impl Fn(&str) -> Option<String>) -> Option<PathBuf>` | Testable version accepting an environment lookup closure. |
| `engine_spoofing_args` | `pub fn engine_spoofing_args() -> Vec<String>` | Baseline Chrome flags (`--disable-blink-features=AutomationControlled`, clean defaults). |

```rust Patch a cached Chrome binary without touching the system install
use seleniumbase_rs::undetected::{ChromeBinaryPatcher, EnginePatch, find_system_chrome};
use seleniumbase_rs::Result;

fn prepare_clean_chrome() -> Result<Option<std::path::PathBuf>> {
    let Some(system_chrome) = find_system_chrome() else {
        return Ok(None);
    };
    let patcher = ChromeBinaryPatcher::new(&system_chrome);
    let patched = patcher.patch(EnginePatch::chrome_binary())?;
    Ok(Some(patched))
}
```

---

## Detached process launch & binary repair

### `undetected::dprocess`

| Function | Signature | Role |
|---|---|---|
| `find_chromedriver` | `pub fn find_chromedriver() -> Option<PathBuf>` | Locates `chromedriver` on `PATH`. |
| `start_chromedriver` | `pub fn start_chromedriver(port: u16) -> Result<Child, SeleniumBaseError>` | Spawns `chromedriver --port <port>` detached via `start_detached`. |
| `start_detached` | `pub fn start_detached<P: AsRef<Path>>(binary: P, args: &[String]) -> Result<Child, SeleniumBaseError>` | Spawns a process with null stdio in its own Unix process group (`process_group(0)`), automatically retrying once after repairing permissions/quarantine via `spawn_repairing`. |
| `kill_process` | `pub fn kill_process(child: &mut Child) -> Result<(), SeleniumBaseError>` | Terminates and reaps the spawned `Child`. |

### `browser::driver_access`

After copying, unpacking, or byte-patching a driver or browser binary, operating systems may block execution (`chmod +x` missing, macOS `com.apple.quarantine` extended attribute, or broken Mach-O code signature triggering `SIGKILL`).

| Item | Signature | Role |
|---|---|---|
| `CodeSignature` | `pub enum CodeSignature { Keep, Resign }` | `Keep` leaves existing signatures intact; `Resign` applies an ad hoc macOS `codesign` after modifying binary bytes. |
| `Repairs` | `pub struct Repairs { pub made_executable: bool, pub quarantine_removed: bool, pub signed: bool }` | Reports which OS attributes were repaired; `repairs.any() -> bool`. |
| `make_runnable` | `pub fn make_runnable(path: &Path, signature: CodeSignature) -> Result<Repairs, SeleniumBaseError>` | Adds Unix execute bits if missing, removes `com.apple.quarantine` on macOS, and re-signs if requested. |
| `killed_by_the_system` | `pub fn killed_by_the_system(status: ExitStatus) -> bool` | True when Unix terminated the process with `SIGKILL` (`signal 9`), typical of an invalid code signature on Apple Silicon. |
| `spawn_repairing` | Generic helper configuring `Command` and spawning with one automatic repair-and-retry if execution is refused. | Used internally by `start_detached` and driver managers. |
