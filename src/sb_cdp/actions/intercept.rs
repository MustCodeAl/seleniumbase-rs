//! Rule-based interception of a page's network requests.
//!
//! [`Page::intercept`] pauses every request the page makes and answers it
//! according to the first [`Rule`] that matches: block it, serve a made-up
//! response instead of going to the network, or send it on with a changed
//! header, URL, method or body. Requests no rule matches go through untouched.
//!
//! Interception is per page: other tabs are not affected. (For a header
//! override across the whole browser, see
//! `CdpReactor`.)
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
use std::sync::{Arc, Mutex};

use serde_json::json;
use tokio::task::JoinHandle;

use super::core::TabCore;
#[cfg(feature = "plugins")]
use super::intercept_types::FetchRouter;
use super::intercept_types::{LOG_LIMIT, answer, parse_request};
pub use super::intercept_types::{Outcome, Request, ResourceType, Response, Rule, Seen};
use super::page::Page;
use super::sync::locked;
use crate::error::SeleniumBaseError;

/// A running interception; see the `intercept` module docs.
///
/// Stops when [`stop`](Self::stop)ped or dropped.
#[derive(Debug)]
pub struct Interception {
    tab: TabCore,
    task: Option<JoinHandle<()>>,
    log: Arc<Mutex<Vec<Seen>>>,
    /// The tab's plugin router when the rules run inside it, and which of its
    /// attachments is ours.
    #[cfg(feature = "plugins")]
    router: Option<(Arc<dyn FetchRouter>, u64)>,
}

impl Page {
    /// Starts answering this page's requests according to `rules`.
    ///
    /// Rules are tried in order and the first match wins. A page can have one
    /// interception at a time; starting another replaces the first.
    ///
    /// When the browser was launched with plugins that watch the network, the
    /// rules run in front of them. A rule that blocks or answers a request
    /// settles it, and the plugins are not asked. A request the rules let go
    /// reaches the plugins: a block by any of them fails it, and the headers
    /// their rules add go under the ones a [`modify`](Rule::modify) rule sets.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses.
    pub async fn intercept(&self, rules: Vec<Rule>) -> Result<Interception, SeleniumBaseError> {
        let tab = self.core().clone();
        // A tab whose plugins watch the network has a router that owns its
        // `Fetch`: the rules run inside it, in front of the plugins.
        #[cfg(feature = "plugins")]
        if let Some(router) = tab.data().browser.plugin_router(&tab.data().session) {
            let (log, generation) = router.attach_user_box(rules).await?;
            return Ok(Interception {
                tab,
                task: None,
                log,
                router: Some((router, generation)),
            });
        }

        // Listen before enabling, so no request is missed.
        let mut events = tab.events();
        let auth = tab.data().browser.proxy_auth();
        auth.mark_intercepted(&tab.data().session);
        let enabled = tab
            .execute(
                "Fetch.enable",
                json!({
                    "patterns": [{ "urlPattern": "*" }],
                    "handleAuthRequests": auth.handles_auth(&tab.data().session),
                }),
            )
            .await;
        if let Err(error) = enabled {
            auth.clear_intercepted(&tab.data().session);
            return Err(error);
        }

        let log = Arc::new(Mutex::new(Vec::new()));
        let task_log = Arc::clone(&log);
        let task_tab = tab.clone();
        let task = tokio::spawn(async move {
            while let Some(event) = events.next().await {
                if event.method != "Fetch.requestPaused" {
                    continue;
                }
                let Some(request_id) = event.params["requestId"].as_str() else {
                    continue;
                };
                let request =
                    parse_request(&event.params["request"], &event.params["resourceType"]);
                let rule = rules.iter().find(|rule| rule.matches(&request));
                let outcome = rule.map_or(Outcome::Continued, Rule::outcome);

                let (method, params) = answer(request_id, &request, rule, &BTreeMap::new());
                let answered = task_tab.execute(method, params).await;
                if let Err(error) = answered {
                    tracing::warn!(url = %request.url, %error, "could not answer an intercepted request");
                }

                let mut seen = locked(&task_log);
                if seen.len() < LOG_LIMIT {
                    seen.push(Seen { request, outcome });
                }
            }
        });

        Ok(Interception {
            tab,
            task: Some(task),
            #[cfg(feature = "plugins")]
            router: None,
            log,
        })
    }
}

impl Interception {
    /// Every request seen so far and how it was answered, oldest first (up to
    /// ten thousand).
    #[must_use]
    pub fn log(&self) -> Vec<Seen> {
        locked(&self.log).clone()
    }

    /// Stops intercepting; later requests go straight to the network.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses.
    pub async fn stop(mut self) -> Result<(), SeleniumBaseError> {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        #[cfg(feature = "plugins")]
        if let Some((router, generation)) = self.router.take() {
            return router.detach_user_box(generation).await;
        }

        self.tab.end_interception().await
    }
}

impl Drop for Interception {
    fn drop(&mut self) {
        #[cfg(feature = "plugins")]
        if let Some((router, generation)) = self.router.take() {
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

        let Some(task) = self.task.take() else { return };
        task.abort();
        let tab = self.tab.clone();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                // The page may already be gone; log and finish cleanly.
                if let Err(error) = tab.end_interception().await {
                    tracing::debug!(%error, "could not disable Fetch interception on drop");
                }
            });
        }
    }
}
