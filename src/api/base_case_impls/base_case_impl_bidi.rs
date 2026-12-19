// WebDriver BiDi event subscriptions and log/network forwarding for `BaseCase`.
// Included in `base_case.rs`.

use crate::browser::session::{
    AuthAction, BidiNetworkEvent, ForcedColorsModeTheme, GeolocationCoordinates, InterceptGuard,
    InterceptPhase, PreloadScriptId, RequestId,
};
use thirtyfour::bidi::events::{BeforeRequestSent, LogEntryAdded, ResponseCompleted};
use tokio::sync::mpsc::Receiver;

impl BaseCase {
    /// Subscribes to WebDriver BiDi `log.entryAdded` events with default buffer capacity (256)
    /// and forwards all console logs and JavaScript errors to an async mpsc channel.
    ///
    /// Dropping the receiver closes the channel, which automatically terminates the background
    /// listener task and releases the BiDi wire subscription.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::BaseCase;
    ///
    /// # async fn demo(mut sb: BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let mut logs = sb.bidi_listen_logs().await?;
    /// sb.open("https://example.com").await?;
    /// while let Ok(entry) = logs.try_recv() {
    ///     println!("[{:?}] {:?}", entry.level, entry.text);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn bidi_listen_logs(
        &self,
    ) -> Result<Receiver<LogEntryAdded>, SeleniumBaseError> {
        self.session.bidi_listen_logs().await
    }

    /// Subscribes to WebDriver BiDi `log.entryAdded` events with a custom channel buffer capacity.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::BaseCase;
    ///
    /// # async fn demo(sb: BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let mut logs = sb.bidi_listen_logs_with_buffer(512).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn bidi_listen_logs_with_buffer(
        &self,
        buffer: usize,
    ) -> Result<Receiver<LogEntryAdded>, SeleniumBaseError> {
        self.session.bidi_listen_logs_with_buffer(buffer).await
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
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::BaseCase;
    ///
    /// # async fn demo(mut sb: BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let mut net = sb.bidi_listen_network().await?;
    /// sb.open("https://example.com").await?;
    /// while let Ok(event) = net.try_recv() {
    ///     println!("{} {}", event.method().unwrap_or(""), event.url());
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn bidi_listen_network(
        &self,
    ) -> Result<Receiver<BidiNetworkEvent>, SeleniumBaseError> {
        self.session.bidi_listen_network().await
    }

    /// Subscribes to WebDriver BiDi network events with a custom channel buffer capacity.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    pub async fn bidi_listen_network_with_buffer(
        &self,
        buffer: usize,
    ) -> Result<Receiver<BidiNetworkEvent>, SeleniumBaseError> {
        self.session.bidi_listen_network_with_buffer(buffer).await
    }

    /// Subscribes exclusively to outgoing request events (`network.beforeRequestSent`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    pub async fn bidi_listen_requests(
        &self,
    ) -> Result<Receiver<BeforeRequestSent>, SeleniumBaseError> {
        self.session.bidi_listen_requests().await
    }

    /// Subscribes exclusively to completed response events (`network.responseCompleted`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or subscribing fails.
    pub async fn bidi_listen_responses(
        &self,
    ) -> Result<Receiver<ResponseCompleted>, SeleniumBaseError> {
        self.session.bidi_listen_responses().await
    }

    /// Adds a WebDriver BiDi network interception rule to pause requests matching
    /// `phases` and optional `url_patterns`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if registering the intercept fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::BaseCase;
    /// use thirtyfour::bidi::modules::network::InterceptPhase;
    ///
    /// # async fn demo(sb: BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let intercept = sb.bidi_add_intercept(
    ///     vec![InterceptPhase::BeforeRequestSent],
    ///     None,
    /// ).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn bidi_add_intercept(
        &self,
        phases: Vec<InterceptPhase>,
        url_patterns: Option<Vec<serde_json::Value>>,
    ) -> Result<InterceptGuard, SeleniumBaseError> {
        self.session.bidi_add_intercept(phases, url_patterns).await
    }

    /// Continues an intercepted network request unmodified via BiDi `network.continueRequest`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if the BiDi command fails.
    pub async fn bidi_continue_request(
        &self,
        request: RequestId,
    ) -> Result<(), SeleniumBaseError> {
        self.session.bidi_continue_request(request).await
    }

    /// Continues an intercepted response unmodified via BiDi `network.continueResponse`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if the BiDi command fails.
    pub async fn bidi_continue_response(
        &self,
        request: RequestId,
    ) -> Result<(), SeleniumBaseError> {
        self.session.bidi_continue_response(request).await
    }

    /// Fails an intercepted network request via BiDi `network.failRequest`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if the BiDi command fails.
    pub async fn bidi_fail_request(
        &self,
        request: RequestId,
    ) -> Result<(), SeleniumBaseError> {
        self.session.bidi_fail_request(request).await
    }

    /// Installs a global BiDi preload script via `script.addPreloadScript`.
    ///
    /// `function_declaration` must be a JavaScript function expression (such as
    /// `"() => { window.__flag = true; }"`), which runs before page scripts on
    /// every subsequent document navigation across frames.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or registering the preload script fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::BaseCase;
    ///
    /// # async fn demo(sb: BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let script_id = sb
    ///     .bidi_add_preload_script("() => { window.__preloaded = true; }")
    ///     .await?;
    /// sb.bidi_remove_preload_script(script_id).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn bidi_add_preload_script(
        &self,
        function_declaration: &str,
    ) -> Result<PreloadScriptId, SeleniumBaseError> {
        self.session
            .bidi_add_preload_script(function_declaration)
            .await
    }

    /// Removes a previously installed BiDi preload script via `script.removePreloadScript`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or removing the preload script fails.
    pub async fn bidi_remove_preload_script(
        &self,
        script: PreloadScriptId,
    ) -> Result<(), SeleniumBaseError> {
        self.session.bidi_remove_preload_script(script).await
    }

    /// Overrides or clears the browser geolocation via BiDi `emulation.setGeolocationOverride`.
    ///
    /// Pass `Some(coordinates)` to set the override globally, or `None` to clear it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or applying the override fails.
    pub async fn bidi_set_geolocation_override(
        &self,
        coordinates: Option<GeolocationCoordinates>,
    ) -> Result<(), SeleniumBaseError> {
        self.session.bidi_set_geolocation_override(coordinates).await
    }

    /// Overrides or clears the navigator locale via BiDi `emulation.setLocaleOverride`.
    ///
    /// Pass `Some(tag)` with a BCP-47 language tag (such as `"en-GB"`), or `None` to clear.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or applying the override fails.
    pub async fn bidi_set_locale_override(
        &self,
        locale: Option<&str>,
    ) -> Result<(), SeleniumBaseError> {
        self.session.bidi_set_locale_override(locale).await
    }

    /// Overrides or clears the CSS forced-colors theme via BiDi
    /// `emulation.setForcedColorsModeThemeOverride`.
    ///
    /// Pass `Some(theme)` (`Light` or `Dark`) to set the override globally, or `None` to clear.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or applying the override fails.
    pub async fn bidi_set_forced_colors_mode_theme_override(
        &self,
        theme: Option<ForcedColorsModeTheme>,
    ) -> Result<(), SeleniumBaseError> {
        self.session
            .bidi_set_forced_colors_mode_theme_override(theme)
            .await
    }

    /// Continues an authentication-blocked request (`network.authRequired`) via BiDi
    /// `network.continueWithAuth`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or sending the auth response fails.
    pub async fn bidi_continue_with_auth(
        &self,
        request: RequestId,
        action: AuthAction,
    ) -> Result<(), SeleniumBaseError> {
        self.session.bidi_continue_with_auth(request, action).await
    }

    /// Applies the WebDriver BiDi-compatible portions of a reusable
    /// [`BrowserPolicy`](crate::sb_cdp::BrowserPolicy) (`init_scripts` and
    /// `shield_webrtc`) via `script.addPreloadScript`, returning the installed
    /// preload script ids so they can be removed with
    /// [`bidi_remove_preload_script`](Self::bidi_remove_preload_script).
    ///
    /// For full request interception rule execution across Firefox, Chrome,
    /// and Edge, use `sb_cdp::Browser::apply_policy` (Chromium/CDP) or
    /// `firefox_bidi::FirefoxBidiBrowser::apply_policy` (driverless Firefox BiDi).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active.
    /// Returns [`SeleniumBaseError`] if establishing BiDi or registering scripts fails.
    pub async fn bidi_apply_policy(
        &self,
        policy: &crate::sb_cdp::BrowserPolicy,
    ) -> Result<Vec<PreloadScriptId>, SeleniumBaseError> {
        let mut ids = Vec::new();
        for script in &policy.init_scripts {
            let wrapped = format!("() => {{\n{script}\n}}");
            ids.push(self.bidi_add_preload_script(&wrapped).await?);
        }
        if policy.shield_webrtc {
            let wrapped = format!("() => {{\n{}\n}}", crate::sb_cdp::types::RELAY_ONLY_SHIM);
            ids.push(self.bidi_add_preload_script(&wrapped).await?);
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod bidi_base_case_tests {
    use super::*;
    use crate::base::config::BrowserConfig;

    #[tokio::test]
    async fn base_case_without_session_returns_session_not_started() {
        let sb = BaseCase::without_session(BrowserConfig::default());

        assert!(matches!(sb.bidi_listen_logs().await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::SessionNotStarted) ));
        assert!(matches!(sb.bidi_listen_network().await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::SessionNotStarted) ));
        assert!(matches!(sb.bidi_listen_requests().await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::SessionNotStarted) ));
        assert!(matches!(sb.bidi_listen_responses().await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::SessionNotStarted) ));
        assert!(matches!(sb.bidi_add_intercept(vec![], None).await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::SessionNotStarted) ));
        assert!(matches!(sb.bidi_continue_request(RequestId::from("req-1".to_string()))
            .await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::SessionNotStarted) ));
        assert!(matches!(sb.bidi_continue_response(RequestId::from("req-1".to_string()))
            .await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::SessionNotStarted) ));
        assert!(matches!(sb.bidi_fail_request(RequestId::from("req-1".to_string()))
            .await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::SessionNotStarted) ));
        assert!(matches!(sb.bidi_add_preload_script("() => {}")
            .await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::SessionNotStarted) ));
        assert!(matches!(sb.bidi_remove_preload_script(PreloadScriptId::from("preload-1".to_string()))
            .await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::SessionNotStarted) ));
        assert!(matches!(sb.bidi_set_geolocation_override(None)
            .await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::SessionNotStarted) ));
        assert!(matches!(sb.bidi_set_locale_override(Some("en-US"))
            .await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::SessionNotStarted) ));
        assert!(matches!(sb.bidi_set_forced_colors_mode_theme_override(Some(ForcedColorsModeTheme::Dark))
            .await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::SessionNotStarted) ));
        assert!(matches!(sb.bidi_continue_with_auth(RequestId::from("req-1".to_string()), AuthAction::Default)
            .await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::SessionNotStarted) ));
    }

    #[tokio::test]
    async fn base_case_bidi_preload_emulation_and_auth_round_trip() {
        use crate::base::config::Browser;
        use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};
        use crate::browser::session::AuthCredentials;
        use serde_json::json;

        let bidi_server = MockBidiServer::start(|command| match command.method.as_str() {
            "script.addPreloadScript" => Ok(json!({ "script": "preload-bc" })),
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

        let mut sb = BaseCase::new(config).await.expect("connects mock BaseCase");
        let script_id = sb
            .bidi_add_preload_script("() => { window.__bc = true; }")
            .await
            .expect("add preload script");
        assert_eq!(script_id.as_str(), "preload-bc");
        sb.bidi_remove_preload_script(script_id)
            .await
            .expect("remove preload script");
        sb.bidi_set_geolocation_override(Some(GeolocationCoordinates {
            latitude: 51.5,
            longitude: -0.12,
            accuracy: None,
            altitude: None,
            altitude_accuracy: None,
            heading: None,
            speed: None,
        }))
        .await
        .expect("set geolocation");
        sb.bidi_set_locale_override(Some("en-GB"))
            .await
            .expect("set locale");
        sb.bidi_set_forced_colors_mode_theme_override(Some(ForcedColorsModeTheme::Light))
            .await
            .expect("set forced colors");
        sb.bidi_continue_with_auth(
            RequestId::from("req-1".to_string()),
            AuthAction::ProvideCredentials {
                credentials: AuthCredentials::basic("mock-user", "mock-token"),
            },
        )
        .await
        .expect("continue with auth");

        let methods: Vec<String> = bidi_server
            .commands()
            .into_iter()
            .map(|command| command.method)
            .collect();
        assert_eq!(
            methods,
            [
                "script.addPreloadScript",
                "script.removePreloadScript",
                "emulation.setGeolocationOverride",
                "emulation.setLocaleOverride",
                "emulation.setForcedColorsModeThemeOverride",
                "network.continueWithAuth",
            ]
        );
        sb.quit().await.expect("quits mock BaseCase");
    }
}
