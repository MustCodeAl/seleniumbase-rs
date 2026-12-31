//! The DevTools Protocol connection behind `Browser`.
//!
//! One WebSocket carries every tab's traffic. A background task reads it,
//! completes the pending request that matches each response `id`, and
//! broadcasts everything else as an event, so commands issued from different
//! tabs never block one another.
//!
//! The connection is an enum rather than a trait: a real socket, a channel the
//! caller carries (`CdpTransport`, page-scoped), or
//! (with the `test-util` feature) a scripted `MockCtrl`.

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio::sync::{Mutex, broadcast, oneshot};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config};

pub use super::sync::CdpEvent;
#[cfg(test)]
use super::sync::dispatch;
use super::sync::{
    Base64Payload, BinaryReply, EVENT_BACKLOG, Pending, PendingBinary, Reply, await_reply,
    decode_base64_value, dispatch_binary_text, dispatch_text, locked,
};
use crate::common::arena::ScratchArena;
use crate::error::{ErrorKind, SeleniumBaseError};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// How long the WebSocket handshake with a DevTools endpoint may take.
pub(crate) const CDP_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long [`Client::close`] waits for the browser to take the close frame.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// The largest message the connection takes from the browser: 256 MiB, as in
/// Puppeteer.
///
/// Chrome sends each message as one WebSocket frame, and some answers are
/// large: `Network.getResponseBody` returns a whole body, base64 (a third
/// larger) when it is binary. A message over the limit is a read error that
/// closes the connection for every tab, and the WebSocket defaults (16 MiB a
/// frame) are reached by a 12 MiB image.
const MAX_MESSAGE_BYTES: usize = 256 << 20;

/// A stream of protocol events.
///
/// Create one *before* triggering the action you want to observe, otherwise
/// the event can arrive before anything is listening.
#[derive(Debug)]
pub struct Events {
    rx: broadcast::Receiver<CdpEvent>,
    session: Option<Arc<str>>,
    /// The events skipped so far for falling behind, of every session.
    missed: u64,
}

impl Events {
    /// Keeps only the events that belong to one tab's session.
    #[cfg(feature = "plugins")]
    pub(crate) fn for_session(mut self, session: &str) -> Self {
        self.session = Some(Arc::from(session));
        self
    }

    /// Keeps only the events that belong to one tab's session, reusing an existing `Arc<str>`.
    pub(crate) fn for_session_arc(mut self, session: Arc<str>) -> Self {
        self.session = Some(session);
        self
    }

    /// Returns the next event, or `None` once the browser connection closes.
    ///
    /// A listener that falls too far behind skips the events it missed.
    pub async fn next(&mut self) -> Option<CdpEvent> {
        loop {
            match self.rx.recv().await {
                Ok(event) => {
                    let wanted = self
                        .session
                        .as_deref()
                        .is_none_or(|session| event.session_id.as_deref() == Some(session));
                    if wanted {
                        return Some(event);
                    }
                }
                Err(broadcast::error::RecvError::Lagged(skipped)) => self.missed += skipped,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }

    /// How many events [`next`](Self::next) has skipped so far because this
    /// listener fell too far behind, counting those of every session.
    #[must_use]
    pub(crate) fn missed(&self) -> u64 {
        self.missed
    }

    /// Waits for the next event named `method`, skipping all others.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if it does not arrive in
    /// `timeout`, and [`ErrorKind::BrowserDisconnected`](crate::ErrorKind::BrowserDisconnected) if the
    /// connection closes first.
    pub async fn wait_for(
        &mut self,
        method: &str,
        timeout: Duration,
    ) -> Result<CdpEvent, SeleniumBaseError> {
        let wait = async {
            loop {
                match self.next().await {
                    Some(event) if event.method == method => return Ok(event),
                    Some(_) => {}
                    None => {
                        return Err(SeleniumBaseError::browser_disconnected(format!(
                            "connection closed while waiting for {method}"
                        )));
                    }
                }
            }
        };
        tokio::time::timeout(timeout, wait)
            .await
            .unwrap_or_else(|_| {
                Err(SeleniumBaseError::wait_timeout(
                    method.to_owned(),
                    Some(timeout),
                ))
            })
    }
}

/// A connection to a browser's DevTools endpoint.
#[derive(Debug)]
pub(crate) struct Client {
    link: Link,
    /// Set by [`close`](Self::close): every later command fails at once.
    closed: AtomicBool,
}

#[derive(Debug)]
enum Link {
    Ws(WsLink),
    Channel(super::channel::ChannelLink),
    #[cfg(any(test, feature = "test-util"))]
    Mock(super::mock::MockCtrl),
}

struct WsLink {
    sink: Mutex<SplitSink<Ws, Message>>,
    pending: Pending,
    pending_binary: PendingBinary,
    binary_in_flight: Arc<AtomicUsize>,
    next_id: AtomicU64,
    events: broadcast::Sender<CdpEvent>,
    reader: JoinHandle<()>,
}

/// Decrements [`WsLink::binary_in_flight`] even if a capture future is
/// cancelled or times out.
struct BinaryInFlightGuard<'a>(&'a AtomicUsize);

impl Drop for BinaryInFlightGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

impl std::fmt::Debug for WsLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WsLink").finish_non_exhaustive()
    }
}

impl Client {
    /// Connects to a DevTools WebSocket such as
    /// `ws://127.0.0.1:9222/devtools/browser/<id>`.
    ///
    /// Gives up after [`CONNECT_TIMEOUT`] when the endpoint takes the
    /// connection but never finishes the handshake.
    pub(crate) async fn connect(ws_url: &str) -> Result<Self, SeleniumBaseError> {
        Self::connect_within(ws_url, CDP_CONNECT_TIMEOUT).await
    }

    /// [`connect`](Self::connect) with the handshake bounded by `timeout`.
    async fn connect_within(ws_url: &str, timeout: Duration) -> Result<Self, SeleniumBaseError> {
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES))
            .read_buffer_size(256 * 1024);
        let connecting = connect_async_with_config(ws_url, Some(config), true);
        let (stream, _) = tokio::time::timeout(timeout, connecting)
            .await
            .map_err(|_elapsed| {
                SeleniumBaseError::cdp_driver(format!(
                    "WebSocket connect to {ws_url} got no handshake within {timeout:?}"
                ))
            })?
            .map_err(|e| {
                SeleniumBaseError::new(
                    ErrorKind::CdpDriver(format!("WebSocket connect to {ws_url} failed: {e:#}")),
                    e,
                )
            })?;
        let (sink, source) = stream.split();
        let pending: Pending = Arc::new(StdMutex::new(HashMap::new()));
        let pending_binary: PendingBinary = Arc::new(StdMutex::new(HashMap::new()));
        let binary_in_flight = Arc::new(AtomicUsize::new(0));
        let (events, _) = broadcast::channel(EVENT_BACKLOG);
        let reader = tokio::spawn(read_loop(
            source,
            Arc::clone(&pending),
            Arc::clone(&pending_binary),
            Arc::clone(&binary_in_flight),
            events.clone(),
        ));
        Ok(Self {
            closed: AtomicBool::new(false),

            link: Link::Ws(WsLink {
                sink: Mutex::new(sink),
                pending,
                pending_binary,
                binary_in_flight,
                next_id: AtomicU64::new(1),
                events,
                reader,
            }),
        })
    }

    #[cfg(any(test, feature = "test-util"))]
    pub(crate) fn mocked(ctrl: super::mock::MockCtrl) -> Self {
        Self {
            closed: AtomicBool::new(false),

            link: Link::Mock(ctrl),
        }
    }

    /// A connection over a page-scoped channel the caller carries, and the
    /// inbox its answers and events go into.
    pub(crate) fn over_channel(
        transport: impl super::channel::CdpTransport,
    ) -> (Self, super::channel::CdpInbox) {
        let (link, inbox) = super::channel::ChannelLink::new(transport);
        let client = Self {
            closed: AtomicBool::new(false),
            link: Link::Channel(link),
        };
        (client, inbox)
    }

    /// Whether this connection is a page-scoped channel rather than a
    /// browser endpoint.
    pub(crate) fn is_channel(&self) -> bool {
        matches!(self.link, Link::Channel(_))
    }

    /// Whether this connection is backed by a live DevTools WebSocket.
    pub(crate) fn is_ws(&self) -> bool {
        matches!(self.link, Link::Ws(_))
    }

    /// Subscribes to protocol events from every tab.
    pub(crate) fn events(&self) -> Events {
        let rx = match &self.link {
            Link::Ws(ws) => ws.events.subscribe(),
            Link::Channel(channel) => channel.subscribe(),
            #[cfg(any(test, feature = "test-util"))]
            Link::Mock(ctrl) => ctrl.subscribe(),
        };
        Events {
            rx,
            session: None,
            missed: 0,
        }
    }

    /// Sends a command and waits for its response.
    ///
    /// `session_id` addresses a tab; `None` addresses the browser itself.
    pub(crate) async fn send(
        &self,
        method: &str,
        params: Value,
        session_id: Option<&str>,
    ) -> Result<Value, SeleniumBaseError> {
        self.ensure_open()?;
        match &self.link {
            Link::Ws(ws) => ws.send_typed(method, &params, session_id).await,
            Link::Channel(channel) => channel.send(method, params, session_id).await,
            #[cfg(any(test, feature = "test-util"))]
            Link::Mock(ctrl) => match ctrl.handle(method, params, session_id) {
                Ok(value) => Ok(value),
                Err(message) => Err(SeleniumBaseError::cdp_driver(format!(
                    "{method}: {message}"
                ))),
            },
        }
    }

    /// Sends a typed command and waits for its response without building an
    /// intermediate `serde_json::Map` on the live WebSocket path.
    pub(crate) async fn send_typed<P: serde::Serialize + Sync>(
        &self,
        method: &str,
        params: &P,
        session_id: Option<&str>,
    ) -> Result<Value, SeleniumBaseError> {
        self.ensure_open()?;
        match &self.link {
            Link::Ws(ws) => ws.send_typed(method, params, session_id).await,
            Link::Channel(channel) => {
                let value = serde_json::to_value(params)?;
                channel.send(method, value, session_id).await
            }
            #[cfg(any(test, feature = "test-util"))]
            Link::Mock(ctrl) => {
                let value = serde_json::to_value(params)?;
                match ctrl.handle(method, value, session_id) {
                    Ok(value) => Ok(value),
                    Err(message) => Err(SeleniumBaseError::cdp_driver(format!(
                        "{method}: {message}"
                    ))),
                }
            }
        }
    }

    /// Sends a capture command whose response carries a base64 `"data"` field
    /// (`Page.captureScreenshot`, `Page.printToPDF`), decoding straight from
    /// the WebSocket text frame without allocating a `serde_json::Value`.
    pub(crate) async fn send_base64_data(
        &self,
        method: &str,
        raw_params_json: &str,
        session_id: Option<&str>,
    ) -> Result<Base64Payload, SeleniumBaseError> {
        self.ensure_open()?;
        match &self.link {
            Link::Ws(ws) => {
                ws.send_base64_data(method, raw_params_json, session_id)
                    .await
            }
            Link::Channel(_) => {
                let params: Value = serde_json::from_str(raw_params_json)?;
                let value = self.send(method, params, session_id).await?;
                Ok(decode_base64_value(&value))
            }
            #[cfg(any(test, feature = "test-util"))]
            Link::Mock(_) => {
                let params: Value = serde_json::from_str(raw_params_json)?;
                let value = self.send(method, params, session_id).await?;
                Ok(decode_base64_value(&value))
            }
        }
    }

    /// Sends commands one after another without waiting for a response in
    /// between, then waits for all of them, and returns the results in order.
    ///
    /// The browser runs commands for a tab in the order they arrive, so the
    /// effect is the same as sending them one at a time. What changes is the
    /// time: a command that Chrome answers late no longer holds up the ones
    /// behind it. If any command fails, the first error is returned; the others
    /// were already sent and still run.
    pub(crate) async fn send_ordered(
        &self,
        commands: Vec<(&str, Value)>,
        session_id: Option<&str>,
    ) -> Result<Vec<Value>, SeleniumBaseError> {
        self.ensure_open()?;
        match &self.link {
            Link::Ws(ws) => ws.send_ordered_typed(&commands, session_id).await,
            Link::Channel(channel) => channel.send_ordered(commands, session_id).await,
            #[cfg(any(test, feature = "test-util"))]
            Link::Mock(ctrl) => {
                let mut results = Vec::with_capacity(commands.len());
                let mut first_error = None;
                for (method, params) in commands {
                    match ctrl.handle(method, params, session_id) {
                        Ok(result) => results.push(result),
                        Err(message) => {
                            first_error.get_or_insert_with(|| {
                                SeleniumBaseError::cdp_driver(format!("{method}: {message}"))
                            });
                        }
                    }
                }
                first_error.map_or(Ok(results), Err)
            }
        }
    }

    /// Sends typed commands in order, discarding result payloads to avoid
    /// allocating a response `Vec<Value>` on input hot paths.
    pub(crate) async fn send_ordered_typed_unit<P: serde::Serialize + Sync>(
        &self,
        commands: &[(&str, P)],
        session_id: Option<&str>,
    ) -> Result<(), SeleniumBaseError> {
        self.ensure_open()?;
        match &self.link {
            Link::Ws(ws) => ws.send_ordered_typed_unit(commands, session_id).await,
            Link::Channel(channel) => {
                let mut owned = Vec::with_capacity(commands.len());
                for (method, params) in commands {
                    owned.push((*method, serde_json::to_value(params)?));
                }
                channel.send_ordered(owned, session_id).await?;
                Ok(())
            }
            #[cfg(any(test, feature = "test-util"))]
            Link::Mock(ctrl) => {
                let mut first_error = None;
                for (method, params) in commands {
                    let params = serde_json::to_value(params)?;
                    if let Err(message) = ctrl.handle(method, params, session_id) {
                        first_error.get_or_insert_with(|| {
                            SeleniumBaseError::cdp_driver(format!("{method}: {message}"))
                        });
                    }
                }
                first_error.map_or(Ok(()), Err)
            }
        }
    }

    /// Whether the connection is still usable.
    pub(crate) fn is_open(&self) -> bool {
        match &self.link {
            Link::Ws(ws) => !ws.reader.is_finished() && !self.closed.load(Ordering::SeqCst),
            Link::Channel(channel) => channel.is_open() && !self.closed.load(Ordering::SeqCst),
            #[cfg(any(test, feature = "test-util"))]
            Link::Mock(ctrl) => !ctrl.is_disconnected(),
        }
    }

    /// Ends the connection: every later command fails with
    /// [`ErrorKind::BrowserDisconnected`](crate::ErrorKind::BrowserDisconnected), and the browser drops the
    /// sessions this client attached. Closing twice is harmless.
    pub(crate) async fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        match &self.link {
            Link::Ws(ws) => {
                // A close frame ends the browser's sessions for this client:
                // what they changed (emulation, injected scripts, request
                // interception) goes with them. A peer that does not answer
                // is not waited for.
                let closing = async { ws.sink.lock().await.close().await };
                if tokio::time::timeout(CLOSE_TIMEOUT, closing).await.is_err() {
                    tracing::debug!("CDP WebSocket close timed out");
                }
                ws.reader.abort();
                // Whatever still waits for an answer learns the connection is gone.
                locked(&ws.pending).clear();
                locked(&ws.pending_binary).clear();
            }
            Link::Channel(channel) => {
                // A channel has no close frame, so what this client set in
                // the page (overrides, injected scripts) stays: the page is
                // the app's. Commands still waiting fail now.
                channel.close();
            }
            #[cfg(any(test, feature = "test-util"))]
            Link::Mock(ctrl) => ctrl.disconnect(),
        }
    }

    /// Fails once [`close`](Self::close) has run.
    fn ensure_open(&self) -> Result<(), SeleniumBaseError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(SeleniumBaseError::browser_disconnected(
                "the browser handle was closed",
            ));
        }
        Ok(())
    }
}

#[derive(serde::Serialize)]
struct OutboundCdpCommand<'a, P: ?Sized> {
    id: u64,
    method: &'a str,
    params: &'a P,
    #[serde(skip_serializing_if = "Option::is_none", rename = "sessionId")]
    session_id: Option<&'a str>,
}

impl WsLink {
    /// Registers a command and returns its id, the frame to write, and the
    /// receiver its response will arrive on.
    ///
    /// Registering comes first: the response can beat the insert otherwise.
    fn encode_command<P: serde::Serialize + ?Sized>(
        &self,
        method: &str,
        params: &P,
        session_id: Option<&str>,
    ) -> (u64, Message) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let cmd = OutboundCdpCommand {
            id,
            method,
            params,
            session_id,
        };
        let scratch = ScratchArena::<1024>::new();
        let mut buf = scratch.vec_with_capacity::<u8>(256);
        let frame = match serde_json::to_writer(&mut buf, &cmd) {
            Ok(()) => match std::str::from_utf8(&buf) {
                Ok(json_text) => Message::Text(json_text.into()),
                Err(err) => {
                    tracing::error!(%err, method, "serialized CDP command was not valid UTF-8");
                    Message::Text(format!(r#"{{"id":{id},"method":"{method}"}}"#).into())
                }
            },
            Err(err) => {
                tracing::error!(%err, method, "failed to serialize CDP command");
                Message::Text(format!(r#"{{"id":{id},"method":"{method}"}}"#).into())
            }
        };
        (id, frame)
    }

    fn register<P: serde::Serialize + ?Sized>(
        &self,
        method: &str,
        params: &P,
        session_id: Option<&str>,
    ) -> (u64, Message, Reply) {
        let (id, frame) = self.encode_command(method, params, session_id);
        let (tx, rx) = oneshot::channel();
        locked(&self.pending).insert(id, tx);
        (id, frame, rx)
    }

    async fn send_typed<P: serde::Serialize + Sync>(
        &self,
        method: &str,
        params: &P,
        session_id: Option<&str>,
    ) -> Result<Value, SeleniumBaseError> {
        let (id, frame, rx) = self.register(method, params, session_id);
        let sent = self.sink.lock().await.send(frame).await;
        if let Err(error) = sent {
            self.forget(id);
            return Err(SeleniumBaseError::browser_disconnected(format!(
                "sending {method} failed: {error}"
            )));
        }
        self.finish(id, method, rx).await
    }

    async fn send_base64_data(
        &self,
        method: &str,
        raw_params_json: &str,
        session_id: Option<&str>,
    ) -> Result<Base64Payload, SeleniumBaseError> {
        let (id, frame, rx) = self.register_binary(method, raw_params_json, session_id);
        let _guard = BinaryInFlightGuard(&self.binary_in_flight);
        let sent = self.sink.lock().await.send(frame).await;
        if let Err(error) = sent {
            locked(&self.pending_binary).remove(&id);
            return Err(SeleniumBaseError::browser_disconnected(format!(
                "sending {method} failed: {error}"
            )));
        }
        await_reply(&self.pending_binary, id, method, rx).await
    }

    fn register_binary(
        &self,
        method: &str,
        raw_params_json: &str,
        session_id: Option<&str>,
    ) -> (u64, Message, BinaryReply) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let scratch = ScratchArena::<512>::new();
        let mut buf = scratch.vec_with_capacity::<u8>(192);
        let mut written = write!(
            buf,
            r#"{{"id":{id},"method":"{method}","params":{raw_params_json}"#
        );
        if written.is_ok()
            && let Some(sid) = session_id
        {
            written = buf
                .write_all(br#","sessionId":"#)
                .and_then(|()| serde_json::to_writer(&mut buf, sid).map_err(std::io::Error::other));
        }
        if written.is_ok() {
            written = buf.write_all(b"}");
        }
        let frame = match written {
            Ok(()) => match std::str::from_utf8(&buf) {
                Ok(json_text) => Message::Text(json_text.into()),
                Err(err) => {
                    tracing::error!(%err, method, "serialized binary CDP command was not UTF-8");
                    Message::Text(format!(r#"{{"id":{id},"method":"{method}"}}"#).into())
                }
            },
            Err(err) => {
                tracing::error!(%err, method, "failed to serialize binary CDP command");
                Message::Text(format!(r#"{{"id":{id},"method":"{method}"}}"#).into())
            }
        };
        let (tx, rx) = oneshot::channel();
        self.binary_in_flight.fetch_add(1, Ordering::Release);
        locked(&self.pending_binary).insert(id, tx);
        (id, frame, rx)
    }

    /// Writes every command under one hold of the socket, so nothing can come
    /// between them, then waits for the responses in order.
    async fn send_ordered_typed<P: serde::Serialize + Sync>(
        &self,
        commands: &[(&str, P)],
        session_id: Option<&str>,
    ) -> Result<Vec<Value>, SeleniumBaseError> {
        let mut waiting: Vec<(u64, &str, Reply)> = Vec::with_capacity(commands.len());
        {
            let mut sink = self.sink.lock().await;
            let mut written = Ok(());
            let mut failed = "";
            for (method, params) in commands {
                let (id, frame, rx) = self.register(method, params, session_id);
                waiting.push((id, *method, rx));
                written = sink.feed(frame).await;
                if written.is_err() {
                    failed = *method;
                    break;
                }
            }
            if written.is_ok() {
                written = sink.flush().await;
                failed = "the batch";
            }
            if let Err(error) = written {
                for (id, _, _) in &waiting {
                    self.forget(*id);
                }
                return Err(SeleniumBaseError::browser_disconnected(format!(
                    "sending {failed} failed: {error}"
                )));
            }
        }
        let mut results = Vec::with_capacity(waiting.len());
        let mut remaining = waiting.into_iter();
        while let Some((id, method, rx)) = remaining.next() {
            match self.finish(id, method, rx).await {
                Ok(result) => results.push(result),
                Err(error) => {
                    // The rest already ran or will; their answers are not wanted.
                    for (id, _, _) in remaining {
                        self.forget(id);
                    }
                    return Err(error);
                }
            }
        }
        Ok(results)
    }

    /// Registers all commands under a single `pending` lock, writes them under one socket hold,
    /// and awaits replies without allocating a result `Vec<Value>`.
    async fn send_ordered_typed_unit<P: serde::Serialize + Sync>(
        &self,
        commands: &[(&str, P)],
        session_id: Option<&str>,
    ) -> Result<(), SeleniumBaseError> {
        let mut frames: Vec<Message> = Vec::with_capacity(commands.len());
        let mut waiting: Vec<(u64, &str, Reply)> = Vec::with_capacity(commands.len());
        {
            let mut pending = locked(&self.pending);
            for (method, params) in commands {
                let (id, frame) = self.encode_command(method, params, session_id);
                let (tx, rx) = oneshot::channel();
                pending.insert(id, tx);
                frames.push(frame);
                waiting.push((id, *method, rx));
            }
        }
        {
            let mut sink = self.sink.lock().await;
            let mut written = Ok(());
            let mut failed = "";
            for (frame, &(_, method, _)) in frames.into_iter().zip(&waiting) {
                written = sink.feed(frame).await;
                if written.is_err() {
                    failed = method;
                    break;
                }
            }
            if written.is_ok() {
                written = sink.flush().await;
                failed = "the batch";
            }
            if let Err(error) = written {
                let mut pending = locked(&self.pending);
                for (id, _, _) in &waiting {
                    pending.remove(id);
                }
                return Err(SeleniumBaseError::browser_disconnected(format!(
                    "sending {failed} failed: {error}"
                )));
            }
        }
        let mut remaining = waiting.into_iter();
        while let Some((id, method, rx)) = remaining.next() {
            if let Err(error) = self.finish(id, method, rx).await {
                let mut pending = locked(&self.pending);
                for (id, _, _) in remaining {
                    pending.remove(&id);
                }
                return Err(error);
            }
        }
        Ok(())
    }

    /// Waits for the response to a command that has been written.
    async fn finish(&self, id: u64, method: &str, rx: Reply) -> Result<Value, SeleniumBaseError> {
        await_reply(&self.pending, id, method, rx).await
    }

    fn forget(&self, id: u64) {
        locked(&self.pending).remove(&id);
    }
}

impl Drop for WsLink {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

/// Reads frames until the socket closes, routing each to its destination.
async fn read_loop(
    mut source: SplitStream<Ws>,
    pending: Pending,
    pending_binary: PendingBinary,
    binary_in_flight: Arc<AtomicUsize>,
    events: broadcast::Sender<CdpEvent>,
) {
    while let Some(frame) = source.next().await {
        match frame {
            Ok(Message::Text(text)) => {
                if binary_in_flight.load(Ordering::Acquire) > 0
                    && dispatch_binary_text(&text, &pending_binary)
                {
                    continue;
                }
                dispatch_text(&text, &pending, &events);
            }
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => {}
        }
    }

    // The socket is gone: fail everything still waiting so callers do not hang
    // until their own timeout.
    let waiting: Vec<_> = locked(&pending).drain().collect();
    for (_, tx) in waiting {
        if tx.send(Err("connection closed".to_owned())).is_err() {
            tracing::trace!("CDP command waiter already dropped on disconnect");
        }
    }
    let waiting_binary: Vec<_> = locked(&pending_binary).drain().collect();
    for (_, tx) in waiting_binary {
        if tx.send(Err("connection closed".to_owned())).is_err() {
            tracing::trace!("CDP command waiter already dropped on disconnect");
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::sb_cdp::client::*;
    use serde_json::json;

    /// An endpoint that takes the connection but never answers the handshake
    /// ends the connect with an error naming it, instead of hanging the
    /// launch or the attach.
    #[tokio::test]
    async fn a_handshake_that_never_comes_is_given_up() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test TCP listener");
        let url = format!(
            "ws://{}/devtools/browser/x",
            listener.local_addr().expect("read local socket address")
        );
        let silent = tokio::spawn(async move {
            let (_stream, _) = listener.accept().await.expect("accept incoming connection");
            std::future::pending::<()>().await;
        });
        let connected = tokio::time::timeout(
            Duration::from_secs(10),
            Client::connect_within(&url, Duration::from_millis(300)),
        )
        .await
        .expect("the handshake timeout ends the connect");
        let error = connected
            .expect_err("no client without a handshake")
            .to_string();
        assert!(
            error.contains(&url) && error.contains("handshake"),
            "{error}"
        );
        silent.abort();
    }

    fn pending_with(id: u64) -> (Pending, oneshot::Receiver<Result<Value, String>>) {
        let (tx, rx) = oneshot::channel();
        let pending: Pending = Arc::new(StdMutex::new(HashMap::new()));
        pending.lock().expect("acquire mutex lock").insert(id, tx);
        (pending, rx)
    }

    #[test]
    fn a_response_completes_only_the_request_it_answers() {
        let (pending, mut rx) = pending_with(7);
        let (events, _keep) = broadcast::channel(4);
        dispatch(json!({"id": 99, "result": {}}), &pending, &events);
        assert!(
            rx.try_recv().is_err(),
            "an unrelated response must not complete request 7"
        );
        dispatch(json!({"id": 7, "result": {"ok": true}}), &pending, &events);
        assert_eq!(
            rx.try_recv()
                .expect("receive channel message")
                .expect("received message should be Ok"),
            json!({"ok": true})
        );
        assert!(pending.lock().expect("acquire mutex lock").is_empty());
    }

    #[test]
    fn a_protocol_error_carries_the_browsers_message() {
        let (pending, mut rx) = pending_with(1);
        let (events, _keep) = broadcast::channel(4);
        dispatch(
            json!({"id": 1, "error": {"code": -32000, "message": "No node with given id"}}),
            &pending,
            &events,
        );
        assert_eq!(
            rx.try_recv()
                .expect("receive channel message")
                .expect_err("received message should be Err"),
            "No node with given id"
        );
    }

    #[test]
    fn an_event_reaches_subscribers_without_consuming_a_request() {
        let (pending, _rx) = pending_with(1);
        let (events, mut sub) = broadcast::channel(4);
        dispatch(
            json!({"method": "Page.loadEventFired", "params": {"timestamp": 1.5}, "sessionId": "S1"}),
            &pending,
            &events,
        );
        let event = sub.try_recv().expect("receive channel message");
        assert_eq!(event.method, "Page.loadEventFired");
        assert_eq!(event.session_id.as_deref(), Some("S1"));
        assert_eq!(pending.lock().expect("acquire mutex lock").len(), 1);
    }

    #[test]
    fn dispatch_text_routes_responses_errors_and_events_directly() {
        let (pending, mut rx) = pending_with(42);
        let (events, mut sub) = broadcast::channel(4);

        dispatch_text(
            r#"{"method":"Page.domContentEventFired","params":{"timestamp":2.5},"sessionId":"S9"}"#,
            &pending,
            &events,
        );
        let event = sub.try_recv().expect("receive channel message");
        assert_eq!(event.method, "Page.domContentEventFired");
        assert_eq!(event.session_id.as_deref(), Some("S9"));

        dispatch_text(r#"{"id":42,"result":{"value":99}}"#, &pending, &events);
        assert_eq!(
            rx.try_recv()
                .expect("receive channel message")
                .expect("received message should be Ok"),
            json!({"value": 99})
        );
        assert!(pending.lock().expect("acquire mutex lock").is_empty());

        let (pending_err, mut rx_err) = pending_with(43);
        dispatch_text(
            r#"{"id":43,"error":{"code":-32000,"message":"detached"}}"#,
            &pending_err,
            &events,
        );
        assert_eq!(
            rx_err
                .try_recv()
                .expect("receive channel message")
                .expect_err("received message should be Err"),
            "detached"
        );
    }

    /// A DevTools endpoint on a local port that answers every command with
    /// `result`, each answer in one WebSocket frame as Chrome sends them.
    async fn endpoint_answering(result: Value) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test TCP listener");
        let url = format!(
            "ws://{}",
            listener.local_addr().expect("read local socket address")
        );
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept incoming connection");
            let mut socket = tokio_tungstenite::accept_async(stream)
                .await
                .expect("tokio_tungstenite::accept_async should succeed");
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let id =
                    serde_json::from_str::<Value>(&text).expect("parse JSON string")["id"].clone();
                let answer = json!({ "id": id, "result": result }).to_string();
                if socket.send(Message::text(answer)).await.is_err() {
                    break;
                }
            }
        });
        url
    }

    #[tokio::test]
    async fn an_answer_over_16_mib_arrives_and_keeps_the_connection() {
        // A binary body of 13 MiB comes back base64 in one message of over
        // 16 MiB, the frame limit a WebSocket client has by default.
        let body = "A".repeat(17 << 20);
        let url = endpoint_answering(json!({ "body": body, "base64Encoded": true })).await;
        let client = Client::connect(&url).await.expect("connect to endpoint");

        let answer = client
            .send("Network.getResponseBody", json!({ "requestId": "1" }), None)
            .await
            .expect("the large answer");

        assert_eq!(answer["body"].as_str().map(str::len), Some(17 << 20));
        assert!(client.is_open(), "the connection is still up");
    }

    #[tokio::test]
    async fn a_listener_that_falls_behind_counts_what_it_skipped() {
        let (sender, rx) = broadcast::channel(2);
        let mut events = Events {
            rx,
            session: None,
            missed: 0,
        };
        for n in 0..5 {
            sender
                .send(CdpEvent {
                    method: format!("E{n}"),
                    params: json!({}),
                    session_id: None,
                })
                .expect("send message");
        }

        let next = events.next().await.expect("iterator should yield item");

        assert_eq!(next.method, "E3", "the oldest events were lost");
        assert_eq!(events.missed(), 3);
    }

    #[test]
    fn dispatch_binary_text_decodes_fast_path_and_falls_back_on_errors() {
        let pending_binary: PendingBinary = Arc::new(StdMutex::new(HashMap::new()));

        let (tx1, mut rx1) = oneshot::channel();
        pending_binary
            .lock()
            .expect("acquire mutex lock")
            .insert(7, tx1);
        assert!(dispatch_binary_text(
            r#"{"id":7,"result":{"data":"aGVsbG8="},"sessionId":"S1"}"#,
            &pending_binary,
        ));
        assert!(matches!(
            rx1.try_recv().expect("receive channel message").expect("received message should be Ok"),
            Base64Payload::Bytes(ref bytes) if bytes == b"hello"
        ));

        let (tx2, mut rx2) = oneshot::channel();
        pending_binary
            .lock()
            .expect("acquire mutex lock")
            .insert(8, tx2);
        assert!(dispatch_binary_text(
            r#"{"id":8,"sessionId":"S1","result":{"data":"d29ybGQ="}}"#,
            &pending_binary,
        ));
        assert!(matches!(
            rx2.try_recv().expect("receive channel message").expect("received message should be Ok"),
            Base64Payload::Bytes(ref bytes) if bytes == b"world"
        ));

        let (tx3, mut rx3) = oneshot::channel();
        pending_binary
            .lock()
            .expect("acquire mutex lock")
            .insert(9, tx3);
        assert!(dispatch_binary_text(
            r#"{"id":9,"error":{"code":-32000,"message":"cannot capture"}}"#,
            &pending_binary,
        ));
        assert_eq!(
            rx3.try_recv()
                .expect("receive channel message")
                .expect_err("received message should be Err"),
            "cannot capture"
        );

        let (tx4, mut rx4) = oneshot::channel();
        pending_binary
            .lock()
            .expect("acquire mutex lock")
            .insert(10, tx4);
        assert!(dispatch_binary_text(
            r#"{"id":10,"result":{}}"#,
            &pending_binary,
        ));
        assert!(matches!(
            rx4.try_recv()
                .expect("receive channel message")
                .expect("received message should be Ok"),
            Base64Payload::MissingData
        ));

        // Unregistered id is left alone so normal `dispatch_text` handles it.
        assert!(!dispatch_binary_text(
            r#"{"id":999,"result":{"data":"aGk="}}"#,
            &pending_binary,
        ));
    }

    #[tokio::test]
    async fn send_base64_data_streams_bytes_over_websocket() {
        let url = endpoint_answering(json!({ "data": "iVBORw0KGgo=" })).await;
        let client = Client::connect(&url).await.expect("connect to endpoint");

        let payload = client
            .send_base64_data(
                "Page.captureScreenshot",
                r#"{"format":"png","optimizeForSpeed":true}"#,
                Some("S-1"),
            )
            .await
            .expect("binary capture succeeds");

        assert!(matches!(
            payload,
            Base64Payload::Bytes(ref bytes) if bytes == b"\x89PNG\r\n\x1a\n"
        ));
    }
}
