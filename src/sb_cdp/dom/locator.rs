//! The [`Locator`]: a lazy, auto-waiting handle to elements on a page.

use std::time::Duration;

pub use super::handles::Locator;
use super::handles::{
    attr_selector, label_selector, role_selector, test_id_selector, text_selector,
};
use super::input::Key;
use super::types::{ElementInfo, OffsetFrom, Point, Rect, RoleOptions, SelectBy, State, TextMatch};
use crate::base::selectors::Selector;
use crate::error::SeleniumBaseError;

/// Target state for [`Locator::set_checked`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CheckState {
    /// Ensure the checkbox or radio input is checked.
    Checked,
    /// Ensure the checkbox or radio input is unchecked.
    Unchecked,
}

impl From<bool> for CheckState {
    fn from(checked: bool) -> Self {
        if checked {
            Self::Checked
        } else {
            Self::Unchecked
        }
    }
}

impl Locator {
    /// How long actions on this locator wait for an element to be ready.
    #[must_use]
    pub fn timeout(&self) -> Duration {
        self.core().timeout()
    }

    /// Returns a locator that waits `timeout` instead of the page default.
    #[must_use]
    pub fn with_timeout(&self, timeout: Duration) -> Self {
        self.wrap(self.core().with_timeout(timeout))
    }

    /// Returns a locator that fails when it matches more than one element.
    ///
    /// A plain locator acts on the first match, which is the wrong element when
    /// a selector turns out to be too loose. A strict one works like Playwright's
    /// strict mode: every action, every read of one element and every wait returns
    /// [`ErrorKind::StrictModeViolation`](crate::ErrorKind::StrictModeViolation), which says how many matched, as
    /// soon as it sees more than one, without waiting for the timeout. No match
    /// at all waits and fails as usual.
    ///
    /// [`count`](Self::count), [`infos`](Self::infos), [`all`](Self::all) and
    /// [`all_waiting`](Self::all_waiting) are about every match, and stay allowed.
    /// So does a match picked with [`first`](Self::first), [`last`](Self::last) or
    /// [`nth`](Self::nth). Narrowing further keeps the locator strict. The matches
    /// of every frame count, also in frames of another origin, where a plain
    /// locator stops at the first frame that holds a match.
    ///
    /// ```no_run
    /// # use seleniumbase_rs::sb_cdp::Page;
    /// # async fn demo(page: Page) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// // Fails if the page has a second "Save" button, rather than clicking one.
    /// page.locator("button.save").strict().click().await?;
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn strict(&self) -> Self {
        self.wrap(self.core().strict())
    }

    /// Searches *inside* the elements this locator matches.
    ///
    /// Where those elements are frames (`iframe`, `frame`), it searches the
    /// frame's own document, whatever its origin: a frame of the page's own
    /// origin is read by the page script, and a `data:` frame, a sandboxed one,
    /// a frame of another origin or of another site is entered through the
    /// protocol. This is Python's `nested_click(parent, selector)` and
    /// `get_nested_element`. When several frames the page script cannot read
    /// match the locator so far, the first that holds a match is used.
    ///
    /// ```no_run
    /// # use seleniumbase_rs::sb_cdp::Page;
    /// # async fn demo(page: Page) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// // Python: sb.cdp.nested_click("iframe#myFrame3", ".fBox")
    /// page.locator("iframe#myFrame3").locator(".fBox").click().await?;
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn locator(&self, selector: impl Into<Selector>) -> Self {
        self.wrap(self.core().locator(selector.into()))
    }

    /// Finds elements inside this locator matching the given ARIA `role` and [`RoleOptions`].
    #[must_use]
    pub fn by_role(&self, role: impl AsRef<str>, options: RoleOptions<'_>) -> Self {
        self.locator(role_selector(role.as_ref(), options))
    }

    /// Finds elements inside this locator whose visible text matches `text`.
    #[must_use]
    pub fn by_text(&self, text: impl AsRef<str>, match_mode: TextMatch) -> Self {
        self.locator(text_selector(text.as_ref(), match_mode))
    }

    /// Finds form controls inside this locator labelled by `text`.
    #[must_use]
    pub fn by_label(&self, text: impl AsRef<str>, match_mode: TextMatch) -> Self {
        self.locator(label_selector(text.as_ref(), match_mode))
    }

    /// Finds elements inside this locator whose `placeholder` attribute matches `text`.
    #[must_use]
    pub fn by_placeholder(&self, text: impl AsRef<str>, match_mode: TextMatch) -> Self {
        self.locator(attr_selector("placeholder", text.as_ref(), match_mode))
    }

    /// Finds elements inside this locator with `[data-testid="..."]`.
    #[must_use]
    pub fn by_test_id(&self, test_id: impl AsRef<str>) -> Self {
        self.locator(test_id_selector(test_id.as_ref()))
    }

    /// Finds elements inside this locator whose `alt` attribute matches `text`.
    #[must_use]
    pub fn by_alt_text(&self, text: impl AsRef<str>, match_mode: TextMatch) -> Self {
        self.locator(attr_selector("alt", text.as_ref(), match_mode))
    }

    /// Finds elements inside this locator whose `title` attribute matches `text`.
    #[must_use]
    pub fn by_title(&self, text: impl AsRef<str>, match_mode: TextMatch) -> Self {
        self.locator(attr_selector("title", text.as_ref(), match_mode))
    }

    /// Keeps only the match at `index` (zero-based).
    #[must_use]
    pub fn nth(&self, index: usize) -> Self {
        self.wrap(self.core().nth(index))
    }

    /// Keeps only the first match.
    #[must_use]
    pub fn first(&self) -> Self {
        self.wrap(self.core().first())
    }

    /// Keeps only the last match.
    #[must_use]
    pub fn last(&self) -> Self {
        self.wrap(self.core().last())
    }

    /// Keeps only matches that are currently visible.
    ///
    /// Applied before [`nth`](Self::nth), so `visible().nth(2)` is the third
    /// *visible* element.
    #[must_use]
    pub fn visible(&self) -> Self {
        self.wrap(self.core().visible())
    }

    /// Moves to the parent of each match.
    #[must_use]
    pub fn parent(&self) -> Self {
        self.wrap(self.core().parent())
    }

    /// Moves to the immediately following element sibling of each match.
    #[must_use]
    pub fn next_sibling(&self) -> Self {
        self.locator(crate::utils::selectors::Selector::xpath(
            "following-sibling::*[1]",
        ))
    }

    /// Moves to the immediately preceding element sibling of each match.
    #[must_use]
    pub fn previous_sibling(&self) -> Self {
        self.locator(crate::utils::selectors::Selector::xpath(
            "preceding-sibling::*[1]",
        ))
    }

    /// How many elements match right now. Does not wait.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector is invalid.
    pub async fn count(&self) -> Result<usize, SeleniumBaseError> {
        self.core().count().await
    }

    /// Waits until the locator reaches `state`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if it does not in time.
    pub async fn wait_for(&self, state: State) -> Result<(), SeleniumBaseError> {
        self.core().wait_for(state).await
    }

    /// One locator per current match, each pinned to its position.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector is invalid.
    pub async fn all(&self) -> Result<Vec<Self>, SeleniumBaseError> {
        Ok(self
            .core()
            .all()
            .await?
            .into_iter()
            .map(|core| self.wrap(core))
            .collect())
    }

    /// Waits up to the locator's timeout for a first match, then returns one
    /// locator per match, as [`all`](Self::all) does.
    ///
    /// This is what Python's `find_elements`, `find_all` and `select_all` do:
    /// they poll until something matches. Where they raise nothing and give an
    /// empty list when the time runs out, so does this. Use
    /// [`wait_for`](Self::wait_for) to get an error for that instead.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector is invalid.
    pub async fn all_waiting(&self) -> Result<Vec<Self>, SeleniumBaseError> {
        Ok(self
            .core()
            .all_waiting()
            .await?
            .into_iter()
            .map(|core| self.wrap(core))
            .collect())
    }

    /// Everything about the first match at this moment.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn info(&self) -> Result<ElementInfo, SeleniumBaseError> {
        self.core().info().await
    }

    /// Snapshots every current match. Does not wait; empty if nothing matches.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector is invalid.
    pub async fn infos(&self) -> Result<Vec<ElementInfo>, SeleniumBaseError> {
        self.core().infos().await
    }

    /// The rendered text of the first match, or the value of an `<input>` or
    /// `<textarea>`, which have no rendered text (Python's `get_text` and
    /// `text_all` read the value too).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn text(&self) -> Result<String, SeleniumBaseError> {
        self.core().text().await
    }

    /// Rendered `innerText` of every current match, in document order. Does not wait.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector is invalid.
    pub async fn all_texts(&self) -> Result<Vec<String>, SeleniumBaseError> {
        Ok(self
            .infos()
            .await?
            .into_iter()
            .map(|info| info.text)
            .collect())
    }

    /// Raw `textContent` of the first match, including hidden text and raw whitespace.
    ///
    /// Unlike [`text`](Self::text) (which reads rendered text / input values),
    /// `text_content` reads the element's DOM `textContent` property directly.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector is invalid,
    /// or [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn text_content(&self) -> Result<String, SeleniumBaseError> {
        self.core().text_content().await
    }

    /// Raw `textContent` of every current match, in document order. Does not wait.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector is invalid.
    pub async fn all_text_contents(&self) -> Result<Vec<String>, SeleniumBaseError> {
        self.core().all_text_contents().await
    }

    /// Waits for and returns the trimmed finite numeric text of the first match
    /// (Python's `get_numeric_text`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time,
    /// or [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the text is not a finite number
    /// before the locator's timeout expires.
    pub async fn numeric_text(&self) -> Result<String, SeleniumBaseError> {
        self.core().numeric_text().await
    }

    /// The outer HTML of the first match.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn html(&self) -> Result<String, SeleniumBaseError> {
        self.core().html().await
    }

    /// The value of attribute `name`, or `None` if the element lacks it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn attribute(
        &self,
        name: impl AsRef<str>,
    ) -> Result<Option<String>, SeleniumBaseError> {
        self.core().attribute(name.as_ref()).await
    }

    /// Position and size of the first match, relative to the document.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn bounding_box(&self) -> Result<Rect, SeleniumBaseError> {
        self.core().bounding_box().await
    }

    /// Position and size of the first match relative to the window's visible
    /// area, whatever the page is scrolled to.
    ///
    /// This is what Python's `get_element_rect` and `get_element_position`
    /// return. [`bounding_box`](Self::bounding_box) measures from the top of
    /// the document instead, so the two differ by how far the page is scrolled.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn viewport_rect(&self) -> Result<Rect, SeleniumBaseError> {
        self.core().viewport_rect().await
    }

    /// Center of the first match in viewport coordinates, computed from
    /// [`viewport_rect`](Self::viewport_rect).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn center(&self) -> Result<Point, SeleniumBaseError> {
        let rect = self.viewport_rect().await?;
        Ok(Point::new(
            rect.x + rect.width * 0.5,
            rect.y + rect.height * 0.5,
        ))
    }

    /// Whether any match is visible right now. Does not wait.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector is invalid.
    pub async fn is_visible(&self) -> Result<bool, SeleniumBaseError> {
        self.core().is_visible().await
    }

    /// Whether any element matches right now. Does not wait.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector is invalid.
    pub async fn exists(&self) -> Result<bool, SeleniumBaseError> {
        self.core().exists().await
    }

    /// Whether a checkbox or radio button is checked.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn is_checked(&self) -> Result<bool, SeleniumBaseError> {
        self.core().is_checked().await
    }

    /// Whether an `<option>`, checkbox or radio button is selected.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn is_selected(&self) -> Result<bool, SeleniumBaseError> {
        self.core().is_selected().await
    }

    /// Whether the control accepts input.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn is_enabled(&self) -> Result<bool, SeleniumBaseError> {
        self.core().is_enabled().await
    }

    /// Whether the first match is editable (`isContentEditable`, or an `<input>` / `<textarea>`
    /// that is neither `disabled` nor `readOnly`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn is_editable(&self) -> Result<bool, SeleniumBaseError> {
        const SCRIPT: &str = "if (el.isContentEditable) return true; \
            const tag = el.tagName; \
            if (tag === 'INPUT' || tag === 'TEXTAREA') return !el.disabled && !el.readOnly; \
            return false;";
        let found = std::sync::Mutex::new(None);
        let reached = self
            .core()
            .poll(self.timeout(), || {
                let found = &found;
                async move {
                    match self.core().with_element(SCRIPT).await {
                        Ok(value) => {
                            *super::sync::locked(found) =
                                Some(value == serde_json::Value::Bool(true));
                            Ok(true)
                        }
                        Err(error) if error.is_element_not_found() => Ok(false),
                        Err(error) => Err(error),
                    }
                }
            })
            .await?;
        if reached {
            Ok(crate::common::poison::into_inner(found).unwrap_or(false))
        } else {
            Err(SeleniumBaseError::element_not_found(self.to_string()))
        }
    }

    const STABLE_SCRIPT: &str = "if (!el.isConnected) return false; \
        const r1 = el.getBoundingClientRect(); \
        return new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => { \
          const r2 = el.getBoundingClientRect(); \
          resolve(el.isConnected && r1.x === r2.x && r1.y === r2.y && r1.width === r2.width && r1.height === r2.height); \
        })));";

    async fn is_stable_once(&self) -> Result<bool, SeleniumBaseError> {
        let value = self.core().with_element(Self::STABLE_SCRIPT).await?;
        Ok(value == serde_json::Value::Bool(true))
    }

    /// Returns whether the first match stayed at the same bounding box across
    /// two animation frames.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn is_stable(&self) -> Result<bool, SeleniumBaseError> {
        let value = self
            .core()
            .with_element_waiting(Self::STABLE_SCRIPT)
            .await?;
        Ok(value == serde_json::Value::Bool(true))
    }

    /// Waits until the first match keeps the same bounding box across two animation frames.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if it does not stabilize in time.
    pub async fn wait_for_stable(&self) -> Result<(), SeleniumBaseError> {
        let reached = self
            .core()
            .poll(self.timeout(), || async {
                match self.is_stable_once().await {
                    Ok(stable) => Ok(stable),
                    Err(error) if error.is_element_not_found() => Ok(false),
                    Err(error) => Err(error),
                }
            })
            .await?;
        if reached {
            Ok(())
        } else {
            Err(SeleniumBaseError::wait_timeout(
                format!("{self} to stabilize"),
                Some(self.timeout()),
            ))
        }
    }

    /// Returns the element's explicit `role` attribute or implicit ARIA role.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn computed_role(&self) -> Result<String, SeleniumBaseError> {
        const SCRIPT: &str = "const explicit = (el.getAttribute('role') || '').trim().split(/\\s+/)[0]; \
            if (explicit) return explicit; \
            const tag = el.tagName.toLowerCase(); \
            const map = { a: el.hasAttribute('href') ? 'link' : 'generic', button: 'button', \
              select: 'combobox', textarea: 'textbox', img: 'img', nav: 'navigation', \
              main: 'main', header: 'banner', footer: 'contentinfo', aside: 'complementary', \
              form: 'form', table: 'table', tr: 'row', th: 'columnheader', td: 'cell', \
              ul: 'list', ol: 'list', li: 'listitem', dialog: 'dialog', article: 'article', \
              section: 'region', h1: 'heading', h2: 'heading', h3: 'heading', \
              h4: 'heading', h5: 'heading', h6: 'heading' }; \
            if (tag === 'input') { \
              const t = (el.getAttribute('type') || 'text').toLowerCase(); \
              if (t === 'checkbox') return 'checkbox'; \
              if (t === 'radio') return 'radio'; \
              if (t === 'button' || t === 'submit' || t === 'reset') return 'button'; \
              if (t === 'search') return 'searchbox'; \
              if (t === 'range') return 'slider'; \
              if (t === 'number') return 'spinbutton'; \
              return 'textbox'; \
            } \
            return map[tag] || 'generic';";
        let value = self.core().with_element_waiting(SCRIPT).await?;
        Ok(value.as_str().unwrap_or("generic").to_owned())
    }

    /// Returns the element's accessible label (from `aria-labelledby`, `aria-label`,
    /// associated `<label>`, `alt`, `title`, `placeholder`, button `value`, or visible text).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn computed_label(&self) -> Result<String, SeleniumBaseError> {
        const SCRIPT: &str = "const norm = (s) => (s || '').replace(/\\s+/g, ' ').trim(); \
            const ids = el.getAttribute('aria-labelledby'); \
            if (ids) { \
              const parts = ids.split(/\\s+/).map((id) => { \
                const ref = document.getElementById(id); \
                return ref ? norm(ref.textContent) : ''; \
              }).filter(Boolean); \
              if (parts.length) return parts.join(' '); \
            } \
            const aria = norm(el.getAttribute('aria-label')); \
            if (aria) return aria; \
            if (el.labels && el.labels.length) { \
              const text = norm(Array.from(el.labels).map((l) => l.textContent).join(' ')); \
              if (text) return text; \
            } \
            for (const attr of ['alt', 'title', 'placeholder']) { \
              const v = norm(el.getAttribute(attr)); \
              if (v) return v; \
            } \
            const tag = el.tagName.toLowerCase(); \
            if (tag === 'input' && ['button', 'submit', 'reset'].includes((el.getAttribute('type') || '').toLowerCase())) { \
              return norm(el.value); \
            } \
            return norm(el.innerText || el.textContent);";
        let value = self.core().with_element_waiting(SCRIPT).await?;
        Ok(value.as_str().unwrap_or_default().to_owned())
    }

    /// Clicks the centre of the first match.
    ///
    /// Waits for the element to be visible, scrolls it into view, and clicks
    /// with real mouse events.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) or
    /// [`ErrorKind::ElementNotInteractable`](crate::ErrorKind::ElementNotInteractable) if the element does not
    /// become ready in time.
    pub async fn click(&self) -> Result<(), SeleniumBaseError> {
        self.core().click().await
    }

    /// Double-clicks the first match.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn double_click(&self) -> Result<(), SeleniumBaseError> {
        self.core().double_click().await
    }

    /// Right-clicks the first match.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn right_click(&self) -> Result<(), SeleniumBaseError> {
        self.core().right_click().await
    }

    /// Moves the pointer over the first match.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn hover(&self) -> Result<(), SeleniumBaseError> {
        self.core().hover().await
    }

    /// Presses the primary button on the first match, holds it for `hold`, and
    /// releases it there.
    ///
    /// Corresponds to Python's `click_and_hold(selector, timeframe=2)`.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn click_and_hold(&self, hold: Duration) -> Result<(), SeleniumBaseError> {
        self.core().click_and_hold(hold).await
    }

    /// Drags the first match onto the first match of `target`.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click); applies to both locators.
    pub async fn drag_to(&self, target: &Locator) -> Result<(), SeleniumBaseError> {
        self.core().drag_to(target.core()).await
    }

    /// Gives the first match keyboard focus.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn focus(&self) -> Result<(), SeleniumBaseError> {
        self.core().focus().await
    }

    /// Empties the field.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn clear(&self) -> Result<(), SeleniumBaseError> {
        self.core().clear().await
    }

    /// Replaces the field's content with `text`, inserted in one step.
    ///
    /// Fast, and the page still receives genuine `input` events. It sends no
    /// per-key events; use [`type_text`](Self::type_text) where those matter.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn fill(&self, text: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        self.core().fill(text.as_ref()).await
    }

    /// Types `text` into the field one key at a time, after what is there.
    ///
    /// Python's `send_keys`. Use [`type_text`](Self::type_text) to replace
    /// what the field holds instead.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn send_keys(&self, text: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        self.core().send_keys(text.as_ref()).await
    }

    /// Empties the field, then types `text` into it one key at a time.
    ///
    /// Python's `type`, which "clears the text field first". Each character is
    /// a key event the page can see, unlike [`fill`](Self::fill), which inserts
    /// the text in one step. Use [`send_keys`](Self::send_keys) to type after
    /// what the field holds instead.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn type_text(&self, text: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        self.core().type_text(text.as_ref()).await
    }

    /// Sets the control's value directly and fires `input` and `change`.
    ///
    /// For controls that ignore key events, such as range sliders.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn set_value(&self, value: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        self.core().set_value(value.as_ref()).await
    }

    /// Focuses the first match and presses `key`.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn press(&self, key: Key) -> Result<(), SeleniumBaseError> {
        self.core().press(key).await
    }

    /// Chooses an option in a `<select>` dropdown.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if there is no such
    /// option.
    pub async fn select_option(&self, by: SelectBy<'_>) -> Result<(), SeleniumBaseError> {
        self.core().select_option(by).await
    }

    /// Makes a checkbox or radio button checked, clicking only if needed.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn check(&self) -> Result<(), SeleniumBaseError> {
        self.core().check().await
    }

    /// Makes a checkbox unchecked, clicking only if needed.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn uncheck(&self) -> Result<(), SeleniumBaseError> {
        self.core().uncheck().await
    }

    /// Sets a checkbox to `state` ([`CheckState::Checked`] or [`CheckState::Unchecked`]),
    /// clicking only if its current state differs.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn set_checked(&self, state: impl Into<CheckState>) -> Result<(), SeleniumBaseError> {
        let checked = matches!(state.into(), CheckState::Checked);
        self.core().set_checked(checked).await
    }

    /// Submits the form that contains the first match.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotInteractable`](crate::ErrorKind::ElementNotInteractable) if the element is
    /// not inside a form.
    pub async fn submit(&self) -> Result<(), SeleniumBaseError> {
        self.core().submit().await
    }

    /// Scrolls the first match to the middle of the viewport.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn scroll_into_view(&self) -> Result<(), SeleniumBaseError> {
        self.core().scroll_into_view().await
    }

    /// Sets an attribute on every current match.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector is invalid.
    pub async fn set_attribute(
        &self,
        name: impl AsRef<str>,
        value: impl AsRef<str>,
    ) -> Result<(), SeleniumBaseError> {
        self.core()
            .set_attribute(name.as_ref(), value.as_ref())
            .await
    }

    /// Removes every current match from the page.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector is invalid.
    pub async fn remove(&self) -> Result<(), SeleniumBaseError> {
        self.core().remove().await
    }

    /// Briefly outlines the first match, to show where a script is acting.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn flash(&self) -> Result<(), SeleniumBaseError> {
        self.core().flash().await
    }

    /// Outlines the first match in `color` (any CSS colour, such as `#44CC88`)
    /// for `duration`, then restores its style.
    ///
    /// The outline is removed in the page; this returns at once. Python's
    /// `flash(duration, color, pause)` waits `pause` seconds afterwards, which
    /// here is a `tokio::time::sleep`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in time.
    pub async fn flash_with(
        &self,
        color: &str,
        duration: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.core().flash_with(color, duration).await
    }

    /// Outlines the first match briefly if it is currently visible, returning
    /// whether it was highlighted (Python's `highlight_if_visible`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector is invalid.
    pub async fn highlight_if_visible(&self) -> Result<bool, SeleniumBaseError> {
        self.core().highlight_if_visible().await
    }

    /// Captures the first match as PNG bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches in
    /// time, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser cannot capture.
    pub async fn screenshot(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.core().screenshot().await
    }

    /// Clicks `x` pixels right of and `y` pixels below a corner of the first
    /// match, or of its centre, scrolling it into view first.
    ///
    /// Python's `click_with_offset(selector, x, y, center=False)`, with
    /// [`OffsetFrom`] for `center`: the offset
    /// is measured from the element's top-left corner, or, with
    /// [`OffsetFrom::Center`], from its centre. A negative offset goes left or up.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn click_with_offset(
        &self,
        x: f64,
        y: f64,
        from: OffsetFrom,
    ) -> Result<(), SeleniumBaseError> {
        self.core().click_with_offset(x, y, from).await
    }

    /// Clicks the first match if it is visible now, and says whether it
    /// clicked. It looks once and does not wait.
    ///
    /// Python's `click_if_visible(selector)` with its default `timeout=0`; use
    /// [`click_if_visible_with_timeout`](Self::click_if_visible_with_timeout)
    /// to wait for the element. It gives `false`, not an error, when the
    /// element is not visible or disappears before the click. Unlike Python,
    /// which suppresses every error, an invalid selector or a lost connection
    /// is still an error.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) if the selector is
    /// invalid, or the browser's error if it fails.
    pub async fn click_if_visible(&self) -> Result<bool, SeleniumBaseError> {
        self.core().click_if_visible().await
    }

    /// [`click_if_visible`](Self::click_if_visible), waiting up to `timeout`
    /// for the element to become visible.
    ///
    /// # Errors
    ///
    /// As [`click_if_visible`](Self::click_if_visible).
    pub async fn click_if_visible_with_timeout(
        &self,
        timeout: Duration,
    ) -> Result<bool, SeleniumBaseError> {
        self.core().click_if_visible_with_timeout(timeout).await
    }

    /// The first match's rectangle in screen coordinates, as a desktop
    /// automation tool needs it. Corresponds to Python's
    /// `get_gui_element_rect`.
    ///
    /// The browser's toolbar height is estimated from the window's outer and
    /// inner sizes, so the result is exact for a normal window and approximate
    /// when the toolbar and a docked panel are both open.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches, or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the page cannot be measured.
    pub async fn screen_rect(&self) -> Result<Rect, SeleniumBaseError> {
        self.core().screen_rect().await
    }

    /// Runs `body` with the matched DOM element bound as `el` in page JavaScript.
    #[cfg(feature = "webdriver")]
    pub(crate) async fn with_element(
        &self,
        body: &str,
    ) -> Result<serde_json::Value, SeleniumBaseError> {
        self.core().with_element(body).await
    }

    /// The absolute `http(s)`, `ftp` and `file` URLs in the `href` and `src`
    /// attributes of the first match and everything inside it, in page order
    /// and without repeats. Relative links are resolved against the page URL.
    /// Corresponds to Python's `get_all_urls`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if nothing matches.
    pub async fn urls(&self) -> Result<Vec<String>, SeleniumBaseError> {
        self.core().urls().await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::Browser;
    use super::super::types::{RoleOptions, TextMatch};

    #[tokio::test]
    async fn locator_semantic_chaining_and_bulk_reads_work() {
        let (browser, mock) = Browser::new_mocked();
        let page = browser.default_page().await.expect("page");

        let chained = page
            .locator("form#login")
            .by_test_id("submit")
            .by_title("Save", TextMatch::Exact);
        assert_eq!(
            chained.to_string(),
            "form#login >> [data-testid=\"submit\"] >> [title=\"Save\"]"
        );
        let role_chain = page
            .locator("nav")
            .by_role("link", RoleOptions::new().name("Home"));
        assert!(role_chain.to_string().starts_with("nav >> "));

        let mock_eval = mock.clone();
        mock_eval.on("Runtime.evaluate", move |params| {
            let expr = params["expression"].as_str().unwrap_or_default();
            if expr.contains(".map(__sbcdp.info)") {
                Ok(json!({
                    "result": {
                        "value": [
                            { "tag": "li", "text": "Alpha", "html": "<li>Alpha</li>", "attributes": {}, "rect": { "x": 0.0, "y": 0.0, "width": 10.0, "height": 10.0 }, "visible": true },
                            { "tag": "li", "text": "Beta", "html": "<li>Beta</li>", "attributes": {}, "rect": { "x": 0.0, "y": 10.0, "width": 10.0, "height": 10.0 }, "visible": true }
                        ]
                    }
                }))
            } else if expr.contains("resolve(") && expr.contains(".length") {
                Ok(json!({ "result": { "value": 2 } }))
            } else if expr.contains("textContent") && expr.contains(".map(") {
                Ok(json!({ "result": { "value": ["raw", "raw"] } }))
            } else if expr.contains("textContent") {
                Ok(json!({ "result": { "value": "raw" } }))
            } else if expr.contains("isContentEditable") {
                Ok(json!({ "result": { "value": true } }))
            } else {
                Ok(json!({ "result": { "value": null } }))
            }
        });

        let texts = page.locator("li").all_texts().await.expect("all_texts");
        assert_eq!(texts, vec!["Alpha", "Beta"]);

        let contents = page
            .locator("li")
            .all_text_contents()
            .await
            .expect("all_text_contents");
        assert_eq!(contents, vec!["raw", "raw"]);

        assert!(
            page.locator("#editor")
                .is_editable()
                .await
                .expect("is_editable")
        );
    }
}
