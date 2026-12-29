//! Batched multi-step element actions (`perform_actions`) for the Pure CDP server.

use std::time::Duration;

use serde_json::{Value, json};

use super::super::Cdp;
use crate::mcp::refs;
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::tool::{Args, Effect, Output, ToolError};
use crate::mcp::{Ctx, ToolDef};
use crate::sb_cdp::{Key, Page, SelectBy};

const MAX_BATCH_STEPS: usize = 50;
const MAX_PRESS_TIMES: usize = 100;

#[derive(Debug, PartialEq, Eq)]
enum PressTarget {
    Named(Key),
    Char(String),
}

#[derive(Debug)]
enum BatchStep {
    Click {
        selector: String,
    },
    Fill {
        selector: String,
        value: String,
    },
    Select {
        selector: String,
        value: String,
    },
    Check {
        selector: String,
    },
    Uncheck {
        selector: String,
    },
    Press {
        target: PressTarget,
        raw: String,
        times: usize,
    },
}

pub(super) fn tools() -> Vec<ToolDef<Cdp>> {
    vec![ToolDef::new(
        "perform_actions",
        "Perform Actions",
        "Execute an ordered list of page actions (click, fill, select, check, uncheck, press) in \
         one tool call. Validates every step before running any, resolves ref=eN selectors from \
         the latest snapshot, stops on the first failure, and returns per-step results plus the \
         resulting URL and title.",
        Effect::Act,
        Schema::new().required("actions", actions_prop()).optional(
            "timeout",
            Prop::number("Seconds to wait per element step")
                .min(0.0)
                .default(5.0),
        ),
        perform_actions,
    )]
}

fn actions_prop() -> Prop {
    Prop::array_of(
        json!({
            "type": "object",
            "required": ["action"],
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["click", "fill", "select", "check", "uncheck", "press"]
                },
                "selector": { "type": "string", "description": "CSS, XPath, link=text, or ref=eN" },
                "value": { "type": "string", "description": "Text for fill, option label for select, or key name for press" },
                "times": { "type": "integer", "minimum": 1, "maximum": 100, "description": "Repeat count for press (default 1)" }
            }
        }),
        "Ordered list of 1..=50 steps to run sequentially",
    )
}

fn parse_steps(args: &Args) -> Result<Vec<BatchStep>, ToolError> {
    let raw = args
        .value("actions")
        .and_then(Value::as_array)
        .ok_or_else(|| ToolError::invalid("actions", "expected a non-empty array of steps"))?;
    if raw.is_empty() || raw.len() > MAX_BATCH_STEPS {
        return Err(ToolError::invalid(
            "actions",
            format!("must contain between 1 and {MAX_BATCH_STEPS} steps"),
        ));
    }
    raw.iter()
        .enumerate()
        .map(|(idx, item)| parse_one_step(idx, item))
        .collect()
}

fn req_str<'a>(
    obj: &'a serde_json::Map<String, Value>,
    key: &str,
    idx: usize,
) -> Result<&'a str, ToolError> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ToolError::invalid("actions", format!("step {idx}: missing non-empty '{key}'"))
        })
}

fn parse_one_step(idx: usize, value: &Value) -> Result<BatchStep, ToolError> {
    let obj = value
        .as_object()
        .ok_or_else(|| ToolError::invalid("actions", format!("step {idx}: expected an object")))?;
    let action = req_str(obj, "action", idx)?;
    match action {
        "click" => Ok(BatchStep::Click {
            selector: req_str(obj, "selector", idx)?.to_owned(),
        }),
        "fill" => Ok(BatchStep::Fill {
            selector: req_str(obj, "selector", idx)?.to_owned(),
            value: obj
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    ToolError::invalid(
                        "actions",
                        format!("step {idx}: fill requires string 'value'"),
                    )
                })?
                .to_owned(),
        }),
        "select" => Ok(BatchStep::Select {
            selector: req_str(obj, "selector", idx)?.to_owned(),
            value: req_str(obj, "value", idx)?.to_owned(),
        }),
        "check" => Ok(BatchStep::Check {
            selector: req_str(obj, "selector", idx)?.to_owned(),
        }),
        "uncheck" => Ok(BatchStep::Uncheck {
            selector: req_str(obj, "selector", idx)?.to_owned(),
        }),
        "press" => parse_press_step(idx, obj),
        other => Err(ToolError::invalid(
            "actions",
            format!("step {idx}: unsupported action '{other}'"),
        )),
    }
}

fn parse_press_target(idx: usize, raw: &str) -> Result<PressTarget, ToolError> {
    if let Some(key) = parse_named_key(raw) {
        return Ok(PressTarget::Named(key));
    }
    if raw.chars().count() == 1 {
        return Ok(PressTarget::Char(raw.to_owned()));
    }
    Err(ToolError::invalid(
        "actions",
        format!(
            "step {idx}: unsupported key '{raw}'; pass a named key like Enter/Tab/Escape or a single character"
        ),
    ))
}

fn parse_press_step(
    idx: usize,
    obj: &serde_json::Map<String, Value>,
) -> Result<BatchStep, ToolError> {
    let raw = obj
        .get("value")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ToolError::invalid("actions", format!("step {idx}: missing non-empty 'value'"))
        })?;
    let target = parse_press_target(idx, raw)?;
    let times = match obj.get("times") {
        None | Some(Value::Null) => 1,
        Some(raw_times) => raw_times
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| (1..=MAX_PRESS_TIMES).contains(n))
            .ok_or_else(|| {
                ToolError::invalid(
                    "actions",
                    format!("step {idx}: times must be an integer 1..={MAX_PRESS_TIMES}"),
                )
            })?,
    };
    Ok(BatchStep::Press {
        target,
        raw: raw.to_owned(),
        times,
    })
}

fn resolve_step_selector(ctx: &Ctx<Cdp>, raw: &str) -> Result<String, ToolError> {
    let Some(id) = refs::parse_ref(raw) else {
        return Ok(raw.to_owned());
    };
    let table = ctx.refs();
    let entry = table
        .get(id)
        .map_err(|why| ToolError::invalid("actions", why))?;
    Ok(entry.selector.clone())
}

async fn run_step(
    ctx: &Ctx<Cdp>,
    page: &Page,
    step: &BatchStep,
    timeout: Duration,
) -> Result<Value, ToolError> {
    match step {
        BatchStep::Click { selector } => {
            let resolved = resolve_step_selector(ctx, selector)?;
            page.locator(&resolved)
                .with_timeout(timeout)
                .click()
                .await?;
            Ok(json!({ "action": "click", "selector": selector, "ok": true }))
        }
        BatchStep::Fill { selector, value } => {
            let resolved = resolve_step_selector(ctx, selector)?;
            page.locator(&resolved)
                .with_timeout(timeout)
                .fill(value)
                .await?;
            Ok(json!({ "action": "fill", "selector": selector, "ok": true }))
        }
        BatchStep::Select { selector, value } => {
            let resolved = resolve_step_selector(ctx, selector)?;
            page.locator(&resolved)
                .with_timeout(timeout)
                .select_option(SelectBy::Text(value.as_str()))
                .await?;
            Ok(json!({ "action": "select", "selector": selector, "value": value, "ok": true }))
        }
        BatchStep::Check { selector } => {
            let resolved = resolve_step_selector(ctx, selector)?;
            page.locator(&resolved)
                .with_timeout(timeout)
                .check()
                .await?;
            Ok(json!({ "action": "check", "selector": selector, "ok": true }))
        }
        BatchStep::Uncheck { selector } => {
            let resolved = resolve_step_selector(ctx, selector)?;
            page.locator(&resolved)
                .with_timeout(timeout)
                .uncheck()
                .await?;
            Ok(json!({ "action": "uncheck", "selector": selector, "ok": true }))
        }
        BatchStep::Press { target, raw, times } => {
            press_keys(page, target, *times).await?;
            Ok(json!({ "action": "press", "value": raw, "times": times, "ok": true }))
        }
    }
}

async fn press_keys(page: &Page, target: &PressTarget, times: usize) -> Result<(), ToolError> {
    match target {
        PressTarget::Named(key) => {
            for _ in 0..times {
                page.keyboard().press(*key).await?;
            }
        }
        PressTarget::Char(ch) => {
            for _ in 0..times {
                page.keyboard().type_text(ch).await?;
            }
        }
    }
    Ok(())
}

fn parse_named_key(name: &str) -> Option<Key> {
    if name == " " {
        return Some(Key::Space);
    }
    match name.trim().to_ascii_lowercase().as_str() {
        "enter" | "return" => Some(Key::Enter),
        "tab" => Some(Key::Tab),
        "escape" | "esc" => Some(Key::Escape),
        "backspace" => Some(Key::Backspace),
        "delete" => Some(Key::Delete),
        "insert" => Some(Key::Insert),
        "space" => Some(Key::Space),
        "arrowup" | "up" => Some(Key::ArrowUp),
        "arrowdown" | "down" => Some(Key::ArrowDown),
        "arrowleft" | "left" => Some(Key::ArrowLeft),
        "arrowright" | "right" => Some(Key::ArrowRight),
        "home" => Some(Key::Home),
        "end" => Some(Key::End),
        "pageup" => Some(Key::PageUp),
        "pagedown" => Some(Key::PageDown),
        "f1" => Some(Key::F1),
        "f2" => Some(Key::F2),
        "f3" => Some(Key::F3),
        "f4" => Some(Key::F4),
        "f5" => Some(Key::F5),
        "f6" => Some(Key::F6),
        "f7" => Some(Key::F7),
        "f8" => Some(Key::F8),
        "f9" => Some(Key::F9),
        "f10" => Some(Key::F10),
        "f11" => Some(Key::F11),
        "f12" => Some(Key::F12),
        _ => None,
    }
}

async fn perform_actions(ctx: Ctx<Cdp>, args: Args) -> Result<Output, ToolError> {
    let steps = parse_steps(&args)?;
    let timeout = args.seconds_or("timeout", 5.0)?;
    let session = ctx.session().await?;
    let page = &session.inner().page;

    let mut results = Vec::with_capacity(steps.len());
    for step in &steps {
        results.push(run_step(&ctx, page, step, timeout).await?);
    }
    let url = page.url().await?;
    let title = page.title().await?;
    Ok(json!({
        "completed": results.len(),
        "steps": results,
        "url": url,
        "title": title,
    })
    .into())
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, json};

    use crate::mcp::Settings;
    use crate::mcp::cdp::{Cdp, host};
    use crate::sb_cdp::Browser;

    fn json_map(value: serde_json::Value) -> Map<String, serde_json::Value> {
        match value {
            serde_json::Value::Object(map) => map,
            other => panic!("expected a json object, got {other}"),
        }
    }

    #[tokio::test]
    async fn lazy_tool_groups_hide_until_enabled_and_reject_premature_calls() {
        let dir = tempfile::tempdir().expect("tempdir");
        let server = host(Settings::new(dir.path()));
        let initial = server.tool_names();
        assert!(initial.contains(&"enable_tools"));
        assert!(initial.contains(&"perform_actions"));
        assert!(!initial.contains(&"emulate_device"));
        assert!(!initial.contains(&"mock_network"));
        assert!(!initial.contains(&"install_extension"));
        assert!(!initial.contains(&"attach_browser"));

        let blocked = server
            .call("emulate_device", Map::new())
            .await
            .expect_err("disabled lazy tool must reject");
        assert!(blocked.to_string().contains("enable_tools"));

        let enabled = server
            .call(
                "enable_tools",
                json_map(json!({ "groups": ["device", "extensions"] })),
            )
            .await
            .expect("enable device and extensions groups");
        let text = enabled.render();
        assert!(text.contains("emulate_device"));
        assert!(text.contains("install_extension"));

        let after = server.tool_names();
        assert!(after.contains(&"emulate_device"));
        assert!(after.contains(&"throttle_cpu"));
        assert!(after.contains(&"install_extension"));
        assert!(!after.contains(&"mock_network"));
    }

    #[tokio::test]
    async fn device_presets_extensions_and_batch_validation_work_on_mocked_cdp() {
        let dir = tempfile::tempdir().expect("tempdir");
        let server = host(Settings::new(dir.path()));
        let (browser, ctrl) = Browser::new_mocked();
        ctrl.reply("Extensions.loadUnpacked", json!({ "id": "ext-99" }));
        ctrl.reply("Extensions.uninstall", json!({}));
        let cdp = Cdp::attach(browser).await.expect("attach mocked cdp");
        server
            .ctx()
            .start(async move { Ok::<_, crate::mcp::ToolError>(cdp) })
            .await
            .expect("seed cdp session");

        server
            .call(
                "enable_tools",
                json_map(json!({ "groups": ["device", "extensions", "mocks"] })),
            )
            .await
            .expect("enable groups");

        let presets = server
            .call("emulate_device", Map::new())
            .await
            .expect("list presets");
        assert!(presets.render().contains("iPhone 15"));

        let emulated = server
            .call("emulate_device", json_map(json!({ "device": "iPhone 15" })))
            .await
            .expect("emulate iPhone 15");
        assert!(emulated.render().contains("393"));

        let installed = server
            .call("install_extension", json_map(json!({ "path": "/tmp/ext" })))
            .await
            .expect("install extension");
        assert!(installed.render().contains("ext-99"));

        let mocked = server
            .call(
                "mock_network",
                json_map(json!({ "url": "*/api/test*", "behavior": "abort" })),
            )
            .await
            .expect("mock network");
        assert!(mocked.render().contains("abort"));

        let bad_batch = server
            .call("perform_actions", json_map(json!({ "actions": [] })))
            .await
            .expect_err("empty batch must fail");
        assert!(bad_batch.to_string().contains("between 1"));

        let bad_snap = server
            .call(
                "page_snapshot",
                json_map(json!({ "find": "Sign in", "viewport": true })),
            )
            .await
            .expect_err("find + viewport must fail");
        assert!(bad_snap.to_string().contains("cannot combine"));
    }

    #[tokio::test]
    async fn perform_actions_validates_press_early_and_accepts_space_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let server = host(Settings::new(dir.path()));
        let (browser, ctrl) = Browser::new_mocked();
        let cdp = Cdp::attach(browser).await.expect("attach mocked cdp");
        server
            .ctx()
            .start(async move { Ok::<_, crate::mcp::ToolError>(cdp) })
            .await
            .expect("seed cdp session");

        let before_key_calls = ctrl.calls_to("Input.dispatchKeyEvent").len();
        let invalid = server
            .call(
                "perform_actions",
                json_map(json!({
                    "actions": [
                        { "action": "press", "value": "Enter" },
                        { "action": "press", "value": "NotARealKey" }
                    ]
                })),
            )
            .await
            .expect_err("invalid press key must fail before running step 0");
        assert!(invalid.to_string().contains("unsupported key"), "{invalid}");
        assert_eq!(
            ctrl.calls_to("Input.dispatchKeyEvent").len(),
            before_key_calls,
            "earlier press step must not execute when a later step is invalid"
        );

        let spaced = server
            .call(
                "perform_actions",
                json_map(json!({
                    "actions": [
                        { "action": "press", "value": " " }
                    ]
                })),
            )
            .await
            .expect("single ASCII space must be accepted as Key::Space");
        assert!(spaced.render().contains("\"value\": \" \""));
        assert!(
            ctrl.calls_to("Input.dispatchKeyEvent").len() > before_key_calls,
            "space key must dispatch key events"
        );
    }
}
