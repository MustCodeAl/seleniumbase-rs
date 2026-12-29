//! Waiting and assertion handlers for WebDriver MCP servers.

use super::{DEFAULT_ELEMENT_TIMEOUT_SECS, ready, whole_seconds};
use crate::api::base_case::BaseCase;
use crate::mcp::ctx::Ctx;
use crate::mcp::support::nonempty;
use crate::mcp::tool::{Args, Output, ToolError};

/// `wait_for_element` waits for visibility; the two servers differ only in the
/// default timeout.
pub(in crate::mcp::sb) async fn wait_for_element(
    ctx: Ctx<BaseCase>,
    args: Args,
    default_timeout: f64,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let timeout = args.seconds_or("timeout", default_timeout)?;
    ready(ctx.session().await?.inner(), selector, timeout).await?;
    Ok(format!("Element {selector} appeared.").into())
}

pub(in crate::mcp::sb) async fn wait_for_element_present(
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

pub(in crate::mcp::sb) async fn wait_for_element_not_visible(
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

pub(in crate::mcp::sb) async fn wait_for_element_absent(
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

pub(in crate::mcp::sb) async fn wait_for_text(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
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

pub(in crate::mcp::sb) async fn assert_element(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let timeout = args.seconds_or("timeout", DEFAULT_ELEMENT_TIMEOUT_SECS)?;
    let guard = ctx.session().await?;
    let case = guard.inner();
    ready(case, selector, timeout).await?;
    case.assert_element(selector).await?;
    Ok(format!("Confirmed {selector} is visible.").into())
}

pub(in crate::mcp::sb) async fn assert_element_present(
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

pub(in crate::mcp::sb) async fn assert_element_not_visible(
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

pub(in crate::mcp::sb) async fn assert_text(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let text = args.str("text")?;
    let selector = nonempty(&args, "selector")?.unwrap_or("html");
    let timeout = whole_seconds(args.seconds_or("timeout", DEFAULT_ELEMENT_TIMEOUT_SECS)?);
    let guard = ctx.session().await?;
    let case = guard.inner();
    case.wait_for_text(text, selector, timeout).await?;
    case.assert_text(text, selector).await?;
    Ok(format!("Confirmed '{text}' is present in {selector}.").into())
}

pub(in crate::mcp::sb) async fn assert_exact_text(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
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

pub(in crate::mcp::sb) async fn assert_title(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let title = args.str("title")?;
    ctx.session().await?.inner().assert_title(title).await?;
    Ok(format!("Confirmed title is '{title}'.").into())
}

pub(in crate::mcp::sb) async fn assert_url(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let url = args.str("url")?;
    ctx.session().await?.inner().assert_url(url).await?;
    Ok(format!("Confirmed URL is '{url}'.").into())
}

pub(in crate::mcp::sb) async fn assert_url_contains(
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

pub(in crate::mcp::sb) async fn assert_no_404_errors(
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

pub(in crate::mcp::sb) async fn assert_no_js_errors(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    ctx.session().await?.inner().assert_no_js_errors().await?;
    Ok("Confirmed no JS errors.".into())
}
