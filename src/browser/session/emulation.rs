//! What a window of a session is told over DevTools after it opens: the ad
//! hosts it refuses and the phone it pretends to be.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use serde_json::{Value, json};

use crate::base::ad_block_list::MAX_URL_PATTERNS;
use crate::base::config::BrowserConfig;
use crate::base::devtools::CdpClient;
use crate::base::kind::Browser;
use crate::base::options::{MobileEmulation, emulated_phone_for};
use crate::error::SeleniumBaseError;
use crate::sb_cdp::{BrowserPolicy, MediaOptions, Rule};

use super::bidi::{PreloadScriptId, WebDriverBidiPolicyHandle};
use super::browser_session::BrowserSession;

fn bidi_ad_block_registry() -> &'static Mutex<BTreeMap<String, WebDriverBidiPolicyHandle>> {
    static REGISTRY: OnceLock<Mutex<BTreeMap<String, WebDriverBidiPolicyHandle>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn bidi_color_scheme_registry() -> &'static Mutex<BTreeMap<String, PreloadScriptId>> {
    static REGISTRY: OnceLock<Mutex<BTreeMap<String, PreloadScriptId>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(BTreeMap::new()))
}

impl BrowserSession {
    /// Makes the window the session is on refuse the ad and tracker hosts of
    /// the configuration, when [`BrowserSettings::ad_block`](crate::browser::options::BrowserSettings::ad_block) was on.
    ///
    /// The session does this itself: for the window it opens with, again when
    /// it reconnects, and for each window it switches to with
    /// [`switch_to_window`](Self::switch_to_window) or
    /// [`switch_to_new_window`](Self::switch_to_new_window), because the block
    /// belongs to a window. Call it after switching windows some other way.
    /// It does nothing when no ads are blocked.
    ///
    /// The hosts are the built-in `AdBlockList`, or the list set with
    /// [`ad_block_list`](crate::BrowserConfigBuilder::ad_block_list). They go to the browser as
    /// `Network.enable` and `Network.setBlockedURLs`, through chromedriver's
    /// DevTools channel, which exists in every Chromium session whatever its
    /// mode. Firefox, Safari and Internet Explorer have none: nothing is sent
    /// and a warning is logged when the session connects.
    ///
    /// # Errors
    ///
    /// Returns the browser's refusal if it rejects a command, and
    /// [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) if the session is not connected.
    pub async fn apply_ad_block(&self) -> Result<(), SeleniumBaseError> {
        if self.ad_block.is_empty() {
            return Ok(());
        }
        if let Some(("bidi.ad_block", params)) = self.ad_block.first() {
            if !self.has_bidi_endpoint() {
                return Ok(());
            }
            let session_key = self.session_id().unwrap_or_default();
            if crate::common::poison::locked(bidi_ad_block_registry()).contains_key(&session_key) {
                return Ok(());
            }
            let mut policy = BrowserPolicy::new();
            if let Some(hosts) = params["hosts"].as_array() {
                for host in hosts.iter().filter_map(Value::as_str) {
                    policy = policy.intercept_rule(Rule::block().site(host));
                }
            }
            if !policy.intercept_rules.is_empty() {
                let handle = self.bidi_apply_policy(&policy).await?;
                crate::common::poison::locked(bidi_ad_block_registry()).insert(session_key, handle);
            }
            return Ok(());
        }
        let driver = self.driver.as_ref().ok_or_else(|| {
            SeleniumBaseError::unsupported("the session is not connected".to_owned())
        })?;
        // A WebDriver session of any mode can send DevTools commands; only the
        // CDP and UC modes keep a client for it.
        let own;
        let cdp = match self.cdp.as_ref() {
            Some(cdp) => cdp,
            None => {
                own = CdpClient::new(driver);
                &own
            }
        };
        // The window may hold more than the library's list: what its plugins
        // blocked is put back with it, because the list replaces the window's.
        #[cfg(feature = "plugins")]
        let union = match &self.plugins {
            Some(plugins) => plugins.window_blocklist(driver).await,
            None => None,
        };
        #[cfg(not(feature = "plugins"))]
        let union: Option<Vec<String>> = None;
        for (method, params) in &self.ad_block {
            let params = match &union {
                Some(urls) if *method == "Network.setBlockedURLs" => json!({ "urls": urls }),
                _ => params.clone(),
            };
            cdp.execute(method, params).await?;
        }
        Ok(())
    }

    /// Emulates `prefers-color-scheme` and `prefers-reduced-motion` over WebDriver BiDi by
    /// managing a tracked `matchMedia` preload script and updating the active document immediately.
    pub(crate) async fn bidi_emulate_media(
        &self,
        options: MediaOptions,
    ) -> Result<(), SeleniumBaseError> {
        if options.media.is_some() {
            return Err(SeleniumBaseError::unsupported(
                "CSS media type emulation requires Chromium CDP or Pure CDP; WebDriver BiDi supports prefers-color-scheme and prefers-reduced-motion only"
                    .to_owned(),
            ));
        }
        let driver = self.webdriver()?;
        let session_key = self.session_id().unwrap_or_default();
        let previous =
            crate::common::poison::locked(bidi_color_scheme_registry()).remove(&session_key);
        if let Some(prev_id) = previous {
            self.bidi_remove_preload_script(prev_id).await?;
        }
        if let Some(preload) = options.preload_script() {
            let save_real = "window.__sbrsRealMatchMedia = window.__sbrsRealMatchMedia || window.matchMedia.bind(window);";
            let function_declaration = format!("() => {{\n{save_real}\n{preload}\n}}");
            let script_id = self.bidi_add_preload_script(&function_declaration).await?;
            crate::common::poison::locked(bidi_color_scheme_registry())
                .insert(session_key, script_id);
            let immediate = format!(
                "if (!window.__sbrsRealMatchMedia) {{ window.__sbrsRealMatchMedia = window.matchMedia.bind(window); }} \
                 else {{ window.matchMedia = window.__sbrsRealMatchMedia; }}\n{preload}"
            );
            driver.execute(&immediate, Vec::new()).await?;
        } else {
            driver
                .execute(
                    "if (window.__sbrsRealMatchMedia) { window.matchMedia = window.__sbrsRealMatchMedia; }",
                    Vec::new(),
                )
                .await?;
        }
        Ok(())
    }

    /// Makes the window the session is on a phone, for an undetected-mode
    /// session that was asked to be mobile ([`BrowserSettings::mobile`](crate::browser::options::BrowserSettings::mobile) or
    /// [`device_metrics`](crate::BrowserConfigBuilder::device_metrics)).
    ///
    /// The other modes ask for the phone with the `mobileEmulation`
    /// capability when the browser starts. The undetected mode drops that
    /// capability, which a page can see, and sends the DevTools commands
    /// instead (see [`DeviceMetrics::emulation_commands`](crate::browser::options::DeviceMetrics::emulation_commands)):
    /// device metrics with `mobile: true`, touch, and the user agent. The
    /// session does this itself for the window it opens with, again when it
    /// reconnects, and for each window it switches to with
    /// [`switch_to_window`](Self::switch_to_window) or
    /// [`switch_to_new_window`](Self::switch_to_new_window), because the
    /// emulation belongs to a window. Call it after switching windows some
    /// other way. It does nothing when the session sends no such commands.
    ///
    /// # Errors
    ///
    /// Returns the browser's refusal if it rejects a command, and
    /// [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) if the session is not connected.
    async fn apply_cdp_commands(
        &self,
        commands: &[(&'static str, Value)],
    ) -> Result<(), SeleniumBaseError> {
        if commands.is_empty() {
            return Ok(());
        }
        let driver = self.driver.as_ref().ok_or_else(|| {
            SeleniumBaseError::unsupported("the session is not connected".to_owned())
        })?;
        let own;
        let cdp = match self.cdp.as_ref() {
            Some(cdp) => cdp,
            None => {
                own = CdpClient::new(driver);
                &own
            }
        };
        for (method, params) in commands {
            cdp.execute(method, params.clone()).await?;
        }
        Ok(())
    }

    /// Applies mobile device metrics and user-agent emulation to the current window.
    ///
    /// # Errors
    ///
    /// Returns the browser's refusal if it rejects a command, and
    /// [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) if the session is not connected.
    pub async fn apply_mobile_emulation(&self) -> Result<(), SeleniumBaseError> {
        self.apply_cdp_commands(&self.mobile).await
    }

    /// Applies the launch emulation commands (timezone, geolocation, user-agent/platform)
    /// to the current window.
    ///
    /// # Errors
    ///
    /// Returns the browser's refusal if it rejects a command, and
    /// [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) if the session is not connected.
    pub async fn apply_launch_emulation(&self) -> Result<(), SeleniumBaseError> {
        self.apply_cdp_commands(&self.emulation).await
    }
}

/// The URL patterns the fingerprint makes the first window block
/// (`block_trackers`); none when no fingerprint is applied in this mode.
pub(super) fn fingerprint_blocklist() -> Vec<String> {
    Vec::new()
}

/// The DevTools commands that make a session refuse the hosts `config` blocks,
/// in the order they are sent; none if `config` blocks nothing or the browser
/// has no DevTools channel.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for a list that needs more
/// patterns than the browser is given.
pub(super) fn ad_block_commands(
    config: &BrowserConfig,
) -> Result<Vec<(&'static str, Value)>, SeleniumBaseError> {
    let Some(list) = config.resolved_ad_block_list() else {
        return Ok(Vec::new());
    };
    if !config.browser.kind.is_chromium_based() {
        if config.browser.kind == Browser::Firefox && config.session.bidi {
            let hosts: Vec<&str> = list.hosts().collect();
            if hosts.is_empty() {
                return Ok(Vec::new());
            }
            return Ok(vec![("bidi.ad_block", json!({ "hosts": hosts }))]);
        }
        tracing::warn!(
            browser = %config.browser.kind,
            "ad_block needs the DevTools Protocol, which WebDriver does not give this browser; \
             nothing is blocked"
        );
        return Ok(Vec::new());
    }
    let mut patterns = list.bounded_url_patterns()?;
    if patterns.is_empty() {
        return Ok(Vec::new());
    }
    // In the CDP and UC modes the fingerprint's own block (its tracker hosts and
    // blocked ports) goes out first through the same command, and a second
    // `Network.setBlockedURLs` replaces the first, so the list carries them.
    // Plain WebDriver applies no fingerprint, so it has nothing to join.
    for tracker in fingerprint_blocklist() {
        if !patterns.contains(&tracker) {
            patterns.push(tracker);
        }
    }
    if patterns.len() > MAX_URL_PATTERNS {
        return Err(SeleniumBaseError::invalid_config(format!(
            "the ad-block list and the fingerprint's trackers need {} URL patterns, more than the \
             {MAX_URL_PATTERNS} the browser is given; remove hosts",
            patterns.len()
        )));
    }
    Ok(vec![
        ("Network.enable", json!({})),
        ("Network.setBlockedURLs", json!({ "urls": patterns })),
    ])
}

/// The DevTools commands that make each window of `config`'s session a phone,
/// or none.
///
/// Only the undetected mode needs them: the other Chromium modes are given the
/// `mobileEmulation` capability. A browser that is not Chromium-based cannot
/// emulate a phone, so it starts as a desktop browser, and a warning says so.
pub(super) fn mobile_commands(config: &BrowserConfig) -> Vec<(&'static str, Value)> {
    let mobile = if config.browser.mobile {
        MobileEmulation::Enabled
    } else {
        MobileEmulation::Disabled
    };
    let Some((metrics, user_agent)) = emulated_phone_for(
        mobile,
        config.browser.device_metrics,
        config.browser.user_agent.as_deref(),
        config.browser.kind,
        config.browser.executable_path.as_deref(),
    ) else {
        return Vec::new();
    };
    if !config.browser.kind.is_chromium_based() {
        tracing::warn!(
            "mobile emulation needs a Chromium browser; {} starts as a desktop browser",
            config.browser.kind
        );
        return Vec::new();
    }
    if !config.is_uc_enabled() {
        return Vec::new();
    }
    metrics.emulation_commands(user_agent.as_deref())
}

/// The DevTools commands that set up launch emulation (timezone, geolocation, user-agent/platform),
/// or none if not configured or if the browser is not Chromium-based.
///
/// Follows Python's CDP mode order:
/// 1. `Emulation.setTimezoneOverride`
/// 2. `Emulation.setGeolocationOverride`
/// 3. `Emulation.setUserAgentOverride`
pub(super) fn launch_emulation_commands(config: &BrowserConfig) -> Vec<(&'static str, Value)> {
    if !config.browser.kind.is_chromium_based() {
        let is_firefox = config.browser.kind == crate::base::kind::Browser::Firefox;
        if config.platform().is_some() && !is_firefox {
            tracing::warn!(
                browser = %config.browser.kind,
                "platform override needs a Chromium browser or Firefox; {} ignores it",
                config.browser.kind
            );
        }
        if is_firefox {
            if config.timezone().is_some() && !config.session.bidi {
                tracing::warn!(
                    browser = %config.browser.kind,
                    "timezone launch override requires Chromium DevTools or Firefox BiDi; {} ignores it",
                    config.browser.kind
                );
            }
        } else if config.timezone().is_some() || config.geolocation().is_some() {
            tracing::warn!(
                browser = %config.browser.kind,
                "timezone/geolocation launch overrides require Chromium DevTools or Firefox; {} ignores them",
                config.browser.kind
            );
        }
        return Vec::new();
    }
    let mut commands = Vec::new();
    if let Some(tz) = config.timezone() {
        commands.push(("Emulation.setTimezoneOverride", json!({ "timezoneId": tz })));
    }
    if let Some((lat, lon, accuracy)) = config.geolocation() {
        let accuracy = accuracy.unwrap_or(100.0);
        commands.push((
            "Emulation.setGeolocationOverride",
            json!({ "latitude": lat, "longitude": lon, "accuracy": accuracy }),
        ));
    }
    if config.platform().is_some()
        || (config.is_cdp_enabled()
            && (config.browser.user_agent.is_some() || config.browser.lang.is_some()))
    {
        let mut params = serde_json::Map::new();
        if let Some(ua) = &config.browser.user_agent {
            params.insert("userAgent".to_owned(), json!(ua));
        } else {
            params.insert("userAgent".to_owned(), json!(""));
        }
        if let Some(platform) = config.platform() {
            params.insert("platform".to_owned(), json!(platform));
        }
        if let Some(lang) = &config.browser.lang {
            params.insert("acceptLanguage".to_owned(), json!(lang));
        }
        commands.push(("Emulation.setUserAgentOverride", Value::Object(params)));
    }
    commands
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;
    use std::sync::{Arc, Mutex};

    use tracing::field::{Field, Visit};
    use tracing::{Event, Level, Metadata, Subscriber, span};

    use super::*;
    use crate::base::kind::Browser;

    #[derive(Clone, Default)]
    struct WarnRecorder(Arc<Mutex<Vec<String>>>);

    struct MessageVisitor<'a>(&'a mut String);

    impl Visit for MessageVisitor<'_> {
        fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
            if !self.0.is_empty() {
                self.0.push(' ');
            }
            let _ = write!(self.0, "{}={value:?}", field.name());
        }
    }

    impl Subscriber for WarnRecorder {
        fn enabled(&self, metadata: &Metadata<'_>) -> bool {
            *metadata.level() <= Level::WARN
        }

        fn new_span(&self, _span: &span::Attributes<'_>) -> span::Id {
            span::Id::from_u64(1)
        }

        fn record(&self, _span: &span::Id, _values: &span::Record<'_>) {}

        fn record_follows_from(&self, _span: &span::Id, _follows: &span::Id) {}

        fn event(&self, event: &Event<'_>) {
            let mut msg = String::new();
            event.record(&mut MessageVisitor(&mut msg));
            crate::common::poison::locked(&self.0).push(msg);
        }

        fn enter(&self, _span: &span::Id) {}

        fn exit(&self, _span: &span::Id) {}
    }

    fn captured_warnings(config: &BrowserConfig) -> Vec<String> {
        let recorder = WarnRecorder::default();
        tracing::subscriber::with_default(recorder.clone(), || {
            let commands = launch_emulation_commands(config);
            assert!(commands.is_empty());
        });
        crate::common::poison::locked(&recorder.0).clone()
    }

    #[test]
    fn firefox_does_not_warn_on_platform_or_geolocation_overrides() {
        let config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .platform("MacIntel")
            .geolocation(37.77, -122.42, Some(10.0))
            .build()
            .expect("valid firefox config");
        assert!(captured_warnings(&config).is_empty());

        let bidi_tz = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .bidi(true)
            .timezone("Europe/Berlin")
            .platform("Win32")
            .geolocation(52.52, 13.40, None)
            .build()
            .expect("valid firefox bidi config");
        assert!(captured_warnings(&bidi_tz).is_empty());
    }

    #[test]
    fn non_bidi_firefox_warns_only_for_timezone_and_safari_warns_honestly() {
        let ff_tz = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .timezone("America/New_York")
            .platform("Win32")
            .geolocation(40.71, -74.0, None)
            .build()
            .expect("valid firefox config");
        let ff_warnings = captured_warnings(&ff_tz);
        assert_eq!(ff_warnings.len(), 1, "{ff_warnings:?}");
        assert!(
            ff_warnings[0].contains("timezone"),
            "expected timezone warning, got {ff_warnings:?}"
        );

        let safari = BrowserConfig::builder()
            .browser(Browser::Safari)
            .platform("MacIntel")
            .geolocation(37.77, -122.42, None)
            .timezone("America/Los_Angeles")
            .build()
            .expect("valid safari config");
        let safari_warnings = captured_warnings(&safari);
        assert_eq!(safari_warnings.len(), 2, "{safari_warnings:?}");
        assert!(safari_warnings[0].contains("platform"));
        assert!(safari_warnings[1].contains("timezone/geolocation"));
    }

    #[tokio::test]
    async fn firefox_bidi_ad_block_enforces_intercept_policy() {
        use crate::base::ad_block_list::AdBlockList;
        use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};

        let bidi = MockBidiServer::start(|cmd| match cmd.method.as_str() {
            "network.addIntercept" => Ok(json!({ "intercept": "adblock-int-1" })),
            _ => Ok(json!({})),
        })
        .await;
        let driver = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi.url() }),
            |_| Reply::Value(Value::Null),
        );
        let list = AdBlockList::from_hosts(["ads.example.test"]).expect("valid ad block list");
        let mut config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(driver.url())
            .bidi(true)
            .ad_block_list(list)
            .build()
            .expect("valid firefox bidi ad_block config");
        config.session.auto_start_driver = false;

        let cmds = ad_block_commands(&config).expect("ad_block_commands");
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].0, "bidi.ad_block");

        let mut session = BrowserSession::connect(config).await.expect("connects");
        session
            .apply_ad_block()
            .await
            .expect("idempotent second apply");
        session.quit().await.expect("quits");

        let add_intercepts: Vec<_> = bidi
            .commands()
            .into_iter()
            .filter(|c| c.method == "network.addIntercept")
            .collect();
        assert_eq!(add_intercepts.len(), 1);
        assert_eq!(
            add_intercepts[0].params["phases"],
            json!(["beforeRequestSent"])
        );
    }
}
