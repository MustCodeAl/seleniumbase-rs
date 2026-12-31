// Included in `base_case.rs` (timeouts, multi-element waits, keyboard, and aliases).

#[derive(Clone, Copy, Debug)]
enum WebStorageArea {
    Local,
    Session,
}

impl WebStorageArea {
    const fn js_object(self) -> &'static str {
        match self {
            Self::Local => "window.localStorage",
            Self::Session => "window.sessionStorage",
        }
    }
}

impl BaseCase {
    /// Convert a simple XPath expression to an approximate CSS selector.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] when `xpath` is empty or uses a form that
    /// has no CSS equivalent here.
    pub fn convert_xpath_to_css(&self, xpath: &str) -> Result<String, SeleniumBaseError> {
        crate::base::selectors::xpath_to_css(xpath)
    }

    /// Fails the test once it has run for more than `limit`.
    ///
    /// The clock started when this test case was created. The limit is checked
    /// whenever the test opens a page, waits for the page to be ready or waits
    /// for an element, and the next of those fails with a
    /// [`ErrorKind::TestLifecycle`] error saying that the limit was
    /// exceeded. Waits are also cut short so that none outlasts the limit.
    /// [`Duration::ZERO`] removes the limit, as `0` does in Python.
    ///
    /// A test that never does one of those things is not interrupted; wrap
    /// the test in `tokio::time::timeout` for a hard stop.
    ///
    /// # Errors
    ///
    /// Never fails; the `Result` keeps the signature the method always had.
    pub fn set_time_limit(&mut self, limit: Duration) -> Result<(), SeleniumBaseError> {
        let active = (!limit.is_zero()).then_some(limit);
        self.time_limit = active;
        #[cfg(feature = "testing")]
        if let Some(deadline) = &self.deadline {
            deadline.set_limit(active);
        }
        Ok(())
    }

    /// Fails with a time-limit error if the test has run past its limit.
    fn check_time_limit(&self) -> Result<(), SeleniumBaseError> {
        match self.time_limit {
            Some(limit) if self.started.elapsed() > limit => {
                let plural = if limit.as_secs() == 1 { "" } else { "s" };
                Err(SeleniumBaseError::test_lifecycle(format!(
                    "This test has exceeded the time limit of {} second{plural}!",
                    limit.as_secs()
                )))
            }
            _ => Ok(()),
        }
    }

    /// Return whether a JavaScript alert is currently present.
    ///
    /// # Errors
    ///
    /// Never fails in practice: a missing alert, or a session that cannot be asked, gives
    /// `Ok(false)`.
    pub async fn is_alert_present(&self) -> Result<bool, SeleniumBaseError> {
        Ok(self.session.alert_text().await.is_ok())
    }

    /// Get the browser user agent string.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn user_agent(&self) -> Result<String, SeleniumBaseError> {
        match self.execute_script("return navigator.userAgent;").await? {
            Value::String(ua) => Ok(ua),
            _ => Ok(String::new()),
        }
    }

    /// Get the browser locale code: `navigator.language`, else the first of
    /// `navigator.languages`, as Python's `get_locale_code` does. The empty
    /// string if the browser reports neither; no locale is made up.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn locale_code(&self) -> Result<String, SeleniumBaseError> {
        match self
            .execute_script("return navigator.language || navigator.languages[0];")
            .await?
        {
            Value::String(locale) => Ok(locale),
            _ => Ok(String::new()),
        }
    }

    /// Return whether the element is clickable (visible and enabled).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] when `selector` cannot be used. An element
    /// that is not found gives `Ok(false)`, not an error.
    pub async fn is_element_clickable(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_element_clickable_inner(&selector.into()).await
    }

    async fn is_element_clickable_inner(&self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        match self.session.find(selector).await {
            Ok(elem) => {
                Ok(
                    Self::elem_is_visible(&elem, VisibilityOnError::Hidden, "is_element_clickable")
                        .await
                        && Self::elem_is_enabled(&elem, "is_element_clickable").await,
                )
            }
            Err(_) => Ok(false),
        }
    }

    /// Return whether the element is enabled.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] when `selector` cannot be used, and
    /// [`ErrorKind::ElementNotFound`] when no element matches it.
    pub async fn is_element_enabled(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_element_enabled_inner(&selector.into()).await
    }

    async fn is_element_enabled_inner(&self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.session.is_enabled(selector).await
    }

    /// `requested`, capped to the time the test has left if it has a time limit.
    fn effective_timeout(&self, requested: Duration) -> Duration {
        match self.time_limit {
            Some(limit) => requested.min(limit.saturating_sub(self.started.elapsed())),
            None => requested,
        }
    }

    /// How long a wait that has no explicit duration lasts: the default
    /// [`set_timeout`](Self::set_timeout) / [`set_default_timeout`](Self::set_default_timeout)
    /// (10s until changed), scaled by the run settings'
    /// [timeout multiplier](crate::RunSettingsBuilder::timeout_multiplier), then
    /// capped to any [time limit](Self::set_time_limit).
    fn default_wait(&self) -> Duration {
        self.effective_timeout(self.run_settings.scale_timeout(self.default_timeout))
    }

    /// The wait duration for an optional per-call `timeout`: the requested
    /// duration, or the case's default wait when none is given, both capped
    /// by `--time-limit`.
    pub(crate) fn wait_duration(&self, timeout: Option<Duration>) -> Duration {
        timeout.map_or_else(
            || self.default_wait(),
            |timeout| self.effective_timeout(timeout),
        )
    }

    /// Return whether `text` exactly matches the visible text of the element.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] when `selector` cannot be used. An element
    /// that is not found gives `Ok(false)`, not an error.
    pub async fn is_exact_text_visible(
        &self,
        text: &str,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_exact_text_visible_inner(text, &selector.into())
            .await
    }

    async fn is_exact_text_visible_inner(
        &self,
        text: &str,
        css: &Selector,
    ) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        match self.session.find(selector).await {
            Ok(elem) => Ok(Self::elem_is_visible(
                &elem,
                VisibilityOnError::Hidden,
                "is_exact_text_visible",
            )
            .await
                && Self::elem_text_or_log(&elem, "is_exact_text_visible")
                    .await
                    .trim()
                    == text.trim()),
            Err(_) => Ok(false),
        }
    }

    /// Return whether the element has any non-empty visible text.
    /// The text of an `<input>` or a `<textarea>` is its value, as in Python.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] when `selector` cannot be used. An element
    /// that is not found gives `Ok(false)`, not an error.
    pub async fn is_non_empty_text_visible(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_non_empty_text_visible_inner(&selector.into()).await
    }

    async fn is_non_empty_text_visible_inner(
        &self,
        css: &Selector,
    ) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        match self.session.find(selector).await {
            Ok(elem) => {
                let text = Self::elem_text_or_log(&elem, "is_non_empty_text_visible").await;
                Ok(Self::elem_is_visible(
                    &elem,
                    VisibilityOnError::Hidden,
                    "is_non_empty_text_visible",
                )
                .await
                    && !text.trim().is_empty())
            }
            Err(_) => Ok(false),
        }
    }

    /// Alias for `assert_element_absent`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`assert_element_absent`](Self::assert_element_absent).
    pub async fn assert_element_not_present(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.assert_element_absent(css).await
    }

    /// Asserts that every selector in `selectors` is in the DOM, waiting for
    /// each up to the default timeout.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`assert_element_present`](Self::assert_element_present) for the
    /// first selector that fails.
    pub async fn assert_elements_present(
        &self,
        selectors: impl IntoIterator<Item = impl Into<Selector>>,
    ) -> Result<(), SeleniumBaseError> {
        for css in selectors {
            self.assert_element_present(css).await?;
        }
        Ok(())
    }

    /// Wait until any of the provided selectors is visible, then return it as a string.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] when none of `selectors` is visible within
    /// `timeout`.
    pub async fn wait_for_any_of_elements_visible<I, S>(
        &self,
        selectors: I,
        timeout: Duration,
    ) -> Result<String, SeleniumBaseError>
    where
        I: IntoIterator<Item = S>,
        S: Into<Selector>,
    {
        let selectors: Vec<Selector> = selectors.into_iter().map(Into::into).collect();
        let timeout = self.effective_timeout(timeout);
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            for css in &selectors {
                if self.is_element_visible(css).await? {
                    return Ok(css.to_string());
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(SeleniumBaseError::wait_timeout(
                    "none of the selectors became visible".to_owned(),
                    Some(timeout),
                ));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Assert that at least one of the selectors is visible.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when none of `selectors` is visible.
    pub async fn assert_any_of_elements_visible<I, S>(
        &self,
        selectors: I,
    ) -> Result<(), SeleniumBaseError>
    where
        I: IntoIterator<Item = S>,
        S: Into<Selector>,
    {
        for css in selectors {
            if self.is_element_visible(css).await? {
                return Ok(());
            }
        }
        Err(SeleniumBaseError::assertion_failed(
            "none of the selectors is visible".to_owned(),
        ))
    }

    /// Returns the raw DOM `textContent` of the element, including hidden text and
    /// uncollapsed whitespace. Corresponds to Python's `get_text_content`.
    ///
    /// Unlike [`text`](Self::text) (which reads rendered text or input values),
    /// `text_content` reads the DOM `textContent` property directly.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] when `selector` cannot be used, and
    /// [`ErrorKind::ElementNotFound`] when no element matches it.
    pub async fn text_content(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<String, SeleniumBaseError> {
        self.text_content_inner(&selector.into()).await
    }

    async fn text_content_inner(&self, css: &Selector) -> Result<String, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let elem = self.session.find(selector).await?;
        Ok(elem.property("textContent").await?.unwrap_or_default())
    }

    /// Types `text` into the element at `selector`, one key at a time, so the page
    /// sees every key press. A trailing newline presses Enter instead of
    /// being typed. Corresponds to Python's `press_keys(selector, text)`.
    ///
    /// To press one named key such as `Escape` on whatever has focus, use
    /// [`press_key`](Self::press_key).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the element does not
    /// appear.
    pub async fn press_keys(
        &self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.press_keys_inner(&selector.into(), text).await
    }

    async fn press_keys_inner(&self, css: &Selector, text: &str) -> Result<(), SeleniumBaseError> {
        let element = self.await_element(css, Ready::Present).await?;
        self.demo_highlight(css).await?;
        let (body, enter) = split_trailing_enter(text);
        for key in body.chars() {
            element.send_keys(key.to_string()).await?;
        }
        if enter {
            element.press_enter().await?;
        }
        // Python pauses in full after a typed Enter, which sends the page on.
        self.demo_pause(if enter {
            PauseKind::Full
        } else {
            PauseKind::Short
        })
        .await;
        Ok(())
    }

    /// [`press_key`](Self::press_key) on a direct CDP attachment: the key goes
    /// to the page's keyboard as a real key event.
    async fn press_cdp_key(page: &crate::sb_cdp::Page, key: Key) -> Result<(), SeleniumBaseError> {
        use crate::sb_cdp::Key as DevToolsKey;
        let keyboard = page.keyboard();
        match key {
            Key::Enter | Key::Return => keyboard.press(DevToolsKey::Enter).await,
            Key::Tab => keyboard.press(DevToolsKey::Tab).await,
            Key::Escape => keyboard.press(DevToolsKey::Escape).await,
            Key::Up => keyboard.press(DevToolsKey::ArrowUp).await,
            Key::Down => keyboard.press(DevToolsKey::ArrowDown).await,
            Key::Left => keyboard.press(DevToolsKey::ArrowLeft).await,
            Key::Right => keyboard.press(DevToolsKey::ArrowRight).await,
            Key::Space => keyboard.type_char(' ').await,
            other => Err(SeleniumBaseError::unsupported(format!(
                "press_key cannot press {other:?} on a direct CDP attachment: use \
                 `locator.press(sb_cdp::Key::..)` for the keys of the DevTools engine"
            ))),
        }
    }

    /// Presses one named key on the element that has focus: `enter`,
    /// `return`, `tab`, `escape` (or `esc`), `space`, `up`, `down`, `left` or
    /// `right`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] for any other name.
    pub async fn press_key(&self, key_name: &str) -> Result<(), SeleniumBaseError> {
        let key = match key_name.to_ascii_lowercase().as_str() {
            "enter" => Key::Enter,
            "return" => Key::Return,
            "tab" => Key::Tab,
            "escape" => Key::Escape,
            "esc" => Key::Escape,
            "space" => Key::Space,
            "up" => Key::Up,
            "down" => Key::Down,
            "left" => Key::Left,
            "right" => Key::Right,
            _ => {
                return Err(SeleniumBaseError::invalid_selector(format!(
                    "unknown key '{key_name}'"
                )));
            }
        };
        if let Some(page) = self.session.pure_cdp_page() {
            return Self::press_cdp_key(&page, key).await;
        }
        self.session
            .webdriver()?
            .action_chain()
            .send_keys(key.value().to_string())
            .perform()
            .await?;
        Ok(())
    }

    // --- Storage helpers (shared across localStorage and sessionStorage) ---

    async fn set_web_storage_item(
        &self,
        area: WebStorageArea,
        key: &str,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        let storage = area.js_object();
        let script = format!("{storage}.setItem({}, {});", quote(key), quote(value));
        self.execute_script(&script).await?;
        Ok(())
    }

    async fn web_storage_item(
        &self,
        area: WebStorageArea,
        key: &str,
    ) -> Result<Value, SeleniumBaseError> {
        let storage = area.js_object();
        let script = format!("return {storage}.getItem({});", quote(key));
        self.execute_script(&script).await
    }

    async fn remove_web_storage_item(
        &self,
        area: WebStorageArea,
        key: &str,
    ) -> Result<(), SeleniumBaseError> {
        let storage = area.js_object();
        let script = format!("{storage}.removeItem({});", quote(key));
        self.execute_script(&script).await?;
        Ok(())
    }

    async fn clear_web_storage(&self, area: WebStorageArea) -> Result<(), SeleniumBaseError> {
        let storage = area.js_object();
        self.execute_script(&format!("{storage}.clear();")).await?;
        Ok(())
    }

    async fn web_storage_keys(&self, area: WebStorageArea) -> Result<Vec<String>, SeleniumBaseError> {
        let storage = area.js_object();
        match self
            .execute_script(&format!("return Object.keys({storage});"))
            .await?
        {
            Value::Array(arr) => Ok(arr
                .into_iter()
                .filter_map(|v| v.as_str().map(|s| s.to_owned()))
                .collect()),
            _ => Ok(Vec::new()),
        }
    }

    async fn web_storage_items(
        &self,
        area: WebStorageArea,
    ) -> Result<std::collections::BTreeMap<String, String>, SeleniumBaseError> {
        let storage = area.js_object();
        let script = format!(
            "const items = {{}}; for (let i = 0; i < {storage}.length; i++) {{ \
             const k = {storage}.key(i); items[k] = {storage}.getItem(k); }} return items;"
        );
        match self.execute_script(&script).await? {
            Value::Object(map) => Ok(map
                .into_iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_owned())))
                .collect()),
            _ => Ok(std::collections::BTreeMap::new()),
        }
    }

    /// Stores `value` under `key` in the page's `sessionStorage`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn set_session_storage_item(
        &self,
        key: &str,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.set_web_storage_item(WebStorageArea::Session, key, value)
            .await
    }

    /// The value stored under `key` in the page's `sessionStorage` (`null` when it is missing).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn session_storage_item(&self, key: &str) -> Result<Value, SeleniumBaseError> {
        self.web_storage_item(WebStorageArea::Session, key).await
    }

    /// Removes `key` from the page's `sessionStorage`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn remove_session_storage_item(&self, key: &str) -> Result<(), SeleniumBaseError> {
        self.remove_web_storage_item(WebStorageArea::Session, key)
            .await
    }

    /// Removes every item from the page's `sessionStorage`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn clear_session_storage(&self) -> Result<(), SeleniumBaseError> {
        self.clear_web_storage(WebStorageArea::Session).await
    }

    /// The keys in the page's `sessionStorage`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn session_storage_keys(&self) -> Result<Vec<String>, SeleniumBaseError> {
        self.web_storage_keys(WebStorageArea::Session).await
    }

    /// Every key of the page's `sessionStorage` with its value, ordered by key.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn session_storage_items(
        &self,
    ) -> Result<std::collections::BTreeMap<String, String>, SeleniumBaseError> {
        self.web_storage_items(WebStorageArea::Session).await
    }

    /// The keys in the page's `localStorage`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn local_storage_keys(&self) -> Result<Vec<String>, SeleniumBaseError> {
        self.web_storage_keys(WebStorageArea::Local).await
    }

    /// Every key of the page's `localStorage` with its value, ordered by key.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn local_storage_items(
        &self,
    ) -> Result<std::collections::BTreeMap<String, String>, SeleniumBaseError> {
        self.web_storage_items(WebStorageArea::Local).await
    }

    // --- Navigation aliases ---

    /// Alias of `open` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open`](Self::open).
    pub async fn get(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open(url).await
    }

    /// Alias of `open` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open`](Self::open).
    pub async fn goto(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open(url).await
    }

    /// Alias of `open` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open`](Self::open).
    pub async fn go_to(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open(url).await
    }

    /// Alias of `open` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open`](Self::open).
    pub async fn open_url(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open(url).await
    }

    /// Alias of `open` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open`](Self::open).
    pub async fn visit(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open(url).await
    }

    /// Alias of `open` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open`](Self::open).
    pub async fn visit_url(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open(url).await
    }

    /// Alias of `refresh` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`refresh`](Self::refresh).
    pub async fn reload(&mut self) -> Result<(), SeleniumBaseError> {
        self.refresh().await
    }

    /// Alias of `refresh` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`refresh`](Self::refresh).
    pub async fn reload_page(&mut self) -> Result<(), SeleniumBaseError> {
        self.refresh().await
    }

    /// Open `url` only if the current URL is not already `url`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] when `url` is empty, looks like a path or
    /// names a scheme that cannot be opened, and the errors of [`open`](Self::open) when the
    /// page has to be opened.
    pub async fn open_if_not_url(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        let normalized = crate::base::urls::normalize_page_url(url)?;
        let started = tokio::time::Instant::now();
        loop {
            if self
                .current_url()
                .await
                .is_ok_and(|curr| crate::base::urls::is_same_page_url(&curr, &normalized))
            {
                return Ok(());
            }
            // If a previous action opened a new tab, check whether another open window is at the URL
            if let Ok(driver) = self.session.webdriver()
                && let Ok(handles) = driver.windows().await
            {
                for handle in handles {
                    let matches_window = async {
                        if let Err(error) = driver.switch_to_window(handle).await {
                            tracing::debug!(%error, "open_if_not_url could not switch window");
                            return false;
                        }
                        match driver.current_url().await {
                            Ok(u) => crate::base::urls::is_same_page_url(u.as_str(), &normalized),
                            Err(error) => {
                                tracing::debug!(%error, "open_if_not_url could not read window URL");
                                false
                            }
                        }
                    };
                    if matches_window.await {
                        return Ok(());
                    }
                }
            }
            if started.elapsed() >= std::time::Duration::from_millis(1500) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        self.open(&normalized).await?;
        Ok(())
    }

    /// Alias of `open_if_not_url` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open_if_not_url`](Self::open_if_not_url).
    pub async fn goto_if_not_url(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open_if_not_url(url).await
    }

    // --- Input aliases ---

    /// Alias of `type_text` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`type_text`](Self::type_text).
    pub async fn input(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.type_text(css, text).await
    }

    /// Alias of `type_text` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`type_text`](Self::type_text).
    pub async fn fill(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.type_text(css, text).await
    }

    /// Alias of `type_text` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`type_text`](Self::type_text).
    pub async fn write(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.type_text(css, text).await
    }

    /// Alias of `select_option_by_text` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`select_option_by_text`](Self::select_option_by_text).
    pub async fn select(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.select_option_by_text(css, text).await
    }

    /// Alias of `context_click` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`context_click`](Self::context_click).
    pub async fn right_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.context_click(css).await
    }

    /// Alias to find an element that can be used for further chaining.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`find_element`](Self::find_element).
    pub async fn element(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<Element, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.find_element(css).await
    }

    /// Alias for `wait_for_element_visible`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`wait_for_element_visible`](Self::wait_for_element_visible).
    pub async fn wait_for_selector(
        &self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.wait_for_element_visible(css, timeout).await
    }

    /// Waits up to `timeout` for `css` to be in the DOM. The same as
    /// [`wait_for_element_present`](Self::wait_for_element_present), as in
    /// Python.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`wait_for_element_present`](Self::wait_for_element_present).
    pub async fn wait_for_query_selector(
        &self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.wait_for_element_present(css, timeout).await
    }
}

