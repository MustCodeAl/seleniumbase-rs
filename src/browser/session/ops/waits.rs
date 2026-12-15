//! The waits of a session: for an element to appear, be shown, be clickable,
//! go away, or contain a text.

use std::time::Duration;

use crate::base::selectors::Selector;
use crate::browser::element::Element;
use crate::browser::shadow_find;
use crate::error::SeleniumBaseError;
use crate::utilities::retry::{RetryPolicy, poll_until};

use super::browser_session::BrowserSession;

/// Responsive polling policy for WebDriver element waits: starts at 25 ms so
/// newly rendered elements are noticed promptly, and backs off gently to 100 ms
/// (matching Python SeleniumBase's 0.1 s poll cadence) on longer waits.
const WAIT_POLL_POLICY: RetryPolicy = RetryPolicy {
    max_attempts: usize::MAX,
    base_delay: Duration::from_millis(25),
    backoff_factor: 1.5,
    max_delay: Duration::from_millis(100),
};

async fn element_is_visible(element: &Element, selector: &Selector) -> bool {
    match element.is_visible().await {
        Ok(visible) => visible,
        Err(error) => {
            tracing::trace!(%error, %selector, "element visibility probe failed while waiting");
            false
        }
    }
}

async fn element_is_enabled(element: &Element, selector: &Selector) -> bool {
    match element.is_enabled().await {
        Ok(enabled) => enabled,
        Err(error) => {
            tracing::trace!(%error, %selector, "element enabled probe failed while waiting");
            false
        }
    }
}

impl BrowserSession {
    /// Waits up to `timeout_secs` seconds for `selector` to match an element,
    /// and returns it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) at once for a selector
    /// that can never match, and [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) naming the
    /// selector if nothing matches in time.
    pub async fn wait_for_element(
        &self,
        selector: impl Into<Selector>,
        timeout_secs: u64,
    ) -> Result<Element, SeleniumBaseError> {
        self.ensure_started()?;
        let selector = shadow_find::checked(selector)?;

        poll_until(
            Duration::from_secs(timeout_secs),
            WAIT_POLL_POLICY,
            || async {
                match self.find(selector.clone()).await {
                    Ok(element) => Some(element),
                    Err(error) => {
                        tracing::trace!(%error, %selector, "element not ready yet during wait");
                        None
                    }
                }
            },
        )
        .await
        .ok_or_else(|| timed_out(format!("element {selector}"), timeout_secs))
    }

    /// Waits up to `timeout_secs` seconds for `selector` to become visible, and
    /// returns the element.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) at once for a selector
    /// that can never match, and [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) naming the
    /// selector if it is not visible in time.
    pub async fn wait_for_element_visible(
        &self,
        selector: impl Into<Selector>,
        timeout_secs: u64,
    ) -> Result<Element, SeleniumBaseError> {
        self.ensure_started()?;
        let selector = shadow_find::checked(selector)?;

        poll_until(
            Duration::from_secs(timeout_secs),
            WAIT_POLL_POLICY,
            || async {
                match self.find(selector.clone()).await {
                    Ok(element) if element_is_visible(&element, &selector).await => Some(element),
                    Ok(_) => None,
                    Err(error) => {
                        tracing::trace!(%error, %selector, "element not ready yet during visibility wait");
                        None
                    }
                }
            },
        )
        .await
        .ok_or_else(|| timed_out(format!("element {selector} to be visible"), timeout_secs))
    }

    /// Waits up to `timeout_secs` seconds for `selector` to become clickable
    /// (visible and enabled), and returns the element.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) at once for a selector
    /// that can never match, and [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) naming the
    /// selector if it is not clickable in time.
    pub async fn wait_for_element_clickable(
        &self,
        selector: impl Into<Selector>,
        timeout_secs: u64,
    ) -> Result<Element, SeleniumBaseError> {
        self.ensure_started()?;
        let selector = shadow_find::checked(selector)?;

        poll_until(
            Duration::from_secs(timeout_secs),
            WAIT_POLL_POLICY,
            || async {
                match self.find(selector.clone()).await {
                    Ok(element) => {
                        let (visible, enabled) = tokio::join!(
                            element_is_visible(&element, &selector),
                            element_is_enabled(&element, &selector),
                        );
                        (visible && enabled).then_some(element)
                    }
                    Err(error) => {
                        tracing::trace!(%error, %selector, "element not ready yet during clickable wait");
                        None
                    }
                }
            },
        )
        .await
        .ok_or_else(|| timed_out(format!("element {selector} to be clickable"), timeout_secs))
    }

    /// Waits up to `timeout_secs` seconds for `selector` to be removed.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) at once for a selector
    /// that can never match, and [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) naming the
    /// selector if it is still there when the time is up.
    pub async fn wait_for_element_absent(
        &self,
        selector: impl Into<Selector>,
        timeout_secs: u64,
    ) -> Result<(), SeleniumBaseError> {
        self.ensure_started()?;
        let selector = shadow_find::checked(selector)?;

        poll_until(
            Duration::from_secs(timeout_secs),
            WAIT_POLL_POLICY,
            || async {
                match self.find_all(selector.clone()).await {
                    Ok(elements) if elements.is_empty() => Some(()),
                    Err(_) => Some(()),
                    _ => None,
                }
            },
        )
        .await
        .ok_or_else(|| timed_out(format!("element {selector} to be absent"), timeout_secs))
    }

    /// Waits up to `timeout_secs` seconds for the element at `selector` to
    /// contain `expected_substring`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) at once for a selector
    /// that can never match, and [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) naming the
    /// text and the selector if the text does not appear in time.
    pub async fn wait_for_text(
        &self,
        selector: impl Into<Selector>,
        expected_substring: &str,
        timeout_secs: u64,
    ) -> Result<(), SeleniumBaseError> {
        self.ensure_started()?;
        let selector = shadow_find::checked(selector)?;

        poll_until(
            Duration::from_secs(timeout_secs),
            WAIT_POLL_POLICY,
            || async {
                match self.find(selector.clone()).await {
                    Ok(element) => match element.text().await {
                        Ok(text) if text.contains(expected_substring) => Some(()),
                        Ok(_) => None,
                        Err(error) => {
                            tracing::trace!(%error, %selector, "text probe failed while waiting for text");
                            None
                        }
                    },
                    Err(error) => {
                        tracing::trace!(%error, %selector, "element not ready while waiting for text");
                        None
                    }
                }
            },
        )
        .await
        .ok_or_else(|| {
            timed_out(
                format!("text '{expected_substring}' in element {selector}"),
                timeout_secs,
            )
        })
    }

    /// Double-clicks the element `selector` finds, once it is clickable.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) for an invalid
    /// selector, [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the element is not
    /// clickable within 10 seconds, or
    /// [`ErrorKind::ElementNotInteractable`](crate::ErrorKind::ElementNotInteractable),
    /// [`ErrorKind::StaleElement`](crate::ErrorKind::StaleElement),
    /// [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver), or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if double-clicking fails.
    pub async fn double_click(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_element_clickable(selector, 10)
            .await?
            .double_click()
            .await
    }

    /// Right-clicks the element `selector` finds, once it is clickable.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) for an invalid
    /// selector, [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the element is not
    /// clickable within 10 seconds, or
    /// [`ErrorKind::ElementNotInteractable`](crate::ErrorKind::ElementNotInteractable),
    /// [`ErrorKind::StaleElement`](crate::ErrorKind::StaleElement),
    /// [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver), or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if right-clicking fails.
    pub async fn context_click(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_element_clickable(selector, 10)
            .await?
            .right_click()
            .await
    }
}

/// The error of a wait that ran out of time: a [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout)
/// that names what was waited for and for how long.
fn timed_out(what: String, timeout_secs: u64) -> SeleniumBaseError {
    SeleniumBaseError::wait_timeout(
        format!("timed out waiting for {what}"),
        Some(Duration::from_secs(timeout_secs)),
    )
}
