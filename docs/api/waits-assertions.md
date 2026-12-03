---
title: "Waits and assertions"
sidebarTitle: "Waits and assertions"
description: "Wait for elements and text, run DOM, accessibility, Web Vitals, security, API, and deferred assertions."
---

<Note>

Methods are listed as `name(arguments)`, called on a `BaseCase` as `sb.name(...).await?`. The argument names, the selector syntax and the return types are explained in [Reading the API reference](/api/api_reference#reading-this-page).

</Note>

## Waits

| Method | Description |
|--------|-------------|
| `wait_for_element(selector)` | Waits for element visible (Python's alias of `wait_for_element_visible`), for the default timeout; `.timeout(Duration)` sets another. |
| `wait_for_element_present(selector, timeout)` | Waits for element in DOM. |
| `wait_for_element_visible(selector, timeout)` | Waits for element visible. |
| `wait_for_element_not_visible(selector, timeout)` | Waits for element invisible. |
| `wait_for_element_clickable(selector, timeout)` | Waits for element clickable. |
| `wait_for_element_absent(selector, timeout)` | Waits for element removed. |
| `wait_for_text_visible(text, selector, timeout_secs)` | Waits until the element shows the text (pass `"body"` for the whole page). |
| `wait_for_text_not_visible(text, selector, timeout_secs)` | Waits until the element no longer shows the text. |
| `wait_for_text(text, selector, timeout_secs)` | Waits until the element's text contains `text`; the same as `wait_for_text_visible`. |
| `wait_for_exact_text(text, selector, timeout_secs)` | Waits until the element's text equals `text` (whitespace at the ends ignored). |
| `wait_for_ready_state_complete()` | Waits for `document.readyState === 'complete'`. |
| `set_time_limit(seconds)` | Fails the test at its next open, wait or element action once it has run longer than this. |
| `set_timeout(seconds)` | Sets the default implicit wait timeout. |
| `set_default_timeout(seconds)` / `reset_default_timeout()` | Changes the default wait (1 to 60 seconds) and puts it back. |
| `sleep(seconds)` | Async sleep helper. |
| `wait(seconds)` | The same as `sleep`; takes whole or fractional seconds (`wait(2)`, `wait(0.5)`). |

See [Waits and Assertions](/guides/write-tests/utilities#waits-and-assertions) for detailed examples.

## Assertions

| Method | Description |
|--------|-------------|
| `assert_title(expected)` | Asserts page title equals `expected`. |
| `assert_text_visible(text, selector)` | Asserts text visible. |
| `assert_text_not_visible(text, selector)` | Asserts text not visible. |
| `assert_text(text, selector)` | Waits for the element to show the text, then asserts it. Same as `assert_text_visible`. |
| `assert_exact_text(text, selector)` | Asserts the element's text equals `text` exactly (whitespace at the ends ignored); waits like `assert_text`. |
| `assert_element(selector)` | Waits for the element to be visible and asserts it. Alias for `assert_element_visible`. |
| `assert_element_visible(selector)` | Asserts element is visible. |
| `assert_element_not_visible(selector)` | Asserts element is not visible. |
| `assert_element_present(selector)` | Asserts element exists in the DOM, visible or hidden. |
| `assert_element_absent(selector)` | Waits for the element to be removed from the DOM or not present (SeleniumBase parity). |
| `assert_attribute(selector, attr, value)` | Asserts the attribute equals `value`, polling until the default timeout. |
| `assert_url_contains(fragment)` | Asserts current URL contains fragment. |
| `assert_no_404_errors()` | Fails if any same-origin link returns HTTP 404. |
| `assert_link_text(text)` | Asserts a link with exact text exists. |
| `assert_any_of_elements_visible(selectors)` | Asserts at least one selector is visible. |
| `assert_equal(first, second)` | Asserts two values are equal. |
| `assert_not_equal(first, second)` | Asserts two values are not equal. |
| `assert_in(item, &container)` | Asserts `item` is in `container`, as Python's `first in second`: an element of a slice, array or `Vec` (`assert_in(2, &[1, 2, 3])`), or a substring or character of a string (`assert_in("ell", "hello")`). |
| `assert_not_in(item, container)` | Asserts `item` is not in `container`. |
| `assert_true(value)` | Asserts `value` is true. |
| `assert_false(value)` | Asserts `value` is false. |
| `assert_raises(closure)` | Asserts `closure` returns an error. |

## Deferred assertions

Deferred assertions check the page at once, collect failures (with the URL of
the page each one saw) and report them together when `process_deferred_asserts`
is called. Useful for soft assertions.

| Method | Description |
|--------|-------------|
| `deferred_assert_element(selector)` | Checks the element is visible; records a failure if not. |
| `deferred_assert_text(text, selector)` | Checks the element contains the text; records a failure if not. |
| `deferred_assert_element_present(selector)` | Checks the element is in the page, visible or not. |
| `deferred_assert_exact_text(text, selector)` | Checks the element's text is exactly `text`. |
| `deferred_assert_non_empty_text(selector)` | Checks the element shows some text. |
| `deferred_check_window(name, level)` | Runs `check_window` and records a difference as a failure. |
| `process_deferred_asserts()` | Fails if any deferred assertion failed. |

## Accessibility (`axe-core`)

`BaseCase` injects the bundled `axe-core` `4.14.1` engine (offline, CSP-safe) and shares the same `AccessibilityOptions`, `WcagLevel`, `AccessibilityImpact`, `AccessibilitySource`, and `AccessibilityReport` types as [Pure CDP Page](/api/pure-cdp/page#accessibility-axe-core).

| Method | Description |
|--------|-------------|
| `assert_accessibility()` | Runs default WCAG 2.2 Level AA checks (`AccessibilityOptions::default()`) and fails with `AssertionFailed` on any violation. |
| `assert_accessibility_with(&options)` | Runs checks configured by `AccessibilityOptions` and fails when violations meet `minimum_impact`. |
| `accessibility_report()` | Returns the full `AccessibilityReport` without failing on violations. |
| `accessibility_report_with(&options)` | Returns an `AccessibilityReport` for custom options. |

## In-test API client, Web Vitals, and security checks

Verify backend APIs with the active session's cookies, enforce Core Web Vitals budgets, and assert HTTP security header and cookie policies directly from a `BaseCase` test. All option and report types live in `seleniumbase_rs::sb_cdp` (documented on [Pure CDP Page](/api/pure-cdp/page)).

| Method | Description |
|--------|-------------|
| `api()` | Async. Snapshots the session's active cookies and current HTTP/HTTPS URL into an `ApiClient` for REST and GraphQL requests (`get`, `post`, `put`, `patch`, `delete`, `graphql`, `request`). |
| `web_vitals()` | Captures `WebVitals` (`lcp_ms`, `cls`, `inp_ms`, `fcp_ms`, `ttfb_ms`) from `PerformanceObserver` / `PerformanceNavigationTiming`. |
| `assert_web_vitals(&budget)` | Captures Web Vitals and verifies them against `WebVitalsBudget`, returning `WebVitalsReport` or failing with `AssertionFailed`. |
| `security_headers()` | Fetches lowercased HTTP response headers for the current URL using active session cookies (`BTreeMap<String, String>`). |
| `assert_security_headers(&policy)` | Evaluates response headers against `SecurityHeaderPolicy` (`baseline()`, `strict()`, or custom rules), returning `SecurityHeaderReport`. |
| `assert_cookie_security(&policy)` | Audits all session cookies against `CookieSecurityPolicy` (`Secure`, `HttpOnly`, `SameSite`, `Path`, `Domain`), returning `CookieSecurityReport`. |

<CodeGroup>

```rust,no_run Accessibility & Web Vitals
use seleniumbase_rs::BaseCase;
use seleniumbase_rs::sb_cdp::{
    AccessibilityImpact, AccessibilityOptions, WcagLevel, WebVitalsBudget,
};

async fn quality_checks(sb: &BaseCase) -> seleniumbase_rs::Result<()> {
    let a11y = AccessibilityOptions::builder()
        .wcag_level(WcagLevel::Wcag22Aa)
        .minimum_impact(AccessibilityImpact::Serious)
        .build()?;
    sb.assert_accessibility_with(&a11y).await?;

    let budget = WebVitalsBudget::good().max_ttfb_ms(800.0);
    sb.assert_web_vitals(&budget).await?;
    Ok(())
}
```

```rust,no_run API & Security
use seleniumbase_rs::BaseCase;
use seleniumbase_rs::json::json;
use seleniumbase_rs::sb_cdp::{CookieSecurityPolicy, SecurityHeaderPolicy};

async fn backend_and_security(sb: &BaseCase) -> seleniumbase_rs::Result<()> {
    let api = sb.api().await?;
    api.get("/api/profile")
        .await?
        .assert_status_ok()?
        .assert_json_path("authenticated", &json!(true))?;

    sb.assert_security_headers(&SecurityHeaderPolicy::baseline()).await?;
    sb.assert_cookie_security(&CookieSecurityPolicy::strict()).await?;
    Ok(())
}
```

</CodeGroup>
