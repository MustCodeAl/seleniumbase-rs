use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

pub(crate) const DEFAULT_STARTUP_TIMEOUT: Duration = Duration::from_secs(20);

/// How often to look for the endpoint file while the browser starts.
pub(super) const STARTUP_POLL_INTERVAL: Duration = Duration::from_millis(5);

/// How long one look at a fixed port's `/json/version` may take.
pub(super) const VERSION_PROBE_TIMEOUT: Duration = Duration::from_millis(500);

pub use crate::base::net::Proxy;

/// Which browser binary to launch.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum BrowserSource {
    /// Google Chrome, found on this machine.
    #[default]
    Chrome,
    /// Chromium, found on this machine.
    Chromium,
    /// Another Chromium-based browser kind (`Edge`, `Brave`, `Opera`, `Vivaldi`,
    /// `Comet`, `ChromeForTesting`, `ChromeHeadlessShell`), located via
    /// [`crate::base::binaries::locate`].
    Kind(crate::base::kind::Browser),
    /// The binary at this path.
    Path(PathBuf),
}

impl BrowserSource {
    /// Maps a [`crate::base::kind::Browser`] into its launch source variant.
    pub(super) const fn from_kind(kind: crate::base::kind::Browser) -> Self {
        match kind {
            crate::base::kind::Browser::Chrome => Self::Chrome,
            crate::base::kind::Browser::Chromium => Self::Chromium,
            other => Self::Kind(other),
        }
    }
}

/// How the browser profile is presented.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ProfileMode {
    /// A regular profile.
    #[default]
    Standard,
    /// An incognito window.
    Incognito,
    /// Ephemeral session isolated from user data and history.
    Guest,
}

/// A string that never prints itself, for a proxy URL that may hold a password.
#[derive(Clone)]
pub(crate) struct Redacted(pub(crate) String);

impl fmt::Debug for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Redacted(..)")
    }
}

/// Emulation overrides applied automatically to attached `worker`,
/// `shared_worker`, and `service_worker` targets before they resume.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkerOverrides {
    user_agent: Option<String>,
    accept_language: Option<String>,
    platform: Option<String>,
    hardware_concurrency: Option<u32>,
    locale: Option<String>,
    timezone_id: Option<String>,
}

impl WorkerOverrides {
    /// Creates an empty set of worker emulation overrides.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets `Emulation.setUserAgentOverride`'s `userAgent`.
    #[must_use]
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = Some(user_agent.into());
        self
    }

    /// Sets `Emulation.setUserAgentOverride`'s `acceptLanguage`.
    #[must_use]
    pub fn accept_language(mut self, accept_language: impl Into<String>) -> Self {
        self.accept_language = Some(accept_language.into());
        self
    }

    /// Sets `Emulation.setUserAgentOverride`'s `platform`.
    #[must_use]
    pub fn platform(mut self, platform: impl Into<String>) -> Self {
        self.platform = Some(platform.into());
        self
    }

    /// Sets `Emulation.setHardwareConcurrencyOverride`.
    #[must_use]
    pub fn hardware_concurrency(mut self, cores: u32) -> Self {
        self.hardware_concurrency = Some(cores);
        self
    }

    /// Sets `Emulation.setLocaleOverride`.
    #[must_use]
    pub fn locale(mut self, locale: impl Into<String>) -> Self {
        self.locale = Some(locale.into());
        self
    }

    /// Sets `Emulation.setTimezoneOverride`.
    #[must_use]
    pub fn timezone_id(mut self, timezone_id: impl Into<String>) -> Self {
        self.timezone_id = Some(timezone_id.into());
        self
    }

    /// Configured user-agent override, if any.
    #[must_use]
    pub fn user_agent_value(&self) -> Option<&str> {
        self.user_agent.as_deref()
    }

    /// Configured `Accept-Language` override, if any.
    #[must_use]
    pub fn accept_language_value(&self) -> Option<&str> {
        self.accept_language.as_deref()
    }

    /// Configured platform override, if any.
    #[must_use]
    pub fn platform_value(&self) -> Option<&str> {
        self.platform.as_deref()
    }

    /// Configured `navigator.hardwareConcurrency` override, if any.
    #[must_use]
    pub fn hardware_concurrency_value(&self) -> Option<u32> {
        self.hardware_concurrency
    }

    /// Configured locale override, if any.
    #[must_use]
    pub fn locale_value(&self) -> Option<&str> {
        self.locale.as_deref()
    }

    /// Configured timezone override, if any.
    #[must_use]
    pub fn timezone_id_value(&self) -> Option<&str> {
        self.timezone_id.as_deref()
    }
}
