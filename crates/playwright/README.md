# seleniumbase-rs-playwright

Stealthy Playwright Mode for [seleniumbase-rs](https://github.com/MustCodeAl/seleniumbase-rs): attaches the native Rust [`rustwright`](https://crates.io/crates/rustwright) Playwright engine to a stealthy `sb_cdp::Browser` or UC-mode `BaseCase` over its DevTools endpoint, with no Node.js runtime or separate browser download.

This bridge lives in its own workspace crate so projects using `seleniumbase-rs` directly do not pull in `rustwright`.

## What it provides

- `PlaywrightPage` and `PlaywrightLocator`: native async Playwright-style strict locators (`locator`, `by_role`, `by_text`, `by_label`, `by_placeholder`, `by_test_id`, `click`, `fill`, `inner_text`, `wait_for`, `screenshot`, `goto`) directly on an `sb_cdp::Page` with no extra WebSocket hop.
- `PlaywrightSidecar`: attaches `rustwright` beside an `sb_cdp::Page`, `BaseCase`, or `DevToolsEndpoint` on the same tab so you can mix SeleniumBase stealth/CAPTCHA calls with `rustwright` calls.

## Quick start

Add both crates from GitHub (tag `v0.20.0`):

```toml
[dependencies]
seleniumbase-rs = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.20.0" }
seleniumbase-rs-playwright = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.20.0" }
```

Attach a sidecar to a stealthy Pure CDP page:

```rust
use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions};
use seleniumbase_rs::{AssertionApi, BrowserApi};
use seleniumbase_rs_playwright::PlaywrightSidecar;

async fn demo() -> seleniumbase_rs::Result<()> {
    let browser = Browser::launch(LaunchOptions::builder().headless(true).build()?).await?;
    let mut page = browser.default_page().await?;
    page.open("https://example.com").await?;
    page.assert_text("Example Domain", "h1").await?;

    let playwright = PlaywrightSidecar::attach(&page).await?;
    let title = playwright.run(|pw| pw.title(Default::default())).await?;
    println!("{title}");

    playwright.close().await?;
    browser.close().await
}
```

## Documentation

- [Playwright Mode guide](https://mustcodeal-seleniumbase-rs.docs7.io/guides/browser-engines/playwright-mode)
- [Playwright API reference](https://mustcodeal-seleniumbase-rs.docs7.io/api/playwright)
- [Benchmarks](https://mustcodeal-seleniumbase-rs.docs7.io/why-rust/benchmarks)

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
