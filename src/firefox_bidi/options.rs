//! Launch and connection options for driverless Firefox WebDriver BiDi.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use crate::sb_cdp::DEFAULT_STARTUP_TIMEOUT;

const DEFAULT_COMMAND_TIMEOUT: Duration = Duration::from_secs(30);

/// Configuration for [`FirefoxBidiBrowser`](super::FirefoxBidiBrowser).
#[derive(Debug, Clone)]
pub struct FirefoxBidiOptions {
    pub(crate) executable_path: Option<PathBuf>,
    pub(crate) ws_url: Option<String>,
    pub(crate) headless: bool,
    pub(crate) user_data_dir: Option<PathBuf>,
    pub(crate) debugging_port: u16,
    pub(crate) extra_args: Vec<String>,
    pub(crate) prefs: BTreeMap<String, Value>,
    pub(crate) startup_timeout: Duration,
    pub(crate) command_timeout: Duration,
}

impl Default for FirefoxBidiOptions {
    fn default() -> Self {
        Self {
            executable_path: None,
            ws_url: None,
            headless: cfg!(target_os = "linux"),
            user_data_dir: None,
            debugging_port: 0,
            extra_args: Vec::new(),
            prefs: BTreeMap::new(),
            startup_timeout: DEFAULT_STARTUP_TIMEOUT,
            command_timeout: DEFAULT_COMMAND_TIMEOUT,
        }
    }
}

impl FirefoxBidiOptions {
    /// Starts building [`FirefoxBidiOptions`].
    #[must_use]
    pub fn builder() -> FirefoxBidiOptionsBuilder {
        FirefoxBidiOptionsBuilder::default()
    }

    /// Configured Firefox executable path override, if any.
    #[must_use]
    pub fn executable_path(&self) -> Option<&PathBuf> {
        self.executable_path.as_ref()
    }

    /// Existing WebDriver BiDi WebSocket URL to attach to, if set.
    #[must_use]
    pub fn ws_url(&self) -> Option<&str> {
        self.ws_url.as_deref()
    }

    /// Whether Firefox will launch in `--headless` mode.
    #[must_use]
    pub fn is_headless(&self) -> bool {
        self.headless
    }

    /// Configured profile directory override, if any.
    #[must_use]
    pub fn user_data_dir(&self) -> Option<&PathBuf> {
        self.user_data_dir.as_ref()
    }

    /// Configured remote debugging port (`0` selects an ephemeral port).
    #[must_use]
    pub fn debugging_port(&self) -> u16 {
        self.debugging_port
    }
}

/// Fluent configuration builder that customizes Firefox binary discovery,
/// headless mode, `user.js` preferences, and startup/command timeouts.
#[derive(Debug, Clone, Default)]
pub struct FirefoxBidiOptionsBuilder {
    inner: FirefoxBidiOptions,
}

impl FirefoxBidiOptionsBuilder {
    /// Overrides the Firefox binary path instead of discovering it automatically.
    #[must_use]
    pub fn executable_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.inner.executable_path = Some(path.into());
        self
    }

    /// Connects to an already-running Firefox WebDriver BiDi WebSocket endpoint
    /// (`ws://127.0.0.1:<port>/session`) instead of spawning Firefox.
    #[must_use]
    pub fn ws_url(mut self, url: impl Into<String>) -> Self {
        self.inner.ws_url = Some(url.into());
        self
    }

    /// Enables or disables `--headless`.
    #[must_use]
    pub fn headless(mut self, headless: bool) -> Self {
        self.inner.headless = headless;
        self
    }

    /// Uses `dir` as the Firefox `--profile` directory instead of a temporary directory.
    #[must_use]
    pub fn user_data_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.inner.user_data_dir = Some(dir.into());
        self
    }

    /// Sets the `--remote-debugging-port` (`0` picks a free ephemeral port).
    #[must_use]
    pub fn debugging_port(mut self, port: u16) -> Self {
        self.inner.debugging_port = port;
        self
    }

    /// Appends an extra command-line argument passed to Firefox.
    #[must_use]
    pub fn extra_arg(mut self, arg: impl Into<String>) -> Self {
        self.inner.extra_args.push(arg.into());
        self
    }

    /// Sets a Firefox preference written into `user.js` before launch.
    #[must_use]
    pub fn pref(mut self, key: impl Into<String>, value: Value) -> Self {
        self.inner.prefs.insert(key.into(), value);
        self
    }

    /// Sets how long launch waits for Firefox's BiDi port to accept connections.
    #[must_use]
    pub fn startup_timeout(mut self, timeout: Duration) -> Self {
        self.inner.startup_timeout = timeout;
        self
    }

    /// Sets the per-command WebDriver BiDi response timeout.
    #[must_use]
    pub fn command_timeout(mut self, timeout: Duration) -> Self {
        self.inner.command_timeout = timeout;
        self
    }

    /// Finalizes the configured options, keeping default timeouts and ephemeral
    /// port selection for any fields left unset.
    #[must_use]
    pub fn build(self) -> FirefoxBidiOptions {
        self.inner
    }
}
