use crate::api::recording::{CommandError, ReplayReport, parse_drag_offset, revealed};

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


impl crate::api::recorder::replay_sealed::Sealed for BaseCase {}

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
    use RecordedCommand as Cmd;
    match command {
        Cmd::Captcha { .. }
        | Cmd::DownloadFile { .. }
        | Cmd::SaveAsPdfToLogs
        | Cmd::SaveScreenshotToFolder { .. }
        | Cmd::Unknown { .. } => return Ok(false),
        Cmd::DragAndDropWithOffset { offset, .. }
            if parse_drag_offset(offset.as_deref()).is_none() =>
        {
            return Ok(false);
        }
        Cmd::Malformed { error, .. } => return Err(error.to_string()),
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
    use RecordedCommand as Cmd;
    Some(match command {
        Cmd::Open { url } => ran(sb.open(url).await),
        Cmd::Goto { url } => ran(sb.goto(url).await),
        Cmd::GotoIfNotUrl { url } => ran(sb.goto_if_not_url(url).await),
        Cmd::SwitchToFrame { frame } => ran(sb.switch_to_frame(frame).await),
        Cmd::SwitchToDefaultContent => ran(sb.switch_to_default_content().await),
        Cmd::SwitchToParentFrame => ran(sb.switch_to_parent_frame().await),
        Cmd::SetContentToFrame { frame } => ran(sb.set_content_to_frame(frame).await),
        Cmd::SetContentToDefault => ran(sb.set_content_to_default().await),
        Cmd::SetContentToParent => ran(sb.set_content_to_parent().await),
        Cmd::MaximizeWindow => ran(sb.maximize_window().await),
        Cmd::SetWindowSize { width, height } => ran(sb.set_window_size(*width, *height).await),
        Cmd::SwitchToWindow { window } => ran(sb.switch_to_window(window).await),
        Cmd::SwitchToNewWindow => ran(sb.switch_to_new_window().await),
        Cmd::SwitchToNewestWindow => ran(sb.switch_to_newest_window().await),
        Cmd::SwitchToDefaultWindow => ran(sb.switch_to_default_window().await),
        Cmd::CloseWindow => ran(sb.close_window().await),
        Cmd::OpenNewWindow => ran(sb.open_new_window().await),
        Cmd::OpenNewTab { url } => match url {
            Some(url) => ran(sb.open_new_tab_url(url).await),
            None => ran(sb.open_new_tab().await),
        },
        Cmd::GoBack => ran(sb.go_back().await),
        Cmd::GoForward => ran(sb.go_forward().await),
        Cmd::Refresh => ran(sb.refresh().await),
        _ => return None,
    })
}

async fn call_clicks(sb: &mut BaseCase, command: &RecordedCommand) -> Option<Result<(), String>> {
    use RecordedCommand as Cmd;
    Some(match command {
        Cmd::Click { selector } => ran(sb.click(selector).await),
        Cmd::Clear { selector } => ran(sb.clear(selector).await),
        Cmd::ClickLinkText { link_text } => ran(sb.click_link_text(link_text).await),
        Cmd::ClickLink { link_text } => ran(sb.click_link(link_text).await),
        Cmd::ClickPartialLink { link_text } => ran(sb.click_partial_link(link_text).await),
        Cmd::ClickPartialLinkText { link_text } => ran(sb.click_partial_link_text(link_text).await),
        Cmd::Submit { selector } => ran(sb.submit(selector).await),
        Cmd::CdpClick { selector } => ran(sb.cdp_click(selector).await),
        Cmd::DoubleClick { selector } => ran(sb.double_click(selector).await),
        Cmd::ContextClick { selector } => ran(sb.context_click(selector).await),
        Cmd::JsClick { selector } => ran(sb.js_click(selector).await),
        Cmd::JsClickIfPresent { selector } => ran(sb.js_click_if_present(selector).await),
        Cmd::JsClickAll { selector } => ran(sb.js_click_all(selector).await),
        Cmd::JqueryClick { selector } => ran(sb.jquery_click(selector).await),
        Cmd::JqueryClickAll { selector } => ran(sb.jquery_click_all(selector).await),
        Cmd::HighlightClick { selector } => ran(sb.highlight_click(selector).await),
        Cmd::ClickVisibleElements { selector } => ran(sb.click_visible_elements(selector).await),
        Cmd::SlowClick { selector } => ran(sb.slow_click(selector).await),
        Cmd::HumanClick { selector } => ran(sb.human_click(selector).await),
        Cmd::UcClick { selector } => ran(sb.uc_click(selector).await),
        Cmd::ClickXpath { xpath } => ran(sb.click_xpath(xpath).await),
        _ => return None,
    })
}

async fn call_scrolls_and_pointer(
    sb: &mut BaseCase,
    command: &RecordedCommand,
) -> Option<Result<(), String>> {
    use RecordedCommand as Cmd;
    Some(match command {
        Cmd::Hover { selector } => ran(sb.hover(selector).await),
        Cmd::ScrollTo { selector } => ran(sb.scroll_to(selector).await),
        Cmd::ScrollToBottom => ran(sb.scroll_to_bottom().await),
        Cmd::ScrollToTop => ran(sb.scroll_to_top().await),
        Cmd::ScrollIntoView { selector } => ran(sb.scroll_into_view(selector).await),
        Cmd::SmoothScrollTo { selector } => ran(sb.smooth_scroll_to(selector).await),
        Cmd::SlowScrollTo { selector } => ran(sb.slow_scroll_to(selector).await),
        Cmd::CheckIfUnchecked { selector } => ran(sb.check_if_unchecked(selector).await),
        Cmd::UncheckIfChecked { selector } => ran(sb.uncheck_if_checked(selector).await),
        Cmd::FindElement { selector } => ran(sb.find_element(selector).await),
        Cmd::FindElements { selector } => ran(sb.find_elements(selector).await),
        Cmd::Highlight { selector } => ran(sb.highlight(selector).await),
        Cmd::ClickWithOffset {
            selector,
            x,
            y,
            center,
        } => ran(sb
            .click_with_offset(selector, *x as f64, *y as f64)
            .center(*center)
            .await),
        Cmd::DoubleClickWithOffset {
            selector,
            x,
            y,
            center,
        } => ran(sb
            .double_click_with_offset(selector, *x as f64, *y as f64)
            .center(*center)
            .await),
        Cmd::DragAndDrop {
            source,
            destination,
        } => match reveal(destination) {
            Ok(dest) => ran(sb.drag_and_drop(source, &dest).await),
            Err(err) => Err(err),
        },
        Cmd::DragAndDropWithOffset { selector, offset } => {
            let (x, y) = parse_drag_offset(offset.as_deref()).unwrap_or((0, 0));
            ran(sb.drag_and_drop_with_offset(selector, x, y).await)
        }
        Cmd::HoverAndClick {
            hover_selector,
            click_selector,
        } => match reveal(click_selector) {
            Ok(click_sel) => ran(sb.hover_and_click(hover_selector, &click_sel).await),
            Err(err) => Err(err),
        },
        _ => return None,
    })
}

async fn call_text_inputs(
    sb: &mut BaseCase,
    command: &RecordedCommand,
) -> Option<Result<(), String>> {
    use RecordedCommand as Cmd;
    let (selector, raw) = match command {
        Cmd::TypeText { selector, text }
        | Cmd::AddText { selector, text }
        | Cmd::JsType { selector, text }
        | Cmd::JsUpdateText { selector, text }
        | Cmd::JqueryType { selector, text }
        | Cmd::JqueryUpdateText { selector, text }
        | Cmd::HumanType { selector, text }
        | Cmd::UcType { selector, text }
        | Cmd::UpdateText { selector, text } => (selector, text),
        Cmd::SendKeys { selector, keys } | Cmd::PressKeys { selector, keys } => (selector, keys),
        Cmd::EnterMfaCode { selector, code } => (selector, code),
        Cmd::SetValue { selector, value } => (selector, value),
        _ => return None,
    };
    let value = match reveal(raw) {
        Ok(value) => value,
        Err(error) => return Some(Err(error)),
    };
    Some(match command {
        Cmd::TypeText { .. } => ran(sb.type_text(selector, &value).await),
        Cmd::AddText { .. } => ran(sb.add_text(selector, &value).await),
        Cmd::SendKeys { .. } => ran(sb.send_keys(selector, &value).await),
        Cmd::JsType { .. } => ran(sb.js_type(selector, &value).await),
        Cmd::JsUpdateText { .. } => ran(sb.js_update_text(selector, &value).await),
        Cmd::JqueryType { .. } => ran(sb.jquery_type(selector, &value).await),
        Cmd::JqueryUpdateText { .. } => ran(sb.jquery_update_text(selector, &value).await),
        Cmd::HumanType { .. } => ran(sb.human_type(selector, &value).await),
        Cmd::UcType { .. } => ran(sb.uc_type(selector, &value).await),
        Cmd::UpdateText { .. } => ran(sb.update_text(selector, &value).await),
        Cmd::PressKeys { .. } => ran(sb.press_keys(selector, &value).await),
        Cmd::EnterMfaCode { .. } => ran(sb.enter_mfa_code(selector, &value).await),
        Cmd::SetValue { .. } => ran(sb.set_value(selector, &value).await),
        _ => return None,
    })
}

const REPLAY_WAIT_TIMEOUT: Duration = Duration::from_secs(10);

async fn call_select_and_attributes(
    sb: &mut BaseCase,
    command: &RecordedCommand,
) -> Option<Result<(), String>> {
    use RecordedCommand as Cmd;
    Some(match command {
        Cmd::SelectOptionByText { selector, text } => match reveal(text) {
            Ok(option_text) => ran(sb.select_option_by_text(selector, &option_text).await),
            Err(err) => Err(err),
        },
        Cmd::SelectOptionByValue { selector, value } => match reveal(value) {
            Ok(option_value) => ran(sb.select_option_by_value(selector, &option_value).await),
            Err(err) => Err(err),
        },
        Cmd::SelectOptionByIndex { selector, index } => {
            ran(sb.select_option_by_index(selector, *index).await)
        }
        Cmd::SelectAll { selector } => ran(sb.select_all(selector).await),
        Cmd::UnselectAll { selector } => ran(sb.unselect_all(selector).await),
        Cmd::SetAttribute {
            selector,
            attribute,
            value,
        } => ran(sb
            .set_attribute(selector, attribute.trim(), value.trim())
            .await),
        Cmd::SetAttributes {
            selector,
            attribute,
            value,
        } => ran(sb
            .set_attributes(selector, attribute.trim(), value.trim())
            .await),
        Cmd::RemoveAttribute {
            selector,
            attribute,
        } => match reveal(attribute) {
            Ok(attr_name) => ran(sb.remove_attribute(selector, &attr_name).await),
            Err(err) => Err(err),
        },
        Cmd::ChooseFile { selector, path } => match reveal(path) {
            Ok(file_path) => ran(sb.choose_file(selector, &file_path).await),
            Err(err) => Err(err),
        },
        _ => return None,
    })
}

async fn call_waits(sb: &mut BaseCase, command: &RecordedCommand) -> Option<Result<(), String>> {
    use RecordedCommand as Cmd;
    Some(match command {
        Cmd::WaitForElementVisible { selector } => {
            ran(sb
                .wait_for_element_visible(selector, REPLAY_WAIT_TIMEOUT)
                .await)
        }
        Cmd::WaitForElementAbsent { selector } => {
            ran(sb
                .wait_for_element_absent(selector, REPLAY_WAIT_TIMEOUT)
                .await)
        }
        Cmd::WaitForElementNotVisible { selector } => {
            ran(sb
                .wait_for_element_not_visible(selector, REPLAY_WAIT_TIMEOUT)
                .await)
        }
        Cmd::WaitForElementPresent { selector } => {
            ran(sb
                .wait_for_element_present(selector, REPLAY_WAIT_TIMEOUT)
                .await)
        }
        Cmd::WaitForElementClickable { selector } => {
            ran(sb
                .wait_for_element_clickable(selector, REPLAY_WAIT_TIMEOUT)
                .await)
        }
        Cmd::WaitForReadyStateComplete => ran(sb.wait_for_ready_state_complete().await),
        Cmd::WaitForElement { selector } => ran(sb.wait_for_element(selector).await),
        _ => return None,
    })
}

async fn call_asserts(sb: &mut BaseCase, command: &RecordedCommand) -> Option<Result<(), String>> {
    use RecordedCommand as Cmd;
    Some(match command {
        Cmd::AssertText { text, selector } => ran(sb.assert_text(text, selector).await),
        Cmd::AssertTextVisible { text, selector } => {
            ran(sb.assert_text_visible(text, selector).await)
        }
        Cmd::AssertTextNotVisible { text, selector } => {
            ran(sb.assert_text_not_visible(text, selector).await)
        }
        Cmd::AssertExactText { text, selector } => ran(sb.assert_exact_text(text, selector).await),
        Cmd::AssertExactTextNotVisible { text, selector } => {
            ran(sb.assert_exact_text_not_visible(text, selector).await)
        }
        Cmd::AssertAttribute {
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
        Cmd::AssertTitle { title } => ran(sb.assert_title(title).await),
        Cmd::AssertTitleContains { title } => ran(sb.assert_title_contains(title).await),
        Cmd::AssertLinkText { link_text } => ran(sb.assert_link_text(link_text).await),
        Cmd::AssertElement { selector } => ran(sb.assert_element(selector).await),
        Cmd::AssertElementPresent { selector } => ran(sb.assert_element_present(selector).await),
        Cmd::AssertElementNotVisible { selector } => {
            ran(sb.assert_element_not_visible(selector).await)
        }
        Cmd::AssertNonEmptyText { selector } => ran(sb.assert_non_empty_text(selector).await),
        Cmd::AssertUrl { url } => ran(sb.assert_url(url).await),
        Cmd::AssertUrlContains { url } => ran(sb.assert_url_contains(url).await),
        Cmd::AssertDownloadedFile { name } => ran(sb.assert_downloaded_file(name).await),
        _ => return None,
    })
}

async fn call_deferred_asserts(
    sb: &mut BaseCase,
    command: &RecordedCommand,
) -> Option<Result<(), String>> {
    use RecordedCommand as Cmd;
    Some(match command {
        Cmd::DeferredAssertElement { selector } => ran(sb.deferred_assert_element(selector).await),
        Cmd::DeferredAssertElementPresent { selector } => {
            ran(sb.deferred_assert_element_present(selector).await)
        }
        Cmd::DeferredAssertNonEmptyText { selector } => {
            ran(sb.deferred_assert_non_empty_text(selector).await)
        }
        Cmd::DeferredAssertText { text, selector } => {
            ran(sb.deferred_assert_text(text, selector).await)
        }
        Cmd::DeferredAssertExactText { text, selector } => {
            ran(sb.deferred_assert_exact_text(text, selector).await)
        }
        Cmd::ProcessDeferredAsserts => ran(sb.process_deferred_asserts().await),
        _ => return None,
    })
}

async fn call_storage_alerts_and_misc(
    sb: &mut BaseCase,
    command: &RecordedCommand,
) -> Option<Result<(), String>> {
    use RecordedCommand as Cmd;
    Some(match command {
        Cmd::DeleteAllCookies => ran(sb.delete_all_cookies().await),
        Cmd::DeleteCookie { name } => ran(sb.delete_cookie(name).await),
        Cmd::AddCookie { name, value } => match reveal(value) {
            Ok(cookie_value) => {
                let cookie = crate::Cookie::new(name, cookie_value);
                ran(sb.add_cookie(&cookie).await)
            }
            Err(err) => Err(err),
        },
        Cmd::WaitForAndAcceptAlert => {
            ran(sb.wait_for_and_accept_alert(REPLAY_WAIT_TIMEOUT).await)
        }
        Cmd::WaitForAndDismissAlert => {
            ran(sb.wait_for_and_dismiss_alert(REPLAY_WAIT_TIMEOUT).await)
        }
        Cmd::AcceptAlert => ran(sb.accept_alert().await),
        Cmd::DismissAlert => ran(sb.dismiss_alert().await),
        Cmd::TypeAlertText { text } => ran(sb.type_alert_text(text).await),
        Cmd::ClearLocalStorage => ran(sb.clear_local_storage().await),
        Cmd::RemoveLocalStorageItem { key } => ran(sb.remove_local_storage_item(key).await),
        Cmd::SetLocalStorageItem { key, value } => match reveal(value) {
            Ok(item_value) => ran(sb.set_local_storage_item(key, &item_value).await),
            Err(err) => Err(err),
        },
        Cmd::ClearSessionStorage => ran(sb.clear_session_storage().await),
        Cmd::Sleep { seconds } => {
            let duration = Duration::try_from_secs_f64(*seconds).unwrap_or(Duration::ZERO);
            sb.sleep(duration).await;
            Ok(())
        }
        Cmd::SaveScreenshot { name, .. } => ran(sb.save_screenshot(name).await),
        Cmd::SaveScreenshotToLogs => ran(sb.save_screenshot_to_logs().await),
        Cmd::SavePageSourceToLogs => ran(sb.save_page_source_to_logs().await),
        Cmd::ShowFileChoosers => ran(sb.show_file_choosers().await),
        Cmd::ActivateDemoMode => ran(sb.activate_demo_mode().await),
        Cmd::DeactivateDemoMode => ran(sb.deactivate_demo_mode().await),
        _ => return None,
    })
}

