//! Parsing recorded `(name, target, value)` wire triples into typed [`RecordedCommand`] values.

use super::model::{CommandError, RecordedCommand};
use super::parts::canonical_name;

/// The three pieces of a recorded action, with the name it is known by, and
/// the checks the fields of a variant need.
struct Wire<'a> {
    action: &'a str,
    target: Option<&'a str>,
    value: Option<&'a str>,
}

impl Wire<'_> {
    fn target(&self) -> Result<String, CommandError> {
        self.target
            .map(str::to_owned)
            .ok_or_else(|| CommandError::MissingTarget {
                action: self.action.to_owned(),
            })
    }

    fn value(&self) -> Result<String, CommandError> {
        self.value
            .map(str::to_owned)
            .ok_or_else(|| CommandError::MissingValue {
                action: self.action.to_owned(),
            })
    }

    /// `(name, content)` of a value `name=content`, as written.
    fn pair(&self) -> Result<(String, String), CommandError> {
        let value = self.value.ok_or_else(|| CommandError::MissingValue {
            action: self.action.to_owned(),
        })?;
        let (name, content) =
            value
                .split_once('=')
                .ok_or_else(|| CommandError::NotNameContent {
                    action: self.action.to_owned(),
                    value: value.to_owned(),
                })?;
        Ok((name.to_owned(), content.to_owned()))
    }

    /// A whole number read from recorded text.
    fn whole<T>(&self, what: &'static str, text: &str) -> Result<T, CommandError>
    where
        T: std::str::FromStr,
        T::Err: std::fmt::Display,
    {
        text.trim().parse::<T>().map_err(|error| {
            tracing::debug!(
                %error,
                action = self.action,
                what,
                text,
                "failed to parse recorded whole number"
            );
            CommandError::NotWholeNumber {
                action: self.action.to_owned(),
                what,
                text: text.to_owned(),
            }
        })
    }

    /// `(width, height)` of a target `width,height`.
    fn size(&self) -> Result<(u32, u32), CommandError> {
        let size = self.target.ok_or_else(|| CommandError::MissingTarget {
            action: self.action.to_owned(),
        })?;
        let (width, height) = size
            .split_once(',')
            .ok_or_else(|| CommandError::NotWidthHeight {
                action: self.action.to_owned(),
                target: size.to_owned(),
            })?;
        Ok((self.whole("width", width)?, self.whole("height", height)?))
    }

    /// `(selector, x, y, center)` of a value `x, y` or `x, y, center`.
    fn offset(&self) -> Result<(String, i64, i64, bool), CommandError> {
        let value = self.value.ok_or_else(|| CommandError::MissingValue {
            action: self.action.to_owned(),
        })?;
        let wrong = || CommandError::NotOffset {
            action: self.action.to_owned(),
            value: value.to_owned(),
        };
        let mut parts = value.split(',');
        let (Some(x), Some(y)) = (parts.next(), parts.next()) else {
            return Err(wrong());
        };
        let center = match parts.next().map(str::trim) {
            None => false,
            Some("center") => true,
            Some(_) => return Err(wrong()),
        };
        if parts.next().is_some() {
            return Err(wrong());
        }
        let selector = self.target()?;
        Ok((
            selector,
            self.whole("x offset", x)?,
            self.whole("y offset", y)?,
            center,
        ))
    }

    /// The pause of a `sleep`, in seconds.
    fn seconds(&self) -> Result<f64, CommandError> {
        let text = self.value.ok_or_else(|| CommandError::MissingValue {
            action: self.action.to_owned(),
        })?;
        text.trim()
            .parse::<f64>()
            .ok()
            .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
            .ok_or_else(|| CommandError::NotSeconds {
                action: self.action.to_owned(),
                text: text.to_owned(),
            })
    }
}

impl RecordedCommand {
    fn parse_zero_arg(action: &str) -> Option<Self> {
        Some(match action {
            "switch_to_default_content" => RecordedCommand::SwitchToDefaultContent,
            "switch_to_parent_frame" => RecordedCommand::SwitchToParentFrame,
            "wait_for_ready_state_complete" => RecordedCommand::WaitForReadyStateComplete,
            "maximize_window" => RecordedCommand::MaximizeWindow,
            "switch_to_new_window" => RecordedCommand::SwitchToNewWindow,
            "switch_to_newest_window" => RecordedCommand::SwitchToNewestWindow,
            "switch_to_default_window" => RecordedCommand::SwitchToDefaultWindow,
            "go_back" => RecordedCommand::GoBack,
            "go_forward" => RecordedCommand::GoForward,
            "refresh" => RecordedCommand::Refresh,
            "delete_all_cookies" => RecordedCommand::DeleteAllCookies,
            "scroll_to_bottom" => RecordedCommand::ScrollToBottom,
            "scroll_to_top" => RecordedCommand::ScrollToTop,
            "wait_for_and_accept_alert" => RecordedCommand::WaitForAndAcceptAlert,
            "wait_for_and_dismiss_alert" => RecordedCommand::WaitForAndDismissAlert,
            "accept_alert" => RecordedCommand::AcceptAlert,
            "dismiss_alert" => RecordedCommand::DismissAlert,
            "clear_local_storage" => RecordedCommand::ClearLocalStorage,
            "close_window" => RecordedCommand::CloseWindow,
            "open_new_window" => RecordedCommand::OpenNewWindow,
            "set_content_to_default" => RecordedCommand::SetContentToDefault,
            "set_content_to_parent" => RecordedCommand::SetContentToParent,
            "save_screenshot_to_logs" => RecordedCommand::SaveScreenshotToLogs,
            "save_page_source_to_logs" => RecordedCommand::SavePageSourceToLogs,
            "show_file_choosers" => RecordedCommand::ShowFileChoosers,
            "process_deferred_asserts" => RecordedCommand::ProcessDeferredAsserts,
            "activate_demo_mode" => RecordedCommand::ActivateDemoMode,
            "deactivate_demo_mode" => RecordedCommand::DeactivateDemoMode,
            "clear_session_storage" => RecordedCommand::ClearSessionStorage,
            "save_as_pdf_to_logs" => RecordedCommand::SaveAsPdfToLogs,
            _ => return None,
        })
    }

    #[expect(
        clippy::too_many_lines,
        reason = "single-target dispatch table stays clearest as one match"
    )]
    fn parse_target_only(w: &Wire<'_>) -> Result<Option<RecordedCommand>, CommandError> {
        Ok(Some(match w.action {
            "open" => {
                let url = w.target()?;
                RecordedCommand::Open { url }
            }
            "goto" => {
                let url = w.target()?;
                RecordedCommand::Goto { url }
            }
            "goto_if_not_url" => {
                let url = w.target()?;
                RecordedCommand::GotoIfNotUrl { url }
            }
            "click" => {
                let selector = w.target()?;
                RecordedCommand::Click { selector }
            }
            "clear" => {
                let selector = w.target()?;
                RecordedCommand::Clear { selector }
            }
            "click_link_text" => {
                let link_text = w.target()?;
                RecordedCommand::ClickLinkText { link_text }
            }
            "click_link" => {
                let link_text = w.target()?;
                RecordedCommand::ClickLink { link_text }
            }
            "click_partial_link" => {
                let link_text = w.target()?;
                RecordedCommand::ClickPartialLink { link_text }
            }
            "click_partial_link_text" => {
                let link_text = w.target()?;
                RecordedCommand::ClickPartialLinkText { link_text }
            }
            "submit" => {
                let selector = w.target()?;
                RecordedCommand::Submit { selector }
            }
            "hover" => {
                let selector = w.target()?;
                RecordedCommand::Hover { selector }
            }
            "select_all" => {
                let selector = w.target()?;
                RecordedCommand::SelectAll { selector }
            }
            "unselect_all" => {
                let selector = w.target()?;
                RecordedCommand::UnselectAll { selector }
            }
            "switch_to_frame" => {
                let frame = w.target()?;
                RecordedCommand::SwitchToFrame { frame }
            }
            "cdp_click" => {
                let selector = w.target()?;
                RecordedCommand::CdpClick { selector }
            }
            "wait_for_element_visible" => {
                let selector = w.target()?;
                RecordedCommand::WaitForElementVisible { selector }
            }
            "wait_for_element_absent" => {
                let selector = w.target()?;
                RecordedCommand::WaitForElementAbsent { selector }
            }
            "wait_for_element_not_visible" => {
                let selector = w.target()?;
                RecordedCommand::WaitForElementNotVisible { selector }
            }
            "wait_for_element_present" => {
                let selector = w.target()?;
                RecordedCommand::WaitForElementPresent { selector }
            }
            "wait_for_element_clickable" => {
                let selector = w.target()?;
                RecordedCommand::WaitForElementClickable { selector }
            }
            "assert_title" => {
                let title = w.target()?;
                RecordedCommand::AssertTitle { title }
            }
            "assert_title_contains" => {
                let title = w.target()?;
                RecordedCommand::AssertTitleContains { title }
            }
            "assert_link_text" => {
                let link_text = w.target()?;
                RecordedCommand::AssertLinkText { link_text }
            }
            "switch_to_window" => {
                let window = w.target()?;
                RecordedCommand::SwitchToWindow { window }
            }
            "delete_cookie" => {
                let name = w.target()?;
                RecordedCommand::DeleteCookie { name }
            }
            "double_click" => {
                let selector = w.target()?;
                RecordedCommand::DoubleClick { selector }
            }
            "context_click" => {
                let selector = w.target()?;
                RecordedCommand::ContextClick { selector }
            }
            "scroll_to" => {
                let selector = w.target()?;
                RecordedCommand::ScrollTo { selector }
            }
            "scroll_into_view" => {
                let selector = w.target()?;
                RecordedCommand::ScrollIntoView { selector }
            }
            "smooth_scroll_to" => {
                let selector = w.target()?;
                RecordedCommand::SmoothScrollTo { selector }
            }
            "slow_scroll_to" => {
                let selector = w.target()?;
                RecordedCommand::SlowScrollTo { selector }
            }
            "check_if_unchecked" => {
                let selector = w.target()?;
                RecordedCommand::CheckIfUnchecked { selector }
            }
            "uncheck_if_checked" => {
                let selector = w.target()?;
                RecordedCommand::UncheckIfChecked { selector }
            }
            "js_click" => {
                let selector = w.target()?;
                RecordedCommand::JsClick { selector }
            }
            "js_click_if_present" => {
                let selector = w.target()?;
                RecordedCommand::JsClickIfPresent { selector }
            }
            "js_click_all" => {
                let selector = w.target()?;
                RecordedCommand::JsClickAll { selector }
            }
            "jquery_click" => {
                let selector = w.target()?;
                RecordedCommand::JqueryClick { selector }
            }
            "jquery_click_all" => {
                let selector = w.target()?;
                RecordedCommand::JqueryClickAll { selector }
            }
            "type_alert_text" => {
                let text = w.target()?;
                RecordedCommand::TypeAlertText { text }
            }
            "remove_local_storage_item" => {
                let key = w.target()?;
                RecordedCommand::RemoveLocalStorageItem { key }
            }
            "highlight_click" => {
                let selector = w.target()?;
                RecordedCommand::HighlightClick { selector }
            }
            "click_visible_elements" => {
                let selector = w.target()?;
                RecordedCommand::ClickVisibleElements { selector }
            }
            "find_element" => {
                let selector = w.target()?;
                RecordedCommand::FindElement { selector }
            }
            "find_elements" => {
                let selector = w.target()?;
                RecordedCommand::FindElements { selector }
            }
            "slow_click" => {
                let selector = w.target()?;
                RecordedCommand::SlowClick { selector }
            }
            "human_click" => {
                let selector = w.target()?;
                RecordedCommand::HumanClick { selector }
            }
            "uc_click" => {
                let selector = w.target()?;
                RecordedCommand::UcClick { selector }
            }
            "click_xpath" => {
                let xpath = w.target()?;
                RecordedCommand::ClickXpath { xpath }
            }
            "highlight" => {
                let selector = w.target()?;
                RecordedCommand::Highlight { selector }
            }
            "set_content_to_frame" => {
                let frame = w.target()?;
                RecordedCommand::SetContentToFrame { frame }
            }
            "wait_for_element" => {
                let selector = w.target()?;
                RecordedCommand::WaitForElement { selector }
            }
            "assert_element" => {
                let selector = w.target()?;
                RecordedCommand::AssertElement { selector }
            }
            "assert_element_present" => {
                let selector = w.target()?;
                RecordedCommand::AssertElementPresent { selector }
            }
            "assert_element_not_visible" => {
                let selector = w.target()?;
                RecordedCommand::AssertElementNotVisible { selector }
            }
            "assert_non_empty_text" => {
                let selector = w.target()?;
                RecordedCommand::AssertNonEmptyText { selector }
            }
            "deferred_assert_element" => {
                let selector = w.target()?;
                RecordedCommand::DeferredAssertElement { selector }
            }
            "deferred_assert_element_present" => {
                let selector = w.target()?;
                RecordedCommand::DeferredAssertElementPresent { selector }
            }
            "deferred_assert_non_empty_text" => {
                let selector = w.target()?;
                RecordedCommand::DeferredAssertNonEmptyText { selector }
            }
            "assert_url" => {
                let url = w.target()?;
                RecordedCommand::AssertUrl { url }
            }
            "assert_url_contains" => {
                let url = w.target()?;
                RecordedCommand::AssertUrlContains { url }
            }
            "assert_downloaded_file" => {
                let name = w.target()?;
                RecordedCommand::AssertDownloadedFile { name }
            }
            _ => return Ok(None),
        }))
    }

    fn parse_target_value(w: &Wire<'_>) -> Result<Option<RecordedCommand>, CommandError> {
        Ok(Some(match w.action {
            "type_text" => {
                let (selector, text) = (w.target()?, w.value()?);
                RecordedCommand::TypeText { selector, text }
            }
            "select_option_by_text" => {
                let (selector, text) = (w.target()?, w.value()?);
                RecordedCommand::SelectOptionByText { selector, text }
            }
            "select_option_by_value" => {
                let (selector, value) = (w.target()?, w.value()?);
                RecordedCommand::SelectOptionByValue { selector, value }
            }
            "drag_and_drop" => {
                let (source, destination) = (w.target()?, w.value()?);
                RecordedCommand::DragAndDrop {
                    source,
                    destination,
                }
            }
            "add_cookie" => {
                let (name, value) = (w.target()?, w.value()?);
                RecordedCommand::AddCookie { name, value }
            }
            "add_text" => {
                let (selector, text) = (w.target()?, w.value()?);
                RecordedCommand::AddText { selector, text }
            }
            "send_keys" => {
                let (selector, keys) = (w.target()?, w.value()?);
                RecordedCommand::SendKeys { selector, keys }
            }
            "js_type" => {
                let (selector, text) = (w.target()?, w.value()?);
                RecordedCommand::JsType { selector, text }
            }
            "js_update_text" => {
                let (selector, text) = (w.target()?, w.value()?);
                RecordedCommand::JsUpdateText { selector, text }
            }
            "jquery_type" => {
                let (selector, text) = (w.target()?, w.value()?);
                RecordedCommand::JqueryType { selector, text }
            }
            "jquery_update_text" => {
                let (selector, text) = (w.target()?, w.value()?);
                RecordedCommand::JqueryUpdateText { selector, text }
            }
            "remove_attribute" => {
                let (selector, attribute) = (w.target()?, w.value()?);
                RecordedCommand::RemoveAttribute {
                    selector,
                    attribute,
                }
            }
            "choose_file" => {
                let (selector, path) = (w.target()?, w.value()?);
                RecordedCommand::ChooseFile { selector, path }
            }
            "set_local_storage_item" => {
                let (key, value) = (w.target()?, w.value()?);
                RecordedCommand::SetLocalStorageItem { key, value }
            }
            "human_type" => {
                let (selector, text) = (w.target()?, w.value()?);
                RecordedCommand::HumanType { selector, text }
            }
            "uc_type" => {
                let (selector, text) = (w.target()?, w.value()?);
                RecordedCommand::UcType { selector, text }
            }
            "update_text" => {
                let (selector, text) = (w.target()?, w.value()?);
                RecordedCommand::UpdateText { selector, text }
            }
            "press_keys" => {
                let (selector, keys) = (w.target()?, w.value()?);
                RecordedCommand::PressKeys { selector, keys }
            }
            "enter_mfa_code" => {
                let (selector, code) = (w.target()?, w.value()?);
                RecordedCommand::EnterMfaCode { selector, code }
            }
            "hover_and_click" => {
                let (hover_selector, click_selector) = (w.target()?, w.value()?);
                RecordedCommand::HoverAndClick {
                    hover_selector,
                    click_selector,
                }
            }
            "set_value" => {
                let (selector, value) = (w.target()?, w.value()?);
                RecordedCommand::SetValue { selector, value }
            }
            _ => return Ok(None),
        }))
    }

    fn parse_value_target(w: &Wire<'_>) -> Result<Option<RecordedCommand>, CommandError> {
        Ok(Some(match w.action {
            "assert_text" => {
                let (text, selector) = (w.value()?, w.target()?);
                RecordedCommand::AssertText { text, selector }
            }
            "assert_text_visible" => {
                let (text, selector) = (w.value()?, w.target()?);
                RecordedCommand::AssertTextVisible { text, selector }
            }
            "assert_text_not_visible" => {
                let (text, selector) = (w.value()?, w.target()?);
                RecordedCommand::AssertTextNotVisible { text, selector }
            }
            "assert_exact_text" => {
                let (text, selector) = (w.value()?, w.target()?);
                RecordedCommand::AssertExactText { text, selector }
            }
            "deferred_assert_text" => {
                let (text, selector) = (w.value()?, w.target()?);
                RecordedCommand::DeferredAssertText { text, selector }
            }
            "deferred_assert_exact_text" => {
                let (text, selector) = (w.value()?, w.target()?);
                RecordedCommand::DeferredAssertExactText { text, selector }
            }
            "assert_exact_text_not_visible" => {
                let (text, selector) = (w.value()?, w.target()?);
                RecordedCommand::AssertExactTextNotVisible { text, selector }
            }
            _ => return Ok(None),
        }))
    }
}

impl RecordedCommand {
    /// The command that a recorded `name`, `target` and `value` stand for: the
    /// form of a saved recording, of the page script and of Python's recorder.
    ///
    /// A name this crate does not know is [`Unknown`](Self::Unknown); a known
    /// name whose arguments are missing or cannot be read is
    /// [`Malformed`](Self::Malformed). Neither is an error here: a recording
    /// that holds one still loads, and what it cannot do is said when it is
    /// written or replayed. An argument that the action does not use is
    /// dropped.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::api::recorder::RecordedCommand;
    ///
    /// let typed = RecordedCommand::from_parts("type_text", Some("#q"), Some("rust"));
    /// assert_eq!(
    ///     typed,
    ///     RecordedCommand::TypeText { selector: "#q".to_owned(), text: "rust".to_owned() }
    /// );
    /// assert!(matches!(
    ///     RecordedCommand::from_parts("levitate", Some("#q"), None),
    ///     RecordedCommand::Unknown { .. }
    /// ));
    /// assert!(matches!(
    ///     RecordedCommand::from_parts("click", None, None),
    ///     RecordedCommand::Malformed { .. }
    /// ));
    /// ```
    #[must_use]
    pub fn from_parts(name: &str, target: Option<&str>, value: Option<&str>) -> Self {
        match Self::parse(name, target, value) {
            Ok(Some(command)) => command,
            Ok(None) => Self::Unknown {
                name: name.to_owned(),
                target: target.map(str::to_owned),
                value: value.map(str::to_owned),
            },
            Err(error) => Self::Malformed {
                name: name.to_owned(),
                target: target.map(str::to_owned),
                value: value.map(str::to_owned),
                error,
            },
        }
    }

    /// The command of a known action, `None` for a name this crate does not
    /// know.
    fn parse(
        name: &str,
        target: Option<&str>,
        value: Option<&str>,
    ) -> Result<Option<Self>, CommandError> {
        let action = canonical_name(name);
        if let Some(command) = Self::parse_zero_arg(action) {
            return Ok(Some(command));
        }
        let w = Wire {
            action,
            target,
            value,
        };
        if let Some(command) = Self::parse_target_only(&w)? {
            return Ok(Some(command));
        }
        if let Some(command) = Self::parse_target_value(&w)? {
            return Ok(Some(command));
        }
        if let Some(command) = Self::parse_value_target(&w)? {
            return Ok(Some(command));
        }
        Self::parse_special(&w, target, value)
    }

    /// Parses recorded commands with numeric, compound, or optional arguments.
    fn parse_special(
        w: &Wire<'_>,
        target: Option<&str>,
        value: Option<&str>,
    ) -> Result<Option<Self>, CommandError> {
        Ok(Some(match w.action {
            "select_option_by_index" => {
                let selector = w.target()?;
                let index = w.whole("index", &w.value()?)?;
                Self::SelectOptionByIndex { selector, index }
            }
            "assert_attribute" => {
                // The Gherkin step takes an attribute with no content; the
                // generators of Rust say that the value is not name=content.
                let value = w.value()?;
                let (attribute, content) = match value.split_once('=') {
                    Some((attribute, content)) => (attribute.to_owned(), Some(content.to_owned())),
                    None => (value, None),
                };
                Self::AssertAttribute {
                    selector: w.target()?,
                    attribute,
                    content,
                }
            }
            "set_window_size" => {
                let (width, height) = w.size()?;
                Self::SetWindowSize { width, height }
            }
            "click_with_offset" => {
                let (selector, x, y, center) = w.offset()?;
                Self::ClickWithOffset {
                    selector,
                    x,
                    y,
                    center,
                }
            }
            "double_click_with_offset" => {
                let (selector, x, y, center) = w.offset()?;
                Self::DoubleClickWithOffset {
                    selector,
                    x,
                    y,
                    center,
                }
            }
            "set_attribute" => {
                let (attribute, value) = w.pair()?;
                Self::SetAttribute {
                    selector: w.target()?,
                    attribute,
                    value,
                }
            }
            "set_attributes" => {
                let (attribute, value) = w.pair()?;
                Self::SetAttributes {
                    selector: w.target()?,
                    attribute,
                    value,
                }
            }
            "sleep" => Self::Sleep {
                seconds: w.seconds()?,
            },
            "save_screenshot" => Self::SaveScreenshot {
                name: w.target()?,
                folder: value.map(str::to_owned),
            },
            "open_new_tab" => Self::OpenNewTab {
                url: target.map(str::to_owned),
            },
            "captcha" => Self::Captcha {
                provider: target.map(str::to_owned),
            },
            "drag_and_drop_with_offset" => Self::DragAndDropWithOffset {
                selector: w.target()?,
                offset: value.map(str::to_owned),
            },
            "download_file" => Self::DownloadFile {
                url: w.target()?,
                destination: value.map(str::to_owned),
            },
            "save_screenshot_to_folder" => Self::SaveScreenshotToFolder {
                name: w.target()?,
                folder: value.map(str::to_owned),
            },
            _ => return Ok(None),
        }))
    }
}
