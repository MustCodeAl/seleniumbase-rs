//! Minimal loopback W3C WebDriver mock server shared across test suites.

#[cfg(test)]
use std::io::{Read, Write};
#[cfg(test)]
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

/// The key W3C WebDriver gives an element reference.
#[cfg(test)]
const ELEMENT_KEY: &str = "element-6066-11e4-a52e-4f735466cecf";

/// An element reference for the element with `id`.
#[cfg(test)]
pub fn element(id: &str) -> Value {
    json!({ ELEMENT_KEY: id })
}

/// What the server answers a command with.
#[cfg(test)]
#[derive(Debug)]
pub enum Reply {
    /// The command succeeded and returned this `value`.
    Value(Value),
    /// The command failed: the HTTP status and the W3C error code.
    Error(u16, &'static str),
}

/// A request the server received.
#[cfg(test)]
#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    /// Relative to the session: `/title`, not `/session/mock/title`.
    pub path: String,
    pub body: Value,
}

/// The running mock W3C WebDriver server.
#[cfg(test)]
#[derive(Debug)]
pub struct MockWebDriver {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

#[cfg(test)]
impl MockWebDriver {
    /// Starts the server. `capabilities` is what a new session reports.
    pub fn start(
        capabilities: Value,
        respond: impl Fn(&Seen) -> Reply + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
        let address = listener.local_addr().expect("bound address");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let respond: Arc<dyn Fn(&Seen) -> Reply + Send + Sync> = Arc::new(respond);
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let (log, respond, capabilities) =
                    (Arc::clone(&log), Arc::clone(&respond), capabilities.clone());
                std::thread::spawn(move || answer(stream, &log, &*respond, &capabilities));
            }
        });
        Self {
            url: format!("http://{address}"),
            seen,
        }
    }

    /// The address of the server.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The requests received for `path` so far, oldest first.
    pub fn requests(&self, path: &str) -> Vec<Seen> {
        self.seen
            .lock()
            .expect("request log")
            .iter()
            .filter(|request| request.path == path)
            .cloned()
            .collect()
    }

    /// Every request received so far, oldest first, so a test can check
    /// the order in which commands were sent.
    pub fn all_requests(&self) -> Vec<Seen> {
        self.seen.lock().expect("request log").clone()
    }
}

/// Starts a [`MockWebDriver`] backed by shared `state` answered by `answer`.
#[cfg(test)]
pub fn start_with<F: Send + 'static>(
    state: F,
    answer: fn(&mut F, &Seen) -> Reply,
) -> (MockWebDriver, Arc<Mutex<F>>) {
    let fake = Arc::new(Mutex::new(state));
    let shared = Arc::clone(&fake);
    let driver = MockWebDriver::start(json!({}), move |request| {
        answer(&mut shared.lock().expect("the fake browser"), request)
    });
    (driver, fake)
}

/// Reads one request, answers it, and closes the connection.
#[cfg(test)]
fn answer(
    mut stream: TcpStream,
    seen: &Mutex<Vec<Seen>>,
    respond: &(dyn Fn(&Seen) -> Reply + Send + Sync),
    capabilities: &Value,
) {
    let Some((method, target, body)) = read_request(&mut stream) else {
        return;
    };
    let path = target
        .strip_prefix("/session/mock")
        .unwrap_or(&target)
        .to_owned();
    let request = Seen { method, path, body };
    seen.lock().expect("request log").push(request.clone());
    let reply = match (request.method.as_str(), request.path.as_str()) {
        ("POST", "/session") => {
            Reply::Value(json!({ "sessionId": "mock", "capabilities": capabilities }))
        }
        ("POST", "/timeouts") => Reply::Value(Value::Null),
        ("DELETE", "") => {
            let _ = respond(&request);
            Reply::Value(Value::Null)
        }
        _ => respond(&request),
    };
    let (status, value) = match reply {
        Reply::Value(value) => (200, value),
        Reply::Error(status, code) => (
            status,
            json!({ "error": code, "message": code, "stacktrace": "" }),
        ),
    };
    let body = json!({ "value": value }).to_string();
    let response = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    if let Err(error) = stream.write_all(response.as_bytes()) {
        tracing::debug!(%error, "mock WebDriver response write failed");
    }
}

/// The method, target and JSON body of the request on `stream`.
#[cfg(test)]
fn read_request(stream: &mut TcpStream) -> Option<(String, String, Value)> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 4096];
    let header_end = loop {
        if let Some(at) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break at + 4;
        }
        let read = stream.read(&mut chunk).ok().filter(|read| *read > 0)?;
        buffer.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let mut request_line = head.lines().next()?.split(' ');
    let method = request_line.next()?.to_owned();
    let target = request_line.next()?.to_owned();
    let length = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0);
    while buffer.len() < header_end + length {
        let read = stream.read(&mut chunk).ok().filter(|read| *read > 0)?;
        buffer.extend_from_slice(&chunk[..read]);
    }
    let body =
        serde_json::from_slice(&buffer[header_end..header_end + length]).unwrap_or(Value::Null);
    Some((method, target, body))
}

#[cfg(any(test, feature = "test-util", feature = "webdriver"))]
type BidiResponder =
    Arc<dyn Fn(&SeenBidiCommand) -> Result<Value, (&'static str, &'static str)> + Send + Sync>;

/// Recorded WebDriver BiDi JSON-RPC command frame received by [`MockBidiServer`].
#[cfg(any(test, feature = "test-util", feature = "webdriver"))]
#[derive(Clone, Debug)]
pub struct SeenBidiCommand {
    /// JSON-RPC command identifier.
    pub id: u64,
    /// BiDi method name.
    pub method: String,
    /// BiDi command parameters.
    pub params: Value,
}

/// Minimal loopback WebDriver BiDi WebSocket server for offline tests.
#[cfg(any(test, feature = "test-util", feature = "webdriver"))]
pub struct MockBidiServer {
    url: String,
    seen: Arc<Mutex<Vec<SeenBidiCommand>>>,
    events: tokio::sync::broadcast::Sender<Value>,
    task: tokio::task::JoinHandle<()>,
    connections: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
}

#[cfg(any(test, feature = "test-util", feature = "webdriver"))]
impl MockBidiServer {
    /// Starts a loopback WebSocket server accepting BiDi commands and passing each
    /// [`SeenBidiCommand`] to `respond`, which returns `Ok(result)` or `Err((error_code, message))`.
    #[expect(clippy::expect_used, reason = "loopback test BiDi server")]
    pub async fn start(
        respond: impl Fn(&SeenBidiCommand) -> Result<Value, (&'static str, &'static str)>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback BiDi port");
        let address = listener.local_addr().expect("bound BiDi address");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_clone = Arc::clone(&seen);
        let connections = Arc::new(Mutex::new(Vec::new()));
        let connections_clone = Arc::clone(&connections);
        let (events, _) = tokio::sync::broadcast::channel::<Value>(64);
        let events_clone = events.clone();
        let respond: BidiResponder = Arc::new(respond);

        let task = tokio::spawn(async move {
            while let Ok((stream, _peer)) = listener.accept().await {
                let seen = Arc::clone(&seen_clone);
                let respond = Arc::clone(&respond);
                let mut event_rx = events_clone.subscribe();
                let conn_task = tokio::spawn(async move {
                    let ws_stream = match tokio_tungstenite::accept_async(stream).await {
                        Ok(ws_stream) => ws_stream,
                        Err(error) => {
                            tracing::debug!(%error, "mock BiDi WebSocket handshake failed");
                            return;
                        }
                    };
                    let (mut sink, mut stream) = ws_stream.split();
                    loop {
                        let next_message = tokio::select! {
                            msg = stream.next() => match msg {
                                Some(msg) => msg,
                                None => break,
                            },
                            event = event_rx.recv() => {
                                if let Ok(payload) = event
                                    && sink
                                        .send(Message::Text(payload.to_string().into()))
                                        .await
                                        .is_err()
                                {
                                    break;
                                }
                                continue;
                            }
                        };
                        let message = match next_message {
                            Ok(message) => message,
                            Err(error) => {
                                tracing::debug!(%error, "mock BiDi WebSocket read failed");
                                break;
                            }
                        };
                        let text = match message {
                            Message::Text(text) => text.to_string(),
                            Message::Close(_) => break,
                            _ => continue,
                        };
                        let frame = match serde_json::from_str::<Value>(&text) {
                            Ok(frame) => frame,
                            Err(error) => {
                                tracing::debug!(%error, "mock BiDi received invalid JSON");
                                continue;
                            }
                        };
                        let Some(command_id) = frame.get("id").and_then(Value::as_u64) else {
                            continue;
                        };
                        let method = frame
                            .get("method")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        let params = frame.get("params").cloned().unwrap_or(Value::Null);
                        let command = SeenBidiCommand {
                            id: command_id,
                            method,
                            params,
                        };
                        let reply = respond(&command);
                        let reply_id = command.id;
                        crate::common::poison::locked(&seen).push(command);
                        let payload = match reply {
                            Ok(result) => json!({
                                "type": "success",
                                "id": reply_id,
                                "result": result,
                            }),
                            Err((error_code, error_message)) => json!({
                                "type": "error",
                                "id": reply_id,
                                "error": error_code,
                                "message": error_message,
                            }),
                        };
                        if sink
                            .send(Message::Text(payload.to_string().into()))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                });
                crate::common::poison::locked(&connections_clone).push(conn_task);
            }
        });

        Self {
            url: format!("ws://{address}"),
            seen,
            events,
            task,
            connections,
        }
    }

    /// Broadcasts a BiDi wire event frame to all connected clients.
    pub fn send_event(&self, method: &str, params: Value) {
        let _ = self.events.send(json!({
            "type": "event",
            "method": method,
            "params": params,
        }));
    }

    /// WebSocket URL (`ws://127.0.0.1:<port>`) suitable for `webSocketUrl` capabilities.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// All BiDi commands received so far, oldest first.
    #[must_use]
    pub fn commands(&self) -> Vec<SeenBidiCommand> {
        crate::common::poison::locked(&self.seen).clone()
    }
}

#[cfg(any(test, feature = "test-util", feature = "webdriver"))]
impl std::fmt::Debug for MockBidiServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockBidiServer")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

#[cfg(any(test, feature = "test-util", feature = "webdriver"))]
impl Drop for MockBidiServer {
    fn drop(&mut self) {
        self.task.abort();
        for handle in crate::common::poison::locked(&self.connections).drain(..) {
            handle.abort();
        }
    }
}
