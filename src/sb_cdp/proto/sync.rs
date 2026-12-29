//! Shared lock and DevTools message-routing primitives for Pure CDP connections.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Mutex as StdMutex, MutexGuard};
use std::time::Duration;

use base64::Engine as _;
use serde_json::Value;
use tokio::sync::{broadcast, oneshot};

use crate::error::SeleniumBaseError;

pub(super) type PendingMap<T> = Arc<StdMutex<HashMap<u64, oneshot::Sender<Result<T, String>>>>>;
pub(super) type Pending = PendingMap<Value>;
/// Where one command's response arrives.
pub(super) type Reply = oneshot::Receiver<Result<Value, String>>;

/// Decoded outcome of a binary CDP capture response (`Page.captureScreenshot` or
/// `Page.printToPDF`), avoiding an intermediate `serde_json::Value` copy of the
/// base64 string on the WebSocket read loop.
#[derive(Debug)]
pub(crate) enum Base64Payload {
    Bytes(Vec<u8>),
    MissingData,
    InvalidBase64(base64::DecodeError),
}

pub(super) type PendingBinary = PendingMap<Base64Payload>;
/// Where one binary capture command's decoded bytes arrive.
pub(super) type BinaryReply = oneshot::Receiver<Result<Base64Payload, String>>;

/// How long a single protocol command may take before it is abandoned.
///
/// Generous because commands such as `Page.printToPDF` legitimately take
/// seconds; navigation has its own, separate limit.
pub(super) const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);

/// Capacity of the CDP event broadcast channel before slow listeners miss events.
pub(super) const EVENT_BACKLOG: usize = 1024;

/// A protocol event pushed by the browser, such as `Page.loadEventFired`.
#[derive(Debug, Clone, PartialEq)]
pub struct CdpEvent {
    /// The event name, for example `Page.loadEventFired`.
    pub method: String,
    /// The event payload.
    pub params: Value,
    /// The tab session the event belongs to, if it came from a tab.
    pub session_id: Option<String>,
}

/// Locks `mutex`, carrying on if another thread panicked while holding it.
///
/// Every critical section guarded this way is a single read, insert or remove,
/// so a panic cannot leave the data half-updated. Continuing is safe, and it
/// keeps one failed task from taking down a long-running server.
pub(crate) fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    crate::common::poison::locked(mutex)
}

/// Waits for the answer to command `id`, which has been handed over, for at
/// most [`COMMAND_TIMEOUT`]. A command that times out is forgotten, so a late
/// answer is dropped.
pub(super) async fn await_reply<T>(
    pending: &PendingMap<T>,
    id: u64,
    method: &str,
    rx: oneshot::Receiver<Result<T, String>>,
) -> Result<T, SeleniumBaseError> {
    match tokio::time::timeout(COMMAND_TIMEOUT, rx).await {
        Ok(Ok(Ok(result))) => Ok(result),
        Ok(Ok(Err(message))) => Err(SeleniumBaseError::cdp_driver(format!(
            "{method}: {message}"
        ))),
        Ok(Err(_)) => Err(SeleniumBaseError::browser_disconnected(format!(
            "connection closed while waiting for {method}"
        ))),
        Err(_) => {
            locked(pending).remove(&id);
            Err(SeleniumBaseError::wait_timeout(
                format!("protocol command {method}"),
                Some(COMMAND_TIMEOUT),
            ))
        }
    }
}

/// Decodes `response["data"]` from a `serde_json::Value` into [`Base64Payload`].
pub(super) fn decode_base64_value(response: &Value) -> Base64Payload {
    let Some(data) = response["data"].as_str() else {
        return Base64Payload::MissingData;
    };
    decode_base64_str(data)
}

fn decode_base64_str(data: &str) -> Base64Payload {
    match base64::engine::general_purpose::STANDARD.decode(data) {
        Ok(bytes) => Base64Payload::Bytes(bytes),
        Err(err) => Base64Payload::InvalidBase64(err),
    }
}

/// Routes a DevTools text frame directly into a waiting binary capture caller
/// (`Page.captureScreenshot` / `Page.printToPDF`), decoding base64 straight
/// from the WebSocket text buffer without allocating a `serde_json::Value`.
///
/// Returns `true` when `text` completed a `pending_binary` waiter; returns
/// `false` so normal `dispatch_text` handles all other frames.
pub(super) fn dispatch_binary_text(text: &str, pending_binary: &PendingBinary) -> bool {
    let Some((id, rest)) = parse_leading_id(text) else {
        return false;
    };
    let Some(tx) = locked(pending_binary).remove(&id) else {
        return false;
    };
    let outcome = if let Some(b64) = extract_fast_base64_data(rest) {
        Ok(decode_base64_str(b64))
    } else {
        match serde_json::from_str::<IncomingFrame>(text) {
            Ok(frame) => match frame.error {
                Some(mut error) => {
                    let message = match error.get_mut("message") {
                        Some(Value::String(msg)) => std::mem::take(msg),
                        _ => error.to_string(),
                    };
                    Err(message)
                }
                None => Ok(decode_base64_value(&frame.result.unwrap_or(Value::Null))),
            },
            Err(err) => Err(format!("invalid DevTools JSON frame: {err}")),
        }
    };
    if tx.send(outcome).is_err() {
        tracing::trace!("sync CDP command waiter already dropped");
    }
    true
}

fn parse_leading_id(text: &str) -> Option<(u64, &str)> {
    let rest = text.trim_start().strip_prefix('{')?.trim_start();
    let rest = rest.strip_prefix(r#""id""#)?.trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let digits_end = rest
        .bytes()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(rest.len());
    if digits_end == 0 {
        return None;
    }
    let id = rest[..digits_end].parse::<u64>().ok()?;
    Some((id, &rest[digits_end..]))
}

/// Parses a plain JSON string literal with no backslash escapes, returning its
/// inner slice and the remaining input after the closing quote.
fn parse_unescaped_json_str(input: &str) -> Option<(&str, &str)> {
    let body = input.trim_start().strip_prefix('"')?;
    let stop = body.find(['"', '\\'])?;
    if body.as_bytes()[stop] == b'\\' {
        return None;
    }
    Some((&body[..stop], &body[stop + 1..]))
}

/// Extracts `result.data` from the remainder of a CDP response frame after
/// `"id":<u64>`, accepting an optional `"sessionId"` field in either order.
/// Returns `None` on any error field, escape sequence, or unexpected shape so
/// the caller falls back to full `serde_json` deserialization.
fn extract_fast_base64_data(mut rest: &str) -> Option<&str> {
    let mut data_slice = None;
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix('}') {
            return if after.trim().is_empty() {
                data_slice
            } else {
                None
            };
        }
        rest = rest.strip_prefix(',')?.trim_start();
        let (key, after_key) = parse_unescaped_json_str(rest)?;
        rest = after_key.trim_start().strip_prefix(':')?.trim_start();
        match key {
            "sessionId" => {
                let (_, after_sid) = parse_unescaped_json_str(rest)?;
                rest = after_sid;
            }
            "result" => {
                let inner = rest.strip_prefix('{')?.trim_start();
                let (inner_key, after_inner_key) = parse_unescaped_json_str(inner)?;
                if inner_key != "data" {
                    return None;
                }
                let after_colon = after_inner_key.trim_start().strip_prefix(':')?.trim_start();
                let (b64, after_val) = parse_unescaped_json_str(after_colon)?;
                rest = after_val.trim_start().strip_prefix('}')?;
                data_slice = Some(b64);
            }
            _ => return None,
        }
    }
}

/// One decoded DevTools Protocol frame, deserialized directly without building
/// a generic `serde_json::Map` for the outer envelope on every message.
#[derive(serde::Deserialize)]
struct IncomingFrame {
    id: Option<u64>,
    result: Option<Value>,
    error: Option<Value>,
    method: Option<String>,
    params: Option<Value>,
    #[serde(rename = "sessionId")]
    session_id: Option<String>,
}

/// Parses and routes one JSON text frame from the DevTools WebSocket.
///
/// Deserializing directly into [`IncomingFrame`] avoids allocating an outer
/// `serde_json::Map` and key strings for every command response and event, and
/// skips event allocation entirely when nobody is subscribed.
/// Fast prefix check for unsolicited DevTools event frames (no `"id"` field).
///
/// Chrome serializes command responses starting with `{"id":...}` and events starting with
/// `{"method":...}` or `{"sessionId":"...","method":...}`. When nobody is subscribed to
/// `events`, skipping full `serde_json::Value` parsing avoids allocating trees for dropped events.
fn looks_like_event_without_id(text: &str) -> bool {
    let trimmed = text.trim_start();
    if trimmed.starts_with(r#"{"method":"#) {
        return true;
    }
    if let Some(rest) = trimmed.strip_prefix(r#"{"sessionId":""#)
        && let Some(end) = rest.find('"')
    {
        return rest[end + 1..].starts_with(r#","method":"#);
    }
    false
}

pub(super) fn dispatch_text(text: &str, pending: &Pending, events: &broadcast::Sender<CdpEvent>) {
    if events.receiver_count() == 0 && looks_like_event_without_id(text) {
        return;
    }
    match serde_json::from_str::<IncomingFrame>(text) {
        Ok(frame) => dispatch_frame(frame, pending, events),
        Err(error) => tracing::debug!(%error, "ignoring non-JSON DevTools WebSocket frame"),
    }
}

fn dispatch_frame(frame: IncomingFrame, pending: &Pending, events: &broadcast::Sender<CdpEvent>) {
    if let Some(id) = frame.id {
        let waiter = locked(pending).remove(&id);
        if let Some(tx) = waiter {
            let outcome = match frame.error {
                Some(mut error) => {
                    let message = match error.get_mut("message") {
                        Some(Value::String(text)) => std::mem::take(text),
                        _ => error.to_string(),
                    };
                    Err(message)
                }
                None => Ok(frame.result.unwrap_or(Value::Null)),
            };
            if tx.send(outcome).is_err() {
                tracing::trace!("sync CDP command waiter already dropped");
            }
        }
        return;
    }
    if let Some(method) = frame.method
        && events.receiver_count() > 0
        && events
            .send(CdpEvent {
                method,
                params: frame.params.unwrap_or(Value::Null),
                session_id: frame.session_id,
            })
            .is_err()
    {
        tracing::trace!("no sync CDP event subscribers");
    }
}

/// Routes one decoded message: a response completes its request, anything with
/// a `method` is an event.
pub(super) fn dispatch(mut value: Value, pending: &Pending, events: &broadcast::Sender<CdpEvent>) {
    let Some(fields) = value.as_object_mut() else {
        return;
    };
    let frame = IncomingFrame {
        id: fields.get("id").and_then(Value::as_u64),
        result: fields.remove("result"),
        error: fields.remove("error"),
        method: match fields.remove("method") {
            Some(Value::String(method)) => Some(method),
            _ => None,
        },
        params: fields.remove("params"),
        session_id: match fields.remove("sessionId") {
            Some(Value::String(session)) => Some(session),
            _ => None,
        },
    };
    dispatch_frame(frame, pending, events);
}
