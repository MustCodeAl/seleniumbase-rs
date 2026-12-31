impl ContextCore {
    /// Creates a new isolated context core handle.
    pub(crate) fn new(
        browser: BrowserCore,
        id: Arc<str>,
        credentials: Option<Credentials>,
    ) -> Self {
        Self {
            data: ContextData {
                browser,
                id,
                credentials,
                pages: Arc::new(StdMutex::new(Vec::new())),
                #[cfg(feature = "plugins")]
                gone: Arc::new(AtomicBool::new(false)),
            },
        }
    }

    /// Underlying shared context data.
    pub(crate) fn data(&self) -> &ContextData {
        &self.data
    }

    /// Whether any tab has been opened through this context.
    pub(crate) fn has_pages(&self) -> bool {
        !locked(&self.data.pages).is_empty()
    }

    /// Notes a tab id created inside this context.
    pub(crate) fn record_page(&self, id: &str) {
        locked(&self.data.pages).push(id.to_owned());
    }

    /// Drains and returns all recorded tab ids.
    pub(crate) fn drain_pages(&self) -> Vec<String> {
        locked(&self.data.pages).drain(..).collect()
    }

    /// Disposes the DevTools context and cleans up tracked tabs and proxy routes.
    pub(crate) async fn dispose_base(&self) -> Result<(), SeleniumBaseError> {
        let outcome = self
            .data
            .browser
            .execute(
                "Target.disposeBrowserContext",
                json!({ "browserContextId": &*self.data.id }),
            )
            .await
            .map(drop);
        for id in self.drain_pages() {
            self.data.browser.forget_page(&id);
        }
        locked(&self.data.browser.inner().context_routes).remove(&*self.data.id);
        outcome
    }
}

/// Shared data for a browser tab handle.
#[derive(Debug, Clone)]
pub(crate) struct TabData {
    pub(crate) browser: BrowserCore,
    pub(crate) id: Arc<str>,
    pub(crate) session: Arc<str>,
    pub(crate) timeout: Duration,
    pub(crate) skip_reason: Arc<StdMutex<Option<String>>>,
}

/// Low-level handle to a single browser tab, independent of high-level feature modules.
#[derive(Debug, Clone)]
pub(crate) struct TabCore {
    data: TabData,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct HelperInjectParams {
    expression: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    context_id: Option<i64>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeEvaluateParams<'a> {
    expression: &'a str,
    return_by_value: bool,
    await_promise: bool,
    user_gesture: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    context_id: Option<i64>,
}

impl TabCore {
    /// Creates a new tab core handle.
    pub(crate) fn new(
        browser: BrowserCore,
        id: Arc<str>,
        session: Arc<str>,
        timeout: Duration,
    ) -> Self {
        Self {
            data: TabData {
                browser,
                id,
                session,
                timeout,
                skip_reason: Arc::new(StdMutex::new(None)),
            },
        }
    }

    /// Underlying shared tab data.
    pub(crate) fn data(&self) -> &TabData {
        &self.data
    }

    /// Marks the current test as skipped with `reason`.
    pub(crate) fn skip_test(&self, reason: &str) -> Result<(), SeleniumBaseError> {
        *locked(&self.data.skip_reason) = Some(reason.to_owned());
        Err(SeleniumBaseError::test_lifecycle(format!(
            "test skipped: {reason}"
        )))
    }

    /// Whether [`skip_test`](Self::skip_test) marked this page's test skipped.
    pub(crate) fn is_skipped(&self) -> bool {
        locked(&self.data.skip_reason).is_some()
    }

    /// The reason recorded by [`skip_test`](Self::skip_test), if any.
    pub(crate) fn skip_reason(&self) -> Option<String> {
        locked(&self.data.skip_reason).clone()
    }

    /// Takes and clears any skip reason recorded on this tab.
    pub(crate) fn take_skip_reason(&self) -> Option<String> {
        locked(&self.data.skip_reason).take()
    }

    /// Default action/wait timeout for this tab handle.
    pub(crate) fn timeout(&self) -> Duration {
        self.data.timeout
    }

    /// Returns a cloned handle with `timeout`.
    pub(crate) fn with_timeout(&self, timeout: Duration) -> Self {
        let mut data = self.data.clone();
        data.timeout = timeout;
        Self { data }
    }

    /// Sends a raw protocol command to this tab's session.
    pub(crate) async fn execute(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Value, SeleniumBaseError> {
        self.data
            .browser
            .inner()
            .client
            .send(method, params, Some(&self.data.session))
            .await
    }

    /// Sends a typed command to this tab without intermediate `serde_json::Map`
    /// allocation on the live WebSocket path.
    pub(crate) async fn execute_typed<P: serde::Serialize + Sync>(
        &self,
        method: &str,
        params: &P,
    ) -> Result<Value, SeleniumBaseError> {
        self.data
            .browser
            .inner()
            .client
            .send_typed(method, params, Some(&self.data.session))
            .await
    }

    /// Sends multiple commands to this tab in order.
    pub(crate) async fn execute_ordered(
        &self,
        commands: Vec<(&str, Value)>,
    ) -> Result<Vec<Value>, SeleniumBaseError> {
        self.data
            .browser
            .inner()
            .client
            .send_ordered(commands, Some(&self.data.session))
            .await
    }

    /// Sends multiple typed commands to this tab in order and discards result
    /// payloads, avoiding result `Vec<Value>` allocation on input hot paths.
    pub(crate) async fn execute_ordered_typed_unit<P: serde::Serialize + Sync>(
        &self,
        commands: &[(&str, P)],
    ) -> Result<(), SeleniumBaseError> {
        self.data
            .browser
            .inner()
            .client
            .send_ordered_typed_unit(commands, Some(&self.data.session))
            .await
    }

    /// Subscribes to protocol events from this tab.
    pub(crate) fn events(&self) -> Events {
        self.data
            .browser
            .events()
            .for_session_arc(Arc::clone(&self.data.session))
    }

    /// Sends a command to an explicit session (the tab's own or an out-of-process frame's).
    pub(crate) async fn send_to(
        &self,
        session: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, SeleniumBaseError> {
        self.data
            .browser
            .inner()
            .client
            .send(method, params, Some(session))
            .await
    }

    /// Sends a typed command to an explicit session without intermediate
    /// `serde_json::Map` allocation on the live WebSocket path.
    pub(crate) async fn send_typed_to<P: serde::Serialize + Sync>(
        &self,
        session: &str,
        method: &str,
        params: &P,
    ) -> Result<Value, SeleniumBaseError> {
        self.data
            .browser
            .inner()
            .client
            .send_typed(method, params, Some(session))
            .await
    }

    /// Evaluates a JavaScript expression on this tab.
    pub(crate) async fn evaluate(&self, expression: &str) -> Result<Value, SeleniumBaseError> {
        let stripped = without_final_return_cow(expression);
        self.eval_in_target_with(&self.data.session, None, String::new, || {
            Ok(std::borrow::Cow::Borrowed(stripped.as_ref()))
        })
        .await
    }

    /// Evaluates a JavaScript expression and deserialises the result as `T`.
    pub(crate) async fn evaluate_as<T: DeserializeOwned>(
        &self,
        expression: &str,
    ) -> Result<T, SeleniumBaseError> {
        Ok(serde_json::from_value(self.evaluate(expression).await?)?)
    }

    /// Evaluates `expression` with locator error labelling in the main document.
    pub(crate) async fn eval_labelled(
        &self,
        label: &str,
        expression: &str,
    ) -> Result<Value, SeleniumBaseError> {
        self.eval_in_target(&self.data.session, None, label, expression)
            .await
    }

    /// Evaluates a prebuilt script in the main document, building `label` only on error.
    pub(crate) async fn eval_labelled_lazy(
        &self,
        label: impl Fn() -> String,
        expression: &str,
    ) -> Result<Value, SeleniumBaseError> {
        self.eval_in_target_with(&self.data.session, None, label, || {
            Ok(std::borrow::Cow::Borrowed(expression))
        })
        .await
    }

    /// Evaluates `expression` in `session` and optional isolated `context`, installing `__sbcdp` on demand.
    pub(crate) async fn eval_in_target(
        &self,
        session: &str,
        context: Option<i64>,
        label: &str,
        expression: &str,
    ) -> Result<Value, SeleniumBaseError> {
        self.eval_in_target_with(
            session,
            context,
            || label.to_owned(),
            || Ok(std::borrow::Cow::Borrowed(expression)),
        )
        .await
    }

    async fn eval_in_target_with<'a>(
        &self,
        session: &str,
        context: Option<i64>,
        label: impl Fn() -> String,
        build: impl Fn() -> Result<std::borrow::Cow<'a, str>, SeleniumBaseError>,
    ) -> Result<Value, SeleniumBaseError> {
        let expression = build()?;
        match self
            .eval_once_in(session, context, &label, expression.as_ref())
            .await
        {
            Err(error)
                if error
                    .cdp_driver_message()
                    .is_some_and(|message| message.contains("__sbcdp is not defined")) =>
            {
                let params = HelperInjectParams {
                    expression: HELPER_JS,
                    context_id: context,
                };
                self.send_typed_to(session, "Runtime.evaluate", &params)
                    .await?;
                let retry_expression = build()?;
                self.eval_once_in(session, context, &label, retry_expression.as_ref())
                    .await
            }
            other => other,
        }
    }

    async fn eval_once_in(
        &self,
        session: &str,
        context: Option<i64>,
        label: &impl Fn() -> String,
        expression: &str,
    ) -> Result<Value, SeleniumBaseError> {
        let params = RuntimeEvaluateParams {
            expression,
            return_by_value: true,
            await_promise: true,
            user_gesture: true,
            context_id: context,
        };
        let mut response = self
            .send_typed_to(session, "Runtime.evaluate", &params)
            .await?;
        if let Some(details) = response.get("exceptionDetails") {
            let description = details["exception"]["description"]
                .as_str()
                .or_else(|| details["text"].as_str())
                .unwrap_or("script error");
            let label_text = label();
            return Err(map_script_error(&label_text, description));
        }
        Ok(response
            .get_mut("result")
            .and_then(|result| result.get_mut("value"))
            .map_or(Value::Null, Value::take))
    }

    async fn string_of(&self, expression: &str) -> Result<String, SeleniumBaseError> {
        Ok(match self.evaluate(expression).await? {
            Value::String(text) => text,
            Value::Null => String::new(),
            other => other.to_string(),
        })
    }

    /// Repeats `check` until it returns `true` or `timeout` elapses, ignoring navigation races.
    pub(crate) async fn poll<F, Fut>(
        &self,
        timeout: Duration,
        mut check: F,
    ) -> Result<bool, SeleniumBaseError>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<bool, SeleniumBaseError>>,
    {
        let started = Instant::now();
        let deadline = started + timeout;
        loop {
            match check().await {
                Ok(true) => return Ok(true),
                Ok(false) => {}
                Err(error) if error.cdp_driver_message().is_some_and(is_navigation_race) => {}
                Err(error) => return Err(error),
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(false);
            }
            let delay = if now.saturating_duration_since(started) < POLL_FAST_WINDOW {
                POLL_INTERVAL_FAST
            } else {
                POLL_INTERVAL_STEADY
            };
            tokio::time::sleep(delay.min(deadline - now)).await;
        }
    }

    /// Sends `Page.navigate` to `url` and waits for completion.
    pub(crate) async fn load(&self, url: String) -> Result<(), SeleniumBaseError> {
        let mut events = self.events();
        let response = self.execute("Page.navigate", json!({ "url": url })).await?;
        if let Some(error) = response["errorText"].as_str() {
            return if error == "net::ERR_ABORTED" {
                Ok(())
            } else {
                Err(SeleniumBaseError::navigation(url, error))
            };
        }
        if response.get("loaderId").is_none() {
            return Ok(());
        }
        self.await_load_event(&mut events).await
    }

    /// Reloads the tab while keeping the browser cache.
    pub(crate) async fn reload(&self) -> Result<(), SeleniumBaseError> {
        self.reload_with(ReloadCache::UseCache).await
    }

    /// Reloads the tab while bypassing the browser cache.
    pub(crate) async fn hard_reload(&self) -> Result<(), SeleniumBaseError> {
        self.reload_with(ReloadCache::BypassCache).await
    }

    async fn reload_with(&self, cache: ReloadCache) -> Result<(), SeleniumBaseError> {
        let mut events = self.events();
        let ignore_cache = matches!(cache, ReloadCache::BypassCache);
        self.execute("Page.reload", json!({ "ignoreCache": ignore_cache }))
            .await?;
        self.await_load_event(&mut events).await
    }

    /// Steps browser history back or forward by `delta`.
    pub(crate) async fn step_history(&self, delta: i64) -> Result<(), SeleniumBaseError> {
        let history = self.execute("Page.getNavigationHistory", json!({})).await?;
        let current = history["currentIndex"].as_i64().unwrap_or(0);
        let entries = history["entries"].as_array();
        let target = current + delta;
        let Some(entry) = usize::try_from(target)
            .ok()
            .and_then(|index| entries?.get(index))
        else {
            return Ok(());
        };
        let expected = entry["url"].as_str().unwrap_or_default().to_owned();
        let before = usize::try_from(current)
            .ok()
            .and_then(|index| entries?.get(index))
            .and_then(|cur| cur["url"].as_str())
            .map_or_else(String::new, str::to_owned);
        self.execute(
            "Page.navigateToHistoryEntry",
            json!({ "entryId": entry["id"] }),
        )
        .await?;
        let arrived = self
            .poll(NAVIGATION_TIMEOUT, || async {
                let state = self
                    .evaluate("[window.location.href, document.readyState]")
                    .await?;
                let (url, ready) = match state.as_array().map(Vec::as_slice) {
                    Some([url, ready]) => (
                        url.as_str().unwrap_or_default(),
                        ready.as_str() == Some("complete"),
                    ),
                    _ => return Ok(false),
                };
                Ok(ready && (url == expected || (!before.is_empty() && url != before)))
            })
            .await?;
        if arrived {
            Ok(())
        } else {
            Err(SeleniumBaseError::navigation(
                expected,
                "the page did not finish loading",
            ))
        }
    }

    async fn await_load_event(&self, events: &mut Events) -> Result<(), SeleniumBaseError> {
        match events
            .wait_for("Page.loadEventFired", NAVIGATION_TIMEOUT)
            .await
        {
            Ok(_) => Ok(()),
            Err(error) if error.is_wait_timeout() => self.wait_for_ready_state(LOAD_FALLBACK).await,
            Err(other) => Err(other),
        }
    }

    /// Waits until `document.readyState == "complete"`.
    pub(crate) async fn wait_for_load(&self) -> Result<(), SeleniumBaseError> {
        self.wait_for_ready_state(NAVIGATION_TIMEOUT).await
    }

    async fn wait_for_ready_state(&self, timeout: Duration) -> Result<(), SeleniumBaseError> {
        let ready = self
            .poll(timeout, || async {
                Ok(self.evaluate("document.readyState").await? == "complete")
            })
            .await?;
        if ready {
            Ok(())
        } else {
            Err(SeleniumBaseError::wait_timeout(
                "document.readyState to be complete",
                Some(timeout),
            ))
        }
    }

    /// Waits until `expression` evaluates to truthy within `self.data.timeout`.
    pub(crate) async fn wait_for_function(
        &self,
        expression: &str,
    ) -> Result<(), SeleniumBaseError> {
        let wrapped = format!("!!({expression})");
        let satisfied = self
            .poll(self.data.timeout, || async {
                Ok(self.evaluate(&wrapped).await? == Value::Bool(true))
            })
            .await?;
        if satisfied {
            Ok(())
        } else {
            Err(SeleniumBaseError::wait_timeout(
                format!("`{expression}` to be truthy"),
                Some(self.data.timeout),
            ))
        }
    }

    /// The tab's current URL.
    pub(crate) async fn url(&self) -> Result<String, SeleniumBaseError> {
        self.string_of("window.location.href").await
    }

    /// The tab's title.
    pub(crate) async fn title(&self) -> Result<String, SeleniumBaseError> {
        self.string_of("document.title").await
    }

    /// The document's current outer HTML.
    pub(crate) async fn content(&self) -> Result<String, SeleniumBaseError> {
        self.string_of("document.documentElement.outerHTML").await
    }

    /// CSS selector for the active element.
    pub(crate) async fn active_element_css(&self) -> Result<String, SeleniumBaseError> {
        let script = format!(
            "(function () {{\n{}\n}})()",
            crate::js_code::active_css_js::ACTIVE_CSS_JS
        );
        self.string_of(&script).await
    }

    /// The browser's `User-Agent`.
    pub(crate) async fn user_agent(&self) -> Result<String, SeleniumBaseError> {
        self.string_of("navigator.userAgent").await
    }

    /// The current document origin.
    pub(crate) async fn origin(&self) -> Result<String, SeleniumBaseError> {
        self.string_of("window.location.origin").await
    }

    /// The browser language.
    pub(crate) async fn locale_code(&self) -> Result<String, SeleniumBaseError> {
        self.string_of("navigator.language || navigator.languages[0]")
            .await
    }

    /// Screen rectangle for this tab's display.
    pub(crate) async fn screen_rect(&self) -> Result<ScreenRect, SeleniumBaseError> {
        self.evaluate_as(
            "({ width: screen.width, height: screen.height, \
             availWidth: screen.availWidth, availHeight: screen.availHeight, \
             availLeft: screen.availLeft || 0, availTop: screen.availTop || 0, \
             colorDepth: screen.colorDepth, pixelDepth: screen.pixelDepth })",
        )
        .await
    }

    /// Clicks `document.activeElement` via DOM `.click()`.
    pub(crate) async fn click_active_element(&self) -> Result<(), SeleniumBaseError> {
        self.evaluate("document.activeElement.click()").await?;
        Ok(())
    }

    /// Returns uncaught script errors collected on the current document.
    pub(crate) async fn js_errors(&self) -> Result<Vec<String>, SeleniumBaseError> {
        self.evaluate_as("__sbcdp.errors.slice()").await
    }

    /// Fails if the document has recorded any uncaught script errors.
    pub(crate) async fn assert_no_js_errors(&self) -> Result<(), SeleniumBaseError> {
        let errors = self.js_errors().await?;
        match errors.as_slice() {
            [] => Ok(()),
            [only] => Err(SeleniumBaseError::assertion_failed(format!(
                "JS error detected: {only}"
            ))),
            [first, rest @ ..] => Err(SeleniumBaseError::assertion_failed(format!(
                "JS error detected: {first} (and {} more)",
                rest.len()
            ))),
        }
    }

    /// Whether `navigator.onLine` is `true`.
    pub(crate) async fn is_online(&self) -> Result<bool, SeleniumBaseError> {
        Ok(self.evaluate("navigator.onLine").await? == Value::Bool(true))
    }

    /// Describes this tab: id, URL, and title.
    pub(crate) async fn info(&self) -> Result<PageInfo, SeleniumBaseError> {
        Ok(PageInfo {
            id: self.data.id.to_string(),
            url: self.url().await?,
            title: self.title().await?,
        })
    }

    /// Brings the tab to the foreground.
    pub(crate) async fn bring_to_front(&self) -> Result<(), SeleniumBaseError> {
        self.execute("Page.bringToFront", json!({})).await?;
        Ok(())
    }

    /// Closes this tab and waits until the target list drops it.
    pub(crate) async fn close(&self) -> Result<(), SeleniumBaseError> {
        self.data.browser.close_page_client(&self.data.id).await;
        self.data
            .browser
            .execute("Target.closeTarget", json!({ "targetId": &*self.data.id }))
            .await?;
        self.data.browser.forget_page(&self.data.id);
        poll_until(CLOSE_WAIT, RetryPolicy::every(CLOSE_POLL), || async {
            match self.data.browser.list_pages().await {
                Ok(pages) if pages.iter().any(|page| page.id == *self.data.id) => None,
                _ => Some(()),
            }
        })
        .await;
        Ok(())
    }

    /// Scrolls the page.
    pub(crate) async fn scroll(&self, to: Scroll) -> Result<(), SeleniumBaseError> {
        let script = match to {
            Scroll::Top => "window.scrollTo(0, 0)".to_owned(),
            Scroll::Bottom => {
                "window.scrollTo(0, document.documentElement.scrollHeight)".to_owned()
            }
            Scroll::To(y) => format!("window.scrollTo(0, {y})"),
            Scroll::By(dy) => format!("window.scrollBy(0, {dy})"),
            Scroll::PageDown(percent) => {
                format!("window.scrollBy(0, window.innerHeight * {percent} / 100)")
            }
            Scroll::PageUp(percent) => {
                format!("window.scrollBy(0, -window.innerHeight * {percent} / 100)")
            }
        };
        self.evaluate(&script).await?;
        Ok(())
    }

    /// Captures the viewport as PNG bytes.
    pub(crate) async fn screenshot(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.screenshot_raw(r#"{"format":"png","optimizeForSpeed":true}"#)
            .await
    }

    /// Captures a screenshot with pre-serialized `Page.captureScreenshot` params via direct page
    /// WebSocket + streaming base64 decoding.
    pub(crate) async fn screenshot_raw(
        &self,
        raw_params_json: &str,
    ) -> Result<Vec<u8>, SeleniumBaseError> {
        if let Some(png) = self.try_direct_ws_screenshot_raw(raw_params_json).await {
            return Ok(png);
        }
        let payload = self
            .data
            .browser
            .inner()
            .client
            .send_base64_data(
                "Page.captureScreenshot",
                raw_params_json,
                Some(&self.data.session),
            )
            .await?;
        finish_capture_payload(payload, CaptureKind::Screenshot)
    }

    async fn try_direct_ws_screenshot_raw(&self, raw_params_json: &str) -> Option<Vec<u8>> {
        let client = self.direct_page_ws_client().await?;
        match client
            .send_base64_data("Page.captureScreenshot", raw_params_json, None)
            .await
        {
            Ok(Base64Payload::Bytes(png)) => Some(png),
            Ok(Base64Payload::MissingData) => {
                tracing::trace!(
                    target_id = %self.data.id,
                    "direct page CDP screenshot returned no image data"
                );
                self.drop_direct_page_ws_if_same(&client).await;
                None
            }
            Ok(Base64Payload::InvalidBase64(error)) => {
                tracing::trace!(
                    target_id = %self.data.id,
                    %error,
                    "direct page CDP screenshot returned invalid base64"
                );
                self.drop_direct_page_ws_if_same(&client).await;
                None
            }
            Err(error) => {
                tracing::trace!(
                    target_id = %self.data.id,
                    %error,
                    "direct page CDP screenshot failed; dropping cached socket"
                );
                self.drop_direct_page_ws_if_same(&client).await;
                None
            }
        }
    }

    fn direct_page_ws_url(&self) -> Option<String> {
        let inner = self.data.browser.inner();
        if inner.direct_page_ws_disabled.load(Ordering::Relaxed)
            || !inner.client.is_ws()
            || !inner.client.is_open()
            || inner.port == 0
            || self.data.id.is_empty()
            || inner.ws_url.starts_with("wss://")
            || !is_loopback_host(&inner.host)
        {
            return None;
        }
        Some(format!(
            "ws://{}/devtools/page/{}",
            devtools_authority(&inner.host, inner.port),
            self.data.id
        ))
    }

    async fn direct_page_ws_client(&self) -> Option<Arc<Client>> {
        let ws_url = self.direct_page_ws_url()?;
        let inner = self.data.browser.inner();
        if let Some(cached) = locked(&inner.page_clients)
            .get(&*self.data.id)
            .filter(|client| client.is_open())
            .cloned()
        {
            return Some(cached);
        }
        let connected = match Client::connect(&ws_url).await {
            Ok(client) => Arc::new(client),
            Err(error) => {
                tracing::trace!(
                    target_id = %self.data.id,
                    %ws_url,
                    %error,
                    "direct page CDP WebSocket connect failed; falling back"
                );
                inner.direct_page_ws_disabled.store(true, Ordering::Relaxed);
                return None;
            }
        };
        if !inner.client.is_open() {
            connected.close().await;
            return None;
        }
        let (chosen, stale, duplicate) = {
            let mut map = locked(&inner.page_clients);
            match map.entry(self.data.id.to_string()) {
                Entry::Vacant(vacant) => {
                    vacant.insert(Arc::clone(&connected));
                    (connected, None, None)
                }
                Entry::Occupied(occupied) if occupied.get().is_open() => {
                    (Arc::clone(occupied.get()), None, Some(connected))
                }
                Entry::Occupied(mut occupied) => {
                    let old = occupied.insert(Arc::clone(&connected));
                    (connected, Some(old), None)
                }
            }
        };
        if let Some(old) = stale {
            old.close().await;
        }
        if let Some(dup) = duplicate {
            dup.close().await;
        }
        Some(chosen)
    }

    async fn drop_direct_page_ws_if_same(&self, client: &Arc<Client>) {
        let removed = {
            let mut map = locked(&self.data.browser.inner().page_clients);
            if map
                .get(&*self.data.id)
                .is_some_and(|cached| Arc::ptr_eq(cached, client))
            {
                map.remove(&*self.data.id)
            } else {
                None
            }
        };
        if let Some(stale) = removed {
            stale.close().await;
        }
    }

    /// Renders the page to PDF bytes.
    pub(crate) async fn pdf(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        let payload = self
            .data
            .browser
            .inner()
            .client
            .send_base64_data(
                "Page.printToPDF",
                r#"{"printBackground":true}"#,
                Some(&self.data.session),
            )
            .await?;
        finish_capture_payload(payload, CaptureKind::Pdf)
    }

    /// DevTools endpoint of the owning browser.
    pub(crate) fn devtools_endpoint(&self) -> DevToolsEndpoint {
        self.data.browser.devtools_endpoint()
    }

    /// DevTools endpoint and target id tuple.
    pub(crate) fn devtools_target(&self) -> (DevToolsEndpoint, String) {
        (
            self.data.browser.devtools_endpoint(),
            self.data.id.to_string(),
        )
    }

    /// Registers an active trace sink on this tab.
    pub(crate) fn register_trace(&self, sink: Arc<dyn TraceSink>) {
        let inner = self.data.browser.inner();
        let mut traces = locked(&inner.traces);
        traces.insert(self.data.id.to_string(), sink);
        inner.has_active_traces.store(true, Ordering::Release);
    }

    /// Removes the trace sink from this tab if its `uid` matches.
    pub(crate) fn unregister_trace(&self, uid: u64) {
        let inner = self.data.browser.inner();
        let mut traces = locked(&inner.traces);
        if traces
            .get(&*self.data.id)
            .is_some_and(|sink| sink.uid() == uid)
        {
            traces.remove(&*self.data.id);
            if traces.is_empty() {
                inner.has_active_traces.store(false, Ordering::Release);
            }
        }
    }

    /// Returns the running trace sink for this tab, if any.
    pub(crate) fn running_trace(&self) -> Option<Arc<dyn TraceSink>> {
        let inner = self.data.browser.inner();
        if !inner.has_active_traces.load(Ordering::Acquire) {
            return None;
        }
        locked(&inner.traces).get(&*self.data.id).map(Arc::clone)
    }

    /// Runs `body` as one traced action if a trace is active on this tab.
    pub(crate) async fn traced<T, F>(
        &self,
        name: &'static str,
        selector: impl FnOnce() -> String,
        detail: impl FnOnce() -> Option<String>,
        body: F,
    ) -> Result<T, SeleniumBaseError>
    where
        F: Future<Output = Result<T, SeleniumBaseError>>,
    {
        let Some(state) = self.running_trace() else {
            return body.await;
        };
        let Some(id) = state.begin() else {
            return body.await;
        };
        let start_ms = state.now_ms();
        let result = body.await;
        let action = TracedAction {
            id,
            name,
            selector: cut(&selector(), MAX_TEXT_CHARS),
            detail: detail().map(|text| cut(&text, MAX_TEXT_CHARS)),
            start_ms,
            end_ms: state.now_ms(),
            ok: result.is_ok(),
            error: result.as_ref().err().map(error_text),
        };
        state.finish(self, action).await;
        result
    }

    /// Records an open JavaScript dialog for this tab.
    pub(in crate::sb_cdp) fn record_open_dialog(&self, dialog: PendingDialog) {
        locked(&self.data.browser.inner().open_dialogs).insert(self.data.id.to_string(), dialog);
    }

    /// Takes any open JavaScript dialog recorded for this tab.
    pub(in crate::sb_cdp) fn take_open_dialog(&self) -> Option<PendingDialog> {
        locked(&self.data.browser.inner().open_dialogs).remove(&*self.data.id)
    }

    /// Appends typed text to a recorded open prompt dialog on this tab.
    pub(crate) fn append_dialog_text(&self, text: &str) -> bool {
        let mut guard = locked(&self.data.browser.inner().open_dialogs);
        if let Some(dialog) = guard.get_mut(&*self.data.id)
            && dialog.kind == "prompt"
        {
            dialog.typed.get_or_insert_with(String::new).push_str(text);
            return true;
        }
        false
    }

    /// Disables Fetch interception while restoring proxy auth Fetch handling if needed.
    pub(crate) async fn end_interception(&self) -> Result<(), SeleniumBaseError> {
        let auth = self.data.browser.proxy_auth();
        auth.clear_intercepted(&self.data.session);
        self.execute("Fetch.disable", json!({})).await?;
        if auth.handles_auth(&self.data.session) {
            self.execute(
                "Fetch.enable",
                json!({ "handleAuthRequests": true, "patterns": [{ "urlPattern": "*" }] }),
            )
            .await?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum CaptureKind {
    Screenshot,
    Pdf,
}

impl CaptureKind {
    fn label(self) -> &'static str {
        match self {
            Self::Screenshot => "screenshot",
            Self::Pdf => "PDF",
        }
    }

    fn error_kind(self, message: String) -> ErrorKind {
        match self {
            Self::Screenshot => ErrorKind::Screenshot(message),
            Self::Pdf => ErrorKind::Pdf(message),
        }
    }
}

fn finish_capture_payload(
    payload: Base64Payload,
    kind: CaptureKind,
) -> Result<Vec<u8>, SeleniumBaseError> {
    let what = kind.label();
    match payload {
        Base64Payload::Bytes(bytes) => Ok(bytes),
        Base64Payload::MissingData => Err(SeleniumBaseError::from(
            kind.error_kind(format!("the browser returned no {what} data")),
        )),
        Base64Payload::InvalidBase64(e) => Err(SeleniumBaseError::new(
            kind.error_kind(format!("the {what} data was not valid base64: {e:#}")),
            e,
        )),
    }
}

#[cfg(test)]
fn decode_payload(response: &Value, kind: CaptureKind) -> Result<Vec<u8>, SeleniumBaseError> {
    finish_capture_payload(decode_base64_value(response), kind)
}

fn map_script_error(label: &str, description: &str) -> SeleniumBaseError {
    let first_line = |rest: &str| rest.lines().next().unwrap_or_default().to_owned();
    if description.contains("sbcdp:not-found") {
        return SeleniumBaseError::element_not_found(label);
    }
    if let Some(rest) = description.split("sbcdp:not-interactable:").nth(1) {
        return SeleniumBaseError::element_not_interactable(label, first_line(rest));
    }
    if let Some(rest) = description.split("sbcdp:no-option:").nth(1) {
        return SeleniumBaseError::invalid_selector(format!(
            "no such option in {label}: {}",
            first_line(rest)
        ));
    }
    if description.contains("is not a valid selector")
        || description.contains("is not a valid XPath expression")
        || description.contains("sbcdp:bad-selector:")
    {
        let reason = first_line(description);
        return SeleniumBaseError::invalid_selector(if label.is_empty() {
            reason
        } else {
            format!("{label}: {reason}")
        });
    }
    SeleniumBaseError::cdp_driver(description.lines().next().unwrap_or(description))
}

fn without_final_return_cow(expression: &str) -> Cow<'_, str> {
    let expression = expression.trim();
    let (head, last) = match expression.rsplit_once('\n') {
        Some((head, last)) => (Some(head), last),
        None => (None, expression),
    };
    let Some(rest) = last.trim().strip_prefix("return ") else {
        return Cow::Borrowed(expression);
    };
    match head {
        Some(head) => Cow::Owned(format!("{head}\n{rest}").trim().to_owned()),
        None => Cow::Borrowed(rest.trim()),
    }
}

/// `expression` without the `return ` that starts its last line.
#[cfg(any(feature = "webdriver", test))]
pub(crate) fn without_final_return(expression: &str) -> String {
    without_final_return_cow(expression).into_owned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn element_problems_in_scripts_become_typed_errors() {
        assert!(
            matches!(map_script_error("#login", "Error: sbcdp:not-found\n    at one").into_kind(), ErrorKind::ElementNotFound{ ref selector, .. } if selector == "#login")
        );
        assert!(
            matches!(map_script_error("#hidden", "Error: sbcdp:not-interactable:the element has no size").into_kind(), ErrorKind::ElementNotInteractable{ ref selector, ref reason }
            if selector == "#hidden" && reason == "the element has no size")
        );
        assert!(matches!(
            map_script_error("select", "Error: sbcdp:no-option:text=Mars").into_kind(),
            ErrorKind::InvalidSelector(_)
        ));
    }

    #[test]
    fn invalid_selectors_become_selector_errors() {
        for description in [
            "SyntaxError: Failed to execute 'querySelectorAll' on 'Document': 'div[' is not a valid selector.\n    at query",
            "SyntaxError: Failed to execute 'evaluate' on 'Document': The string '//[' is not a valid XPath expression.",
            "Error: sbcdp:bad-selector:regex",
        ] {
            assert!(
                matches!(map_script_error("div[", description).into_kind(), ErrorKind::InvalidSelector(ref m) if m.starts_with("div[: ")),
                "{description}"
            );
        }
    }

    #[test]
    fn ordinary_script_errors_keep_only_their_first_line() {
        let error = map_script_error(
            "",
            "ReferenceError: nope is not defined\n    at <anonymous>:1:1",
        );
        assert!(
            matches!(error.kind(), ErrorKind::CdpDriver(m) if m == "ReferenceError: nope is not defined")
        );
    }

    #[test]
    fn a_leading_return_on_the_last_line_is_dropped_like_python_does() {
        assert_eq!(without_final_return("return 1"), "1");
        assert_eq!(without_final_return("  return  1 + 1;  "), "1 + 1;");
        assert_eq!(
            without_final_return("const a = 1;\n  return a;\n"),
            "const a = 1;\na;"
        );
    }

    #[test]
    fn other_scripts_are_left_as_they_are() {
        for script in [
            "document.title",
            "returned",
            "return;",
            "(() => {\n  return 5;\n})()",
        ] {
            assert_eq!(without_final_return(script), script.trim());
        }
    }

    #[test]
    fn only_page_teardown_errors_count_as_navigation_races() {
        assert!(is_navigation_race(
            "Runtime.evaluate: Execution context was destroyed."
        ));
        assert!(is_navigation_race("Target closed"));
        assert!(!is_navigation_race("TypeError: x is not a function"));
    }

    #[test]
    fn capture_payloads_are_decoded_and_bad_ones_rejected() {
        assert_eq!(
            decode_payload(&json!({ "data": "aGk=" }), CaptureKind::Screenshot).expect("decode payload should succeed"),
            b"hi"
        );
        assert!(decode_payload(&json!({}), CaptureKind::Screenshot).is_err());
        assert!(
            decode_payload(
                &json!({ "data": "!!not base64!!" }),
                CaptureKind::Screenshot
            )
            .is_err()
        );
    }

    async fn spawn_split_ws_mock(
        reject_page_ws: bool,
        fail_third_page_call: bool,
    ) -> (
        u16,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<AtomicBool>,
    ) {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind test TCP listener");
        let port = listener.local_addr().expect("read local socket address").port();
        let page_connects = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let browser_shots = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let invalid_page_req = Arc::new(AtomicBool::new(false));
        let page_connects_srv = Arc::clone(&page_connects);
        let browser_shots_srv = Arc::clone(&browser_shots);
        let invalid_page_req_srv = Arc::clone(&invalid_page_req);

        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let page_connects_conn = Arc::clone(&page_connects_srv);
                let browser_shots_conn = Arc::clone(&browser_shots_srv);
                let invalid_page_req_conn = Arc::clone(&invalid_page_req_srv);
                tokio::spawn(async move {
                    let is_page_ws = Arc::new(AtomicBool::new(false));
                    let is_page_flag = Arc::clone(&is_page_ws);
                    let accept = tokio_tungstenite::accept_hdr_async(
                        stream,
                        move |req: &Request,
                              response: Response|
                              -> Result<Response, ErrorResponse> {
                            if req.uri().path().starts_with("/devtools/page/") {
                                page_connects_conn.fetch_add(1, Ordering::SeqCst);
                                if reject_page_ws {
                                    return Err(ErrorResponse::new(Some(
                                        "no page socket".to_owned(),
                                    )));
                                }
                                is_page_flag.store(true, Ordering::SeqCst);
                            }
                            Ok(response)
                        },
                    )
                    .await;
                    let Ok(mut ws) = accept else {
                        return;
                    };
                    let mut page_calls = 0_usize;
                    while let Some(Ok(Message::Text(text))) = ws.next().await {
                        let Ok(req) = serde_json::from_str::<Value>(&text) else {
                            break;
                        };
                        let Some(id) = req["id"].as_u64() else {
                            break;
                        };
                        let method = req["method"].as_str().unwrap_or_default();
                        if is_page_ws.load(Ordering::SeqCst) {
                            if req.get("sessionId").is_some() || method != "Page.captureScreenshot"
                            {
                                invalid_page_req_conn.store(true, Ordering::SeqCst);
                                let err_reply = json!({
                                    "id": id,
                                    "error": { "message": "unexpected direct page request" }
                                });
                                let _ = ws.send(Message::Text(err_reply.to_string().into())).await;
                                continue;
                            }
                            page_calls += 1;
                            if fail_third_page_call && page_calls >= 3 {
                                let _ = ws.close(None).await;
                                break;
                            }
                            let reply = json!({ "id": id, "result": { "data": "iVBORw0KGgo=" } });
                            let _ = ws.send(Message::Text(reply.to_string().into())).await;
                        } else if method == "Page.captureScreenshot" {
                            browser_shots_conn.fetch_add(1, Ordering::SeqCst);
                            let mut reply =
                                json!({ "id": id, "result": { "data": "ZmFsbGJhY2s=" } });
                            if let Some(sid) = req.get("sessionId") {
                                reply["sessionId"] = sid.clone();
                            }
                            let _ = ws.send(Message::Text(reply.to_string().into())).await;
                        } else {
                            let reply = json!({ "id": id, "result": {} });
                            let _ = ws.send(Message::Text(reply.to_string().into())).await;
                        }
                    }
                });
            }
        });
        (port, page_connects, browser_shots, invalid_page_req)
    }

    async fn mock_ws_tab(port: u16, target_id: &str) -> (BrowserCore, TabCore) {
        let ws_url = format!("ws://127.0.0.1:{port}/devtools/browser/test");
        let client = Arc::new(Client::connect(&ws_url).await.expect("connect to endpoint"));
        let browser = BrowserCore::from_parts(
            client,
            None,
            None,
            None,
            (LOCAL_HOST.to_owned(), port),
            ws_url,
            LaunchOptions::default(),
        );
        let tab = TabCore::new(
            browser.clone(),
            Arc::from(target_id),
            Arc::from("S-1"),
            Duration::from_secs(5),
        );
        (browser, tab)
    }

    #[tokio::test]
    async fn direct_page_ws_screenshot_reuses_socket_recovers_and_cleans_up() {
        let (port, page_connects, browser_shots, invalid_page_req) =
            spawn_split_ws_mock(false, true).await;
        let (browser, tab) = mock_ws_tab(port, "T1").await;

        let first = tab.screenshot().await.expect("capture screenshot");
        let second = tab.screenshot().await.expect("capture screenshot");
        assert_eq!(first, b"\x89PNG\r\n\x1a\n");
        assert_eq!(second, b"\x89PNG\r\n\x1a\n");
        assert_eq!(page_connects.load(Ordering::SeqCst), 1);
        assert_eq!(browser_shots.load(Ordering::SeqCst), 0);

        // Third call sees the closed/broken page socket and falls back to the
        // browser WebSocket without failing the screenshot.
        let third = tab.screenshot().await.expect("capture screenshot");
        assert_eq!(third, b"fallback");
        assert_eq!(browser_shots.load(Ordering::SeqCst), 1);

        // Re-acquiring populates a fresh page socket and `close()` clears it.
        let fourth = tab.screenshot().await.expect("capture screenshot");
        assert_eq!(fourth, b"\x89PNG\r\n\x1a\n");
        assert_eq!(page_connects.load(Ordering::SeqCst), 2);
        assert_eq!(locked(&browser.inner().page_clients).len(), 1);
        assert!(!invalid_page_req.load(Ordering::SeqCst));

        tab.close().await.expect("close handle");
        assert!(locked(&browser.inner().page_clients).is_empty());
        browser.inner().client.close().await;
    }

    #[tokio::test]
    async fn direct_page_ws_is_disabled_after_handshake_rejection() {
        let (port, page_connects, browser_shots, invalid_page_req) =
            spawn_split_ws_mock(true, false).await;
        let (browser, tab) = mock_ws_tab(port, "T2").await;

        assert_eq!(tab.screenshot().await.expect("capture screenshot"), b"fallback");
        assert_eq!(tab.screenshot().await.expect("capture screenshot"), b"fallback");
        assert_eq!(page_connects.load(Ordering::SeqCst), 1);
        assert_eq!(browser_shots.load(Ordering::SeqCst), 2);
        assert!(!invalid_page_req.load(Ordering::SeqCst));
        assert!(
            browser
                .inner()
                .direct_page_ws_disabled
                .load(Ordering::Relaxed)
        );
        browser.inner().client.close().await;
    }
}
