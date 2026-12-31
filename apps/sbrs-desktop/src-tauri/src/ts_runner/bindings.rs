//! Sandboxed `console` and `sbrs` global API bindings for QuickJS scripts.

use std::sync::Arc;

use rquickjs::function::{Async, Func, Opt, Rest};
use rquickjs::{Coerced, Ctx, Exception, Object, Result as JsResult, Value};

use super::bridge::ScriptBridge;
use crate::script_events::LogLevel;

/// Installs the sandboxed `console` and `sbrs` globals into `ctx`.
pub(crate) fn install_globals<'js>(ctx: &Ctx<'js>, bridge: &Arc<ScriptBridge>) -> JsResult<()> {
    install_console(ctx, bridge)?;
    install_sbrs(ctx, bridge)?;
    Ok(())
}

fn install_console<'js>(ctx: &Ctx<'js>, bridge: &Arc<ScriptBridge>) -> JsResult<()> {
    let console = Object::new(ctx.clone())?;
    register_console_method(&console, "log", bridge, LogLevel::Info)?;
    register_console_method(&console, "info", bridge, LogLevel::Info)?;
    register_console_method(&console, "warn", bridge, LogLevel::Warn)?;
    register_console_method(&console, "error", bridge, LogLevel::Error)?;
    ctx.globals().set("console", console)?;
    Ok(())
}

fn register_console_method<'js>(
    console: &Object<'js>,
    name: &str,
    bridge: &Arc<ScriptBridge>,
    level: LogLevel,
) -> JsResult<()> {
    let bridge = Arc::clone(bridge);
    let handler = Func::from(move |ctx: Ctx<'js>, Rest(args): Rest<Value<'js>>| {
        let mut parts = Vec::with_capacity(args.len());
        for value in args {
            parts.push(format_js_value(&ctx, value));
        }
        bridge.emit(level, parts.join(" "));
        Ok::<(), rquickjs::Error>(())
    });
    console.set(name, handler)?;
    Ok(())
}

fn install_sbrs<'js>(ctx: &Ctx<'js>, bridge: &Arc<ScriptBridge>) -> JsResult<()> {
    let sbrs = Object::new(ctx.clone())?;
    install_sbrs_navigation(&sbrs, bridge)?;
    install_sbrs_queries(&sbrs, bridge)?;
    install_sbrs_utilities(&sbrs, bridge)?;
    #[cfg(feature = "stealth")]
    install_sbrs_stealth(&sbrs)?;
    ctx.globals().set("sbrs", sbrs)?;
    Ok(())
}

fn install_sbrs_navigation<'js>(sbrs: &Object<'js>, bridge: &Arc<ScriptBridge>) -> JsResult<()> {
    let open_bridge = Arc::clone(bridge);
    sbrs.set(
        "open",
        Func::from(Async(move |ctx: Ctx<'js>, url: String| {
            let b = Arc::clone(&open_bridge);
            async move { to_js_result(&ctx, b.open(&url).await) }
        })),
    )?;

    let click_bridge = Arc::clone(bridge);
    sbrs.set(
        "click",
        Func::from(Async(move |ctx: Ctx<'js>, selector: String| {
            let b = Arc::clone(&click_bridge);
            async move { to_js_result(&ctx, b.click(&selector).await) }
        })),
    )?;

    let type_bridge = Arc::clone(bridge);
    sbrs.set(
        "type",
        Func::from(Async(
            move |ctx: Ctx<'js>, selector: String, text: String| {
                let b = Arc::clone(&type_bridge);
                async move { to_js_result(&ctx, b.type_text(&selector, &text).await) }
            },
        )),
    )?;

    let wait_bridge = Arc::clone(bridge);
    sbrs.set(
        "waitFor",
        Func::from(Async(
            move |ctx: Ctx<'js>, selector: String, timeout_ms: Opt<Option<f64>>| {
                let b = Arc::clone(&wait_bridge);
                let parsed_timeout = timeout_ms.0.flatten().map(parse_duration_ms);
                async move {
                    let ms = match parsed_timeout {
                        Some(Ok(v)) => Some(v),
                        Some(Err(msg)) => return Err(Exception::throw_range(&ctx, &msg)),
                        None => None,
                    };
                    to_js_result(&ctx, b.wait_for(&selector, ms).await)
                }
            },
        )),
    )?;
    Ok(())
}

fn install_sbrs_queries<'js>(sbrs: &Object<'js>, bridge: &Arc<ScriptBridge>) -> JsResult<()> {
    let text_bridge = Arc::clone(bridge);
    sbrs.set(
        "text",
        Func::from(Async(move |ctx: Ctx<'js>, selector: String| {
            let b = Arc::clone(&text_bridge);
            async move { to_js_result(&ctx, b.text(&selector).await) }
        })),
    )?;

    let title_bridge = Arc::clone(bridge);
    sbrs.set(
        "title",
        Func::from(Async(move |ctx: Ctx<'js>| {
            let b = Arc::clone(&title_bridge);
            async move { to_js_result(&ctx, b.title().await) }
        })),
    )?;

    let url_bridge = Arc::clone(bridge);
    sbrs.set(
        "url",
        Func::from(Async(move |ctx: Ctx<'js>| {
            let b = Arc::clone(&url_bridge);
            async move { to_js_result(&ctx, b.url().await) }
        })),
    )?;

    let eval_bridge = Arc::clone(bridge);
    sbrs.set(
        "eval",
        Func::from(Async(move |ctx: Ctx<'js>, expression: String| {
            let b = Arc::clone(&eval_bridge);
            async move {
                let json = to_js_result(&ctx, b.eval_in_page(&expression).await)?;
                json_to_js_value(&ctx, &json)
            }
        })),
    )?;
    Ok(())
}

fn install_sbrs_utilities<'js>(sbrs: &Object<'js>, bridge: &Arc<ScriptBridge>) -> JsResult<()> {
    let shot_bridge = Arc::clone(bridge);
    sbrs.set(
        "screenshot",
        Func::from(Async(
            move |ctx: Ctx<'js>, filename: Opt<Option<String>>| {
                let b = Arc::clone(&shot_bridge);
                let name = filename.0.flatten();
                async move { to_js_result(&ctx, b.screenshot(name.as_deref()).await) }
            },
        )),
    )?;

    let assert_bridge = Arc::clone(bridge);
    sbrs.set(
        "assertText",
        Func::from(Async(
            move |ctx: Ctx<'js>, expected: String, selector: Opt<Option<String>>| {
                let b = Arc::clone(&assert_bridge);
                let target = selector.0.flatten();
                async move { to_js_result(&ctx, b.assert_text(&expected, target.as_deref()).await) }
            },
        )),
    )?;

    let sleep_bridge = Arc::clone(bridge);
    sbrs.set(
        "sleep",
        Func::from(Async(move |ctx: Ctx<'js>, ms: f64| {
            let b = Arc::clone(&sleep_bridge);
            let parsed = parse_duration_ms(ms);
            async move {
                let duration = match parsed {
                    Ok(v) => v,
                    Err(msg) => return Err(Exception::throw_range(&ctx, &msg)),
                };
                to_js_result(&ctx, b.sleep(duration).await)
            }
        })),
    )?;
    Ok(())
}

#[cfg(feature = "stealth")]
fn install_sbrs_stealth<'js>(sbrs: &Object<'js>) -> JsResult<()> {
    sbrs.set(
        "fetch",
        Func::from(Async(
            move |ctx: Ctx<'js>, url: String, _init: Opt<Value<'js>>| async move {
                Err::<Value<'js>, _>(Exception::throw_message(
                    &ctx,
                    &format!(
                        "sbrs.fetch({url:?}) is enabled by feature `stealth` but requires the stealth transport crate to be wired"
                    ),
                ))
            },
        )),
    )?;
    Ok(())
}

fn parse_duration_ms(raw: f64) -> Result<u64, String> {
    if !raw.is_finite() || raw < 0.0 {
        return Err(format!(
            "duration must be a non-negative finite number, got {raw}"
        ));
    }
    let truncated = raw.trunc();
    if truncated > 9_007_199_254_740_991.0 {
        return Err(format!(
            "duration exceeds maximum supported milliseconds: {raw}"
        ));
    }
    format!("{truncated:.0}")
        .parse::<u64>()
        .map_err(|err| format!("invalid duration {raw}: {err}"))
}

fn to_js_result<'js, T>(ctx: &Ctx<'js>, res: Result<T, String>) -> JsResult<T> {
    res.map_err(|msg| Exception::throw_message(ctx, &msg))
}

fn json_to_js_value<'js>(ctx: &Ctx<'js>, value: &serde_json::Value) -> JsResult<Value<'js>> {
    let encoded = serde_json::to_string(value)
        .map_err(|err| Exception::throw_message(ctx, &format!("failed to encode result: {err}")))?;
    ctx.json_parse(encoded)
}

fn format_js_value<'js>(ctx: &Ctx<'js>, value: Value<'js>) -> String {
    if value.is_undefined() {
        return "undefined".to_owned();
    }
    if value.is_null() {
        return "null".to_owned();
    }
    if let Some(js_str) = value.as_string() {
        return js_str
            .to_string()
            .unwrap_or_else(|_| "<invalid utf8>".to_owned());
    }
    if (value.is_object() || value.is_array())
        && let Ok(Some(json)) = ctx.json_stringify(&value)
        && let Ok(text) = json.to_string()
    {
        return text;
    }
    <Coerced<String> as rquickjs::FromJs<'js>>::from_js(ctx, value)
        .ok()
        .map_or_else(|| "<unprintable>".to_owned(), |coerced| coerced.0)
}
