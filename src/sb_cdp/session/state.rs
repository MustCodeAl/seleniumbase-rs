//! Browser state attached to a tab: cookies, web storage, the window, and
//! environment emulation.

use std::collections::BTreeMap;
use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::core::TabCore;
use super::device_emulation::{DeviceFormFactor, TouchSupport};
use super::page::Page;
pub use super::types::ColorScheme;
use super::types::MediaOptions;
use crate::base::options::{DeviceMetrics, NetworkThrottle};
use crate::cookie::Cookie;

use crate::error::{ErrorKind, SeleniumBaseError};

/// The cookie jar of one tab's browser profile.
#[derive(Debug, Clone)]
pub struct Cookies {
    tab: TabCore,
}

impl Cookies {
    pub(crate) fn new(tab: TabCore) -> Self {
        Self { tab }
    }

    /// Every cookie in the profile.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser cannot be queried.
    pub async fn all(&self) -> Result<Vec<Cookie>, SeleniumBaseError> {
        let response = self.tab.execute("Network.getAllCookies", json!({})).await?;
        Ok(response["cookies"]
            .as_array()
            .map_or_default(|cookies| cookies.iter().map(Cookie::from_protocol).collect()))
    }

    /// Adds or replaces cookies.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects them.
    pub async fn set(&self, cookies: &[Cookie]) -> Result<(), SeleniumBaseError> {
        let cookies: Vec<_> = cookies.iter().map(Cookie::to_protocol).collect();
        self.tab
            .execute("Network.setCookies", json!({ "cookies": cookies }))
            .await?;
        Ok(())
    }

    /// Deletes every cookie in the profile.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) on a protocol error.
    pub async fn clear(&self) -> Result<(), SeleniumBaseError> {
        self.tab
            .execute("Network.clearBrowserCookies", json!({}))
            .await?;
        Ok(())
    }

    /// The cookies visible to the page, as a `Cookie:` header value.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be queried.
    pub async fn header(&self) -> Result<String, SeleniumBaseError> {
        Ok(self
            .tab
            .evaluate("document.cookie")
            .await?
            .as_str()
            .unwrap_or_default()
            .to_owned())
    }

    /// Writes cookies to `path` as JSON, keeping those matching `filter`.
    ///
    /// `filter` is a regular expression tested against each cookie's domain,
    /// name and value; `None` keeps all of them. Returns how many were saved.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for a bad `filter`, and
    /// [`ErrorKind::Io`](crate::ErrorKind::Io) if the file cannot be written.
    pub async fn save(
        &self,
        path: impl AsRef<Path>,
        filter: Option<&str>,
    ) -> Result<usize, SeleniumBaseError> {
        let kept = filtered(self.all().await?, filter)?;
        tokio::fs::write(path, serde_json::to_vec_pretty(&kept)?).await?;
        Ok(kept.len())
    }

    /// Reads cookies from a file written by [`save`](Self::save) and adds them.
    ///
    /// Returns how many were loaded.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if the file cannot be read, and
    /// [`ErrorKind::Json`](crate::ErrorKind::Json) if it is not a cookie file.
    pub async fn load(
        &self,
        path: impl AsRef<Path>,
        filter: Option<&str>,
    ) -> Result<usize, SeleniumBaseError> {
        let stored: Vec<Cookie> = serde_json::from_slice(&tokio::fs::read(path).await?)?;
        let kept = filtered(stored, filter)?;
        self.set(&kept).await?;
        Ok(kept.len())
    }
}

fn filtered(cookies: Vec<Cookie>, filter: Option<&str>) -> Result<Vec<Cookie>, SeleniumBaseError> {
    let Some(pattern) = filter else {
        return Ok(cookies);
    };
    let pattern = Regex::new(pattern).map_err(|e| {
        SeleniumBaseError::new(
            ErrorKind::InvalidConfig(format!("bad cookie filter: {e:#}")),
            e,
        )
    })?;
    Ok(cookies
        .into_iter()
        .filter(|cookie| cookie.matches(&pattern))
        .collect())
}

/// Which web storage area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StorageArea {
    /// `localStorage`, which persists across sessions.
    Local,
    /// `sessionStorage`, which lasts as long as the tab.
    Session,
}

/// `localStorage` or `sessionStorage` of the page's origin.
#[derive(Debug, Clone)]
pub struct Storage {
    tab: TabCore,
    area: StorageArea,
}

impl Storage {
    pub(crate) fn new(tab: TabCore, area: StorageArea) -> Self {
        Self { tab, area }
    }

    fn object(&self) -> &'static str {
        match self.area {
            StorageArea::Local => "localStorage",
            StorageArea::Session => "sessionStorage",
        }
    }

    /// The value stored under `key`, if any.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page denies access.
    pub async fn get(&self, key: impl AsRef<str>) -> Result<Option<String>, SeleniumBaseError> {
        let key = serde_json::to_string(key.as_ref())?;
        let value = self
            .tab
            .evaluate(&format!("{}.getItem({key})", self.object()))
            .await?;
        Ok(value.as_str().map(str::to_owned))
    }

    /// Stores `value` under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page denies access.
    pub async fn set(
        &self,
        key: impl AsRef<str>,
        value: impl AsRef<str>,
    ) -> Result<(), SeleniumBaseError> {
        let key = serde_json::to_string(key.as_ref())?;
        let value = serde_json::to_string(value.as_ref())?;
        self.tab
            .evaluate(&format!("{}.setItem({key}, {value})", self.object()))
            .await?;
        Ok(())
    }

    /// Removes `key`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page denies access.
    pub async fn remove(&self, key: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        let key = serde_json::to_string(key.as_ref())?;
        self.tab
            .evaluate(&format!("{}.removeItem({key})", self.object()))
            .await?;
        Ok(())
    }

    /// Removes everything.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page denies access.
    pub async fn clear(&self) -> Result<(), SeleniumBaseError> {
        self.tab
            .evaluate(&format!("{}.clear()", self.object()))
            .await?;
        Ok(())
    }

    /// Every key and value.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page denies access.
    pub async fn entries(&self) -> Result<BTreeMap<String, String>, SeleniumBaseError> {
        self.tab
            .evaluate_as(&format!(
                "Object.fromEntries(Object.entries({}))",
                self.object()
            ))
            .await
    }
}

/// How a window is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum WindowState {
    /// A regular window with its own size and position.
    Normal,
    /// Minimised to the dock or taskbar.
    Minimized,
    /// Filling the screen's work area.
    Maximized,
    /// Expanded to fill the entire display without window chrome.
    Fullscreen,
}

/// Position, size and state of a browser window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowBounds {
    /// Distance from the left edge of the screen.
    pub x: i64,
    /// Distance from the top edge of the screen.
    pub y: i64,
    /// Width in pixels.
    pub width: i64,
    /// Height in pixels.
    pub height: i64,
    /// How the window is shown.
    pub state: WindowState,
}

/// The browser window that holds a tab.
#[derive(Debug, Clone)]
pub struct Window {
    tab: TabCore,
}

impl Window {
    pub(crate) fn new(tab: TabCore) -> Self {
        Self { tab }
    }

    async fn locate(&self) -> Result<(i64, WindowBounds), SeleniumBaseError> {
        let response = self
            .tab
            .data()
            .browser
            .execute(
                "Browser.getWindowForTarget",
                json!({ "targetId": &*self.tab.data().id }),
            )
            .await?;
        let bounds = &response["bounds"];
        let state = match bounds["windowState"].as_str() {
            Some("minimized") => WindowState::Minimized,
            Some("maximized") => WindowState::Maximized,
            Some("fullscreen") => WindowState::Fullscreen,
            _ => WindowState::Normal,
        };
        Ok((
            response["windowId"].as_i64().unwrap_or_default(),
            WindowBounds {
                x: bounds["left"].as_i64().unwrap_or_default(),
                y: bounds["top"].as_i64().unwrap_or_default(),
                width: bounds["width"].as_i64().unwrap_or_default(),
                height: bounds["height"].as_i64().unwrap_or_default(),
                state,
            },
        ))
    }

    /// The window's current position, size and state.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser cannot be queried.
    pub async fn bounds(&self) -> Result<WindowBounds, SeleniumBaseError> {
        Ok(self.locate().await?.1)
    }

    async fn apply(&self, bounds: Value) -> Result<(), SeleniumBaseError> {
        let (id, _) = self.locate().await?;
        self.tab
            .data()
            .browser
            .execute(
                "Browser.setWindowBounds",
                json!({ "windowId": id, "bounds": bounds }),
            )
            .await?;
        Ok(())
    }

    /// Moves and resizes the window, restoring it first if it is not normal.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn set_bounds(
        &self,
        x: i64,
        y: i64,
        width: i64,
        height: i64,
    ) -> Result<(), SeleniumBaseError> {
        // Chrome ignores size changes while a window is minimised or maximised.
        self.apply(json!({ "windowState": "normal" })).await?;
        self.apply(json!({ "left": x, "top": y, "width": width, "height": height }))
            .await
    }

    /// Maximises the window.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn maximize(&self) -> Result<(), SeleniumBaseError> {
        self.apply(json!({ "windowState": "maximized" })).await
    }

    /// Minimises the window.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn minimize(&self) -> Result<(), SeleniumBaseError> {
        self.apply(json!({ "windowState": "minimized" })).await
    }

    /// Makes the window fullscreen.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn fullscreen(&self) -> Result<(), SeleniumBaseError> {
        self.apply(json!({ "windowState": "fullscreen" })).await
    }

    /// Returns the window to its normal state.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn restore(&self) -> Result<(), SeleniumBaseError> {
        self.apply(json!({ "windowState": "normal" })).await
    }
}

/// Reads the user agent the page reports now, with its client hints in the
/// shape `Emulation.setUserAgentOverride` takes them (`metadata` is `null`
/// where the page has none, such as on a page that is not a secure context).
const CURRENT_AGENT_SCRIPT: &str = r"(async () => {
  const data = navigator.userAgentData;
  let metadata = null;
  if (data) {
    try {
      const high = await data.getHighEntropyValues([
        'architecture', 'bitness', 'model', 'platformVersion', 'fullVersionList', 'wow64',
      ]);
      const versions = (list) => (list || []).map((b) => ({ brand: b.brand, version: b.version }));
      metadata = {
        brands: versions(data.brands),
        fullVersionList: versions(high.fullVersionList),
        platform: data.platform,
        platformVersion: high.platformVersion || '',
        architecture: high.architecture || '',
        model: high.model || '',
        mobile: data.mobile,
        bitness: high.bitness || '',
        wow64: !!high.wow64,
      };
    } catch (e) {
      metadata = null;
    }
  }
  return { userAgent: navigator.userAgent, metadata };
})()";

/// Overrides for what the tab reports about its environment.
#[derive(Debug, Clone)]
pub struct Emulation {
    tab: TabCore,
}

impl Emulation {
    pub(crate) fn new(tab: TabCore) -> Self {
        Self { tab }
    }

    /// Reports the given IANA timezone, such as `Europe/Berlin`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) for an unknown timezone.
    pub async fn timezone(&self, id: &str) -> Result<(), SeleniumBaseError> {
        self.tab
            .execute("Emulation.setTimezoneOverride", json!({ "timezoneId": id }))
            .await?;
        Ok(())
    }

    /// Reports the given locale, such as `de-DE`.
    ///
    /// Sets the locale `Intl` formats with and also the language the page
    /// reads from `navigator.language` and the browser sends in `Accept-Language`,
    /// which is what Python's `set_locale` changes. The override of the
    /// language takes effect on the next page load. It restates the current
    /// user agent and client hints along with the language, so those stay as
    /// they were.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) for an unknown locale.
    pub async fn locale(&self, locale: &str) -> Result<(), SeleniumBaseError> {
        let (accept_lang, primary) = super::types::normalize_locale(locale);
        let override_locale = if primary.is_empty() { locale } else { &primary };
        self.tab
            .execute(
                "Emulation.setLocaleOverride",
                json!({ "locale": override_locale }),
            )
            .await?;
        // The language travels in the user-agent override, which has to name
        // the user agent too. Keep what the page reports now.
        let current = self.tab.evaluate(CURRENT_AGENT_SCRIPT).await?;
        let mut params = json!({
            "userAgent": current["userAgent"].as_str().unwrap_or_default(),
            "acceptLanguage": if accept_lang.is_empty() { locale } else { &accept_lang },
        });
        if current["metadata"].is_object() {
            params["userAgentMetadata"] = current["metadata"].clone();
        }
        self.tab
            .execute("Emulation.setUserAgentOverride", params)
            .await?;
        Ok(())
    }

    /// Reports a location, in degrees, with `accuracy` in metres.
    ///
    /// The page must also have the geolocation permission, see
    /// `Browser::grant_permissions`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn geolocation(
        &self,
        latitude: f64,
        longitude: f64,
        accuracy: f64,
    ) -> Result<(), SeleniumBaseError> {
        self.tab
            .execute(
                "Emulation.setGeolocationOverride",
                json!({ "latitude": latitude, "longitude": longitude, "accuracy": accuracy }),
            )
            .await?;
        Ok(())
    }

    /// Reports a `User-Agent` string, optionally with a platform.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn user_agent(
        &self,
        user_agent: &str,
        platform: Option<&str>,
    ) -> Result<(), SeleniumBaseError> {
        let mut params = json!({ "userAgent": user_agent });
        if let Some(platform) = platform {
            params["platform"] = json!(platform);
        }
        if let Some(metadata) = super::types::build_user_agent_metadata(user_agent, platform) {
            let mut with_meta = params.clone();
            with_meta["userAgentMetadata"] = metadata;
            if self
                .tab
                .execute("Emulation.setUserAgentOverride", with_meta)
                .await
                .is_ok()
            {
                return Ok(());
            }
        }
        self.tab
            .execute("Emulation.setUserAgentOverride", params)
            .await?;
        Ok(())
    }

    /// Sets the tab's simulated network connectivity to [`NetworkState::Online`](crate::NetworkState::Online)
    /// or [`NetworkState::Offline`](crate::NetworkState::Offline).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn set_network_state(
        &self,
        state: crate::api::traits::NetworkState,
    ) -> Result<(), SeleniumBaseError> {
        self.network_throttle(&NetworkThrottle {
            offline: matches!(state, crate::api::traits::NetworkState::Offline),
            ..NetworkThrottle::default()
        })
        .await
    }

    /// Simulates losing network connectivity on this tab.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn go_offline(&self) -> Result<(), SeleniumBaseError> {
        self.set_network_state(crate::api::traits::NetworkState::Offline)
            .await
    }

    /// Restores normal network connectivity on this tab.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn go_online(&self) -> Result<(), SeleniumBaseError> {
        self.set_network_state(crate::api::traits::NetworkState::Online)
            .await
    }

    /// Cuts the tab off from the network, slows it down, or lets it through as it is,
    /// as `throttle` says (`Network.emulateNetworkConditions`). The default
    /// [`NetworkThrottle`] puts the connection back.
    ///
    /// The throttle belongs to this tab, as the rest of its emulation does.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn network_throttle(
        &self,
        throttle: &NetworkThrottle,
    ) -> Result<(), SeleniumBaseError> {
        self.tab.execute_ordered(throttle.commands().into()).await?;
        Ok(())
    }

    /// Throttles the tab's CPU by `rate` (`1.0` restores full speed, `4.0` is 4x slowdown).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) when `rate` is
    /// not finite or less than `1.0`, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver)
    /// if the browser rejects the command.
    pub async fn throttle_cpu(&self, rate: f64) -> Result<(), SeleniumBaseError> {
        if !rate.is_finite() || rate < 1.0 {
            return Err(SeleniumBaseError::invalid_config(format!(
                "CPU throttling rate must be a finite number >= 1.0, got {rate}"
            )));
        }
        self.tab
            .execute("Emulation.setCPUThrottlingRate", json!({ "rate": rate }))
            .await?;
        Ok(())
    }
}

impl std::fmt::Display for ColorScheme {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::NoPreference => "no-preference",
        })
    }
}

impl std::str::FromStr for ColorScheme {
    type Err = SeleniumBaseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" => Ok(Self::Light),
            "dark" => Ok(Self::Dark),
            "no-preference" | "no_preference" | "none" => Ok(Self::NoPreference),
            other => Err(SeleniumBaseError::invalid_config(format!(
                "color_scheme: unknown color scheme {other:?}; expected light, dark, or no-preference"
            ))),
        }
    }
}

impl Emulation {
    /// Gives the tab a screen of `metrics.width` by `metrics.height` CSS
    /// pixels at `metrics.pixel_ratio` device pixels per CSS pixel
    /// (`Emulation.setDeviceMetricsOverride`). With `mobile` the page is laid
    /// out as on a phone: the meta viewport tag is honoured and the text is
    /// not shrunk to fit. Touch input and the phone's user agent are separate:
    /// see [`touch`](Self::touch) and [`user_agent`](Self::user_agent), or give
    /// the launch `LaunchOptionsBuilder::mobile` to have every
    /// tab set up with all three.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn device_metrics(
        &self,
        metrics: DeviceMetrics,
        form_factor: impl Into<DeviceFormFactor>,
    ) -> Result<(), SeleniumBaseError> {
        let mobile = matches!(form_factor.into(), DeviceFormFactor::Mobile);
        self.tab
            .execute(
                "Emulation.setDeviceMetricsOverride",
                json!({
                    "width": metrics.width,
                    "height": metrics.height,
                    "deviceScaleFactor": metrics.pixel_ratio,
                    "mobile": mobile,
                }),
            )
            .await?;
        Ok(())
    }

    /// Removes the screen set by [`device_metrics`](Self::device_metrics), so
    /// the tab follows its window again.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn clear_device_metrics(&self) -> Result<(), SeleniumBaseError> {
        self.tab
            .execute("Emulation.clearDeviceMetricsOverride", json!({}))
            .await?;
        Ok(())
    }

    /// Turns touch emulation on (five touch points) or off, so
    /// `navigator.maxTouchPoints` and the touch events follow a phone.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn touch(&self, touch: impl Into<TouchSupport>) -> Result<(), SeleniumBaseError> {
        let params = match touch.into() {
            TouchSupport::Enabled => json!({ "enabled": true, "maxTouchPoints": 5 }),
            TouchSupport::Disabled => json!({ "enabled": false }),
        };
        self.tab
            .execute("Emulation.setTouchEmulationEnabled", params)
            .await?;
        Ok(())
    }

    /// Makes the page's `prefers-color-scheme` media query report `scheme`
    /// (`Emulation.setEmulatedMedia`); [`ColorScheme::NoPreference`] removes
    /// the override. One `Emulation.setEmulatedMedia` holds every media feature, so this
    /// also replaces the ones a fingerprint set (such as `MediaFeatures` in
    /// `seleniumbase-rs-stealth`): it sends the one feature.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn color_scheme(&self, scheme: ColorScheme) -> Result<(), SeleniumBaseError> {
        self.tab
            .execute(
                "Emulation.setEmulatedMedia",
                json!({
                    "features": [
                        { "name": "prefers-color-scheme", "value": scheme.media_value() }
                    ]
                }),
            )
            .await?;
        Ok(())
    }

    /// Overrides CSS media type and preference media features (`Emulation.setEmulatedMedia`).
    ///
    /// Passing a default [`MediaOptions`] clears media overrides.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn media(&self, options: &MediaOptions) -> Result<(), SeleniumBaseError> {
        self.tab
            .execute("Emulation.setEmulatedMedia", options.cdp_params())
            .await?;
        Ok(())
    }

    /// Emulates a mobile, tablet, or desktop device in one call (viewport metrics, touch input,
    /// and optional `User-Agent` / platform override), returning an
    /// [`EmulationGuard`](crate::sb_cdp::EmulationGuard) that restores the tab to its normal
    /// viewport when [`EmulationGuard::restore`](crate::sb_cdp::EmulationGuard::restore) is called
    /// or when dropped.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects any
    /// emulation override.
    pub async fn emulate_device(
        &self,
        device: &super::device_emulation::DeviceEmulation,
    ) -> Result<super::device_emulation::EmulationGuard, SeleniumBaseError> {
        let metrics = device.metrics();
        let touch_params = if device.has_touch() {
            json!({ "enabled": true, "maxTouchPoints": 5 })
        } else {
            json!({ "enabled": false })
        };
        self.tab
            .execute_ordered(vec![
                (
                    "Emulation.setDeviceMetricsOverride",
                    json!({
                        "width": metrics.width,
                        "height": metrics.height,
                        "deviceScaleFactor": metrics.pixel_ratio,
                        "mobile": device.is_mobile(),
                    }),
                ),
                ("Emulation.setTouchEmulationEnabled", touch_params),
            ])
            .await?;
        let mut guard =
            super::device_emulation::EmulationGuard::new(self.tab.clone(), device.touch_support());
        if let Some(ua) = device.user_agent_str() {
            if let Err(error) = self.user_agent(ua, device.platform_str()).await {
                if let Err(restore_err) = guard.restore().await {
                    tracing::debug!(
                        %restore_err,
                        "could not restore device emulation after user-agent override failed"
                    );
                }
                return Err(error);
            }
            guard.mark_user_agent_applied();
        }
        Ok(guard)
    }
}

impl Page {
    /// The cookie jar.
    #[must_use]
    pub fn cookies(&self) -> Cookies {
        Cookies::new(self.core().clone())
    }

    /// `localStorage` for the page's origin.
    #[must_use]
    pub fn local_storage(&self) -> Storage {
        Storage::new(self.core().clone(), StorageArea::Local)
    }

    /// `sessionStorage` for the page's origin.
    #[must_use]
    pub fn session_storage(&self) -> Storage {
        Storage::new(self.core().clone(), StorageArea::Session)
    }

    /// The window that holds this tab.
    #[must_use]
    pub fn window(&self) -> Window {
        Window::new(self.core().clone())
    }

    /// Overrides of the environment the tab reports to pages.
    #[must_use]
    pub fn emulation(&self) -> Emulation {
        Emulation::new(self.core().clone())
    }
}

#[cfg(test)]
mod tests {
    use super::super::types::{build_user_agent_metadata, normalize_locale};
    use serde_json::json;

    #[test]
    fn normalize_locale_handles_bcp47_forms() {
        assert_eq!(
            normalize_locale("en_us"),
            ("en-US".to_owned(), "en-US".to_owned())
        );
        assert_eq!(
            normalize_locale("en_US, fr_fr "),
            ("en-US,fr-FR".to_owned(), "en-US".to_owned())
        );
        assert_eq!(
            normalize_locale("es-419"),
            ("es-419".to_owned(), "es-419".to_owned())
        );
        assert_eq!(normalize_locale("de"), ("de".to_owned(), "de".to_owned()));
    }

    #[test]
    fn build_user_agent_metadata_extracts_chrome_client_hints() {
        let ua = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.8154.59 Safari/537.36";
        let meta = build_user_agent_metadata(ua, None).expect("chrome metadata");
        assert_eq!(meta["platform"], "macOS");
        assert_eq!(meta["platformVersion"], "10.15.7");
        assert_eq!(meta["architecture"], "arm");
        assert_eq!(meta["bitness"], "64");
        assert_eq!(meta["mobile"], false);
        assert_eq!(meta["fullVersion"], "159.0.8154.59");
        assert_eq!(meta["formFactors"], json!(["Desktop"]));
        let brands = meta["brands"]
            .as_array()
            .expect("JSON value should be an array");
        assert!(
            brands
                .iter()
                .any(|b| b["brand"] == "Not/A)Brand" && b["version"] == "8")
        );
        let full_versions = meta["fullVersionList"]
            .as_array()
            .expect("fullVersionList should be an array");
        assert!(
            full_versions
                .iter()
                .any(|b| b["brand"] == "Not/A)Brand" && b["version"] == "8.0.0.0")
        );
        assert!(
            brands
                .iter()
                .any(|b| b["brand"] == "Google Chrome" && b["version"] == "159")
        );
        assert!(build_user_agent_metadata("CustomAgent/1.0", None).is_none());
    }

    #[tokio::test]
    async fn emulation_media_dispatches_set_emulated_media() {
        use super::super::Browser;
        use super::super::types::{ColorScheme, MediaOptions, MediaType, ReducedMotion};

        let (browser, mock) = Browser::new_mocked();
        let page = browser.default_page().await.expect("page");
        let opts = MediaOptions::new()
            .media(MediaType::Print)
            .color_scheme(ColorScheme::Dark)
            .reduced_motion(ReducedMotion::Reduce);
        page.emulation().media(&opts).await.expect("media");

        let call = mock
            .calls_to("Emulation.setEmulatedMedia")
            .pop()
            .expect("emulated media call");
        assert_eq!(call.params["media"], "print");
        assert_eq!(
            call.params["features"],
            json!([
                { "name": "prefers-color-scheme", "value": "dark" },
                { "name": "prefers-reduced-motion", "value": "reduce" },
            ])
        );

        page.emulation()
            .media(&MediaOptions::default())
            .await
            .expect("clear media");
        let clear = mock
            .calls_to("Emulation.setEmulatedMedia")
            .pop()
            .expect("clear media call");
        assert_eq!(clear.params, json!({ "media": "", "features": [] }));
    }
}
