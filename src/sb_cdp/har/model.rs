use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

use super::super::core::TabCore;
use crate::error::{ErrorKind, SeleniumBaseError};

/// The most requests one recording keeps.
pub(super) const MAX_ENTRIES: usize = 50_000;

/// The body size [`HarOptions::content`] keeps unless
/// [`HarOptions::max_content_bytes`] says otherwise: 1 MiB.
pub const DEFAULT_MAX_CONTENT_BYTES: usize = 1024 * 1024;

/// The highest limit [`HarOptions::max_content_bytes`] takes: 64 MiB.
///
/// A body is fetched whole in one DevTools message, base64 when it is binary
/// and escaped as JSON, which the connection takes up to 256 MiB; a larger
/// one would close it.
pub const MAX_CONTENT_BYTES: usize = 64 << 20;

/// What a [`HarRecorder`](crate::sb_cdp::HarRecorder) records besides the requests and responses.
///
/// The default records no bodies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HarOptions {
    pub(super) content: bool,
    pub(super) max_content_bytes: usize,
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

/// a target's cross-site iframes, each in a flat session of its own. A new
/// Whether `Target.setAutoAttach` attaches to iframe targets or detaches from them.
#[derive(Clone, Copy)]
pub(super) enum AutoAttach {
    Enable,
    Disable,
}

/// iframe waits, before its first request, until `Runtime.runIfWaitingForDebugger`
/// is sent to its session, so none of its requests goes unreported.
pub(super) fn attach_iframes(mode: AutoAttach) -> Value {
    json!({
        "autoAttach": matches!(mode, AutoAttach::Enable),
        "waitForDebuggerOnStart": true,
        "flatten": true,
        "filter": [{ "type": "iframe" }],
    })
}

/// Updates iframe target auto-attach on `tab`, logging connection teardown
/// errors at debug level rather than failing caller cleanup paths.
pub(super) async fn set_auto_attach(tab: &TabCore, mode: AutoAttach) {
    if let Err(error) = tab
        .execute("Target.setAutoAttach", attach_iframes(mode))
        .await
    {
        tracing::debug!(%error, "Target.setAutoAttach failed for HAR capture");
    }
}

/// Sends a command to the protocol session `session` of `tab`'s browser: the
/// tab's own, or one of its iframes'.
pub(super) async fn send_to(
    tab: &TabCore,
    session: &str,
    method: &str,
    params: Value,
) -> Result<Value, SeleniumBaseError> {
    tab.send_to(session, method, params).await
}

/// Sends commands in order to the protocol session `session` of `tab`'s browser.
pub(super) async fn send_ordered_to(
    tab: &TabCore,
    session: &str,
    commands: Vec<(&str, Value)>,
) -> Result<Vec<Value>, SeleniumBaseError> {
    tab.data()
        .browser
        .inner()
        .client
        .send_ordered(commands, Some(session))
        .await
}

/// Reports the requests of the iframe attached as `session`, and attaches to
/// the iframes inside it, then lets it run.
pub(super) async fn record_iframe(tab: TabCore, session: String) {
    let commands = vec![
        ("Network.enable", json!({})),
        ("Target.setAutoAttach", attach_iframes(AutoAttach::Enable)),
        ("Runtime.runIfWaitingForDebugger", json!({})),
    ];
    if let Err(error) = send_ordered_to(&tab, &session, commands).await {
        tracing::debug!(%session, %error, "could not enable network recording in iframe session");
    }
}

/// Lets the target attached as `session`, which is not recorded, run.
pub(super) async fn let_run(tab: TabCore, session: String) {
    if let Err(error) = send_to(&tab, &session, "Runtime.runIfWaitingForDebugger", json!({})).await
    {
        tracing::debug!(%session, %error, "could not resume target session");
    }
}

/// Turns attaching to the tab's iframes off and on again after missed events.
pub(super) async fn attach_iframes_again(tab: &TabCore) {
    let commands = vec![
        ("Target.setAutoAttach", attach_iframes(AutoAttach::Disable)),
        ("Target.setAutoAttach", attach_iframes(AutoAttach::Enable)),
    ];
    if let Err(error) = tab.execute_ordered(commands).await {
        tracing::debug!(%error, "could not re-attach to iframes after missed HAR events");
    }
}

/// Cancels an active recorder background task and asks the tab to detach from
/// iframe auto-attach when dropped early.
pub(super) fn abort_and_detach<T: Send + 'static>(task: &mut Option<JoinHandle<T>>, tab: &TabCore) {
    if let Some(task) = task.take() {
        task.abort();
        // Stop attaching to the tab's iframes, as finishing does.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let tab = tab.clone();
            runtime.spawn(async move {
                set_auto_attach(&tab, AutoAttach::Disable).await;
            });
        }
    }
}

/// Converts a browser monotonic `timestamp` into a Unix epoch seconds offset
/// using `clock`, falling back to `SystemTime::now()` before the first event.
pub(super) fn wall_at_clock(clock: Option<(f64, f64)>, timestamp: f64) -> f64 {
    match clock {
        Some((at, wall)) => wall + (timestamp - at),
        None => SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0.0, |since| since.as_secs_f64()),
    }
}

/// What the recording asks for after an event.
#[derive(Debug, PartialEq)]
pub(super) enum Follow {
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
pub(super) struct EntryState {
    pub(super) page: Option<usize>,
    /// Seconds since the Unix epoch.
    pub(super) started_wall: f64,
    /// The browser's monotonic clock, in seconds, as are the other times.
    pub(super) issued: f64,
    pub(super) request: Value,
    pub(super) request_extra: Option<Value>,
    pub(super) resource_type: Option<String>,
    pub(super) response: Option<Value>,
    pub(super) response_extra: Option<Value>,
    /// Whether the browser said wire headers (`responseReceivedExtraInfo`)
    /// come for this response, when it said.
    pub(super) response_has_extra: Option<bool>,
    pub(super) response_at: Option<f64>,
    pub(super) finished_at: Option<f64>,
    pub(super) encoded_length: Option<f64>,
    pub(super) data_length: u64,
    pub(super) error: Option<String>,
    pub(super) content: ContentState,
}

#[derive(Debug, Default)]
pub(super) struct ContentState {
    pub(super) text: Option<String>,
    pub(super) encoding: Option<String>,
    pub(super) size: Option<u64>,
    pub(super) comment: Option<String>,
}

#[derive(Debug)]
pub(super) struct PageState {
    pub(super) url: String,
    pub(super) started_wall: f64,
    pub(super) started: f64,
    pub(super) content_loaded: Option<f64>,
    pub(super) loaded: Option<f64>,
}

// Everything recorded so far.

/// Whether `entry` can take `extra`, the wire headers of one response: it has
/// none yet, the browser did not say none come, and the status fits.
pub(super) fn awaits_extra(entry: &EntryState, extra: &Value) -> bool {
    entry.response_extra.is_none() && entry.response_has_extra != Some(false) && fits(entry, extra)
}

/// Whether `extra` can be the extra information of `entry`'s response: its
/// status matches, or the response has not arrived to tell.
pub(super) fn fits(entry: &EntryState, extra: &Value) -> bool {
    let status = entry.response.as_ref().and_then(|r| r["status"].as_u64());
    match (status, extra["statusCode"].as_u64()) {
        (Some(status), Some(code)) => status == code,
        _ => true,
    }
}

pub(super) fn too_large(size: u64, limit: usize) -> String {
    format!("content not recorded: {size} bytes is over the {limit}-byte limit")
}

/// The decoded size of base64 `text`.
pub(super) fn decoded_len(text: &str) -> usize {
    let padding = text.bytes().rev().take_while(|b| *b == b'=').count();
    (text.len() / 4 * 3).saturating_sub(padding)
}

pub(super) fn page_id(index: usize) -> String {
    format!("page_{}", index + 1)
}

pub(super) fn browser_creator(version: &Value) -> Option<HarCreator> {
    let product = version["product"].as_str()?;
    let (name, version) = product.split_once('/').unwrap_or((product, ""));
    Some(HarCreator {
        name: name.to_owned(),
        version: version.to_owned(),
        comment: None,
    })
}

/// Seconds as milliseconds, to a thousandth.
pub(super) fn millis(seconds: f64) -> f64 {
    round3(seconds * 1000.0)
}

pub(super) fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a saturating conversion of a byte count or a time is what is wanted"
)]
pub(super) fn whole(value: f64) -> i64 {
    value.round() as i64
}

/// Seconds since the Unix epoch as an ISO 8601 time with milliseconds.
pub(super) fn iso_time(wall: f64) -> String {
    jiff::Timestamp::from_millisecond(whole(wall * 1000.0))
        .map_or_default(|time| time.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
}

pub(super) fn har_entry(entry: &EntryState) -> HarEntry {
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

pub(super) fn har_request(entry: &EntryState, protocol: Option<&str>) -> HarRequest {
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
pub(super) struct PostBody {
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
pub(super) fn post_body(request: &Value) -> Option<PostBody> {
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

pub(super) fn har_response(entry: &EntryState, protocol: Option<&str>) -> HarResponse {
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

/// Parses one HTTP `Set-Cookie` header value into a [`HarCookie`] with its attributes.
pub(super) fn set_cookie(line: &str) -> Option<HarCookie> {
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
pub(super) fn name_values(headers: &Value) -> Vec<HarNameValue> {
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
pub(super) fn http_version(protocol: Option<&str>) -> String {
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
pub(super) fn timings(entry: &EntryState) -> HarTimings {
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
    /// Parses a HAR 1.2 archive from a JSON string.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Json`](crate::ErrorKind::Json) if `json` is not a valid HAR archive.
    pub fn from_json(json: &str) -> Result<Self, SeleniumBaseError> {
        Ok(serde_json::from_str(json)?)
    }

    /// Reads and parses a HAR 1.2 archive from `path`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if the file cannot be read, or
    /// [`ErrorKind::Json`](crate::ErrorKind::Json) if it is not valid HAR JSON.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, SeleniumBaseError> {
        let path = path.as_ref();
        let raw = std::fs::read_to_string(path).map_err(|error| {
            SeleniumBaseError::new(
                ErrorKind::Io(std::io::Error::new(
                    error.kind(),
                    format!("cannot read the HAR {}: {error:#}", path.display()),
                )),
                error,
            )
        })?;
        Self::from_json(&raw)
    }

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
            SeleniumBaseError::new(
                ErrorKind::Io(std::io::Error::new(
                    error.kind(),
                    format!("cannot write the HAR {}: {error:#}", path.display()),
                )),
                error,
            )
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
    /// Product or library identifier that generated or ran in this archive.
    pub name: String,
    /// Release or build string reported for the creator or browser.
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
    /// Milliseconds until `DOMContentLoaded` fired, or `-1.0` when unavailable.
    #[serde(default = "not_applicable")]
    pub on_content_load: f64,
    /// Milliseconds until the window `load` event fired, or `-1.0` when unavailable.
    #[serde(default = "not_applicable")]
    pub on_load: f64,
    /// A note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

pub(super) fn not_applicable() -> f64 {
    -1.0
}

/// One HTTP exchange captured in a HAR log, pairing timing and response details with its request.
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
    /// Outgoing HTTP request metadata recorded for this entry.
    pub request: HarRequest,
    /// Server response status, headers, and captured body metadata for this entry.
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

/// Outgoing HTTP request recorded inside a [`HarEntry`].
#[derive(Clone, PartialEq, Serialize, Deserialize)]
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

impl std::fmt::Debug for HarRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HarRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("http_version", &self.http_version)
            .field(
                "cookies",
                &format_args!("[{} cookie(s)]", self.cookies.len()),
            )
            .field("headers", &self.headers)
            .field("query_string", &self.query_string)
            .field("post_data", &self.post_data)
            .field("headers_size", &self.headers_size)
            .field("body_size", &self.body_size)
            .field("comment", &self.comment)
            .finish()
    }
}

/// Server HTTP response recorded inside a [`HarEntry`].
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct HarResponse {
    /// The status code, 0 when there was no response.
    pub status: u16,
    /// Reason phrase accompanying the HTTP status code, if provided by the server.
    pub status_text: String,
    /// `HTTP/1.1`, `HTTP/2`, `HTTP/3`, or empty when unknown.
    pub http_version: String,
    /// The cookies of its `Set-Cookie` headers.
    pub cookies: Vec<HarCookie>,
    /// Response header name/value pairs in wire order.
    pub headers: Vec<HarNameValue>,
    /// Captured response payload metadata and optional decoded/encoded body.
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

impl std::fmt::Debug for HarResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HarResponse")
            .field("status", &self.status)
            .field("status_text", &self.status_text)
            .field("http_version", &self.http_version)
            .field(
                "cookies",
                &format_args!("[{} cookie(s)]", self.cookies.len()),
            )
            .field("headers", &self.headers)
            .field("content", &self.content)
            .field("redirect_url", &self.redirect_url)
            .field("headers_size", &self.headers_size)
            .field("body_size", &self.body_size)
            .field("comment", &self.comment)
            .field("transfer_size", &self.transfer_size)
            .field("error", &self.error)
            .finish()
    }
}

/// A header or a query parameter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct HarNameValue {
    /// Header field name or decoded URL query parameter key.
    pub name: String,
    /// Header field value or decoded URL query parameter value.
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
    /// Cookie identifier carried in `Cookie` or `Set-Cookie`.
    pub name: String,
    /// Raw string value associated with the cookie.
    pub value: String,
    /// Optional `Path` attribute scoping which URLs receive the cookie.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Optional `Domain` attribute scoping which hosts receive the cookie.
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
    /// Reported `Content-Type` media type of the response body, if known.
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
