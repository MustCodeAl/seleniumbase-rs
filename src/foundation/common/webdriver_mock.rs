//! Minimal loopback W3C WebDriver mock server shared across test suites.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

/// The key W3C WebDriver gives an element reference.
const ELEMENT_KEY: &str = "element-6066-11e4-a52e-4f735466cecf";

/// An element reference for the element with `id`.
pub fn element(id: &str) -> Value {
    json!({ ELEMENT_KEY: id })
}

/// What the server answers a command with.
pub enum Reply {
    /// The command succeeded and returned this `value`.
    Value(Value),
    /// The command failed: the HTTP status and the W3C error code.
    Error(u16, &'static str),
}

/// A request the server received.
#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    /// Relative to the session: `/title`, not `/session/mock/title`.
    pub path: String,
    pub body: Value,
}

/// The running mock W3C WebDriver server.
pub struct MockWebDriver {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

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
    let reply = match (request.method.as_str(), request.path.as_str()) {
        ("POST", "/session") => {
            Reply::Value(json!({ "sessionId": "mock", "capabilities": capabilities }))
        }
        ("POST", "/timeouts") | ("DELETE", "") => Reply::Value(Value::Null),
        _ => respond(&request),
    };
    seen.lock().expect("request log").push(request);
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
