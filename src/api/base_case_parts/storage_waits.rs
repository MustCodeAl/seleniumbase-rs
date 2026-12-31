// Included in `base_case.rs` (storage, screenshots/logs, attributes, and alerts).

impl BaseCase {
    /// Saves the current page source to `path`.
    async fn save_page_source_to_path<P: AsRef<Path>>(
        &self,
        path: P,
    ) -> Result<(), SeleniumBaseError> {
        let html = self.page_source().await?;
        tokio::fs::write(path.as_ref(), html).await.map_err(|e| {
            SeleniumBaseError::invalid_config(format!(
                "failed to write page source '{}': {e:#}",
                path.as_ref().display()
            ))
            .with_source(e)
        })?;
        Ok(())
    }

    /// Saves a screenshot in the log folder of the running test and returns its path.
    ///
    /// Corresponds to Python's `save_screenshot_to_logs`. The folder is
    /// `latest_logs/<test id>` while a test run records the test (the `sb`
    /// fixture, the Gherkin harness and the `Plugins` runner do), found by
    /// [`test_id`](Self::test_id) when another thread records it, and
    /// `latest_logs` without a recorder. The file is `screenshot.png`, or the
    /// first of `screenshot_1.png`, `screenshot_2.png` and so on that is free.
    ///
    /// # Errors
    ///
    /// Returns an error if the folder cannot be made or the screenshot cannot
    /// be taken or written.
    pub async fn save_screenshot_to_logs(&self) -> Result<PathBuf, SeleniumBaseError> {
        let dir = self.test_logs_dir_async().await?;
        let path = artifact_path(&dir, "screenshot", "png");
        self.save_screenshot_to_path(&path).await?;
        Ok(path)
    }

    /// Saves the page source in the log folder of the running test and returns its path.
    ///
    /// The folder is the one [`save_screenshot_to_logs`](Self::save_screenshot_to_logs)
    /// writes to. The file is `page_source.html`, or the first of
    /// `page_source_1.html`, `page_source_2.html` and so on that is free.
    ///
    /// # Errors
    ///
    /// Returns an error if the folder cannot be made or the source cannot be
    /// read or written.
    pub async fn save_page_source_to_logs(&self) -> Result<PathBuf, SeleniumBaseError> {
        let dir = self.test_logs_dir_async().await?;
        let path = artifact_path(&dir, "page_source", "html");
        self.save_page_source_to_path(&path).await?;
        Ok(path)
    }

    /// The folder of the files this case saves "to the logs": that of the test
    /// it runs, as Python's `log_path/<test id>` is.
    ///
    /// It is `latest_logs/<test id>` while a test run records the test, found
    /// on the calling thread or, for a test recorded on another thread (a
    /// Gherkin scenario), by [`test_id`](Self::test_id); without a recorder it
    /// is `latest_logs` itself. See
    /// [`ensure_test_logs_dir_for`](crate::artifacts::ensure_test_logs_dir_for).
    pub(crate) fn test_logs_dir(&self) -> Result<PathBuf, SeleniumBaseError> {
        crate::artifacts::ensure_test_logs_dir_for(&self.test_id())
    }

    /// Async equivalent of [`test_logs_dir`](Self::test_logs_dir) for async callers.
    pub(crate) async fn test_logs_dir_async(&self) -> Result<PathBuf, SeleniumBaseError> {
        crate::artifacts::ensure_test_logs_dir_for_async(&self.test_id()).await
    }

    /// Executes the `recorded_actions` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] if the internal recorder mutex is
    /// poisoned.
    pub fn recorded_actions(&self) -> Result<Vec<RecordedAction>, SeleniumBaseError> {
        let recorder = self
            .recorder
            .lock()
            .map_err(|_| SeleniumBaseError::unsupported("recorder mutex poisoned".to_owned()))?;
        Ok(recorder.actions.clone())
    }

    /// Starts a new recording window.
    ///
    /// Actions performed after this call are captured by
    /// [`stop_recording`](Self::stop_recording). Calling it again resets the
    /// window to the current point in the action log.
    ///
    /// ```no_run
    /// # use seleniumbase_rs::{BaseCase, BrowserConfig};
    /// # async fn demo() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut sb = BaseCase::new(BrowserConfig::default()).await?;
    /// sb.start_recording();
    /// sb.open("https://seleniumbase.io/demo_page").await?;
    /// let actions = sb.stop_recording()?;
    /// assert_eq!(actions.len(), 1);
    /// # Ok(())
    /// # }
    /// ```
    pub fn start_recording(&mut self) {
        let start = self
            .recorder
            .lock()
            .map(|recorder| recorder.actions.len())
            .unwrap_or(0);
        self.recording_start = Some(start);
    }

    /// Returns `true` when [`start_recording`](Self::start_recording) is active.
    pub fn is_recording(&self) -> bool {
        self.recording_start.is_some()
    }

    /// Returns the actions captured since [`start_recording`](Self::start_recording).
    ///
    /// When recording was never started, every recorded action is returned.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] if the internal recorder mutex is
    /// poisoned.
    pub fn stop_recording(&self) -> Result<Vec<RecordedAction>, SeleniumBaseError> {
        let actions = self.recorded_actions()?;
        let start = self.recording_start.unwrap_or(0).min(actions.len());
        Ok(actions[start..].to_vec())
    }

    /// Returns the current recording window as a [`RecorderSession`], ready to
    /// be serialized to JSON/YAML or replayed.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] if the internal recorder mutex is
    /// poisoned.
    pub fn recorder_session(&self) -> Result<RecorderSession, SeleniumBaseError> {
        Ok(RecorderSession::from_actions(self.stop_recording()?))
    }

    /// Executes the `export_recording_as_rust` action: the recording as a
    /// standalone Rust program that calls `BaseCase`. When
    /// [`rec_sb_cdp`](Self::rec_sb_cdp) is on (`--rec-sb-cdp`) the program
    /// calls the pure CDP engine instead, as
    /// [`export_recording_as_cdp_rust`](Self::export_recording_as_cdp_rust)
    /// writes it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] if the internal recorder mutex is
    /// poisoned (or the errors of
    /// [`export_recording_as_cdp_rust`](Self::export_recording_as_cdp_rust) when
    /// CDP export mode is enabled).
    pub fn export_recording_as_rust(&self) -> Result<String, SeleniumBaseError> {
        if self.rec_sb_cdp() {
            return self.export_recording_as_cdp_rust();
        }
        let recorder = self
            .recorder
            .lock()
            .map_err(|_| SeleniumBaseError::unsupported("recorder mutex poisoned".to_owned()))?;
        Ok(recorder.to_rust_script())
    }

    /// Saves the recording as `recording.json` and `recording.rs` (or the first
    /// free `recording_1.json` and so on) in the log folder of the running test,
    /// and returns both paths.
    ///
    /// The folder is the one [`save_screenshot_to_logs`](Self::save_screenshot_to_logs)
    /// writes to; the `.rs` file is [`export_recording_as_rust`](Self::export_recording_as_rust).
    ///
    /// # Errors
    ///
    /// Returns an error if the folder cannot be made or a file cannot be written.
    pub fn save_recording_to_logs(&self) -> Result<SavedRecordingLogs, SeleniumBaseError> {
        let dir = self.test_logs_dir()?;
        let json_path = artifact_path(&dir, "recording", "json");
        let rust_path = artifact_path(&dir, "recording", "rs");

        let actions = self.recorded_actions()?;
        let json_data = serde_json::to_string_pretty(&actions).map_err(|e| {
            SeleniumBaseError::invalid_config(format!("failed to serialize recording json: {e:#}"))
                .with_source(e)
        })?;
        std::fs::write(&json_path, json_data).map_err(|e| {
            SeleniumBaseError::invalid_config(format!("failed to write recording json: {e:#}"))
                .with_source(e)
        })?;

        let rust_script = self.export_recording_as_rust()?;
        std::fs::write(&rust_path, rust_script).map_err(|e| {
            SeleniumBaseError::invalid_config(format!("failed to write recording rust file: {e:#}"))
                .with_source(e)
        })?;

        Ok(SavedRecordingLogs {
            json_path,
            rust_path,
        })
    }

    /// Pauses execution for `duration`.
    ///
    /// With [`RunSettingsBuilder::record_sleep`](crate::RunSettingsBuilder::record_sleep) on, the pause goes into the
    /// recording as a `sleep` action.
    pub async fn sleep(&self, duration: Duration) {
        if self.run_settings.record_sleep() {
            self.record("sleep", None, Some(&duration.as_secs_f64().to_string()));
        }
        tokio::time::sleep(duration).await;
    }

    /// Executes the `execute_async_script` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver/CDP error when evaluating `script`.
    pub async fn execute_async_script(&self, script: &str) -> Result<Value, SeleniumBaseError> {
        self.session.execute_async_script(script).await
    }

    /// Maximizes the browser window.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when maximizing the window.
    pub async fn maximize_window(&self) -> Result<(), SeleniumBaseError> {
        self.record("maximize_window", None, None);
        self.session.maximize_window().await?;
        self.demo_pause(PauseKind::Short).await;
        Ok(())
    }

    /// Resizes the browser window to `width` x `height`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when resizing the window.
    pub async fn set_window_size(&self, width: u32, height: u32) -> Result<(), SeleniumBaseError> {
        self.record(
            "set_window_size",
            Some(&format!("{},{}", width, height)),
            None,
        );
        self.session.set_window_size(width, height).await?;
        self.demo_pause(PauseKind::Short).await;
        Ok(())
    }

    /// Returns the browser window size in pixels.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when querying the window size.
    pub async fn window_size(&self) -> Result<crate::base::options::WindowSize, SeleniumBaseError> {
        self.session.window_size().await
    }

    /// Double-clicks the element selected by `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element is not clickable in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed or Escape
    /// skipped the run, or the driver error when double-clicking.
    pub async fn double_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.double_click_inner(&selector.into(), None).await
    }

    /// Double-clicks `selector`, waiting at most `timeout` for it to become
    /// clickable instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`double_click`](Self::double_click).
    pub async fn double_click_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.double_click_inner(&selector.into(), Some(timeout))
            .await
    }

    async fn double_click_inner(
        &mut self,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let element = self
            .await_element_within(css, Ready::Clickable, self.wait_duration(timeout))
            .await?;
        self.record_selector("double_click", css, None);
        self.demo_highlight(css).await?;
        let before = self.demo_page_before().await;
        match element.double_click().await {
            Ok(()) => {}
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                self.session.find(selector).await?.double_click().await?;
            }
            Err(error) => return Err(error),
        }
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Right-clicks the element selected by `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element is not clickable in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed or Escape
    /// skipped the run, or the driver error when right-clicking.
    pub async fn context_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.context_click_inner(&selector.into(), None).await
    }

    /// Right-clicks `selector`, waiting at most `timeout` for it to become
    /// clickable instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`context_click`](Self::context_click).
    pub async fn context_click_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.context_click_inner(&selector.into(), Some(timeout))
            .await
    }

    async fn context_click_inner(
        &mut self,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let element = self
            .await_element_within(css, Ready::Clickable, self.wait_duration(timeout))
            .await?;
        self.record_selector("context_click", css, None);
        self.demo_highlight(css).await?;
        let before = self.demo_page_before().await;
        match element.right_click().await {
            Ok(()) => {}
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                self.session.find(selector).await?.right_click().await?;
            }
            Err(error) => return Err(error),
        }
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Executes the `is_enabled` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::ElementNotFound`] if no element matches, or the driver error
    /// when querying the enabled state.
    pub async fn is_enabled(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_enabled_inner(&selector.into()).await
    }

    async fn is_enabled_inner(&self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.session.is_enabled(selector).await
    }

    /// Whether the option, checkbox or radio button `css` selects is selected,
    /// as Python's `is_selected` says. It takes `&self`, so it can sit inside
    /// another call on the case, as in Python's `self.assert_true(self.is_selected(..))`.
    ///
    /// # Errors
    ///
    /// Returns an error if the element is missing.
    pub async fn is_selected(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_selected_inner(&selector.into()).await
    }

    async fn is_selected_inner(&self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.session.is_selected(selector).await
    }

    /// Executes the `is_displayed` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::ElementNotFound`] if no element matches, or the driver error
    /// when querying visibility.
    pub async fn is_displayed(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_displayed_inner(&selector.into()).await
    }

    async fn is_displayed_inner(&self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.session.is_displayed(selector).await
    }

    /// Executes the `accept_alert` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error if no alert is present or accepting it fails.
    pub async fn accept_alert(&self) -> Result<(), SeleniumBaseError> {
        self.record("accept_alert", None, None);
        self.session.switch_to_alert_accept().await
    }

    /// Executes the `dismiss_alert` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error if no alert is present or dismissing it fails.
    pub async fn dismiss_alert(&self) -> Result<(), SeleniumBaseError> {
        self.record("dismiss_alert", None, None);
        self.session.switch_to_alert_dismiss().await
    }

    /// Executes the `alert_text` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error if no alert is present or reading its text fails.
    pub async fn alert_text(&self) -> Result<String, SeleniumBaseError> {
        self.session.alert_text().await
    }

    /// Executes the `type_alert_text` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error if no prompt alert is present or sending keys fails.
    pub async fn type_alert_text(&self, text: &str) -> Result<(), SeleniumBaseError> {
        self.record("type_alert_text", Some(text), None);
        self.session.type_alert_text(text).await
    }

    /// Executes the `set_local_storage_item` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn set_local_storage_item(
        &self,
        key: &str,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        let script = format!(
            "window.localStorage.setItem({}, {});",
            quote(key),
            quote(value)
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Executes the `local_storage_item` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn local_storage_item(&self, key: &str) -> Result<Value, SeleniumBaseError> {
        let script = format!("return window.localStorage.getItem({});", quote(key));
        self.execute_script(&script).await
    }

    /// Executes the `remove_local_storage_item` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn remove_local_storage_item(&self, key: &str) -> Result<(), SeleniumBaseError> {
        let script = format!("window.localStorage.removeItem({});", quote(key));
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Executes the `clear_local_storage` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn clear_local_storage(&self) -> Result<(), SeleniumBaseError> {
        self.execute_script("window.localStorage.clear();").await?;
        Ok(())
    }

    /// Executes the `scroll_to_bottom` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn scroll_to_bottom(&self) -> Result<(), SeleniumBaseError> {
        self.record("scroll_to_bottom", None, None);
        self.execute_script("window.scrollTo(0, document.body.scrollHeight);")
            .await?;
        Ok(())
    }

    /// Executes the `scroll_to_top` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn scroll_to_top(&self) -> Result<(), SeleniumBaseError> {
        self.record("scroll_to_top", None, None);
        self.execute_script("window.scrollTo(0, 0);").await?;
        Ok(())
    }

    /// Executes the `scroll_to` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn scroll_to(&self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        self.scroll_to_inner(&selector.into()).await
    }

    async fn scroll_to_inner(&self, css: &Selector) -> Result<(), SeleniumBaseError> {
        self.record_selector("scroll_to", css, None);
        let script = format!(
            "document.querySelector({}).scrollIntoView();",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Asserts that the element at `selector` is displayed. The same as
    /// [`assert_element`](Self::assert_element), as in Python.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`assert_element`](Self::assert_element).
    pub async fn assert_element_visible(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.assert_element(css).await
    }

    /// Asserts that the element `selector` is not visible, waiting up to the default
    /// timeout for it to become hidden.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the element remains visible
    /// after the default timeout, [`ErrorKind::InvalidSelector`] if `selector`
    /// is invalid, or [`ErrorKind::TestLifecycle`] if the test time limit has
    /// elapsed.
    pub async fn assert_element_not_visible(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_element_not_visible_inner(&selector.into())
            .await
    }

    async fn assert_element_not_visible_inner(
        &self,
        css: &Selector,
    ) -> Result<(), SeleniumBaseError> {
        let timeout = self.default_wait();
        match self.wait_for_element_not_visible(css, timeout).await {
            Err(error) if error.is_wait_timeout() => {
                let shown = format_timeout_short(timeout);
                Err(SeleniumBaseError::assertion_failed(format!(
                    "expected element '{css}' to not be visible after {shown}"
                )))
            }
            other => other,
        }
    }

    /// Clicks `css` if it is displayed now, and does nothing if it is not, as
    /// Python's `click_if_visible(selector)` does with its default
    /// `timeout=0`. To give an element time to show up, see
    /// [`click_if_visible_with_timeout`](Self::click_if_visible_with_timeout).
    ///
    /// # Errors
    ///
    /// Returns the errors of
    /// [`click_if_visible_with_timeout`](Self::click_if_visible_with_timeout).
    pub async fn click_if_visible(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.click_if_visible_with_timeout(css, Duration::ZERO)
            .await
    }

    /// Clicks `css` if it is displayed, waiting up to `timeout` for it to show
    /// up; if it does not, nothing is clicked and the call succeeds. This is
    /// Python's `click_if_visible(selector, timeout=...)`: once the element has
    /// appeared it waits 0.2 s and looks again before it clicks.
    ///
    /// # Errors
    ///
    /// Returns the error of the click itself. An element that cannot be looked
    /// up (a selector the browser rejects) is one that is not displayed.
    pub async fn click_if_visible_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.click_if_visible_with_timeout_inner(&selector.into(), timeout)
            .await
    }

    async fn click_if_visible_with_timeout_inner(
        &mut self,
        css: &Selector,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        if self.displayed_or_log(css, "click_if_visible").await {
            return self.click(css).await;
        }
        const VISIBILITY_POLL_INTERVAL: Duration = Duration::from_millis(50);
        const VISIBILITY_SETTLE_DELAY: Duration = Duration::from_millis(200);
        let deadline = tokio::time::Instant::now() + timeout;
        while tokio::time::Instant::now() < deadline {
            tokio::time::sleep(VISIBILITY_POLL_INTERVAL).await;
            if self.displayed_or_log(css, "click_if_visible").await {
                tokio::time::sleep(VISIBILITY_SETTLE_DELAY).await;
                if self.displayed_or_log(css, "click_if_visible").await {
                    self.click(css).await?;
                }
                break;
            }
        }
        Ok(())
    }

    /// Waits up to `timeout` for `css` to become clickable.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element is not clickable within
    /// `timeout`, or the underlying driver error.
    pub async fn wait_for_element_clickable(
        &self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_element_clickable_inner(&selector.into(), timeout)
            .await
    }

    async fn wait_for_element_clickable_inner(
        &self,
        css: &Selector,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.record_selector("wait_for_element_clickable", css, None);
        let selector = shadow_find::checked(css)?;
        self.session
            .wait_for_element_clickable(selector, self.effective_timeout(timeout))
            .await?;
        Ok(())
    }

    /// The work of `add_cookie`.
    pub(crate) async fn run_add_cookie(
        &self,
        cookie: &Cookie,
        expiry: CookieExpiry,
    ) -> Result<(), SeleniumBaseError> {
        let mut cookie = cookie.clone();
        // Only a cookie with a domain needs to know which page it is added from.
        let origin = if cookie.domain.is_empty() {
            String::new()
        } else {
            let url = self.session.current_url().await?;
            origin_of_url(url.as_str())?
        };
        prepare_cookie(&mut cookie, &origin, expiry, unix_seconds());
        self.record("add_cookie", Some(&cookie.name), Some(&cookie.value));
        self.session.add_cookie(&cookie).await
    }

    /// The cookie of the current page called `name`, or `None` when the page has no such
    /// cookie, as Python's `get_cookie` answers.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::BaseCase;
    /// # async fn demo(sb: &BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// if let Some(session) = sb.cookie("session").await? {
    ///     println!("{}", session.value);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns the driver's error for any failure other than a missing cookie.
    pub async fn cookie(&self, name: &str) -> Result<Option<Cookie>, SeleniumBaseError> {
        self.session.cookie(name).await
    }

    /// Executes the `delete_cookie` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when deleting the cookie.
    pub async fn delete_cookie(&self, name: &str) -> Result<(), SeleniumBaseError> {
        self.record("delete_cookie", Some(name), None);
        self.session.delete_cookie(name).await
    }

    /// Clicks the element selected by `css` with JavaScript, which also reaches
    /// an element that is hidden or that another element covers, as Python's
    /// `js_click` does.
    ///
    /// `css` is any selector this crate reads: CSS, `:contains()`, XPath, link
    /// text. The element is waited for up to the default timeout
    /// ([`set_timeout`](Self::set_timeout)), but not for it to be displayed.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if no element matches in time.
    pub async fn js_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.js_click_inner(&selector.into(), None).await
    }

    /// Clicks `selector` with JavaScript, waiting at most `timeout` for the
    /// element to appear in the DOM instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`js_click`](Self::js_click).
    pub async fn js_click_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.js_click_inner(&selector.into(), Some(timeout)).await
    }

    async fn js_click_inner(
        &mut self,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        self.record_selector("js_click", css, None);
        let selector = shadow_find::checked(css)?;
        let element = self
            .await_element_within(css, Ready::Present, self.wait_duration(timeout))
            .await?;
        self.demo_highlight(css).await?;
        match self.session.js_click_element(&element).await {
            Ok(()) => {}
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                let fresh = self.session.find(selector).await?;
                self.session.js_click_element(&fresh).await?;
            }
            Err(error) => return Err(error),
        }
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Executes the `js_type` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script) (for
    /// instance if no element matches `selector`).
    pub async fn js_type(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.js_type_inner(&selector.into(), text).await
    }

    async fn js_type_inner(&mut self, css: &Selector, text: &str) -> Result<(), SeleniumBaseError> {
        self.record_selector("js_type", css, Some(text));
        let script = format!(
            "document.querySelector({}).value = {};",
            quote(css.as_str()),
            quote(text)
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Executes the `set_attribute` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script) (for
    /// instance if no element matches `selector`).
    pub async fn set_attribute(
        &mut self,
        selector: impl Into<Selector>,
        attribute: &str,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.set_attribute_inner(&selector.into(), attribute, value)
            .await
    }

    async fn set_attribute_inner(
        &mut self,
        css: &Selector,
        attribute: &str,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.record_selector(
            "set_attribute",
            css,
            Some(&format!("{}={}", attribute, value)),
        );
        let script = format!(
            "document.querySelector({}).setAttribute({}, {});",
            quote(css.as_str()),
            quote(attribute),
            quote(value)
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Executes the `remove_attribute` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script) (for
    /// instance if no element matches `selector`).
    pub async fn remove_attribute(
        &mut self,
        selector: impl Into<Selector>,
        attribute: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.remove_attribute_inner(&selector.into(), attribute)
            .await
    }

    async fn remove_attribute_inner(
        &mut self,
        css: &Selector,
        attribute: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.record_selector("remove_attribute", css, Some(attribute));
        let script = format!(
            "document.querySelector({}).removeAttribute({});",
            quote(css.as_str()),
            quote(attribute)
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Executes the `choose_file` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the file input is not found within 10
    /// seconds, [`ErrorKind::AssertionFailed`] if `file_path` cannot be
    /// canonicalized, or the driver error when sending the file path.
    pub async fn choose_file(
        &mut self,
        selector: impl Into<Selector>,
        file_path: impl AsRef<Path>,
    ) -> Result<(), SeleniumBaseError> {
        self.choose_file_inner(&selector.into(), file_path.as_ref())
            .await
    }

    async fn choose_file_inner(
        &mut self,
        css: &Selector,
        path: &Path,
    ) -> Result<(), SeleniumBaseError> {
        const FILE_INPUT_WAIT: Duration = Duration::from_secs(10);
        self.record_selector("choose_file", css, Some(&path.to_string_lossy()));
        let selector = shadow_find::checked(css)?;
        let element = self
            .session
            .wait_for_element(selector, FILE_INPUT_WAIT)
            .await?;

        let abs_path = tokio::fs::canonicalize(path).await.map_err(|e| {
            SeleniumBaseError::assertion_failed(format!("File not found: {e:#}")).with_source(e)
        })?;

        // WebDriver uploads files by sending the canonical absolute path to the `<input type="file">`.
        let before = self.demo_page_before().await;
        element
            .send_keys(abs_path.to_string_lossy().as_ref())
            .await?;
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Executes the `delete_all_cookies` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when deleting cookies.
    pub async fn delete_all_cookies(&mut self) -> Result<(), SeleniumBaseError> {
        self.record("delete_all_cookies", None, None);
        self.session.delete_all_cookies().await
    }

    /// Executes the `switch_to_new_window` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when opening or switching to a new window.
    pub async fn switch_to_new_window(&mut self) -> Result<(), SeleniumBaseError> {
        self.record("switch_to_new_window", None, None);
        self.session.switch_to_new_window().await
    }

    /// Returns the first element matching `css` as an [`Element`], waiting up to 10 seconds for it.
    ///
    /// The `Element` is the node the browser found at that moment: it does not wait and goes
    /// stale when the page replaces the node (see [`Element`]). A `host::shadow inner` selector
    /// finds the element inside the shadow root. For a `thirtyfour` call that `Element` has no
    /// method for, see [`Element::as_webdriver_element`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if no element appears within 10 seconds, or
    /// the underlying driver error.
    pub async fn find_element(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<Element, SeleniumBaseError> {
        self.find_element_inner(&selector.into(), None).await
    }

    /// Finds the first element matching `selector`, waiting at most `timeout`
    /// for it to appear instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`find_element`](Self::find_element).
    pub async fn find_element_with_timeout(
        &self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<Element, SeleniumBaseError> {
        self.find_element_inner(&selector.into(), Some(timeout))
            .await
    }

    async fn find_element_inner(
        &self,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<Element, SeleniumBaseError> {
        const FIND_ELEMENT_WAIT: Duration = Duration::from_secs(10);
        self.record_selector("find_element", css, None);
        let wait = timeout.map_or(FIND_ELEMENT_WAIT, |t| self.wait_duration(Some(t)));
        self.session.wait_for_element(css, wait).await
    }

    /// Returns all elements matching `css`, as [`Element`]s, possibly none.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid, or the
    /// underlying driver error.
    pub async fn find_elements(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<Vec<Element>, SeleniumBaseError> {
        self.find_elements_inner(&selector.into()).await
    }

    async fn find_elements_inner(
        &self,
        css: &Selector,
    ) -> Result<Vec<Element>, SeleniumBaseError> {
        self.record_selector("find_elements", css, None);
        self.session.find_elements(css).await
    }

    /// Executes the `slow_click` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element is not clickable within 10
    /// seconds, or the driver error when hovering or clicking.
    pub async fn slow_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.slow_click_inner(&selector.into()).await
    }

    async fn slow_click_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        const SLOW_CLICK_WAIT: Duration = Duration::from_secs(10);
        const SLOW_CLICK_HOVER_PAUSE: Duration = Duration::from_millis(500);
        self.record_selector("slow_click", css, None);
        let selector = shadow_find::checked(css)?;
        let element = self
            .session
            .wait_for_element_clickable(selector, SLOW_CLICK_WAIT)
            .await?;
        self.hover(css).await?;
        tokio::time::sleep(SLOW_CLICK_HOVER_PAUSE).await;
        element.click().await?;
        Ok(())
    }

    /// Closes the browser and ends the session.
    ///
    /// With [`SessionSettings::reuse`](crate::browser::options::SessionSettings::reuse) on, the browser is given back,
    /// open, for the next test instead (see [`crate::browser::reuse`]).
    ///
    /// Every browser the case opened is closed, those that
    /// [`new_driver`](Self::new_driver) added too. The first error is returned
    /// after all of them have been tried.
    ///
    /// # Errors
    ///
    /// Returns the first error encountered while closing the active session or
    /// any parked driver.
    #[instrument(skip(self))]
    pub async fn quit(&mut self) -> Result<(), SeleniumBaseError> {
        self.quit_session().await
    }

    pub(crate) async fn quit_session(&mut self) -> Result<(), SeleniumBaseError> {
        info!("quitting BaseCase");
        self.finish_recording_at_quit().await;

        let mut result = self.session.quit().await;

        for mut parked in self.drivers.take_all_parked() {
            if let Err(error) = parked.quit().await {
                result = result.and(Err(error));
            }
        }
        result
    }

    /// The WebDriver session id of the active browser (Python's
    /// `self.driver.session_id`), or `None` without a session. Tests that
    /// reuse a browser see the same id.
    #[must_use]
    pub fn session_id(&self) -> Option<String> {
        self.session.session_id()
    }

    /// Returns the WebDriver BiDi handle for bidirectional browser interaction (W3C BiDi).
    ///
    /// Requires WebDriver BiDi to be enabled in session capabilities (e.g. `config.session.bidi = true` or `webSocketUrl: true`).
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if no driver session is active or the BiDi connection fails.
    pub async fn bidi(&self) -> Result<thirtyfour::bidi::BiDi, SeleniumBaseError> {
        self.session.bidi().await
    }

    /// Records a command that acts on `selector`, in the text the user wrote
    /// (`Display`), so a `p:contains("x")` selector is recorded as written.
    pub(crate) fn record_selector(&self, name: &str, selector: &Selector, value: Option<&str>) {
        self.record(name, Some(&selector.to_string()), value);
    }

    fn record(&self, name: &str, target: Option<&str>, value: Option<&str>) {
        if let Ok(mut recorder) = self.recorder.lock() {
            recorder.record(RecordedCommand::from_parts(name, target, value));
        }
    }

    /// Appends `text` to the element selected by `css`, waiting for it to be
    /// displayed first, as Python's `add_text` does. Unlike
    /// [`type_text`](Self::type_text) it does not clear the field.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not become visible in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed or Escape
    /// skipped the run, or the driver error when sending keys.
    pub async fn add_text(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.add_text_inner(&selector.into(), text, None).await
    }

    /// Appends `text` to `selector`, waiting at most `timeout` for the element
    /// to become visible instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`add_text`](Self::add_text).
    pub async fn add_text_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.add_text_inner(&selector.into(), text, Some(timeout))
            .await
    }

    async fn add_text_inner(
        &mut self,
        css: &Selector,
        text: &str,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let elem = self
            .await_element_within(css, Ready::Visible, self.wait_duration(timeout))
            .await?;
        self.record_selector("add_text", css, Some(text));
        self.demo_highlight(css).await?;
        let before = self.demo_page_before().await;
        match elem.send_keys(text).await {
            Ok(()) => {}
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                self.session.find(selector).await?.send_keys(text).await?;
            }
            Err(error) => return Err(error),
        }
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Appends `text` to the element selected by `css`. The same as
    /// [`add_text`](Self::add_text), as in Python, where `send_keys` is its
    /// alias.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`add_text`](Self::add_text).
    pub async fn send_keys(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.add_text_inner(&selector.into(), text, None).await
    }

    /// Appends `text` to `selector`, waiting at most `timeout` for the element
    /// to become visible instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`add_text_with_timeout`](Self::add_text_with_timeout).
    pub async fn send_keys_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.add_text_inner(&selector.into(), text, Some(timeout))
            .await
    }

    /// Executes the `value` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`property`](Self::property) or
    /// [`attribute`](Self::attribute).
    pub async fn value(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<String, SeleniumBaseError> {
        self.value_inner(&selector.into(), None).await
    }

    /// Reads the `value` of `selector`, waiting at most `timeout` for the
    /// element to appear instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`value`](Self::value).
    pub async fn value_with_timeout(
        &self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<String, SeleniumBaseError> {
        self.value_inner(&selector.into(), Some(timeout)).await
    }

    async fn value_inner(
        &self,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<String, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let element = if timeout.is_some() {
            self.await_element_within(css, Ready::Present, self.wait_duration(timeout))
                .await?
        } else {
            self.session.find(selector).await?
        };
        // The live `value` property reflects typed input; the HTML `value`
        // attribute only reflects the initial markup.
        if let Some(value) = element.property("value").await? {
            return Ok(value);
        }
        Ok(self
            .session
            .attribute_or_property(&element, "value")
            .await?
            .unwrap_or_default())
    }

    /// Executes the `click_visible_elements` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid, or the
    /// driver error when querying elements or clicking a visible match.
    pub async fn click_visible_elements(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.click_visible_elements_inner(&selector.into()).await
    }

    async fn click_visible_elements_inner(
        &mut self,
        css: &Selector,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let elems = self.session.find_all(selector).await?;
        for elem in elems {
            if Self::elem_is_visible(&elem, VisibilityOnError::Hidden, "click_visible_elements")
                .await
            {
                elem.click().await?;
            }
        }
        Ok(())
    }

    /// Waits up to `timeout` for a JavaScript alert and accepts it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if no alert appears within `timeout`,
    /// or the driver error when accepting the alert.
    pub async fn wait_for_and_accept_alert(
        &self,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        let start = tokio::time::Instant::now();
        let timeout_dur = self.effective_timeout(timeout);
        loop {
            if start.elapsed() > timeout_dur {
                return Err(SeleniumBaseError::wait_timeout(
                    format!("Alert not present after {}", format_timeout_short(timeout_dur)),
                    Some(timeout_dur),
                ));
            }
            if self.session.alert_text().await.is_ok() {
                self.session.switch_to_alert_accept().await?;
                return Ok(());
            }
            const ALERT_POLL_INTERVAL: Duration = Duration::from_millis(50);
            tokio::time::sleep(ALERT_POLL_INTERVAL).await;
        }
    }

    /// Waits up to `timeout` for a JavaScript alert and dismisses it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if no alert appears within `timeout`,
    /// or the driver error when dismissing the alert.
    pub async fn wait_for_and_dismiss_alert(
        &self,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        const ALERT_POLL_INTERVAL: Duration = Duration::from_millis(50);
        let start = tokio::time::Instant::now();
        let timeout_dur = self.effective_timeout(timeout);
        loop {
            if start.elapsed() > timeout_dur {
                return Err(SeleniumBaseError::wait_timeout(
                    format!("Alert not present after {}", format_timeout_short(timeout_dur)),
                    Some(timeout_dur),
                ));
            }
            if self.session.alert_text().await.is_ok() {
                self.session.switch_to_alert_dismiss().await?;
                return Ok(());
            }
            tokio::time::sleep(ALERT_POLL_INTERVAL).await;
        }
    }


}
