impl crate::api::deferred::sealed::Sealed for BaseCase {}

impl crate::api::deferred::AssertTarget for BaseCase {
    fn assert_element<'a>(
        &'a mut self,
        css: &'a Selector,
    ) -> crate::api::call::CallFuture<'a, ()> {
        let wait = crate::api::deferred::DEFERRED_WAIT;
        Box::pin(async move {
            Self::wait_for_element_visible(self, css, wait)
                .await
                .map_err(|error| {
                    if error.invalid_selector_reason().is_some() {
                        error
                    } else {
                        let shown = format_timeout_short(wait);
                        SeleniumBaseError::assertion_failed(format!(
                            "element '{css}' was not visible after {shown}"
                        ))
                    }
                })
        })
    }

    fn assert_element_present<'a>(
        &'a mut self,
        css: &'a Selector,
    ) -> crate::api::call::CallFuture<'a, ()> {
        let wait = crate::api::deferred::DEFERRED_WAIT;
        Box::pin(async move {
            Self::wait_for_element_present(self, css, wait)
                .await
                .map_err(|error| {
                    if error.invalid_selector_reason().is_some() {
                        error
                    } else {
                        let shown = format_timeout_short(wait);
                        SeleniumBaseError::assertion_failed(format!(
                            "element '{css}' was not present after {shown}"
                        ))
                    }
                })
        })
    }

    fn assert_text<'a>(
        &'a mut self,
        text: &'a str,
        css: &'a Selector,
    ) -> crate::api::call::CallFuture<'a, ()> {
        let wait = crate::api::deferred::DEFERRED_WAIT;
        Box::pin(async move { self.assert_shown_text(text, css, TextMatch::Contains, wait).await })
    }

    fn assert_exact_text<'a>(
        &'a mut self,
        text: &'a str,
        css: &'a Selector,
    ) -> crate::api::call::CallFuture<'a, ()> {
        let wait = crate::api::deferred::DEFERRED_WAIT;
        Box::pin(async move { self.assert_shown_text(text, css, TextMatch::Exact, wait).await })
    }

    fn assert_non_empty_text<'a>(
        &'a mut self,
        css: &'a Selector,
    ) -> crate::api::call::CallFuture<'a, ()> {
        let wait = crate::api::deferred::DEFERRED_WAIT;
        Box::pin(async move {
            Self::wait_for_non_empty_text(self, css, wait)
                .await
                .map_err(|error| {
                    if error.invalid_selector_reason().is_some() {
                        error
                    } else {
                        let shown = format_timeout_short(wait);
                        SeleniumBaseError::assertion_failed(format!(
                            "element '{css}' showed no text after {shown}"
                        ))
                    }
                })
        })
    }

    fn current_url(&mut self) -> std::pin::Pin<Box<dyn Future<Output = Option<String>> + Send + '_>> {
        Box::pin(async move { Self::current_url(self).await.ok() })
    }
}

impl BaseCase {
    /// Scrolls to the element `selector` picks, slowly, and outlines it with a
    /// box shadow that cycles through colours, then puts its style back.
    /// Corresponds to Python's `highlight(selector, loops=None, scroll=True,
    /// timeout=None)`: the keywords are the builder's
    /// [`loops`](crate::api::demo::Highlight::loops), [`scroll`](crate::api::demo::Highlight::scroll) and
    /// [`timeout`](crate::api::demo::Highlight::timeout).
    ///
    /// The call waits until the animation has ended: four loops of about 0.2 s,
    /// or `--highlights` (which wins over `loops`), halved where nobody watches.
    ///
    /// # Errors
    ///
    /// Returns the wait error if the element is not visible within the timeout,
    /// or [`ErrorKind::TestLifecycle`] after
    /// skipping the test if ESC was pressed (`--esc-end`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::api::base_case::BaseCase;
    /// # async fn demo(sb: &BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// sb.highlight("h1").await?;
    /// sb.highlight("h1").loops(2).scroll(false).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn highlight<'a>(&'a self, selector: impl Into<Selector>) -> crate::api::demo::Highlight<'a> {
        crate::api::demo::Highlight::new(self, selector)
    }

    /// Highlights the element `selector` picks, then clicks it. Corresponds to
    /// Python's `highlight_click(selector, loops=3, scroll=True, timeout=None)`.
    /// In demo mode the click does the highlighting, so the call only waits for
    /// the element and clicks.
    pub fn highlight_click<'a>(&'a mut self, selector: impl Into<Selector>) -> crate::api::demo::HighlightClick<'a> {
        crate::api::demo::HighlightClick::new(self, selector)
    }

    /// Highlights the field `selector` picks, then replaces its text with
    /// `text`. Corresponds to Python's `highlight_type(selector, text, loops=3,
    /// scroll=True, timeout=None)`, which is `highlight_update_text`.
    pub fn highlight_type<'a>(
        &'a mut self,
        selector: impl Into<Selector>,
        text: &'a str,
    ) -> crate::api::demo::HighlightType<'a> {
        crate::api::demo::HighlightType::new(self, selector, text)
    }

    /// Highlights the field `selector` picks, then replaces its text with
    /// `text`. Corresponds to Python's `highlight_update_text(selector, text,
    /// loops=3, scroll=True, timeout=None)`.
    pub fn highlight_update_text<'a>(
        &'a mut self,
        selector: impl Into<Selector>,
        text: &'a str,
    ) -> crate::api::demo::HighlightType<'a> {
        crate::api::demo::HighlightType::new(self, selector, text)
    }

    /// Highlights the element `selector` picks if it is visible, and does
    /// nothing, with no error, if it is not. Corresponds to Python's
    /// `highlight_if_visible(selector, loops=4, scroll=True)`.
    pub fn highlight_if_visible<'a>(
        &'a self,
        selector: impl Into<Selector>,
    ) -> crate::api::demo::HighlightIfVisible<'a> {
        crate::api::demo::HighlightIfVisible::new(self, selector)
    }

    /// Highlights every visible element `selector` matches, one after the
    /// other. Corresponds to Python's `highlight_elements(selector, loops=None,
    /// scroll=True, limit=0)`; [`limit`](crate::api::demo::HighlightElements::limit) 0 is all.
    pub fn highlight_elements<'a>(&'a self, selector: impl Into<Selector>) -> crate::api::demo::HighlightElements<'a> {
        crate::api::demo::HighlightElements::new(self, selector)
    }

    /// Paints a quickly-vanishing dot over the element `selector` picks.
    /// Corresponds to Python's `flash(selector, duration=1, color="44CC88",
    /// pause=0)`: the keywords are [`duration`](crate::api::demo::Flash::duration),
    /// [`color`](crate::api::demo::Flash::color) and [`pause`](crate::api::demo::Flash::pause).
    pub fn flash<'a>(&'a self, selector: impl Into<Selector>) -> crate::api::demo::Flash<'a> {
        crate::api::demo::Flash::new(self, selector)
    }
}


impl crate::api::demo::DemoHost for BaseCase {
    fn run_highlight<'a>(
        &'a self,
        css: &'a Selector,
        loops: Option<u32>,
        scroll: bool,
        timeout: Duration,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move { Self::run_highlight(self, css, loops, scroll, timeout).await })
    }

    fn run_highlight_click<'a>(
        &'a mut self,
        css: &'a Selector,
        loops: Option<u32>,
        scroll: bool,
        timeout: Duration,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move { Self::run_highlight_click(self, css, loops, scroll, timeout).await })
    }

    fn run_highlight_type<'a>(
        &'a mut self,
        css: &'a Selector,
        text: &'a str,
        loops: Option<u32>,
        scroll: bool,
        timeout: Duration,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move {
            Self::run_highlight_type(self, css, text, loops, scroll, timeout).await
        })
    }

    fn run_highlight_if_visible<'a>(
        &'a self,
        css: &'a Selector,
        loops: Option<u32>,
        scroll: bool,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move { Self::run_highlight_if_visible(self, css, loops, scroll).await })
    }

    fn run_highlight_elements<'a>(
        &'a self,
        css: &'a Selector,
        loops: Option<u32>,
        scroll: bool,
        limit: usize,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move {
            Self::run_highlight_elements(self, css, loops, scroll, limit).await
        })
    }

    fn run_flash<'a>(
        &'a self,
        css: &'a Selector,
        duration: Duration,
        color: &'a str,
        pause: Duration,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move { Self::run_flash(self, css, duration, color, pause).await })
    }
}

impl BaseCase {
    /// Pops up a jquery-confirm box with `buttons` and returns the text of the
    /// button that was clicked, as Python's `get_jqc_button_input(message,
    /// buttons, options=None)` does.
    ///
    /// `message` is HTML. A button is a text, a text and a colour name
    /// (`("Yes!", "green")`) or a [`crate::api::jqc::JqcButton`]; the colours are `blue`,
    /// `green`, `red`, `orange`, `purple`, `default` and `dark`. With one
    /// button Enter, `y` and `1` click it; with several, `y` clicks `Yes`, `n`
    /// clicks `No` and the number keys click the buttons. The call waits for
    /// the person for as long as it takes, unless
    /// [`set_time_limit`](Self::set_time_limit) ends the test first. Python's
    /// `options` is the builder method `.options([("theme", "modern"),
    /// ("width", "450px")])`.
    ///
    /// In a headless browser, or on a virtual display, no dialog opens and the
    /// text of the last button comes back at once.
    ///
    /// # Errors
    ///
    /// Awaiting the call returns [`ErrorKind::InvalidConfig`] if there
    /// is no button, a colour or an option is not valid, or the dialog closed
    /// without an answer because the page went away, and
    /// [`ErrorKind::Download`] if the page cannot load jquery-confirm.
    pub fn jqc_button_input<'a, B: Into<crate::api::jqc::JqcButton>>(
        &'a self,
        message: &'a str,
        buttons: impl IntoIterator<Item = B>,
    ) -> crate::api::jqc::JqcButtonInput<'a> {
        let buttons = buttons.into_iter().map(Into::into).collect();
        crate::api::jqc::JqcButtonInput::new(self, message, buttons, self.jqc_defaults().clone())
    }

    /// Pops up a jquery-confirm box with one input and returns the text
    /// submitted, as Python's `get_jqc_text_input(message, button=None,
    /// options=None)` does. Enter submits.
    ///
    /// Python's `button` is the builder method `.button(...)`, a text or a text
    /// and a colour; the default is a blue `Submit`. Python's `options` is
    /// `.options(...)`.
    ///
    /// In a headless browser, or on a virtual display, no dialog opens and `""`
    /// comes back at once.
    ///
    /// # Errors
    ///
    /// As for [`jqc_button_input`](Self::jqc_button_input), except that
    /// having no button is not an error.
    pub fn jqc_text_input<'a>(&'a self, message: &'a str) -> crate::api::jqc::JqcTextInput<'a> {
        crate::api::jqc::JqcTextInput::new(self, message, self.jqc_defaults().clone())
    }

    /// Pops up a jquery-confirm box with an input and buttons and returns the
    /// text typed and the text of the button clicked, as Python's
    /// `get_jqc_form_inputs(message, buttons, options=None)` does. With one
    /// button, Enter clicks it.
    ///
    /// In a headless browser, or on a virtual display, no dialog opens and
    /// `("", last button text)` comes back at once.
    ///
    /// # Errors
    ///
    /// As for [`jqc_button_input`](Self::jqc_button_input).
    pub fn jqc_form_inputs<'a, B: Into<crate::api::jqc::JqcButton>>(
        &'a self,
        message: &'a str,
        buttons: impl IntoIterator<Item = B>,
    ) -> crate::api::jqc::JqcFormInputs<'a> {
        let buttons = buttons.into_iter().map(Into::into).collect();
        crate::api::jqc::JqcFormInputs::new(self, message, buttons, self.jqc_defaults().clone())
    }
}


impl crate::api::jqc::JqcHost for BaseCase {
    fn nobody_watches(&self) -> bool {
        Self::nobody_watches(self)
    }

    fn run_jqc_dialog<'a>(
        &'a self,
        script: String,
        focus: &'a str,
    ) -> crate::api::call::CallFuture<'a, crate::api::jqc_model::Answer> {
        Box::pin(async move { Self::run_jqc_dialog(self, &script, focus).await })
    }
}

impl BaseCase {
    /// Shows `message` in the page with Messenger and, by default, waits for it
    /// to go. Python's `post_message(message, duration=None, pause=True,
    /// style="info")`: the message is the argument, and `.duration(..)`,
    /// `.pause(..)` and `.style(..)` are the keywords; see [`PostMessage`](crate::api::messages::PostMessage).
    /// The message is HTML, as in Python. It stays for the run's message
    /// duration (2.55 s unless `RunSettingsBuilder::message_duration` says
    /// otherwise), at most 0.75 s where nobody watches, and the call returns
    /// 0.15 s after it has gone. Where Messenger cannot be loaded the message
    /// is printed instead, as in Python, so awaiting the builder does not fail
    /// because of the page.
    pub fn post_message<'a>(&'a self, message: &'a str) -> crate::api::messages::PostMessage<'a> {
        crate::api::messages::PostMessage::new(self, message, crate::sb_cdp::MessageStyle::Info)
    }

    /// Shows `message` in the page as a success message with Messenger.
    /// Corresponds to Python's `post_success_message(message, duration=None,
    /// pause=True)`: `.duration(..)` and `.pause(..)` are the keywords. It
    /// behaves as [`post_message`](Self::post_message) does, with the style
    /// fixed to success.
    pub fn post_success_message<'a>(&'a self, message: &'a str) -> crate::api::messages::PostMessage<'a> {
        crate::api::messages::PostMessage::new(self, message, crate::sb_cdp::MessageStyle::Success)
    }

    /// Shows `message` in the page as an error message with Messenger.
    /// Corresponds to Python's `post_error_message(message, duration=None,
    /// pause=True)`; see [`post_success_message`](Self::post_success_message).
    pub fn post_error_message<'a>(&'a self, message: &'a str) -> crate::api::messages::PostMessage<'a> {
        crate::api::messages::PostMessage::new(self, message, crate::sb_cdp::MessageStyle::Error)
    }
}


impl crate::api::messages::MessageHost for BaseCase {
    fn show_messenger_message<'a>(
        &'a self,
        message: &'a str,
        duration: Option<Duration>,
        pause: bool,
        style: crate::sb_cdp::MessageStyle,
    ) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move { Self::show_messenger_message(self, message, duration, pause, style).await })
    }
}

impl BaseCase {
    /// Clicks the `number`th visible element `selector` matches, counting from
    /// 1, as Python's `click_nth_visible_element(selector, number, by,
    /// timeout=None, scroll=True)` does. The keywords are
    /// [`crate::api::misc_calls::ClickNth::timeout`] and [`crate::api::misc_calls::ClickNth::scroll`].
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::api::base_case::BaseCase;
    /// # async fn demo(sb: &mut BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// sb.click_nth_visible_element("[type=checkbox]", 5).await?; // the fifth checkbox
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `number` is 0, since the
    /// count starts at 1, and [`ErrorKind::AssertionFailed`] if fewer
    /// than `number` visible elements match.
    pub fn click_nth_visible_element<'a>(
        &'a mut self,
        selector: impl Into<Selector>,
        number: usize,
    ) -> crate::api::misc_calls::ClickNth<'a> {
        crate::api::misc_calls::ClickNth::new(self, selector, number)
    }

    /// Presses the Up arrow key, as Python's
    /// `press_up_arrow(selector="body", times=1)` does. The keywords are
    /// [`crate::api::misc_calls::PressArrow::selector`] and [`crate::api::misc_calls::PressArrow::times`].
    pub fn press_up_arrow(&self) -> crate::api::misc_calls::PressArrow<'_> {
        crate::api::misc_calls::PressArrow::new(self, crate::api::misc_types::Arrow::Up)
    }

    /// Presses the Down arrow key; see
    /// [`press_up_arrow`](Self::press_up_arrow).
    pub fn press_down_arrow(&self) -> crate::api::misc_calls::PressArrow<'_> {
        crate::api::misc_calls::PressArrow::new(self, crate::api::misc_types::Arrow::Down)
    }

    /// Presses the Left arrow key; see
    /// [`press_up_arrow`](Self::press_up_arrow).
    pub fn press_left_arrow(&self) -> crate::api::misc_calls::PressArrow<'_> {
        crate::api::misc_calls::PressArrow::new(self, crate::api::misc_types::Arrow::Left)
    }

    /// Presses the Right arrow key; see
    /// [`press_up_arrow`](Self::press_up_arrow).
    pub fn press_right_arrow(&self) -> crate::api::misc_calls::PressArrow<'_> {
        crate::api::misc_calls::PressArrow::new(self, crate::api::misc_types::Arrow::Right)
    }

    /// Hovers over `hover_selector`, then double-clicks `click_selector`, which
    /// usually appears on the hover. Python's `hover_and_double_click(
    /// hover_selector, click_selector, hover_by, click_by, timeout=None)`; the
    /// keyword is [`crate::api::misc_calls::HoverAndClick::timeout`].
    pub fn hover_and_double_click<'a>(
        &'a mut self,
        hover_selector: impl Into<Selector>,
        click_selector: impl Into<Selector>,
    ) -> crate::api::misc_calls::HoverAndClick<'a> {
        crate::api::misc_calls::HoverAndClick::new(self, hover_selector, click_selector, crate::api::misc_types::HoverClick::Double)
    }

    /// Hovers over `hover_selector`, then JavaScript-clicks `click_selector`.
    /// Python's `hover_and_js_click(hover_selector, click_selector, hover_by,
    /// click_by, timeout=None)`; the keyword is [`crate::api::misc_calls::HoverAndClick::timeout`].
    pub fn hover_and_js_click<'a>(
        &'a mut self,
        hover_selector: impl Into<Selector>,
        click_selector: impl Into<Selector>,
    ) -> crate::api::misc_calls::HoverAndClick<'a> {
        crate::api::misc_calls::HoverAndClick::new(self, hover_selector, click_selector, crate::api::misc_types::HoverClick::Js)
    }

    /// Scrolls up by a percentage of the window's height (25 by default), as Python's
    /// `scroll_up(amount=25)` does; the keyword is [`crate::api::misc_calls::Scroll::amount`].
    pub fn scroll_up(&self) -> crate::api::misc_calls::Scroll<'_> {
        crate::api::misc_calls::Scroll::up(self)
    }

    /// Scrolls down by a percentage of the window's height (25 by default), as Python's
    /// `scroll_down(amount=25)` does; the keyword is [`crate::api::misc_calls::Scroll::amount`].
    pub fn scroll_down(&self) -> crate::api::misc_calls::Scroll<'_> {
        crate::api::misc_calls::Scroll::down(self)
    }

    /// Clicks `selector` at the offset `(x, y)` in pixels, as Python's
    /// `click_with_offset(selector, x, y, by, mark=None, timeout=None,
    /// center=None, scroll=True)` does: `(0, 0)` is the
    /// top-left corner of the element, or with [`crate::api::misc_calls::ClickWithOffset::center`] its
    /// centre. The other keywords are [`crate::api::misc_calls::ClickWithOffset::mark`],
    /// [`crate::api::misc_calls::ClickWithOffset::timeout`] and [`crate::api::misc_calls::ClickWithOffset::scroll`]. The offset
    /// may be fractional; it is rounded up to whole pixels. Waits for
    /// the element to be displayed.
    ///
    /// WebDriver measures an offset from the centre of the element. This
    /// method used to pass `(x, y)` to it as it was while its documentation said
    /// "from the top-left corner", so every click was off by half the element's
    /// size; it now converts, as Python does.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the element does not show
    /// up and the WebDriver error if the offset is outside the page.
    pub fn click_with_offset<'a>(
        &'a mut self,
        selector: impl Into<Selector>,
        x: impl Into<f64>,
        y: impl Into<f64>,
    ) -> crate::api::misc_calls::ClickWithOffset<'a> {
        crate::api::misc_calls::ClickWithOffset::single(self, selector, (x.into(), y.into()))
    }

    /// Double-clicks `selector` at the offset `(x, y)`; see
    /// [`click_with_offset`](Self::click_with_offset) for what `(0, 0)` is.
    pub fn double_click_with_offset<'a>(
        &'a mut self,
        selector: impl Into<Selector>,
        x: impl Into<f64>,
        y: impl Into<f64>,
    ) -> crate::api::misc_calls::ClickWithOffset<'a> {
        crate::api::misc_calls::ClickWithOffset::double(self, selector, (x.into(), y.into()))
    }

    /// Drags the element `selector` picks by `x` pixels right and `y` pixels
    /// down, as Python's `drag_and_drop_with_offset(selector, x, y, by,
    /// timeout=None)` does. The keyword is [`crate::api::misc_calls::DragByOffset::timeout`]. Waits for
    /// the element to be visible.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the element does not show
    /// up and the WebDriver error if the drag fails.
    pub fn drag_and_drop_with_offset<'a>(
        &'a mut self,
        selector: impl Into<Selector>,
        x: i64,
        y: i64,
    ) -> crate::api::misc_calls::DragByOffset<'a> {
        crate::api::misc_calls::DragByOffset::new(self, selector, x, y)
    }

    /// Waits for the element `css` to be displayed, for up to the default
    /// timeout ([`set_timeout`](Self::set_timeout)) or the
    /// [`timeout`](crate::api::misc_calls::WaitForElement::timeout) of the call, as Python's
    /// `wait_for_element(selector, by, timeout=None)` does. The
    /// same as [`wait_for_element_visible`](Self::wait_for_element_visible), as
    /// in Python, where `wait_for_element` is its alias; use
    /// [`wait_for_element_present`](Self::wait_for_element_present) for an
    /// element that only has to be in the DOM.
    pub fn wait_for_element<'a>(
        &'a self,
        css: impl Into<Selector>,
    ) -> crate::api::misc_calls::WaitForElement<'a> {
        crate::api::misc_calls::WaitForElement::new(self, css)
    }

    /// Waits for the element `selector` picks to have the attribute `attribute`,
    /// as Python's `wait_for_attribute(selector, attribute, value=None, by,
    /// timeout=None)` does. The keywords are [`crate::api::misc_calls::WaitForAttribute::value`] (the
    /// value it must have; without one the attribute only has to exist) and
    /// [`crate::api::misc_calls::WaitForAttribute::timeout`] (default: the case's timeout).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] naming the attribute and the
    /// selector if it is still absent after the timeout.
    pub fn wait_for_attribute<'a>(
        &'a self,
        selector: impl Into<Selector>,
        attribute: &'a str,
    ) -> crate::api::misc_calls::WaitForAttribute<'a> {
        crate::api::misc_calls::WaitForAttribute::present(self, selector, attribute)
    }

    /// Waits until the element `selector` picks no longer has the attribute
    /// `attribute` (with the value [`crate::api::misc_calls::WaitForAttribute::value`] names, if one is
    /// given), as Python's `wait_for_attribute_not_present(selector, attribute,
    /// value=None, by, timeout=None)` does. The keywords are those of
    /// [`wait_for_attribute`](Self::wait_for_attribute).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] naming the attribute and the
    /// selector if it is still present after the timeout.
    pub fn wait_for_attribute_not_present<'a>(
        &'a self,
        selector: impl Into<Selector>,
        attribute: &'a str,
    ) -> crate::api::misc_calls::WaitForAttribute<'a> {
        crate::api::misc_calls::WaitForAttribute::absent(self, selector, attribute)
    }

    /// Opens a new browser tab and switches to it, as Python's
    /// `open_new_window(switch_to=True)` does; the keyword is
    /// [`crate::api::misc_calls::OpenNewTab::switch_to`]. Opening a window you do not switch to leaves
    /// it without the plugin hooks described below until you switch to it and
    /// call `apply_plugins_to_window` (feature `plugins`).
    ///
    /// With browser plugins (feature `plugins`), the new window gets their
    /// packages and `on_page_created`, as the first window did.
    pub fn open_new_window(&mut self) -> crate::api::misc_calls::OpenNewTab<'_> {
        crate::api::misc_calls::OpenNewTab::new(self)
    }

    /// Opens a new browser tab; the same call as
    /// [`open_new_window`](Self::open_new_window), as in Python.
    pub fn open_new_tab(&mut self) -> crate::api::misc_calls::OpenNewTab<'_> {
        crate::api::misc_calls::OpenNewTab::new(self)
    }

    /// Adds a cookie, as Python's `add_cookie(cookie_dict, expiry=False)` does.
    /// A cookie that [`cookies`](Self::cookies) returned goes in with its expiry
    /// dropped, so it lasts for the browser session, unless [`CookieExpiry::Saved`] is given.
    /// The W3C cookie object of Python reads as a [`Cookie`] with
    /// `seleniumbase_rs::json::from_value`. The keyword is [`crate::api::misc_calls::AddCookie::expiry`]; see
    /// [`AddCookie`](crate::api::misc_calls::AddCookie) for what the call does to the cookie before it goes in.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::api::base_case::BaseCase;
    /// # async fn demo(sb: &BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let cookie = seleniumbase_rs::Cookie::new("session", "abc123").http_only(true);
    /// sb.add_cookie(&cookie).await?;
    /// sb.add_cookie(&cookie).expiry(true).await?; // expires in a day
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if the cookie has a domain and the page's
    /// address cannot be read to move it to, and the browser's error if it
    /// refuses the cookie.
    pub fn add_cookie<'a>(&'a self, cookie: &'a Cookie) -> crate::api::misc_calls::AddCookie<'a> {
        crate::api::misc_calls::AddCookie::new(self, cookie)
    }

    /// The options of a `<select>` element, each as its text, as Python's
    /// `select_options(dropdown_selector, attribute="text", by,
    /// timeout=None)` gives them.
    ///
    /// The keywords are [`attribute`](crate::api::misc_calls::GetSelectOptions::attribute) (`"text"` by
    /// default, or `"value"` or `"index"`, which are read the way
    /// [`attribute`](Self::attribute) reads them) and
    /// [`timeout`](crate::api::misc_calls::GetSelectOptions::timeout). Python's `attribute=None`, which
    /// gives the option elements, has no equal here.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] for any other attribute, and
    /// an error if the element is missing or is not a `<select>`.
    pub fn select_options<'a>(
        &'a mut self,
        css: impl Into<Selector>,
    ) -> crate::api::misc_calls::GetSelectOptions<'a> {
        crate::api::misc_calls::GetSelectOptions::new(self, css)
    }

    /// Fetches `file_url` with the browser's user agent and saves the body in the
    /// downloads folder (`./downloaded_files`), under the last part of the URL's
    /// path, as Python's `download_file(file_url, destination_folder=None)` does.
    /// Returns the path of the file. The keyword is
    /// [`crate::api::misc_calls::DownloadFile::destination_folder`].
    ///
    /// This is a plain HTTP request that sends no cookies of the page. To have
    /// the browser itself download a file, use
    /// [`download_file_in_browser`](Self::download_file_in_browser).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::api::base_case::BaseCase;
    /// # async fn demo(sb: &BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let path = sb.download_file("https://example.com/report.csv").await?;
    /// let copy = sb
    ///     .download_file("https://example.com/report.csv")
    ///     .destination_folder("out")
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Network`] if the request fails or the answer
    /// is not a success status, and an error if the file name is not a plain one
    /// or the file cannot be written.
    pub fn download_file<'a>(&'a self, file_url: &'a str) -> crate::api::misc_calls::DownloadFile<'a> {
        crate::api::misc_calls::DownloadFile::new(self, file_url)
    }

    /// Fetches `file_url` and saves it as `new_file_name`, as Python's
    /// `save_file_as(file_url, new_file_name, destination_folder=None)` does:
    /// [`download_file`](Self::download_file) under a name of your choosing.
    /// Returns the path of the file. The keyword is
    /// [`crate::api::misc_calls::SaveFileAs::destination_folder`].
    ///
    /// `new_file_name` must be a plain file name, as for [`Self::save_screenshot`].
    pub fn save_file_as<'a>(
        &'a self,
        file_url: &'a str,
        new_file_name: &'a str,
    ) -> crate::api::misc_calls::SaveFileAs<'a> {
        crate::api::misc_calls::SaveFileAs::new(self, file_url, new_file_name)
    }
}


impl crate::api::misc_calls::MiscHost for BaseCase {
    fn run_hover_and_click<'a>(
        &'a mut self,
        hover_selector: Selector,
        click_selector: Selector,
        kind: crate::api::misc_types::HoverClick,
        timeout: Option<Duration>,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move {
            Self::run_hover_and_click(self, &hover_selector, &click_selector, kind, timeout).await
        })
    }

    fn run_click_nth<'a>(
        &'a mut self,
        selector: Selector,
        number: usize,
        timeout: Option<Duration>,
        scroll: bool,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move { Self::run_click_nth(self, &selector, number, timeout, scroll).await })
    }

    fn run_press_arrow<'a>(
        &'a self,
        arrow: crate::api::misc_types::Arrow,
        selector: Selector,
        times: u32,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move { Self::run_press_arrow(self, arrow, &selector, times).await })
    }

    fn run_scroll(&self, up: bool, amount: f64) -> crate::api::call::CallFuture<'_, ()> {
        Box::pin(async move { Self::run_scroll(self, up, amount).await })
    }

    fn run_drag_by_offset<'a>(
        &'a mut self,
        selector: Selector,
        x: i64,
        y: i64,
        timeout: Option<Duration>,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move { Self::run_drag_by_offset(self, &selector, x, y, timeout).await })
    }

    fn run_wait_for_attribute<'a>(
        &'a self,
        selector: Selector,
        attribute: &'a str,
        value: Option<&'a str>,
        timeout: Option<Duration>,
        absent: bool,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move {
            Self::run_wait_for_attribute(self, &selector, attribute, value, timeout, absent).await
        })
    }

    fn run_wait_for_element<'a>(
        &'a self,
        selector: Selector,
        timeout: Option<Duration>,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move { Self::run_wait_for_element(self, &selector, timeout).await })
    }

    fn run_get_select_options<'a>(
        &'a mut self,
        selector: Selector,
        attribute: &'a str,
        timeout: Option<Duration>,
    ) -> crate::api::call::CallFuture<'a, Vec<String>> {
        Box::pin(async move {
            Self::run_get_select_options(self, &selector, attribute, timeout).await
        })
    }

    fn run_click_with_offset<'a>(
        &'a mut self,
        selector: Selector,
        offset: (f64, f64),
        double: bool,
        options: crate::api::misc_types::OffsetOptions,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move {
            Self::run_click_with_offset(self, &selector, offset, double, options).await
        })
    }

    fn run_open_new_window(&mut self, switch_to: bool) -> crate::api::call::CallFuture<'_, ()> {
        Box::pin(async move { Self::run_open_new_window(self, switch_to).await })
    }

    fn run_add_cookie<'a>(
        &'a self,
        cookie: &'a Cookie,
        expiry: CookieExpiry,
    ) -> crate::api::call::CallFuture<'a, ()> {
        Box::pin(async move { Self::run_add_cookie(self, cookie, expiry).await })
    }

    fn run_download<'a>(
        &'a self,
        file_url: &'a str,
        new_name: Option<&'a str>,
        folder: Option<PathBuf>,
    ) -> crate::api::call::CallFuture<'a, PathBuf> {
        Box::pin(async move { Self::run_download(self, file_url, new_name, folder.as_deref()).await })
    }
}
