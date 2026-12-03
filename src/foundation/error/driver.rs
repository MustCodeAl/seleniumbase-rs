use thiserror::Error;

#[cfg(doc)]
use super::{ErrorKind, SeleniumBaseError};

/// What the driver (chromedriver, geckodriver, msedgedriver, ...) answered when it failed a
/// command: what [`ErrorKind::WebDriver`] holds.
///
/// [`kind`](Self::kind) says what kind of failure it was, in this crate's words, and
/// [`message`](Self::message) is the driver's own text, which `{}` prints. The error of the
/// WebDriver library that carried the answer is kept as the
/// [`source`](std::error::Error::source); no public item names its type.
///
/// Two answers are not here, because they need no context and have a variant of their own:
/// `invalid session id` is [`ErrorKind::BrowserDisconnected`] and `invalid selector` is
/// [`ErrorKind::InvalidSelector`].
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::{DriverErrorKind, ErrorKind, SeleniumBaseError};
///
/// /// Whether a failed alert call only found that no alert was open.
/// fn no_alert_was_open(error: &SeleniumBaseError) -> bool {
///     matches!(
///         error.kind(),
///         ErrorKind::WebDriver(driver) if driver.kind() == DriverErrorKind::AlertNotFound
///     )
/// }
///
/// assert!(!no_alert_was_open(&SeleniumBaseError::session_not_started()));
/// ```
#[derive(Debug, Error)]
#[error("{message}")]
pub struct DriverError {
    kind: DriverErrorKind,
    message: String,
    #[source]
    source: Option<Box<dyn std::error::Error + Send + Sync + 'static>>,
}

impl DriverError {
    /// What kind of failure the driver reported.
    #[must_use]
    pub fn kind(&self) -> DriverErrorKind {
        self.kind
    }

    /// The driver's own words for the failure.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// A driver error of `kind` that says `message`, with no WebDriver library error behind it.
    #[cfg_attr(
        all(not(feature = "mcp-server"), not(test)),
        expect(
            dead_code,
            reason = "only the dev MCP server builds a DriverError by hand"
        )
    )]
    pub(crate) fn new(kind: DriverErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            source: None,
        }
    }

    #[cfg(feature = "webdriver")]
    pub(super) fn with_source(
        kind: DriverErrorKind,
        message: String,
        source: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self {
            kind,
            message,
            source: Some(Box::new(source)),
        }
    }
}

/// What kind of failure the driver reported for a command: the cases of
/// [`DriverError::kind`].
///
/// Where a variant of [`SeleniumBaseError`] means the same thing, the kind has its name: the
/// variant is what this crate found out (with the selector, or the browser), the kind is what
/// the driver said. The enum is `#[non_exhaustive]`, so a case added later is not a breaking
/// change; match with a `_` arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DriverErrorKind {
    /// No element matched (`no such element`). Python's `NoSuchElementException`.
    ElementNotFound,
    /// The element is no longer in the page (`stale element reference`). Python's
    /// `StaleElementReferenceException`.
    StaleElement,
    /// The element cannot be used: it is hidden or disabled, another element covers it
    /// (`element click intercepted`), it is in an invalid state or its move target is out of
    /// bounds. Python's `ElementNotInteractableException`, `ElementClickInterceptedException`,
    /// `InvalidElementStateException` and `MoveTargetOutOfBoundsException`.
    ElementNotInteractable,
    /// There is no such iframe (`no such frame`). Python's `NoSuchFrameException`.
    FrameNotFound,
    /// There is no such window or tab (`no such window`). Python's `NoSuchWindowException`.
    WindowNotFound,
    /// No alert is open (`no such alert`). Python's `NoAlertPresentException`.
    AlertNotFound,
    /// The page has no cookie of that name (`no such cookie`). Python's `get_cookie` answers
    /// `None` for it, and so does this crate's.
    CookieNotFound,
    /// A script the page ran threw an error (`javascript error`).
    ScriptFailed,
    /// The driver's command or script ran out of time (`timeout`, `script timeout`). This is
    /// not [`ErrorKind::WaitTimeout`]: that one is a wait of this crate running out.
    /// Python's `TimeoutException`.
    TimedOut,
    /// The driver could not start the browser (`session not created`). Python's
    /// `SessionNotCreatedException`.
    BrowserLaunch,
    /// The driver refused an argument of the command: a URL it cannot parse, a cookie for
    /// another domain, a value of the wrong type. Python's `InvalidArgumentException`.
    InvalidArgument,
    /// The driver could not be reached, or its answer did not arrive. Python's
    /// `WebDriverException`.
    Unreachable,
    /// Any other answer, and any case the WebDriver library adds later. Python's
    /// `WebDriverException`.
    Other,
}
