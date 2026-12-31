//! High-level device emulation presets and RAII restore guards for [`Emulation`](super::Emulation).

use serde_json::json;

use super::core::TabCore;
use crate::base::options::DeviceMetrics;
use crate::error::SeleniumBaseError;

/// Whether viewport emulation lays out the page as a mobile device or a desktop browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DeviceFormFactor {
    /// Desktop layout without mobile viewport meta handling.
    Desktop,
    /// Mobile layout honouring viewport meta tags and mobile text sizing.
    Mobile,
}

impl From<bool> for DeviceFormFactor {
    fn from(mobile: bool) -> Self {
        if mobile { Self::Mobile } else { Self::Desktop }
    }
}

/// Whether touch input emulation (`navigator.maxTouchPoints` and touch events) is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TouchSupport {
    /// Touch input emulation disabled.
    Disabled,
    /// Five-point touch input emulation enabled.
    Enabled,
}

impl From<bool> for TouchSupport {
    fn from(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}

/// Device emulation profile applied by [`Emulation::emulate_device`](super::Emulation::emulate_device).
///
/// Construct directly with [`DeviceEmulation::new`] / [`DeviceEmulation::desktop`], or look up
/// a built-in profile with [`DeviceEmulation::preset`].
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceEmulation {
    metrics: DeviceMetrics,
    form_factor: DeviceFormFactor,
    touch: TouchSupport,
    user_agent: Option<String>,
    platform: Option<String>,
}

impl DeviceEmulation {
    /// Built-in preset names accepted by [`preset`](Self::preset) (matched case-insensitively).
    pub const PRESET_NAMES: &'static [&'static str] = &[
        "iPhone 15",
        "iPhone 15 Pro",
        "iPhone 14",
        "iPad Pro",
        "Pixel 7",
        "Pixel 8",
        "Galaxy S24",
        "Desktop HD",
        "Desktop 4K",
    ];

    /// Creates a mobile device profile ([`DeviceFormFactor::Mobile`], [`TouchSupport::Enabled`]) with `metrics`.
    #[must_use]
    pub const fn new(metrics: DeviceMetrics) -> Self {
        Self {
            metrics,
            form_factor: DeviceFormFactor::Mobile,
            touch: TouchSupport::Enabled,
            user_agent: None,
            platform: None,
        }
    }

    /// Creates a desktop viewport profile ([`DeviceFormFactor::Desktop`], [`TouchSupport::Disabled`]) with `metrics`.
    #[must_use]
    pub const fn desktop(metrics: DeviceMetrics) -> Self {
        Self {
            metrics,
            form_factor: DeviceFormFactor::Desktop,
            touch: TouchSupport::Disabled,
            user_agent: None,
            platform: None,
        }
    }

    /// Looks up a built-in device preset by name (ASCII case-insensitive; spaces, hyphens, and
    /// underscores are treated equivalently).
    #[must_use]
    pub fn preset(name: &str) -> Option<Self> {
        let normalized: String = name
            .chars()
            .filter(|c| !matches!(c, ' ' | '-' | '_'))
            .flat_map(char::to_lowercase)
            .collect();
        match normalized.as_str() {
            "iphone15" | "iphone15pro" => Some(
                Self::new(DeviceMetrics::new(393, 852, 3.0))
                    .user_agent(
                        "Mozilla/5.0 (iPhone; CPU iPhone OS 17_4 like Mac OS X) \
                         AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.4 Mobile/15E148 Safari/604.1",
                    )
                    .platform("iPhone"),
            ),
            "iphone14" => Some(
                Self::new(DeviceMetrics::new(390, 844, 3.0))
                    .user_agent(
                        "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) \
                         AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1",
                    )
                    .platform("iPhone"),
            ),
            "ipadpro" => Some(
                Self::new(DeviceMetrics::new(1024, 1366, 2.0))
                    .user_agent(
                        "Mozilla/5.0 (iPad; CPU OS 17_4 like Mac OS X) \
                         AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.4 Mobile/15E148 Safari/604.1",
                    )
                    .platform("iPad"),
            ),
            "pixel7" | "pixel8" => Some(
                Self::new(DeviceMetrics::new(412, 915, 2.625))
                    .user_agent(
                        "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 \
                         (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36",
                    )
                    .platform("Linux armv8l"),
            ),
            "galaxys24" | "samsunggalaxys24" => Some(
                Self::new(DeviceMetrics::new(360, 780, 3.0))
                    .user_agent(
                        "Mozilla/5.0 (Linux; Android 14; SM-S921B) AppleWebKit/537.36 \
                         (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36",
                    )
                    .platform("Linux armv8l"),
            ),
            "desktophd" | "desktop" => Some(Self::desktop(DeviceMetrics::new(1920, 1080, 1.0))),
            "desktop4k" => Some(Self::desktop(DeviceMetrics::new(3840, 2160, 2.0))),
            _ => None,
        }
    }

    /// Replaces viewport dimensions and device scale factor while keeping preset metadata.
    #[must_use]
    pub const fn metrics_override(mut self, metrics: DeviceMetrics) -> Self {
        self.metrics = metrics;
        self
    }

    /// Sets whether mobile layout (viewport meta tag) is enabled.
    ///
    /// Accepts [`DeviceFormFactor`] (or `bool` via [`From<bool>`]).
    #[must_use]
    pub fn mobile(mut self, form_factor: impl Into<DeviceFormFactor>) -> Self {
        self.form_factor = form_factor.into();
        self
    }

    /// Sets whether touch input emulation is enabled.
    ///
    /// Accepts [`TouchSupport`] (or `bool` via [`From<bool>`]).
    #[must_use]
    pub fn touch(mut self, touch: impl Into<TouchSupport>) -> Self {
        self.touch = touch.into();
        self
    }

    /// Sets the emulated `User-Agent` header and `navigator.userAgent`.
    #[must_use]
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = Some(user_agent.into());
        self
    }

    /// Sets the emulated `navigator.platform`.
    #[must_use]
    pub fn platform(mut self, platform: impl Into<String>) -> Self {
        self.platform = Some(platform.into());
        self
    }

    /// Viewport dimensions and device scale factor.
    #[must_use]
    pub const fn metrics(&self) -> DeviceMetrics {
        self.metrics
    }

    /// Configured device form factor.
    #[must_use]
    pub const fn form_factor(&self) -> DeviceFormFactor {
        self.form_factor
    }

    /// Configured touch emulation setting.
    #[must_use]
    pub const fn touch_support(&self) -> TouchSupport {
        self.touch
    }

    /// Whether mobile layout emulation is enabled.
    #[must_use]
    pub const fn is_mobile(&self) -> bool {
        matches!(self.form_factor, DeviceFormFactor::Mobile)
    }

    /// Whether touch emulation is enabled.
    #[must_use]
    pub const fn has_touch(&self) -> bool {
        matches!(self.touch, TouchSupport::Enabled)
    }

    /// Optional `User-Agent` override.
    #[must_use]
    pub fn user_agent_str(&self) -> Option<&str> {
        self.user_agent.as_deref()
    }

    /// Optional `navigator.platform` override.
    #[must_use]
    pub fn platform_str(&self) -> Option<&str> {
        self.platform.as_deref()
    }
}

/// RAII guard returned by [`Emulation::emulate_device`](super::Emulation::emulate_device).
///
/// Clears device metrics, touch emulation, and user-agent overrides when
/// [`restore`](Self::restore) is awaited, or best-effort on drop.
#[derive(Debug)]
pub struct EmulationGuard {
    tab: TabCore,
    touch: TouchSupport,
    had_user_agent: bool,
    restored: bool,
}

impl EmulationGuard {
    pub(super) const fn new(tab: TabCore, touch: TouchSupport) -> Self {
        Self {
            tab,
            touch,
            had_user_agent: false,
            restored: false,
        }
    }

    pub(super) const fn mark_user_agent_applied(&mut self) {
        self.had_user_agent = true;
    }

    /// Restores the tab's viewport metrics, touch state, and user-agent override.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects any
    /// restore command.
    pub async fn restore(mut self) -> Result<(), SeleniumBaseError> {
        self.restored = true;
        restore_emulation(&self.tab, self.touch, self.had_user_agent).await
    }
}

async fn restore_emulation(
    tab: &TabCore,
    touch: TouchSupport,
    had_user_agent: bool,
) -> Result<(), SeleniumBaseError> {
    let mut commands = Vec::with_capacity(3);
    commands.push(("Emulation.clearDeviceMetricsOverride", json!({})));
    if touch == TouchSupport::Enabled {
        commands.push((
            "Emulation.setTouchEmulationEnabled",
            json!({ "enabled": false }),
        ));
    }
    if had_user_agent {
        let clear_ua = "";
        commands.push((
            "Emulation.setUserAgentOverride",
            json!({ "userAgent": clear_ua }),
        ));
    }
    tab.execute_ordered(commands).await?;
    Ok(())
}

impl Drop for EmulationGuard {
    fn drop(&mut self) {
        if self.restored {
            return;
        }
        self.restored = true;
        let tab = self.tab.clone();
        let touch = self.touch;
        let had_user_agent = self.had_user_agent;
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                if let Err(error) = restore_emulation(&tab, touch, had_user_agent).await {
                    tracing::debug!(%error, "could not restore device emulation on drop");
                }
            });
        }
    }
}
