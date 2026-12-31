//! Native async Playwright-style locators with strict mode and auto-waiting.
//!
//! [`PlaywrightLocator`] mirrors Playwright's lazy locator model directly on top
//! of `seleniumbase-rs`'s async pure-CDP [`Page`]:
//!
//! * **Strict mode by default:** single-element actions and reads (`click`,
//!   `fill`, `inner_text`, `text_content`, `input_value`, `attribute`,
//!   `wait_for`) return an [`ErrorKind::Playwright`] error immediately when the
//!   locator matches more than one element, unless narrowed with
//!   [`first`](PlaywrightLocator::first), [`last`](PlaywrightLocator::last),
//!   [`nth`](PlaywrightLocator::nth), or opted out via
//!   [`non_strict`](PlaywrightLocator::non_strict).
//! * **Auto-waiting actionability:** every action retries with fast exponential
//!   backoff until the element is attached, visible, enabled, unobstructed
//!   (`elementFromPoint` hit-test), and (for [`fill`](PlaywrightLocator::fill))
//!   editable, or until its timeout elapses.
//! * **Trusted CDP input:** [`click`](PlaywrightLocator::click) and
//!   [`double_click`](PlaywrightLocator::double_click) dispatch real CDP pointer events
//!   via [`Page::mouse`], pipelining move, press, and release into a single
//!   ordered flush.

use std::fmt;
use std::time::Duration;

use seleniumbase_rs::json::{Value, to_string};
use seleniumbase_rs::sb_cdp::{Page, Point, State};
use seleniumbase_rs::tokio;
use seleniumbase_rs::{ErrorKind, SeleniumBaseError};

/// Target state for [`PlaywrightLocator::wait_for`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum WaitForState {
    /// Element is connected to the DOM.
    Attached,
    /// Element is no longer connected to the DOM.
    Detached,
    /// Element is attached and has a non-empty, visible bounding box.
    #[default]
    Visible,
    /// Element is detached or visually hidden.
    Hidden,
}

impl WaitForState {
    const fn as_js(self) -> &'static str {
        match self {
            Self::Attached => "attached",
            Self::Detached => "detached",
            Self::Visible => "visible",
            Self::Hidden => "hidden",
        }
    }
}

impl From<State> for WaitForState {
    fn from(state: State) -> Self {
        match state {
            State::Present => Self::Attached,
            State::Absent => Self::Detached,
            State::Visible => Self::Visible,
            State::Hidden | _ => Self::Hidden,
        }
    }
}

/// Strategy used by [`PlaywrightLocator`] to match DOM elements.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LocatorQuery {
    Selector(String),
    Role {
        role: String,
        name: Option<String>,
        exact: bool,
        checked: Option<bool>,
        disabled: Option<bool>,
    },
    Text {
        text: String,
        exact: bool,
    },
    Label {
        text: String,
        exact: bool,
    },
    Placeholder {
        text: String,
        exact: bool,
    },
    AltText {
        text: String,
        exact: bool,
    },
    Title {
        text: String,
        exact: bool,
    },
    TestId(String),
}

impl LocatorQuery {
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::Selector(sel) => sel.clone(),
            Self::Role {
                role,
                name: Some(name),
                ..
            } => format!("role={role}[name={name:?}]"),
            Self::Role {
                role, name: None, ..
            } => format!("role={role}"),
            Self::Text { text, .. } => format!("text={text:?}"),
            Self::Label { text, .. } => format!("label={text:?}"),
            Self::Placeholder { text, .. } => format!("placeholder={text:?}"),
            Self::AltText { text, .. } => format!("alt_text={text:?}"),
            Self::Title { text, .. } => format!("title={text:?}"),
            Self::TestId(id) => format!("test_id={id:?}"),
        }
    }

    fn to_js_spec(&self) -> Result<String, SeleniumBaseError> {
        let value = match self {
            Self::Selector(sel) => {
                if let Some(rest) = sel.strip_prefix("css=") {
                    seleniumbase_rs::json::json!({ "kind": "css", "value": rest })
                } else if let Some(rest) = sel.strip_prefix("xpath=") {
                    seleniumbase_rs::json::json!({ "kind": "xpath", "value": rest })
                } else if let Some(rest) = sel.strip_prefix("text=") {
                    seleniumbase_rs::json::json!({ "kind": "text", "value": rest, "exact": false })
                } else if let Some(rest) = sel.strip_prefix("id=") {
                    seleniumbase_rs::json::json!({ "kind": "id", "value": rest })
                } else if let Some(rest) = sel.strip_prefix("data-testid=") {
                    seleniumbase_rs::json::json!({ "kind": "testId", "value": rest })
                } else if sel.starts_with("//") || sel.starts_with('(') {
                    seleniumbase_rs::json::json!({ "kind": "xpath", "value": sel })
                } else {
                    seleniumbase_rs::json::json!({ "kind": "css", "value": sel })
                }
            }
            Self::Role {
                role,
                name,
                exact,
                checked,
                disabled,
            } => seleniumbase_rs::json::json!({
                "kind": "role",
                "role": role,
                "name": name,
                "exact": exact,
                "checked": checked,
                "disabled": disabled,
            }),
            Self::Text { text, exact } => seleniumbase_rs::json::json!({
                "kind": "text",
                "value": text,
                "exact": exact,
            }),
            Self::Label { text, exact } => seleniumbase_rs::json::json!({
                "kind": "label",
                "value": text,
                "exact": exact,
            }),
            Self::Placeholder { text, exact } => seleniumbase_rs::json::json!({
                "kind": "placeholder",
                "value": text,
                "exact": exact,
            }),
            Self::AltText { text, exact } => seleniumbase_rs::json::json!({
                "kind": "altText",
                "value": text,
                "exact": exact,
            }),
            Self::Title { text, exact } => seleniumbase_rs::json::json!({
                "kind": "title",
                "value": text,
                "exact": exact,
            }),
            Self::TestId(id) => seleniumbase_rs::json::json!({
                "kind": "testId",
                "value": id,
            }),
        };
        to_string(&value).map_err(|error| {
            SeleniumBaseError::new(
                ErrorKind::Playwright("failed to encode locator spec".to_owned()),
                error,
            )
        })
    }
}

/// Optional position filter applied to a locator's matched elements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Nth {
    First,
    Last,
    Index(usize),
}

impl Nth {
    fn to_js(self) -> String {
        match self {
            Self::First => "\"first\"".to_owned(),
            Self::Last => "\"last\"".to_owned(),
            Self::Index(i) => i.to_string(),
        }
    }
}

/// Shared JS resolver and Playwright actionability checks embedded once per
/// evaluation. Uses fast native `document.querySelectorAll` on plain CSS
/// selectors and supports ARIA roles, labels, text, placeholders, test IDs,
/// and XPath.
const RESOLVE_HELPERS_JS: &str = r#"
const norm = (s) => (s || '').replace(/\s+/g, ' ').trim();
const matchText = (actual, expected, exact) => {
  const a = norm(actual);
  const e = norm(expected);
  return exact ? a === e : a.toLowerCase().includes(e.toLowerCase());
};
const isVisibleEl = (el) => {
  if (!el || !el.isConnected) return false;
  const st = window.getComputedStyle(el);
  if (!st || st.visibility === 'hidden' || st.visibility === 'collapse' || st.display === 'none') {
    return false;
  }
  const rects = el.getClientRects();
  if (!rects || rects.length === 0) return false;
  const r = el.getBoundingClientRect();
  return r.width > 0 && r.height > 0;
};
const isDisabledEl = (el) => {
  if (el.disabled === true || el.getAttribute('aria-disabled') === 'true') return true;
  const fs = el.closest && el.closest('fieldset[disabled]');
  if (fs) {
    const leg = fs.querySelector(':scope > legend');
    if (!leg || !leg.contains(el)) return true;
  }
  return false;
};
const accessibleName = (el) => {
  const al = el.getAttribute('aria-label');
  if (al) return al;
  const alb = el.getAttribute('aria-labelledby');
  if (alb) {
    const parts = alb.trim().split(/\s+/).map((id) => {
      const n = document.getElementById(id);
      return n ? (n.innerText || n.textContent || '') : '';
    });
    const joined = norm(parts.join(' '));
    if (joined) return joined;
  }
  if (el.labels && el.labels.length > 0) {
    const joined = norm(Array.from(el.labels).map((l) => l.innerText || l.textContent || '').join(' '));
    if (joined) return joined;
  }
  const alt = el.getAttribute('alt');
  if (alt) return alt;
  const title = el.getAttribute('title');
  if (title) return title;
  if (el.tagName === 'INPUT' && (el.type === 'button' || el.type === 'submit' || el.type === 'reset')) {
    return el.value || '';
  }
  return el.innerText || el.textContent || '';
};
const roleSelector = (role) => {
  switch (role) {
    case 'button': return '[role="button"],button,input[type="button"],input[type="submit"],input[type="reset"]';
    case 'link': return '[role="link"],a[href]';
    case 'textbox': return '[role="textbox"],textarea,input:not([type]),input[type="text"],input[type="email"],input[type="password"],input[type="search"],input[type="tel"],input[type="url"]';
    case 'checkbox': return '[role="checkbox"],input[type="checkbox"]';
    case 'radio': return '[role="radio"],input[type="radio"]';
    case 'heading': return '[role="heading"],h1,h2,h3,h4,h5,h6';
    case 'combobox': return '[role="combobox"],select';
    case 'img': return '[role="img"],img';
    default: return '[role="' + CSS.escape(role) + '"]';
  }
};
const queryAll = (spec) => {
  if (spec.kind === 'css') {
    return Array.from(document.querySelectorAll(spec.value));
  }
  if (spec.kind === 'id') {
    const el = document.getElementById(spec.value);
    return el ? [el] : [];
  }
  if (spec.kind === 'testId') {
    return Array.from(document.querySelectorAll('[data-testid="' + CSS.escape(spec.value) + '"]'));
  }
  if (spec.kind === 'xpath') {
    const snap = document.evaluate(spec.value, document, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
    const out = [];
    for (let i = 0; i < snap.snapshotLength; i += 1) {
      const node = snap.snapshotItem(i);
      if (node && node.nodeType === 1) out.push(node);
    }
    return out;
  }
  if (spec.kind === 'role') {
    let cands = Array.from(document.querySelectorAll(roleSelector(spec.role)));
    if (spec.name != null) {
      cands = cands.filter((el) => matchText(accessibleName(el), spec.name, spec.exact));
    }
    if (spec.checked != null) {
      cands = cands.filter((el) => {
        const isNative = el.tagName === 'INPUT' && (el.type === 'checkbox' || el.type === 'radio');
        const checked = isNative ? Boolean(el.checked) : el.getAttribute('aria-checked') === 'true';
        return checked === spec.checked;
      });
    }
    if (spec.disabled != null) {
      cands = cands.filter((el) => isDisabledEl(el) === spec.disabled);
    }
    return cands;
  }
  if (spec.kind === 'placeholder') {
    return Array.from(document.querySelectorAll('[placeholder]')).filter((el) =>
      matchText(el.getAttribute('placeholder'), spec.value, spec.exact)
    );
  }
  if (spec.kind === 'altText') {
    return Array.from(document.querySelectorAll('[alt]')).filter((el) =>
      matchText(el.getAttribute('alt'), spec.value, spec.exact)
    );
  }
  if (spec.kind === 'title') {
    return Array.from(document.querySelectorAll('[title]')).filter((el) =>
      matchText(el.getAttribute('title'), spec.value, spec.exact)
    );
  }
  if (spec.kind === 'label') {
    const out = [];
    const seen = new Set();
    const push = (el) => { if (el && !seen.has(el)) { seen.add(el); out.push(el); } };
    for (const lbl of document.querySelectorAll('label')) {
      if (matchText(lbl.innerText || lbl.textContent || '', spec.value, spec.exact)) {
        if (lbl.control) push(lbl.control);
      }
    }
    for (const el of document.querySelectorAll('[aria-label],[aria-labelledby]')) {
      if (matchText(accessibleName(el), spec.value, spec.exact)) push(el);
    }
    return out;
  }
  if (spec.kind === 'text') {
    const matched = [];
    const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_ELEMENT);
    let node = walker.nextNode();
    while (node) {
      if (node.tagName !== 'SCRIPT' && node.tagName !== 'STYLE') {
        const txt = node.innerText || node.textContent || '';
        if (matchText(txt, spec.value, spec.exact)) {
          const childMatches = Array.from(node.children).some((c) =>
            matchText(c.innerText || c.textContent || '', spec.value, spec.exact)
          );
          if (!childMatches) matched.push(node);
        }
      }
      node = walker.nextNode();
    }
    return matched;
  }
  return [];
};
const pickOne = (matches, nth, strict) => {
  if (matches.length === 0) return { status: 'missing' };
  if (nth === 'first') return { status: 'found', el: matches[0] };
  if (nth === 'last') return { status: 'found', el: matches[matches.length - 1] };
  if (typeof nth === 'number') {
    return nth < matches.length ? { status: 'found', el: matches[nth] } : { status: 'missing' };
  }
  if (strict && matches.length > 1) return { status: 'strict', count: matches.length };
  return { status: 'found', el: matches[0] };
};
"#;

/// A lazy Playwright-style locator bound to a [`PlaywrightPage`](crate::PlaywrightPage).
///
/// Construct one via [`PlaywrightPage::locator`](crate::PlaywrightPage::locator),
/// [`by_role`](crate::PlaywrightPage::by_role), [`by_text`](crate::PlaywrightPage::by_text),
/// [`by_label`](crate::PlaywrightPage::by_label),
/// [`by_placeholder`](crate::PlaywrightPage::by_placeholder), or
/// [`by_test_id`](crate::PlaywrightPage::by_test_id).
#[derive(Clone)]
pub struct PlaywrightLocator {
    page: Page,
    query: LocatorQuery,
    nth: Option<Nth>,
    strict: bool,
    timeout: Duration,
}

impl fmt::Debug for PlaywrightLocator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlaywrightLocator")
            .field("query", &self.query)
            .field("nth", &self.nth)
            .field("strict", &self.strict)
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl PlaywrightLocator {
    pub(crate) fn new(page: Page, query: LocatorQuery) -> Self {
        let timeout = page.timeout();
        Self {
            page,
            query,
            nth: None,
            strict: true,
            timeout,
        }
    }

    /// Selects the first matching element, disabling strict multi-match errors.
    #[must_use]
    pub fn first(&self) -> Self {
        let mut next = self.clone();
        next.nth = Some(Nth::First);
        next
    }

    /// Selects the last matching element, disabling strict multi-match errors.
    #[must_use]
    pub fn last(&self) -> Self {
        let mut next = self.clone();
        next.nth = Some(Nth::Last);
        next
    }

    /// Selects the zero-based `index`-th matching element.
    #[must_use]
    pub fn nth(&self, index: usize) -> Self {
        let mut next = self.clone();
        next.nth = Some(Nth::Index(index));
        next
    }

    /// Enables Playwright strict mode (enabled by default), failing when more than one element
    /// matches.
    #[must_use]
    pub fn strict(&self) -> Self {
        let mut next = self.clone();
        next.strict = true;
        next
    }

    /// Disables Playwright strict mode so the first matching element is acted on when multiple
    /// elements match.
    #[must_use]
    pub fn non_strict(&self) -> Self {
        let mut next = self.clone();
        next.strict = false;
        next
    }

    /// Overrides the auto-wait timeout for operations on this locator.
    #[must_use]
    pub fn with_timeout(&self, timeout: Duration) -> Self {
        let mut next = self.clone();
        next.timeout = timeout;
        next
    }

    /// Returns the number of elements currently matching this locator.
    ///
    /// Matches Playwright's `locator.count()`: does not wait and never raises a
    /// strict-mode error when multiple elements match.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if evaluating the query in the browser fails.
    pub async fn count(&self) -> Result<usize, SeleniumBaseError> {
        let expr = if let LocatorQuery::Selector(sel) = &self.query
            && is_plain_css(sel)
            && self.nth.is_none()
        {
            let encoded = encode_json(sel)?;
            format!("document.querySelectorAll({encoded}).length")
        } else {
            let spec = self.query.to_js_spec()?;
            let nth_js = self.nth.map_or_else(|| "null".to_owned(), Nth::to_js);
            format!(
                "(() => {{ {RESOLVE_HELPERS_JS} \
                 const ms = queryAll({spec}); \
                 const n = {nth_js}; \
                 if (n === null) return ms.length; \
                 if (n === 'first' || n === 'last') return ms.length > 0 ? 1 : 0; \
                 return n < ms.length ? 1 : 0; \
                 }})()"
            )
        };
        let value = self.page.evaluate(expr).await?;
        let raw = value.as_u64().ok_or_else(|| {
            SeleniumBaseError::playwright(format!(
                "locator.count() returned non-integer value: {value}"
            ))
        })?;
        usize::try_from(raw).map_err(|error| {
            SeleniumBaseError::new(
                ErrorKind::Playwright(format!("locator count overflowed usize: {raw}")),
                error,
            )
        })
    }

    /// Returns whether the located element is currently visible, without waiting.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Playwright`] on a strict-mode violation (when more
    /// than one element matches) or if evaluation fails.
    pub async fn is_visible(&self) -> Result<bool, SeleniumBaseError> {
        let value = self
            .eval_with_picker(
                "if (picked.status === 'missing') return { status: 'ok', value: false }; \
                 return { status: 'ok', value: isVisibleEl(picked.el) };",
            )
            .await?;
        self.unwrap_strict(&value)?;
        Ok(value["value"].as_bool().unwrap_or(false))
    }

    /// Waits for the element to be attached and returns its rendered `innerText`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Playwright`] on a strict-mode violation, or
    /// [`ErrorKind::WaitTimeout`] if the element never appears within the timeout.
    pub async fn inner_text(&self) -> Result<String, SeleniumBaseError> {
        if let LocatorQuery::Selector(sel) = &self.query
            && is_plain_css(sel)
            && self.nth.is_none()
        {
            let encoded = encode_json(sel)?;
            let strict_js = if self.strict { "true" } else { "false" };
            let expr = format!(
                "(() => {{ \
                 const ms = document.querySelectorAll({encoded}); \
                 if (ms.length === 0) return {{ status: 'missing' }}; \
                 if ({strict_js} && ms.length > 1) return {{ status: 'strict', count: ms.length }}; \
                 const el = ms[0]; \
                 return {{ status: 'ok', value: el.innerText != null ? el.innerText : (el.textContent || '') }}; \
                 }})()"
            );
            let value = self.poll_until_ok("inner_text", &expr).await?;
            return Ok(value["value"].as_str().unwrap_or_default().to_owned());
        }
        let expr = self.build_picker_expr(
            "if (picked.status !== 'found') return picked; \
             const el = picked.el; \
             return { status: 'ok', value: el.innerText != null ? el.innerText : (el.textContent || '') };",
        )?;
        let value = self.poll_until_ok("inner_text", &expr).await?;
        Ok(value["value"].as_str().unwrap_or_default().to_owned())
    }

    /// Waits for the element to be attached and returns its `textContent`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Playwright`] on a strict-mode violation, or
    /// [`ErrorKind::WaitTimeout`] if the element never appears within the timeout.
    pub async fn text_content(&self) -> Result<Option<String>, SeleniumBaseError> {
        let expr = self.build_picker_expr(
            "if (picked.status !== 'found') return picked; \
             return { status: 'ok', value: picked.el.textContent };",
        )?;
        let value = self.poll_until_ok("text_content", &expr).await?;
        Ok(value["value"].as_str().map(str::to_owned))
    }

    /// Waits for an `<input>`, `<textarea>`, or `<select>` to be attached and
    /// returns its current `.value`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Playwright`] on a strict-mode violation or if the
    /// element is not a form input, or [`ErrorKind::WaitTimeout`] on timeout.
    pub async fn input_value(&self) -> Result<String, SeleniumBaseError> {
        let expr = self.build_picker_expr(
            "if (picked.status !== 'found') return picked; \
             const el = picked.el; \
             if (el.tagName !== 'INPUT' && el.tagName !== 'TEXTAREA' && el.tagName !== 'SELECT') { \
               return { status: 'error', message: 'element is not an <input>, <textarea>, or <select>' }; \
             } \
             return { status: 'ok', value: String(el.value ?? '') };",
        )?;
        let value = self.poll_until_ok("input_value", &expr).await?;
        Ok(value["value"].as_str().unwrap_or_default().to_owned())
    }

    /// Waits for the element to be attached and returns the value of attribute `name`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Playwright`] on a strict-mode violation, or
    /// [`ErrorKind::WaitTimeout`] on timeout.
    pub async fn attribute(&self, name: &str) -> Result<Option<String>, SeleniumBaseError> {
        let encoded_name = encode_json(name)?;
        let expr = self.build_picker_expr(&format!(
            "if (picked.status !== 'found') return picked; \
             return {{ status: 'ok', value: picked.el.getAttribute({encoded_name}) }};"
        ))?;
        let value = self.poll_until_ok("attribute", &expr).await?;
        Ok(value["value"].as_str().map(str::to_owned))
    }

    /// Waits until the element is visible, enabled, and unobstructed, then
    /// dispatches a real CDP primary-button click at its center.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Playwright`] on a strict-mode violation,
    /// [`ErrorKind::WaitTimeout`] if actionability is not satisfied in time, or
    /// the underlying CDP error.
    pub async fn click(&self) -> Result<(), SeleniumBaseError> {
        let center = self.wait_actionable_center("click").await?;
        self.page.mouse().click(center).await
    }

    /// Waits until the element is actionable, then double-clicks its center.
    ///
    /// # Errors
    ///
    /// As [`click`](Self::click).
    pub async fn double_click(&self) -> Result<(), SeleniumBaseError> {
        let center = self.wait_actionable_center("double_click").await?;
        self.page.mouse().double_click(center).await
    }

    /// Waits until the element is actionable, then moves the pointer to its center.
    ///
    /// # Errors
    ///
    /// As [`click`](Self::click).
    pub async fn hover(&self) -> Result<(), SeleniumBaseError> {
        let center = self.wait_actionable_center("hover").await?;
        self.page.mouse().move_to(center).await
    }

    /// Waits until the element is visible, enabled, and editable, then sets its
    /// value to `value` and fires `input` and `change` events (Playwright `fill`).
    ///
    /// Uses native `HTMLInputElement`/`HTMLTextAreaElement` prototype setters so
    /// controlled React, Vue, and Angular inputs observe the update.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Playwright`] on a strict-mode violation or if the
    /// element is not editable, or [`ErrorKind::WaitTimeout`] on timeout.
    pub async fn fill(&self, value: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        let encoded_value = encode_json(value.as_ref())?;
        let expr = if let LocatorQuery::Selector(sel) = &self.query
            && is_plain_css(sel)
            && self.nth.is_none()
        {
            let encoded_sel = encode_json(sel)?;
            let strict_js = if self.strict { "true" } else { "false" };
            format!(
                "(() => {{ \
                 const ms = document.querySelectorAll({encoded_sel}); \
                 if (ms.length === 0) return {{ status: 'missing' }}; \
                 if ({strict_js} && ms.length > 1) return {{ status: 'strict', count: ms.length }}; \
                 const el = ms[0]; \
                 if (!el.isConnected) return {{ status: 'missing' }}; \
                 const st = window.getComputedStyle(el); \
                 if (!st || st.visibility === 'hidden' || st.visibility === 'collapse' || st.display === 'none') return {{ status: 'not_visible' }}; \
                 const r = el.getBoundingClientRect(); \
                 if (r.width <= 0 || r.height <= 0) return {{ status: 'not_visible' }}; \
                 if (el.disabled === true || el.getAttribute('aria-disabled') === 'true') return {{ status: 'disabled' }}; \
                 if (el.readOnly === true) return {{ status: 'readonly' }}; \
                 const tag = el.tagName; \
                 const val = {encoded_value}; \
                 if (tag === 'INPUT' || tag === 'TEXTAREA') {{ \
                   el.focus(); \
                   const proto = tag === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype; \
                   const desc = Object.getOwnPropertyDescriptor(proto, 'value'); \
                   if (desc && desc.set) desc.set.call(el, val); else el.value = val; \
                   el.dispatchEvent(new InputEvent('input', {{ bubbles: true, composed: true, inputType: 'insertText', data: val }})); \
                   el.dispatchEvent(new Event('change', {{ bubbles: true }})); \
                   return {{ status: 'ok' }}; \
                 }} \
                 if (el.isContentEditable) {{ \
                   el.focus(); \
                   el.textContent = val; \
                   el.dispatchEvent(new InputEvent('input', {{ bubbles: true, composed: true, inputType: 'insertText', data: val }})); \
                   el.dispatchEvent(new Event('change', {{ bubbles: true }})); \
                   return {{ status: 'ok' }}; \
                 }} \
                 return {{ status: 'error', message: 'element is not an <input>, <textarea>, or [contenteditable] element' }}; \
                 }})()"
            )
        } else {
            self.build_picker_expr(&format!(
                "if (picked.status !== 'found') return picked; \
                 const el = picked.el; \
                 if (!isVisibleEl(el)) return {{ status: 'not_visible' }}; \
                 if (isDisabledEl(el)) return {{ status: 'disabled' }}; \
                 if (el.readOnly === true) return {{ status: 'readonly' }}; \
                 const tag = el.tagName; \
                 const val = {encoded_value}; \
                 if (tag === 'INPUT' || tag === 'TEXTAREA') {{ \
                   el.focus(); \
                   const proto = tag === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype; \
                   const desc = Object.getOwnPropertyDescriptor(proto, 'value'); \
                   if (desc && desc.set) desc.set.call(el, val); else el.value = val; \
                   el.dispatchEvent(new InputEvent('input', {{ bubbles: true, composed: true, inputType: 'insertText', data: val }})); \
                   el.dispatchEvent(new Event('change', {{ bubbles: true }})); \
                   return {{ status: 'ok' }}; \
                 }} \
                 if (el.isContentEditable) {{ \
                   el.focus(); \
                   el.textContent = val; \
                   el.dispatchEvent(new InputEvent('input', {{ bubbles: true, composed: true, inputType: 'insertText', data: val }})); \
                   el.dispatchEvent(new Event('change', {{ bubbles: true }})); \
                   return {{ status: 'ok' }}; \
                 }} \
                 return {{ status: 'error', message: 'element is not an <input>, <textarea>, or [contenteditable] element' }};"
            ))?
        };
        drop(self.poll_until_ok("fill", &expr).await?);
        Ok(())
    }

    /// Clears an editable input or textarea (equivalent to `fill("")`).
    ///
    /// # Errors
    ///
    /// As [`fill`](Self::fill).
    pub async fn clear(&self) -> Result<(), SeleniumBaseError> {
        self.fill("").await
    }

    /// Waits for the located element to satisfy `state` (`Attached`, `Detached`,
    /// `Visible`, or `Hidden`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Playwright`] on a strict-mode violation, or
    /// [`ErrorKind::WaitTimeout`] if `state` is not reached before timeout.
    pub async fn wait_for(&self, state: impl Into<WaitForState>) -> Result<(), SeleniumBaseError> {
        let target = state.into().as_js();
        let expr = self.build_picker_expr(&format!(
            "const target = '{target}'; \
             if (picked.status === 'strict') return picked; \
             if (target === 'detached') return picked.status === 'missing' ? {{ status: 'ok' }} : {{ status: 'waiting' }}; \
             if (target === 'hidden') return (picked.status === 'missing' || !isVisibleEl(picked.el)) ? {{ status: 'ok' }} : {{ status: 'waiting' }}; \
             if (picked.status !== 'found') return picked; \
             if (target === 'attached') return {{ status: 'ok' }}; \
             return isVisibleEl(picked.el) ? {{ status: 'ok' }} : {{ status: 'not_visible' }};"
        ))?;
        drop(self.poll_until_ok("wait_for", &expr).await?);
        Ok(())
    }

    pub(crate) async fn wait_actionable_center(
        &self,
        action: &str,
    ) -> Result<Point, SeleniumBaseError> {
        let expr = if let LocatorQuery::Selector(sel) = &self.query
            && is_plain_css(sel)
            && self.nth.is_none()
        {
            let encoded_sel = encode_json(sel)?;
            let strict_js = if self.strict { "true" } else { "false" };
            format!(
                "(() => {{ \
                 const ms = document.querySelectorAll({encoded_sel}); \
                 if (ms.length === 0) return {{ status: 'missing' }}; \
                 if ({strict_js} && ms.length > 1) return {{ status: 'strict', count: ms.length }}; \
                 const el = ms[0]; \
                 if (!el.isConnected) return {{ status: 'missing' }}; \
                 const st = window.getComputedStyle(el); \
                 if (!st || st.visibility === 'hidden' || st.visibility === 'collapse' || st.display === 'none') return {{ status: 'not_visible' }}; \
                 if (el.disabled === true || el.getAttribute('aria-disabled') === 'true') return {{ status: 'disabled' }}; \
                 let r = el.getBoundingClientRect(); \
                 if (r.width <= 0 || r.height <= 0) return {{ status: 'not_visible' }}; \
                 if (r.bottom < 0 || r.top > window.innerHeight || r.right < 0 || r.left > window.innerWidth) {{ \
                   el.scrollIntoView({{ block: 'center', inline: 'center', behavior: 'instant' }}); \
                   r = el.getBoundingClientRect(); \
                 }} \
                 const cx = r.left + r.width / 2; \
                 const cy = r.top + r.height / 2; \
                 const root = el.getRootNode && el.getRootNode(); \
                 const hit = (root && root.elementFromPoint) ? root.elementFromPoint(cx, cy) : document.elementFromPoint(cx, cy); \
                 if (hit && hit !== el && !el.contains(hit) && !hit.contains(el)) return {{ status: 'obscured' }}; \
                 return {{ status: 'ok', x: cx, y: cy }}; \
                 }})()"
            )
        } else {
            self.build_picker_expr(
                "if (picked.status !== 'found') return picked; \
                 const el = picked.el; \
                 if (!isVisibleEl(el)) return { status: 'not_visible' }; \
                 if (isDisabledEl(el)) return { status: 'disabled' }; \
                 let r = el.getBoundingClientRect(); \
                 if (r.bottom < 0 || r.top > window.innerHeight || r.right < 0 || r.left > window.innerWidth) { \
                   el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }); \
                   r = el.getBoundingClientRect(); \
                 } \
                 const cx = r.left + r.width / 2; \
                 const cy = r.top + r.height / 2; \
                 const root = el.getRootNode && el.getRootNode(); \
                 const hit = (root && root.elementFromPoint) ? root.elementFromPoint(cx, cy) : document.elementFromPoint(cx, cy); \
                 if (hit && hit !== el && !el.contains(hit) && !hit.contains(el)) return { status: 'obscured' }; \
                 return { status: 'ok', x: cx, y: cy };",
            )?
        };
        let value = self.poll_until_ok(action, &expr).await?;
        let x = value["x"].as_f64().ok_or_else(|| {
            SeleniumBaseError::playwright(format!(
                "{action} returned invalid x coordinate: {value}"
            ))
        })?;
        let y = value["y"].as_f64().ok_or_else(|| {
            SeleniumBaseError::playwright(format!(
                "{action} returned invalid y coordinate: {value}"
            ))
        })?;
        Ok(Point { x, y })
    }

    pub(crate) fn page_handle(&self) -> &Page {
        &self.page
    }

    pub(crate) fn query_matches_expr(&self, map_fn: &str) -> Result<String, SeleniumBaseError> {
        let spec = self.query.to_js_spec()?;
        let nth_js = self.nth.map_or_else(|| "null".to_owned(), Nth::to_js);
        Ok(format!(
            "(() => {{ {RESOLVE_HELPERS_JS} \
             const ms = queryAll({spec}); \
             const n = {nth_js}; \
             const selected = n === null ? ms : (n === 'first' ? ms.slice(0, 1) : (n === 'last' ? (ms.length ? [ms[ms.length - 1]] : []) : (n < ms.length ? [ms[n]] : []))); \
             return selected.map({map_fn}); \
             }})()"
        ))
    }

    pub(crate) async fn eval_with_picker(&self, tail_js: &str) -> Result<Value, SeleniumBaseError> {
        let expr = self.build_picker_expr(tail_js)?;
        self.page.evaluate(expr).await
    }

    pub(crate) fn build_picker_expr(&self, tail_js: &str) -> Result<String, SeleniumBaseError> {
        let spec = self.query.to_js_spec()?;
        let nth_js = self.nth.map_or_else(|| "null".to_owned(), Nth::to_js);
        let strict_js = if self.strict { "true" } else { "false" };
        Ok(format!(
            "(() => {{ {RESOLVE_HELPERS_JS} \
             const picked = pickOne(queryAll({spec}), {nth_js}, {strict_js}); \
             {tail_js} \
             }})()"
        ))
    }

    pub(crate) fn unwrap_strict(&self, value: &Value) -> Result<(), SeleniumBaseError> {
        match value["status"].as_str() {
            Some("strict") => {
                let count = value["count"].as_u64().unwrap_or(2);
                Err(SeleniumBaseError::playwright(format!(
                    "strict mode violation: locator '{}' resolved to {count} elements; \
                     narrow it with .first(), .last(), or .nth(i)",
                    self.query.describe()
                )))
            }
            Some("error") => {
                let message = value["message"].as_str().unwrap_or("locator action failed");
                Err(SeleniumBaseError::playwright(format!(
                    "{}: {message}",
                    self.query.describe()
                )))
            }
            _ => Ok(()),
        }
    }

    pub(crate) async fn poll_until_ok(
        &self,
        action: &str,
        expression: &str,
    ) -> Result<Value, SeleniumBaseError> {
        let deadline = tokio::time::Instant::now() + self.timeout;
        let mut delay_ms = 5_u64;
        loop {
            let value = self.page.evaluate(expression).await?;
            self.unwrap_strict(&value)?;
            if value["status"].as_str() == Some("ok") {
                return Ok(value);
            }
            if tokio::time::Instant::now() >= deadline {
                let state = value["status"].as_str().unwrap_or("unavailable");
                return Err(SeleniumBaseError::wait_timeout(
                    format!(
                        "playwright {action} on '{}' timed out (last state: {state})",
                        self.query.describe()
                    ),
                    Some(self.timeout),
                ));
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            tokio::time::sleep(Duration::from_millis(delay_ms).min(remaining)).await;
            delay_ms = delay_ms.saturating_mul(2).min(50);
        }
    }
}

fn is_plain_css(selector: &str) -> bool {
    !selector.starts_with("css=")
        && !selector.starts_with("xpath=")
        && !selector.starts_with("text=")
        && !selector.starts_with("id=")
        && !selector.starts_with("data-testid=")
        && !selector.starts_with("//")
        && !selector.starts_with('(')
}

pub(crate) fn encode_json(value: &str) -> Result<String, SeleniumBaseError> {
    to_string(value).map_err(|error| {
        SeleniumBaseError::new(
            ErrorKind::Playwright("failed to encode string argument".to_owned()),
            error,
        )
    })
}
