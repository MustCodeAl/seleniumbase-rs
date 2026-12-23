//! Recording a page's network traffic as a HAR (HTTP Archive 1.2) file; see
//! [`HarRecorder`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::task::{JoinHandle, JoinSet};

use super::client::{CdpEvent, Events};
use super::core::TabCore;
use super::page::Page;
use crate::error::{ErrorKind, SeleniumBaseError};

mod export;
mod model;
mod replay;
mod stream;
#[cfg(test)]
mod tests;

pub use export::{HarExportFormat, export_netscape_cookies, shell_single_quote};

pub use model::{
    DEFAULT_MAX_CONTENT_BYTES, Har, HarCache, HarContent, HarCookie, HarCreator, HarEntry, HarLog,
    HarNameValue, HarOptions, HarPage, HarPageTimings, HarPostData, HarRequest, HarResponse,
    HarTimings, MAX_CONTENT_BYTES,
};
pub use replay::{HarReplayOptions, HarReplayer, HarUnmatchedPolicy};
pub use stream::{HarCapture, HarStreamFormat, HarStreamStats, HarStreamWriter, SharedBuffer};

use model::{
    AutoAttach, ContentState, EntryState, Follow, MAX_ENTRIES, PageState, abort_and_detach,
    attach_iframes_again, awaits_extra, browser_creator, decoded_len, har_entry, iso_time, let_run,
    millis, page_id, record_iframe, send_to, set_auto_attach, too_large, wall_at_clock,
};

/// A recording of one tab's network traffic, in progress.
///
/// [`Page::start_har`] starts one; [`finish`](Self::finish) stops it and
/// returns the [`Har`], which [`Har::save`] writes as JSON that browsers'
/// developer tools, HAR viewers and proxies such as mitmproxy can open.
/// Response bodies are left out unless [`HarOptions::content`] asks for them.
/// Dropping a recorder stops the recording and discards what it holds.
///
/// # Examples
///
/// ```no_run
/// use seleniumbase_rs::sb_cdp::{Browser, HarOptions, LaunchOptions};
///
/// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
/// let browser = Browser::launch(LaunchOptions::default()).await?;
/// let page = browser.default_page().await?;
///
/// let recorder = page.start_har().await?; // or start_har_with(HarOptions::new().content(true))
/// page.goto("https://example.com").await?;
/// let har = recorder.finish().await?;
///
/// println!("{} requests", har.log.entries.len());
/// har.save("example.har")?;
/// # Ok(())
/// # }
/// ```
///
/// # What is recorded
///
/// Every request the tab and its iframes make while recording, from the
/// DevTools `Network` events: `requestWillBeSent` (the request, and the end of a redirect),
/// `requestWillBeSentExtraInfo` and `responseReceivedExtraInfo` (the headers
/// as they went over the wire, cookies included), `responseReceived` (status,
/// headers, protocol, server address and the connection timing),
/// `dataReceived` (the size of the body), `loadingFinished` and
/// `loadingFailed`. A redirect becomes one entry per hop. A request body the
/// browser left out (one too long, or the file parts of an upload) makes the
/// request's `bodySize` -1, unknown, with a comment saying so. A failed request has
/// status 0 and the browser's error (such as `net::ERR_NAME_NOT_RESOLVED`) in
/// the response's `_error` field, as Chrome's own HAR export writes it. A
/// request still waiting for its response when the recording finishes is kept,
/// with status 0 and a comment saying so.
///
/// A cross-site iframe (an ad, a video player, a captcha) runs in a target of
/// its own, which reports its requests on its own protocol session. The
/// recorder attaches to each such iframe as it appears, iframes inside it
/// included, and records its requests with the tab's. A new iframe waits
/// until the recorder has turned on its `Network` events, which takes one
/// round trip to the browser. Requests of service workers, and of other
/// workers that run as targets of their own, are not recorded.
///
/// Each top-level navigation starts a new page (`log.pages`), titled with its
/// URL, with `onContentLoad` and `onLoad` from the `Page` domain's events.
/// `timings` split each request into `blocked`, `dns`, `connect` (`ssl`
/// included, as HAR 1.2 asks), `send`, `wait` and `receive`; a phase that did
/// not happen, such as `dns` on a reused connection, is -1. Without the
/// browser's connection timing (a response from the cache), only `wait` and
/// `receive` are known. Header and body sizes are not reported by the browser
/// apart, so `headersSize` and `bodySize` are -1 and the bytes received are in
/// the response's `_transferSize`, again as in Chrome's export.
///
/// Recording enables the `Network` domain for the tab and leaves it enabled
/// after [`finish`](Self::finish), because other features of the tab may use
/// it too. It turns on `Target.setAutoAttach` for the tab's iframes and turns
/// it off again when it finishes or is dropped, which detaches them, so one
/// recording at a time per tab. At most 50 000 requests are kept;
/// `log.comment` says how many more there were, and whether the recorder fell
/// so far behind the browser that it missed events.
#[derive(Debug)]
pub struct HarRecorder {
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<Recording>>,
    browser: Option<HarCreator>,
    tab: TabCore,
}

impl HarRecorder {
    /// Starts recording `tab`'s network traffic into memory.
    pub(crate) async fn start_with_tab(
        tab: &TabCore,
        options: HarOptions,
    ) -> Result<Self, SeleniumBaseError> {
        let events = tab.data().browser.events();
        tab.execute("Network.enable", json!({})).await?;
        set_auto_attach(tab, AutoAttach::Enable).await;
        let browser = match tab
            .data()
            .browser
            .execute("Browser.getVersion", json!({}))
            .await
        {
            Ok(version) => browser_creator(&version),
            Err(error) => {
                tracing::debug!(%error, "Browser.getVersion failed while starting HAR recorder");
                None
            }
        };
        let recording = Recording::new(
            String::from(&*tab.data().id),
            String::from(&*tab.data().session),
            options,
        );
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(record(events, stopped, tab.clone(), recording));
        Ok(Self {
            stop: Some(stop),
            task: Some(task),
            browser,
            tab: tab.clone(),
        })
    }
}

impl Page {
    /// Starts recording this tab's network traffic as a HAR, without
    /// response bodies. Same as [`start_har_with`](Self::start_har_with) with
    /// the default [`HarOptions`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses to
    /// report network traffic.
    pub async fn start_har(&self) -> Result<HarRecorder, SeleniumBaseError> {
        self.start_har_with(HarOptions::default()).await
    }

    /// Starts recording this tab's network traffic as a HAR; see
    /// [`HarRecorder`] for what is kept.
    ///
    /// Only what happens after this returns is recorded, so start it before
    /// the navigation you want to see. Other tabs are not recorded.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses to
    /// report network traffic.
    pub async fn start_har_with(
        &self,
        options: HarOptions,
    ) -> Result<HarRecorder, SeleniumBaseError> {
        HarRecorder::start_with_tab(self.core(), options).await
    }

    /// Starts streaming this tab's network entries directly to disk in JSON Lines (JSONL) format.
    ///
    /// Network entries are written with buffered I/O as they complete and released from RAM,
    /// preventing memory bloat on large or long-running browser capture sessions.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if creating the file at `path` fails, or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling network capture fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions};
    ///
    /// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let browser = Browser::launch(LaunchOptions::default()).await?;
    /// let page = browser.default_page().await?;
    /// let capture = page.stream_to_jsonl("network.jsonl").await?;
    /// page.goto("https://example.com").await?;
    /// let stats = capture.finish().await?;
    /// println!("Streamed {} entries", stats.entries_count);
    /// # Ok(())
    /// # }
    /// ```
    pub async fn stream_to_jsonl(
        &self,
        path: impl AsRef<Path>,
    ) -> Result<HarCapture, SeleniumBaseError> {
        self.stream_to_jsonl_with(path, HarOptions::default()).await
    }

    /// Starts streaming this tab's network entries to `path` in JSON Lines format with custom options.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if creating the file at `path` fails, or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling network capture fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::sb_cdp::{Browser, HarOptions, LaunchOptions};
    ///
    /// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let browser = Browser::launch(LaunchOptions::default()).await?;
    /// let page = browser.default_page().await?;
    /// let opts = HarOptions::new().content(true);
    /// let capture = page.stream_to_jsonl_with("network.jsonl", opts).await?;
    /// page.goto("https://example.com").await?;
    /// capture.finish().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn stream_to_jsonl_with(
        &self,
        path: impl AsRef<Path>,
        options: HarOptions,
    ) -> Result<HarCapture, SeleniumBaseError> {
        let writer = HarStreamWriter::from_path(path).await?.jsonl();
        self.start_har_stream_with(writer, options).await
    }

    /// Starts streaming network entries to the given [`HarStreamWriter`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling network capture fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::sb_cdp::{Browser, HarStreamWriter, LaunchOptions, SharedBuffer};
    ///
    /// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let browser = Browser::launch(LaunchOptions::default()).await?;
    /// let page = browser.default_page().await?;
    /// let buffer = SharedBuffer::new();
    /// let writer = HarStreamWriter::from_writer(buffer.clone());
    /// let capture = page.start_har_stream(writer).await?;
    /// page.goto("https://example.com").await?;
    /// capture.finish().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn start_har_stream(
        &self,
        writer: HarStreamWriter,
    ) -> Result<HarCapture, SeleniumBaseError> {
        self.start_har_stream_with(writer, HarOptions::default())
            .await
    }

    /// Starts streaming network entries to the given [`HarStreamWriter`] with custom options.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling network capture fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::sb_cdp::{Browser, HarOptions, HarStreamWriter, LaunchOptions};
    ///
    /// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let browser = Browser::launch(LaunchOptions::default()).await?;
    /// let page = browser.default_page().await?;
    /// let writer = HarStreamWriter::from_path("capture.har").await?.har_chunks();
    /// let capture = page.start_har_stream_with(writer, HarOptions::default()).await?;
    /// page.goto("https://example.com").await?;
    /// capture.finish().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn start_har_stream_with(
        &self,
        writer: HarStreamWriter,
        options: HarOptions,
    ) -> Result<HarCapture, SeleniumBaseError> {
        HarCapture::start_with_tab(self.core(), writer, options).await
    }

    /// Attaches a streaming writer to capture this tab's network traffic. Same as [`start_har_stream`](Self::start_har_stream).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling network capture fails.
    pub async fn attach_har_writer(
        &self,
        writer: HarStreamWriter,
    ) -> Result<HarCapture, SeleniumBaseError> {
        self.start_har_stream(writer).await
    }
}

impl HarRecorder {
    /// Stops recording and returns the HAR.
    ///
    /// Events the browser had already sent are taken in first, and the
    /// bodies still being fetched are waited for.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the recording task failed.
    pub async fn finish(mut self) -> Result<Har, SeleniumBaseError> {
        if let Some(stop) = self.stop.take()
            && stop.send(()).is_err()
        {
            tracing::debug!("HAR recorder task stopped before finish signal was sent");
        }
        let task = self
            .task
            .take()
            .ok_or_else(|| SeleniumBaseError::cdp_driver("the HAR recording already ended"))?;
        let recording = task.await.map_err(|error| {
            SeleniumBaseError::new(
                ErrorKind::CdpDriver(format!("the HAR recording stopped: {error:#}")),
                error,
            )
        })?;
        Ok(recording.into_har(self.browser.take()))
    }
}

impl Drop for HarRecorder {
    fn drop(&mut self) {
        abort_and_detach(&mut self.task, &self.tab);
    }
}

/// Convenience function to stream a page's network entries directly to `path` in JSON Lines format.
///
/// Same as [`Page::stream_to_jsonl`].
///
/// # Errors
///
/// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if creating the file at `path` fails, or
/// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling network capture fails.
///
/// # Examples
///
/// ```no_run
/// use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions, stream_to_jsonl};
///
/// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
/// let browser = Browser::launch(LaunchOptions::default()).await?;
/// let page = browser.default_page().await?;
/// let capture = stream_to_jsonl(&page, "dump.jsonl").await?;
/// page.goto("https://example.com").await?;
/// capture.finish().await?;
/// # Ok(())
/// # }
/// ```
pub async fn stream_to_jsonl(
    page: &Page,
    path: impl AsRef<Path>,
) -> Result<HarCapture, SeleniumBaseError> {
    page.stream_to_jsonl(path).await
}

/// Takes in events until told to stop (or the connection closes), then waits
/// for the bodies being fetched and stops attaching to iframes.
async fn record(
    mut events: Events,
    mut stop: oneshot::Receiver<()>,
    tab: TabCore,
    mut recording: Recording,
) -> Recording {
    let mut bodies = JoinSet::new();
    let mut iframes = JoinSet::new();
    loop {
        tokio::select! {
            // Events first: what the browser has sent before the stop is kept.
            biased;
            event = events.next() => {
                let Some(event) = event else { break };
                if recording.note_missed(events.missed()) {
                    attach_iframes_again(&tab).await;
                }
                match recording.note(&event) {
                    Some(Follow::Body { index, request_id, session }) => {
                        bodies.spawn(fetch_body(tab.clone(), session, index, request_id));
                    }
                    Some(Follow::Iframe(session)) => {
                        iframes.spawn(record_iframe(tab.clone(), session));
                    }
                    Some(Follow::Release(session)) => {
                        iframes.spawn(let_run(tab.clone(), session));
                    }
                    None => {}
                }
            }
            _ = &mut stop => break,
        }
    }
    while iframes.join_next().await.is_some() {}
    while let Some(fetched) = bodies.join_next().await {
        if let Ok((index, body)) = fetched {
            recording.set_content(index, body);
        }
    }
    // This detaches the iframes' sessions too, once their bodies are in.
    set_auto_attach(&tab, AutoAttach::Disable).await;
    recording
}

/// Fetches the body of entry `index`, request `request_id`, from `session`.
async fn fetch_body(
    tab: TabCore,
    session: String,
    index: usize,
    request_id: String,
) -> (usize, Result<Value, SeleniumBaseError>) {
    let params = json!({ "requestId": request_id });
    let body = send_to(&tab, &session, "Network.getResponseBody", params).await;
    (index, body)
}

/// Everything recorded so far.
#[derive(Debug)]
struct Recording {
    /// The tab's target id, which is also its main frame's id.
    main_frame: String,
    /// The tab's own protocol session.
    page_session: String,
    /// The sessions whose events are recorded: the tab's, and those of the
    /// iframes attached through it (or through one of them).
    sessions: HashSet<String>,
    options: HarOptions,
    entries: Vec<EntryState>,
    /// The entries of each request id, oldest first: one per hop of a
    /// redirect, which keeps the id. The last is the request in flight.
    hops: HashMap<String, Vec<usize>>,
    /// Request headers that arrived before the request they belong to.
    early_request_extra: HashMap<String, Value>,
    /// Response headers not yet given to a hop, in the order they came. They
    /// can arrive before their request, and a redirect's can arrive after the
    /// next hop has started.
    pending_response_extra: HashMap<String, VecDeque<Value>>,
    pages: Vec<PageState>,
    /// A moment on the browser's monotonic clock and the wall-clock time then.
    clock: Option<(f64, f64)>,
    dropped: usize,
    /// The events the recorder skipped for falling behind, of every session.
    missed: u64,
}

impl Recording {
    pub(super) fn new(main_frame: String, page_session: String, options: HarOptions) -> Self {
        Self {
            main_frame,
            sessions: HashSet::from([page_session.clone()]),
            page_session,
            options,
            entries: Vec::new(),
            hops: HashMap::new(),
            early_request_extra: HashMap::new(),
            pending_response_extra: HashMap::new(),
            pages: Vec::new(),
            clock: None,
            dropped: 0,
            missed: 0,
        }
    }

    pub(super) fn note_missed(&mut self, current: u64) -> bool {
        if current > self.missed {
            self.missed = current;
            true
        } else {
            false
        }
    }

    /// Takes in one event, if it comes from the tab or one of its iframes.
    /// Returns what to do next: fetch a body that has finished loading, when
    /// bodies are recorded, or record a newly attached iframe.
    pub(super) fn note(&mut self, event: &CdpEvent) -> Option<Follow> {
        let session = event.session_id.as_deref()?;
        if !self.sessions.contains(session) {
            return None;
        }
        let params = &event.params;
        let timestamp = params["timestamp"].as_f64();
        let own = session == self.page_session;
        match event.method.as_str() {
            "Network.requestWillBeSent" => self.request_will_be_sent(params),
            "Network.requestWillBeSentExtraInfo" => self.request_extra(params),
            "Network.responseReceived" => self.response_received(params),
            "Network.responseReceivedExtraInfo" => self.response_extra(params),
            "Network.dataReceived" => {
                if let Some(entry) = self.entry_mut(params) {
                    entry.data_length += params["dataLength"].as_u64().unwrap_or(0);
                }
            }
            "Network.loadingFinished" => {
                let (index, request_id) = self.loading_finished(params)?;
                return Some(Follow::Body {
                    index,
                    request_id,
                    session: session.to_owned(),
                });
            }
            "Network.loadingFailed" => {
                if let Some(entry) = self.entry_mut(params) {
                    entry.finished_at = timestamp.or(entry.finished_at);
                    let mut error = params["errorText"].as_str().unwrap_or("failed").to_owned();
                    if params["canceled"].as_bool() == Some(true) {
                        error.push_str(" (canceled)");
                    }
                    if let Some(reason) = params["blockedReason"].as_str() {
                        error = format!("{error} (blocked: {reason})");
                    }
                    entry.error = Some(error);
                }
            }
            "Page.domContentEventFired" if own => {
                if let (Some(page), Some(at)) = (self.pages.last_mut(), timestamp) {
                    page.content_loaded.get_or_insert(at);
                }
            }
            "Page.loadEventFired" if own => {
                if let (Some(page), Some(at)) = (self.pages.last_mut(), timestamp) {
                    page.loaded.get_or_insert(at);
                }
            }
            "Target.attachedToTarget" => {
                let attached = params["sessionId"].as_str()?.to_owned();
                if params["targetInfo"]["type"] != "iframe" {
                    let waiting = params["waitingForDebugger"] == true;
                    return waiting.then_some(Follow::Release(attached));
                }
                self.sessions.insert(attached.clone());
                return Some(Follow::Iframe(attached));
            }
            "Target.detachedFromTarget" => {
                if let Some(iframe) = params["sessionId"].as_str()
                    && iframe != self.page_session
                {
                    self.sessions.remove(iframe);
                }
            }
            _ => {}
        }
        None
    }

    /// The entry of the request in flight with the event's request id.
    fn entry_mut(&mut self, params: &Value) -> Option<&mut EntryState> {
        let index = *self.hops.get(params["requestId"].as_str()?)?.last()?;
        self.entries.get_mut(index)
    }

    /// The wall-clock time at `timestamp` on the browser's monotonic clock.
    fn wall_at(&self, timestamp: f64) -> f64 {
        wall_at_clock(self.clock, timestamp)
    }

    fn request_will_be_sent(&mut self, params: &Value) {
        let Some(id) = params["requestId"].as_str() else {
            return;
        };
        let timestamp = params["timestamp"].as_f64().unwrap_or(0.0);
        let wall = match params["wallTime"].as_f64() {
            Some(wall) => {
                self.clock = Some((timestamp, wall));
                wall
            }
            None => self.wall_at(timestamp),
        };

        if let Some(redirect) = params.get("redirectResponse").filter(|r| r.is_object()) {
            // The request id stays; the previous hop ends with this response.
            if let Some(entry) = self.entry_mut(params) {
                entry.response = Some(redirect.clone());
                entry.response_has_extra = params["redirectHasExtraInfo"].as_bool();
                entry.response_at = Some(timestamp);
                entry.finished_at = Some(timestamp);
            }
        } else {
            // A new request, even if the browser reuses an old id.
            self.hops.remove(id);
            if params["type"] == "Document"
                && params["frameId"].as_str() == Some(self.main_frame.as_str())
                && params["loaderId"].as_str() == Some(id)
                && !self.full()
            {
                self.pages.push(PageState {
                    url: params["request"]["url"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    started_wall: wall,
                    started: timestamp,
                    content_loaded: None,
                    loaded: None,
                });
            }
        }

        if self.full() {
            self.dropped += 1;
            self.hops.remove(id);
            self.early_request_extra.remove(id);
            self.pending_response_extra.remove(id);
            return;
        }
        let index = self.entries.len();
        self.entries.push(EntryState {
            page: self.pages.len().checked_sub(1),
            started_wall: wall,
            issued: timestamp,
            request: params["request"].clone(),
            request_extra: self.early_request_extra.remove(id),
            resource_type: params["type"].as_str().map(str::to_ascii_lowercase),
            response: None,
            response_extra: None,
            response_has_extra: None,
            response_at: None,
            finished_at: None,
            encoded_length: None,
            data_length: 0,
            error: None,
            content: ContentState::default(),
        });
        self.hops.entry(id.to_owned()).or_default().push(index);
        self.give_response_extra(id);
    }

    fn request_extra(&mut self, params: &Value) {
        let Some(id) = params["requestId"].as_str() else {
            return;
        };
        let extra = params["headers"].clone();
        let full = self.full();
        match self.entry_mut(params) {
            Some(entry) if entry.request_extra.is_none() => entry.request_extra = Some(extra),
            // Before its request, or for the next hop of a redirect; once
            // full, that request will not be kept.
            _ if full => {}
            _ => {
                self.early_request_extra.insert(id.to_owned(), extra);
            }
        }
    }

    /// Whether [`MAX_ENTRIES`] requests are kept, so no more will be.
    fn full(&self) -> bool {
        self.entries.len() >= MAX_ENTRIES
    }

    fn response_received(&mut self, params: &Value) {
        let Some(id) = params["requestId"].as_str() else {
            return;
        };
        if let Some(entry) = self.entry_mut(params) {
            entry.response = Some(params["response"].clone());
            entry.response_has_extra = params["hasExtraInfo"].as_bool();
            entry.response_at = params["timestamp"].as_f64();
            if let Some(kind) = params["type"].as_str() {
                entry.resource_type = Some(kind.to_ascii_lowercase());
            }
        }
        self.give_response_extra(id);
    }

    fn response_extra(&mut self, params: &Value) {
        let Some(id) = params["requestId"].as_str() else {
            return;
        };
        if self.full() && !self.hops.contains_key(id) {
            // For a request that will not be kept.
            return;
        }
        self.pending_response_extra
            .entry(id.to_owned())
            .or_default()
            .push_back(params.clone());
        self.give_response_extra(id);
    }

    /// Gives the response headers waiting for `id` to its hops.
    ///
    /// Chrome sends one `responseReceivedExtraInfo` per hop that has wire
    /// headers, oldest hop first, but not in step with `requestWillBeSent`:
    /// a redirect's can come after the next hop has started. So each goes to
    /// the oldest hop still waiting for one, as in Chrome's own DevTools.
    fn give_response_extra(&mut self, id: &str) {
        let (Some(queue), Some(hops)) =
            (self.pending_response_extra.get_mut(id), self.hops.get(id))
        else {
            return;
        };
        while let Some(extra) = queue.front() {
            let entries = &self.entries;
            let waiting = hops.iter().copied().find(|&index| {
                entries
                    .get(index)
                    .is_some_and(|entry| awaits_extra(entry, extra))
            });
            let Some(entry) = waiting.and_then(|index| self.entries.get_mut(index)) else {
                break;
            };
            entry.response_extra = queue.pop_front();
        }
        if queue.is_empty() {
            self.pending_response_extra.remove(id);
        }
    }

    fn loading_finished(&mut self, params: &Value) -> Option<(usize, String)> {
        let id = params["requestId"].as_str()?.to_owned();
        let index = *self.hops.get(&id)?.last()?;
        let options = self.options;
        let entry = self.entries.get_mut(index)?;
        entry.finished_at = params["timestamp"].as_f64().or(entry.finished_at);
        entry.encoded_length = params["encodedDataLength"].as_f64();
        if !options.content || entry.response.is_none() {
            return None;
        }
        let limit = u64::try_from(options.max_content_bytes).unwrap_or(u64::MAX);
        if entry.data_length > limit {
            entry.content.comment = Some(too_large(entry.data_length, options.max_content_bytes));
            return None;
        }
        Some((index, id))
    }

    /// Keeps a fetched body, or why there is none.
    fn set_content(&mut self, index: usize, body: Result<Value, SeleniumBaseError>) {
        let limit = self.options.max_content_bytes;
        let Some(entry) = self.entries.get_mut(index) else {
            return;
        };
        let body = match body {
            Ok(body) => body,
            Err(error) => {
                entry.content.comment = Some(format!("content not recorded: {error}"));
                return;
            }
        };
        let text = body["body"].as_str().unwrap_or_default();
        let base64 = body["base64Encoded"].as_bool() == Some(true);
        let size = if base64 {
            decoded_len(text)
        } else {
            text.len()
        };
        let bytes = u64::try_from(size).unwrap_or(u64::MAX);
        if size > limit {
            entry.content.comment = Some(too_large(bytes, limit));
            return;
        }
        entry.content = ContentState {
            text: Some(text.to_owned()),
            encoding: base64.then(|| "base64".to_owned()),
            size: Some(bytes),
            comment: None,
        };
    }

    pub(super) fn into_har(self, browser: Option<HarCreator>) -> Har {
        let pages = self
            .pages
            .iter()
            .enumerate()
            .map(|(index, page)| HarPage {
                started_date_time: iso_time(page.started_wall),
                id: page_id(index),
                title: page.url.clone(),
                page_timings: HarPageTimings {
                    on_content_load: page
                        .content_loaded
                        .map_or(-1.0, |at| millis(at - page.started).max(0.0)),
                    on_load: page
                        .loaded
                        .map_or(-1.0, |at| millis(at - page.started).max(0.0)),
                    comment: None,
                },
                comment: None,
            })
            .collect();
        let entries = self.entries.iter().map(har_entry).collect();
        let mut notes = Vec::new();
        if self.dropped > 0 {
            notes.push(format!(
                "{} more requests after the first {MAX_ENTRIES} were not recorded",
                self.dropped
            ));
        }
        if self.missed > 0 {
            notes.push(format!(
                "the recorder fell behind the browser and missed {} events (of this tab \
                 and others), so requests can be missing or incomplete",
                self.missed
            ));
        }
        let comment = (!notes.is_empty()).then(|| notes.join("; "));
        Har {
            log: HarLog {
                version: "1.2".to_owned(),
                creator: HarCreator {
                    name: "seleniumbase-rs".to_owned(),
                    version: env!("CARGO_PKG_VERSION").to_owned(),
                    comment: None,
                },
                browser,
                pages,
                entries,
                comment,
            },
        }
    }
}
