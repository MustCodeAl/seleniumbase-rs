use super::driver::DriverErrorKind;
use super::kind::ErrorKind;

/// Recommended recovery strategy for a [`SeleniumBaseError`](crate::error::SeleniumBaseError).
///
/// Returned by [`SeleniumBaseError::remediation`](crate::error::SeleniumBaseError::remediation) and [`ErrorKind::remediation`]
/// so retry layers, browser plugins, and downstream orchestrators share one
/// consistent classification instead of matching on ad-hoc error strings.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[non_exhaustive]
pub enum ErrorRemediation {
    /// Transient failure (timeout, network/download/navigation hiccup, stale or
    /// temporarily uninteractable element): safe to retry with backoff or re-find.
    Retry,
    /// The browser session is absent or crashed: launch or reconnect a fresh session.
    RestartSession,
    /// A bot-protection CAPTCHA blocked progress: solve the challenge before retrying.
    SolveChallenge,
    /// Caller-provided input (config, selector, JSON, argument, unsupported mode,
    /// or non-unique strict locator) is invalid: retrying cannot fix it.
    FixInput,
    /// Terminal or domain-specific failure (assertion failed, auth failure, missing
    /// element after wait, I/O, database, plugin, or driver protocol failure).
    Terminal,
}

impl ErrorRemediation {
    /// Stable lowercase identifier for logs and metrics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Retry => "retry",
            Self::RestartSession => "restart_session",
            Self::SolveChallenge => "solve_challenge",
            Self::FixInput => "fix_input",
            Self::Terminal => "terminal",
        }
    }

    /// Whether retrying the same step directly (with backoff) is expected to help.
    #[must_use]
    pub const fn is_retryable(self) -> bool {
        matches!(self, Self::Retry)
    }
}

impl std::fmt::Display for ErrorRemediation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What the predicates and the advice of [`SeleniumBaseError`](crate::error::SeleniumBaseError) say for one kind. The error's
/// methods call these on the kind of the innermost error a context chain wraps, so a
/// [`Context`](Self::Context) answers for itself only when its cause is not one of ours.
impl ErrorKind {
    /// Recommended recovery strategy for this error kind; see
    /// [`SeleniumBaseError::remediation`](crate::error::SeleniumBaseError::remediation).
    #[must_use]
    pub fn remediation(&self) -> ErrorRemediation {
        match self {
            Self::StaleElement { .. }
            | Self::ElementNotInteractable { .. }
            | Self::WaitTimeout(_)
            | Self::Navigation { .. }
            | Self::Network { .. }
            | Self::Download { .. } => ErrorRemediation::Retry,
            Self::BrowserDisconnected { .. } | Self::SessionNotStarted => {
                ErrorRemediation::RestartSession
            }
            Self::Captcha { .. } => ErrorRemediation::SolveChallenge,
            Self::InvalidSelector(_)
            | Self::StrictModeViolation { .. }
            | Self::InvalidConfig(_)
            | Self::Parse { .. }
            | Self::Json(_)
            | Self::Unsupported(_)
            | Self::PythonMigration(_) => ErrorRemediation::FixInput,
            Self::WebDriver(driver) => match driver.kind() {
                DriverErrorKind::StaleElement
                | DriverErrorKind::ElementNotInteractable
                | DriverErrorKind::TimedOut
                | DriverErrorKind::Unreachable => ErrorRemediation::Retry,
                DriverErrorKind::BrowserLaunch => ErrorRemediation::RestartSession,
                DriverErrorKind::InvalidArgument => ErrorRemediation::FixInput,
                _ => ErrorRemediation::Terminal,
            },
            Self::ElementNotFound { .. }
            | Self::BrowserLaunch { .. }
            | Self::CdpDriver(_)
            | Self::Playwright(_)
            | Self::Patcher { .. }
            | Self::Stealth { .. }
            | Self::Io(_)
            | Self::AssertionFailed(_)
            | Self::Gui(_)
            | Self::Screenshot(_)
            | Self::Pdf(_)
            | Self::Authentication(_)
            | Self::Mcp { .. }
            | Self::TestLifecycle(_)
            | Self::Database(_)
            | Self::Plugin { .. }
            | Self::Context { .. } => ErrorRemediation::Terminal,
        }
    }
}
