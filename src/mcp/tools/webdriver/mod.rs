//! WebDriver MCP tool handlers backing the `sb` server on [`BaseCase`].
//!
//! `BaseCase` methods act at once, while the tools promise to wait up to a
//! timeout for the element, so every handler that takes a `timeout` waits for
//! the element to be visible first and then acts.

mod actions;
#[path = "../../sb/assertions.rs"]
mod assertions;
#[path = "../../sb/challenges.rs"]
mod challenges;
#[path = "../../sb/interaction/clicks.rs"]
mod clicks;
#[path = "../../sb/interaction/elements.rs"]
mod elements;
#[path = "../../sb/files.rs"]
mod files;
mod files_scripts;
#[path = "../../sb/interaction/forms.rs"]
mod forms;
#[path = "../../sb/browser/navigation.rs"]
mod navigation;
#[path = "../../sb/browser/page.rs"]
mod page;
#[path = "../../sb/interaction/pointer.rs"]
mod pointer;
#[path = "../../sb/presentation.rs"]
mod presentation;
#[path = "../../sb/script.rs"]
mod script;
#[path = "../../sb/interaction/scrolling.rs"]
mod scrolling;
mod session;
#[path = "../../sb/browser/session.rs"]
mod session_tools;
#[path = "../../sb/browser/storage.rs"]
mod storage;
mod storage_windows;
#[cfg(test)]
mod tests;
#[path = "../../sb/waits.rs"]
mod wait_tools;
mod waits;
#[path = "../../sb/browser/windows.rs"]
mod windows;

use std::time::Duration;

use serde_json::Value;

#[cfg(test)]
use session::start_schema;

use crate::api::base_case::BaseCase;
use crate::error::SeleniumBaseError;
use crate::mcp::devtools::DevSession;
use crate::mcp::network_watch::FailureDrain;
use crate::mcp::schema::Prop;
use crate::mcp::tool::{Args, Output, ToolError};
use crate::mcp::{Closeable, Ctx, ToolDef};

const DEFAULT_ELEMENT_TIMEOUT_SECS: f64 = 5.0;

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
        if crate::mcp::network_watch::is_watching_network(
            key,
            pure_page.as_ref().map(crate::sb_cdp::Page::id),
        ) {
            return Ok(true);
        }
        let source = if let Some(page) = pure_page {
            crate::mcp::network_watch::NetworkWatchSource::PureCdp(page)
        } else if let Ok(rx) = self.bidi_listen_network().await {
            crate::mcp::network_watch::NetworkWatchSource::Bidi(rx)
        } else if let Ok(endpoint) = self.devtools_endpoint().await {
            let current_url = match self.current_url().await {
                Ok(url) => Some(url),
                Err(error) => {
                    tracing::debug!(%error, "could not read active URL for CDP target matching");
                    None
                }
            };
            crate::mcp::network_watch::NetworkWatchSource::DevTools {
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
        crate::mcp::network_watch::register_network_watch(key, source).await
    }

    fn network_failures(&mut self, drain: FailureDrain) -> Option<(Vec<Value>, usize)> {
        crate::mcp::network_watch::session_network_failures(
            std::ptr::from_ref(self) as usize,
            drain,
        )
    }
}

/// `BaseCase` waits in whole seconds; round up so half a second still waits.
fn whole_seconds(timeout: Duration) -> u64 {
    timeout.as_secs() + u64::from(timeout.subsec_nanos() > 0)
}

/// Waits up to `timeout` for `selector` to be visible.
async fn ready(case: &BaseCase, selector: &str, timeout: Duration) -> Result<(), ToolError> {
    case.wait_for_element(selector).timeout(timeout).await?;
    Ok(())
}

/// Runs the common shape of a tool: take `selector` and `timeout`, wait for
/// the element, act on it, and report with the returned message.
async fn on_element<F>(ctx: Ctx<BaseCase>, args: Args, act: F) -> Result<Output, ToolError>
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
async fn on_case<F>(ctx: Ctx<BaseCase>, act: F) -> Result<Output, ToolError>
where
    F: AsyncFnOnce(&mut BaseCase) -> Result<String, SeleniumBaseError>,
{
    let mut case = ctx.session().await?;
    Ok(act(case.inner_mut()).await?.into())
}

fn tool_arg_error(error: ToolError) -> SeleniumBaseError {
    SeleniumBaseError::invalid_config(format!("{error:#}")).with_source(error)
}

/// Lets a handler that reads `selector` serve a tool whose argument has a
/// more specific name.
fn rename(mut args: Args, from: &str, to: &str) -> Args {
    args.rename(from, to);
    args
}

async fn is_existing_file(path: &std::path::Path) -> Result<bool, SeleniumBaseError> {
    match tokio::fs::metadata(path).await {
        Ok(meta) => Ok(meta.is_file()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn selector_prop() -> Prop {
    Prop::string("CSS selector or XPath")
}

fn timeout_prop(default: f64) -> Prop {
    Prop::number("Seconds to wait for the element")
        .min(0.0)
        .default(default)
}

pub(super) fn tools() -> Vec<ToolDef<BaseCase>> {
    [
        session_tools::tools(),
        navigation::tools(),
        page::tools(),
        elements::tools(),
        clicks::tools(),
        forms::tools(),
        pointer::tools(),
        wait_tools::tools(),
        assertions::tools(),
        storage::tools(),
        scrolling::tools(),
        windows::tools(),
        challenges::tools(),
        files::tools(),
        script::tools(),
        presentation::tools(),
    ]
    .into_iter()
    .flatten()
    .collect()
}
