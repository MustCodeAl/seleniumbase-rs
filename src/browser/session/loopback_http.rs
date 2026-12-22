//! Persistent loopback HTTP/1.1 keep-alive transport for local WebDriver endpoints.
//!
//! Avoids per-command URL parsing, header cloning, and `hyper` task/pool overhead
//! when talking to `chromedriver`, `geckodriver`, or local mock servers over
//! plain HTTP on `127.0.0.1`, `localhost`, or `[::1]`, falling back cleanly on
//! closed connections (`Connection: close` or idle socket reset).

use std::io::{self, Write as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use thirtyfour::error::{WebDriverError, WebDriverResult};
use thirtyfour::session::http::Body;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

use crate::common::arena::ScratchArena;

const MAX_IDLE_CONNS: usize = 4;
const MAX_HEADER_BYTES: usize = 64 * 1024;
const RETAINED_READ_CAP: usize = 16 * 1024;
const RETAINED_WRITE_CAP: usize = 4 * 1024;
const LARGE_BODY_THRESHOLD: usize = 64 * 1024;

#[derive(Clone, Debug)]
struct LoopbackTarget {
    host: String,
    port: u16,
    host_header: String,
    direct_addr: Option<SocketAddr>,
}

impl LoopbackTarget {
    fn parse(url: &str) -> Option<Self> {
        let parsed = url::Url::parse(url).ok()?;
        if parsed.scheme() != "http" {
            return None;
        }
        let host = parsed.host_str()?;
        let port = parsed.port_or_known_default().unwrap_or(80);
        let direct_addr = match host {
            "127.0.0.1" => Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)),
            "::1" | "[::1]" => Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port)),
            "localhost" => None,
            _ => return None,
        };
        let host_header = match parsed.port() {
            Some(explicit) => format!("{host}:{explicit}"),
            None => host.to_owned(),
        };
        Some(Self {
            host: host.to_owned(),
            port,
            host_header,
            direct_addr,
        })
    }

    fn matches_uri(&self, uri: &http::Uri) -> bool {
        if let Some(scheme) = uri.scheme_str()
            && !scheme.eq_ignore_ascii_case("http")
        {
            return false;
        }
        let Some(authority) = uri.authority() else {
            return false;
        };
        authority.host().eq_ignore_ascii_case(&self.host)
            && authority.port_u16().unwrap_or(80) == self.port
    }
}

/// Pooled HTTP/1.1 keep-alive client targeting one loopback WebDriver origin.
#[derive(Clone)]
pub(super) struct LoopbackPool {
    target: Arc<LoopbackTarget>,
    resolved_addr: Arc<Mutex<Option<SocketAddr>>>,
    idle: Arc<Mutex<Vec<LoopbackConn>>>,
}

impl LoopbackPool {
    pub(super) fn parse(url: &str) -> Option<Self> {
        let target = LoopbackTarget::parse(url)?;
        let direct = target.direct_addr;
        Some(Self {
            target: Arc::new(target),
            resolved_addr: Arc::new(Mutex::new(direct)),
            idle: Arc::new(Mutex::new(Vec::new())),
        })
    }

    pub(super) fn clone_fresh(&self) -> Self {
        Self {
            target: Arc::clone(&self.target),
            resolved_addr: Arc::new(Mutex::new(self.target.direct_addr)),
            idle: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub(super) fn matches_uri(&self, uri: &http::Uri) -> bool {
        self.target.matches_uri(uri)
    }

    pub(super) async fn send(
        &self,
        method: &http::Method,
        target: &str,
        headers: &http::HeaderMap,
        body: &Body<'_>,
        timeout: Duration,
    ) -> WebDriverResult<http::Response<Bytes>> {
        tokio::time::timeout(timeout, self.send_inner(method, target, headers, body))
            .await
            .map_err(|_| {
                WebDriverError::Timeout(format!(
                    "WebDriver HTTP request timed out after {timeout:?}"
                ))
            })?
    }

    async fn send_inner(
        &self,
        method: &http::Method,
        target: &str,
        headers: &http::HeaderMap,
        body: &Body<'_>,
    ) -> WebDriverResult<http::Response<Bytes>> {
        let (mut conn, was_reused) = match self.pop_idle() {
            Some(conn) => (conn, true),
            None => (LoopbackConn::connect(self).await?, false),
        };
        conn.encode_request(method, target, &self.target.host_header, headers, body)?;

        match conn.exchange(method).await {
            Ok((response, keep_alive)) => {
                if keep_alive {
                    self.push_idle(conn);
                }
                Ok(response)
            }
            Err(ExchangeError::StaleKeepAlive) if was_reused => {
                let write_buf = std::mem::take(&mut conn.write_buf);
                drop(conn);
                let mut fresh = LoopbackConn::connect(self).await?;
                fresh.write_buf = write_buf;
                match fresh.exchange(method).await {
                    Ok((response, keep_alive)) => {
                        if keep_alive {
                            self.push_idle(fresh);
                        }
                        Ok(response)
                    }
                    Err(ExchangeError::StaleKeepAlive) => Err(WebDriverError::RequestFailed(
                        "WebDriver loopback socket closed before response headers".to_owned(),
                    )),
                    Err(ExchangeError::Fatal(err)) => Err(err),
                }
            }
            Err(ExchangeError::StaleKeepAlive) => Err(WebDriverError::RequestFailed(
                "WebDriver loopback socket closed before response headers".to_owned(),
            )),
            Err(ExchangeError::Fatal(err)) => Err(err),
        }
    }

    fn pop_idle(&self) -> Option<LoopbackConn> {
        self.idle.lock().ok().and_then(|mut pool| pool.pop())
    }

    fn push_idle(&self, mut conn: LoopbackConn) {
        conn.shrink_buffers();
        if let Ok(mut pool) = self.idle.lock()
            && pool.len() < MAX_IDLE_CONNS
        {
            pool.push(conn);
        }
    }

    async fn dial(&self) -> WebDriverResult<TcpStream> {
        let cached = self.resolved_addr.lock().ok().and_then(|guard| *guard);
        let stream = if let Some(addr) = cached {
            match TcpStream::connect(addr).await {
                Ok(stream) => stream,
                Err(_) if self.target.direct_addr.is_none() => {
                    TcpStream::connect((self.target.host.as_str(), self.target.port)).await?
                }
                Err(err) => return Err(err.into()),
            }
        } else {
            let stream = TcpStream::connect((self.target.host.as_str(), self.target.port)).await?;
            if let (Ok(peer), Ok(mut guard)) = (stream.peer_addr(), self.resolved_addr.lock()) {
                *guard = Some(peer);
            }
            stream
        };
        let _ = stream.set_nodelay(true);
        Ok(stream)
    }
}

enum ExchangeError {
    StaleKeepAlive,
    Fatal(WebDriverError),
}

struct ResponseHead {
    status: http::StatusCode,
    headers: http::HeaderMap,
    content_length: Option<usize>,
    chunked: bool,
    keep_alive: bool,
}

struct LoopbackConn {
    stream: TcpStream,
    write_buf: Vec<u8>,
    read_buf: Vec<u8>,
}

impl LoopbackConn {
    async fn connect(pool: &LoopbackPool) -> WebDriverResult<Self> {
        let stream = pool.dial().await?;
        Ok(Self {
            stream,
            write_buf: Vec::with_capacity(1024),
            read_buf: Vec::with_capacity(8192),
        })
    }

    fn shrink_buffers(&mut self) {
        self.read_buf.clear();
        if self.read_buf.capacity() > LARGE_BODY_THRESHOLD {
            self.read_buf.shrink_to(RETAINED_READ_CAP);
        }
        self.write_buf.clear();
        if self.write_buf.capacity() > LARGE_BODY_THRESHOLD {
            self.write_buf.shrink_to(RETAINED_WRITE_CAP);
        }
    }

    fn encode_request(
        &mut self,
        method: &http::Method,
        target: &str,
        host_header: &str,
        headers: &http::HeaderMap,
        body: &Body<'_>,
    ) -> WebDriverResult<()> {
        self.write_buf.clear();
        let _ = write!(
            &mut self.write_buf,
            "{method} {target} HTTP/1.1\r\nHost: {host_header}\r\nConnection: keep-alive\r\n"
        );
        for (name, value) in headers {
            if matches!(
                *name,
                http::header::HOST | http::header::CONNECTION | http::header::CONTENT_LENGTH
            ) {
                continue;
            }
            self.write_buf.extend_from_slice(name.as_str().as_bytes());
            self.write_buf.extend_from_slice(b": ");
            self.write_buf.extend_from_slice(value.as_bytes());
            self.write_buf.extend_from_slice(b"\r\n");
        }
        match body {
            Body::Empty => {
                if matches!(
                    *method,
                    http::Method::POST | http::Method::PUT | http::Method::PATCH
                ) {
                    self.write_buf.extend_from_slice(b"Content-Length: 0\r\n");
                }
                self.write_buf.extend_from_slice(b"\r\n");
            }
            Body::Json(json) => {
                let scratch = ScratchArena::<2048>::new();
                let mut json_buf = scratch.vec_with_capacity::<u8>(256);
                serde_json::to_writer(&mut json_buf, json)?;
                if !headers.contains_key(http::header::CONTENT_TYPE) {
                    self.write_buf
                        .extend_from_slice(b"Content-Type: application/json; charset=utf-8\r\n");
                }
                let _ = write!(
                    &mut self.write_buf,
                    "Content-Length: {}\r\n\r\n",
                    json_buf.len()
                );
                self.write_buf.extend_from_slice(&json_buf);
            }
        }
        Ok(())
    }

    async fn exchange(
        &mut self,
        method: &http::Method,
    ) -> Result<(http::Response<Bytes>, bool), ExchangeError> {
        if let Err(err) = self.stream.write_all(&self.write_buf).await {
            return Err(classify_write_error(err));
        }

        let (head, header_end) = self.read_head().await?;
        let mut keep_alive = head.keep_alive;
        let code = head.status.as_u16();

        let body = if *method == http::Method::HEAD || code == 204 || code == 304 {
            if self.read_buf.len() > header_end {
                keep_alive = false;
            }
            Bytes::new()
        } else if head.chunked {
            let (bytes, exact_end) = self.read_chunked_body(header_end).await?;
            if !exact_end {
                keep_alive = false;
            }
            bytes
        } else if let Some(len) = head.content_length {
            let (bytes, exact_end) = self.read_fixed_body(header_end, len).await?;
            if !exact_end {
                keep_alive = false;
            }
            bytes
        } else {
            keep_alive = false;
            self.read_until_eof(header_end).await?
        };

        let mut response = http::Response::new(body);
        *response.status_mut() = head.status;
        *response.headers_mut() = head.headers;
        Ok((response, keep_alive))
    }

    async fn read_head(&mut self) -> Result<(ResponseHead, usize), ExchangeError> {
        self.read_buf.clear();
        let mut scan_from = 0;
        loop {
            if let Some(rel) = find_crlf_crlf(&self.read_buf[scan_from..]) {
                let header_end = scan_from + rel + 4;
                let head = parse_response_head(&self.read_buf[..header_end - 4])
                    .map_err(ExchangeError::Fatal)?;
                if head.status.is_informational()
                    && head.status != http::StatusCode::SWITCHING_PROTOCOLS
                {
                    let leftover = self.read_buf.len() - header_end;
                    self.read_buf.copy_within(header_end.., 0);
                    self.read_buf.truncate(leftover);
                    scan_from = 0;
                    continue;
                }
                return Ok((head, header_end));
            }
            if self.read_buf.len() > MAX_HEADER_BYTES {
                return Err(ExchangeError::Fatal(WebDriverError::RequestFailed(
                    "WebDriver HTTP response headers exceeded 64 KiB".to_owned(),
                )));
            }
            scan_from = self.read_buf.len().saturating_sub(3);
            let was_empty = self.read_buf.is_empty();
            if self.read_buf.capacity() == self.read_buf.len() {
                self.read_buf.reserve(4096);
            }
            match self.stream.read_buf(&mut self.read_buf).await {
                Ok(0) if was_empty => return Err(ExchangeError::StaleKeepAlive),
                Ok(0) => {
                    return Err(ExchangeError::Fatal(WebDriverError::RequestFailed(
                        "unexpected EOF reading WebDriver HTTP response headers".to_owned(),
                    )));
                }
                Ok(_) => {}
                Err(err) if was_empty && is_stale_io_error(err.kind()) => {
                    return Err(ExchangeError::StaleKeepAlive);
                }
                Err(err) => {
                    return Err(ExchangeError::Fatal(WebDriverError::from(err)));
                }
            }
        }
    }

    async fn read_fixed_body(
        &mut self,
        header_end: usize,
        len: usize,
    ) -> Result<(Bytes, bool), ExchangeError> {
        let have = self.read_buf.len() - header_end;
        if have >= len {
            let exact = have == len;
            return Ok((
                Bytes::copy_from_slice(&self.read_buf[header_end..header_end + len]),
                exact,
            ));
        }
        if len <= LARGE_BODY_THRESHOLD {
            self.read_buf.reserve(len - have);
            while self.read_buf.len() < header_end + len {
                match self.stream.read_buf(&mut self.read_buf).await {
                    Ok(0) => {
                        return Err(ExchangeError::Fatal(WebDriverError::RequestFailed(
                            "unexpected EOF reading WebDriver HTTP response body".to_owned(),
                        )));
                    }
                    Ok(_) => {}
                    Err(err) => {
                        return Err(ExchangeError::Fatal(WebDriverError::from(err)));
                    }
                }
            }
            let exact = self.read_buf.len() == header_end + len;
            return Ok((
                Bytes::copy_from_slice(&self.read_buf[header_end..header_end + len]),
                exact,
            ));
        }

        let mut out = Vec::with_capacity(len);
        out.extend_from_slice(&self.read_buf[header_end..]);
        while out.len() < len {
            match self.stream.read_buf(&mut out).await {
                Ok(0) => {
                    return Err(ExchangeError::Fatal(WebDriverError::RequestFailed(
                        "unexpected EOF reading WebDriver HTTP response body".to_owned(),
                    )));
                }
                Ok(_) => {}
                Err(err) => {
                    return Err(ExchangeError::Fatal(WebDriverError::from(err)));
                }
            }
        }
        let exact = out.len() == len;
        if !exact {
            out.truncate(len);
        }
        Ok((Bytes::from(out), exact))
    }

    async fn read_chunked_body(
        &mut self,
        header_end: usize,
    ) -> Result<(Bytes, bool), ExchangeError> {
        let mut pos = header_end;
        let mut out = Vec::new();
        loop {
            let line_end = self.ensure_crlf_line(pos).await?;
            let line = &self.read_buf[pos..line_end];
            let hex = line.split(|&b| b == b';').next().unwrap_or(line);
            let hex_str = std::str::from_utf8(trim_ascii(hex)).map_err(|error| {
                ExchangeError::Fatal(WebDriverError::RequestFailed(format!(
                    "invalid UTF-8 in HTTP chunk size: {error}"
                )))
            })?;
            let chunk_len = usize::from_str_radix(hex_str, 16).map_err(|error| {
                ExchangeError::Fatal(WebDriverError::RequestFailed(format!(
                    "invalid HTTP chunk size: {hex_str} ({error})"
                )))
            })?;
            pos = line_end + 2;
            if chunk_len == 0 {
                loop {
                    let trailer_end = self.ensure_crlf_line(pos).await?;
                    if trailer_end == pos {
                        pos += 2;
                        return Ok((Bytes::from(out), self.read_buf.len() == pos));
                    }
                    pos = trailer_end + 2;
                }
            }
            let needed = pos.saturating_add(chunk_len).saturating_add(2);
            self.fill_until(needed).await?;
            out.extend_from_slice(&self.read_buf[pos..pos + chunk_len]);
            if &self.read_buf[pos + chunk_len..pos + chunk_len + 2] != b"\r\n" {
                return Err(ExchangeError::Fatal(WebDriverError::RequestFailed(
                    "malformed HTTP chunk terminator".to_owned(),
                )));
            }
            pos += chunk_len + 2;
        }
    }

    async fn read_until_eof(&mut self, header_end: usize) -> Result<Bytes, ExchangeError> {
        loop {
            if self.read_buf.capacity() == self.read_buf.len() {
                self.read_buf.reserve(4096);
            }
            match self.stream.read_buf(&mut self.read_buf).await {
                Ok(0) => return Ok(Bytes::copy_from_slice(&self.read_buf[header_end..])),
                Ok(_) => {}
                Err(err) => {
                    return Err(ExchangeError::Fatal(WebDriverError::from(err)));
                }
            }
        }
    }

    async fn ensure_crlf_line(&mut self, start: usize) -> Result<usize, ExchangeError> {
        let mut scan_from = start;
        loop {
            if let Some(rel) = find_crlf(&self.read_buf[scan_from..]) {
                return Ok(scan_from + rel);
            }
            scan_from = self.read_buf.len().saturating_sub(1).max(start);
            if self.read_buf.capacity() == self.read_buf.len() {
                self.read_buf.reserve(4096);
            }
            match self.stream.read_buf(&mut self.read_buf).await {
                Ok(0) => {
                    return Err(ExchangeError::Fatal(WebDriverError::RequestFailed(
                        "unexpected EOF in chunked WebDriver response".to_owned(),
                    )));
                }
                Ok(_) => {}
                Err(err) => {
                    return Err(ExchangeError::Fatal(WebDriverError::from(err)));
                }
            }
        }
    }

    async fn fill_until(&mut self, target_len: usize) -> Result<(), ExchangeError> {
        if self.read_buf.len() < target_len {
            self.read_buf.reserve(target_len - self.read_buf.len());
        }
        while self.read_buf.len() < target_len {
            match self.stream.read_buf(&mut self.read_buf).await {
                Ok(0) => {
                    return Err(ExchangeError::Fatal(WebDriverError::RequestFailed(
                        "unexpected EOF reading chunked WebDriver payload".to_owned(),
                    )));
                }
                Ok(_) => {}
                Err(err) => {
                    return Err(ExchangeError::Fatal(WebDriverError::from(err)));
                }
            }
        }
        Ok(())
    }
}

fn classify_write_error(err: io::Error) -> ExchangeError {
    if is_stale_io_error(err.kind()) {
        ExchangeError::StaleKeepAlive
    } else {
        ExchangeError::Fatal(WebDriverError::from(err))
    }
}

fn is_stale_io_error(kind: io::ErrorKind) -> bool {
    matches!(
        kind,
        io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::UnexpectedEof
    )
}

fn find_crlf(haystack: &[u8]) -> Option<usize> {
    haystack.windows(2).position(|pair| pair == b"\r\n")
}

fn find_crlf_crlf(haystack: &[u8]) -> Option<usize> {
    haystack.windows(4).position(|quad| quad == b"\r\n\r\n")
}

fn trim_ascii(mut bytes: &[u8]) -> &[u8] {
    while let Some((first, rest)) = bytes.split_first() {
        if first.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    while let Some((last, rest)) = bytes.split_last() {
        if last.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    bytes
}

fn contains_ascii_token(value: &[u8], needle: &[u8]) -> bool {
    value
        .split(|&b| b == b',')
        .any(|part| trim_ascii(part).eq_ignore_ascii_case(needle))
}

fn parse_response_head(raw: &[u8]) -> WebDriverResult<ResponseHead> {
    let first_crlf = find_crlf(raw).unwrap_or(raw.len());
    let status_line = &raw[..first_crlf];
    if !(status_line.starts_with(b"HTTP/1.1 ") || status_line.starts_with(b"HTTP/1.0 "))
        || status_line.len() < 12
    {
        return Err(WebDriverError::RequestFailed(format!(
            "invalid WebDriver HTTP status line: {}",
            String::from_utf8_lossy(status_line)
        )));
    }
    let default_keep_alive = status_line[7] == b'1';
    let code_str = std::str::from_utf8(&status_line[9..12]).map_err(|error| {
        WebDriverError::RequestFailed(format!("invalid UTF-8 in HTTP status code: {error}"))
    })?;
    let code: u16 = code_str.parse().map_err(|error| {
        WebDriverError::RequestFailed(format!("invalid HTTP status code: {code_str} ({error})"))
    })?;
    let status = http::StatusCode::from_u16(code).map_err(|error| {
        WebDriverError::RequestFailed(format!("unsupported HTTP status: {code} ({error})"))
    })?;

    let mut headers = http::HeaderMap::new();
    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    let mut connection_close = false;
    let mut connection_keep_alive = false;

    let mut cursor = (first_crlf + 2).min(raw.len());
    while cursor < raw.len() {
        let next = find_crlf(&raw[cursor..]).map_or(raw.len(), |rel| cursor + rel);
        let line = &raw[cursor..next];
        cursor = (next + 2).min(raw.len());
        if line.is_empty() {
            continue;
        }
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            return Err(WebDriverError::RequestFailed(
                "malformed HTTP response header line".to_owned(),
            ));
        };
        let Ok(name) = http::header::HeaderName::from_bytes(trim_ascii(&line[..colon])) else {
            return Err(WebDriverError::ParseError(format!(
                "invalid HTTP response header name: {}",
                String::from_utf8_lossy(trim_ascii(&line[..colon]))
            )));
        };
        let val_bytes = trim_ascii(&line[colon + 1..]);
        let Ok(value) = http::header::HeaderValue::from_bytes(val_bytes) else {
            return Err(WebDriverError::ParseError(format!(
                "invalid HTTP response header value for {name}"
            )));
        };

        if name == http::header::CONTENT_LENGTH {
            let len_str = std::str::from_utf8(val_bytes).map_err(|error| {
                WebDriverError::RequestFailed(format!("invalid UTF-8 Content-Length: {error}"))
            })?;
            let len: usize = len_str.parse().map_err(|error| {
                WebDriverError::RequestFailed(format!(
                    "invalid Content-Length: {len_str} ({error})"
                ))
            })?;
            if let Some(prev) = content_length
                && prev != len
            {
                return Err(WebDriverError::RequestFailed(
                    "conflicting Content-Length headers".to_owned(),
                ));
            }
            content_length = Some(len);
        } else if name == http::header::TRANSFER_ENCODING
            && contains_ascii_token(val_bytes, b"chunked")
        {
            chunked = true;
        } else if name == http::header::CONNECTION {
            if contains_ascii_token(val_bytes, b"close") {
                connection_close = true;
            }
            if contains_ascii_token(val_bytes, b"keep-alive") {
                connection_keep_alive = true;
            }
        }
        headers.append(name, value);
    }

    if chunked {
        content_length = None;
    }

    Ok(ResponseHead {
        status,
        headers,
        content_length,
        chunked,
        keep_alive: !connection_close && (default_keep_alive || connection_keep_alive),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde_json::json;
    use tokio::net::TcpListener;

    use super::*;

    async fn read_one_http_request(stream: &mut tokio::net::TcpStream) -> Option<String> {
        let mut buf = Vec::new();
        let mut chunk = [0_u8; 2048];
        let header_end = loop {
            if let Some(pos) = find_crlf_crlf(&buf) {
                break pos + 4;
            }
            let n = stream.read(&mut chunk).await.ok()?;
            if n == 0 {
                return None;
            }
            buf.extend_from_slice(&chunk[..n]);
        };
        let head = String::from_utf8_lossy(&buf[..header_end]);
        let content_len = head
            .lines()
            .find_map(|line| {
                let (name, val) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| val.trim().parse::<usize>().ok())
                    .flatten()
            })
            .unwrap_or(0);
        while buf.len() < header_end + content_len {
            let n = stream.read(&mut chunk).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        Some(String::from_utf8_lossy(&buf[..header_end + content_len]).into_owned())
    }

    #[tokio::test]
    async fn reuses_keep_alive_connection_and_recovers_from_idle_close() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let accepts = Arc::new(AtomicUsize::new(0));
        let accepts_srv = Arc::clone(&accepts);

        let srv = tokio::spawn(async move {
            // First connection handles two keep-alive requests, then closes unexpectedly.
            let (mut s1, _) = listener.accept().await.expect("accept 1");
            accepts_srv.fetch_add(1, Ordering::SeqCst);
            for i in 0..2 {
                let req = read_one_http_request(&mut s1).await.expect("req");
                assert!(req.contains("\"ok\""), "{req}");
                let body = format!(r#"{{"value":{{"n":{i}}}}}"#);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{body}",
                    body.len()
                );
                s1.write_all(resp.as_bytes()).await.expect("write resp");
            }
            drop(s1);

            // Second connection handles a chunked 404 and Connection: close.
            let (mut s2, _) = listener.accept().await.expect("accept 2");
            accepts_srv.fetch_add(1, Ordering::SeqCst);
            let req3 = read_one_http_request(&mut s2).await.expect("req 3");
            assert!(req3.contains("POST /session/1/element"), "{req3}");
            let chunk_body = r#"{"value":{"error":"no such element"}}"#;
            let resp = format!(
                "HTTP/1.1 404 Not Found\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{chunk_body}\r\n0\r\n\r\n",
                chunk_body.len()
            );
            s2.write_all(resp.as_bytes()).await.expect("write chunked");
            drop(s2);
        });

        let pool = LoopbackPool::parse(&format!("http://{addr}")).expect("loopback target");
        let payload = json!({ "ok": true });
        let headers = http::HeaderMap::new();

        for expected in [0, 1] {
            let resp = pool
                .send(
                    &http::Method::POST,
                    "/session/1/execute/sync",
                    &headers,
                    &Body::Json(&payload),
                    Duration::from_secs(5),
                )
                .await
                .expect("keep-alive request");
            assert_eq!(resp.status(), http::StatusCode::OK);
            let v: serde_json::Value = serde_json::from_slice(resp.body()).expect("json");
            assert_eq!(v["value"]["n"], expected);
        }
        assert_eq!(accepts.load(Ordering::SeqCst), 1);

        let resp3 = pool
            .send(
                &http::Method::POST,
                "/session/1/element",
                &headers,
                &Body::Json(&payload),
                Duration::from_secs(5),
            )
            .await
            .expect("stale keep-alive reconnects cleanly");
        assert_eq!(resp3.status(), http::StatusCode::NOT_FOUND);
        let v3: serde_json::Value = serde_json::from_slice(resp3.body()).expect("json3");
        assert_eq!(v3["value"]["error"], "no such element");
        assert_eq!(accepts.load(Ordering::SeqCst), 2);
        assert_eq!(pool.idle.lock().expect("idle lock").len(), 0);

        srv.await.expect("server task");
    }
}
