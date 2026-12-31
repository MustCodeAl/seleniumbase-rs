// Included in `base_case.rs` (visibility checks, assertions, visual checks, and links).

impl BaseCase {
    async fn is_raw_selector_visible(&self, selector: Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(selector)?;
        let elem = match self.session.find(selector).await {
            Ok(elem) => elem,
            Err(err) if err.is_element_not_found() => {
                return Ok(false);
            }
            Err(err) => return Err(err),
        };
        elem.is_visible().await
    }

    /// Executes the `is_link_text_visible` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if building the link-text selector
    /// fails, or a driver error if the element exists but querying visibility fails.
    pub async fn is_link_text_visible(&self, link_text: &str) -> Result<bool, SeleniumBaseError> {
        self.is_raw_selector_visible(Selector::link_text(link_text))
            .await
    }

    /// Executes the `is_partial_link_text_visible` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if building the partial-link-text
    /// selector fails, or a driver error if the element exists but querying visibility fails.
    pub async fn is_partial_link_text_visible(
        &self,
        partial_link_text: &str,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_raw_selector_visible(Selector::partial_link_text(partial_link_text))
            .await
    }

    /// Executes the `assert_link_text` action, waiting up to the default timeout.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if a link with `link_text` is not
    /// visible before the default timeout expires, [`ErrorKind::TestLifecycle`]
    /// if skipped via Escape, or the underlying driver error.
    pub async fn assert_link_text(&self, link_text: &str) -> Result<(), SeleniumBaseError> {
        let selector = Selector::link_text(link_text);
        self.wait_for_element_visible(&selector, self.default_wait())
            .await?;
        let message = demo::braced_message("ASSERT LINK TEXT", link_text);
        self.demo_assert_success(&message, Some(&selector)).await;
        Ok(())
    }

    /// Executes the `click_partial_link_text` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`] if no matching link is found, or
    /// the driver error when clicking.
    pub async fn click_partial_link_text(
        &mut self,
        partial_link_text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(Selector::partial_link_text(partial_link_text))?;
        self.record("click_partial_link_text", Some(partial_link_text), None);
        let before = self.demo_page_before().await;
        self.session.find(selector).await?.click().await?;
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Executes the `smooth_scroll_to` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn smooth_scroll_to(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.smooth_scroll_to_inner(&selector.into()).await
    }

    async fn smooth_scroll_to_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let script = format!(
            "document.querySelector({}).scrollIntoView({{behavior: 'smooth', block: 'center'}});",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        tokio::time::sleep(Duration::from_millis(800)).await;
        Ok(())
    }

    /// Executes the `uc_click` action (alias for human_click, often used in UC mode stealth).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`human_click`](Self::human_click).
    pub async fn uc_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let sel = selector.into();
        self.human_click(sel.as_str()).await
    }

    /// Executes the `uc_type` action (alias for human_type, often used in UC mode stealth).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`human_type`](Self::human_type).
    pub async fn uc_type(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let sel = selector.into();
        self.human_type(sel.as_str(), text).await
    }

    /// Opens `url` in UC mode after reconnecting the session.
    ///
    /// Reconnecting can help evade detection schemes that fingerprint the
    /// WebDriver session state across navigations.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`reconnect`](Self::reconnect) or
    /// [`open`](Self::open).
    pub async fn uc_open_with_reconnect(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.reconnect().await?;
        self.open(url).await?;
        Ok(())
    }

    /// Opens `url` in UC mode after a brief disconnect/reconnect cycle.
    ///
    /// This is a best-effort anti-detection helper: it quits the current
    /// WebDriver session, creates a fresh one with the same config, and then
    /// navigates to `url`.
    ///
    /// # Errors
    ///
    /// Returns the driver or browser launch error if closing or reopening the
    /// session fails, or the errors of [`open`](Self::open).
    pub async fn uc_open_with_disconnect(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        // Only the active browser is replaced; the others stay open.
        self.session.quit().await?;
        let session = BrowserSession::connect(self.config.clone()).await?;
        self.session = session;
        self.open(url).await?;
        Ok(())
    }

    // --- JS Code Execution Helpers ---

    /// Injects the active-CSS helper script into the current page.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn execute_active_css_js(&mut self) -> Result<(), SeleniumBaseError> {
        let js = crate::js_code::active_css_js::ACTIVE_CSS_JS;
        self.execute_script(js).await?;
        Ok(())
    }

    // --- Tour Helpers ---

    // --- Visual Testing ---

    /// Compares the structure of the page with the baseline saved under
    /// `name`, or saves it as the baseline when there is none (or when the run
    /// resets baselines).
    ///
    /// Corresponds to Python's `check_window`. The baseline is the folder
    /// `visual_baseline/<test>/<name>` in the working directory, where the
    /// test is the name given by [`set_test_name`](Self::set_test_name)
    /// (what [`sb_test!`](crate::sb_test) does), or else the name of the
    /// running test (the last part of the thread's name under `cargo test`,
    /// the function), as in Python: two tests of the same function name
    /// share their baselines, so give each a test name or a `name` of its
    /// own. It
    /// holds `page_url.txt`, `baseline.png` and
    /// `tags_level_1.txt` to `tags_level_3.txt`, one entry for each tag below
    /// `<body>`: the tag names (level 1), with the sorted names of its
    /// attributes (level 2), with the attribute values (level 3).
    ///
    /// The levels work as in Python. A `level` of 0 is a dry run that compares
    /// everything and logs a difference without failing. Level 1 compares the
    /// tags, level 2 the tags and attribute names and level 3 the tags and
    /// attribute values. At every level a page on another domain than the
    /// baseline's is a difference too. The screenshot is saved for a person to
    /// look at and is not compared, so a repainted pixel is no difference. The
    /// `baseline`, `check_domain` and `full_diff` arguments are not ported;
    /// [`RunSettingsBuilder::reset_visual_baseline`](crate::RunSettingsBuilder::reset_visual_baseline) sets the baseline again.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the page differs from
    /// the baseline at a `level` above 0, and
    /// [`ErrorKind::InvalidConfig`] if `level` is not 0, 1, 2 or 3,
    /// `name` is not a plain name or the baseline cannot be read or written.
    pub async fn check_window(&mut self, name: &str, level: u8) -> Result<(), SeleniumBaseError> {
        use crate::api::run_settings::{
            BaselineAction, apply_check_level, check_level, check_page_structure,
        };
        let checked = check_level(f64::from(level))?;
        let dir = check_window_folder(self.test_name.as_deref(), name)?;
        // Python waits for the page to settle before it reads it.
        if let Err(error) = self.wait_for_ready_state_complete().await {
            tracing::debug!(%error, "check_window ready_state wait returned error before snapshot");
        }
        let url = self.current_url().await?;
        let html = self.page_source().await?;
        let png = self.screenshot_as_png().await?;
        let action = if self.run_settings.reset_visual_baseline() {
            BaselineAction::Reset
        } else {
            BaselineAction::Compare
        };
        let outcome = tokio::task::spawn_blocking(move || {
            check_page_structure(&dir, &url, &html, &png, action, checked)
        })
        .await
        .map_err(|error| {
            SeleniumBaseError::invalid_config(format!("check_window task panicked: {error:#}"))
                .with_source(error)
        })?;
        apply_check_level(outcome, f64::from(level))
    }

    /// Compares a screenshot of the page with the baseline image saved under
    /// `name` (feature `visual`), or saves it as the baseline when there is
    /// none (or when the run resets baselines).
    ///
    /// Unlike [`check_window`](Self::check_window), which compares the HTML
    /// structure, this compares pixels, by structural similarity with the
    /// default threshold; see [`crate::visual`]. The baseline is
    /// `visual_baseline/<test>/<name>.png`, and a mismatch leaves
    /// `<name>.actual.png` and `<name>.diff.png` beside it. `<test>` names the
    /// running test by its whole path, from the thread `cargo test` runs it
    /// on: the test binary (the crate or the file in `tests/`), the module
    /// path and the function, joined with `.`, such as
    /// `cart.checkout.renders`, so tests of the same name in other modules or
    /// files keep separate baselines. (`check_window` names its folder after
    /// the function alone, as Python does.)
    /// [`RunSettingsBuilder::reset_visual_baseline`](crate::RunSettingsBuilder::reset_visual_baseline) saves new baselines instead
    /// of comparing. For another folder or threshold, use a
    /// [`VisualBaseline`](crate::visual::VisualBaseline) with
    /// [`check_page`](crate::visual::VisualBaseline::check_page).
    ///
    /// # Errors
    ///
    /// [`ErrorKind::AssertionFailed`] when the page looks different
    /// from the baseline or the screenshot has another size,
    /// [`ErrorKind::InvalidConfig`] when `name` is not 1 to 80 ASCII
    /// letters, digits, `-` or `_`, and the screenshot's or the file system's
    /// error otherwise.
    #[cfg(feature = "visual")]
    pub async fn assert_visual_match(&mut self, name: &str) -> Result<(), SeleniumBaseError> {
        use crate::api::run_settings::visual_match_folder;
        use crate::visual::VisualBaseline;

        let baselines = VisualBaseline::builder()
            .dir(visual_match_folder())
            .update_baselines(self.run_settings.reset_visual_baseline())
            .build()?;
        // As check_window does, let the page settle before it is captured.
        if let Err(error) = self.wait_for_ready_state_complete().await {
            tracing::debug!(%error, "check_window ready_state wait returned error before visual check");
        }
        baselines.check_page(name, &*self).await.map(|_| ())
    }

    // --- MasterQA Integration ---

    /// Asks `statement` in the terminal and fails the test unless the answer is yes. For a box in
    /// the browser, see `MasterQA`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the prompt is rejected.
    pub async fn verify(&mut self, statement: &str) -> Result<(), SeleniumBaseError> {
        if !MasterQaSession::new("Standalone verification").verify(statement) {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Manual QA verification failed for: {statement}"
            )));
        }
        Ok(())
    }

    // --- Deferred Asserts ---

    /// Checks now that `css` is visible, and records a failure, with the
    /// page's URL, for [`process_deferred_asserts`](Self::process_deferred_asserts)
    /// to report. Waits a couple of seconds for the element, as Python does.
    /// Returns `Ok(true)` if the check held or `Ok(false)` if a failure was recorded.
    /// Corresponds to Python's `deferred_assert_element`.
    ///
    /// # Errors
    ///
    /// Currently records assertion failures and returns `Ok(false)`; returns
    /// `Result` for async API consistency.
    pub async fn deferred_assert_element(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        let mut deferred = std::mem::take(&mut self.deferred);
        let passed = deferred.check_element(self, css).await;
        self.deferred = deferred;
        Ok(passed)
    }

    /// Checks now that `css` contains `text`, and records a failure, with the
    /// page's URL, for [`process_deferred_asserts`](Self::process_deferred_asserts)
    /// to report. Returns `Ok(true)` if the check held or `Ok(false)` if a
    /// failure was recorded. Corresponds to Python's `deferred_assert_text`.
    ///
    /// # Errors
    ///
    /// Currently records assertion failures and returns `Ok(false)`; returns
    /// `Result` for async API consistency.
    pub async fn deferred_assert_text(
        &mut self,
        text: &str,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        let mut deferred = std::mem::take(&mut self.deferred);
        let passed = deferred.check_text(self, text, css).await;
        self.deferred = deferred;
        Ok(passed)
    }

    /// Fails with every deferred assertion that failed since the last call, then starts a
    /// new list (Python's `process_deferred_asserts`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if one or more deferred assertions
    /// failed.
    pub async fn process_deferred_asserts(&mut self) -> Result<(), SeleniumBaseError> {
        let mut deferred = std::mem::take(&mut self.deferred);
        let result = deferred.process(self).await;
        self.deferred = deferred;
        result
    }

    // --- Additional Python parity methods ---

    /// Clears the field `css` and types `text` into it. The same as
    /// [`type_text`](Self::type_text), as in Python, where `update_text` and
    /// `type` are one method: it waits for the element to be displayed, and a
    /// trailing newline presses Enter.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`type_text`](Self::type_text).
    pub async fn update_text(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.type_text(css, text).await
    }

    /// Replaces the text in `selector` with `text`, waiting at most `timeout`
    /// for the element to become visible instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`type_text_with_timeout`](Self::type_text_with_timeout).
    pub async fn update_text_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.type_text_inner(&selector.into(), text, Some(timeout))
            .await
    }

    /// Focus the element matching `css`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn focus(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        self.focus_inner(&selector.into()).await
    }

    async fn focus_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let script = format!("document.querySelector({}).focus();", quote(css.as_str()));
        self.execute_script(&script).await?;
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Minimize the browser window.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when minimizing the window.
    pub async fn minimize_window(&self) -> Result<(), SeleniumBaseError> {
        self.session.minimize_window().await?;
        self.demo_pause(PauseKind::Short).await;
        Ok(())
    }

    /// Set the window rectangle directly.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when updating the window rectangle.
    pub async fn set_window_rect(
        &self,
        x: i64,
        y: i64,
        width: u32,
        height: u32,
    ) -> Result<(), SeleniumBaseError> {
        self.session.set_window_rect(x, y, width, height).await?;
        self.demo_pause(PauseKind::Short).await;
        Ok(())
    }

    /// Reset window size to the default 1280x720.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`set_window_size`](Self::set_window_size).
    pub async fn reset_window_size(&self) -> Result<(), SeleniumBaseError> {
        self.set_window_size(1280, 720).await
    }

    /// Scroll vertically by `delta_y` pixels.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn scroll_by_y(&self, delta_y: i64) -> Result<(), SeleniumBaseError> {
        self.execute_script(&format!("window.scrollBy(0, {delta_y});"))
            .await?;
        Ok(())
    }

    /// The work of `scroll_up` and `scroll_down`: scrolls by `amount` percent
    /// of the window's height.
    pub(crate) async fn run_scroll(&self, up: bool, amount: f64) -> Result<(), SeleniumBaseError> {
        if !amount.is_finite() {
            return Err(SeleniumBaseError::invalid_config(format!(
                "the scroll amount must be a number, got {amount}"
            )));
        }
        let size = self.window_size().await?;
        let pixels = scroll_distance(f64::from(size.height), amount, up);
        self.execute_script(&format!("window.scrollBy(0, {pixels});"))
            .await?;
        Ok(())
    }

    /// Click the element matching the given XPath.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `xpath` is invalid,
    /// [`ErrorKind::ElementNotFound`] if no element matches, or the driver error
    /// when clicking.
    pub async fn click_xpath(&mut self, xpath: &str) -> Result<(), SeleniumBaseError> {
        self.record("click_xpath", Some(xpath), None);
        let selector = Selector::xpath(xpath);
        self.session.click(selector).await
    }

    /// JavaScript-click the element only if it is present in the DOM.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`is_element_present`](Self::is_element_present) or
    /// [`js_click`](Self::js_click).
    pub async fn js_click_if_present(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        if self.is_element_present(css).await? {
            self.js_click(css).await?;
        }
        Ok(())
    }

    /// JavaScript-click all elements matching `css`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn js_click_all(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.record_selector("js_click_all", css, None);
        let script = format!(
            "document.querySelectorAll({}).forEach(e => e.click());",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Click the element using jQuery if available, otherwise fall back to JS click.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::TestLifecycle`] if skipped via Escape, or the errors
    /// of [`execute_script`](Self::execute_script).
    pub async fn jquery_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.record_selector("jquery_click", css, None);
        self.demo_highlight(css).await?;
        let literal = quote(css.as_str());
        let script = format!(
            "(function(){{
                if (window.jQuery && jQuery({literal}).length) {{ jQuery({literal})[0].click(); }}
                else {{ document.querySelector({literal}).click(); }}
            }})();"
        );
        self.execute_script(&script).await?;
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Hide the element matching `css` by setting `display:none`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn hide_element(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.hide_element_inner(&selector.into()).await
    }

    async fn hide_element_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let script = format!(
            "document.querySelector({}).style.display='none';",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Show the element matching `css` by setting `display:block`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn show_element(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.show_element_inner(&selector.into()).await
    }

    async fn show_element_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let script = format!(
            "document.querySelector({}).style.display='block';",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Remove the element matching `css` from the DOM.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn remove_element(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.remove_element_inner(&selector.into()).await
    }

    async fn remove_element_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let script = format!(
            "var e=document.querySelector({}); if(e) e.parentNode.removeChild(e);",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Block common ad elements on the current page.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn block_ads(&mut self) -> Result<(), SeleniumBaseError> {
        let selectors = [
            "[id*='google_ads']",
            "[id*='ad-']",
            "[class*='ad-']",
            "[class*='ads ']",
            "iframe[src*='ads']",
            "iframe[src*='doubleclick']",
        ];
        let joined = selectors.join(",");
        let script = format!(
            "document.querySelectorAll({}).forEach(e => e.remove());",
            quote(&joined)
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Assert that the current URL equals `expected`, waiting up to the default timeout.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when the URL is still not `expected` after
    /// the default timeout.
    pub async fn assert_url(&self, expected: &str) -> Result<(), SeleniumBaseError> {
        let timeout = self.default_wait();
        let started = tokio::time::Instant::now();
        let mut last_url = String::new();
        loop {
            match self.current_url().await {
                Ok(url) => {
                    if crate::base::urls::is_same_page_url(&url, expected) {
                        let message = demo::braced_message("ASSERT URL", expected);
                        self.demo_assert_success(&message, Some(&Selector::css("html")))
                            .await;
                        return Ok(());
                    }
                    last_url = url;
                }
                Err(error) => {
                    tracing::debug!(%error, "retrying assert_url after current_url error");
                }
            }
            if started.elapsed() >= timeout {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Err(SeleniumBaseError::assertion_failed(format!(
            "expected URL '{expected}', got '{last_url}'"
        )))
    }

    /// Return the unique absolute links on the current page.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn unique_links(&self) -> Result<Vec<String>, SeleniumBaseError> {
        let script = r#"
            return Array.from(document.querySelectorAll('a[href]'))
                .map(a => a.href)
                .filter((v, i, a) => a.indexOf(v) === i);
        "#;
        match self.execute_script(script).await? {
            Value::Array(arr) => Ok(arr
                .into_iter()
                .filter_map(|v| v.as_str().map(|s| s.to_owned()))
                .collect()),
            _ => Ok(Vec::new()),
        }
    }

    /// Fail if any link on the page returns HTTP 404.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when a link answers a `HEAD` request with
    /// 404, [`ErrorKind::Unsupported`] when the HTTP client cannot be built, and the
    /// errors of [`unique_links`](Self::unique_links).
    pub async fn assert_no_404_errors(&self) -> Result<(), SeleniumBaseError> {
        use futures_util::stream::{self, StreamExt};

        let links = self.unique_links().await?;
        let client = shared_404_check_client()?;
        let broken: Vec<String> = stream::iter(
            links
                .into_iter()
                .filter(|link| link.starts_with("http://") || link.starts_with("https://")),
        )
        .map(|link| async move {
            match client.head(&link).send().await {
                Ok(resp) if resp.status().as_u16() == 404 => Some(link),
                _ => None,
            }
        })
        .buffered(LINK_CHECK_CONCURRENCY)
        .filter_map(std::future::ready)
        .collect()
        .await;
        if broken.is_empty() {
            let message = demo::label_message("ASSERT NO 404 ERRORS");
            self.demo_assert_success(&message, Some(&Selector::css("html")))
                .await;
            Ok(())
        } else {
            Err(SeleniumBaseError::assertion_failed(format!(
                "found {} broken link(s) with 404: {:?}",
                broken.len(),
                broken
            )))
        }
    }

    /// Alias for `assert_no_404_errors`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`assert_no_404_errors`](Self::assert_no_404_errors).
    pub async fn assert_no_broken_links(&self) -> Result<(), SeleniumBaseError> {
        self.assert_no_404_errors().await
    }

    /// The work of `select_options`.
    pub(crate) async fn run_get_select_options(
        &mut self,
        css: &Selector,
        attribute: &str,
        timeout: Option<Duration>,
    ) -> Result<Vec<String>, SeleniumBaseError> {
        if !matches!(attribute, "text" | "index" | "value") {
            return Err(SeleniumBaseError::invalid_config(format!(
                "The attribute must be \"text\", \"index\" or \"value\", not \"{attribute}\""
            )));
        }
        let selector = shadow_find::checked(css)?;
        let wait = self.wait_duration(timeout);
        let element = self.session.wait_for_element(selector, wait).await?;
        let tag = element.tag().await?;
        if !tag.eq_ignore_ascii_case("select") {
            return Err(SeleniumBaseError::invalid_config(format!(
                "Element tag_name for get_select_options must be \"select\", not \"{tag}\""
            )));
        }

        let mut options = Vec::new();
        for option in element.find_all("option").await? {
            options.push(if attribute == "text" {
                option.text().await?
            } else {
                self.session
                    .attribute_or_property(&option, attribute)
                    .await?
                    .unwrap_or_default()
            });
        }
        Ok(options)
    }

    /// Sets the `value` property of the element at `selector` with a script, as
    /// Python's `set_value` does: no key events fire, so it is fast and does not
    /// trigger a page that listens for keys.
    ///
    /// A value that ends with a newline presses Enter in the element, and the
    /// newline is not part of the value. On a range input (a slider) a
    /// `mousemove` event is fired after the value is set, because the page's
    /// listeners often run on the mouse; that is what moves a progress bar.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the element does not appear
    /// in time.
    pub async fn set_value(
        &mut self,
        selector: impl Into<Selector>,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.set_value_inner(&selector.into(), value).await
    }

    async fn set_value_inner(
        &mut self,
        css: &Selector,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        let element = self.await_element(css, Ready::Present).await?;
        self.demo_highlight(css).await?;
        let (value, enter) = match value.strip_suffix('\n') {
            Some(value) => (value, true),
            None => (value, false),
        };
        let kind = element
            .run_script(SET_VALUE_SCRIPT, &[Value::String(value.to_owned())])
            .await?;
        if enter {
            element.press_return().await?;
        } else if kind.as_str() == Some("range") {
            // Some sliders need a mouse event to run their listeners.
            if let Err(error) = element
                .run_script("arguments[0].dispatchEvent(new Event('mousemove'));", &[])
                .await
            {
                tracing::debug!(%error, "failed to dispatch range mousemove event");
            }
        }
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Sets the text of the element at `selector` with a script: the `value` of an
    /// `<input>` or `<textarea>` (firing `input` and `change`, as a user's
    /// typing would), the `textContent` of any other element. Waits for the
    /// element to exist first. Corresponds to Python's `set_text`; unlike
    /// Python it presses no Enter for a trailing newline.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the element does not
    /// appear.
    pub async fn set_text(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.set_text_inner(&selector.into(), text).await
    }

    async fn set_text_inner(
        &mut self,
        css: &Selector,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.await_ready(css, Ready::Present).await?;
        let found = self
            .execute_script(&page_scripts::set_text_script(css.as_str(), text))
            .await?;
        if found.as_bool() != Some(true) {
            return Err(SeleniumBaseError::element_not_found(css.to_string()));
        }
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Get the `src` URL of an image element.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when the element has no `src` attribute,
    /// and the errors of [`attribute`](Self::attribute).
    pub async fn image_url(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<String, SeleniumBaseError> {
        self.image_url_inner(&selector.into()).await
    }

    async fn image_url_inner(&mut self, css: &Selector) -> Result<String, SeleniumBaseError> {
        self.attribute(css, "src").await?.ok_or_else(|| {
            SeleniumBaseError::assertion_failed(format!("element '{css}' has no src attribute"))
        })
    }

    /// Extracts the domain (scheme, host and a port that is not the scheme's
    /// default) from `url`, as Python's `get_domain_url(url)` does: `http://localhost:8080` for
    /// `http://localhost:8080/a/b?c=d`. A string that is not an http(s) URL comes back as is.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] when `url` starts with `http://` or
    /// `https://` but cannot be parsed as a URL.
    pub fn domain_url(&self, url: &str) -> Result<String, SeleniumBaseError> {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Ok(url.to_owned());
        }
        let parsed = reqwest::Url::parse(url).map_err(|e| {
            SeleniumBaseError::invalid_config(format!("'{url}' is not a valid URL: {e:#}"))
                .with_source(e)
        })?;
        let host = parsed.host_str().unwrap_or("");
        Ok(match parsed.port() {
            Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
            None => format!("{}://{host}", parsed.scheme()),
        })
    }

    /// Returns an [`ApiClient`](crate::sb_cdp::ApiClient) pre-populated with
    /// the active browser session's cookies (and current URL as `base_url` when
    /// it is HTTP/HTTPS).
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reading cookies from the session fails.
    pub async fn api(&self) -> Result<crate::sb_cdp::ApiClient, SeleniumBaseError> {
        let cookies = self.cookies().await?;
        let mut client = crate::sb_cdp::ApiClient::from_cookies(cookies);
        if let Ok(url) = self.current_url().await
            && (url.starts_with("http://") || url.starts_with("https://"))
        {
            client = client.base_url(url);
        }
        Ok(client)
    }

    /// Captures Core Web Vitals (`LCP`, `CLS`, `INP`, `FCP`, `TTFB`) from the
    /// active page's `PerformanceObserver` / `PerformanceNavigationTiming` entries.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if script execution fails or the returned
    /// payload cannot be parsed.
    pub async fn web_vitals(&self) -> Result<crate::sb_cdp::WebVitals, SeleniumBaseError> {
        let raw = self
            .execute_async_script(&format!(
                "const done = arguments[arguments.length - 1];\n\
                 Promise.resolve({}).then(done, () => done(null));",
                crate::sb_cdp::web_vitals::WEB_VITALS_PROBE_JS
            ))
            .await?;
        crate::sb_cdp::web_vitals::parse_web_vitals(raw)
    }

    /// Captures Web Vitals from the active page and asserts they satisfy `budget`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if script execution fails or any metric
    /// exceeds its configured threshold in `budget`.
    pub async fn assert_web_vitals(
        &self,
        budget: &crate::sb_cdp::WebVitalsBudget,
    ) -> Result<crate::sb_cdp::WebVitalsReport, SeleniumBaseError> {
        let vitals = self.web_vitals().await?;
        budget.check(&vitals)
    }

    /// Fetches the HTTP response headers for the current page URL using the
    /// active browser cookies.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reading the current URL, reading cookies,
    /// or fetching the response headers fails.
    pub async fn security_headers(
        &self,
    ) -> Result<std::collections::BTreeMap<String, String>, SeleniumBaseError> {
        let url = self.current_url().await?;
        let resp = self.api().await?.get(&url).await?;
        Ok(resp.into_headers())
    }

    /// Asserts that the current page's HTTP response headers satisfy `policy`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if fetching headers fails or any required
    /// security header is missing or invalid.
    pub async fn assert_security_headers(
        &self,
        policy: &crate::sb_cdp::SecurityHeaderPolicy,
    ) -> Result<crate::sb_cdp::SecurityHeaderReport, SeleniumBaseError> {
        let url = self.current_url().await?;
        let headers = self.api().await?.get(&url).await?.into_headers();
        policy.check(&url, &headers)
    }

    /// Asserts that all cookies in the active browser session satisfy `policy`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reading cookies fails or any cookie
    /// violates `policy`.
    pub async fn assert_cookie_security(
        &self,
        policy: &crate::sb_cdp::CookieSecurityPolicy,
    ) -> Result<crate::sb_cdp::CookieSecurityReport, SeleniumBaseError> {
        let cookies = self.cookies().await?;
        policy.check(&cookies)
    }
}
