use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

pub(super) const DEFAULT_STARTUP_TIMEOUT: Duration = Duration::from_secs(20);

/// How often to look for the endpoint file while the browser starts.
pub(super) const STARTUP_POLL_INTERVAL: Duration = Duration::from_millis(50);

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
    /// The binary at this path.
    Path(PathBuf),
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
