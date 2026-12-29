//! Cookies, web storage, scrolling, windows, tabs, frames, CDP mode, CAPTCHA, and MFA handlers.

use serde_json::{Value, json};

use super::is_existing_file;
use crate::api::base_case::BaseCase;
use crate::mcp::ctx::Ctx;
use crate::mcp::support::{json_output, nonempty};
use crate::mcp::tool::{Args, Output, ToolError};

const DEFAULT_SCROLL_PERCENT: i64 = 25;
const PERCENT_DIVISOR: f64 = 100.0;

pub(in crate::mcp::sb) async fn get_cookies(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    json_output(ctx.session().await?.inner().cookies().await?)
}

pub(in crate::mcp::sb) async fn delete_all_cookies(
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

pub(in crate::mcp::sb) async fn save_cookies(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let (path, name) = ctx.cookie_file(args.str_or("name", "cookies.txt")?)?;
    let safe_path = ctx.ensure_confined_write_path(&path).await?;
    ctx.session()
        .await?
        .inner()
        .save_cookies_to_path(&safe_path)
        .await?;
    Ok(format!("Cookies saved to {name}").into())
}

pub(in crate::mcp::sb) async fn load_cookies(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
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

pub(in crate::mcp::sb) async fn get_local_storage_item(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let key = args.str("key")?;
    Ok(Output::Json(
        ctx.session().await?.inner().local_storage_item(key).await?,
    ))
}

pub(in crate::mcp::sb) async fn set_local_storage_item(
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

pub(in crate::mcp::sb) async fn get_session_storage_item(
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

pub(in crate::mcp::sb) async fn set_session_storage_item(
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

pub(in crate::mcp::sb) async fn scroll_into_view(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text("selector")?;
    ctx.session()
        .await?
        .inner_mut()
        .scroll_into_view(selector)
        .await?;
    Ok(format!("Scrolled {selector} into view.").into())
}

pub(in crate::mcp::sb) async fn scroll_to_top(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    ctx.session().await?.inner_mut().scroll_to_top().await?;
    Ok("Scrolled to top.".into())
}

pub(in crate::mcp::sb) async fn scroll_to_bottom(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    ctx.session().await?.inner_mut().scroll_to_bottom().await?;
    Ok("Scrolled to bottom.".into())
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum ScrollDirection {
    Up,
    Down,
}

/// Converts a JSON `window.innerHeight` value and non-negative percentage into rounded scroll pixels.
fn scroll_pixels(height: &Value, amount: i64) -> i64 {
    const PERCENT_DIVISOR_I128: i128 = 100;
    const HALF_PERCENT: i128 = 50;

    if let Some(h) = height.as_i64() {
        let scaled = i128::from(h) * i128::from(amount);
        let rounded = if scaled >= 0 {
            (scaled + HALF_PERCENT) / PERCENT_DIVISOR_I128
        } else {
            (scaled - HALF_PERCENT) / PERCENT_DIVISOR_I128
        };
        return i64::try_from(rounded).unwrap_or(if rounded.is_negative() {
            i64::MIN
        } else {
            i64::MAX
        });
    }
    if let Some(h) = height.as_f64()
        && let Ok(pct) = u32::try_from(amount)
    {
        let rounded = (h * f64::from(pct) / PERCENT_DIVISOR).round();
        if rounded.is_finite() {
            return match format!("{rounded:.0}").parse::<i64>() {
                Ok(px) => px,
                Err(error) => {
                    tracing::debug!(%error, rounded, "scroll pixel distance exceeded i64 range");
                    if rounded.is_sign_negative() {
                        i64::MIN
                    } else {
                        i64::MAX
                    }
                }
            };
        }
    }
    0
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
    let height = case.execute_script("return window.innerHeight;").await?;
    let pixels = scroll_pixels(&height, amount);
    let delta = match direction {
        ScrollDirection::Up => pixels.saturating_neg(),
        ScrollDirection::Down => pixels,
    };
    case.scroll_by_y(delta).await?;
    let way = match direction {
        ScrollDirection::Up => "up",
        ScrollDirection::Down => "down",
    };
    Ok(format!("Scrolled {way} {amount}.").into())
}

pub(in crate::mcp::sb) async fn scroll_up(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    scroll_by_percent(ctx, args, ScrollDirection::Up).await
}

pub(in crate::mcp::sb) async fn scroll_down(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    scroll_by_percent(ctx, args, ScrollDirection::Down).await
}

pub(in crate::mcp::sb) async fn get_window_rect(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    let (x, y, width, height) = ctx.session().await?.inner().window_rect().await?;
    Ok(json!({ "x": x, "y": y, "width": width, "height": height }).into())
}

pub(in crate::mcp::sb) async fn maximize_window(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    ctx.session().await?.inner_mut().maximize_window().await?;
    Ok("Window maximized.".into())
}

pub(in crate::mcp::sb) async fn minimize_window(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    ctx.session().await?.inner().minimize_window().await?;
    Ok("Window minimized.".into())
}

pub(in crate::mcp::sb) async fn open_new_tab(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let switch_to = args.bool_or("switch_to", /* default = */ true)?;
    let mut guard = ctx.session().await?;
    guard
        .inner_mut()
        .open_new_tab()
        .switch_to(switch_to)
        .await?;
    Ok(format!("Opened new tab (switch_to={switch_to})").into())
}

pub(in crate::mcp::sb) async fn switch_to_newest_tab(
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

pub(in crate::mcp::sb) async fn switch_to_default_window(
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

pub(in crate::mcp::sb) async fn switch_to_frame(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let selector = args.selector_text_or("selector", "iframe")?;
    ctx.session()
        .await?
        .inner_mut()
        .switch_to_frame(selector)
        .await?;
    Ok(format!("Switched into frame {selector}").into())
}

pub(in crate::mcp::sb) async fn switch_to_default_content(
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

pub(in crate::mcp::sb) async fn activate_cdp_mode(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let url = nonempty(&args, "url")?;
    let mut guard = ctx.session().await?;
    let case = guard.inner_mut();
    case.activate_cdp_mode().await?;
    if let Some(url) = url {
        case.open(url).await?;
    }
    Ok(format!("CDP Mode activated (url={})", url.unwrap_or("none")).into())
}

pub(in crate::mcp::sb) async fn solve_captcha(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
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

pub(in crate::mcp::sb) async fn get_mfa_code(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let key = args.str("totp_key")?;
    Ok(ctx.session().await?.inner().mfa_code(key)?.into())
}

pub(in crate::mcp::sb) async fn enter_mfa_code(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let (selector, key) = (args.selector_text("selector")?, args.str("totp_key")?);
    ctx.session()
        .await?
        .inner_mut()
        .enter_mfa_code(selector, key)
        .await?;
    Ok(format!("Entered MFA code into {selector}").into())
}
