# SeleniumBaseRust API Quick Reference (`v0.16.1`)

## Pure CDP Engine (`seleniumbase-rs-cdp` / `seleniumbase_rs::sb_cdp`)

Import everything with `use seleniumbase_rs_cdp::prelude::*;` (or `use seleniumbase_rs::sb_cdp::*;`).

| Area | Key Types & Methods |
| --- | --- |
| Launch & contexts | `run_cdp_test(opts, async \|page\| ...)`, `LaunchOptions::builder()`, `Browser::launch(opts)`, `Browser::connect(host, port)`, `Browser::new_mocked()`, `browser.new_context()`, `browser.default_page()`, `browser.new_page()`, `browser.close()` |
| Locators & actions | `page.goto(url)`, `page.locator(selector)`, `page.resilient_locator(candidates)`, `.click()`, `.fill(text)`, `.type_text(text)`, `.select_option(by)`, `.check()`, `.uncheck()`, `.hover()`, `.text()`, `.screenshot()` |
| Auto-retrying assertions | `locator.expect()` (`.not()`, `.timeout(dur)`, `.to_be_visible()`, `.to_be_hidden()`, `.to_exist()`, `.to_have_text(...)`, `.to_contain_text(...)`, `.to_have_attribute(...)`, `.to_be_checked()`, `.to_have_count(...)`) and `page.expect()` (`.to_have_title(...)`, `.to_contain_title(...)`, `.to_have_url(...)`, `.to_contain_url(...)`) |
| Network & HAR | `page.intercept(rules)`, `page.start_har()`, `page.replay_har(&har)`, `page.replay_har_file(path, opts)`, `page.cookies()`, `page.api()` -> `ApiClient` (shares browser cookies) |
| Determinism & diagnostics | `page.clock()` (`VirtualClock`), `page.start_video()` (`VideoRecorder`), `page.start_js_coverage()` (`JsCoverageRecorder`), `page.add_virtual_authenticator(opts)`, `page.start_trace(dir)`, `page.web_vitals()`, `page.accessibility_report()` / `page.assert_accessibility()` (`axe-core` WCAG 2.2 AA), `page.assert_cookie_security(&policy)` |

## WebDriver Engine (`BaseCase`, default `webdriver` feature)

Import everything with `use seleniumbase_rs::prelude::*;`.

### Selector Prefixes (Auto-Detected by `SelectorRef::auto`)

| Prefix | Strategy | Example |
| --- | --- | --- |
| `#id` / `.class` / CSS | CSS selector | `"#login-btn"`, `"form button[type='submit']"` |
| `/`, `//`, `./`, `../`, `(` | XPath | `"//button[text()='Sign in']"` |
| `link=` / `partial_link=` | Link text | `"link=Documentation"` |
| `host::shadow inner` | Shadow DOM piercing | `"app-shell::shadow nav-menu::shadow a.active"` |

### Common Python to Rust Method Renames (No `get_*` Prefixes)

| Python SeleniumBase | Rust (`BaseCase`) |
| --- | --- |
| `sb.get_text(sel)` | `sb.text(sel).await?` |
| `sb.get_title()` | `sb.title().await?` |
| `sb.get_current_url()` | `sb.current_url().await?` |
| `sb.get_attribute(sel, attr)` | `sb.attribute(sel, attr).await?` |
| `sb.get_page_source()` | `sb.page_source().await?` |
| `sb.get_cookies()` | `sb.cookies().await?` |
| `sb.get_window_size()` | `sb.window_size().await?` |
| `sb.type(sel, text)` | `sb.type_text(sel, text).await?` (alias `sb.r#type(...)`) |

### `BrowserConfig` and UC Mode

```rust
use seleniumbase_rs::prelude::*;

let config = BrowserConfig::builder()
    .browser(Browser::Chrome)
    .mode(DriverMode::Uc)
    .headless(false)
    .window_size(1440, 900)
    .build()?;
let mut sb = BaseCase::new(config).await?;
```

### Error Handling and Remediation

Every fallible method returns `Result<T, SeleniumBaseError>`. Match on `err.kind()` (`ErrorKind`) for structured branching and inspect `err.remediation()` for actionable recovery hints (missing driver, timeout, stale element, selector mismatch).

### `testing` and `bdd` Fixtures

- Enable `features = ["testing"]` for `#[rstest]` fixtures `sb: Sb` (WebDriver) and `sb_cdp: SbCdp` (Pure CDP). Control runs with `SB_HEADLESS=1`, `SB_BROWSER=chrome|firefox|edge|safari`, `SB_MODE=cdp|webdriver|uc`, `SB_BASE_URL=...`.
- Enable `features = ["bdd"]` for Gherkin `.feature` execution via `rstest-bdd` with built-in browser step definitions.
