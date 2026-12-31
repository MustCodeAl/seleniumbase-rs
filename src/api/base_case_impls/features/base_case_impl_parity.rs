// Helpers that complete the BaseCase surface of the Python framework.

/// What an action needs from its element before it can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ready {
    /// The element exists in the page.
    Present,
    /// The element exists and is displayed.
    Visible,
    /// The element is displayed and enabled.
    Clickable,
}

/// `<base>/saved_cookies/<file name>`: the file Python's cookie helpers use
/// for the cookies called `name`.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`] if `name` is not usable; see
/// [`crate::artifacts::saved_cookies_file_name`].
fn saved_cookies_path(base: &Path, name: &str) -> Result<PathBuf, SeleniumBaseError> {
    Ok(base
        .join(crate::artifacts::SAVED_COOKIES_FOLDER)
        .join(crate::artifacts::saved_cookies_file_name(name)?))
}

/// The JSON in the cookie file `path`.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`] if the file cannot be read or
/// is not JSON.
fn read_saved_cookies(path: &Path) -> Result<Value, SeleniumBaseError> {
    let text = std::fs::read_to_string(path).map_err(|e| { SeleniumBaseError::invalid_config(format!(
            "Failed to read the cookies in {}: {e:#}",
            path.display()
        )).with_source(e) })?;
    serde_json::from_str(text.trim()).map_err(|e| { SeleniumBaseError::invalid_config(format!(
            "{} does not hold cookies as JSON: {e:#}",
            path.display()
        )).with_source(e) })
}

/// The host of `origin` (`scheme://host[:port]`) without its port: a cookie's
/// domain names a host, and a browser driver refuses one that carries a port.
fn host_of_origin(origin: &str) -> &str {
    let authority = origin.rsplit("://").next().unwrap_or(origin);
    match authority.strip_prefix('[') {
        // `[::1]:8080` is the address `::1` in brackets, then the port.
        Some(_) => authority.split_inclusive(']').next().unwrap_or(authority),
        None => authority.split(':').next().unwrap_or(authority),
    }
}

/// Makes a saved cookie fit the page `origin` and `expiry`, as Python's
/// `load_cookies` does: a domain that is not part of the origin becomes the
/// origin's host, and the expiry is dropped, kept or set from `now` (seconds
/// since the epoch).
fn prepare_cookie(cookie: &mut Cookie, origin: &str, expiry: CookieExpiry, now: i64) {
    if !cookie.domain.is_empty() && !origin.contains(cookie.domain.as_str()) {
        cookie.domain = host_of_origin(origin).to_owned();
    }
    cookie.expires = match expiry {
        CookieExpiry::Session | CookieExpiry::Minutes(0) => None,
        CookieExpiry::Day => Some((now + 86_400) as f64),
        CookieExpiry::Saved => cookie.expires,
        CookieExpiry::Minutes(minutes) => Some((now + i64::from(minutes) * 60) as f64),
    };
}

/// The cookie in one entry of a saved cookie file: the W3C cookie object that Python
/// SeleniumBase writes.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`] naming `path` if the entry is not an object
/// with a string `name` and `value`, or holds a field that is not a cookie's.
fn saved_cookie(entry: Value, path: &Path) -> Result<Cookie, SeleniumBaseError> {
    if !entry.is_object() {
        return Err(SeleniumBaseError::invalid_config(format!(
            "{} holds a cookie that is not an object",
            path.display()
        )));
    }
    serde_json::from_value(entry).map_err(|e| { SeleniumBaseError::invalid_config(format!(
            "{} holds a cookie that cannot be used: {e:#}",
            path.display()
        )).with_source(e) })
}

/// The time now, in whole seconds since the Unix epoch.
fn unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

impl std::fmt::Display for Ready {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Present => "present",
            Self::Visible => "visible",
            Self::Clickable => "clickable",
        })
    }
}

impl BaseCase {
    /// Waits, polling, until `css` is ready for an action, for up to the
    /// configured timeout ([`set_timeout`](Self::set_timeout), 10 seconds by
    /// default).
    ///
    /// Actions call this first so they do not race a page that is still
    /// rendering. A WebDriver-wide implicit wait is deliberately not used: it
    /// would also make every "is it absent?" check wait the full time.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] naming the selector and the
    /// state it never reached.
    async fn await_ready(&self, css: &Selector, ready: Ready) -> Result<(), SeleniumBaseError> {
        self.await_ready_within(css, ready, self.default_wait())
            .await
    }

    /// [`await_element_within`](Self::await_element_within) using the case's
    /// default timeout.
    async fn await_element(
        &self,
        css: &Selector,
        ready: Ready,
    ) -> Result<crate::browser::element::Element, SeleniumBaseError> {
        self.await_element_within(css, ready, self.default_wait())
            .await
    }

    /// [`await_ready`](Self::await_ready) for up to `timeout`, for the
    /// calls that take a timeout of their own.
    async fn await_ready_within(
        &self,
        css: &Selector,
        ready: Ready,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.await_element_within(css, ready, timeout)
            .await
            .map(drop)
    }

    /// Waits for `css` to reach `ready` within `timeout` and returns
    /// the located [`Element`] so the caller can act on it directly without a
    /// redundant `POST /element` lookup.
    async fn await_element_within(
        &self,
        css: &Selector,
        ready: Ready,
        timeout: Duration,
    ) -> Result<crate::browser::element::Element, SeleniumBaseError> {
        self.check_time_limit()?;
        let selector = shadow_find::checked(css)?;
        let reached = match ready {
            Ready::Present => self.session.wait_for_element(selector, timeout).await,
            Ready::Visible => {
                self.session
                    .wait_for_element_visible(selector, timeout)
                    .await
            }
            Ready::Clickable => {
                self.session
                    .wait_for_element_clickable(selector, timeout)
                    .await
            }
        };
        reached.map_err(|error| {
            SeleniumBaseError::wait_timeout(format!("'{css}' to be {ready}"), Some(timeout))
                .with_source(error)
        })
    }

    /// Replaces an input's content with `text` in one step, with no per-key
    /// events. A trailing newline presses Enter. Corresponds to Python's
    /// `fast_type`; use [`type_text`](Self::type_text) where the page listens
    /// for key presses.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`] if the element is missing.
    pub async fn fast_type(&mut self, selector: impl Into<Selector>, text: &str) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        let (body, enter) = match text.strip_suffix('\n') {
            Some(body) => (body, true),
            None => (text, false),
        };
        self.set_value(css, body).await?;
        if enter {
            self.send_keys(css, "\n").await?;
        }
        Ok(())
    }

    /// Clicks the element with a script, only if it is visible. Does nothing
    /// otherwise. Corresponds to Python's `js_click_if_visible`.
    ///
    /// # Errors
    ///
    /// Returns an error if the page script fails.
    pub async fn js_click_if_visible(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        if self.is_element_visible(css).await? {
            self.js_click(css).await?;
        }
        Ok(())
    }

    /// The element's rectangle in screen coordinates, as a desktop automation
    /// tool such as `enigo` needs it. Corresponds to Python's
    /// `get_gui_element_rect`.
    ///
    /// The browser's toolbar height is estimated from the window's outer and
    /// inner sizes, so the result is exact for a normal window and approximate
    /// when the toolbar and a docked panel are both open.
    ///
    /// # Errors
    ///
    /// Returns an error if the element is missing or the page script fails.
    pub async fn gui_element_rect(&mut self, selector: impl Into<Selector>) -> Result<crate::sb_cdp::Rect, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        let element = self.find_element(css).await?;
        let rect = element.bounding_box().await?;
        let metrics = self
            .execute_script(&format!("return {};", crate::base::geometry::WINDOW_METRICS_SCRIPT))
            .await?;
        let metrics: [f64; 6] = serde_json::from_value(metrics)?;
        Ok(crate::base::geometry::screen_rect(rect, metrics))
    }

    /// The centre of the element in screen coordinates. Corresponds to
    /// Python's `get_gui_element_center`; see
    /// [`gui_element_rect`](Self::gui_element_rect).
    ///
    /// # Errors
    ///
    /// See [`gui_element_rect`](Self::gui_element_rect).
    pub async fn gui_element_center(&mut self, selector: impl Into<Selector>) -> Result<crate::sb_cdp::Point, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        let rect = self.gui_element_rect(css).await?;
        Ok(crate::sb_cdp::Point {
            x: rect.x + rect.width / 2.0,
            y: rect.y + rect.height / 2.0,
        })
    }

    /// Escapes `code` so it can sit inside a single-quoted JavaScript string.
    /// Corresponds to Python's `jq_format`.
    #[must_use]
    pub fn jq_format(code: &str) -> String {
        js_escape(code)
    }

    /// Shows `message` in the page using Messenger and optionally pauses.
    pub(crate) async fn show_messenger_message(
        &self,
        message: &str,
        duration: Option<Duration>,
        pause: bool,
        style: MessageStyle,
    ) {
        let shown = self.message_time(duration);
        let options = MessageOptions {
            duration: shown,
            pause,
            style,
        };
        if !self.post_with_messenger(message, &options).await {
            tracing::info!("{}", fallback_line(style, message));
        }
        if pause {
            tokio::time::sleep(shown + MESSAGE_SETTLE).await;
        }
    }

    /// Posts `markup` with Messenger as Python's `post_message` does: try
    /// at once; if that fails, load Messenger, give it its starting theme and
    /// try again. False when the message could not be shown.
    async fn post_with_messenger(&self, markup: &str, options: &MessageOptions) -> bool {
        let script = format!("return {};", post_markup_script(markup, options));
        if self.messenger_posted(&script).await {
            return true;
        }
        if self.activate_messenger().await.is_err() {
            return false;
        }
        if self
            .apply_messenger_settings(self.messenger_defaults())
            .await
            .is_err()
        {
            return false;
        }
        self.messenger_posted(&script).await
    }

    /// Runs a script that answers true when Messenger took the message.
    async fn messenger_posted(&self, script: &str) -> bool {
        self.execute_script(script)
            .await
            .is_ok_and(|answer| answer.as_bool() == Some(true))
    }

    /// The theme and place Messenger starts with when a message loads it: the
    /// future theme at the bottom right, but at the top centre in a mobile
    /// emulator (Python's `set_messenger_theme` defaults).
    fn messenger_defaults(&self) -> MessengerSettings {
        let location = if self.config.browser.mobile {
            MessengerLocation::TopCenter
        } else {
            MessengerLocation::BottomRight
        };
        MessengerSettings {
            location,
            ..MessengerSettings::default()
        }
    }

    /// Saves the page's HTML as `name` in the log folder of the running test and returns its
    /// path. Only the last path part of `name` is used. Corresponds to
    /// Python's `save_as_html_to_logs`. The folder is the one
    /// [`save_screenshot_to_logs`](Self::save_screenshot_to_logs) writes to.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be written.
    pub async fn save_as_html_to_logs(&self, name: &str) -> Result<PathBuf, SeleniumBaseError> {
        let file = Path::new(name).file_name().ok_or_else(|| {
            SeleniumBaseError::invalid_config(format!("{name:?} is not a usable file name"))
        })?;
        let path = self.test_logs_dir_async().await?.join(file);
        self.save_page_source_to_path(&path).await?;
        Ok(path)
    }

    /// Saves a screenshot to the log folder of the running test (as
    /// [`save_screenshot_to_logs`](Self::save_screenshot_to_logs) does) for a
    /// failed test's report.
    /// Corresponds to Python's `save_teardown_screenshot`.
    ///
    /// # Errors
    ///
    /// Returns an error if the screenshot cannot be taken or written.
    pub async fn save_teardown_screenshot(&self) -> Result<PathBuf, SeleniumBaseError> {
        let path = artifact_path(
            &self.test_logs_dir_async().await?,
            "teardown_screenshot",
            "png",
        );
        self.save_screenshot_to_path(&path).await?;
        Ok(path)
    }

    /// Makes the browser this case started with the active one, however many
    /// others it has opened since and however often this is called. The
    /// browser that was active stays open. Corresponds to Python's
    /// `switch_to_default_driver`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if the default browser has
    /// been quit.
    pub async fn switch_to_default_driver(&mut self) -> Result<(), SeleniumBaseError> {
        self.switch_to_driver(DriverId::DEFAULT).await
    }

    /// Waits until the page has no AngularJS requests in flight. Returns at
    /// once on a page that does not use AngularJS. Corresponds to Python's
    /// `wait_for_angularjs`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if requests are still
    /// pending after `timeout`.
    pub async fn wait_for_angularjs(&self, timeout: Duration) -> Result<(), SeleniumBaseError> {
        const SCRIPT: &str = "if (typeof angular === 'undefined') return true; \
            const injector = angular.element(document.body).injector(); \
            return !injector || injector.get('$http').pendingRequests.length === 0;";
        let timeout = self.effective_timeout(timeout);
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if self.execute_script(SCRIPT).await?.as_bool().unwrap_or(true) {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(SeleniumBaseError::wait_timeout(
                    "AngularJS requests to finish",
                    Some(timeout),
                ));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Reads the cookies saved in `saved_cookies/<name>.txt` (the file
    /// [`save_cookies`](Self::save_cookies) wrote) without adding them to the
    /// browser. Corresponds to Python's `get_saved_cookies(name)`.
    ///
    /// Use [`saved_cookies_in`](Self::saved_cookies_in) to pass the base
    /// directory explicitly instead of reading the process working directory.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `name` is not a usable
    /// file name or the file is missing or is not JSON.
    pub fn saved_cookies(&self, name: &str) -> Result<serde_json::Value, SeleniumBaseError> {
        self.saved_cookies_in(std::env::current_dir()?, name)
    }

    /// Reads the cookies saved in `<base_dir>/saved_cookies/<name>.txt` without
    /// adding them to the browser or reading the process working directory.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `name` is not a usable
    /// file name or the file is missing or is not JSON.
    pub fn saved_cookies_in(
        &self,
        base_dir: impl AsRef<Path>,
        name: &str,
    ) -> Result<serde_json::Value, SeleniumBaseError> {
        read_saved_cookies(&saved_cookies_path(base_dir.as_ref(), name)?)
    }

    /// Deletes `saved_cookies/<name>.txt`, if it is there. Corresponds to
    /// Python's `delete_saved_cookies(name)`; it does not delete the cookies
    /// from the browser.
    ///
    /// Use [`delete_saved_cookies_in`](Self::delete_saved_cookies_in) to pass
    /// the base directory explicitly instead of reading the process working
    /// directory.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `name` is not a usable
    /// file name, and the I/O error if the file exists but cannot be removed.
    pub async fn delete_saved_cookies(&self, name: &str) -> Result<(), SeleniumBaseError> {
        self.delete_saved_cookies_in(std::env::current_dir()?, name)
            .await
    }

    /// Deletes `<base_dir>/saved_cookies/<name>.txt`, if it is there, without
    /// reading the process working directory.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `name` is not a usable
    /// file name, and the I/O error if the file exists but cannot be removed.
    pub async fn delete_saved_cookies_in(
        &self,
        base_dir: impl AsRef<Path>,
        name: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.delete_saved_cookies_in_inner(base_dir.as_ref(), name)
            .await
    }

    async fn delete_saved_cookies_in_inner(
        &self,
        base_dir: &Path,
        name: &str,
    ) -> Result<(), SeleniumBaseError> {
        let path = saved_cookies_path(base_dir, name)?;
        match tokio::fs::remove_file(&path).await {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    /// Types text into an input field (clearing it first).
    /// Alias for [`type_text`](Self::type_text) matching Python SeleniumBase `type(selector, text)`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`type_text`](Self::type_text).
    pub async fn r#type(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.type_text(selector, text).await
    }

    /// Opens a URL in UC (undetected) mode.
    /// Alias for [`open`](Self::open) matching Python SeleniumBase `uc_open(url)`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open`](Self::open).
    pub async fn uc_open(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open(url).await
    }

    /// Opens a URL in a new tab in UC (undetected) mode.
    /// Alias for [`open_new_tab_url`](Self::open_new_tab_url) matching Python SeleniumBase `uc_open_with_tab(url)`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open_new_tab_url`](Self::open_new_tab_url).
    pub async fn uc_open_with_tab(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open_new_tab_url(url).await
    }

    /// Skips the test with a message.
    /// Alias for [`skip_test`](Self::skip_test) matching Python SeleniumBase `skip(reason)`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`skip_test`](Self::skip_test).
    pub fn skip(&self, reason: &str) -> Result<(), SeleniumBaseError> {
        self.skip_test(reason)
    }
}

#[cfg(test)]
mod parity_tests {
    use super::*;


    #[test]
    fn a_wait_names_the_state_in_the_timeout_message() {
        assert_eq!(Ready::Present.to_string(), "present");
        assert_eq!(Ready::Visible.to_string(), "visible");
        assert_eq!(Ready::Clickable.to_string(), "clickable");
        let message = SeleniumBaseError::wait_timeout(
            format!("'#go' to be {}", Ready::Clickable),
            Some(Duration::from_secs(10)),
        )
        .to_string();
        assert!(message.contains("#go") && message.contains("clickable"), "{message}");
    }

    #[test]
    fn jq_format_escapes_what_would_end_a_quoted_script_string() {
        assert_eq!(BaseCase::jq_format("it's\na\\b"), "it\\'s\\na\\\\b");
    }

    #[test]
    fn saved_cookies_are_read_back_without_a_browser() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = dir.path().join("cookies.txt");
        std::fs::write(&path, "  [{\"name\":\"sid\",\"value\":\"abc\"}]\n").expect("write test file");

        let cookies = read_saved_cookies(&path).expect("read saved cookies should succeed");

        assert_eq!(cookies[0]["name"], "sid");
        assert_eq!(cookies[0]["value"], "abc");
    }

    #[test]
    fn a_missing_or_malformed_cookie_file_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let missing = dir.path().join("missing.txt");
        assert!(matches!(read_saved_cookies(&missing).map_err(SeleniumBaseError::into_kind), Err(ErrorKind::InvalidConfig(m)) if m.contains("missing.txt")));

        let bad = dir.path().join("bad.txt");
        std::fs::write(&bad, "not json").expect("write test file");
        assert!(matches!(read_saved_cookies(&bad).map_err(SeleniumBaseError::into_kind), Err(ErrorKind::InvalidConfig(m)) if m.contains("bad.txt")));
    }

    #[test]
    fn cookie_files_live_in_saved_cookies_under_the_last_part_of_the_name() {
        // Python's rule: keep the last path part and add `.txt` if missing.
        let base = Path::new("work");
        let file = |name: &str| saved_cookies_path(base, name).expect("saved cookies path should succeed");
        let expected = base.join("saved_cookies").join("passwd.txt");
        assert_eq!(file("../../etc/passwd"), expected);
        assert_eq!(file("passwd.txt"), expected);
        assert_eq!(file(r"C:\\evil\\passwd"), expected);
        assert_eq!(
            file("cookies"),
            base.join("saved_cookies").join("cookies.txt")
        );
        for bad in ["", "a/", r"a\\", "..", "."] {
            assert!(matches!(saved_cookies_path(base, bad).map_err(SeleniumBaseError::into_kind), Err(ErrorKind::InvalidConfig(_)) ),
            "{bad:?}");
        }
    }

    fn cookie() -> Cookie {
        Cookie::new("sid", "abc")
            .domain(".example.test")
            .expires(4_102_444_800.0)
    }

    #[test]
    fn a_cookie_of_another_domain_gets_the_domain_of_the_page() {
        let mut foreign = cookie();
        prepare_cookie(
            &mut foreign,
            "https://www.other.test:8443",
            CookieExpiry::Saved,
            0,
        );
        // The port is not part of a cookie's domain.
        assert_eq!(foreign.domain, "www.other.test");
        // A domain the origin contains is left alone.
        let mut same = cookie();
        prepare_cookie(&mut same, "https://www.example.test", CookieExpiry::Saved, 0);
        assert_eq!(same.domain, ".example.test");
        // A cookie with no domain gets none.
        let mut bare = Cookie::new("sid", "abc");
        prepare_cookie(&mut bare, "https://www.other.test", CookieExpiry::Saved, 0);
        assert_eq!(bare.domain, "");
    }

    #[test]
    fn the_domain_of_an_origin_has_no_port() {
        assert_eq!(host_of_origin("https://www.example.test"), "www.example.test");
        assert_eq!(host_of_origin("http://localhost:8000"), "localhost");
        assert_eq!(host_of_origin("http://127.0.0.1:9"), "127.0.0.1");
        assert_eq!(host_of_origin("http://[::1]:8080"), "[::1]");
        assert_eq!(host_of_origin("example.test"), "example.test");
    }

    #[test]
    fn the_expiry_is_dropped_kept_or_set_as_python_does() {
        let origin = "https://www.example.test";
        let after = |expiry| {
            let mut cookie = cookie();
            prepare_cookie(&mut cookie, origin, expiry, 1_000);
            cookie.expires
        };
        assert_eq!(after(CookieExpiry::default()), None, "dropped by default");
        assert_eq!(after(CookieExpiry::Session), None);
        assert_eq!(after(CookieExpiry::Minutes(0)), None);
        assert_eq!(after(CookieExpiry::Saved), Some(4_102_444_800.0));
        assert_eq!(after(CookieExpiry::Day), Some(1_000.0 + 86_400.0));
        assert_eq!(after(CookieExpiry::Minutes(5)), Some(1_000.0 + 300.0));
        // A cookie with no expiry gets one only when asked to.
        let mut session = Cookie::new("sid", "abc");
        prepare_cookie(&mut session, origin, CookieExpiry::Saved, 1_000);
        assert_eq!(session.expires, None);
        prepare_cookie(&mut session, origin, CookieExpiry::Day, 1_000);
        assert_eq!(session.expires, Some(1_000.0 + 86_400.0));
    }
}

#[cfg(test)]
mod tests_cookies {
    use super::webdriver_support::{MockWebDriver, Reply};
    use super::*;
    use serde_json::json;

    /// A page at `https://www.example.test/` holding one cookie of another
    /// domain, which expires in 2100.
    fn page_with_a_cookie() -> MockWebDriver {
        MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/cookie") => Reply::Value(json!([{
                    "name": "sid", "value": "abc", "domain": ".other.test", "path": "/",
                    "secure": false, "httpOnly": true, "expiry": 4_102_444_800_i64,
                    "sameSite": "Lax"
                }])),
                ("GET", "/url") => Reply::Value(json!("https://www.example.test/home")),
                // `document.readyState`, which loading cookies waits for.
                ("POST", "/execute/sync") => Reply::Value(json!("complete")),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    /// The cookies the page was asked to add, oldest first.
    fn added(driver: &MockWebDriver) -> Vec<Value> {
        driver
            .requests("/cookie")
            .into_iter()
            .filter(|request| request.method == "POST")
            .map(|request| request.body["cookie"].clone())
            .collect()
    }

    #[tokio::test]
    async fn saved_cookies_are_loaded_the_way_python_loads_them() {
        let driver = page_with_a_cookie();
        let sb = driver.base_case().await;
        let dir = tempfile::tempdir().expect("create temp directory");
        // The folder of the file is made.
        let file = dir.path().join("saved").join("cookies.txt");

        sb.save_cookies_to_path(&file).await.expect("save cookies to path should succeed");
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).expect("read file to string")).expect("parse JSON string");
        assert_eq!(saved[0]["name"], "sid");
        assert_eq!(saved[0]["expiry"], 4_102_444_800_i64);

        // By default the domain becomes the page's and the expiry goes. Like
        // Python's `load_cookies`, it waits for the page to finish loading.
        sb.load_cookies_from_path(&file, CookieExpiry::default())
            .await
            .expect("load cookies from path should succeed");
        let asked_ready_state = driver.requests("/execute/sync").iter().any(|request| {
            request.body["script"]
                .as_str()
                .is_some_and(|script| script.contains("document.readyState"))
        });
        assert!(asked_ready_state, "the page was not asked if it had loaded");
        let cookie = &added(&driver)[0];
        assert_eq!(cookie["name"], "sid");
        assert_eq!(cookie["domain"], "www.example.test");
        assert_eq!(cookie["httpOnly"], true);
        assert!(cookie.get("expiry").is_none(), "{cookie}");

        // The saved expiry can be kept.
        sb.load_cookies_from_path(&file, CookieExpiry::Saved)
            .await
            .expect("load cookies from path should succeed");
        assert_eq!(added(&driver)[1]["expiry"], 4_102_444_800_i64);
    }

    #[tokio::test]
    async fn a_file_that_is_not_a_list_of_cookies_is_refused() {
        let driver = page_with_a_cookie();
        let sb = driver.base_case().await;
        let dir = tempfile::tempdir().expect("create temp directory");
        for (name, text) in [
            ("object.txt", r#"{"name": "sid"}"#),
            ("scalar.txt", "[1]"),
            ("nameless.txt", r#"[{"value": "abc"}]"#),
        ] {
            let file = dir.path().join(name);
            std::fs::write(&file, text).expect("write test file");
            let error = sb
                .load_cookies_from_path(&file, CookieExpiry::Saved)
                .await
                .expect_err(name);
            assert!(matches!(error.kind(), ErrorKind::InvalidConfig(m) if m.contains(name)),
            "{error:?}");
        }
        assert!(added(&driver).is_empty(), "nothing was added");
    }

    #[tokio::test]
    async fn a_good_cookie_before_a_bad_one_is_not_added() {
        let driver = page_with_a_cookie();
        let sb = driver.base_case().await;
        let dir = tempfile::tempdir().expect("create temp directory");
        // The first entry of each file is fine. The whole file is read before the first
        // cookie goes in, so the bad second entry stops the load with nothing added.
        for (name, text) in [
            (
                "second_nameless.txt",
                r#"[{"name": "a", "value": "1"}, {"value": "2"}]"#,
            ),
            ("second_scalar.txt", r#"[{"name": "a", "value": "1"}, 7]"#),
            (
                // Python writes `Lax`, `Strict` and `None`; another spelling is not a policy.
                "second_same_site.txt",
                r#"[{"name": "a", "value": "1"}, {"name": "b", "value": "2", "sameSite": "sometimes"}]"#,
            ),
        ] {
            let file = dir.path().join(name);
            std::fs::write(&file, text).expect("write test file");
            let error = sb
                .load_cookies_from_path(&file, CookieExpiry::Saved)
                .await
                .expect_err(name);
            assert!(matches!(error.kind(), ErrorKind::InvalidConfig(m) if m.contains(name)),
            "{error:?}");
            assert!(added(&driver).is_empty(), "{name} added a cookie");
        }
    }

    #[tokio::test]
    async fn actions_reuse_located_element_and_retry_once_on_stale_reference() {
        use crate::common::webdriver_mock::element;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let clicks = Arc::new(AtomicUsize::new(0));
        let clicks_seen = Arc::clone(&clicks);
        let driver = MockWebDriver::start(json!({}), move |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => Reply::Value(element("e1")),
                ("GET", "/element/e1/displayed" | "/element/e1/enabled") => {
                    Reply::Value(json!(true))
                }
                ("GET", "/element/e1/text") => Reply::Value(json!("hello")),
                ("POST", "/element/e1/click") => {
                    if clicks_seen.fetch_add(1, Ordering::SeqCst) == 0 {
                        Reply::Error(404, "stale element reference")
                    } else {
                        Reply::Value(Value::Null)
                    }
                }
                _ => Reply::Value(Value::Null),
            }
        });
        let mut sb = driver.base_case().await;

        let before = driver.requests("/element").len();
        assert_eq!(sb.text("#para").await.expect("read HTTP response text"), "hello");
        assert_eq!(
            driver.requests("/element").len() - before,
            1,
            "BaseCase::text looks up the element once"
        );

        let before = driver.requests("/element").len();
        sb.type_text("#field", "hi").await.expect("type text should succeed");
        assert_eq!(
            driver.requests("/element").len() - before,
            1,
            "BaseCase::type_text looks up the element once"
        );

        let before = driver.requests("/element").len();
        sb.clear("#field").await.expect("clear state");
        assert_eq!(
            driver.requests("/element").len() - before,
            1,
            "BaseCase::clear looks up the element once"
        );

        let before = driver.requests("/element").len();
        sb.hover("#btn").await.expect("hover should succeed");
        assert_eq!(
            driver.requests("/element").len() - before,
            1,
            "BaseCase::hover looks up the element once"
        );

        let before = driver.requests("/element").len();
        sb.double_click("#btn").await.expect("double click should succeed");
        assert_eq!(
            driver.requests("/element").len() - before,
            1,
            "BaseCase::double_click looks up the element once"
        );

        let before = driver.requests("/element").len();
        sb.context_click("#btn").await.expect("context click should succeed");
        assert_eq!(
            driver.requests("/element").len() - before,
            1,
            "BaseCase::context_click looks up the element once"
        );

        let before = driver.requests("/element").len();
        sb.js_click("#btn").await.expect("js click should succeed");
        assert_eq!(
            driver.requests("/element").len() - before,
            1,
            "BaseCase::js_click looks up the element once"
        );

        let before = driver.requests("/element").len();
        sb.add_text("#field", "more").await.expect("add text should succeed");
        assert_eq!(
            driver.requests("/element").len() - before,
            1,
            "BaseCase::add_text looks up the element once"
        );

        let before = driver.requests("/element").len();
        let attr = sb.attribute("#btn", "id").await.expect("attribute should succeed");
        assert_ne!(attr.as_deref(), Some("__unexpected__"));
        assert_eq!(
            driver.requests("/element").len() - before,
            1,
            "BaseCase::attribute looks up the element once"
        );

        let before = driver.requests("/element").len();
        sb.drag_and_drop("#src", "#dst").await.expect("drag and drop should succeed");
        assert_eq!(
            driver.requests("/element").len() - before,
            2,
            "BaseCase::drag_and_drop looks up source and target once each"
        );

        // First click returns stale element reference -> retries once via session.click.
        let before = driver.requests("/element").len();
        sb.click("#btn").await.expect("click element");
        assert_eq!(
            driver.requests("/element").len() - before,
            2,
            "stale element retries once"
        );
        assert_eq!(clicks.load(Ordering::SeqCst), 2);
    }

}
