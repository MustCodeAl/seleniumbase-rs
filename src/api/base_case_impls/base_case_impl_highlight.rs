// Python's highlight family, `flash`, and the work Demo Mode does around an
// action: the outline before it, the green flash and Messenger message after an
// assertion that passed. The call builders are in the sibling `demo` module, and the
// shared pure helpers and scripts are in `crate::api::demo_helpers`.

use crate::api::demo_helpers::{self as demo, FlashScroll};
use crate::api::run_settings::DEFAULT_HIGHLIGHT_LOOPS;

/// How much longer than the message lasts the demo-mode message waits (Python:
/// `msg_dur + 0.07`).
#[derive(Clone, Copy)]
enum HighlightScroll {
    Stay,
    IntoView,
}

impl HighlightScroll {
    fn from_scroll(scroll: bool) -> Self {
        if scroll {
            Self::IntoView
        } else {
            Self::Stay
        }
    }
}

const DEMO_MESSAGE_SETTLE: Duration = Duration::from_millis(70);

impl BaseCase {
    /// Scrolls to the element `selector` picks, flashes it green, shows `message`
    /// as a Messenger success message (HTML, as in Python) and waits until it
    /// has gone. Corresponds to Python's `post_message_and_highlight(message,
    /// selector)`.
    ///
    /// # Errors
    ///
    /// Returns the wait error if the element is not visible within 7 s.
    pub async fn post_message_and_highlight(&self,
    message: &str, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let selector: &Selector = &selector.into();
        self.show_assert_success(message, Some(selector)).await
    }

    /// Turns demo mode on: from now on every action highlights its element,
    /// pauses afterwards, and the assertions announce themselves. Corresponds to
    /// Python's `activate_demo_mode()`, and is `RunSettingsBuilder::demo_mode(true)`
    /// for a case that is running.
    ///
    /// # Errors
    ///
    /// This does not fail; it returns a `Result` as Python's method may.
    pub async fn activate_demo_mode(&mut self) -> Result<(), SeleniumBaseError> {
        self.run_settings = self.run_settings.clone().into_builder().demo_mode(true).build();
        Ok(())
    }

    /// Turns demo mode off. Corresponds to Python's `deactivate_demo_mode()`.
    ///
    /// # Errors
    ///
    /// This does not fail; it returns a `Result` as Python's method may.
    pub async fn deactivate_demo_mode(&mut self) -> Result<(), SeleniumBaseError> {
        self.run_settings = self.run_settings.clone().into_builder().demo_mode(false).build();
        Ok(())
    }

    /// How many loops a highlight plays: see [`demo::resolve_loops`].
    pub(crate) fn highlight_loops(&self, requested: Option<u32>, method_default: u32) -> u32 {
        demo::resolve_loops(
            requested,
            method_default,
            self.run_settings.highlights(),
            self.nobody_watches(),
        )
    }

    /// The visible element `css` picks (`html` is `body`), waiting up to
    /// `timeout`.
    async fn visible_element(&self, css: &Selector, timeout: Duration,) -> Result<Element, SeleniumBaseError> { let selector = shadow_find::checked(demo::highlight_target(css))?;
    self.session
        .wait_for_element_visible(selector, demo::whole_seconds_up(timeout))
        .await }

    /// Runs `script` with `element` as `arguments[0]`. A script that returns a
    /// promise is waited for.
    async fn run_on_element(
            &self,
            script: &str,
            element: &Element,
        ) -> Result<Value, SeleniumBaseError> {
            element.run_script(script, &[]).await
        }

    /// Plays the highlight animation on `element` and waits the 65 ms Python
    /// waits after it.
    async fn animate_highlight(
        &self,
        element: &Element,
        loops: u32,
        scroll: HighlightScroll,
    ) -> Result<(), SeleniumBaseError> {
        let script = demo::highlight_animation_script(
            loops,
            demo::STEP_MS,
            matches!(scroll, HighlightScroll::IntoView),
        );
        self.run_on_element(&script, element).await?;
        tokio::time::sleep(demo::SETTLE).await;
        Ok(())
    }

    /// The work of [`highlight`](Self::highlight).
    pub(crate) async fn run_highlight(&self, css: &Selector, loops: Option<u32>,
    scroll: bool,
    timeout: Duration,) -> Result<(), SeleniumBaseError> { self.skip_if_esc().await?;
    let element = self.visible_element(css, timeout).await?;
    let loops = self.highlight_loops(loops, DEFAULT_HIGHLIGHT_LOOPS);
    self.animate_highlight(&element, loops, HighlightScroll::from_scroll(scroll)).await }

    /// The work of [`highlight_click`](Self::highlight_click).
    pub(crate) async fn run_highlight_click(&mut self, css: &Selector, loops: Option<u32>,
    scroll: bool,
    timeout: Duration,) -> Result<(), SeleniumBaseError> { let element = self.visible_element(css, timeout).await?;
    if !self.run_settings.demo_mode() {
        let loops = self.highlight_loops(loops, demo::CLICK_LOOPS);
        self.animate_highlight(&element, loops, HighlightScroll::from_scroll(scroll)).await?;
    }
    self.click(css).await }

    /// The work of [`highlight_type`](Self::highlight_type).
    pub(crate) async fn run_highlight_type(&mut self, css: &Selector, text: &str,
    loops: Option<u32>,
    scroll: bool,
    timeout: Duration,) -> Result<(), SeleniumBaseError> { let element = self.visible_element(css, timeout).await?;
    if !self.run_settings.demo_mode() {
        let loops = self.highlight_loops(loops, demo::CLICK_LOOPS);
        self.animate_highlight(&element, loops, HighlightScroll::from_scroll(scroll)).await?;
    }
    self.update_text(css, text).await }

    /// The work of [`highlight_if_visible`](Self::highlight_if_visible).
    pub(crate) async fn run_highlight_if_visible(&self, css: &Selector, loops: Option<u32>,
    scroll: bool,) -> Result<(), SeleniumBaseError> {
        if !self.visible_or_log(css, "highlight_if_visible").await {
            return Ok(());
        }
    // A page that changes under the highlight is not a failure; only ESC
    // ends the test.
    match self
        .run_highlight(css, loops, scroll, demo::DEFAULT_TIMEOUT)
        .await
    {
        Err(skipped) if self.is_skipped() => Err(skipped),
        _ => Ok(()),
    } }

    /// The work of [`highlight_elements`](Self::highlight_elements).
    pub(crate) async fn run_highlight_elements(&self, css: &Selector, loops: Option<u32>,
    scroll: bool,
    limit: usize,) -> Result<(), SeleniumBaseError> { let selector = shadow_find::checked(demo::highlight_target(css))?;
    let elements = self.session.find_all(selector).await?;
    let loops = self.highlight_loops(loops, DEFAULT_HIGHLIGHT_LOOPS);
    let mut count = 0_usize;
    for element in elements {
        let shown =
            Self::elem_is_visible(&element, VisibilityOnError::Hidden, "highlight_elements").await;
        if shown && self.animate_highlight(&element, loops, HighlightScroll::from_scroll(scroll)).await.is_ok() {
            count += 1;
        }
        if limit > 0 && count >= limit {
            break;
        }
    }
    Ok(()) }

    /// The work of [`flash`](Self::flash).
    pub(crate) async fn run_flash(&self, css: &Selector, duration: Duration,
    color: &str,
    pause: Duration,) -> Result<(), SeleniumBaseError> { if !demo::is_hex_colour(color) {
        return Err(SeleniumBaseError::invalid_config(format!(
            "the flash colour {color:?} is not hex digits such as \"44CC88\""
        )));
    }
    let element = self.visible_element(css, demo::DEFAULT_TIMEOUT).await?;
    let id = format!("flash-{:016x}", rand::rng().random::<u64>());
    // A page that cannot show the dot is not a failure, as in Python.
    if let Err(error) = self
        .run_on_element(&demo::flash_script(color, duration, &id), &element)
        .await
    {
        tracing::debug!(%error, "flash_script failed on element");
    }
    if !pause.is_zero() {
        tokio::time::sleep(pause).await;
    }
    Ok(()) }

    /// What demo mode does to the element of an action before the action: the
    /// highlight animation, with its slow scroll. A selector the page cannot
    /// show is the action's business, not this one's.
    pub(crate) async fn demo_outline(&self, css: &Selector) -> Result<(), SeleniumBaseError> { let element = self.visible_element(css, demo::DEMO_OUTLINE_TIMEOUT).await?;
    let loops = self.highlight_loops(None, DEFAULT_HIGHLIGHT_LOOPS);
    self.animate_highlight(&element, loops, HighlightScroll::IntoView).await }

    /// What slow mode does to the element of an action: wait 0.08 s, scroll
    /// to it slowly, wait 0.12 s.
    pub(crate) async fn slow_mode_scroll(&self, css: &Selector) -> Result<(), SeleniumBaseError> { tokio::time::sleep(demo::SLOW_BEFORE).await;
    let element = self.visible_element(css, demo::DEMO_OUTLINE_TIMEOUT).await?;
    self.run_on_element(&demo::slow_scroll_script(), &element)
        .await?;
    tokio::time::sleep(demo::SLOW_AFTER).await;
    Ok(()) }

    /// In demo mode, announces an assertion that passed: flashes the element
    /// `css` picks green (none for a message only) and shows `markup` as a
    /// Messenger success message, as Python's `__highlight_with_assert_success`
    /// does. Does nothing outside demo mode, and never fails the assertion.
    pub(crate) async fn demo_assert_success(&self, markup: &str, css: Option<&Selector>) {
        if self.run_settings.demo_mode()
            && let Err(error) = self.show_assert_success(markup, css).await
        {
            tracing::debug!(%error, "demo_assert_success highlight skipped");
        }
    }

    /// The effect of a passed assertion: scroll, five-colour flash, the
    /// message (and its wait), then the element's shadow put back.
    async fn show_assert_success(&self, markup: &str, css: Option<&Selector>) -> Result<(), SeleniumBaseError> { let Some(css) = css else {
        self.post_demo_success_message(markup).await;
        return Ok(());
    };
    let element = self.visible_element(css, demo::DEFAULT_TIMEOUT).await?;
    let script = demo::success_flash_script(demo::STEP_MS, FlashScroll::IntoView);
    self.run_on_element(&script, &element).await?;
    self.post_demo_success_message(markup).await;
    let restored = self
        .run_on_element(demo::RESTORE_SHADOW_SCRIPT, &element)
        .await;
    tokio::time::sleep(demo::SETTLE).await;
    restored.map(drop) }

    /// Shows `markup` as a success message in the future theme at the bottom
    /// right (the top right in a mobile emulator) and waits until it has gone,
    /// as Python's `post_messenger_success_message` does. True when it was shown.
    async fn post_demo_success_message(&self, markup: &str) -> bool {
        let location = if self.config.browser.mobile {
            MessengerLocation::TopRight
        } else {
            MessengerLocation::BottomRight
        };
        let settings = MessengerSettings {
            location,
            ..MessengerSettings::default()
        };
        if self.set_messenger_theme(settings).await.is_err() {
            return false;
        }
        let shown = self.message_time(None);
        let options = MessageOptions {
            duration: shown,
            pause: false,
            style: MessageStyle::Success,
        };
        let script = format!("return {};", post_markup_script(markup, &options));
        if !self.messenger_posted(&script).await {
            return false;
        }
        tokio::time::sleep(shown + DEMO_MESSAGE_SETTLE).await;
        true
    }
}
