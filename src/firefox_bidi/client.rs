//! WebDriver BiDi JSON-RPC WebSocket transport for driverless Firefox.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{Mutex, broadcast, oneshot};
use tokio::task::JoinHandle;
use tokio_tungstenite::connect_async_with_config;
use tokio_tungstenite::tungstenite::Message;

use crate::error::SeleniumBaseError;

const EVENT_BACKLOG: usize = 256;

/// Event frame emitted by Firefox over WebDriver BiDi (`type == "event"`).
#[derive(Debug, Clone)]
pub struct BidiEvent {
    /// BiDi event method name (for example `browsingContext.load`).
    pub method: String,
    /// Event `params` payload.
    pub params: Value,
}

type PendingMap = Arc<StdMutex<HashMap<u64, oneshot::Sender<Result<Value, SeleniumBaseError>>>>>;

#[derive(Debug)]
pub(super) struct BidiTransport {
    sink: Mutex<
        futures_util::stream::SplitSink<
            tokio_tungstenite::WebSocketStream<
                tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
            >,
            Message,
        >,
    >,
    pending: PendingMap,
    next_id: AtomicU64,
    events: broadcast::Sender<BidiEvent>,
    reader: JoinHandle<()>,
    command_timeout: Duration,
}

impl Drop for BidiTransport {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl BidiTransport {
    pub(super) async fn connect(
        ws_url: &str,
        command_timeout: Duration,
    ) -> Result<Self, SeleniumBaseError> {
        let (stream, _resp) = connect_async_with_config(ws_url, None, true)
            .await
            .map_err(|error| {
                SeleniumBaseError::cdp_driver(format!(
                    "cannot connect to Firefox WebDriver BiDi at {ws_url}"
                ))
                .with_source(error)
            })?;
        let (sink, mut source) = stream.split();
        let pending: PendingMap = Arc::new(StdMutex::new(HashMap::new()));
        let pending_reader = Arc::clone(&pending);
        let (events_tx, _) = broadcast::channel(EVENT_BACKLOG);
        let events_reader = events_tx.clone();

        let reader = tokio::spawn(async move {
            while let Some(item) = source.next().await {
                let msg = match item {
                    Ok(msg) => msg,
                    Err(error) => {
                        tracing::debug!(%error, "Firefox BiDi WebSocket stream ended with error");
                        break;
                    }
                };
                let frame = match msg {
                    Message::Text(text) => match serde_json::from_str::<Value>(text.as_str()) {
                        Ok(frame) => frame,
                        Err(error) => {
                            tracing::debug!(%error, "ignoring non-JSON Firefox BiDi frame");
                            continue;
                        }
                    },
                    Message::Close(_) => break,
                    _ => continue,
                };
                handle_frame(&frame, &pending_reader, &events_reader);
            }
            fail_all_pending(&pending_reader);
        });

        Ok(Self {
            sink: Mutex::new(sink),
            pending,
            next_id: AtomicU64::new(1),
            events: events_tx,
            reader,
            command_timeout,
        })
    }

    pub(super) fn subscribe(&self) -> broadcast::Receiver<BidiEvent> {
        self.events.subscribe()
    }

    pub(super) async fn send(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Value, SeleniumBaseError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut guard = crate::common::poison::locked(&self.pending);
            guard.insert(id, tx);
        }
        let payload = json!({
            "id": id,
            "method": method,
            "params": params,
        });
        let send_res = {
            let mut sink = self.sink.lock().await;
            sink.send(Message::Text(payload.to_string().into())).await
        };
        if let Err(error) = send_res {
            crate::common::poison::locked(&self.pending).remove(&id);
            return Err(SeleniumBaseError::cdp_driver(format!(
                "BiDi send failed for {method}: {error}"
            )));
        }
        match tokio::time::timeout(self.command_timeout, rx).await {
            Ok(Ok(reply)) => reply,
            Ok(Err(_)) => Err(SeleniumBaseError::cdp_driver(format!(
                "BiDi connection closed while awaiting {method}"
            ))),
            Err(_) => {
                crate::common::poison::locked(&self.pending).remove(&id);
                Err(SeleniumBaseError::cdp_driver(format!(
                    "BiDi command {method} timed out after {:?}",
                    self.command_timeout
                )))
            }
        }
    }

    pub(super) async fn close_ws(&self) {
        let mut sink = self.sink.lock().await;
        if let Err(error) = sink.close().await {
            tracing::trace!(%error, "Firefox BiDi WebSocket close failed");
        }
    }
}

fn handle_frame(frame: &Value, pending: &PendingMap, events: &broadcast::Sender<BidiEvent>) {
    if let Some(id) = frame.get("id").and_then(Value::as_u64) {
        let tx = crate::common::poison::locked(pending).remove(&id);
        let Some(tx) = tx else {
            return;
        };
        let frame_type = frame.get("type").and_then(Value::as_str).unwrap_or("");
        let reply = if frame_type == "error" {
            let code = frame
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("unknown error");
            let msg = frame
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("WebDriver BiDi command failed");
            Err(SeleniumBaseError::cdp_driver(format!(
                "BiDi error ({code}): {msg}"
            )))
        } else {
            Ok(frame.get("result").cloned().unwrap_or(Value::Null))
        };
        if tx.send(reply).is_err() {
            tracing::trace!("Firefox BiDi reply waiter already dropped");
        }
        return;
    }

    if frame.get("type").and_then(Value::as_str) == Some("event")
        && let Some(method) = frame.get("method").and_then(Value::as_str)
        && events
            .send(BidiEvent {
                method: method.to_owned(),
                params: frame.get("params").cloned().unwrap_or(Value::Null),
            })
            .is_err()
    {
        tracing::trace!("no Firefox BiDi event subscribers");
    }
}

fn fail_all_pending(pending: &PendingMap) {
    let mut guard = crate::common::poison::locked(pending);
    for (_, tx) in guard.drain() {
        if tx
            .send(Err(SeleniumBaseError::cdp_driver(
                "Firefox WebDriver BiDi connection closed",
            )))
            .is_err()
        {
            tracing::trace!("Firefox BiDi reply waiter already dropped on disconnect");
        }
    }
}
