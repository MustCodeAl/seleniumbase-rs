//! What a session asks of the page it is on: scripts, screenshots, alerts and
//! WebDriver cookies.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use base64::Engine as _;
use serde_json::{Value, json};
use thirtyfour::WebDriver;

use crate::cookie::Cookie;
use crate::error::{DriverErrorKind, SeleniumBaseError, driver_kind};
use crate::sb_cdp::client::Client as DirectCdpClient;
use crate::sb_cdp::sync::Base64Payload;

use super::browser_session::BrowserSession;

const VIEWPORT_CDP_SCREENSHOT_PARAMS: &str = r#"{"format":"png","optimizeForSpeed":true}"#;
const FULL_PAGE_CDP_SCREENSHOT_PARAMS: &str =
    r#"{"format":"png","optimizeForSpeed":true,"captureBeyondViewport":true}"#;

/// geckodriver's full-page screenshot endpoint (`GET /session/{id}/moz/screenshot/full`),
/// which captures the entire scrollable document outside core W3C WebDriver.
#[derive(Debug)]
struct GeckoFullScreenshotCommand;

impl thirtyfour::common::command::FormatRequestData for GeckoFullScreenshotCommand {
    fn format_request(&self, session_id: &thirtyfour::SessionId) -> thirtyfour::RequestData {
        thirtyfour::RequestData {
            method: http::Method::GET,
            uri: format!("/session/{session_id}/moz/screenshot/full").into(),
            body: None,
        }
    }
}

impl BrowserSession {
    /// WebDriver interaction: `execute_async_script`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if script execution fails or throws.
    pub async fn execute_async_script(&self, script: &str) -> Result<Value, SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            // The callback is the last argument, as WebDriver passes it: a promise
            // the script resolves.
            let expression = format!(
                "new Promise((resolve, reject) => {{ try {{ (function() {{\n{script}\n}}).call(window, resolve); }} catch (error) {{ reject(error); }} }})"
            );
            return Box::pin(self.cdp_evaluate(&page, expression)).await;
        }
        self.webdriver()?
            .execute_async(script, vec![])
            .await
            .map_err(SeleniumBaseError::from)
            .map(|ret| ret.json().clone())
    }

    /// Executes arbitrary JavaScript and returns the result.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if script execution fails or throws.
    pub async fn execute_script(&self, script: &str) -> Result<Value, SeleniumBaseError> {
        self.execute_script_with(script, std::iter::empty()).await
    }

    /// Executes arbitrary JavaScript with positional JSON `args` exposed as
    /// `arguments[0]`, `arguments[1]`, and so on (W3C WebDriver and Python
    /// `execute_script(script, *args)` semantics).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, [`ErrorKind::Json`](crate::ErrorKind::Json) if arguments fail to serialize, or
    /// [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if script execution fails or throws.
    pub async fn execute_script_with(
        &self,
        script: &str,
        args: impl IntoIterator<Item = Value>,
    ) -> Result<Value, SeleniumBaseError> {
        let args: Vec<Value> = args.into_iter().collect();
        if let Some(page) = self.external_page.get() {
            let expr = if args.is_empty() {
                format!("(function() {{\n{script}\n}}).call(window)")
            } else {
                let encoded = serde_json::to_string(&args)?;
                format!("(function() {{\n{script}\n}}).apply(window, {encoded})")
            };
            return Box::pin(self.cdp_evaluate(&page, expr)).await;
        }
        let ret = self.webdriver()?.execute(script, args).await?;
        Ok(ret.json().clone())
    }

    /// Captures a screenshot and writes it to `path`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if capturing the screenshot fails, or
    /// [`ErrorKind::Io`](crate::ErrorKind::Io) if writing the file fails.
    pub async fn screenshot(&self, path: &Path) -> Result<(), SeleniumBaseError> {
        let png = self.screenshot_as_png().await?;
        tokio::fs::write(path, png).await?;
        Ok(())
    }

    /// Captures a viewport screenshot and returns the raw PNG bytes.
    ///
    /// On Chromium WebDriver sessions, uses ChromeDriver's native CDP passthrough
    /// with `optimizeForSpeed: true` (lossless fast PNG encoding) and falls back
    /// automatically to W3C `GET /screenshot` on non-Chromium or mock drivers.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if capturing the screenshot fails.
    pub async fn screenshot_as_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.screenshot().await;
        }
        let driver = self.webdriver()?;
        if self.direct_ws_supported.load(Ordering::Relaxed)
            && let Some(png) = self
                .try_direct_ws_screenshot(driver, VIEWPORT_CDP_SCREENSHOT_PARAMS)
                .await
        {
            return Ok(png);
        }
        if self.fast_cdp_screenshot.load(Ordering::Relaxed) {
            match try_cdp_screenshot(driver, json!({ "format": "png", "optimizeForSpeed": true }))
                .await
            {
                Some(png) => return Ok(png),
                None => self.fast_cdp_screenshot.store(false, Ordering::Relaxed),
            }
        }
        Ok(driver.screenshot_as_png().await?)
    }

    /// Captures a full-page screenshot (the entire scrollable document) and writes
    /// it to `path`.
    ///
    /// Uses CDP `Page.captureScreenshot` (`captureBeyondViewport: true`) on Chromium
    /// sessions, BiDi `browsingContext.captureScreenshot` (`origin: "document"`) or
    /// geckodriver's `GET /session/{id}/moz/screenshot/full` on Firefox, and falls
    /// back cleanly to the visible viewport (`GET /session/{id}/screenshot`) on
    /// Safari (whose `safaridriver` exposes no full-page capture endpoint).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if capturing fails, or
    /// [`ErrorKind::Io`](crate::ErrorKind::Io) if writing the file fails.
    pub async fn full_page_screenshot(&self, path: &Path) -> Result<(), SeleniumBaseError> {
        let png = self.full_page_screenshot_as_png().await?;
        tokio::fs::write(path, png).await?;
        Ok(())
    }

    /// Captures a full-page screenshot (the entire scrollable document) and returns
    /// the raw PNG bytes.
    ///
    /// - **Chromium** (direct CDP, CDP/UC mode, and plain WebDriver): sends CDP
    ///   `Page.captureScreenshot` with `captureBeyondViewport: true`.
    /// - **Firefox**: uses BiDi `browsingContext.captureScreenshot` with
    ///   `origin: "document"` when BiDi is active, else geckodriver's
    ///   `GET /session/{id}/moz/screenshot/full`, falling back to W3C viewport
    ///   capture if neither endpoint is available.
    /// - **Safari**: `safaridriver` has no full-page capture endpoint, so this
    ///   falls back cleanly to W3C viewport `GET /session/{id}/screenshot`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if capturing fails.
    pub async fn full_page_screenshot_as_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            let answer = page
                .execute(
                    "Page.captureScreenshot",
                    json!({ "format": "png", "captureBeyondViewport": true }),
                )
                .await?;
            return decode_base64_screenshot(&answer, "Page.captureScreenshot");
        }
        let driver = self.webdriver()?;
        if self.has_devtools_channel() {
            if self.direct_ws_supported.load(Ordering::Relaxed)
                && let Some(png) = self
                    .try_direct_ws_screenshot(driver, FULL_PAGE_CDP_SCREENSHOT_PARAMS)
                    .await
            {
                return Ok(png);
            }
            if let Some(png) = try_cdp_screenshot(
                driver,
                json!({
                    "format": "png",
                    "optimizeForSpeed": true,
                    "captureBeyondViewport": true,
                }),
            )
            .await
            {
                return Ok(png);
            }
        } else if self.is_firefox_driver() {
            if self.has_bidi_endpoint() {
                match self.bidi_capture_full_screenshot().await {
                    Ok(png) => return Ok(png),
                    Err(error) => {
                        tracing::debug!(%error, "Firefox BiDi full-page screenshot failed; trying geckodriver /moz/screenshot/full");
                    }
                }
            }
            if let Some(png) = try_gecko_full_screenshot(driver).await {
                return Ok(png);
            }
        } else if self.has_bidi_endpoint() {
            match self.bidi_capture_full_screenshot().await {
                Ok(png) => return Ok(png),
                Err(error) => {
                    tracing::debug!(%error, "BiDi full-page screenshot failed; falling back to W3C /screenshot");
                }
            }
        }
        Ok(driver.screenshot_as_png().await?)
    }

    async fn try_direct_ws_screenshot(
        &self,
        driver: &WebDriver,
        params: &'static str,
    ) -> Option<Vec<u8>> {
        let existing = self.direct_page_ws.lock().ok().and_then(|g| g.clone());
        let client = if let Some(client) = existing {
            client
        } else {
            let caps = serde_json::to_value(driver.handle().capabilities()).unwrap_or(Value::Null);
            let Some(raw_addr) = crate::browser::proxy_auth::debugger_address(&caps) else {
                self.direct_ws_supported.store(false, Ordering::Relaxed);
                return None;
            };
            let host_port = raw_addr
                .trim()
                .trim_start_matches("http://")
                .trim_start_matches("https://")
                .trim_start_matches("ws://")
                .trim_end_matches('/');
            if host_port.is_empty() {
                self.direct_ws_supported.store(false, Ordering::Relaxed);
                return None;
            }
            let handle = match driver.window().await {
                Ok(handle) => handle.to_string(),
                Err(error) => {
                    tracing::trace!(%error, "could not read active window handle for direct CDP screenshot");
                    return None;
                }
            };
            let target_id = handle.strip_prefix("CDwindow-").unwrap_or(&handle);
            if target_id.is_empty() {
                self.direct_ws_supported.store(false, Ordering::Relaxed);
                return None;
            }
            let ws_url = format!("ws://{host_port}/devtools/page/{target_id}");
            let connected = match DirectCdpClient::connect(&ws_url).await {
                Ok(client) => client,
                Err(error) => {
                    tracing::trace!(%error, %ws_url, "direct CDP screenshot WebSocket connect failed; falling back");
                    self.direct_ws_supported.store(false, Ordering::Relaxed);
                    return None;
                }
            };
            let client = Arc::new(connected);
            if let Ok(mut guard) = self.direct_page_ws.lock() {
                *guard = Some(Arc::clone(&client));
            }
            client
        };

        match client
            .send_base64_data("Page.captureScreenshot", params, None)
            .await
        {
            Ok(Base64Payload::Bytes(png)) => Some(png),
            Ok(Base64Payload::MissingData) => {
                tracing::trace!("direct CDP screenshot returned no image data");
                self.invalidate_direct_ws();
                None
            }
            Ok(Base64Payload::InvalidBase64(error)) => {
                tracing::trace!(%error, "direct CDP screenshot returned invalid base64");
                self.invalidate_direct_ws();
                None
            }
            Err(error) => {
                tracing::trace!(%error, "direct CDP screenshot failed; dropping cached socket");
                self.invalidate_direct_ws();
                None
            }
        }
    }

    /// WebDriver interaction: `switch_to_alert_accept`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if no alert is present or accepting
    /// it fails.
    pub async fn switch_to_alert_accept(&self) -> Result<(), SeleniumBaseError> {
        if let Some(dialogs) = self.external_page.dialogs() {
            return dialogs.accept().await;
        }
        self.webdriver()?
            .accept_alert()
            .await
            .map_err(SeleniumBaseError::from)
    }

    /// WebDriver interaction: `switch_to_alert_dismiss`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if no alert is present or dismissing
    /// it fails.
    pub async fn switch_to_alert_dismiss(&self) -> Result<(), SeleniumBaseError> {
        if let Some(dialogs) = self.external_page.dialogs() {
            return dialogs.dismiss().await;
        }
        self.webdriver()?
            .dismiss_alert()
            .await
            .map_err(SeleniumBaseError::from)
    }

    /// The text of the open alert. Python's `get_alert_text`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if no alert is open or reading its
    /// text fails.
    pub async fn alert_text(&self) -> Result<String, SeleniumBaseError> {
        if let Some(dialogs) = self.external_page.dialogs() {
            return dialogs.text();
        }
        self.webdriver()?
            .get_alert_text()
            .await
            .map_err(SeleniumBaseError::from)
    }

    /// WebDriver interaction: `type_alert_text`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if no prompt alert is open or sending
    /// keys fails.
    pub async fn type_alert_text(&self, text: &str) -> Result<(), SeleniumBaseError> {
        if let Some(dialogs) = self.external_page.dialogs() {
            return dialogs.send_text(text);
        }
        self.webdriver()?
            .send_alert_text(text)
            .await
            .map_err(SeleniumBaseError::from)
    }

    /// Adds `cookie` to the browser through WebDriver, for the page the session is on.
    ///
    /// An empty `domain` is left out, so the browser uses the page's; the expiry is cut to
    /// whole seconds. [`BaseCase::add_cookie`](crate::BaseCase::add_cookie) also moves a domain
    /// that is not the page's and applies Python's `expiry` argument.
    ///
    /// # Errors
    ///
    /// Returns the driver's error if it refuses the cookie.
    pub async fn add_cookie(&self, cookie: &Cookie) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return Self::add_cdp_cookie(&page, cookie).await;
        }
        self.webdriver()?
            .add_cookie(cookie.to_webdriver())
            .await
            .map_err(SeleniumBaseError::from)?;
        Ok(())
    }

    /// The cookie of the page called `name`, or `None` when the page has no such cookie, as
    /// Python's `get_cookie` answers.
    ///
    /// # Errors
    ///
    /// Returns the driver's error for any failure other than a missing cookie.
    pub async fn cookie(&self, name: &str) -> Result<Option<Cookie>, SeleniumBaseError> {
        if self.external_page.is_some() || self.cdp_client().is_ok() {
            let cookies = self.cookies().await?;
            return Ok(cookies.into_iter().find(|cookie| cookie.name == name));
        }
        match self.webdriver()?.get_named_cookie(name).await {
            Ok(cookie) => Ok(Some(Cookie::from_webdriver(&cookie))),
            // Python's `get_cookie` answers `None` for a cookie that is not there.
            Err(error) if driver_kind(&error) == DriverErrorKind::CookieNotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// WebDriver interaction: `delete_cookie`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if deleting the cookie fails.
    pub async fn delete_cookie(&self, name: &str) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            let url = page.url().await?;
            page.execute("Network.deleteCookies", json!({ "name": name, "url": url }))
                .await?;
            return Ok(());
        }
        self.webdriver()?
            .delete_cookie(name)
            .await
            .map_err(SeleniumBaseError::from)?;
        Ok(())
    }

    /// WebDriver interaction: `delete_all_cookies`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if listing or deleting cookies fails.
    pub async fn delete_all_cookies(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            // The cookies of the page's address, as WebDriver deletes them.
            for cookie in self.cookies().await? {
                page.execute(
                    "Network.deleteCookies",
                    json!({ "name": cookie.name, "domain": cookie.domain, "path": cookie.path }),
                )
                .await?;
            }
            return Ok(());
        }
        self.webdriver()?
            .delete_all_cookies()
            .await
            .map_err(SeleniumBaseError::from)?;
        Ok(())
    }

    /// Adds `cookie` through DevTools to the page of a direct CDP attachment.
    ///
    /// A cookie with no domain is given the page's address, as WebDriver gives
    /// it the page's domain.
    async fn add_cdp_cookie(
        page: &crate::sb_cdp::Page,
        cookie: &Cookie,
    ) -> Result<(), SeleniumBaseError> {
        let mut protocol = cookie.to_protocol();
        if cookie.domain.is_empty() {
            protocol["url"] = json!(page.url().await?);
        }
        let answer = page.execute("Network.setCookie", protocol).await?;
        if answer["success"].as_bool() == Some(false) {
            return Err(SeleniumBaseError::cdp_driver(format!(
                "the browser refused the cookie '{}'",
                cookie.name
            )));
        }
        Ok(())
    }

    /// Prints the current page to PDF via the W3C WebDriver `POST /session/{id}/print`
    /// endpoint (supported by Safari 16.4+, classic Firefox/geckodriver, and modern
    /// ChromeDriver) and returns the decoded PDF bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no
    /// session is active, [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) if the
    /// driver rejects `/print`, or [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported)
    /// if the response has empty or invalid base64 PDF data.
    pub async fn webdriver_print_pdf(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        let driver = self.webdriver()?;
        let params = thirtyfour::common::print::PrintParameters {
            background: true,
            shrink_to_fit: true,
            ..Default::default()
        };
        let encoded = driver.print_page_base64(params).await?;
        decode_base64_pdf(&encoded)
    }
}

/// Decodes the base64 PDF payload returned by W3C WebDriver `POST /session/{id}/print`.
fn decode_base64_pdf(encoded: &str) -> Result<Vec<u8>, SeleniumBaseError> {
    if encoded.is_empty() {
        return Err(SeleniumBaseError::unsupported(
            "W3C /print returned empty PDF data".to_owned(),
        ));
    }
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|error| {
            SeleniumBaseError::unsupported(format!(
                "W3C /print returned invalid base64 PDF data: {error:#}"
            ))
            .with_source(error)
        })
}

/// Decodes the base64 `"data"` field of a screenshot protocol answer.
fn decode_base64_screenshot(answer: &Value, command: &str) -> Result<Vec<u8>, SeleniumBaseError> {
    let data = answer.get("data").and_then(Value::as_str).ok_or_else(|| {
        SeleniumBaseError::cdp_driver(format!("{command} returned no base64 image data"))
    })?;
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|error| {
            SeleniumBaseError::cdp_driver(format!("{command} returned invalid base64: {error:#}"))
                .with_source(error)
        })
}

/// Attempts a PNG screenshot via ChromeDriver's native CDP passthrough
/// (`Page.captureScreenshot`). Returns `None` when the WebDriver server does
/// not expose `/goog/cdp/execute` or does not return valid base64 PNG data
/// (for example Firefox, Safari, or scripted mock drivers).
async fn try_cdp_screenshot(driver: &WebDriver, params: Value) -> Option<Vec<u8>> {
    let answer: Value = match driver
        .cdp()
        .send_raw("Page.captureScreenshot", params)
        .await
    {
        Ok(value) => value,
        Err(error) => {
            tracing::trace!(%error, "CDP screenshot unavailable; falling back to W3C /screenshot");
            return None;
        }
    };
    let Some(data) = answer.get("data").and_then(Value::as_str) else {
        tracing::trace!("CDP screenshot returned no base64 data; falling back to W3C /screenshot");
        return None;
    };
    match base64::engine::general_purpose::STANDARD.decode(data) {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            tracing::trace!(%error, "CDP screenshot base64 decode failed; falling back to W3C /screenshot");
            None
        }
    }
}

/// Attempts a full-page PNG screenshot via geckodriver's
/// `GET /session/{id}/moz/screenshot/full` endpoint.
async fn try_gecko_full_screenshot(driver: &WebDriver) -> Option<Vec<u8>> {
    let reply = match driver.cmd(GeckoFullScreenshotCommand).await {
        Ok(reply) => reply,
        Err(error) => {
            tracing::debug!(%error, "geckodriver /moz/screenshot/full unavailable; falling back to W3C /screenshot");
            return None;
        }
    };
    let data = match reply.value::<String>() {
        Ok(data) if !data.is_empty() => data,
        Ok(_) => return None,
        Err(error) => {
            tracing::debug!(%error, "geckodriver /moz/screenshot/full returned unexpected value");
            return None;
        }
    };
    match base64::engine::general_purpose::STANDARD.decode(&data) {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            tracing::debug!(%error, "geckodriver /moz/screenshot/full returned invalid base64");
            None
        }
    }
}

#[cfg(test)]
mod direct_ws_screenshot_tests {
    use futures_util::{SinkExt as _, StreamExt as _};
    use serde_json::json;
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::Message;

    use crate::base::config::BrowserConfig;
    use crate::common::webdriver_mock::{MockWebDriver, Reply};

    use super::*;

    #[tokio::test]
    async fn direct_ws_screenshot_reuses_socket_without_repeating_window_http_calls() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback ws");
        let ws_addr = listener.local_addr().expect("local addr");
        let srv = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept ws");
            let mut ws = tokio_tungstenite::accept_async(stream)
                .await
                .expect("handshake");
            for _ in 0..2 {
                let Some(Ok(Message::Text(txt))) = ws.next().await else {
                    break;
                };
                let req: Value = serde_json::from_str(&txt).expect("json cmd");
                assert_eq!(req["method"], "Page.captureScreenshot");
                let reply = json!({
                    "id": req["id"],
                    "result": { "data": "iVBORw==" }
                });
                ws.send(Message::Text(reply.to_string().into()))
                    .await
                    .expect("send ws reply");
            }
        });

        let mock = MockWebDriver::start(
            json!({
                "browserName": "chrome",
                "browserVersion": "147.0.0.0",
                "goog:chromeOptions": { "debuggerAddress": ws_addr.to_string() }
            }),
            |req| match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/window") => Reply::Value(json!("CDwindow-TAB1")),
                _ => Reply::Value(Value::Null),
            },
        );
        let mut config = BrowserConfig::builder()
            .webdriver_url(mock.url())
            .build()
            .expect("valid config");
        config.session.auto_start_driver = false;
        let session = BrowserSession::connect(config).await.expect("connect");

        let first = session.screenshot_as_png().await.expect("first shot");
        let second = session.screenshot_as_png().await.expect("second shot");
        assert_eq!(first, b"\x89PNG");
        assert_eq!(second, b"\x89PNG");
        assert_eq!(mock.requests("/window").len(), 1);
        assert_eq!(mock.requests("/screenshot").len(), 0);
        srv.await.expect("ws server done");
    }

    #[tokio::test]
    async fn full_page_screenshot_uses_capture_beyond_viewport_on_chromium() {
        let mock = MockWebDriver::start(
            json!({ "browserName": "chrome", "browserVersion": "140.0.0.0" }),
            |req| match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/goog/cdp/execute")
                    if req.body["cmd"] == "Page.captureScreenshot"
                        && req.body["params"]["captureBeyondViewport"] == true =>
                {
                    Reply::Value(json!({ "data": "iVBORw==" }))
                }
                _ => Reply::Value(Value::Null),
            },
        );
        let mut config = BrowserConfig::builder()
            .webdriver_url(mock.url())
            .build()
            .expect("valid config");
        config.session.auto_start_driver = false;
        let session = BrowserSession::connect(config).await.expect("connect");

        let png = session
            .full_page_screenshot_as_png()
            .await
            .expect("chromium full-page capture");
        assert_eq!(png, b"\x89PNG");
        assert_eq!(mock.requests("/goog/cdp/execute").len(), 1);
        assert_eq!(mock.requests("/screenshot").len(), 0);
    }

    #[tokio::test]
    async fn full_page_screenshot_uses_bidi_then_gecko_endpoint_on_firefox() {
        use crate::base::config::Browser;
        use crate::common::webdriver_mock::MockBidiServer;

        // BiDi-enabled Firefox uses browsingContext.captureScreenshot { origin: "document" }.
        let bidi = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "browsingContext.getTree" => Ok(json!({
                "contexts": [{ "context": "ff-ctx", "url": "https://example.com", "children": [] }]
            })),
            "browsingContext.captureScreenshot" => Ok(json!({ "data": "iVBORw==" })),
            _ => Ok(json!({})),
        })
        .await;
        let mock_bidi = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi.url() }),
            |_| Reply::Value(Value::Null),
        );
        let mut cfg_bidi = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(mock_bidi.url())
            .bidi(true)
            .build()
            .expect("valid config");
        cfg_bidi.session.auto_start_driver = false;
        let session_bidi = BrowserSession::connect(cfg_bidi).await.expect("connect");
        let png = session_bidi
            .full_page_screenshot_as_png()
            .await
            .expect("firefox bidi full-page");
        assert_eq!(png, b"\x89PNG");
        assert!(bidi.commands().iter().any(|c| {
            c.method == "browsingContext.captureScreenshot" && c.params["origin"] == "document"
        }));

        // Classic geckodriver Firefox uses GET /moz/screenshot/full.
        let mock_gecko = MockWebDriver::start(json!({ "browserName": "firefox" }), |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/moz/screenshot/full") => Reply::Value(json!("iVBORw==")),
                _ => Reply::Value(Value::Null),
            }
        });
        let mut cfg_gecko = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(mock_gecko.url())
            .build()
            .expect("valid config");
        cfg_gecko.session.auto_start_driver = false;
        let session_gecko = BrowserSession::connect(cfg_gecko).await.expect("connect");
        let png = session_gecko
            .full_page_screenshot_as_png()
            .await
            .expect("firefox gecko full-page");
        assert_eq!(png, b"\x89PNG");
        assert_eq!(mock_gecko.requests("/moz/screenshot/full").len(), 1);
        assert_eq!(mock_gecko.requests("/goog/cdp/execute").len(), 0);
    }

    #[tokio::test]
    async fn full_page_screenshot_falls_back_cleanly_to_viewport_on_safari() {
        let mock = MockWebDriver::start(json!({ "browserName": "Safari" }), |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/screenshot") => Reply::Value(json!("iVBORw==")),
                _ => Reply::Value(Value::Null),
            }
        });
        let mut config = BrowserConfig::builder()
            .browser(crate::base::config::Browser::Safari)
            .webdriver_url(mock.url())
            .build()
            .expect("valid config");
        config.session.auto_start_driver = false;
        let session = BrowserSession::connect(config).await.expect("connect");

        let png = session
            .full_page_screenshot_as_png()
            .await
            .expect("safari viewport fallback");
        assert_eq!(png, b"\x89PNG");
        assert_eq!(mock.requests("/screenshot").len(), 1);
        assert_eq!(mock.requests("/goog/cdp/execute").len(), 0);
        assert_eq!(mock.requests("/moz/screenshot/full").len(), 0);
    }

    #[test]
    fn decode_base64_pdf_accepts_valid_payload_and_rejects_empty_or_malformed() {
        let encoded = base64::engine::general_purpose::STANDARD.encode(b"%PDF-1.4\n");
        let decoded = decode_base64_pdf(&encoded).expect("valid base64 PDF");
        assert_eq!(decoded, b"%PDF-1.4\n");

        let empty_err = decode_base64_pdf("").expect_err("empty payload rejected");
        assert!(matches!(
            empty_err.kind(),
            crate::error::ErrorKind::Unsupported(_)
        ));

        let bad_err = decode_base64_pdf("%%%not-base64%%%").expect_err("invalid base64 rejected");
        assert!(matches!(
            bad_err.kind(),
            crate::error::ErrorKind::Unsupported(_)
        ));
    }

    #[tokio::test]
    async fn webdriver_print_pdf_calls_w3c_print_and_decodes_base64() {
        let encoded = base64::engine::general_purpose::STANDARD.encode(b"%PDF-1.7\n");
        let mock = MockWebDriver::start(json!({ "browserName": "Safari" }), move |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/print") => Reply::Value(json!(encoded)),
                _ => Reply::Value(Value::Null),
            }
        });
        let mut config = BrowserConfig::builder()
            .browser(crate::base::config::Browser::Safari)
            .webdriver_url(mock.url())
            .build()
            .expect("valid config");
        config.session.auto_start_driver = false;
        let session = BrowserSession::connect(config).await.expect("connect");

        let pdf = session
            .webdriver_print_pdf()
            .await
            .expect("safari print fallback");
        assert_eq!(pdf, b"%PDF-1.7\n");
        let print_reqs = mock.requests("/print");
        assert_eq!(print_reqs.len(), 1);
        assert_eq!(print_reqs[0].body["background"], true);
        assert_eq!(print_reqs[0].body["shrinkToFit"], true);
    }
}
