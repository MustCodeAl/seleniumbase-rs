<div align="center">

# SeleniumBaseRust

**Browser automation and testing in Rust, with the SeleniumBase API you know.**

[![Release](https://img.shields.io/github/v/release/MustCodeAl/seleniumbase-rs?label=release)](https://github.com/MustCodeAl/seleniumbase-rs/releases)
[![Rust 1.100](https://img.shields.io/badge/rust-1.100-orange?logo=rust)](./rust-toolchain.toml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](./LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Linux%20%7C%20Windows-lightgrey)](./docs/guides/get-started/building.mdx#operating-systems)
[![Parity](https://img.shields.io/badge/SeleniumBase%204.60.4-parity%20tracked-brightgreen)](./docs/why-rust/parity.mdx)
[![Built with AI](https://img.shields.io/badge/Built%20with-AI-1a85d4)](./AGENTS.md)
[![Built with TokenSave](https://img.shields.io/badge/Built%20with-TokenSave-0d9488)](https://github.com/tokensave-dev/tokensave-cli)
[![Unsloppy](https://img.shields.io/badge/unsloppy-clean-10b981)](https://github.com/MustCodeAl/unsloppy)
[![MCP Badge](https://lobehub.com/badge/mcp/mustcodeal-seleniumbase-rs)](https://lobehub.com/mcp/mustcodeal-seleniumbase-rs)

[Quick start](#quick-start) · [Install](#installation) · [Docs](./docs/README.mdx) · [Examples](#examples) · [Status](#project-status)

**Documentation site: <https://mustcodeal-seleniumbase-rs.docs7.io>**

</div>

`seleniumbase-rs` is a Rust port of the Python SeleniumBase framework and its MCP
server. It gives you `BaseCase`, the familiar test API, on WebDriver, plus a pure
Chrome DevTools engine that needs no driver at all.

<!-- auto-sync:START version-summary -->
> [!NOTE]
> Version **`0.18.0`** · MSRV **Rust `1.100`** · Upstream SeleniumBase **`4.60.4`** · **5** workspace crates (**3** binaries) · **973** indexed API methods · **112** CLI commands · **224** default MCP tools across **4** servers. Installed from GitHub (not on crates.io). See [Project status](#project-status) for what is verified and what is not.
<!-- auto-sync:END version-summary -->

## Table of contents

- [What you get](#what-you-get)
- [Quick start](#quick-start)
- [Installation](#installation)
- [Architecture at a glance](#architecture-at-a-glance)
- [Feature overview](#feature-overview)
  - [BaseCase API](#basecase-api)
  - [Browser modes](#browser-modes)
  - [Stealth and fingerprinting](#stealth-and-fingerprinting)
  - [Recorder and low-code scenarios](#recorder-and-low-code-scenarios)
- [CLI highlights](#cli-highlights)
- [Examples](#examples)
- [Feature flags](#feature-flags)
- [Documentation](#documentation)
- [Related repositories](#related-repositories)
- [Project status](#project-status)
- [Verified commands](#verified-commands)
- [Known limitations](#known-limitations)

## What you get

| | |
|---|---|
| 🧪 **A familiar test API** | `open`, `click`, `type_text`, assertions, waits, frames, windows, cookies, storage, uploads, PDFs: **680+** `BaseCase` methods (and **900+** indexed methods across WebDriver and Pure CDP). |
| ⚡ **No driver needed** | The pure CDP engine (`sb_cdp`) drives Chrome directly, with waiting locators, request interception, per-context proxies, a browser pool and a mock browser for tests. |
| 🌐 **Every major browser** | Chrome, Chromium, Edge, Firefox, Safari, Brave, Opera, Vivaldi, Comet, Chrome for Testing (`cft`), and `chrome-headless-shell` (`chs`), plus W3C WebDriver BiDi; chromedriver, msedgedriver and geckodriver are downloaded to match your browser. |
| 🤖 **Built for AI agents** | MCP servers (`cdp`, `driver`, `sb`) with page inspection, selector diagnosis, console and network views, a debug bundle and export to a Rust test, and a browserless `dev` server that finds API methods, converts Python tests, explains `sbrs` commands, errors and settings, runs `unsloppy_check`, and installs drivers. See [Vibe coding](./docs/ecosystem/mcp/vibe-coding.mdx). |
| 🔁 **Bring your old tests** | Importers for Python SeleniumBase and Selenium, Playwright (JS, TS, Python), Puppeteer and Chrome Recorder files, plus a recorder that writes Rust. |
| 🕵️ **Stealth** | Undetected-Chrome mode, binary patching, and humanized input in core. Fingerprint spoofing, JS evasion providers, and browser-identical TLS and HTTP/2/3 live in [seleniumbase-rs-stealth](https://github.com/MustCodeAl/seleniumbase-rs-stealth). |
| 🛠️ **Batteries included** | The `sbrs` CLI, shell completions, a Docker image, `SB_*` configuration, tracing and cloud artifact uploads. |
| 🧩 **Errors that help** | Every error carries a hint, and `sbrs` exits with a status that says what kind of failure it was. |

## Quick start

**1. Set up your machine.** One copy-paste box per system (macOS, Linux,
Windows), or a prompt for your AI assistant, in
[Building and installing](./docs/guides/get-started/building.mdx#what-you-need).

**2. Try the CLI** from a checkout:

```bash
git clone https://github.com/MustCodeAl/seleniumbase-rs.git
cd seleniumbase-rs
cargo run --bin sbrs -- --headless smoke https://seleniumbase.io --title-contains SeleniumBase
```

**3. Write your first script** with `use seleniumbase_rs::prelude::*;` (or depend on `seleniumbase-rs-cdp` for Pure CDP with zero `thirtyfour`):

```rust
use seleniumbase_rs::prelude::*;

#[tokio::main]
async fn main() -> Result<()> {
    run_cdp_test(LaunchOptions::default(), async |page| {
        page.goto("https://seleniumbase.io/simple/login").await?;
        page.locator("#username").fill("demo_user").await?;
        page.locator("#log-in").click().await?;
        Ok(())
    })
    .await
}
```

> [!TIP]
> Coming from Playwright or Puppeteer? `sbrs import-playwright my.spec.ts` and
> `sbrs import-puppeteer script.js` write the Rust test for you.

## Installation

**The CLI** (`sbrs`, `sbrs-mcp`, and `sbrs-dev`) on macOS or Linux, with completions for
bash, zsh, fish and PowerShell that Warp uses too, plus Warp Workflows:

```bash
brew install mustcodeal/tap/sbrs
```

`cargo binstall`, mise and `cargo install --git` work too; the command line is
the workspace package `seleniumbase-rs-cli`:

```bash
cargo install --git https://github.com/MustCodeAl/seleniumbase-rs seleniumbase-rs-cli --locked
```

See [Install without a checkout](./docs/guides/get-started/building.mdx#install-without-a-checkout)
(releases ship prebuilt archives for macOS arm64/x86_64, Linux x86_64/arm64, and Windows x86_64;
[Install sbrs with mise](./docs/guides/get-started/building.mdx#install-sbrs-with-mise) covers mise).

**The library:** add the crate from GitHub (it is not on crates.io). It carries no
command-line code; `sbrs` is the separate package above. `default = ["webdriver"]`
builds both `BaseCase` and `sb_cdp` out of the box, and `use seleniumbase_rs::prelude::*;`
brings in the core session types, configuration builders, selectors, `ErrorRemediation`,
and all five capability traits in one line. It is the only dependency the examples need:
the Tokio runtime (`seleniumbase_rs::tokio`), the raw WebDriver types of the escape hatches
(`seleniumbase_rs::drivers`), JSON values (`seleniumbase_rs::json`) and the test
attributes (`seleniumbase_rs::testing`) are re-exported, so a `use` line in this
documentation names `seleniumbase_rs` and never another crate. The
[imports section](./docs/guides/get-started/getting-started.mdx#imports-and-dependencies) of
the getting-started guide lists the exceptions and why.

```toml
[dependencies]
seleniumbase-rs = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.18.0" }
```

For driverless Pure CDP (`sb_cdp`) and Layer 0 stealth with zero `thirtyfour` or
driver-downloader dependencies, either disable default features or depend directly
on the lean `seleniumbase-rs-cdp` workspace crate (`crates/cdp`):

```toml
[dependencies]
# Option A: disable WebDriver on seleniumbase-rs
seleniumbase-rs = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.18.0", default-features = false }

# Option B: lean Pure CDP facade crate (same zero-thirtyfour dependency graph)
seleniumbase-rs-cdp = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.18.0" }
```

Turn on optional features as you need them (see [Feature flags](#feature-flags)):

```toml
seleniumbase-rs = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.18.0", features = ["mcp-server", "s3"] }
```

> [!IMPORTANT]
> Building needs Rust 1.100 and a C compiler, and some features need system
> packages (`gui` needs GTK and X11 on Linux, for example). Every command is in
> [Building and installing](./docs/guides/get-started/building.mdx#what-you-need); the platform
> notes are in [Operating systems](./docs/guides/get-started/building.mdx#operating-systems), and the Docker image in
> [Deployment](./docs/guides/production/deployment.mdx).

## Architecture at a glance

```text
┌─────────────────────────────────────────────────────────────┐
│  Test API / CLI / Examples / MCP server / Recorder / BDD    │
├─────────────────────────────────────────────────────────────┤
│  prelude  ──►  BaseCase & sb_cdp::Page                      │
│                BrowserApi, ElementApi, AssertionApi,        │
│                ScreenshotApi, CaptchaApi, ErrorRemediation  │
├─────────────────────────────────────────────────────────────┤
│  BrowserSession (feature `webdriver`, on by default)        │
│    ──► thirtyfour WebDriver + CDP session / pure_cdp_page() │
│  sb_cdp (pure CDP, or `seleniumbase-rs-cdp` crate)          │
│    ──► Chrome directly, zero thirtyfour, no driver          │
├─────────────────────────────────────────────────────────────┤
│  Layer 0 stealth: binary patcher, UC mode, CDP reactor,     │
│  human-paced input, WebRTC shield, engine-spoofing args     │
├─────────────────────────────────────────────────────────────┤
│  Drivers: chromedriver, msedgedriver, geckodriver, Playwright│
└─────────────────────────────────────────────────────────────┘
```

The implementation of `BaseCase` is split across `src/api/base_case.rs` (the
struct, constructors, and core helpers) and focused domain files under
`src/api/base_case_impls/` (DOM, mouse, alerts, browser introspection,
navigation, storage, PDF, tours, charts, and more). See the
[Architecture map](./docs/concepts/architecture.mdx) and
[Developer Guide](./docs/contributing/developer-guide.mdx) for how the crates fit together.

## Feature overview

### BaseCase API

`BaseCase` is the test API on WebDriver (with `pure_cdp_page()` when attached directly over CDP); `sb_cdp` is its driverless counterpart. Both implement five sealed capability traits (`BrowserApi`, `ElementApi`, `AssertionApi`, `ScreenshotApi`, and `CaptchaApi`) and share `ErrorRemediation`, so helpers can depend on behavior rather than the concrete engine.

Core groups of methods include:

| Group | Examples |
|-------|----------|
| Navigation | `open`, `refresh`, `go_back`, `go_forward`, `current_url`, `title` |
| Element interaction | `click`, `type_text`, `clear`, `submit`, `hover`, `double_click`, `context_click`, `drag_and_drop` |
| JavaScript execution | `execute_script`, `execute_async_script`, `js_click`, `js_type`, `set_attribute`, `remove_attribute` |
| Waits | `wait_for_element_present`, `wait_for_element_visible`, `wait_for_element_clickable`, `wait_for_text`, `wait_for_ready_state_complete` |
| Assertions | `assert_title`, `assert_text`, `assert_element`, `assert_attribute`, `assert_no_404_errors`, `assert_no_js_errors` |
| Queries | `is_element_present`, `is_element_visible`, `is_element_enabled`, `is_text_visible`, `text`, `attribute`, `property` |
| Frames and windows | `switch_to_frame`, `switch_to_default_content`, `switch_to_window`, `switch_to_new_window`, `maximize_window`, `set_window_size` |
| Storage | `add_cookie`, `cookie`, `delete_all_cookies`, `set_local_storage_item`, `local_storage_item`, `clear_local_storage` |
| Scroll | `scroll_to`, `scroll_to_top`, `scroll_to_bottom`, `smooth_scroll_to`, `scroll_by_y` |
| Alerts | `accept_alert`, `dismiss_alert`, `type_alert_text`, `alert_text` |
| Uploads | `choose_file` |
| MFA/TOTP | `totp_code` |
| PDF | `save_as_pdf`, `pdf_text`, `assert_pdf_text` |
| HTML parsing | `soup_find`, `soup_find_all`, `beautiful_soup_object` |

Most methods are `async`, return `Result<T, SeleniumBaseError>`, and many
automatically wait for the target element to be present and visible before
acting.

### Browser modes

`BrowserConfig::mode` selects how the browser is driven:

| Mode | Use when |
|------|----------|
| `DriverMode::WebDriver` | Standard WebDriver automation against `chromedriver` or a Selenium Grid. |
| `DriverMode::Cdp` | You want direct CDP access for network/cache/headers or lower-level control. |
| `DriverMode::Uc` | The site blocks normal WebDriver traffic and you need anti-detection evasions. |

```rust
use seleniumbase_rs::{BrowserConfig, DriverMode};

let config = BrowserConfig::builder()
    .mode(DriverMode::Uc)
    .headless(true)
    .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) ...")
    .build()?;
```

### Stealth and fingerprinting

Core UC mode and the layered [seleniumbase-rs-stealth](https://github.com/MustCodeAl/seleniumbase-rs-stealth) crate work together:

1. `ChromedriverPatcher` and `ChromeBinaryPatcher` (in `seleniumbase_rs::undetected::patcher`)
   strip `cdc_` and `__webdriver` markers before launch.
2. `EnginePatch::balanced()` and `engine_spoofing_args()` disable automation
   telemetry at the Chromium launch level.
3. `sb_cdp::human` (`Behavior`, `Humanizer`) generates curved pointer paths and
   Gaussian keystroke pacing.
4. `seleniumbase_rs_stealth::identity` (`Fingerprint`, `ProfileFingerprint`,
   `FingerprintGenerator`, `BayesianSampler`) and `seleniumbase_rs_stealth::client`
   (`StealthLayer`, `StealthScriptBundle`, 32 `EvasionProvider`s, `StealthPlan`)
   supply coherent identities, JS masking, and CDP overrides via
   `LaunchOptionsFingerprintExt` (`with_fingerprint` / `with_stealth`) and
   `BrowserConfigFingerprintExt`.

See the [Fingerprint & Stealth Profiles](./docs/stealth/introduction.mdx)
and [Binary Patching](./docs/stealth/advanced/core/binary-patching.mdx) tutorials for the full
recipe.

### Recorder and low-code scenarios

Record interactions from the CLI (`sbrs mkrec`, also `record` and `codegen`, starts a
browser in Recorder Mode and writes the test when you type `c` and press Enter;
`sbrs replay` plays the saved action file):

```bash
cargo run --bin sbrs -- mkrec my_test.rs --url https://seleniumbase.io/demo_page
cargo run --bin sbrs -- replay recordings/my_test_rec.json
```

Or write a JSON scenario and run it:

```bash
cargo run --bin sbrs -- run-scenario --file ./scenario.json --dashboard ./report.html
```

Scenario files support navigation, clicks, typing, assertions, waits, hover,
selects, drag-and-drop, frames, alerts, storage operations, JavaScript actions,
and more. The runner writes an HTML dashboard summarizing passed and failed
steps.

## CLI highlights

The `sbrs` binary supports one-off browser commands, admin utilities, code
generation, and shell completions.

```bash
# Browser one-offs (every command starts a fresh browser and quits it)
cargo run --bin sbrs -- --uc open https://seleniumbase.io
cargo run --bin sbrs -- --uc smoke https://seleniumbase.io --title-contains SeleniumBase

# A command that acts on a page needs a start page: --url (or SB_START_PAGE)
cargo run --bin sbrs -- --url https://seleniumbase.io screenshot
cargo run --bin sbrs -- --url https://seleniumbase.io save-source

# Assertions and waits
cargo run --bin sbrs -- --url https://seleniumbase.io assert-element --css "body"
cargo run --bin sbrs -- --url https://seleniumbase.io wait-for-text --css "body" --text "SeleniumBase" --timeout 15

# Pass a fingerprint JSON file to any command
cargo run --bin sbrs -- --fingerprint fp.json --url https://seleniumbase.io title

# Driver management, plugins, watch mode, traces, and plugin scaffolding
cargo run --bin sbrs -- drivers
cargo run --bin sbrs -- plugin list
cargo run --bin sbrs -- test --watch
cargo run --bin sbrs -- trace show
cargo run --bin sbrs-dev -- plugin new my-plugin

# Admin / binary patching
cargo run --bin sbrs -- patch-chromedriver --path /path/to/chromedriver
cargo run --bin sbrs -- doctor

# Shell completions
cargo run --bin sbrs -- completions bash > sbrs.bash
cargo run --bin sbrs -- completions zsh > _sbrs

# Interactive commander TUI (build with the `tui` feature)
cargo run --features tui --bin sbrs -- commander
```

See [CLI Usage](./docs/ecosystem/cli/usage.mdx) for every command and option.

## Examples

| Example | Command |
|---------|---------|
| Basic test | `cargo run --example basic_test` |
| Basic snippets | `cargo run --example basic_snippets` |
| Selectors | `cargo run --example selectors` |
| Waits & assertions | `cargo run --example waits_assertions` |
| UC stealth | `cargo run --example uc_stealth` |
| CDP mode | `cargo run --example cdp_mode` |
| Shadow DOM | `cargo run --example shadow_dom` |
| Stealth options | `cargo run --example stealth_options` |
| Engine patching | `cargo run --example engine_patching` |
| Recorder | `cargo run --bin sbrs -- mkrec my_test.rs --url https://seleniumbase.io/demo_page` |
| Screenshots & source | `cargo run --example screenshots` |
| PDF parsing | `cargo run --example pdf_example` |
| Cookies & storage | `cargo run --example cookies_storage` |
| JS execution | `cargo run --example js_execution` |
| Network throttle | `cargo run --example network_throttle` |
| GUI automation | `cargo run --example gui_automation --features gui` |
| Native dialogs | `cargo run --example dialog --features gui` |
| HTML inspector | `cargo run --example html_inspector` |
| MasterQA | `cargo run --example masterqa` |
| Tour maker | `cargo run --example tour_maker` |
| Chart maker | `cargo run --example chart_maker` |
| Cloud upload | `cargo run --example cloud_upload --features s3` |
| Playwright mode | `cargo run -p seleniumbase-rs-playwright --example playwright_mode` |
| TOTP | `cargo run --example totp_login` |
| Gherkin features (rstest-bdd) | `cargo test --features "testing bdd"` (see `tests/bdd_scenarios.rs`) |
| Settings config | `cargo run --example settings_config` |
| Selenium IDE parsing | `cargo run --example selenium_ide` |
| Browser test lifecycle | `cargo run --example browser_test_runner` |

See also the [Tauri profile manager](https://github.com/MustCodeAl/tauri-plugin-sbrs-automation/tree/main/examples/tauri-profile-manager) in tauri-plugin-sbrs-automation: a desktop multi-profile browser manager with a profile-compatible REST API, built on the Tauri plugin.

### CDP page automation

```rust
use seleniumbase_rs::{tokio, BaseCase, BrowserConfig, DriverMode};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut sb = BaseCase::new(BrowserConfig::builder().mode(DriverMode::Cdp).build()?).await?;
    sb.open("https://seleniumbase.io").await?;
    let text = sb.text("h1").await?;
    println!("{text}");
    sb.quit().await?;
    Ok(())
}
```

For raw CDP commands, call `execute_cdp` or `execute_cdp_with_params` after
`activate_cdp_mode()`.

### Shadow DOM piercing

```rust
sb.click("my-app::shadow button").await?;
sb.type_text("my-app::shadow input", "hello").await?;
```

### Native dialogs

```rust
sb.show_message("Welcome", "Welcome to the SeleniumBase Rust demo!");
if sb.show_confirm("Continue?", "Do you want to continue?") {
    let result = sb.show_prompt("Your name", "What is your name?", Some("guest"));
    let name = result.text.unwrap_or_else(|| "guest".to_string());
    sb.show_message("Hello", &format!("Hello, {name}!"));
}
```

### HTML Inspector

```rust
let inspection = sb.inspect_html().await?;
assert!(inspection.is_clean(), "{inspection:?}");
```

### GUI automation

```rust
sb.gui_click_x_y(100, 200)?;
sb.gui_write("hello")?;
sb.gui_press_keys(&["command", "a"])?;
```

### Run JSON scenario and generate dashboard

```bash
cargo run --bin sbrs -- run-scenario --file ./scenario.json
```

Example `scenario.json`:

```json
{
  "name": "basic_flow",
  "steps": [
    {"action": "open", "url": "https://seleniumbase.io"},
    {"action": "assert_element", "css": "body"},
    {"action": "wait_for_text", "css": "body", "text": "SeleniumBase", "timeout": 15}
  ]
}
```

### Cloud artifact uploads

Upload screenshots or logs to S3 directly from core (`s3` feature), or to Azure Blob
Storage and Google Cloud Storage via `seleniumbase-rs-plugin-cloud-logging` in
[seleniumbase-rs-plugins](https://github.com/MustCodeAl/seleniumbase-rs-plugins).

```bash
# S3
export AWS_ACCESS_KEY_ID=...
export AWS_SECRET_ACCESS_KEY=...
cargo run --example cloud_upload --features s3
```

See [`examples/features/cloud_upload.rs`](./examples/features/cloud_upload.rs) for the full snippet.

### Stealthy Playwright Mode (optional crate)

As in Python SeleniumBase, Playwright attaches to a stealthy CDP browser with
`connect_over_cdp`. You drive the stealthy browser with the same API as everywhere else
(`open`, `click`, `type_text`, `assert_text`, `solve_captcha` on an `sb_cdp::Page` or a
`BaseCase`), and `PlaywrightSidecar::attach(&page)` puts the rustwright page beside it, on the
same tab, for what only Playwright does. The bridge is the separate
workspace crate [`seleniumbase-rs-playwright`](./crates/playwright) (the library has no
Playwright engine and no `playwright` feature). It uses the
[`rustwright`](https://github.com/Skyvern-AI/rustwright) native Rust CDP engine, so it does
**not** require a Node Playwright driver, and it downloads no browser: the browser is the
Chrome that `sb_cdp` launches.

```bash
cargo add seleniumbase-rs-playwright --git https://github.com/MustCodeAl/seleniumbase-rs --tag v0.18.0
cargo run -p seleniumbase-rs-playwright --example playwright_mode
```

See [Playwright Mode](./docs/guides/browser-engines/playwright-mode.mdx).

### AI agents: skill, plugins, and MCP servers

Install the official `seleniumbase-rs` Agent Skill or full plugin bundle (skill + `sbrs-mcp` servers) for Google Antigravity, Claude Code, OpenAI Codex, or any Agent Skills client:

```bash
# Universal Agent Skill (Antigravity, Claude Code, Codex, Cursor, Gemini CLI, ...)
npx skills add MustCodeAl/seleniumbase-rs

# Google Antigravity plugin (App, IDE, CLI)
agy plugin install https://github.com/MustCodeAl/seleniumbase-rs/tree/main/plugins/seleniumbase-rs

# Claude Code plugin (marketplace + install)
claude plugin marketplace add MustCodeAl/seleniumbase-rs
claude plugin install seleniumbase-rs@seleniumbase-rs

# OpenAI Codex plugin (marketplace + install)
codex plugin marketplace add https://github.com/MustCodeAl/seleniumbase-rs.git
codex plugin add seleniumbase-rs@seleniumbase-rs
```

`sbrs-mcp` serves a browser to any Model Context Protocol client over
stdio. Pick a toolset with `--server`:

<!-- auto-sync:START mcp-servers -->
| `--server` | Server ID | Engine | Tools | Notes |
| --- | --- | --- | ---: | --- |
| `cdp` | `seleniumbase-cdp` | Pure CDP (no WebDriver) | 53 | +`wait_for_email` when `plugin-imap` is enabled with options |
| `driver` | `seleniumbase-driver` | WebDriver, `Driver()` toolset + debugging tools | 44 | — |
| `sb` *(default)* | `seleniumbase-sb` | WebDriver, `SB()` toolset + stealth & debugging tools | 114 | — |
| `dev` | `seleniumbase-dev` | No browser: library, `sbrs` CLI, and environment diagnostics | 13 | +`tokensave_query` when `mcp-tokensave` is enabled (13 total) |

Default `dev` tools (13; plus `tokensave_query` with feature `mcp-tokensave`): `find_api`, `parity_lookup`, `python_to_rust`, `scaffold`, `scaffold_plugin`, `cli_help`, `list_plugins`, `plugin_info`, `install_driver`, `explain_error`, `check_config`, `diagnose_environment`, `unsloppy_check`.
<!-- auto-sync:END mcp-servers -->

```bash
cargo build --release --bin sbrs-mcp
```

(The command-line package turns the `mcp-server` feature on by default.)

Register it with your clients (46 supported via `mcp-dock-lib-rs`: Antigravity, Claude Code, Claude
Desktop, Codex, Cursor, Gemini CLI, Grok, opencode, VS Code, Zed, and more) in
one command, which adds the browser server as `seleniumbase` and the
development server as `seleniumbase-dev`:

```bash
sbrs-mcp install antigravity claude codex cursor
sbrs-mcp clients    # where each client keeps its config, and what is registered
```

Or configure the client by hand with the absolute path to the binary:

```json
{
  "mcpServers": {
    "seleniumbase": {
      "command": "/absolute/path/to/target/release/sbrs-mcp",
      "args": ["--server", "cdp"],
      "env": { "SB_MCP_OUTPUT_DIR": "/tmp/seleniumbase-output" }
    }
  }
}
```

Call `start_browser` first, then use the other tools, then `close_browser`.
Files the tools write (screenshots, PDFs, cookies, downloads) stay inside
`SB_MCP_OUTPUT_DIR` (default `./mcp_output`). The tools are the same as the
Python `seleniumbase-mcp` project's; see the
[MCP guide](docs/ecosystem/mcp/server.mdx) for the tool groups, behaviour and
security notes.

Only connect trusted MCP clients. The server can control the browser, read its
cookies, and execute JavaScript in the active page.

## Feature flags

`default = ["webdriver"]` enables both `BaseCase` and `sb_cdp` out of the box.
Set `default-features = false` (or depend on `seleniumbase-rs-cdp`) to compile
Pure CDP and Layer 0 stealth with zero `thirtyfour` or driver-downloader
dependencies.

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

Stealth Layers 1-4 (`identity`, `client`, `network`, `session`: fingerprint spoofing, JS evasion providers, TLS/HTTP2/HTTP3 wire impersonation, `CdpSession`, `HttpSession`, and `HybridSession`) live in [seleniumbase-rs-stealth](https://github.com/MustCodeAl/seleniumbase-rs-stealth), and optional crawler, extractor, OCR, and GCS/Azure cloud-logging crates live in [seleniumbase-rs-plugins](https://github.com/MustCodeAl/seleniumbase-rs-plugins).

## Documentation

- [Documentation site (Docs7)](https://mustcodeal-seleniumbase-rs.docs7.io) (`docs/docs.json`)
- [Developer Guide](./docs/contributing/developer-guide.mdx) and [Contributing](./CONTRIBUTING.md)
- [Extended Documentation](./DOCS.md)
- [Rust Book Source](./docs/README.mdx)
- [Why Rust?](./docs/why-rust/overview.mdx) and [How it compares](./docs/why-rust/comparison.mdx)
- [Building and installing](./docs/guides/get-started/building.mdx), [Deployment](./docs/guides/production/deployment.mdx)
  and [Operating systems](./docs/guides/get-started/building.mdx#operating-systems)
- [FAQ](./docs/guides/help/faq.mdx), [Reliability](./docs/why-rust/reliability.mdx) and
  [Performance](./docs/why-rust/performance.mdx)
- [Python Migration](./docs/guides/migrate/python.mdx)
- [Rust Test Tooling](./docs/guides/write-tests/rust-test-tooling.mdx)

### Tutorials

- [Getting Started](./docs/guides/get-started/getting-started.mdx)
- [Selectors](./docs/guides/write-tests/selectors.mdx)
- [Waits and Assertions](./docs/guides/write-tests/utilities.mdx#waits-and-assertions)
- [Handling CAPTCHAs](./docs/guides/help/captcha-testing.mdx)
- [Shadow DOM](./docs/guides/write-tests/selectors.mdx#shadow-dom)
- [CDP Mode](./docs/guides/browser-engines/cdp-mode.mdx)
- [Undetected (UC) Mode](./docs/stealth/core/uc-mode.mdx)
- [Fingerprint & Stealth Profiles](./docs/stealth/introduction.mdx)
- [Stealth Scraping](./docs/stealth/session/first-fetch.mdx)
- [Browser Profiles](./docs/guides/configure-runs/browser-profiles.mdx)
- [Recorder Mode](./docs/guides/record-and-replay/recorder-mode.mdx)
- [GUI Automation](./docs/guides/browser-engines/gui-automation.mdx)
- [MasterQA](./docs/guides/special-pages/masterqa.mdx)
- [Tours](./docs/guides/results-and-reports/tours.mdx)
- [Charts](./docs/guides/results-and-reports/charts.mdx)
- [MFA / TOTP](./docs/guides/special-pages/mfa-totp.mdx)
- [PDF Parsing](./docs/guides/special-pages/pdf-parsing.mdx)
- [Test Translations](./docs/settings/translations.mdx)
- [CLI Usage](./docs/ecosystem/cli/usage.mdx)
- [API Reference](./docs/api/api_reference.mdx)
- [Macros](./docs/guides/write-tests/utilities.mdx#macros)
- [Cloud Integrations](./docs/guides/production/cloud-integrations.mdx)
- [Settings and Configuration](./docs/settings/overview.mdx)
- [Run Settings (demo and slow mode)](./docs/guides/configure-runs/run-settings.mdx)
- [Behave / Gherkin Support](./docs/guides/write-tests/utilities.mdx#gherkin-scenarios-with-rstest-bdd)
- [Selenium IDE Migration](./docs/guides/record-and-replay/selenium-ide.mdx)
- [Remaining Helpers](./docs/api/remaining-helpers.mdx)
- [Binary Patching](./docs/stealth/advanced/core/binary-patching.mdx)

### Help pages

- [Customizing Test Runs](./docs/settings/customizing-test-runs.mdx)
- [Syntax Formats](./docs/guides/write-tests/selectors.mdx#syntax-formats)
- [Commander TUI](./docs/ecosystem/cli/commander.mdx)
- [Case Plans Generator](./docs/ecosystem/cli/caseplans.mdx)
- [BDD Commander](./docs/ecosystem/cli/behave-gui.mdx)
- [Recorder CLI](./docs/guides/record-and-replay/recorder-cli.mdx)
- [Playwright Mode](./docs/guides/browser-engines/playwright-mode.mdx)
- [Docker Guide](./docs/guides/production/docker.mdx)
- [HTML Inspector](./docs/guides/write-tests/utilities.mdx#html-inspector)
- [Troubleshooting](./docs/guides/help/common-problems.mdx)
- [ABI & API Stability](./docs/api/abi-api.mdx)

### Build the documentation book

```bash
cargo install mdbook
mdbook serve --open
```

### Import Python tests

```bash
cargo run --bin sbrs -- import-python tests/login_test.py \
  --output tests/login_test.rs
```

The static importer handles common SeleniumBase and Selenium WebDriver calls.
Unsupported or dynamic Python remains visible as diagnostics and `TODO`
comments for manual review.
`sbrs import-playwright` converts Playwright tests and scripts (JavaScript, TypeScript, Python) into pure CDP Rust tests the same way ([docs/guides/migrate/playwright.mdx](./docs/guides/migrate/playwright.mdx)).
`sbrs import-puppeteer` does it for Puppeteer scripts, jest-puppeteer and Mocha tests, and Chrome Recorder JSON exports ([docs/guides/migrate/puppeteer.mdx](./docs/guides/migrate/puppeteer.mdx)).

## Related repositories

| Repository | What it is |
|---|---|
| [seleniumbase-rs](https://github.com/MustCodeAl/seleniumbase-rs) ([GitLab](https://gitlab.com/seleniumbaserust/seleniumbase-rs), [GitLab group](https://gitlab.com/seleniumbaserust)) | Core `seleniumbase-rs`, `seleniumbase-rs-cdp`, `seleniumbase-rs-cli`, and `seleniumbase-rs-playwright` workspace |
| [seleniumbase-rs-stealth](https://github.com/MustCodeAl/seleniumbase-rs-stealth) ([GitLab](https://gitlab.com/seleniumbaserust/seleniumbase-rs-stealth)) | Layered stealth companion crate (`identity`, `client`, `network`, `session`) plus standalone `h3d/` HTTP/3 helper: fingerprints, 32 JS evasion providers, `StealthLayer`, `StealthPlan`, wire specs, `MitmProxy`, `CdpSession`, `HttpSession`, and `HybridSession` |
| [seleniumbase-rs-plugins](https://github.com/MustCodeAl/seleniumbase-rs-plugins) ([GitLab](https://gitlab.com/seleniumbaserust/seleniumbase-rs-plugins)) | The plugin API (`seleniumbase-rs-plugin`), test fakes, official plugins and a template for your own ([ADR 004](./docs/adr/004-plugin-framework.mdx)) |
| [tauri-plugin-sbrs-automation](https://github.com/MustCodeAl/tauri-plugin-sbrs-automation) ([GitLab](https://gitlab.com/seleniumbaserust/tauri-plugin-sbrs-automation)) | Test a Tauri app's window with `BaseCase` on macOS, Windows and Linux (a WebDriver endpoint inside the app) |
| [seleniumbase-rs-browser-extension](https://github.com/MustCodeAl/seleniumbase-rs-browser-extension) | Browser extension: recorder, inspector, export to Rust tests |
| [seleniumbase-rs-companion](https://gitlab.com/seleniumbaserust/seleniumbase-rs-companion) | Companion tooling and desktop integration for `seleniumbase-rs` (GitLab) |
| [seleniumbase-rs-web](https://github.com/MustCodeAl/seleniumbase-rs-web) ([GitLab](https://gitlab.com/seleniumbaserust/seleniumbase-rs-web)) | Web portal and documentation site resources for `seleniumbase-rs` |
| [undetected-seleniumbase-rs-testing](https://github.com/MustCodeAl/undetected-seleniumbase-rs-testing) ([GitLab](https://gitlab.com/seleniumbaserust/undetected-seleniumbase-rs-testing)) | Dedicated stealth and undetected-browser integration testing repository |
| [homebrew-tap](https://github.com/MustCodeAl/homebrew-tap) | `brew install mustcodeal/tap/sbrs` |

## Project status

**Parity.** Every API of Python SeleniumBase 4.60.4 and its MCP server has a
recorded status in [docs/why-rust/parity.mdx](./docs/why-rust/parity.mdx):

<!-- auto-sync:START parity-summary -->
Tracked upstream release: SeleniumBase **`4.60.4`** (synced `2026-12-21`, `1377` total upstream entries).

| Implemented | Composed from other calls | Not applicable (with the reason) | Still planned | Total |
| ---: | ---: | ---: | ---: | ---: |
| 1114 | 208 | 55 | 0 | 1377 |
<!-- auto-sync:END parity-summary -->

Two audits checked those claims: one fixed or re-marked 26 entries that did less
than the Python method, the other 34 that promised more than the Rust did.

**Testing.** Over 5,400 automated tests run on every change, most of them
against a mock browser or as unit tests. On top of that, 22 test files drive a
real Chrome (159 / Chromium), and additional suites drive real Edge, Firefox,
and Safari; they are `#[ignore]`d and run on request. The real-browser suite
has passed on macOS and Windows 11, and the main suite on Linux (arm64, in Docker).

**What's next** is in [ROADMAP.md](./ROADMAP.md), and what changed in
[CHANGELOG.md](./CHANGELOG.md). Releases are tagged on
[GitHub](https://github.com/MustCodeAl/seleniumbase-rs/releases).

### Why use the Rust crate?

Rust gives you compile-time type checking, explicit error handling, safe
concurrency, and a single native binary for the CLI, while `sb_cdp` drives
Chromium directly over a single WebSocket with no driver binary (reaching
sub-millisecond locator/read operations and ~8 MiB driving-process RAM vs
Python `SB` WebDriver). See [Benchmarks](./docs/why-rust/benchmarks.mdx) and
[Why Rust?](./docs/why-rust/overview.mdx) for measured desktop and container
tables and reproducible harnesses.

## Verified commands

Every release passes these checks:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --features "mcp-server test-util testing bdd" -- -D warnings
cargo test --features "mcp-server test-util testing bdd"
cargo clippy -p seleniumbase-rs --all-targets --features "mcp-server test-util testing bdd allure tui plugins turso" -- -D warnings
cargo check -p seleniumbase-rs --no-default-features
cargo check -p seleniumbase-rs-cdp
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --features "mcp-server test-util testing bdd"
cargo deny --workspace check
```

The `s3`, `gui`, and `full-tracing` features and the mdBook build are not part of
that core run. With [mise](https://mise.jdx.dev), `mise run gate` runs the main checks.

## Known limitations

> [!WARNING]
> - **Not on crates.io.** Install from GitHub with a release tag (see
>   [Installation](#installation)).
> - **Windows:** if the program that started a browser is killed, the browser
>   can keep running; macOS and Linux end it. See
>   [Operating systems](./docs/guides/get-started/building.mdx#operating-systems).
> - **Firefox** supports W3C WebDriver BiDi (`bidi_add_preload_script`,
>   `bidi_continue_with_auth`, geolocation/locale/forced-colors overrides,
>   `install_addon`), while Pure CDP (`sb_cdp`) and UC mode target Chromium.
> - **Ad blocking** does not reach frames loaded from other sites.
