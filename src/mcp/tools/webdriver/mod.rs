//! Tool handlers shared by the two WebDriver servers.
//!
//! The `driver` server mirrors upstream's `Driver()` tools and the `sb` server
//! its `SB()` tools. Both drive a [`BaseCase`], so most tools are the same
//! handler registered under both.
//!
//! `BaseCase` methods act at once, while the tools promise to wait up to a
//! timeout for the element, so every handler that takes a `timeout` waits for
//! the element to be visible first and then acts.

mod actions;
mod files_scripts;
mod session;
mod storage_windows;
#[cfg(test)]
mod tests;
mod waits;

use std::time::Duration;

use serde_json::Value;

use super::ctx::{Closeable, Ctx};
use super::devtools::DevSession;
use super::network_watch::FailureDrain;
use super::tool::{Args, Output, ToolError};
use crate::api::base_case::BaseCase;
use crate::error::SeleniumBaseError;

pub(in crate::mcp) use actions::{
    choose_file, clear_input, click_element, click_if_visible, click_link,
    click_nth_visible_element, click_visible_elements, context_click, double_click, drag_and_drop,
    find_elements_count, get_attribute, get_current_url, get_element_html, get_origin,
    get_page_source, get_text, get_title, get_user_agent, go_back, go_forward, hover_and_click,
    is_element_clickable, is_element_present, is_element_visible, is_selected, is_text_visible,
    nested_click, open_url, refresh_page, select_option_by_index, select_option_by_text,
    select_option_by_value, set_value, submit, type_text,
};
pub(in crate::mcp) use files_scripts::{
    download_file, evaluate, execute_script, flash, highlight, print_to_pdf, save_page_source,
    save_screenshot, save_screenshot_file, sleep,
};
pub(crate) use session::parse_plugins_subset;
pub(in crate::mcp) use session::{
    close_browser, devtools_endpoint_tool, page_info_tool, start_browser, start_schema,
};
pub(in crate::mcp) use storage_windows::{
    activate_cdp_mode, delete_all_cookies, enter_mfa_code, get_cookies, get_local_storage_item,
    get_mfa_code, get_session_storage_item, get_window_rect, load_cookies, maximize_window,
    minimize_window, open_new_tab, save_cookies, scroll_down, scroll_into_view, scroll_to_bottom,
    scroll_to_top, scroll_up, set_local_storage_item, set_session_storage_item, solve_captcha,
    switch_to_default_content, switch_to_default_window, switch_to_frame, switch_to_newest_tab,
};
pub(in crate::mcp) use waits::{
    assert_element, assert_element_not_visible, assert_element_present, assert_exact_text,
    assert_no_404_errors, assert_no_js_errors, assert_text, assert_title, assert_url,
    assert_url_contains, wait_for_element, wait_for_element_absent, wait_for_element_not_visible,
    wait_for_element_present, wait_for_text,
};

pub(super) const DEFAULT_ELEMENT_TIMEOUT_SECS: f64 = 5.0;

impl Closeable for BaseCase {
    async fn close(mut self) {
        // The server is shutting down; there is nobody left to report to.
        if let Err(error) = self.quit().await {
            tracing::debug!(%error, "ignored browser quit error during MCP server shutdown");
        }
    }
}

impl DevSession for BaseCase {
    fn engine(&self) -> &'static str {
        "webdriver"
    }

    async fn evaluate(&mut self, expression: &str) -> Result<Value, SeleniumBaseError> {
        self.execute_script(&format!("return {expression};")).await
    }

    async fn screenshot(&mut self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.screenshot_as_png().await
    }

    async fn cookie_names(&mut self) -> Result<Vec<String>, SeleniumBaseError> {
        // `get_cookies` lists the cookies of the page in every mode, HttpOnly ones included.
        Ok(self
            .cookies()
            .await?
            .into_iter()
            .map(|cookie| cookie.name)
            .collect())
    }

    /// Returns uncaught JavaScript errors observed by the active engine (Pure
    /// CDP page errors, `BiDi` `log.entryAdded`, Chromium browser logs, or the
    /// in-page collector shim), falling back to an empty list when the driver
    /// does not expose a log endpoint.
    async fn page_errors(&mut self) -> Result<Vec<String>, SeleniumBaseError> {
        match self.js_errors().await {
            Ok(errors) => Ok(errors),
            Err(error) => {
                tracing::debug!(%error, "could not read JS errors from active browser engine");
                Ok(Vec::new())
            }
        }
    }

    async fn watch_network(&mut self) -> Result<bool, SeleniumBaseError> {
        let key = std::ptr::from_ref(self) as usize;
        let pure_page = self.pure_cdp_page();
        if super::network_watch::is_watching_network(
            key,
            pure_page.as_ref().map(crate::sb_cdp::Page::id),
        ) {
            return Ok(true);
        }
        let source = if let Some(page) = pure_page {
            super::network_watch::NetworkWatchSource::PureCdp(page)
        } else if let Ok(rx) = self.bidi_listen_network().await {
            super::network_watch::NetworkWatchSource::Bidi(rx)
        } else if let Ok(endpoint) = self.devtools_endpoint().await {
            let current_url = match self.current_url().await {
                Ok(url) => Some(url),
                Err(error) => {
                    tracing::debug!(%error, "could not read active URL for CDP target matching");
                    None
                }
            };
            super::network_watch::NetworkWatchSource::DevTools {
                endpoint,
                current_url,
            }
        } else {
            return Err(SeleniumBaseError::unsupported(
                "network failure recording requires Pure CDP, Chromium DevTools, or WebDriver BiDi; \
                 this WebDriver session exposes none of them"
                    .to_owned(),
            ));
        };
        super::network_watch::register_network_watch(key, source).await
    }

    fn network_failures(&mut self, drain: FailureDrain) -> Option<(Vec<Value>, usize)> {
        super::network_watch::session_network_failures(std::ptr::from_ref(self) as usize, drain)
    }
}

/// `BaseCase` waits in whole seconds; round up so half a second still waits.
pub(super) fn whole_seconds(timeout: Duration) -> u64 {
    timeout.as_secs() + u64::from(timeout.subsec_nanos() > 0)
}

/// Waits up to `timeout` for `selector` to be visible.
pub(super) async fn ready(
    case: &BaseCase,
    selector: &str,
    timeout: Duration,
) -> Result<(), ToolError> {
    case.wait_for_element(selector).timeout(timeout).await?;
    Ok(())
}

/// Runs the common shape of a tool: take `selector` and `timeout`, wait for
/// the element, act on it, and report with the returned message.
pub(super) async fn on_element<F>(
    ctx: Ctx<BaseCase>,
    args: Args,
    act: F,
) -> Result<Output, ToolError>
where
    F: AsyncFnOnce(&mut BaseCase, &str, &Args) -> Result<String, SeleniumBaseError>,
{
    let selector = args.selector_text("selector")?;
    let timeout = args.seconds_or("timeout", DEFAULT_ELEMENT_TIMEOUT_SECS)?;
    let mut case = ctx.session().await?;
    ready(case.inner(), selector, timeout).await?;
    Ok(act(case.inner_mut(), selector, &args).await?.into())
}

/// Runs a tool that needs the session but no element.
pub(super) async fn on_case<F>(ctx: Ctx<BaseCase>, act: F) -> Result<Output, ToolError>
where
    F: AsyncFnOnce(&mut BaseCase) -> Result<String, SeleniumBaseError>,
{
    let mut case = ctx.session().await?;
    Ok(act(case.inner_mut()).await?.into())
}

pub(super) fn tool_arg_error(error: ToolError) -> SeleniumBaseError {
    SeleniumBaseError::invalid_config(format!("{error:#}")).with_source(error)
}

/// Lets a handler that reads `selector` serve a tool whose argument has a
/// more specific name.
pub(super) fn rename(mut args: Args, from: &str, to: &str) -> Args {
    args.rename(from, to);
    args
}

pub(super) async fn is_existing_file(path: &std::path::Path) -> Result<bool, SeleniumBaseError> {
    match tokio::fs::metadata(path).await {
        Ok(meta) => Ok(meta.is_file()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub(in crate::mcp) fn selector_prop() -> super::schema::Prop {
    super::schema::Prop::string("CSS selector or XPath")
}

pub(in crate::mcp) fn timeout_prop(default: f64) -> super::schema::Prop {
    super::Prop::number("Seconds to wait for the element")
        .min(0.0)
        .default(default)
}
