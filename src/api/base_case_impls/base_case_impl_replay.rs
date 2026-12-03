use crate::api::recording::{CommandError, ReplayReport, revealed};

impl BaseCase {
    /// Replays a list of recorded actions against this test case.
    ///
    /// # Errors
    ///
    /// Returns any error produced by the replayed browser actions, or
    /// [`ErrorKind::Unsupported`] if a recorded
    /// command is not supported for replay.
    pub async fn replay_actions(
        &mut self,
        actions: &[RecordedAction],
    ) -> Result<ReplayReport, SeleniumBaseError> {
        RecorderSession::replay(self, actions).await
    }
}


impl crate::api::recorder::ReplayHost for BaseCase {
    fn replay_command<'a>(
        &'a mut self,
        command: &'a RecordedCommand,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<bool, String>> + Send + 'a>> {
        Box::pin(async move { call(self, command).await })
    }
}

/// A call's outcome as the replay reports it: nothing, or the reason.
fn ran<T, E: std::fmt::Display>(result: Result<T, E>) -> Result<(), String> {
    result.map(drop).map_err(|error| format!("{error:#}"))
}

/// The text to type for a recorded `text`: the password for the placeholder of
/// one, as the reason when it is not set.
fn reveal(text: &str) -> Result<String, String> {
    revealed(text).map_err(|error| format!("{error:#}"))
}

/// Runs the command on `sb`: `Ok(true)` when it ran, `Ok(false)` when it has
/// no call to run (an unknown name, a CAPTCHA, an action the recording does not
/// keep enough of), and the reason when its arguments are not readable or the
/// call failed.
async fn call(sb: &mut BaseCase, command: &RecordedCommand) -> Result<bool, String> {
    use RecordedCommand as C;
    match command {
        C::Captcha { .. }
        | C::DragAndDropWithOffset { .. }
        | C::DownloadFile { .. }
        | C::SaveAsPdfToLogs
        | C::SaveScreenshotToFolder { .. }
        | C::Unknown { .. } => return Ok(false),
        C::Malformed { error, .. } => return Err(error.to_string()),
        _ => {}
    }

    if let Some(res) = call_navigation_and_windows(sb, command).await {
        return res.map(|()| true);
    }
    if let Some(res) = call_clicks(sb, command).await {
        return res.map(|()| true);
    }
    if let Some(res) = call_scrolls_and_pointer(sb, command).await {
        return res.map(|()| true);
    }
    if let Some(res) = call_text_inputs(sb, command).await {
        return res.map(|()| true);
    }
    if let Some(res) = call_select_and_attributes(sb, command).await {
        return res.map(|()| true);
    }
    if let Some(res) = call_waits(sb, command).await {
        return res.map(|()| true);
    }
    if let Some(res) = call_asserts(sb, command).await {
        return res.map(|()| true);
    }
    if let Some(res) = call_deferred_asserts(sb, command).await {
        return res.map(|()| true);
    }
    if let Some(res) = call_storage_alerts_and_misc(sb, command).await {
        return res.map(|()| true);
    }
    Ok(false)
}

async fn call_navigation_and_windows(
    sb: &mut BaseCase,
    command: &RecordedCommand,
) -> Option<Result<(), String>> {
    use RecordedCommand as C;
    Some(match command {
        C::Open { url } => ran(sb.open(url).await),
        C::Goto { url } => ran(sb.goto(url).await),
        C::GotoIfNotUrl { url } => ran(sb.goto_if_not_url(url).await),
        C::SwitchToFrame { frame } => ran(sb.switch_to_frame(frame).await),
        C::SwitchToDefaultContent => ran(sb.switch_to_default_content().await),
        C::SwitchToParentFrame => ran(sb.switch_to_parent_frame().await),
        C::SetContentToFrame { frame } => ran(sb.set_content_to_frame(frame).await),
        C::SetContentToDefault => ran(sb.set_content_to_default().await),
        C::SetContentToParent => ran(sb.set_content_to_parent().await),
        C::MaximizeWindow => ran(sb.maximize_window().await),
        C::SetWindowSize { width, height } => ran(sb.set_window_size(*width, *height).await),
        C::SwitchToWindow { window } => ran(sb.switch_to_window(window).await),
        C::SwitchToNewWindow => ran(sb.switch_to_new_window().await),
        C::SwitchToNewestWindow => ran(sb.switch_to_newest_window().await),
        C::SwitchToDefaultWindow => ran(sb.switch_to_default_window().await),
        C::CloseWindow => ran(sb.close_window().await),
        C::OpenNewWindow => ran(sb.open_new_window().await),
        C::OpenNewTab { url } => match url {
            Some(url) => ran(sb.open_new_tab_url(url).await),
            None => ran(sb.open_new_tab().await),
        },
        C::GoBack => ran(sb.go_back().await),
        C::GoForward => ran(sb.go_forward().await),
        C::Refresh => ran(sb.refresh().await),
        _ => return None,
    })
}

async fn call_clicks(sb: &mut BaseCase, command: &RecordedCommand) -> Option<Result<(), String>> {
    use RecordedCommand as C;
    Some(match command {
        C::Click { selector } => ran(sb.click(selector).await),
        C::Clear { selector } => ran(sb.clear(selector).await),
        C::ClickLinkText { link_text } => ran(sb.click_link_text(link_text).await),
        C::ClickLink { link_text } => ran(sb.click_link(link_text).await),
        C::ClickPartialLink { link_text } => ran(sb.click_partial_link(link_text).await),
        C::ClickPartialLinkText { link_text } => ran(sb.click_partial_link_text(link_text).await),
        C::Submit { selector } => ran(sb.submit(selector).await),
        C::CdpClick { selector } => ran(sb.cdp_click(selector).await),
        C::DoubleClick { selector } => ran(sb.double_click(selector).await),
        C::ContextClick { selector } => ran(sb.context_click(selector).await),
        C::JsClick { selector } => ran(sb.js_click(selector).await),
        C::JsClickIfPresent { selector } => ran(sb.js_click_if_present(selector).await),
        C::JsClickAll { selector } => ran(sb.js_click_all(selector).await),
        C::JqueryClick { selector } => ran(sb.jquery_click(selector).await),
        C::JqueryClickAll { selector } => ran(sb.jquery_click_all(selector).await),
        C::HighlightClick { selector } => ran(sb.highlight_click(selector).await),
        C::ClickVisibleElements { selector } => ran(sb.click_visible_elements(selector).await),
        C::SlowClick { selector } => ran(sb.slow_click(selector).await),
        C::HumanClick { selector } => ran(sb.human_click(selector).await),
        C::UcClick { selector } => ran(sb.uc_click(selector).await),
        C::ClickXpath { xpath } => ran(sb.click_xpath(xpath).await),
        _ => return None,
    })
}

async fn call_scrolls_and_pointer(
    sb: &mut BaseCase,
    command: &RecordedCommand,
) -> Option<Result<(), String>> {
    use RecordedCommand as C;
    Some(match command {
        C::Hover { selector } => ran(sb.hover(selector).await),
        C::ScrollTo { selector } => ran(sb.scroll_to(selector).await),
        C::ScrollToBottom => ran(sb.scroll_to_bottom().await),
        C::ScrollToTop => ran(sb.scroll_to_top().await),
        C::ScrollIntoView { selector } => ran(sb.scroll_into_view(selector).await),
        C::SmoothScrollTo { selector } => ran(sb.smooth_scroll_to(selector).await),
        C::SlowScrollTo { selector } => ran(sb.slow_scroll_to(selector).await),
        C::CheckIfUnchecked { selector } => ran(sb.check_if_unchecked(selector).await),
        C::UncheckIfChecked { selector } => ran(sb.uncheck_if_checked(selector).await),
        C::FindElement { selector } => ran(sb.find_element(selector).await),
        C::FindElements { selector } => ran(sb.find_elements(selector).await),
        C::Highlight { selector } => ran(sb.highlight(selector).await),
        C::ClickWithOffset {
            selector,
            x,
            y,
            center,
        } => ran(sb
            .click_with_offset(selector, *x as f64, *y as f64)
            .center(*center)
            .await),
        C::DoubleClickWithOffset {
            selector,
            x,
            y,
            center,
        } => ran(sb
            .double_click_with_offset(selector, *x as f64, *y as f64)
            .center(*center)
            .await),
        C::DragAndDrop {
            source,
            destination,
        } => match reveal(destination) {
            Ok(dest) => ran(sb.drag_and_drop(source, &dest).await),
            Err(e) => Err(e),
        },
        C::HoverAndClick {
            hover_selector,
            click_selector,
        } => match reveal(click_selector) {
            Ok(click_sel) => ran(sb.hover_and_click(hover_selector, &click_sel).await),
            Err(e) => Err(e),
        },
        _ => return None,
    })
}

async fn call_text_inputs(
    sb: &mut BaseCase,
    command: &RecordedCommand,
) -> Option<Result<(), String>> {
    use RecordedCommand as C;
    let (selector, raw) = match command {
        C::TypeText { selector, text }
        | C::AddText { selector, text }
        | C::JsType { selector, text }
        | C::JsUpdateText { selector, text }
        | C::JqueryType { selector, text }
        | C::JqueryUpdateText { selector, text }
        | C::HumanType { selector, text }
        | C::UcType { selector, text }
        | C::UpdateText { selector, text } => (selector, text),
        C::SendKeys { selector, keys } | C::PressKeys { selector, keys } => (selector, keys),
        C::EnterMfaCode { selector, code } => (selector, code),
        C::SetValue { selector, value } => (selector, value),
        _ => return None,
    };
    let value = match reveal(raw) {
        Ok(value) => value,
        Err(error) => return Some(Err(error)),
    };
    Some(match command {
        C::TypeText { .. } => ran(sb.type_text(selector, &value).await),
        C::AddText { .. } => ran(sb.add_text(selector, &value).await),
        C::SendKeys { .. } => ran(sb.send_keys(selector, &value).await),
        C::JsType { .. } => ran(sb.js_type(selector, &value).await),
        C::JsUpdateText { .. } => ran(sb.js_update_text(selector, &value).await),
        C::JqueryType { .. } => ran(sb.jquery_type(selector, &value).await),
        C::JqueryUpdateText { .. } => ran(sb.jquery_update_text(selector, &value).await),
        C::HumanType { .. } => ran(sb.human_type(selector, &value).await),
        C::UcType { .. } => ran(sb.uc_type(selector, &value).await),
        C::UpdateText { .. } => ran(sb.update_text(selector, &value).await),
        C::PressKeys { .. } => ran(sb.press_keys(selector, &value).await),
        C::EnterMfaCode { .. } => ran(sb.enter_mfa_code(selector, &value).await),
        C::SetValue { .. } => ran(sb.set_value(selector, &value).await),
        _ => unreachable!("matched in selector/raw extraction above"),
    })
}

async fn call_select_and_attributes(
    sb: &mut BaseCase,
    command: &RecordedCommand,
) -> Option<Result<(), String>> {
    use RecordedCommand as C;
    Some(match command {
        C::SelectOptionByText { selector, text } => match reveal(text) {
            Ok(t) => ran(sb.select_option_by_text(selector, &t).await),
            Err(e) => Err(e),
        },
        C::SelectOptionByValue { selector, value } => match reveal(value) {
            Ok(v) => ran(sb.select_option_by_value(selector, &v).await),
            Err(e) => Err(e),
        },
        C::SelectOptionByIndex { selector, index } => {
            ran(sb.select_option_by_index(selector, *index).await)
        }
        C::SelectAll { selector } => ran(sb.select_all(selector).await),
        C::UnselectAll { selector } => ran(sb.unselect_all(selector).await),
        C::SetAttribute {
            selector,
            attribute,
            value,
        } => ran(sb
            .set_attribute(selector, attribute.trim(), value.trim())
            .await),
        C::SetAttributes {
            selector,
            attribute,
            value,
        } => ran(sb
            .set_attributes(selector, attribute.trim(), value.trim())
            .await),
        C::RemoveAttribute {
            selector,
            attribute,
        } => match reveal(attribute) {
            Ok(a) => ran(sb.remove_attribute(selector, &a).await),
            Err(e) => Err(e),
        },
        C::ChooseFile { selector, path } => match reveal(path) {
            Ok(p) => ran(sb.choose_file(selector, &p).await),
            Err(e) => Err(e),
        },
        _ => return None,
    })
}

async fn call_waits(sb: &mut BaseCase, command: &RecordedCommand) -> Option<Result<(), String>> {
    use RecordedCommand as C;
    Some(match command {
        C::WaitForElementVisible { selector } => {
            ran(sb.wait_for_element_visible(selector, 10).await)
        }
        C::WaitForElementAbsent { selector } => ran(sb.wait_for_element_absent(selector, 10).await),
        C::WaitForElementNotVisible { selector } => {
            ran(sb.wait_for_element_not_visible(selector, 10).await)
        }
        C::WaitForElementPresent { selector } => {
            ran(sb.wait_for_element_present(selector, 10).await)
        }
        C::WaitForElementClickable { selector } => {
            ran(sb.wait_for_element_clickable(selector, 10).await)
        }
        C::WaitForReadyStateComplete => ran(sb.wait_for_ready_state_complete().await),
        C::WaitForElement { selector } => ran(sb.wait_for_element(selector).await),
        _ => return None,
    })
}

async fn call_asserts(sb: &mut BaseCase, command: &RecordedCommand) -> Option<Result<(), String>> {
    use RecordedCommand as C;
    Some(match command {
        C::AssertText { text, selector } => ran(sb.assert_text(text, selector).await),
        C::AssertTextVisible { text, selector } => {
            ran(sb.assert_text_visible(text, selector).await)
        }
        C::AssertTextNotVisible { text, selector } => {
            ran(sb.assert_text_not_visible(text, selector).await)
        }
        C::AssertExactText { text, selector } => ran(sb.assert_exact_text(text, selector).await),
        C::AssertExactTextNotVisible { text, selector } => {
            ran(sb.assert_exact_text_not_visible(text, selector).await)
        }
        C::AssertAttribute {
            selector,
            attribute,
            content,
        } => {
            let Some(content) = content else {
                return Some(Err(CommandError::NotNameContent {
                    action: command.name().to_owned(),
                    value: attribute.clone(),
                }
                .to_string()));
            };
            ran(sb
                .assert_attribute(selector, attribute.trim(), content.trim())
                .await)
        }
        C::AssertTitle { title } => ran(sb.assert_title(title).await),
        C::AssertTitleContains { title } => ran(sb.assert_title_contains(title).await),
        C::AssertLinkText { link_text } => ran(sb.assert_link_text(link_text).await),
        C::AssertElement { selector } => ran(sb.assert_element(selector).await),
        C::AssertElementPresent { selector } => ran(sb.assert_element_present(selector).await),
        C::AssertElementNotVisible { selector } => {
            ran(sb.assert_element_not_visible(selector).await)
        }
        C::AssertNonEmptyText { selector } => ran(sb.assert_non_empty_text(selector).await),
        C::AssertUrl { url } => ran(sb.assert_url(url).await),
        C::AssertUrlContains { url } => ran(sb.assert_url_contains(url).await),
        C::AssertDownloadedFile { name } => ran(sb.assert_downloaded_file(name).await),
        _ => return None,
    })
}

async fn call_deferred_asserts(
    sb: &mut BaseCase,
    command: &RecordedCommand,
) -> Option<Result<(), String>> {
    use RecordedCommand as C;
    Some(match command {
        C::DeferredAssertElement { selector } => ran(sb.deferred_assert_element(selector).await),
        C::DeferredAssertElementPresent { selector } => {
            ran(sb.deferred_assert_element_present(selector).await)
        }
        C::DeferredAssertNonEmptyText { selector } => {
            ran(sb.deferred_assert_non_empty_text(selector).await)
        }
        C::DeferredAssertText { text, selector } => {
            ran(sb.deferred_assert_text(text, selector).await)
        }
        C::DeferredAssertExactText { text, selector } => {
            ran(sb.deferred_assert_exact_text(text, selector).await)
        }
        C::ProcessDeferredAsserts => ran(sb.process_deferred_asserts().await),
        _ => return None,
    })
}

async fn call_storage_alerts_and_misc(
    sb: &mut BaseCase,
    command: &RecordedCommand,
) -> Option<Result<(), String>> {
    use RecordedCommand as C;
    Some(match command {
        C::DeleteAllCookies => ran(sb.delete_all_cookies().await),
        C::DeleteCookie { name } => ran(sb.delete_cookie(name).await),
        C::AddCookie { name, value } => match reveal(value) {
            Ok(v) => {
                let cookie = crate::Cookie::new(name, v);
                ran(sb.add_cookie(&cookie).await)
            }
            Err(e) => Err(e),
        },
        C::WaitForAndAcceptAlert => ran(sb.wait_for_and_accept_alert(10).await),
        C::WaitForAndDismissAlert => ran(sb.wait_for_and_dismiss_alert(10).await),
        C::AcceptAlert => ran(sb.accept_alert().await),
        C::DismissAlert => ran(sb.dismiss_alert().await),
        C::TypeAlertText { text } => ran(sb.type_alert_text(text).await),
        C::ClearLocalStorage => ran(sb.clear_local_storage().await),
        C::RemoveLocalStorageItem { key } => ran(sb.remove_local_storage_item(key).await),
        C::SetLocalStorageItem { key, value } => match reveal(value) {
            Ok(v) => ran(sb.set_local_storage_item(key, &v).await),
            Err(e) => Err(e),
        },
        C::ClearSessionStorage => ran(sb.clear_session_storage().await),
        C::Sleep { seconds } => {
            sb.sleep(*seconds).await;
            Ok(())
        }
        C::SaveScreenshot { name, .. } => ran(sb.save_screenshot(name).await),
        C::SaveScreenshotToLogs => ran(sb.save_screenshot_to_logs().await),
        C::SavePageSourceToLogs => ran(sb.save_page_source_to_logs().await),
        C::ShowFileChoosers => ran(sb.show_file_choosers().await),
        C::ActivateDemoMode => ran(sb.activate_demo_mode().await),
        C::DeactivateDemoMode => ran(sb.deactivate_demo_mode().await),
        _ => return None,
    })
}

