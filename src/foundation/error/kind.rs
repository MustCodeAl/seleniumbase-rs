use thiserror::Error;

use super::driver::DriverError;

/// What went wrong: the [`kind`](crate::error::SeleniumBaseError::kind) of a [`SeleniumBaseError`](crate::error::SeleniumBaseError).
///
/// Match on it through [`SeleniumBaseError::kind`](crate::error::SeleniumBaseError::kind); the enum is `#[non_exhaustive]`, so a
/// kind added later is not a breaking change and a `match` needs a `_` arm. The structured
/// kinds carry what the failure was about (selectors, URLs, binary
/// paths, durations, HTTP status codes) so errors are actionable for both
/// humans and retry logic.
///
/// `{}` prints the kind's message, the text the error prints too.
/// The advice for each kind is [`SeleniumBaseError::hint`](crate::error::SeleniumBaseError::hint).
/// A kind becomes an error with `SeleniumBaseError::from(kind)` or one of its constructors.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The requested element could not be located.
    #[error("element not found: {selector} (strategy: {strategy})")]
    ElementNotFound {
        /// Locator expression passed to the lookup call.
        selector: String,
        /// Locator strategy used to interpret `selector` (for example `css` or `xpath`).
        strategy: String,
    },

    /// The element was located but is not currently interactable.
    #[error("element not interactable: {selector} ({reason})")]
    ElementNotInteractable {
        /// Locator expression for the target element.
        selector: String,
        /// Cause reported by the browser (such as obscured, disabled, or zero-sized).
        reason: String,
    },

    /// A previously located element became stale before it could be used.
    #[error("stale element reference: {selector}")]
    StaleElement {
        /// Locator expression that originally resolved the detached DOM node.
        selector: String,
    },

    /// A strict locator matched more than one element, so it did not guess
    /// which one was meant.
    #[error("strict mode violation: {selector} matched {count} elements")]
    StrictModeViolation {
        /// Locator expression that resolved ambiguously.
        selector: String,
        /// Total number of DOM elements matched in the active document or frame.
        count: usize,
    },

    /// The selector string itself is malformed or unsupported.
    #[error("invalid selector: {0}")]
    InvalidSelector(String),

    /// A wait condition timed out.
    #[error("wait timeout: {0}")]
    WaitTimeout(String),

    /// The browser process could not be started.
    #[error("failed to launch browser binary '{binary}': {reason}")]
    BrowserLaunch {
        /// Executable path or command name that failed to start.
        binary: String,
        /// Diagnostic detail from spawning or probing the browser process.
        reason: String,
    },

    /// The browser session disconnected unexpectedly.
    #[error("browser disconnected: {reason}")]
    BrowserDisconnected {
        /// Diagnostic detail explaining how or why the session closed.
        reason: String,
    },

    /// An operation was attempted before a session was started.
    #[error("no active browser session")]
    SessionNotStarted,

    /// Navigation to a URL failed.
    #[error("navigation to '{url}' failed: {reason}")]
    Navigation {
        /// Target page address passed to the navigation call.
        url: String,
        /// Failure detail returned by the browser or transport layer.
        reason: String,
    },

    /// The WebDriver engine's driver failed a command, or could not be reached.
    ///
    /// [`DriverError::kind`] says what kind of failure the driver reported, and the
    /// [`DriverError`] is the [`source`](std::error::Error::source) of the error. Two of its
    /// answers are not this kind, because they need no context: `invalid session id` is
    /// [`BrowserDisconnected`](Self::BrowserDisconnected) and `invalid selector` is
    /// [`InvalidSelector`](Self::InvalidSelector).
    #[error("webdriver command failed: {0}")]
    WebDriver(#[source] DriverError),

    /// The Chrome DevTools Protocol backend returned an error.
    #[error("CDP driver error: {0}")]
    CdpDriver(String),

    /// The Playwright backend returned an error.
    #[error("playwright error: {0}")]
    Playwright(String),

    /// A binary patch operation failed.
    #[error("binary patch failed for '{path}': {reason}")]
    Patcher {
        /// Filesystem path of the driver or browser binary being patched.
        path: String,
        /// Failure detail explaining why reading, matching, or writing failed.
        reason: String,
    },

    /// A stealth / anti-detection operation failed.
    #[error("stealth error: {reason}")]
    Stealth {
        /// Diagnostic detail from the stealth script or CDP override.
        reason: String,
    },

    /// A network request failed.
    #[error("network request to '{url}' failed ({status}): {reason}")]
    Network {
        /// Request URL that failed or returned an error status.
        url: String,
        /// HTTP status code received, or `0` when no HTTP response arrived.
        status: u16,
        /// Transport or protocol failure detail.
        reason: String,
    },

    /// A file download failed.
    #[error("download failed for '{url}': {reason}")]
    Download {
        /// Remote URL of the file that could not be fetched.
        url: String,
        /// Transport, HTTP, or filesystem failure detail.
        reason: String,
    },

    /// An operating-system I/O call failed; `?` on a [`std::io::Error`] gives this kind,
    /// and the error is the [`source`](std::error::Error::source).
    #[error("I/O error: {0}")]
    Io(#[source] std::io::Error),

    /// JSON could not be read or written; `?` on a [`serde_json::Error`] gives this kind,
    /// and the error is the [`source`](std::error::Error::source).
    #[error("JSON error: {0}")]
    Json(#[source] serde_json::Error),

    /// Parsing an unstructured value failed.
    #[error("parse error: expected {expected}, got '{input}'")]
    Parse {
        /// Raw text that could not be parsed.
        input: String,
        /// Description of the accepted syntax or value range.
        expected: String,
    },

    /// The supplied configuration is invalid.
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    /// An explicit assertion helper evaluated to false against the live page.
    #[error("assertion failed: {0}")]
    AssertionFailed(String),

    /// The requested operation is not supported in the current configuration.
    #[error("unsupported operation: {0}")]
    Unsupported(String),

    /// GUI input simulation failed.
    #[error("GUI input error: {0}")]
    Gui(String),

    /// A CAPTCHA widget was found and pressed but the page never showed it
    /// cleared.
    #[error("{captcha} was not cleared after {attempts} attempt(s): {reason}")]
    Captcha {
        /// The widget, such as `Cloudflare Turnstile`.
        captcha: String,
        /// How many times it was pressed.
        attempts: u32,
        /// What was seen instead of a cleared widget.
        reason: String,
    },

    /// Screenshot capture failed.
    #[error("screenshot error: {0}")]
    Screenshot(String),

    /// PDF generation or extraction failed.
    #[error("PDF error: {0}")]
    Pdf(String),

    /// Multi-factor authentication / TOTP error.
    #[error("authentication error: {0}")]
    Authentication(String),

    /// MCP server tool execution failed.
    #[error("MCP tool '{tool}' failed: {reason}")]
    Mcp {
        /// Registered MCP tool name that returned an error.
        tool: String,
        /// Failure detail returned by the tool handler or server transport.
        reason: String,
    },

    /// Python-to-Rust migration/import error.
    #[error("Python migration error: {0}")]
    PythonMigration(String),

    /// Browser test lifecycle helper encountered a failure.
    #[error("browser test lifecycle failed: {0}")]
    TestLifecycle(String),

    /// The embedded results or profile database failed. When the database driver failed, its
    /// error is the [`source`](std::error::Error::source) and the text is its message.
    #[error("database error: {0}")]
    Database(String),

    /// A plugin (feature `plugins`) refused to go on, or one of its
    /// hooks failed, so the launch or the tab it was preparing was stopped. An error
    /// converted from a plugin error keeps it as the [`source`](std::error::Error::source).
    #[error("plugin error: {reason}")]
    Plugin {
        /// The plugin's name, or empty when the error does not name one.
        plugin: String,
        /// What went wrong, as the plugin set reported it.
        reason: String,
    },

    /// An operation failed. `context` names the step, and the cause is the
    /// [`source`](std::error::Error::source) of the [`SeleniumBaseError`](crate::error::SeleniumBaseError), whose `{}`
    /// prints `context: cause`.
    ///
    /// [`ResultExt::sb_context`](crate::error::ResultExt::sb_context) makes it. The category, exit status, hint and predicates of
    /// the error are those of the cause when the cause is a [`SeleniumBaseError`](crate::error::SeleniumBaseError).
    #[error("{context}")]
    Context {
        /// What the caller was doing.
        context: String,
    },
}

impl ErrorKind {
    /// Whether a retry may succeed: [`SeleniumBaseError::is_transient`](crate::error::SeleniumBaseError::is_transient).
    pub(super) fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::BrowserDisconnected { .. }
                | Self::Network { .. }
                | Self::Download { .. }
                | Self::WaitTimeout(_)
        )
    }

    /// Whether an element could not be found or used: [`SeleniumBaseError::is_element_error`](crate::error::SeleniumBaseError::is_element_error).
    pub(super) fn is_element_error(&self) -> bool {
        matches!(
            self,
            Self::ElementNotFound { .. }
                | Self::ElementNotInteractable { .. }
                | Self::StaleElement { .. }
                | Self::StrictModeViolation { .. }
                | Self::InvalidSelector(_)
        )
    }

    /// The stable tag of [`SeleniumBaseError::category`](crate::error::SeleniumBaseError::category).
    pub(super) fn category(&self) -> &'static str {
        match self {
            Self::ElementNotFound { .. } => "element_not_found",
            Self::ElementNotInteractable { .. } => "element_not_interactable",
            Self::StaleElement { .. } => "stale_element",
            Self::StrictModeViolation { .. } => "strict_mode_violation",
            Self::InvalidSelector(_) => "invalid_selector",
            Self::WaitTimeout(_) => "wait_timeout",
            Self::BrowserLaunch { .. } => "browser_launch",
            Self::BrowserDisconnected { .. } => "browser_disconnected",
            Self::SessionNotStarted => "session_not_started",
            Self::Navigation { .. } => "navigation",
            Self::WebDriver(_) => "webdriver",
            Self::CdpDriver(_) => "cdp_driver",
            Self::Playwright(_) => "playwright",
            Self::Patcher { .. } => "patcher",
            Self::Stealth { .. } => "stealth",
            Self::Network { .. } => "network",
            Self::Download { .. } => "download",
            Self::Io(_) => "io",
            Self::Json(_) => "json",
            Self::Parse { .. } => "parse",
            Self::InvalidConfig(_) => "invalid_config",
            Self::AssertionFailed(_) => "assertion_failed",
            Self::Unsupported(_) => "unsupported",
            Self::Gui(_) => "gui",
            Self::Captcha { .. } => "captcha",
            Self::Screenshot(_) => "screenshot",
            Self::Pdf(_) => "pdf",
            Self::Authentication(_) => "authentication",
            Self::Mcp { .. } => "mcp",
            Self::PythonMigration(_) => "python_migration",
            Self::TestLifecycle(_) => "test_lifecycle",
            Self::Database(_) => "database",
            Self::Plugin { .. } => "plugin",
            Self::Context { .. } => "context",
        }
    }

    /// The process exit status of [`SeleniumBaseError::exit_code`](crate::error::SeleniumBaseError::exit_code).
    pub(super) fn exit_code(&self) -> u8 {
        match self {
            Self::AssertionFailed(_) | Self::TestLifecycle(_) => 1,
            Self::InvalidConfig(_)
            | Self::InvalidSelector(_)
            | Self::Parse { .. }
            | Self::Json(_)
            | Self::Unsupported(_)
            | Self::PythonMigration(_)
            | Self::Context { .. } => 2,
            Self::ElementNotFound { .. }
            | Self::ElementNotInteractable { .. }
            | Self::StaleElement { .. }
            | Self::StrictModeViolation { .. }
            | Self::WaitTimeout(_) => 3,
            Self::BrowserLaunch { .. }
            | Self::BrowserDisconnected { .. }
            | Self::SessionNotStarted
            | Self::WebDriver(_)
            | Self::CdpDriver(_)
            | Self::Playwright(_)
            | Self::Patcher { .. }
            | Self::Stealth { .. }
            | Self::Gui(_)
            | Self::Screenshot(_)
            | Self::Pdf(_)
            | Self::Plugin { .. } => 4,
            Self::Navigation { .. }
            | Self::Network { .. }
            | Self::Download { .. }
            | Self::Captcha { .. }
            | Self::Authentication(_) => 5,
            Self::Io(_) | Self::Database(_) => 6,
            Self::Mcp { .. } => 7,
        }
    }
}
