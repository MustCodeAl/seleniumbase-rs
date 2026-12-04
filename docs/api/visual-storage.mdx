---
title: "Visual Regression & Turso Storage (visual, storage)"
sidebarTitle: "Visual & storage"
description: "API reference for seleniumbase_rs::visual (VisualBaseline, VisualOutcome) and seleniumbase_rs::storage (ResultStore, ProfileVault behind feature turso)."
---

<Badge color="blue">Feature: visual</Badge> <Badge color="purple">Feature: turso</Badge>

`seleniumbase_rs::visual` provides MSSIM structural-similarity screenshot comparison (no native C dependencies), and `seleniumbase_rs::storage` provides embedded Turso storage for test-run analytics and encrypted browser-profile persistence.

## Visual regression testing (`visual`)

```toml Cargo.toml
[dependencies]
seleniumbase-rs = { git = "https://github.com/MustCodeAl/seleniumbase-rs", features = ["visual"] }
```

| Item | Signature / Type | Role |
|---|---|---|
| `DEFAULT_THRESHOLD` | `pub const DEFAULT_THRESHOLD: f64 = 0.999` | Default MSSIM similarity floor (`0.0..=1.0`). |
| `DEFAULT_DIR` | `pub const DEFAULT_DIR: &str = "visual_baseline"` | Default relative directory for saved baseline PNGs. |
| `VisualBaseline::new(dir)` | `pub fn new(dir: impl Into<PathBuf>) -> Self` | Baselines under `dir` with `DEFAULT_THRESHOLD`. |
| `VisualBaseline::builder()` | `VisualBaselineBuilder` (`dir`, `threshold`, `update_baselines`, `build() -> Result<VisualBaseline>`) | Configured baseline store; `into_builder()` modifies an existing one. |
| `dir()`, `threshold()`, `baseline_path(name)` | Inspectors | Query folder, threshold, and validated `<dir>/<name>.png` path (`name` must be 1–80 ASCII letters, digits, `-`, or `_`). |
| `check(name, png)` | `pub fn check(&self, name: &str, png: &[u8]) -> Result<VisualOutcome>` | Saves first run as baseline; subsequent runs compare RGB MSSIM over 8×8 windows. Mismatches write `<name>.actual.png` and a red-highlighted `<name>.diff.png` and return `ErrorKind::AssertionFailed`. |
| `check_page(name, page)` | `pub async fn check_page(&self, name: &str, page: &dyn PageEvidence) -> Result<VisualOutcome>` | Captures a screenshot from a `BaseCase` or `sb_cdp::Page` and runs `check` on a blocking thread. |
| `VisualOutcome` | `Created { baseline }` \| `Updated { baseline }` \| `Matched { score }` *(non-exhaustive)* | Result of a passing `check` or `check_page`. |

On `BaseCase`, `sb.assert_visual_match(name)` runs `VisualBaseline` using the current run's baseline folder and `--visual-baseline` setting.

---

## Embedded database & profile vault (`storage`, feature `turso`)

```toml Cargo.toml
[dependencies]
seleniumbase-rs = { git = "https://github.com/MustCodeAl/seleniumbase-rs", features = ["turso"] }
```

### Test results history (`ResultStore`)

| Item | Signature / Type | Role |
|---|---|---|
| `ResultStore::open(path)` | `pub async fn open(path: impl AsRef<Path>) -> Result<Self>` | Opens/initializes an embedded Turso results DB (`in_memory()` for ephemeral tests). Cheap to clone. |
| `start_run(&self, info: &RunInfo)` | `Result<RunId>` | Creates a new test-run row (`RunInfo::new(label).environment(env)`). |
| `record(&self, run: RunId, result: &TestResult)` | `Result<()>` | Stores a test outcome (`record_outcome` accepts custom `Display` error types). |
| `run(id)` / `runs(limit)` | `Result<Option<RunSummary>>` / `Result<Vec<RunSummary>>` | Queries run metadata, `passed`, `failed`, `total()`, and `all_passed()`. |
| `results(run)` | `Result<Vec<TestResult>>` | Fetches all individual test results recorded in `run`. |
| `flaky_tests(runs)` | `Result<Vec<FlakyTest>>` | Finds tests that both passed and failed over the last `runs` (`name`, `attempts`, `failures`). |
| `RunId`, `RunSummary`, `RunInfo`, `FlakyTest` | Value types | `RunId::get(self) -> i64`, `RunInfo::label()`, `RunInfo::target()`. |

### Encrypted profile vault (`ProfileVault`)

`ProfileVault` encrypts JSON-serializable browser profiles and artifacts at rest in a Turso database using authenticated AES-256-GCM encryption and salted passphrase key derivation (`Zeroizing` key material).

| Method | Signature | Role |
|---|---|---|
| `open` / `in_memory` | `pub async fn open(path: impl AsRef<Path>, passphrase: &str) -> Result<Self>` | Opens or creates an encrypted vault; returns `ErrorKind::Authentication` on wrong passphrase or `ErrorKind::InvalidConfig` if empty. |
| `put` | `pub async fn put<T: Serialize>(&self, collection: &str, id: &str, value: &T) -> Result<()>` | Encrypts and upserts `value` under `(collection, id)`. |
| `get` | `pub async fn get<T: DeserializeOwned>(&self, collection: &str, id: &str) -> Result<Option<T>>` | Decrypts and deserializes a stored entry, or `None` if absent. |
| `list` | `pub async fn list<T: DeserializeOwned>(&self, collection: &str) -> Result<Vec<(String, T)>>` | Decrypts all `(id, value)` entries in `collection`. |
| `delete` | `pub async fn delete(&self, collection: &str, id: &str) -> Result<bool>` | Deletes an entry; returns `true` if a row existed. |
| `change_passphrase` | `pub async fn change_passphrase(&mut self, new_passphrase: &str) -> Result<()>` | Re-keys the vault to `new_passphrase` (preserving all entries). |
