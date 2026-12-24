//! The session behind the Pure CDP server: a browser and the tab in use.

use serde_json::Value;

use crate::error::SeleniumBaseError;
use crate::mcp::ctx::Closeable;
use crate::mcp::devtools::DevSession;
use crate::mcp::network_watch::{FailureDrain, NetworkWatch};
use crate::sb_cdp::{Browser, HarRecorder, Page};

/// The session behind the Pure CDP server: a browser and the tab in use.
#[derive(Debug)]
pub struct Cdp {
    pub(super) browser: Browser,
    pub(super) page: Page,
    pub(super) network: Option<NetworkWatch>,
    pub(super) har: Option<HarRecorder>,
}

impl DevSession for Cdp {
    fn engine(&self) -> &'static str {
        "cdp"
    }

    async fn evaluate(&mut self, expression: &str) -> Result<Value, SeleniumBaseError> {
        self.page.evaluate(expression).await
    }

    async fn screenshot(&mut self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.page.screenshot().await
    }

    async fn cookie_names(&mut self) -> Result<Vec<String>, SeleniumBaseError> {
        Ok(self
            .page
            .cookies()
            .all()
            .await?
            .into_iter()
            .map(|cookie| cookie.name)
            .collect())
    }

    async fn page_errors(&mut self) -> Result<Vec<String>, SeleniumBaseError> {
        self.page.js_errors().await
    }

    async fn watch_network(&mut self) -> Result<bool, SeleniumBaseError> {
        if self
            .network
            .as_ref()
            .is_some_and(|watch| watch.matches_target(self.page.id()))
        {
            return Ok(true);
        }
        // A watch of another tab is dropped here, which stops it.
        self.network = Some(NetworkWatch::start_cdp_page(&self.page).await?);
        Ok(true)
    }

    fn network_failures(&mut self, clear: bool) -> Option<(Vec<Value>, usize)> {
        let drain = if clear {
            FailureDrain::Clear
        } else {
            FailureDrain::Keep
        };
        self.network.as_ref().map(|watch| watch.failures(drain))
    }
}

impl Cdp {
    /// Serves an existing browser, starting on its first tab.
    ///
    /// Use this to expose a browser you launched or connected to yourself,
    /// instead of letting `start_browser` launch one.
    ///
    /// # Errors
    ///
    /// Returns an error if the browser has no tab to start on.
    pub async fn attach(browser: Browser) -> Result<Self, SeleniumBaseError> {
        let page = browser.default_page().await?;
        Ok(Self {
            browser,
            page,
            network: None,
            har: None,
        })
    }
}

impl Closeable for Cdp {
    async fn close(self) {
        // The server is shutting down; there is nobody left to report to.
        if let Err(error) = self.browser.close().await {
            tracing::debug!(%error, "cdp session close during shutdown failed");
        }
    }
}
