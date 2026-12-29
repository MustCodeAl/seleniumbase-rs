# SeleniumBase Rust Port — Copilot / AI Agent Guide

Read `AGENTS.md` and `CLAUDE.md` alongside this file before making changes.

## What this project is

A Rust port of Python [SeleniumBase](https://github.com/seleniumbase/SeleniumBase) 4.60.4 (`edition = "2024"`, `rust-version = "1.101"`, MIT, not published on crates.io). It ships two browser engines in one workspace:

- **WebDriver (`BaseCase`)**: `src/browser/` and `src/api/` backed by `thirtyfour` (enabled by default via `default = ["webdriver"]`), supporting Chrome, Edge, Firefox, Safari, Brave, Opera, Vivaldi, Chromium, and W3C WebDriver BiDi (`src/firefox_bidi/`).
- **Pure CDP (`sb_cdp` / `crates/cdp`)**: `src/sb_cdp/` drives Chromium directly over CDP with no driver binary. Disable default features (`default-features = false`) or depend on `seleniumbase-rs-cdp` for zero `thirtyfour` dependencies.

Stealth fingerprinting, JS evasion providers, wire-level TLS/HTTP/2/HTTP/3 impersonation, `MitmProxy`, `HttpSession`, and `HybridSession` live in sibling [seleniumbase-rs-stealth](https://github.com/MustCodeAl/seleniumbase-rs-stealth), built solely on this crate's public API (`sb_cdp`, `undetected`). Built-in and community browser plugins live in [seleniumbase-rs-plugins](https://github.com/MustCodeAl/seleniumbase-rs-plugins).

## Quick verification commands

Use `mise` tasks and `mbx` (`~/Library/Caches/mbx`, allow `target/` symlinks; never set `CARGO_TARGET_DIR` or `RUSTC_WRAPPER`; keep `CARGO_BUILD_JOBS=2` and avoid concurrent heavy builds):

```bash
export CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
mise run unsloppy-changed   # strict static checks on uncommitted changes
mise run unsloppy-gate      # full static + build/lint/deny/shear gate (.unsloppy/receipt.json)
mise run check-docs         # docs metadata, layout trees, parity docs, changelog, and script tests
mise run mdx                # Docs7 MDX compilation and docs/docs.json navigation check
mise run gate-release       # complete release gate across all feature matrices
```

Core Cargo gate commands (when running individual checks):

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --features "mcp-server test-util testing bdd" -- -D warnings
cargo nextest run --features "mcp-server test-util testing bdd"
cargo test --doc --features "mcp-server test-util testing bdd"
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --features "mcp-server test-util testing bdd"
cargo deny --workspace check
cargo audit
```

The workspace declares `rust-version = "1.101"` and `edition = "2024"`. Keep `Cargo.toml`, `rust-toolchain.toml`, `mise.toml`, `.gitlab-ci.yml`, the `msrv` CI job, and `Dockerfile` in step when bumping the toolchain.

## Layout

| Directory / Crate | Purpose |
|---|---|
| `src/api/` | `BaseCase`, capability traits (`BrowserApi`, `ElementApi`, `AssertionApi`, `ScreenshotApi`, `CaptchaApi`), and `base_case_impls/`. |
| `src/browser/` | `BrowserConfig`, `BrowserSession`, `Element`, launcher, driver installers/downloaders, and launch options (`src/foundation/base/options/`). |
| `src/sb_cdp/` | Driverless Pure CDP engine (`Browser`, `Page`, `Locator`, `BrowserContext`, `BrowserPool`, `HarRecorder`, `HarReplayer`, `VirtualClock`, `VideoRecorder`, `JsCoverageRecorder`, `VirtualAuthenticator`, `ApiClient`, `WebVitals`, `human`, `mock`). Held to `clippy::pedantic`. |
| `src/ext/undetected/` | Publicly `crate::undetected`: Layer 0 stealth (`patcher`, `dprocess`, `reactor`, `uc`). Full stealth/evasion/wire layers live in `seleniumbase-rs-stealth`. |
| `src/firefox_bidi/` | W3C WebDriver BiDi client and event support. |
| `src/mcp/` | Embedded MCP servers (`cdp`, `driver`, `sb`, `dev`) on `rmcp`, `axum 0.8` Streamable HTTP, and `rmcp-router`, plus `mcp::client`. Held to `clippy::pedantic`. |
| `src/testing/` | Feature `testing`: `rstest` `sb` and `sb_cdp` fixtures (`Sb`, `SbCdp`); feature `bdd`: Gherkin scenarios via `rstest-bdd`. Held to `clippy::pedantic`. |
| `src/cli/` | Library half of `sbrs` (scaffolding, scripts, Python/Playwright/Puppeteer/Selenium IDE importers, plugin commands; no CLI parser). |
| `src/foundation/` | Core types re-exported at the root (`error`, `core`, `common`, `base`, `cookie`, `json`, `macros`, `resources`, `storage`). |
| `src/ext/` | `plugins` (reporting/logging), `plugin_host` (`PluginSet` resolution), and `undetected`. |
| `src/config/`, `src/utilities/`, `src/utils/` | Layered `Settings`, retry/Grid/importer helpers, selectors, shadow DOM, URLs, bundled extensions. |
| `crates/cdp/` | `seleniumbase-rs-cdp`: lean Pure CDP facade (default member, zero `thirtyfour`). |
| `crates/cli/` | `seleniumbase-rs-cli`: `sbrs`, `sbrs-mcp` (46-client installer & `audit` via `mcp-dock-lib-rs`), and `sbrs-dev` built with `usage-rs`. Generates `completions/sbrs.usage.kdl`, `man/man1/*.1`, and `docs/ecosystem/cli/reference.mdx`. |
| `crates/playwright/` | `seleniumbase-rs-playwright` (non-default member): Stealthy Playwright Mode sidecar (`PlaywrightSidecar`) via `rustwright`. |
| `crates/own-imports/` | Non-default test crate proving re-exports and generated templates compile with only `seleniumbase-rs`. |
| `docs/` | Docs7 site (`docs/docs.json` menu, built via `mise run mdx`, synced via `mise run sync-docs`) and mdBook source (`book.toml`, `docs/SUMMARY.md`). |
| `parity/` | `api.toml` and `upstream.toml` tracking Python SeleniumBase 4.60.4 parity; regenerate `docs/why-rust/parity.mdx` with `mise run parity-docs`. |
| `examples/` | Runnable examples declared in `Cargo.toml` and mirrored in `Dockerfile` (verified by `tests/offline/config_policy/dockerfile_skeleton.rs`). |

## Conventions

- **API guidelines (R1–R50)**: Follow `.agents/rules/api-guidelines.md` and `docs/design/api_guidelines_audit.mdx`. Never add `get_*` getters (`text()`, `title()`, `url()`, `attribute()`, `html()`, `cookies()`).
- **Error handling**: Return typed `crate::Result<T>` (`Result<T, SeleniumBaseError>` via `thiserror`). Zero `unwrap()`, `expect()`, `panic!()`, or `unsafe` in library code; use `#[expect(lint, reason = "...")]` instead of `#[allow]`.
- **Async runtime**: Tokio (`seleniumbase_rs::tokio` in docs, examples, and generated tests). Never hold `std::sync::Mutex` across `.await` or run blocking `std::fs` inside async code.
- **Selectors & macros**: Public methods accept `impl Into<Selector>` (`SelectorRef` for CSS, XPath, Id, LinkText, PartialLinkText). `selector!` and `sb_test!` are `#[macro_export]` at the crate root.
- **Feature flags**: `default = ["webdriver"]`. Optional features stay off by default: `cli`, `testing`, `bdd`, `mcp-server`, `mcp-client`, `plugins`, `plugins-builtin`, `plugin-*`, `pdf`, `s3`, `turso`, `tui`, `gui`, `visual`, `allure`, `profiling`, `test-util`, `full-tracing`, `tokio-console`, `error-backtrace`. (GCS/Azure cloud logging and OCR live in `seleniumbase-rs-plugins`.)
- **Generated files**:
  - After CLI changes (`crates/cli/src/sbrs.rs`): run `SB_UPDATE_COMPLETIONS=1 cargo test -p seleniumbase-rs-cli --bin sbrs usage_spec` and `... --bin sbrs-mcp man_page`.
  - After `BaseCase` / `sb_cdp` public API changes: run `SB_UPDATE_API_INDEX=1 cargo test -p seleniumbase-rs --features mcp-server api_index`.
  - After `parity/api.toml` changes: run `mise run parity-docs`.
  - After adding any `[[bin]]`, `[[bench]]`, `[[example]]`, or `[[test]]` in `Cargo.toml`: update the skeleton step in `Dockerfile`.

## Common gotchas

- All `seleniumbase-rs-plugin*` git dependencies in `Cargo.toml` must stay pinned to the exact same `rev` (`tests/offline/reporting_plugins/plugin_features.rs` fails if they diverge).
- `rand` 0.10 uses `RngExt` for `random_range`; do not switch to `rand::Rng`.
- Keep CLI dependencies (`usage-rs`, `color-eyre`, `mcp-dock-lib-rs`) strictly inside `crates/cli` (`tests/offline/config_policy/library_manifest.rs` enforces this).
- Real-Chrome tests under `tests/chrome/` are `#[ignore]`d and must run one binary at a time (`-- --ignored --test-threads=1`).

## How to add a new feature

1. Stub signatures and write failing tests first (mocked/offline unit tests under `tests/offline/` or inline `#[cfg(test)]`).
2. Implement in the appropriate `src/` module following R1–R50, with rustdoc (`# Errors` where fallible).
3. Add or update an example in `examples/` (and mirror it in `Dockerfile` if adding a new `[[example]]`).
4. Update `parity/api.toml` (if mapping a Python SeleniumBase API), docs in `docs/` (`docs/docs.json` + `docs/SUMMARY.md`), and `CHANGELOG.md`.
5. Update MCP tools in `src/mcp/` if the capability should be remotely callable.
6. Run `mise run unsloppy-changed`, `mise run check-docs`, and the relevant Cargo / `mise run gate-release` checks.
