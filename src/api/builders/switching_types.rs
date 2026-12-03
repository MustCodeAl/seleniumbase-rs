//! Value types and alert handles for switching into frames, windows, and alerts.

use std::fmt;
use std::sync::{Arc, Mutex};

use thirtyfour::WebDriver;

use crate::api::recording::{ActionRecorder, RecordedCommand};
use crate::browser::dialogs::PureDialogs;
use crate::error::SeleniumBaseError;

/// Whether switching into a frame accepts hidden frames or requires a displayed one.
#[derive(Clone, Copy, Debug)]
pub(crate) enum FrameVisibility {
    VisibleOnly,
    AllowHidden,
}

/// The frame Python's `switch_to_frame(frame)` is given: a selector, the `id`
/// or the `name` of the frame, or its position.
///
/// A `&str` or a `String` becomes [`FrameRef::Locator`], an integer
/// [`FrameRef::Index`], so a call is written as in Python:
/// `sb.switch_to_frame("iframeResult")`, `sb.switch_to_frame(0)`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FrameRef {
    /// A selector (CSS, XPath, `link=` and so on), or the `id` or the `name` of
    /// the frame. The `id` and the `name` are tried first, as Python does, then
    /// the selector.
    Locator(String),
    /// The position of the frame among the frames of the current document,
    /// counting from 0.
    Index(u16),
}

impl From<&str> for FrameRef {
    fn from(locator: &str) -> Self {
        Self::Locator(locator.to_owned())
    }
}

impl From<&String> for FrameRef {
    fn from(locator: &String) -> Self {
        Self::Locator(locator.clone())
    }
}

impl From<String> for FrameRef {
    fn from(locator: String) -> Self {
        Self::Locator(locator)
    }
}

impl From<u16> for FrameRef {
    fn from(index: u16) -> Self {
        Self::Index(index)
    }
}

impl fmt::Display for FrameRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Locator(locator) => f.write_str(locator),
            Self::Index(index) => write!(f, "{index}"),
        }
    }
}

/// The window Python's `switch_to_window(window)` is given: a window handle,
/// or the position of the window among the open ones.
///
/// A `&str` or a `String` becomes [`WindowRef::Handle`], an integer
/// [`WindowRef::Index`]: `sb.switch_to_window(0)` is the first tab and
/// `sb.switch_to_window(-1)` the newest.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WindowRef {
    /// A window handle, as `BaseCase::current_window_handle` and
    /// `BaseCase::all_window_handles` give them.
    Handle(String),
    /// The position of the window in `BaseCase::all_window_handles`,
    /// counting from 0. A negative number counts from the end, as a Python
    /// list index does: `-1` is the newest window, `-2` the one before.
    Index(i32),
}

impl WindowRef {
    /// The handle of the window this names among `handles`, if it is open.
    pub(crate) fn pick(&self, handles: &[String]) -> Option<String> {
        match self {
            Self::Handle(handle) => handles.contains(handle).then(|| handle.clone()),
            Self::Index(index) => {
                let position = if *index >= 0 {
                    usize::try_from(*index).ok()?
                } else {
                    handles
                        .len()
                        .checked_sub(usize::try_from(index.unsigned_abs()).ok()?)?
                };
                handles.get(position).cloned()
            }
        }
    }
}

impl From<&str> for WindowRef {
    fn from(handle: &str) -> Self {
        Self::Handle(handle.to_owned())
    }
}

impl From<&String> for WindowRef {
    fn from(handle: &String) -> Self {
        Self::Handle(handle.clone())
    }
}

impl From<String> for WindowRef {
    fn from(handle: String) -> Self {
        Self::Handle(handle)
    }
}

impl From<i32> for WindowRef {
    fn from(index: i32) -> Self {
        Self::Index(index)
    }
}

impl From<usize> for WindowRef {
    fn from(index: usize) -> Self {
        Self::Index(i32::try_from(index).unwrap_or(i32::MAX))
    }
}

impl fmt::Display for WindowRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Handle(handle) => f.write_str(handle),
            Self::Index(index) => write!(f, "{index}"),
        }
    }
}

/// An alert, confirm box or prompt that is open in the browser, as Python's
/// `switch_to_alert()` returns it.
///
/// It is a handle on the browser's current prompt and does not borrow the
/// case, so the case can go on while the alert is held. Once the alert is
/// accepted or dismissed, the handle's calls fail: get a new one for the next
/// alert.
#[derive(Clone)]
pub struct Alert {
    backend: Backend,
    recorder: Arc<Mutex<ActionRecorder>>,
}

/// What answers the alert: the driver of a WebDriver session, or the dialogs
/// of a tab a direct CDP attachment drives.
#[derive(Clone)]
enum Backend {
    WebDriver(WebDriver),
    Cdp(PureDialogs),
}

impl fmt::Debug for Alert {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Alert").finish_non_exhaustive()
    }
}

impl Alert {
    pub(crate) fn new(driver: WebDriver, recorder: Arc<Mutex<ActionRecorder>>) -> Self {
        Self {
            backend: Backend::WebDriver(driver),
            recorder,
        }
    }

    /// An alert of a tab a direct CDP attachment drives.
    pub(crate) fn over_cdp(dialogs: PureDialogs, recorder: Arc<Mutex<ActionRecorder>>) -> Self {
        Self {
            backend: Backend::Cdp(dialogs),
            recorder,
        }
    }

    /// Records the action for a recording of the case, as the case's own
    /// `accept_alert` and `dismiss_alert` do.
    fn record(&self, name: &str, value: Option<&str>) {
        if let Ok(mut recorder) = self.recorder.lock() {
            recorder.record(RecordedCommand::from_parts(name, value, None));
        }
    }

    /// The text of the alert. Python's `alert.text`.
    ///
    /// # Errors
    ///
    /// A [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) of kind [`AlertNotFound`](crate::DriverErrorKind::AlertNotFound) if no alert is open.
    pub async fn text(&self) -> Result<String, SeleniumBaseError> {
        match &self.backend {
            Backend::WebDriver(driver) => driver
                .get_alert_text()
                .await
                .map_err(SeleniumBaseError::from),
            Backend::Cdp(dialogs) => dialogs.text(),
        }
    }

    /// Accepts the alert (clicks OK). Python's `alert.accept()`.
    ///
    /// # Errors
    ///
    /// A [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) of kind [`AlertNotFound`](crate::DriverErrorKind::AlertNotFound) if no alert is open.
    pub async fn accept(&self) -> Result<(), SeleniumBaseError> {
        self.record("accept_alert", None);
        match &self.backend {
            Backend::WebDriver(driver) => {
                driver.accept_alert().await.map_err(SeleniumBaseError::from)
            }
            Backend::Cdp(dialogs) => dialogs.accept().await,
        }
    }

    /// Dismisses the alert (clicks Cancel). Python's `alert.dismiss()`.
    ///
    /// # Errors
    ///
    /// A [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) of kind [`AlertNotFound`](crate::DriverErrorKind::AlertNotFound) if no alert is open.
    pub async fn dismiss(&self) -> Result<(), SeleniumBaseError> {
        self.record("dismiss_alert", None);
        match &self.backend {
            Backend::WebDriver(driver) => driver
                .dismiss_alert()
                .await
                .map_err(SeleniumBaseError::from),
            Backend::Cdp(dialogs) => dialogs.dismiss().await,
        }
    }

    /// Types `text` into the prompt. Python's `alert.send_keys(text)`.
    ///
    /// # Errors
    ///
    /// A [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) of kind [`AlertNotFound`](crate::DriverErrorKind::AlertNotFound) if no prompt is open.
    pub async fn send_keys(&self, text: &str) -> Result<(), SeleniumBaseError> {
        self.record("type_alert_text", Some(text));
        match &self.backend {
            Backend::WebDriver(driver) => driver
                .send_alert_text(text)
                .await
                .map_err(SeleniumBaseError::from),
            Backend::Cdp(dialogs) => dialogs.send_text(text),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::api::switching_types::{FrameRef, WindowRef};

    fn handles() -> Vec<String> {
        ["w1", "w2", "w3"].map(str::to_owned).to_vec()
    }

    #[test]
    fn a_window_index_counts_from_the_start_or_from_the_end() {
        let handles = handles();
        let pick = |window: WindowRef| window.pick(&handles);
        assert_eq!(pick(0.into()).as_deref(), Some("w1"));
        assert_eq!(pick(2.into()).as_deref(), Some("w3"));
        assert_eq!(pick(3.into()), None);
        assert_eq!(pick((-1).into()).as_deref(), Some("w3"));
        assert_eq!(pick((-3).into()).as_deref(), Some("w1"));
        assert_eq!(pick((-4).into()), None);
        assert_eq!(pick(i32::MIN.into()), None);
    }

    #[test]
    fn a_window_handle_is_only_found_while_it_is_open() {
        let handles = handles();
        assert_eq!(WindowRef::from("w2").pick(&handles).as_deref(), Some("w2"));
        assert_eq!(WindowRef::from("w9").pick(&handles), None);
        assert_eq!(WindowRef::from("w2").pick(&[]), None);
    }

    #[test]
    fn a_frame_or_window_is_named_as_it_is_written() {
        assert_eq!(
            FrameRef::from("iframeResult"),
            FrameRef::Locator("iframeResult".into())
        );
        assert_eq!(
            FrameRef::from(String::from("#a")),
            FrameRef::Locator("#a".into())
        );
        assert_eq!(FrameRef::from(1), FrameRef::Index(1));
        assert_eq!(WindowRef::from("abc"), WindowRef::Handle("abc".into()));
        assert_eq!(WindowRef::from(-1), WindowRef::Index(-1));
        let position: usize = 2;
        assert_eq!(WindowRef::from(position), WindowRef::Index(2));
        assert_eq!(FrameRef::Index(3).to_string(), "3");
        assert_eq!(WindowRef::Index(-1).to_string(), "-1");
    }
}
