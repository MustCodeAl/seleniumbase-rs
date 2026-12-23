//! What a window of a session is told over DevTools after it opens: the ad
//! hosts it refuses and the phone it pretends to be.

use serde_json::{Value, json};

use crate::base::ad_block_list::MAX_URL_PATTERNS;
use crate::base::config::BrowserConfig;
use crate::base::devtools::CdpClient;
use crate::base::options::emulated_phone_for;
use crate::error::SeleniumBaseError;

use super::browser_session::BrowserSession;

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
    let Some((metrics, user_agent)) = emulated_phone_for(
        config.browser.mobile,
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
        let has_tz_or_geo = config.timezone().is_some() || config.geolocation().is_some();
        if config.platform().is_some() {
            tracing::warn!(
                browser = %config.browser.kind,
                "platform override needs a Chromium browser; {} ignores it",
                config.browser.kind
            );
        }
        if has_tz_or_geo
            && !(config.browser.kind == crate::base::kind::Browser::Firefox && config.session.bidi)
        {
            tracing::warn!(
                browser = %config.browser.kind,
                "timezone/geolocation launch overrides require Chromium DevTools or Firefox BiDi; {} ignores them",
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
