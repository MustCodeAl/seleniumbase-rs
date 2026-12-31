//! Step-to-`sb_cdp` execution helpers and launch option translation.

use std::path::PathBuf;
use std::str::FromStr as _;
use std::time::Duration;

use seleniumbase_rs::Browser as BrowserKind;
use seleniumbase_rs::sb_cdp::{LaunchOptions, Page, SelectBy, State};
use seleniumbase_rs_converter::{Step, StepType, env_name};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::keys::{finite_i64, map_cdp_key, non_negative_u64, non_negative_usize};
use crate::script_events::ScriptBrowserOptions;

/// Outcome of executing a single canonical [`Step`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum StepOutcome {
    /// Step completed without error.
    Passed,
    /// Step was skipped with a human-readable warning.
    Skipped(String),
}

/// Returns a skip reason if `step` should be skipped without launching a browser.
pub(super) fn is_skippable_step(step: &Step) -> Option<String> {
    match &step.step_type {
        StepType::Unsupported => {
            let reason = step
                .description
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("unsupported step has no live replay equivalent");
            Some(reason.to_owned())
        }
        StepType::Unknown(raw) => Some(format!("unknown step type {raw:?} skipped")),
        _ => None,
    }
}

/// Builds `sb_cdp` [`LaunchOptions`] from Script Studio browser preferences.
pub(super) fn build_launch_options(
    options: &ScriptBrowserOptions,
) -> Result<LaunchOptions, String> {
    let mut builder = LaunchOptions::builder().headless(options.headless);
    if let Some(raw_browser) = options.browser.as_deref() {
        let trimmed = raw_browser.trim();
        if !trimmed.is_empty() {
            let kind = BrowserKind::from_str(trimmed)
                .map_err(|err| format!("invalid browser {trimmed:?}: {err}"))?;
            builder = builder.browser(kind);
        }
    }
    builder
        .build()
        .map_err(|err| format!("invalid browser launch options: {err}"))
}

/// Executes one canonical [`Step`] against a live `sb_cdp` [`Page`].
pub(super) async fn execute_step(
    page: &Page,
    step: &Step,
    selector: Option<&str>,
    cancel: &CancellationToken,
) -> Result<StepOutcome, String> {
    let outcome = match &step.step_type {
        StepType::Navigate => exec_navigate(page, step).await?,
        StepType::Click
        | StepType::DoubleClick
        | StepType::RightClick
        | StepType::Hover
        | StepType::ScrollIntoView
        | StepType::Check
        | StepType::Uncheck
        | StepType::AssertElement => exec_locator_action(page, &step.step_type, selector).await?,
        StepType::Change | StepType::SetValue => exec_input(page, selector, step).await?,
        StepType::Select => exec_select(page, selector, step).await?,
        StepType::KeyPress => exec_key_press(page, selector, step).await?,
        StepType::SetFiles => exec_set_files(page, selector, step).await?,
        StepType::Scroll | StepType::Viewport => exec_geometry(page, step).await?,
        StepType::WaitFor => exec_wait_for(page, selector, step).await?,
        StepType::AssertText | StepType::AssertExactText => {
            exec_assert_text(page, selector, step).await?
        }
        StepType::AssertTitle | StepType::AssertUrl => exec_page_expect(page, step).await?,
        StepType::WaitForLoad => {
            page.wait_for_load().await.map_err(|err| err.to_string())?;
            StepOutcome::Passed
        }
        StepType::Sleep => exec_sleep(step, cancel).await?,
        StepType::Screenshot => exec_screenshot(page, step).await?,
        StepType::Evaluate => exec_evaluate(page, step).await?,
        StepType::Unsupported | StepType::Unknown(_) => {
            let reason =
                is_skippable_step(step).unwrap_or_else(|| String::from("unsupported step skipped"));
            return Ok(StepOutcome::Skipped(reason));
        }
    };

    if matches!(outcome, StepOutcome::Passed)
        && step.navigates == Some(true)
        && step.step_type != StepType::Navigate
    {
        page.wait_for_load().await.map_err(|err| err.to_string())?;
    }

    Ok(outcome)
}

async fn exec_navigate(page: &Page, step: &Step) -> Result<StepOutcome, String> {
    let Some(url) = step.url.as_deref().filter(|u| !u.trim().is_empty()) else {
        return Ok(StepOutcome::Skipped(String::from("navigate has no url")));
    };
    page.goto(url).await.map_err(|err| err.to_string())?;
    Ok(StepOutcome::Passed)
}

async fn exec_locator_action(
    page: &Page,
    step_type: &StepType,
    selector: Option<&str>,
) -> Result<StepOutcome, String> {
    let Some(sel) = selector else {
        return Ok(StepOutcome::Skipped(format!(
            "{} has no selector",
            step_type.as_str()
        )));
    };
    let loc = page.locator(sel);
    let res = match step_type {
        StepType::Click => loc.click().await,
        StepType::DoubleClick => loc.double_click().await,
        StepType::RightClick => loc.right_click().await,
        StepType::Hover => loc.hover().await,
        StepType::ScrollIntoView => loc.scroll_into_view().await,
        StepType::Check => loc.check().await,
        StepType::Uncheck => loc.uncheck().await,
        StepType::AssertElement => loc.expect().to_be_visible().await,
        _ => {
            return Ok(StepOutcome::Skipped(String::from(
                "unsupported locator action",
            )));
        }
    };
    res.map_err(|err| err.to_string())?;
    Ok(StepOutcome::Passed)
}

async fn exec_input(
    page: &Page,
    selector: Option<&str>,
    step: &Step,
) -> Result<StepOutcome, String> {
    let Some(sel) = selector else {
        return Ok(StepOutcome::Skipped(format!(
            "{} has no selector",
            step.step_type.as_str()
        )));
    };
    let loc = page.locator(sel);
    if step.step_type == StepType::SetValue {
        loc.set_value(step.value.as_deref().unwrap_or(""))
            .await
            .map_err(|err| err.to_string())?;
    } else {
        let text = if step.sensitive == Some(true) {
            let var = env_name(step.secret.as_deref().unwrap_or(""));
            std::env::var(&var).unwrap_or_default()
        } else {
            step.value.clone().unwrap_or_default()
        };
        loc.type_text(text).await.map_err(|err| err.to_string())?;
    }
    Ok(StepOutcome::Passed)
}

async fn exec_select(
    page: &Page,
    selector: Option<&str>,
    step: &Step,
) -> Result<StepOutcome, String> {
    let Some(sel) = selector else {
        return Ok(StepOutcome::Skipped(String::from("select has no selector")));
    };
    let by = if let Some(text) = step.text.as_deref().filter(|t| !t.is_empty()) {
        SelectBy::Text(text)
    } else if let Some(val) = step.value.as_deref().filter(|v| !v.is_empty()) {
        SelectBy::Value(val)
    } else if let Some(idx) = non_negative_usize(step.index) {
        SelectBy::Index(idx)
    } else {
        return Ok(StepOutcome::Skipped(String::from("select has no option")));
    };
    page.locator(sel)
        .select_option(by)
        .await
        .map_err(|err| err.to_string())?;
    Ok(StepOutcome::Passed)
}

async fn exec_key_press(
    page: &Page,
    selector: Option<&str>,
    step: &Step,
) -> Result<StepOutcome, String> {
    let Some(raw) = step.key.as_deref().filter(|k| !k.is_empty()) else {
        return Ok(StepOutcome::Skipped(String::from("keyPress has no key")));
    };
    if let Some(key) = map_cdp_key(raw) {
        let res = match selector {
            Some(sel) => page.locator(sel).press(key).await,
            None => page.keyboard().press(key).await,
        };
        res.map_err(|err| err.to_string())?;
        return Ok(StepOutcome::Passed);
    }
    let mut chars = raw.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        if let Some(sel) = selector {
            page.locator(sel)
                .focus()
                .await
                .map_err(|err| err.to_string())?;
        }
        page.keyboard()
            .type_char(ch)
            .await
            .map_err(|err| err.to_string())?;
        return Ok(StepOutcome::Passed);
    }
    Ok(StepOutcome::Skipped(format!(
        "key {raw:?} has no sb_cdp Key mapping"
    )))
}

async fn exec_set_files(
    page: &Page,
    selector: Option<&str>,
    step: &Step,
) -> Result<StepOutcome, String> {
    let Some(sel) = selector else {
        return Ok(StepOutcome::Skipped(String::from(
            "setFiles has no selector",
        )));
    };
    let raw_names: Vec<&str> = step
        .names
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(String::as_str)
        .filter(|name| !name.is_empty())
        .collect();
    if raw_names.is_empty() {
        return Ok(StepOutcome::Skipped(String::from("setFiles has no files")));
    }

    let mut files = Vec::with_capacity(raw_names.len());
    for raw in raw_names {
        let abs: PathBuf = tokio::fs::canonicalize(raw)
            .await
            .map_err(|err| format!("failed to resolve file {raw:?}: {err}"))?;
        files.push(abs.to_string_lossy().into_owned());
    }

    page.locator(sel)
        .focus()
        .await
        .map_err(|err| err.to_string())?;
    let active = page
        .execute(
            "Runtime.evaluate",
            json!({ "expression": "document.activeElement" }),
        )
        .await
        .map_err(|err| err.to_string())?;
    let Some(object_id) = active["result"]["objectId"].as_str() else {
        return Err(String::from(
            "failed to locate focused file input element for setFiles",
        ));
    };
    page.execute(
        "DOM.setFileInputFiles",
        json!({ "files": files, "objectId": object_id }),
    )
    .await
    .map_err(|err| err.to_string())?;
    Ok(StepOutcome::Passed)
}

async fn exec_geometry(page: &Page, step: &Step) -> Result<StepOutcome, String> {
    if step.step_type == StepType::Scroll {
        let (Some(x), Some(y)) = (finite_i64(step.x), finite_i64(step.y)) else {
            return Ok(StepOutcome::Skipped(String::from(
                "scroll has no numeric position",
            )));
        };
        page.evaluate(format!("window.scrollTo({x}, {y})"))
            .await
            .map_err(|err| err.to_string())?;
    } else {
        let (Some(w), Some(h)) = (finite_i64(step.width), finite_i64(step.height)) else {
            return Ok(StepOutcome::Skipped(String::from("viewport has no size")));
        };
        if w <= 0 || h <= 0 {
            return Ok(StepOutcome::Skipped(String::from(
                "viewport dimensions must be positive",
            )));
        }
        page.window()
            .set_bounds(0, 0, w, h)
            .await
            .map_err(|err| err.to_string())?;
    }
    Ok(StepOutcome::Passed)
}

async fn exec_wait_for(
    page: &Page,
    selector: Option<&str>,
    step: &Step,
) -> Result<StepOutcome, String> {
    let Some(sel) = selector else {
        return Ok(StepOutcome::Skipped(String::from(
            "waitFor has no selector",
        )));
    };
    let state = if step.visible == Some(false) {
        State::Present
    } else {
        State::Visible
    };
    page.locator(sel)
        .wait_for(state)
        .await
        .map_err(|err| err.to_string())?;
    Ok(StepOutcome::Passed)
}

async fn exec_assert_text(
    page: &Page,
    selector: Option<&str>,
    step: &Step,
) -> Result<StepOutcome, String> {
    let Some(sel) = selector else {
        return Ok(StepOutcome::Skipped(format!(
            "{} has no selector",
            step.step_type.as_str()
        )));
    };
    let expected = step.text.as_deref().unwrap_or("");
    let expect = page.locator(sel).expect();
    let res = if step.step_type == StepType::AssertExactText {
        expect.to_have_text(expected).await
    } else {
        expect.to_contain_text(expected).await
    };
    res.map_err(|err| err.to_string())?;
    Ok(StepOutcome::Passed)
}

async fn exec_page_expect(page: &Page, step: &Step) -> Result<StepOutcome, String> {
    let res = if step.step_type == StepType::AssertTitle {
        page.expect()
            .to_have_title(step.text.as_deref().unwrap_or(""))
            .await
    } else {
        page.expect()
            .to_have_url(step.url.as_deref().unwrap_or(""))
            .await
    };
    res.map_err(|err| err.to_string())?;
    Ok(StepOutcome::Passed)
}

async fn exec_sleep(step: &Step, cancel: &CancellationToken) -> Result<StepOutcome, String> {
    let Some(ms) = non_negative_u64(step.duration_ms) else {
        return Ok(StepOutcome::Skipped(String::from("sleep has no duration")));
    };
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(String::from("step replay cancelled")),
        () = tokio::time::sleep(Duration::from_millis(ms)) => Ok(StepOutcome::Passed),
    }
}

async fn exec_screenshot(page: &Page, step: &Step) -> Result<StepOutcome, String> {
    let bytes = page.screenshot().await.map_err(|err| err.to_string())?;
    if let Some(path) = step.value.as_deref().filter(|p| !p.trim().is_empty()) {
        tokio::fs::write(path, &bytes)
            .await
            .map_err(|err| format!("failed to save screenshot {path:?}: {err}"))?;
    }
    Ok(StepOutcome::Passed)
}

async fn exec_evaluate(page: &Page, step: &Step) -> Result<StepOutcome, String> {
    let Some(script) = step.value.as_deref().filter(|s| !s.trim().is_empty()) else {
        return Ok(StepOutcome::Skipped(String::from("evaluate has no script")));
    };
    page.evaluate(script).await.map_err(|err| err.to_string())?;
    Ok(StepOutcome::Passed)
}
