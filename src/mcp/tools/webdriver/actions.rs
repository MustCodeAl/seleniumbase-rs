//! Navigation, DOM queries, clicking, typing, forms, and mouse/file input handlers.

use serde_json::{Value, json};

use super::{is_existing_file, on_case, on_element, rename, tool_arg_error};
use crate::api::base_case::BaseCase;
use crate::mcp::ctx::Ctx;
use crate::mcp::tool::{Args, Output, ToolError};

pub(in crate::mcp::sb) async fn open_url(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let url = args.str("url")?;
    ctx.session().await?.inner_mut().open(url).await?;
    Ok(format!("Navigated to {url}").into())
}

pub(in crate::mcp::sb) async fn refresh_page(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    on_case(ctx, async |case| {
        case.refresh().await?;
        Ok("Page refreshed.".to_owned())
    })
    .await
}

pub(in crate::mcp::sb) async fn go_back(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    on_case(ctx, async |case| {
        case.go_back().await?;
        Ok("Navigated back.".to_owned())
    })
    .await
}

pub(in crate::mcp::sb) async fn go_forward(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    on_case(ctx, async |case| {
        case.go_forward().await?;
        Ok("Navigated forward.".to_owned())
    })
    .await
}

pub(in crate::mcp::sb) async fn get_current_url(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    on_case(ctx, async |case| case.current_url().await).await
}

pub(in crate::mcp::sb) async fn get_title(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    on_case(ctx, async |case| case.title().await).await
}

pub(in crate::mcp::sb) async fn get_origin(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    on_case(ctx, async |case| case.origin().await).await
}

pub(in crate::mcp::sb) async fn get_user_agent(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    on_case(ctx, async |case| case.user_agent().await).await
}

pub(in crate::mcp::sb) async fn get_page_source(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    on_case(ctx, async |case| case.page_source().await).await
}

pub(in crate::mcp::sb) async fn get_text(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text_or("selector", "body")?;
    let case = ctx.session().await?;
    Ok(case.inner().text(selector).await?.into())
}

pub(in crate::mcp::sb) async fn get_element_html(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let mut case = ctx.session().await?;
    let element = case.inner_mut().find_element(selector).await?;
    Ok(element.html().await?.into())
}

pub(in crate::mcp::sb) async fn get_attribute(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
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

pub(in crate::mcp::sb) async fn find_elements_count(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let mut case = ctx.session().await?;
    Ok(Output::Json(json!(
        case.inner_mut().find_elements(selector).await?.len()
    )))
}

pub(in crate::mcp::sb) async fn is_element_present(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let case = ctx.session().await?;
    Ok(Output::Json(Value::Bool(
        case.inner().is_element_present(selector).await?,
    )))
}

pub(in crate::mcp::sb) async fn is_element_visible(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let case = ctx.session().await?;
    Ok(Output::Json(Value::Bool(
        case.inner().is_element_visible(selector).await?,
    )))
}

pub(in crate::mcp::sb) async fn is_element_clickable(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let case = ctx.session().await?;
    Ok(Output::Json(Value::Bool(
        case.inner().is_element_clickable(selector).await?,
    )))
}

pub(in crate::mcp::sb) async fn is_text_visible(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let text = args.str("text")?;
    let selector = args.selector_text_or("selector", "html")?;
    let case = ctx.session().await?;
    Ok(Output::Json(Value::Bool(
        case.inner().is_text_visible(text, selector).await?,
    )))
}

pub(in crate::mcp::sb) async fn is_selected(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    let case = ctx.session().await?;
    Ok(Output::Json(Value::Bool(
        case.inner().is_selected(selector).await?,
    )))
}

pub(in crate::mcp::sb) async fn click_element(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    on_element(ctx, args, async |case, selector, _| {
        case.click(selector).await?;
        Ok(format!("Clicked {selector}"))
    })
    .await
}

pub(in crate::mcp::sb) async fn click_if_visible(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    ctx.session()
        .await?
        .inner_mut()
        .click_if_visible(selector)
        .await?;
    Ok(format!("click_if_visible ran for {selector}").into())
}

pub(in crate::mcp::sb) async fn click_visible_elements(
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

pub(in crate::mcp::sb) async fn click_nth_visible_element(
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

pub(in crate::mcp::sb) async fn click_link(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let text = args.str("link_text")?;
    ctx.session()
        .await?
        .inner_mut()
        .click_link_text(text)
        .await?;
    Ok(format!("Clicked link with text '{text}'").into())
}

pub(in crate::mcp::sb) async fn double_click(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    on_element(ctx, args, async |case, selector, _| {
        case.double_click(selector).await?;
        Ok(format!("Double-clicked {selector}"))
    })
    .await
}

pub(in crate::mcp::sb) async fn context_click(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    ctx.session()
        .await?
        .inner_mut()
        .context_click(selector)
        .await?;
    Ok(format!("Right-clicked {selector}").into())
}

pub(in crate::mcp::sb) async fn type_text(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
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

pub(in crate::mcp::sb) async fn set_value(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    args.str("text")?;
    on_element(ctx, args, async |case, selector, args| {
        let text = args.str("text").map_err(tool_arg_error)?;
        case.set_value(selector, text).await?;
        Ok(format!("Set value of {selector}"))
    })
    .await
}

pub(in crate::mcp::sb) async fn clear_input(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    on_element(ctx, args, async |case, selector, _| {
        case.clear(selector).await?;
        Ok(format!("Cleared {selector}"))
    })
    .await
}

pub(in crate::mcp::sb) async fn submit(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    on_element(ctx, args, async |case, selector, _| {
        case.submit(selector).await?;
        Ok(format!("Submitted form via {selector}"))
    })
    .await
}

pub(in crate::mcp::sb) async fn select_option_by_text(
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

pub(in crate::mcp::sb) async fn select_option_by_value(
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

pub(in crate::mcp::sb) async fn select_option_by_index(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let option = args.scalar("option")?;
    let Ok(index) = option.trim().parse::<usize>() else {
        return Err(ToolError::invalid(
            "option",
            "an index must be a whole number",
        ));
    };
    let args = rename(args, "dropdown_selector", "selector");
    on_element(ctx, args, async |case, selector, _| {
        case.select_option_by_index(selector, index).await?;
        Ok(format!("Selected index {index} in {selector}"))
    })
    .await
}

pub(in crate::mcp::sb) async fn hover_and_click(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let hover = args.str("hover_selector")?;
    let click = args.str("click_selector")?;
    ctx.session()
        .await?
        .inner_mut()
        .hover_and_click(hover, click)
        .await?;
    Ok(format!("Hovered {hover} then clicked {click}").into())
}

pub(in crate::mcp::sb) async fn drag_and_drop(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let drag = args.str("drag_selector")?;
    let drop = args.str("drop_selector")?;
    ctx.session()
        .await?
        .inner_mut()
        .drag_and_drop(drag, drop)
        .await?;
    Ok(format!("Dragged {drag} onto {drop}").into())
}

pub(in crate::mcp::sb) async fn nested_click(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let parent = args.str("parent_selector")?;
    let selector = args.selector_text("selector")?;
    ctx.session()
        .await?
        .inner_mut()
        .nested_click(parent, selector)
        .await?;
    Ok(format!("Clicked {selector} inside {parent}").into())
}

pub(in crate::mcp::sb) async fn choose_file(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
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
