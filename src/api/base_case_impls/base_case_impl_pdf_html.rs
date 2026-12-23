// Additional BaseCase methods for PDF, HTML parsing, and themed tours.

/// Browser log messages from these libraries are not page errors, so
/// `assert_no_js_errors` ignores them (Python SeleniumBase does the same).
const IGNORED_ERROR_SOURCES: [&str; 2] = [
    "//cdnjs.cloudflare.com/ajax/libs/messenger",
    "//cdnjs.cloudflare.com/ajax/libs/underscore",
];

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

impl BaseCase {
    /// Captures the current page as a PDF using CDP `Page.printToPDF` on
    /// Chromium sessions, or WebDriver BiDi `browsingContext.print` on
    /// non-DevTools BiDi sessions (such as Firefox BiDi).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] if the session has neither CDP nor
    /// WebDriver BiDi, or the response has no PDF data, and an I/O error if the
    /// file cannot be written.
    pub async fn print_to_pdf(&self, filename: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        let bytes = if !self.session.has_devtools_channel() && self.session.has_bidi_endpoint() {
            self.session.bidi_print().await?
        } else {
            let response = self
                .session
                .execute_cdp_with_params(
                    "Page.printToPDF",
                    serde_json::json!({
                        "printBackground": true,
                        "preferCSSPageSize": true,
                    }),
                )
                .await?;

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

    /// Asserts that the browser reported no severe JavaScript errors.
    ///
    /// This reads (and so clears) the browser's log on Chromium, drains the
    /// session's BiDi `log.entryAdded` error buffer on non-DevTools BiDi
    /// sessions (such as Firefox BiDi), or inspects the page error buffer on
    /// direct CDP attachments, matching Python SeleniumBase's
    /// `assert_no_js_errors`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] listing the errors, or a
    /// WebDriver error if the browser has neither a `/log` endpoint nor BiDi.
    pub async fn assert_no_js_errors(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.session.pure_cdp_page() {
            // A direct CDP attachment has no driver log: the page's own errors.
            page.assert_no_js_errors().await?;
            let message = demo::label_message("ASSERT NO JS ERRORS");
            self.demo_assert_success(&message, Some(&Selector::css("html"))).await;
            return Ok(());
        }

        let errors: Vec<String> = if !self.session.has_devtools_channel()
            && self.session.has_bidi_endpoint()
        {
            self.session
                .bidi_drain_js_errors()
                .await?
                .into_iter()
                .filter(|msg| !is_ignored_error_source(msg))
                .collect()
        } else {
            let entries = self.session.webdriver()?.browser_log().await?;
            severe_js_errors(&entries)
                .into_iter()
                .map(|entry| entry.message.clone())
                .collect()
        };
        if errors.is_empty() {
            let message = demo::label_message("ASSERT NO JS ERRORS");
            self.demo_assert_success(&message, Some(&Selector::css("html"))).await;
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
        .unwrap()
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
}
