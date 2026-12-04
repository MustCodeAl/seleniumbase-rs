---
title: "Pure CDP: Page"
sidebarTitle: "Page"
description: "Navigate a tab, run JavaScript, and read the page. Locators cover the elements."
---

<Note>

Methods are listed as `name(arguments)`, called on a `Page`. End an async call with `.await?`. Almost every method returns `Result`. Selectors and the reading guide are in [Reading the API reference](/api/api_reference#reading-this-page). Elements are a [Locator](/api/pure-cdp/locator), not methods on the page.

</Note>

A `Page` is one tab: a cheap handle you clone. Get one from [Browser](/api/pure-cdp/browser). It waits **7 seconds** unless you call `with_timeout(timeout)`, which returns a handle to the same tab. Locators created afterwards inherit that timeout.

There is no public method that switches into a frame, and none that accepts or dismisses a JavaScript dialog (`alert`, `confirm`, `prompt`). A locator searches into frames on its own, including frames of another origin (a plain locator stops at the first frame that holds a match; a strict one counts every frame). A raw DevTools command goes through `execute`.

## The handle

| Method | Description |
|--------|-------------|
| `id()` | DevTools target id of the tab. |
| `devtools_target()` | Returns `(DevToolsEndpoint, String)`: this page's browser DevTools endpoint and target id. |
| `browser()` | The `Browser` that owns it. |
| `timeout()` | How long this handle waits, as a `Duration`. |
| `with_timeout(timeout)` | A handle to the same tab with a different wait. |
| `locator(selector)` | A lazy `Locator`. Nothing is looked up until it is used. |
| `expect()` | A `PageExpect` for the title and URL. See [Locator](/api/pure-cdp/locator). |
| `mouse()` | The tab's `Mouse`. See [Input](/api/pure-cdp/input). |
| `keyboard()` | The tab's `Keyboard`. |
| `human(behavior)` | A `Human` pointer that follows `behavior`. |
| `api()` | An `ApiClient` bound to this tab's live cookies for REST and GraphQL requests. |
| `clock()` | A `VirtualClock` handle to freeze, resume, or fast-forward browser time. See [State](/api/pure-cdp/state#virtual-clock). |
| `start_video()` / `start_video_with(options)` | Starts CDP screencast capture (`VideoRecorder`). See [Network](/api/pure-cdp/network#video-capture). |
| `start_js_coverage()` / `start_js_coverage_with(options)` | Starts V8 precise JavaScript coverage (`JsCoverageRecorder`). See [State](/api/pure-cdp/state#javascript-code-coverage). |
| `add_virtual_authenticator(options)` | Attaches a virtual WebAuthn/passkey authenticator (`VirtualAuthenticator`). See [State](/api/pure-cdp/state#passkeys-and-webauthn). |
| `replay_har(har)` / `replay_har_with(har, options)` / `replay_har_file(path, options)` | Replays recorded HAR 1.2 responses offline through request interception (`HarReplayer`). See [Network](/api/pure-cdp/network#offline-har-replay). |
| `bring_to_front()` | Brings the tab to the foreground. |
| `close()` | Closes the tab and waits until the browser no longer lists it. |
| `events()` | An `Events` handle for this tab's DevTools events. |
| `execute(method, params)` | Sends one DevTools command. `params` and the result are JSON `Value`s. |

## Navigation

`goto` navigates and waits for the load. A URL with no scheme is opened over HTTPS. A navigation that the browser reports as aborted because a download started is not an error. A same-document change (a `#fragment`) does not wait for a load event. With the `plugins` feature, each plugin's `before_navigate` runs first and may cancel the navigation or send it elsewhere.

| Method | Description |
|--------|-------------|
| `goto(url)` | Opens `url` and waits for the load. |
| `goto_if_not_url(url)` | `goto`, unless the tab is already on that address. `https://example.com` and `https://example.com/` count as the same page. |
| `reload()` | Reloads and waits for the load. |
| `hard_reload()` | Reloads, bypassing the cache, and waits for the load. |
| `back()` | Goes back one step. Does nothing at the start of the history. |
| `forward()` | Goes forward one step. Does nothing at the end of the history. |
| `wait_for_load()` | Waits until the page has loaded. |
| `wait_for_function(expression)` | Waits until the JavaScript expression is truthy, within the page timeout. |
| `wait_for_any(locators, state)` | Waits until one locator reaches a `State`. Returns that locator's index (`usize`). |

`State` is `Present` (in the DOM), `Visible` (rendered with a non-zero size), `Hidden` (nothing visible; hidden matches may still exist) or `Absent` (gone from the DOM).

## What the tab shows

| Method | Description |
|--------|-------------|
| `url()` | Current URL (`window.location.href`). |
| `title()` | Document title. |
| `content()` | Current HTML, including changes scripts have made (`document.documentElement.outerHTML`). |
| `origin()` | Document origin, such as `https://example.com`. |
| `user_agent()` | `navigator.userAgent`. |
| `locale_code()` | `navigator.language`, or the first of `navigator.languages` when that is empty. |
| `screen_rect()` | The monitor (`window.screen`) as a `ScreenRect`: width, height, available size and origin, colour depth and pixel depth. Not the browser window. |
| `info()` | `PageInfo`: target id, URL and title. |
| `is_online()` | Whether the browser reports network access (`navigator.onLine`). |
| `active_element_css()` | A short CSS selector for the focused element, or `body` when nothing is focused. |
| `active_element()` | A `Locator` for the element that was focused when this was called. It does not follow focus afterwards. |
| `click_active_element()` | Calls `click()` on `document.activeElement`. The page sees a click, not a mouse move. |
| `fill_form(&data)` | Automatically populates form fields on the page from a serializable struct `&T`. |
| `human_click(selector)` | Clicks an element using curved Bézier cursor movement and randomized human-like dwell timing. |
| `human_type(selector, text)` | Types text into an element with humanized typing cadence and inter-keystroke delays. |
| `metadata()` | Extracts structured metadata (`PageMetadata`: SEO title, description, OpenGraph, Twitter Cards, canonical URL) from the `<head>`. |
| `json_ld::<T>()` | Extracts and deserializes Schema.org JSON-LD structured data (`Vec<T>`) from `<script type="application/ld+json">` tags. |
| `table(selector)` | Extracts an HTML table matching `selector` into structured `TableData` with headers and rows. |
| `markdown()` | Converts the page HTML into clean, LLM-ready Markdown, removing navigation, footers, scripts, and clutter. |
| `js_errors()` | Uncaught script errors and unhandled rejections in the current document, oldest first. Cleared on navigation. A failed image load is not included. |
| `assert_no_js_errors()` | Fails with `AssertionFailed` if `js_errors` is not empty. |
| `scroll(to)` | Scrolls the page. `to` is a `Scroll`: `Top`, `Bottom`, `To(pixels)`, `By(pixels)`, `PageDown(fraction)` or `PageUp(fraction)`. |
| `screenshot()` | Viewport PNG bytes (`Vec<u8>`). |
| `pdf()` | The page printed to PDF bytes, with backgrounds. |

## Scripts and styles

`evaluate` runs JavaScript in the page and returns a JSON `Value`. `evaluate_as` deserializes that value into `T`. A Content Security Policy does not block `evaluate`. It can block a tag.

| Method | Description |
|--------|-------------|
| `evaluate(expression)` | Runs JavaScript. Returns a `Value`. |
| `evaluate_as(expression)` | Same, deserialized into the caller's type. |
| `add_script_tag(source)` | Adds a `<script>` to the current document and waits for it. `TagSource::url(url)` loads a file, up to the page timeout. `TagSource::content(code)` runs inline. |
| `add_style_tag(source)` | Adds a stylesheet the same way: a `<link>` for a URL, a `<style>` for content. |
| `add_init_script(source)` | Runs `source` in every document this tab loads from now on, before the page's own scripts, including frames. Returns an `InitScriptId`. The document already open is left as it is. |
| `remove_init_script(id)` | Stops that init script for documents loaded from now on. |

## Accessibility (`axe-core`)

`seleniumbase-rs` bundles pinned `axe-core` (`AXE_CORE_VERSION = "4.14.1"`, MPL-2.0) and evaluates it directly inside the page, so audits work offline and under strict `script-src` Content Security Policies.

| Method | Description |
|--------|-------------|
| `assert_accessibility()` | Runs `axe-core` with `AccessibilityOptions::default()` (`WcagLevel::Wcag22Aa`) and fails with `AssertionFailed` if any violation is found. |
| `assert_accessibility_with(&options)` | Runs `axe-core` with custom `AccessibilityOptions` and fails if any violation meets `minimum_impact` (or any violation when unset). |
| `accessibility_report()` | Runs default WCAG 2.2 AA checks and returns an `AccessibilityReport` without failing on violations. |
| `accessibility_report_with(&options)` | Runs custom checks and returns an `AccessibilityReport`. |

`AccessibilityOptions::builder()` configures: `wcag_level(WcagLevel)` (`Wcag2A`, `Wcag2Aa`, `Wcag2Aaa`, `Wcag21A`, `Wcag21Aa`, `Wcag22Aa`, `All`), `best_practices(bool)`, `extra_tag(tag)` / `extra_tags(iter)`, `enable_rule(id)` / `enabled_rules(iter)`, `disable_rule(id)` / `disabled_rules(iter)`, `include(css)` / `exclude(css)`, `minimum_impact(AccessibilityImpact)` (`Minor`, `Moderate`, `Serious`, `Critical`), `iframes(bool)`, `frame_wait(Duration)`, `include_passes(bool)`, and `source(AccessibilitySource)` (`Bundled`, `Script(String)`, `Url(String)`).

`AccessibilityReport` exposes `url`, `timestamp`, `engine_name`, `engine_version`, `violations` (`Vec<AccessibilityViolation>`), `incomplete`, `passes` (`Vec<AccessibilityRuleSummary>`), `inapplicable`, and `inapplicable_count`, plus `is_clean()`, `violation_count()`, `total_violating_nodes()`, `violations_at_least(impact)`, `has_violations_at_least(impact)`, `format_summary()`, and `save_json(path)`.

```rust,no_run
use seleniumbase_rs::sb_cdp::{
    AccessibilityImpact, AccessibilityOptions, Page, WcagLevel,
};

async fn audit_page(page: &Page) -> seleniumbase_rs::Result<()> {
    page.assert_accessibility().await?;

    let opts = AccessibilityOptions::builder()
        .wcag_level(WcagLevel::Wcag21Aa)
        .minimum_impact(AccessibilityImpact::Serious)
        .exclude(".third-party-widget")
        .build()?;
    let report = page.accessibility_report_with(&opts).await?;
    report.save_json("latest_logs/a11y-report.json")?;
    Ok(())
}
```

## In-test API client

`page.api()` returns a synchronous `ApiClient` backed by this tab's live cookies, so backend REST and GraphQL checks reuse the authenticated browser session.

| Type | Key methods |
|------|-------------|
| `ApiClient` | `new()`, `from_cookies(cookies)`, `base_url(url)`, `header(name, val)`, `bearer_token(token)`, `timeout(duration)`, `request(method, url)`, `get(url)`, `post(url, &json)`, `put(url, &json)`, `patch(url, &json)`, `delete(url)`, `graphql(url, query, variables)`. |
| `ApiRequestBuilder` | `header(name, val)`, `query(key, val)`, `json(&val)`, `body(text)`, `send().await? -> ApiResponse`. |
| `ApiResponse` | `status()`, `url()`, `headers()`, `into_headers()`, `header(name)`, `body()`, `json()`, `json_as::<T>()`, `json_path(path)`, `assert_status(code)`, `assert_status_ok()`, `assert_header(name, val)`, `assert_header_contains(name, sub)`, `assert_body_contains(sub)`, `assert_json_path(path, &val)`, `assert_json_contains(&val)`. |

```rust,no_run
use seleniumbase_rs::json::json;
use seleniumbase_rs::sb_cdp::Page;

async fn verify_backend(page: &Page) -> seleniumbase_rs::Result<()> {
    let api = page.api().base_url("https://app.example.com");
    let me = api.get("/api/me").await?;
    me.assert_status_ok()?
        .assert_json_path("user.role", &json!("admin"))?;

    let gql = api
        .graphql("/graphql", "query { viewer { id } }", None)
        .await?;
    gql.assert_status(200)?
        .assert_json_contains(&json!({ "data": { "viewer": {} } }))?;
    Ok(())
}
```

## Web Vitals budgets

| Method | Description |
|--------|-------------|
| `web_vitals()` | Evaluates a `PerformanceObserver` / `PerformanceNavigationTiming` probe and returns `WebVitals` (`lcp_ms`, `cls`, `inp_ms`, `fcp_ms`, `ttfb_ms`, each `Option<f64>`). |
| `assert_web_vitals(&budget)` | Captures Web Vitals and verifies them against `WebVitalsBudget`, returning `WebVitalsReport` (`vitals`, `passed`, `violations`) or failing with `AssertionFailed`. |

Build budgets with `WebVitalsBudget::new()` or `WebVitalsBudget::good()` (`LCP <= 2500ms`, `CLS <= 0.1`, `INP <= 200ms`), and chain `max_lcp_ms`, `max_cls`, `max_inp_ms`, `max_fcp_ms`, and `max_ttfb_ms`.

```rust,no_run
use seleniumbase_rs::sb_cdp::{Page, WebVitalsBudget};

async fn check_perf(page: &Page) -> seleniumbase_rs::Result<()> {
    let budget = WebVitalsBudget::good().max_ttfb_ms(800.0);
    let report = page.assert_web_vitals(&budget).await?;
    assert!(report.passed);
    Ok(())
}
```

## Security headers and cookies

| Method | Description |
|--------|-------------|
| `security_headers()` | Fetches HTTP response headers for the current page URL using active session cookies (`BTreeMap<String, String>`). |
| `assert_security_headers(&policy)` | Verifies response headers against `SecurityHeaderPolicy`, returning `SecurityHeaderReport` (`url`, `headers`, `passed`, `findings`) or failing with `AssertionFailed`. |
| `assert_cookie_security(&policy)` | Audits all browser cookies against `CookieSecurityPolicy`, returning `CookieSecurityReport` (`checked_count`, `passed`, `findings`) or failing with `AssertionFailed`. |

- `SecurityHeaderPolicy`: presets `new()`, `baseline()` (CSP, `X-Frame-Options`, `X-Content-Type-Options: nosniff`), and `strict()` (all six standard security headers); builders `require_csp`, `require_hsts`, `require_x_frame_options`, `require_x_content_type_options`, `require_referrer_policy`, `require_permissions_policy`, and `require_header(name, expected_substring)`.
- `CookieSecurityPolicy`: presets `new()` and `strict()` (`Secure`, `HttpOnly`, `SameSite` in `{Strict, Lax}`); builders `require_secure`, `require_http_only`, `allowed_same_site`, `require_path`, `expected_domain`, and `ignore_cookie`.

```rust,no_run
use seleniumbase_rs::sb_cdp::{CookieSecurityPolicy, Page, SecurityHeaderPolicy};

async fn verify_hardening(page: &Page) -> seleniumbase_rs::Result<()> {
    page.assert_security_headers(&SecurityHeaderPolicy::strict()).await?;
    let cookie_policy = CookieSecurityPolicy::strict().ignore_cookie("theme");
    page.assert_cookie_security(&cookie_policy).await?;
    Ok(())
}
```

## Captcha

`solve_captcha` looks for the first supported widget (Cloudflare Turnstile, reCAPTCHA, hCaptcha, Friendly Captcha, DataDome), in the page, its open shadow roots and the frames it can read. A checkbox that is not part of a challenge is not touched. The press uses trusted pointer events. It returns `Some(Captcha)` for the widget it tried, or `None` when the page shows none. It returns `Captcha` (the error) when the widget was pressed the allowed number of times and the page never showed that it cleared.

`solve_captcha_with(options)` is the same and returns `Option<Solved>`: the widget, how many presses, the `Evidence` that it cleared (`Token`, `Marker`, `Cookie`, `Navigated`, `WidgetState`, `WidgetGone`) or `None` when that cannot be seen, and the elapsed `Duration`.

`SolveOptions::new()` is the default (up to three presses in one round). `locate_timeout`, `interstitial_timeout`, `settle`, `verify_timeout`, `attempts`, `backoff`, `retry_policy`, `rounds`, `cooldown`, `rotate_proxy_after`, `rotate_fingerprint_after`, `clearance_cookie`, `success_marker` and `behavior` each return a new options value. `attempts_allowed` and `rounds_allowed` are at least one; `cooldown_between_rounds` is the wait between rounds; `verify_timeout_allowed` is the time allowed for the page to show a result after a press, as `verify_timeout` set it (the layer that waits for a result itself, such as the stealth scraper waiting for the clearance cookie, reads it here); `proxy_rotation_due(failed_rounds)` and `fingerprint_rotation_due(failed_rounds)` say whether a rotation is due after that many rounds in a row without a result. The solver applies `rounds`, `cooldown` and `clearance_cookie` itself; a `Page` has no proxy list and cannot change its fingerprint, so `rotate_proxy_after` and `rotate_fingerprint_after` only carry the setting for the layer that owns them. `Solved::rounds` is how many rounds the call made.

A challenge page that shows no widget (an interstitial such as "Just a moment...") is waited out for `interstitial_timeout` (20 s by default) before the page that is left is looked at for a widget; a reading that fails while the page is being replaced is read again, and any other failed reading is an error at once. A page that is still a challenge page when the time is up (at most `locate_timeout` and `interstitial_timeout` together) fails with `ErrorKind::WaitTimeout` rather than answering `None`.

## Messenger, fingerprint, WebRTC, breakpoint

| Method | Description |
|--------|-------------|
| `activate_messenger()` | Loads the in-page messenger. A navigation drops it. The methods below load it themselves when it is missing. |
| `set_messenger_theme(settings)` | How later messages look and where they sit. `settings` converts into `MessengerSettings` (`MessengerTheme` or `MessengerLocation` change one part). |
| `post_message(message, options)` | Shows `message` as text, not HTML. `options` is `MessageOptions`. When pause is set, the call waits out the message duration. |
| `apply_fingerprint(fingerprint)` | Extension method via `seleniumbase_rs_stealth::client::apply::PageFingerprintExt`: applies a `Fingerprint` to this tab. What a plan contains is on [State](/api/pure-cdp/state). |
| `capture_fingerprint()` | Extension method via `PageFingerprintExt` (`seleniumbase-rs-stealth`): reads what this tab shows a page, as a `CapturedFingerprint`. Prefer an `https:` page or `about:blank` for a full reading. `captured.contradictions()` lists where the page disagrees with itself; see [Consistency](/stealth/identity/fingerprints#consistency). |
| `compare_fingerprint(expected)` | Extension method via `PageFingerprintExt` (`seleniumbase-rs-stealth`): captures, then compares with `expected`. Returns a `FingerprintComparison`. |
| `shield_webrtc()` | Relay-only WebRTC in this tab, now and on later pages. No host, `.local` or public candidate, and no STUN server. |
| `webrtc_report()` | Gathers local ICE candidates (no STUN server) into a `WebRtcReport`. The page must be allowed to use WebRTC. |
| `breakpoint(message)` | Pauses for a person at the terminal: `c` continues, `s` saves a screenshot, `src` saves the page source, `q` stops the test. Skipped when stdin is not a terminal, and when `SB_BREAKPOINTS` is `0`. |
| `is_skipped()` / `skip_reason()` | Reports whether `skip_test` marked this page's test skipped, and the recorded reason (`Option<String>`). |
| `gui_click_captcha()` / `gui_captcha_plan()` *(feature `gui`)* | Attempts the first supported CAPTCHA widget with the OS pointer, or computes its `ClickPlan` without clicking. |

Cookies, storage, window bounds, emulation, virtual clock, JS code coverage, and virtual WebAuthn authenticators are on [State](/api/pure-cdp/state). Network interception, HAR recording/replay, tracing, CI video capture, and downloads are on [Network](/api/pure-cdp/network).
