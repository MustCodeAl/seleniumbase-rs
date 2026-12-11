//! WebDriver BiDi event subscriptions and log/network forwarding for [`BrowserSession`].

use futures_util::StreamExt;
use serde_json::Value;
use thirtyfour::bidi::events::{
    AuthRequired, BeforeRequestSent, FetchError, LogEntryAdded, ResponseCompleted, ResponseStarted,
};
pub use thirtyfour::bidi::modules::emulation::{ForcedColorsModeTheme, GeolocationCoordinates};
use thirtyfour::bidi::modules::network::ContinueWithAuth;
pub use thirtyfour::bidi::modules::network::{
    AuthAction, AuthCredentials, InterceptGuard, InterceptPhase,
};
pub use thirtyfour::bidi::{BidiEvent, PreloadScriptId, RequestId};
use tokio::sync::mpsc::{Receiver, channel};

use super::browser_session::BrowserSession;
use crate::error::SeleniumBaseError;

/// Default capacity for asynchronous BiDi event streaming channels.
pub const DEFAULT_BIDI_BUFFER_SIZE: usize = 256;

/// A network lifecycle event received over WebDriver BiDi.
///
/// Encapsulates the various network lifecycle stages defined by the W3C WebDriver BiDi
/// specification (`network.beforeRequestSent`, `network.responseStarted`,
/// `network.responseCompleted`, `network.fetchError`, and `network.authRequired`).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum BidiNetworkEvent {
    /// Request is about to be sent (`network.beforeRequestSent`).
    BeforeRequestSent(BeforeRequestSent),
    /// Response headers have arrived (`network.responseStarted`).
    ResponseStarted(ResponseStarted),
    /// Response body has completed loading or request was cancelled (`network.responseCompleted`).
    ResponseCompleted(ResponseCompleted),
    /// Request failed before completing (`network.fetchError`).
    FetchError(FetchError),
    /// HTTP 401 or 407 authentication challenge received (`network.authRequired`).
    AuthRequired(AuthRequired),
}

impl BidiNetworkEvent {
    /// Returns the target URL of the request or response.
    #[must_use]
    pub fn url(&self) -> &str {
        match self {
            Self::BeforeRequestSent(event) => &event.request.url,
            Self::ResponseStarted(event) => &event.response.url,
            Self::ResponseCompleted(event) => &event.response.url,
            Self::FetchError(event) => &event.request.url,
            Self::AuthRequired(event) => &event.request.url,
        }
    }

    /// Returns the HTTP method of the request (`"GET"`, `"POST"`, etc.).
    #[must_use]
    pub fn method(&self) -> Option<&str> {
        match self {
            Self::BeforeRequestSent(event) => Some(&event.request.method),
            Self::ResponseStarted(event) => Some(&event.request.method),
            Self::ResponseCompleted(event) => Some(&event.request.method),
            Self::FetchError(event) => Some(&event.request.method),
            Self::AuthRequired(event) => Some(&event.request.method),
        }
    }

    /// Returns whether this network event indicates a blocked request paused by an intercept.
    #[must_use]
    pub fn is_blocked(&self) -> bool {
        match self {
            Self::BeforeRequestSent(event) => event.is_blocked,
            Self::ResponseStarted(event) => event.is_blocked,
            Self::AuthRequired(_) => true,
            Self::ResponseCompleted(_) | Self::FetchError(_) => false,
        }
    }

    /// Returns the HTTP status code for response events, or `None` for request/error events.
    #[must_use]
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::ResponseStarted(event) => Some(event.response.status),
            Self::ResponseCompleted(event) => Some(event.response.status),
            Self::BeforeRequestSent(_) | Self::FetchError(_) | Self::AuthRequired(_) => None,
        }
    }

    /// Returns the request id associated with this event.
    #[must_use]
    pub fn request_id(&self) -> &RequestId {
        match self {
            Self::BeforeRequestSent(event) => &event.request.id,
            Self::ResponseStarted(event) => &event.request.id,
            Self::ResponseCompleted(event) => &event.request.id,
            Self::FetchError(event) => &event.request.id,
            Self::AuthRequired(event) => &event.request.id,
        }
    }

    /// Returns the driver timestamp in milliseconds since the Unix epoch.
    #[must_use]
    pub fn timestamp(&self) -> u64 {
        match self {
            Self::BeforeRequestSent(event) => event.timestamp,
            Self::ResponseStarted(event) => event.timestamp,
            Self::ResponseCompleted(event) => event.timestamp,
            Self::FetchError(event) => event.timestamp,
            Self::AuthRequired(event) => event.timestamp,
        }
    }
}

impl From<BeforeRequestSent> for BidiNetworkEvent {
    fn from(event: BeforeRequestSent) -> Self {
        Self::BeforeRequestSent(event)
    }
}

impl From<ResponseStarted> for BidiNetworkEvent {
    fn from(event: ResponseStarted) -> Self {
        Self::ResponseStarted(event)
    }
}

impl From<ResponseCompleted> for BidiNetworkEvent {
    fn from(event: ResponseCompleted) -> Self {
        Self::ResponseCompleted(event)
    }
}

impl From<FetchError> for BidiNetworkEvent {
    fn from(event: FetchError) -> Self {
        Self::FetchError(event)
    }
}

impl From<AuthRequired> for BidiNetworkEvent {
    fn from(event: AuthRequired) -> Self {
        Self::AuthRequired(event)
    }
}

impl BrowserSession {
    /// Subscribes to WebDriver BiDi `log.entryAdded` events with default buffer capacity (256)
    /// and forwards all console logs and JavaScript errors to an async mpsc channel.
    ///
    /// Dropping the receiver closes the channel, which automatically terminates the background
    /// listener task and releases the BiDi wire subscription.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::BrowserSession;
    /// # async fn test(session: BrowserSession) -> Result<(), seleniumbase_rs::error::SeleniumBaseError> {
    /// let mut logs = session.bidi_listen_logs().await?;
    /// while let Ok(entry) = logs.try_recv() {
    ///     println!("[{}] {:?}", entry.level, entry.text);
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn bidi_listen_logs(&self) -> Result<Receiver<LogEntryAdded>, SeleniumBaseError> {
        self.bidi_listen_logs_with_buffer(DEFAULT_BIDI_BUFFER_SIZE)
            .await
    }

    /// Subscribes to WebDriver BiDi `log.entryAdded` events with a custom channel buffer capacity.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::BrowserSession;
    /// # async fn test(session: BrowserSession) -> Result<(), seleniumbase_rs::error::SeleniumBaseError> {
    /// let mut logs = session.bidi_listen_logs_with_buffer(512).await?;
    /// # Ok(()) }
    /// ```
    pub async fn bidi_listen_logs_with_buffer(
        &self,
        buffer: usize,
    ) -> Result<Receiver<LogEntryAdded>, SeleniumBaseError> {
        self.bidi_listen_event::<LogEntryAdded>(buffer).await
    }

    /// Subscribes to WebDriver BiDi network events with default buffer capacity (256)
    /// and forwards all request and response lifecycle events to an async mpsc channel.
    ///
    /// Subscribes to `network.beforeRequestSent`, `network.responseStarted`,
    /// `network.responseCompleted`, `network.fetchError`, and `network.authRequired`.
    /// Dropping the receiver closes the channel, which automatically terminates the
    /// background forwarder task and unsubscribes from BiDi wire events.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::BrowserSession;
    /// # async fn test(session: BrowserSession) -> Result<(), seleniumbase_rs::error::SeleniumBaseError> {
    /// let mut net = session.bidi_listen_network().await?;
    /// while let Ok(event) = net.try_recv() {
    ///     println!("{} {}", event.method().unwrap_or(""), event.url());
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn bidi_listen_network(
        &self,
    ) -> Result<Receiver<BidiNetworkEvent>, SeleniumBaseError> {
        self.bidi_listen_network_with_buffer(DEFAULT_BIDI_BUFFER_SIZE)
            .await
    }

    /// Subscribes to WebDriver BiDi network events with a custom channel buffer capacity.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    pub async fn bidi_listen_network_with_buffer(
        &self,
        buffer: usize,
    ) -> Result<Receiver<BidiNetworkEvent>, SeleniumBaseError> {
        let bidi = self.bidi().await?;

        let mut before_req = bidi.subscribe::<BeforeRequestSent>().await?;
        let mut resp_start = bidi.subscribe::<ResponseStarted>().await?;
        let mut resp_comp = bidi.subscribe::<ResponseCompleted>().await?;
        let mut fetch_err = bidi.subscribe::<FetchError>().await?;
        let mut auth_req = bidi.subscribe::<AuthRequired>().await?;

        let (tx, rx) = channel(buffer);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = tx.closed() => break,
                    Some(ev) = before_req.next() => {
                        if tx.send(BidiNetworkEvent::BeforeRequestSent(ev)).await.is_err() {
                            break;
                        }
                    }
                    Some(ev) = resp_start.next() => {
                        if tx.send(BidiNetworkEvent::ResponseStarted(ev)).await.is_err() {
                            break;
                        }
                    }
                    Some(ev) = resp_comp.next() => {
                        if tx.send(BidiNetworkEvent::ResponseCompleted(ev)).await.is_err() {
                            break;
                        }
                    }
                    Some(ev) = fetch_err.next() => {
                        if tx.send(BidiNetworkEvent::FetchError(ev)).await.is_err() {
                            break;
                        }
                    }
                    Some(ev) = auth_req.next() => {
                        if tx.send(BidiNetworkEvent::AuthRequired(ev)).await.is_err() {
                            break;
                        }
                    }
                    else => break,
                }
            }
        });

        Ok(rx)
    }

    /// Subscribes to WebDriver BiDi events of type `E` over a bounded channel.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    async fn bidi_listen_event<E>(&self, buffer: usize) -> Result<Receiver<E>, SeleniumBaseError>
    where
        E: BidiEvent + Send + 'static,
    {
        let bidi = self.bidi().await?;
        let mut stream = bidi.subscribe::<E>().await?;

        let (tx, rx) = channel(buffer);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = tx.closed() => break,
                    entry = stream.next() => {
                        match entry {
                            Some(entry) => {
                                if tx.send(entry).await.is_err() {
                                    break;
                                }
                            }
                            None => break,
                        }
                    }
                }
            }
        });

        Ok(rx)
    }

    /// Subscribes exclusively to outgoing request events (`network.beforeRequestSent`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    pub async fn bidi_listen_requests(
        &self,
    ) -> Result<Receiver<BeforeRequestSent>, SeleniumBaseError> {
        self.bidi_listen_event::<BeforeRequestSent>(DEFAULT_BIDI_BUFFER_SIZE)
            .await
    }

    /// Subscribes exclusively to completed response events (`network.responseCompleted`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    pub async fn bidi_listen_responses(
        &self,
    ) -> Result<Receiver<ResponseCompleted>, SeleniumBaseError> {
        self.bidi_listen_event::<ResponseCompleted>(DEFAULT_BIDI_BUFFER_SIZE)
            .await
    }

    /// Adds a WebDriver BiDi network interception rule to pause requests matching
    /// `phases` and optional `url_patterns`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if registering the intercept fails.
    pub async fn bidi_add_intercept(
        &self,
        phases: Vec<InterceptPhase>,
        url_patterns: Option<Vec<Value>>,
    ) -> Result<InterceptGuard, SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.network()
            .add_intercept(phases, url_patterns)
            .await
            .map_err(Into::into)
    }

    /// Continues an intercepted network request unmodified via BiDi `network.continueRequest`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if the BiDi command fails.
    pub async fn bidi_continue_request(&self, request: RequestId) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.network()
            .continue_request(request)
            .await
            .map_err(Into::into)
    }

    /// Continues an intercepted response unmodified via BiDi `network.continueResponse`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if the BiDi command fails.
    pub async fn bidi_continue_response(
        &self,
        request: RequestId,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.network()
            .continue_response(request)
            .await
            .map_err(Into::into)
    }

    /// Fails an intercepted network request via BiDi `network.failRequest`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if the BiDi command fails.
    pub async fn bidi_fail_request(&self, request: RequestId) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.network()
            .fail_request(request)
            .await
            .map_err(Into::into)
    }

    /// Installs a global BiDi preload script via `script.addPreloadScript`.
    ///
    /// `function_declaration` must be a JavaScript function expression (such as
    /// `"() => { window.__flag = true; }"`), which runs before page scripts on
    /// every subsequent document navigation across frames.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or registering the preload script fails.
    pub async fn bidi_add_preload_script(
        &self,
        function_declaration: &str,
    ) -> Result<PreloadScriptId, SeleniumBaseError> {
        let bidi = self.bidi().await?;
        let added = bidi
            .script()
            .add_preload_script(function_declaration)
            .await?;
        Ok(added.script)
    }

    /// Removes a previously installed BiDi preload script via `script.removePreloadScript`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or removing the preload script fails.
    pub async fn bidi_remove_preload_script(
        &self,
        script: PreloadScriptId,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.script()
            .remove_preload_script(script)
            .await
            .map_err(Into::into)
    }

    /// Overrides or clears the browser geolocation via BiDi `emulation.setGeolocationOverride`.
    ///
    /// Pass `Some(coordinates)` to set the override globally, or `None` to clear it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or applying the override fails.
    pub async fn bidi_set_geolocation_override(
        &self,
        coordinates: Option<GeolocationCoordinates>,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.emulation()
            .set_geolocation_override(coordinates)
            .await
            .map_err(Into::into)
    }

    /// Overrides or clears the navigator locale via BiDi `emulation.setLocaleOverride`.
    ///
    /// Pass `Some(tag)` with a BCP-47 language tag (such as `"en-GB"` or `"ja-JP"`),
    /// or `None` to clear the override.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or applying the override fails.
    pub async fn bidi_set_locale_override(
        &self,
        locale: Option<&str>,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.emulation()
            .set_locale_override(locale.map(str::to_owned))
            .await
            .map_err(Into::into)
    }

    /// Overrides or clears the CSS forced-colors theme via BiDi
    /// `emulation.setForcedColorsModeThemeOverride`.
    ///
    /// Pass `Some(theme)` (`Light` or `Dark`) to set the override globally, or `None` to clear it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or applying the override fails.
    pub async fn bidi_set_forced_colors_mode_theme_override(
        &self,
        theme: Option<ForcedColorsModeTheme>,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.emulation()
            .set_forced_colors_mode_theme_override(theme)
            .await
            .map_err(Into::into)
    }

    /// Continues an authentication-blocked request (`network.authRequired`) via BiDi
    /// `network.continueWithAuth`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or sending the auth response fails.
    pub async fn bidi_continue_with_auth(
        &self,
        request: RequestId,
        action: AuthAction,
    ) -> Result<(), SeleniumBaseError> {
        let bidi = self.bidi().await?;
        bidi.send(ContinueWithAuth { request, action }).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;
    use serde_json::json;
    use thirtyfour::bidi::modules::log::LogLevel;

    #[test]
    fn bidi_log_entry_deserialization() {
        let raw = json!({
            "type": "console",
            "level": "info",
            "source": { "realm": "r-1" },
            "text": "BiDi log message",
            "timestamp": 1_700_000_000_123_u64,
        });

        let entry: LogEntryAdded = serde_json::from_value(raw).expect("deserializes log entry");
        assert_eq!(entry.entry_type, "console");
        assert!(matches!(entry.level, LogLevel::Info));
        assert_eq!(entry.text.as_deref(), Some("BiDi log message"));
        assert_eq!(entry.timestamp, 1_700_000_000_123);
    }

    #[test]
    fn bidi_network_event_accessors_and_conversions() {
        let raw_req = json!({
            "context": "ctx-1",
            "request": {
                "request": "req-101",
                "url": "https://example.com/api/data",
                "method": "POST",
                "headers": [],
                "cookies": [],
            },
            "timestamp": 1_700_000_000_500_u64,
            "isBlocked": true,
            "intercepts": ["int-1"],
        });
        let req: BeforeRequestSent =
            serde_json::from_value(raw_req).expect("deserializes BeforeRequestSent");
        let ev: BidiNetworkEvent = req.into();
        assert_eq!(ev.url(), "https://example.com/api/data");
        assert_eq!(ev.method(), Some("POST"));
        assert!(ev.is_blocked());
        assert_eq!(ev.status(), None);
        assert_eq!(&ev.request_id().0, "req-101");
        assert_eq!(ev.timestamp(), 1_700_000_000_500);

        let raw_resp = json!({
            "context": "ctx-1",
            "request": {
                "request": "req-102",
                "url": "https://example.com/home",
                "method": "GET",
                "headers": [],
                "cookies": [],
            },
            "response": {
                "url": "https://example.com/home",
                "status": 200,
                "statusText": "OK",
                "headers": [],
            },
            "timestamp": 1_700_000_000_600_u64,
        });
        let resp: ResponseCompleted =
            serde_json::from_value(raw_resp).expect("deserializes ResponseCompleted");
        let ev: BidiNetworkEvent = resp.into();
        assert_eq!(ev.url(), "https://example.com/home");
        assert_eq!(ev.method(), Some("GET"));
        assert!(!ev.is_blocked());
        assert_eq!(ev.status(), Some(200));
        assert_eq!(&ev.request_id().0, "req-102");
        assert_eq!(ev.timestamp(), 1_700_000_000_600);

        let raw_err = json!({
            "context": "ctx-1",
            "request": {
                "request": "req-103",
                "url": "https://example.com/fail",
                "method": "GET",
                "headers": [],
                "cookies": [],
            },
            "timestamp": 1_700_000_000_700_u64,
            "errorText": "net::ERR_CONNECTION_REFUSED",
        });
        let err: FetchError = serde_json::from_value(raw_err).expect("deserializes FetchError");
        let ev: BidiNetworkEvent = err.into();
        assert_eq!(ev.url(), "https://example.com/fail");
        assert_eq!(ev.method(), Some("GET"));
        assert!(!ev.is_blocked());
        assert_eq!(ev.status(), None);
        assert_eq!(&ev.request_id().0, "req-103");
        assert_eq!(ev.timestamp(), 1_700_000_000_700);
    }

    #[tokio::test]
    async fn channel_dispatch_and_receiver_lifecycle() {
        let (tx, mut rx) = channel::<BidiNetworkEvent>(DEFAULT_BIDI_BUFFER_SIZE);

        let raw_resp = json!({
            "context": "ctx-1",
            "request": {
                "request": "req-1",
                "url": "https://example.com/test",
                "method": "GET",
                "headers": [],
                "cookies": [],
            },
            "response": {
                "url": "https://example.com/test",
                "status": 204,
                "statusText": "No Content",
                "headers": [],
            },
            "timestamp": 1_700_000_000_800_u64,
        });
        let resp: ResponseCompleted = serde_json::from_value(raw_resp).unwrap();
        tx.send(resp.into()).await.expect("channel send succeeds");

        let received = rx.recv().await.expect("receives event");
        assert_eq!(received.url(), "https://example.com/test");
        assert_eq!(received.status(), Some(204));

        // Dropping receiver signals closed to sender
        drop(rx);
        tx.closed().await;
        assert!(tx.is_closed());
    }

    #[tokio::test]
    async fn disconnected_session_returns_session_not_started() {
        let session = BrowserSession::disconnected();

        assert!(matches!(
            session
                .bidi_listen_logs()
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_listen_network()
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_listen_requests()
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_listen_responses()
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_add_intercept(vec![], None)
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_continue_request(RequestId::from("r1".to_string()))
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_continue_response(RequestId::from("r1".to_string()))
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_fail_request(RequestId::from("r1".to_string()))
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_add_preload_script("() => {}")
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_remove_preload_script(PreloadScriptId::from("preload-1".to_string()))
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_set_geolocation_override(None)
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_set_locale_override(Some("en-US"))
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_set_forced_colors_mode_theme_override(Some(ForcedColorsModeTheme::Dark))
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
        assert!(matches!(
            session
                .bidi_continue_with_auth(RequestId::from("r1".to_string()), AuthAction::Cancel,)
                .await
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
    }

    #[tokio::test]
    async fn bidi_preload_emulation_and_auth_commands_send_expected_wire_frames() {
        use crate::base::config::{Browser, BrowserConfig};
        use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};

        let bidi_server = MockBidiServer::start(|command| match command.method.as_str() {
            "script.addPreloadScript" => Ok(json!({ "script": "preload-42" })),
            _ => Ok(json!({})),
        })
        .await;
        let driver = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
            |_| Reply::Value(Value::Null),
        );
        let mut config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(driver.url())
            .bidi(true)
            .build()
            .expect("valid firefox config");
        config.session.auto_start_driver = false;

        let mut session = BrowserSession::connect(config)
            .await
            .expect("connects to mock WebDriver");

        let script_id = session
            .bidi_add_preload_script("() => { window.__sbrs = 1; }")
            .await
            .expect("add preload script");
        assert_eq!(script_id.as_str(), "preload-42");

        session
            .bidi_remove_preload_script(script_id)
            .await
            .expect("remove preload script");

        session
            .bidi_set_geolocation_override(Some(GeolocationCoordinates {
                latitude: 35.68,
                longitude: 139.76,
                accuracy: Some(25.0),
                altitude: None,
                altitude_accuracy: None,
                heading: None,
                speed: None,
            }))
            .await
            .expect("set geolocation override");
        session
            .bidi_set_geolocation_override(None)
            .await
            .expect("clear geolocation override");

        session
            .bidi_set_locale_override(Some("ja-JP"))
            .await
            .expect("set locale override");
        session
            .bidi_set_locale_override(None)
            .await
            .expect("clear locale override");

        session
            .bidi_set_forced_colors_mode_theme_override(Some(ForcedColorsModeTheme::Dark))
            .await
            .expect("set forced colors override");
        session
            .bidi_set_forced_colors_mode_theme_override(None)
            .await
            .expect("clear forced colors override");

        session
            .bidi_continue_with_auth(
                RequestId::from("req-407".to_string()),
                AuthAction::ProvideCredentials {
                    credentials: AuthCredentials::basic("proxy-user", "proxy-token"),
                },
            )
            .await
            .expect("continue with auth credentials");
        session
            .bidi_continue_with_auth(RequestId::from("req-408".to_string()), AuthAction::Cancel)
            .await
            .expect("continue with auth cancel");

        let commands = bidi_server.commands();
        assert!(commands[0].id >= 1 && commands[1].id > commands[0].id);
        let methods: Vec<&str> = commands.iter().map(|cmd| cmd.method.as_str()).collect();
        assert_eq!(
            methods,
            [
                "script.addPreloadScript",
                "script.removePreloadScript",
                "emulation.setGeolocationOverride",
                "emulation.setGeolocationOverride",
                "emulation.setLocaleOverride",
                "emulation.setLocaleOverride",
                "emulation.setForcedColorsModeThemeOverride",
                "emulation.setForcedColorsModeThemeOverride",
                "network.continueWithAuth",
                "network.continueWithAuth",
            ]
        );
        assert_eq!(
            commands[0].params,
            json!({ "functionDeclaration": "() => { window.__sbrs = 1; }" })
        );
        assert_eq!(commands[1].params, json!({ "script": "preload-42" }));
        assert_eq!(
            commands[2].params,
            json!({ "coordinates": { "latitude": 35.68, "longitude": 139.76, "accuracy": 25.0 } })
        );
        assert_eq!(commands[3].params, json!({}));
        assert_eq!(commands[4].params, json!({ "locale": "ja-JP" }));
        assert_eq!(commands[5].params, json!({ "locale": null }));
        assert_eq!(commands[6].params, json!({ "theme": "dark" }));
        assert_eq!(commands[7].params, json!({ "theme": null }));
        assert_eq!(
            commands[8].params,
            serde_json::to_value(ContinueWithAuth {
                request: RequestId::from("req-407".to_string()),
                action: AuthAction::ProvideCredentials {
                    credentials: AuthCredentials::basic("proxy-user", "proxy-token"),
                },
            })
            .expect("serializes ContinueWithAuth")
        );
        assert_eq!(
            commands[9].params,
            json!({ "request": "req-408", "action": "cancel" })
        );

        session.quit().await.expect("quits mock session");
    }

    #[tokio::test]
    async fn bidi_command_error_surfaces_as_typed_webdriver_error() {
        use crate::base::config::{Browser, BrowserConfig};
        use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};

        let bidi_server = MockBidiServer::start(|_| {
            Err((
                "unsupported operation",
                "forced colors override unsupported",
            ))
        })
        .await;
        let driver = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
            |_| Reply::Value(Value::Null),
        );
        let mut config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(driver.url())
            .bidi(true)
            .build()
            .expect("valid firefox config");
        config.session.auto_start_driver = false;

        let mut session = BrowserSession::connect(config)
            .await
            .expect("connects to mock WebDriver");

        let error = session
            .bidi_set_forced_colors_mode_theme_override(Some(ForcedColorsModeTheme::Light))
            .await
            .expect_err("server error must propagate");
        assert!(
            matches!(error.kind(), ErrorKind::WebDriver(_)),
            "expected typed WebDriver error, got {error:?}"
        );

        session.quit().await.expect("quits mock session");
    }
}
