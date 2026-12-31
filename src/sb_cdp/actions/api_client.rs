//! In-test REST and GraphQL API client using active browser cookies.
//!
//! [`Page::api`](super::page::Page::api) and `BaseCase::api` construct an
//! [`ApiClient`] bound to the active browser session's cookies so tests can
//! verify backend API endpoints or GraphQL mutations with the exact session
//! state established in the browser.

use std::collections::BTreeMap;
use std::time::Duration;

use reqwest::header::{COOKIE, HeaderMap, HeaderName, HeaderValue};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use url::Url;

use super::page::Page;
use super::state::Cookies;
use crate::cookie::Cookie;
use crate::error::SeleniumBaseError;

const DEFAULT_API_TIMEOUT: Duration = Duration::from_secs(30);

/// Source of cookies attached to outgoing API requests.
#[derive(Debug, Clone)]
enum CookieSource {
    None,
    Static(Vec<Cookie>),
    Cdp(Cookies),
}

impl CookieSource {
    async fn load(&self) -> Result<Vec<Cookie>, SeleniumBaseError> {
        match self {
            Self::None => Ok(Vec::new()),
            Self::Static(cookies) => Ok(cookies.clone()),
            Self::Cdp(jar) => jar.all().await,
        }
    }
}

/// An HTTP client for in-test REST and GraphQL checks that automatically
/// forwards cookies from the active browser session.
#[derive(Clone)]
pub struct ApiClient {
    cookies: CookieSource,
    base_url: Option<String>,
    default_headers: Vec<(String, String)>,
    timeout: Duration,
}

impl std::fmt::Debug for ApiClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiClient")
            .field("base_url", &self.base_url)
            .field("default_headers_count", &self.default_headers.len())
            .field("timeout", &self.timeout)
            .field("cookies", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl Default for ApiClient {
    fn default() -> Self {
        Self::new()
    }
}

impl ApiClient {
    /// Creates an API client with no browser cookies attached.
    #[must_use]
    pub fn new() -> Self {
        Self::with_source(CookieSource::None)
    }

    /// Creates an API client pre-populated with `cookies`.
    #[must_use]
    pub fn from_cookies(cookies: impl IntoIterator<Item = Cookie>) -> Self {
        Self::with_source(CookieSource::Static(cookies.into_iter().collect()))
    }

    fn shared_client() -> Result<reqwest::Client, SeleniumBaseError> {
        static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
        if let Some(client) = CLIENT.get() {
            return Ok(client.clone());
        }
        crate::common::tls::install_tls_provider();
        let built = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(DEFAULT_API_TIMEOUT)
            .timeout(DEFAULT_API_TIMEOUT)
            .build()
            .or_else(|err| {
                tracing::warn!(
                    %err,
                    "reqwest no_proxy client build failed; falling back to default proxy settings"
                );
                reqwest::Client::builder()
                    .connect_timeout(DEFAULT_API_TIMEOUT)
                    .timeout(DEFAULT_API_TIMEOUT)
                    .build()
            })
            .map_err(|err| {
                SeleniumBaseError::invalid_config("failed to initialize HTTP API client")
                    .with_source(err)
            })?;
        Ok(CLIENT.get_or_init(|| built).clone())
    }

    fn with_source(cookies: CookieSource) -> Self {
        Self {
            cookies,
            base_url: None,
            default_headers: Vec::new(),
            timeout: DEFAULT_API_TIMEOUT,
        }
    }

    /// Sets the base URL used to resolve relative request paths (for example
    /// `"/api/users"`).
    #[must_use]
    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = Some(base_url.into());
        self
    }

    /// Adds a default header sent with every request from this client.
    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.default_headers.push((name.into(), value.into()));
        self
    }

    /// Adds an `Authorization: Bearer <token>` default header.
    #[must_use]
    pub fn bearer_token(self, token: impl Into<String>) -> Self {
        self.header("Authorization", format!("Bearer {}", token.into()))
    }

    /// Overrides the per-request timeout (default: 30 seconds).
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Starts building a request with an arbitrary HTTP `method` and `url`.
    #[must_use]
    pub fn request(&self, method: reqwest::Method, url: &str) -> ApiRequestBuilder<'_> {
        ApiRequestBuilder {
            client: self,
            method,
            url: url.to_owned(),
            headers: Vec::new(),
            query: Vec::new(),
            body: RequestBody::None,
        }
    }

    /// Sends a `GET` request to `url`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reading browser cookies, building the
    /// URL/headers, or executing the HTTP request fails.
    pub async fn get(&self, url: &str) -> Result<ApiResponse, SeleniumBaseError> {
        self.request(reqwest::Method::GET, url).send().await
    }

    /// Sends a `POST` request with a JSON `body` to `url`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reading browser cookies, building the
    /// request, or executing the HTTP call fails.
    pub async fn post(&self, url: &str, body: &Value) -> Result<ApiResponse, SeleniumBaseError> {
        self.request(reqwest::Method::POST, url)
            .json(body)
            .send()
            .await
    }

    /// Sends a `PUT` request with a JSON `body` to `url`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reading browser cookies, building the
    /// request, or executing the HTTP call fails.
    pub async fn put(&self, url: &str, body: &Value) -> Result<ApiResponse, SeleniumBaseError> {
        self.request(reqwest::Method::PUT, url)
            .json(body)
            .send()
            .await
    }

    /// Sends a `PATCH` request with a JSON `body` to `url`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reading browser cookies, building the
    /// request, or executing the HTTP call fails.
    pub async fn patch(&self, url: &str, body: &Value) -> Result<ApiResponse, SeleniumBaseError> {
        self.request(reqwest::Method::PATCH, url)
            .json(body)
            .send()
            .await
    }

    /// Sends a `DELETE` request to `url`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reading browser cookies, building the
    /// request, or executing the HTTP call fails.
    pub async fn delete(&self, url: &str) -> Result<ApiResponse, SeleniumBaseError> {
        self.request(reqwest::Method::DELETE, url).send().await
    }

    /// Sends a GraphQL `POST` request with `query` and optional `variables`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if reading browser cookies, building the
    /// request, or executing the HTTP call fails.
    pub async fn graphql(
        &self,
        url: &str,
        query: &str,
        variables: Option<&Value>,
    ) -> Result<ApiResponse, SeleniumBaseError> {
        let payload = match variables {
            Some(vars) => json!({ "query": query, "variables": vars }),
            None => json!({ "query": query }),
        };
        self.post(url, &payload).await
    }

    fn resolve_url(&self, raw: &str) -> Result<Url, SeleniumBaseError> {
        if let Ok(parsed) = Url::parse(raw)
            && !parsed.cannot_be_a_base()
        {
            return Ok(parsed);
        }
        let Some(base) = &self.base_url else {
            return Err(SeleniumBaseError::invalid_config(format!(
                "relative API URL '{raw}' requires ApiClient::base_url"
            )));
        };
        let base_url = Url::parse(base).map_err(|err| {
            SeleniumBaseError::invalid_config(format!("invalid base_url '{base}'")).with_source(err)
        })?;
        base_url.join(raw).map_err(|err| {
            SeleniumBaseError::invalid_config(format!("cannot join '{base}' with '{raw}'"))
                .with_source(err)
        })
    }
}

#[derive(Debug, Clone)]
enum RequestBody {
    None,
    Json(Value),
    Text(String),
}

/// Builder for a single HTTP request on [`ApiClient`].
#[derive(Debug)]
pub struct ApiRequestBuilder<'a> {
    client: &'a ApiClient,
    method: reqwest::Method,
    url: String,
    headers: Vec<(String, String)>,
    query: Vec<(String, String)>,
    body: RequestBody,
}

impl ApiRequestBuilder<'_> {
    /// Adds a header to this request.
    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Appends a URL query parameter to this request.
    #[must_use]
    pub fn query(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.query.push((key.into(), value.into()));
        self
    }

    /// Sets a JSON request body.
    #[must_use]
    pub fn json(mut self, body: &Value) -> Self {
        self.body = RequestBody::Json(body.clone());
        self
    }

    /// Sets a plain text request body.
    #[must_use]
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = RequestBody::Text(body.into());
        self
    }

    /// Executes the request, attaching matching browser cookies.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if cookie retrieval, URL resolution,
    /// header construction, or the HTTP transport fails.
    pub async fn send(self) -> Result<ApiResponse, SeleniumBaseError> {
        let mut target = self.client.resolve_url(&self.url)?;
        if !self.query.is_empty() {
            let mut pairs = target.query_pairs_mut();
            for (k, v) in &self.query {
                pairs.append_pair(k, v);
            }
        }

        let cookies = self.client.cookies.load().await?;
        let header_map = build_headers(
            &self.client.default_headers,
            &self.headers,
            &cookies,
            &target,
        )?;

        let http_client = ApiClient::shared_client()?;
        let mut req = http_client
            .request(self.method, target.clone())
            .timeout(self.client.timeout)
            .headers(header_map);
        req = match self.body {
            RequestBody::None => req,
            RequestBody::Json(val) => req.json(&val),
            RequestBody::Text(text) => req.body(text),
        };

        let resp = req.send().await.map_err(|err| {
            SeleniumBaseError::network(target.as_str(), 0, "HTTP request failed").with_source(err)
        })?;
        ApiResponse::from_reqwest(resp).await
    }
}

fn build_headers(
    defaults: &[(String, String)],
    overrides: &[(String, String)],
    cookies: &[Cookie],
    target: &Url,
) -> Result<HeaderMap, SeleniumBaseError> {
    let mut map = HeaderMap::new();
    for (name, val) in defaults.iter().chain(overrides.iter()) {
        let h_name = HeaderName::from_bytes(name.as_bytes()).map_err(|err| {
            SeleniumBaseError::invalid_config(format!("invalid header name '{name}'"))
                .with_source(err)
        })?;
        let h_val = HeaderValue::from_str(val).map_err(|err| {
            SeleniumBaseError::invalid_config(format!("invalid header value for '{name}'"))
                .with_source(err)
        })?;
        map.insert(h_name, h_val);
    }

    if !map.contains_key(COOKIE)
        && let Some(cookie_header) = format_cookie_header(cookies, target)
    {
        let h_val = HeaderValue::from_str(&cookie_header).map_err(|err| {
            SeleniumBaseError::invalid_config("invalid Cookie header").with_source(err)
        })?;
        map.insert(COOKIE, h_val);
    }
    Ok(map)
}

fn format_cookie_header(cookies: &[Cookie], target: &Url) -> Option<String> {
    let host = target.host_str().unwrap_or_default();
    let path = target.path();
    let is_https = target.scheme() == "https";

    let pairs: Vec<String> = cookies
        .iter()
        .filter(|cookie| cookie_matches(cookie, host, path, is_https))
        .map(|cookie| format!("{}={}", cookie.name, cookie.value))
        .collect();
    if pairs.is_empty() {
        None
    } else {
        Some(pairs.join("; "))
    }
}

fn cookie_matches(cookie: &Cookie, host: &str, path: &str, is_https: bool) -> bool {
    if cookie.secure && !is_https {
        return false;
    }
    if !cookie.domain.is_empty() {
        let domain = cookie.domain.trim_start_matches('.');
        let matches_host = host.eq_ignore_ascii_case(domain)
            || (host.len() > domain.len()
                && host
                    .to_ascii_lowercase()
                    .ends_with(&format!(".{}", domain.to_ascii_lowercase())));
        if !matches_host {
            return false;
        }
    }
    let cookie_path = if cookie.path.is_empty() {
        "/"
    } else {
        cookie.path.as_str()
    };
    path.starts_with(cookie_path)
}

/// Response from an [`ApiClient`] request, with typed JSON and header
/// assertions.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ApiResponse {
    status: u16,
    url: String,
    headers: BTreeMap<String, String>,
    body: String,
    parsed_json: Option<Value>,
}

impl ApiResponse {
    async fn from_reqwest(resp: reqwest::Response) -> Result<Self, SeleniumBaseError> {
        let status = resp.status().as_u16();
        let url = resp.url().to_string();
        let mut headers = BTreeMap::new();
        for (name, val) in resp.headers() {
            if let Ok(text) = val.to_str() {
                headers.insert(name.as_str().to_ascii_lowercase(), text.to_owned());
            }
        }
        let body = resp.text().await.map_err(|err| {
            SeleniumBaseError::network(&url, status, "failed to read response body")
                .with_source(err)
        })?;
        let parsed_json = serde_json::from_str::<Value>(&body).ok();
        Ok(Self {
            status,
            url,
            headers,
            body,
            parsed_json,
        })
    }

    /// HTTP status code (for example `200`, `404`).
    #[must_use]
    pub const fn status(&self) -> u16 {
        self.status
    }

    /// Final request URL after any redirects.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Lowercased response headers.
    #[must_use]
    pub const fn headers(&self) -> &BTreeMap<String, String> {
        &self.headers
    }

    /// Consumes the response and returns its lowercased headers.
    #[must_use]
    pub fn into_headers(self) -> BTreeMap<String, String> {
        self.headers
    }

    /// Returns a response header value (case-insensitive).
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    /// Raw response body text.
    #[must_use]
    pub fn body(&self) -> &str {
        &self.body
    }

    /// Parses the response body as a [`serde_json::Value`].
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if the body is not valid JSON.
    pub fn json(&self) -> Result<Value, SeleniumBaseError> {
        if let Some(val) = &self.parsed_json {
            return Ok(val.clone());
        }
        serde_json::from_str(&self.body).map_err(|err| {
            SeleniumBaseError::assertion_failed(format!("expected JSON response from {}", self.url))
                .with_source(err)
        })
    }

    /// Deserializes the response body into `T`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if the body does not deserialize into `T`.
    pub fn json_as<T: DeserializeOwned>(&self) -> Result<T, SeleniumBaseError> {
        serde_json::from_str(&self.body).map_err(|err| {
            SeleniumBaseError::assertion_failed(format!(
                "failed to deserialize JSON from {}",
                self.url
            ))
            .with_source(err)
        })
    }

    /// Looks up a value inside the JSON response by JSON Pointer (`"/a/0/b"`)
    /// or dot-separated path (`"a.0.b"`).
    #[must_use]
    pub fn json_path(&self, path: &str) -> Option<&Value> {
        let root = self.parsed_json.as_ref()?;
        lookup_json_path(root, path)
    }

    /// Asserts that the HTTP status equals `expected`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] with [`ErrorKind::AssertionFailed`](crate::ErrorKind::AssertionFailed)
    /// when the status differs.
    pub fn assert_status(&self, expected: u16) -> Result<&Self, SeleniumBaseError> {
        if self.status == expected {
            Ok(self)
        } else {
            Err(SeleniumBaseError::assertion_failed(format!(
                "expected HTTP {expected} from {}, got {} (body: {})",
                self.url,
                self.status,
                truncate(&self.body, 200)
            )))
        }
    }

    /// Asserts that the HTTP status is 2xx (`200..300`).
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] when the status is outside `200..300`.
    pub fn assert_status_ok(&self) -> Result<&Self, SeleniumBaseError> {
        if (200..300).contains(&self.status) {
            Ok(self)
        } else {
            Err(SeleniumBaseError::assertion_failed(format!(
                "expected 2xx HTTP status from {}, got {} (body: {})",
                self.url,
                self.status,
                truncate(&self.body, 200)
            )))
        }
    }

    /// Asserts that response header `name` (case-insensitive) equals `expected`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] when the header is missing or differs.
    pub fn assert_header(&self, name: &str, expected: &str) -> Result<&Self, SeleniumBaseError> {
        match self.header(name) {
            Some(actual) if actual == expected => Ok(self),
            Some(actual) => Err(SeleniumBaseError::assertion_failed(format!(
                "expected header '{name}' to equal '{expected}', got '{actual}'"
            ))),
            None => Err(SeleniumBaseError::assertion_failed(format!(
                "expected header '{name}' to equal '{expected}', but header was absent"
            ))),
        }
    }

    /// Asserts that response header `name` (case-insensitive) contains `substring`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] when the header is missing or lacks `substring`.
    pub fn assert_header_contains(
        &self,
        name: &str,
        substring: &str,
    ) -> Result<&Self, SeleniumBaseError> {
        match self.header(name) {
            Some(actual) if actual.contains(substring) => Ok(self),
            Some(actual) => Err(SeleniumBaseError::assertion_failed(format!(
                "expected header '{name}' to contain '{substring}', got '{actual}'"
            ))),
            None => Err(SeleniumBaseError::assertion_failed(format!(
                "expected header '{name}' to contain '{substring}', but header was absent"
            ))),
        }
    }

    /// Asserts that the response body contains `substring`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] when `substring` is not found in the body.
    pub fn assert_body_contains(&self, substring: &str) -> Result<&Self, SeleniumBaseError> {
        if self.body.contains(substring) {
            Ok(self)
        } else {
            Err(SeleniumBaseError::assertion_failed(format!(
                "expected response body from {} to contain '{substring}', got '{}'",
                self.url,
                truncate(&self.body, 200)
            )))
        }
    }

    /// Asserts that the JSON value at `path` (JSON Pointer or dot-path) equals `expected`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if the body is not JSON, the path is
    /// missing, or the value does not match `expected`.
    pub fn assert_json_path(
        &self,
        path: &str,
        expected: &Value,
    ) -> Result<&Self, SeleniumBaseError> {
        let root = self.parsed_json.as_ref().ok_or_else(|| {
            SeleniumBaseError::assertion_failed(format!(
                "expected JSON response from {}, got non-JSON body",
                self.url
            ))
        })?;
        match lookup_json_path(root, path) {
            Some(actual) if actual == expected => Ok(self),
            Some(actual) => Err(SeleniumBaseError::assertion_failed(format!(
                "expected JSON path '{path}' to equal {expected}, got {actual}"
            ))),
            None => Err(SeleniumBaseError::assertion_failed(format!(
                "JSON path '{path}' not found in response from {}",
                self.url
            ))),
        }
    }

    /// Asserts that the JSON response recursively contains all fields in `expected`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if the body is not JSON or any expected
    /// field/value is missing or mismatched.
    pub fn assert_json_contains(&self, expected: &Value) -> Result<&Self, SeleniumBaseError> {
        let root = self.parsed_json.as_ref().ok_or_else(|| {
            SeleniumBaseError::assertion_failed(format!(
                "expected JSON response from {}, got non-JSON body",
                self.url
            ))
        })?;
        if json_contains(root, expected) {
            Ok(self)
        } else {
            Err(SeleniumBaseError::assertion_failed(format!(
                "expected JSON response from {} to contain {expected}, got {root}",
                self.url
            )))
        }
    }
}

fn lookup_json_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    if path.starts_with('/') {
        return root.pointer(path);
    }
    let normalized = path.strip_prefix("$.").unwrap_or(path);
    let mut current = root;
    for segment in normalized.split('.') {
        if segment.is_empty() {
            continue;
        }
        current = match current {
            Value::Object(map) => map.get(segment)?,
            Value::Array(arr) => {
                let idx = segment.parse::<usize>().ok()?;
                arr.get(idx)?
            }
            _ => return None,
        };
    }
    Some(current)
}

fn json_contains(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(a_map), Value::Object(e_map)) => e_map.iter().all(|(key, e_val)| {
            a_map
                .get(key)
                .is_some_and(|a_val| json_contains(a_val, e_val))
        }),
        (Value::Array(a_arr), Value::Array(e_arr)) => e_arr
            .iter()
            .all(|e_val| a_arr.iter().any(|a_val| json_contains(a_val, e_val))),
        _ => actual == expected,
    }
}

fn truncate(s: &str, max_len: usize) -> &str {
    if s.len() <= max_len {
        return s;
    }
    let mut end = max_len;
    while !s.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    &s[..end]
}

impl Page {
    /// Returns an [`ApiClient`] bound to this page's active browser cookies.
    ///
    /// Each request sent through the client reads the current cookies from the
    /// browser session and attaches those matching the target URL.
    #[must_use]
    pub fn api(&self) -> ApiClient {
        ApiClient::with_source(CookieSource::Cdp(self.cookies()))
    }
}

#[cfg(test)]
mod tests {
    use httpmock::prelude::*;
    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn get_and_post_send_matching_cookies_and_assert_json() {
        let server = MockServer::start_async().await;
        let get_mock = server
            .mock_async(|when, then| {
                when.method(GET)
                    .path("/api/me")
                    .header("cookie", "session=abc123");
                then.status(200)
                    .header("content-type", "application/json")
                    .header("x-request-id", "req-42")
                    .json_body(json!({ "user": { "name": "alice", "roles": ["admin"] } }));
            })
            .await;

        let post_mock = server
            .mock_async(|when, then| {
                when.method(POST)
                    .path("/api/items")
                    .header("cookie", "session=abc123")
                    .json_body(json!({ "title": "hello" }));
                then.status(201).json_body(json!({ "id": 7 }));
            })
            .await;

        let cookies = vec![
            Cookie::new("session", "abc123").domain("127.0.0.1"),
            Cookie::new("other", "skip").domain("other.example.com"),
            Cookie::new("sec", "https_only").secure(true),
        ];
        let client = ApiClient::from_cookies(cookies).base_url(server.base_url());

        let resp = client.get("/api/me").await.expect("get succeeds");
        resp.assert_status(200)
            .expect("200")
            .assert_status_ok()
            .expect("2xx")
            .assert_header_contains("content-type", "application/json")
            .expect("header contains")
            .assert_header("x-request-id", "req-42")
            .expect("header exact")
            .assert_json_path("user.name", &json!("alice"))
            .expect("dot path")
            .assert_json_path("/user/roles/0", &json!("admin"))
            .expect("json pointer")
            .assert_json_contains(&json!({ "user": { "name": "alice" } }))
            .expect("json contains");

        let created = client
            .post("/api/items", &json!({ "title": "hello" }))
            .await
            .expect("post succeeds");
        created.assert_status(201).expect("201");

        get_mock.assert_async().await;
        post_mock.assert_async().await;
    }

    #[tokio::test]
    async fn graphql_and_mutations_work_with_bearer_token() {
        let server = MockServer::start_async().await;
        let gql_mock = server
            .mock_async(|when, then| {
                when.method(POST)
                    .path("/graphql")
                    .header("authorization", "Bearer tok-1")
                    .json_body(json!({
                        "query": "query($id: ID!) { user(id: $id) { name } }",
                        "variables": { "id": "1" }
                    }));
                then.status(200)
                    .json_body(json!({ "data": { "user": { "name": "bob" } } }));
            })
            .await;

        let client = ApiClient::new()
            .base_url(server.base_url())
            .bearer_token("tok-1");
        let resp = client
            .graphql(
                "/graphql",
                "query($id: ID!) { user(id: $id) { name } }",
                Some(&json!({ "id": "1" })),
            )
            .await
            .expect("graphql succeeds");
        resp.assert_json_path("data.user.name", &json!("bob"))
            .expect("graphql field matches");
        gql_mock.assert_async().await;
    }

    #[tokio::test]
    async fn assertion_failures_return_structured_error() {
        let server = MockServer::start_async().await;
        let _mock = server
            .mock_async(|when, then| {
                when.method(GET).path("/fail");
                then.status(404).body("not found");
            })
            .await;

        let client = ApiClient::new().base_url(server.base_url());
        let resp = client.get("/fail").await.expect("http completes");
        assert!(resp.assert_status(200).is_err());
        assert!(resp.assert_status_ok().is_err());
        assert!(resp.assert_body_contains("ok").is_err());
        assert!(resp.assert_header("x-missing", "1").is_err());
    }
}
