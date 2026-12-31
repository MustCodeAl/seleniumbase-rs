//! A small driver for a Chrome that is already running with remote debugging.
//!
//! [`CdpDriver`] attaches to a browser by the host and port of its DevTools
//! endpoint, picks a tab, and drives that tab with a handful of calls:
//! navigate, find, click, type, evaluate and screenshot.
//!
//! The browser's own WebSocket (the one `/json/version` advertises) only
//! understands browser-level commands such as `Target.getTargets`. Page,
//! Runtime and Input commands are answered only on a *session* attached
//! to a tab. A driver that sends them on the bare browser socket gets "method
//! not found" for every call, so `CdpDriver` is a thin layer over the
//! [`sb_cdp`](crate::sb_cdp) engine, which attaches to the tab and addresses
//! each command to its session.
//!
//! Elements are found by running JavaScript with `Runtime.evaluate`. Nothing
//! here uses the `DOM` protocol domain, which a page can detect and which
//! `DOM.getDocument` switches on as a side effect.
//!
//! New code should use [`sb_cdp::Browser`](crate::sb_cdp::Browser) and
//! [`sb_cdp::Page`](crate::sb_cdp::Page) directly: they cover much more
//! (locators that wait, trusted input, cookies, interception, ...). This type
//! is kept for code written against the small `CdpDriver` surface.
//!
//! # Examples
//!
//! ```no_run
//! use seleniumbase_rs::api::cdp_driver::CdpDriver;
//!
//! # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! // Chrome started with `--remote-debugging-port=9222`.
//! let mut driver = CdpDriver::new();
//! driver.start_async("127.0.0.1", 9222).await?;
//! driver.get("https://seleniumbase.io/simple/login").await?;
//! driver.type_text("#username", "demo_user").await?;
//! driver.click("#log-in").await?;
//! let title = driver.evaluate("document.title").await?;
//! println!("{title}");
//! driver.stop().await?;
//! # Ok(())
//! # }
//! ```

use std::path::Path;

use serde_json::{Value, json};

use crate::api::cdp_page::CdpNode;
use crate::base::selectors::Selector;
use crate::error::SeleniumBaseError;
use crate::sb_cdp::{Browser, Page};

/// A minimal CDP driver for a browser that is already running.
///
/// See the [module documentation](self) for what it does and when to prefer
/// [`sb_cdp`](crate::sb_cdp) instead.
#[derive(Debug, Default)]
pub struct CdpDriver {
    /// The browser the driver is attached to.
    browser: Option<Browser>,
    /// The tab every command is sent to.
    page: Option<Page>,
}

impl CdpDriver {
    /// Creates a disconnected [`CdpDriver`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Attaches to the browser whose DevTools endpoint is at `host:port`.
    ///
    /// The driver then works on the browser's first tab, opening a blank one
    /// if there is none. Starting an already started driver attaches it
    /// afresh. The browser keeps running after [`stop`](Self::stop).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the endpoint cannot be
    /// reached, does not describe a DevTools browser, or no tab can be
    /// attached to.
    pub async fn start_async(&mut self, host: &str, port: u16) -> Result<(), SeleniumBaseError> {
        let browser = Browser::connect(host, port).await?;
        self.attach(browser).await
    }

    /// Drives a browser you already hold, for example one from
    /// [`Browser::launch`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if no tab can be attached to.
    pub async fn attach(&mut self, browser: Browser) -> Result<(), SeleniumBaseError> {
        let page = browser.default_page().await?;
        self.page = Some(page);
        self.browser = Some(browser);
        Ok(())
    }

    /// Detaches from the browser.
    ///
    /// A browser that [`start_async`](Self::start_async) attached to keeps
    /// running. One handed over by [`attach`](Self::attach) is closed only if
    /// that handle launched it.
    ///
    /// # Errors
    ///
    /// Never fails in practice; the `Result` leaves room for cleanup errors.
    pub async fn stop(&mut self) -> Result<(), SeleniumBaseError> {
        self.page = None;
        if let Some(browser) = self.browser.take() {
            browser.close().await?;
        }
        Ok(())
    }

    /// Whether the driver is attached to a browser.
    #[must_use]
    pub fn is_started(&self) -> bool {
        self.page.is_some()
    }

    /// Builds a CDP command payload. Exposed for tests.
    #[must_use]
    pub fn build_command(&self, id: u64, method: &str, params: Value) -> Value {
        json!({"id": id, "method": method, "params": params})
    }

    /// The tab commands are sent to.
    fn page(&self) -> Result<&Page, SeleniumBaseError> {
        self.page
            .as_ref()
            .ok_or_else(SeleniumBaseError::session_not_started)
    }

    /// Navigates to `url` and waits for the page to load.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) before
    /// [`start_async`](Self::start_async), or an error from the browser.
    pub async fn get(&self, url: &str) -> Result<(), SeleniumBaseError> {
        self.page()?.goto(url).await
    }

    /// Finds the first element matching the CSS `selector`.
    ///
    /// The page is asked with `document.querySelector` through
    /// `Runtime.evaluate`. The `DOM` protocol domain is never used, because a
    /// page can tell that a client is attached to it: `DOM.getDocument` switches
    /// it on as a side effect. So the node in the result has a
    /// [`node_id`](CdpNode::node_id) of 0, and its
    /// [`object_id`](CdpNode::object_id) is how it is used with
    /// `Runtime.callFunctionOn`. The reference belongs to the document as it is
    /// now: navigating invalidates it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches, and
    /// [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the page rejects the selector.
    pub async fn find(&self, selector: impl Into<Selector>) -> Result<CdpNode, SeleniumBaseError> {
        // `querySelector` reads CSS only: a selector of another kind is told so by
        // the page, as it always was.
        let text = Into::<Selector>::into(selector).to_string();
        let selector = text.as_str();
        let expression = format!(
            "document.querySelector({})",
            Value::String(selector.to_owned())
        );
        // By reference: the element itself cannot be sent back as JSON.
        let response = self
            .page()?
            .execute(
                "Runtime.evaluate",
                json!({"expression": expression, "returnByValue": false}),
            )
            .await?;
        if let Some(exception) = response.get("exceptionDetails") {
            let reason = exception
                .pointer("/exception/description")
                .or_else(|| exception.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("the script threw");
            return Err(SeleniumBaseError::invalid_selector(format!(
                "{selector}: {reason}"
            )));
        }
        // `null`, for no match, is an object without a reference.
        response
            .pointer("/result/objectId")
            .and_then(Value::as_str)
            .map(|object_id| CdpNode::from_object_id(object_id, selector))
            .ok_or_else(|| SeleniumBaseError::element_not_found(selector))
    }

    /// Clicks the centre of the first element matching `selector`.
    ///
    /// Waits for the element to be visible, scrolls it into view and clicks
    /// with real mouse events.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) or
    /// [`ErrorKind::ElementNotInteractable`](crate::ErrorKind::ElementNotInteractable) if the element does not
    /// become ready in time.
    pub async fn click(&self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        self.page()?.locator(selector).click().await
    }

    /// Focuses the element, clears it, and types `text` one key at a time,
    /// so the page sees key events.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn type_text(
        &self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.page()?.locator(selector).type_text(text).await
    }

    /// Evaluates `expression` and returns its value, such as `2` for `1 + 1`.
    ///
    /// Like Python's `evaluate`, a `return ` that starts the last line is
    /// dropped, so `return document.title` works.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the script throws.
    pub async fn evaluate(&self, expression: &str) -> Result<Value, SeleniumBaseError> {
        self.page()?.evaluate(expression).await
    }

    /// Captures a PNG screenshot and writes it to `path`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser cannot capture,
    /// or [`ErrorKind::Io`](crate::ErrorKind::Io) if the file cannot be written.
    pub async fn screenshot(&self, path: &Path) -> Result<(), SeleniumBaseError> {
        let bytes = self.page()?.screenshot().await?;
        tokio::fs::write(path, bytes).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::api::cdp_driver::*;
    use crate::error::ErrorKind;
    use base64::Engine;

    /// A driver attached to a mocked browser.
    async fn attached() -> (CdpDriver, crate::sb_cdp::MockCtrl) {
        let (browser, mock) = Browser::new_mocked();
        let mut driver = CdpDriver::new();
        driver.attach(browser).await.expect("attaches");
        (driver, mock)
    }

    #[test]
    fn build_command_payload() {
        let driver = CdpDriver::new();
        let payload = driver.build_command(7, "Runtime.evaluate", json!({"expression": "1+1"}));
        assert_eq!(payload["id"], 7);
        assert_eq!(payload["method"], "Runtime.evaluate");
        assert_eq!(payload["params"]["expression"], "1+1");
    }

    #[tokio::test]
    async fn a_driver_that_was_not_started_says_so() {
        let driver = CdpDriver::new();
        assert!(!driver.is_started());
        assert!(matches!(
            driver
                .get("http://example.test/")
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            driver
                .evaluate("1")
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            driver.find("a").await.map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
    }

    #[tokio::test]
    async fn page_commands_go_to_the_tab_session_not_the_browser_socket() {
        let (driver, mock) = attached().await;
        assert!(driver.is_started());

        driver
            .get("http://example.test/")
            .await
            .expect("entry should be present");
        driver
            .evaluate("1 + 1")
            .await
            .expect("evaluate script on page");

        // The mocked tab is attached as session "S1". A command sent without
        // a session reaches only the browser, which has no Page or Runtime
        // domain.
        for method in ["Page.navigate", "Runtime.evaluate"] {
            let calls = mock.calls_to(method);
            assert!(!calls.is_empty(), "{method} was sent");
            assert!(
                calls
                    .iter()
                    .all(|call| call.session_id.as_deref() == Some("S1")),
                "{method} must be addressed to the tab session: {calls:?}"
            );
        }
    }

    /// The lookups `find` sent. Attaching also evaluates the page helper
    /// script, which is not one.
    fn lookups(mock: &crate::sb_cdp::MockCtrl) -> Vec<crate::sb_cdp::Call> {
        mock.calls_to("Runtime.evaluate")
            .into_iter()
            .filter(|call| {
                call.params["expression"]
                    .as_str()
                    .is_some_and(|expression| expression.starts_with("document.querySelector("))
            })
            .collect()
    }

    /// The `Runtime.evaluate` answer for an element given back by reference.
    fn element(object_id: &str) -> Value {
        json!({"result": {
            "type": "object", "subtype": "node",
            "className": "HTMLButtonElement", "objectId": object_id,
        }})
    }

    #[tokio::test]
    async fn find_looks_the_element_up_in_the_page_and_never_asks_the_dom_domain() {
        let (driver, mock) = attached().await;
        mock.on("Runtime.evaluate", |params| {
            // The element comes back as a reference, not by value.
            if params["expression"] == r##"document.querySelector("#go")"##
                && params["returnByValue"] == false
            {
                Ok(element("node-7"))
            } else {
                Err("unexpected lookup".to_owned())
            }
        });

        let node = driver
            .find("#go")
            .await
            .expect("matching item should exist");

        assert_eq!(node, CdpNode::from_object_id("node-7", "#go"));
        let lookups = lookups(&mock);
        assert_eq!(lookups.len(), 1, "{lookups:?}");
        assert_eq!(lookups[0].session_id.as_deref(), Some("S1"));
        // `DOM.getDocument` switches the DOM domain on, which a page can feel,
        // and every node-id command needs it.
        let dom: Vec<_> = mock
            .calls()
            .into_iter()
            .filter(|call| call.method.starts_with("DOM."))
            .map(|call| call.method)
            .collect();
        assert!(dom.is_empty(), "find sent {dom:?}");
    }

    #[tokio::test]
    async fn find_hands_the_selector_to_the_page_as_a_string_literal() {
        let (driver, mock) = attached().await;
        mock.reply("Runtime.evaluate", element("node-1"));

        driver
            .find("a[title=\"x'y\"]")
            .await
            .expect("matching item should exist");

        let lookups = lookups(&mock);
        assert_eq!(
            lookups[0].params["expression"],
            r#"document.querySelector("a[title=\"x'y\"]")"#
        );
    }

    #[tokio::test]
    async fn find_reports_a_selector_that_matches_nothing_as_not_found() {
        let (driver, mock) = attached().await;
        // `querySelector` gives `null` for no match: an object without a
        // reference.
        mock.reply(
            "Runtime.evaluate",
            json!({"result": {"type": "object", "subtype": "null", "value": null}}),
        );

        let error = driver.find("#missing").await.expect_err("find should fail");
        assert!(
            matches!(error.kind(), ErrorKind::ElementNotFound{ selector, .. } if selector == "#missing"),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn find_passes_on_the_pages_complaint_about_a_bad_selector() {
        let (driver, mock) = attached().await;
        let reason = "SyntaxError: Failed to execute 'querySelector' on 'Document': \
                      '[' is not a valid selector.";
        mock.reply(
            "Runtime.evaluate",
            json!({
                "result": {"type": "object", "subtype": "error", "description": reason},
                "exceptionDetails": {"text": "Uncaught", "exception": {"description": reason}},
            }),
        );

        let error = driver.find("[").await.expect_err("find should fail");

        assert!(
            matches!(error.kind(), ErrorKind::InvalidSelector(_)),
            "{error:?}"
        );
        let message = error.to_string();
        assert!(message.contains("not a valid selector"), "{message}");
        assert!(message.contains('['), "{message}");
    }

    #[tokio::test]
    async fn evaluate_returns_the_value_and_turns_an_exception_into_an_error() {
        let (driver, mock) = attached().await;
        mock.reply(
            "Runtime.evaluate",
            json!({"result": {"type": "number", "value": 2}}),
        );
        assert_eq!(
            driver
                .evaluate("1 + 1")
                .await
                .expect("evaluate script on page"),
            2
        );
        // Like Python's `evaluate`, a final `return` is dropped.
        assert_eq!(
            driver
                .evaluate("return 1 + 1")
                .await
                .expect("evaluate script on page"),
            2
        );
        let sent = mock
            .calls_to("Runtime.evaluate")
            .pop()
            .expect("collection should be non-empty");
        assert_eq!(sent.params["expression"], "1 + 1");

        mock.reply(
            "Runtime.evaluate",
            json!({
                "result": {"type": "object"},
                "exceptionDetails": {"text": "Uncaught", "exception": {"description": "boom"}}
            }),
        );
        let error = driver
            .evaluate("throw new Error('boom')")
            .await
            .expect_err("evaluate should fail");
        assert!(error.to_string().contains("boom"), "{error}");
    }

    #[tokio::test]
    async fn screenshot_writes_the_decoded_png() {
        let (driver, mock) = attached().await;
        let png = b"\x89PNG not really";
        mock.reply(
            "Page.captureScreenshot",
            json!({"data": base64::prelude::BASE64_STANDARD.encode(png)}),
        );

        let dir = tempfile::tempdir().expect("create temp directory");
        let path = dir.path().join("shot.png");
        driver.screenshot(&path).await.expect("capture screenshot");
        assert_eq!(std::fs::read(&path).expect("read file bytes"), png);
        assert_eq!(
            mock.calls_to("Page.captureScreenshot")[0]
                .session_id
                .as_deref(),
            Some("S1")
        );
    }

    #[tokio::test]
    async fn stop_detaches_and_later_calls_fail() {
        let (mut driver, _mock) = attached().await;
        driver.stop().await.expect("stop session or service");
        assert!(!driver.is_started());
        assert!(matches!(
            driver
                .get("http://example.test/")
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        // Stopping twice is harmless.
        driver.stop().await.expect("stop session or service");
    }

    /// Connects to a real Chrome by its debugging port and drives a page.
    ///
    /// Run with `cargo test --lib cdp_driver -- --ignored`.
    #[tokio::test]
    #[ignore = "launches a real Chrome"]
    #[serial_test::serial(chrome)]
    async fn drives_a_real_chrome_it_connected_to_by_port() {
        use crate::sb_cdp::LaunchOptions;

        let browser = Browser::launch(
            LaunchOptions::builder()
                .headless(true)
                .no_sandbox(std::env::var_os("CI").is_some())
                .build()
                .expect("build instance"),
        )
        .await
        .expect("Chrome starts");
        let port = browser.debugging_port();

        let mut driver = CdpDriver::new();
        driver
            .start_async("127.0.0.1", port)
            .await
            .expect("attaches to the running Chrome by port");
        // `%2B` is a plus sign; a bare one would be read as part of the URL.
        driver
            .get(
                "data:text/html,<title>Driver</title><input id=txt>\
                 <button id=go onclick=\"document.title='clicked:'%2Bdocument.getElementById('txt').value\">Go</button>",
            )
            .await
            .expect("entry should be present");

        assert_eq!(
            driver
                .evaluate("1 + 1")
                .await
                .expect("evaluate script on page"),
            2
        );
        assert_eq!(
            driver
                .evaluate("return document.title")
                .await
                .expect("evaluate script on page"),
            "Driver"
        );
        // The element is found by reference, so the DOM domain stays off.
        let found = driver
            .find("#go")
            .await
            .expect("matching item should exist");
        assert_eq!(found.node_id, 0);
        let object_id = found.object_id.expect("a found element has an object id");
        let id = driver
            .page()
            .expect("page should succeed")
            .execute(
                "Runtime.callFunctionOn",
                json!({
                    "objectId": object_id,
                    "functionDeclaration": "function() { return this.id; }",
                    "returnByValue": true,
                }),
            )
            .await
            .expect("execute command");
        assert_eq!(id["result"]["value"], "go");
        assert!(matches!(
            driver
                .find("#nothing-here")
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::ElementNotFound { .. })
        ));

        driver
            .type_text("#txt", "ada")
            .await
            .expect("type text should succeed");
        driver.click("#go").await.expect("click element");
        assert_eq!(
            driver
                .evaluate("document.title")
                .await
                .expect("evaluate script on page"),
            "clicked:ada"
        );

        let dir = tempfile::tempdir().expect("create temp directory");
        let shot = dir.path().join("shot.png");
        driver.screenshot(&shot).await.expect("capture screenshot");
        assert!(
            std::fs::read(&shot)
                .expect("read file bytes")
                .starts_with(b"\x89PNG")
        );

        driver.stop().await.expect("stop session or service");
        // Detaching leaves the browser the driver did not start running.
        assert!(browser.is_connected());
        browser.close().await.expect("close handle");
    }
}
