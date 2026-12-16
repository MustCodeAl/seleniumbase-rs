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
        if let Some(page) = self.external_page.get() {
            return Box::pin(
                self.cdp_evaluate(&page, format!("(function() {{\n{script}\n}}).call(window)")),
            )
            .await;
        }
        let ret = self.webdriver()?.execute(script, Vec::new()).await?;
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

    /// Captures a screenshot and returns the raw PNG bytes.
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
            && let Some(png) = self.try_direct_ws_screenshot(driver).await
        {
            return Ok(png);
        }
        if self.fast_cdp_screenshot.load(Ordering::Relaxed) {
            match try_cdp_fast_screenshot(driver).await {
                Some(png) => return Ok(png),
                None => self.fast_cdp_screenshot.store(false, Ordering::Relaxed),
            }
        }
        Ok(driver.screenshot_as_png().await?)
    }

    async fn try_direct_ws_screenshot(&self, driver: &WebDriver) -> Option<Vec<u8>> {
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
            .send_base64_data(
                "Page.captureScreenshot",
                r#"{"format":"png","optimizeForSpeed":true}"#,
                None,
            )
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
}

/// Attempts a lossless fast PNG screenshot via ChromeDriver's native CDP
/// passthrough (`Page.captureScreenshot` with `optimizeForSpeed: true`).
/// Returns `None` when the WebDriver server does not expose `/goog/cdp/execute`
/// or does not return valid base64 PNG data (for example Firefox, Safari, or
/// scripted mock drivers).
async fn try_cdp_fast_screenshot(driver: &WebDriver) -> Option<Vec<u8>> {
    let answer: Value = match driver
        .cdp()
        .send_raw(
            "Page.captureScreenshot",
            json!({ "format": "png", "optimizeForSpeed": true }),
        )
        .await
    {
        Ok(value) => value,
        Err(error) => {
            tracing::trace!(%error, "fast CDP screenshot unavailable; falling back to W3C /screenshot");
            return None;
        }
    };
    let Some(data) = answer.get("data").and_then(Value::as_str) else {
        tracing::trace!(
            "fast CDP screenshot returned no base64 data; falling back to W3C /screenshot"
        );
        return None;
    };
    match base64::engine::general_purpose::STANDARD.decode(data) {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            tracing::trace!(%error, "fast CDP screenshot base64 decode failed; falling back to W3C /screenshot");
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
}
