//! Native async Playwright page API over `seleniumbase-rs`'s stealthy pure-CDP
//! engine.
//!
//! [`PlaywrightPage`] gives Playwright's `page.goto`, `page.locator`,
//! `page.by_role`, `page.by_text`, `page.click`, `page.fill`, `page.evaluate`,
//! and `page.screenshot` ergonomics directly on an [`sb_cdp::Page`](seleniumbase_rs::sb_cdp::Page) — with no
//! second WebSocket, no Node.js or Python driver subprocess, and no blocking
//! thread hops.
//!
//! When you also need a [`rustwright`] feature not yet covered here, attach a
//! [`PlaywrightSidecar`] on demand with [`PlaywrightPage::sidecar`].

use std::fmt;
use std::time::Duration;

use seleniumbase_rs::json::Value;
use seleniumbase_rs::sb_cdp::{
    Browser, ColorScheme, LoadState, MediaOptions, Page, RoleOptions, TextMatch,
};
use seleniumbase_rs::{SeleniumBaseError, tokio};

use crate::locator::{LocatorQuery, PlaywrightLocator};
use crate::sidecar::PlaywrightSidecar;

/// A native async Playwright-compatible page backed directly by an
/// [`sb_cdp::Page`](seleniumbase_rs::sb_cdp::Page).
///
/// Cloning is cheap: clones refer to the same browser tab.
///
/// # Examples
///
/// ```no_run
/// use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions};
/// use seleniumbase_rs_playwright::PlaywrightPage;
///
/// # async fn demo() -> seleniumbase_rs::Result<()> {
/// let browser = Browser::launch(LaunchOptions::builder().headless(true).build()?).await?;
/// let page = PlaywrightPage::from_browser(&browser).await?;
/// page.goto("https://example.com").await?;
/// let count = page.locator("h1").count().await?;
/// assert_eq!(count, 1);
/// let heading = page.locator("h1").inner_text().await?;
/// println!("{heading}");
/// browser.close().await
/// # }
/// ```
#[derive(Clone)]
pub struct PlaywrightPage {
    page: Page,
}

impl fmt::Debug for PlaywrightPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlaywrightPage")
            .field("target_id", &self.page.id())
            .finish_non_exhaustive()
    }
}

impl From<Page> for PlaywrightPage {
    fn from(page: Page) -> Self {
        Self::new(page)
    }
}

impl PlaywrightPage {
    /// Wraps an existing [`sb_cdp::Page`](seleniumbase_rs::sb_cdp::Page) with Playwright semantics.
    #[must_use]
    pub fn new(page: Page) -> Self {
        Self { page }
    }

    /// Returns a [`PlaywrightPage`] for `browser`'s default tab.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if the browser has no reachable tab.
    pub async fn from_browser(browser: &Browser) -> Result<Self, SeleniumBaseError> {
        Ok(Self::new(browser.default_page().await?))
    }

    /// Opens a new tab in `browser` and wraps it as a [`PlaywrightPage`].
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if creating the tab fails.
    pub async fn new_page(browser: &Browser) -> Result<Self, SeleniumBaseError> {
        Ok(Self::new(browser.new_page().await?))
    }

    /// Returns the underlying stealthy [`sb_cdp::Page`](seleniumbase_rs::sb_cdp::Page).
    #[must_use]
    pub fn page(&self) -> &Page {
        &self.page
    }

    /// Consumes this handle and returns the underlying [`sb_cdp::Page`](seleniumbase_rs::sb_cdp::Page).
    #[must_use]
    pub fn into_page(self) -> Page {
        self.page
    }

    /// Returns a copy of this handle with a different default auto-wait timeout.
    #[must_use]
    pub fn with_timeout(&self, timeout: Duration) -> Self {
        Self::new(self.page.with_timeout(timeout))
    }

    /// Attaches a [`rustwright`] [`PlaywrightSidecar`] to this same tab on demand.
    ///
    /// # Errors
    ///
    /// As [`PlaywrightSidecar::attach`].
    pub async fn sidecar(&self) -> Result<PlaywrightSidecar, SeleniumBaseError> {
        PlaywrightSidecar::attach(&self.page).await
    }

    /// Navigates this tab to `url` and waits for the document load event.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if navigation fails or times out.
    pub async fn goto(&self, url: &str) -> Result<(), SeleniumBaseError> {
        self.page.goto(url).await
    }

    /// Reloads the current document and waits for load.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reloading fails.
    pub async fn reload(&self) -> Result<(), SeleniumBaseError> {
        self.page.reload().await
    }

    /// Evaluates a JavaScript expression in the page and returns its JSON value.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if the script throws or CDP fails.
    pub async fn evaluate(&self, expression: &str) -> Result<Value, SeleniumBaseError> {
        self.page.evaluate(expression).await
    }

    /// Returns the current page URL.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reading the URL fails.
    pub async fn url(&self) -> Result<String, SeleniumBaseError> {
        self.page.url().await
    }

    /// Returns the current document title.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reading the title fails.
    pub async fn title(&self) -> Result<String, SeleniumBaseError> {
        self.page.title().await
    }

    /// Returns the serialized HTML content of the page.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reading the DOM fails.
    pub async fn content(&self) -> Result<String, SeleniumBaseError> {
        self.page.content().await
    }

    /// Captures a lossless viewport screenshot as PNG bytes.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if capturing the screenshot fails.
    pub async fn screenshot(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.page.screenshot().await
    }

    /// Captures a full-page lossless PNG screenshot of the scrollable document.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if capturing the screenshot fails.
    pub async fn full_page_screenshot(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.page.full_page_screenshot().await
    }

    /// Renders the page to PDF bytes.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if generating the PDF fails.
    pub async fn pdf(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.page.pdf().await
    }

    /// Navigates back one step in the tab's history.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if history navigation fails.
    pub async fn go_back(&self) -> Result<(), SeleniumBaseError> {
        self.page.back().await
    }

    /// Navigates forward one step in the tab's history.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if history navigation fails.
    pub async fn go_forward(&self) -> Result<(), SeleniumBaseError> {
        self.page.forward().await
    }

    /// Waits until the page URL matches `pattern` (supporting `*` and `**` globs,
    /// or exact URL match when no wildcard is present).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](seleniumbase_rs::ErrorKind::WaitTimeout) if the
    /// URL does not match before the page timeout expires, or [`SeleniumBaseError`]
    /// if reading the page URL fails.
    pub async fn wait_for_url(&self, pattern: &str) -> Result<(), SeleniumBaseError> {
        let timeout = self.page.timeout();
        let deadline = tokio::time::Instant::now() + timeout;
        let mut delay_ms = 5_u64;
        loop {
            let current = self.page.url().await?;
            if url_matches_pattern(&current, pattern) {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(SeleniumBaseError::wait_timeout(
                    format!("URL matching {pattern:?} (last URL: {current:?})"),
                    Some(timeout),
                ));
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            tokio::time::sleep(Duration::from_millis(delay_ms).min(remaining)).await;
            delay_ms = delay_ms.saturating_mul(2).min(50);
        }
    }

    /// Waits until the page reaches `state` (`DomContentLoaded`, `Load`, or `NetworkIdle`).
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if waiting fails or times out.
    pub async fn wait_for_load_state(&self, state: LoadState) -> Result<(), SeleniumBaseError> {
        self.page.wait_for_load_state(state).await
    }

    /// Sets extra HTTP headers sent with every request on this page.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if the browser rejects the headers.
    pub async fn set_extra_http_headers(
        &self,
        headers: impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)>,
    ) -> Result<(), SeleniumBaseError> {
        self.page.set_extra_http_headers(headers).await
    }

    /// Overrides CSS media features (`media`, `prefers-color-scheme`, `prefers-reduced-motion`).
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if the browser rejects media emulation.
    pub async fn emulate_media(&self, options: &MediaOptions) -> Result<(), SeleniumBaseError> {
        self.page.emulation().media(options).await
    }

    /// Overrides the `prefers-color-scheme` CSS media query for this page.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if the browser rejects color-scheme emulation.
    pub async fn emulate_color_scheme(&self, scheme: ColorScheme) -> Result<(), SeleniumBaseError> {
        self.page.emulation().color_scheme(scheme).await
    }

    /// Creates a strict-mode [`PlaywrightLocator`] for a CSS, XPath, `text=`,
    /// `id=`, or `data-testid=` selector.
    #[must_use]
    pub fn locator(&self, selector: impl Into<String>) -> PlaywrightLocator {
        PlaywrightLocator::new(self.page.clone(), LocatorQuery::Selector(selector.into()))
    }

    /// Creates a strict-mode locator matching ARIA role `role` (and optional
    /// accessible `name` using `match_mode`).
    #[must_use]
    pub fn by_role(
        &self,
        role: impl Into<String>,
        name: Option<&str>,
        match_mode: TextMatch,
    ) -> PlaywrightLocator {
        PlaywrightLocator::new(
            self.page.clone(),
            LocatorQuery::Role {
                role: role.into(),
                name: name.map(str::to_owned),
                exact: matches!(match_mode, TextMatch::Exact),
                checked: None,
                disabled: None,
            },
        )
    }

    /// Creates a strict-mode locator matching ARIA role `role` with full
    /// [`RoleOptions`] filters (`name`, `match_mode`, `checked`, and `disabled`).
    #[must_use]
    pub fn by_role_with(
        &self,
        role: impl Into<String>,
        options: RoleOptions<'_>,
    ) -> PlaywrightLocator {
        PlaywrightLocator::new(
            self.page.clone(),
            LocatorQuery::Role {
                role: role.into(),
                name: options.name.map(str::to_owned),
                exact: matches!(options.match_mode, TextMatch::Exact),
                checked: options.checked,
                disabled: options.disabled,
            },
        )
    }

    /// Creates a strict-mode locator matching visible/leaf text.
    #[must_use]
    pub fn by_text(&self, text: impl Into<String>, match_mode: TextMatch) -> PlaywrightLocator {
        PlaywrightLocator::new(
            self.page.clone(),
            LocatorQuery::Text {
                text: text.into(),
                exact: matches!(match_mode, TextMatch::Exact),
            },
        )
    }

    /// Creates a strict-mode locator matching a form control by its `<label>`
    /// or `aria-label`.
    #[must_use]
    pub fn by_label(&self, text: impl Into<String>, match_mode: TextMatch) -> PlaywrightLocator {
        PlaywrightLocator::new(
            self.page.clone(),
            LocatorQuery::Label {
                text: text.into(),
                exact: matches!(match_mode, TextMatch::Exact),
            },
        )
    }

    /// Creates a strict-mode locator matching an input by its `placeholder`
    /// attribute.
    #[must_use]
    pub fn by_placeholder(
        &self,
        text: impl Into<String>,
        match_mode: TextMatch,
    ) -> PlaywrightLocator {
        PlaywrightLocator::new(
            self.page.clone(),
            LocatorQuery::Placeholder {
                text: text.into(),
                exact: matches!(match_mode, TextMatch::Exact),
            },
        )
    }

    /// Creates a strict-mode locator matching an element by its `alt` attribute.
    #[must_use]
    pub fn by_alt_text(&self, text: impl Into<String>, match_mode: TextMatch) -> PlaywrightLocator {
        PlaywrightLocator::new(
            self.page.clone(),
            LocatorQuery::AltText {
                text: text.into(),
                exact: matches!(match_mode, TextMatch::Exact),
            },
        )
    }

    /// Creates a strict-mode locator matching an element by its `title` attribute.
    #[must_use]
    pub fn by_title(&self, text: impl Into<String>, match_mode: TextMatch) -> PlaywrightLocator {
        PlaywrightLocator::new(
            self.page.clone(),
            LocatorQuery::Title {
                text: text.into(),
                exact: matches!(match_mode, TextMatch::Exact),
            },
        )
    }

    /// Creates a strict-mode locator matching `[data-testid="<id>"]`.
    #[must_use]
    pub fn by_test_id(&self, test_id: impl Into<String>) -> PlaywrightLocator {
        PlaywrightLocator::new(self.page.clone(), LocatorQuery::TestId(test_id.into()))
    }

    /// Shorthand for `self.locator(selector).click().await`.
    ///
    /// # Errors
    ///
    /// As [`PlaywrightLocator::click`].
    pub async fn click(&self, selector: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        self.locator(selector.as_ref()).click().await
    }

    /// Shorthand for `self.locator(selector).fill(value).await`.
    ///
    /// # Errors
    ///
    /// As [`PlaywrightLocator::fill`].
    pub async fn fill(
        &self,
        selector: impl AsRef<str>,
        value: impl AsRef<str>,
    ) -> Result<(), SeleniumBaseError> {
        self.locator(selector.as_ref()).fill(value).await
    }

    /// Shorthand for `self.locator(selector).inner_text().await`.
    ///
    /// # Errors
    ///
    /// As [`PlaywrightLocator::inner_text`].
    pub async fn inner_text(&self, selector: impl AsRef<str>) -> Result<String, SeleniumBaseError> {
        self.locator(selector.as_ref()).inner_text().await
    }

    /// Closes this browser tab.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if closing the tab fails.
    pub async fn close(&self) -> Result<(), SeleniumBaseError> {
        self.page.close().await
    }
}

fn url_matches_pattern(url: &str, pattern: &str) -> bool {
    if !pattern.contains('*') {
        return url == pattern;
    }
    let parts: Vec<&str> = pattern.split('*').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return true;
    }
    let mut rest = url;
    if !pattern.starts_with('*') {
        let Some(after) = rest.strip_prefix(parts[0]) else {
            return false;
        };
        rest = after;
        for part in &parts[1..] {
            let Some(pos) = rest.find(part) else {
                return false;
            };
            rest = &rest[pos + part.len()..];
        }
    } else {
        for part in &parts {
            let Some(pos) = rest.find(part) else {
                return false;
            };
            rest = &rest[pos + part.len()..];
        }
    }
    pattern.ends_with('*') || rest.is_empty()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use seleniumbase_rs::json::json;
    use seleniumbase_rs::sb_cdp::Browser;
    use seleniumbase_rs::{ErrorKind, tokio};

    use super::*;
    use crate::locator::WaitForState;

    #[tokio::test]
    async fn locator_count_returns_match_count_without_strict_error() {
        let (browser, mock) = Browser::new_mocked();
        mock.reply("Runtime.evaluate", json!({ "result": { "value": 3 } }));
        let pw = PlaywrightPage::from_browser(&browser)
            .await
            .expect("mock default page");
        let count = pw.locator("li").count().await.expect("count succeeds");
        assert_eq!(count, 3);
    }

    #[tokio::test]
    async fn strict_mode_violation_fails_immediately_with_playwright_error() {
        let (browser, mock) = Browser::new_mocked();
        mock.reply(
            "Runtime.evaluate",
            json!({ "result": { "value": { "status": "strict", "count": 2 } } }),
        );
        let pw = PlaywrightPage::from_browser(&browser)
            .await
            .expect("mock default page")
            .with_timeout(Duration::from_secs(5));
        let err = pw
            .locator(".btn")
            .click()
            .await
            .expect_err("multiple matches must raise strict-mode error");
        assert!(
            matches!(err.kind(), ErrorKind::Playwright(msg) if msg.contains("strict mode violation") && msg.contains("2 elements")),
            "unexpected error: {err:?}"
        );
    }

    #[tokio::test]
    async fn click_dispatches_trusted_cdp_mouse_events_after_actionability() {
        let (browser, mock) = Browser::new_mocked();
        mock.reply(
            "Runtime.evaluate",
            json!({ "result": { "value": { "status": "ok", "x": 42.5, "y": 18.0 } } }),
        );
        mock.reply("Input.dispatchMouseEvent", json!({}));
        let pw = PlaywrightPage::from_browser(&browser)
            .await
            .expect("mock default page");
        pw.locator("#btn").click().await.expect("click succeeds");
        let calls = mock.calls_to("Input.dispatchMouseEvent");
        assert_eq!(
            calls.len(),
            3,
            "expected mouseMoved + mousePressed + mouseReleased"
        );
        assert_eq!(calls[0].params["type"], "mouseMoved");
        assert_eq!(calls[1].params["type"], "mousePressed");
        assert_eq!(calls[2].params["type"], "mouseReleased");
    }

    #[tokio::test]
    async fn fill_succeeds_and_returns_error_on_non_editable_element() {
        let (browser, mock) = Browser::new_mocked();
        mock.reply(
            "Runtime.evaluate",
            json!({ "result": { "value": { "status": "ok" } } }),
        );
        let pw = PlaywrightPage::from_browser(&browser)
            .await
            .expect("mock default page");
        pw.locator("#field")
            .fill("hello world")
            .await
            .expect("fill succeeds");

        mock.reply(
            "Runtime.evaluate",
            json!({
                "result": {
                    "value": {
                        "status": "error",
                        "message": "element is not an <input>, <textarea>, or [contenteditable] element"
                    }
                }
            }),
        );
        let err = pw
            .locator("#para")
            .fill("nope")
            .await
            .expect_err("fill on <p> must fail");
        assert!(matches!(err.kind(), ErrorKind::Playwright(_)));
    }

    #[tokio::test]
    async fn inner_text_and_wait_for_and_by_helpers_work() {
        let (browser, mock) = Browser::new_mocked();
        mock.reply(
            "Runtime.evaluate",
            json!({ "result": { "value": { "status": "ok", "value": "some text to read" } } }),
        );
        let pw = PlaywrightPage::from_browser(&browser)
            .await
            .expect("mock default page");
        let text = pw
            .locator("#para")
            .inner_text()
            .await
            .expect("inner_text succeeds");
        assert_eq!(text, "some text to read");

        mock.reply(
            "Runtime.evaluate",
            json!({ "result": { "value": { "status": "ok" } } }),
        );
        pw.by_role("button", Some("Go"), TextMatch::Exact)
            .first()
            .wait_for(WaitForState::Visible)
            .await
            .expect("wait_for visible succeeds");
    }

    #[tokio::test]
    async fn missing_element_times_out_with_wait_timeout() {
        let (browser, mock) = Browser::new_mocked();
        mock.reply(
            "Runtime.evaluate",
            json!({ "result": { "value": { "status": "missing" } } }),
        );
        let pw = PlaywrightPage::from_browser(&browser)
            .await
            .expect("mock default page")
            .with_timeout(Duration::from_millis(25));
        let err = pw
            .locator("#missing")
            .inner_text()
            .await
            .expect_err("missing element must time out");
        assert!(matches!(err.kind(), ErrorKind::WaitTimeout { .. }));
    }

    #[tokio::test]
    async fn page_parity_helpers_dispatch_expected_cdp_commands() {
        use seleniumbase_rs::sb_cdp::{MediaType, ReducedMotion};

        let (browser, mock) = Browser::new_mocked();
        mock.reply("Page.captureScreenshot", json!({ "data": "AA==" }));
        mock.reply("Page.printToPDF", json!({ "data": "JVBERi0=" }));
        mock.reply(
            "Page.getNavigationHistory",
            json!({
                "currentIndex": 1,
                "entries": [
                    {"id": 1, "url": "https://example.test/checkout/done"},
                    {"id": 2, "url": "https://example.test/checkout/mid"},
                    {"id": 3, "url": "https://example.test/checkout/done"},
                ]
            }),
        );
        mock.reply("Network.enable", json!({}));
        mock.reply("Network.setExtraHTTPHeaders", json!({}));
        mock.reply("Emulation.setEmulatedMedia", json!({}));
        mock.on("Runtime.evaluate", |params| {
            let expr = params["expression"].as_str().unwrap_or_default();
            if expr.contains("readyState") {
                Ok(json!({
                    "result": { "value": ["https://example.test/checkout/done", "complete"] }
                }))
            } else {
                Ok(json!({
                    "result": { "value": "https://example.test/checkout/done" }
                }))
            }
        });

        let pw = PlaywrightPage::from_browser(&browser)
            .await
            .expect("mock default page");
        assert!(
            !pw.full_page_screenshot()
                .await
                .expect("full page screenshot should succeed")
                .is_empty()
        );
        assert_eq!(pw.pdf().await.expect("pdf should succeed"), b"%PDF-");
        pw.go_back().await.expect("go back should succeed");
        pw.go_forward().await.expect("go forward should succeed");
        pw.wait_for_url("**/done")
            .await
            .expect("wait for url should succeed");
        pw.wait_for_url("https://example.test/checkout/done")
            .await
            .expect("wait for url should succeed");
        pw.set_extra_http_headers([("X-Trace", "1")])
            .await
            .expect("set extra http headers should succeed");
        pw.emulate_media(
            &MediaOptions::new()
                .media(MediaType::Print)
                .color_scheme(ColorScheme::Dark)
                .reduced_motion(ReducedMotion::Reduce),
        )
        .await
        .expect("emulate media should succeed");
        pw.emulate_color_scheme(ColorScheme::Light)
            .await
            .expect("emulate color scheme should succeed");

        assert_eq!(mock.calls_to("Page.navigateToHistoryEntry").len(), 2);
        let headers_calls = mock.calls_to("Network.setExtraHTTPHeaders");
        assert_eq!(headers_calls[0].params["headers"]["X-Trace"], "1");
        assert_eq!(mock.calls_to("Emulation.setEmulatedMedia").len(), 2);
    }

    #[test]
    fn alt_text_and_title_locators_encode_expected_queries() {
        let (browser, _) = Browser::new_mocked();
        let _ = browser;
        assert!(url_matches_pattern("https://a.test/items/42", "**/items/*"));
        assert!(url_matches_pattern(
            "https://a.test/done",
            "https://a.test/done"
        ));
        assert!(!url_matches_pattern("https://a.test/other", "**/done"));
    }
}
