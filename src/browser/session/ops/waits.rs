//! The waits of a session: for an element to appear, be shown, be clickable,
//! go away, or contain a text.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::{Value, json};
use thirtyfour::common::command::Selector as WireSelector;
use thirtyfour::prelude::{WebDriver, WebElement};

use crate::base::selectors::Selector;
use crate::base::shadow::is_shadow_selector;
use crate::browser::element::Element;
use crate::browser::shadow_find;
use crate::error::SeleniumBaseError;
use crate::utilities::retry::{RetryPolicy, poll_until};

use super::browser_session::BrowserSession;

/// Compact CSS visibility probe returning the DOM element directly (`null` if
/// missing, `false` if hidden, `0` if the selector is invalid).
const WD_FIND_CSS_VISIBLE_JS: &str = "\
let e;try{e=document.querySelector(arguments[0]);}catch(x){return 0;}\
if(!e)return null;\
return(typeof e.checkVisibility==='function'\
?(e.checkVisibility({checkOpacity:true,checkVisibilityCSS:true})&&e.getClientRects().length>0)\
:(e.getClientRects().length>0&&getComputedStyle(e).visibility!=='hidden'&&getComputedStyle(e).visibility!=='collapse'))?e:false;";

/// Compact CSS clickable probe (visible and enabled) returning the DOM element
/// directly (`null` if missing, `false` if hidden/disabled, `0` if invalid).
const WD_FIND_CSS_CLICKABLE_JS: &str = "\
let e;try{e=document.querySelector(arguments[0]);}catch(x){return 0;}\
if(!e)return null;\
if(!(typeof e.checkVisibility==='function'\
?(e.checkVisibility({checkOpacity:true,checkVisibilityCSS:true})&&e.getClientRects().length>0)\
:(e.getClientRects().length>0&&getComputedStyle(e).visibility!=='hidden'&&getComputedStyle(e).visibility!=='collapse')))return false;\
return e.matches(':disabled')?false:e;";

/// Single-round-trip WebDriver probe: locates a CSS or XPath element, verifies
/// visibility (and optionally enabledness), optionally clears an editable text
/// input via its native prototype setter, and returns the DOM node directly as
/// a W3C `WebElement` alongside a `cleared` flag.
const WD_FIND_READY_JS: &str = "\
const kind = arguments[0], q = arguments[1], needEnabled = arguments[2], clearInput = arguments[3];\
let el = null;\
try {\
  el = kind === 'css'\
    ? document.querySelector(q)\
    : document.evaluate(q, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue;\
} catch (e) { return { __sbrs: 'invalid' }; }\
if (!el) return { __sbrs: 'missing' };\
if (el.nodeType !== 1) return { __sbrs: 'pending' };\
const vis = typeof el.checkVisibility === 'function'\
  ? (el.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true }) && el.getClientRects().length > 0)\
  : (el.getClientRects().length > 0 && getComputedStyle(el).visibility !== 'hidden' && getComputedStyle(el).visibility !== 'collapse');\
if (!vis) return { __sbrs: 'pending' };\
if (needEnabled && el.matches(':disabled')) return { __sbrs: 'pending' };\
let cleared = false;\
if (clearInput) {\
  const tag = el.tagName;\
  const isTextInput = tag === 'TEXTAREA' || (tag === 'INPUT' && !/^(button|checkbox|file|hidden|image|radio|reset|submit)$/i.test(el.type || 'text'));\
  if (isTextInput && !el.disabled && !el.readOnly) {\
    if (el.value !== '') {\
      const proto = tag === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;\
      const desc = Object.getOwnPropertyDescriptor(proto, 'value');\
      if (desc && desc.set) desc.set.call(el, ''); else el.value = '';\
      el.dispatchEvent(new Event('input', { bubbles: true }));\
    }\
    cleared = true;\
  }\
}\
return { __sbrs: 'ok', el: el, cleared: cleared };";

/// Single-round-trip WebDriver probe: locates a CSS or XPath element and
/// returns its shown text (live `.value` for `<input>`/`<textarea>`, rendered
/// visible text for other elements).
const WD_FIND_TEXT_JS: &str = "\
const kind = arguments[0], q = arguments[1];\
let el = null;\
try {\
  el = kind === 'css'\
    ? document.querySelector(q)\
    : document.evaluate(q, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue;\
} catch (e) { return { __sbrs: 'invalid' }; }\
if (!el) return { __sbrs: 'missing' };\
const tag = el.tagName ? el.tagName.toUpperCase() : '';\
if (tag === 'INPUT' || tag === 'TEXTAREA') {\
  return { __sbrs: 'ok', text: el.value || '' };\
}\
if (el.nodeType === 1) {\
  if (el.getClientRects().length === 0) return { __sbrs: 'ok', text: '' };\
  const cs = getComputedStyle(el);\
  if (cs.visibility === 'hidden' || cs.visibility === 'collapse') return { __sbrs: 'ok', text: '' };\
}\
const raw = typeof el.innerText === 'string' ? el.innerText : (el.textContent || '');\
return { __sbrs: 'ok', text: raw.trim() };";

/// Maps plain CSS (non-shadow) and XPath selectors to `(kind, query)` arguments
/// for [`WD_FIND_READY_JS`] / [`WD_FIND_TEXT_JS`].
fn js_probe_query(
    selector: &Selector,
) -> Result<Option<(&'static str, String)>, SeleniumBaseError> {
    let by = shadow_find::by_of(selector)?;
    let wire: WireSelector = by.into();
    match &*wire.name {
        "css selector" if !is_shadow_selector(&wire.query) => {
            Ok(Some(("css", wire.query.to_string())))
        }
        "xpath" => Ok(Some(("xpath", wire.query.to_string()))),
        _ => Ok(None),
    }
}

enum JsReadyProbe {
    Ready(Element, bool),
    NotYet,
    Unsupported,
}

enum JsTextProbe {
    Found(String),
    NotYet,
    Unsupported,
}

#[derive(Clone, Copy)]
enum ProbeMode {
    Visible,
    VisibleAndClear,
    Clickable,
}

async fn probe_webdriver_ready(
    driver: &WebDriver,
    selector: &Selector,
    kind: &'static str,
    query: &str,
    mode: ProbeMode,
) -> JsReadyProbe {
    let compact_script = match (kind, mode) {
        ("css", ProbeMode::Visible) => Some(WD_FIND_CSS_VISIBLE_JS),
        ("css", ProbeMode::Clickable) => Some(WD_FIND_CSS_CLICKABLE_JS),
        _ => None,
    };
    let ret = if let Some(script) = compact_script {
        match driver.execute(script, vec![json!(query)]).await {
            Ok(ret) => ret,
            Err(error) => {
                tracing::trace!(%error, %selector, "JS readiness probe errored");
                return JsReadyProbe::NotYet;
            }
        }
    } else {
        let (need_enabled, clear_input) = match mode {
            ProbeMode::Visible => (false, false),
            ProbeMode::VisibleAndClear => (false, true),
            ProbeMode::Clickable => (true, false),
        };
        let args = vec![
            json!(kind),
            json!(query),
            json!(need_enabled),
            json!(clear_input),
        ];
        match driver.execute(WD_FIND_READY_JS, args).await {
            Ok(ret) => ret,
            Err(error) => {
                tracing::trace!(%error, %selector, "JS readiness probe errored");
                return JsReadyProbe::NotYet;
            }
        }
    };
    let val = ret.json();
    if let Some(status) = val.get("__sbrs").and_then(Value::as_str) {
        return match status {
            "ok" => {
                let Some(el_val) = val.get("el") else {
                    return JsReadyProbe::Unsupported;
                };
                let cleared = val.get("cleared").and_then(Value::as_bool).unwrap_or(false);
                match WebElement::from_json(el_val.clone(), Arc::clone(driver)) {
                    Ok(raw) => JsReadyProbe::Ready(
                        Element::new(raw, driver.clone(), selector.clone()),
                        cleared,
                    ),
                    Err(error) => {
                        tracing::trace!(%error, %selector, "JS readiness probe element decode failed");
                        JsReadyProbe::Unsupported
                    }
                }
            }
            "missing" | "pending" | "invalid" => JsReadyProbe::NotYet,
            _ => JsReadyProbe::Unsupported,
        };
    }
    if compact_script.is_some() {
        if val.is_null() || val.is_boolean() || val.is_number() {
            return JsReadyProbe::NotYet;
        }
        if val.is_object() {
            return match ret.element() {
                Ok(raw) => {
                    JsReadyProbe::Ready(Element::new(raw, driver.clone(), selector.clone()), false)
                }
                Err(error) => {
                    tracing::trace!(%error, %selector, "JS readiness probe element decode failed");
                    JsReadyProbe::Unsupported
                }
            };
        }
    }
    JsReadyProbe::Unsupported
}

async fn probe_webdriver_text(
    driver: &WebDriver,
    selector: &Selector,
    kind: &'static str,
    query: &str,
) -> JsTextProbe {
    let args = vec![json!(kind), json!(query)];
    let ret = match driver.execute(WD_FIND_TEXT_JS, args).await {
        Ok(ret) => ret,
        Err(error) => {
            tracing::trace!(%error, %selector, "JS text probe errored");
            return JsTextProbe::NotYet;
        }
    };
    let val = ret.json();
    let Some(status) = val.get("__sbrs").and_then(Value::as_str) else {
        return JsTextProbe::Unsupported;
    };
    match status {
        "ok" => val
            .get("text")
            .and_then(Value::as_str)
            .map_or(JsTextProbe::Unsupported, |text| {
                JsTextProbe::Found(text.to_owned())
            }),
        "missing" | "invalid" => JsTextProbe::NotYet,
        _ => JsTextProbe::Unsupported,
    }
}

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
        let js_query =
            if self.pure_cdp_page().is_none() && self.js_probe_supported.load(Ordering::Relaxed) {
                js_probe_query(&selector)?
            } else {
                None
            };

        poll_until(
            Duration::from_secs(timeout_secs),
            WAIT_POLL_POLICY,
            || async {
                if let (Some((kind, query)), Ok(driver)) = (&js_query, self.webdriver())
                    && self.js_probe_supported.load(Ordering::Relaxed)
                {
                    match probe_webdriver_ready(driver, &selector, kind, query, ProbeMode::Visible)
                        .await
                    {
                        JsReadyProbe::Ready(element, _) => return Some(element),
                        JsReadyProbe::NotYet => return None,
                        JsReadyProbe::Unsupported => {
                            self.js_probe_supported.store(false, Ordering::Relaxed);
                        }
                    }
                }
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

    /// Waits for `selector` to become visible and, on WebDriver sessions with
    /// editable text inputs, clears its value in the same round trip.
    ///
    /// Returns `(element, already_cleared)` so callers can skip a redundant
    /// `POST /clear` WebDriver call when `already_cleared` is `true`.
    pub(crate) async fn wait_for_visible_and_clear_input(
        &self,
        selector: impl Into<Selector>,
        timeout_secs: u64,
    ) -> Result<(Element, bool), SeleniumBaseError> {
        self.ensure_started()?;
        let selector = shadow_find::checked(selector)?;
        let js_query =
            if self.pure_cdp_page().is_none() && self.js_probe_supported.load(Ordering::Relaxed) {
                js_probe_query(&selector)?
            } else {
                None
            };

        poll_until(
            Duration::from_secs(timeout_secs),
            WAIT_POLL_POLICY,
            || async {
                if let (Some((kind, query)), Ok(driver)) = (&js_query, self.webdriver())
                    && self.js_probe_supported.load(Ordering::Relaxed)
                {
                    match probe_webdriver_ready(
                        driver,
                        &selector,
                        kind,
                        query,
                        ProbeMode::VisibleAndClear,
                    )
                    .await
                    {
                        JsReadyProbe::Ready(element, cleared) => return Some((element, cleared)),
                        JsReadyProbe::NotYet => return None,
                        JsReadyProbe::Unsupported => {
                            self.js_probe_supported.store(false, Ordering::Relaxed);
                        }
                    }
                }
                match self.find(selector.clone()).await {
                    Ok(element) if element_is_visible(&element, &selector).await => {
                        Some((element, false))
                    }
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

    /// Waits up to `timeout_secs` seconds for `selector` to appear and returns
    /// its shown text in a single WebDriver round trip when JS probing is active.
    pub(crate) async fn wait_for_element_text(
        &self,
        selector: impl Into<Selector>,
        timeout_secs: u64,
    ) -> Result<String, SeleniumBaseError> {
        self.ensure_started()?;
        let selector = shadow_find::checked(selector)?;
        let js_query =
            if self.pure_cdp_page().is_none() && self.js_probe_supported.load(Ordering::Relaxed) {
                js_probe_query(&selector)?
            } else {
                None
            };

        if let (Some((kind, query)), Ok(driver)) = (&js_query, self.webdriver()) {
            let polled = poll_until(
                Duration::from_secs(timeout_secs),
                WAIT_POLL_POLICY,
                || async {
                    if !self.js_probe_supported.load(Ordering::Relaxed) {
                        return Some(None);
                    }
                    match probe_webdriver_text(driver, &selector, kind, query).await {
                        JsTextProbe::Found(text) => Some(Some(text)),
                        JsTextProbe::NotYet => None,
                        JsTextProbe::Unsupported => {
                            self.js_probe_supported.store(false, Ordering::Relaxed);
                            Some(None)
                        }
                    }
                },
            )
            .await;
            match polled {
                Some(Some(text)) => return Ok(text),
                Some(None) => {}
                None => {
                    return Err(timed_out(format!("element {selector}"), timeout_secs));
                }
            }
        }

        let element = self
            .wait_for_element(selector.clone(), timeout_secs)
            .await?;
        match element.text().await {
            Ok(text) => Ok(text),
            Err(error) if matches!(error.kind(), crate::error::ErrorKind::StaleElement { .. }) => {
                self.text(selector).await
            }
            Err(error) => Err(error),
        }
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
        let js_query =
            if self.pure_cdp_page().is_none() && self.js_probe_supported.load(Ordering::Relaxed) {
                js_probe_query(&selector)?
            } else {
                None
            };

        poll_until(
            Duration::from_secs(timeout_secs),
            WAIT_POLL_POLICY,
            || async {
                if let (Some((kind, query)), Ok(driver)) = (&js_query, self.webdriver())
                    && self.js_probe_supported.load(Ordering::Relaxed)
                {
                    match probe_webdriver_ready(
                        driver,
                        &selector,
                        kind,
                        query,
                        ProbeMode::Clickable,
                    )
                    .await
                    {
                        JsReadyProbe::Ready(element, _) => return Some(element),
                        JsReadyProbe::NotYet => return None,
                        JsReadyProbe::Unsupported => {
                            self.js_probe_supported.store(false, Ordering::Relaxed);
                        }
                    }
                }
                match self.find(selector.clone()).await {
                    Ok(element)
                        if element_is_visible(&element, &selector).await
                            && element_is_enabled(&element, &selector).await =>
                    {
                        Some(element)
                    }
                    Ok(_) => None,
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

#[cfg(test)]
mod fast_probe_tests {
    use serde_json::json;

    use crate::base::config::BrowserConfig;
    use crate::common::webdriver_mock::{MockWebDriver, Reply, element};

    use super::*;

    #[tokio::test]
    async fn single_round_trip_text_and_clear_probes_run_on_real_webdriver() {
        let driver = MockWebDriver::start(json!({ "browserVersion": "142.0.0.0" }), |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/execute/sync") => {
                    let script = req.body["script"].as_str().unwrap_or("");
                    if script.contains("el.innerText") {
                        Reply::Value(json!({ "__sbrs": "ok", "text": "hello" }))
                    } else {
                        Reply::Value(json!({
                            "__sbrs": "ok",
                            "el": element("e1"),
                            "cleared": true
                        }))
                    }
                }
                _ => Reply::Error(404, "unknown command"),
            }
        });
        let mut config = BrowserConfig::builder()
            .webdriver_url(driver.url())
            .build()
            .expect("valid config");
        config.session.auto_start_driver = false;
        let session = BrowserSession::connect(config)
            .await
            .expect("session connects");

        let text = session
            .wait_for_element_text("#para", 2)
            .await
            .expect("single-trip text succeeds");
        assert_eq!(text, "hello");
        assert!(driver.requests("/element").is_empty());

        let (_el, cleared) = session
            .wait_for_visible_and_clear_input("#field", 2)
            .await
            .expect("single-trip visible+clear succeeds");
        assert!(cleared);
        assert_eq!(driver.requests("/execute/sync").len(), 2);
    }

    #[tokio::test]
    async fn fast_cdp_screenshot_falls_back_to_w3c_when_unsupported() {
        let driver = MockWebDriver::start(json!({ "browserVersion": "142.0.0.0" }), |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/goog/cdp/execute") => Reply::Error(404, "unknown command"),
                // Base64 for "PNG!"
                ("GET", "/screenshot") => Reply::Value(json!("UE5HIQ==")),
                _ => Reply::Value(serde_json::Value::Null),
            }
        });
        let mut config = BrowserConfig::builder()
            .webdriver_url(driver.url())
            .build()
            .expect("valid config");
        config.session.auto_start_driver = false;
        let session = BrowserSession::connect(config)
            .await
            .expect("session connects");

        let first = session
            .screenshot_as_png()
            .await
            .expect("fallback screenshot succeeds");
        assert_eq!(first, b"PNG!");
        let second = session
            .screenshot_as_png()
            .await
            .expect("second screenshot uses cached fallback");
        assert_eq!(second, b"PNG!");
        // `/goog/cdp/execute` was probed once and disabled after failing.
        assert_eq!(driver.requests("/goog/cdp/execute").len(), 1);
        assert_eq!(driver.requests("/screenshot").len(), 2);
    }
}
