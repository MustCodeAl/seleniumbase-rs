//! Recording a page's network traffic as a HAR (HTTP Archive 1.2) file; see
//! [`HarRecorder`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncWrite, AsyncWriteExt, BufWriter};
use tokio::sync::{mpsc, oneshot};
use tokio::task::{JoinHandle, JoinSet};

use super::Page;
use super::client::{CdpEvent, Events};
use super::sync::locked;
use crate::error::SeleniumBaseError;

/// The most requests one recording keeps.
const MAX_ENTRIES: usize = 50_000;

/// The body size [`HarOptions::content`] keeps unless
/// [`HarOptions::max_content_bytes`] says otherwise: 1 MiB.
pub const DEFAULT_MAX_CONTENT_BYTES: usize = 1024 * 1024;

/// The highest limit [`HarOptions::max_content_bytes`] takes: 64 MiB.
///
/// A body is fetched whole in one DevTools message, base64 when it is binary
/// and escaped as JSON, which the connection takes up to 256 MiB; a larger
/// one would close it.
pub const MAX_CONTENT_BYTES: usize = 64 << 20;

/// What a [`HarRecorder`] records besides the requests and responses.
///
/// The default records no bodies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HarOptions {
    content: bool,
    max_content_bytes: usize,
}

impl Default for HarOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl HarOptions {
    /// No response bodies, and a 1 MiB limit for when they are turned on.
    #[must_use]
    pub fn new() -> Self {
        Self {
            content: false,
            max_content_bytes: DEFAULT_MAX_CONTENT_BYTES,
        }
    }

    /// With `true`, the body of each response is fetched when it has finished
    /// loading and kept in `content.text` (base64 for a binary body, with
    /// `content.encoding` saying so). A body over
    /// [`max_content_bytes`](Self::max_content_bytes) is left out, and
    /// `content.comment` says why.
    #[must_use]
    pub fn content(mut self, record: bool) -> Self {
        self.content = record;
        self
    }

    /// The largest body, in bytes once decoded, that [`content`](Self::content)
    /// keeps. Defaults to [`DEFAULT_MAX_CONTENT_BYTES`]; a value over
    /// [`MAX_CONTENT_BYTES`] (64 MiB) counts as that.
    #[must_use]
    pub fn max_content_bytes(mut self, bytes: usize) -> Self {
        self.max_content_bytes = bytes.min(MAX_CONTENT_BYTES);
        self
    }
}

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
    page: Page,
}

/// The parameters of `Target.setAutoAttach` that turn on (or off) attaching to
/// a target's cross-site iframes, each in a flat session of its own. A new
/// iframe waits, before its first request, until `Runtime.runIfWaitingForDebugger`
/// is sent to its session, so none of its requests goes unreported.
fn attach_iframes(on: bool) -> Value {
    json!({
        "autoAttach": on,
        "waitForDebuggerOnStart": true,
        "flatten": true,
        "filter": [{ "type": "iframe" }],
    })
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
        // Listen before enabling, so no request is missed. Every session is
        // heard: the recording keeps the tab's own and its iframes'.
        let events = self.browser().events();
        self.execute("Network.enable", json!({})).await?;
        // A cross-site iframe runs in a target of its own, which reports its
        // requests on its own session. Without it, the tab's requests are
        // still recorded.
        let _ = self
            .execute("Target.setAutoAttach", attach_iframes(true))
            .await;
        let browser = self
            .browser()
            .execute("Browser.getVersion", json!({}))
            .await
            .ok()
            .and_then(|version| browser_creator(&version));
        let recording = Recording::new(self.id().to_owned(), self.session_id().to_owned(), options);
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(record(events, stopped, self.clone(), recording));
        Ok(HarRecorder {
            stop: Some(stop),
            task: Some(task),
            browser,
            page: self.clone(),
        })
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
        let events = self.browser().events();
        self.execute("Network.enable", json!({})).await?;
        let _ = self
            .execute("Target.setAutoAttach", attach_iframes(true))
            .await;
        let (stop, stopped) = oneshot::channel();
        let (attach_tx, attach_rx) = mpsc::channel(16);
        let shared_entries = Arc::new(AtomicU64::new(0));
        let shared_bytes = Arc::new(AtomicU64::new(0));

        let task = tokio::spawn(record_stream(
            events,
            stopped,
            attach_rx,
            self.clone(),
            options,
            self.id().to_owned(),
            self.session_id().to_owned(),
            Some(writer),
            Arc::clone(&shared_entries),
            Arc::clone(&shared_bytes),
        ));

        Ok(HarCapture {
            stop: Some(stop),
            attach_tx: Some(attach_tx),
            task: Some(task),
            entries_count: shared_entries,
            bytes_written: shared_bytes,
            page: self.clone(),
        })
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
        if let Some(stop) = self.stop.take() {
            // The task may already have ended with the connection.
            let _ = stop.send(());
        }
        let task = self
            .task
            .take()
            .ok_or_else(|| SeleniumBaseError::cdp_driver("the HAR recording already ended"))?;
        let recording = task.await.map_err(|error| {
            SeleniumBaseError::cdp_driver(format!("the HAR recording stopped: {error}"))
        })?;
        Ok(recording.into_har(self.browser.take()))
    }
}

impl Drop for HarRecorder {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
            // Stop attaching to the tab's iframes, as finishing does.
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                let page = self.page.clone();
                runtime.spawn(async move {
                    let _ = page
                        .execute("Target.setAutoAttach", attach_iframes(false))
                        .await;
                });
            }
        }
    }
}

/// The serialization format used by a [`HarStreamWriter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub enum HarStreamFormat {
    /// Each line is a single JSON-serialized [`HarEntry`] (JSON Lines format).
    #[default]
    JsonLines,
    /// Chunks of standard HAR 1.2 JSON, starting with header metadata, appending
    /// serialized entries separated by commas, and closed with a trailing footer.
    HarChunks,
    /// Raw incoming CDP network events as JSON Lines.
    RawEvents,
}

impl std::fmt::Display for HarStreamFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::JsonLines => write!(f, "jsonl"),
            Self::HarChunks => write!(f, "har-chunks"),
            Self::RawEvents => write!(f, "raw-events"),
        }
    }
}

impl std::str::FromStr for HarStreamFormat {
    type Err = SeleniumBaseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "jsonl" | "jsonlines" | "json_lines" => Ok(Self::JsonLines),
            "har" | "harchunks" | "har_chunks" | "har-chunks" => Ok(Self::HarChunks),
            "raw" | "raw_events" | "raw-events" => Ok(Self::RawEvents),
            _ => Err(SeleniumBaseError::parse(
                s,
                "expected 'jsonl', 'har-chunks', or 'raw-events'",
            )),
        }
    }
}

/// Statistics recorded by a [`HarCapture`] or [`HarStreamWriter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub struct HarStreamStats {
    /// The number of entries successfully written to the stream.
    pub entries_count: u64,
    /// Total bytes written to the underlying writer.
    pub bytes_written: u64,
}

impl std::fmt::Display for HarStreamStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} entries, {} bytes written",
            self.entries_count, self.bytes_written
        )
    }
}

/// A cloneable in-memory buffer implementing [`AsyncWrite`] for capturing
/// streamed HAR or JSONL output without touching the filesystem.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::sb_cdp::SharedBuffer;
///
/// let buffer = SharedBuffer::new();
/// assert_eq!(buffer.to_vec().len(), 0);
/// ```
#[derive(Debug, Clone, Default)]
pub struct SharedBuffer(Arc<std::sync::Mutex<Vec<u8>>>);

impl SharedBuffer {
    /// Creates a new empty shared buffer.
    #[must_use]
    pub fn new() -> Self {
        Self(Arc::new(std::sync::Mutex::new(Vec::new())))
    }

    /// Returns a copy of the bytes written to the buffer so far.
    #[must_use]
    pub fn to_vec(&self) -> Vec<u8> {
        locked(&self.0).clone()
    }

    /// Returns the bytes written so far as a UTF-8 string (lossy decoded).
    #[must_use]
    pub fn to_string_lossy(&self) -> String {
        String::from_utf8_lossy(&self.to_vec()).into_owned()
    }
}

impl AsyncWrite for SharedBuffer {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<Result<usize, std::io::Error>> {
        let mut guard = locked(&self.0);
        guard.extend_from_slice(buf);
        std::task::Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), std::io::Error>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), std::io::Error>> {
        std::task::Poll::Ready(Ok(()))
    }
}

/// A buffered asynchronous writer for streaming network entries or raw CDP events
/// directly to disk or an arbitrary async writer without buffering full capture lists in RAM.
pub struct HarStreamWriter {
    writer: Box<dyn AsyncWrite + Send + Unpin + 'static>,
    format: HarStreamFormat,
    entries_count: u64,
    bytes_written: u64,
    header_written: bool,
}

impl std::fmt::Debug for HarStreamWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HarStreamWriter")
            .field("format", &self.format)
            .field("entries_count", &self.entries_count)
            .field("bytes_written", &self.bytes_written)
            .field("header_written", &self.header_written)
            .finish_non_exhaustive()
    }
}

impl HarStreamWriter {
    /// Creates a streaming writer writing to the provided [`AsyncWrite`] sink
    /// wrapped in a [`BufWriter`].
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::sb_cdp::{HarStreamWriter, SharedBuffer};
    ///
    /// let buffer = SharedBuffer::new();
    /// let writer = HarStreamWriter::from_writer(buffer);
    /// assert_eq!(writer.entries_count(), 0);
    /// ```
    #[must_use]
    pub fn from_writer<W>(writer: W) -> Self
    where
        W: AsyncWrite + Send + Unpin + 'static,
    {
        Self {
            writer: Box::new(BufWriter::new(writer)),
            format: HarStreamFormat::JsonLines,
            entries_count: 0,
            bytes_written: 0,
            header_written: false,
        }
    }

    /// Alias for [`from_writer`](Self::from_writer).
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::sb_cdp::{HarStreamWriter, SharedBuffer};
    ///
    /// let writer = HarStreamWriter::new(SharedBuffer::new());
    /// assert_eq!(writer.entries_count(), 0);
    /// ```
    #[must_use]
    pub fn new<W>(writer: W) -> Self
    where
        W: AsyncWrite + Send + Unpin + 'static,
    {
        Self::from_writer(writer)
    }

    /// Creates a streaming writer writing directly to a file at `path`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if creating the file fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::sb_cdp::HarStreamWriter;
    ///
    /// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let writer = HarStreamWriter::from_path("capture.jsonl").await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn from_path(path: impl AsRef<Path>) -> Result<Self, SeleniumBaseError> {
        let path = path.as_ref();
        let file = tokio::fs::File::create(path).await.map_err(|error| {
            SeleniumBaseError::from(std::io::Error::new(
                error.kind(),
                format!("cannot create HAR stream file {}: {error}", path.display()),
            ))
        })?;
        Ok(Self::from_writer(file))
    }

    /// Sets the output format ([`HarStreamFormat::JsonLines`] by default).
    #[must_use]
    pub fn format(mut self, format: HarStreamFormat) -> Self {
        self.format = format;
        self
    }

    /// Configures the writer to output in JSON Lines format.
    #[must_use]
    pub fn jsonl(self) -> Self {
        self.format(HarStreamFormat::JsonLines)
    }

    /// Configures the writer to output in chunked standard HAR format.
    #[must_use]
    pub fn har_chunks(self) -> Self {
        self.format(HarStreamFormat::HarChunks)
    }

    /// Configures the writer to output raw CDP network events as JSON Lines.
    #[must_use]
    pub fn raw_events(self) -> Self {
        self.format(HarStreamFormat::RawEvents)
    }

    /// The format currently configured for this writer.
    #[must_use]
    pub fn stream_format(&self) -> HarStreamFormat {
        self.format
    }

    /// The number of entries successfully written so far.
    #[must_use]
    pub fn entries_count(&self) -> u64 {
        self.entries_count
    }

    /// The number of bytes written so far.
    #[must_use]
    pub fn bytes_written(&self) -> u64 {
        self.bytes_written
    }

    /// Returns the current statistics.
    #[must_use]
    pub fn stats(&self) -> HarStreamStats {
        HarStreamStats {
            entries_count: self.entries_count,
            bytes_written: self.bytes_written,
        }
    }

    /// Writes a single completed [`HarEntry`] to the underlying stream.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if an I/O error occurs, or
    /// [`ErrorKind::Json`](crate::ErrorKind::Json) if serialization fails.
    pub async fn write_entry(&mut self, entry: &HarEntry) -> Result<(), SeleniumBaseError> {
        match self.format {
            HarStreamFormat::JsonLines | HarStreamFormat::RawEvents => {
                let mut line = serde_json::to_string(entry)?;
                line.push('\n');
                self.write_all_bytes(line.as_bytes()).await?;
                self.entries_count += 1;
            }
            HarStreamFormat::HarChunks => {
                if self.header_written {
                    self.write_all_bytes(b",\n").await?;
                } else {
                    let header = format!(
                        "{{\"log\":{{\"version\":\"1.2\",\"creator\":{{\"name\":\"seleniumbase-rs\",\"version\":\"{}\"}},\"pages\":[],\"entries\":[",
                        env!("CARGO_PKG_VERSION")
                    );
                    self.write_all_bytes(header.as_bytes()).await?;
                    self.header_written = true;
                }
                let chunk = serde_json::to_string(entry)?;
                self.write_all_bytes(chunk.as_bytes()).await?;
                self.entries_count += 1;
            }
        }
        Ok(())
    }

    /// Writes a raw CDP network event to the stream (when in [`HarStreamFormat::RawEvents`] mode).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) or [`ErrorKind::Json`](crate::ErrorKind::Json) on failure.
    pub async fn write_raw_event(&mut self, event: &CdpEvent) -> Result<(), SeleniumBaseError> {
        if self.format == HarStreamFormat::RawEvents {
            let raw = json!({
                "method": &event.method,
                "params": &event.params,
                "sessionId": &event.session_id,
            });
            let mut line = serde_json::to_string(&raw)?;
            line.push('\n');
            self.write_all_bytes(line.as_bytes()).await?;
        }
        Ok(())
    }

    async fn write_all_bytes(&mut self, bytes: &[u8]) -> Result<(), SeleniumBaseError> {
        self.writer
            .write_all(bytes)
            .await
            .map_err(SeleniumBaseError::from)?;
        self.bytes_written += bytes.len() as u64;
        Ok(())
    }

    /// Flushes any buffered bytes in the underlying writer.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) on flush failure.
    pub async fn flush(&mut self) -> Result<(), SeleniumBaseError> {
        self.writer.flush().await.map_err(SeleniumBaseError::from)
    }

    /// Flushes any buffered bytes and writes the closing JSON footer if needed.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) on write or flush failure.
    pub async fn finish(&mut self) -> Result<HarStreamStats, SeleniumBaseError> {
        if self.format == HarStreamFormat::HarChunks {
            if self.header_written {
                self.write_all_bytes(b"\n]}}\n").await?;
            } else {
                let empty = format!(
                    "{{\"log\":{{\"version\":\"1.2\",\"creator\":{{\"name\":\"seleniumbase-rs\",\"version\":\"{}\"}},\"pages\":[],\"entries\":[]}}}}\n",
                    env!("CARGO_PKG_VERSION")
                );
                self.write_all_bytes(empty.as_bytes()).await?;
                self.header_written = true;
            }
        }
        self.writer.flush().await.map_err(SeleniumBaseError::from)?;
        Ok(self.stats())
    }
}

/// An in-progress streaming capture of one tab's network traffic.
///
/// Unlike [`HarRecorder`], which buffers entries in memory (up to `MAX_ENTRIES`) until
/// completed, [`HarCapture`] continuously streams completed network entries to
/// one or more [`HarStreamWriter`] sinks using buffered I/O, releasing request memory
/// as soon as each entry finishes.
#[derive(Debug)]
pub struct HarCapture {
    stop: Option<oneshot::Sender<()>>,
    attach_tx: Option<mpsc::Sender<HarStreamWriter>>,
    task: Option<JoinHandle<Result<HarStreamStats, SeleniumBaseError>>>,
    entries_count: Arc<AtomicU64>,
    bytes_written: Arc<AtomicU64>,
    page: Page,
}

impl HarCapture {
    /// Attaches an additional streaming writer to this in-progress capture session.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the streaming task has already stopped.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::sb_cdp::{Browser, HarStreamWriter, LaunchOptions, SharedBuffer};
    ///
    /// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let browser = Browser::launch(LaunchOptions::default()).await?;
    /// let page = browser.default_page().await?;
    /// let capture = page.stream_to_jsonl("traffic.jsonl").await?;
    /// let mem_sink = SharedBuffer::new();
    /// capture.attach_writer(HarStreamWriter::from_writer(mem_sink)).await?;
    /// page.goto("https://example.com").await?;
    /// capture.finish().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn attach_writer(&self, writer: HarStreamWriter) -> Result<(), SeleniumBaseError> {
        if let Some(tx) = &self.attach_tx {
            tx.send(writer).await.map_err(|err| {
                SeleniumBaseError::cdp_driver(format!(
                    "the HAR streaming capture task has already stopped: {err}"
                ))
            })?;
            Ok(())
        } else {
            Err(SeleniumBaseError::cdp_driver(
                "the capture cannot accept more writers",
            ))
        }
    }

    /// The number of entries successfully streamed to disk or sinks so far.
    #[must_use]
    pub fn entries_streamed(&self) -> u64 {
        self.entries_count.load(Ordering::Relaxed)
    }

    /// Total bytes written across all attached writers so far.
    #[must_use]
    pub fn bytes_written(&self) -> u64 {
        self.bytes_written.load(Ordering::Relaxed)
    }

    /// Returns current streaming statistics.
    #[must_use]
    pub fn stats(&self) -> HarStreamStats {
        HarStreamStats {
            entries_count: self.entries_streamed(),
            bytes_written: self.bytes_written(),
        }
    }

    /// Stops streaming, flushes all attached writers, and returns final statistics.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the recording task encountered an error.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions};
    ///
    /// # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let browser = Browser::launch(LaunchOptions::default()).await?;
    /// let page = browser.default_page().await?;
    /// let capture = page.stream_to_jsonl("traffic.jsonl").await?;
    /// page.goto("https://example.com").await?;
    /// let stats = capture.finish().await?;
    /// println!("Captured {} requests", stats.entries_count);
    /// # Ok(())
    /// # }
    /// ```
    pub async fn finish(mut self) -> Result<HarStreamStats, SeleniumBaseError> {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        self.attach_tx.take();
        let task = self.task.take().ok_or_else(|| {
            SeleniumBaseError::cdp_driver("the HAR streaming capture already ended")
        })?;
        task.await.map_err(|error| {
            SeleniumBaseError::cdp_driver(format!("the HAR streaming capture stopped: {error}"))
        })?
    }
}

impl Drop for HarCapture {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                let page = self.page.clone();
                runtime.spawn(async move {
                    let _ = page
                        .execute("Target.setAutoAttach", attach_iframes(false))
                        .await;
                });
            }
        }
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

/// In-flight state for zero-copy streaming capture.
///
/// Keeps ONLY actively pending requests in memory (`in_flight`), emitting and
/// freeing each entry as soon as its response / body finishes.
#[derive(Debug)]
struct StreamRecordingState {
    main_frame: String,
    page_session: String,
    sessions: HashSet<String>,
    options: HarOptions,
    in_flight: HashMap<String, VecDeque<EntryState>>,
    early_request_extra: HashMap<String, Value>,
    pending_response_extra: HashMap<String, VecDeque<Value>>,
    pages: Vec<PageState>,
    clock: Option<(f64, f64)>,
    missed: u64,
}

impl StreamRecordingState {
    fn new(main_frame: String, page_session: String, options: HarOptions) -> Self {
        Self {
            main_frame,
            sessions: HashSet::from([page_session.clone()]),
            page_session,
            options,
            in_flight: HashMap::new(),
            early_request_extra: HashMap::new(),
            pending_response_extra: HashMap::new(),
            pages: Vec::new(),
            clock: None,
            missed: 0,
        }
    }

    fn wall_at(&self, timestamp: f64) -> f64 {
        match self.clock {
            Some((at, wall)) => wall + (timestamp - at),
            None => SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0.0, |since| since.as_secs_f64()),
        }
    }

    fn entry_mut(&mut self, id: &str) -> Option<&mut EntryState> {
        self.in_flight.get_mut(id)?.back_mut()
    }

    fn request_will_be_sent(&mut self, params: &Value) -> (Option<HarEntry>, Option<String>) {
        let Some(id) = params["requestId"].as_str() else {
            return (None, None);
        };
        let timestamp = params["timestamp"].as_f64().unwrap_or(0.0);
        let wall = match params["wallTime"].as_f64() {
            Some(wall) => {
                self.clock = Some((timestamp, wall));
                wall
            }
            None => self.wall_at(timestamp),
        };

        let mut completed_hop = None;
        if let Some(redirect) = params.get("redirectResponse").filter(|r| r.is_object()) {
            if let Some(entry) = self.entry_mut(id) {
                entry.response = Some(redirect.clone());
                entry.response_has_extra = params["redirectHasExtraInfo"].as_bool();
                entry.response_at = Some(timestamp);
                entry.finished_at = Some(timestamp);
            }
            self.give_response_extra(id);
            if let Some(queue) = self.in_flight.get_mut(id) {
                let waits_extra = queue.front().is_some_and(|e| {
                    e.response_has_extra == Some(true) && e.response_extra.is_none()
                });
                if !waits_extra && let Some(finished) = queue.pop_front() {
                    completed_hop = Some(har_entry(&finished));
                }
            }
        } else {
            self.in_flight.remove(id);
            if params["type"] == "Document"
                && params["frameId"].as_str() == Some(self.main_frame.as_str())
                && params["loaderId"].as_str() == Some(id)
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

        let new_entry = EntryState {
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
        };
        self.in_flight
            .entry(id.to_owned())
            .or_default()
            .push_back(new_entry);
        self.give_response_extra(id);
        (completed_hop, Some(id.to_owned()))
    }

    fn request_extra(&mut self, params: &Value) {
        let Some(id) = params["requestId"].as_str() else {
            return;
        };
        let extra = params["headers"].clone();
        match self.entry_mut(id) {
            Some(entry) if entry.request_extra.is_none() => entry.request_extra = Some(extra),
            _ => {
                self.early_request_extra.insert(id.to_owned(), extra);
            }
        }
    }

    fn response_received(&mut self, params: &Value) {
        let Some(id) = params["requestId"].as_str() else {
            return;
        };
        if let Some(entry) = self.entry_mut(id) {
            entry.response = Some(params["response"].clone());
            entry.response_has_extra = params["hasExtraInfo"].as_bool();
            entry.response_at = params["timestamp"].as_f64();
            if let Some(kind) = params["type"].as_str() {
                entry.resource_type = Some(kind.to_ascii_lowercase());
            }
        }
        self.give_response_extra(id);
    }

    fn response_extra(&mut self, params: &Value) -> Option<HarEntry> {
        let id = params["requestId"].as_str()?;
        self.pending_response_extra
            .entry(id.to_owned())
            .or_default()
            .push_back(params.clone());
        self.give_response_extra(id);

        let queue = self.in_flight.get_mut(id)?;
        if queue.len() > 1 && queue.front().is_some_and(|e| e.finished_at.is_some()) {
            let finished = queue.pop_front()?;
            return Some(har_entry(&finished));
        }
        None
    }

    fn give_response_extra(&mut self, id: &str) {
        let (Some(queue), Some(hops)) = (
            self.pending_response_extra.get_mut(id),
            self.in_flight.get_mut(id),
        ) else {
            return;
        };
        while let Some(extra) = queue.front() {
            let waiting = hops.iter_mut().find(|entry| awaits_extra(entry, extra));
            let Some(entry) = waiting else {
                break;
            };
            entry.response_extra = queue.pop_front();
        }
        if queue.is_empty() {
            self.pending_response_extra.remove(id);
        }
    }

    fn loading_finished(&mut self, params: &Value) -> Result<Option<HarEntry>, String> {
        let Some(id) = params["requestId"].as_str() else {
            return Ok(None);
        };
        let Some(queue) = self.in_flight.get_mut(id) else {
            return Ok(None);
        };
        let Some(entry) = queue.back_mut() else {
            return Ok(None);
        };
        entry.finished_at = params["timestamp"].as_f64().or(entry.finished_at);
        entry.encoded_length = params["encodedDataLength"].as_f64();

        let options = self.options;
        if options.content && entry.response.is_some() {
            let limit = u64::try_from(options.max_content_bytes).unwrap_or(u64::MAX);
            if entry.data_length > limit {
                entry.content.comment =
                    Some(too_large(entry.data_length, options.max_content_bytes));
            } else {
                return Err(id.to_owned());
            }
        }

        let entry = queue.pop_back().map(|e| har_entry(&e));
        if queue.is_empty() {
            self.in_flight.remove(id);
        }
        Ok(entry)
    }

    fn loading_failed(&mut self, params: &Value) -> Option<HarEntry> {
        let id = params["requestId"].as_str()?;
        let queue = self.in_flight.get_mut(id)?;
        let mut entry = queue.pop_back()?;
        let timestamp = params["timestamp"].as_f64();
        entry.finished_at = timestamp.or(entry.finished_at);
        let mut error = params["errorText"].as_str().unwrap_or("failed").to_owned();
        if params["canceled"].as_bool() == Some(true) {
            error.push_str(" (canceled)");
        }
        if let Some(reason) = params["blockedReason"].as_str() {
            error = format!("{error} (blocked: {reason})");
        }
        entry.error = Some(error);
        if queue.is_empty() {
            self.in_flight.remove(id);
        }
        Some(har_entry(&entry))
    }

    fn set_content_and_finish(
        &mut self,
        id: &str,
        body: Result<Value, SeleniumBaseError>,
    ) -> Option<HarEntry> {
        let limit = self.options.max_content_bytes;
        let queue = self.in_flight.get_mut(id)?;
        let mut entry = queue.pop_back()?;
        match body {
            Ok(body) => {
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
                } else {
                    entry.content = ContentState {
                        text: Some(text.to_owned()),
                        encoding: base64.then(|| "base64".to_owned()),
                        size: Some(bytes),
                        comment: None,
                    };
                }
            }
            Err(error) => {
                entry.content.comment = Some(format!("content not recorded: {error}"));
            }
        }
        if queue.is_empty() {
            self.in_flight.remove(id);
        }
        Some(har_entry(&entry))
    }

    fn drain_remaining(&mut self) -> Vec<HarEntry> {
        let mut entries = Vec::new();
        for (_, queue) in self.in_flight.drain() {
            for entry in queue {
                entries.push(har_entry(&entry));
            }
        }
        entries
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal streaming recorder helper"
)]
async fn record_stream(
    mut events: Events,
    mut stop: oneshot::Receiver<()>,
    mut attach_rx: mpsc::Receiver<HarStreamWriter>,
    page: Page,
    options: HarOptions,
    main_frame: String,
    page_session: String,
    initial_writer: Option<HarStreamWriter>,
    shared_entries: Arc<AtomicU64>,
    shared_bytes: Arc<AtomicU64>,
) -> Result<HarStreamStats, SeleniumBaseError> {
    let mut writers: Vec<HarStreamWriter> = initial_writer.into_iter().collect();
    let mut state = StreamRecordingState::new(main_frame, page_session, options);
    let mut bodies: JoinSet<(String, Result<Value, SeleniumBaseError>)> = JoinSet::new();
    let mut iframes = JoinSet::new();

    loop {
        tokio::select! {
            biased;
            Some(new_writer) = attach_rx.recv() => {
                writers.push(new_writer);
            }
            Some(fetched) = bodies.join_next() => {
                if let Ok((id, body)) = fetched
                    && let Some(entry) = state.set_content_and_finish(&id, body)
                {
                    emit_stream_entry(&entry, &mut writers, &shared_entries, &shared_bytes).await?;
                }
            }
            event = events.next() => {
                let Some(event) = event else { break };
                if events.missed() > state.missed {
                    state.missed = events.missed();
                    attach_iframes_again(&page).await;
                }
                emit_stream_raw(&event, &mut writers).await?;
                handle_stream_event(
                    &event,
                    &mut state,
                    &page,
                    &mut writers,
                    &mut bodies,
                    &mut iframes,
                    &shared_entries,
                    &shared_bytes,
                ).await?;
            }
            _ = &mut stop => break,
        }
    }

    finalize_stream(
        state,
        page,
        bodies,
        iframes,
        writers,
        shared_entries,
        shared_bytes,
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal streaming recorder helper"
)]
async fn handle_stream_event(
    event: &CdpEvent,
    state: &mut StreamRecordingState,
    page: &Page,
    writers: &mut [HarStreamWriter],
    bodies: &mut JoinSet<(String, Result<Value, SeleniumBaseError>)>,
    iframes: &mut JoinSet<()>,
    shared_entries: &AtomicU64,
    shared_bytes: &AtomicU64,
) -> Result<(), SeleniumBaseError> {
    let Some(session) = event.session_id.as_deref() else {
        return Ok(());
    };
    if !state.sessions.contains(session) {
        return Ok(());
    }
    let params = &event.params;
    let timestamp = params["timestamp"].as_f64();
    let own = session == state.page_session;

    match event.method.as_str() {
        "Network.requestWillBeSent" => {
            let (completed, _) = state.request_will_be_sent(params);
            if let Some(entry) = completed {
                emit_stream_entry(&entry, writers, shared_entries, shared_bytes).await?;
            }
        }
        "Network.requestWillBeSentExtraInfo" => state.request_extra(params),
        "Network.responseReceived" => state.response_received(params),
        "Network.responseReceivedExtraInfo" => {
            if let Some(entry) = state.response_extra(params) {
                emit_stream_entry(&entry, writers, shared_entries, shared_bytes).await?;
            }
        }
        "Network.dataReceived" => {
            if let Some(id) = params["requestId"].as_str()
                && let Some(entry) = state.entry_mut(id)
            {
                entry.data_length += params["dataLength"].as_u64().unwrap_or(0);
            }
        }
        "Network.loadingFinished" => match state.loading_finished(params) {
            Ok(Some(entry)) => {
                emit_stream_entry(&entry, writers, shared_entries, shared_bytes).await?;
            }
            Err(id) => {
                let page_clone = page.clone();
                let session_str = session.to_owned();
                bodies.spawn(async move {
                    let res = fetch_stream_body(page_clone, session_str, id.clone()).await;
                    (id, res)
                });
            }
            Ok(None) => {}
        },
        "Network.loadingFailed" => {
            if let Some(entry) = state.loading_failed(params) {
                emit_stream_entry(&entry, writers, shared_entries, shared_bytes).await?;
            }
        }
        "Page.domContentEventFired" if own => {
            if let (Some(page), Some(at)) = (state.pages.last_mut(), timestamp) {
                page.content_loaded.get_or_insert(at);
            }
        }
        "Page.loadEventFired" if own => {
            if let (Some(page), Some(at)) = (state.pages.last_mut(), timestamp) {
                page.loaded.get_or_insert(at);
            }
        }
        "Target.attachedToTarget" => {
            if let Some(attached) = params["sessionId"].as_str() {
                if params["targetInfo"]["type"] == "iframe" {
                    state.sessions.insert(attached.to_owned());
                    let page_c = page.clone();
                    let att = attached.to_owned();
                    iframes.spawn(async move {
                        record_iframe(page_c, att).await;
                    });
                } else if params["waitingForDebugger"] == true {
                    let page_c = page.clone();
                    let att = attached.to_owned();
                    iframes.spawn(async move {
                        let_run(page_c, att).await;
                    });
                }
            }
        }
        "Target.detachedFromTarget" => {
            if let Some(iframe) = params["sessionId"].as_str()
                && iframe != state.page_session
            {
                state.sessions.remove(iframe);
            }
        }
        _ => {}
    }
    Ok(())
}

async fn finalize_stream(
    mut state: StreamRecordingState,
    page: Page,
    mut bodies: JoinSet<(String, Result<Value, SeleniumBaseError>)>,
    mut iframes: JoinSet<()>,
    mut writers: Vec<HarStreamWriter>,
    shared_entries: Arc<AtomicU64>,
    shared_bytes: Arc<AtomicU64>,
) -> Result<HarStreamStats, SeleniumBaseError> {
    while iframes.join_next().await.is_some() {}
    while let Some(fetched) = bodies.join_next().await {
        if let Ok((id, body)) = fetched
            && let Some(entry) = state.set_content_and_finish(&id, body)
        {
            emit_stream_entry(&entry, &mut writers, &shared_entries, &shared_bytes).await?;
        }
    }
    for entry in state.drain_remaining() {
        emit_stream_entry(&entry, &mut writers, &shared_entries, &shared_bytes).await?;
    }
    let _ = page
        .execute("Target.setAutoAttach", attach_iframes(false))
        .await;

    let mut total_stats = HarStreamStats::default();
    for writer in &mut writers {
        let writer_stats = writer.finish().await?;
        total_stats.entries_count = total_stats.entries_count.max(writer_stats.entries_count);
        total_stats.bytes_written += writer_stats.bytes_written;
    }
    shared_entries.store(total_stats.entries_count, Ordering::Relaxed);
    shared_bytes.store(total_stats.bytes_written, Ordering::Relaxed);
    Ok(total_stats)
}

async fn fetch_stream_body(
    page: Page,
    session: String,
    request_id: String,
) -> Result<Value, SeleniumBaseError> {
    let params = json!({ "requestId": request_id });
    send_to(&page, &session, "Network.getResponseBody", params).await
}

async fn emit_stream_entry(
    entry: &HarEntry,
    writers: &mut [HarStreamWriter],
    shared_entries: &AtomicU64,
    shared_bytes: &AtomicU64,
) -> Result<(), SeleniumBaseError> {
    let mut total_bytes = 0;
    for writer in writers.iter_mut() {
        writer.write_entry(entry).await?;
        total_bytes += writer.bytes_written();
    }
    shared_entries.fetch_add(1, Ordering::Relaxed);
    shared_bytes.store(total_bytes, Ordering::Relaxed);
    Ok(())
}

async fn emit_stream_raw(
    event: &CdpEvent,
    writers: &mut [HarStreamWriter],
) -> Result<(), SeleniumBaseError> {
    for writer in writers.iter_mut() {
        writer.write_raw_event(event).await?;
    }
    Ok(())
}

/// Takes in events until told to stop (or the connection closes), then waits
/// for the bodies being fetched and stops attaching to iframes.
async fn record(
    mut events: Events,
    mut stop: oneshot::Receiver<()>,
    page: Page,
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
                if events.missed() > recording.missed {
                    recording.missed = events.missed();
                    attach_iframes_again(&page).await;
                }
                match recording.note(&event) {
                    Some(Follow::Body { index, request_id, session }) => {
                        bodies.spawn(fetch_body(page.clone(), session, index, request_id));
                    }
                    Some(Follow::Iframe(session)) => {
                        iframes.spawn(record_iframe(page.clone(), session));
                    }
                    Some(Follow::Release(session)) => {
                        iframes.spawn(let_run(page.clone(), session));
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
    let _ = page
        .execute("Target.setAutoAttach", attach_iframes(false))
        .await;
    recording
}

/// Fetches the body of entry `index`, request `request_id`, from `session`.
async fn fetch_body(
    page: Page,
    session: String,
    index: usize,
    request_id: String,
) -> (usize, Result<Value, SeleniumBaseError>) {
    let params = json!({ "requestId": request_id });
    let body = send_to(&page, &session, "Network.getResponseBody", params).await;
    (index, body)
}

/// Reports the requests of the iframe attached as `session`, and attaches to
/// the iframes inside it, then lets it run. All three commands are sent
/// whatever fails, so the iframe never stays paused.
async fn record_iframe(page: Page, session: String) {
    let commands = vec![
        ("Network.enable", json!({})),
        ("Target.setAutoAttach", attach_iframes(true)),
        ("Runtime.runIfWaitingForDebugger", json!({})),
    ];
    let _ = send_ordered_to(&page, &session, commands).await;
}

/// Lets the target attached as `session`, which is not recorded, run.
async fn let_run(page: Page, session: String) {
    let _ = send_to(
        &page,
        &session,
        "Runtime.runIfWaitingForDebugger",
        json!({}),
    )
    .await;
}

/// Turns attaching to the tab's iframes off and on again, after the recorder
/// fell behind and lost events. An iframe's attachment may be among them, and
/// that iframe would wait for the recorder for good; detaching lets every
/// iframe run, and attaching again reports each one anew.
async fn attach_iframes_again(page: &Page) {
    let commands = vec![
        ("Target.setAutoAttach", attach_iframes(false)),
        ("Target.setAutoAttach", attach_iframes(true)),
    ];
    let _ = page.execute_ordered(commands).await;
}

/// Sends a command to the protocol session `session` of `page`'s browser: the
/// tab's own, or one of its iframes'.
async fn send_to(
    page: &Page,
    session: &str,
    method: &str,
    params: Value,
) -> Result<Value, SeleniumBaseError> {
    page.browser()
        .inner()
        .client
        .send(method, params, Some(session))
        .await
}

/// Sends commands in order to the protocol session `session` of `page`'s
/// browser, as [`Page::execute_ordered`] does to the tab's.
async fn send_ordered_to(
    page: &Page,
    session: &str,
    commands: Vec<(&str, Value)>,
) -> Result<Vec<Value>, SeleniumBaseError> {
    page.browser()
        .inner()
        .client
        .send_ordered(commands, Some(session))
        .await
}

/// What the recording asks for after an event.
#[derive(Debug, PartialEq)]
enum Follow {
    /// Fetch the body of entry `index` from the session that loaded it.
    Body {
        index: usize,
        request_id: String,
        session: String,
    },
    /// Record the requests of the iframe newly attached as `session`, which
    /// waits to be told to run.
    Iframe(String),
    /// Let a target that is not recorded, attached as `session`, run: one a
    /// browser that does not know the iframe filter attached too.
    Release(String),
}

/// One request as the events describe it, until the HAR is built.
#[derive(Debug)]
struct EntryState {
    page: Option<usize>,
    /// Seconds since the Unix epoch.
    started_wall: f64,
    /// The browser's monotonic clock, in seconds, as are the other times.
    issued: f64,
    request: Value,
    request_extra: Option<Value>,
    resource_type: Option<String>,
    response: Option<Value>,
    response_extra: Option<Value>,
    /// Whether the browser said wire headers (`responseReceivedExtraInfo`)
    /// come for this response, when it said.
    response_has_extra: Option<bool>,
    response_at: Option<f64>,
    finished_at: Option<f64>,
    encoded_length: Option<f64>,
    data_length: u64,
    error: Option<String>,
    content: ContentState,
}

#[derive(Debug, Default)]
struct ContentState {
    text: Option<String>,
    encoding: Option<String>,
    size: Option<u64>,
    comment: Option<String>,
}

#[derive(Debug)]
struct PageState {
    url: String,
    started_wall: f64,
    started: f64,
    content_loaded: Option<f64>,
    loaded: Option<f64>,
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
    fn new(main_frame: String, page_session: String, options: HarOptions) -> Self {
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

    /// Takes in one event, if it comes from the tab or one of its iframes.
    /// Returns what to do next: fetch a body that has finished loading, when
    /// bodies are recorded, or record a newly attached iframe.
    fn note(&mut self, event: &CdpEvent) -> Option<Follow> {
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
        match self.clock {
            Some((at, wall)) => wall + (timestamp - at),
            None => SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0.0, |since| since.as_secs_f64()),
        }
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

    fn into_har(self, browser: Option<HarCreator>) -> Har {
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

/// Whether `entry` can take `extra`, the wire headers of one response: it has
/// none yet, the browser did not say none come, and the status fits.
fn awaits_extra(entry: &EntryState, extra: &Value) -> bool {
    entry.response_extra.is_none() && entry.response_has_extra != Some(false) && fits(entry, extra)
}

/// Whether `extra` can be the extra information of `entry`'s response: its
/// status matches, or the response has not arrived to tell.
fn fits(entry: &EntryState, extra: &Value) -> bool {
    let status = entry.response.as_ref().and_then(|r| r["status"].as_u64());
    match (status, extra["statusCode"].as_u64()) {
        (Some(status), Some(code)) => status == code,
        _ => true,
    }
}

fn too_large(size: u64, limit: usize) -> String {
    format!("content not recorded: {size} bytes is over the {limit}-byte limit")
}

/// The decoded size of base64 `text`.
fn decoded_len(text: &str) -> usize {
    let padding = text.bytes().rev().take_while(|b| *b == b'=').count();
    (text.len() / 4 * 3).saturating_sub(padding)
}

fn page_id(index: usize) -> String {
    format!("page_{}", index + 1)
}

fn browser_creator(version: &Value) -> Option<HarCreator> {
    let product = version["product"].as_str()?;
    let (name, version) = product.split_once('/').unwrap_or((product, ""));
    Some(HarCreator {
        name: name.to_owned(),
        version: version.to_owned(),
        comment: None,
    })
}

/// Seconds as milliseconds, to a thousandth.
fn millis(seconds: f64) -> f64 {
    round3(seconds * 1000.0)
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a saturating conversion of a byte count or a time is what is wanted"
)]
fn whole(value: f64) -> i64 {
    value.round() as i64
}

/// Seconds since the Unix epoch as an ISO 8601 time with milliseconds.
fn iso_time(wall: f64) -> String {
    jiff::Timestamp::from_millisecond(whole(wall * 1000.0))
        .map_or_default(|time| time.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
}

fn har_entry(entry: &EntryState) -> HarEntry {
    let timings = timings(entry);
    let time = round3(
        [
            timings.blocked,
            timings.dns,
            timings.connect,
            timings.send,
            timings.wait,
            timings.receive,
        ]
        .iter()
        .filter(|phase| **phase > 0.0)
        // Not `sum`: an empty float sum is -0.0, which JSON writes as such.
        .fold(0.0, |total, phase| total + phase),
    );
    let response = entry.response.as_ref();
    let protocol = response.and_then(|r| r["protocol"].as_str());
    HarEntry {
        pageref: entry.page.map(page_id),
        started_date_time: iso_time(entry.started_wall),
        time,
        request: har_request(entry, protocol),
        response: har_response(entry, protocol),
        cache: HarCache::default(),
        timings,
        server_ip_address: response
            .and_then(|r| r["remoteIPAddress"].as_str())
            .map(str::to_owned),
        connection: response
            .and_then(|r| r["connectionId"].as_f64())
            .filter(|id| *id > 0.0)
            .map(|id| whole(id).to_string()),
        comment: None,
        resource_type: entry.resource_type.clone(),
    }
}

fn har_request(entry: &EntryState, protocol: Option<&str>) -> HarRequest {
    let request = &entry.request;
    let mut url = request["url"].as_str().unwrap_or_default().to_owned();
    if let Some(fragment) = request["urlFragment"].as_str() {
        url.push_str(fragment);
    }
    let headers = name_values(entry.request_extra.as_ref().unwrap_or(&request["headers"]));
    let cookies = header_values(&headers, "cookie")
        .flat_map(|line| line.split(';'))
        .filter_map(|pair| {
            let (name, value) = pair.trim().split_once('=')?;
            Some(HarCookie::new(name, value))
        })
        .collect();
    let query_string = url::Url::parse(&url).map_or_default(|parsed| {
        parsed
            .query_pairs()
            .map(|(name, value)| HarNameValue::new(&name, &value))
            .collect()
    });
    let body = post_body(request);
    let body_size = match &body {
        Some(body) if body.complete => i64::try_from(body.size).unwrap_or(i64::MAX),
        Some(_) => -1,
        // A body Chrome left out (too long) is of unknown size, not empty.
        None if request["hasPostData"] == true => -1,
        None => 0,
    };
    let comment = (body.is_none() && body_size == -1)
        .then(|| "the request body was not reported by the browser".to_owned());
    let post_data = body.map(|body| HarPostData {
        mime_type: header_values(&headers, "content-type")
            .next()
            .unwrap_or_default()
            .to_owned(),
        text: body.text,
        comment: (!body.complete)
            .then(|| "parts of the body (files or blobs) were not reported".to_owned()),
    });
    HarRequest {
        method: request["method"].as_str().unwrap_or("GET").to_owned(),
        url,
        http_version: http_version(protocol),
        cookies,
        headers,
        query_string,
        post_data,
        headers_size: -1,
        body_size,
        comment,
    }
}

/// A request body as the browser reported it.
struct PostBody {
    text: String,
    /// In bytes, which can differ from the text's length for a body that is
    /// not UTF-8.
    size: usize,
    /// Whether every part was reported: a file or blob part comes without its
    /// bytes.
    complete: bool,
}

/// The request body, from `postData` or, when Chrome sends only those, the
/// base64 `postDataEntries`.
fn post_body(request: &Value) -> Option<PostBody> {
    if let Some(text) = request["postData"].as_str() {
        return Some(PostBody {
            text: text.to_owned(),
            size: text.len(),
            complete: true,
        });
    }
    let entries = request["postDataEntries"].as_array()?;
    let mut bytes = Vec::new();
    let mut complete = true;
    for part in entries {
        let Some(encoded) = part["bytes"].as_str() else {
            complete = false;
            continue;
        };
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap_or_default();
        bytes.extend(decoded);
    }
    Some(PostBody {
        text: String::from_utf8_lossy(&bytes).into_owned(),
        size: bytes.len(),
        complete,
    })
}

fn har_response(entry: &EntryState, protocol: Option<&str>) -> HarResponse {
    let Some(response) = entry.response.as_ref() else {
        let (error, comment) = match &entry.error {
            Some(error) => (Some(error.clone()), None),
            None => (
                None,
                Some("no response before the recording finished".to_owned()),
            ),
        };
        return HarResponse {
            status: 0,
            status_text: String::new(),
            http_version: String::new(),
            cookies: Vec::new(),
            headers: Vec::new(),
            content: HarContent {
                size: 0,
                compression: None,
                mime_type: "x-unknown".to_owned(),
                text: None,
                encoding: None,
                comment: None,
            },
            redirect_url: String::new(),
            headers_size: -1,
            body_size: -1,
            comment,
            transfer_size: None,
            error,
        };
    };
    let headers = name_values(
        entry
            .response_extra
            .as_ref()
            .map_or(&response["headers"], |extra| &extra["headers"]),
    );
    let cookies = header_values(&headers, "set-cookie")
        .filter_map(set_cookie)
        .collect();
    let status = response["status"]
        .as_u64()
        .and_then(|status| u16::try_from(status).ok())
        .unwrap_or(0);
    let redirect_url = if (300..400).contains(&status) {
        header_values(&headers, "location")
            .next()
            .unwrap_or_default()
            .to_owned()
    } else {
        String::new()
    };
    let size = entry.content.size.unwrap_or(entry.data_length);
    HarResponse {
        status,
        status_text: response["statusText"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        http_version: http_version(protocol),
        cookies,
        headers,
        content: HarContent {
            size: i64::try_from(size).unwrap_or(i64::MAX),
            compression: None,
            mime_type: response["mimeType"]
                .as_str()
                .unwrap_or("x-unknown")
                .to_owned(),
            text: entry.content.text.clone(),
            encoding: entry.content.encoding.clone(),
            comment: entry.content.comment.clone(),
        },
        redirect_url,
        headers_size: -1,
        body_size: -1,
        comment: None,
        transfer_size: entry.encoded_length.map(whole),
        error: entry.error.clone(),
    }
}

/// One `Set-Cookie` line as a cookie.
fn set_cookie(line: &str) -> Option<HarCookie> {
    let mut parts = line.split(';');
    let (name, value) = parts.next()?.trim().split_once('=')?;
    let mut cookie = HarCookie::new(name, value);
    for attribute in parts {
        let (key, value) = attribute
            .trim()
            .split_once('=')
            .unwrap_or((attribute.trim(), ""));
        match key.to_ascii_lowercase().as_str() {
            "path" => cookie.path = Some(value.to_owned()),
            "domain" => cookie.domain = Some(value.to_owned()),
            "expires" => cookie.expires = Some(value.to_owned()),
            "httponly" => cookie.http_only = Some(true),
            "secure" => cookie.secure = Some(true),
            _ => {}
        }
    }
    Some(cookie)
}

/// A protocol header object as HAR headers; a value holding several lines
/// (Chrome joins repeated `Set-Cookie` headers so) becomes one header each.
fn name_values(headers: &Value) -> Vec<HarNameValue> {
    let Some(map) = headers.as_object() else {
        return Vec::new();
    };
    map.iter()
        .flat_map(|(name, value)| {
            let text = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            text.split('\n')
                .map(|line| HarNameValue::new(name, line))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The values of the headers called `name`, in any case.
fn header_values<'a>(
    headers: &'a [HarNameValue],
    name: &'a str,
) -> impl Iterator<Item = &'a str> + 'a {
    headers
        .iter()
        .filter(move |header| header.name.eq_ignore_ascii_case(name))
        .map(|header| header.value.as_str())
}

/// The protocol Chrome reports (`h2`, `http/1.1`, ...) as a HAR `httpVersion`.
fn http_version(protocol: Option<&str>) -> String {
    let Some(protocol) = protocol else {
        return String::new();
    };
    match protocol.to_ascii_lowercase().as_str() {
        "h2" | "http/2" | "http/2.0" => "HTTP/2".to_owned(),
        "http/1.1" => "HTTP/1.1".to_owned(),
        "http/1.0" => "HTTP/1.0".to_owned(),
        quic if quic.starts_with("h3") || quic.starts_with("quic") => "HTTP/3".to_owned(),
        _ => protocol.to_owned(),
    }
}

/// The phases of one request, in milliseconds.
fn timings(entry: &EntryState) -> HarTimings {
    let end = entry
        .finished_at
        .or(entry.response_at)
        .unwrap_or(entry.issued);
    let timing = entry
        .response
        .as_ref()
        .map(|response| &response["timing"])
        .filter(|timing| timing["requestTime"].is_number());
    let Some(timing) = timing else {
        let wait = entry
            .response_at
            .map_or(end - entry.issued, |at| at - entry.issued);
        let receive = entry.response_at.map_or(0.0, |at| end - at);
        return HarTimings {
            blocked: -1.0,
            dns: -1.0,
            connect: -1.0,
            send: 0.0,
            wait: millis(wait.max(0.0)),
            receive: millis(receive.max(0.0)),
            ssl: -1.0,
            comment: None,
        };
    };
    // Offsets from `requestTime` in milliseconds, -1 where a phase did not
    // happen.
    let at = |field: &str| timing[field].as_f64().filter(|value| *value >= 0.0);
    let span = |start: &str, finish: &str| match (at(start), at(finish)) {
        (Some(start), Some(finish)) => round3((finish - start).max(0.0)),
        _ => -1.0,
    };
    let request_time = timing["requestTime"].as_f64().unwrap_or(entry.issued);
    let queued = millis((request_time - entry.issued).max(0.0));
    let started = ["dnsStart", "connectStart", "sendStart"]
        .into_iter()
        .filter_map(at)
        .reduce(f64::min)
        .unwrap_or(0.0);
    let send_end = at("sendEnd").unwrap_or(started);
    let headers_end = at("receiveHeadersEnd").unwrap_or(send_end);
    HarTimings {
        blocked: round3(queued + started),
        dns: span("dnsStart", "dnsEnd"),
        connect: span("connectStart", "connectEnd"),
        send: span("sendStart", "sendEnd").max(0.0),
        wait: round3((headers_end - send_end).max(0.0)),
        receive: round3((millis(end - request_time) - headers_end).max(0.0)),
        ssl: span("sslStart", "sslEnd"),
        comment: None,
    }
}

// ----------------------------------------------------------------------
// HAR 1.2 (http://www.softwareishard.com/blog/har-12-spec/)
// ----------------------------------------------------------------------

/// An HTTP Archive: the root of a HAR file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Har {
    /// Everything the archive holds.
    pub log: HarLog,
}

impl Har {
    /// The archive as indented JSON.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Json`](crate::ErrorKind::Json) if it cannot be serialised.
    pub fn to_json(&self) -> Result<String, SeleniumBaseError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Writes the archive to `path` as JSON (a `.har` file), replacing a file
    /// that is there.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if the file cannot be written.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        let path = path.as_ref();
        std::fs::write(path, self.to_json()?).map_err(|error| {
            SeleniumBaseError::from(std::io::Error::new(
                error.kind(),
                format!("cannot write the HAR {}: {error}", path.display()),
            ))
        })
    }
}

/// The `log` object: who made the archive, its pages and its requests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct HarLog {
    /// The HAR format version, `1.2`.
    pub version: String,
    /// The program that wrote the archive.
    pub creator: HarCreator,
    /// The browser the traffic came from, when it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<HarCreator>,
    /// One entry for each top-level navigation.
    #[serde(default)]
    pub pages: Vec<HarPage>,
    /// One entry for each request (each hop of a redirect).
    pub entries: Vec<HarEntry>,
    /// A note, such as how many requests were not recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// A program or browser: the `creator` and `browser` objects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct HarCreator {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// A note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// One top-level page load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct HarPage {
    /// When the navigation started, ISO 8601.
    pub started_date_time: String,
    /// The id entries name in their `pageref`, `page_1`, `page_2`, ...
    pub id: String,
    /// The page's title; here the URL it was opened with.
    pub title: String,
    /// When its load events fired.
    pub page_timings: HarPageTimings,
    /// A note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// When a page's load events fired, in milliseconds after it started, or -1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct HarPageTimings {
    /// `DOMContentLoaded`.
    #[serde(default = "not_applicable")]
    pub on_content_load: f64,
    /// `load`.
    #[serde(default = "not_applicable")]
    pub on_load: f64,
    /// A note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

fn not_applicable() -> f64 {
    -1.0
}

/// One request and its response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct HarEntry {
    /// The page it belongs to, if a page was recorded before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pageref: Option<String>,
    /// When it was issued, ISO 8601.
    pub started_date_time: String,
    /// Its total time in milliseconds: the sum of its known timings.
    pub time: f64,
    /// The request.
    pub request: HarRequest,
    /// The response.
    pub response: HarResponse,
    /// Cache information; always empty here.
    pub cache: HarCache,
    /// Its phases.
    pub timings: HarTimings,
    /// The server's IP address.
    #[serde(
        rename = "serverIPAddress",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub server_ip_address: Option<String>,
    /// The browser's id for the connection it used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    /// A note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// What it was for (`document`, `script`, `image`, `xhr`, ...), as
    /// Chrome's HAR export names it.
    #[serde(
        rename = "_resourceType",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub resource_type: Option<String>,
}

/// The request of an entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct HarRequest {
    /// The HTTP method.
    pub method: String,
    /// The full URL, fragment included.
    pub url: String,
    /// `HTTP/1.1`, `HTTP/2`, `HTTP/3`, or empty when unknown.
    pub http_version: String,
    /// The cookies of its `Cookie` header.
    pub cookies: Vec<HarCookie>,
    /// Its headers, as sent when the browser reported them.
    pub headers: Vec<HarNameValue>,
    /// The URL's query parameters, decoded.
    pub query_string: Vec<HarNameValue>,
    /// Its body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_data: Option<HarPostData>,
    /// The size of its headers; -1, not known.
    pub headers_size: i64,
    /// The size of its body in bytes.
    pub body_size: i64,
    /// A note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// The response of an entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct HarResponse {
    /// The status code, 0 when there was no response.
    pub status: u16,
    /// The status text.
    pub status_text: String,
    /// `HTTP/1.1`, `HTTP/2`, `HTTP/3`, or empty when unknown.
    pub http_version: String,
    /// The cookies of its `Set-Cookie` headers.
    pub cookies: Vec<HarCookie>,
    /// Its headers.
    pub headers: Vec<HarNameValue>,
    /// Its body.
    pub content: HarContent,
    /// The `Location` of a redirect, else empty.
    #[serde(rename = "redirectURL")]
    pub redirect_url: String,
    /// The size of its headers; -1, not known.
    pub headers_size: i64,
    /// The size of its body as sent; -1, not known (see `_transferSize`).
    pub body_size: i64,
    /// A note, such as that no response came.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// The bytes received for it, headers included, as Chrome's HAR export
    /// names it.
    #[serde(
        rename = "_transferSize",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub transfer_size: Option<i64>,
    /// Why it failed, such as `net::ERR_CONNECTION_REFUSED`, as Chrome's HAR
    /// export names it.
    #[serde(rename = "_error", default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A header or a query parameter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct HarNameValue {
    /// Its name.
    pub name: String,
    /// Its value.
    pub value: String,
    /// A note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

impl HarNameValue {
    fn new(name: &str, value: &str) -> Self {
        Self {
            name: name.to_owned(),
            value: value.to_owned(),
            comment: None,
        }
    }
}

/// A cookie sent or set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct HarCookie {
    /// Its name.
    pub name: String,
    /// Its value.
    pub value: String,
    /// Its `Path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Its `Domain`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// Its `Expires`, as the server wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<String>,
    /// Whether it is `HttpOnly`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_only: Option<bool>,
    /// Whether it is `Secure`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secure: Option<bool>,
    /// A note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

impl HarCookie {
    fn new(name: &str, value: &str) -> Self {
        Self {
            name: name.to_owned(),
            value: value.to_owned(),
            path: None,
            domain: None,
            expires: None,
            http_only: None,
            secure: None,
            comment: None,
        }
    }
}

/// The body of a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct HarPostData {
    /// Its `Content-Type`.
    pub mime_type: String,
    /// The body (binary bytes are replaced as in lossy UTF-8).
    pub text: String,
    /// A note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// The body of a response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct HarContent {
    /// Its size in bytes once decoded.
    pub size: i64,
    /// Bytes saved by compression.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compression: Option<i64>,
    /// Its MIME type.
    pub mime_type: String,
    /// The body, when [`HarOptions::content`] kept it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// `base64` when `text` is base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
    /// A note, such as why the body was not kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// Cache information; this recorder leaves it empty, as HAR allows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct HarCache {
    /// A note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// The phases of a request in milliseconds, -1 for one that did not happen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct HarTimings {
    /// Waiting in the queue and for a connection.
    pub blocked: f64,
    /// Resolving the host name.
    pub dns: f64,
    /// Opening the connection, TLS included.
    pub connect: f64,
    /// Sending the request.
    pub send: f64,
    /// Waiting for the first byte of the response.
    pub wait: f64,
    /// Receiving the response.
    pub receive: f64,
    /// The TLS handshake (also counted in `connect`).
    pub ssl: f64,
    /// A note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wall_clock_time_is_utc_with_three_digits_of_milliseconds() {
        assert_eq!(iso_time(1_700_000_000.123), "2023-11-14T22:13:20.123Z");
        assert_eq!(iso_time(1_700_000_000.0), "2023-11-14T22:13:20.000Z");
        assert_eq!(iso_time(1_700_000_000.1), "2023-11-14T22:13:20.100Z");
        assert_eq!(iso_time(-1.5), "1969-12-31T23:59:58.500Z");
        assert_eq!(
            iso_time(f64::MAX),
            "",
            "a time no calendar holds is left blank"
        );
    }

    fn event(method: &str, params: Value) -> CdpEvent {
        CdpEvent {
            method: method.to_owned(),
            params,
            session_id: Some("S1".to_owned()),
        }
    }

    #[test]
    fn past_the_entry_cap_nothing_more_is_kept() {
        let mut recording = Recording::new("T1".to_owned(), "S1".to_owned(), HarOptions::new());
        for n in 0..MAX_ENTRIES {
            let params = json!({
                "requestId": format!("R{n}"), "timestamp": 1.0,
                "request": { "url": "https://a.test/" },
            });
            recording.note(&event("Network.requestWillBeSent", params));
        }

        // Navigations whose wire headers come first, as they may.
        for n in 0..100 {
            let id = format!("X{n}");
            let headers = json!({ "requestId": id, "statusCode": 200, "headers": {} });
            recording.note(&event(
                "Network.requestWillBeSentExtraInfo",
                headers.clone(),
            ));
            recording.note(&event("Network.responseReceivedExtraInfo", headers));
            let request = json!({
                "requestId": id, "loaderId": id, "frameId": "T1", "type": "Document",
                "timestamp": 2.0, "request": { "url": "https://b.test/" },
            });
            recording.note(&event("Network.requestWillBeSent", request));
        }

        assert_eq!(recording.entries.len(), MAX_ENTRIES);
        assert_eq!(recording.dropped, 100);
        assert!(recording.early_request_extra.is_empty());
        assert!(recording.pending_response_extra.is_empty());
        assert!(
            recording.pages.is_empty(),
            "no page for a dropped navigation"
        );
    }

    fn sample_har_entry(url: &str) -> HarEntry {
        HarEntry {
            pageref: Some("page_1".to_owned()),
            started_date_time: "2026-11-23T12:00:00.000Z".to_owned(),
            time: 42.0,
            request: HarRequest {
                method: "GET".to_owned(),
                url: url.to_owned(),
                http_version: "HTTP/1.1".to_owned(),
                cookies: Vec::new(),
                headers: Vec::new(),
                query_string: Vec::new(),
                post_data: None,
                headers_size: -1,
                body_size: 0,
                comment: None,
            },
            response: HarResponse {
                status: 200,
                status_text: "OK".to_owned(),
                http_version: "HTTP/1.1".to_owned(),
                cookies: Vec::new(),
                headers: Vec::new(),
                content: HarContent {
                    size: 13,
                    compression: None,
                    mime_type: "text/plain".to_owned(),
                    text: Some("Hello, world!".to_owned()),
                    encoding: None,
                    comment: None,
                },
                redirect_url: String::new(),
                headers_size: -1,
                body_size: -1,
                comment: None,
                transfer_size: Some(13),
                error: None,
            },
            cache: HarCache::default(),
            timings: HarTimings {
                blocked: 0.0,
                dns: -1.0,
                connect: -1.0,
                send: 1.0,
                wait: 20.0,
                receive: 21.0,
                ssl: -1.0,
                comment: None,
            },
            server_ip_address: Some("127.0.0.1".to_owned()),
            connection: Some("1".to_owned()),
            comment: None,
            resource_type: Some("document".to_owned()),
        }
    }

    #[tokio::test]
    async fn streaming_writer_jsonl_outputs_valid_lines() {
        let buffer = SharedBuffer::new();
        let mut writer = HarStreamWriter::from_writer(buffer.clone()).jsonl();
        assert_eq!(writer.stream_format(), HarStreamFormat::JsonLines);

        let entry1 = sample_har_entry("https://example.com/api/1");
        let entry2 = sample_har_entry("https://example.com/api/2");
        writer.write_entry(&entry1).await.expect("write entry 1");
        writer.write_entry(&entry2).await.expect("write entry 2");
        let stats = writer.finish().await.expect("finish writer");

        assert_eq!(stats.entries_count, 2);
        assert!(stats.bytes_written > 0);

        let output = buffer.to_string_lossy();
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 2);

        let parsed1: HarEntry = serde_json::from_str(lines[0]).expect("parse line 1");
        let parsed2: HarEntry = serde_json::from_str(lines[1]).expect("parse line 2");
        assert_eq!(parsed1.request.url, "https://example.com/api/1");
        assert_eq!(parsed2.request.url, "https://example.com/api/2");
    }

    #[tokio::test]
    async fn streaming_writer_har_chunks_outputs_valid_har() {
        let buffer = SharedBuffer::new();
        let mut writer = HarStreamWriter::from_writer(buffer.clone()).har_chunks();
        assert_eq!(writer.stream_format(), HarStreamFormat::HarChunks);

        let entry1 = sample_har_entry("https://example.com/item/a");
        let entry2 = sample_har_entry("https://example.com/item/b");
        writer.write_entry(&entry1).await.expect("write entry 1");
        writer.write_entry(&entry2).await.expect("write entry 2");
        let stats = writer.finish().await.expect("finish writer");

        assert_eq!(stats.entries_count, 2);

        let output = buffer.to_string_lossy();
        let har: Har = serde_json::from_str(&output).expect("parse complete HAR");
        assert_eq!(har.log.version, "1.2");
        assert_eq!(har.log.creator.name, "seleniumbase-rs");
        assert_eq!(har.log.entries.len(), 2);
        assert_eq!(har.log.entries[0].request.url, "https://example.com/item/a");
        assert_eq!(har.log.entries[1].request.url, "https://example.com/item/b");
    }

    #[tokio::test]
    async fn streaming_writer_from_path_writes_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file_path = dir.path().join("stream.jsonl");

        let mut writer = HarStreamWriter::from_path(&file_path)
            .await
            .expect("from_path");
        let entry = sample_har_entry("https://example.com/file");
        writer.write_entry(&entry).await.expect("write_entry");
        let stats = writer.finish().await.expect("finish");

        assert_eq!(stats.entries_count, 1);
        let content = std::fs::read_to_string(&file_path).expect("read file");
        assert!(content.contains("https://example.com/file"));
    }

    #[test]
    fn stream_recording_state_emits_without_buffering() {
        let mut state = StreamRecordingState::new("T1".into(), "S1".into(), HarOptions::new());

        for i in 0u32..50 {
            let id = format!("REQ_{i}");
            let req_params = json!({
                "requestId": id,
                "timestamp": 10.0 + f64::from(i),
                "wallTime": 1_700_000_000.0 + f64::from(i),
                "type": "XHR",
                "request": {
                    "url": format!("https://example.com/data/{i}"),
                    "method": "GET",
                    "headers": {}
                }
            });
            let (hop, _) = state.request_will_be_sent(&req_params);
            assert!(hop.is_none());
            // Exactly 1 entry in flight
            assert_eq!(state.in_flight.len(), 1);

            let resp_params = json!({
                "requestId": id,
                "timestamp": 10.5 + f64::from(i),
                "type": "XHR",
                "hasExtraInfo": false,
                "response": {
                    "status": 200,
                    "statusText": "OK",
                    "headers": {},
                    "mimeType": "application/json"
                }
            });
            state.response_received(&resp_params);

            let finish_params = json!({
                "requestId": id,
                "timestamp": 11.0 + f64::from(i),
                "encodedDataLength": 100.0
            });
            let finished_entry = state
                .loading_finished(&finish_params)
                .expect("loading_finished should succeed");
            let entry = finished_entry.expect("entry must be completed");
            assert_eq!(entry.request.url, format!("https://example.com/data/{i}"));

            // Zero entries remaining in flight!
            assert!(
                state.in_flight.is_empty(),
                "in_flight must be empty after request finishes, preventing memory bloat"
            );
        }
    }

    #[test]
    fn stream_recording_state_handles_redirects() {
        let mut state = StreamRecordingState::new("T1".into(), "S1".into(), HarOptions::new());
        let id = "REDIR_1";

        // Hop 1
        let req1 = json!({
            "requestId": id,
            "timestamp": 1.0,
            "wallTime": 1_700_000_000.0,
            "type": "Document",
            "request": { "url": "https://example.com/old", "method": "GET", "headers": {} }
        });
        let (completed, _) = state.request_will_be_sent(&req1);
        assert!(completed.is_none());

        // Hop 2 with redirectResponse
        let req2 = json!({
            "requestId": id,
            "timestamp": 1.5,
            "redirectHasExtraInfo": false,
            "redirectResponse": {
                "status": 302,
                "statusText": "Found",
                "headers": { "Location": "https://example.com/new" },
                "mimeType": "text/html"
            },
            "type": "Document",
            "request": { "url": "https://example.com/new", "method": "GET", "headers": {} }
        });
        let (hop1, _) = state.request_will_be_sent(&req2);
        let hop1 = hop1.expect("hop 1 must be emitted on redirect");
        assert_eq!(hop1.request.url, "https://example.com/old");
        assert_eq!(hop1.response.status, 302);

        // Hop 2 finishes
        let finish_params = json!({
            "requestId": id,
            "timestamp": 2.0,
            "encodedDataLength": 500.0
        });
        let resp2 = json!({
            "requestId": id,
            "timestamp": 1.8,
            "hasExtraInfo": false,
            "response": { "status": 200, "statusText": "OK", "headers": {}, "mimeType": "text/html" }
        });
        state.response_received(&resp2);
        let hop2 = state
            .loading_finished(&finish_params)
            .expect("loading_finished")
            .expect("hop 2");
        assert_eq!(hop2.request.url, "https://example.com/new");
        assert_eq!(hop2.response.status, 200);

        assert!(state.in_flight.is_empty());
    }

    #[test]
    fn format_display_and_from_str() {
        use std::str::FromStr;
        assert_eq!(HarStreamFormat::JsonLines.to_string(), "jsonl");
        assert_eq!(HarStreamFormat::HarChunks.to_string(), "har-chunks");
        assert_eq!(HarStreamFormat::RawEvents.to_string(), "raw-events");

        assert_eq!(
            HarStreamFormat::from_str("jsonl").unwrap(),
            HarStreamFormat::JsonLines
        );
        assert_eq!(
            HarStreamFormat::from_str("har").unwrap(),
            HarStreamFormat::HarChunks
        );
        assert_eq!(
            HarStreamFormat::from_str("raw").unwrap(),
            HarStreamFormat::RawEvents
        );
        assert!(HarStreamFormat::from_str("invalid").is_err());

        let stats = HarStreamStats {
            entries_count: 5,
            bytes_written: 1024,
        };
        assert_eq!(stats.to_string(), "5 entries, 1024 bytes written");
    }
}
