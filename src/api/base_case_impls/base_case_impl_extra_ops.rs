// Included at the end of `base_case.rs` (second half of `base_case_impl_extra.rs`).

impl BaseCase {
    // ========================================================================
    // Frame helpers
    // ========================================================================

    /// The attribute `name` of `element`: the markup's, as a
    /// WebDriver session reads it, and the page's `getAttribute` on a CDP one.
    async fn markup_attribute(
            element: &Element,
            name: &str,
        ) -> Result<Option<String>, SeleniumBaseError> {
            match element.as_webdriver_element() {
                Some(raw) => Ok(raw.attr(name).await?),
                None => element.attribute(name).await,
            }
        }


    /// Switches into the `<iframe>` or `<frame>` that holds the element at `selector`
    /// and returns the frame's `name` (or its `id`, or an empty string if it
    /// has neither). Returns `None`, and switches nothing, when the element is
    /// in the current document. Corresponds to Python's
    /// `switch_to_frame_of_element`.
    ///
    /// Like Python's, it looks one level down: an element inside frames
    /// nested in each other is not found. Frames from other origins are
    /// searched too, because the browser driver can enter them.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if no frame of the
    /// current document holds the element; the frame context is then as it
    /// was.
    pub async fn switch_to_frame_of_element(&mut self, selector: impl Into<Selector>) -> Result<Option<String>, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        if self.is_element_present(css).await? {
            return Ok(None);
        }
        let frames = self.session.find_all(Selector::css("iframe, frame")).await?;
        for frame in frames {
            let name = Self::markup_attribute(&frame, "name")
                .await?
                .filter(|name| !name.is_empty());
            let identifier = match name {
                Some(name) => name,
                None => Self::markup_attribute(&frame, "id")
                    .await?
                    .unwrap_or_default(),
            };
            if self.session.enter_frame_element(&frame).await.is_err() {
                continue;
            }
            if self.present_or_log(css, "switch_to_frame_of_element").await {
                return Ok(Some(identifier));
            }
            self.switch_to_parent_frame().await?;
        }
        Err(SeleniumBaseError::assertion_failed(format!(
            "Could not switch to an iframe containing element '{css}'"
        )))
    }

    // ========================================================================
    // Console log capture (JS-based, no CDP required)
    // ========================================================================

    /// Starts capturing browser console logs in a global JS array.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn start_recording_console_logs(&self) -> Result<(), SeleniumBaseError> {
        self.execute_script(
            r#"
            if (!window.__sbConsoleLogs) {
                window.__sbConsoleLogs = [];
                const orig = console.log;
                console.log = function(...args) {
                    window.__sbConsoleLogs.push(args.map(a => String(a)).join(' '));
                    orig.apply(console, args);
                };
            }
            return true;
            "#,
        )
        .await?;
        Ok(())
    }

    /// Stops capturing console logs.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn stop_recording_console_logs(&self) -> Result<(), SeleniumBaseError> {
        self.execute_script(
            r#"
            window.__sbConsoleLogs = undefined;
            return true;
            "#,
        )
        .await?;
        Ok(())
    }

    /// Returns all console log lines recorded so far.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn recorded_console_logs(&self) -> Result<Vec<String>, SeleniumBaseError> {
        let result = self
            .execute_script("return window.__sbConsoleLogs || [];")
            .await?;
        match result {
            Value::Array(arr) => {
                let mut logs = Vec::new();
                for v in arr {
                    logs.push(v.as_str().unwrap_or("").to_owned());
                }
                Ok(logs)
            }
            _ => Ok(Vec::new()),
        }
    }

    // ========================================================================
    // MFA / TOTP helpers
    // ========================================================================

    /// Generates the current TOTP code for `secret`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if `secret`
    /// contains invalid base32 characters.
    pub fn totp_code(&self, secret: &str) -> Result<String, SeleniumBaseError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        generate_totp(secret, now)
    }

    /// Alias for `totp_code`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`totp_code`](Self::totp_code).
    pub fn mfa_code(&self, secret: &str) -> Result<String, SeleniumBaseError> {
        self.totp_code(secret)
    }

    /// Alias for `totp_code` (Google Authenticator uses standard TOTP).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`totp_code`](Self::totp_code).
    pub fn google_auth_code(&self, secret: &str) -> Result<String, SeleniumBaseError> {
        self.totp_code(secret)
    }

    /// Alias for `totp_code`: Python's `get_google_auth_password(totp_key)`
    /// is the same call as its `get_mfa_code`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`mfa_code`](Self::mfa_code).
    pub fn google_auth_password(&self, totp_key: &str) -> Result<String, SeleniumBaseError> {
        self.mfa_code(totp_key)
    }


    /// Generates a TOTP code for `secret`, types it into `css` and presses
    /// Enter, as Python's `enter_mfa_code(selector, totp_key)` does (it types
    /// the code followed by a newline).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`totp_code`](Self::totp_code) if `secret` is invalid, or the errors
    /// of [`type_text`](Self::type_text).
    pub async fn enter_totp_code(&mut self, selector: impl Into<Selector>, secret: &str,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        let code = self.totp_code(secret)?;
        self.type_text(css, &format!("{code}\n")).await
    }

    /// Alias for `enter_totp_code`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`enter_totp_code`](Self::enter_totp_code).
    pub async fn enter_mfa_code(&mut self, selector: impl Into<Selector>, secret: &str,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.enter_totp_code(css, secret).await
    }

    // ========================================================================
    // Cookie / saved session helpers
    // ========================================================================

    /// Adds multiple cookies from a map of name/value pairs.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if adding any cookie fails.
    pub async fn add_cookies(
        &mut self,
        cookies: &HashMap<String, String>,
    ) -> Result<(), SeleniumBaseError> {
        for (name, value) in cookies {
            self.session.add_cookie(&Cookie::new(name, value)).await?;
        }
        Ok(())
    }

    // ========================================================================
    // Download helpers
    // ========================================================================

    /// Returns the list of files in the browser's default download folder.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`] if reading the downloads directory or
    /// inspecting its entries fails.
    pub fn downloaded_files(
        &self,
    ) -> Result<Vec<PathBuf>, SeleniumBaseError> {
        let dir = default_download_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut files = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                files.push(entry.path());
            }
        }
        Ok(files)
    }

    /// Asserts that `filename` exists in the downloads folder, waiting up to
    /// the default timeout ([`set_timeout`](Self::set_timeout)) for a download
    /// that is still being written. Corresponds to Python's
    /// `assert_downloaded_file`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the file is not there
    /// when the timeout ends.
    pub async fn assert_downloaded_file(&self, filename: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        let path = crate::artifacts::confined_path(&default_download_dir(), &filename)?;
        let timeout = self.default_wait_secs();
        wait_for_file(&path, timeout).await.map_err(|_| {
            SeleniumBaseError::assertion_failed(format!(
                "Downloaded file '{}' was not found after {timeout}s",
                path.display()
            ))
        })?;
        let message = demo::bracketed_message("ASSERT DOWNLOADED FILE", &filename.as_ref().display().to_string());
        self.demo_assert_success(&message, None).await;
        Ok(())
    }

    /// Deletes `filename` from the downloads folder.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `filename` is not
    /// a plain file name, or [`ErrorKind::Io`] if deleting the file fails.
    pub fn delete_downloaded_file(&self, filename: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        let path = crate::artifacts::confined_path(&default_download_dir(), filename)?;
        if path.exists() {
            fs::remove_file(&path)?;
        }
        Ok(())
    }

    /// Downloads `url` by navigating to it in a new tab and waiting for the
    /// file, then returns to the tab it started in.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] naming the file if it has not
    /// arrived after the timeout; the first tab is current again either way.
    pub async fn download_file_in_browser(
        &mut self,
        url: &str,
        filename: impl AsRef<Path>,
        timeout_secs: u64,
    ) -> Result<PathBuf, SeleniumBaseError> { let original = self.current_window_handle().await?;
    self.session.switch_to_new_window().await?;
    self.open(url).await?;
    let expected = crate::artifacts::confined_path(&default_download_dir(), filename)?;
    let waited = wait_for_file(&expected, self.effective_timeout(timeout_secs)).await;
    let returned = self.session.switch_to_window(&original).await;
    waited?;
    returned?;
    Ok(expected) }
    
    /// The work of `download_file` and `save_file_as`: the file is saved as
    /// `new_name`, or under the last part of the URL's path.
    pub(crate) async fn run_download(
        &self,
        file_url: &str,
        new_name: Option<&str>,
        folder: Option<&Path>,
    ) -> Result<PathBuf, SeleniumBaseError> {
        let name = match new_name {
            Some(name) => name.to_owned(),
            None => crate::artifacts::download_file_name(file_url),
        };
        let folder = folder.map_or_else(default_download_dir, Path::to_path_buf);
        let path = crate::artifacts::confined_path(&folder, &name)?;
        let agent = self.user_agent().await?;
        let body = fetch_bytes(file_url, &agent).await?;
        tokio::fs::create_dir_all(&folder).await?;
        tokio::fs::write(&path, body).await?;
        Ok(path)
    }

    // ========================================================================
    // jQuery-style and JS helpers
    // ========================================================================

    /// Clicks every element matching `css` via JavaScript.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn jquery_click_all(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.record_selector("jquery_click_all", css, None);
        let script = format!(
            "document.querySelectorAll({}).forEach(el => el.click());",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Sets the value of every element matching `css` to `text`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn jquery_type(&mut self, selector: impl Into<Selector>, text: &str,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.record_selector("jquery_type", css, Some(text));
        let script = format!(
            "document.querySelectorAll({}).forEach(el => {{ el.value = {}; el.dispatchEvent(new Event('input')); el.dispatchEvent(new Event('change')); }});",
            quote(css.as_str()),
            quote(text)
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Updates the visible text of every element matching `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn jquery_update_text(&mut self, selector: impl Into<Selector>, text: &str,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.record_selector("jquery_update_text", css, Some(text));
        let script = format!(
            "document.querySelectorAll({}).forEach(el => el.textContent = {});",
            quote(css.as_str()),
            quote(text)
        );
        self.execute_script(&script).await?;
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Updates the value of every element matching `css` to `text`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn js_update_text(&mut self, selector: impl Into<Selector>, text: &str,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.record_selector("js_update_text", css, Some(text));
        let script = format!(
            "document.querySelectorAll({}).forEach(el => {{ if ('value' in el) el.value = {}; el.dispatchEvent(new Event('input')); el.dispatchEvent(new Event('change')); }});",
            quote(css.as_str()),
            quote(text)
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Alias for `execute_script`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn evaluate(&self, script: &str) -> Result<Value, SeleniumBaseError> {
        self.execute_script(script).await
    }

    /// Executes JavaScript and returns a default value on error.
    ///
    /// # Errors
    ///
    /// Currently never returns an error; script failures yield `Ok(default)`.
    pub async fn safe_execute_script(
        &self,
        script: &str,
        default: Value,
    ) -> Result<Value, SeleniumBaseError> {
        match self.execute_script(script).await {
            Ok(v) => Ok(v),
            Err(_) => Ok(default),
        }
    }

    /// Converts all links on the page to use the current origin.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn internalize_links(&mut self) -> Result<(), SeleniumBaseError> {
        self.execute_script(
            r#"
            document.querySelectorAll('a').forEach(a => {
                if (a.href && a.href.startsWith('http') && !a.href.startsWith(window.location.origin)) {
                    a.href = window.location.origin + '/external?url=' + encodeURIComponent(a.href);
                }
            });
            return true;
            "#,
        )
        .await?;
        Ok(())
    }

    // ========================================================================
    // Interaction with offsets
    // ========================================================================

    /// The work of `click_with_offset` and `double_click_with_offset`.
    pub(crate) async fn run_click_with_offset(&mut self, css: &Selector, offset: (f64, f64),
    double: bool,
    options: OffsetOptions,) -> Result<(), SeleniumBaseError> { let action = if double {
        "double_click_with_offset"
    } else {
        "click_with_offset"
    };
    self.click_at_offset(action, css, offset, double, options).await }

    /// The click of [`click_at_offset`](Self::click_at_offset) on a CDP session:
    /// `x` and `y` pixels from the centre of `element`, with real mouse events.
    async fn click_at_offset_cdp(
        &self,
        element: &Element,
        x: i64,
        y: i64,
        double: bool,
    ) -> Result<(), SeleniumBaseError> {
        let at = Self::cdp_offset_point(element, x, y).await?;
        let mouse = element
            .as_locator()
            .ok_or_else(|| SeleniumBaseError::unsupported("not a CDP element".to_owned()))?
            .page()
            .mouse();
        if double {
            mouse.double_click(at).await?;
        } else {
            mouse.click(at).await?;
        }
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// The drag of [`drag_and_drop_with_offset`](Self::drag_and_drop_with_offset)
    /// on a CDP session: from the centre of `element` by `x` and `y` pixels.
    async fn drag_by_offset_cdp(
        &self,
        element: &Element,
        x: i64,
        y: i64,
    ) -> Result<(), SeleniumBaseError> {
        let from = Self::cdp_offset_point(element, 0, 0).await?;
        let to = crate::sb_cdp::Point {
            x: from.x + x as f64,
            y: from.y + y as f64,
        };
        element
            .as_locator()
            .ok_or_else(|| SeleniumBaseError::unsupported("not a CDP element".to_owned()))?
            .page()
            .mouse()
            .drag(from, to)
            .await
    }

    /// The point `x` and `y` pixels from the centre of the CDP element
    /// `element`, in the window's viewport, after scrolling it into view.
    async fn cdp_offset_point(
        element: &Element,
        x: i64,
        y: i64,
    ) -> Result<crate::sb_cdp::Point, SeleniumBaseError> {
        let locator = element
            .as_locator()
            .ok_or_else(|| SeleniumBaseError::unsupported("not a CDP element".to_owned()))?;
        locator.scroll_into_view().await?;
        let rect = locator.viewport_rect().await?;
        Ok(crate::sb_cdp::Point {
            x: rect.x + rect.width / 2.0 + x as f64,
            y: rect.y + rect.height / 2.0 + y as f64,
        })
    }


    /// The click behind [`click_with_offset`](Self::click_with_offset) and
    /// [`double_click_with_offset`](Self::double_click_with_offset). It records
    /// `action` with the offset as `x, y`, or `x, y, center` for an offset from
    /// the centre, which is what the recorder's generators read.
    async fn click_at_offset(&mut self,
    action: &str, css: &Selector, (x, y): (f64, f64),
    double: bool,
    options: OffsetOptions,) -> Result<(), SeleniumBaseError> { if !x.is_finite() || !y.is_finite() {
        return Err(SeleniumBaseError::invalid_config(format!(
            "the offset must be numbers, got ({x}, {y})"
        )));
    }
    let selector = shadow_find::checked(css)?;
    let seconds = self.wait_secs(options.timeout);
    self.await_ready_within(css, Ready::Visible, seconds).await?;
    let center = options.center.unwrap_or(false);
    let (x, y) = (whole_pixels(x, center), whole_pixels(y, center));
    let offset = if center {
        format!("{x}, {y}, center")
    } else {
        format!("{x}, {y}")
    };
    self.record_selector(action, css, Some(&offset));
    self.demo_highlight(css).await?;
    let element = self.session.find(selector).await?;
    if options.scroll {
        // Python scrolls first: the offset is measured from the centre of the
        // part of the element in view, so an element below the fold or taller
        // than the window must be where the click lands before it is measured.
        element.scroll_into_view().await?;
    }
    let size = element.bounding_box().await?;
    if options
        .mark
        .unwrap_or_else(|| self.run_settings.demo_mode())
    {
        // Python's dot: two squares drawn on the 2D context of a canvas.
        let (dot_x, dot_y) = if center {
            (
                size.width / 2.0 + x as f64 - 3.0,
                size.height / 2.0 + y as f64 - 3.0,
            )
        } else {
            (x as f64 - 3.0, y as f64 - 3.0)
        };
        let script = format!(
            "var canvas = document.querySelector({}); \
             if (!canvas || !canvas.getContext) {{ return false; }} \
             var ctx = canvas.getContext('2d'); \
             ctx.fillStyle = '#F8F808'; ctx.fillRect({dot_x}, {dot_y}, 7, 7); \
             ctx.fillStyle = '#F80808'; ctx.fillRect({dot_x} + 1, {dot_y} + 1, 5, 5); \
             return true;",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
    }
    let (from_x, from_y) = offset_from_center((x, y), (size.width, size.height), center);
    let Some(raw) = element.as_webdriver_element() else {
                return self.click_at_offset_cdp(&element, from_x, from_y, double).await;
            };
            let chain = self
                .session
                .webdriver()?
                .action_chain()
                .move_to_element_with_offset(raw, from_x, from_y);
    let chain = if double {
        chain.double_click()
    } else {
        chain.click()
    };
    chain.perform().await?;
    self.demo_pause(PauseKind::Full).await;
    Ok(()) }

    /// The work of `drag_and_drop_with_offset`.
    pub(crate) async fn run_drag_by_offset(&mut self, css: &Selector, x: i64,
    y: i64,
    timeout: Option<Duration>,) -> Result<(), SeleniumBaseError> { let selector = shadow_find::checked(css)?;
    let seconds = self.wait_secs(timeout);
    self.await_ready_within(css, Ready::Visible, seconds).await?;
    self.record_selector("drag_and_drop_with_offset", css, None);
    self.demo_highlight(css).await?;
    let element = self.session.find(selector).await?;
    match element.as_webdriver_element() {
                Some(raw) => {
                    self.session
                        .webdriver()?
                        .action_chain()
                        .drag_and_drop_element_by_offset(raw, x, y)
                        .perform()
                        .await.map_err(SeleniumBaseError::from)?;
                }
                None => self.drag_by_offset_cdp(&element, x, y).await?,
            }
    self.demo_pause(PauseKind::Full).await;
    Ok(()) }

    /// Clicks a sequence of elements in order.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, [`ErrorKind::InvalidSelector`] or
    /// [`ErrorKind::ElementNotFound`] if any selector fails to
    /// match, or [`ErrorKind::ElementNotInteractable`],
    /// [`ErrorKind::StaleElement`],
    /// [`ErrorKind::WebDriver`], or
    /// [`ErrorKind::CdpDriver`] if clicking any element fails.
    pub async fn click_chain(&mut self, css_list: &[&str]) -> Result<(), SeleniumBaseError> {
            if self.session.pure_cdp_page().is_some() {
                // The DevTools engine has no action chain: each element is clicked in turn.
                for css in css_list {
                    let selector = shadow_find::checked(*css)?;
                    self.session.find(selector).await?.click().await?;
                }
                return Ok(());
            }
            let mut chain = self.session.webdriver()?.action_chain();
            for css in css_list {
                let selector = shadow_find::checked(*css)?;
                let element = self.session.find(selector).await?;
                let Some(raw) = element.as_webdriver_element() else {
                    continue;
                };
                chain = chain.move_to_element_center(raw).click();
            }
            chain.perform().await.map_err(SeleniumBaseError::from)
        }

    // ========================================================================
    // Wait helpers (additional variants)
    // ========================================================================

    /// Waits up to `timeout_secs` for any element from `css_list` to be present,
    /// and returns the first one found (in the order of `css_list`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] at once, without
    /// waiting, if a selector is empty. Returns
    /// [`ErrorKind::WaitTimeout`] naming the selectors if none matches
    /// after the timeout.
    pub async fn wait_for_any_of_elements_present(
        &self,
        css_list: &[&str],
        timeout_secs: u64,
    ) -> Result<Element, SeleniumBaseError> {
        let locators = css_list
            .iter()
            .map(|css| shadow_find::checked(*css))
            .collect::<Result<Vec<_>, _>>()?;
        poll_until_found(
            self.effective_timeout(timeout_secs),
            format!("None of the selectors [{}] was present", css_list.join(", ")),
            || async {
                for selector in &locators {
                    let found = self.session.find_all(selector.clone()).await?;
                    if let Some(element) = found.into_iter().next() {
                        return Ok(Polled::Found(element));
                    }
                }
                Ok(Polled::Pending { seen: None })
            },
        )
        .await
    }

    /// Waits up to `timeout_secs` for a link with exact `text`, and returns it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] naming the text if no such
    /// link appears.
    pub async fn wait_for_link_text(
        &self,
        text: &str,
        timeout_secs: u64,
    ) -> Result<Element, SeleniumBaseError> {
        poll_until_found(
            self.effective_timeout(timeout_secs),
            format!("Link text '{text}' was not present"),
            || async {
                let links = self.session.find_all(Selector::link_text(text)).await?;
                Ok(first_found(links))
            },
        )
        .await
    }

    /// Waits up to `timeout_secs` for a link containing `text`, and returns it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] naming the text if no such
    /// link appears.
    pub async fn wait_for_partial_link_text(
        &self,
        text: &str,
        timeout_secs: u64,
    ) -> Result<Element, SeleniumBaseError> {
        poll_until_found(
            self.effective_timeout(timeout_secs),
            format!("Partial link text '{text}' was not present"),
            || async {
                let links = self.session.find_all(Selector::partial_link_text(text)).await?;
                Ok(first_found(links))
            },
        )
        .await
    }

    /// Waits up to `timeout_secs` for the element at `selector` to be displayed with
    /// exactly `text` as its text. The same as
    /// [`wait_for_exact_text_visible`](Self::wait_for_exact_text_visible), as
    /// in Python, where `wait_for_exact_text(text, selector)` is its alias.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] naming the text if the
    /// element does not show it in time.
    pub async fn wait_for_exact_text(&self,
    text: &str, selector: impl Into<Selector>, timeout_secs: u64,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.wait_for_exact_text_visible(text, css, timeout_secs)
            .await
    }

    /// Waits up to `timeout_secs` for the page title to contain `substring`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] naming `substring` and the
    /// last title seen if the title never contains it.
    pub async fn wait_for_title(
        &mut self,
        substring: &str,
        timeout_secs: u64,
    ) -> Result<(), SeleniumBaseError> {
        poll_until_found(
            self.effective_timeout(timeout_secs),
            format!("Title did not contain '{substring}'"),
            || async {
                let title = self.session.current_title().await?;
                Ok(if title.contains(substring) {
                    Polled::Found(())
                } else {
                    Polled::Pending {
                        seen: Some(format!("last title: '{title}'")),
                    }
                })
            },
        )
        .await
    }

    // ========================================================================
    // Demo / design mode
    // ========================================================================

    /// Activates design mode, making the page content editable.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn activate_design_mode(&self) -> Result<(), SeleniumBaseError> {
        self.execute_script("document.designMode = 'on'; return true;")
            .await?;
        Ok(())
    }

    /// Deactivates design mode.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn deactivate_design_mode(&self) -> Result<(), SeleniumBaseError> {
        self.execute_script("document.designMode = 'off'; return true;")
            .await?;
        Ok(())
    }

    // ========================================================================
    // Data / logging helpers
    // ========================================================================

    /// Appends `data` to `filename` in the logs directory.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `filename` is not
    /// a plain file name, or [`ErrorKind::Io`] if creating the directory or
    /// writing the file fails.
    pub fn append_data_to_file(
        &self,
        data: &str,
        filename: impl AsRef<Path>,
    ) -> Result<(), SeleniumBaseError> {
        Self::append_data_in(&ensure_latest_logs_dir()?, data, filename)
    }

    /// Appends `data` and a newline to the file `filename` in `dir`.
    fn append_data_in(dir: &Path, data: &str, filename: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        use std::io::Write;
        let path = crate::artifacts::confined_path(dir, filename)?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        writeln!(file, "{data}")?;
        Ok(())
    }

    /// The name of the log file `save_data_to_logs` and `append_data_to_logs`
    /// write: `sb_` and the Unix time in seconds.
    fn timestamped_log_name() -> String {
        format!(
            "sb_{}.log",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
        )
    }

    /// Appends `data` to `sb_<seconds>.log` in the log folder of the running test.
    /// The folder is the one [`save_screenshot_to_logs`](Self::save_screenshot_to_logs)
    /// writes to.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`] if creating the log folder or writing the
    /// file fails.
    pub fn append_data_to_logs(&self, data: &str) -> Result<(), SeleniumBaseError> {
        Self::append_data_in(&self.test_logs_dir()?, data, Self::timestamped_log_name())
    }

    /// Saves `data` to `filename` in the logs directory (overwrites).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `filename` is not
    /// a plain file name, or [`ErrorKind::Io`] if creating the directory or
    /// writing the file fails.
    pub fn save_data_as(&self, data: &str, filename: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        Self::save_data_in(&ensure_latest_logs_dir()?, data, filename)
    }

    /// Writes `data` to the file `filename` in `dir`, replacing it.
    fn save_data_in(dir: &Path, data: &str, filename: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        let path = crate::artifacts::confined_path(dir, filename)?;
        fs::write(&path, data)?;
        Ok(())
    }

    /// Saves `data` to `sb_<seconds>.log` in the log folder of the running test.
    /// The folder is the one [`save_screenshot_to_logs`](Self::save_screenshot_to_logs)
    /// writes to.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`] if creating the log folder or writing the
    /// file fails.
    pub fn save_data_to_logs(&self, data: &str) -> Result<(), SeleniumBaseError> {
        Self::save_data_in(&self.test_logs_dir()?, data, Self::timestamped_log_name())
    }

    /// Returns the path to the latest logs directory.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`] if creating the logs directory fails.
    pub fn log_path(&self) -> Result<PathBuf, SeleniumBaseError> {
        ensure_latest_logs_dir()
    }

    /// Resolves the local filesystem directory where downloaded files are placed for this session.
    pub fn browser_downloads_folder(&self) -> PathBuf {
        default_download_dir()
    }

    /// The browser settings this test was built with, borrowed.
    pub fn browser_config(&self) -> &BrowserConfig {
            &self.config
        }

    // ========================================================================
    // More aliases
    // ========================================================================

    /// Alias for `context_click`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`context_click`](Self::context_click).
    pub async fn contextmenu_click(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.context_click(css).await
    }

    /// Alias for `double_click`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`double_click`](Self::double_click).
    pub async fn dblclick(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.double_click(css).await
    }

    /// Alias for `refresh`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`refresh`](Self::refresh).
    pub async fn refresh_page(&mut self) -> Result<(), SeleniumBaseError> {
        self.refresh().await
    }

    /// Alias for `current_url`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`current_url`](Self::current_url).
    pub async fn url(&self) -> Result<String, SeleniumBaseError> {
        self.current_url().await
    }

    /// Alias for `title`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`title`](Self::title).
    pub async fn page_title(&self) -> Result<String, SeleniumBaseError> {
        self.title().await
    }

    /// Alias for `text`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`text`](Self::text).
    pub async fn text_of_element(&mut self, selector: impl Into<Selector>) -> Result<String, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.text(css).await
    }
}

