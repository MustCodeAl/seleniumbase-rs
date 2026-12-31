// Browser / driver introspection helpers.

/// The `Name/version` token a `User-Agent` string gives for its browser, such
/// as `Chrome/139.0.7258.66`.
///
/// Edge is tried first because its user agent also says `Chrome/`.
fn product_from_user_agent(user_agent: &str) -> Option<String> {
    ["Edg/", "Firefox/", "Chrome/"].iter().find_map(|name| {
        let start = user_agent.find(name)?;
        let token = user_agent[start..].split_whitespace().next()?;
        (token.len() > name.len()).then(|| token.to_owned())
    })
}

/// Derives a `Name/version` product string from WebDriver `capabilities`
/// (`browserName` + `browserVersion`) when CDP and `User-Agent` do not yield one.
fn product_from_capabilities(capabilities: &Value) -> Option<String> {
    let name = capabilities["browserName"].as_str()?.trim();
    let version = capabilities["browserVersion"].as_str()?.trim();
    if name.is_empty() || version.is_empty() {
        return None;
    }
    let display = if name.eq_ignore_ascii_case("safari") {
        "Safari"
    } else if name.eq_ignore_ascii_case("firefox") {
        "Firefox"
    } else {
        name
    };
    Some(format!("{display}/{version}"))
}

/// The driver version in a session's capabilities, if it reports one.
///
/// ChromeDriver reports `chrome.chromedriverVersion` and Edge's driver
/// `msedge.msedgedriverVersion`, each as `152.0.7977.64 (commit hash)`; the
/// number before the first space is returned.
fn driver_version_from_capabilities(capabilities: &Value) -> Option<String> {
    [
        ("chrome", "chromedriverVersion"),
        ("msedge", "msedgedriverVersion"),
    ]
    .iter()
    .find_map(|(vendor, key)| capabilities.get(vendor)?.get(key)?.as_str())
    .and_then(|version| version.split_whitespace().next())
    .map(str::to_owned)
}

/// Whether `url` is one SeleniumBase's `is_valid_url` accepts: an `http` or
/// `https` URL with a host name, `localhost` or an IPv4 address (and an
/// optional port and path), or one of the browser schemes `about:`, `blob:`,
/// `chrome:`, `data:`, `edge:` and `file:`.
#[expect(
    clippy::expect_used,
    reason = "a constant pattern: a bad one is a bug, not an input error"
)]
fn is_valid_url_text(url: &str) -> bool {
    // Python's pattern from `page_utils.is_valid_url`, case-insensitive.
    static HTTP_URL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let http_url = HTTP_URL.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)^https?://",
            r"(?:(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+(?:[a-z]{2,6}\.?|[a-z0-9-]{2,}\.?)",
            r"|localhost",
            r"|[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3})",
            r"(?::[0-9]+)?",
            r"(?:/?|[/?]\S+)$",
        ))
        .expect("the URL pattern is valid")
    });
    http_url.is_match(url)
        || ["about:", "blob:", "chrome:", "data:", "edge:", "file:"]
            .iter()
            .any(|scheme| url.starts_with(scheme))
}

/// The version number in a browser product string: `126.0.6478.126` for
/// `Chrome/126.0.6478.126`. A string with no `/` is returned as it is.
fn version_number(product: &str) -> String {
    product.rsplit('/').next().unwrap_or(product).to_owned()
}

/// The first component of a dotted version: `126` for `126.0.6478.126`.
fn major_version(version: &str) -> String {
    version.split('.').next().unwrap_or(version).to_owned()
}

impl BaseCase {
    /// Returns true if the configured browser is Chromium-based.
    #[must_use]
    pub fn is_chromium(&self) -> bool {
        self.config.browser.kind.is_chromium_based()
    }

    /// Whether the session is configured to run without a visible browser window.
    #[must_use]
    pub fn is_headless(&self) -> bool {
        self.config.browser.headless
            || self.config.browser.kind == crate::base::config::Browser::ChromeHeadlessShell
    }

    /// Whether the session is configured to run with a visible browser window.
    #[must_use]
    pub fn is_headed(&self) -> bool {
        !self.is_headless()
    }

    /// Returns the Python SeleniumBase browser identifier (`"chrome"`, `"firefox"`, `"safari"`, etc.).
    #[must_use]
    pub fn browser_name(&self) -> &'static str {
        self.config.browser.kind.as_str()
    }

    /// Whether Recorder Mode is active for this session.
    #[must_use]
    pub fn is_recorder_mode(&self) -> bool {
        self.recorder_mode()
    }

    /// Whether browser session reuse (`--reuse-session`) is enabled for this session.
    #[must_use]
    pub fn is_reuse_session(&self) -> bool {
        self.config.session.reuse
    }

    /// Whether the session can run DevTools Protocol commands.
    /// Corresponds to Python's `driver.is_cdp_mode_active()`.
    ///
    /// True for a session started in [`DriverMode::Cdp`](crate::DriverMode::Cdp)
    /// or [`DriverMode::Uc`](crate::DriverMode::Uc), which are the two that get
    /// a CDP client. Python reports true only after
    /// `activate_cdp_mode()`, once the browser is driven without a driver; this
    /// crate keeps that for the pure CDP engine in [`crate::sb_cdp`], where every
    /// session is in CDP mode.
    #[must_use]
    pub fn is_cdp_mode_active(&self) -> bool {
        self.config.is_cdp_enabled()
    }

    /// Whether the session runs in undetected (UC) mode.
    /// Corresponds to Python's `driver.is_uc_mode_active()`.
    #[must_use]
    pub fn is_uc_mode_active(&self) -> bool {
        self.config.is_uc_enabled()
    }

    /// Returns true if the WebDriver session is still responsive.
    pub async fn is_connected(&self) -> bool {
        self.execute_script("return document.readyState;")
            .await
            .is_ok()
    }

    /// Returns true if `url` is one Python SeleniumBase's `is_valid_url`
    /// accepts: `http(s)://` with a host name, `localhost` or an IPv4 address,
    /// or an `about:`, `blob:`, `chrome:`, `data:`, `edge:` or `file:` URL.
    /// `mailto:`, `javascript:` and a bare `host:port` are not valid.
    pub fn is_valid_url(&self, url: &str) -> bool {
        is_valid_url_text(url)
    }

    /// Returns browser version information via CDP `Browser.getVersion`.
    async fn browser_version_info(&self) -> Result<serde_json::Value, SeleniumBaseError> {
        self.session
            .execute_cdp_with_params("Browser.getVersion", serde_json::json!({}))
            .await
    }

    /// Returns the browser product string (e.g. "Chrome/126.0.0").
    ///
    /// The browser is asked over CDP. A session without CDP (a Firefox session,
    /// or a Chrome one started without it) falls back to the version in the
    /// browser's user agent.
    ///
    /// # Errors
    ///
    /// Returns the CDP error if neither source gives a version, rather than an
    /// empty or made-up string.
    pub async fn browser_version(&self) -> Result<String, SeleniumBaseError> {
        let cdp_error =
            if self.session.pure_cdp_page().is_some() || self.session.has_devtools_channel() {
                match self.browser_version_info().await {
                    Ok(info) => {
                        return info["product"].as_str().map(str::to_owned).ok_or_else(|| {
                            SeleniumBaseError::unsupported(
                                "Browser.getVersion reported no product".to_owned(),
                            )
                        });
                    }
                    Err(error) => Some(error),
                }
            } else {
                None
            };
        if let Ok(user_agent) = self.user_agent().await
            && let Some(product) = product_from_user_agent(&user_agent)
        {
            return Ok(product);
        }
        if let Ok(driver) = self.session.webdriver()
            && let Ok(caps) = serde_json::to_value(driver.handle().capabilities())
            && let Some(product) = product_from_capabilities(&caps)
        {
            return Ok(product);
        }
        Err(cdp_error.unwrap_or_else(|| {
            SeleniumBaseError::unsupported(
                "browser version could not be determined from user agent or capabilities"
                    .to_owned(),
            )
        }))
    }

    /// The browser's version number, such as `126.0.6478.126`, without the
    /// product name that [`browser_version`](Self::browser_version)
    /// keeps. Corresponds to Python's `get_chrome_version`.
    ///
    /// # Errors
    ///
    /// See [`browser_version`](Self::browser_version).
    pub async fn chrome_version(&self) -> Result<String, SeleniumBaseError> {
        self.browser_version()
            .await
            .map(|product| version_number(&product))
    }

    /// The browser's major version, such as `126`. Corresponds to Python's
    /// `get_chromium_version`.
    ///
    /// # Errors
    ///
    /// See [`browser_version`](Self::browser_version).
    pub async fn chromium_version(&self) -> Result<String, SeleniumBaseError> {
        self.chrome_version()
            .await
            .map(|version| major_version(&version))
    }

    /// Returns the version of the driver this session is running on, such as
    /// `152.0.7977.64`.
    ///
    /// The version comes from the capabilities the driver returned when it
    /// created the session, so it is the version of the driver actually in use,
    /// not of whatever `chromedriver` is first on the `PATH`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] if the session reports no
    /// driver version, as a Firefox session does not.
    pub fn chromedriver_version(&self) -> Result<String, SeleniumBaseError> {
        if self.session.pure_cdp_page().is_some() {
            return Err(SeleniumBaseError::unsupported(
                "chromedriver_version: a direct CDP attachment runs no driver to report a \
             version; ask the browser with browser_version() or chrome_version()"
                    .to_owned(),
            ));
        }

        let capabilities = serde_json::to_value(self.session.webdriver()?.capabilities())?;
        driver_version_from_capabilities(&capabilities).ok_or_else(|| {
            SeleniumBaseError::unsupported(
                "this session's driver did not report a version".to_owned(),
            )
        })
    }

    /// Alias for `chromedriver_version`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`chromedriver_version`](Self::chromedriver_version).
    pub fn chromium_driver_version(&self) -> Result<String, SeleniumBaseError> {
        self.chromedriver_version()
    }

    /// Returns true if the browser reports an online network state.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if evaluating the script fails.
    pub async fn is_online(&self) -> Result<bool, SeleniumBaseError> {
        match self.execute_script("return navigator.onLine;").await? {
            Value::Bool(v) => Ok(v),
            _ => Ok(false),
        }
    }

    /// Installs a JavaScript init script evaluated before page scripts on every
    /// subsequent document navigation, returning the driver-assigned script
    /// identifier.
    ///
    /// - **Pure CDP** (`cdp_url` / `cdp_discovery` / `attach_page`): calls
    ///   `Page::add_init_script` (`Page.addScriptToEvaluateOnNewDocument`).
    /// - **Chromium WebDriver** (Chrome / Edge in any `DriverMode`): sends
    ///   `Page.addScriptToEvaluateOnNewDocument`.
    /// - **WebDriver BiDi** (e.g. Firefox with `bidi = true`): registers a
    ///   `script.addPreloadScript` preload script.
    /// - **Safari / non-BiDi non-Chromium drivers**: unsupported.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] on drivers without CDP or WebDriver BiDi
    /// preload script support (such as Safari or classic non-BiDi Firefox), or
    /// [`ErrorKind::CdpDriver`] / [`ErrorKind::WebDriver`] if registration fails.
    pub async fn add_init_script(&self, script: &str) -> Result<String, SeleniumBaseError> {
        if let Some(page) = self.session.pure_cdp_page() {
            let id = page.add_init_script(script).await?;
            return Ok(id.as_str().to_owned());
        }
        if self.session.has_devtools_channel() {
            let params = serde_json::json!({ "source": script });
            let response = if self.is_cdp_mode_active() {
                self.session
                    .execute_cdp_with_params("Page.addScriptToEvaluateOnNewDocument", params)
                    .await?
            } else {
                self.session
                    .chromium_devtools("adding an init script")?
                    .execute("Page.addScriptToEvaluateOnNewDocument", params)
                    .await?
            };
            return response["identifier"]
                .as_str()
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| {
                    SeleniumBaseError::cdp_driver(
                        "Page.addScriptToEvaluateOnNewDocument returned no identifier".to_owned(),
                    )
                });
        }
        if self.session.has_bidi_endpoint() {
            let function_declaration = format!("function() {{\n{script}\n}}");
            let id = self
                .session
                .bidi_add_preload_script(&function_declaration)
                .await?;
            return Ok(id.as_str().to_owned());
        }
        let _driver = self.session.webdriver()?;
        Err(SeleniumBaseError::unsupported(
            "pre-document init scripts require Chromium CDP or WebDriver BiDi; Safari and classic non-BiDi WebDriver sessions do not support them".to_owned(),
        ))
    }

    /// Evaluates JavaScript on the active page and deserializes the JSON result into `T`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::WebDriver`] / [`ErrorKind::CdpDriver`] if script evaluation fails, or
    /// [`ErrorKind::Json`] if the result cannot be deserialized as `T`.
    pub async fn evaluate_as<T: serde::de::DeserializeOwned>(
        &self,
        script: &str,
    ) -> Result<T, SeleniumBaseError> {
        let value = self.execute_script(script).await?;
        Ok(serde_json::from_value(value)?)
    }

    async fn execute_devtools_command(
        &self,
        method: &str,
        params: serde_json::Value,
        context: &'static str,
    ) -> Result<(), SeleniumBaseError> {
        if self.is_cdp_mode_active() {
            self.session.execute_cdp_with_params(method, params).await?;
        } else {
            self.session
                .chromium_devtools(context)?
                .execute(method, params)
                .await?;
        }
        Ok(())
    }

    async fn active_bidi_origin(&self) -> Result<String, SeleniumBaseError> {
        let origin_val = self
            .execute_script("return window.location.origin;")
            .await?;
        origin_val
            .as_str()
            .filter(|s| !s.is_empty() && *s != "null")
            .map(str::to_owned)
            .ok_or_else(|| {
                SeleniumBaseError::unsupported(
                    "Firefox BiDi permissions require a page with a non-opaque origin".to_owned(),
                )
            })
    }

    /// Emulates CSS `prefers-color-scheme` on the active session.
    ///
    /// - **Pure CDP**: calls `Emulation::color_scheme`.
    /// - **Chromium WebDriver**: sends `Emulation.setEmulatedMedia`.
    /// - **WebDriver BiDi**: installs a tracked `matchMedia` preload script via
    ///   [`emulate_media`](Self::emulate_media).
    /// - **Safari / non-BiDi non-Chromium drivers**: returns [`ErrorKind::Unsupported`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] on drivers without CDP or BiDi emulation support, or
    /// [`ErrorKind::CdpDriver`] / [`ErrorKind::WebDriver`] if the command fails.
    pub async fn emulate_color_scheme(
        &self,
        scheme: crate::sb_cdp::ColorScheme,
    ) -> Result<(), SeleniumBaseError> {
        self.emulate_media(crate::sb_cdp::MediaOptions::new().color_scheme(scheme))
            .await
    }

    /// Emulates CSS media type and media feature preferences on the active session.
    ///
    /// - **Pure CDP**: calls [`Emulation::media`](crate::sb_cdp::Emulation::media).
    /// - **Chromium WebDriver**: sends `Emulation.setEmulatedMedia`.
    /// - **WebDriver BiDi**: emulates `prefers-color-scheme` and `prefers-reduced-motion` via a
    ///   tracked `matchMedia` preload script; setting a CSS media type (`options.media`) returns
    ///   [`ErrorKind::Unsupported`].
    /// - **Safari / non-BiDi non-Chromium drivers**: returns [`ErrorKind::Unsupported`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] when the driver cannot emulate the requested media options, or
    /// [`ErrorKind::CdpDriver`] / [`ErrorKind::WebDriver`] if the command fails.
    pub async fn emulate_media(
        &self,
        options: crate::sb_cdp::MediaOptions,
    ) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.session.pure_cdp_page() {
            return page.emulation().media(&options).await;
        }
        if self.session.has_devtools_channel() {
            return self
                .execute_devtools_command(
                    "Emulation.setEmulatedMedia",
                    options.cdp_params(),
                    "emulating media",
                )
                .await;
        }
        if self.session.has_bidi_endpoint() {
            return self.session.bidi_emulate_media(options).await;
        }
        let _driver = self.session.webdriver()?;
        Err(SeleniumBaseError::unsupported(
            "media emulation requires Chromium CDP or WebDriver BiDi; Safari and classic non-BiDi WebDriver sessions do not support it".to_owned(),
        ))
    }

    /// Switches the active session's network state between online and offline.
    ///
    /// - **Pure CDP**: calls [`Emulation::set_network_state`](crate::sb_cdp::Emulation::set_network_state).
    /// - **Chromium WebDriver**: sends `Network.enable` and `Network.emulateNetworkConditions`.
    /// - **Firefox BiDi**: adds/removes a `beforeRequestSent` intercept that fails requests.
    /// - **Safari / non-CDP non-BiDi drivers**: returns [`ErrorKind::Unsupported`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] on drivers without network emulation or BiDi, or
    /// [`ErrorKind::CdpDriver`] if the browser rejects the command.
    pub async fn set_network_state(
        &self,
        state: crate::api::traits::NetworkState,
    ) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.session.pure_cdp_page() {
            return page.emulation().set_network_state(state).await;
        }
        let offline = matches!(state, crate::api::traits::NetworkState::Offline);
        let throttle = NetworkThrottle {
            offline,
            ..NetworkThrottle::default()
        };
        self.session.set_network_throttle(&throttle).await
    }

    /// Grants browser permissions without prompting.
    ///
    /// - **Pure CDP**: calls `Browser::grant_permissions`.
    /// - **Chromium WebDriver**: sends `Browser.grantPermissions`.
    /// - **Firefox BiDi**: calls `bidi_set_permission` for the current page origin.
    /// - **Safari / non-BiDi non-Chromium drivers**: returns [`ErrorKind::Unsupported`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] on drivers without permission-granting support or opaque origins,
    /// or [`ErrorKind::CdpDriver`] / [`ErrorKind::WebDriver`] if the command fails.
    pub async fn grant_permissions(
        &self,
        permissions: &[crate::sb_cdp::Permission],
    ) -> Result<(), SeleniumBaseError> {
        self.grant_permissions_impl(None, permissions).await
    }

    /// Grants browser permissions without prompting for `origin` (for example `"https://example.com"`).
    ///
    /// - **Pure CDP**: calls `Browser::grant_permissions_for`.
    /// - **Chromium WebDriver**: sends `Browser.grantPermissions` scoped to `origin`.
    /// - **Firefox BiDi**: calls `bidi_set_permission` for `origin`.
    /// - **Safari / non-BiDi non-Chromium drivers**: returns [`ErrorKind::Unsupported`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::InvalidConfig`] if `origin` is empty,
    /// [`ErrorKind::Unsupported`] on drivers without permission-granting support,
    /// or [`ErrorKind::CdpDriver`] / [`ErrorKind::WebDriver`] if the command fails.
    pub async fn grant_permissions_for(
        &self,
        origin: &str,
        permissions: &[crate::sb_cdp::Permission],
    ) -> Result<(), SeleniumBaseError> {
        let trimmed = origin.trim();
        if trimmed.is_empty() {
            return Err(SeleniumBaseError::invalid_config(
                "permission origin must not be empty".to_owned(),
            ));
        }
        self.grant_permissions_impl(Some(trimmed), permissions)
            .await
    }

    async fn grant_permissions_impl(
        &self,
        origin: Option<&str>,
        permissions: &[crate::sb_cdp::Permission],
    ) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.session.pure_cdp_page() {
            return if let Some(origin) = origin {
                page.browser().grant_permissions_for(origin, permissions).await
            } else {
                page.browser().grant_permissions(permissions).await
            };
        }
        if self.session.has_devtools_channel() {
            let names: Vec<_> = permissions.iter().map(|perm| perm.name()).collect();
            let mut params = serde_json::json!({ "permissions": names });
            if let Some(origin) = origin {
                params["origin"] = serde_json::json!(origin);
            }
            return self
                .execute_devtools_command(
                    "Browser.grantPermissions",
                    params,
                    "granting browser permissions",
                )
                .await;
        }
        if self.session.has_bidi_endpoint() {
            let resolved_origin = match origin {
                Some(origin) => origin.to_owned(),
                None => self.active_bidi_origin().await?,
            };
            for &permission in permissions {
                self.session
                    .bidi_set_permission(
                        bidi_permission_name(permission),
                        crate::firefox_bidi::BidiPermissionState::Granted,
                        &resolved_origin,
                    )
                    .await?;
            }
            return Ok(());
        }
        let _driver = self.session.webdriver()?;
        Err(SeleniumBaseError::unsupported(
            "granting permissions requires Chromium CDP or WebDriver BiDi; Safari and classic non-BiDi WebDriver sessions do not support it".to_owned(),
        ))
    }

    /// Resets granted browser permissions back to default.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] on drivers without permission-reset support, or
    /// [`ErrorKind::CdpDriver`] / [`ErrorKind::WebDriver`] if the command fails.
    pub async fn reset_permissions(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.session.pure_cdp_page() {
            return page.browser().reset_permissions().await;
        }
        if self.session.has_devtools_channel() {
            return self
                .execute_devtools_command(
                    "Browser.resetPermissions",
                    serde_json::json!({}),
                    "resetting browser permissions",
                )
                .await;
        }
        if self.session.has_bidi_endpoint() {
            let origin = self.active_bidi_origin().await?;
            let mut seen = std::collections::BTreeSet::new();
            for &permission in &crate::sb_cdp::Permission::ALL {
                let name = bidi_permission_name(permission);
                if seen.insert(name) {
                    self.session
                        .bidi_set_permission(
                            name,
                            crate::firefox_bidi::BidiPermissionState::Prompt,
                            &origin,
                        )
                        .await?;
                }
            }
            return Ok(());
        }
        let _driver = self.session.webdriver()?;
        Err(SeleniumBaseError::unsupported(
            "resetting permissions requires Chromium CDP or WebDriver BiDi; Safari and classic non-BiDi WebDriver sessions do not support it".to_owned(),
        ))
    }
}

const fn bidi_permission_name(permission: crate::sb_cdp::Permission) -> &'static str {
    use crate::sb_cdp::Permission;
    match permission {
        Permission::Geolocation => "geolocation",
        Permission::Notifications => "notifications",
        Permission::Microphone => "microphone",
        Permission::Camera => "camera",
        Permission::Clipboard => "clipboard-read",
        Permission::ClipboardSanitizedWrite => "clipboard-write",
        Permission::Midi | Permission::MidiSysex => "midi",
        Permission::Sensors => "gyroscope",
        Permission::BackgroundSync => "background-sync",
        Permission::BackgroundFetch => "background-fetch",
        Permission::DisplayCapture => "display-capture",
        Permission::DurableStorage => "persistent-storage",
        Permission::IdleDetection => "idle-detection",
        Permission::LocalFonts => "local-fonts",
        Permission::Nfc => "nfc",
        Permission::PaymentHandler => "payment-handler",
        Permission::PeriodicBackgroundSync => "periodic-background-sync",
        Permission::StorageAccess => "storage-access",
        Permission::TopLevelStorageAccess => "top-level-storage-access",
        Permission::WakeLockScreen => "screen-wake-lock",
        Permission::WakeLockSystem => "system-wake-lock",
        Permission::WindowManagement => "window-management",
    }
}

#[cfg(test)]
mod tests_browser {
    use super::*;
    use crate::base::config::{BrowserConfig, DriverMode};
    use crate::browser::session::BrowserSession;
    use serde_json::json;

    fn sb(mode: DriverMode) -> BaseCase {
        BaseCase::with_session(
            BrowserConfig::builder()
                .mode(mode)
                .build()
                .expect("a valid config"),
            BrowserSession::disconnected(),
        )
    }

    #[test]
    fn the_mode_questions_follow_the_mode_the_session_was_started_in() {
        let plain = sb(DriverMode::WebDriver);
        assert!(!plain.is_cdp_mode_active() && !plain.is_uc_mode_active());

        let cdp = sb(DriverMode::Cdp);
        assert!(cdp.is_cdp_mode_active() && !cdp.is_uc_mode_active());

        // Undetected mode runs on the CDP client too.
        let uc = sb(DriverMode::Uc);
        assert!(uc.is_cdp_mode_active() && uc.is_uc_mode_active());
    }

    #[test]
    fn session_state_getters_reflect_browser_config() {
        let default_sb = sb(DriverMode::WebDriver);
        assert!(default_sb.is_headless());
        assert!(!default_sb.is_headed());
        assert_eq!(default_sb.browser_name(), "chrome");
        assert!(!default_sb.is_recorder_mode());
        assert!(!default_sb.is_reuse_session());

        let custom = BaseCase::with_session(
            BrowserConfig::builder()
                .browser(crate::base::config::Browser::Safari)
                .headless(false)
                .reuse_session(true)
                .build()
                .expect("a valid config"),
            BrowserSession::disconnected(),
        );
        assert!(!custom.is_headless());
        assert!(custom.is_headed());
        assert_eq!(custom.browser_name(), "safari");
        assert!(custom.is_reuse_session());

        let rec = BaseCase::with_session(
            BrowserConfig::builder()
                .recorder_mode(true)
                .build()
                .expect("a valid config"),
            BrowserSession::disconnected(),
        );
        assert!(rec.is_recorder_mode());
    }

    #[test]
    fn a_url_is_valid_only_when_python_would_accept_it() {
        for url in [
            "https://seleniumbase.io",
            "http://seleniumbase.io/demo_page?a=1",
            "HTTPS://EXAMPLE.COM/",
            "http://localhost",
            "http://localhost:8080/path",
            "http://127.0.0.1:9515",
            "https://a.b.example.co.uk/x/y",
            "about:blank",
            "blob:https://x/1",
            "chrome://version",
            "data:text/html,<p>x</p>",
            "edge://settings",
            "file:///tmp/a.html",
        ] {
            assert!(is_valid_url_text(url), "{url} should be valid");
        }
        for url in [
            "",
            "mailto:a@b.c",
            "javascript:alert(1)",
            "foo:bar",
            "ftp://example.com/file",
            "seleniumbase.io",
            "http://",
            "http://exa mple.com",
            "https://-bad.example.com",
            "localhost:8080",
        ] {
            assert!(!is_valid_url_text(url), "{url} should not be valid");
        }
    }

    #[test]
    fn the_version_loses_its_product_name_and_the_major_version_its_tail() {
        assert_eq!(version_number("Chrome/126.0.6478.126"), "126.0.6478.126");
        assert_eq!(version_number("HeadlessChrome/139.0.0.0"), "139.0.0.0");
        assert_eq!(version_number("Edg/139.0.3405.86"), "139.0.3405.86");
        assert_eq!(version_number("126.0.6478.126"), "126.0.6478.126");
        assert_eq!(major_version("126.0.6478.126"), "126");
        assert_eq!(major_version("126"), "126");
        // The two compose the way `get_chromium_version` uses them.
        assert_eq!(
            major_version(&version_number("Chrome/126.0.6478.126")),
            "126"
        );
    }

    #[test]
    fn the_product_comes_out_of_the_user_agent() {
        let chrome = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/139.0.7258.66 Safari/537.36";
        assert_eq!(
            product_from_user_agent(chrome).as_deref(),
            Some("Chrome/139.0.7258.66")
        );
        let headless = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/139.0.0.0 Safari/537.36";
        assert_eq!(
            product_from_user_agent(headless).as_deref(),
            Some("Chrome/139.0.0.0")
        );
        let edge = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/139.0.0.0 Safari/537.36 Edg/139.0.3405.86";
        assert_eq!(
            product_from_user_agent(edge).as_deref(),
            Some("Edg/139.0.3405.86")
        );
        let firefox = "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0";
        assert_eq!(
            product_from_user_agent(firefox).as_deref(),
            Some("Firefox/140.0")
        );
    }

    #[test]
    fn a_user_agent_without_a_known_browser_gives_no_version() {
        for user_agent in ["", "curl/8.4.0", "Mozilla/5.0 Chrome/", "Chrome"] {
            assert_eq!(product_from_user_agent(user_agent), None, "{user_agent:?}");
        }
    }

    #[test]
    fn the_driver_version_is_the_number_before_the_hash() {
        let chrome = json!({
            "browserName": "chrome",
            "chrome": { "chromedriverVersion": "152.0.7977.64 (506c834ecceaa943c5f41e6cfe7f68acb5c45346-refs/branch-heads/7977@{#1891})" }
        });
        assert_eq!(
            driver_version_from_capabilities(&chrome).as_deref(),
            Some("152.0.7977.64")
        );
        let edge = json!({ "msedge": { "msedgedriverVersion": "139.0.3405.86 (abc)" } });
        assert_eq!(
            driver_version_from_capabilities(&edge).as_deref(),
            Some("139.0.3405.86")
        );
    }

    #[test]
    fn product_comes_from_capabilities_when_present() {
        assert_eq!(
            product_from_capabilities(
                &json!({ "browserName": "safari", "browserVersion": "18.2" })
            )
            .as_deref(),
            Some("Safari/18.2")
        );
        assert_eq!(
            product_from_capabilities(
                &json!({ "browserName": "firefox", "browserVersion": "140.0" })
            )
            .as_deref(),
            Some("Firefox/140.0")
        );
        assert_eq!(
            product_from_capabilities(&json!({ "browserName": "safari" })),
            None
        );
    }

    #[test]
    fn a_session_that_reports_no_driver_version_is_not_given_one() {
        for capabilities in [
            json!({}),
            json!({ "browserName": "firefox", "moz:geckodriverVersion": "0.36.0" }),
            json!({ "chrome": {} }),
            json!({ "chrome": { "chromedriverVersion": "" } }),
            json!({ "chrome": { "chromedriverVersion": 152 } }),
        ] {
            assert_eq!(
                driver_version_from_capabilities(&capabilities),
                None,
                "{capabilities}"
            );
        }
    }

    #[tokio::test]
    async fn add_init_script_dispatches_across_cdp_bidi_and_rejects_safari() {
        use crate::base::config::Browser;
        use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};

        let disconnected = sb(DriverMode::WebDriver);
        let err = disconnected
            .add_init_script("window.__a = 1;")
            .await
            .expect_err("disconnected fails");
        assert!(matches!(err.kind(), ErrorKind::SessionNotStarted));

        let chrome = MockWebDriver::start(json!({ "browserName": "chrome" }), |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/goog/cdp/execute")
                    if req.body["cmd"] == "Page.addScriptToEvaluateOnNewDocument" =>
                {
                    Reply::Value(json!({ "identifier": "cdp-init-1" }))
                }
                _ => Reply::Value(Value::Null),
            }
        });
        let mut cfg_chrome = BrowserConfig::builder()
            .browser(Browser::Chrome)
            .webdriver_url(chrome.url())
            .build()
            .expect("valid config");
        cfg_chrome.session.auto_start_driver = false;
        let sb_chrome = BaseCase::new(cfg_chrome).await.expect("connect chrome");
        let id = sb_chrome
            .add_init_script("window.__init = true;")
            .await
            .expect("chrome init script");
        assert_eq!(id, "cdp-init-1");

        let bidi = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "script.addPreloadScript" => Ok(json!({ "script": "bidi-init-1" })),
            _ => Ok(json!({})),
        })
        .await;
        let firefox = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi.url() }),
            |_| Reply::Value(Value::Null),
        );
        let mut cfg_ff = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(firefox.url())
            .bidi(true)
            .build()
            .expect("valid config");
        cfg_ff.session.auto_start_driver = false;
        let sb_ff = BaseCase::new(cfg_ff).await.expect("connect firefox");
        let id = sb_ff
            .add_init_script("window.__init = true;")
            .await
            .expect("firefox bidi init script");
        assert_eq!(id, "bidi-init-1");
        assert!(bidi.commands().iter().any(|cmd| {
            cmd.method == "script.addPreloadScript"
                && cmd.params["functionDeclaration"]
                    .as_str()
                    .is_some_and(|s| s.contains("window.__init = true;"))
        }));

        let safari = MockWebDriver::start(json!({ "browserName": "Safari" }), |_| {
            Reply::Value(Value::Null)
        });
        let mut cfg_safari = BrowserConfig::builder()
            .browser(Browser::Safari)
            .webdriver_url(safari.url())
            .build()
            .expect("valid config");
        cfg_safari.session.auto_start_driver = false;
        let sb_safari = BaseCase::new(cfg_safari).await.expect("connect safari");
        let err = sb_safari
            .add_init_script("window.__init = true;")
            .await
            .expect_err("safari unsupported");
        assert!(matches!(err.kind(), ErrorKind::Unsupported(_)));
    }

    #[tokio::test]
    async fn evaluate_as_emulate_color_scheme_network_state_and_permissions_dispatch() {
        use crate::api::traits::NetworkState;
        use crate::base::config::Browser;
        use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};
        use crate::sb_cdp::{ColorScheme, Permission};

        #[derive(Debug, PartialEq, serde::Deserialize)]
        struct EvalPayload {
            ok: bool,
            count: u32,
        }

        let chrome = MockWebDriver::start(json!({ "browserName": "chrome" }), |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/execute/sync") => Reply::Value(json!({ "ok": true, "count": 42 })),
                ("POST", "/goog/cdp/execute") => Reply::Value(json!({})),
                _ => Reply::Value(Value::Null),
            }
        });
        let mut cfg_chrome = BrowserConfig::builder()
            .browser(Browser::Chrome)
            .webdriver_url(chrome.url())
            .build()
            .expect("valid config");
        cfg_chrome.session.auto_start_driver = false;
        let sb_chrome = BaseCase::new(cfg_chrome).await.expect("connect chrome");

        let parsed: EvalPayload = sb_chrome
            .evaluate_as("return { ok: true, count: 42 };")
            .await
            .expect("evaluate_as");
        assert_eq!(
            parsed,
            EvalPayload {
                ok: true,
                count: 42
            }
        );

        sb_chrome
            .emulate_color_scheme(ColorScheme::Dark)
            .await
            .expect("chrome color scheme");
        sb_chrome
            .set_network_state(NetworkState::Offline)
            .await
            .expect("chrome offline");
        sb_chrome
            .set_network_state(NetworkState::Online)
            .await
            .expect("chrome online");
        sb_chrome
            .grant_permissions(&[Permission::Geolocation, Permission::Notifications])
            .await
            .expect("chrome grant permissions");
        sb_chrome
            .reset_permissions()
            .await
            .expect("chrome reset permissions");

        let cdp_cmds: Vec<_> = chrome
            .requests("/goog/cdp/execute")
            .into_iter()
            .filter(|r| r.path == "/goog/cdp/execute")
            .map(|r| r.body)
            .collect();
        assert!(
            cdp_cmds
                .iter()
                .any(|b| b["cmd"] == "Emulation.setEmulatedMedia")
        );
        assert!(cdp_cmds.iter().any(|b| {
            b["cmd"] == "Network.emulateNetworkConditions" && b["params"]["offline"] == true
        }));
        assert!(cdp_cmds.iter().any(|b| {
            b["cmd"] == "Network.emulateNetworkConditions" && b["params"]["offline"] == false
        }));
        assert!(cdp_cmds.iter().any(|b| {
            b["cmd"] == "Browser.grantPermissions"
                && b["params"]["permissions"] == json!(["geolocation", "notifications"])
        }));
        assert!(
            cdp_cmds
                .iter()
                .any(|b| b["cmd"] == "Browser.resetPermissions")
        );

        let bidi = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "script.addPreloadScript" => Ok(json!({ "script": "bidi-cs-1" })),
            "network.addIntercept" => Ok(json!({ "intercept": "bidi-offline-1" })),
            _ => Ok(json!({})),
        })
        .await;
        let firefox = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi.url() }),
            |req| match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/execute/sync") => Reply::Value(json!("https://example.com")),
                _ => Reply::Value(Value::Null),
            },
        );
        let mut cfg_ff = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(firefox.url())
            .bidi(true)
            .build()
            .expect("valid config");
        cfg_ff.session.auto_start_driver = false;
        let sb_ff = BaseCase::new(cfg_ff).await.expect("connect firefox");
        sb_ff
            .emulate_color_scheme(ColorScheme::Dark)
            .await
            .expect("firefox bidi color scheme dark");
        sb_ff
            .emulate_color_scheme(ColorScheme::Light)
            .await
            .expect("firefox bidi color scheme light replaces previous preload");
        sb_ff
            .emulate_color_scheme(ColorScheme::NoPreference)
            .await
            .expect("firefox bidi color scheme reset");
        sb_ff
            .set_network_state(NetworkState::Offline)
            .await
            .expect("firefox bidi offline");
        sb_ff
            .set_network_state(NetworkState::Online)
            .await
            .expect("firefox bidi online");
        sb_ff
            .grant_permissions(&[Permission::Geolocation])
            .await
            .expect("firefox bidi grant permissions");
        sb_ff
            .reset_permissions()
            .await
            .expect("firefox bidi reset permissions");

        let bidi_cmds = bidi.commands();
        assert!(
            !bidi_cmds
                .iter()
                .any(|c| c.method == "emulation.setForcedColorsModeThemeOverride"),
            "emulate_color_scheme must not misuse forced-colors override"
        );
        assert_eq!(
            bidi_cmds
                .iter()
                .filter(|c| c.method == "script.addPreloadScript")
                .count(),
            2
        );
        assert_eq!(
            bidi_cmds
                .iter()
                .filter(|c| c.method == "script.removePreloadScript")
                .count(),
            2
        );
        assert!(bidi_cmds.iter().any(|c| {
            c.method == "network.addIntercept" && c.params["phases"] == json!(["beforeRequestSent"])
        }));
        assert!(
            bidi_cmds
                .iter()
                .any(|c| c.method == "network.removeIntercept"
                    && c.params["intercept"] == "bidi-offline-1")
        );
        assert!(bidi_cmds.iter().any(|c| {
            c.method == "permissions.setPermission"
                && c.params["descriptor"]["name"] == "geolocation"
                && c.params["state"] == "granted"
                && c.params["origin"] == "https://example.com"
        }));
        let reset_names: Vec<&str> = bidi_cmds
            .iter()
            .filter(|c| c.method == "permissions.setPermission" && c.params["state"] == "prompt")
            .filter_map(|c| c.params["descriptor"]["name"].as_str())
            .collect();
        assert!(reset_names.contains(&"clipboard-read"));
        assert!(reset_names.contains(&"clipboard-write"));
        assert!(reset_names.contains(&"midi"));
        assert!(reset_names.contains(&"gyroscope"));
        assert!(reset_names.contains(&"background-sync"));
        assert!(reset_names.contains(&"background-fetch"));
        assert_eq!(
            reset_names.iter().filter(|n| **n == "midi").count(),
            1,
            "duplicate BiDi permission descriptors must be deduplicated"
        );
        assert_eq!(reset_names.len(), 22);

        let safari = MockWebDriver::start(json!({ "browserName": "Safari" }), |_| {
            Reply::Value(Value::Null)
        });
        let mut cfg_safari = BrowserConfig::builder()
            .browser(Browser::Safari)
            .webdriver_url(safari.url())
            .build()
            .expect("valid config");
        cfg_safari.session.auto_start_driver = false;
        let sb_safari = BaseCase::new(cfg_safari).await.expect("connect safari");
        assert!(matches!(
            sb_safari
                .set_network_state(NetworkState::Offline)
                .await
                .expect_err("safari network offline unsupported")
                .kind(),
            ErrorKind::Unsupported(_)
        ));
        assert!(matches!(
            sb_safari
                .grant_permissions(&[Permission::Geolocation])
                .await
                .expect_err("safari grant unsupported")
                .kind(),
            ErrorKind::Unsupported(_)
        ));
        assert!(matches!(
            sb_safari
                .emulate_color_scheme(ColorScheme::Dark)
                .await
                .expect_err("safari color scheme unsupported")
                .kind(),
            ErrorKind::Unsupported(_)
        ));
    }

    #[tokio::test]
    async fn emulate_media_and_grant_permissions_for_dispatch_across_cdp_bidi_and_safari() {
        use crate::base::config::Browser;
        use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};
        use crate::sb_cdp::{ColorScheme, MediaOptions, MediaType, Permission, ReducedMotion};

        let chrome = MockWebDriver::start(json!({ "browserName": "chrome" }), |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/goog/cdp/execute") => Reply::Value(json!({})),
                _ => Reply::Value(Value::Null),
            }
        });
        let mut cfg_chrome = BrowserConfig::builder()
            .browser(Browser::Chrome)
            .webdriver_url(chrome.url())
            .build()
            .expect("valid config");
        cfg_chrome.session.auto_start_driver = false;
        let sb_chrome = BaseCase::new(cfg_chrome).await.expect("connect chrome");
        sb_chrome
            .emulate_media(
                MediaOptions::new()
                    .media(MediaType::Print)
                    .color_scheme(ColorScheme::Dark)
                    .reduced_motion(ReducedMotion::Reduce),
            )
            .await
            .expect("chrome emulate_media");
        sb_chrome
            .grant_permissions_for("https://sub.example.com", &[Permission::Notifications])
            .await
            .expect("chrome grant_permissions_for");
        let empty_err = sb_chrome
            .grant_permissions_for("   ", &[Permission::Notifications])
            .await
            .expect_err("empty origin rejected");
        assert!(matches!(empty_err.kind(), ErrorKind::InvalidConfig(_)));

        let cdp_cmds: Vec<_> = chrome
            .requests("/goog/cdp/execute")
            .into_iter()
            .filter(|r| r.path == "/goog/cdp/execute")
            .map(|r| r.body)
            .collect();
        assert!(cdp_cmds.iter().any(|b| {
            b["cmd"] == "Emulation.setEmulatedMedia"
                && b["params"]["media"] == "print"
                && b["params"]["features"]
                    .as_array()
                    .is_some_and(|f| f.len() == 2)
        }));
        assert!(cdp_cmds.iter().any(|b| {
            b["cmd"] == "Browser.grantPermissions"
                && b["params"]["origin"] == "https://sub.example.com"
                && b["params"]["permissions"] == json!(["notifications"])
        }));

        let bidi = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "script.addPreloadScript" => Ok(json!({ "script": "bidi-media-1" })),
            _ => Ok(json!({})),
        })
        .await;
        let firefox = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi.url() }),
            |_| Reply::Value(Value::Null),
        );
        let mut cfg_ff = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(firefox.url())
            .bidi(true)
            .build()
            .expect("valid config");
        cfg_ff.session.auto_start_driver = false;
        let sb_ff = BaseCase::new(cfg_ff).await.expect("connect firefox");
        sb_ff
            .emulate_media(MediaOptions::new().reduced_motion(ReducedMotion::Reduce))
            .await
            .expect("firefox bidi reduced motion");
        let media_err = sb_ff
            .emulate_media(MediaOptions::new().media(MediaType::Print))
            .await
            .expect_err("firefox bidi media type unsupported");
        assert!(matches!(media_err.kind(), ErrorKind::Unsupported(_)));
        sb_ff
            .grant_permissions_for("https://other.example", &[Permission::Geolocation])
            .await
            .expect("firefox bidi grant_permissions_for");

        let bidi_cmds = bidi.commands();
        assert!(bidi_cmds.iter().any(|c| {
            c.method == "script.addPreloadScript"
                && c.params["functionDeclaration"]
                    .as_str()
                    .is_some_and(|s| s.contains("prefers-reduced-motion"))
        }));
        assert!(bidi_cmds.iter().any(|c| {
            c.method == "permissions.setPermission"
                && c.params["descriptor"]["name"] == "geolocation"
                && c.params["origin"] == "https://other.example"
        }));

        let safari = MockWebDriver::start(json!({ "browserName": "Safari" }), |_| {
            Reply::Value(Value::Null)
        });
        let mut cfg_safari = BrowserConfig::builder()
            .browser(Browser::Safari)
            .webdriver_url(safari.url())
            .build()
            .expect("valid config");
        cfg_safari.session.auto_start_driver = false;
        let sb_safari = BaseCase::new(cfg_safari).await.expect("connect safari");
        assert!(matches!(
            sb_safari
                .emulate_media(MediaOptions::new().reduced_motion(ReducedMotion::Reduce))
                .await
                .expect_err("safari media unsupported")
                .kind(),
            ErrorKind::Unsupported(_)
        ));
        assert!(matches!(
            sb_safari
                .grant_permissions_for("https://example.com", &[Permission::Geolocation])
                .await
                .expect_err("safari grant_permissions_for unsupported")
                .kind(),
            ErrorKind::Unsupported(_)
        ));
    }
}
