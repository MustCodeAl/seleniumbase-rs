---
title: "Architecture & ecosystem map"
sidebarTitle: "Architecture map"
description: "How seleniumbase-rs crates, browser engines, capability traits, Cargo features, plugins, and stealth layers fit together."
---

<Info>

**In short:** `seleniumbase-rs` is the core automation crate containing both browser engines (WebDriver `BaseCase` behind the default `webdriver` feature, and driverless Pure CDP `sb_cdp`), five shared capability traits, a uniform error-remediation model, and Stealth Layer 0. Consumers that want only Pure CDP with zero `thirtyfour` or driver-downloader dependencies can disable default features (`default-features = false`) or depend on `seleniumbase-rs-cdp`. Heavier tooling (CLI binaries, browser plugins, stealth fingerprinting/TLS impersonation, and Tauri integration) layers on top without circular dependencies.

</Info>

<Visibility for="agents">

Ground truth for AI agents (v0.15.0): never invent `get_text`, `get_attribute`, `get_html`, `BrowserConfigExt`, `BrowserConfigStealthExt`, `on_driver_start`, or `on_driver_stop`, because none exist. `default = ["webdriver"]` enables both `BaseCase` and `sb_cdp`; use `default-features = false` or `seleniumbase-rs-cdp` (`crates/cdp`) for Pure CDP with zero `thirtyfour` or driver downloaders. Use `use seleniumbase_rs::prelude::*;` (or `use seleniumbase_rs_cdp::prelude::*;`) for core types, all five capability traits (`BrowserApi`, `ElementApi`, `AssertionApi`, `ScreenshotApi`, `CaptchaApi`), `ErrorKind`, `ErrorRemediation`, `ResultExt`, `RetryPolicy`, and `CdpBrowser`/`Page`/`Locator`. In `docs/why-rust/parity.md`, the `Python SeleniumBase (upstream)` column lists upstream Python names, not Rust names.

</Visibility>

## Crate and dependency map

```mermaid
flowchart TD
    CORE["seleniumbase-rs (Core: BaseCase [default webdriver], sb_cdp, Layer 0 stealth, MCP, testing)"]
    CDP["seleniumbase-rs-cdp (Lean Pure CDP facade, default-features = false)"]
    PLUGIN_API["seleniumbase-rs-plugin (Plugin traits, ABI, WASM host contract)"]
    CLI["seleniumbase-rs-cli (sbrs, sbrs-mcp, sbrs-dev)"]
    PW["seleniumbase-rs-playwright (Playwright bridge)"]
    PLUGINS["seleniumbase-rs-plugins (Built-in & community plugins)"]
    STEALTH["seleniumbase-rs-stealth (Layers 1-3: Fingerprint, TLS/HTTP2/HTTP3, HttpSession, HybridSession)"]
    TAURI["tauri-plugin-sbrs-automation (Tauri desktop WebView bridge)"]

    CORE -- "optional feature: plugins" --> PLUGIN_API
    CDP --> CORE
    PLUGINS --> PLUGIN_API
    CLI --> CORE
    PW --> CORE
    STEALTH --> CORE
    TAURI --> CORE
```

- **Dependency direction is strictly one-way:** `seleniumbase-rs` never depends on `seleniumbase-rs-cdp`, `seleniumbase-rs-stealth`, `seleniumbase-rs-cli`, `seleniumbase-rs-playwright`, or `tauri-plugin-sbrs-automation`.
- **Two engines inside core:**
  - **WebDriver (`BaseCase` / `BrowserSession`, default feature `webdriver`):** Drives Chrome, Chromium, Edge, Firefox, Safari, IE, or a remote Selenium Grid through W3C WebDriver (with optional CDP and UC modes, or direct CDP attachment via `cdp_url` + `sb.pure_cdp_page()`).
  - **Pure CDP (`sb_cdp::Browser` / `Page` / `Locator`):** Drives Chromium-based browsers directly over a single DevTools WebSocket with no driver binary. Compiles with zero `thirtyfour` or driver downloaders via `seleniumbase-rs = { ..., default-features = false }` or the `seleniumbase-rs-cdp` crate (`crates/cdp`).
- **Workspace tooling (`tools/diagrams`):** Standalone native Rust Mermaid diagram validator and SVG renderer built on `sebastian` (`cargo run --manifest-path tools/diagrams/Cargo.toml -- --check README.md docs`, or `--render <input.md> <out-dir>`), requiring neither Node nor headless Chrome.
- **Shared cross-engine contract:** Both `BaseCase` and `sb_cdp::Page` implement the five sealed capability traits ([`BrowserApi`, `ElementApi`, `AssertionApi`, `ScreenshotApi`, `CaptchaApi`](/api/traits)), share [`Selector`](/api/crate-root), [`Cookie`](/api/crate-root), [`NetworkThrottle`](/api/crate-root), [`RetryPolicy`](/api/utilities-scenario), and [`ErrorRemediation`](/api/error-config-browser#errors-error), and are importable in one line via `use seleniumbase_rs::prelude::*;`.

### Workspace crates

{/* auto-sync:START workspace-crates */}
| Crate | Path | Version | Binaries | Role |
| --- | --- | --- | --- | --- |
| `seleniumbase-rs` | `.` | `0.15.0` | *(library)* | Rust browser automation framework with a driverless Pure CDP engine, WebDriver BaseCase API, Layer 0 stealth, and MCP servers. |
| `seleniumbase-rs-cdp` | `crates/cdp` | `0.15.0` | *(library)* | Lean pure-CDP browser automation engine from seleniumbase-rs with no WebDriver or driver-binary dependency. |
| `seleniumbase-rs-cli` *(workspace-only)* | `crates/cli` | `0.15.0` | `sbrs`, `sbrs-mcp`, `sbrs-dev` | The sbrs command line and the sbrs-mcp MCP server of seleniumbase-rs. |
| `seleniumbase-rs-own-imports` *(workspace-only)* | `crates/own-imports` | `0.15.0` | *(library)* | Tests that compile with only seleniumbase-rs imported: the proof that its re-exports work. |
| `seleniumbase-rs-playwright` *(workspace-only)* | `crates/playwright` | `0.15.0` | *(library)* | Stealthy Playwright Mode for seleniumbase-rs: rustwright attached to a stealthy CDP browser. |
{/* auto-sync:END workspace-crates */}

## Stealth layering

| Layer | Crate | Scope |
|---|---|---|
| **Layer 0 (Engine & process)** | `seleniumbase-rs` (`undetected`, `sb_cdp::{human, webrtc}`, `browser::devtools`) | Binary patching (`ChromeBinaryPatcher`, `ChromedriverPatcher`), detached launch, minimal UC script, `CdpReactor`, Fitts's-law human input, WebRTC IP-leak shielding. See [Stealth API: core (Layer 0)](/stealth/api/core/overview). |
| **Layer 1 (Identity)** | `seleniumbase-rs-stealth` (`identity`) | Coherent `Fingerprint` profiles, Bayesian/Mimic randomization, `Spoof`, `StealthPolicy`. |
| **Layer 2 (Client JS & CDP)** | `seleniumbase-rs-stealth` (`client`) | `StealthLayer`, 34 evasion providers, extension traits for `BrowserConfig` and `LaunchOptions`. |
| **Layer 3 (Network & sessions)** | `seleniumbase-rs-stealth` (`network`, `scrape`, `session`) | TLS/HTTP2/HTTP3 wire impersonation, `HttpSession`, `CdpSession`, `HybridSession`. |

## Cargo feature matrix

`default = ["webdriver"]`, so both `BaseCase` and `sb_cdp` work out of the box. Disable default features (`default-features = false`) or depend on `seleniumbase-rs-cdp` for Pure CDP with zero `thirtyfour` or driver-downloader dependencies:

{/* auto-sync:START feature-matrix */}
| Feature | Enables / dependencies | Description |
| --- | --- | --- |
| `webdriver` *(default)* | `dep:thirtyfour`, `dep:http`, `dep:bytes`, `dep:flate2`, `dep:tar`, `dep:indicatif` | WebDriver engine (`BaseCase`, `BrowserSession`, `Element`, `drivers`, driver downloaders, and `thirtyfour`). Pure CDP (`sb_cdp`) and Layer 0 stealth compile without it. |
| `cli` | `webdriver` | The library half of the `sbrs` command line (`seleniumbase_rs::cli`: scaffolding, the scripts and their reports, plugin management). Off by default, so a crate that only drives a browser does not compile it; `crates/cli`, `mcp-server` and `tui` turn it on. |
| `tui` | `dep:ratatui`, `dep:crossterm`, `cli` | Interactive Commander TUI (`sbrs commander`). |
| `gui` | `dep:enigo`, `dep:rfd` | Native OS dialogs and GUI automation (enigo/rfd). |
| `full-tracing` | `dep:tracing-timing` | Extra tracing integrations (timing histograms, actix actor instrumentation). |
| `tokio-console` | `dep:console-subscriber`, `tokio/tracing` | Serves tokio-console (https://github.com/tokio-rs/console). Build with RUSTFLAGS="--cfg tokio_unstable"; never on by default. |
| `error-backtrace` | *(no extra dependencies)* | Capture a backtrace for every SeleniumBaseError (useful for debugging). |
| `s3` | `dep:object_store`, `object_store/aws`, `dep:bytes` | Uploads screenshots and artifacts to Amazon S3 (`object_store`). |
| `mcp-server` | `webdriver`, `dep:rmcp`, `dep:axum`, `cli`, `dep:subtle`, `dep:secrecy` | Enables `webdriver`, `rmcp`, `axum`, `cli`, `subtle`, `secrecy`. |
| `mcp-client` | `mcp-server`, `rmcp/client`, `rmcp/transport-child-process`, `rmcp/transport-streamable-http-client-reqwest` | `mcp::client`: an MCP client (`McpClient`) for the servers of this crate and any other one, over a child process's stdio or streamable HTTP. `sbrs-mcp tools\|call\|...` is built on it. The first two of rmcp's features are the client and the child process; the third is the HTTP client on the reqwest of this crate (its TLS provider is the one `install_tls_provider` sets). |
| `test-util` | *(no extra dependencies)* | Scripted mock browser for testing code that drives pages without Chrome. |
| `turso` | `dep:turso` | Embedded Turso database: `ResultStore` (test-run reporting, `sbrs report`) and `ProfileVault` (encrypted browser-profile storage). |
| `plugins`, `plugin-*`, `plugins-builtin` | `dep:seleniumbase-rs-plugin` | Browser plugins (ADR 004) for both engines: `LaunchOptionsBuilder::plugins` (pure CDP) and `BrowserConfigBuilder::plugins` (WebDriver), with hooks at launch, connect, every new tab or window and close. The API is re-exported as `seleniumbase_rs::plugin_api`. Individual built-ins: `plugin-shield`, `plugin-block-resources`, `plugin-crx`, `plugin-fetcher`, `plugin-extractor`, `plugin-batcher`, `plugin-crawler`, `plugin-browser`, `plugin-json-capture`, `plugin-proxy-health`, `plugin-response-cache`, `plugin-imap`, `plugin-tor`; `plugins-builtin` enables all of them. |
| `visual` | `dep:image-compare`, `dep:image` | Visual regression testing (`visual::VisualBaseline`, `BaseCase::assert_visual_match`): screenshots compared with a saved baseline by structural similarity, with a diff image on a mismatch. Pure Rust. |
| `pdf` | `dep:pdf-extract` | PDF text extraction: the module `api::pdf`, `BaseCase::get_pdf_text` and `assert_pdf_text`, and `sbrs pdf-text` / `assert-pdf-text`. It is optional because pdf-extract (lopdf, fonts, ciphers) is 34 of the crates of a default build. |
| `testing` | `dep:rstest` | Test fixtures for `cargo test`: `testing::{sb, sb_cdp}` (rstest), the per-test lifecycle that reads the run configuration (reruns, time limit, evidence on failure, debug prompts) and the test id. See `docs/tutorials/writing_tests.md`. |
| `bdd` | `testing`, `dep:rstest-bdd`, `dep:rstest-bdd-macros` | Gherkin features as cargo tests (rstest-bdd; replaces the removed `behave` module): `testing::bdd::{sb, sb_cdp, SbCase, SbCdpCase}`. The crates are optional and the macros' own dependency tree (i18n, rust-embed, gherkin) comes with them. The harness crates are not used: an async step cannot run on that path. |
| `allure` | *(no extra dependencies)* | Allure results (`core::allure`, `SB_ALLURE_DIR`). The feature has no dependency on purpose: the results are written with serde, and allure-rust-commons would add a crate for a sink that is told the duration of each test afterwards (its facade stamps the time of its own calls). |
| `profiling` | `dep:quantum-pulse` | Opt-in HDR latency-percentile profiling (`common::profiling`) backed by `quantum-pulse`. Off by default: zero dependencies and zero runtime cost when disabled. |
| `mcp-tokensave` | `mcp-server` | Optional TokenSave CLI bridge (`tokensave_query` on `seleniumbase-dev`) when `tokensave` is on PATH. |
{/* auto-sync:END feature-matrix */}

## Error remediation flow

Every fallible API returns `Result<T, SeleniumBaseError>`. Call `error.remediation()` (which unwraps `ErrorKind::Context` chains to the root failure) to decide how to recover:

- `ErrorRemediation::Retry` (`is_retryable() == true`): transient timeout, stale/uninteractable element, or network/download/navigation hiccup; retry with [`RetryPolicy`](/api/utilities-scenario).
- `ErrorRemediation::RestartSession`: disconnected or unstarted browser; open a fresh session or reconnect.
- `ErrorRemediation::SolveChallenge`: `ErrorKind::Captcha`; invoke [`CaptchaApi::solve_captcha`](/api/traits#captchaapi) or your challenge handler before retrying.
- `ErrorRemediation::FixInput`: invalid selector, config, parse error, unsupported mode, or strict-mode violation; fail fast.
- `ErrorRemediation::Terminal`: assertion failure, missing element after wait, or auth/IO/database/plugin failure.

## Where to go next

<Columns cols={2}>

<Card title="WebDriver vs Pure CDP" icon="code-compare" color="#1a85d4" href="/concepts/webdriver#choosing-webdriver-basecase-vs-pure-cdp-sb_cdp">
  Side-by-side method and capability comparison between BaseCase and sb_cdp.
</Card>

<Card title="Capability traits" icon="layer-group" color="#199f43" href="/api/traits">
  BrowserApi, ElementApi, AssertionApi, ScreenshotApi, and CaptchaApi.
</Card>

<Card title="Crate root & prelude" icon="box-open" color="#a631be" href="/api/crate-root">
  Every re-exported type, prelude import, and error helper.
</Card>

<Card title="Plugins architecture" icon="plug" color="#693acf" href="/plugins/architecture">
  Plugin hooks, lifecycle ordering, and authoring your own crate.
</Card>

</Columns>
