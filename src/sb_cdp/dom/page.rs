//! A single browser tab: navigation, scripting, capture and the handles for
//! everything you can do inside it.

use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::Value;

use super::client::Events;
#[cfg(feature = "webdriver")]
pub(crate) use super::core::without_final_return;
use super::endpoint::DevToolsEndpoint;
pub use super::handles::Page;
use super::input::{Keyboard, Mouse};
use super::types::{PageInfo, ScreenRect, Scroll};
use crate::error::SeleniumBaseError;

impl Page {
    /// Marks the current test as skipped with `reason`.
    ///
    /// # Errors
    ///
    /// Always returns an error so the caller exits early with `?`; `SbCdp::run`
    /// and `run_cdp_test` treat it as skipped.
    pub fn skip_test(&self, reason: &str) -> Result<(), SeleniumBaseError> {
        self.core().skip_test(reason)
    }

    /// Whether [`skip_test`](Self::skip_test) marked this page's test skipped.
    #[must_use]
    pub fn is_skipped(&self) -> bool {
        self.core().is_skipped()
    }

    /// The reason recorded by [`skip_test`](Self::skip_test), if any.
    #[must_use]
    pub fn skip_reason(&self) -> Option<String> {
        self.core().skip_reason()
    }

    /// Takes and clears any skip reason recorded on this page.
    pub(crate) fn take_skip_reason(&self) -> Option<String> {
        self.core().take_skip_reason()
    }

    /// The tab's DevTools target id.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.core().data().id
    }

    /// How long this handle waits for elements and conditions by default.
    #[must_use]
    pub fn timeout(&self) -> Duration {
        self.core().timeout()
    }

    // ------------------------------------------------------------------
    // Protocol access
    // ------------------------------------------------------------------

    /// Sends a raw protocol command to this tab.
    ///
    /// An escape hatch for commands this API does not wrap.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn execute(&self, method: &str, params: Value) -> Result<Value, SeleniumBaseError> {
        self.core().execute(method, params).await
    }

    /// Subscribes to protocol events from this tab.
    #[must_use]
    pub fn events(&self) -> Events {
        self.core().events()
    }

    // ------------------------------------------------------------------
    // Scripting
    // ------------------------------------------------------------------

    /// Evaluates a JavaScript expression and returns its value.
    ///
    /// Promises are awaited. The result must be JSON-representable, so an
    /// element comes back as `{}`; return what you need from it instead.
    ///
    /// Like Python's `evaluate`, a `return ` that starts the last line is
    /// dropped, so a Selenium-style `return document.title` works. A `return`
    /// anywhere else is a syntax error here: wrap the script in
    /// `(() => { ... })()`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the script throws.
    pub async fn evaluate(&self, expression: impl AsRef<str>) -> Result<Value, SeleniumBaseError> {
        self.core().evaluate(expression.as_ref()).await
    }

    /// Evaluates a JavaScript expression and deserialises the result.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the script throws, or
    /// [`ErrorKind::Json`](crate::ErrorKind::Json) if the result is not a `T`.
    pub async fn evaluate_as<T: DeserializeOwned>(
        &self,
        expression: impl AsRef<str>,
    ) -> Result<T, SeleniumBaseError> {
        self.core().evaluate_as(expression.as_ref()).await
    }

    // ------------------------------------------------------------------
    // Navigation
    // ------------------------------------------------------------------

    /// Reloads the page and waits for it to load.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the reload takes too long.
    pub async fn reload(&self) -> Result<(), SeleniumBaseError> {
        self.core().reload().await
    }

    /// Reloads the page, bypassing the browser cache, and waits for it to load.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the reload takes too long.
    pub async fn hard_reload(&self) -> Result<(), SeleniumBaseError> {
        self.core().hard_reload().await
    }

    /// Goes back one step in the tab's history. Does nothing at the start.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the history is unreadable.
    pub async fn back(&self) -> Result<(), SeleniumBaseError> {
        self.core().step_history(-1).await
    }

    /// Goes forward one step in the tab's history. Does nothing at the end.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the history is unreadable.
    pub async fn forward(&self) -> Result<(), SeleniumBaseError> {
        self.core().step_history(1).await
    }

    /// Waits until the document has finished loading.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if it does not in time.
    pub async fn wait_for_load(&self) -> Result<(), SeleniumBaseError> {
        self.core().wait_for_load().await
    }

    /// Waits until a script expression is truthy.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if it never is.
    pub async fn wait_for_function(
        &self,
        expression: impl AsRef<str>,
    ) -> Result<(), SeleniumBaseError> {
        self.core().wait_for_function(expression.as_ref()).await
    }

    // ------------------------------------------------------------------
    // Page facts
    // ------------------------------------------------------------------

    /// The tab's current URL.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be queried.
    pub async fn url(&self) -> Result<String, SeleniumBaseError> {
        self.core().url().await
    }

    /// The tab's title.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be queried.
    pub async fn title(&self) -> Result<String, SeleniumBaseError> {
        self.core().title().await
    }

    /// The page's current HTML, including changes made by scripts.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be queried.
    pub async fn content(&self) -> Result<String, SeleniumBaseError> {
        self.core().content().await
    }

    /// A CSS selector for the element that has keyboard focus: the shortest one
    /// that finds it, such as `input#email`, or `body` when nothing is focused.
    ///
    /// Corresponds to Python's `get_active_element_css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be queried.
    pub async fn active_element_css(&self) -> Result<String, SeleniumBaseError> {
        self.core().active_element_css().await
    }

    /// The browser's `User-Agent` string.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be queried.
    pub async fn user_agent(&self) -> Result<String, SeleniumBaseError> {
        self.core().user_agent().await
    }

    /// The origin of the current document, such as `https://example.com`
    /// (`window.location.origin`).
    ///
    /// Python's `sb.cdp.get_origin()`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be queried.
    pub async fn origin(&self) -> Result<String, SeleniumBaseError> {
        self.core().origin().await
    }

    /// The browser's language, such as `en-US`: `navigator.language`, or the
    /// first of `navigator.languages` when that is empty.
    ///
    /// Python's `sb.cdp.get_locale_code()`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be queried.
    pub async fn locale_code(&self) -> Result<String, SeleniumBaseError> {
        self.core().locale_code().await
    }

    /// The display the page is shown on (`window.screen`).
    ///
    /// Python's `sb.cdp.get_screen_rect()`. This is the monitor; for the
    /// browser window see [`Page::window`], and for an element's rectangle in
    /// screen coordinates `Locator::screen_rect`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be queried,
    /// or [`ErrorKind::Json`](crate::ErrorKind::Json) if it answers with something else.
    pub async fn screen_rect(&self) -> Result<ScreenRect, SeleniumBaseError> {
        self.core().screen_rect().await
    }

    /// Clicks the element that has keyboard focus (`document.activeElement`).
    ///
    /// Python's `sb.cdp.click_active_element()`. It calls the element's
    /// `click()`, so the page sees a click event but not a mouse move; unlike
    /// Python it does not pause for 0.2 seconds afterwards.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be queried,
    /// or nothing has focus that can be clicked.
    pub async fn click_active_element(&self) -> Result<(), SeleniumBaseError> {
        self.core().click_active_element().await
    }

    /// The uncaught script errors and unhandled promise rejections the current
    /// document has raised, oldest first.
    ///
    /// Collected from the moment the document starts, and cleared when the tab
    /// navigates to a new one. A resource that failed to load, such as a missing
    /// image, is not a script error and is not listed.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be queried.
    pub async fn js_errors(&self) -> Result<Vec<String>, SeleniumBaseError> {
        self.core().js_errors().await
    }

    /// Fails if the current document has raised an uncaught script error.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`](crate::ErrorKind::AssertionFailed) naming the first error
    /// (and how many followed it), or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the
    /// page cannot be queried.
    pub async fn assert_no_js_errors(&self) -> Result<(), SeleniumBaseError> {
        self.core().assert_no_js_errors().await
    }

    /// Whether the browser believes it has network access.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be queried.
    pub async fn is_online(&self) -> Result<bool, SeleniumBaseError> {
        self.core().is_online().await
    }

    /// Describes this tab: id, URL and title.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be queried.
    pub async fn info(&self) -> Result<PageInfo, SeleniumBaseError> {
        self.core().info().await
    }

    // ------------------------------------------------------------------
    // Tab control
    // ------------------------------------------------------------------

    /// Brings the tab to the foreground.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn bring_to_front(&self) -> Result<(), SeleniumBaseError> {
        self.core().bring_to_front().await
    }

    /// Closes the tab, and waits (for up to `CLOSE_WAIT`) until the browser no longer lists it.
    ///
    /// Chrome answers `Target.closeTarget` before the tab has left its target list, so without
    /// the wait a [`Browser::list_pages`](crate::sb_cdp::Browser::list_pages) right after `close` could still show the tab.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn close(&self) -> Result<(), SeleniumBaseError> {
        self.core().close().await
    }

    // ------------------------------------------------------------------
    // Scrolling and capture
    // ------------------------------------------------------------------

    /// Scrolls the page.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) on a script error.
    pub async fn scroll(&self, to: Scroll) -> Result<(), SeleniumBaseError> {
        self.core().scroll(to).await
    }

    /// Captures the viewport as PNG bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser cannot capture.
    pub async fn screenshot(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.core().screenshot().await
    }

    /// Renders the page to PDF bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser cannot print.
    pub async fn pdf(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.core().pdf().await
    }

    /// Returns the DevTools attachment descriptor for this page's browser.
    #[must_use]
    pub fn devtools_endpoint(&self) -> DevToolsEndpoint {
        self.core().devtools_endpoint()
    }

    /// Returns this page's browser DevTools endpoint and target identifier.
    #[must_use]
    pub fn devtools_target(&self) -> (DevToolsEndpoint, String) {
        self.core().devtools_target()
    }

    /// Reports whether `other` refers to the same DevTools target as this page.
    #[cfg(any(feature = "mcp-server", test))]
    pub(crate) fn is_same_target(&self, other: &Page) -> bool {
        self.core().is_same_target(other.core())
    }

    /// The pointer of this tab.
    #[must_use]
    pub fn mouse(&self) -> Mouse {
        Mouse::new(self.core().clone())
    }

    /// The keyboard of this tab.
    #[must_use]
    pub fn keyboard(&self) -> Keyboard {
        Keyboard::new(self.core().clone())
    }
}
