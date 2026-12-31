use super::super::*;

pub(crate) async fn try_run_page_navigation_or_capture(
    command: &Commands,
    sb: &mut BaseCase,
) -> Result<bool, Box<dyn std::error::Error>> {
    match command {
        Commands::Open { url } => {
            sb.open(url).await?;
            println!("Title: {}", sb.title().await?);
        }
        Commands::Smoke {
            url,
            title_contains,
        } => {
            sb.open(url).await?;
            if let Some(expected) = title_contains.as_deref() {
                sb.assert_title_contains(expected).await?;
                println!("Assertion passed: title contains '{expected}'");
            } else {
                println!("Loaded: {}", sb.title().await?);
            }
        }
        Commands::Cdp { cmd, params } => {
            let result = if let Some(raw_params) = params.as_deref() {
                let parsed: Value = serde_json::from_str(raw_params)?;
                sb.execute_cdp_with_params(cmd, parsed).await?
            } else {
                sb.execute_cdp(cmd).await?
            };
            output::write_json_compact_stdout(&result)?;
        }
        Commands::CacheClear => {
            sb.clear_browser_cache().await?;
            println!("CDP cache clear command sent.");
        }
        Commands::Screenshot { path } => {
            if let Some(target_path) = path.as_deref() {
                let png = sb.screenshot_as_png().await?;
                write_creating_parent(Path::new(target_path), &png).await?;
                println!("Saved screenshot: {target_path}");
            } else {
                let out = sb.save_screenshot_to_logs().await?;
                println!("Saved screenshot: {}", out.display());
            }
        }
        Commands::SaveSource { path } => {
            if let Some(target_path) = path.as_deref() {
                let source = sb.page_source().await?;
                write_creating_parent(Path::new(target_path), source.as_bytes()).await?;
                println!("Saved page source: {target_path}");
            } else {
                let out = sb.save_page_source_to_logs().await?;
                println!("Saved page source: {}", out.display());
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) async fn try_run_page_element_action(
    command: &Commands,
    sb: &mut BaseCase,
) -> Result<bool, Box<dyn std::error::Error>> {
    match command {
        Commands::Hover { css } => {
            sb.hover(css).await?;
            println!("Hovered over element '{css}'");
        }
        Commands::HoverAndClick {
            hover_css,
            click_css,
        } => {
            sb.hover_and_click(hover_css, click_css).await?;
            println!("Hovered '{hover_css}' and clicked '{click_css}'");
        }
        Commands::SelectOption { css, text, value } => match (text.as_deref(), value.as_deref()) {
            (Some(option_text), None) => {
                sb.select_option_by_text(css, option_text).await?;
                println!("Selected option by text '{option_text}' on '{css}'");
            }
            (None, Some(option_value)) => {
                sb.select_option_by_value(css, option_value).await?;
                println!("Selected option by value '{option_value}' on '{css}'");
            }
            (Some(_), Some(_)) => {
                return Err(ArgumentError::new(
                    "select-option",
                    "pass either --text or --value, not both",
                )
                .into());
            }
            (None, None) => {
                return Err(ArgumentError::new(
                    "select-option",
                    "pass either --text or --value to select an option",
                )
                .into());
            }
        },
        Commands::DragAndDrop {
            source_css,
            target_css,
        } => {
            sb.drag_and_drop(source_css, target_css).await?;
            println!("Dragged '{source_css}' and dropped on '{target_css}'");
        }
        Commands::CdpClickElement { css } => {
            sb.cdp_click(css).await?;
            println!("CDP clicked element '{css}'");
        }
        Commands::CdpTypeText { text } => {
            sb.cdp_insert_text(text).await?;
            println!("CDP typed text '{text}'");
        }
        Commands::HighlightClick { css } => {
            sb.highlight_click(css).await?;
            println!("Highlighted and clicked '{css}'");
        }
        Commands::CheckIfUnchecked { css } => {
            sb.check_if_unchecked(css).await?;
            println!("Checked '{css}'");
        }
        Commands::UncheckIfChecked { css } => {
            sb.uncheck_if_checked(css).await?;
            println!("Unchecked '{css}'");
        }
        Commands::AddText { css, text } => {
            sb.add_text(css, text).await?;
            println!("Added text to '{css}'");
        }
        Commands::SendKeys { css, text } => {
            sb.send_keys(css, text).await?;
            println!("Sent keys to '{css}'");
        }
        Commands::ClickVisibleElements { css } => {
            sb.click_visible_elements(css).await?;
            println!("Clicked visible elements matching '{css}'");
        }
        Commands::ClickPartialLinkText { text } => {
            sb.click_partial_link_text(text).await?;
            println!("Clicked partial link text '{text}'");
        }
        Commands::HumanType { css, text } => {
            sb.human_type(css, text).await?;
            println!("Human typed into '{css}'");
        }
        Commands::HumanClick { css } => {
            sb.human_click(css).await?;
            println!("Human clicked '{css}'");
        }
        Commands::SmoothScrollTo { css } => {
            sb.smooth_scroll_to(css).await?;
            println!("Smooth scrolled to '{css}'");
        }
        Commands::UcClick { css } => {
            sb.uc_click(css).await?;
            println!("UC clicked '{css}'");
        }
        Commands::UcType { css, text } => {
            sb.uc_type(css, text).await?;
            println!("UC typed into '{css}'");
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) async fn try_run_page_state_or_alert(
    command: &Commands,
    sb: &mut BaseCase,
) -> Result<bool, Box<dyn std::error::Error>> {
    match command {
        Commands::ClearCookies => {
            sb.clear_browser_cookies().await?;
            println!("Cookies cleared");
        }
        Commands::Cookies => {
            let cookies = sb.cookies().await?;
            let value = serde_json::to_value(&cookies)?;
            let rendered = output::format_json_compact_for(
                &value,
                seleniumbase_rs::common::color::TerminalCaps::detect_stdout(),
            );
            anstream::println!("Cookies: {rendered}");
        }
        Commands::SaveCookies { file } => {
            sb.save_cookies_to_path(Path::new(file)).await?;
            println!("Saved cookies to '{file}'");
        }
        Commands::LoadCookies { file } => {
            sb.load_cookies_from_path(Path::new(file), seleniumbase_rs::CookieExpiry::Saved)
                .await?;
            println!("Loaded cookies from '{file}'");
        }
        Commands::AcceptAlert => {
            sb.accept_alert().await?;
            println!("Accepted alert");
        }
        Commands::DismissAlert => {
            sb.dismiss_alert().await?;
            println!("Dismissed alert");
        }
        Commands::AlertText => println!("Alert text: {}", sb.alert_text().await?),
        Commands::TypeAlertText { text } => {
            sb.type_alert_text(text).await?;
            println!("Typed alert text: {text}");
        }
        Commands::WaitForAndAcceptAlert { timeout } => {
            sb.wait_for_and_accept_alert(std::time::Duration::from_secs(*timeout))
                .await?;
            println!("Waited for and accepted alert");
        }
        Commands::WaitForAndDismissAlert { timeout } => {
            sb.wait_for_and_dismiss_alert(std::time::Duration::from_secs(*timeout))
                .await?;
            println!("Waited for and dismissed alert");
        }
        Commands::ClearLocalStorage => {
            sb.clear_local_storage().await?;
            println!("Cleared local storage");
        }
        Commands::LocalStorageGet { key } => {
            let val = sb.local_storage_item(key).await?;
            println!("Local storage item '{key}': {val}");
        }
        Commands::SetLocalStorageItem { key, value } => {
            sb.set_local_storage_item(key, value).await?;
            println!("Set local storage item '{key}' to '{value}'");
        }
        Commands::RemoveLocalStorageItem { key } => {
            sb.remove_local_storage_item(key).await?;
            println!("Removed local storage item '{key}'");
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) async fn try_run_page_query_or_assert(
    command: &Commands,
    sb: &mut BaseCase,
) -> Result<bool, Box<dyn std::error::Error>> {
    match command {
        Commands::AssertElement { css } => {
            sb.assert_element(css).await?;
            println!("Assertion passed: element exists for selector '{css}'");
        }
        Commands::WaitForText { css, text, timeout } => {
            sb.wait_for_text(text, css, std::time::Duration::from_secs(*timeout))
                .await?;
            println!("Text found for selector '{css}': {text}");
        }
        Commands::Text { css } => println!("Text for '{css}': {}", sb.text(css).await?),
        Commands::Attribute { css, attribute } => match sb.attribute(css, attribute).await? {
            Some(attr_val) => println!("Attribute '{attribute}' for '{css}': {attr_val}"),
            None => println!("Attribute '{attribute}' not found for '{css}'"),
        },
        Commands::Property { css, property } => match sb.property(css, property).await? {
            Some(prop_val) => println!("Property '{property}' for '{css}': {prop_val}"),
            None => println!("Property '{property}' not found for '{css}'"),
        },
        Commands::Title => println!("Title: {}", sb.title().await?),
        Commands::Url => println!("Current URL: {}", sb.current_url().await?),
        Commands::AssertTextVisible { css, text } => {
            sb.assert_text_visible(text, css).await?;
            println!("Text '{text}' is visible in '{css}'");
        }
        Commands::AssertTextNotVisible { css, text } => {
            sb.assert_text_not_visible(text, css).await?;
            println!("Text '{text}' is not visible in '{css}'");
        }
        Commands::AssertAttribute {
            css,
            attribute,
            value,
        } => {
            sb.assert_attribute(css, attribute, value).await?;
            println!("Attribute '{attribute}' of '{css}' is '{value}'");
        }
        Commands::AssertTitle { text } => {
            sb.assert_title(text).await?;
            println!("Title is '{text}'");
        }
        Commands::WaitForReadyStateComplete => {
            sb.wait_for_ready_state_complete().await?;
            println!("Ready state complete");
        }
        Commands::WindowPosition => {
            let pos = sb.window_position().await?;
            println!("Window position: x={}, y={}", pos.x, pos.y);
        }
        Commands::IsElementVisible { css } => {
            let visible = sb.is_element_visible(css).await?;
            println!("Element '{css}' is visible: {visible}");
        }
        Commands::IsTextVisible { css, text } => {
            let visible = sb.is_text_visible(text, css).await?;
            println!("Text '{text}' in '{css}' is visible: {visible}");
        }
        Commands::WaitForElementNotVisible { css, timeout } => {
            sb.wait_for_element_not_visible(css, std::time::Duration::from_secs(*timeout))
                .await?;
            println!("Element '{css}' is not visible");
        }
        Commands::IsChecked { css } => {
            let checked = sb.is_checked(css).await?;
            println!("Element '{css}' is checked: {checked}");
        }
        Commands::WaitForElementPresent { css, timeout } => {
            sb.wait_for_element_present(css, std::time::Duration::from_secs(*timeout))
                .await?;
            println!("Element '{css}' is present");
        }
        Commands::Value { css } => println!("Value of '{css}': {}", sb.value(css).await?),
        Commands::IsLinkTextVisible { text } => {
            let visible = sb.is_link_text_visible(text).await?;
            println!("Link text '{text}' is visible: {visible}");
        }
        Commands::IsPartialLinkTextVisible { text } => {
            let visible = sb.is_partial_link_text_visible(text).await?;
            println!("Partial link text '{text}' is visible: {visible}");
        }
        Commands::AssertLinkText { text } => {
            sb.assert_link_text(text).await?;
            println!("Link text '{text}' asserted");
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) async fn run_page_action(
    command: Commands,
    sb: &mut BaseCase,
) -> Result<(), Box<dyn std::error::Error>> {
    if try_run_page_navigation_or_capture(&command, sb).await?
        || try_run_page_element_action(&command, sb).await?
        || try_run_page_state_or_alert(&command, sb).await?
        || try_run_page_query_or_assert(&command, sb).await?
    {
        return Ok(());
    }
    Err("internal error: non-page command passed to run_page_action".into())
}
