//! Shared lock and DevTools message-routing primitives for Pure CDP connections.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Mutex as StdMutex, MutexGuard};
use std::time::Duration;

use serde_json::Value;
use tokio::sync::{broadcast, oneshot};

use crate::error::SeleniumBaseError;

pub(super) type Pending = Arc<StdMutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;
/// Where one command's response arrives.
pub(super) type Reply = oneshot::Receiver<Result<Value, String>>;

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
pub(super) async fn await_reply(
    pending: &Pending,
    id: u64,
    method: &str,
    rx: Reply,
) -> Result<Value, SeleniumBaseError> {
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

/// Routes one decoded message: a response completes its request, anything with
/// a `method` is an event.
pub(super) fn dispatch(mut value: Value, pending: &Pending, events: &broadcast::Sender<CdpEvent>) {
    let Some(fields) = value.as_object_mut() else {
        return;
    };
    if let Some(id) = fields.get("id").and_then(Value::as_u64) {
        let waiter = locked(pending).remove(&id);
        if let Some(tx) = waiter {
            let outcome = match fields.remove("error") {
                Some(mut error) => {
                    let message = match error.get_mut("message") {
                        Some(Value::String(text)) => std::mem::take(text),
                        _ => error.to_string(),
                    };
                    Err(message)
                }
                None => Ok(fields.remove("result").unwrap_or(Value::Null)),
            };
            let _ = tx.send(outcome);
        }
        return;
    }
    if let Some(Value::String(method)) = fields.remove("method") {
        // Nobody listening is the normal case, not an error.
        let session_id = match fields.remove("sessionId") {
            Some(Value::String(session)) => Some(session),
            _ => None,
        };
        let _ = events.send(CdpEvent {
            method,
            params: fields.remove("params").unwrap_or(Value::Null),
            session_id,
        });
    }
}
