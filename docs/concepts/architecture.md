---
title: "Architecture & ecosystem map"
sidebarTitle: "Architecture map"
description: "How seleniumbase-rs crates, browser engines, capability traits, Cargo features, plugins, and stealth layers fit together."
---

<Info>

**In short:** `seleniumbase-rs` is the core automation crate containing both browser engines (WebDriver `BaseCase` and Pure CDP `sb_cdp`), five shared capability traits, a uniform error-remediation model, and Stealth Layer 0. Everything heavier—CLI binaries, browser plugins, stealth fingerprinting/TLS impersonation, and Tauri integration—layers on top without circular dependencies.

</Info>

<Visibility for="agents">

Ground truth for AI agents (v0.14.0): Never invent `get_text`, `get_attribute`, `get_html`, `BrowserConfigExt`, `BrowserConfigStealthExt`, `on_driver_start`, or `on_driver_stop` — none exist. Use `use seleniumbase_rs::prelude::*;` for core types, all five capability traits (`BrowserApi`, `ElementApi`, `AssertionApi`, `ScreenshotApi`, `CaptchaApi`), `ErrorKind`, `ErrorRemediation`, `ResultExt`, `RetryPolicy`, and `CdpBrowser`/`Page`/`Locator`. In `docs/why-rust/parity.md`, the Python column lists upstream Python names, NOT Rust names.

</Visibility>

## Crate and dependency map

```mermaid
flowchart TD
    CORE["seleniumbase-rs (Core: BaseCase, sb_cdp, Layer 0 stealth, MCP, testing)"]
    PLUGIN_API["seleniumbase-rs-plugin (Plugin traits, ABI, WASM host contract)"]
    CLI["seleniumbase-rs-cli (sbrs, sbrs-mcp, sbrs-dev)"]
    PW["seleniumbase-rs-playwright (Playwright bridge)"]
    PLUGINS["seleniumbase-rs-plugins (Built-in & community plugins)"]
    STEALTH["seleniumbase-rs-stealth (Layers 1-3: Fingerprint, TLS/HTTP2/HTTP3, HttpSession, HybridSession)"]
    TAURI["tauri-plugin-sbrs-automation (Tauri desktop WebView bridge)"]

    CORE -- "optional feature: plugins" --> PLUGIN_API
    PLUGINS --> PLUGIN_API
    CLI --> CORE
    PW --> CORE
    STEALTH --> CORE
    TAURI --> CORE
```

- **Dependency direction is strictly one-way:** `seleniumbase-rs` never depends on `seleniumbase-rs-stealth`, `seleniumbase-rs-cli`, `seleniumbase-rs-playwright`, or `tauri-plugin-sbrs-automation`.
- **Two engines inside core:**
  - **WebDriver (`BaseCase` / `BrowserSession`):** Drives Chrome, Chromium, Edge, Firefox, Safari, IE, or a remote Selenium Grid through W3C WebDriver (with optional CDP and UC modes, or direct CDP attachment via `cdp_url` + `sb.pure_cdp_page()`).
  - **Pure CDP (`sb_cdp::Browser` / `Page` / `Locator`):** Drives Chromium-based browsers directly over a single DevTools WebSocket with no driver binary.
- **Shared cross-engine contract:** Both `BaseCase` and `sb_cdp::Page` implement the five sealed capability traits ([`BrowserApi`, `ElementApi`, `AssertionApi`, `ScreenshotApi`, `CaptchaApi`](/api/traits)), share [`Selector`](/api/crate-root), [`Cookie`](/api/crate-root), [`NetworkThrottle`](/api/crate-root), [`RetryPolicy`](/api/utilities-scenario), and [`ErrorRemediation`](/api/error-config-browser#errors-error), and are importable in one line via `use seleniumbase_rs::prelude::*;`.

## Stealth layering

| Layer | Crate | Scope |
|---|---|---|
| **Layer 0 (Engine & process)** | `seleniumbase-rs` (`undetected`, `sb_cdp::{human, webrtc}`, `browser::devtools`) | Binary patching (`ChromeBinaryPatcher`, `ChromedriverPatcher`), detached launch, minimal UC script, `CdpReactor`, Fitts's-law human input, WebRTC IP-leak shielding. See [Stealth API: core (Layer 0)](/stealth/api/core/overview). |
| **Layer 1 (Identity)** | `seleniumbase-rs-stealth` (`identity`) | Coherent `Fingerprint` profiles, Bayesian/Mimic randomization, `Spoof`, `StealthPolicy`. |
| **Layer 2 (Client JS & CDP)** | `seleniumbase-rs-stealth` (`client`) | `StealthLayer`, 34 evasion providers, extension traits for `BrowserConfig` and `LaunchOptions`. |
| **Layer 3 (Network & sessions)** | `seleniumbase-rs-stealth` (`network`, `scrape`, `session`) | TLS/HTTP2/HTTP3 wire impersonation, `HttpSession`, `CdpSession`, `HybridSession`. |

## Cargo feature matrix

Default features are empty (`default = []`). Enable only what your binary or test suite needs:

| Feature | Enables | Notable dependencies added |
|---|---|---|
| *(default)* | WebDriver (`BaseCase`), Pure CDP (`sb_cdp`), Layer 0 stealth, `RetryPolicy`, `prelude` | `thirtyfour`, `tokio`, `tokio-tungstenite`, `reqwest`, `rustls` (`ring`), `argon2` |
| `cli` | `seleniumbase_rs::cli` helpers and Python/Playwright/Selenium IDE importers | *(no extra external crates)* |
| `testing` | `rstest` fixtures (`sb`, `sb_cdp`), reruns, time limits, failure evidence | `rstest` |
| `bdd` | Gherkin `.feature` test steps (`testing::bdd`) | `testing`, `rstest-bdd`, `rstest-bdd-macros` |
| `mcp-server` | `mcp::{cdp, driver, sb, dev}` servers over stdio and streamable HTTP | `rmcp`, `axum`, `cli`, `subtle`, `secrecy` |
| `mcp-client` | `mcp::client` (`McpClient`) | `mcp-server` + `rmcp` client transports |
| `plugins` | Browser plugin hooks (`BrowserConfigBuilder::plugins`, `LaunchOptionsBuilder::plugins`) | `seleniumbase-rs-plugin` |
| `plugin-*` / `plugins-builtin` | Individual built-in plugins (`shield`, `block-resources`, `crx`, `fetcher`, `extractor`, `batcher`, `crawler`, `browser`, `imap`, `tor`) | `plugins` + `seleniumbase-rs-plugins-builtin` |
| `visual` | Structural-similarity screenshot comparison (`visual::VisualBaseline`) | `image`, `image-compare` |
| `pdf` | PDF text extraction (`api::pdf`) | `pdf-extract` |
| `turso` | Embedded Turso DB (`ResultStore`, encrypted `ProfileVault`) | `turso` |
| `gui` | Native OS mouse/keyboard and file dialogs (`Gui`) | `enigo`, `rfd` (GTK/X11 on Linux) |
| `tui` | Interactive Commander TUI (`sbrs commander`) | `ratatui`, `crossterm`, `cli` |
| `s3` | S3 artifact logging plugin | `object_store` (AWS) |
| `allure` | Allure result writer (`core::allure`) | *(no extra external crates)* |
| `test-util` | Scripted mock CDP browser (`Browser::new_mocked`) for browserless tests | *(no extra external crates)* |
| `full-tracing` / `tokio-console` | Timing histograms or live Tokio task console | `tracing-timing` / `console-subscriber` |

## Error remediation flow

Every fallible API returns `Result<T, SeleniumBaseError>`. Call `error.remediation()` (which unwraps `ErrorKind::Context` chains to the root failure) to decide how to recover:

- `ErrorRemediation::Retry` (`is_retryable() == true`) — transient timeout, stale/uninteractable element, network/download/navigation hiccup: retry with [`RetryPolicy`](/api/utilities-scenario).
- `ErrorRemediation::RestartSession` — disconnected or unstarted browser: open a fresh session or reconnect.
- `ErrorRemediation::SolveChallenge` — `ErrorKind::Captcha`: invoke [`CaptchaApi::solve_captcha`](/api/traits#captchaapi) or your challenge handler before retrying.
- `ErrorRemediation::FixInput` — invalid selector, config, parse error, unsupported mode, or strict-mode violation: fail fast.
- `ErrorRemediation::Terminal` — assertion failure, missing element after wait, auth/IO/database/plugin failure.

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
