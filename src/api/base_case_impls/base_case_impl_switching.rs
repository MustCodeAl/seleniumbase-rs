// What the calls of the sibling `switching` module do: wait for a frame, a window or an
// alert, and switch to it.
// This file is included at the end of `base_case.rs` so it shares the same scope.

/// The CSS that selects the `<iframe>` or `<frame>` whose attribute `attribute`
/// (`id` or `name`) is `value`.
fn frame_with_attribute(attribute: &str, value: &str) -> String {
    let quoted = format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""));
    format!("iframe[{attribute}={quoted}], frame[{attribute}={quoted}]")
}

impl BaseCase {
    /// One try at entering `frame`: `true` if the driver is now in it.
    ///
    /// A frame given as text is looked for the way Python's
    /// `driver.switch_to.frame(text)` does, by `id`, then by `name`, and then
    /// as a selector; a selector needs a frame that is displayed unless
    /// `invisible`. Failing to find or to enter a frame is not an error: the
    /// frame may not be there yet.
    async fn try_enter_frame(
        &self,
        frame: &FrameRef,
        invisible: bool,
    ) -> Result<bool, SeleniumBaseError> {
        if self.session.pure_cdp_page().is_some() {
            return self.try_enter_frame_cdp(frame, invisible).await;
        }

        let driver = self.session.webdriver()?;
        let locator = match frame {
            FrameRef::Index(index) => {
                return match driver.enter_frame(*index).await {
                    Ok(()) => Ok(true),
                    Err(error) => Err(error.into()),
                };
            }
            FrameRef::Locator(locator) => locator,
        };
        // A frame that is there but cannot be entered (a sandboxed one, say) is
        // retried like a missing one, and the timeout says why it was refused.
        let mut refusal = None;
        for attribute in ["id", "name"] {
            let lookup = By::Css(frame_with_attribute(attribute, locator));
            if let Ok(found) = driver.find(lookup).await {
                match found.enter_frame().await {
                    Ok(()) => return Ok(true),
                    Err(error) => refusal = Some(error),
                }
            }
        }
        if let Ok(by) = SelectorRef::auto(locator).to_by()
            && let Ok(found) = driver.find(by).await
                && (invisible || found.is_displayed().await.unwrap_or(false)) {
                    match found.enter_frame().await {
                        Ok(()) => return Ok(true),
                        Err(error) => refusal = Some(error),
                    }
                }
        refusal.map_or(Ok(false), |error| Err(error.into()))
    }

    /// [`try_enter_frame`](Self::try_enter_frame) on a direct CDP attachment:
    /// the frame is found the same ways, and entering it makes the session
    /// search, script and click inside it from then on.
    async fn try_enter_frame_cdp(
        &self,
        frame: &FrameRef,
        invisible: bool,
    ) -> Result<bool, SeleniumBaseError> {
        let element = match frame {
            FrameRef::Index(index) => {
                let mut frames = self
                    .session
                    .find_all(Selector::css("iframe, frame"))
                    .await?;
                let index = usize::from(*index);
                if index >= frames.len() {
                    return Ok(false);
                }
                frames.swap_remove(index)
            }
            FrameRef::Locator(locator) => {
                let mut found = None;
                for attribute in ["id", "name"] {
                    let lookup = Selector::css(frame_with_attribute(attribute, locator));
                    match self.session.find(lookup).await {
                        Ok(element) => {
                            found = Some(element);
                            break;
                        }
                        Err(error) => {
                            tracing::debug!(%error, attribute, locator, "frame attribute lookup missed");
                        }
                    }
                }
                if found.is_none()
                    && let Ok(element) = self.session.find(Selector::from(locator.as_str())).await
                    && (invisible
                        || Self::elem_is_visible(
                            &element,
                            VisibilityOnError::Hidden,
                            "switch_to_frame",
                        )
                        .await)
                {
                    found = Some(element);
                }
                let Some(element) = found else {
                    return Ok(false);
                };
                element
            }
        };
        self.session.enter_frame_element(&element).await?;
        Ok(true)
    }


    /// The Python-shaped `switch_to_frame`: waits for `frame`, then enters it.
    pub(crate) async fn run_switch_to_frame(
        &mut self,
        frame: &FrameRef,
        timeout: Option<Duration>,
        visibility: FrameVisibility,
    ) -> Result<(), SeleniumBaseError> {
        self.check_time_limit()?;
        let invisible = matches!(visibility, FrameVisibility::AllowHidden);
        let presence = if invisible { "present" } else { "visible" };
        let failure = format!("Frame {{{frame}}} was not {presence}");
        let this = &*self;
        poll_until_true(this.wait_duration(timeout), failure, || {
            this.try_enter_frame(frame, invisible)
        })
        .await?;
        // A position cannot be replayed from a text, so only a text is recorded.
        if let FrameRef::Locator(locator) = frame {
            self.record("switch_to_frame", Some(locator), None);
        }
        Ok(())
    }

    async fn exit_frame_after(&mut self, frame: &FrameRef) -> Result<(), SeleniumBaseError> {
        if matches!(frame, FrameRef::Locator(_)) {
            self.record("switch_to_parent_frame", None, None);
        }
        self.switch_to_parent_frame().await
    }

    /// The Python-shaped `switch_to_window`: waits for `window`, then switches
    /// to it.
    pub(crate) async fn run_switch_to_window(
        &self,
        window: &WindowRef,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        self.check_time_limit()?;
        let handle = poll_until_found(
            self.wait_duration(timeout),
            format!("Window {{{window}}} was not present"),
            || async move {
                let handles = self.all_window_handles().await?;
                Ok(match window.pick(&handles) {
                    Some(handle) => Polled::Found(handle),
                    None => Polled::Pending {
                        seen: Some(format!("{} windows open", handles.len())),
                    },
                })
            },
        )
        .await?;
        self.record("switch_to_window", Some(&handle), None);
        self.session.switch_to_window(&handle).await
    }

    /// The Python-shaped `switch_to_alert`: waits for an alert and returns a
    /// handle on it.
    pub(crate) async fn run_switch_to_alert(
        &self,
        timeout: Option<Duration>,
    ) -> Result<Alert, SeleniumBaseError> {
        self.check_time_limit()?;
        poll_until_true(
            self.wait_duration(timeout),
            "Alert was not present".to_owned(),
            || self.is_alert_present(),
        )
        .await?;
        match self.session.dialogs() {
                    Some(dialogs) => Ok(Alert::over_cdp(dialogs, Arc::clone(&self.recorder))),
                    None => Ok(Alert::new(
                        self.session.webdriver()?.clone(),
                        Arc::clone(&self.recorder),
                    )),
                }
    }
}

impl BaseCase {
    /// Waits for a frame and switches into it. Corresponds to Python's `switch_to_frame`.
    ///
    /// `frame` is a selector (CSS or XPath), the `id` or the `name` of the frame, or its
    /// position among the frames of the current document (`0` is the first). A text is
    /// tried as an `id`, then as a `name`, then as a selector, as Python does; a selector
    /// needs a frame that is displayed. The call waits for the frame for the case's
    /// timeout. Python's keyword arguments are builder methods:
    /// [`timeout`](crate::api::switching::SwitchToFrame::timeout) and [`invisible`](crate::api::switching::SwitchToFrame::invisible).
    ///
    /// Leave the frame with [`switch_to_parent_frame`](Self::switch_to_parent_frame) or
    /// [`switch_to_default_content`](Self::switch_to_default_content), or use
    /// [`frame_switch`](Self::frame_switch), which leaves it for you.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if no such frame appears in time.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # async fn demo(sb: &mut seleniumbase_rs::BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// sb.switch_to_frame("iframeResult").await?;                   // an id or a name
    /// sb.assert_text("HTML Iframes", "h2").await?;
    /// sb.switch_to_frame("iframe[title*=\"Iframe\"]").await?;       // a selector, one level down
    /// sb.switch_to_default_content().await?;
    /// sb.switch_to_frame(0).await?;                                // the first frame
    /// # Ok(())
    /// # }
    /// ```
    pub fn switch_to_frame(&mut self, frame: impl Into<FrameRef>) -> crate::api::switching::SwitchToFrame<'_> {
        crate::api::switching::SwitchToFrame::new(self, frame.into())
    }

    /// Switches into a frame for a block of steps and leaves it after. Corresponds to
    /// Python's `with self.frame_switch(frame):`.
    ///
    /// The frame is given as for [`switch_to_frame`](Self::switch_to_frame). The call waits
    /// until [`FrameSwitch::run`](crate::api::switching::FrameSwitch::run) is awaited with the steps to do inside the frame, which
    /// replace the body of Python's `with` block. The case goes back to the parent frame when
    /// the steps end, also when they fail, so a frame cannot be left open by mistake.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # async fn demo(sb: &mut seleniumbase_rs::BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// sb.frame_switch("iframeResult")
    ///     .run(async |sb| {
    ///         sb.assert_text("HTML Iframes", "h2").await?;
    ///         sb.frame_switch("iframe[title*=\"Iframe\"]")
    ///             .run(async |sb| sb.assert_text("This page is displayed in an iframe", "h1").await)
    ///             .await
    ///     })
    ///     .await?;
    /// // Back in the top document.
    /// sb.click("button#runbtn").await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn frame_switch(&mut self, frame: impl Into<FrameRef>) -> crate::api::switching::FrameSwitch<'_, Self> {
        crate::api::switching::FrameSwitch::new(self, frame.into())
    }

    /// Waits for a window and switches to it. Corresponds to Python's `switch_to_window`.
    ///
    /// `window` is a window handle, or the position of the window among the open ones:
    /// `0` is the first tab, `1` the second and `-1` the newest (see [`WindowRef`]). The
    /// call waits for the window for the case's timeout, or for
    /// [`timeout`](crate::api::switching::SwitchToWindow::timeout), as Python's `timeout` does.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if no such window is open in time.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # async fn demo(sb: &mut seleniumbase_rs::BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// sb.open_new_window().await?;
    /// sb.switch_to_window(0).await?;                  // back to the first tab
    /// sb.switch_to_window(-1).await?;                 // the newest tab
    /// let handles = sb.all_window_handles().await?;
    /// sb.switch_to_window(&handles[0]).await?;        // a handle
    /// # Ok(())
    /// # }
    /// ```
    pub fn switch_to_window(&self, window: impl Into<WindowRef>) -> crate::api::switching::SwitchToWindow<'_> {
        crate::api::switching::SwitchToWindow::new(self, window.into())
    }

    /// Waits for an alert, confirm box or prompt and returns a handle on it.
    /// Corresponds to Python's `switch_to_alert`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if no alert opens in time.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # async fn demo(sb: &mut seleniumbase_rs::BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// sb.execute_script("window.prompt(\"My Prompt\", \"text\");").await?;
    /// let alert = sb.switch_to_alert().await?;
    /// sb.assert_equal(alert.text().await?.as_str(), "My Prompt")?;
    /// alert.dismiss().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn switch_to_alert(&self) -> crate::api::switching::SwitchToAlert<'_> {
        crate::api::switching::SwitchToAlert::new(self)
    }
}

impl crate::api::switching::SwitchHost for BaseCase {
    fn run_switch_to_frame<'a>(
        &'a mut self,
        frame: FrameRef,
        timeout: Option<Duration>,
        visibility: FrameVisibility,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move { Self::run_switch_to_frame(self, &frame, timeout, visibility).await })
    }

    fn run_switch_to_window<'a>(
        &'a self,
        window: WindowRef,
        timeout: Option<Duration>,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move { Self::run_switch_to_window(self, &window, timeout).await })
    }

    fn run_switch_to_alert(
        &self,
        timeout: Option<Duration>,
    ) -> crate::api::call::CallFuture<'_, Alert> {
        Box::pin(async move { Self::run_switch_to_alert(self, timeout).await })
    }
}

impl crate::api::switching::sealed::Sealed for BaseCase {}

impl crate::api::switching::FrameSwitchHost for BaseCase {
    fn run_enter_visible_frame<'a>(
        &'a mut self,
        frame: &'a FrameRef,
        timeout: Option<Duration>,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move {
            Self::run_switch_to_frame(self, frame, timeout, FrameVisibility::VisibleOnly).await
        })
    }

    fn run_exit_frame_after<'a>(
        &'a mut self,
        frame: &'a FrameRef,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move { self.exit_frame_after(frame).await })
    }
}
