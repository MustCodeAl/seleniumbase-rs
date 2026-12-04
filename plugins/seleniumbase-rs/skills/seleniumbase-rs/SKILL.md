---
name: seleniumbase-rs
description: >-
  Use SeleniumBaseRust (seleniumbase-rs v0.16.0) to write, run, migrate, and
  debug Rust browser automation and end-to-end tests (Pure CDP via
  seleniumbase-rs-cdp and WebDriver via BaseCase), run the sbrs CLI and
  sbrs-mcp servers, or integrate seleniumbase-rs-stealth,
  seleniumbase-rs-plugins, seleniumbase-rs-playwright, and Tauri automation.
  Activate whenever working with seleniumbase-rs, seleniumbase-rs-cdp, sbrs,
  sbrs-mcp, or converting Python SeleniumBase, Playwright, or Puppeteer tests
  to Rust.
license: MIT
compatibility: Rust 1.100+ for library use; sbrs and sbrs-mcp binaries on PATH for CLI and MCP workflows.
---

# SeleniumBaseRust (`v0.16.0`)

Rust browser automation and testing toolkit with two engines: **Pure CDP** (driverless Chrome/Chromium/Edge/Brave/Opera/Comet over Chrome DevTools Protocol) and **WebDriver** (`BaseCase` over `thirtyfour` with UC Mode).

## Non-Negotiable Rules

1. **Never install from crates.io:** `seleniumbase-rs` is published on GitHub (not crates.io). Pin a release tag such as `tag = "v0.16.0"` in `Cargo.toml` (requires **Rust 1.100+**).
2. **Never add `tokio`, `thirtyfour`, `serde_json`, or `rstest` directly** just to use `seleniumbase-rs`. Use the crate's re-exports: `seleniumbase_rs::tokio`, `seleniumbase_rs::json`, `seleniumbase_rs::testing::rstest`, and `use seleniumbase_rs::prelude::*;` (or `use seleniumbase_rs_cdp::prelude::*;`).
3. **Zero `get_*` getters:** Rust drops Python SeleniumBase's `get_` prefix (C-GETTER). Always call `text()`, `title()`, `current_url()`, `attribute()`, `html()`, `page_source()`, `cookies()`, and `window_size()`. Never write `get_text()`, `get_title()`, or `get_current_url()`.
4. **No blind `sleep` calls for UI readiness:** Use auto-retrying assertions (`assert_text`, `assert_element`, `page.locator(...).expect().to_be_visible()`, `page.expect().to_have_title(...)`, `wait_for_*`) instead of fixed sleeps.
5. **Always close browsers cleanly:** Call `sb.quit().await` or `browser.close().await`, or use the `sb: Sb` / `sb_cdp: SbCdp` fixtures from the `testing` feature for automatic teardown and failure screenshots.
6. **Verify method signatures instead of guessing:** When the `dev` MCP server is connected, call `find_api`, `parity_lookup`, `python_to_rust`, `explain_error`, or `diagnose_environment`. Otherwise check `https://mustcodeal-seleniumbase-rs.docs7.io/llms.txt` or `references/` in this skill.

## Step 1: Pick the Right Crate and Engine

| Goal | Crate in `Cargo.toml` | Entry Point |
| --- | --- | --- |
| Driverless Chromium automation, smallest dependency tree (zero `thirtyfour` / WebDriver) | `seleniumbase-rs-cdp` (`crates/cdp`) or `seleniumbase-rs` with `default-features = false` | `run_cdp_test(...)`, `Browser::launch()`, `Page`, `Locator`, `.expect()` |
| Full SeleniumBase parity (`BaseCase`, UC Mode, Firefox/Safari/Edge WebDriver, MasterQA, tours, charts) | `seleniumbase-rs` (default feature `webdriver`) | `BaseCase::new()`, `BrowserConfig::builder()` |
| Automatic `#[rstest]` fixtures + failure artifacts | `seleniumbase-rs` with `features = ["testing"]` | `sb: Sb`, `sb_cdp: SbCdp` |
| Gherkin `.feature` BDD tests | `seleniumbase-rs` with `features = ["bdd"]` | `rstest-bdd` built-in steps |
| Fingerprint spoofing, TLS/HTTP2/HTTP3 wire personas, hybrid HTTP+CDP sessions | `seleniumbase-rs-stealth` (sibling repo) | `StealthLayer`, `Fingerprint`, `CdpSession`, `HttpSession`, `HybridSession` |
| Browser plugins (privacy shield, Tor, CRX, crawler, extractor, fetcher, batcher) | `seleniumbase-rs` with `features = ["plugins"]` (or `seleniumbase-rs-plugins`) | `PluginSet`, `--plugin <name>` |
| Playwright API over an existing `seleniumbase-rs` CDP browser | `seleniumbase-rs-playwright` (`crates/playwright`) | `PlaywrightSidecar::attach` |

### Minimal `Cargo.toml` Snippets

Pure CDP only (fastest compile, no WebDriver binary required):

```toml
[dependencies]
seleniumbase-rs-cdp = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.16.0" }
```

Full `seleniumbase-rs` with `testing` fixtures:

```toml
[dependencies]
seleniumbase-rs = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.16.0", features = ["testing"] }
```

## Step 2: Core Code Patterns

### Driverless Pure CDP (`seleniumbase-rs-cdp`)

```rust
use seleniumbase_rs_cdp::prelude::*;
use seleniumbase_rs_cdp::tokio;

#[tokio::main]
async fn main() -> Result<(), SeleniumBaseError> {
    let browser = Browser::launch(LaunchOptions::builder().headless(true).build()?).await?;
    let page = browser.new_page().await?;
    page.goto("https://example.com").await?;

    page.locator("h1").expect().to_contain_text("Example Domain").await?;
    page.expect().to_have_title("Example Domain").await?;

    browser.close().await?;
    Ok(())
}
```

### `BaseCase` with `testing` Fixture (`sb: Sb`)

```rust
use seleniumbase_rs::prelude::*;
use seleniumbase_rs::testing::{Sb, rstest, sb};
use seleniumbase_rs::tokio;

#[rstest]
#[tokio::test]
async fn checks_heading(#[future] sb: Sb) -> Result<(), SeleniumBaseError> {
    let mut sb = sb.await;
    sb.open("https://example.com").await?;
    sb.assert_text("Example Domain", "h1").await?;
    Ok(())
}
```

### Offline Unit Testing (No Chrome Required)

Use `Browser::new_mocked()` (feature `test-util` on `seleniumbase-rs` or `seleniumbase-rs-cdp`) to test CDP command flows deterministically without launching a real browser.

## Step 3: CLI, MCP, and Migration Workflows

- **Smoke check or open a page:** `sbrs open https://example.com` or `sbrs smoke https://example.com --assert-text "Example"`
- **Run Rust tests with watch mode, retries, and reports:** `sbrs test --watch`, `sbrs test --nextest --rerun-failures 2 --html report.html`
- **Record interactions as Rust, Pure CDP, or Gherkin:** `sbrs mkrec --sb-cdp` or `sbrs mkrec --gherkin`
- **Inspect saved traces:** `sbrs trace show trace.zip`
- **Migrate existing tests to Rust:** `sbrs import-playwright`, `sbrs import-puppeteer`, `sbrs import-python`
- **Register MCP servers in any of 27 AI clients:** `sbrs-mcp install antigravity` (or `claude`, `codex`, `gemini`, `cursor`, `vscode`, `zed`)
- **Diagnose environment or driver issues:** `sbrs doctor` and `sbrs-mcp doctor`

## Step 4: Load Reference Docs on Demand

Read these bundled reference files when you need deeper details:

- [references/api-quickref.md](references/api-quickref.md): Pure CDP capabilities (`Locator`, `expect`, HAR replay, virtual clock, video, JS coverage, WebAuthn, `ApiClient`, Web Vitals, `axe-core`), `BaseCase` selectors (including `::shadow`), `BrowserConfig`, `DriverMode::Uc`, and error remediation.
- [references/cli-and-mcp.md](references/cli-and-mcp.md): Full `sbrs` CLI command groups, `sbrs-mcp` toolsets (`cdp`, `driver`, `sb`, `dev`), client config paths, and vibe-coding workflows.
- [references/ecosystem.md](references/ecosystem.md): `seleniumbase-rs-stealth`, `seleniumbase-rs-plugins` (built-in and community plugins), `seleniumbase-rs-playwright`, `tauri-plugin-sbrs-automation`, and companion extension setup.
