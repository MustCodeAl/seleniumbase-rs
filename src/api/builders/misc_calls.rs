//! Call builders for helpers whose Python signatures take keyword arguments:
//! the hover-and-click pair, `click_nth_visible_element`, the arrow keys,
//! `scroll_up` and `scroll_down`, the offset clicks and drags,
//! `wait_for_attribute`, `open_new_tab`, `add_cookie`, `download_file` and
//! `save_file_as`.
//!
//! The required arguments stay positional, in Python's order. Each keyword
//! argument is a builder method with Python's name, and `.await` runs the call
//! (see [`crate::api::call`]):
//!
//! ```no_run
//! use std::time::Duration;
//! use seleniumbase_rs::api::base_case::BaseCase;
//! use seleniumbase_rs::browser::config::BrowserConfig;
//!
//! # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! let mut sb = BaseCase::new(BrowserConfig::default()).await?;
//! sb.open("https://example.com").await?;
//! sb.click_nth_visible_element("a", 2).await?;                  // the second link: 1-based
//! sb.press_down_arrow().times(3).await?;                        // 3 times, on `body`
//! sb.scroll_down().amount(50.0).await?;                         // half a window
//! sb.click_with_offset("h1", 10, 5).center(true).await?;        // from the element's centre
//! sb.wait_for_attribute("#app", "data-ready").value("yes").timeout(Duration::from_secs(5)).await?;
//! sb.open_new_tab().switch_to(false).await?;                    // stay on this tab
//! let saved = sb.download_file("https://example.com/a.csv").destination_folder("out").await?;
//! # let _ = saved;
//! # Ok(())
//! # }
//! ```

use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(doc)]
use crate::api::base_case::BaseCase;
use crate::api::call::CallFuture;
use crate::api::misc_types::{Arrow, CookieExpiry, HoverClick, OffsetOptions};
use crate::base::selectors::Selector;
use crate::cookie::Cookie;
use crate::error::SeleniumBaseError;

pub(crate) trait MiscHost: Send + Sync + std::fmt::Debug {
    fn run_hover_and_click<'a>(
        &'a mut self,
        hover_selector: Selector,
        click_selector: Selector,
        kind: HoverClick,
        timeout: Option<Duration>,
    ) -> CallFuture<'a, ()>;

    fn run_click_nth<'a>(
        &'a mut self,
        selector: Selector,
        number: usize,
        timeout: Option<Duration>,
        scroll: bool,
    ) -> CallFuture<'a, ()>;

    fn run_press_arrow<'a>(
        &'a self,
        arrow: Arrow,
        selector: Selector,
        times: u32,
    ) -> CallFuture<'a, ()>;

    fn run_scroll(&self, up: bool, amount: f64) -> CallFuture<'_, ()>;

    fn run_drag_by_offset<'a>(
        &'a mut self,
        selector: Selector,
        x: i64,
        y: i64,
        timeout: Option<Duration>,
    ) -> CallFuture<'a, ()>;

    fn run_wait_for_attribute<'a>(
        &'a self,
        selector: Selector,
        attribute: &'a str,
        value: Option<&'a str>,
        timeout: Option<Duration>,
        absent: bool,
    ) -> CallFuture<'a, ()>;

    fn run_wait_for_element<'a>(
        &'a self,
        selector: Selector,
        timeout: Option<Duration>,
    ) -> CallFuture<'a, ()>;

    fn run_get_select_options<'a>(
        &'a mut self,
        selector: Selector,
        attribute: &'a str,
        timeout: Option<Duration>,
    ) -> CallFuture<'a, Vec<String>>;

    fn run_click_with_offset<'a>(
        &'a mut self,
        selector: Selector,
        offset: (f64, f64),
        double: bool,
        options: OffsetOptions,
    ) -> CallFuture<'a, ()>;

    fn run_open_new_window(&mut self, switch_to: bool) -> CallFuture<'_, ()>;

    fn run_add_cookie<'a>(&'a self, cookie: &'a Cookie, expiry: CookieExpiry)
    -> CallFuture<'a, ()>;

    fn run_download<'a>(
        &'a self,
        file_url: &'a str,
        new_name: Option<&'a str>,
        folder: Option<PathBuf>,
    ) -> CallFuture<'a, PathBuf>;
}

/// Python's `hover_and_double_click(hover_selector, click_selector, timeout=None)`
/// and `hover_and_js_click(...)`: hover over the first element, then
/// double-click (or JavaScript-click) the second, which usually appears on the
/// hover.
///
/// It comes from [`BaseCase::hover_and_double_click`] and
/// [`BaseCase::hover_and_js_click`]. The one keyword is
/// [`timeout`](Self::timeout), how long to wait for each element.
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct HoverAndClick<'a> {
    sb: &'a mut dyn MiscHost,
    hover_selector: Selector,
    click_selector: Selector,
    kind: HoverClick,
    timeout: Option<Duration>,
}

impl<'a> HoverAndClick<'a> {
    pub(crate) fn new(
        sb: &'a mut dyn MiscHost,
        hover_selector: impl Into<Selector>,
        click_selector: impl Into<Selector>,
        kind: HoverClick,
    ) -> Self {
        Self {
            sb,
            hover_selector: hover_selector.into(),
            click_selector: click_selector.into(),
            kind,
            timeout: None,
        }
    }

    /// How long to wait for each element. Python's `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

impl<'a> IntoFuture for HoverAndClick<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector),
    /// [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if either element does not
    /// become visible within `timeout`, or the underlying driver error when hovering or clicking.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self {
                sb,
                hover_selector,
                click_selector,
                kind,
                timeout,
            } = self;
            sb.run_hover_and_click(hover_selector, click_selector, kind, timeout)
                .await
        })
    }
}

/// Python's `click_nth_visible_element(selector, number, by, timeout=None,
/// scroll=True)`: click the `number`th visible match, counting from 1.
///
/// It comes from [`BaseCase::click_nth_visible_element`]. The keywords are
/// [`timeout`](Self::timeout) and [`scroll`](Self::scroll) (default on). A
/// `number` of 0 is an [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) error: the count
/// starts at 1, so a call written for the old 0-based count fails instead of
/// clicking the wrong element.
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct ClickNth<'a> {
    sb: &'a mut dyn MiscHost,
    selector: Selector,
    number: usize,
    timeout: Option<Duration>,
    scroll: bool,
}

impl<'a> ClickNth<'a> {
    pub(crate) fn new(
        sb: &'a mut dyn MiscHost,
        selector: impl Into<Selector>,
        number: usize,
    ) -> Self {
        Self {
            sb,
            selector: selector.into(),
            number,
            timeout: None,
            scroll: true,
        }
    }

    /// How long to wait for the elements. Python's `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Whether to scroll to the element first. Python's `scroll`.
    pub fn scroll(mut self, scroll: bool) -> Self {
        self.scroll = scroll;
        self
    }
}

impl<'a> IntoFuture for ClickNth<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if `number` is `0`,
    /// [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if no element appears within
    /// `timeout`, [`ErrorKind::AssertionFailed`](crate::ErrorKind::AssertionFailed) if fewer
    /// than `number` visible matches exist, or the driver error when scrolling or clicking.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self {
                sb,
                selector,
                number,
                timeout,
                scroll,
            } = self;
            sb.run_click_nth(selector, number, timeout, scroll).await
        })
    }
}

/// Python's `press_up_arrow(selector="body", times=1)` and its three
/// siblings: send an arrow key to an element, one or more times in a row.
///
/// It comes from [`BaseCase::press_up_arrow`] (and `down`, `left`, `right`).
/// The keywords are [`selector`](Self::selector) and [`times`](Self::times);
/// 0 times does nothing.
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct PressArrow<'a> {
    sb: &'a dyn MiscHost,
    arrow: Arrow,
    selector: Selector,
    times: u32,
}

impl<'a> PressArrow<'a> {
    pub(crate) fn new(sb: &'a dyn MiscHost, arrow: Arrow) -> Self {
        Self {
            sb,
            arrow,
            selector: Selector::css("body"),
            times: 1,
        }
    }

    /// The element that gets the key (default `body`). Python's `selector`.
    pub fn selector(mut self, selector: impl Into<Selector>) -> Self {
        self.selector = selector.into();
        self
    }

    /// How many times in a row to press the key (default 1). Python's `times`.
    pub fn times(mut self, times: u32) -> Self {
        self.times = times;
        self
    }
}

impl<'a> IntoFuture for PressArrow<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector),
    /// [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the target element is not
    /// present in time, or the driver error when scrolling or sending the key events.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            self.sb
                .run_press_arrow(self.arrow, self.selector, self.times)
                .await
        })
    }
}

/// Python's `scroll_down(amount=25)` and `scroll_up(amount=25)`: scroll by a
/// percentage of the window's height.
///
/// It comes from [`BaseCase::scroll_down`] and [`BaseCase::scroll_up`]. The
/// one keyword is [`amount`](Self::amount), a percentage (default 25).
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct Scroll<'a> {
    sb: &'a dyn MiscHost,
    up: bool,
    amount: f64,
}

impl<'a> Scroll<'a> {
    pub(crate) fn up(sb: &'a dyn MiscHost) -> Self {
        Self {
            sb,
            up: true,
            amount: 25.0,
        }
    }

    pub(crate) fn down(sb: &'a dyn MiscHost) -> Self {
        Self {
            sb,
            up: false,
            amount: 25.0,
        }
    }

    /// How far to scroll, as a percentage of the window's height (default 25).
    /// Python's `amount`.
    pub fn amount(mut self, amount: impl Into<f64>) -> Self {
        self.amount = amount.into();
        self
    }
}

impl<'a> IntoFuture for Scroll<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if `amount` is not
    /// finite, or the driver error when reading the window size or executing the scroll script.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move { self.sb.run_scroll(self.up, self.amount).await })
    }
}

/// Python's `drag_and_drop_with_offset(selector, x, y, by, timeout=None)`: drag
/// an element by `x` pixels right and `y` pixels down.
///
/// It comes from [`BaseCase::drag_and_drop_with_offset`]. The one keyword is
/// [`timeout`](Self::timeout).
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct DragByOffset<'a> {
    sb: &'a mut dyn MiscHost,
    selector: Selector,
    x: i64,
    y: i64,
    timeout: Option<Duration>,
}

impl<'a> DragByOffset<'a> {
    pub(crate) fn new(
        sb: &'a mut dyn MiscHost,
        selector: impl Into<Selector>,
        x: i64,
        y: i64,
    ) -> Self {
        Self {
            sb,
            selector: selector.into(),
            x,
            y,
            timeout: None,
        }
    }

    /// How long to wait for the element to be visible. Python's `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

impl<'a> IntoFuture for DragByOffset<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector),
    /// [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the element does not become
    /// visible in time, or the driver error when locating or dragging the element.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self {
                sb,
                selector,
                x,
                y,
                timeout,
            } = self;
            sb.run_drag_by_offset(selector, x, y, timeout).await
        })
    }
}

/// Python's `wait_for_attribute(selector, attribute, value=None, by,
/// timeout=None)` and `wait_for_attribute_not_present(...)`: wait until an
/// element has (or no longer has) an attribute, and optionally a given value
/// of it.
///
/// It comes from [`BaseCase::wait_for_attribute`] and
/// [`BaseCase::wait_for_attribute_not_present`]. The keywords are
/// [`value`](Self::value) (without one, the attribute only has to exist) and
/// [`timeout`](Self::timeout) (default: the case's timeout).
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct WaitForAttribute<'a> {
    sb: &'a dyn MiscHost,
    selector: Selector,
    attribute: &'a str,
    value: Option<&'a str>,
    timeout: Option<Duration>,
    absent: bool,
}

impl<'a> WaitForAttribute<'a> {
    pub(crate) fn present(
        sb: &'a dyn MiscHost,
        selector: impl Into<Selector>,
        attribute: &'a str,
    ) -> Self {
        Self {
            sb,
            selector: selector.into(),
            attribute,
            value: None,
            timeout: None,
            absent: false,
        }
    }

    pub(crate) fn absent(
        sb: &'a dyn MiscHost,
        selector: impl Into<Selector>,
        attribute: &'a str,
    ) -> Self {
        Self {
            sb,
            selector: selector.into(),
            attribute,
            value: None,
            timeout: None,
            absent: true,
        }
    }

    /// The value the attribute must have. Python's `value`.
    pub fn value(mut self, value: &'a str) -> Self {
        self.value = Some(value);
        self
    }

    /// How long to wait. Python's `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

impl<'a> IntoFuture for WaitForAttribute<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the attribute state
    /// is not satisfied before the timeout expires, or the driver error from evaluating the
    /// attribute check script.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self {
                sb,
                selector,
                attribute,
                value,
                timeout,
                absent,
            } = self;
            sb.run_wait_for_attribute(selector, attribute, value, timeout, absent)
                .await
        })
    }
}

/// Python's `wait_for_element(selector, by, timeout=None)`: wait until the
/// element is displayed.
///
/// It comes from [`BaseCase::wait_for_element`]. The one keyword is
/// [`timeout`](Self::timeout), how long to wait (default: the case's timeout,
/// see [`BaseCase::set_timeout`]).
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct WaitForElement<'a> {
    sb: &'a dyn MiscHost,
    selector: Selector,
    timeout: Option<Duration>,
}

impl<'a> WaitForElement<'a> {
    pub(crate) fn new(sb: &'a dyn MiscHost, selector: impl Into<Selector>) -> Self {
        Self {
            sb,
            selector: selector.into(),
            timeout: None,
        }
    }

    /// How long to wait. Python's `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

impl<'a> IntoFuture for WaitForElement<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector),
    /// [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the element does not become
    /// visible before the timeout expires, or the underlying driver error.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self {
                sb,
                selector,
                timeout,
            } = self;
            sb.run_wait_for_element(selector, timeout).await
        })
    }
}

/// Python's `get_select_options(dropdown_selector, attribute="text", by,
/// timeout=None)`: the options of a `<select>`, each as its text or as one of
/// its attributes.
///
/// It comes from [`BaseCase::select_options`]. The keywords are
/// [`attribute`](Self::attribute) (`"text"` by default, or `"value"` or
/// `"index"`) and [`timeout`](Self::timeout) (default: the case's timeout).
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct GetSelectOptions<'a> {
    sb: &'a mut dyn MiscHost,
    selector: Selector,
    attribute: &'a str,
    timeout: Option<Duration>,
}

impl<'a> GetSelectOptions<'a> {
    pub(crate) fn new(sb: &'a mut dyn MiscHost, selector: impl Into<Selector>) -> Self {
        Self {
            sb,
            selector: selector.into(),
            attribute: "text",
            timeout: None,
        }
    }

    /// What to read of each option: `"text"`, `"value"` or `"index"`. Python's
    /// `attribute`.
    pub fn attribute(mut self, attribute: &'a str) -> Self {
        self.attribute = attribute;
        self
    }

    /// How long to wait for the `<select>`. Python's `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

impl<'a> IntoFuture for GetSelectOptions<'a> {
    type Output = Result<Vec<String>, SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, Vec<String>>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if `attribute` is
    /// not `"text"`, `"index"`, or `"value"` or if the element is not a `<select>`,
    /// [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector),
    /// [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the `<select>` is not found
    /// in time, or the driver error when reading its options.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self {
                sb,
                selector,
                attribute,
                timeout,
            } = self;
            sb.run_get_select_options(selector, attribute, timeout)
                .await
        })
    }
}

#[derive(Clone, Copy, Debug)]
enum ClickCount {
    Single,
    Double,
}

/// Python's `click_with_offset(selector, x, y, by, mark=None, timeout=None,
/// center=None, scroll=True)` and `double_click_with_offset(...)`: click an
/// element at an offset in pixels. `(0, 0)` is the top-left corner of the
/// element, or its centre with [`center`](Self::center).
///
/// It comes from [`BaseCase::click_with_offset`] and
/// [`BaseCase::double_click_with_offset`]. The keywords are
/// [`mark`](Self::mark) (draw a dot at the click on a canvas; on by default in
/// demo mode), [`timeout`](Self::timeout), [`center`](Self::center) and
/// [`scroll`](Self::scroll) (default on).
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct ClickWithOffset<'a> {
    sb: &'a mut dyn MiscHost,
    selector: Selector,
    x: f64,
    y: f64,
    count: ClickCount,
    options: OffsetOptions,
}

impl<'a> ClickWithOffset<'a> {
    pub(crate) fn single(
        sb: &'a mut dyn MiscHost,
        selector: impl Into<Selector>,
        (x, y): (f64, f64),
    ) -> Self {
        Self::with_count(sb, selector, (x, y), ClickCount::Single)
    }

    pub(crate) fn double(
        sb: &'a mut dyn MiscHost,
        selector: impl Into<Selector>,
        (x, y): (f64, f64),
    ) -> Self {
        Self::with_count(sb, selector, (x, y), ClickCount::Double)
    }

    fn with_count(
        sb: &'a mut dyn MiscHost,
        selector: impl Into<Selector>,
        (x, y): (f64, f64),
        count: ClickCount,
    ) -> Self {
        Self {
            sb,
            selector: selector.into(),
            x,
            y,
            count,
            options: OffsetOptions {
                mark: None,
                timeout: None,
                center: None,
                scroll: true,
            },
        }
    }

    /// Whether to draw a dot at the click, on a `<canvas>` element. Python's
    /// `mark`.
    pub fn mark(mut self, mark: bool) -> Self {
        self.options.mark = Some(mark);
        self
    }

    /// How long to wait for the element to be visible. Python's `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.options.timeout = Some(timeout);
        self
    }

    /// Whether the offset counts from the centre of the element instead of its
    /// top-left corner. Python's `center`.
    pub fn center(mut self, center: bool) -> Self {
        self.options.center = Some(center);
        self
    }

    /// Whether to scroll to the element first. Python's `scroll`.
    pub fn scroll(mut self, scroll: bool) -> Self {
        self.options.scroll = scroll;
        self
    }
}

impl<'a> IntoFuture for ClickWithOffset<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if either offset
    /// coordinate is not finite, [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector),
    /// [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the element is not visible in
    /// time, or the driver error when reading element bounds or clicking at the offset.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self {
                sb,
                selector,
                x,
                y,
                count,
                options,
            } = self;
            let double = matches!(count, ClickCount::Double);
            sb.run_click_with_offset(selector, (x, y), double, options)
                .await
        })
    }
}

/// Python's `open_new_tab(switch_to=True)` and `open_new_window(switch_to=True)`
/// (the same call): open a new browser tab, and switch to it unless told not
/// to.
///
/// It comes from [`BaseCase::open_new_tab`] and [`BaseCase::open_new_window`].
/// The one keyword is [`switch_to`](Self::switch_to).
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct OpenNewTab<'a> {
    sb: &'a mut dyn MiscHost,
    switch_to: bool,
}

impl<'a> OpenNewTab<'a> {
    pub(crate) fn new(sb: &'a mut dyn MiscHost) -> Self {
        Self {
            sb,
            switch_to: true,
        }
    }

    /// Whether to switch to the new tab (default) or stay on the current one.
    /// Python's `switch_to`.
    pub fn switch_to(mut self, switch_to: bool) -> Self {
        self.switch_to = switch_to;
        self
    }
}

impl<'a> IntoFuture for OpenNewTab<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns the underlying driver or script error if opening a new tab/window or switching to
    /// it fails (including plugin hook errors when enabled).
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move { self.sb.run_open_new_window(self.switch_to).await })
    }
}

/// Python's `add_cookie(cookie_dict, expiry=False)`: add a [`Cookie`], such as one that
/// [`BaseCase::cookies`] returned. A W3C cookie object, as Python takes it, reads as a
/// cookie with `seleniumbase_rs::json::from_value` (`name` and `value`, and optionally `path`,
/// `domain`, `secure`, `httpOnly`, `expiry` and `sameSite`).
///
/// It comes from [`BaseCase::add_cookie`]. The one keyword is
/// [`expiry`](Self::expiry): by default (Python's `False`) the cookie's own
/// `expiry` is dropped, so it lasts for the browser session. A `domain` that
/// is not part of the page's origin becomes the origin's host, as in Python.
#[must_use = "nothing happens until the call is awaited"]
pub struct AddCookie<'a> {
    sb: &'a dyn MiscHost,
    cookie: &'a Cookie,
    expiry: CookieExpiry,
}

impl std::fmt::Debug for AddCookie<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AddCookie")
            .field("sb", &self.sb)
            .field("cookie", &"<redacted>")
            .field("expiry", &self.expiry)
            .finish()
    }
}

impl<'a> AddCookie<'a> {
    pub(crate) fn new(sb: &'a dyn MiscHost, cookie: &'a Cookie) -> Self {
        Self {
            sb,
            cookie,
            expiry: CookieExpiry::Session,
        }
    }

    /// What happens to the cookie's expiry: a `bool` as in Python (`true` is a
    /// day from now) or any [`CookieExpiry`]. Python's `expiry`.
    pub fn expiry(mut self, expiry: impl Into<CookieExpiry>) -> Self {
        self.expiry = expiry.into();
        self
    }
}

impl<'a> IntoFuture for AddCookie<'a> {
    type Output = Result<(), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, ()>;

    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if the cookie
    /// specifies a domain and the current page origin cannot be parsed, or the driver error when
    /// reading the current URL or adding the cookie.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move { self.sb.run_add_cookie(self.cookie, self.expiry).await })
    }
}

/// Python's `download_file(file_url, destination_folder=None)`: fetch a URL
/// with the browser's user agent and save the body, under the last part of the
/// URL's path, in a folder (default: the downloads folder). It resolves to
/// the path of the saved file.
///
/// It comes from [`BaseCase::download_file`]. The one keyword is
/// [`destination_folder`](Self::destination_folder). The call fails if the
/// server does not answer with a success status.
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct DownloadFile<'a> {
    sb: &'a dyn MiscHost,
    file_url: &'a str,
    destination_folder: Option<PathBuf>,
}

impl<'a> DownloadFile<'a> {
    pub(crate) fn new(sb: &'a dyn MiscHost, file_url: &'a str) -> Self {
        Self {
            sb,
            file_url,
            destination_folder: None,
        }
    }

    /// The folder to save the file in; it is created if it does not exist.
    /// Python's `destination_folder`.
    pub fn destination_folder(mut self, folder: impl AsRef<Path>) -> Self {
        self.destination_folder = Some(folder.as_ref().to_path_buf());
        self
    }
}

impl<'a> IntoFuture for DownloadFile<'a> {
    type Output = Result<PathBuf, SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, PathBuf>;

    /// # Errors
    ///
    /// Returns an error if the destination path fails confinement checks, reading the browser
    /// user agent fails, the HTTP download fails or returns a non-success status, or creating
    /// directories / writing the file fails ([`ErrorKind::Io`](crate::ErrorKind::Io)).
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            self.sb
                .run_download(self.file_url, None, self.destination_folder)
                .await
        })
    }
}

/// Python's `save_file_as(file_url, new_file_name, destination_folder=None)`:
/// like [`DownloadFile`], but the file is saved under `new_file_name`, which
/// must be a plain file name.
///
/// It comes from [`BaseCase::save_file_as`]. The one keyword is
/// [`destination_folder`](Self::destination_folder).
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct SaveFileAs<'a> {
    sb: &'a dyn MiscHost,
    file_url: &'a str,
    new_file_name: &'a str,
    destination_folder: Option<PathBuf>,
}

impl<'a> SaveFileAs<'a> {
    pub(crate) fn new(sb: &'a dyn MiscHost, file_url: &'a str, new_file_name: &'a str) -> Self {
        Self {
            sb,
            file_url,
            new_file_name,
            destination_folder: None,
        }
    }

    /// The folder to save the file in; it is created if it does not exist.
    /// Python's `destination_folder`.
    pub fn destination_folder(mut self, folder: impl AsRef<Path>) -> Self {
        self.destination_folder = Some(folder.as_ref().to_path_buf());
        self
    }
}

impl<'a> IntoFuture for SaveFileAs<'a> {
    type Output = Result<PathBuf, SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, PathBuf>;

    /// # Errors
    ///
    /// Returns an error if `new_file_name` fails path confinement checks, reading the browser
    /// user agent fails, the HTTP download fails or returns a non-success status, or creating
    /// directories / writing the file fails ([`ErrorKind::Io`](crate::ErrorKind::Io)).
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            self.sb
                .run_download(
                    self.file_url,
                    Some(self.new_file_name),
                    self.destination_folder,
                )
                .await
        })
    }
}
