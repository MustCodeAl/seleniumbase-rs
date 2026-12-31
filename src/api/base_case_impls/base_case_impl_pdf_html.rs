// Additional BaseCase methods for PDF, HTML parsing, and themed tours.

/// Browser log messages from these libraries are not page errors, so
/// `assert_no_js_errors` ignores them (Python SeleniumBase does the same).
const IGNORED_ERROR_SOURCES: [&str; 2] = [
    "//cdnjs.cloudflare.com/ajax/libs/messenger",
    "//cdnjs.cloudflare.com/ajax/libs/underscore",
];

/// Idempotent page script installing `window.__sbrs_js_errors` listeners for
/// `error`, `unhandledrejection`, and `console.error` (fallback for browsers
/// without `/log` or BiDi, such as Safari and classic non-BiDi Firefox).
const INSTALL_JS_ERROR_COLLECTOR_SCRIPT: &str = r#"(function() {
    if (window.__sbrs_js_errors_installed) return true;
    window.__sbrs_js_errors_installed = true;
    window.__sbrs_js_errors = window.__sbrs_js_errors || [];
    function pushError(msg) {
        try {
            window.__sbrs_js_errors.push(String(msg));
        } catch (_) {}
    }
    window.addEventListener('error', function(e) {
        var loc = (e && e.filename) ? (e.filename + ':' + (e.lineno || 0) + ':' + (e.colno || 0) + ' ') : '';
        var msg = (e && e.message) ? e.message : ((e && e.error && e.error.message) ? e.error.message : 'Script error');
        pushError(loc + msg);
    });
    window.addEventListener('unhandledrejection', function(e) {
        var reason = e && e.reason;
        var msg = (reason && reason.stack) ? reason.stack : ((reason && reason.message) ? reason.message : String(reason || 'Unhandled promise rejection'));
        pushError('UnhandledRejection: ' + msg);
    });
    var origError = console.error;
    console.error = function() {
        try {
            var parts = [];
            for (var i = 0; i < arguments.length; i++) {
                var a = arguments[i];
                parts.push(a && a.message ? a.message : String(a));
            }
            pushError(parts.join(' '));
        } catch (_) {}
        if (typeof origError === 'function') {
            return origError.apply(console, arguments);
        }
    };
    return true;
})();"#;

/// Drains `window.__sbrs_js_errors` and clears the buffer.
const DRAIN_JS_ERROR_COLLECTOR_SCRIPT: &str = r#"return (function() {
    var errs = Array.isArray(window.__sbrs_js_errors) ? window.__sbrs_js_errors.slice() : [];
    window.__sbrs_js_errors = [];
    return errs;
})();"#;

/// Whether a browser log message comes from a third-party library ignored by
/// `assert_no_js_errors`.
fn is_ignored_error_source(message: &str) -> bool {
    IGNORED_ERROR_SOURCES
        .iter()
        .any(|source| message.contains(source))
}

/// The `SEVERE` browser log entries that count as JavaScript errors.
fn severe_js_errors(entries: &[thirtyfour::BrowserLogEntry]) -> Vec<&thirtyfour::BrowserLogEntry> {
    entries
        .iter()
        .filter(|entry| entry.level == "SEVERE")
        .filter(|entry| !is_ignored_error_source(&entry.message))
        .collect()
}

/// Filters collected `window.__sbrs_js_errors` strings against `IGNORED_ERROR_SOURCES`.
fn collected_js_errors(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|msg| !is_ignored_error_source(msg))
        .map(str::to_owned)
        .collect()
}

/// Whether `error` from `POST /session/{id}/log` means the driver does not
/// implement the legacy Selenium log endpoint (404 / unknown command / unsupported).
fn is_unsupported_browser_log_error(error: &SeleniumBaseError) -> bool {
    let ErrorKind::WebDriver(driver) = error.kind() else {
        return false;
    };
    let msg = driver.message().to_ascii_lowercase();
    msg.contains("unknown command")
        || msg.contains("unknown method")
        || msg.contains("unsupport")
        || msg.contains("not found")
        || msg.contains("404")
        || msg.contains("cannot call non w3c")
}

impl BaseCase {
    /// Captures the current page as a PDF using CDP `Page.printToPDF` on
    /// Chromium sessions, WebDriver BiDi `browsingContext.print` on
    /// non-DevTools BiDi sessions (such as Firefox BiDi), or W3C WebDriver
    /// `POST /session/{id}/print` on non-CDP, non-BiDi sessions (such as
    /// Safari 16.4+ or classic Firefox WebDriver).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if the response has no or invalid PDF data,
    /// [`ErrorKind::WebDriver`] / [`ErrorKind::CdpDriver`] if the driver rejects
    /// printing, and [`ErrorKind::Io`] if the file cannot be written.
    pub async fn print_to_pdf(&self, filename: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        let bytes = if self.session.pure_cdp_page().is_some() || self.session.has_devtools_channel()
        {
            let params = serde_json::json!({
                "printBackground": true,
                "preferCSSPageSize": true,
            });
            let response = if self.session.pure_cdp_page().is_some() || self.is_cdp_mode_active() {
                self.session
                    .execute_cdp_with_params("Page.printToPDF", params)
                    .await?
            } else {
                self.session
                    .chromium_devtools("printing to PDF")?
                    .execute("Page.printToPDF", params)
                    .await?
            };

            let data = response
                .get("data")
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    SeleniumBaseError::unsupported("PDF data missing from CDP response".to_owned())
                })?;

            BASE64_STANDARD.decode(data).map_err(|e| {
                SeleniumBaseError::unsupported(format!("Failed to decode PDF: {e:#}"))
                    .with_source(e)
            })?
        } else if self.session.has_bidi_endpoint() {
            self.session.bidi_print().await?
        } else {
            self.session.webdriver_print_pdf().await?
        };

        tokio::fs::write(filename, bytes).await?;
        Ok(())
    }

    /// Alias for `print_to_pdf`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`print_to_pdf`](Self::print_to_pdf).
    pub async fn save_as_pdf(&self, filename: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        self.print_to_pdf(filename).await
    }

    /// Extracts text from a PDF file on disk.
    ///
    /// Needs the `pdf` Cargo feature.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`] if reading `filename` fails, or
    /// [`ErrorKind::Pdf`] if the file cannot be parsed or is encrypted.
    #[cfg(feature = "pdf")]
    pub fn pdf_text(&self, filename: impl AsRef<Path>) -> Result<String, SeleniumBaseError> {
        pdf::extract_text_from_file(filename)
    }

    /// Asserts that `text` appears inside the given PDF.
    ///
    /// Needs the `pdf` Cargo feature.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if `text` is not
    /// present in the extracted PDF text, or the errors of [`pdf_text`](Self::pdf_text).
    #[cfg(feature = "pdf")]
    pub fn assert_pdf_text(&self, filename: impl AsRef<Path>, text: &str) -> Result<(), SeleniumBaseError> {
        let content = self.pdf_text(filename.as_ref())?;
        if !content.contains(text) {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "PDF '{}' did not contain text '{}'",
                filename.as_ref().display(), text
            )));
        }
        Ok(())
    }

    /// Returns a BeautifulSoup-style parser for the current page source.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if fetching the page source fails.
    pub async fn beautiful_soup_object(&self) -> Result<BeautifulSoup, SeleniumBaseError> {
        let source = self.page_source().await?;
        Ok(BeautifulSoup::parse(&source))
    }


    

    /// Full-screens the browser window.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if fullscreening fails.
    pub async fn fullscreen_window(&self) -> Result<(), SeleniumBaseError> {
            self.session.fullscreen_window().await
        }

    /// Returns the screen width via JavaScript.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, [`ErrorKind::WebDriver`] or
    /// [`ErrorKind::CdpDriver`] if executing the script fails, or
    /// [`ErrorKind::Unsupported`] if the script returns a
    /// non-integer value.
    pub async fn screen_width(&self) -> Result<i64, SeleniumBaseError> {
        let value = self.execute_script("return window.screen.width;").await?;
        value
            .as_i64()
            .ok_or_else(|| SeleniumBaseError::unsupported("screen width not a number".to_owned()))
    }

    /// Returns the screen height via JavaScript.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, [`ErrorKind::WebDriver`] or
    /// [`ErrorKind::CdpDriver`] if executing the script fails, or
    /// [`ErrorKind::Unsupported`] if the script returns a
    /// non-integer value.
    pub async fn screen_height(&self) -> Result<i64, SeleniumBaseError> {
        let value = self.execute_script("return window.screen.height;").await?;
        value
            .as_i64()
            .ok_or_else(|| SeleniumBaseError::unsupported("screen height not a number".to_owned()))
    }

    /// Returns the locale the browser was configured with, if one was.
    ///
    /// `None` means no locale was set, so the browser uses its own default.
    /// Use [`BaseCase::locale_code`] to ask the browser what it is using.
    pub fn configured_locale(&self) -> Option<&str> {
        self.config.browser.lang.as_deref()
    }

    /// Returns the configured browser locale, or `en-US` when none was
    /// configured.
    ///
    /// The `en-US` fallback is a guess, not what the browser reports: a browser
    /// started without a locale uses the operating system's. Call
    /// [`BaseCase::configured_locale`] to tell the two apart, or
    /// [`BaseCase::locale_code`] for the locale the browser is using.
    pub fn locale(&self) -> String {
        self.configured_locale().unwrap_or("en-US").to_owned()
    }

    /// Idempotently attaches page-side JavaScript error listeners (`error`,
    /// `unhandledrejection`, and `console.error`) into `window.__sbrs_js_errors`.
    ///
    /// On Safari and classic non-BiDi Firefox (where neither WebDriver `/log`
    /// nor BiDi `log.entryAdded` is available), [`assert_no_js_errors`](Self::assert_no_js_errors)
    /// falls back to reading and draining `window.__sbrs_js_errors`. Call this
    /// after opening a page if you want errors captured before invoking
    /// `assert_no_js_errors`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or
    /// [`ErrorKind::WebDriver`] / [`ErrorKind::CdpDriver`] if script evaluation
    /// fails.
    pub async fn install_js_error_collector(&self) -> Result<(), SeleniumBaseError> {
        self.execute_script(INSTALL_JS_ERROR_COLLECTOR_SCRIPT)
            .await?;
        Ok(())
    }

    /// Collects JavaScript error messages for a WebDriver session, falling back
    /// to `window.__sbrs_js_errors` when a non-DevTools, non-BiDi driver
    /// (Safari or classic Firefox) rejects `POST /session/{id}/log`.
    async fn collect_webdriver_js_errors(&self) -> Result<Vec<String>, SeleniumBaseError> {
        let driver = self.session.webdriver()?;
        match driver.browser_log().await {
            Ok(entries) => Ok(severe_js_errors(&entries)
                .into_iter()
                .map(|entry| entry.message.clone())
                .collect()),
            Err(error) => {
                let sb_error = SeleniumBaseError::from(error);
                if !self.session.has_devtools_channel()
                    && !self.session.has_bidi_endpoint()
                    && is_unsupported_browser_log_error(&sb_error)
                {
                    let value = self.execute_script(DRAIN_JS_ERROR_COLLECTOR_SCRIPT).await?;
                    return Ok(collected_js_errors(&value));
                }
                Err(sb_error)
            }
        }
    }

    /// Returns severe JavaScript error messages collected for the active session.
    ///
    /// Reads (and clears) the browser's log on Chromium WebDriver, drains the
    /// session's BiDi `log.entryAdded` error buffer on non-DevTools BiDi
    /// sessions (such as Firefox BiDi), reads the page error buffer on direct
    /// Pure CDP attachments, or drains `window.__sbrs_js_errors` on Safari and
    /// classic non-BiDi Firefox when `/log` is unsupported.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or a
    /// driver error if reading logs fails.
    pub async fn js_errors(&self) -> Result<Vec<String>, SeleniumBaseError> {
        if let Some(page) = self.session.pure_cdp_page() {
            return page.js_errors().await;
        }
        if !self.session.has_devtools_channel() && self.session.has_bidi_endpoint() {
            return Ok(self
                .session
                .bidi_drain_js_errors()
                .await?
                .into_iter()
                .filter(|msg| !is_ignored_error_source(msg))
                .collect());
        }
        self.collect_webdriver_js_errors().await
    }

    /// Asserts that the browser reported no severe JavaScript errors.
    ///
    /// This reads (and so clears) the browser's log on Chromium, drains the
    /// session's BiDi `log.entryAdded` error buffer on non-DevTools BiDi
    /// sessions (such as Firefox BiDi), inspects the page error buffer on
    /// direct CDP attachments, or reads and drains `window.__sbrs_js_errors`
    /// on Safari and classic non-BiDi Firefox when `/log` is unsupported,
    /// matching Python SeleniumBase's `assert_no_js_errors`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] listing the errors, or a
    /// WebDriver error if reading logs/errors fails.
    pub async fn assert_no_js_errors(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.session.pure_cdp_page() {
            // A direct CDP attachment has no driver log: the page's own errors.
            page.assert_no_js_errors().await?;
            let message = demo::label_message("ASSERT NO JS ERRORS");
            self.demo_assert_success(&message, Some(&Selector::css("html")))
                .await;
            return Ok(());
        }

        let errors = self.js_errors().await?;
        if errors.is_empty() {
            let message = demo::label_message("ASSERT NO JS ERRORS");
            self.demo_assert_success(&message, Some(&Selector::css("html")))
                .await;
            return Ok(());
        }
        let listed = errors.join("\n");
        let url = match self.session.webdriver()?.current_url().await {
            Ok(url) => url.to_string(),
            Err(_) => "the page".to_owned(),
        };
        Err(SeleniumBaseError::assertion_failed(format!(
            "JavaScript errors found on {url} =>\n{listed}"
        )))
    }

    /// Converts a CSS selector to an equivalent XPath expression.
    ///
    /// Supports type, `*`, `#id`, `.class`, attribute selectors (`[a]`, `[a=v]`
    /// and the `~=`, `|=`, `^=`, `$=`, `*=` forms), the descendant, `>`, `+` and
    /// `~` combinators, comma-separated lists, and the pseudo-classes
    /// `:first-child`, `:last-child`, `:only-child`, `:first-of-type`,
    /// `:last-of-type`, `:nth-child(n)`, `:nth-of-type(n)` (a number, `odd` or
    /// `even`), `:empty` and `:contains("text")`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] for a selector it cannot
    /// convert, rather than an XPath expression that is not valid.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn demo(sb: &seleniumbase_rs::BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// assert_eq!(sb.convert_css_to_xpath("form > input#user")?, "//form/input[@id='user']");
    /// # Ok(())
    /// # }
    /// ```
    pub fn convert_css_to_xpath(&self, css: &str) -> Result<String, SeleniumBaseError> {
        css_to_xpath(css)
    }
}

#[cfg(test)]
mod tests_pdf_html {
    use super::*;

    fn entry(level: &str, message: &str) -> thirtyfour::BrowserLogEntry {
        serde_json::from_value(serde_json::json!({
            "level": level, "message": message, "timestamp": 0
        }))
        .expect("deserialize JSON value")
    }

    #[test]
    fn only_severe_entries_are_js_errors() {
        let entries = vec![
            entry("INFO", "0 errors found"),
            entry("WARNING", "error-prone but only a warning"),
            entry("SEVERE", "https://x/app.js 1:1 Uncaught TypeError: x is not a function"),
            entry("SEVERE", "https://cdnjs.cloudflare.com/ajax/libs/messenger/1.5.0/js/m.js"),
            entry("SEVERE", "see //cdnjs.cloudflare.com/ajax/libs/underscore/1.9.1/u.js"),
        ];
        let errors = severe_js_errors(&entries);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Uncaught TypeError"));
    }

    #[test]
    fn an_unconfigured_locale_is_distinguishable_from_the_fallback() {
        let config = BrowserConfig::default();
        let sb = BaseCase::with_session(config.clone(), BrowserSession::disconnected());
        assert_eq!(sb.configured_locale(), None);
        assert_eq!(sb.locale(), "en-US");
        let config = config.into_builder().locale("de-DE").build().expect("a valid config");
        let sb = BaseCase::with_session(config, BrowserSession::disconnected());
        assert_eq!(sb.configured_locale(), Some("de-DE"));
        assert_eq!(sb.locale(), "de-DE");
    }

    #[test]
    fn collector_scripts_and_ignored_source_filtering_are_valid() {
        assert!(INSTALL_JS_ERROR_COLLECTOR_SCRIPT.contains("window.__sbrs_js_errors"));
        assert!(INSTALL_JS_ERROR_COLLECTOR_SCRIPT.contains("addEventListener('error'"));
        assert!(INSTALL_JS_ERROR_COLLECTOR_SCRIPT.contains("unhandledrejection"));
        assert!(INSTALL_JS_ERROR_COLLECTOR_SCRIPT.contains("console.error"));
        assert!(DRAIN_JS_ERROR_COLLECTOR_SCRIPT.contains("window.__sbrs_js_errors"));

        let filtered = collected_js_errors(&serde_json::json!([
            "https://cdnjs.cloudflare.com/ajax/libs/messenger/1.5.0/js/m.js failed",
            "//cdnjs.cloudflare.com/ajax/libs/underscore/1.9.1/u.js error",
            "https://example.com/app.js:12:4 ReferenceError: boom is not defined",
            "UnhandledRejection: fail"
        ]));
        assert_eq!(
            filtered,
            vec![
                "https://example.com/app.js:12:4 ReferenceError: boom is not defined",
                "UnhandledRejection: fail"
            ]
        );
    }

    #[tokio::test]
    async fn assert_no_js_errors_falls_back_to_page_collector_when_log_unsupported() {
        use crate::base::config::Browser;
        use crate::common::webdriver_mock::{MockWebDriver, Reply};
        use serde_json::json;

        let mock = MockWebDriver::start(json!({ "browserName": "Safari" }), |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/log") => Reply::Error(404, "unknown command"),
                ("POST", "/execute/sync") => {
                    let script = req.body["script"].as_str().unwrap_or("");
                    if script.contains("__sbrs_js_errors_installed") {
                        Reply::Value(json!(true))
                    } else {
                        Reply::Value(json!(["Uncaught RangeError: bad"]))
                    }
                }
                ("GET", "/url") => Reply::Value(json!("https://example.com/safari")),
                _ => Reply::Value(Value::Null),
            }
        });
        let mut config = BrowserConfig::builder()
            .browser(Browser::Safari)
            .webdriver_url(mock.url())
            .build()
            .expect("valid config");
        config.session.auto_start_driver = false;
        let sb = BaseCase::new(config).await.expect("connect");

        sb.install_js_error_collector()
            .await
            .expect("install collector");
        let err = sb
            .assert_no_js_errors()
            .await
            .expect_err("collected error triggers assertion");
        let ErrorKind::AssertionFailed(message) = err.kind() else {
            panic!("expected AssertionFailed, got {err:?}");
        };
        assert!(message.contains("Uncaught RangeError: bad"), "{message}");
        assert!(message.contains("example.com/safari"), "{message}");
    }

    #[tokio::test]
    async fn print_to_pdf_dispatches_cdp_bidi_and_w3c_print_in_order() {
        use crate::base::config::Browser;
        use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};
        use serde_json::json;

        let dir = tempfile::tempdir().expect("tempdir");
        let cdp_b64 = BASE64_STANDARD.encode(b"%PDF-cdp");
        let w3c_b64 = BASE64_STANDARD.encode(b"%PDF-w3c");

        // (a) Chromium CDP: Page.printToPDF via /goog/cdp/execute.
        let chrome = MockWebDriver::start(json!({ "browserName": "chrome" }), move |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/goog/cdp/execute") if req.body["cmd"] == "Page.printToPDF" => {
                    Reply::Value(json!({ "data": cdp_b64 }))
                }
                _ => Reply::Value(Value::Null),
            }
        });
        let mut cfg_chrome = BrowserConfig::builder()
            .browser(Browser::Chrome)
            .webdriver_url(chrome.url())
            .build()
            .expect("valid config");
        cfg_chrome.session.auto_start_driver = false;
        let sb_chrome = BaseCase::new(cfg_chrome).await.expect("connect chrome");
        let chrome_path = dir.path().join("chrome.pdf");
        sb_chrome
            .print_to_pdf(&chrome_path)
            .await
            .expect("chrome pdf");
        assert_eq!(
            tokio::fs::read(&chrome_path).await.expect("read"),
            b"%PDF-cdp"
        );
        assert_eq!(chrome.requests("/print").len(), 0);

        // (b) Firefox BiDi: browsingContext.print.
        let bidi = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "browsingContext.getTree" => Ok(json!({
                "contexts": [{ "context": "ctx-1", "url": "https://example.com", "children": [] }]
            })),
            "browsingContext.print" => Ok(json!({ "data": BASE64_STANDARD.encode(b"%PDF-bidi") })),
            _ => Ok(json!({})),
        })
        .await;
        let ff_bidi = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi.url() }),
            |_| Reply::Value(Value::Null),
        );
        let mut cfg_bidi = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(ff_bidi.url())
            .bidi(true)
            .build()
            .expect("valid config");
        cfg_bidi.session.auto_start_driver = false;
        let sb_bidi = BaseCase::new(cfg_bidi).await.expect("connect bidi");
        let bidi_path = dir.path().join("bidi.pdf");
        sb_bidi.print_to_pdf(&bidi_path).await.expect("bidi pdf");
        assert_eq!(
            tokio::fs::read(&bidi_path).await.expect("read"),
            b"%PDF-bidi"
        );
        assert_eq!(ff_bidi.requests("/print").len(), 0);

        // (c) Safari / classic Firefox: W3C POST /print fallback.
        let safari = MockWebDriver::start(json!({ "browserName": "Safari" }), move |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/print") => Reply::Value(json!(w3c_b64)),
                _ => Reply::Value(Value::Null),
            }
        });
        let mut cfg_safari = BrowserConfig::builder()
            .browser(Browser::Safari)
            .webdriver_url(safari.url())
            .build()
            .expect("valid config");
        cfg_safari.session.auto_start_driver = false;
        let sb_safari = BaseCase::new(cfg_safari).await.expect("connect safari");
        let safari_path = dir.path().join("safari.pdf");
        sb_safari
            .print_to_pdf(&safari_path)
            .await
            .expect("safari pdf");
        assert_eq!(
            tokio::fs::read(&safari_path).await.expect("read"),
            b"%PDF-w3c"
        );
        assert_eq!(safari.requests("/print").len(), 1);
    }
}
