//! Stateful per-URL network mocking layered over CDP `Fetch` interception.
//!
//! [`NetworkMock`] models a WebdriverIO-style stateful request mock on a single
//! [`Page`](super::Page): start observing with [`Page::mock_network`](super::Page::mock_network),
//! queue one-shot overrides ([`NetworkMock::respond_once`], [`NetworkMock::abort_once`],
//! [`NetworkMock::redirect_once`]) or set a sticky behavior ([`NetworkMock::respond`],
//! [`NetworkMock::abort`], [`NetworkMock::redirect`]), inspect recorded matching requests via
//! [`NetworkMock::calls`], and remove the mock with [`NetworkMock::restore`].

use std::sync::Arc;

use super::core::{TabCore, TabInterceptHandle};
use super::intercept::{detach_tab_mock, ensure_tab_intercept};
use super::intercept_types::{InterceptScope, MockAction, MockEntry, Request, Response};
use crate::error::SeleniumBaseError;

/// A live, stateful network mock attached to a [`Page`](super::Page).
///
/// Created by [`Page::mock_network`](super::Page::mock_network) in observe-only mode:
/// matching requests are recorded and allowed through until a behavior is configured.
/// Queued `*_once` overrides run FIFO before falling back to any sticky override; setting
/// a new sticky override replaces any queued `*_once` overrides. Dropping or calling
/// [`restore`](Self::restore) detaches the mock and disables CDP `Fetch` interception when
/// no other rules or mocks remain on the tab.
#[derive(Debug)]
pub struct NetworkMock {
    tab: TabCore,
    entry: Arc<MockEntry>,
    hub: Option<Arc<dyn TabInterceptHandle>>,
}

pub(in crate::sb_cdp) async fn mock_page_network(
    tab: TabCore,
    url_glob: String,
    method_filter: Option<&str>,
) -> Result<NetworkMock, SeleniumBaseError> {
    if url_glob.trim().is_empty() {
        return Err(SeleniumBaseError::invalid_config(
            "mock_network: url_glob must not be empty",
        ));
    }
    let browser = tab.data().browser.clone();
    let hub = ensure_tab_intercept(
        &browser,
        &tab,
        InterceptScope::from_bool(browser.includes_browser_intercept(&tab.data().id)),
    )
    .await?;
    let entry = Arc::new(MockEntry::new(url_glob, method_filter));
    hub.attach_mock(Arc::clone(&entry));
    Ok(NetworkMock {
        tab,
        entry,
        hub: Some(hub),
    })
}

impl NetworkMock {
    /// The URL glob pattern this mock matches against.
    #[must_use]
    pub fn url_pattern(&self) -> &str {
        self.entry.url_glob()
    }

    /// Restricts matching to a single HTTP method (case-insensitive, e.g. `"GET"`).
    /// Passing `None` matches every HTTP method.
    pub fn filter_method(&self, method: Option<&str>) {
        self.entry.set_method_filter(method);
    }

    /// Sets a sticky synthetic response for all future matching requests.
    ///
    /// Replaces any queued `*_once` overrides while preserving recorded call history.
    pub fn respond(&self, response: Response) {
        self.entry.with_state(|state| {
            state.once.clear();
            state.sticky = Some(MockAction::Respond(response));
        });
    }

    /// Queues a one-shot synthetic response for the next matching request.
    pub fn respond_once(&self, response: Response) {
        self.entry.with_state(|state| {
            state.once.push_back(MockAction::Respond(response));
        });
    }

    /// Fails all future matching requests before they reach the network.
    ///
    /// Replaces any queued `*_once` overrides while preserving recorded call history.
    pub fn abort(&self) {
        self.entry.with_state(|state| {
            state.once.clear();
            state.sticky = Some(MockAction::Abort);
        });
    }

    /// Queues a one-shot failure for the next matching request.
    pub fn abort_once(&self) {
        self.entry.with_state(|state| {
            state.once.push_back(MockAction::Abort);
        });
    }

    /// Redirects all future matching requests to `target_url`.
    ///
    /// Replaces any queued `*_once` overrides while preserving recorded call history.
    pub fn redirect(&self, target_url: impl Into<String>) {
        let target = target_url.into();
        self.entry.with_state(|state| {
            state.once.clear();
            state.sticky = Some(MockAction::Redirect(target));
        });
    }

    /// Queues a one-shot redirect to `target_url` for the next matching request.
    pub fn redirect_once(&self, target_url: impl Into<String>) {
        let target = target_url.into();
        self.entry.with_state(|state| {
            state.once.push_back(MockAction::Redirect(target));
        });
    }

    /// Snapshot of every matching request recorded so far, oldest first (up to 10,000).
    #[must_use]
    pub fn calls(&self) -> Vec<Request> {
        self.entry.with_state(|state| state.calls.clone())
    }

    /// Number of matching requests recorded so far.
    #[must_use]
    pub fn call_count(&self) -> usize {
        self.entry.with_state(|state| state.calls.len())
    }

    /// Clears recorded matching call history while keeping configured mock behaviors.
    pub fn clear(&self) {
        self.entry.with_state(|state| state.calls.clear());
    }

    /// Clears queued and sticky mock behaviors, returning to observe-only mode while
    /// preserving recorded call history.
    pub fn reset(&self) {
        self.entry.with_state(|state| {
            state.once.clear();
            state.sticky = None;
        });
    }

    /// Detaches this mock from the page and tears down `Fetch` interception if idle.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if disabling `Fetch`
    /// fails on the browser.
    pub async fn restore(mut self) -> Result<(), SeleniumBaseError> {
        if let Some(hub) = self.hub.take() {
            detach_tab_mock(&self.tab.data().browser, &self.tab, &hub, self.entry.id()).await?;
        }
        Ok(())
    }
}

impl Drop for NetworkMock {
    fn drop(&mut self) {
        let Some(hub) = self.hub.take() else { return };
        let tab = self.tab.clone();
        let id = self.entry.id();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                if let Err(error) = detach_tab_mock(&tab.data().browser, &tab, &hub, id).await {
                    tracing::debug!(mock_id = id, %error, "could not detach network mock on drop");
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::base::options::DeviceMetrics;
    use crate::sb_cdp::{Browser, DeviceEmulation, DeviceFormFactor, Response, TouchSupport};

    async fn emit_paused(
        ctrl: &crate::sb_cdp::MockCtrl,
        session: &str,
        request_id: &str,
        url: &str,
        method: &str,
    ) {
        ctrl.emit(
            "Fetch.requestPaused",
            json!({
                "requestId": request_id,
                "request": { "url": url, "method": method, "headers": {} },
                "resourceType": "Fetch",
            }),
            Some(session),
        );
        for _ in 0..200 {
            if ctrl
                .calls()
                .iter()
                .any(|call| call.params["requestId"] == request_id)
            {
                return;
            }
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn network_mock_observe_once_sticky_clear_reset_and_restore() {
        let (browser, ctrl) = Browser::new_mocked();
        let page = browser.default_page().await.expect("default mocked page");
        let session = page.core().data().session.to_string();

        let mock = page
            .mock_network("*/api/todos*")
            .await
            .expect("attach network mock");
        mock.filter_method(Some("get"));

        emit_paused(&ctrl, &session, "r0", "https://app.test/api/todos", "POST").await;
        emit_paused(&ctrl, &session, "r1", "https://app.test/api/todos", "GET").await;
        assert_eq!(mock.call_count(), 1);
        assert_eq!(mock.calls()[0].url, "https://app.test/api/todos");

        mock.respond_once(Response::json(201, &json!({ "step": 1 })));
        mock.abort_once();
        mock.redirect_once("https://app.test/api/v2/todos");
        mock.respond(Response::json(200, &json!({ "sticky": true })));
        emit_paused(
            &ctrl,
            &session,
            "r2",
            "https://app.test/api/todos?a=1",
            "GET",
        )
        .await;

        mock.abort_once();
        mock.redirect_once("https://app.test/api/v2/todos");
        emit_paused(
            &ctrl,
            &session,
            "r3",
            "https://app.test/api/todos?b=2",
            "GET",
        )
        .await;
        emit_paused(
            &ctrl,
            &session,
            "r4",
            "https://app.test/api/todos?c=3",
            "GET",
        )
        .await;
        emit_paused(
            &ctrl,
            &session,
            "r5",
            "https://app.test/api/todos?d=4",
            "GET",
        )
        .await;

        let calls = ctrl.calls();
        assert!(
            calls
                .iter()
                .any(|c| c.method == "Fetch.fulfillRequest" && c.params["requestId"] == "r2")
        );
        assert!(
            calls
                .iter()
                .any(|c| c.method == "Fetch.failRequest" && c.params["requestId"] == "r3")
        );
        assert!(calls.iter().any(|c| {
            c.method == "Fetch.continueRequest"
                && c.params["requestId"] == "r4"
                && c.params["url"] == "https://app.test/api/v2/todos"
        }));
        assert!(
            calls
                .iter()
                .any(|c| c.method == "Fetch.fulfillRequest" && c.params["requestId"] == "r5")
        );

        assert_eq!(mock.call_count(), 5);
        mock.reset();
        assert_eq!(mock.call_count(), 5);
        mock.clear();
        assert_eq!(mock.call_count(), 0);

        mock.restore().await.expect("restore mock");
        assert!(ctrl.calls().iter().any(|c| c.method == "Fetch.disable"));
    }

    #[tokio::test]
    async fn browser_install_and_uninstall_extension_updates_tracked_ids() {
        let (browser, ctrl) = Browser::new_mocked();
        ctrl.reply("Extensions.loadUnpacked", json!({ "id": "ext-abc123" }));
        ctrl.reply("Extensions.uninstall", json!({}));

        let id = browser
            .install_extension("/tmp/my-extension")
            .await
            .expect("install unpacked extension");
        assert_eq!(id, "ext-abc123");
        assert_eq!(browser.extension_ids(), vec!["ext-abc123"]);

        browser
            .uninstall_extension("ext-abc123")
            .await
            .expect("uninstall extension");
        assert_eq!(browser.extension_ids(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn emulation_device_guard_and_throttle_cpu_roundtrip() {
        let (browser, ctrl) = Browser::new_mocked();
        let page = browser.default_page().await.expect("default mocked page");

        let device = DeviceEmulation::preset("iPhone 15").expect("iPhone 15 preset");
        assert_eq!(device.metrics(), DeviceMetrics::new(393, 852, 3.0));
        let guard = page
            .emulation()
            .emulate_device(&device)
            .await
            .expect("apply device emulation");
        page.emulation()
            .throttle_cpu(4.0)
            .await
            .expect("throttle cpu");
        assert!(page.emulation().throttle_cpu(0.5).await.is_err());

        guard.restore().await.expect("restore device emulation");

        let methods: Vec<String> = ctrl.calls().into_iter().map(|c| c.method).collect();
        assert!(
            methods
                .iter()
                .any(|m| m == "Emulation.setDeviceMetricsOverride")
        );
        assert!(
            methods
                .iter()
                .any(|m| m == "Emulation.setTouchEmulationEnabled")
        );
        assert!(
            methods
                .iter()
                .any(|m| m == "Emulation.setUserAgentOverride")
        );
        assert!(
            methods
                .iter()
                .any(|m| m == "Emulation.setCPUThrottlingRate")
        );
        assert!(
            methods
                .iter()
                .any(|m| m == "Emulation.clearDeviceMetricsOverride")
        );
    }

    #[tokio::test]
    async fn overlapping_mocks_preserve_losing_mock_once_queue() {
        let (browser, ctrl) = Browser::new_mocked();
        let page = browser.default_page().await.expect("default mocked page");
        let session = page.core().data().session.to_string();

        let first = page
            .mock_network("*/api/items*")
            .await
            .expect("attach first mock");
        let second = page
            .mock_network("*/api/*")
            .await
            .expect("attach overlapping second mock");

        first.respond_once(Response::json(201, &json!({ "owner": "first" })));
        second.respond_once(Response::json(202, &json!({ "owner": "second" })));

        for (req_id, url) in [
            ("ov1", "https://app.test/api/items/1"),
            ("ov2", "https://app.test/api/items/2"),
            ("ov3", "https://app.test/api/items/3"),
        ] {
            emit_paused(&ctrl, &session, req_id, url, "GET").await;
        }

        let calls = ctrl.calls();
        assert!(calls.iter().any(|c| {
            c.method == "Fetch.fulfillRequest"
                && c.params["requestId"] == "ov1"
                && c.params["responseCode"] == 201
        }));
        assert!(
            calls.iter().any(|c| {
                c.method == "Fetch.fulfillRequest"
                    && c.params["requestId"] == "ov2"
                    && c.params["responseCode"] == 202
            }),
            "second mock's once action must not be dropped when first mock matched ov1"
        );
        assert!(
            calls
                .iter()
                .any(|c| c.method == "Fetch.continueRequest" && c.params["requestId"] == "ov3")
        );
        assert_eq!(first.call_count(), 3);
        assert_eq!(second.call_count(), 3);

        first.restore().await.expect("restore first mock");
        second.restore().await.expect("restore second mock");
        assert!(ctrl.calls().iter().any(|c| c.method == "Fetch.disable"));
    }

    #[tokio::test]
    async fn network_mock_preserves_fifo_order_for_back_to_back_events() {
        let (browser, ctrl) = Browser::new_mocked();
        let page = browser.default_page().await.expect("default mocked page");
        let session = page.core().data().session.to_string();

        let mock = page
            .mock_network("*/api/items*")
            .await
            .expect("attach mock");
        mock.respond_once(Response::json(211, &json!({ "seq": 1 })));
        mock.respond_once(Response::json(212, &json!({ "seq": 2 })));
        mock.respond_once(Response::json(213, &json!({ "seq": 3 })));

        for (req_id, url) in [
            ("fifo1", "https://app.test/api/items/a"),
            ("fifo2", "https://app.test/api/items/b"),
            ("fifo3", "https://app.test/api/items/c"),
        ] {
            ctrl.emit(
                "Fetch.requestPaused",
                json!({
                    "requestId": req_id,
                    "request": { "url": url, "method": "GET", "headers": {} },
                    "resourceType": "Fetch",
                }),
                Some(&session),
            );
        }
        for _ in 0..400 {
            let done = ["fifo1", "fifo2", "fifo3"].iter().all(|id| {
                ctrl.calls()
                    .iter()
                    .any(|c| c.method == "Fetch.fulfillRequest" && c.params["requestId"] == *id)
            });
            if done {
                break;
            }
            tokio::task::yield_now().await;
        }
        let calls = ctrl.calls();
        for (req_id, expected_code) in [("fifo1", 211), ("fifo2", 212), ("fifo3", 213)] {
            assert!(
                calls.iter().any(|c| {
                    c.method == "Fetch.fulfillRequest"
                        && c.params["requestId"] == req_id
                        && c.params["responseCode"] == expected_code
                }),
                "request {req_id} must receive FIFO status {expected_code}"
            );
        }
        let recorded_urls: Vec<String> = mock.calls().into_iter().map(|r| r.url).collect();
        assert_eq!(
            recorded_urls,
            vec![
                "https://app.test/api/items/a",
                "https://app.test/api/items/b",
                "https://app.test/api/items/c",
            ]
        );
        mock.restore().await.expect("restore mock");
    }

    #[tokio::test]
    async fn emulate_device_rolls_back_metrics_and_touch_when_user_agent_fails() {
        let (browser, ctrl) = Browser::new_mocked();
        let page = browser.default_page().await.expect("default mocked page");
        ctrl.fail("Emulation.setUserAgentOverride", "rejected by test");

        let device = DeviceEmulation::desktop(DeviceMetrics::new(390, 844, 3.0))
            .mobile(DeviceFormFactor::Mobile)
            .touch(TouchSupport::Enabled)
            .user_agent("TestAgent/1.0");
        assert!(device.is_mobile());
        assert!(device.has_touch());

        let err = page
            .emulation()
            .emulate_device(&device)
            .await
            .expect_err("user_agent failure must propagate");
        assert!(err.to_string().contains("rejected by test"), "{err}");

        let calls = ctrl.calls();
        assert!(
            calls
                .iter()
                .any(|c| c.method == "Emulation.clearDeviceMetricsOverride"),
            "device metrics must be cleared when user_agent fails"
        );
        assert!(
            calls.iter().any(|c| {
                c.method == "Emulation.setTouchEmulationEnabled" && c.params["enabled"] == false
            }),
            "touch emulation must be disabled when user_agent fails"
        );
    }
}
