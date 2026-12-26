//! A single browser tab: navigation, scripting, capture and the handles for
//! everything you can do inside it.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use base64::Engine as _;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::client::Events;
#[cfg(feature = "webdriver")]
pub(crate) use super::core::without_final_return;
use super::endpoint::DevToolsEndpoint;
pub use super::handles::Page;
use super::input::{Keyboard, Mouse};
use super::intercept_types::{Request, ResourceType};
use super::types::{
    ImageFormat, LoadState, NetworkResponseEvent, PageInfo, PdfOptions, ScreenRect,
    ScreenshotOptions, Scroll,
};
use crate::error::{ErrorKind, SeleniumBaseError};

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

    /// Captures the full scrollable page as PNG bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) or
    /// [`ErrorKind::Screenshot`](crate::ErrorKind::Screenshot) if the browser cannot capture.
    pub async fn full_page_screenshot(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.screenshot_with(&ScreenshotOptions::default().full_page())
            .await
    }

    /// Captures the full scrollable page as PNG bytes (parity alias for
    /// [`full_page_screenshot`](Self::full_page_screenshot)).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) or
    /// [`ErrorKind::Screenshot`](crate::ErrorKind::Screenshot) if the browser cannot capture.
    pub async fn full_page_screenshot_as_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.full_page_screenshot().await
    }

    /// Captures a screenshot configured by `options`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if `options.quality`
    /// exceeds `100`, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) /
    /// [`ErrorKind::Screenshot`](crate::ErrorKind::Screenshot) if capturing or decoding fails.
    pub async fn screenshot_with(
        &self,
        options: &ScreenshotOptions,
    ) -> Result<Vec<u8>, SeleniumBaseError> {
        if let Some(quality) = options.quality
            && quality > 100
        {
            return Err(SeleniumBaseError::invalid_config(format!(
                "screenshot quality must be 0..=100, got {quality}"
            )));
        }
        let params = build_screenshot_params(options);
        if options.omit_background {
            self.execute(
                "Emulation.setDefaultBackgroundColorOverride",
                json!({ "color": { "r": 0, "g": 0, "b": 0, "a": 0 } }),
            )
            .await?;
            let capture = self.execute("Page.captureScreenshot", params).await;
            let restore = self
                .execute("Emulation.setDefaultBackgroundColorOverride", json!({}))
                .await;
            let response = capture?;
            restore?;
            return decode_capture_bytes(&response, CaptureKind::Screenshot);
        }
        let response = self.execute("Page.captureScreenshot", params).await?;
        decode_capture_bytes(&response, CaptureKind::Screenshot)
    }

    /// Renders the page to PDF bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser cannot print.
    pub async fn pdf(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.core().pdf().await
    }

    /// Renders the page to PDF bytes configured by `options`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) or
    /// [`ErrorKind::Pdf`](crate::ErrorKind::Pdf) if printing or decoding fails.
    pub async fn pdf_with(&self, options: &PdfOptions) -> Result<Vec<u8>, SeleniumBaseError> {
        let params = build_pdf_params(options);
        let response = self.execute("Page.printToPDF", params).await?;
        decode_capture_bytes(&response, CaptureKind::Pdf)
    }

    /// Sets extra HTTP headers sent with every request on this tab.
    ///
    /// Enables the `Network` domain and invokes `Network.setExtraHTTPHeaders`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects either
    /// command.
    pub async fn set_extra_http_headers(
        &self,
        headers: impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)>,
    ) -> Result<(), SeleniumBaseError> {
        let mut header_map = Map::new();
        for (name, value) in headers {
            header_map.insert(
                name.as_ref().to_owned(),
                Value::String(value.as_ref().to_owned()),
            );
        }
        self.execute("Network.enable", json!({})).await?;
        self.execute(
            "Network.setExtraHTTPHeaders",
            json!({ "headers": header_map }),
        )
        .await?;
        Ok(())
    }

    /// Waits until the page reaches `state`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if `state` is not reached
    /// within this handle's timeout, [`ErrorKind::BrowserDisconnected`](crate::ErrorKind::BrowserDisconnected)
    /// if the connection closes, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if
    /// probing fails.
    pub async fn wait_for_load_state(&self, state: LoadState) -> Result<(), SeleniumBaseError> {
        match state {
            LoadState::DomContentLoaded => self.wait_for_dom_content_loaded().await,
            LoadState::Load => self.wait_for_load().await,
            LoadState::NetworkIdle => {
                let events = self.events();
                self.execute("Network.enable", json!({})).await?;
                wait_for_network_idle(events, self.timeout()).await
            }
        }
    }

    async fn wait_for_dom_content_loaded(&self) -> Result<(), SeleniumBaseError> {
        let timeout = self.timeout();
        let ready = self
            .core()
            .poll(timeout, || async {
                let state = self.evaluate("document.readyState").await?;
                Ok(state.as_str().is_some_and(|s| s != "loading"))
            })
            .await?;
        if ready {
            Ok(())
        } else {
            Err(SeleniumBaseError::wait_timeout(
                "document.readyState to reach interactive or complete",
                Some(timeout),
            ))
        }
    }

    /// Waits for the next `Network.responseReceived` event matching `predicate`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if no matching response
    /// arrives within this handle's timeout, [`ErrorKind::BrowserDisconnected`](crate::ErrorKind::BrowserDisconnected)
    /// if the connection closes, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if
    /// enabling `Network` fails.
    pub async fn wait_for_response<F>(
        &self,
        mut predicate: F,
    ) -> Result<NetworkResponseEvent, SeleniumBaseError>
    where
        F: FnMut(&NetworkResponseEvent) -> bool,
    {
        let mut events = self.events();
        self.execute("Network.enable", json!({})).await?;
        let timeout = self.timeout();
        let wait = async {
            loop {
                match events.next().await {
                    Some(event) if event.method == "Network.responseReceived" => {
                        let parsed = parse_network_response(&event.params);
                        if predicate(&parsed) {
                            return Ok(parsed);
                        }
                    }
                    Some(_) => {}
                    None => {
                        return Err(SeleniumBaseError::browser_disconnected(
                            "connection closed while waiting for network response",
                        ));
                    }
                }
            }
        };
        tokio::time::timeout(timeout, wait)
            .await
            .unwrap_or_else(|_| {
                Err(SeleniumBaseError::wait_timeout(
                    "matching network response",
                    Some(timeout),
                ))
            })
    }

    /// Waits for the next `Network.requestWillBeSent` event matching `predicate`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if no matching request
    /// arrives within this handle's timeout, [`ErrorKind::BrowserDisconnected`](crate::ErrorKind::BrowserDisconnected)
    /// if the connection closes, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if
    /// enabling `Network` fails.
    pub async fn wait_for_request<F>(&self, mut predicate: F) -> Result<Request, SeleniumBaseError>
    where
        F: FnMut(&Request) -> bool,
    {
        let mut events = self.events();
        self.execute("Network.enable", json!({})).await?;
        let timeout = self.timeout();
        let wait = async {
            loop {
                match events.next().await {
                    Some(event) if event.method == "Network.requestWillBeSent" => {
                        let parsed = parse_network_request(&event.params);
                        if predicate(&parsed) {
                            return Ok(parsed);
                        }
                    }
                    Some(_) => {}
                    None => {
                        return Err(SeleniumBaseError::browser_disconnected(
                            "connection closed while waiting for network request",
                        ));
                    }
                }
            }
        };
        tokio::time::timeout(timeout, wait)
            .await
            .unwrap_or_else(|_| {
                Err(SeleniumBaseError::wait_timeout(
                    "matching network request",
                    Some(timeout),
                ))
            })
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

    /// Saves `data` to `sb_<seconds>.log` in the log folder of the running test.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if creating the log folder or writing the
    /// file fails.
    pub fn save_data_to_logs(&self, data: &str) -> Result<(), SeleniumBaseError> {
        let dir = crate::artifacts::ensure_test_logs_dir()?;
        let path = crate::artifacts::confined_path(&dir, timestamped_log_name())?;
        std::fs::write(&path, data)?;
        Ok(())
    }

    /// Appends `data` and a newline to `sb_<seconds>.log` in the log folder of the running test.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if creating the log folder or writing the
    /// file fails.
    pub fn append_data_to_logs(&self, data: &str) -> Result<(), SeleniumBaseError> {
        use std::io::Write as _;
        let dir = crate::artifacts::ensure_test_logs_dir()?;
        let path = crate::artifacts::confined_path(&dir, timestamped_log_name())?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        writeln!(file, "{data}")?;
        Ok(())
    }
}

fn timestamped_log_name() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("sb_{secs}.log")
}

const NETWORK_IDLE_QUIET: Duration = Duration::from_millis(500);

async fn wait_for_network_idle(
    mut events: Events,
    timeout: Duration,
) -> Result<(), SeleniumBaseError> {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut inflight: HashSet<String> = HashSet::new();
    let mut quiet_since = Some(tokio::time::Instant::now());

    loop {
        if inflight.is_empty()
            && quiet_since.is_some_and(|since| since.elapsed() >= NETWORK_IDLE_QUIET)
        {
            return Ok(());
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Err(SeleniumBaseError::wait_timeout(
                "network idle",
                Some(timeout),
            ));
        }
        let wakeup = match quiet_since {
            Some(since) => (since + NETWORK_IDLE_QUIET).min(deadline),
            None => deadline,
        };
        tokio::select! {
            received = events.next() => match received {
                Some(event) => update_inflight(&event.method, &event.params, &mut inflight, &mut quiet_since),
                None => {
                    return Err(SeleniumBaseError::browser_disconnected(
                        "connection closed while waiting for network idle",
                    ));
                }
            },
            () = tokio::time::sleep_until(wakeup) => {}
        }
    }
}

fn update_inflight(
    method: &str,
    params: &Value,
    inflight: &mut HashSet<String>,
    quiet_since: &mut Option<tokio::time::Instant>,
) {
    match method {
        "Network.requestWillBeSent" => {
            if let Some(id) = params["requestId"].as_str() {
                inflight.insert(id.to_owned());
                *quiet_since = None;
            }
        }
        "Network.loadingFinished" | "Network.loadingFailed" => {
            if let Some(id) = params["requestId"].as_str() {
                inflight.remove(id);
                if inflight.is_empty() && quiet_since.is_none() {
                    *quiet_since = Some(tokio::time::Instant::now());
                }
            }
        }
        _ => {}
    }
}

#[derive(Clone, Copy)]
enum CaptureKind {
    Screenshot,
    Pdf,
}

fn decode_capture_bytes(response: &Value, kind: CaptureKind) -> Result<Vec<u8>, SeleniumBaseError> {
    let label = match kind {
        CaptureKind::Screenshot => "screenshot",
        CaptureKind::Pdf => "PDF",
    };
    let Some(data) = response["data"].as_str() else {
        let msg = format!("the browser returned no {label} data");
        return Err(match kind {
            CaptureKind::Screenshot => SeleniumBaseError::screenshot(msg),
            CaptureKind::Pdf => SeleniumBaseError::from(ErrorKind::Pdf(msg)),
        });
    };
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|err| {
            let msg = format!("the {label} data was not valid base64: {err:#}");
            let error_kind = match kind {
                CaptureKind::Screenshot => ErrorKind::Screenshot(msg),
                CaptureKind::Pdf => ErrorKind::Pdf(msg),
            };
            SeleniumBaseError::new(error_kind, err)
        })
}

fn build_screenshot_params(options: &ScreenshotOptions) -> Value {
    let mut params = Map::new();
    params.insert(
        "format".to_owned(),
        Value::String(options.format.as_str().to_owned()),
    );
    params.insert("optimizeForSpeed".to_owned(), Value::Bool(true));
    if let Some(quality) = options.quality
        && options.format != ImageFormat::Png
    {
        params.insert("quality".to_owned(), json!(quality));
    }
    if options.full_page {
        params.insert("captureBeyondViewport".to_owned(), Value::Bool(true));
    }
    if let Some(clip) = options.clip {
        params.insert(
            "clip".to_owned(),
            json!({
                "x": clip.x,
                "y": clip.y,
                "width": clip.width,
                "height": clip.height,
                "scale": 1,
            }),
        );
    }
    Value::Object(params)
}

fn build_pdf_params(options: &PdfOptions) -> Value {
    let mut params = Map::new();
    params.insert("landscape".to_owned(), Value::Bool(options.landscape));
    params.insert(
        "printBackground".to_owned(),
        Value::Bool(options.print_background),
    );
    insert_opt_f64(&mut params, "scale", options.scale);
    insert_opt_f64(&mut params, "paperWidth", options.paper_width);
    insert_opt_f64(&mut params, "paperHeight", options.paper_height);
    insert_opt_f64(&mut params, "marginTop", options.margin_top);
    insert_opt_f64(&mut params, "marginBottom", options.margin_bottom);
    insert_opt_f64(&mut params, "marginLeft", options.margin_left);
    insert_opt_f64(&mut params, "marginRight", options.margin_right);
    if let Some(ranges) = &options.page_ranges {
        params.insert("pageRanges".to_owned(), json!(ranges));
    }
    if options.header_template.is_some() || options.footer_template.is_some() {
        params.insert("displayHeaderFooter".to_owned(), Value::Bool(true));
    }
    if let Some(header) = &options.header_template {
        params.insert("headerTemplate".to_owned(), json!(header));
    }
    if let Some(footer) = &options.footer_template {
        params.insert("footerTemplate".to_owned(), json!(footer));
    }
    Value::Object(params)
}

fn insert_opt_f64(params: &mut Map<String, Value>, key: &str, value: Option<f64>) {
    if let Some(val) = value {
        params.insert(key.to_owned(), json!(val));
    }
}

fn parse_headers(value: &Value) -> BTreeMap<String, String> {
    value.as_object().map_or_default(|headers| {
        headers
            .iter()
            .filter_map(|(name, val)| Some((name.clone(), val.as_str()?.to_owned())))
            .collect()
    })
}

fn parse_network_response(params: &Value) -> NetworkResponseEvent {
    let response = &params["response"];
    let status = u16::try_from(response["status"].as_u64().unwrap_or(0)).unwrap_or(0);
    NetworkResponseEvent {
        request_id: params["requestId"].as_str().unwrap_or_default().to_owned(),
        url: response["url"].as_str().unwrap_or_default().to_owned(),
        status,
        mime_type: response["mimeType"].as_str().unwrap_or_default().to_owned(),
        headers: parse_headers(&response["headers"]),
    }
}

fn resource_type_from_cdp(name: &str) -> ResourceType {
    match name {
        "Document" => ResourceType::Document,
        "Stylesheet" => ResourceType::Stylesheet,
        "Image" => ResourceType::Image,
        "Media" => ResourceType::Media,
        "Font" => ResourceType::Font,
        "Script" => ResourceType::Script,
        "XHR" => ResourceType::Xhr,
        "Fetch" => ResourceType::Fetch,
        "WebSocket" => ResourceType::WebSocket,
        _ => ResourceType::Other,
    }
}

fn parse_network_request(params: &Value) -> Request {
    let req = &params["request"];
    let resource_name = params["type"]
        .as_str()
        .or_else(|| params["resourceType"].as_str())
        .unwrap_or_default();
    Request {
        url: req["url"].as_str().unwrap_or_default().to_owned(),
        method: req["method"].as_str().unwrap_or("GET").to_owned(),
        resource_type: resource_type_from_cdp(resource_name),
        headers: parse_headers(&req["headers"]),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;

    use super::super::Browser;
    use super::super::types::{ImageFormat, LoadState, PdfOptions, Rect, ScreenshotOptions};
    use crate::error::ErrorKind;

    #[tokio::test]
    async fn screenshot_with_and_pdf_with_dispatch_cdp_options() {
        let (browser, mock) = Browser::new_mocked();
        mock.reply("Page.captureScreenshot", json!({ "data": "iVBORw==" }));
        mock.reply("Page.printToPDF", json!({ "data": "JVBERi0xLjQ=" }));
        let page = browser.default_page().await.expect("page");

        let full = page.full_page_screenshot().await.expect("full page");
        assert_eq!(full, b"\x89PNG");
        let full_call = mock
            .calls_to("Page.captureScreenshot")
            .pop()
            .expect("capture call");
        assert_eq!(full_call.params["captureBeyondViewport"], true);
        assert_eq!(full_call.params["format"], "png");

        let opts = ScreenshotOptions::new()
            .format(ImageFormat::Jpeg)
            .quality(85)
            .clip(Rect {
                x: 10.0,
                y: 20.0,
                width: 200.0,
                height: 100.0,
            })
            .omit_background();
        let bytes = page
            .screenshot_with(&opts)
            .await
            .expect("custom screenshot");
        assert_eq!(bytes, b"\x89PNG");
        let bg_calls = mock.calls_to("Emulation.setDefaultBackgroundColorOverride");
        assert_eq!(bg_calls.len(), 2);
        assert_eq!(bg_calls[0].params["color"]["a"], 0);
        assert_eq!(bg_calls[1].params, json!({}));

        let shot_call = mock
            .calls_to("Page.captureScreenshot")
            .pop()
            .expect("jpeg call");
        assert_eq!(shot_call.params["format"], "jpeg");
        assert_eq!(shot_call.params["quality"], 85);
        assert_eq!(shot_call.params["clip"]["width"], 200.0);

        let bad_opts = ScreenshotOptions::new().quality(101);
        let err = page
            .screenshot_with(&bad_opts)
            .await
            .expect_err("quality > 100 rejected");
        assert!(matches!(err.kind(), ErrorKind::InvalidConfig(_)));

        let pdf_opts = PdfOptions::new()
            .landscape()
            .omit_background()
            .scale(0.8)
            .paper_width(8.27)
            .paper_height(11.69)
            .margin_top(0.5)
            .page_ranges("1-2")
            .header_template("<span>Header</span>");
        let pdf = page.pdf_with(&pdf_opts).await.expect("pdf_with");
        assert_eq!(pdf, b"%PDF-1.4");
        let pdf_call = mock.calls_to("Page.printToPDF").pop().expect("pdf call");
        assert_eq!(pdf_call.params["landscape"], true);
        assert_eq!(pdf_call.params["printBackground"], false);
        assert_eq!(pdf_call.params["scale"], 0.8);
        assert_eq!(pdf_call.params["displayHeaderFooter"], true);
        assert_eq!(pdf_call.params["pageRanges"], "1-2");
    }

    #[tokio::test]
    async fn set_extra_http_headers_and_network_waiters_work() {
        let (browser, mock) = Browser::new_mocked();
        let page = browser
            .default_page()
            .await
            .expect("page")
            .with_timeout(Duration::from_millis(800));

        page.set_extra_http_headers([("X-Api-Key", "secret"), ("Accept-Language", "en-US")])
            .await
            .expect("headers");
        assert_ne!(mock.calls_to("Network.enable"), Vec::new());
        let header_call = mock
            .calls_to("Network.setExtraHTTPHeaders")
            .pop()
            .expect("header call");
        assert_eq!(header_call.params["headers"]["X-Api-Key"], "secret");

        let (enable_tx, mut enable_rx) = tokio::sync::watch::channel(0usize);
        mock.on("Network.enable", move |_| {
            enable_tx.send_modify(|count| *count += 1);
            Ok(json!({}))
        });

        let mock_resp = mock.clone();
        let mut resp_rx = enable_rx.clone();
        let resp_task = tokio::spawn(async move {
            resp_rx.changed().await.expect("network enable");
            tokio::task::yield_now().await;
            mock_resp.emit(
                "Network.responseReceived",
                json!({
                    "requestId": "req-1",
                    "response": {
                        "url": "https://api.example.com/v1/users",
                        "status": 201,
                        "mimeType": "application/json",
                        "headers": { "content-type": "application/json" }
                    }
                }),
                Some("S1"),
            );
        });
        let resp = page
            .wait_for_response(|r| r.url.contains("/v1/users") && r.status == 201)
            .await
            .expect("response");
        resp_task.await.expect("resp task");
        assert_eq!(resp.request_id, "req-1");
        assert_eq!(resp.mime_type, "application/json");

        let mock_req = mock.clone();
        let mut req_rx = enable_rx.clone();
        let req_task = tokio::spawn(async move {
            req_rx.changed().await.expect("network enable");
            tokio::task::yield_now().await;
            mock_req.emit(
                "Network.requestWillBeSent",
                json!({
                    "requestId": "req-2",
                    "type": "Fetch",
                    "request": {
                        "url": "https://api.example.com/v1/login",
                        "method": "POST",
                        "headers": { "x-csrf": "tok" }
                    }
                }),
                Some("S1"),
            );
        });
        let req = page
            .wait_for_request(|r| r.method == "POST" && r.url.contains("/login"))
            .await
            .expect("request");
        req_task.await.expect("req task");
        assert_eq!(req.headers.get("x-csrf").map(String::as_str), Some("tok"));

        let mock_idle = mock.clone();
        let idle_task = tokio::spawn(async move {
            enable_rx.changed().await.expect("network enable");
            tokio::task::yield_now().await;
            mock_idle.emit(
                "Network.requestWillBeSent",
                json!({ "requestId": "r-idle" }),
                Some("S1"),
            );
            tokio::task::yield_now().await;
            mock_idle.emit(
                "Network.loadingFinished",
                json!({ "requestId": "r-idle" }),
                Some("S1"),
            );
        });
        page.wait_for_load_state(LoadState::NetworkIdle)
            .await
            .expect("network idle");
        idle_task.await.expect("idle task");

        mock.reply(
            "Runtime.evaluate",
            json!({ "result": { "value": "interactive" } }),
        );
        page.wait_for_load_state(LoadState::DomContentLoaded)
            .await
            .expect("dom content loaded");
    }
}
