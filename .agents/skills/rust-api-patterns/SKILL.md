---
name: rust-api-patterns
description: Project-native Rust API design, error handling, hygiene, and Rust 1.100 performance patterns for seleniumbase-rs grounded in .agents/rules/api-guidelines.md (R1-R50) and docs/design/api_guidelines_audit.mdx.
---

# Rust API Patterns (`seleniumbase-rs`)

Use this skill when adding, modifying, or reviewing Rust code in `seleniumbase-rs` and its companion crates. Every pattern below is grounded in `.agents/rules/api-guidelines.md` (R1-R50), `docs/design/api_guidelines_audit.mdx`, and `AGENTS.md`.

## 1. Naming, Constructors, Builders, and Python Parity (R1-R6)

- **No `get_` getters (R3):** Drop Python's `get_` prefix on public getters (`text()`, `title()`, `current_url()`, `cookies()`, `attribute()`, `value()`, `browser_config()`). Keep Python names searchable via `parity/api.toml` and `src/utilities/python_importer/`.
  - Accessors: `foo(&self) -> &T`, `foo_mut(&mut self) -> &mut T`.
  - Mutators: `set_foo(&mut self, value: T)`, `take_foo(&mut self) -> Option<T>`, `replace_foo(&mut self, value: T) -> T`.
- **Conversion prefixes (R2):**
  - `as_` for cheap borrowed views (`Browser::as_str`, `as_webdriver_element`).
  - `to_` for allocating or costly conversions.
  - `into_` for consuming conversions (`into_webdriver_element`).
- **Clear names without cryptic abbreviations (R1):** Prefer `verb_noun`, at most two short words, no module-name prefixes, and only widely understood abbreviations (`Fn`, `Ip`, `Css`, `Cdp`, `Url`; avoid `rec`, `ws`).
- **Constructors (R4):** Use `new`, `new_with_*`, fallible `try_new(...) -> Result<Self, SeleniumBaseError>`, and `from_*` paired with `From` where applicable. Options structs implement `Default`.
- **Builders (R5, R34):** Expose a dedicated `*Builder` type (`BrowserConfigBuilder`, `LaunchOptionsBuilder`, `RunSettingsBuilder`):
  - Name setters after the field, taking and returning `self` (`headless(mut self, value: bool) -> Self`). Never prefix builder setters with `with_`; reserve `with_*` for constructors.
  - Validate invariants in `.build() -> Result<T, SeleniumBaseError>` (or infallible `build(self) -> T` only when no invalid state is representable).
  - Use consuming typestate transitions when a lifecycle has strict ordering constraints.

```rust
let config = BrowserConfig::builder()
    .headless(true)
    .mode(DriverMode::Cdp)
    .build()?;
```

- **Flexible borrowed/generic parameters (R6):**
  - Library boundaries accept `&str`, `&[T]`, `Option<&T>`, `impl AsRef<Path>`, and `impl Into<Selector>` or `impl Into<String>` where call sites benefit.
  - Delegate generic outer wrappers immediately to a non-generic inner function to avoid monomorphization bloat.
  - Never accept `&Vec<T>`, `&String`, `&Box<T>`, or `&Option<T>`.

## 2. Types, Traits, Sealed Contracts, and Docs (R7-R13, R18-R20)

- **Strong domain types (R7):** Replace ambiguous `bool` flags and raw `String` selectors with enums or newtypes (`Browser`, `DriverMode`, `Selector`, `PauseKind`, `CookieExpiry`). Use named struct fields instead of tuples.
- **Standard derives and traits (R9-R10):**
  - Derive `Debug`, `Clone`, `Default`, `PartialEq`, `Eq`, `Hash` (for key types), and `serde::{Serialize, Deserialize}` (for persisted types).
  - Implement standard traits (`Display`, `FromStr`, `From`, `IntoIterator`) instead of ad-hoc look-alike methods.
  - Public handles and values must stay `Send + Sync` (pinned by `tests/offline/send_sync.rs` and `tests/contract_send_sync.rs`).
  - Redact passwords, bearer tokens, proxy credentials, and cookie values in manual `Debug` impls.
- **Sealed traits and closed-set enums (R11-R12, R36-R39):**
  - Seal cross-engine traits not meant for downstream implementation (`BrowserApi`, `ElementApi`, `AssertionApi`, `ScreenshotApi`, `CaptchaApi`).
  - Never implement `Deref` or `DerefMut` to emulate inheritance on wrappers (`Session<S>`, `MasterQA`, `SbCase`, `SbCdpCase`).
  - Prefer generics and closed-enum `match` over `dyn Trait` or visitor traits; keep `dyn` only for explicit test/transport seams (such as `CdpTransport`).
  - Prefer native `async fn` / `impl Future + Send` in traits unless dyn compatibility is required; prefer channels (`tokio::sync::mpsc`) over callback lists.
- **Forward compatibility (R13):**
  - Keep struct fields private or mark extensible structs and enums `#[non_exhaustive]`.
  - Keep `..Default::default()` configuration structs (`Settings`, `BrowserSettings`, `ProxyConfig`) exhaustive with `Default`.
  - Keep Cargo features strictly additive.
- **Documentation and macros (R18-R20):**
  - Document every public module (`//!`), type, enum variant, struct field, and function (`missing_docs` is enforced on `src/lib.rs`).
  - Every public fallible function must include an `# Errors` section (`clippy::missing_errors_doc`); document `# Panics` if a panic is ever possible.
  - Describe current Rust behavior, constraints, and units rather than restating the identifier name or narrating edit history.
  - Prefer functions over macros; export macros only when a function cannot express the pattern (`selector!`, `sb_test!`).

## 3. Error Handling and Panic Discipline (R14-R16, R40)

- **Canonical typed error (R14):** Return `Result<T, SeleniumBaseError>` (alias `crate::error::Result<T>`), using `thiserror` and structured `ErrorKind` variants.
  - Preserve underlying causes via `#[source]` or `.with_source(err)` instead of flattening errors into strings.
  - Never expose `Result<_, String>` or `Box<dyn std::error::Error>` in public `src/` signatures.
  - Use `Option<T>` when absence has a single obvious meaning.

```rust
/// Loads settings from `path`.
///
/// # Errors
///
/// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if reading `path` fails,
/// or [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if parsing fails.
pub fn load_from_path(path: impl AsRef<Path>) -> Result<Settings, SeleniumBaseError> {
    load_from_path_inner(path.as_ref())
}
```

- **Zero panics in production `src/` (R15):**
  - Never call `.unwrap()`, `.expect()`, or unchecked indexing in production `src/` (`clippy::unwrap_used` and `clippy::expect_used` are warned at the crate root). Tests may use `.unwrap()` / `.expect()`.
  - Propagate errors with `?`, use `.get(...)` for slice indexing, and use `TryFrom` / `checked_*` / `saturating_*` instead of lossy `as` casts or overflowing arithmetic (R44-R45).
- **No hidden recovery or swallowed errors (R16, R40):**
  - Never call `catch_unwind` or `PoisonError::into_inner` directly (`clippy.toml` disallows them; lock poison handling is isolated to `common::poison::locked`).
  - Never discard a `Result` with `let _ = ...` or `.ok()` without logging or explicitly handling the expected error variant (such as `ErrorKind::NotFound`).

## 4. Safety, Lints, Modules, and Resource Hygiene (R17, R21-R33, R46-R47)

- **Zero `unsafe` in library code (R17):** Production `src/` and workspace library crates must contain zero `unsafe` blocks. Any test-only `unsafe` block requires a `// SAFETY:` comment.
- **Explicit lint overrides (R24):** Prefer `#[expect(lint_name, reason = "...")]` over `#[allow(...)]`. Never add an unreasoned `#[allow(...)]` in production `src/`, never create `deslopfy-baseline.toml`, and never insert `deslopfy:allow`, `deslop-please:allow`, or `lint-allow` markers.
- **Module and import hygiene (R21):**
  - Never use wildcard glob imports (`use foo::*;`) or glob re-exports in production `src/` outside `#[cfg(test)]` and `src/prelude.rs`.
  - Keep one canonical path per public item; use `#[doc(inline)]` on root re-exports in `src/lib.rs`.
- **Logging and process control (R25, R26, R33):**
  - Emit diagnostics with `tracing::{debug, info, warn, error}` rather than `println!` / `eprintln!` in library code.
  - Inject environment variables, paths, and filesystem/clock dependencies through helper arguments (`*_with` / `*_in`) so library logic is unit-testable offline.
  - Never call `std::process::exit` in library `src/` (outside `src/cli/`). Return `Result` and let the CLI binary decide the exit status.
- **No leaks, no uninitialized memory, clean RAII (R27, R28, R35, R46, R47):**
  - Never use `mem::forget`, `ManuallyDrop`, `MaybeUninit`, or `Box::leak` in production `src/`.
  - Keep `Arc`, `Rc`, and `Box<dyn Trait>` out of public signatures; expose cheap `Clone` handles instead.
  - `Drop` implementations must not block a Tokio runtime worker (offload blocking child reaps via `spawn_blocking` when a runtime is active) and must not fail silently.
  - Wipe secrets and credentials explicitly with `zeroize::Zeroizing` or `secrecy::SecretString` rather than relying on `Drop` alone.

## 5. Rust 1.100 Performance Patterns (Safe, Zero-`unsafe`)

- **Stable `std::alloc::Allocator` scratch arenas (`stack-allocator`):**
  - Rust 1.100 supports stable `std::alloc::Allocator` (`Vec::new_in`, `Box::new_in`) with zero `#![feature(...)]`.
  - Because `Allocator` is an `unsafe trait`, never write a custom `unsafe impl Allocator` inside `src/`. Use safe stack/bump allocators from `stack-allocator` (`HybridAllocator<N, Global>`, `BumpAllocator<N, Global>`, `StackAllocator<N>`) for short-lived scratch buffers in parsers, selector rewriters, and protocol encoders.
- **Zero-copy borrowing with `Cow<'_, str>`:** Return `Cow::Borrowed` on the common fast path (already-escaped selectors, normalized strings, static templates) and allocate `Cow::Owned` only when transformation is required.
- **Preallocate and avoid intermediate collections:** Size `Vec::with_capacity` and `String::with_capacity` from known upper bounds, reuse buffers across loop iterations (`buf.clear()`), and prefer single-pass iterator adapters over chained `.collect::<Vec<_>>()` allocations (R8, R41).
- **Avoid blocking inside async functions:** Never call `std::fs::*`, `Path::exists`/`is_file`/`is_dir`, or `std::thread::sleep` directly in `async fn`; use `tokio::fs`, `tokio::time`, or `tokio::task::spawn_blocking`.

## 6. Verification Checklist

Run Cargo with `CARGO_BUILD_JOBS=1 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0`, never run two heavy Cargo commands concurrently, and never set `CARGO_TARGET_DIR` or `RUSTC_WRAPPER`:

```bash
rtk cargo fmt --all -- --check
rtk cargo clippy --all-targets --features "mcp-server test-util testing bdd" -- -D warnings
rtk cargo nextest run --features "mcp-server test-util testing bdd"
rtk cargo test --doc --features "mcp-server test-util testing bdd"
RUSTDOCFLAGS="-D warnings" rtk cargo doc --no-deps --features "mcp-server test-util testing bdd"
rtk cargo run --manifest-path tools/deslopfy/Cargo.toml -- --check
rtk cargo deny --all-features --workspace check
```

When changing public APIs or CLI flags:
- `BaseCase` / `sb_cdp` public APIs: `SB_UPDATE_API_INDEX=1 rtk cargo test -p seleniumbase-rs --features mcp-server api_index`
- `parity/api.toml`: regenerate `docs/why-rust/parity.mdx` via `rtk mise run parity-docs`
- `crates/cli/src/sbrs.rs`: regenerate completions and man pages via `SB_UPDATE_COMPLETIONS=1 rtk cargo test -p seleniumbase-rs-cli --bin sbrs usage_spec` and `... --bin sbrs-mcp man_page`
