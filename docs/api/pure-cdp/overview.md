---
title: "Pure CDP"
sidebarTitle: "Overview"
description: "Drive Chrome over the DevTools Protocol, with no WebDriver: Browser, Page and Locator."
---

<Note>

The pieces below are the pure CDP engine, imported from `seleniumbase_rs::sb_cdp`. Methods are listed as `name(arguments)` on the later pages. Call them on the type named in the heading, and end an async call with `.await?`. Argument names and selector syntax are explained in [Reading the API reference](/api/api_reference#reading-this-page). A walkthrough is [Pure CDP](/guides/browser-engines/pure-cdp), not this page.

</Note>

The pure CDP engine launches Chrome itself and talks to it over the DevTools Protocol. There is no chromedriver, and none of the markers a WebDriver session leaves in the page. It is the engine behind the `cdp` MCP server.

The pieces nest the way a browser does:

| Piece | What it is |
|---|---|
| `Browser` | The Chrome process and its tabs. Holds browser-wide settings such as permissions and the download directory. |
| `BrowserContext` | An isolated context inside that browser. Its pages do not share the default context's cookies. |
| `Page` | One tab. Navigates, evaluates scripts, runs WCAG accessibility, Web Vitals, and security checks, and hands out the handles below. Cloning a page creates another handle to the same tab. |
| `Locator`, `ResilientLocator` | Finds elements lazily and waits before it acts, so it keeps working when the page re-renders. `ResilientLocator` caches the active fallback selector. |
| `Mouse`, `Keyboard`, `Human` | Pointer and key input. `Mouse` and `Keyboard` deliver trusted events (`isTrusted`). |
| `ApiClient` | In-test REST and GraphQL HTTP client that attaches active browser cookies and provides typed JSON/header assertions. |
| `Interception`, `HarRecorder`, `HarReplayer`, `TraceRecorder`, `VideoRecorder` | Tab network interception, HAR 1.2 recording/streaming and offline replay, step-by-step tracing, and CDP screencast video capture. |
| `Cookies`, `Storage`, `Window`, `Emulation`, `VirtualClock`, `JsCoverageRecorder`, `VirtualAuthenticator` | Tab state, device/network emulation, deterministic virtual time, V8 precise JS coverage (LCOV), and virtual WebAuthn/passkey authenticators. |
| `LocatorExpect`, `PageExpect` | Assertions that retry until they hold or the timeout runs out. |

A page the browser opens waits **7 seconds** for elements and conditions. `with_timeout` on the page, and on a locator, changes that for the handle it returns. Locators created from a page use the page's timeout.

Selectors are plain strings, classified the way SeleniumBase classifies them: `"#id"` is CSS, `"//div"` is XPath, `"link=Home"` is a link. The same rules are in [Selector syntax](/api/api_reference#selector-syntax).

```rust
use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions};

async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    let browser = Browser::launch(LaunchOptions::builder().headless(true).build()?).await?;
    let page = browser.default_page().await?;

    page.goto("https://seleniumbase.io/simple/login").await?;
    page.locator("#username").fill("demo_user").await?;
    page.locator("#password").fill("secret_pass").await?;
    page.locator("#log-in").click().await?;
    page.locator("h1").expect().to_contain_text("Welcome").await?;

    browser.close().await?;
    Ok(())
}
```

Coming from Python SeleniumBase, `sb.cdp.click(selector)` is `page.locator(selector).click()`. Helpers such as `click_if_visible` and `click_nth_element` are compositions: `page.locator(selector).visible().first()` and `page.locator(selector).nth(index)`.

With the `test-util` feature, `Browser::new_mocked` returns a browser backed by a scripted `MockCtrl`, so page-driving code can be tested without Chrome. An app that embeds Chromium can drive its webview with `Browser::over_channel` and a `CdpTransport` instead of a debugging port.

## Reference pages

<Columns cols={2}>

<Card color="#1a85d4" title="Browser" icon="window-maximize" href="/api/pure-cdp/browser">
  `Browser`, `LaunchOptions`, launch, connect, `over_channel`, permissions, and isolated `BrowserContext`s.
</Card>

<Card color="#199f43" title="Page" icon="file-code" href="/api/pure-cdp/page">
  Navigation, scripts, WCAG accessibility (`axe-core`), `ApiClient`, Web Vitals, security assertions, captcha, and messenger.
</Card>

<Card color="#a631be" title="Locator" icon="crosshairs" href="/api/pure-cdp/locator">
  `Locator`, `ResilientLocator`, `LocatorExpect`, and `PageExpect`.
</Card>

<Card color="#d47628" title="Input" icon="hand-pointer" href="/api/pure-cdp/input">
  `Mouse`, `Keyboard`, and `Human` pointer/typing models.
</Card>

<Card color="#1ca1c7" title="Network" icon="network-wired" href="/api/pure-cdp/network">
  Request interception, HAR recording/streaming, offline HAR replay, Trace, CI video capture, and downloads.
</Card>

<Card color="#d32a61" title="State" icon="sliders" href="/api/pure-cdp/state">
  Cookies, storage, window bounds, emulation, `VirtualClock`, JS coverage (LCOV), WebAuthn passkeys, and `StealthPlan`.
</Card>

<Card color="#693acf" title="Pool" icon="layer-group" href="/api/pure-cdp/pool">
  `BrowserPool`, `Lease`, `PoolOptions`, and `SessionStore`.
</Card>

</Columns>
