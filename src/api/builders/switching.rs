//! Switching into frames and windows, and handling alerts, as Python's
//! `switch_to_frame`, `frame_switch`, `switch_to_window` and `switch_to_alert`
//! do.
//!
//! Each call takes Python's required arguments positionally and its keyword
//! arguments as builder methods, and `.await` runs it (see [`crate::api::call`]):
//!
//! ```no_run
//! use std::time::Duration;
//! use seleniumbase_rs::BaseCase;
//!
//! # async fn demo(sb: &mut BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! sb.switch_to_frame("iframeResult").await?;           // the id or the name of a frame
//! sb.switch_to_frame("iframe[title*=\"Pay\"]").await?;  // or a selector (CSS or XPath)
//! sb.switch_to_frame(0).await?;                         // or its position, from 0
//! sb.switch_to_parent_frame().await?;
//!
//! // Python's `with self.frame_switch(frame):`. The frame is left when the
//! // closure ends, also when it fails.
//! sb.frame_switch("#payment")
//!     .timeout(Duration::from_secs(5))
//!     .run(async |sb| {
//!         sb.click("button#pay").await?;
//!         sb.assert_text("Paid", "h1").await
//!     })
//!     .await?;
//!
//! sb.switch_to_window(0).await?;                        // the first tab; -1 is the newest
//! let alert = sb.switch_to_alert().await?;              // waits for the alert
//! let text = alert.text().await?;
//! alert.accept().await?;
//! # let _ = text;
//! # Ok(())
//! # }
//! ```

use std::time::Duration;

pub use crate::api::switching_types::{Alert, FrameRef, WindowRef};

#[cfg(doc)]
use crate::api::base_case::BaseCase;
use crate::api::call::CallFuture;
use crate::api::switching_types::FrameVisibility;
use crate::error::SeleniumBaseError;

pub(crate) trait SwitchHost: Send + Sync + std::fmt::Debug {
    fn run_switch_to_frame<'a>(
        &'a mut self,
        frame: FrameRef,
        timeout: Option<Duration>,
        visibility: FrameVisibility,
    ) -> CallFuture<'a, ()>;

    fn run_switch_to_window<'a>(
        &'a self,
        window: WindowRef,
        timeout: Option<Duration>,
    ) -> CallFuture<'a, ()>;

    fn run_switch_to_alert(&self, timeout: Option<Duration>) -> CallFuture<'_, Alert>;
}

pub(crate) mod sealed {
    pub trait Sealed {}
}

/// Sealed host trait for [`FrameSwitch::run`]. Implemented only by [`BaseCase`].
pub trait FrameSwitchHost: sealed::Sealed + Send + std::fmt::Debug {
    /// Enters the target visible frame before running the scoped closure.
    #[doc(hidden)]
    fn run_enter_visible_frame<'a>(
        &'a mut self,
        frame: &'a FrameRef,
        timeout: Option<Duration>,
    ) -> CallFuture<'a, ()>;

    /// Leaves the frame once the scoped closure completes.
    #[doc(hidden)]
    fn run_exit_frame_after<'a>(&'a mut self, frame: &'a FrameRef) -> CallFuture<'a, ()>;
}

/// Python's `switch_to_frame(frame, timeout=None, invisible=False)`: wait for
/// a frame and switch into it.
///
/// It comes from [`BaseCase::switch_to_frame`]. The keywords are
/// [`timeout`](Self::timeout) and [`invisible`](Self::invisible).
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct SwitchToFrame<'a> {
    sb: &'a mut dyn SwitchHost,
    frame: FrameRef,
    timeout: Option<Duration>,
    invisible: bool,
}

impl<'a> SwitchToFrame<'a> {
    pub(crate) fn new(sb: &'a mut dyn SwitchHost, frame: FrameRef) -> Self {
        Self {
            sb,
            frame,
            timeout: None,
            invisible: false,
        }
    }

    /// How long to wait for the frame. Python's `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Whether a frame that is not displayed may be entered when it is
    /// selected by a selector. Python's `invisible`, `false` by default. A frame
    /// given by its `id`, its `name` or its position is entered whether or not it
    /// is displayed.
    pub fn invisible(mut self, invisible: bool) -> Self {
        self.invisible = invisible;
        self
    }
}

impl<'a> IntoFuture for SwitchToFrame<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self {
                sb,
                frame,
                timeout,
                invisible,
            } = self;
            sb.run_switch_to_frame(
                frame,
                timeout,
                if invisible {
                    FrameVisibility::AllowHidden
                } else {
                    FrameVisibility::VisibleOnly
                },
            )
            .await
        })
    }
}

/// Python's `with self.frame_switch(frame, timeout=None):`: switch into a
/// frame, run a block of steps in it, and leave the frame again.
///
/// It comes from [`BaseCase::frame_switch`]. The one keyword is
/// [`timeout`](Self::timeout). Nothing happens until [`run`](Self::run) is
/// awaited.
#[must_use = "nothing happens until `run` is called with the steps to do in the frame"]
#[derive(Debug)]
pub struct FrameSwitch<'a, C> {
    sb: &'a mut C,
    frame: FrameRef,
    timeout: Option<Duration>,
}

impl<'a, C> FrameSwitch<'a, C> {
    pub(crate) fn new(sb: &'a mut C, frame: FrameRef) -> Self {
        Self {
            sb,
            frame,
            timeout: None,
        }
    }

    /// How long to wait for the frame. Python's `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Switches into the frame, runs `steps` with the case, and goes back to
    /// the parent frame, whether `steps` succeeded or not. Returns what `steps`
    /// returned.
    ///
    /// Blocks nest: each leaves only the frame it entered.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the frame does not appear
    /// in time; `steps` is not run then. Otherwise returns the error of
    /// `steps`, or, when `steps` succeeded, the error of leaving the frame.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # async fn demo(sb: &mut seleniumbase_rs::BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let heading = sb
    ///     .frame_switch("iframe#content")
    ///     .run(async |sb| sb.text("h1").await)
    ///     .await?;
    /// // Back in the page that holds the frame.
    /// sb.assert_text("Welcome", "#top").await?;
    /// # let _ = heading;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn run<T, F>(self, steps: F) -> Result<T, SeleniumBaseError>
    where
        C: FrameSwitchHost,
        F: AsyncFnOnce(&mut C) -> Result<T, SeleniumBaseError>,
    {
        let Self { sb, frame, timeout } = self;
        sb.run_enter_visible_frame(&frame, timeout).await?;
        let outcome = steps(sb).await;
        let left = sb.run_exit_frame_after(&frame).await;
        let value = outcome?;
        left?;
        Ok(value)
    }
}

/// Python's `switch_to_window(window, timeout=None)`: wait for a window and
/// switch to it.
///
/// It comes from [`BaseCase::switch_to_window`]. The one keyword is
/// [`timeout`](Self::timeout).
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct SwitchToWindow<'a> {
    sb: &'a dyn SwitchHost,
    window: WindowRef,
    timeout: Option<Duration>,
}

impl<'a> SwitchToWindow<'a> {
    pub(crate) fn new(sb: &'a dyn SwitchHost, window: WindowRef) -> Self {
        Self {
            sb,
            window,
            timeout: None,
        }
    }

    /// How long to wait for the window. Python's `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

impl<'a> IntoFuture for SwitchToWindow<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self {
                sb,
                window,
                timeout,
            } = self;
            sb.run_switch_to_window(window, timeout).await
        })
    }
}

/// Python's `switch_to_alert(timeout=None)`: wait for an alert, confirm box or
/// prompt, and get a handle on it.
///
/// It comes from [`BaseCase::switch_to_alert`]. The one keyword is
/// [`timeout`](Self::timeout). Awaiting it gives the [`Alert`].
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct SwitchToAlert<'a> {
    sb: &'a dyn SwitchHost,
    timeout: Option<Duration>,
}

impl<'a> SwitchToAlert<'a> {
    pub(crate) fn new(sb: &'a dyn SwitchHost) -> Self {
        Self { sb, timeout: None }
    }

    /// How long to wait for the alert. Python's `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

impl<'a> IntoFuture for SwitchToAlert<'a> {
    type Output = Result<Alert, SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, Alert>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self { sb, timeout } = self;
            sb.run_switch_to_alert(timeout).await
        })
    }
}
