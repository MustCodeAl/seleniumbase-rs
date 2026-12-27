//! Tool handlers shared by the two WebDriver servers.
//!
//! The `driver` server mirrors upstream's `Driver()` tools and the `sb` server
//! its `SB()` tools. Both drive a [`BaseCase`], so most tools are the same
//! handler registered under both.
//!
//! `BaseCase` methods act at once, while the tools promise to wait up to a
//! timeout for the element, so every handler that takes a `timeout` waits for
//! the element to be visible first and then acts.

use std::time::Duration;

use serde_json::{Value, json};

use super::ctx::{Closeable, Ctx, Started, ToolDef};
use super::devtools::DevSession;
use super::schema::Schema;
use super::support::{json_output, nonempty, write_file};
use super::tool::{Args, Effect, Output, ToolError};
use crate::api::base_case::BaseCase;
use crate::browser::config::{Browser, BrowserConfig, DriverMode};
use crate::common::{DOWNLOAD_CONNECT_TIMEOUT, DOWNLOAD_READ_TIMEOUT};
use crate::config::plugins::PluginSelection;
use crate::error::SeleniumBaseError;

/// The largest download the server will write to disk, in bytes.
const MAX_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;

/// The most loops one `highlight` call may play (each takes about 0.2 s).
const MAX_HIGHLIGHT_LOOPS: usize = 100;
const DEFAULT_ELEMENT_TIMEOUT_SECS: f64 = 5.0;
const DEFAULT_SCROLL_PERCENT: i64 = 25;
const PERCENT_DIVISOR: f64 = 100.0;
const DEFAULT_HIGHLIGHT_LOOPS: usize = 4;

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

    fn network_failures(&mut self, clear: bool) -> Option<(Vec<Value>, usize)> {
        let drain = if clear {
            super::network_watch::FailureDrain::Clear
        } else {
            super::network_watch::FailureDrain::Keep
        };
        super::network_watch::session_network_failures(std::ptr::from_ref(self) as usize, drain)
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

/// Parses an optional `plugins` string-array argument as a subset of the
/// operator's enabled [`PluginSelection`], preserving operator plugin options
/// and refusing any plugin not enabled by the operator.
pub(crate) fn parse_plugins_subset(
    args: &Args,
    operator: &PluginSelection,
) -> Result<Option<PluginSelection>, ToolError> {
    let Some(raw) = args.value("plugins") else {
        return Ok(None);
    };
    let Some(items) = raw.as_array() else {
        return Err(ToolError::invalid(
            "plugins",
            "expected an array of plugin name strings",
        ));
    };
    let enabled_list = || {
        if operator.enabled().is_empty() {
            "none".to_owned()
        } else {
            operator.enabled().join(", ")
        }
    };
    let mut subset = PluginSelection::new();
    for item in items {
        let Some(name) = item.as_str().map(str::trim).filter(|name| !name.is_empty()) else {
            return Err(ToolError::invalid(
                "plugins",
                "each element of `plugins` must be a non-empty string",
            ));
        };
        if !operator.enabled().iter().any(|enabled| enabled == name) {
            return Err(ToolError::invalid(
                "plugins",
                format!(
                    "the plugin `{name}` is not enabled for this server: the operator turns \
                     plugins on with `sbrs-mcp --plugin NAME` and no tool argument adds one \
                     (enabled: {})",
                    enabled_list()
                ),
            ));
        }
        if !subset.enabled().iter().any(|chosen| chosen == name) {
            subset = subset.enable(name);
            if let Some(options) = operator.options_of(name) {
                subset = subset.options(name, options.clone());
            }
        }
    }
    Ok(Some(subset))
}

const WEBDRIVER_BROWSER_CHOICES: &[&str] = &[
    "chrome", "chromium", "edge", "brave", "opera", "vivaldi", "firefox", "safari", "comet", "cft",
    "chs",
];

struct StartBrowserPlan {
    choice: &'static str,
    headless: bool,
    uc: bool,
    builder: crate::browser::config::BrowserConfigBuilder,
}

fn parse_webdriver_browser(choice: &str) -> (&'static str, Browser) {
    match choice {
        "chromium" => ("chromium", Browser::Chromium),
        "edge" => ("edge", Browser::Edge),
        "brave" => ("brave", Browser::Brave),
        "opera" => ("opera", Browser::Opera),
        "vivaldi" => ("vivaldi", Browser::Vivaldi),
        "firefox" => ("firefox", Browser::Firefox),
        "safari" => ("safari", Browser::Safari),
        "comet" => ("comet", Browser::Comet),
        "cft" => ("cft", Browser::ChromeForTesting),
        "chs" => ("chs", Browser::ChromeHeadlessShell),
        _ => ("chrome", Browser::Chrome),
    }
}

fn build_start_browser_plan(args: &Args) -> Result<StartBrowserPlan, ToolError> {
    let raw_choice = args.choice("browser", WEBDRIVER_BROWSER_CHOICES, "chrome")?;
    let headless = args
        .opt_bool("headless")?
        .unwrap_or(cfg!(target_os = "linux"));
    let incognito = args.bool_or("incognito", /* default = */ false)?;
    let guest = args.bool_or("guest_mode", /* default = */ false)?;
    if incognito && guest {
        return Err(ToolError::invalid(
            "guest_mode",
            "cannot be combined with incognito",
        ));
    }

    let (choice, browser) = parse_webdriver_browser(raw_choice);
    let chromium_family = browser.is_chromium_based();
    // Undetected mode is supported on every Chromium browser except chrome-headless-shell.
    let uc = args.bool_or("uc", /* default = */ true)?
        && chromium_family
        && browser != Browser::ChromeHeadlessShell;

    let mut builder = BrowserConfig::from_env()?
        .into_builder()
        .browser(browser)
        .headless(headless);
    if uc {
        builder = builder.mode(DriverMode::Uc);
    }
    builder = builder.ad_block(args.bool_or("ad_block", /* default = */ false)?);
    if incognito {
        builder = builder.incognito(true);
    }
    if chromium_family && guest {
        builder = builder.guest_mode(true);
    }
    if let Some(proxy) = nonempty(args, "proxy")? {
        builder = builder.proxy(proxy);
    }
    Ok(StartBrowserPlan {
        choice,
        headless,
        uc,
        builder,
    })
}

pub(super) async fn start_browser(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let plan = build_start_browser_plan(&args)?;
    let requested_plugins = ctx.with_plugins(|operator| parse_plugins_subset(&args, operator))?;
    #[cfg_attr(
        not(feature = "plugins"),
        expect(unused_mut, reason = "mutated only when plugins feature is enabled")
    )]
    let mut config = ctx.configure_webdriver_build(plan.builder)?;
    if let Some(subset) = requested_plugins {
        subset.ensure_supported()?;
        #[cfg(feature = "plugins")]
        {
            config.plugins = crate::plugin_host::build(&subset)?.into();
        }
    }

    let started = ctx
        .start(async move { Ok::<_, ToolError>(Box::pin(BaseCase::new(config)).await?) })
        .await?;
    Ok(match started {
        Started::Created => {
            format!(
                "Started WebDriver session (browser={}, headless={}, uc={}).",
                plan.choice, plan.headless, plan.uc
            )
        }
        Started::AlreadyRunning => {
            "A browser session is already running. Call close_browser first.".to_owned()
        }
    }
    .into())
}

pub(super) async fn close_browser(ctx: Ctx<BaseCase>, _args: Args) -> Result<Output, ToolError> {
    if let Some(guard) = ctx.try_session().await {
        super::network_watch::clear_session_monitors(std::ptr::from_ref(guard.inner()) as usize);
    }
    let Some(mut case) = ctx.take().await else {
        return Ok("No browser session was running.".into());
    };
    case.quit().await?;
    Ok("Browser closed.".into())
}

/// The `get_devtools_endpoint` tool, for the WebDriver servers (`sb` and `driver`).
pub(super) fn devtools_endpoint_tool() -> ToolDef<BaseCase> {
    ToolDef::new(
        "get_devtools_endpoint",
        "Get DevTools Endpoint",
        "Report the DevTools endpoint of the running Chromium browser (HTTP address and browser \
         WebSocket URL) and ready-made MCP client configs for chrome-devtools-mcp or Playwright \
         MCP. Reports running=false when no browser runs.",
        Effect::Observe,
        Schema::new(),
        |ctx, _| get_devtools_endpoint(ctx),
    )
}

async fn get_devtools_endpoint(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    let Some(guard) = ctx.try_session().await else {
        return Ok(json!({
            "running": false,
            "hint": "Call start_browser first; the endpoint exists only while a browser runs.",
        })
        .into());
    };
    let endpoint = guard.inner().devtools_endpoint().await?;
    drop(guard);
    let mut answer = endpoint.to_json();
    answer["running"] = json!(true);
    Ok(answer.into())
}

/// The `get_page_info` tool, for the servers that offer it (`sb` and `driver`).
pub(super) fn page_info_tool() -> ToolDef<BaseCase> {
    ToolDef::new(
        "get_page_info",
        "Get Page Info",
        "Report whether a browser is running and, if so, the page's URL, title, origin and user \
         agent.",
        Effect::Observe,
        Schema::new(),
        get_page_info,
    )
}

async fn get_page_info(ctx: Ctx<BaseCase>, _args: Args) -> Result<Output, ToolError> {
    let Some(mut guard) = ctx.try_session().await else {
        return Ok(json!({ "running": false }).into());
    };
    let case = guard.inner_mut();
    let info = async {
        Ok::<_, SeleniumBaseError>(json!({
            "running": true,
            "url": case.current_url().await?,
            "title": case.title().await?,
            "origin": case.origin().await?,
            "user_agent": case.user_agent().await?,
        }))
    }
    .await;
    Ok(info
        .unwrap_or_else(|error| json!({ "running": false, "error": error.to_string() }))
        .into())
}

pub(super) async fn open_url(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let url = args.str("url")?;
    ctx.session().await?.inner_mut().open(url).await?;
    Ok(format!("Navigated to {url}").into())
}

pub(super) async fn refresh_page(ctx: Ctx<BaseCase>, _args: Args) -> Result<Output, ToolError> {
    on_case(ctx, async |case| {
        case.refresh().await?;
        Ok("Page refreshed.".to_owned())
    })
    .await
}

pub(super) async fn go_back(ctx: Ctx<BaseCase>, _args: Args) -> Result<Output, ToolError> {
    on_case(ctx, async |case| {
        case.go_back().await?;
        Ok("Navigated back.".to_owned())
    })
    .await
}

pub(super) async fn go_forward(ctx: Ctx<BaseCase>, _args: Args) -> Result<Output, ToolError> {
    on_case(ctx, async |case| {
        case.go_forward().await?;
        Ok("Navigated forward.".to_owned())
    })
    .await
}

pub(super) async fn get_current_url(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    on_case(ctx, async |case| case.current_url().await).await
}

pub(super) async fn get_title(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    on_case(ctx, async |case| case.title().await).await
}

pub(super) async fn get_origin(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    on_case(ctx, async |case| case.origin().await).await
}

pub(super) async fn get_user_agent(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    on_case(ctx, async |case| case.user_agent().await).await
}

pub(super) async fn get_page_source(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    on_case(ctx, async |case| case.page_source().await).await
}

pub(super) async fn get_text(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let selector = args.selector_text_or("selector", "body")?;
    let case = ctx.session().await?;
    Ok(case.inner().text(selector).await?.into())
}

pub(super) async fn get_element_html(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let mut case = ctx.session().await?;
    let element = case.inner_mut().find_element(selector).await?;
    Ok(element.html().await?.into())
}

pub(super) async fn get_attribute(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let attribute = args.str("attribute")?;
    let mut case = ctx.session().await?;
    Ok(Output::Json(
        case.inner_mut()
            .attribute(selector, attribute)
            .await?
            .map_or(Value::Null, Value::String),
    ))
}

pub(super) async fn find_elements_count(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let mut case = ctx.session().await?;
    Ok(Output::Json(json!(
        case.inner_mut().find_elements(selector).await?.len()
    )))
}

pub(super) async fn is_element_present(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let case = ctx.session().await?;
    Ok(Output::Json(Value::Bool(
        case.inner().is_element_present(selector).await?,
    )))
}

pub(super) async fn is_element_visible(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let case = ctx.session().await?;
    Ok(Output::Json(Value::Bool(
        case.inner().is_element_visible(selector).await?,
    )))
}

pub(super) async fn is_element_clickable(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let case = ctx.session().await?;
    Ok(Output::Json(Value::Bool(
        case.inner().is_element_clickable(selector).await?,
    )))
}

pub(super) async fn is_text_visible(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let text = args.str("text")?;
    let selector = args.selector_text_or("selector", "html")?;
    let case = ctx.session().await?;
    Ok(Output::Json(Value::Bool(
        case.inner().is_text_visible(text, selector).await?,
    )))
}

pub(super) async fn is_selected(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let case = ctx.session().await?;
    Ok(Output::Json(Value::Bool(
        case.inner().is_selected(selector).await?,
    )))
}

pub(super) async fn click_element(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    on_element(ctx, args, async |case, selector, _| {
        case.click(selector).await?;
        Ok(format!("Clicked {selector}"))
    })
    .await
}

pub(super) async fn click_if_visible(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    ctx.session()
        .await?
        .inner_mut()
        .click_if_visible(selector)
        .await?;
    Ok(format!("click_if_visible ran for {selector}").into())
}

pub(super) async fn click_visible_elements(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let limit = args.opt_usize("limit")?.unwrap_or(0);
    let mut guard = ctx.session().await?;
    let case = guard.inner_mut();
    if limit == 0 {
        case.click_visible_elements(selector).await?;
    } else {
        let mut clicked = 0;
        for element in case.find_elements(selector).await? {
            if clicked == limit {
                break;
            }
            if element.is_visible().await? {
                element.click().await?;
                clicked += 1;
            }
        }
    }
    Ok(format!("Clicked visible elements matching {selector}").into())
}

pub(super) async fn click_nth_visible_element(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let number = args
        .opt_usize("number")?
        .filter(|number| *number >= 1)
        .ok_or_else(|| ToolError::invalid("number", "counts from 1"))?;
    ctx.session()
        .await?
        .inner_mut()
        .click_nth_visible_element(selector, number)
        .await?;
    Ok(format!("Clicked visible element #{number} matching {selector}").into())
}

pub(super) async fn click_link(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let text = args.str("link_text")?;
    ctx.session()
        .await?
        .inner_mut()
        .click_link_text(text)
        .await?;
    Ok(format!("Clicked link with text '{text}'").into())
}

pub(super) async fn double_click(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    on_element(ctx, args, async |case, selector, _| {
        case.double_click(selector).await?;
        Ok(format!("Double-clicked {selector}"))
    })
    .await
}

pub(super) async fn context_click(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    ctx.session()
        .await?
        .inner_mut()
        .context_click(selector)
        .await?;
    Ok(format!("Right-clicked {selector}").into())
}

fn tool_arg_error(error: ToolError) -> SeleniumBaseError {
    SeleniumBaseError::invalid_config(format!("{error:#}")).with_source(error)
}

pub(super) async fn type_text(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    on_element(ctx, args, async |case, selector, args| {
        let text = args.str("text").map_err(tool_arg_error)?;
        if args
            .bool_or("clear_first", /* default = */ true)
            .map_err(tool_arg_error)?
        {
            case.type_text(selector, text).await?;
            Ok(format!("Typed into {selector} after clearing the field."))
        } else {
            case.send_keys(selector, text).await?;
            Ok(format!("Typed into {selector}"))
        }
    })
    .await
}

pub(super) async fn set_value(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    args.str("text")?;
    on_element(ctx, args, async |case, selector, args| {
        let text = args.str("text").map_err(tool_arg_error)?;
        case.set_value(selector, text).await?;
        Ok(format!("Set value of {selector}"))
    })
    .await
}

pub(super) async fn clear_input(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    on_element(ctx, args, async |case, selector, _| {
        case.clear(selector).await?;
        Ok(format!("Cleared {selector}"))
    })
    .await
}

pub(super) async fn submit(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    on_element(ctx, args, async |case, selector, _| {
        case.submit(selector).await?;
        Ok(format!("Submitted form via {selector}"))
    })
    .await
}

pub(super) async fn select_option_by_text(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let option = args.str("option")?.to_owned();
    let args = rename(args, "dropdown_selector", "selector");
    on_element(ctx, args, async |case, selector, _| {
        case.select_option_by_text(selector, &option).await?;
        Ok(format!("Selected text '{option}' in {selector}"))
    })
    .await
}

pub(super) async fn select_option_by_value(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let option = args.str("option")?.to_owned();
    let args = rename(args, "dropdown_selector", "selector");
    on_element(ctx, args, async |case, selector, _| {
        case.select_option_by_value(selector, &option).await?;
        Ok(format!("Selected value '{option}' in {selector}"))
    })
    .await
}

pub(super) async fn select_option_by_index(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let option = args.scalar("option")?;
    let index: usize = option
        .trim()
        .parse()
        .ok()
        .ok_or_else(|| ToolError::invalid("option", "an index must be a whole number"))?;
    let args = rename(args, "dropdown_selector", "selector");
    on_element(ctx, args, async |case, selector, _| {
        case.select_option_by_index(selector, index).await?;
        Ok(format!("Selected index {index} in {selector}"))
    })
    .await
}

/// Lets a handler that reads `selector` serve a tool whose argument has a
/// more specific name.
fn rename(mut args: Args, from: &str, to: &str) -> Args {
    args.rename(from, to);
    args
}

pub(super) async fn hover_and_click(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let hover = args.str("hover_selector")?;
    let click = args.str("click_selector")?;
    ctx.session()
        .await?
        .inner_mut()
        .hover_and_click(hover, click)
        .await?;
    Ok(format!("Hovered {hover} then clicked {click}").into())
}

pub(super) async fn drag_and_drop(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let drag = args.str("drag_selector")?;
    let drop = args.str("drop_selector")?;
    ctx.session()
        .await?
        .inner_mut()
        .drag_and_drop(drag, drop)
        .await?;
    Ok(format!("Dragged {drag} onto {drop}").into())
}

pub(super) async fn nested_click(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let parent = args.str("parent_selector")?;
    let selector = args.selector_text("selector")?;
    ctx.session()
        .await?
        .inner_mut()
        .nested_click(parent, selector)
        .await?;
    Ok(format!("Clicked {selector} inside {parent}").into())
}

async fn is_existing_file(path: &std::path::Path) -> Result<bool, SeleniumBaseError> {
    match tokio::fs::metadata(path).await {
        Ok(meta) => Ok(meta.is_file()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub(super) async fn choose_file(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let path = args.str("file_path")?.to_owned();
    if !is_existing_file(std::path::Path::new(&path)).await? {
        return Err(ToolError::invalid(
            "file_path",
            "no such file on this machine",
        ));
    }
    on_element(ctx, args, async |case, selector, _| {
        case.choose_file(selector, &path).await?;
        Ok(format!("Set file input {selector} to {path}"))
    })
    .await
}

/// `wait_for_element` waits for visibility; the two servers differ only in the
/// default timeout.
pub(super) async fn wait_for_element(
    ctx: Ctx<BaseCase>,
    args: Args,
    default_timeout: f64,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let timeout = args.seconds_or("timeout", default_timeout)?;
    ready(ctx.session().await?.inner(), selector, timeout).await?;
    Ok(format!("Element {selector} appeared.").into())
}

pub(super) async fn wait_for_element_present(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let timeout = whole_seconds(args.seconds_or("timeout", DEFAULT_ELEMENT_TIMEOUT_SECS)?);
    ctx.session()
        .await?
        .inner()
        .wait_for_element_present(selector, timeout)
        .await?;
    Ok(format!("Element {selector} is present.").into())
}

pub(super) async fn wait_for_element_not_visible(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let timeout = whole_seconds(args.seconds_or("timeout", DEFAULT_ELEMENT_TIMEOUT_SECS)?);
    ctx.session()
        .await?
        .inner_mut()
        .wait_for_element_not_visible(selector, timeout)
        .await?;
    Ok(format!("Element {selector} is no longer visible.").into())
}

pub(super) async fn wait_for_element_absent(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let timeout = whole_seconds(args.seconds_or("timeout", DEFAULT_ELEMENT_TIMEOUT_SECS)?);
    ctx.session()
        .await?
        .inner()
        .wait_for_element_absent(selector, timeout)
        .await?;
    Ok(format!("Element {selector} is now absent.").into())
}

pub(super) async fn wait_for_text(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let text = args.str("text")?;
    let selector = args.selector_text_or("selector", "html")?;
    let timeout = whole_seconds(args.seconds_or("timeout", DEFAULT_ELEMENT_TIMEOUT_SECS)?);
    ctx.session()
        .await?
        .inner()
        .wait_for_text(text, selector, timeout)
        .await?;
    Ok(format!("Text '{text}' appeared in {selector}.").into())
}

pub(super) async fn assert_element(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let timeout = args.seconds_or("timeout", DEFAULT_ELEMENT_TIMEOUT_SECS)?;
    let guard = ctx.session().await?;
    let case = guard.inner();
    ready(case, selector, timeout).await?;
    case.assert_element(selector).await?;
    Ok(format!("Confirmed {selector} is visible.").into())
}

pub(super) async fn assert_element_present(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let timeout = whole_seconds(args.seconds_or("timeout", DEFAULT_ELEMENT_TIMEOUT_SECS)?);
    let guard = ctx.session().await?;
    let case = guard.inner();
    case.wait_for_element_present(selector, timeout).await?;
    case.assert_element_present(selector).await?;
    Ok(format!("Confirmed {selector} is present.").into())
}

pub(super) async fn assert_element_not_visible(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let timeout = whole_seconds(args.seconds_or("timeout", DEFAULT_ELEMENT_TIMEOUT_SECS)?);
    let mut guard = ctx.session().await?;
    let case = guard.inner_mut();
    case.wait_for_element_not_visible(selector, timeout).await?;
    case.assert_element_not_visible(selector).await?;
    Ok(format!("Confirmed {selector} is not visible.").into())
}

pub(super) async fn assert_text(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let text = args.str("text")?;
    let selector = nonempty(&args, "selector")?.unwrap_or("html");
    let timeout = whole_seconds(args.seconds_or("timeout", DEFAULT_ELEMENT_TIMEOUT_SECS)?);
    let guard = ctx.session().await?;
    let case = guard.inner();
    case.wait_for_text(text, selector, timeout).await?;
    case.assert_text(text, selector).await?;
    Ok(format!("Confirmed '{text}' is present in {selector}.").into())
}

pub(super) async fn assert_exact_text(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let text = args.str("text")?;
    let selector = args.selector_text_or("selector", "html")?;
    let timeout = whole_seconds(args.seconds_or("timeout", DEFAULT_ELEMENT_TIMEOUT_SECS)?);
    let guard = ctx.session().await?;
    let case = guard.inner();
    case.wait_for_exact_text_visible(text, selector, timeout)
        .await?;
    case.assert_exact_text(text, selector).await?;
    Ok(format!("Confirmed {selector} text is exactly '{text}'.").into())
}

pub(super) async fn assert_title(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let title = args.str("title")?;
    ctx.session().await?.inner().assert_title(title).await?;
    Ok(format!("Confirmed title is '{title}'.").into())
}

pub(super) async fn assert_url(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let url = args.str("url")?;
    ctx.session().await?.inner().assert_url(url).await?;
    Ok(format!("Confirmed URL is '{url}'.").into())
}

pub(super) async fn assert_url_contains(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let substring = args.str("substring")?;
    ctx.session()
        .await?
        .inner()
        .assert_url_contains(substring)
        .await?;
    Ok(format!("Confirmed URL contains '{substring}'.").into())
}

pub(super) async fn assert_no_404_errors(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    ctx.session()
        .await?
        .inner_mut()
        .assert_no_404_errors()
        .await?;
    Ok("Confirmed no broken (404) links.".into())
}

pub(super) async fn assert_no_js_errors(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    ctx.session().await?.inner().assert_no_js_errors().await?;
    Ok("Confirmed no JS errors.".into())
}

pub(super) async fn get_cookies(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    json_output(ctx.session().await?.inner().cookies().await?)
}

pub(super) async fn delete_all_cookies(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    ctx.session()
        .await?
        .inner_mut()
        .delete_all_cookies()
        .await?;
    Ok("All cookies deleted.".into())
}

pub(super) async fn save_cookies(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let (path, name) = ctx.cookie_file(args.str_or("name", "cookies.txt")?)?;
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(SeleniumBaseError::from)?;
    }
    ctx.session()
        .await?
        .inner()
        .save_cookies_to_path(&path)
        .await?;
    Ok(format!("Cookies saved to {name}").into())
}

pub(super) async fn load_cookies(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let (path, name) = ctx.cookie_file(args.str_or("name", "cookies.txt")?)?;
    if !is_existing_file(&path).await? {
        return Err(ToolError::Refused(format!(
            "{name} does not exist in the cookie directory"
        )));
    }
    ctx.session()
        .await?
        .inner_mut()
        .load_cookies_from_path(&path, crate::CookieExpiry::Saved)
        .await?;
    Ok(format!("Cookies loaded from {name}").into())
}

pub(super) async fn get_local_storage_item(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let key = args.str("key")?;
    Ok(Output::Json(
        ctx.session().await?.inner().local_storage_item(key).await?,
    ))
}

pub(super) async fn set_local_storage_item(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let (key, value) = (args.str("key")?, args.str("value")?);
    ctx.session()
        .await?
        .inner()
        .set_local_storage_item(key, value)
        .await?;
    Ok(format!("Set localStorage[{key:?}]").into())
}

pub(super) async fn get_session_storage_item(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let key = args.str("key")?;
    Ok(Output::Json(
        ctx.session()
            .await?
            .inner()
            .session_storage_item(key)
            .await?,
    ))
}

pub(super) async fn set_session_storage_item(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let (key, value) = (args.str("key")?, args.str("value")?);
    ctx.session()
        .await?
        .inner()
        .set_session_storage_item(key, value)
        .await?;
    Ok(format!("Set sessionStorage[{key:?}]").into())
}

pub(super) async fn scroll_into_view(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    ctx.session()
        .await?
        .inner_mut()
        .scroll_into_view(selector)
        .await?;
    Ok(format!("Scrolled {selector} into view.").into())
}

pub(super) async fn scroll_to_top(ctx: Ctx<BaseCase>, _args: Args) -> Result<Output, ToolError> {
    ctx.session().await?.inner_mut().scroll_to_top().await?;
    Ok("Scrolled to top.".into())
}

pub(super) async fn scroll_to_bottom(ctx: Ctx<BaseCase>, _args: Args) -> Result<Output, ToolError> {
    ctx.session().await?.inner_mut().scroll_to_bottom().await?;
    Ok("Scrolled to bottom.".into())
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum ScrollDirection {
    Up,
    Down,
}

/// Scrolls by `amount` percent of the window height along `direction`.
async fn scroll_by_percent(
    ctx: Ctx<BaseCase>,
    args: Args,
    direction: ScrollDirection,
) -> Result<Output, ToolError> {
    let amount = args.i64_or("amount", DEFAULT_SCROLL_PERCENT)?;
    if amount < 0 {
        return Err(ToolError::invalid("amount", "cannot be negative"));
    }
    let guard = ctx.session().await?;
    let case = guard.inner();
    let height = case
        .execute_script("return window.innerHeight;")
        .await?
        .as_f64()
        .unwrap_or_default();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "a scroll distance in pixels is far inside both ranges"
    )]
    let pixels = (height * amount as f64 / PERCENT_DIVISOR).round() as i64;
    let delta = match direction {
        ScrollDirection::Up => -pixels,
        ScrollDirection::Down => pixels,
    };
    case.scroll_by_y(delta).await?;
    let way = match direction {
        ScrollDirection::Up => "up",
        ScrollDirection::Down => "down",
    };
    Ok(format!("Scrolled {way} {amount}.").into())
}

pub(super) async fn scroll_up(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    scroll_by_percent(ctx, args, ScrollDirection::Up).await
}

pub(super) async fn scroll_down(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    scroll_by_percent(ctx, args, ScrollDirection::Down).await
}

pub(super) async fn get_window_rect(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    let (x, y, width, height) = ctx.session().await?.inner().window_rect().await?;
    Ok(json!({ "x": x, "y": y, "width": width, "height": height }).into())
}

pub(super) async fn maximize_window(ctx: Ctx<BaseCase>, _args: Args) -> Result<Output, ToolError> {
    ctx.session().await?.inner_mut().maximize_window().await?;
    Ok("Window maximized.".into())
}

pub(super) async fn minimize_window(ctx: Ctx<BaseCase>, _args: Args) -> Result<Output, ToolError> {
    ctx.session().await?.inner().minimize_window().await?;
    Ok("Window minimized.".into())
}

pub(super) async fn open_new_tab(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let switch_to = args.bool_or("switch_to", /* default = */ true)?;
    let mut guard = ctx.session().await?;
    guard
        .inner_mut()
        .open_new_tab()
        .switch_to(switch_to)
        .await?;
    Ok(format!("Opened new tab (switch_to={switch_to})").into())
}

pub(super) async fn switch_to_newest_tab(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    ctx.session()
        .await?
        .inner_mut()
        .switch_to_newest_window()
        .await?;
    Ok("Switched to newest tab.".into())
}

pub(super) async fn switch_to_default_window(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    ctx.session()
        .await?
        .inner_mut()
        .switch_to_default_window()
        .await?;
    Ok("Switched to default (first) tab.".into())
}

pub(super) async fn switch_to_frame(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let selector = args.selector_text_or("selector", "iframe")?;
    ctx.session()
        .await?
        .inner_mut()
        .switch_to_frame(selector)
        .await?;
    Ok(format!("Switched into frame {selector}").into())
}

pub(super) async fn switch_to_default_content(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    ctx.session()
        .await?
        .inner_mut()
        .switch_to_default_content()
        .await?;
    Ok("Switched back to main page.".into())
}

pub(super) async fn activate_cdp_mode(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let url = nonempty(&args, "url")?;
    let mut guard = ctx.session().await?;
    let case = guard.inner_mut();
    case.activate_cdp_mode().await?;
    if let Some(url) = url {
        case.open(url).await?;
    }
    Ok(format!("CDP Mode activated (url={})", url.unwrap_or("none")).into())
}

pub(super) async fn solve_captcha(ctx: Ctx<BaseCase>, _args: Args) -> Result<Output, ToolError> {
    let solved = ctx
        .session()
        .await?
        .inner_mut()
        .solve_captcha_with(&crate::sb_cdp::SolveOptions::default())
        .await?;
    Ok(match solved {
        Some(solved) => format!("Attempted to solve a {} CAPTCHA: {solved}.", solved.captcha),
        None => "No supported CAPTCHA was found on the page.".to_owned(),
    }
    .into())
}

pub(super) async fn get_mfa_code(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let key = args.str("totp_key")?;
    Ok(ctx.session().await?.inner().mfa_code(key)?.into())
}

pub(super) async fn enter_mfa_code(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let (selector, key) = (args.selector_text("selector")?, args.str("totp_key")?);
    ctx.session()
        .await?
        .inner_mut()
        .enter_mfa_code(selector, key)
        .await?;
    Ok(format!("Entered MFA code into {selector}").into())
}

/// Captures a viewport or full-page screenshot.
#[derive(Clone, Copy, Eq, PartialEq)]
enum ScreenshotScope {
    Viewport,
    FullPage,
}

/// Saves a screenshot as `name` in `folder` under the output directory.
async fn save_screenshot_as(
    ctx: &Ctx<BaseCase>,
    folder: Option<&str>,
    name: &str,
    scope: ScreenshotScope,
) -> Result<Output, ToolError> {
    let path = ctx.output_path(folder, name)?;
    let guard = ctx.session().await?;
    let bytes = match scope {
        ScreenshotScope::FullPage => guard.inner().full_page_screenshot_as_png().await?,
        ScreenshotScope::Viewport => guard.inner().screenshot_as_png().await?,
    };
    drop(guard);
    write_file(&path, &bytes).await?;
    Ok(format!("Screenshot saved as {name}").into())
}

pub(super) async fn save_screenshot(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let name = nonempty(&args, "name")?.unwrap_or("screenshot.png");
    let scope = if args.bool_or("full_page", /* default = */ false)? {
        ScreenshotScope::FullPage
    } else {
        ScreenshotScope::Viewport
    };
    save_screenshot_as(&ctx, nonempty(&args, "folder")?, name, scope).await
}

/// The `driver` server's form, which names the file `filename`.
pub(super) async fn save_screenshot_file(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let name = nonempty(&args, "filename")?.unwrap_or("screenshot.png");
    let scope = if args.bool_or("full_page", /* default = */ false)? {
        ScreenshotScope::FullPage
    } else {
        ScreenshotScope::Viewport
    };
    save_screenshot_as(&ctx, None, name, scope).await
}

pub(super) async fn save_page_source(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let name = nonempty(&args, "name")?.unwrap_or("page_source.html");
    let path = ctx.output_path(nonempty(&args, "folder")?, name)?;
    let source = ctx.session().await?.inner().page_source().await?;
    write_file(&path, source.as_bytes()).await?;
    Ok(format!("Page source saved as {name}").into())
}

pub(super) async fn print_to_pdf(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    use base64::Engine as _;

    let name = nonempty(&args, "name")?.unwrap_or("page.pdf");
    let path = ctx.output_path(nonempty(&args, "folder")?, name)?;
    let pdf_options = super::modern::parse_pdf_options(&args)?;
    let guard = ctx.session().await?;
    let case = guard.inner();
    if let Some(opts) = pdf_options {
        let bytes = if let Some(page) = case.pure_cdp_page() {
            page.pdf_with(&opts).await?
        } else {
            let params = super::modern::pdf_options_to_cdp_params(&opts);
            let response = case
                .execute_cdp_with_params("Page.printToPDF", params)
                .await?;
            let encoded = response
                .get("data")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    SeleniumBaseError::unsupported("PDF data missing from CDP response".to_owned())
                })?;
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|error| {
                    SeleniumBaseError::unsupported(format!("Failed to decode PDF: {error:#}"))
                        .with_source(error)
                })?
        };
        drop(guard);
        write_file(&path, &bytes).await?;
    } else {
        if let Some(dir) = path.parent() {
            tokio::fs::create_dir_all(dir)
                .await
                .map_err(SeleniumBaseError::from)?;
        }
        case.print_to_pdf(&path).await?;
    }
    Ok(format!("Page saved as PDF: {name}").into())
}

pub(super) async fn download_file(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let url = args.str("file_url")?;
    let parsed = url::Url::parse(url)
        .ok()
        .ok_or_else(|| ToolError::invalid("file_url", "not a valid URL"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ToolError::invalid(
            "file_url",
            "only http and https are supported",
        ));
    }
    let name = crate::artifacts::download_file_name(url);
    let folder = nonempty(&args, "destination_folder")?.unwrap_or("downloaded_files");
    let path = ctx.output_path(Some(folder), &name)?;

    crate::install_tls_provider();
    let mut response = reqwest::Client::builder()
        .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
        .read_timeout(DOWNLOAD_READ_TIMEOUT)
        .build()
        .map_err(|e| SeleniumBaseError::download(url, format!("{e:#}")).with_source(e))?
        .get(parsed.clone())
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| SeleniumBaseError::download(url, format!("{e:#}")).with_source(e))?;
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| SeleniumBaseError::download(url, format!("{e:#}")).with_source(e))?
    {
        if body.len() as u64 + chunk.len() as u64 > MAX_DOWNLOAD_BYTES {
            return Err(SeleniumBaseError::download(url, "larger than the download limit").into());
        }
        body.extend_from_slice(&chunk);
    }
    write_file(&path, &body).await?;
    Ok(format!("Downloaded {url}").into())
}

/// Evaluates an expression with the DevTools `Runtime.evaluate`, awaiting a
/// returned promise.
pub(super) async fn evaluate(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let expression = args.str("expression")?;
    let response = ctx
        .session()
        .await?
        .inner()
        .execute_cdp_with_params(
            "Runtime.evaluate",
            json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }),
        )
        .await?;
    if let Some(details) = response.get("exceptionDetails") {
        let reason = details["exception"]["description"]
            .as_str()
            .or_else(|| details["text"].as_str())
            .unwrap_or("the expression threw");
        return Err(SeleniumBaseError::assertion_failed(reason.to_owned()).into());
    }
    Ok(Output::Json(response["result"]["value"].clone()))
}

pub(super) async fn execute_script(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let script = args.str("script")?;
    Ok(Output::Json(
        ctx.session().await?.inner().execute_script(script).await?,
    ))
}

pub(super) async fn highlight(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    // Cap loops so a high argument cannot stall the browser session.
    let loops = args
        .opt_usize("loops")?
        .unwrap_or(DEFAULT_HIGHLIGHT_LOOPS)
        .min(MAX_HIGHLIGHT_LOOPS);
    let loops = u32::try_from(loops).unwrap_or(1);
    on_element(ctx, args, async |case, selector, _| {
        case.highlight(selector).loops(loops).await?;
        Ok(format!("Highlighted {selector}"))
    })
    .await
}

pub(super) async fn flash(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let duration = args.seconds_or("duration", 1.0)?;
    ctx.session()
        .await?
        .inner_mut()
        .flash(selector)
        .duration(duration)
        .await?;
    Ok(format!("Flashed {selector}").into())
}

pub(super) async fn sleep(ctx: Ctx<BaseCase>, args: Args) -> Result<Output, ToolError> {
    let seconds = args.seconds_or("seconds", 0.0)?;
    ctx.session()
        .await?
        .inner()
        .sleep(seconds.as_secs_f64())
        .await;
    Ok(format!("Slept {}s", seconds.as_secs_f64()).into())
}

pub(super) fn selector_prop() -> super::schema::Prop {
    super::schema::Prop::string("CSS selector or XPath")
}

pub(super) fn timeout_prop(default: f64) -> super::schema::Prop {
    super::Prop::number("Seconds to wait for the element")
        .min(0.0)
        .default(default)
}

/// The arguments of `start_browser`, which both servers accept.
pub(super) fn start_schema() -> Schema {
    use super::Prop;
    Schema::new()
        .optional(
            "browser",
            Prop::choice(WEBDRIVER_BROWSER_CHOICES, "Which browser").default("chrome"),
        )
        .optional(
            "headless",
            Prop::boolean(
                "Force headless (true) or headed (false); default is headless on Linux only",
            ),
        )
        .optional(
            "uc",
            Prop::boolean(
                "Undetected mode, for sites with bot detection (Chromium-family browsers except chs)",
            )
            .default(true),
        )
        .optional(
            "incognito",
            Prop::boolean("Incognito window").default(false),
        )
        .optional(
            "guest_mode",
            Prop::boolean("Guest profile; cannot be combined with incognito").default(false),
        )
        .optional(
            "ad_block",
            Prop::boolean("Block common ad requests").default(false),
        )
        .optional(
            "proxy",
            Prop::string("SERVER:PORT or USER:PASS@SERVER:PORT"),
        )
        .optional(
            "plugins",
            Prop::string_array(
                "Subset of operator-enabled plugins to activate for this session; omit for all \
                 enabled plugins, pass [] for none",
            ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::webdriver_mock::{MockWebDriver, Reply};

    /// A page with two cookies, one of them `HttpOnly`, which scripts cannot read.
    fn page_with_cookies() -> MockWebDriver {
        MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/cookie") => Reply::Value(json!([
                    {
                        "name": "sid", "value": "s3cret", "path": "/",
                        "httpOnly": true, "secure": true
                    },
                    { "name": "theme", "value": "dark", "path": "/" }
                ])),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    #[tokio::test]
    async fn a_debug_bundle_lists_the_names_of_the_cookies_http_only_ones_too_and_no_values() {
        let driver = page_with_cookies();
        let mut sb = Box::pin(driver.base_case()).await;

        let names = DevSession::cookie_names(&mut sb).await.unwrap();

        assert_eq!(names, ["sid", "theme"]);
    }

    #[test]
    fn start_schema_includes_optional_plugins_string_array() {
        let schema = start_schema().to_json();
        assert_eq!(schema["properties"]["plugins"]["type"], "array");
        assert_eq!(schema["properties"]["plugins"]["items"]["type"], "string");
    }

    #[test]
    fn parse_plugins_subset_selects_operator_subset_and_refuses_unenabled() {
        let operator = PluginSelection::new()
            .enable("shield")
            .enable("block-resources")
            .options("shield", json!({ "level": "strict" }));

        let omitted = Args::new(serde_json::Map::new());
        assert_eq!(parse_plugins_subset(&omitted, &operator).unwrap(), None);

        let mut map = serde_json::Map::new();
        map.insert("plugins".to_owned(), json!(["shield", "shield"]));
        let subset = parse_plugins_subset(&Args::new(map), &operator)
            .unwrap()
            .expect("subset selected");
        assert_eq!(subset.enabled(), ["shield"]);
        assert_eq!(
            subset.options_of("shield"),
            Some(&json!({ "level": "strict" }))
        );

        let mut empty_map = serde_json::Map::new();
        empty_map.insert("plugins".to_owned(), json!([]));
        let none = parse_plugins_subset(&Args::new(empty_map), &operator)
            .unwrap()
            .expect("empty subset");
        assert!(none.is_empty());

        let mut bad_map = serde_json::Map::new();
        bad_map.insert("plugins".to_owned(), json!(["tor"]));
        let err = parse_plugins_subset(&Args::new(bad_map), &operator).unwrap_err();
        assert!(
            matches!(&err, ToolError::InvalidArgument { name, .. } if name == "plugins"),
            "{err:?}"
        );
        assert!(err.to_string().contains("`tor` is not enabled"), "{err}");

        let mut bad_elem = serde_json::Map::new();
        bad_elem.insert("plugins".to_owned(), json!([123]));
        assert!(parse_plugins_subset(&Args::new(bad_elem), &operator).is_err());
    }

    #[test]
    fn start_schema_lists_all_supported_browsers_and_chromium_uc_description() {
        let schema = start_schema().to_json();
        let choices: Vec<&str> = schema["properties"]["browser"]["enum"]
            .as_array()
            .expect("browser enum")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        for expected in [
            "chrome", "chromium", "edge", "brave", "opera", "vivaldi", "firefox", "safari",
            "comet", "cft", "chs",
        ] {
            assert!(
                choices.contains(&expected),
                "missing {expected} in {choices:?}"
            );
        }
    }

    #[test]
    fn start_browser_config_supports_all_browsers_chromium_uc_and_firefox_incognito() {
        use crate::base::options::LaunchSwitch;

        for (name, expected_browser, expected_uc) in [
            ("chrome", Browser::Chrome, true),
            ("chromium", Browser::Chromium, true),
            ("edge", Browser::Edge, true),
            ("brave", Browser::Brave, true),
            ("opera", Browser::Opera, true),
            ("vivaldi", Browser::Vivaldi, true),
            ("comet", Browser::Comet, true),
            ("cft", Browser::ChromeForTesting, true),
            ("chs", Browser::ChromeHeadlessShell, false),
            ("firefox", Browser::Firefox, false),
            ("safari", Browser::Safari, false),
        ] {
            let mut map = serde_json::Map::new();
            map.insert("browser".to_owned(), json!(name));
            map.insert("uc".to_owned(), json!(true));
            map.insert("headless".to_owned(), json!(true));
            let parsed = build_start_browser_plan(&Args::new(map))
                .unwrap_or_else(|err| panic!("{name} should be accepted: {err}"));
            assert_eq!(parsed.choice, name, "{name}");
            assert_eq!(parsed.uc, expected_uc, "uc parity for {name}");
            let cfg = parsed.builder.build().expect("valid browser config");
            assert_eq!(cfg.browser.kind, expected_browser, "{name}");
            if expected_uc {
                assert_eq!(cfg.session.driver_mode(), DriverMode::Uc, "{name}");
            } else {
                assert_ne!(cfg.session.driver_mode(), DriverMode::Uc, "{name}");
            }
        }

        // Firefox incognito must set LaunchSwitch::Incognito (so capabilities emits `-private`).
        let mut ff = serde_json::Map::new();
        ff.insert("browser".to_owned(), json!("firefox"));
        ff.insert("incognito".to_owned(), json!(true));
        let ff_plan = build_start_browser_plan(&Args::new(ff)).expect("firefox incognito");
        let ff_cfg = ff_plan.builder.build().expect("valid firefox config");
        assert!(
            ff_cfg.browser.has(LaunchSwitch::Incognito),
            "Firefox incognito must set LaunchSwitch::Incognito"
        );

        // Edge guest_mode sets LaunchSwitch::Guest; Safari/Firefox do not fail.
        let mut edge_guest = serde_json::Map::new();
        edge_guest.insert("browser".to_owned(), json!("edge"));
        edge_guest.insert("guest_mode".to_owned(), json!(true));
        let edge_cfg = build_start_browser_plan(&Args::new(edge_guest))
            .expect("edge guest")
            .builder
            .build()
            .expect("valid edge config");
        assert!(edge_cfg.browser.has(LaunchSwitch::Guest));
    }

    async fn sb_with_pure_cdp(
        output_dir: &std::path::Path,
    ) -> (crate::mcp::Host<BaseCase>, crate::sb_cdp::MockCtrl) {
        let (browser, mock) = crate::sb_cdp::Browser::new_mocked();
        let page = browser.default_page().await.expect("mocked page");
        let session = crate::browser::session::BrowserSession::attach_page(page);
        let case = BaseCase::with_session(BrowserConfig::default(), session);
        let host = crate::mcp::sb::host(crate::mcp::Settings::new(output_dir));
        host.ctx()
            .start(async move { Ok::<_, ToolError>(case) })
            .await
            .expect("attach pure cdp BaseCase");
        (host, mock)
    }

    #[tokio::test]
    async fn sb_get_failed_requests_records_real_cdp_and_bidi_failures_and_errors_on_safari() {
        // 1. Pure CDP attached BaseCase records Network.* failures.
        let dir = tempfile::tempdir().unwrap();
        let (host, mock) = sb_with_pure_cdp(dir.path()).await;
        mock.on("Runtime.evaluate", |_| {
            Ok(json!({ "result": { "value": { "supported": true, "checked": 0, "status_unknown": 0, "failed": [] } } }))
        });
        let first = host
            .call(
                "get_failed_requests",
                serde_json::from_value(json!({ "watch": true })).unwrap(),
            )
            .await
            .expect("watch succeeds on pure cdp BaseCase")
            .as_json()
            .cloned()
            .unwrap();
        assert_eq!(first["watching"], true);
        mock.emit(
            "Network.loadingFailed",
            json!({ "requestId": "r1", "type": "XHR", "errorText": "net::ERR_FAILED" }),
            Some("S1"),
        );
        let recorded = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let res = host
                    .call("get_failed_requests", serde_json::Map::new())
                    .await
                    .unwrap()
                    .as_json()
                    .cloned()
                    .unwrap();
                if res["recorded"]["total"] == 1 {
                    break res;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("CDP failure recorded on sb");
        assert_eq!(
            recorded["recorded"]["failures"][0]["error"],
            "net::ERR_FAILED"
        );
    }

    #[tokio::test]
    async fn sb_get_failed_requests_records_bidi_failures() {
        use crate::common::webdriver_mock::MockBidiServer;

        let dir = tempfile::tempdir().unwrap();
        // WebDriver BiDi BaseCase records network.responseCompleted >= 400 and network.fetchError.
        let bidi_server = MockBidiServer::start(|_| Ok(json!({}))).await;
        let bidi_driver = MockWebDriver::start(
            json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
            |request| match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/execute/sync") => Reply::Value(json!({
                    "supported": true, "checked": 0, "status_unknown": 0, "failed": []
                })),
                _ => Reply::Value(Value::Null),
            },
        );
        let mut cfg = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(bidi_driver.url())
            .bidi(true)
            .build()
            .expect("valid bidi config");
        cfg.session.auto_start_driver = false;
        let bidi_case = Box::pin(BaseCase::new(cfg))
            .await
            .expect("connect bidi BaseCase");
        let bidi_host = crate::mcp::sb::host(crate::mcp::Settings::new(dir.path()));
        bidi_host
            .ctx()
            .start(async move { Ok::<_, ToolError>(bidi_case) })
            .await
            .expect("start bidi host");
        let bidi_watch = bidi_host
            .call(
                "get_failed_requests",
                serde_json::from_value(json!({ "watch": true })).unwrap(),
            )
            .await
            .expect("watch succeeds on BiDi BaseCase")
            .as_json()
            .cloned()
            .unwrap();
        assert_eq!(bidi_watch["watching"], true);
        bidi_server.send_event(
            "network.responseCompleted",
            json!({
                "context": "ctx-1",
                "request": { "request": "req-1", "url": "https://api.test/fail", "method": "GET", "headers": [], "cookies": [] },
                "response": { "url": "https://api.test/fail", "status": 502, "statusText": "Bad Gateway", "headers": [] },
                "timestamp": 1_700_000_000_100_u64
            }),
        );
        let bidi_recorded = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let res = bidi_host
                    .call("get_failed_requests", serde_json::Map::new())
                    .await
                    .unwrap()
                    .as_json()
                    .cloned()
                    .unwrap();
                if res["recorded"]["total"] == 1 {
                    break res;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("BiDi failure recorded on sb");
        assert_eq!(bidi_recorded["recorded"]["failures"][0]["status"], 502);
    }

    #[tokio::test]
    async fn sb_get_failed_requests_errors_on_plain_safari_webdriver() {
        let dir = tempfile::tempdir().unwrap();
        // Plain Safari WebDriver without CDP or BiDi returns a clear error on watch: true.
        let safari = MockWebDriver::start(json!({ "browserName": "safari" }), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/execute/sync") => Reply::Value(json!({
                    "supported": true, "checked": 0, "status_unknown": 0, "failed": []
                })),
                _ => Reply::Value(Value::Null),
            }
        });
        let safari_case = Box::pin(safari.base_case()).await;
        let safari_host = crate::mcp::sb::host(crate::mcp::Settings::new(dir.path()));
        safari_host
            .ctx()
            .start(async move { Ok::<_, ToolError>(safari_case) })
            .await
            .expect("start safari host");
        let err = safari_host
            .call(
                "get_failed_requests",
                serde_json::from_value(json!({ "watch": true })).unwrap(),
            )
            .await
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("Pure CDP, Chromium DevTools, or WebDriver BiDi"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn sb_and_driver_parity_tools_work_on_mocked_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let (host, mock) = sb_with_pure_cdp(dir.path()).await;
        mock.reply("Page.captureScreenshot", json!({ "data": "UE5HIQ==" }));
        mock.reply("Page.printToPDF", json!({ "data": "JVBERg==" }));
        mock.on("Runtime.evaluate", |_| {
            Ok(json!({ "result": { "value": {
                "lcp_ms": 900.0, "cls": 0.0, "inp_ms": 20.0, "fcp_ms": 400.0, "ttfb_ms": 50.0
            } } }))
        });

        let endpoint = host
            .call("get_devtools_endpoint", serde_json::Map::new())
            .await
            .expect("get_devtools_endpoint")
            .as_json()
            .cloned()
            .unwrap();
        assert_eq!(endpoint["running"], true);

        host.call(
            "save_screenshot",
            serde_json::from_value(json!({ "name": "full.png", "full_page": true })).unwrap(),
        )
        .await
        .expect("full_page screenshot");
        assert_eq!(
            mock.calls_to("Page.captureScreenshot")[0].params["captureBeyondViewport"],
            true
        );

        host.call(
            "print_to_pdf",
            serde_json::from_value(json!({ "name": "out.pdf", "landscape": true, "scale": 1.5 }))
                .unwrap(),
        )
        .await
        .expect("pdf with options");
        let pdf = &mock.calls_to("Page.printToPDF")[0].params;
        assert_eq!(pdf["landscape"], true);
        assert_eq!(pdf["scale"], 1.5);

        let vitals = host
            .call("web_vitals", serde_json::Map::new())
            .await
            .expect("web_vitals")
            .as_json()
            .cloned()
            .unwrap();
        assert_eq!(vitals["lcp_ms"], 900.0);
    }

    #[tokio::test]
    async fn sb_emulation_permissions_and_har_tools_work_on_mocked_cdp() {
        let dir = tempfile::tempdir().unwrap();
        let (host, mock) = sb_with_pure_cdp(dir.path()).await;

        host.call(
            "emulate_media",
            serde_json::from_value(json!({ "media": "print", "color_scheme": "dark" })).unwrap(),
        )
        .await
        .expect("emulate_media");
        assert_eq!(
            mock.calls_to("Emulation.setEmulatedMedia")[0].params["media"],
            "print"
        );

        host.call(
            "set_network_state",
            serde_json::from_value(json!({ "state": "offline" })).unwrap(),
        )
        .await
        .expect("set_network_state");
        assert_eq!(
            mock.calls_to("Network.emulateNetworkConditions")[0].params["offline"],
            true
        );

        host.call(
            "grant_permissions",
            serde_json::from_value(json!({ "permissions": ["geolocation"] })).unwrap(),
        )
        .await
        .expect("grant_permissions");
        assert_eq!(
            mock.calls_to("Browser.grantPermissions")[0].params["permissions"],
            json!(["geolocation"])
        );
        host.call("reset_permissions", serde_json::Map::new())
            .await
            .expect("reset_permissions");
        assert_eq!(mock.calls_to("Browser.resetPermissions").len(), 1);

        host.call(
            "start_har",
            serde_json::from_value(json!({ "include_content": false })).unwrap(),
        )
        .await
        .expect("start_har");
        let stopped = host
            .call(
                "stop_har",
                serde_json::from_value(json!({ "format": "har", "filename": "sb.har" })).unwrap(),
            )
            .await
            .expect("stop_har")
            .as_json()
            .cloned()
            .unwrap();
        assert_eq!(stopped["format"], "har");
    }

    #[tokio::test]
    async fn driver_parity_tools_expose_plugins_and_files() {
        let dir = tempfile::tempdir().unwrap();
        // Driver server parity tools: list_plugins, save_page_source, print_to_pdf, get_devtools_endpoint.
        let driver_host = crate::mcp::driver::host(crate::mcp::Settings::new(dir.path()));
        let plugins = driver_host
            .call("list_plugins", serde_json::Map::new())
            .await
            .expect("driver list_plugins");
        assert!(plugins.as_text().is_some_and(|s| !s.is_empty()));
        let not_running = driver_host
            .call("get_devtools_endpoint", serde_json::Map::new())
            .await
            .expect("driver get_devtools_endpoint")
            .as_json()
            .cloned()
            .unwrap();
        assert_eq!(not_running["running"], false);
        assert!(driver_host.tool_names().contains(&"save_page_source"));
        assert!(driver_host.tool_names().contains(&"print_to_pdf"));
    }
}
