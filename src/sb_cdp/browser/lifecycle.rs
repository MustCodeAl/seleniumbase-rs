use super::super::channel::{CdpInbox, CdpTransport};
use super::super::core::BrowserCore;
use super::state::Browser;

impl Browser {
    /// Drives a page over a DevTools channel the caller carries, such as the
    /// in-process one of a webview an app embeds; see `CdpTransport`.
    ///
    /// Commands leave through `transport`; the browser's answers and events
    /// must be given to the returned `CdpInbox`. Nothing is sent until the
    /// browser is used, so wire the inbox first. The channel is page-scoped:
    /// [`default_page`](Self::default_page) is its page, prepared the way the
    /// library prepares every tab it drives, and its commands go out with no
    /// `sessionId`. [`execute`](Self::execute) also reaches that page's agent.
    ///
    /// Such a browser opens no tabs and no browser contexts (those need the
    /// browser target), has no DevTools endpoint (the port is `0`), and
    /// [`close`](Self::close) only ends the channel: the page is the app's,
    /// and what was set in it stays.
    ///
    /// # Examples
    ///
    /// A transport that hands every command to a task standing in for the
    /// embedder's channel (CEF's DevTools message observer, WebView2's
    /// completion handlers), which answers through the inbox:
    ///
    /// ```
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// use seleniumbase_rs::sb_cdp::{Browser, CdpRequest, TransportError};
    /// use serde_json::json;
    /// use tokio::sync::mpsc;
    ///
    /// let (outgoing, mut agent) = mpsc::unbounded_channel::<CdpRequest>();
    /// let (browser, inbox) =
    ///     Browser::over_channel(move |request: CdpRequest| -> Result<(), TransportError> {
    ///         outgoing.send(request).map_err(|_| "the webview is gone".into())
    ///     });
    /// tokio::spawn(async move {
    ///     while let Some(request) = agent.recv().await {
    ///         // A real channel hands `request.to_json()` to the browser and
    ///         // gives what comes back to `inbox.deliver` or `inbox.respond`.
    ///         inbox.respond(request.id, Ok(json!({ "result": { "value": 2 } })));
    ///     }
    /// });
    ///
    /// let answer = browser
    ///     .execute("Runtime.evaluate", json!({ "expression": "1 + 1" }))
    ///     .await?;
    /// assert_eq!(answer["result"]["value"], 2);
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn over_channel(transport: impl CdpTransport) -> (Self, CdpInbox) {
        let (core, inbox) = BrowserCore::over_channel(transport);
        (Self::from_core(core), inbox)
    }

    /// Creates a browser that talks to a scripted mock instead of Chrome.
    ///
    /// For testing code that drives pages. The returned `MockCtrl` scripts
    /// the browser's answers and records what it was asked.
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn new_mocked() -> (Self, super::super::mock::MockCtrl) {
        let (core, ctrl) = BrowserCore::new_mocked();
        (Self::from_core(core), ctrl)
    }

    #[cfg(test)]
    pub(crate) fn from_parts(
        client: std::sync::Arc<super::super::client::Client>,
        process: Option<tokio::process::Child>,
        profile: Option<tempfile::TempDir>,
        guard: Option<crate::common::orphan_guard::OrphanGuard>,
        (host, port): (String, u16),
        ws_url: String,
        options: super::super::launch::LaunchOptions,
    ) -> Self {
        Self::from_core(BrowserCore::from_parts(
            client,
            process,
            profile,
            guard,
            (host, port),
            ws_url,
            options,
        ))
    }
}
