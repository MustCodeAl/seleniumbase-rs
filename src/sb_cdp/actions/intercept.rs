//! Rule-based interception of network requests: per page ([`Page::intercept`]),
//! browser-wide ([`Browser::intercept`](super::Browser::intercept) and
//! [`LaunchOptionsBuilder::intercept`](super::LaunchOptionsBuilder::intercept)),
//! and automatically on newly opened / `target="_blank"` popup tabs (controlled
//! via [`LaunchOptionsBuilder::intercept_new_tabs`](super::LaunchOptionsBuilder::intercept_new_tabs)
//! and [`Browser::set_new_tab_interception`](super::Browser::set_new_tab_interception),
//! enabled by default).
//!
//! Each intercepted request is answered according to the first matching [`Rule`]
//! in each layer: block it, serve a made-up response instead of going to the
//! network, or send it on with a changed header, URL, method or body. Requests
//! no rule matches go through untouched.
//!
//! Layer priority (highest to lowest): per-tab `Page::intercept`, runtime
//! `Browser::intercept`, launch `LaunchOptionsBuilder::intercept`, and
//! `LaunchOptionsBuilder::fallback_intercept_rule`. Matching `modify` rules
//! compose across layers so a higher-priority `set_header` overrides a
//! lower-priority `remove_header` / `remove_header_prefix`, while a per-tab
//! `block` or `fulfill` wins immediately. Stopping a per-tab interception
//! restores any active browser-wide rules.
//!
//! # Examples
//!
//! ```no_run
//! use seleniumbase_rs::sb_cdp::{Page, ResourceType, Response, Rule};
//!
//! # async fn demo(page: Page) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! let interception = page
//!     .intercept(vec![
//!         // No images or fonts: faster pages, less bandwidth.
//!         Rule::block().resource_type(ResourceType::Image).resource_type(ResourceType::Font),
//!         // Stub the API so the page is deterministic.
//!         Rule::fulfill(Response::json(200, &serde_json::json!({"plan": "pro"})))
//!             .url("*/api/account"),
//!         // Tell the server who is asking.
//!         Rule::modify().set_header("X-Test-Run", "42").url("https://example.com/*"),
//!     ])
//!     .await?;
//!
//! page.goto("https://example.com").await?;
//! println!("{} requests seen", interception.log().len());
//! interception.stop().await?;
//! # Ok(())
//! # }
//! ```

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;
use tokio::task::{JoinHandle, JoinSet};

use super::core::{BrowserCore, TabCore, TabInterceptHandle};
#[cfg(feature = "plugins")]
use super::intercept_types::FetchRouter;
use super::intercept_types::{
    InterceptRules, InterceptScope, MockEntry, answer, parse_request, record_log,
};
pub use super::intercept_types::{Outcome, Request, ResourceType, Response, Rule, Seen};
use super::sync::locked;
use super::types::DEFAULT_TIMEOUT;
use crate::error::SeleniumBaseError;

/// Shared per-tab `Fetch` handler used when no plugin `NetRouter` owns the tab.
///
/// Serves both browser-wide rules (`LaunchOptionsBuilder::intercept`,
/// `LaunchOptionsBuilder::fallback_intercept_rule`, `Browser::intercept`) and
/// per-tab rules (`Page::intercept`) over a single `Fetch.enable`.
#[derive(Debug)]
pub(super) struct TabIntercept {
    tab: TabCore,
    include_browser: bool,
    user: Mutex<Option<InterceptRules>>,
    mocks: Mutex<Vec<Arc<MockEntry>>>,
    generation: AtomicU64,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl TabIntercept {
    pub(super) async fn start(
        tab: TabCore,
        scope: InterceptScope,
    ) -> Result<Arc<Self>, SeleniumBaseError> {
        let include_browser = scope.includes_browser();
        // Listen before enabling, so no request is missed.
        let mut events = tab.events();
        let auth = tab.data().browser.proxy_auth();
        auth.mark_intercepted(&tab.data().session);
        let all_urls = "*";
        let enabled = tab
            .execute(
                "Fetch.enable",
                json!({
                    "patterns": [{ "urlPattern": all_urls }],
                    "handleAuthRequests": auth.handles_auth(&tab.data().session),
                }),
            )
            .await;
        if let Err(error) = enabled {
            auth.clear_intercepted(&tab.data().session);
            return Err(error);
        }

        let hub = Arc::new(Self {
            tab,
            include_browser,
            user: Mutex::new(None),
            mocks: Mutex::new(Vec::new()),
            generation: AtomicU64::new(0),
            task: Mutex::new(None),
        });
        let weak = Arc::downgrade(&hub);
        let task = tokio::spawn(async move {
            let mut replies = JoinSet::new();
            while let Some(event) = events.next().await {
                while let Some(res) = replies.try_join_next() {
                    if let Err(error) = res {
                        tracing::debug!(%error, "intercept reply task ended abnormally");
                    }
                }
                if event.method != "Fetch.requestPaused" {
                    continue;
                }
                let Some(hub) = weak.upgrade() else {
                    return;
                };
                let Some(prepared) = hub.prepare_paused(&event.params) else {
                    continue;
                };
                let tab = hub.tab.clone();
                replies.spawn(dispatch_paused(tab, prepared));
            }
        });
        *locked(&hub.task) = Some(task);
        Ok(hub)
    }

    /// Resolves mock and rule matching synchronously in FIFO event order before
    /// handing the CDP reply off to an async task tracked by the hub's `JoinSet`.
    fn prepare_paused(&self, params: &serde_json::Value) -> Option<PreparedPause> {
        let request_id = params["requestId"].as_str()?;
        let request = parse_request(&params["request"], &params["resourceType"]);
        let mocks = locked(&self.mocks).clone();
        let mut mock_rule = None;
        for mock in &mocks {
            if mock_rule.is_some() {
                mock.observe(&request);
            } else {
                mock_rule = mock.handle(&request);
            }
        }
        let user = locked(&self.user).clone();
        let (static_rule, browser_entry) =
            self.tab.data().browser.intercept_state().effective_rule(
                user.as_ref().map(|entry| entry.rules.as_slice()),
                self.include_browser,
                &request,
            );
        let rule = mock_rule.or(static_rule);
        let outcome = rule.as_ref().map_or(Outcome::Continued, Rule::outcome);
        let (method, answer_params) = answer(request_id, &request, rule.as_ref(), &BTreeMap::new());
        let url = request.url.clone();
        match (user.as_ref(), browser_entry.as_ref()) {
            (Some(u), Some(b)) => {
                record_log(&u.log, request.clone(), outcome);
                record_log(&b.log, request, outcome);
            }
            (Some(u), None) => record_log(&u.log, request, outcome),
            (None, Some(b)) => record_log(&b.log, request, outcome),
            (None, None) => {}
        }
        Some(PreparedPause {
            url,
            method,
            params: answer_params,
        })
    }
}

struct PreparedPause {
    url: String,
    method: &'static str,
    params: serde_json::Value,
}

async fn dispatch_paused(tab: TabCore, prepared: PreparedPause) {
    if let Err(error) = tab.execute(prepared.method, prepared.params).await {
        tracing::warn!(url = %prepared.url, %error, "could not answer an intercepted request");
    }
}

impl TabInterceptHandle for TabIntercept {
    fn has_tab_rules(&self) -> bool {
        locked(&self.user).is_some()
    }

    fn has_mocks(&self) -> bool {
        !locked(&self.mocks).is_empty()
    }

    fn include_browser(&self) -> bool {
        self.include_browser
    }

    fn attach_tab(&self, rules: Vec<Rule>) -> (Arc<Mutex<Vec<Seen>>>, u64) {
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let log = Arc::new(Mutex::new(Vec::new()));
        *locked(&self.user) = Some(InterceptRules {
            rules: Arc::new(rules),
            log: Arc::clone(&log),
            generation,
        });
        (log, generation)
    }

    fn detach_tab(&self, generation: u64) -> bool {
        let mut user = locked(&self.user);
        if user.as_ref().map(|entry| entry.generation) != Some(generation) {
            return false;
        }
        *user = None;
        true
    }

    fn attach_mock(&self, entry: Arc<MockEntry>) {
        locked(&self.mocks).push(entry);
    }

    fn detach_mock(&self, id: u64) -> bool {
        let mut mocks = locked(&self.mocks);
        let before = mocks.len();
        mocks.retain(|entry| entry.id() != id);
        mocks.len() != before
    }

    fn shutdown(&self) {
        if let Some(task) = locked(&self.task).take() {
            task.abort();
        }
    }
}

impl Drop for TabIntercept {
    fn drop(&mut self) {
        TabInterceptHandle::shutdown(self);
    }
}

/// Returns the existing `TabIntercept` handle for `tab`'s session or starts one.
pub(in crate::sb_cdp) async fn ensure_tab_intercept(
    browser: &BrowserCore,
    tab: &TabCore,
    scope: InterceptScope,
) -> Result<Arc<dyn TabInterceptHandle>, SeleniumBaseError> {
    if let Some(existing) = locked(&browser.inner().tab_intercepts)
        .get(&*tab.data().session)
        .cloned()
    {
        return Ok(existing);
    }
    let hub: Arc<dyn TabInterceptHandle> = TabIntercept::start(tab.clone(), scope).await?;
    locked(&browser.inner().tab_intercepts)
        .insert(tab.data().session.to_string(), Arc::clone(&hub));
    Ok(hub)
}

/// Detaches per-tab rules of `generation`, shutting down the hub if nothing else needs it.
pub(in crate::sb_cdp) async fn detach_tab_intercept(
    browser: &BrowserCore,
    tab: &TabCore,
    hub: &Arc<dyn TabInterceptHandle>,
    generation: u64,
) -> Result<(), SeleniumBaseError> {
    if !hub.detach_tab(generation) {
        return Ok(());
    }
    if hub.has_mocks()
        || (hub.include_browser() && browser.inner().intercept.has_any_browser_wide())
    {
        return Ok(());
    }
    let removed = {
        let mut intercepts = locked(&browser.inner().tab_intercepts);
        if intercepts
            .get(&*tab.data().session)
            .is_some_and(|current| Arc::ptr_eq(current, hub))
        {
            intercepts.remove(&*tab.data().session)
        } else {
            None
        }
    };
    if let Some(hub) = removed {
        hub.shutdown();
        tab.end_interception().await?;
    }
    Ok(())
}

/// Detaches the stateful network mock matching `mock_id`, tearing down the hub if idle.
pub(in crate::sb_cdp) async fn detach_tab_mock(
    browser: &BrowserCore,
    tab: &TabCore,
    hub: &Arc<dyn TabInterceptHandle>,
    mock_id: u64,
) -> Result<(), SeleniumBaseError> {
    if !hub.detach_mock(mock_id) {
        return Ok(());
    }
    if hub.has_tab_rules()
        || hub.has_mocks()
        || (hub.include_browser() && browser.inner().intercept.has_any_browser_wide())
    {
        return Ok(());
    }
    let removed = {
        let mut intercepts = locked(&browser.inner().tab_intercepts);
        if intercepts
            .get(&*tab.data().session)
            .is_some_and(|current| Arc::ptr_eq(current, hub))
        {
            intercepts.remove(&*tab.data().session)
        } else {
            None
        }
    };
    if let Some(hub) = removed {
        hub.shutdown();
        tab.end_interception().await?;
    }
    Ok(())
}

/// Clears a runtime browser-wide interception matching `generation` and tears down idle hubs.
pub(in crate::sb_cdp) async fn clear_browser_intercept(
    browser: &BrowserCore,
    generation: u64,
) -> Result<(), SeleniumBaseError> {
    let inner = browser.inner();
    if !inner.intercept.clear_browser(generation) {
        return Ok(());
    }
    let sessions: Vec<(String, Arc<str>)> = locked(&inner.sessions)
        .iter()
        .map(|(id, session)| (id.clone(), Arc::clone(session)))
        .collect();
    let still_browser_wide = inner.intercept.has_any_browser_wide();
    for (id, session) in sessions {
        #[cfg(feature = "plugins")]
        if let Some(router) = browser.plugin_router(&session) {
            router.apply_box().await?;
            continue;
        }
        let stale = {
            let mut intercepts = locked(&inner.tab_intercepts);
            match intercepts.get(&*session) {
                Some(hub)
                    if !hub.has_tab_rules()
                        && !hub.has_mocks()
                        && (!hub.include_browser() || !still_browser_wide) =>
                {
                    intercepts.remove(&*session)
                }
                _ => None,
            }
        };
        if let Some(hub) = stale {
            hub.shutdown();
            let tab = TabCore::new(browser.clone(), id.into(), session, DEFAULT_TIMEOUT);
            tab.end_interception().await?;
        }
    }
    Ok(())
}

/// A running per-page interception; see the `intercept` module docs.
///
/// Stops when [`stop`](Self::stop)ped or dropped. When browser-wide rules are
/// active, stopping this handle falls back to those rules instead of disabling
/// interception on the tab.
#[derive(Debug)]
pub struct Interception {
    tab: TabCore,
    generation: u64,
    log: Arc<Mutex<Vec<Seen>>>,
    hub: Option<Arc<dyn TabInterceptHandle>>,
    /// The tab's plugin router when the rules run inside it.
    #[cfg(feature = "plugins")]
    router: Option<Arc<dyn FetchRouter>>,
}

/// A running browser-wide interception started by [`Browser::intercept`](super::Browser::intercept).
///
/// Covers all currently attached tabs and, while
/// [`LaunchOptionsBuilder::intercept_new_tabs`](super::LaunchOptionsBuilder::intercept_new_tabs)
/// (or [`Browser::set_new_tab_interception`](super::Browser::set_new_tab_interception)) is
/// enabled, newly opened / `target="_blank"` popup tabs. Stops when
/// [`stop`](Self::stop)ped or dropped.
#[derive(Debug)]
pub struct BrowserInterception {
    browser: BrowserCore,
    generation: u64,
    log: Arc<Mutex<Vec<Seen>>>,
    stopped: bool,
}

impl BrowserInterception {
    pub(super) fn new(browser: BrowserCore, generation: u64, log: Arc<Mutex<Vec<Seen>>>) -> Self {
        Self {
            browser,
            generation,
            log,
            stopped: false,
        }
    }

    /// Every request seen so far across intercepted tabs and how it was
    /// answered, oldest first (up to ten thousand).
    #[must_use]
    pub fn log(&self) -> Vec<Seen> {
        locked(&self.log).clone()
    }

    /// Stops this browser-wide interception; tabs keep any active per-tab or
    /// launch rules.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses.
    pub async fn stop(mut self) -> Result<(), SeleniumBaseError> {
        self.stopped = true;
        clear_browser_intercept(&self.browser, self.generation).await
    }
}

impl Drop for BrowserInterception {
    fn drop(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        let browser = self.browser.clone();
        let generation = self.generation;
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                if let Err(error) = clear_browser_intercept(&browser, generation).await {
                    tracing::debug!(generation, %error, "could not stop browser interception on drop");
                }
            });
        }
    }
}

/// Starts answering `tab`'s requests according to `rules`.
pub(in crate::sb_cdp) async fn intercept_page(
    tab: TabCore,
    rules: Vec<Rule>,
) -> Result<Interception, SeleniumBaseError> {
    // A tab whose plugins watch the network has a router that owns its
    // `Fetch`: the rules run inside it, in front of the plugins.
    #[cfg(feature = "plugins")]
    if let Some(router) = tab.data().browser.plugin_router(&tab.data().session) {
        let (log, generation) = router.attach_user_box(rules).await?;
        return Ok(Interception {
            tab,
            generation,
            log,
            hub: None,
            router: Some(router),
        });
    }

    let browser = tab.data().browser.clone();
    let hub = ensure_tab_intercept(
        &browser,
        &tab,
        InterceptScope::from_bool(browser.includes_browser_intercept(&tab.data().id)),
    )
    .await?;
    let (log, generation) = hub.attach_tab(rules);
    Ok(Interception {
        tab,
        generation,
        log,
        hub: Some(hub),
        #[cfg(feature = "plugins")]
        router: None,
    })
}

impl Interception {
    /// Every request seen so far and how it was answered, oldest first (up to
    /// ten thousand).
    #[must_use]
    pub fn log(&self) -> Vec<Seen> {
        locked(&self.log).clone()
    }

    /// Stops this per-page interception; browser-wide rules (if any) stay active.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses.
    pub async fn stop(mut self) -> Result<(), SeleniumBaseError> {
        #[cfg(feature = "plugins")]
        if let Some(router) = self.router.take() {
            return router.detach_user_box(self.generation).await;
        }
        if let Some(hub) = self.hub.take() {
            return detach_tab_intercept(
                &self.tab.data().browser,
                &self.tab,
                &hub,
                self.generation,
            )
            .await;
        }
        Ok(())
    }
}

impl Drop for Interception {
    fn drop(&mut self) {
        #[cfg(feature = "plugins")]
        if let Some(router) = self.router.take() {
            let generation = self.generation;
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime.spawn(async move {
                    // The tab may already be gone; log and finish cleanly.
                    if let Err(error) = router.detach_user_box(generation).await {
                        tracing::debug!(generation, %error, "could not detach user interception on drop");
                    }
                });
            }
            return;
        }

        let Some(hub) = self.hub.take() else { return };
        let tab = self.tab.clone();
        let generation = self.generation;
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                // The page may already be gone; log and finish cleanly.
                if let Err(error) =
                    detach_tab_intercept(&tab.data().browser, &tab, &hub, generation).await
                {
                    tracing::debug!(%error, "could not disable Fetch interception on drop");
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use serde_json::{Value, json};

    use super::super::browser::Browser;
    use super::super::mock::{Call, MockCtrl};
    use super::Rule;

    fn sent_headers(call: &Call) -> BTreeMap<String, String> {
        call.params["headers"]
            .as_array()
            .expect("JSON value should be an array")
            .iter()
            .map(|h| {
                (
                    h["name"]
                        .as_str()
                        .expect("JSON value should be a string")
                        .to_owned(),
                    h["value"]
                        .as_str()
                        .expect("JSON value should be a string")
                        .to_owned(),
                )
            })
            .collect()
    }

    async fn wait_for(mock: &MockCtrl, method: &str, min_len: usize) -> Vec<Call> {
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let calls = mock.calls_to(method);
                if calls.len() >= min_len {
                    return calls;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("expected CDP call did not arrive in time")
    }

    fn emit_doc_request(mock: &MockCtrl, request_id: &str, session: &str) {
        mock.emit(
            "Fetch.requestPaused",
            json!({
                "requestId": request_id,
                "resourceType": "Document",
                "request": {
                    "url": "https://example.test/client-hints",
                    "method": "GET",
                    "headers": {
                        "Accept": "text/html",
                        "Sec-CH-UA": "\"Chromium\"",
                        "sec-ch-ua-platform": "\"macOS\"",
                        "Viewport-Width": "1440"
                    }
                }
            }),
            Some(session),
        );
    }

    fn mock_page_attach(mock: &MockCtrl, target_id: &str, session_id: &str) {
        mock.reply(
            "Target.getTargets",
            json!({
                "targetInfos": [{ "targetId": target_id, "type": "page", "url": "about:blank", "title": "" }]
            }),
        );
        mock.reply("Target.attachToTarget", json!({ "sessionId": session_id }));
        mock.reply(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "identifier": "1" }),
        );
        mock.reply("Runtime.evaluate", Value::Object(serde_json::Map::new()));
    }

    #[tokio::test]
    async fn browser_intercept_composes_with_tab_intercept_and_survives_tab_stop() {
        let (browser, mock) = Browser::new_mocked();
        mock_page_attach(&mock, "T1", "S1");
        let page = browser
            .default_page()
            .await
            .expect("default page should succeed");

        let browser_handle = browser
            .intercept(vec![
                Rule::modify()
                    .remove_header_prefix("sec-ch-")
                    .remove_header("viewport-width"),
            ])
            .await
            .expect("intercept should succeed");
        assert_eq!(mock.calls_to("Fetch.enable").len(), 1);
        assert_eq!(mock.calls_to("Target.setAutoAttach").len(), 1);

        emit_doc_request(&mock, "R1", "S1");
        let continued = wait_for(&mock, "Fetch.continueRequest", 1).await;
        assert_eq!(
            sent_headers(&continued[0]),
            BTreeMap::from([("Accept".to_owned(), "text/html".to_owned())])
        );

        let tab_handle = page
            .intercept(vec![
                Rule::modify()
                    .set_header("Sec-CH-UA", "\"Custom\"")
                    .set_header("X-Tab", "1"),
            ])
            .await
            .expect("intercept should succeed");
        emit_doc_request(&mock, "R2", "S1");
        let continued = wait_for(&mock, "Fetch.continueRequest", 2).await;
        assert_eq!(
            sent_headers(&continued[1]),
            BTreeMap::from([
                ("Accept".to_owned(), "text/html".to_owned()),
                ("Sec-CH-UA".to_owned(), "\"Custom\"".to_owned()),
                ("X-Tab".to_owned(), "1".to_owned()),
            ])
        );

        tab_handle.stop().await.expect("stop session or service");
        assert_eq!(
            mock.calls_to("Fetch.disable").len(),
            0,
            "stopping per-tab rules keeps browser-wide rules active"
        );
        emit_doc_request(&mock, "R3", "S1");
        let continued = wait_for(&mock, "Fetch.continueRequest", 3).await;
        assert_eq!(
            sent_headers(&continued[2]),
            BTreeMap::from([("Accept".to_owned(), "text/html".to_owned())])
        );

        browser_handle
            .stop()
            .await
            .expect("stop session or service");
        assert_eq!(mock.calls_to("Fetch.disable").len(), 1);
    }

    #[tokio::test]
    async fn popup_target_auto_prepares_before_resuming_when_browser_intercept_is_active() {
        let (browser, mock) = Browser::new_mocked();
        mock.reply(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "identifier": "1" }),
        );
        mock.reply("Runtime.evaluate", Value::Object(serde_json::Map::new()));

        let handle = browser
            .intercept(vec![Rule::modify().remove_header_prefix("sec-ch-")])
            .await
            .expect("intercept should succeed");
        mock.emit(
            "Target.attachedToTarget",
            json!({
                "sessionId": "S-POP",
                "waitingForDebugger": true,
                "targetInfo": {
                    "targetId": "POP1",
                    "type": "page",
                    "openerId": "T1",
                    "url": "https://example.test/client-hints"
                }
            }),
            None,
        );

        let _resumed = wait_for(&mock, "Runtime.runIfWaitingForDebugger", 1).await;
        let all = mock.calls();
        let fetch_idx = all
            .iter()
            .position(|call| {
                call.method == "Fetch.enable" && call.session_id.as_deref() == Some("S-POP")
            })
            .expect("popup must enable Fetch before resuming");
        let resume_idx = all
            .iter()
            .position(|call| {
                call.method == "Runtime.runIfWaitingForDebugger"
                    && call.session_id.as_deref() == Some("S-POP")
            })
            .expect("popup must resume");
        assert!(
            fetch_idx < resume_idx,
            "Fetch.enable must run before resume"
        );
        assert_eq!(handle.log().len(), 0);
    }

    #[tokio::test]
    async fn intercept_new_tabs_false_skips_auto_preparing_popup_targets() {
        let (browser, mock) = Browser::new_mocked();
        browser
            .set_new_tab_interception(super::super::NewTabInterception::Disabled)
            .await
            .expect("set new tab interception should succeed");
        let handle = browser
            .intercept(vec![Rule::modify().remove_header_prefix("sec-ch-")])
            .await
            .expect("intercept should succeed");
        mock.emit(
            "Target.attachedToTarget",
            json!({
                "sessionId": "S-POP",
                "waitingForDebugger": true,
                "targetInfo": {
                    "targetId": "POP2",
                    "type": "page",
                    "openerId": "T1",
                    "url": "https://example.test/client-hints"
                }
            }),
            None,
        );

        // With `intercept_new_tabs(false)` and no plugins, `setAutoAttach` was not started;
        // verify neither `Target.setAutoAttach` nor `Fetch.enable` was sent for the popup.
        tokio::task::yield_now().await;
        assert_eq!(mock.calls_to("Target.setAutoAttach").len(), 0);
        assert_eq!(mock.calls_to("Fetch.enable").len(), 0);
        assert_eq!(
            browser.new_tab_interception(),
            super::super::NewTabInterception::Disabled
        );
        assert_eq!(handle.log().len(), 0);
    }
}
