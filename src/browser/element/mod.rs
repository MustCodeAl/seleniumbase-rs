//! [`Element`]: one element of the page that the WebDriver engine found.
//!
//! [`BaseCase::find_element`](crate::BaseCase::find_element) and the other
//! methods that hand back an element return this type, and an element has the
//! methods of the pure CDP engine's [`Locator`] for
//! the same ideas (`text`, `html`, `click`, `type_text`, ...), under the same
//! names.
//!
//! The two are different things. A `Locator` remembers how to find an element
//! and finds it again on every use. An `Element` is the node the browser found
//! at one moment, as Python's `WebElement` is: it does not look again and it
//! does not wait, so it goes stale when the page replaces the node.

mod cdp;

#[cfg(test)]
mod tests;
use std::fmt;

use serde_json::{Value, json};
use thirtyfour::common::keys::Key as WireKey;
use thirtyfour::components::SelectElement;
use thirtyfour::prelude::{By, WebDriver, WebElement};

use crate::base::selectors::{CHAIN_SEPARATOR, Selector, xpath_root_branch};
use crate::browser::shadow_find;
#[cfg(doc)]
use crate::error::ErrorKind;
use crate::error::SeleniumBaseError;
use crate::sb_cdp::{Key, Locator, Rect, SelectBy};

use self::cdp::CdpMeta;

/// The text Python's text checks compare for `element`: the value of an
/// `<input>` or a `<textarea>`, whose rendered text is empty or holds only its
/// initial markup text, and the rendered text of any other element.
///
/// Queries `tag_name` and `text` concurrently so ordinary elements (`<p>`,
/// `<h1>`, `<button>`, etc.) pay one pipelined wait instead of two sequential
/// WebDriver round trips, while `<input>` and `<textarea>` still return their
/// live `value` property.
pub(crate) async fn shown_text(element: &WebElement) -> Result<String, SeleniumBaseError> {
    let (tag_res, text_res) = tokio::join!(element.tag_name(), element.text());
    let tag = tag_res.unwrap_or_default();
    if tag.eq_ignore_ascii_case("input") || tag.eq_ignore_ascii_case("textarea") {
        return Ok(element.prop("value").await?.unwrap_or_default());
    }
    Ok(text_res?)
}

/// The page script of [`Element::attribute`]: the attribute `arguments[1]` of
/// the element `arguments[0]`, as the markup has it, or `null`.
const ATTRIBUTE: &str = "return arguments[0].getAttribute(arguments[1]);";

/// One element of the page, found by the WebDriver engine.
///
/// It is the node the browser had when it was found, not a way to find it
/// again: it does not wait and it does not look a second time. When the page
/// replaces the node, the element is stale and its methods fail with
/// [`ErrorKind::StaleElement`], which names the selector the element
/// was found by. To work on whatever the selector matches now, use the
/// selector (`BaseCase::click("#go")`) or the pure CDP engine's
/// [`Locator`](crate::sb_cdp::Locator), which finds again on every use.
///
/// An element is cheap to clone, and the clone is the same node, not a new
/// lookup.
///
/// For a `thirtyfour` call this type has no method for, the raw element is
/// reachable with [`as_webdriver_element`](Self::as_webdriver_element) and
/// [`into_webdriver_element`](Self::into_webdriver_element).
///
/// # Examples
///
/// ```no_run
/// use seleniumbase_rs::{BaseCase, BrowserConfig};
///
/// # async fn demo() -> seleniumbase_rs::Result<()> {
/// let mut sb = BaseCase::new(BrowserConfig::default()).await?;
/// sb.open("https://example.com/cart").await?;
/// let row = sb.find_element("#cart .row").await?;
/// println!("{}", row.text().await?);
///
/// // The raw `thirtyfour` element, for a call this crate has no method for.
/// let raw: &seleniumbase_rs::drivers::WebElement = row.as_webdriver_element().expect("a WebDriver session");
/// # let _ = raw;
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
struct DriverMeta {
    /// The session's driver, for the scripts and the action chains.
    driver: WebDriver,
    /// How the element was found: the selector, or for an element found from
    /// another one the chain (`#cart >> .row`), as a `Locator` writes it. It
    /// names the element in errors, `Debug` and `Display`.
    selector: Selector,
}

impl DriverMeta {
    fn new(driver: WebDriver, selector: Selector) -> Self {
        Self { driver, selector }
    }

    fn named(self, name: String) -> Self {
        Self {
            selector: Selector::css(name),
            ..self
        }
    }

    fn bind<'a>(&'a self, inner: &'a WebElement) -> DriverElement<'a> {
        DriverElement {
            inner,
            driver: &self.driver,
            selector: &self.selector,
        }
    }
}

#[derive(Clone, Copy)]
struct DriverElement<'a> {
    inner: &'a WebElement,
    driver: &'a WebDriver,
    selector: &'a Selector,
}

impl fmt::Debug for DriverElement<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Element")
            .field("selector", &self.selector.to_string())
            .field("id", &self.inner.element_id().to_string())
            .finish_non_exhaustive()
    }
}

impl fmt::Display for DriverElement<'_> {
    /// The selector the element was found by.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.selector.fmt(f)
    }
}

impl DriverElement<'_> {
    /// The error for a failed command on this element: the driver's
    /// stale-reference answer becomes [`ErrorKind::StaleElement`] and its
    /// not-interactable answers become [`ErrorKind::ElementNotInteractable`],
    /// both naming the selector, which the raw error cannot name, and any other
    /// error is passed on.
    fn failed(self, error: impl Into<SeleniumBaseError>) -> SeleniumBaseError {
        error
            .into()
            .with_element_selector(&self.selector.to_string())
    }

    /// The element as the page scripts take it in their arguments.
    pub(crate) fn reference(self) -> Result<Value, SeleniumBaseError> {
        self.inner.to_json().map_err(|error| self.failed(error))
    }

    /// A PNG of the element.
    pub(crate) async fn screenshot_png(self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.inner
            .screenshot_as_png()
            .await
            .map_err(|error| self.failed(error))
    }

    /// The text the checks of Python SeleniumBase compare: the value of an
    /// `<input>` or a `<textarea>`, whose rendered text is empty, and the
    /// rendered text of any other element.
    ///
    /// Like [`Locator::text`](crate::sb_cdp::Locator::text).
    ///
    /// # Errors
    ///
    /// [`ErrorKind::StaleElement`] if the page replaced the element,
    /// or the driver's error.
    pub(crate) async fn text(self) -> Result<String, SeleniumBaseError> {
        shown_text(self.inner)
            .await
            .map_err(|error| self.failed(error))
    }

    /// The text the driver renders for the element, which is what
    /// `BaseCase::text_content` returns. It is empty for an element that is
    /// not displayed, where Python's `get_text_content` reads the `textContent`
    /// property (the markup's text, shown or not), and for an `<input>`, whose
    /// value [`text`](Self::text) reads.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::StaleElement`] if the page replaced the element,
    /// or the driver's error.
    pub(crate) async fn rendered_text(self) -> Result<String, SeleniumBaseError> {
        self.inner.text().await.map_err(|error| self.failed(error))
    }

    /// The element's outer HTML.
    ///
    /// Like [`Locator::html`](crate::sb_cdp::Locator::html).
    ///
    /// # Errors
    ///
    /// [`ErrorKind::StaleElement`] if the page replaced the element,
    /// or the driver's error.
    pub(crate) async fn html(self) -> Result<String, SeleniumBaseError> {
        self.inner
            .outer_html()
            .await
            .map_err(|error| self.failed(error))
    }

    /// The tag name, in lower case (`div`, `input`).
    ///
    /// # Errors
    ///
    /// [`ErrorKind::StaleElement`] if the page replaced the element,
    /// or the driver's error.
    pub(crate) async fn tag(self) -> Result<String, SeleniumBaseError> {
        self.inner
            .tag_name()
            .await
            .map(|tag| tag.to_ascii_lowercase())
            .map_err(|error| self.failed(error))
    }

    /// The attribute `name` as the markup has it, or `None` if the element
    /// lacks it.
    ///
    /// Like [`Locator::attribute`](crate::sb_cdp::Locator::attribute). It is
    /// not what [`BaseCase::attribute`](crate::BaseCase::attribute)
    /// answers, which follows Selenium and prefers the DOM property: use
    /// [`property`](Self::property) for what a field holds now.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::StaleElement`] if the page replaced the element,
    /// or the driver's error.
    pub(crate) async fn attribute(
        self,
        name: impl AsRef<str>,
    ) -> Result<Option<String>, SeleniumBaseError> {
        let arguments = vec![self.reference()?, json!(name.as_ref())];
        let value = self
            .driver
            .execute(ATTRIBUTE, arguments)
            .await
            .map_err(|error| self.failed(error))?;
        Ok(value.json().as_str().map(str::to_owned))
    }

    /// The DOM property `name`, as a string, or `None` if the element has no
    /// such property. A field's `value` is what it holds now, not the
    /// `value=""` of its markup.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::StaleElement`] if the page replaced the element,
    /// or the driver's error.
    pub(crate) async fn property(
        self,
        name: impl AsRef<str>,
    ) -> Result<Option<String>, SeleniumBaseError> {
        self.inner
            .prop(name.as_ref())
            .await
            .map_err(|error| self.failed(error))
    }

    /// Position and size, relative to the document.
    ///
    /// Like [`Locator::bounding_box`](crate::sb_cdp::Locator::bounding_box).
    ///
    /// # Errors
    ///
    /// [`ErrorKind::StaleElement`] if the page replaced the element,
    /// or the driver's error.
    pub(crate) async fn bounding_box(self) -> Result<Rect, SeleniumBaseError> {
        let rect = self
            .inner
            .rect()
            .await
            .map_err(|error| self.failed(error))?;
        Ok(Rect {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        })
    }

    /// Whether the element is displayed.
    ///
    /// Like [`Locator::is_visible`](crate::sb_cdp::Locator::is_visible).
    ///
    /// # Errors
    ///
    /// [`ErrorKind::StaleElement`] if the page replaced the element,
    /// or the driver's error.
    pub(crate) async fn is_visible(self) -> Result<bool, SeleniumBaseError> {
        self.inner
            .is_displayed()
            .await
            .map_err(|error| self.failed(error))
    }

    /// Whether the element is enabled.
    ///
    /// Like [`Locator::is_enabled`](crate::sb_cdp::Locator::is_enabled).
    ///
    /// # Errors
    ///
    /// [`ErrorKind::StaleElement`] if the page replaced the element,
    /// or the driver's error.
    pub(crate) async fn is_enabled(self) -> Result<bool, SeleniumBaseError> {
        self.inner
            .is_enabled()
            .await
            .map_err(|error| self.failed(error))
    }

    /// Whether an `<option>`, a checkbox or a radio button is selected.
    ///
    /// Like [`Locator::is_selected`](crate::sb_cdp::Locator::is_selected).
    ///
    /// # Errors
    ///
    /// [`ErrorKind::StaleElement`] if the page replaced the element,
    /// or the driver's error.
    pub(crate) async fn is_selected(self) -> Result<bool, SeleniumBaseError> {
        self.inner
            .is_selected()
            .await
            .map_err(|error| self.failed(error))
    }
}

/// The key a WebDriver session types for `key`.
fn wire_key(key: Key) -> WireKey {
    match key {
        Key::Enter => WireKey::Enter,
        Key::Tab => WireKey::Tab,
        Key::Escape => WireKey::Escape,
        Key::Backspace => WireKey::Backspace,
        Key::Delete => WireKey::Delete,
        Key::ArrowUp => WireKey::Up,
        Key::ArrowDown => WireKey::Down,
        Key::ArrowLeft => WireKey::Left,
        Key::ArrowRight => WireKey::Right,
        Key::Home => WireKey::Home,
        Key::End => WireKey::End,
        Key::PageUp => WireKey::PageUp,
        Key::PageDown => WireKey::PageDown,
        Key::Insert => WireKey::Insert,
        Key::Space => WireKey::Space,
        Key::Pause => WireKey::Pause,
        Key::Shift => WireKey::Shift,
        Key::Control => WireKey::Control,
        Key::Alt => WireKey::Alt,
        Key::Meta => WireKey::Meta,
        Key::F1 => WireKey::F1,
        Key::F2 => WireKey::F2,
        Key::F3 => WireKey::F3,
        Key::F4 => WireKey::F4,
        Key::F5 => WireKey::F5,
        Key::F6 => WireKey::F6,
        Key::F7 => WireKey::F7,
        Key::F8 => WireKey::F8,
        Key::F9 => WireKey::F9,
        Key::F10 => WireKey::F10,
        Key::F11 => WireKey::F11,
        Key::F12 => WireKey::F12,
        Key::NumPad0 => WireKey::NumPad0,
        Key::NumPad1 => WireKey::NumPad1,
        Key::NumPad2 => WireKey::NumPad2,
        Key::NumPad3 => WireKey::NumPad3,
        Key::NumPad4 => WireKey::NumPad4,
        Key::NumPad5 => WireKey::NumPad5,
        Key::NumPad6 => WireKey::NumPad6,
        Key::NumPad7 => WireKey::NumPad7,
        Key::NumPad8 => WireKey::NumPad8,
        Key::NumPad9 => WireKey::NumPad9,
        Key::Multiply => WireKey::Multiply,
        Key::Add => WireKey::Add,
        Key::Subtract => WireKey::Subtract,
        Key::Decimal => WireKey::Decimal,
        Key::Divide => WireKey::Divide,
    }
}

/// The actions: what a test does with the element.
///
/// None of them waits for the element to be ready, since an `Element` is
/// already found: an element that is covered, hidden or disabled fails with
/// [`ErrorKind::ElementNotInteractable`]. [`BaseCase`](crate::BaseCase) methods by
/// selector wait first.
impl DriverElement<'_> {
    /// Clicks the element.
    ///
    /// Like [`Locator::click`](crate::sb_cdp::Locator::click), without the
    /// wait.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::StaleElement`] if the page replaced the element,
    /// [`ErrorKind::ElementNotInteractable`] if the driver refuses the click, as when
    /// another element intercepts it, or the driver's error.
    pub(crate) async fn click(self) -> Result<(), SeleniumBaseError> {
        self.inner.click().await.map_err(|error| self.failed(error))
    }

    /// Double-clicks the element.
    ///
    /// Like [`Locator::double_click`](crate::sb_cdp::Locator::double_click).
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub(crate) async fn double_click(self) -> Result<(), SeleniumBaseError> {
        self.driver
            .action_chain()
            .double_click_element(self.inner)
            .perform()
            .await
            .map_err(|error| self.failed(error))
    }

    /// Right-clicks the element (opens its context menu).
    ///
    /// Like [`Locator::right_click`](crate::sb_cdp::Locator::right_click).
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub(crate) async fn right_click(self) -> Result<(), SeleniumBaseError> {
        self.driver
            .action_chain()
            .context_click_element(self.inner)
            .perform()
            .await
            .map_err(|error| self.failed(error))
    }

    /// Moves the pointer over the centre of the element.
    ///
    /// Like [`Locator::hover`](crate::sb_cdp::Locator::hover).
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub(crate) async fn hover(self) -> Result<(), SeleniumBaseError> {
        self.driver
            .action_chain()
            .move_to_element_center(self.inner)
            .perform()
            .await
            .map_err(|error| self.failed(error))
    }

    /// Empties the field.
    ///
    /// Like [`Locator::clear`](crate::sb_cdp::Locator::clear).
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub(crate) async fn clear(self) -> Result<(), SeleniumBaseError> {
        self.inner.clear().await.map_err(|error| self.failed(error))
    }

    /// Types `text` into the element, after what is there.
    ///
    /// Python's `send_keys`. Like
    /// [`Locator::send_keys`](crate::sb_cdp::Locator::send_keys). Use
    /// [`type_text`](Self::type_text) to replace what the field holds instead.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub(crate) async fn send_keys(self, text: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        self.inner
            .send_keys(text.as_ref())
            .await
            .map_err(|error| self.failed(error))
    }

    /// Empties the field, then types `text` into it.
    ///
    /// Python's `type`. Like
    /// [`Locator::type_text`](crate::sb_cdp::Locator::type_text).
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub(crate) async fn type_text(self, text: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        self.clear().await?;
        self.send_keys(text).await
    }

    /// Presses `key` with the element focused.
    ///
    /// Like [`Locator::press`](crate::sb_cdp::Locator::press), and it takes
    /// the same [`Key`].
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub(crate) async fn press(self, key: Key) -> Result<(), SeleniumBaseError> {
        self.inner
            .send_keys(wire_key(key))
            .await
            .map_err(|error| self.failed(error))
    }

    /// Chooses an option of a `<select>` element.
    ///
    /// Like [`Locator::select_option`](crate::sb_cdp::Locator::select_option),
    /// and it takes the same [`SelectBy`].
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidConfig`] for an index above `u32::MAX`, the
    /// driver's error, `no such element`, if the `<select>` has no such
    /// option; and see [`click`](Self::click).
    pub(crate) async fn select_option(self, by: SelectBy<'_>) -> Result<(), SeleniumBaseError> {
        let select = SelectElement::new(self.inner)
            .await
            .map_err(|error| self.failed(error))?;
        let chosen = match by {
            SelectBy::Text(text) => select.select_by_visible_text(text).await,
            SelectBy::Value(value) => select.select_by_value(value).await,
            SelectBy::Index(index) => {
                let index = u32::try_from(index).map_err(|_| {
                    SeleniumBaseError::invalid_config(format!(
                        "option index {index} is too large (at most {})",
                        u32::MAX
                    ))
                })?;
                select.select_by_index(index).await
            }
        };
        chosen.map_err(|error| self.failed(error))
    }

    /// Submits the form that contains the element.
    ///
    /// Like [`Locator::submit`](crate::sb_cdp::Locator::submit).
    ///
    /// # Errors
    ///
    /// The driver's error if the element is not inside a form; and see
    /// [`click`](Self::click).
    pub(crate) async fn submit(self) -> Result<(), SeleniumBaseError> {
        self.driver
            .execute(
                "arguments[0].closest('form').submit()",
                vec![self.reference()?],
            )
            .await
            .map_err(|error| self.failed(error))?;
        Ok(())
    }

    /// Scrolls the element into view.
    ///
    /// Like
    /// [`Locator::scroll_into_view`](crate::sb_cdp::Locator::scroll_into_view).
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub(crate) async fn scroll_into_view(self) -> Result<(), SeleniumBaseError> {
        self.inner
            .scroll_into_view()
            .await
            .map_err(|error| self.failed(error))
    }

    /// Drags the element onto `target`.
    ///
    /// Like [`Locator::drag_to`](crate::sb_cdp::Locator::drag_to).
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click); a stale `target` is reported with the
    /// selector of the element being dragged.
    pub(crate) async fn drag_to(self, target: &WebElement) -> Result<(), SeleniumBaseError> {
        self.driver
            .action_chain()
            .drag_and_drop_element(self.inner, target)
            .perform()
            .await
            .map_err(|error| self.failed(error))
    }
}

/// Finding other elements from this one.
///
/// Each looks once, since the element is already found: a search that finds
/// nothing is an error for [`find`](Self::find) and an empty list for
/// [`find_all`](Self::find_all). The elements found are named by the chain
/// that led to them (`#cart >> .row`), as a
/// [`Locator`](crate::sb_cdp::Locator) writes its chain, so a stale one says
/// where it came from.
impl DriverElement<'_> {
    /// The name of what `selector` finds inside this element: the chain.
    fn below(self, selector: &Selector) -> Selector {
        Selector::css(format!("{self}{CHAIN_SEPARATOR}{selector}"))
    }

    /// The locator for a search inside this element.
    ///
    /// A selector that crosses a shadow root is cut and followed from the
    /// page, which an element cannot do from where it is: it is refused here
    /// with a hint, not left to the driver.
    fn lookup(selector: &Selector) -> Result<By, SeleniumBaseError> {
        let by = shadow_find::by_of(selector)?;
        if let Selector::XPath(xpath) = &*selector.lookup_form()
            && let Some(branch) = xpath_root_branch(xpath)
        {
            return Err(SeleniumBaseError::invalid_selector(format!(
                "'{selector}' has a branch that starts at the root of the page, '{branch}', so \
                         it matches the whole page from inside an element too: write it from the \
                         element (`.//td`) to search inside this one, or look it up from the page with \
                         `BaseCase::find_element`"
            )));
        }

        if shadow_find::pieces(&by)?.is_some() {
            return Err(SeleniumBaseError::invalid_selector(format!(
                "'{selector}' crosses a shadow root, which a search inside an element does not \
                 enter: look it up from the page, as `BaseCase::find_element` does"
            )));
        }
        Ok(by)
    }

    /// The first match of `selector` inside this element, looked for once.
    ///
    /// `selector` is anything that converts to a [`Selector`]: a string,
    /// whose kind is read as everywhere else (`.remove`, `.//td`, `link=Edit`),
    /// or a [`Selector`] that names its kind. Like
    /// [`Locator::locator`](crate::sb_cdp::Locator::locator), without the
    /// laziness.
    ///
    /// The search stays inside this element. The WebDriver evaluates an XPath
    /// that starts at the root of the page (`//td`, `/html/body`, `(//td)[1]`)
    /// from the root whatever element it is asked from, so that would match
    /// the whole page: it is refused, and so is a union with such a branch
    /// (`.//a | //b`) or a call of `id()`, which also searches the whole document.
    /// Write it from the element, `.//td`, for the descendants. A `p:contains('x')`
    /// selector is read as `.//p[...]`, which stays inside.
    ///
    /// An `<iframe>` element holds its frame, not the frame's document, so
    /// this finds nothing in the frame, unlike
    /// [`Locator::locator`](crate::sb_cdp::Locator::locator) on the pure CDP
    /// engine, which searches inside it. To search a frame, switch to it with
    /// [`BaseCase::switch_to_frame`](crate::BaseCase::switch_to_frame) and find
    /// from the page; [`BaseCase::nested_click`](crate::BaseCase::nested_click)
    /// does that for a click.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::ElementNotFound`] naming the chain (`#cart >> .row`) if nothing matches,
    /// [`ErrorKind::InvalidSelector`] for an empty selector, an XPath
    /// that starts at the root of the page, or one that crosses a shadow root,
    /// and
    /// [`ErrorKind::StaleElement`] if this element went stale.
    pub(crate) async fn find(
        self,
        selector: impl Into<Selector>,
    ) -> Result<Element, SeleniumBaseError> {
        let selector = selector.into();
        let by = Self::lookup(&selector)?;
        let name = self.below(&selector);
        let found = self
            .inner
            .find(by)
            .await
            .map_err(|error| self.failed(error).naming_selector(&name.to_string()))?;
        Ok(Element::new(found, self.driver.clone(), name))
    }

    /// Every match of `selector` inside this element, possibly none.
    ///
    /// # Errors
    ///
    /// As [`find`](Self::find), except that nothing matching is an empty list.
    pub(crate) async fn find_all(
        self,
        selector: impl Into<Selector>,
    ) -> Result<Vec<Element>, SeleniumBaseError> {
        let selector = selector.into();
        let by = Self::lookup(&selector)?;
        let found = self
            .inner
            .find_all(by)
            .await
            .map_err(|error| self.failed(error))?;
        let name = self.below(&selector);
        Ok(found
            .into_iter()
            .map(|inner| Element::new(inner, self.driver.clone(), name.clone()))
            .collect())
    }

    /// The element this one is in.
    ///
    /// Like [`Locator::parent`](crate::sb_cdp::Locator::parent), without the
    /// laziness.
    ///
    /// # Errors
    ///
    /// The driver's error if there is no parent, as on the document element;
    /// and see [`find`](Self::find).
    pub(crate) async fn parent(self) -> Result<Element, SeleniumBaseError> {
        let parent = self
            .inner
            .parent()
            .await
            .map_err(|error| self.failed(error))?;
        let name = self.below(&Selector::xpath(".."));
        Ok(Element::new(parent, self.driver.clone(), name))
    }
}

impl DriverElement<'_> {
    /// Runs `script` with this element as `arguments[0]` and `args` after it.
    async fn run_script(self, script: &str, args: &[Value]) -> Result<Value, SeleniumBaseError> {
        let mut arguments = vec![self.reference()?];
        arguments.extend_from_slice(args);
        let returned = self
            .driver
            .execute(script, arguments)
            .await
            .map_err(|error| self.failed(error))?;
        Ok(returned.json().clone())
    }
}

/// One element of the page, found by the engine that drives the session.
///
/// [`BaseCase::find_element`](crate::BaseCase::find_element) and the other
/// methods that hand back an element return this type, and an element has the
/// methods of the pure CDP engine's [`Locator`] for
/// the same ideas (`text`, `html`, `click`, `type_text`, ...), under the same
/// names.
///
/// What an element is depends on the session:
///
/// - On a WebDriver session it is the node the browser found at one moment, as
///   Python's `WebElement` is: it does not look again and it does not wait, so
///   it goes stale when the page replaces the node, and its methods then fail
///   with [`ErrorKind::StaleElement`], which names the selector the
///   element was found by.
/// - On a direct DevTools attachment (`BrowserConfigBuilder::cdp_url`) it is a
///   `Locator` under a name: it looks again on every use, so it never goes
///   stale, and a match of a search for several is pinned to its position.
///
/// To work on whatever a selector matches now, on either engine, use the
/// selector (`BaseCase::click("#go")`).
///
/// An element is cheap to clone, and the clone is the same element, not a new
/// lookup.
///
/// For a `thirtyfour` call this type has no method for, the raw element of a
/// WebDriver session is reachable with
/// [`as_webdriver_element`](Self::as_webdriver_element) and
/// [`into_webdriver_element`](Self::into_webdriver_element); a CDP element has
/// none, and has a [`Locator`] in its place.
///
/// # Examples
///
/// ```no_run
/// use seleniumbase_rs::{BaseCase, BrowserConfig};
///
/// # async fn demo() -> seleniumbase_rs::Result<()> {
/// let mut sb = BaseCase::new(BrowserConfig::default()).await?;
/// sb.open("https://example.com/cart").await?;
/// let row = sb.find_element("#cart .row").await?;
/// println!("{}", row.text().await?);
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
pub struct Element {
    engine: Engine,
}

/// The two engines an [`Element`] can belong to.
#[derive(Clone)]
enum Engine {
    WebDriver(WebElement, DriverMeta),
    Cdp(Box<Locator>, CdpMeta),
}

impl fmt::Debug for Element {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.engine {
            Engine::WebDriver(raw, meta) => fmt::Debug::fmt(&meta.bind(raw), f),
            Engine::Cdp(loc, meta) => fmt::Debug::fmt(&meta.bind(loc), f),
        }
    }
}

impl fmt::Display for Element {
    /// The selector the element was found by.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.engine {
            Engine::WebDriver(raw, meta) => fmt::Display::fmt(&meta.bind(raw), f),
            Engine::Cdp(loc, meta) => fmt::Display::fmt(&meta.bind(loc), f),
        }
    }
}

/// The error for a request that mixes the two engines.
fn mixed_engines() -> SeleniumBaseError {
    SeleniumBaseError::unsupported(
        "the two elements belong to different engines (one WebDriver, one CDP): find both \
     with the same session"
            .to_owned(),
    )
}

impl Element {
    /// An element the WebDriver session found with `selector`.
    pub(crate) fn new(inner: WebElement, driver: WebDriver, selector: Selector) -> Self {
        Self {
            engine: Engine::WebDriver(inner, DriverMeta::new(driver, selector)),
        }
    }

    /// An element the pure CDP engine's `locator` finds, named `selector`.
    pub(crate) fn cdp(
        locator: Locator,
        selector: Selector,
        dialogs: Option<std::sync::Arc<crate::browser::dialogs::DialogWatch>>,
    ) -> Self {
        Self {
            engine: Engine::Cdp(Box::new(locator), CdpMeta::new(selector, dialogs)),
        }
    }

    /// This element under `name`, for one that was found by a selector that
    /// no longer matches anything (a temporary marker) and so cannot name it.
    ///
    /// The name is shown by `Display` and `Debug` and carried by
    /// [`ErrorKind::StaleElement`]; it need not be a selector (see
    /// `utils::selectors::is_lookup_selector`).
    pub(crate) fn named(self, name: String) -> Self {
        Self {
            engine: match self.engine {
                Engine::WebDriver(raw, meta) => Engine::WebDriver(raw, meta.named(name)),
                Engine::Cdp(loc, meta) => Engine::Cdp(loc, meta.named(name)),
            },
        }
    }

    /// Runs `script` with this element as `arguments[0]` and `args` after it,
    /// and answers what the script returns: a WebDriver script command on a
    /// WebDriver session, and on a CDP session a function the page calls with
    /// the same arguments, in the frame the element is in.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::StaleElement`] if the page replaced the element,
    /// or the engine's error for a script that fails.
    pub(crate) async fn run_script(
        &self,
        script: &str,
        args: &[Value],
    ) -> Result<Value, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).run_script(script, args).await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).run_script(script, args)).await,
        }
    }

    /// Presses Return in the element, as `BaseCase::set_value` does for a value
    /// that ends with a newline: the Return key of a WebDriver session, Enter
    /// on a CDP one.
    pub(crate) async fn press_return(&self) -> Result<(), SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => {
                meta.bind(raw)
                    .send_keys(WireKey::Return.value().to_string())
                    .await
            }
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).press(Key::Enter)).await,
        }
    }

    /// Presses Enter in the element, as `BaseCase::press_keys` does for a
    /// trailing newline: the Enter key of a WebDriver session, and a real Enter
    /// key event on a CDP one.
    pub(crate) async fn press_enter(&self) -> Result<(), SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => {
                meta.bind(raw)
                    .send_keys(WireKey::Enter.value().to_string())
                    .await
            }
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).press(Key::Enter)).await,
        }
    }

    /// A PNG of the element.
    ///
    /// # Errors
    ///
    /// See [`text`](Self::text).
    pub(crate) async fn screenshot_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).screenshot_png().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).screenshot()).await,
        }
    }

    /// The raw `thirtyfour` element of a WebDriver session, for a call this
    /// type has no method for, or `None` for an element of a CDP session.
    #[must_use]
    pub fn as_webdriver_element(&self) -> Option<&WebElement> {
        match &self.engine {
            Engine::WebDriver(raw, _) => Some(raw),
            Engine::Cdp(..) => None,
        }
    }

    /// The raw `thirtyfour` element, owned, or `None` for an element of a CDP
    /// session.
    #[must_use]
    pub fn into_webdriver_element(self) -> Option<WebElement> {
        match self.engine {
            Engine::WebDriver(raw, _) => Some(raw),
            Engine::Cdp(..) => None,
        }
    }

    /// The [`Locator`] of an element of a CDP session, which finds it again
    /// on every use, or `None` for an element of a WebDriver session.
    #[must_use]
    pub fn as_locator(&self) -> Option<&Locator> {
        match &self.engine {
            Engine::WebDriver(..) => None,
            Engine::Cdp(loc, _) => Some(loc),
        }
    }

    /// The text the checks of Python SeleniumBase compare: the value of an
    /// `<input>` or a `<textarea>`, whose rendered text is empty, and the
    /// rendered text of any other element.
    ///
    /// Like [`Locator::text`](crate::sb_cdp::Locator::text).
    ///
    /// # Errors
    ///
    /// [`ErrorKind::StaleElement`] if the page replaced the element
    /// (WebDriver), or the engine's error.
    pub async fn text(&self) -> Result<String, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).text().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).text()).await,
        }
    }

    /// The text the browser renders for the element, which is what
    /// `BaseCase::text_content` returns. It is empty for an element that is
    /// not displayed (WebDriver), and for an `<input>`, whose value
    /// [`text`](Self::text) reads.
    ///
    /// # Errors
    ///
    /// See [`text`](Self::text).
    pub(crate) async fn rendered_text(&self) -> Result<String, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).rendered_text().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).rendered_text()).await,
        }
    }

    /// The element's outer HTML.
    ///
    /// Like [`Locator::html`](crate::sb_cdp::Locator::html).
    ///
    /// # Errors
    ///
    /// See [`text`](Self::text).
    pub async fn html(&self) -> Result<String, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).html().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).html()).await,
        }
    }

    /// The tag name, in lower case (`div`, `input`).
    ///
    /// # Errors
    ///
    /// See [`text`](Self::text).
    pub async fn tag(&self) -> Result<String, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).tag().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).tag()).await,
        }
    }

    /// The attribute `name` as the markup has it, or `None` if the element
    /// lacks it.
    ///
    /// Like [`Locator::attribute`](crate::sb_cdp::Locator::attribute). It is
    /// not what [`BaseCase::attribute`](crate::BaseCase::attribute)
    /// answers, which follows Selenium and prefers the DOM property: use
    /// [`property`](Self::property) for what a field holds now.
    ///
    /// # Errors
    ///
    /// See [`text`](Self::text).
    pub async fn attribute(
        &self,
        name: impl AsRef<str>,
    ) -> Result<Option<String>, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).attribute(name).await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).attribute(name.as_ref())).await,
        }
    }

    /// The DOM property `name`, as a string, or `None` if the element has no
    /// such property. A field's `value` is what it holds now, not the
    /// `value=""` of its markup.
    ///
    /// # Errors
    ///
    /// See [`text`](Self::text).
    pub async fn property(
        &self,
        name: impl AsRef<str>,
    ) -> Result<Option<String>, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).property(name).await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).property(name.as_ref())).await,
        }
    }

    /// Position and size, relative to the document.
    ///
    /// Like [`Locator::bounding_box`](crate::sb_cdp::Locator::bounding_box).
    ///
    /// # Errors
    ///
    /// See [`text`](Self::text).
    pub async fn bounding_box(&self) -> Result<Rect, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).bounding_box().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).bounding_box()).await,
        }
    }

    /// Whether the element is displayed.
    ///
    /// Like [`Locator::is_visible`](crate::sb_cdp::Locator::is_visible).
    ///
    /// # Errors
    ///
    /// See [`text`](Self::text).
    pub async fn is_visible(&self) -> Result<bool, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).is_visible().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).is_visible()).await,
        }
    }

    /// Whether the element is enabled.
    ///
    /// Like [`Locator::is_enabled`](crate::sb_cdp::Locator::is_enabled).
    ///
    /// # Errors
    ///
    /// See [`text`](Self::text).
    pub async fn is_enabled(&self) -> Result<bool, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).is_enabled().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).is_enabled()).await,
        }
    }

    /// Whether an `<option>`, a checkbox or a radio button is selected.
    ///
    /// Like [`Locator::is_selected`](crate::sb_cdp::Locator::is_selected).
    ///
    /// # Errors
    ///
    /// See [`text`](Self::text).
    pub async fn is_selected(&self) -> Result<bool, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).is_selected().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).is_selected()).await,
        }
    }

    /// Clicks the element.
    ///
    /// Like [`Locator::click`](crate::sb_cdp::Locator::click). A WebDriver
    /// element does not wait for itself to be ready; a CDP element waits, as a
    /// locator does.
    ///
    /// # Errors
    ///
    /// See [`text`](Self::text); and the engine's error, such as a click
    /// another element intercepts.
    pub async fn click(&self) -> Result<(), SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).click().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).click()).await,
        }
    }

    /// Double-clicks the element.
    ///
    /// Like [`Locator::double_click`](crate::sb_cdp::Locator::double_click).
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn double_click(&self) -> Result<(), SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).double_click().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).double_click()).await,
        }
    }

    /// Right-clicks the element (opens its context menu).
    ///
    /// Like [`Locator::right_click`](crate::sb_cdp::Locator::right_click).
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn right_click(&self) -> Result<(), SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).right_click().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).right_click()).await,
        }
    }

    /// Moves the pointer over the centre of the element.
    ///
    /// Like [`Locator::hover`](crate::sb_cdp::Locator::hover).
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn hover(&self) -> Result<(), SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).hover().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).hover()).await,
        }
    }

    /// Empties the field.
    ///
    /// Like [`Locator::clear`](crate::sb_cdp::Locator::clear).
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn clear(&self) -> Result<(), SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).clear().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).clear()).await,
        }
    }

    /// Types `text` into the element, after what is there.
    ///
    /// Python's `send_keys`. Like
    /// [`Locator::send_keys`](crate::sb_cdp::Locator::send_keys). Use
    /// [`type_text`](Self::type_text) to replace what the field holds instead.
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn send_keys(&self, text: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).send_keys(text).await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).send_keys(text.as_ref())).await,
        }
    }

    /// Empties the field, then types `text` into it.
    ///
    /// Python's `type`. Like
    /// [`Locator::type_text`](crate::sb_cdp::Locator::type_text).
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn type_text(&self, text: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).type_text(text).await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).type_text(text.as_ref())).await,
        }
    }

    /// Presses `key` with the element focused.
    ///
    /// Like [`Locator::press`](crate::sb_cdp::Locator::press), and it takes
    /// the same [`Key`].
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn press(&self, key: Key) -> Result<(), SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).press(key).await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).press(key)).await,
        }
    }

    /// Chooses an option of a `<select>` element.
    ///
    /// Like [`Locator::select_option`](crate::sb_cdp::Locator::select_option),
    /// and it takes the same [`SelectBy`].
    ///
    /// # Errors
    ///
    /// [`ErrorKind::InvalidConfig`] for an index above `u32::MAX`
    /// (WebDriver), the engine's error if the `<select>` has no such option;
    /// and see [`click`](Self::click).
    pub async fn select_option(&self, by: SelectBy<'_>) -> Result<(), SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).select_option(by).await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).select_option(by)).await,
        }
    }

    /// Submits the form that contains the element.
    ///
    /// Like [`Locator::submit`](crate::sb_cdp::Locator::submit).
    ///
    /// # Errors
    ///
    /// The engine's error if the element is not inside a form; and see
    /// [`click`](Self::click).
    pub async fn submit(&self) -> Result<(), SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).submit().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).submit()).await,
        }
    }

    /// Scrolls the element into view.
    ///
    /// Like
    /// [`Locator::scroll_into_view`](crate::sb_cdp::Locator::scroll_into_view).
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click).
    pub async fn scroll_into_view(&self) -> Result<(), SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).scroll_into_view().await,
            Engine::Cdp(loc, meta) => Box::pin(meta.bind(loc).scroll_into_view()).await,
        }
    }

    /// Drags the element onto `target`.
    ///
    /// Like [`Locator::drag_to`](crate::sb_cdp::Locator::drag_to).
    ///
    /// # Errors
    ///
    /// See [`click`](Self::click); a stale `target` is reported with the
    /// selector of the element being dragged. [`ErrorKind::Unsupported`]
    /// when the two elements are of different engines.
    pub async fn drag_to(&self, target: &Element) -> Result<(), SeleniumBaseError> {
        match (&self.engine, &target.engine) {
            (Engine::WebDriver(from, meta), Engine::WebDriver(to, _)) => {
                meta.bind(from).drag_to(to).await
            }
            (Engine::Cdp(from, meta), Engine::Cdp(to, _)) => {
                Box::pin(meta.bind(from).drag_to(to)).await
            }
            _ => Err(mixed_engines()),
        }
    }

    /// The first match of `selector` inside this element, looked for once.
    ///
    /// `selector` is anything that converts to a [`Selector`]: a string,
    /// whose kind is read as everywhere else (`.remove`, `.//td`, `link=Edit`),
    /// or a [`Selector`] that names its kind. Like
    /// [`Locator::locator`](crate::sb_cdp::Locator::locator), without the
    /// laziness.
    ///
    /// On a WebDriver session the search stays inside this element. The
    /// WebDriver evaluates an XPath that starts at the root of the page
    /// (`//td`, `/html/body`, `(//td)[1]`) from the root whatever element it
    /// is asked from, so that would match the whole page: it is refused, and
    /// so is a union with such a branch (`.//a | //b`) or a call of `id()`,
    /// which also searches the whole document. Write it from the element,
    /// `.//td`, for the descendants. An `<iframe>` element holds its frame,
    /// not the frame's document, so this finds nothing in the frame there; the
    /// pure CDP engine searches inside it.
    ///
    /// # Errors
    ///
    /// The engine's `no such element` error if nothing matches,
    /// [`ErrorKind::InvalidSelector`] for an empty selector, a
    /// WebDriver XPath that starts at the root of the page, or one that
    /// crosses a shadow root, and [`ErrorKind::StaleElement`] if this
    /// element went stale (WebDriver).
    pub async fn find(&self, selector: impl Into<Selector>) -> Result<Element, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).find(selector).await,
            Engine::Cdp(loc, meta) => {
                let (found, name, dialogs) = Box::pin(meta.bind(loc).find(selector.into())).await?;
                Ok(Self::cdp(found, name, dialogs))
            }
        }
    }

    /// Every match of `selector` inside this element, possibly none.
    ///
    /// # Errors
    ///
    /// As [`find`](Self::find), except that nothing matching is an empty list.
    pub async fn find_all(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<Vec<Element>, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).find_all(selector).await,
            Engine::Cdp(loc, meta) => {
                let items = Box::pin(meta.bind(loc).find_all(selector.into())).await?;
                Ok(items
                    .into_iter()
                    .map(|(found, name, dialogs)| Self::cdp(found, name, dialogs))
                    .collect())
            }
        }
    }

    /// The element this one is in.
    ///
    /// Like [`Locator::parent`](crate::sb_cdp::Locator::parent), without the
    /// laziness.
    ///
    /// # Errors
    ///
    /// The engine's error if there is no parent, as on the document element;
    /// and see [`find`](Self::find).
    pub async fn parent(&self) -> Result<Element, SeleniumBaseError> {
        match &self.engine {
            Engine::WebDriver(raw, meta) => meta.bind(raw).parent().await,
            Engine::Cdp(loc, meta) => {
                let (found, name, dialogs) = Box::pin(meta.bind(loc).parent()).await?;
                Ok(Self::cdp(found, name, dialogs))
            }
        }
    }
}
