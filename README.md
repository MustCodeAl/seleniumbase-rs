<div align="center">

# SeleniumBaseRust

**Browser automation and testing in Rust, built on the SeleniumBase API and a driverless Pure CDP engine.**

[![Release](https://img.shields.io/github/v/release/MustCodeAl/seleniumbase-rs?label=release)](https://github.com/MustCodeAl/seleniumbase-rs/releases)
[![Rust 1.100](https://img.shields.io/badge/rust-1.100-orange?logo=rust)](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/rust-toolchain.toml)
[![Docs](https://img.shields.io/badge/docs-docs7.io-1a85d4)](https://mustcodeal-seleniumbase-rs.docs7.io)
[![Parity](https://img.shields.io/badge/SeleniumBase%204.60.4-parity-199f43)](https://mustcodeal-seleniumbase-rs.docs7.io/why-rust/parity)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/LICENSE)

[Quick start](#quick-start) · [Install](#installation) · [CLI](#cli-and-test-importers) · [MCP & AI agents](#ai-agents-and-mcp) · [Docs](https://mustcodeal-seleniumbase-rs.docs7.io) · [Status](#project-status)

</div>

`seleniumbase-rs` brings Python SeleniumBase to Rust. You get two browser engines under one roof, and you pick whichever fits the job:

- **Pure CDP (`sb_cdp` / `seleniumbase-rs-cdp`)** talks to Chromium directly over a single WebSocket with no `chromedriver` binary, sub-millisecond DOM reads, ~8.7 MiB of driving-process RAM, and an offline mock browser for fast unit tests.
- **`BaseCase` (WebDriver)** gives you the classic SeleniumBase workflow across Chrome, Edge, Firefox, Safari, Brave, and Selenium Grid, plus Undetected-Chrome (`DriverMode::Uc`) and driverless Firefox BiDi.

Both engines share five capability traits (`BrowserApi`, `ElementApi`, `AssertionApi`, `ScreenshotApi`, `CaptchaApi`) and re-export `tokio`, `json`, and `testing`, so one dependency in `Cargo.toml` is enough to start writing tests.

## Quick start

### Drive Chrome directly with Pure CDP (no driver binary)

```rust
use seleniumbase_rs::prelude::*;

#[tokio::main]
async fn main() -> Result<()> {
    run_cdp_test(LaunchOptions::default(), async |page| {
        page.goto("https://seleniumbase.io/simple/login").await?;
        page.locator("#username").fill("demo_user").await?;
        page.locator("#log-in").click().await?;
        page.locator("h1").expect().to_contain_text("Welcome").await
    })
    .await
}
```

### Drive WebDriver `BaseCase` (with UC mode)

```rust
use seleniumbase_rs::{BaseCase, BrowserConfig, DriverMode, Result, tokio};

#[tokio::main]
async fn main() -> Result<()> {
    let config = BrowserConfig::builder()
        .mode(DriverMode::Uc)
        .headless(true)
        .build()?;
    let mut sb = BaseCase::new(config).await?;
    sb.open("https://seleniumbase.io").await?;
    sb.assert_title_contains("SeleniumBase").await?;
    sb.quit().await
}
```

## Installation

### Library

Add the crate from GitHub with a release tag (not yet on crates.io). Building requires Rust `1.100` and a system C compiler ([platform prerequisites](https://mustcodeal-seleniumbase-rs.docs7.io/guides/get-started/building#what-you-need)):

```toml
[dependencies]
# Both BaseCase (WebDriver) and Pure CDP (sb_cdp)
seleniumbase-rs = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.18.1" }
```

If you only want Pure CDP and do not want to compile `thirtyfour` or driver downloaders, depend on the lean facade crate instead:

```toml
[dependencies]
seleniumbase-rs-cdp = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.18.1" }
```

### CLI (`sbrs`, `sbrs-mcp`, `sbrs-dev`)

On macOS and Linux, Homebrew installs all three binaries along with shell completions:

```bash
brew install mustcodeal/tap/sbrs
```

Or build from GitHub with Cargo ([prebuilt archives, `cargo binstall`, and `mise`](https://mustcodeal-seleniumbase-rs.docs7.io/guides/get-started/building#install-without-a-checkout) are available too):

```bash
cargo install --git https://github.com/MustCodeAl/seleniumbase-rs --tag v0.18.1 seleniumbase-rs-cli --locked
```

## Pick the crate you need

| Crate | When to use it |
| --- | --- |
| `seleniumbase-rs` | You want `BaseCase` (WebDriver), multi-browser support, or optional `testing` / `bdd` / `mcp-server` / `plugins` features alongside `sb_cdp`. |
| `seleniumbase-rs-cdp` | You only drive Chromium over Pure CDP and want the smallest dependency tree (`default-features = false`). |
| `seleniumbase-rs-cli` | You want the `sbrs` CLI, the `sbrs-mcp` MCP server, or `sbrs-dev` plugin scaffolding without adding CLI parsers to your library build. |
| `seleniumbase-rs-playwright` | You want Stealthy Playwright Mode: native Rust `rustwright` attached to the same tab as a stealthy `sb_cdp::Page` or UC `BaseCase` (no Node.js). |

## What comes in the box

| Area | Highlights |
| --- | --- |
| **Locators & DOM** | Auto-waiting CSS/XPath/role/text locators, Shadow DOM piercing (`host::shadow inner`), frames, alerts, file uploads, and cookies. |
| **Network & diagnostics** | Request interception, HAR recording and replay, trace viewer, JS coverage, Web Vitals budgets, WCAG `axe-core` audits, and virtual clock. |
| **Offline testing** | `Browser::new_mocked()` (`test-util` feature) lets you test browser automation logic in milliseconds without launching Chrome. |
| **Test frameworks** | `rstest` fixtures (`sb`, `sb_cdp`), Gherkin `.feature` runners (`bdd`), SSIM screenshot diffs (`visual`), PDF assertions (`pdf`), and JUnit/HTML/Allure reports. |
| **Stealth** | Core includes UC mode, binary patching, WebRTC leak guards, and humanized input. Full fingerprint spoofing and TLS/HTTP2/HTTP3 impersonation live in [seleniumbase-rs-stealth](https://github.com/MustCodeAl/seleniumbase-rs-stealth). |

## CLI and test importers

`sbrs` handles quick browser checks, driver management, interactive recording, and migrating existing test suites into idiomatic Rust:

```bash
# Environment check and quick headless smoke test
sbrs doctor
sbrs --headless smoke https://seleniumbase.io --title-contains SeleniumBase

# Record live browser actions into a Rust test, then replay
sbrs mkrec login_test.rs --url https://seleniumbase.io/demo_page
sbrs replay recordings/login_test_rec.json

# Convert existing Python, Playwright (JS/TS/Python), or Puppeteer tests to Rust
sbrs import-python tests/login_test.py --output tests/login_test.rs
sbrs import-playwright tests/login.spec.ts --output tests/login.rs
sbrs import-puppeteer tests/login.js --output tests/login.rs
```

See the [CLI usage guide](https://mustcodeal-seleniumbase-rs.docs7.io/ecosystem/cli/usage) and [full CLI reference](https://mustcodeal-seleniumbase-rs.docs7.io/ecosystem/cli/reference).

## AI agents and MCP

Register the browser (`seleniumbase`) and developer (`seleniumbase-dev`) MCP servers across 46 supported AI clients in one step:

```bash
sbrs-mcp install antigravity claude codex cursor
```

Or install the standalone Agent Skill / editor plugin:

```bash
npx skills add MustCodeAl/seleniumbase-rs
agy plugin install https://github.com/MustCodeAl/seleniumbase-rs/tree/main/plugins/seleniumbase-rs
```

<!-- auto-sync:START mcp-servers -->
| `--server` | Server ID | Engine | Tools | Notes |
| --- | --- | --- | ---: | --- |
| `cdp` | `seleniumbase-cdp` | Pure CDP (no WebDriver) | 53 | +`wait_for_email` when `plugin-imap` is enabled with options |
| `driver` | `seleniumbase-driver` | WebDriver, `Driver()` toolset + debugging tools | 44 | — |
| `sb` *(default)* | `seleniumbase-sb` | WebDriver, `SB()` toolset + stealth & debugging tools | 114 | — |
| `dev` | `seleniumbase-dev` | No browser: library, `sbrs` CLI, and environment diagnostics | 13 | +`tokensave_query` when `mcp-tokensave` is enabled (13 total) |

Default `dev` tools (13; plus `tokensave_query` with feature `mcp-tokensave`): `find_api`, `parity_lookup`, `python_to_rust`, `scaffold`, `scaffold_plugin`, `cli_help`, `list_plugins`, `plugin_info`, `install_driver`, `explain_error`, `check_config`, `diagnose_environment`, `unsloppy_check`.
<!-- auto-sync:END mcp-servers -->

Only connect trusted MCP clients. Browser servers run with your user account, can read cookies, and execute JavaScript in active tabs; tool file outputs are confined to `SB_MCP_OUTPUT_DIR` (default `./mcp_output`). Full details are in the [MCP server guide](https://mustcodeal-seleniumbase-rs.docs7.io/ecosystem/mcp/server).

## Feature flags

Most projects only touch a handful of Cargo features: `webdriver` (on by default), `testing` (`rstest` fixtures), `bdd` (Gherkin), `test-util` (offline mock browser), `mcp-server`, `plugins`, `visual`, or `pdf`.

<details>
<summary><strong>Expand full Cargo feature table</strong></summary>

<!-- auto-sync:START feature-flags -->
| Feature | Enables / dependencies | Description |
| --- | --- | --- |
| `webdriver` *(default)* | `dep:thirtyfour`, `dep:http`, `dep:bytes`, `dep:flate2`, `dep:tar`, `dep:indicatif` | WebDriver engine (`BaseCase`, `BrowserSession`, `Element`, `drivers`, driver downloaders, and `thirtyfour`). Pure CDP (`sb_cdp`) and Layer 0 stealth compile without it. |
| `cli` | `webdriver` | The library half of the `sbrs` command line (`seleniumbase_rs::cli`: scaffolding, the scripts and their reports, plugin management). Off by default, so a crate that only drives a browser does not compile it; `crates/cli`, `mcp-server` and `tui` turn it on. |
| `tui` | `dep:ratatui`, `dep:crossterm`, `cli` | Interactive Commander TUI (`sbrs commander`). |
| `gui` | `dep:enigo`, `dep:rfd` | Native OS dialogs and GUI automation (enigo/rfd). |
| `full-tracing` | *(no extra dependencies)* | Extra tracing integrations (lightweight span-duration timing layer). |
| `tokio-console` | `dep:console-subscriber`, `tokio/tracing` | Serves tokio-console (https://github.com/tokio-rs/console). Build with RUSTFLAGS="--cfg tokio_unstable"; never on by default. |
| `error-backtrace` | *(no extra dependencies)* | Capture a backtrace for every SeleniumBaseError (useful for debugging). |
| `s3` | `dep:object_store`, `object_store/aws`, `dep:bytes` | Uploads screenshots and artifacts to Amazon S3 (`object_store`). |
| `mcp-server` | `webdriver`, `dep:rmcp`, `dep:actix-web`, `dep:rmcp-actix-web`, `dep:rmcp-router`, `cli`, `dep:subtle`, `dep:secrecy` | Enables `webdriver`, `rmcp`, `actix-web`, `rmcp-actix-web`, `rmcp-router`, `cli`, `subtle`, `secrecy`. |
| `mcp-client` | `mcp-server`, `rmcp/client`, `rmcp/transport-child-process`, `rmcp/transport-streamable-http-client-reqwest` | `mcp::client`: an MCP client (`McpClient`) for the servers of this crate and any other one, over a child process's stdio or streamable HTTP. `sbrs-mcp tools\|call\|...` is built on it. The first two of rmcp's features are the client and the child process; the third is the HTTP client on the reqwest of this crate (its TLS provider is the one `install_tls_provider` sets). |
| `test-util` | *(no extra dependencies)* | Scripted mock browser for testing code that drives pages without Chrome. |
| `turso` | `dep:turso` | Embedded Turso database: `ResultStore` (test-run reporting, `sbrs report`) and `ProfileVault` (encrypted browser-profile storage). |
| `plugins`, `plugin-*`, `plugins-builtin` | `dep:seleniumbase-rs-plugin` | Browser plugins (ADR 004) for both engines: `LaunchOptionsBuilder::plugins` (pure CDP) and `BrowserConfigBuilder::plugins` (WebDriver), with hooks at launch, connect, every new tab or window and close. The API is re-exported as `seleniumbase_rs::plugin_api`. Individual built-ins: `plugin-shield`, `plugin-block-resources`, `plugin-crx`, `plugin-fetcher`, `plugin-extractor`, `plugin-batcher`, `plugin-crawler`, `plugin-browser`, `plugin-json-capture`, `plugin-proxy-health`, `plugin-response-cache`, `plugin-imap`, `plugin-tor`; `plugins-builtin` enables all of them. |
| `visual` | `dep:image-compare`, `dep:image` | Visual regression testing (`visual::VisualBaseline`, `BaseCase::assert_visual_match`): screenshots compared with a saved baseline by structural similarity, with a diff image on a mismatch. Pure Rust. |
| `pdf` | `dep:pdf-extract` | PDF text extraction: the module `api::pdf`, `BaseCase::pdf_text` and `assert_pdf_text`, and `sbrs pdf-text` / `assert-pdf-text`. It is optional because pdf-extract (lopdf, fonts, ciphers) is 34 of the crates of a default build. |
| `testing` | `dep:rstest` | Test fixtures for `cargo test`: `testing::{sb, sb_cdp}` (rstest), the per-test lifecycle that reads the run configuration (reruns, time limit, evidence on failure, debug prompts) and the test id. See `docs/guides/write-tests/rust-test-tooling.mdx`. |
| `bdd` | `testing`, `dep:rstest-bdd`, `dep:rstest-bdd-macros` | Gherkin features as cargo tests (rstest-bdd; replaces the removed `behave` module): `testing::bdd::{sb, sb_cdp, SbCase, SbCdpCase}`. The crates are optional and the macros' own dependency tree (i18n, rust-embed, gherkin) comes with them. The harness crates are not used: an async step cannot run on that path. |
| `allure` | *(no extra dependencies)* | Allure results (`core::allure`, `SB_ALLURE_DIR`). The feature has no dependency on purpose: the results are written with serde, and allure-rust-commons would add a crate for a sink that is told the duration of each test afterwards (its facade stamps the time of its own calls). |
| `profiling` | `dep:quantum-pulse` | Opt-in HDR latency-percentile profiling (`common::profiling`) backed by `quantum-pulse`. Off by default: zero dependencies and zero runtime cost when disabled. |
| `mcp-tokensave` | `mcp-server` | Optional TokenSave CLI bridge (`tokensave_query` on `seleniumbase-dev`) when `tokensave` is on PATH. |
<!-- auto-sync:END feature-flags -->

</details>

## Documentation and ecosystem

Searchable guides and API docs live at **<https://mustcodeal-seleniumbase-rs.docs7.io>**:

| Topic | Where to start |
| --- | --- |
| New to the crate | [Getting started](https://mustcodeal-seleniumbase-rs.docs7.io/guides/get-started/getting-started) · [Building & OS setup](https://mustcodeal-seleniumbase-rs.docs7.io/guides/get-started/building) · [Runnable examples](https://github.com/MustCodeAl/seleniumbase-rs/tree/main/examples) |
| Choosing an engine | [Pure CDP guide](https://mustcodeal-seleniumbase-rs.docs7.io/guides/browser-engines/pure-cdp) · [CDP Mode](https://mustcodeal-seleniumbase-rs.docs7.io/guides/browser-engines/cdp-mode) · [Playwright Mode](https://mustcodeal-seleniumbase-rs.docs7.io/guides/browser-engines/playwright-mode) · [WebDriver BiDi](https://mustcodeal-seleniumbase-rs.docs7.io/guides/browser-engines/bidi-and-streaming) |
| Writing tests | [Rust test tooling](https://mustcodeal-seleniumbase-rs.docs7.io/guides/write-tests/rust-test-tooling) · [Selectors](https://mustcodeal-seleniumbase-rs.docs7.io/guides/write-tests/selectors) · [Best practices](https://mustcodeal-seleniumbase-rs.docs7.io/guides/write-tests/best-practices) · [Migrate from Python](https://mustcodeal-seleniumbase-rs.docs7.io/guides/migrate/python) |
| Reference & internals | [API Reference](https://mustcodeal-seleniumbase-rs.docs7.io/api/api_reference) · [Architecture](https://mustcodeal-seleniumbase-rs.docs7.io/concepts/architecture) · [Settings](https://mustcodeal-seleniumbase-rs.docs7.io/settings/overview) · [Benchmarks](https://mustcodeal-seleniumbase-rs.docs7.io/why-rust/benchmarks) · [Troubleshooting](https://mustcodeal-seleniumbase-rs.docs7.io/guides/help/common-problems) |
| Companion repositories | [seleniumbase-rs-stealth](https://github.com/MustCodeAl/seleniumbase-rs-stealth) (fingerprints & wire impersonation) · [seleniumbase-rs-plugins](https://github.com/MustCodeAl/seleniumbase-rs-plugins) (plugin API & built-ins) · [tauri-plugin-sbrs-automation](https://github.com/MustCodeAl/tauri-plugin-sbrs-automation) (Tauri desktop driver) |

## Security

Production library and CLI crates contain zero `unsafe` blocks. Secrets encrypted via `sbrs encrypt` use AES-256-GCM with Argon2id (`sbenc2:`) and `Zeroizing` key buffers; MCP HTTP servers enforce `Host`/`Origin` checks, require bearer tokens on non-loopback addresses, and verify token digests in constant time (`subtle::ConstantTimeEq`).

See [SECURITY.md](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/SECURITY.md) to report a vulnerability and [Security](https://mustcodeal-seleniumbase-rs.docs7.io/why-rust/security) for the full threat model.

## Project status

<!-- auto-sync:START version-summary -->
Release `0.18.1` (Rust `1.100`), tracking Python SeleniumBase `4.60.4`: 5 workspace crates (3 binaries), 984 indexed API methods, 112 CLI commands, and 224 default MCP tools across 4 servers. Installed from GitHub (not on crates.io).
<!-- auto-sync:END version-summary -->

<!-- auto-sync:START parity-summary -->
Tracked upstream release: SeleniumBase **`4.60.4`** (synced `2026-12-21`, `1377` total upstream entries).

| Implemented | Composed from other calls | Not applicable (with the reason) | Still planned | Total |
| ---: | ---: | ---: | ---: | ---: |
| 1116 | 208 | 53 | 0 | 1377 |
<!-- auto-sync:END parity-summary -->

See [Benchmarks](https://mustcodeal-seleniumbase-rs.docs7.io/why-rust/benchmarks) for measured latency and memory comparisons, [CHANGELOG.md](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/CHANGELOG.md) for release notes, [ROADMAP.md](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/ROADMAP.md) for planned work, and [CONTRIBUTING.md](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/CONTRIBUTING.md) for contributor and gate commands (`mise run gate-release`).

**Current caveats:** not yet published on crates.io (install from GitHub tags); abruptly killing a host process on Windows can leave child browsers running (macOS and Linux reap them); Pure CDP (`sb_cdp`) and UC mode target Chromium browsers while Firefox uses WebDriver or `firefox_bidi`; ad blocking does not reach cross-origin frames.

## License

MIT. See [LICENSE](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/LICENSE).
