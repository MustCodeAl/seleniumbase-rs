//! Canonical command names, legacy aliases, and decomposition back into `(target, value)` parts.

use std::fmt;

use super::model::RecordedCommand;

/// The names that the generators and the replay know an action by, with the
/// older names that mean the same ([`ALIASES`]); the actions with no call
/// (`captcha`, `drag_and_drop_with_offset`, `download_file`,
/// `save_as_pdf_to_logs`, `save_screenshot_to_folder`) are not here.
pub(crate) const CALLABLE_NAMES: &[&str] = &[
    "open",
    "goto_if_not_url",
    "click",
    "type_text",
    "clear",
    "click_link_text",
    "click_link",
    "click_partial_link",
    "click_partial_link_text",
    "submit",
    "hover",
    "select_option_by_text",
    "select_option_by_value",
    "select_option_by_index",
    "select_all",
    "unselect_all",
    "switch_to_frame",
    "switch_to_default_content",
    "switch_to_parent_frame",
    "drag_and_drop",
    "cdp_click",
    "wait_for_element_visible",
    "wait_for_element_absent",
    "wait_for_element_not_visible",
    "wait_for_element_present",
    "wait_for_element_clickable",
    "wait_for_ready_state_complete",
    "assert_text",
    "assert_text_visible",
    "assert_text_not_visible",
    "assert_exact_text",
    "assert_attribute",
    "assert_title",
    "assert_title_contains",
    "assert_link_text",
    "maximize_window",
    "set_window_size",
    "switch_to_window",
    "switch_to_new_window",
    "switch_to_newest_window",
    "switch_to_default_window",
    "go_back",
    "go_forward",
    "refresh",
    "delete_all_cookies",
    "delete_cookie",
    "add_cookie",
    "double_click",
    "context_click",
    "click_with_offset",
    "double_click_with_offset",
    "scroll_to",
    "scroll_to_bottom",
    "scroll_to_top",
    "scroll_into_view",
    "smooth_scroll_to",
    "slow_scroll_to",
    "check_if_unchecked",
    "uncheck_if_checked",
    "add_text",
    "send_keys",
    "js_click",
    "js_type",
    "js_update_text",
    "js_click_if_present",
    "js_click_all",
    "jquery_click",
    "jquery_click_all",
    "jquery_type",
    "jquery_update_text",
    "set_attribute",
    "remove_attribute",
    "choose_file",
    "wait_for_and_accept_alert",
    "wait_for_and_dismiss_alert",
    "accept_alert",
    "dismiss_alert",
    "type_alert_text",
    "clear_local_storage",
    "remove_local_storage_item",
    "set_local_storage_item",
    "close_window",
    "highlight_click",
    "open_new_window",
    "click_visible_elements",
    "find_element",
    "find_elements",
    "slow_click",
    "human_type",
    "human_click",
    "uc_click",
    "uc_type",
    "update_text",
    "sleep",
    "click_xpath",
    "goto",
    "highlight",
    "press_keys",
    "enter_mfa_code",
    "hover_and_click",
    "set_value",
    "set_content_to_frame",
    "set_content_to_default",
    "set_content_to_parent",
    "wait_for_element",
    "assert_element",
    "assert_element_present",
    "assert_element_not_visible",
    "assert_non_empty_text",
    "deferred_assert_element",
    "deferred_assert_element_present",
    "deferred_assert_non_empty_text",
    "deferred_assert_text",
    "deferred_assert_exact_text",
    "assert_exact_text_not_visible",
    "set_attributes",
    "assert_url",
    "assert_url_contains",
    "assert_downloaded_file",
    "save_screenshot",
    "save_screenshot_to_logs",
    "save_page_source_to_logs",
    "show_file_choosers",
    "process_deferred_asserts",
    "activate_demo_mode",
    "deactivate_demo_mode",
    "clear_session_storage",
    "open_new_tab",
];

/// Other names for an action: those older recordings use, and the name each
/// one stands for.
pub(crate) const ALIASES: &[(&str, &str)] = &[
    // `goto` is an action of its own (`BaseCase::goto`, what Python's recorder
    // writes).
    ("navigate", "open"),
    ("type", "type_text"),
    // Deprecated since 0.5.0; older recordings keep the name, and a generated
    // program must not call a deprecated method.
    ("cdp_click_element", "cdp_click"),
];

/// The name an action is known by: `recorded` itself unless it is one of the
/// [`ALIASES`].
pub(super) fn canonical_name(recorded: &str) -> &str {
    ALIASES
        .iter()
        .find(|(alias, _)| *alias == recorded)
        .map_or(recorded, |(_, canonical)| *canonical)
}

impl RecordedCommand {
    /// The name of the action in a saved recording: the snake case name of the
    /// `BaseCase` method. For a command that is [`Unknown`](Self::Unknown) or
    /// [`Malformed`](Self::Malformed) it is the name as it was recorded.
    #[must_use]
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per action reads best as one table"
    )]
    pub fn name(&self) -> &str {
        match self {
            Self::Open { .. } => "open",
            Self::Goto { .. } => "goto",
            Self::GotoIfNotUrl { .. } => "goto_if_not_url",
            Self::Click { .. } => "click",
            Self::TypeText { .. } => "type_text",
            Self::Clear { .. } => "clear",
            Self::ClickLinkText { .. } => "click_link_text",
            Self::ClickLink { .. } => "click_link",
            Self::ClickPartialLink { .. } => "click_partial_link",
            Self::ClickPartialLinkText { .. } => "click_partial_link_text",
            Self::Submit { .. } => "submit",
            Self::Hover { .. } => "hover",
            Self::SelectOptionByText { .. } => "select_option_by_text",
            Self::SelectOptionByValue { .. } => "select_option_by_value",
            Self::SelectOptionByIndex { .. } => "select_option_by_index",
            Self::SelectAll { .. } => "select_all",
            Self::UnselectAll { .. } => "unselect_all",
            Self::SwitchToFrame { .. } => "switch_to_frame",
            Self::SwitchToDefaultContent => "switch_to_default_content",
            Self::SwitchToParentFrame => "switch_to_parent_frame",
            Self::DragAndDrop { .. } => "drag_and_drop",
            Self::CdpClick { .. } => "cdp_click",
            Self::WaitForElementVisible { .. } => "wait_for_element_visible",
            Self::WaitForElementAbsent { .. } => "wait_for_element_absent",
            Self::WaitForElementNotVisible { .. } => "wait_for_element_not_visible",
            Self::WaitForElementPresent { .. } => "wait_for_element_present",
            Self::WaitForElementClickable { .. } => "wait_for_element_clickable",
            Self::WaitForReadyStateComplete => "wait_for_ready_state_complete",
            Self::AssertText { .. } => "assert_text",
            Self::AssertTextVisible { .. } => "assert_text_visible",
            Self::AssertTextNotVisible { .. } => "assert_text_not_visible",
            Self::AssertExactText { .. } => "assert_exact_text",
            Self::AssertAttribute { .. } => "assert_attribute",
            Self::AssertTitle { .. } => "assert_title",
            Self::AssertTitleContains { .. } => "assert_title_contains",
            Self::AssertLinkText { .. } => "assert_link_text",
            Self::MaximizeWindow => "maximize_window",
            Self::SetWindowSize { .. } => "set_window_size",
            Self::SwitchToWindow { .. } => "switch_to_window",
            Self::SwitchToNewWindow => "switch_to_new_window",
            Self::SwitchToNewestWindow => "switch_to_newest_window",
            Self::SwitchToDefaultWindow => "switch_to_default_window",
            Self::GoBack => "go_back",
            Self::GoForward => "go_forward",
            Self::Refresh => "refresh",
            Self::DeleteAllCookies => "delete_all_cookies",
            Self::DeleteCookie { .. } => "delete_cookie",
            Self::AddCookie { .. } => "add_cookie",
            Self::DoubleClick { .. } => "double_click",
            Self::ContextClick { .. } => "context_click",
            Self::ClickWithOffset { .. } => "click_with_offset",
            Self::DoubleClickWithOffset { .. } => "double_click_with_offset",
            Self::ScrollTo { .. } => "scroll_to",
            Self::ScrollToBottom => "scroll_to_bottom",
            Self::ScrollToTop => "scroll_to_top",
            Self::ScrollIntoView { .. } => "scroll_into_view",
            Self::SmoothScrollTo { .. } => "smooth_scroll_to",
            Self::SlowScrollTo { .. } => "slow_scroll_to",
            Self::CheckIfUnchecked { .. } => "check_if_unchecked",
            Self::UncheckIfChecked { .. } => "uncheck_if_checked",
            Self::AddText { .. } => "add_text",
            Self::SendKeys { .. } => "send_keys",
            Self::JsClick { .. } => "js_click",
            Self::JsType { .. } => "js_type",
            Self::JsUpdateText { .. } => "js_update_text",
            Self::JsClickIfPresent { .. } => "js_click_if_present",
            Self::JsClickAll { .. } => "js_click_all",
            Self::JqueryClick { .. } => "jquery_click",
            Self::JqueryClickAll { .. } => "jquery_click_all",
            Self::JqueryType { .. } => "jquery_type",
            Self::JqueryUpdateText { .. } => "jquery_update_text",
            Self::SetAttribute { .. } => "set_attribute",
            Self::RemoveAttribute { .. } => "remove_attribute",
            Self::ChooseFile { .. } => "choose_file",
            Self::WaitForAndAcceptAlert => "wait_for_and_accept_alert",
            Self::WaitForAndDismissAlert => "wait_for_and_dismiss_alert",
            Self::AcceptAlert => "accept_alert",
            Self::DismissAlert => "dismiss_alert",
            Self::TypeAlertText { .. } => "type_alert_text",
            Self::ClearLocalStorage => "clear_local_storage",
            Self::RemoveLocalStorageItem { .. } => "remove_local_storage_item",
            Self::SetLocalStorageItem { .. } => "set_local_storage_item",
            Self::CloseWindow => "close_window",
            Self::HighlightClick { .. } => "highlight_click",
            Self::OpenNewWindow => "open_new_window",
            Self::ClickVisibleElements { .. } => "click_visible_elements",
            Self::FindElement { .. } => "find_element",
            Self::FindElements { .. } => "find_elements",
            Self::SlowClick { .. } => "slow_click",
            Self::HumanType { .. } => "human_type",
            Self::HumanClick { .. } => "human_click",
            Self::UcClick { .. } => "uc_click",
            Self::UcType { .. } => "uc_type",
            Self::UpdateText { .. } => "update_text",
            Self::Sleep { .. } => "sleep",
            Self::ClickXpath { .. } => "click_xpath",
            Self::Highlight { .. } => "highlight",
            Self::PressKeys { .. } => "press_keys",
            Self::EnterMfaCode { .. } => "enter_mfa_code",
            Self::HoverAndClick { .. } => "hover_and_click",
            Self::SetValue { .. } => "set_value",
            Self::SetContentToFrame { .. } => "set_content_to_frame",
            Self::SetContentToDefault => "set_content_to_default",
            Self::SetContentToParent => "set_content_to_parent",
            Self::WaitForElement { .. } => "wait_for_element",
            Self::AssertElement { .. } => "assert_element",
            Self::AssertElementPresent { .. } => "assert_element_present",
            Self::AssertElementNotVisible { .. } => "assert_element_not_visible",
            Self::AssertNonEmptyText { .. } => "assert_non_empty_text",
            Self::DeferredAssertElement { .. } => "deferred_assert_element",
            Self::DeferredAssertElementPresent { .. } => "deferred_assert_element_present",
            Self::DeferredAssertNonEmptyText { .. } => "deferred_assert_non_empty_text",
            Self::DeferredAssertText { .. } => "deferred_assert_text",
            Self::DeferredAssertExactText { .. } => "deferred_assert_exact_text",
            Self::AssertExactTextNotVisible { .. } => "assert_exact_text_not_visible",
            Self::SetAttributes { .. } => "set_attributes",
            Self::AssertUrl { .. } => "assert_url",
            Self::AssertUrlContains { .. } => "assert_url_contains",
            Self::AssertDownloadedFile { .. } => "assert_downloaded_file",
            Self::SaveScreenshot { .. } => "save_screenshot",
            Self::SaveScreenshotToLogs => "save_screenshot_to_logs",
            Self::SavePageSourceToLogs => "save_page_source_to_logs",
            Self::ShowFileChoosers => "show_file_choosers",
            Self::ProcessDeferredAsserts => "process_deferred_asserts",
            Self::ActivateDemoMode => "activate_demo_mode",
            Self::DeactivateDemoMode => "deactivate_demo_mode",
            Self::ClearSessionStorage => "clear_session_storage",
            Self::OpenNewTab { .. } => "open_new_tab",
            Self::Captcha { .. } => "captcha",
            Self::DragAndDropWithOffset { .. } => "drag_and_drop_with_offset",
            Self::DownloadFile { .. } => "download_file",
            Self::SaveAsPdfToLogs => "save_as_pdf_to_logs",
            Self::SaveScreenshotToFolder { .. } => "save_screenshot_to_folder",
            Self::Unknown { name, .. } | Self::Malformed { name, .. } => name,
        }
    }

    /// The `target` and the `value` of the command in a saved recording: the
    /// pieces [`from_parts`](Self::from_parts) reads, so that
    /// `from_parts(name, target, value)` of them is the same command.
    #[must_use]
    pub fn parts(&self) -> (Option<String>, Option<String>) {
        if self.is_zero_arg() {
            return (None, None);
        }
        if let Some(target) = self.selector_part().or_else(|| self.named_target_part()) {
            return (Some(target.to_owned()), None);
        }
        if let Some((target, value)) = self.pair_parts() {
            return (Some(target.to_owned()), Some(value.to_owned()));
        }
        self.special_parts()
    }

    fn is_zero_arg(&self) -> bool {
        matches!(
            self,
            Self::SwitchToDefaultContent
                | Self::SwitchToParentFrame
                | Self::WaitForReadyStateComplete
                | Self::MaximizeWindow
                | Self::SwitchToNewWindow
                | Self::SwitchToNewestWindow
                | Self::SwitchToDefaultWindow
                | Self::GoBack
                | Self::GoForward
                | Self::Refresh
                | Self::DeleteAllCookies
                | Self::ScrollToBottom
                | Self::ScrollToTop
                | Self::WaitForAndAcceptAlert
                | Self::WaitForAndDismissAlert
                | Self::AcceptAlert
                | Self::DismissAlert
                | Self::ClearLocalStorage
                | Self::CloseWindow
                | Self::OpenNewWindow
                | Self::SetContentToDefault
                | Self::SetContentToParent
                | Self::SaveScreenshotToLogs
                | Self::SavePageSourceToLogs
                | Self::ShowFileChoosers
                | Self::ProcessDeferredAsserts
                | Self::ActivateDemoMode
                | Self::DeactivateDemoMode
                | Self::ClearSessionStorage
                | Self::SaveAsPdfToLogs
        )
    }

    fn selector_part(&self) -> Option<&str> {
        Some(match self {
            Self::Click { selector }
            | Self::Clear { selector }
            | Self::Submit { selector }
            | Self::Hover { selector }
            | Self::SelectAll { selector }
            | Self::UnselectAll { selector }
            | Self::CdpClick { selector }
            | Self::WaitForElementVisible { selector }
            | Self::WaitForElementAbsent { selector }
            | Self::WaitForElementNotVisible { selector }
            | Self::WaitForElementPresent { selector }
            | Self::WaitForElementClickable { selector }
            | Self::DoubleClick { selector }
            | Self::ContextClick { selector }
            | Self::ScrollTo { selector }
            | Self::ScrollIntoView { selector }
            | Self::SmoothScrollTo { selector }
            | Self::SlowScrollTo { selector }
            | Self::CheckIfUnchecked { selector }
            | Self::UncheckIfChecked { selector }
            | Self::JsClick { selector }
            | Self::JsClickIfPresent { selector }
            | Self::JsClickAll { selector }
            | Self::JqueryClick { selector }
            | Self::JqueryClickAll { selector }
            | Self::HighlightClick { selector }
            | Self::ClickVisibleElements { selector }
            | Self::FindElement { selector }
            | Self::FindElements { selector }
            | Self::SlowClick { selector }
            | Self::HumanClick { selector }
            | Self::UcClick { selector }
            | Self::Highlight { selector }
            | Self::WaitForElement { selector }
            | Self::AssertElement { selector }
            | Self::AssertElementPresent { selector }
            | Self::AssertElementNotVisible { selector }
            | Self::AssertNonEmptyText { selector }
            | Self::DeferredAssertElement { selector }
            | Self::DeferredAssertElementPresent { selector }
            | Self::DeferredAssertNonEmptyText { selector } => selector,
            _ => return None,
        })
    }

    fn named_target_part(&self) -> Option<&str> {
        Some(match self {
            Self::Open { url }
            | Self::Goto { url }
            | Self::GotoIfNotUrl { url }
            | Self::AssertUrl { url }
            | Self::AssertUrlContains { url } => url,
            Self::ClickLinkText { link_text }
            | Self::ClickLink { link_text }
            | Self::ClickPartialLink { link_text }
            | Self::ClickPartialLinkText { link_text }
            | Self::AssertLinkText { link_text } => link_text,
            Self::SwitchToFrame { frame } | Self::SetContentToFrame { frame } => frame,
            Self::AssertTitle { title } | Self::AssertTitleContains { title } => title,
            Self::SwitchToWindow { window } => window,
            Self::DeleteCookie { name } | Self::AssertDownloadedFile { name } => name,
            Self::TypeAlertText { text } => text,
            Self::RemoveLocalStorageItem { key } => key,
            Self::ClickXpath { xpath } => xpath,
            _ => return None,
        })
    }

    fn pair_parts(&self) -> Option<(&str, &str)> {
        Some(match self {
            Self::TypeText { selector, text }
            | Self::SelectOptionByText { selector, text }
            | Self::AddText { selector, text }
            | Self::JsType { selector, text }
            | Self::JsUpdateText { selector, text }
            | Self::JqueryType { selector, text }
            | Self::JqueryUpdateText { selector, text }
            | Self::HumanType { selector, text }
            | Self::UcType { selector, text }
            | Self::UpdateText { selector, text } => (selector, text),
            Self::SelectOptionByValue { selector, value } | Self::SetValue { selector, value } => {
                (selector, value)
            }
            Self::SendKeys { selector, keys } | Self::PressKeys { selector, keys } => {
                (selector, keys)
            }
            Self::EnterMfaCode { selector, code } => (selector, code),
            Self::RemoveAttribute {
                selector,
                attribute,
            } => (selector, attribute),
            Self::ChooseFile { selector, path } => (selector, path),
            Self::AssertText { text, selector }
            | Self::AssertTextVisible { text, selector }
            | Self::AssertTextNotVisible { text, selector }
            | Self::AssertExactText { text, selector }
            | Self::DeferredAssertText { text, selector }
            | Self::DeferredAssertExactText { text, selector }
            | Self::AssertExactTextNotVisible { text, selector } => (selector, text),
            Self::DragAndDrop {
                source,
                destination,
            } => (source, destination),
            Self::HoverAndClick {
                hover_selector,
                click_selector,
            } => (hover_selector, click_selector),
            Self::AddCookie { name, value } => (name, value),
            Self::SetLocalStorageItem { key, value } => (key, value),
            _ => return None,
        })
    }

    fn special_parts(&self) -> (Option<String>, Option<String>) {
        let own = |text: &String| Some(text.clone());
        match self {
            Self::DragAndDropWithOffset { selector, offset } => (own(selector), offset.clone()),
            Self::SelectOptionByIndex { selector, index } => {
                (own(selector), Some(index.to_string()))
            }
            Self::AssertAttribute {
                selector,
                attribute,
                content,
            } => (
                own(selector),
                Some(match content {
                    Some(content) => format!("{attribute}={content}"),
                    None => attribute.clone(),
                }),
            ),
            Self::SetAttribute {
                selector,
                attribute,
                value,
            }
            | Self::SetAttributes {
                selector,
                attribute,
                value,
            } => (own(selector), Some(format!("{attribute}={value}"))),
            Self::ClickWithOffset {
                selector,
                x,
                y,
                center,
            }
            | Self::DoubleClickWithOffset {
                selector,
                x,
                y,
                center,
            } => (
                own(selector),
                Some(if *center {
                    format!("{x}, {y}, center")
                } else {
                    format!("{x}, {y}")
                }),
            ),
            Self::SaveScreenshot { name, folder }
            | Self::SaveScreenshotToFolder { name, folder } => (own(name), folder.clone()),
            Self::SetWindowSize { width, height } => (Some(format!("{width},{height}")), None),
            Self::Sleep { seconds } => (None, Some(seconds.to_string())),
            Self::OpenNewTab { url } => (url.clone(), None),
            Self::Captcha { provider } => (provider.clone(), None),
            Self::DownloadFile { url, destination } => (own(url), destination.clone()),
            Self::Unknown { target, value, .. } | Self::Malformed { target, value, .. } => {
                (target.clone(), value.clone())
            }
            _ => (None, None),
        }
    }

    /// The target of the command in a saved recording; see
    /// [`parts`](Self::parts).
    #[must_use]
    pub fn target(&self) -> Option<String> {
        self.parts().0
    }

    /// The value of the command in a saved recording; see
    /// [`parts`](Self::parts).
    #[must_use]
    pub fn value(&self) -> Option<String> {
        self.parts().1
    }
}

impl fmt::Display for RecordedCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())?;
        let (target, value) = self.parts();
        if let Some(target) = target {
            write!(f, " {target}")?;
        }
        if let Some(value) = value {
            write!(f, " {value:?}")?;
        }
        Ok(())
    }
}
