//! The highlight family and Demo Mode: what `--demo` and `--slow` show on the
//! page, and the calls that draw attention to an element on purpose.
//!
//! Python's `highlight(selector, loops=None, scroll=True, timeout=None)` and its
//! relatives take keyword arguments, so here they return call builders: the
//! selector (and the text) stay positional, each keyword is a builder method with
//! Python's name, and `.await` runs the call (see [`crate::api::call`]):
//!
//! ```no_run
//! use std::time::Duration;
//! use seleniumbase_rs::api::base_case::BaseCase;
//! use seleniumbase_rs::browser::config::BrowserConfig;
//!
//! # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! let mut sb = BaseCase::new(BrowserConfig::default()).await?;
//! sb.open("https://example.com").await?;
//! sb.highlight("h1").await?;                                    // 4 loops, scrolls first
//! sb.highlight("h1").loops(2).scroll(false).await?;             // Python: loops=2, scroll=False
//! sb.highlight_click("a").timeout(Duration::from_secs(3)).await?;
//! sb.highlight_type("#q", "rust").loops(1).await?;
//! sb.highlight_if_visible(".banner").await?;                    // never an error
//! sb.highlight_elements("li").limit(3).await?;
//! sb.flash("h1").duration(Duration::from_millis(1500)).color("FF8800").await?;
//! # Ok(())
//! # }
//! ```
//!
//! # Demo Mode
//!
//! With `RunSettingsBuilder::demo_mode`
//! (`--demo`), or after `BaseCase::activate_demo_mode`,
//! every action first scrolls its element to the middle of the page slowly and
//! plays the highlight animation on it (four loops of about 0.2 s), then acts, then
//! pauses for `--demo-sleep` (0.5 s by default; a third of that after an action
//! that did not change the page's URL). The assertions that Python's demo mode
//! announces (`assert_element`, `assert_text`, `assert_title`, ...) flash the
//! element green and show a Messenger success message such as
//! `ASSERT TEXT: {Welcome} in CSS SELECTOR: h1` (see [`assertion messages`](self#assertion-messages)).
//! Slow mode (`--slow`) only scrolls and pauses.
//!
//! The animation is a box shadow that cycles through six colours, 33 ms apart,
//! and is put back as it was found. `--highlights=N` overrides the number of loops
//! even when a call names its own, and where nobody watches (headless, or on a
//! virtual display) the loops are halved, rounded up.
//!
//! # Assertion messages
//!
//! The text of a demo-mode assertion message is HTML like Python's, but the
//! selector, text, attribute and value parts are escaped. The words are English
//! only.

use std::time::Duration;

pub use crate::api::demo_helpers::{DEFAULT_FLASH_COLOR, DEFAULT_TIMEOUT};

#[cfg(doc)]
use crate::api::base_case::BaseCase;
use crate::api::call::CallFuture;
use crate::base::selectors::Selector;
use crate::error::SeleniumBaseError;

pub(crate) trait DemoHost: Send + Sync + std::fmt::Debug {
    fn run_highlight<'a>(
        &'a self,
        css: &'a Selector,
        loops: Option<u32>,
        scroll: bool,
        timeout: Duration,
    ) -> CallFuture<'a, ()>;

    fn run_highlight_click<'a>(
        &'a mut self,
        css: &'a Selector,
        loops: Option<u32>,
        scroll: bool,
        timeout: Duration,
    ) -> CallFuture<'a, ()>;

    fn run_highlight_type<'a>(
        &'a mut self,
        css: &'a Selector,
        text: &'a str,
        loops: Option<u32>,
        scroll: bool,
        timeout: Duration,
    ) -> CallFuture<'a, ()>;

    fn run_highlight_if_visible<'a>(
        &'a self,
        css: &'a Selector,
        loops: Option<u32>,
        scroll: bool,
    ) -> CallFuture<'a, ()>;

    fn run_highlight_elements<'a>(
        &'a self,
        css: &'a Selector,
        loops: Option<u32>,
        scroll: bool,
        limit: usize,
    ) -> CallFuture<'a, ()>;

    fn run_flash<'a>(
        &'a self,
        css: &'a Selector,
        duration: Duration,
        color: &'a str,
        pause: Duration,
    ) -> CallFuture<'a, ()>;
}
// ---------------------------------------------------------------------------
// The call builders.
// ---------------------------------------------------------------------------

/// Python's `highlight(selector, loops=None, scroll=True, timeout=None)`: wait
/// for the element to be visible, scroll to it slowly, outline it and put it
/// back.
///
/// It comes from [`BaseCase::highlight`]; the keywords are [`loops`](Self::loops)
/// (default 4, or `--highlights`), [`scroll`](Self::scroll) (default on) and
/// [`timeout`](Self::timeout) (default [`DEFAULT_TIMEOUT`]). Each loop lasts
/// about 0.2 s. An element that does not become visible within the timeout is the
/// usual wait error.
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct Highlight<'a> {
    pub(crate) sb: &'a dyn DemoHost,
    pub(crate) selector: Selector,
    pub(crate) loops: Option<u32>,
    pub(crate) scroll: bool,
    pub(crate) timeout: Duration,
}

impl<'a> Highlight<'a> {
    pub(crate) fn new(sb: &'a dyn DemoHost, selector: impl Into<Selector>) -> Self {
        Self {
            sb,
            selector: selector.into(),
            loops: None,
            scroll: true,
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// How many times the animation repeats. Python's `loops`.
    pub fn loops(mut self, loops: u32) -> Self {
        self.loops = Some(loops);
        self
    }

    /// Whether to scroll to the element first. Python's `scroll`.
    pub fn scroll(mut self, scroll: bool) -> Self {
        self.scroll = scroll;
        self
    }

    /// How long to wait for the element to be visible. Python's `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

impl<'a> IntoFuture for Highlight<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::TestLifecycle`](crate::ErrorKind::TestLifecycle) if the test was
    /// skipped via Escape, [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector),
    /// [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the element does not become
    /// visible within `timeout`, or the driver error from running the highlight script.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            self.sb
                .run_highlight(&self.selector, self.loops, self.scroll, self.timeout)
                .await
        })
    }
}

/// Python's `highlight_click(selector, loops=3, scroll=True, timeout=None)`:
/// wait for the element, highlight it (not in demo mode, where the click does
/// that), and click it. From [`BaseCase::highlight_click`]; the keywords are those
/// of [`Highlight`].
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct HighlightClick<'a> {
    pub(crate) sb: &'a mut dyn DemoHost,
    pub(crate) selector: Selector,
    pub(crate) loops: Option<u32>,
    pub(crate) scroll: bool,
    pub(crate) timeout: Duration,
}

impl<'a> HighlightClick<'a> {
    pub(crate) fn new(sb: &'a mut dyn DemoHost, selector: impl Into<Selector>) -> Self {
        Self {
            sb,
            selector: selector.into(),
            loops: None,
            scroll: true,
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// How many times the animation repeats (default 3). Python's `loops`.
    pub fn loops(mut self, loops: u32) -> Self {
        self.loops = Some(loops);
        self
    }

    /// Whether to scroll to the element first. Python's `scroll`.
    pub fn scroll(mut self, scroll: bool) -> Self {
        self.scroll = scroll;
        self
    }

    /// How long to wait for the element to be visible. Python's `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

impl<'a> IntoFuture for HighlightClick<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector),
    /// [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the element does not become
    /// visible within `timeout`, or the driver error when animating the highlight or clicking.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self {
                sb,
                selector,
                loops,
                scroll,
                timeout,
            } = self;
            sb.run_highlight_click(&selector, loops, scroll, timeout)
                .await
        })
    }
}

/// Python's `highlight_type(selector, text, loops=3, scroll=True,
/// timeout=None)` and `highlight_update_text` (the same call): wait for the
/// field, highlight it (not in demo mode), and replace its text with `text`.
/// From [`BaseCase::highlight_type`] and [`BaseCase::highlight_update_text`].
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct HighlightType<'a> {
    pub(crate) sb: &'a mut dyn DemoHost,
    pub(crate) selector: Selector,
    pub(crate) text: &'a str,
    pub(crate) loops: Option<u32>,
    pub(crate) scroll: bool,
    pub(crate) timeout: Duration,
}

impl<'a> HighlightType<'a> {
    pub(crate) fn new(
        sb: &'a mut dyn DemoHost,
        selector: impl Into<Selector>,
        text: &'a str,
    ) -> Self {
        Self {
            sb,
            selector: selector.into(),
            text,
            loops: None,
            scroll: true,
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// How many times the animation repeats (default 3). Python's `loops`.
    pub fn loops(mut self, loops: u32) -> Self {
        self.loops = Some(loops);
        self
    }

    /// Whether to scroll to the field first. Python's `scroll`.
    pub fn scroll(mut self, scroll: bool) -> Self {
        self.scroll = scroll;
        self
    }

    /// How long to wait for the field to be visible. Python's `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

impl<'a> IntoFuture for HighlightType<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector),
    /// [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the field does not become
    /// visible within `timeout`, or the driver error when animating the highlight or updating the
    /// field text.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self {
                sb,
                selector,
                text,
                loops,
                scroll,
                timeout,
            } = self;
            sb.run_highlight_type(&selector, text, loops, scroll, timeout)
                .await
        })
    }
}

/// Python's `highlight_if_visible(selector, loops=4, scroll=True)`: highlight
/// the element when it is visible, and do nothing, with no error, when it is
/// not. From [`BaseCase::highlight_if_visible`].
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct HighlightIfVisible<'a> {
    pub(crate) sb: &'a dyn DemoHost,
    pub(crate) selector: Selector,
    pub(crate) loops: Option<u32>,
    pub(crate) scroll: bool,
}

impl<'a> HighlightIfVisible<'a> {
    pub(crate) fn new(sb: &'a dyn DemoHost, selector: impl Into<Selector>) -> Self {
        Self {
            sb,
            selector: selector.into(),
            loops: None,
            scroll: true,
        }
    }

    /// How many times the animation repeats. Python's `loops`.
    pub fn loops(mut self, loops: u32) -> Self {
        self.loops = Some(loops);
        self
    }

    /// Whether to scroll to the element first. Python's `scroll`.
    pub fn scroll(mut self, scroll: bool) -> Self {
        self.scroll = scroll;
        self
    }
}

impl<'a> IntoFuture for HighlightIfVisible<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::TestLifecycle`](crate::ErrorKind::TestLifecycle) only if the run was
    /// skipped via Escape; visibility and highlight-animation failures are ignored.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            self.sb
                .run_highlight_if_visible(&self.selector, self.loops, self.scroll)
                .await
        })
    }
}

/// Python's `highlight_elements(selector, loops=None, scroll=True, limit=0)`:
/// highlight every visible element the selector matches, one after the other,
/// up to `limit` of them (0 is all). From [`BaseCase::highlight_elements`].
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct HighlightElements<'a> {
    pub(crate) sb: &'a dyn DemoHost,
    pub(crate) selector: Selector,
    pub(crate) loops: Option<u32>,
    pub(crate) scroll: bool,
    pub(crate) limit: usize,
}

impl<'a> HighlightElements<'a> {
    pub(crate) fn new(sb: &'a dyn DemoHost, selector: impl Into<Selector>) -> Self {
        Self {
            sb,
            selector: selector.into(),
            loops: None,
            scroll: true,
            limit: 0,
        }
    }

    /// How many times the animation repeats. Python's `loops`.
    pub fn loops(mut self, loops: u32) -> Self {
        self.loops = Some(loops);
        self
    }

    /// Whether to scroll to each element first. Python's `scroll`.
    pub fn scroll(mut self, scroll: bool) -> Self {
        self.scroll = scroll;
        self
    }

    /// The most elements to highlight; 0 means all of them. Python's `limit`.
    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }
}

impl<'a> IntoFuture for HighlightElements<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) or the driver
    /// error if querying matching elements fails; per-element visibility and animation failures are
    /// ignored.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            self.sb
                .run_highlight_elements(&self.selector, self.loops, self.scroll, self.limit)
                .await
        })
    }
}

/// Python's `flash(selector, duration=1, color="44CC88", pause=0)`: paint a
/// quickly-vanishing dot over the element. From [`BaseCase::flash`].
///
/// The dot is 8 px wide, grows and fades over [`duration`](Self::duration) (1 s),
/// has the [`color`](Self::color) `44CC88` (a hex colour without `#`), and the
/// call returns after [`pause`](Self::pause) (none, so the next action starts
/// during the flash). A colour that is not hex is an
/// [`InvalidConfig`](crate::ErrorKind::InvalidConfig) error.
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct Flash<'a> {
    pub(crate) sb: &'a dyn DemoHost,
    pub(crate) selector: Selector,
    pub(crate) duration: Duration,
    pub(crate) color: &'a str,
    pub(crate) pause: Duration,
}

impl<'a> Flash<'a> {
    pub(crate) fn new(sb: &'a dyn DemoHost, selector: impl Into<Selector>) -> Self {
        Self {
            sb,
            selector: selector.into(),
            duration: Duration::from_secs(1),
            color: DEFAULT_FLASH_COLOR,
            pause: Duration::ZERO,
        }
    }

    /// How long the dot lasts. Python's `duration`.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// The colour of the dot, as hex digits without `#`. Python's `color`.
    pub fn color(mut self, color: &'a str) -> Self {
        self.color = color;
        self
    }

    /// How long the call waits after it has painted the dot. Python's `pause`.
    pub fn pause(mut self, pause: Duration) -> Self {
        self.pause = pause;
        self
    }
}

impl<'a> IntoFuture for Flash<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if `color` is not
    /// valid hex digits, or [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) /
    /// [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the element does not become
    /// visible within the default timeout.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            self.sb
                .run_flash(&self.selector, self.duration, self.color, self.pause)
                .await
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::api::demo::*;
    use crate::base::config::BrowserConfig;

    fn assert_send<T: Send>(_: &T) {}

    use crate::api::base_case::BaseCase;

    fn case() -> BaseCase {
        BaseCase::without_session(BrowserConfig::default())
    }

    #[test]
    fn the_builders_start_with_pythons_defaults() {
        let mut sb = case();
        let highlight = sb.highlight("#a");
        assert_eq!(
            (highlight.loops, highlight.scroll, highlight.timeout),
            (None, true, DEFAULT_TIMEOUT)
        );
        let custom = sb
            .highlight("#a")
            .loops(2)
            .scroll(false)
            .timeout(Duration::from_secs(1));
        assert_eq!(
            (custom.loops, custom.scroll, custom.timeout),
            (Some(2), false, Duration::from_secs(1))
        );
        let elements = sb.highlight_elements("li").limit(3);
        assert_eq!((elements.limit, elements.scroll), (3, true));
        assert_eq!(sb.highlight_elements("li").limit, 0);
        let flash = sb.flash("#a");
        assert_eq!(
            (flash.duration, flash.color, flash.pause),
            (Duration::from_secs(1), "44CC88", Duration::ZERO)
        );
        let flash = sb
            .flash("#a")
            .duration(Duration::from_secs(2))
            .color("FFF")
            .pause(Duration::from_millis(5));
        assert_eq!(
            (flash.duration, flash.color, flash.pause),
            (Duration::from_secs(2), "FFF", Duration::from_millis(5))
        );
        let click = sb.highlight_click("#a").loops(1);
        assert_eq!(click.loops, Some(1));
        let typed = sb.highlight_type("#a", "x").scroll(false);
        assert!(!typed.scroll);
    }

    #[test]
    fn the_futures_of_the_builders_are_send() {
        let mut sb = case();
        assert_send(&sb.highlight("#a").into_future());
        assert_send(&sb.highlight_if_visible("#a").into_future());
        assert_send(&sb.highlight_elements("#a").into_future());
        assert_send(&sb.flash("#a").into_future());
        assert_send(&sb.highlight_click("#a").into_future());
        assert_send(&sb.highlight_type("#a", "x").into_future());
        assert_send(&sb.highlight_update_text("#a", "x").into_future());
    }
}
