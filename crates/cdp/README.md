# seleniumbase-rs-cdp

Lean Pure CDP browser automation crate from [seleniumbase-rs](https://github.com/MustCodeAl/seleniumbase-rs).

`seleniumbase-rs-cdp` compiles `seleniumbase-rs` with `default-features = false` and re-exports the driverless Chrome DevTools Protocol engine (`Browser`, `Page`, `Locator`, `BrowserPool`, `HarRecorder`, `HarReplayer`, `TraceRecorder`, `VirtualClock`, `VideoRecorder`, `JsCoverageRecorder`, `VirtualAuthenticator`, `ApiClient`, `WebVitals`, and WCAG `axe-core` audits) with zero `thirtyfour` or driver-binary dependencies.

## Quick start

Add the crate from GitHub (tag `v0.18.3`):

```toml
[dependencies]
seleniumbase-rs-cdp = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.20.0" }
```

Drive Chromium directly without `chromedriver`:

```rust
use seleniumbase_rs_cdp::prelude::*;

#[tokio::main]
async fn main() -> Result<()> {
    run_cdp_test(LaunchOptions::default(), async |page| {
        page.goto("https://example.com").await?;
        page.expect().to_have_title("Example Domain").await
    })
    .await
}
```

## Optional features

All optional features stay off by default so Pure CDP builds stay small:

| Feature | Enables |
| --- | --- |
| `testing` | `rstest` fixtures (`sb_cdp`) and per-test lifecycle hooks |
| `bdd` | Gherkin scenarios via `rstest-bdd` |
| `plugins` | Browser plugin hooks (`seleniumbase-rs-plugin`) |
| `visual` | Structural-similarity (SSIM) screenshot comparison |
| `pdf` | PDF text extraction |
| `gui` | Native OS dialogs and desktop input (`enigo`, `rfd`) |
| `turso` | Embedded Turso database for results and encrypted profiles |
| `test-util` | Scripted mock browser (`Browser::new_mocked`) for offline tests |
| `allure` | Allure JSON results output |
| `profiling` | Opt-in HDR latency-percentile profiling |

## Documentation

- [Pure CDP guide](https://mustcodeal-seleniumbase-rs.docs7.io/guides/browser-engines/pure-cdp)
- [Pure CDP API reference](https://mustcodeal-seleniumbase-rs.docs7.io/api/pure-cdp/overview)
- [Benchmarks](https://mustcodeal-seleniumbase-rs.docs7.io/why-rust/benchmarks)
- [Security policy](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/SECURITY.md)

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
