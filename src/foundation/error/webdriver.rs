use thirtyfour::error::{WebDriverError, WebDriverErrorInner};

use super::driver::{DriverError, DriverErrorKind};
use super::kind::ErrorKind;

fn element_driver_kind(inner: &WebDriverErrorInner) -> Option<DriverErrorKind> {
    use DriverErrorKind as Kind;
    use WebDriverErrorInner as Inner;
    match inner {
        Inner::NoSuchElement(_) => Some(Kind::ElementNotFound),
        Inner::StaleElementReference(_) => Some(Kind::StaleElement),
        Inner::ElementNotInteractable(_)
        | Inner::ElementClickIntercepted(_)
        | Inner::InvalidElementState(_)
        | Inner::MoveTargetOutOfBounds(_) => Some(Kind::ElementNotInteractable),
        _ => None,
    }
}

fn target_driver_kind(inner: &WebDriverErrorInner) -> Option<DriverErrorKind> {
    use DriverErrorKind as Kind;
    use WebDriverErrorInner as Inner;
    match inner {
        Inner::NoSuchFrame(_) => Some(Kind::FrameNotFound),
        Inner::NoSuchWindow(_) => Some(Kind::WindowNotFound),
        Inner::NoSuchAlert(_) => Some(Kind::AlertNotFound),
        Inner::NoSuchCookie(_) => Some(Kind::CookieNotFound),
        Inner::JavascriptError(_) => Some(Kind::ScriptFailed),
        _ => None,
    }
}

fn transport_and_input_driver_kind(inner: &WebDriverErrorInner) -> DriverErrorKind {
    use DriverErrorKind as Kind;
    use WebDriverErrorInner as Inner;
    match inner {
        Inner::Timeout(_) | Inner::WebDriverTimeout(_) | Inner::ScriptTimeout(_) => Kind::TimedOut,
        Inner::SessionNotCreated(_) => Kind::BrowserLaunch,
        Inner::InvalidArgument(_)
        | Inner::InvalidUrl(_)
        | Inner::InvalidCookieDomain(_)
        | Inner::UnableToSetCookie(_) => Kind::InvalidArgument,
        Inner::RequestFailed(_) | Inner::HttpError(_) | Inner::IoError(_) => Kind::Unreachable,
        _ => Kind::Other,
    }
}

/// What kind of failure `error` is.
///
/// The WebDriver library's enum is `#[non_exhaustive]`, so a case this crate does not know is
/// [`DriverErrorKind::Other`].
pub(crate) fn driver_kind(error: &WebDriverError) -> DriverErrorKind {
    let inner = error.as_inner();
    element_driver_kind(inner)
        .or_else(|| target_driver_kind(inner))
        .unwrap_or_else(|| transport_and_input_driver_kind(inner))
}

/// `message` on one line: without the page data and the stack trace that the driver adds, and
/// with its lines joined by single spaces.
fn summarize(message: &str) -> String {
    message
        .lines()
        .take_while(|line| {
            let line = line.trim_start();
            !(line.starts_with("Stacktrace:") || line.starts_with("Data:"))
        })
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

impl DriverError {
    /// The answer `error` carries, with the error kept as the source.
    pub(super) fn of(error: WebDriverError) -> Self {
        let kind = driver_kind(&error);
        let message = error.to_string();
        Self::with_source(kind, message, error)
    }

    /// The message on one line, without the page data and the stack trace the driver adds:
    /// what a variant that holds a short reason carries.
    pub(crate) fn summary(&self) -> String {
        summarize(self.message())
    }
}

/// Maps a WebDriver library error into this crate's [`ErrorKind`].
///
/// The driver's `invalid session id` becomes [`BrowserDisconnected`](ErrorKind::BrowserDisconnected)
/// and its `invalid selector` becomes [`InvalidSelector`](ErrorKind::InvalidSelector); every
/// other answer becomes [`WebDriver`](ErrorKind::WebDriver) with its [`DriverErrorKind`].
pub(super) fn error_kind_from_webdriver(error: WebDriverError) -> ErrorKind {
    match error.as_inner() {
        WebDriverErrorInner::InvalidSessionId(_) => ErrorKind::BrowserDisconnected {
            reason: summarize(&error.to_string()),
        },
        WebDriverErrorInner::InvalidSelector(_) => {
            ErrorKind::InvalidSelector(summarize(&error.to_string()))
        }
        _ => ErrorKind::WebDriver(DriverError::of(error)),
    }
}
