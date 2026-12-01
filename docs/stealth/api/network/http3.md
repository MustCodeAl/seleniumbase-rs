---
title: "network::http3 (Http3Client, Http3Pool, Http3Options, Capture)"
sidebarTitle: "HTTP/3 client & capture"
description: "API reference for seleniumbase_rs_stealth::network::http3: Http3Client, Http3Pool, Http3Options, Http3Request, Http3Response, Http3Error, and QUIC/HTTP/3 wire capture parsers."
---

<Badge color="orange">Experimental</Badge> <Badge color="blue">Layer: network::http3</Badge> <Badge color="blue">Feature: http3 (capture: network)</Badge>

`seleniumbase_rs_stealth::network::http3` (`src/network/http3/` in [seleniumbase-rs-stealth](https://github.com/MustCodeAl/seleniumbase-rs-stealth)) provides two capabilities:

- **`network::http3::capture`** *(available with `features = ["network"]`)*: RFC 9001 Initial packet decryption (`decrypt_initial`, `client_initial_keys`), QUIC CRYPTO stream reassembly (`CryptoStream`), TLS `ClientHello` / transport parameter inspection (`parse_client_hello`, `parse_transport_params`), and HTTP/3 frame / SETTINGS / QPACK decoding (`parse_frames`, `parse_settings`, `decode_field_section`).
- **HTTP/3 client & pool** *(available with `features = ["http3"]`, which enables `network`)*: `Http3Client`, `Http3Pool`, `Http3Options`, `Http3Request`, `Http3RequestKind`, `Http3Response`, and `Http3Error`, speaking one JSON object per line over stdin/stdout to the standalone `sbrs-h3d` helper (`h3d/`).

See [HTTP/3 through a Helper Program](/stealth/advanced/network/http3) for installation of `sbrs-h3d` and `Alt-Svc` integration inside `HttpSession`, and [H3Spec](/stealth/api/network/h3-spec) for HTTP/3 / QUIC wire specifications.

<RequestExample>

```rust Pooled HTTP/3 requests with Chrome profile selection
use std::time::Duration;
use seleniumbase_rs_stealth::identity::{BrowserType, OsType};
use seleniumbase_rs_stealth::network::http3::{
    Http3Error, Http3Options, Http3Request, Http3RequestKind,
};

async fn fetch_h3() -> Result<(), Http3Error> {
    let pool = Http3Options::new()
        .for_browser(BrowserType::Chrome, 157, OsType::Macos)
        .request_kind(Http3RequestKind::Navigation)
        .default_timeout(Duration::from_secs(15))
        .pool(4);

    let reply = pool.send(Http3Request::get("https://example.com/")).await?;
    assert_eq!(reply.protocol(), "h3");
    assert!(reply.is_success());
    println!("{} {} bytes", reply.status(), reply.body().len());
    Ok(())
}
```

</RequestExample>

## Constants and errors

```rust
pub const HELPER_VAR: &str = "SBRS_H3D";

#[non_exhaustive]
pub enum Http3Error {
    HelperMissing { program: PathBuf, source: std::io::Error },
    HelperEnded,
    Io(#[from] std::io::Error),
    Reply(String),
    Failed { kind: String, message: String },
}
```

- `HELPER_VAR`: Environment variable naming the helper executable (`"SBRS_H3D"`). When unset, `Http3Options::new()` invokes `sbrs-h3d` from `PATH`.
- `Http3Error::HelperMissing`: Spawning `sbrs-h3d` (or opening its stdin/stdout) failed.
- `Http3Error::HelperEnded`: The helper process exited or closed its pipe.
- `Http3Error::Failed`: The helper ran but the request itself failed (`kind` is `"request"`, `"send"`, `"timeout"`, or `"body"`).
- `Http3Error::Reply`: Malformed or unexpected helper JSON reply / serialization error / non-base64 payload.

## `Http3Options`

```rust
impl Http3Options {
    pub fn new() -> Self;
    pub fn program(self, program: impl Into<PathBuf>) -> Self;
    pub fn profile(self, name: impl Into<String>) -> Self;
    pub fn for_browser(self, browser: BrowserType, major: u32, os: OsType) -> Self;
    pub fn for_version(self, major: u32, os: OsType) -> Self;
    pub fn for_fingerprint(self, fingerprint: &Fingerprint) -> Self;
    pub fn request_kind(self, kind: Http3RequestKind) -> Self;
    pub fn root_cert_der(self, path: impl Into<PathBuf>) -> Self;
    pub fn resolve(self, host: impl Into<String>, ip: IpAddr) -> Self;
    pub fn proxy(self, proxy: impl Into<String>) -> Self;
    pub fn socks5(self, proxy: impl Into<String>) -> Self;
    pub fn connect_udp(self, template: impl Into<String>) -> Self;
    pub fn default_header(self, name: impl Into<String>, value: impl Into<String>) -> Self;
    pub fn default_headers<I, K, V>(self, headers: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>;
    pub fn user_agent(self, ua: impl Into<String>) -> Self;
    pub fn default_timeout(self, timeout: Duration) -> Self;
    pub fn pool(self, max_idle: usize) -> Http3Pool;
}
```

- `for_browser` / `for_version` / `for_fingerprint`: Select a `phantom-profile` slug (`{family}-{major}-{os_slug}`, detecting `Edg/` and `OPR/` tokens in `for_fingerprint`).
- `socks5` / `connect_udp` / `proxy`: Configure UDP-capable egress (`socks5://`, `socks5h://` default for bare `host:port`, or RFC 9298 `connect-udp://` / MASQUE templates).
- `root_cert_der` / `resolve`: Trust an additional DER root certificate and pin DNS resolution for local test servers.

## `Http3Client` and `Http3Pool`

```rust
impl Http3Client {
    pub fn start(options: &Http3Options) -> Result<Self, Http3Error>;
    pub async fn get(&mut self, url: impl Into<String>) -> Result<Http3Response, Http3Error>;
    pub async fn post_json<T: serde::Serialize>(
        &mut self,
        url: impl Into<String>,
        payload: &T,
    ) -> Result<Http3Response, Http3Error>;
    pub fn is_alive(&mut self) -> bool;
    pub async fn send(&mut self, request: Http3Request) -> Result<Http3Response, Http3Error>;
}

impl Http3Pool {
    pub fn new(options: Http3Options) -> Self;
    pub fn with_max_idle(options: Http3Options, max_idle: usize) -> Self;
    pub fn options(&self) -> &Http3Options;
    pub fn max_idle(&self) -> usize;
    pub async fn acquire(&self) -> Result<Http3Client, Http3Error>;
    pub async fn release(&self, client: Http3Client);
    pub async fn send(&self, request: Http3Request) -> Result<Http3Response, Http3Error>;
    pub async fn get(&self, url: impl Into<String>) -> Result<Http3Response, Http3Error>;
    pub async fn post_json<T: serde::Serialize>(
        &self,
        url: impl Into<String>,
        payload: &T,
    ) -> Result<Http3Response, Http3Error>;
}
```

- `Http3Pool::new(options)` keeps up to `4` idle `Http3Client` processes. `acquire` drops any exited helper before returning one or starting a fresh process; `send` returns healthy helpers to the pool and drops helpers whose request failed.

## `Http3Request`, `Http3RequestKind`, and `Http3Response`

```rust
#[non_exhaustive]
pub enum Http3RequestKind {
    Navigation,
    Subresource,
}

impl Http3RequestKind {
    pub const fn as_str(self) -> &'static str;
}

impl Http3Request {
    pub fn new(method: impl Into<String>, url: impl Into<String>) -> Self;
    pub fn get(url: impl Into<String>) -> Self;
    pub fn post(url: impl Into<String>) -> Self;
    pub fn put(url: impl Into<String>) -> Self;
    pub fn delete(url: impl Into<String>) -> Self;
    pub fn patch(url: impl Into<String>) -> Self;
    pub fn head(url: impl Into<String>) -> Self;
    pub fn header(self, name: impl Into<String>, value: impl Into<String>) -> Self;
    pub fn headers<I, K, V>(self, headers: I) -> Self;
    pub fn bearer_auth(self, token: impl AsRef<str>) -> Self;
    pub fn basic_auth(self, username: impl AsRef<str>, password: impl AsRef<str>) -> Self;
    pub fn referer(self, referer: impl Into<String>) -> Self;
    pub fn origin(self, origin: impl Into<String>) -> Self;
    pub fn accept_language(self, value: impl Into<String>) -> Self;
    pub fn cookie(self, cookie: impl Into<String>) -> Self;
    pub fn text_body(self, text: impl Into<String>) -> Self;
    pub fn query<I, K, V>(self, params: I) -> Self;
    pub fn form<I, K, V>(self, params: I) -> Self;
    pub fn body(self, body: impl Into<Vec<u8>>) -> Self;
    pub fn json<T: serde::Serialize>(self, value: &T) -> Result<Self, serde_json::Error>;
    pub fn timeout(self, timeout: Duration) -> Self;
    pub fn proxy(self, proxy: impl Into<String>) -> Self;
}

impl Http3Response {
    pub fn status(&self) -> u16;
    pub fn protocol(&self) -> &str;
    pub fn headers(&self) -> &[(String, String)];
    pub fn header(&self, name: &str) -> Option<&str>;
    pub fn headers_all(&self, name: &str) -> Vec<&str>;
    pub fn cookies(&self) -> Vec<&str>;
    pub fn content_type(&self) -> Option<&str>;
    pub fn is_success(&self) -> bool;
    pub fn is_redirect(&self) -> bool;
    pub fn is_client_error(&self) -> bool;
    pub fn is_server_error(&self) -> bool;
    pub fn body(&self) -> &[u8];
    pub fn text(&self) -> Result<String, std::string::FromUtf8Error>;
    pub fn text_lossy(&self) -> std::borrow::Cow<'_, str>;
    pub fn json<T: serde::de::DeserializeOwned>(&self) -> Result<T, serde_json::Error>;
}
```

## Capture & wire inspection (`network::http3::capture`)

Available whenever `features = ["network"]` is enabled, with `initial` and `h3wire` submodules and key re-exports at `network::http3::capture`:

| Submodule / item | Purpose |
|---|---|
| `capture::initial` (`InitialKeys`, `LongHeader`, `Initial`, `CryptoFrame`, `CryptoStream`, `ClientHello`, `HelloState`, `TransportParam`) | QUIC v1 (`VERSION_1 = 1`) and v2 (`VERSION_2 = 0x6b33_43cf`) Initial key derivation (`client_initial_keys`), header parsing (`parse_long_header`), packet decryption (`decrypt_initial`), CRYPTO frame extraction (`read_frames`), TLS `ClientHello` parsing (`parse_client_hello`, `client_hello_json`), and QUIC transport parameters (`parse_transport_params`, `tp_json`, `tp_name`, `extension_name`, `is_tls_grease`, `is_tp_grease`, `describe_extension`, `unhex`). |
| `capture::h3wire` (`Frame`, `Field`, `FieldSection`) | QUIC variable-length integers (`read_varint`, `write_varint`), HTTP/3 frame encoding/decoding (`parse_frames`, `write_frame`, `parse_settings`, `is_h3_grease`, `frame_name`, `setting_name`, `stream_type_name`), QPACK Huffman & field-section decoding (`huffman_decode`, `static_table`, `decode_field_section`, `encode_response_headers`, `write_prefixed`, `hex`). |
