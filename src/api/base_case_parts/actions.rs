// Included in `base_case.rs` (navigation, input, selection, and core waits).

impl BaseCase {
    /// Executes the `refresh` action.
    ///
    /// # Errors
    ///
    /// Returns the driver error when refreshing the page, or any failure from the
    /// post-load hooks (such as [`ErrorKind::AssertionFailed`] when `check_js`
    /// detects JavaScript errors).
    pub async fn refresh(&self) -> Result<(), SeleniumBaseError> {
        self.session.refresh().await?;
        self.run_page_load_hooks().await?;
        self.arm_esc_end().await;
        Ok(())
    }

    /// Navigates back in browser history.
    ///
    /// # Errors
    ///
    /// Returns the driver error when navigating back, or any failure from the
    /// post-load hooks.
    pub async fn go_back(&self) -> Result<(), SeleniumBaseError> {
        self.session.back().await?;
        self.run_page_load_hooks().await?;
        self.demo_pause(PauseKind::Full).await;
        self.arm_esc_end().await;
        Ok(())
    }

    /// Alias of [`go_back`](Self::go_back) (Python Selenium `driver.back()`).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`go_back`](Self::go_back).
    pub async fn back(&self) -> Result<(), SeleniumBaseError> {
        self.go_back().await
    }

    /// Navigates forward in browser history.
    ///
    /// # Errors
    ///
    /// Returns the driver error when navigating forward, or any failure from the
    /// post-load hooks.
    pub async fn go_forward(&self) -> Result<(), SeleniumBaseError> {
        self.session.forward().await?;
        self.run_page_load_hooks().await?;
        self.demo_pause(PauseKind::Full).await;
        self.arm_esc_end().await;
        Ok(())
    }

    /// Alias of [`go_forward`](Self::go_forward) (Python Selenium `driver.forward()`).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`go_forward`](Self::go_forward).
    pub async fn forward(&self) -> Result<(), SeleniumBaseError> {
        self.go_forward().await
    }

    /// Clicks the element selected by `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::TestLifecycle`] if the run was skipped or timed out,
    /// [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element is not clickable in time, or the
    /// driver error when clicking.
    #[instrument(skip(self, selector))]
    pub async fn click(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        self.click_inner(&selector.into(), None).await
    }

    /// Clicks the element selected by `selector`, waiting at most `timeout` for
    /// it to become clickable instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`click`](Self::click).
    #[instrument(skip(self, selector))]
    pub async fn click_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.click_inner(&selector.into(), Some(timeout)).await
    }

    async fn click_inner(
        &mut self,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        debug!(%css, "clicking element");
        self.skip_if_esc().await?;
        let selector = shadow_find::checked(css)?;
        let element = self
            .await_element_within(css, Ready::Clickable, self.wait_duration(timeout))
            .await?;
        self.record_selector("click", css, None);
        self.demo_highlight(css).await?;
        let before = self.demo_page_before().await;
        match element.click().await {
            Ok(()) => {}
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                self.session.click(selector).await?;
            }
            Err(error) => return Err(error),
        }
        self.wait_for_angularjs_if_asked().await?;
        self.demo_pause_after(before).await;
        self.arm_esc_end().await;
        Ok(())
    }

    /// Executes the `type_text` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not become visible in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed or Escape
    /// skipped the run, or the driver error when typing.
    #[instrument(skip(self, selector, text))]
    pub async fn type_text(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.type_text_inner(&selector.into(), text, None).await
    }

    /// Types `text` into `selector`, waiting at most `timeout` for the element
    /// to become visible instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`type_text`](Self::type_text).
    #[instrument(skip(self, selector, text))]
    pub async fn type_text_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.type_text_inner(&selector.into(), text, Some(timeout))
            .await
    }

    async fn type_text_inner(
        &mut self,
        css: &Selector,
        text: &str,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        debug!(%css, text_len = text.len(), "typing text");
        self.check_time_limit()?;
        let selector = shadow_find::checked(css)?;
        let wait = self.wait_duration(timeout);
        let (element, already_cleared) = self
            .session
            .wait_for_visible_and_clear_input(selector.clone(), wait)
            .await
            .map_err(|error| {
                SeleniumBaseError::wait_timeout(
                    format!("'{css}' to be {}", Ready::Visible),
                    Some(wait),
                )
                .with_source(error)
            })?;
        self.record_selector("type_text", css, Some(text));
        self.demo_highlight(css).await?;
        let before = self.demo_page_before().await;
        let write_result = if already_cleared {
            element.send_keys(text).await
        } else {
            element.type_text(text).await
        };
        match write_result {
            Ok(()) => {}
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                self.session.type_text(selector, text).await?;
            }
            Err(error) => return Err(error),
        }
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Clears the value of the element selected by `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not become visible in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed, or the driver
    /// error when clearing the field.
    pub async fn clear(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        self.clear_inner(&selector.into(), None).await
    }

    /// Clears the value of `selector`, waiting at most `timeout` for the element
    /// to become visible instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`clear`](Self::clear).
    pub async fn clear_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.clear_inner(&selector.into(), Some(timeout)).await
    }

    async fn clear_inner(
        &mut self,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let element = self
            .await_element_within(css, Ready::Visible, self.wait_duration(timeout))
            .await?;
        self.record_selector("clear", css, None);
        match element.clear().await {
            Ok(()) => Ok(()),
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                self.session.clear(selector).await
            }
            Err(error) => Err(error),
        }
    }

    /// Waits for a link with exact visible text `link_text` to become clickable
    /// (up to the case's default timeout) and clicks it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::TestLifecycle`] if skipped via Escape or the test
    /// time limit elapsed, [`ErrorKind::InvalidSelector`] if `link_text` is empty,
    /// [`ErrorKind::WaitTimeout`] if no matching link becomes clickable in time,
    /// or the driver error when clicking.
    pub async fn click_link_text(&mut self, link_text: &str) -> Result<(), SeleniumBaseError> {
        self.click_link_text_inner(link_text, None).await
    }

    /// Waits at most `timeout` for a link with exact visible text `link_text`
    /// to become clickable instead of the case's default timeout, then clicks it.
    ///
    /// # Errors
    ///
    /// As [`click_link_text`](Self::click_link_text).
    pub async fn click_link_text_with_timeout(
        &mut self,
        link_text: &str,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.click_link_text_inner(link_text, Some(timeout)).await
    }

    async fn click_link_text_inner(
        &mut self,
        link_text: &str,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        self.skip_if_esc().await?;
        let selector = Selector::link_text(link_text.to_owned());
        let element = self
            .await_element_within(&selector, Ready::Clickable, self.wait_duration(timeout))
            .await?;
        self.record("click_link_text", Some(link_text), None);
        let before = self.demo_page_before().await;
        match element.click().await {
            Ok(()) => {}
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                self.session.click(selector).await?;
            }
            Err(error) => return Err(error),
        }
        self.demo_pause_after(before).await;
        self.arm_esc_end().await;
        Ok(())
    }

    /// Submits the form containing the element selected by `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not appear in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed, or the driver
    /// error when submitting.
    pub async fn submit(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        self.submit_inner(&selector.into(), None).await
    }

    /// Submits the form containing `selector`, waiting at most `timeout` for
    /// the element to appear instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`submit`](Self::submit).
    pub async fn submit_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.submit_inner(&selector.into(), Some(timeout)).await
    }

    async fn submit_inner(
        &mut self,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let element = self
            .await_element_within(css, Ready::Present, self.wait_duration(timeout))
            .await?;
        self.record_selector("submit", css, None);
        match element.submit().await {
            Ok(()) => {}
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                self.session.submit(selector).await?;
            }
            Err(error) => return Err(error),
        }
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Returns the visible text of the element at `selector`, or the value of an `<input>` or a `<textarea>`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not appear in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed, or the driver
    /// error when reading the text.
    pub async fn text(&self, selector: impl Into<Selector>) -> Result<String, SeleniumBaseError> {
        self.text_inner(&selector.into(), None).await
    }

    /// Returns the visible text of `selector`, waiting at most `timeout` for
    /// the element to appear instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`text`](Self::text).
    pub async fn text_with_timeout(
        &self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<String, SeleniumBaseError> {
        self.text_inner(&selector.into(), Some(timeout)).await
    }

    async fn text_inner(
        &self,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<String, SeleniumBaseError> {
        self.check_time_limit()?;
        let selector = shadow_find::checked(css)?;
        let wait = self.wait_duration(timeout);
        self.session
            .wait_for_element_text(selector, wait)
            .await
            .map_err(|error| {
                if matches!(error.kind(), crate::error::ErrorKind::WaitTimeout { .. }) {
                    SeleniumBaseError::wait_timeout(
                        format!("'{css}' to be {}", Ready::Present),
                        Some(wait),
                    )
                } else {
                    error
                }
            })
    }

    /// Hovers over the element selected by `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not become visible in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed or Escape
    /// skipped the run, or the driver error when hovering.
    pub async fn hover(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        self.hover_inner(&selector.into(), None).await
    }

    /// Hovers over `selector`, waiting at most `timeout` for the element to
    /// become visible instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`hover`](Self::hover).
    pub async fn hover_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.hover_inner(&selector.into(), Some(timeout)).await
    }

    async fn hover_inner(
        &mut self,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let element = self
            .await_element_within(css, Ready::Visible, self.wait_duration(timeout))
            .await?;
        self.record_selector("hover", css, None);
        self.demo_highlight(css).await?;
        match element.hover().await {
            Ok(()) => Ok(()),
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                self.session.hover(selector).await
            }
            Err(error) => Err(error),
        }
    }

    /// Executes the `hover_and_click` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`hover`](Self::hover) or [`click`](Self::click).
    pub async fn hover_and_click(
        &mut self,
        hover_selector: impl Into<Selector>,
        click_selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.hover_and_click_inner(&hover_selector.into(), &click_selector.into(), None)
            .await
    }

    /// Hovers over `hover_selector` and clicks `click_selector`, waiting at most
    /// `timeout` per element instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`hover_and_click`](Self::hover_and_click).
    pub async fn hover_and_click_with_timeout(
        &mut self,
        hover_selector: impl Into<Selector>,
        click_selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.hover_and_click_inner(
            &hover_selector.into(),
            &click_selector.into(),
            Some(timeout),
        )
        .await
    }

    async fn hover_and_click_inner(
        &mut self,
        hover_css: &Selector,
        click_css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        self.hover_inner(hover_css, timeout).await?;
        self.sleep(Duration::from_millis(100)).await;
        self.click_inner(click_css, timeout).await
    }

    /// Selects the `<option>` with visible text `text`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not appear in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed or Escape
    /// skipped the run, or the driver error when selecting the option.
    pub async fn select_option_by_text(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.select_option_by_text_inner(&selector.into(), text, None)
            .await
    }

    /// Selects the `<option>` with visible text `text`, waiting at most
    /// `timeout` for `selector` to appear instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`select_option_by_text`](Self::select_option_by_text).
    pub async fn select_option_by_text_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.select_option_by_text_inner(&selector.into(), text, Some(timeout))
            .await
    }

    async fn select_option_by_text_inner(
        &mut self,
        css: &Selector,
        text: &str,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let element = self
            .await_element_within(css, Ready::Present, self.wait_duration(timeout))
            .await?;
        self.record_selector("select_option_by_text", css, Some(text));
        self.demo_highlight(css).await?;
        let before = self.demo_page_before().await;
        match element
            .select_option(crate::sb_cdp::SelectBy::Text(text))
            .await
        {
            Ok(()) => {}
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                self.session.select_option_by_text(selector, text).await?;
            }
            Err(error) => return Err(error),
        }
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Selects the `<option>` whose `value` matches.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not appear in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed or Escape
    /// skipped the run, or the driver error when selecting the option.
    pub async fn select_option_by_value(
        &mut self,
        selector: impl Into<Selector>,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.select_option_by_value_inner(&selector.into(), value, None)
            .await
    }

    /// Selects the `<option>` whose `value` matches, waiting at most `timeout`
    /// for `selector` to appear instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`select_option_by_value`](Self::select_option_by_value).
    pub async fn select_option_by_value_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        value: &str,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.select_option_by_value_inner(&selector.into(), value, Some(timeout))
            .await
    }

    async fn select_option_by_value_inner(
        &mut self,
        css: &Selector,
        value: &str,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let element = self
            .await_element_within(css, Ready::Present, self.wait_duration(timeout))
            .await?;
        self.record_selector("select_option_by_value", css, Some(value));
        self.demo_highlight(css).await?;
        let before = self.demo_page_before().await;
        match element
            .select_option(crate::sb_cdp::SelectBy::Value(value))
            .await
        {
            Ok(()) => {}
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                self.session.select_option_by_value(selector, value).await?;
            }
            Err(error) => return Err(error),
        }
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Switches context back to the top-level document.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when switching back to the top-level document.
    pub async fn switch_to_default_content(&mut self) -> Result<(), SeleniumBaseError> {
        self.record("switch_to_default_content", None, None);
        self.session.switch_to_default_content().await
    }

    /// Drags the source element onto the target element.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if either selector is invalid,
    /// [`ErrorKind::WaitTimeout`] if either element does not become visible in
    /// time, [`ErrorKind::TestLifecycle`] if the test time limit elapsed or
    /// Escape skipped the run, or the driver error when performing the drag.
    pub async fn drag_and_drop(
        &mut self,
        source_selector: impl Into<Selector>,
        target_selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.drag_and_drop_inner(&source_selector.into(), &target_selector.into(), None)
            .await
    }

    /// Drags `source_selector` onto `target_selector`, waiting at most `timeout`
    /// for each element to become visible instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`drag_and_drop`](Self::drag_and_drop).
    pub async fn drag_and_drop_with_timeout(
        &mut self,
        source_selector: impl Into<Selector>,
        target_selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.drag_and_drop_inner(
            &source_selector.into(),
            &target_selector.into(),
            Some(timeout),
        )
        .await
    }

    async fn drag_and_drop_inner(
        &mut self,
        source_css: &Selector,
        target_css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        let source = shadow_find::checked(source_css)?;
        let target = shadow_find::checked(target_css)?;
        let wait = self.wait_duration(timeout);
        let source_el = self
            .await_element_within(source_css, Ready::Visible, wait)
            .await?;
        let target_el = self
            .await_element_within(target_css, Ready::Visible, wait)
            .await?;
        self.record_selector("drag_and_drop", source_css, Some(&target_css.to_string()));
        self.demo_highlight(source_css).await?;
        self.demo_highlight(target_css).await?;
        match source_el.drag_to(&target_el).await {
            Ok(()) => {}
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                self.session.drag_and_drop(source, target).await?;
            }
            Err(error) => return Err(error),
        }
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Returns `true` if `css` exists in the DOM.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid, or the
    /// driver error when querying the DOM.
    pub async fn is_element_present(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_element_present_inner(&selector.into()).await
    }

    async fn is_element_present_inner(&self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.session.element_present(selector).await
    }

    /// Asserts that the element at `selector` is displayed, waiting up to the default
    /// timeout ([`set_timeout`](Self::set_timeout)) for it, as Python's
    /// `assert_element` does. Use
    /// [`assert_element_present`](Self::assert_element_present) for an element
    /// that only has to be in the DOM.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the element is not
    /// displayed when the timeout ends.
    pub async fn assert_element(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_element_inner(&selector.into(), None).await
    }

    /// Asserts that `selector` is displayed, waiting at most `timeout` instead
    /// of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`assert_element`](Self::assert_element).
    pub async fn assert_element_with_timeout(
        &self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_element_inner(&selector.into(), Some(timeout))
            .await
    }

    async fn assert_element_inner(
        &self,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        let wait = self.wait_duration(timeout);
        let seen = match self.wait_for_element_visible(css, wait).await {
            Err(error) if error.is_wait_timeout() => {
                let shown = format_timeout_short(wait);
                Err(SeleniumBaseError::assertion_failed(format!(
                    "expected element '{css}' to be visible after {shown}"
                )))
            }
            other => other,
        };
        if seen.is_ok() {
            self.demo_assert_success(&demo::element_message(css), Some(css))
                .await;
        }
        seen
    }

    /// Asserts that the element `selector` is absent from the DOM, waiting up to
    /// the default timeout for it to be removed.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the element is still present
    /// when the default timeout expires, [`ErrorKind::InvalidSelector`] if
    /// `selector` is invalid, or the driver error when querying the DOM.
    pub async fn assert_element_absent(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_element_absent_inner(&selector.into(), None)
            .await
    }

    /// Asserts that `selector` is absent from the DOM, waiting at most `timeout`
    /// instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`assert_element_absent`](Self::assert_element_absent).
    pub async fn assert_element_absent_with_timeout(
        &self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_element_absent_inner(&selector.into(), Some(timeout))
            .await
    }

    async fn assert_element_absent_inner(
        &self,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        let wait = self.wait_duration(timeout);
        match self.wait_for_element_absent(css, wait).await {
            Err(error) if error.is_wait_timeout() => {
                let shown = format_timeout_short(wait);
                Err(SeleniumBaseError::assertion_failed(format!(
                    "expected element '{css}' to be absent after {shown}"
                )))
            }
            other => other,
        }
    }

    /// Returns the current page title.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when reading the page title.
    pub async fn title(&self) -> Result<String, SeleniumBaseError> {
        self.session.current_title().await
    }

    /// Returns the current page URL.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when reading the current URL.
    pub async fn current_url(&self) -> Result<String, SeleniumBaseError> {
        self.session.current_url().await
    }

    /// Executes the `assert_url_contains` action, waiting up to the default timeout.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the URL still does not contain
    /// `expected` when the default timeout expires.
    pub async fn assert_url_contains(&self, expected: &str) -> Result<(), SeleniumBaseError> {
        self.assert_url_contains_inner(expected, None).await
    }

    /// Asserts that the current URL contains `expected`, waiting at most `timeout`
    /// instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`assert_url_contains`](Self::assert_url_contains).
    pub async fn assert_url_contains_with_timeout(
        &self,
        expected: &str,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_url_contains_inner(expected, Some(timeout))
            .await
    }

    async fn assert_url_contains_inner(
        &self,
        expected: &str,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        let timeout = self.wait_duration(timeout);
        let started = tokio::time::Instant::now();
        let mut last_url = String::new();
        loop {
            match self.current_url().await {
                Ok(url) => {
                    if url.contains(expected) {
                        let message = demo::braced_message("ASSERT URL CONTAINS", expected);
                        self.demo_assert_success(&message, Some(&Selector::css("html")))
                            .await;
                        return Ok(());
                    }
                    last_url = url;
                }
                Err(error) => {
                    tracing::debug!(%error, "retrying assert_url_contains after current_url error");
                }
            }
            if started.elapsed() >= timeout {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Err(SeleniumBaseError::assertion_failed(format!(
            "expected URL to contain '{expected}', got '{last_url}'"
        )))
    }

    /// Executes the `page_source` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when reading the page source.
    pub async fn page_source(&self) -> Result<String, SeleniumBaseError> {
        self.session.page_source().await
    }

    /// Executes arbitrary JavaScript and returns the result.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver/CDP error when evaluating `script`.
    pub async fn execute_script(&self, script: &str) -> Result<Value, SeleniumBaseError> {
        self.session.execute_script(script).await
    }

    /// Executes arbitrary JavaScript with positional JSON `args` passed as
    /// `arguments[0]`, `arguments[1]`, and so on (matching Python's
    /// `execute_script(script, *args)`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Json`] if arguments fail to serialize, or the driver/CDP
    /// error when evaluating `script`.
    pub async fn execute_script_with(
        &self,
        script: &str,
        args: impl IntoIterator<Item = Value>,
    ) -> Result<Value, SeleniumBaseError> {
        self.session.execute_script_with(script, args).await
    }

    /// Executes arbitrary JavaScript and deserializes the returned JSON value as `T`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script) or
    /// [`ErrorKind::Json`] if the returned value does not deserialize into `T`.
    pub async fn execute_script_as<T: serde::de::DeserializeOwned>(
        &self,
        script: &str,
    ) -> Result<T, SeleniumBaseError> {
        let value = self.execute_script(script).await?;
        Ok(serde_json::from_value(value)?)
    }

    /// Activates CDP domains on the current session.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if the driver does not expose a CDP
    /// connection, or [`ErrorKind::CdpDriver`] if attaching fails.
    pub async fn activate_cdp_mode(&self) -> Result<(), SeleniumBaseError> {
        self.session.activate_cdp_mode().await
    }

    /// The DevTools endpoint of the browser this case drives: the addresses
    /// another DevTools client attaches to, Python's `get_endpoint_url()`. The
    /// Playwright bridge (`PlaywrightSidecar`) attaches with it.
    ///
    /// A WebDriver Chromium session (UC mode included) answers the address its
    /// driver reported; a direct CDP attachment
    /// ([`cdp_url`](crate::BrowserConfigBuilder::cdp_url)) answers its browser's.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Unsupported`] when the driver reported no DevTools
    /// address (Firefox, Safari, a grid that hides it),
    /// [`ErrorKind::SessionNotStarted`] after [`quit`](Self::quit),
    /// [`ErrorKind::CdpDriver`] when the browser does not answer there.
    pub async fn devtools_endpoint(&self) -> Result<DevToolsEndpoint, SeleniumBaseError> {
        self.session.devtools_endpoint().await
    }

    /// Reconnects the underlying WebDriver session (useful in UC mode for a clean session).
    ///
    /// # Errors
    ///
    /// Returns the driver or browser launch error if disconnecting or
    /// reconnecting the session fails.
    pub async fn reconnect(&mut self) -> Result<(), SeleniumBaseError> {
        self.session.reconnect(&self.config).await
    }

    /// Executes a CDP command without parameters.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if the CDP command fails.
    pub async fn execute_cdp(&self, method: &str) -> Result<Value, SeleniumBaseError> {
        self.session.execute_cdp(method).await
    }

    /// Executes a CDP command with the given JSON parameters.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if the CDP command fails.
    pub async fn execute_cdp_with_params(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Value, SeleniumBaseError> {
        self.session.execute_cdp_with_params(method, params).await
    }

    /// Clears the browser cache via CDP.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if clearing the cache fails.
    pub async fn clear_browser_cache(&self) -> Result<(), SeleniumBaseError> {
        self.session.clear_browser_cache().await
    }

    /// Clears all browser cookies via CDP.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if clearing cookies fails.
    pub async fn clear_browser_cookies(&self) -> Result<(), SeleniumBaseError> {
        self.session.clear_browser_cookies().await
    }

    /// Returns the cookies of the current page, as Python's `get_cookies` does.
    ///
    /// The result is the same in every mode: the DevTools Protocol (modes `cdp` and `uc`) and
    /// plain WebDriver both answer the cookies the browser would send to the current URL, not
    /// every cookie it holds (a frame of another origin adds none), and a session cookie has no
    /// `expires`. Feed one to [`add_cookie`](Self::add_cookie) to set it again as a session cookie.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::BaseCase;
    /// # async fn demo(sb: &BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// for cookie in sb.cookies().await? {
    ///     println!("{} expires {:?}", cookie.name, cookie.expires);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns the browser's or the driver's error if the cookies cannot be read.
    pub async fn cookies(&self) -> Result<Vec<Cookie>, SeleniumBaseError> {
        self.session.cookies().await
    }

    /// Dispatches a CDP mouse click at `(x, y)`, in CSS pixels from the
    /// top-left corner of the visible part of the page (the viewport). The
    /// scroll position is not added: for an element's place on a page that may
    /// be scrolled, use [`cdp_click`](Self::cdp_click).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if dispatching the mouse events fails.
    pub async fn cdp_mouse_click(&self, x: f64, y: f64) -> Result<(), SeleniumBaseError> {
        self.session.cdp_mouse_click(x, y).await
    }

    /// Inserts `text` into whatever has focus with one CDP `Input.insertText`
    /// command. It sends no key events, so it is the wrong choice under
    /// stealth; [`cdp_type`](Self::cdp_type) types key by key. Unlike
    /// `cdp_type` it takes no selector and clears nothing.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if `Input.insertText` fails.
    pub async fn cdp_insert_text(&self, text: &str) -> Result<(), SeleniumBaseError> {
        self.session.cdp_type_text(text).await
    }

    /// Slows the network of the window the browser is on, cuts it off, or puts it back, as
    /// `throttle` says. The default [`NetworkThrottle`] changes nothing, so it ends a throttle.
    ///
    /// It works in every [`DriverMode`](crate::DriverMode), the plain WebDriver mode included,
    /// on a Chromium browser, and on a session attached over CDP. The throttle belongs to the
    /// window it was set on, as the rest of the DevTools emulation does: a window the session
    /// switches to afterwards is not throttled until it is told so.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use std::time::Duration;
    ///
    /// use seleniumbase_rs::{BaseCase, NetworkThrottle};
    ///
    /// # async fn demo(sb: &mut BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// sb.set_network_throttle(&NetworkThrottle {
    ///     latency: Duration::from_millis(400),
    ///     download: Some(200_000),
    ///     ..NetworkThrottle::default()
    /// })
    /// .await?;
    /// sb.open("https://example.com").await?;
    ///
    /// // Back to the connection as it is.
    /// sb.set_network_throttle(&NetworkThrottle::default()).await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// See [`BrowserSession::set_network_throttle`](crate::BrowserSession::set_network_throttle):
    /// [`ErrorKind::Unsupported`] for Firefox, Safari and Internet Explorer,
    /// [`ErrorKind::CdpDriver`] if the browser refuses a command.
    pub async fn set_network_throttle(
        &self,
        throttle: &NetworkThrottle,
    ) -> Result<(), SeleniumBaseError> {
        self.session.set_network_throttle(throttle).await
    }

    /// Sets the browser timezone via CDP (e.g. "America/New_York").
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if setting the timezone override fails.
    pub async fn set_timezone(&self, timezone_id: &str) -> Result<(), SeleniumBaseError> {
        self.session.set_timezone(timezone_id).await
    }

    /// Sets the browser geolocation via CDP.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if setting the geolocation override fails.
    pub async fn set_geolocation(
        &self,
        latitude: f64,
        longitude: f64,
        accuracy: f64,
    ) -> Result<(), SeleniumBaseError> {
        self.session
            .set_geolocation(latitude, longitude, accuracy)
            .await
    }

    /// The work of `wait_for_element`.
    pub(crate) async fn run_wait_for_element(
        &self,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_element_visible(css, self.wait_duration(timeout))
            .await
    }

    /// Returns the value of `attribute_name` on the element at `selector`, if there is
    /// one: the HTML attribute, and when the element has none the DOM property
    /// of that name, as Selenium's (and so Python's) `get_attribute` does. So
    /// the `value` of a `<select>` is the chosen option's value, and the
    /// `value` of an `<input>` is what was typed into it. A property that is
    /// `false` (`selected`, `disabled`) gives `None`.
    ///
    /// Python raises when there is no such attribute; this returns `None`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not appear in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed, or the driver
    /// error when reading the attribute.
    pub async fn attribute(
        &self,
        selector: impl Into<Selector>,
        attribute_name: &str,
    ) -> Result<Option<String>, SeleniumBaseError> {
        self.attribute_inner(&selector.into(), attribute_name, None)
            .await
    }

    /// Returns the value of `attribute_name` on `selector`, waiting at most
    /// `timeout` for the element to appear instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`attribute`](Self::attribute).
    pub async fn attribute_with_timeout(
        &self,
        selector: impl Into<Selector>,
        attribute_name: &str,
        timeout: Duration,
    ) -> Result<Option<String>, SeleniumBaseError> {
        self.attribute_inner(&selector.into(), attribute_name, Some(timeout))
            .await
    }

    async fn attribute_inner(
        &self,
        css: &Selector,
        attribute_name: &str,
        timeout: Option<Duration>,
    ) -> Result<Option<String>, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let element = self
            .await_element_within(css, Ready::Present, self.wait_duration(timeout))
            .await?;
        match self
            .session
            .attribute_or_property(&element, attribute_name)
            .await
        {
            Ok(val) => Ok(val),
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                self.session.attribute(selector, attribute_name).await
            }
            Err(error) => Err(error),
        }
    }

    /// Executes the `property` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::ElementNotFound`] if no element matches, or the driver error
    /// when reading the property.
    pub async fn property(
        &self,
        selector: impl Into<Selector>,
        property_name: &str,
    ) -> Result<Option<String>, SeleniumBaseError> {
        self.property_inner(&selector.into(), property_name).await
    }

    async fn property_inner(
        &self,
        css: &Selector,
        property_name: &str,
    ) -> Result<Option<String>, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.session.property(selector, property_name).await
    }

    /// Waits up to `timeout` for `css` to become visible.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::TestLifecycle`] if skipped via Escape,
    /// [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not become visible within
    /// `timeout`, or the underlying driver error.
    pub async fn wait_for_element_visible(
        &self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_element_visible_inner(&selector.into(), timeout)
            .await
    }

    async fn wait_for_element_visible_inner(
        &self,
        css: &Selector,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.skip_if_esc().await?;
        let selector = shadow_find::checked(css)?;
        self.record_selector("wait_for_element_visible", css, None);
        self.session
            .wait_for_element_visible(selector, self.effective_timeout(timeout))
            .await?;
        Ok(())
    }

    /// Waits up to the configured default timeout for `css` to become visible.
    ///
    /// Use [`set_timeout`](BaseCase::set_timeout) to adjust the default.
    ///
    /// # Errors
    ///
    /// Returns the errors of
    /// [`wait_for_element_visible`](Self::wait_for_element_visible).
    pub async fn wait_for_element_visible_default(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.wait_for_element_visible_inner(css, self.default_wait())
            .await
    }

    /// Waits up to `timeout` for `css` to be removed from the DOM.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element remains in the DOM after
    /// `timeout`, or the underlying driver error.
    pub async fn wait_for_element_absent(
        &self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_element_absent_inner(&selector.into(), timeout)
            .await
    }

    async fn wait_for_element_absent_inner(
        &self,
        css: &Selector,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.record_selector("wait_for_element_absent", css, None);
        self.session
            .wait_for_element_absent(selector, self.effective_timeout(timeout))
            .await
    }

    /// Waits up to `timeout` for the element at `selector` to be displayed and
    /// contain `text`. The same as
    /// [`wait_for_text_visible`](Self::wait_for_text_visible), as in Python,
    /// where `wait_for_text(text, selector)` is its alias.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] naming the text and the
    /// selector if the text does not show up in time.
    pub async fn wait_for_text(
        &self,
        text: &str,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_text_inner(text, &selector.into(), timeout)
            .await
    }

    async fn wait_for_text_inner(
        &self,
        text: &str,
        css: &Selector,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_text_visible(text, css, timeout).await
    }

    /// Executes the `assert_title_contains` action, waiting up to the default timeout.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the page title still does not
    /// contain `expected` when the default timeout expires.
    pub async fn assert_title_contains(&self, expected: &str) -> Result<(), SeleniumBaseError> {
        let timeout = self.default_wait();
        let started = tokio::time::Instant::now();
        let mut last_title = String::new();
        loop {
            match self.title().await {
                Ok(title) => {
                    if title.contains(expected) {
                        let message = demo::braced_message("ASSERT TITLE CONTAINS", expected);
                        self.demo_assert_success(&message, Some(&Selector::css("html")))
                            .await;
                        return Ok(());
                    }
                    last_title = title;
                }
                Err(error) => {
                    tracing::debug!(%error, "retrying assert_title_contains after title error");
                }
            }
            if started.elapsed() >= timeout {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Err(SeleniumBaseError::assertion_failed(format!(
            "expected title to contain '{expected}', got '{last_title}'"
        )))
    }

    /// Asserts that the element selected by `css` is displayed and its text
    /// contains `expected`, waiting for it for up to the default timeout
    /// ([`set_timeout`](Self::set_timeout)), as Python's `assert_text` does.
    ///
    /// The text comes first and the selector second, as in Python's
    /// `assert_text(text, selector)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when the text is not
    /// there when the timeout ends. If the two arguments look swapped
    /// (`expected` selects an element whose text contains `css`), the message
    /// says so.
    pub async fn assert_text(
        &self,
        expected: &str,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_text_inner(expected, &selector.into(), None)
            .await
    }

    /// Asserts that `selector` is displayed and contains `expected`, waiting at
    /// most `timeout` instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`assert_text`](Self::assert_text).
    pub async fn assert_text_with_timeout(
        &self,
        expected: &str,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_text_inner(expected, &selector.into(), Some(timeout))
            .await
    }

    async fn assert_text_inner(
        &self,
        expected: &str,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        self.record_selector("assert_text", css, Some(expected));
        self.assert_shown_text(expected, css, TextMatch::Contains, self.wait_duration(timeout))
            .await?;
        let message = demo::text_message(css, expected, TextMatch::Contains);
        self.demo_assert_success(&message, Some(css)).await;
        Ok(())
    }

    /// Asserts that the element selected by `css` is displayed and its text
    /// is exactly `expected`, ignoring whitespace at the ends of both, and
    /// waiting for it for up to the default timeout, as Python's
    /// `assert_exact_text` does.
    ///
    /// The text comes first and the selector second, as in Python's
    /// `assert_exact_text(text, selector)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when the text differs
    /// when the timeout ends; the message says so if the two arguments look
    /// swapped.
    pub async fn assert_exact_text(
        &self,
        expected: &str,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_exact_text_inner(expected, &selector.into(), None)
            .await
    }

    /// Asserts that `selector` is displayed and its trimmed text equals
    /// `expected`, waiting at most `timeout` instead of the case's default
    /// timeout.
    ///
    /// # Errors
    ///
    /// As [`assert_exact_text`](Self::assert_exact_text).
    pub async fn assert_exact_text_with_timeout(
        &self,
        expected: &str,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_exact_text_inner(expected, &selector.into(), Some(timeout))
            .await
    }

    async fn assert_exact_text_inner(
        &self,
        expected: &str,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_shown_text(expected, css, TextMatch::Exact, self.wait_duration(timeout))
            .await?;
        let message = demo::text_message(css, expected, TextMatch::Exact);
        self.demo_assert_success(&message, Some(css)).await;
        Ok(())
    }

    /// Polls for up to `timeout` until the element `css` is displayed
    /// with text that `kind` finds in `expected`, and fails with the text it
    /// last saw, or says that no displayed element matched.
    pub(crate) async fn assert_shown_text(
        &self,
        expected: &str,
        css: &Selector,
        kind: TextMatch,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.check_time_limit()?;
        let shown = self
            .poll_shown_text(css, timeout, |text| kind.holds(text, expected))
            .await?;
        if shown.held {
            return Ok(());
        }
        let what = if kind == TextMatch::Exact {
            "exact text"
        } else {
            "text"
        };
        let message = match shown.seen {
            Some(text) => format!("expected {what} '{expected}' in element '{css}', got '{text}'"),
            None => format!(
                "expected {what} '{expected}' in element '{css}', but no element matched or it was not displayed"
            ),
        };
        Err(self
            .text_assertion_failed(message, expected, css, kind == TextMatch::Exact)
            .await)
    }

    /// Looks at the element `css` until it is displayed and `holds` of its
    /// text, or `timeout` has elapsed. The check runs at least once.
    async fn poll_shown_text(
        &self,
        css: &Selector,
        timeout: Duration,
        holds: impl Fn(&str) -> bool,
    ) -> Result<ShownText, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let deadline = tokio::time::Instant::now() + timeout;
        let mut delay = WAIT_POLL_INITIAL;
        loop {
            let seen = match self.session.find(selector.clone()).await {
                Ok(element)
                    if Self::elem_is_visible(
                        &element,
                        VisibilityOnError::Hidden,
                        "poll_shown_text",
                    )
                    .await =>
                {
                    match element.text().await {
                        Ok(text) => Some(text),
                        Err(error) => {
                            tracing::debug!(%error, %css, "poll_shown_text failed to read element text");
                            None
                        }
                    }
                }
                Ok(_) => None,
                Err(error) => {
                    tracing::trace!(%error, %css, "poll_shown_text element not found yet");
                    None
                }
            };
            let held = seen.as_deref().is_some_and(&holds);
            let now = tokio::time::Instant::now();
            if held || now >= deadline {
                return Ok(ShownText { held, seen });
            }
            tokio::time::sleep(delay.min(deadline - now)).await;
            delay = delay.saturating_mul(2).min(WAIT_POLL_MAX);
        }
    }

    /// A failed text assertion, with the hint about swapped arguments added
    /// when it applies.
    async fn text_assertion_failed(
        &self,
        message: String,
        expected: &str,
        css: &Selector,
        exact: bool,
    ) -> SeleniumBaseError {
        match self.swapped_text_hint(expected, css, exact).await {
            Some(hint) => SeleniumBaseError::assertion_failed(format!("{message}; {hint}")),
            None => SeleniumBaseError::assertion_failed(message),
        }
    }

    /// Says that a text assertion was called with its arguments the wrong way
    /// round, if it was: `expected` selects an element whose text is `css`.
    /// Looked at only after an assertion failed, so a passing one costs
    /// nothing.
    async fn swapped_text_hint(
        &self,
        expected: &str,
        css: &Selector,
        exact: bool,
    ) -> Option<String> {
        let selector = match shadow_find::checked(expected) {
            Ok(selector) => selector,
            Err(error) => {
                tracing::trace!(%error, expected, "swapped_text_hint skipped non-selector expected text");
                return None;
            }
        };
        let elem = match self.session.find(selector).await {
            Ok(elem) => elem,
            Err(error) => {
                tracing::trace!(%error, expected, "swapped_text_hint element lookup did not match");
                return None;
            }
        };
        let shown = match elem.text().await {
            Ok(text) => text,
            Err(error) => {
                tracing::trace!(%error, expected, "swapped_text_hint text read failed");
                return None;
            }
        };
        let fits = if exact {
            shown.trim() == css.as_str().trim()
        } else {
            shown.contains(css.as_str())
        };
        fits.then(|| {
            format!(
                "the arguments look swapped: the order is (text, selector), as in Python, \
                 and '{expected}' selects an element whose text is '{css}'"
            )
        })
    }

    /// How long a message stays on the page: `requested`, else the run's
    /// message duration ([`RunSettings::message_duration`]); cut to 0.75 s where
    /// nobody watches (see [`nobody_watches`](Self::nobody_watches)).
    fn message_time(&self, requested: Option<Duration>) -> Duration {
        match (requested, self.nobody_watches()) {
            (None, false) => self.run_settings.message_duration(),
            (None, true) => self.run_settings.message_duration_headless(),
            (Some(duration), false) => duration,
            (Some(duration), true) => duration.min(HEADLESS_MESSAGE_CAP),
        }
    }

    /// Makes the case behave as if somebody watches the browser even when it
    /// is headless or on a virtual display, so a test can run the dialogs that
    /// wait for a person ([`jqc_button_input`](Self::jqc_button_input)
    /// and the others) in a browser nobody sits at. A test script then plays
    /// the person.
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn somebody_watching(mut self) -> Self {
        self.somebody_watching = true;
        self
    }

    /// Whether nobody watches the browser: it is headless (`--headless` or
    /// `--headless2`) or runs on a virtual display (`--xvfb`), as Python tests
    /// `self.headless or self.xvfb`.
    ///
    /// Where nobody watches, the helpers that wait for a person skip the wait or
    /// shorten it: a message stays at most 0.75 s, the highlight loops are
    /// halved, and the dialogs and tours that need an answer do not open.
    pub(crate) fn nobody_watches(&self) -> bool {
        #[cfg(any(test, feature = "test-util"))]
        if self.somebody_watching {
            return false;
        }
        self.config.browser.headless || self.config.browser.virtual_display.is_some()
    }

    /// Captures a screenshot and writes it to `path`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Screenshot`], [`ErrorKind::Io`], or the driver error
    /// if capturing or writing the screenshot fails.
    pub async fn save_screenshot_to_path<P: AsRef<Path>>(
        &self,
        path: P,
    ) -> Result<(), SeleniumBaseError> {
        self.session.screenshot(path.as_ref()).await
    }

    /// Returns the current screenshot as PNG bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Screenshot`] or the driver error if capturing the
    /// screenshot fails.
    pub async fn screenshot_as_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.session.screenshot_as_png().await
    }
}

#[cfg(test)]
mod tests_actions_timeout {
    use super::webdriver_support::{MockWebDriver, Reply, element};
    use super::*;
    use serde_json::json;
    use std::time::{Duration, Instant};

    #[tokio::test]
    async fn click_link_text_waits_for_late_link_and_times_out_with_custom_timeout() {
        let born = Instant::now();
        let driver = MockWebDriver::start(json!({}), move |request| {
            let found = born.elapsed() >= Duration::from_millis(120);
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") if found => Reply::Value(element("lnk")),
                ("POST", "/element") => Reply::Error(404, "no such element"),
                ("GET", "/element/lnk/displayed" | "/element/lnk/enabled") => {
                    Reply::Value(json!(true))
                }
                _ => Reply::Value(Value::Null),
            }
        });
        let mut sb = driver.base_case().await;
        sb.set_timeout(Duration::from_secs(2))
            .await
            .expect("operation should complete before timeout");

        sb.click_link_text("Sign in").await.expect("click link text should succeed");
        assert_eq!(driver.requests("/element/lnk/click").len(), 1);

        let missing_driver = MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => Reply::Error(404, "no such element"),
                _ => Reply::Value(Value::Null),
            }
        });
        let mut missing_sb = missing_driver.base_case().await;
        let err = missing_sb
            .click_link_text_with_timeout("Missing", Duration::from_millis(100))
            .await
            .expect_err("operation should time out");
        assert!(matches!(err.kind(), ErrorKind::WaitTimeout(_)), "{err:?}");
    }

    #[tokio::test]
    async fn drag_and_drop_and_hover_and_click_with_timeout_succeed_and_time_out() {
        let ready_driver = MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => Reply::Value(element("a")),
                ("GET", "/element/a/displayed" | "/element/a/enabled") => Reply::Value(json!(true)),
                _ => Reply::Value(Value::Null),
            }
        });
        let mut sb = ready_driver.base_case().await;
        sb.hover_and_click_with_timeout("#menu", "#item", Duration::from_secs(1))
            .await
            .expect("operation should complete before timeout");
        sb.drag_and_drop_with_timeout("#src", "#dst", Duration::from_secs(1))
            .await
            .expect("operation should complete before timeout");

        let missing_driver = MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => Reply::Error(404, "no such element"),
                _ => Reply::Value(Value::Null),
            }
        });
        let mut missing_sb = missing_driver.base_case().await;
        assert!(matches!(
            missing_sb
                .hover_and_click_with_timeout("#menu", "#item", Duration::from_millis(100))
                .await
                .expect_err("operation should time out")
                .kind(),
            ErrorKind::WaitTimeout(_)
        ));
        assert!(matches!(
            missing_sb
                .drag_and_drop_with_timeout("#src", "#dst", Duration::from_millis(100))
                .await
                .expect_err("operation should time out")
                .kind(),
            ErrorKind::WaitTimeout(_)
        ));
    }

    #[tokio::test]
    async fn assertion_timeout_variants_pass_and_fail_with_assertion_failed() {
        let driver = MockWebDriver::start(json!({}), |request| {
            let value = request.body["value"].as_str().unwrap_or_default();
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") if value == "#present" => Reply::Value(element("p")),
                ("POST", "/element") => Reply::Error(404, "no such element"),
                ("POST", "/elements") if value == "#present" => Reply::Value(json!([element("p")])),
                ("POST", "/elements") => Reply::Value(json!([])),
                ("GET", "/element/p/displayed") => Reply::Value(json!(true)),
                ("GET", "/url") => Reply::Value(json!("https://example.com/dashboard")),
                _ => Reply::Value(Value::Null),
            }
        });
        let sb = driver.base_case().await;

        sb.assert_element_with_timeout("#present", Duration::from_secs(1))
            .await
            .expect("operation should complete before timeout");
        sb.assert_element_absent_with_timeout("#gone", Duration::from_secs(1))
            .await
            .expect("operation should complete before timeout");
        sb.assert_url_contains_with_timeout("/dashboard", Duration::from_secs(1))
            .await
            .expect("operation should complete before timeout");

        assert!(matches!(
            sb.assert_element_with_timeout("#gone", Duration::from_millis(100))
                .await
                .expect_err("operation should time out")
                .kind(),
            ErrorKind::AssertionFailed(_)
        ));
        assert!(matches!(
            sb.assert_element_absent_with_timeout("#present", Duration::from_millis(100))
                .await
                .expect_err("operation should time out")
                .kind(),
            ErrorKind::AssertionFailed(_)
        ));
        assert!(matches!(
            sb.assert_url_contains_with_timeout("/missing", Duration::from_millis(100))
                .await
                .expect_err("operation should time out")
                .kind(),
            ErrorKind::AssertionFailed(_)
        ));
    }
}
