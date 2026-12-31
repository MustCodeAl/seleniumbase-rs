//! What a session does on a direct DevTools attachment (`BrowserConfigBuilder::cdp_url`):
//! the methods that have a CDP form answer through the pure CDP engine's
//! [`Page`] instead of a WebDriver.
//!
//! The design, group by group, is `docs/design/basecase_over_cdp.md`.

use serde_json::Value;

use crate::base::selectors::Selector;
use crate::browser::dialogs::PureDialogs;
use crate::browser::element::Element;
use crate::cookie::Cookie;
use crate::error::SeleniumBaseError;
use crate::sb_cdp::{Locator, Page};

use super::browser_session::BrowserSession;

impl BrowserSession {
    /// A session on `page`, a tab of a browser the pure CDP engine drives, as a
    /// direct attachment makes one: no WebDriver, so `BaseCase` over it runs
    /// through the pure CDP engine. For tests that script the browser
    /// ([`Browser::new_mocked`](crate::sb_cdp::Browser::new_mocked)).
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn attach_page(page: Page) -> Self {
        let session = Self::disconnected();
        session.external_page.set(Some(page));
        session
    }

    /// Fails at once, as the first WebDriver command would, for a session with
    /// no browser to ask: one after [`quit`](Self::quit), or one a failed
    /// reconnect left. A direct CDP attachment has a browser; its page is
    /// the engine.
    pub(super) fn ensure_started(&self) -> Result<(), SeleniumBaseError> {
        if self.external_page.is_some() {
            return Ok(());
        }
        self.webdriver().map(|_| ())
    }

    /// The dialogs of the tab a direct CDP attachment drives, or `None` for a
    /// WebDriver session, whose browser keeps its dialog.
    pub(crate) fn dialogs(&self) -> Option<PureDialogs> {
        self.external_page.dialogs()
    }

    /// Evaluates `expression` in the frame the session is in, or in the tab at
    /// its top document, and answers its value. A promise is awaited. A call
    /// that opens a dialog is let go with `null`, as WebDriver lets a script
    /// go that opened one (see [`DialogWatch::unless_dialog`]).
    ///
    /// # Errors
    ///
    /// The engine's error for a script that throws.
    pub(super) async fn cdp_evaluate(
        &self,
        page: &Page,
        expression: String,
    ) -> Result<Value, SeleniumBaseError> {
        let run = async {
            match self.frame_scope() {
                // The frame's own root element finds the frame; its window evaluates the
                // script, so `document` and `window` are the frame's.
                Some(frame) => {
                    let source = serde_json::to_string(&expression)?;
                    frame
                        .locator("html")
                        .with_element(&format!(
                            "return el.ownerDocument.defaultView.eval({source});"
                        ))
                        .await
                }
                None => page.evaluate(&expression).await,
            }
        };
        match self.external_page.watch() {
            Some(dialogs) => Ok(dialogs.unless_dialog(run).await?.unwrap_or(Value::Null)),
            None => run.await,
        }
    }

    /// The cookies of the page as the WebDriver library holds them, which is the
    /// form `BaseCase::save_cookies` writes (W3C cookie objects): what the
    /// driver reports, or what DevTools reports for the page's address,
    /// converted.
    ///
    /// # Errors
    ///
    /// The engine's error.
    pub(crate) async fn all_cookies(&self) -> Result<Vec<thirtyfour::Cookie>, SeleniumBaseError> {
        if self.external_page.is_some() {
            let cookies = self.cookies().await?;
            return Ok(cookies.iter().map(Cookie::to_webdriver).collect());
        }
        Ok(self.webdriver()?.get_all_cookies().await?)
    }

    /// The handles of the open windows and tabs, in the order the browser lists
    /// them. On a direct CDP attachment a handle is the tab's target id.
    ///
    /// # Errors
    ///
    /// The engine's error, or [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) after
    /// [`quit`](Self::quit).
    pub async fn window_handles(&self) -> Result<Vec<String>, SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.tab_handles().await;
        }
        let handles = self.webdriver()?.windows().await?;
        Ok(handles.iter().map(ToString::to_string).collect())
    }

    /// The handle of the window or tab the session is on.
    ///
    /// # Errors
    ///
    /// See [`window_handles`](Self::window_handles).
    pub async fn window_handle(&self) -> Result<String, SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return Ok(page.to_string());
        }
        Ok(self.webdriver()?.window().await?.to_string())
    }

    /// Makes `page` the tab a direct CDP attachment drives, brought to the
    /// front, at its top document.
    pub(crate) async fn switch_to_tab(&self, page: Page) -> Result<(), SeleniumBaseError> {
        page.bring_to_front().await?;
        self.external_page.set(Some(page));
        self.leave_frames();
        Ok(())
    }

    /// The position and size of the window.
    ///
    /// # Errors
    ///
    /// The engine's error.
    pub async fn window_rect(&self) -> Result<crate::base::options::WindowRect, SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            let bounds = page.window().bounds().await?;
            return Ok(crate::base::options::WindowRect::new(
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
            ));
        }
        let rect = self.webdriver()?.get_window_rect().await?;
        Ok(crate::base::options::WindowRect::new(
            rect.x,
            rect.y,
            rect.width,
            rect.height,
        ))
    }

    /// Moves and resizes the window.
    ///
    /// # Errors
    ///
    /// The engine's error.
    pub async fn set_window_rect(
        &self,
        x: i64,
        y: i64,
        width: u32,
        height: u32,
    ) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page
                .window()
                .set_bounds(x, y, i64::from(width), i64::from(height))
                .await;
        }
        self.webdriver()?
            .set_window_rect(x, y, width, height)
            .await?;
        Ok(())
    }

    /// Minimizes the window.
    ///
    /// # Errors
    ///
    /// The engine's error.
    pub async fn minimize_window(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.window().minimize().await;
        }
        self.webdriver()?.minimize_window().await?;
        Ok(())
    }

    /// Makes the window fullscreen.
    ///
    /// # Errors
    ///
    /// The engine's error.
    pub async fn fullscreen_window(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.window().fullscreen().await;
        }
        self.webdriver()?.fullscreen_window().await?;
        Ok(())
    }

    /// Closes the window or tab the session is on. The session has none after
    /// it, until it switches to another.
    ///
    /// # Errors
    ///
    /// The engine's error.
    pub async fn close_window(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.close().await;
        }
        self.invalidate_direct_ws();
        self.webdriver()?.close_window().await?;
        Ok(())
    }

    /// Resolves inside the active iframe scope when entered, or the top-level document otherwise.
    pub(super) fn cdp_locator(&self, page: &Page, selector: Selector) -> Locator {
        match self.frame_scope() {
            Some(frame) => frame.locator(selector),
            None => page.locator(selector),
        }
    }

    /// The frames entered so far, outermost first.
    fn entered_frames(&self) -> std::sync::MutexGuard<'_, Vec<Locator>> {
        // A panic while the list was held cannot leave it half-written: it is
        // only pushed to, popped and cleared.
        crate::common::poison::locked(&self.frames)
    }

    /// The locator of the frame the session is in, or `None` at the top
    /// document: what a search starts from.
    pub(super) fn frame_scope(&self) -> Option<Locator> {
        self.entered_frames().last().cloned()
    }

    /// Switches into the frame `element` is, as WebDriver's `switch_to.frame`
    /// does: the session's later searches, scripts and clicks happen inside it.
    ///
    /// # Errors
    ///
    /// The driver's error if the element is not a frame; on a direct CDP
    /// attachment, [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) for an element that
    /// is neither an `<iframe>` nor a `<frame>`.
    pub(crate) async fn enter_frame_element(
        &self,
        element: &Element,
    ) -> Result<(), SeleniumBaseError> {
        if let Some(raw) = element.as_webdriver_element() {
            return raw
                .clone()
                .enter_frame()
                .await
                .map_err(SeleniumBaseError::from);
        }
        let tag = element.tag().await?;
        let Some(locator) = element
            .as_locator()
            .filter(|_| tag == "iframe" || tag == "frame")
        else {
            return Err(SeleniumBaseError::invalid_selector(format!(
                "'{element}' is a <{tag}>, not an <iframe> or a <frame>, so the session cannot \
                     switch into it"
            )));
        };
        self.entered_frames().push(locator.clone());
        Ok(())
    }

    /// Switches to the frame that holds the one the session is in.
    ///
    /// # Errors
    ///
    /// The driver's error, or [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) after
    /// [`quit`](Self::quit).
    pub async fn switch_to_parent_frame(&self) -> Result<(), SeleniumBaseError> {
        if self.external_page.is_some() {
            self.entered_frames().pop();
            return Ok(());
        }
        self.webdriver()?.enter_parent_frame().await?;
        Ok(())
    }

    /// The first element `selector` matches on `page`, as of now.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches,
    /// [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector cannot match.
    pub(super) async fn cdp_find(
        &self,
        page: &Page,
        selector: Selector,
    ) -> Result<Element, SeleniumBaseError> {
        let locator = self.cdp_locator(page, selector.clone());
        if locator.exists().await? {
            Ok(Element::cdp(locator, selector, self.external_page.watch()))
        } else {
            Err(SeleniumBaseError::element_not_found(selector.to_string()))
        }
    }

    /// Every element `selector` matches on `page`, as of now, each pinned to
    /// its position; none is an empty list.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector cannot match.
    pub(super) async fn cdp_find_all(
        &self,
        page: &Page,
        selector: Selector,
    ) -> Result<Vec<Element>, SeleniumBaseError> {
        let locators = self.cdp_locator(page, selector.clone()).all().await?;
        Ok(locators
            .into_iter()
            .map(|locator| Element::cdp(locator, selector.clone(), self.external_page.watch()))
            .collect())
    }
}
