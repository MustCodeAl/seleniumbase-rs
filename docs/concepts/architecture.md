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

## Stealth layering

| Layer | Crate | Scope |
|---|---|---|
| **Layer 0 (Engine & process)** | `seleniumbase-rs` (`undetected`, `sb_cdp::{human, webrtc}`, `browser::devtools`) | Binary patching (`ChromeBinaryPatcher`, `ChromedriverPatcher`), detached launch, minimal UC script, `CdpReactor`, Fitts's-law human input, WebRTC IP-leak shielding. See [Stealth API: core (Layer 0)](/stealth/api/core/overview). |
| **Layer 1 (Identity)** | `seleniumbase-rs-stealth` (`identity`) | Coherent `Fingerprint` profiles, Bayesian/Mimic randomization, `Spoof`, `StealthPolicy`. |
| **Layer 2 (Client JS & CDP)** | `seleniumbase-rs-stealth` (`client`) | `StealthLayer`, 34 evasion providers, extension traits for `BrowserConfig` and `LaunchOptions`. |
| **Layer 3 (Network & sessions)** | `seleniumbase-rs-stealth` (`network`, `scrape`, `session`) | TLS/HTTP2/HTTP3 wire impersonation, `HttpSession`, `CdpSession`, `HybridSession`. |

## Cargo feature matrix

`default = ["webdriver"]`, so both `BaseCase` and `sb_cdp` work out of the box. Disable default features (`default-features = false`) or depend on `seleniumbase-rs-cdp` for Pure CDP with zero `thirtyfour` or driver-downloader dependencies:

| Feature | Enables | Notable dependencies added |
|---|---|---|
| *(no default features)* | Pure CDP (`sb_cdp`), Layer 0 stealth (`undetected`), `RetryPolicy`, `prelude`, capability traits, `ErrorRemediation` | `tokio`, `tokio-tungstenite`, `reqwest`, `rustls` (`ring`), `argon2` |
| `webdriver` *(default)* | WebDriver engine (`BaseCase`, `BrowserSession`, `Element`, `drivers`, driver downloaders, `BaseCase::pure_cdp_page`) | `thirtyfour`, `http`, `bytes`, `flate2`, `tar`, `indicatif` |
| `cli` | `seleniumbase_rs::cli` helpers and Python/Playwright/Selenium IDE importers | `webdriver` |
| `testing` | `rstest` fixtures (`sb`, `sb_cdp`), reruns, time limits, failure evidence | `rstest` |
| `bdd` | Gherkin `.feature` test steps (`testing::bdd`) | `testing`, `rstest-bdd`, `rstest-bdd-macros` |
| `mcp-server` | `mcp::{cdp, driver, sb, dev}` servers over stdio and streamable HTTP | `webdriver`, `cli`, `rmcp`, `axum`, `subtle`, `secrecy` |
| `mcp-client` | `mcp::client` (`McpClient`) | `mcp-server` + `rmcp` client transports |
| `plugins` | Browser plugin hooks (`BrowserConfigBuilder::plugins`, `LaunchOptionsBuilder::plugins`) | `seleniumbase-rs-plugin` |
| `plugin-*` / `plugins-builtin` | Individual built-in plugins (`shield`, `block-resources`, `crx`, `fetcher`, `extractor`, `batcher`, `crawler`, `browser`, `imap`, `tor`) | `plugins` + `seleniumbase-rs-plugins-builtin` |
| `visual` | Structural-similarity screenshot comparison (`visual::VisualBaseline`) | `image`, `image-compare` |
| `pdf` | PDF text extraction (`api::pdf`) | `pdf-extract` |
| `turso` | Embedded Turso DB (`ResultStore`, encrypted `ProfileVault`) | `turso` |
| `gui` | Native OS mouse/keyboard and file dialogs (`Gui`) | `enigo`, `rfd` (GTK/X11 on Linux) |
| `tui` | Interactive Commander TUI (`sbrs commander`, `sbrs caseplans`, `sbrs bdd`) and split-pane `sbdb` debug TUI (`tui` at a breakpoint) | `ratatui`, `crossterm`, `cli` |
| `s3` | S3 artifact logging plugin | `object_store` (AWS), `bytes` |
| `allure` | Allure result writer (`core::allure`) | *(no extra external crates)* |
| `profiling` | Opt-in HDR latency-percentile profiling (`common::profiling`; also forwarded by `seleniumbase-rs-cdp`) | `quantum-pulse` |
| `test-util` | Scripted mock CDP browser (`Browser::new_mocked`) for browserless tests | *(no extra external crates)* |
| `full-tracing` / `tokio-console` | Timing histograms or live Tokio task console | `tracing-timing` / `console-subscriber` |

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
