use std::io;
use std::path::Path;

use super::super::{PromptKind, PromptOutcome, PromptPage, Scene};
use super::format::{
    ColorMode, ListingLength, PageInfo, devtools_report, help, listing_async, where_text_async,
};
use super::inspect::{
    JsonFormat, evaluate, evaluate_html, evaluate_text, inspect_cookies, inspect_find,
    inspect_storage,
};
use super::{Command, parse, save_screenshot, save_source};
use crate::common::color::sanitize;

pub(super) async fn run_tui_debugger(
    kind: PromptKind,
    test_id: &str,
    message: &str,
    scene: &Scene,
    folder: &Path,
    page: &dyn PromptPage,
) -> io::Result<PromptOutcome> {
    use crate::common::debug_prompt::tui::{DebugEffect, DebugMsg, DebugTui, run_debug_tui};

    let info = PageInfo::read(page).await;
    let rendered_listing =
        listing_async(kind, scene.clone(), ListingLength::Short, ColorMode::Plain).await?;
    let source_lines = parse_scene_lines(&rendered_listing);
    let url = match &info.url {
        Ok(url) => url.clone(),
        Err(error) => {
            tracing::debug!(%error, "TUI debugger could not read page URL");
            String::new()
        }
    };
    let mut tui = DebugTui::new(
        kind.label(),
        test_id,
        message,
        source_lines,
        url,
        info.title.clone().unwrap_or_default(),
    );

    let (eff_tx, mut eff_rx) = tokio::sync::mpsc::channel::<(
        DebugEffect,
        tokio::sync::oneshot::Sender<Option<DebugMsg>>,
    )>(4);

    let handle = std::thread::spawn(move || {
        run_debug_tui(&mut tui, |effect| {
            let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
            if eff_tx.blocking_send((effect, reply_tx)).is_err() {
                return None;
            }
            match reply_rx.blocking_recv() {
                Ok(msg) => msg,
                Err(error) => {
                    tracing::debug!(%error, "TUI debugger reply channel closed");
                    None
                }
            }
        })
    });

    while let Some((effect, reply_tx)) = eff_rx.recv().await {
        let msg = match effect {
            DebugEffect::RefreshPage => {
                let refreshed = PageInfo::read(page).await;
                let url = match refreshed.url {
                    Ok(url) => url,
                    Err(error) => {
                        tracing::debug!(%error, "TUI debugger refresh could not read page URL");
                        String::new()
                    }
                };
                Some(DebugMsg::PageSummary {
                    url,
                    title: refreshed.title.unwrap_or_default(),
                })
            }
            DebugEffect::RunCommand(cmd) => {
                Some(run_tui_command(&cmd, kind, test_id, scene, folder, page).await)
            }
        };
        if reply_tx.send(msg).is_err() {
            tracing::debug!("TUI debugger closed before receiving effect reply");
            break;
        }
    }

    tokio::task::spawn_blocking(move || handle.join())
        .await
        .map_err(io::Error::other)?
        .map_err(|payload| {
            let detail = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("unknown panic payload");
            io::Error::other(format!("debugger TUI thread panicked: {detail}"))
        })?
}

async fn run_tui_command(
    cmd: &str,
    kind: PromptKind,
    test_id: &str,
    scene: &Scene,
    folder: &Path,
    page: &dyn PromptPage,
) -> crate::common::debug_prompt::tui::DebugMsg {
    use crate::common::debug_prompt::tui::DebugMsg;

    match parse(cmd) {
        Command::Find(sel) => DebugMsg::Inspector {
            title: format!("find {}", sanitize(sel)),
            body: inspect_find(page, sel, ColorMode::Plain).await,
        },
        Command::Cookies => DebugMsg::Inspector {
            title: "cookies".to_owned(),
            body: inspect_cookies(page, ColorMode::Plain).await,
        },
        Command::Storage => DebugMsg::Inspector {
            title: "storage".to_owned(),
            body: inspect_storage(page, ColorMode::Plain).await,
        },
        Command::Html(sel) => {
            let title = if sel.is_empty() {
                "html".to_owned()
            } else {
                format!("html {}", sanitize(sel))
            };
            DebugMsg::Inspector {
                title,
                body: evaluate_html(page, sel, ColorMode::Plain).await,
            }
        }
        Command::Text(sel) => {
            let title = if sel.is_empty() {
                "text".to_owned()
            } else {
                format!("text {}", sanitize(sel))
            };
            DebugMsg::Inspector {
                title,
                body: evaluate_text(page, sel, ColorMode::Plain).await,
            }
        }
        Command::Js(expr) => DebugMsg::Inspector {
            title: format!("js {}", sanitize(expr)),
            body: evaluate(page, expr, JsonFormat::Pretty, ColorMode::Plain).await,
        },
        Command::Print(expr) => DebugMsg::Inspector {
            title: format!("p {}", sanitize(expr)),
            body: evaluate(page, expr, JsonFormat::Compact, ColorMode::Plain).await,
        },
        Command::Screenshot => DebugMsg::Output(sanitize(&save_screenshot(page, folder).await)),
        Command::Source => DebugMsg::Output(sanitize(&save_source(page, folder).await)),
        Command::Url => DebugMsg::Output(PageInfo::read(page).await.line(ColorMode::Plain)),
        Command::Devtools => DebugMsg::Output(devtools_report(page, ColorMode::Plain).await),
        Command::List => {
            let text =
                match listing_async(kind, scene.clone(), ListingLength::Short, ColorMode::Plain)
                    .await
                {
                    Ok(text) => text,
                    Err(error) => format!("failed to render listing: {error}\n"),
                };
            DebugMsg::Output(text)
        }
        Command::LongList => {
            let text =
                match listing_async(kind, scene.clone(), ListingLength::Long, ColorMode::Plain)
                    .await
                {
                    Ok(text) => text,
                    Err(error) => format!("failed to render listing: {error}\n"),
                };
            DebugMsg::Output(text)
        }
        Command::Where => {
            let info = PageInfo::read(page).await;
            let text = match where_text_async(
                kind,
                test_id.to_owned(),
                info,
                scene.clone(),
                ColorMode::Plain,
            )
            .await
            {
                Ok(text) => text,
                Err(error) => format!("failed to render location: {error}\n"),
            };
            DebugMsg::Output(text)
        }
        Command::JsUsage => DebugMsg::Output(
            "usage: js <expression>   (p and pp take an expression too)".to_owned(),
        ),
        Command::FindUsage => DebugMsg::Output(
            "usage: find <css selector>   (t [css] shows text, html [css] shows HTML)".to_owned(),
        ),
        Command::Help => DebugMsg::Output(help(kind, ColorMode::Plain)),
        Command::Unknown(word) => DebugMsg::Output(format!(
            "unknown command '{}'; h shows the commands",
            sanitize(word)
        )),
        _ => DebugMsg::Output(format!(
            "command handled in TUI or unsupported here: {}",
            sanitize(cmd)
        )),
    }
}

pub(in crate::common::debug_prompt) fn parse_scene_lines(raw: &str) -> Vec<(usize, String, bool)> {
    raw.lines()
        .filter_map(|line| {
            let trimmed = line.trim_start();
            let num_end = trimmed.find(|c: char| !c.is_ascii_digit())?;
            let num: usize = trimmed[..num_end].parse().ok()?;
            let rest = &trimmed[num_end..];
            let after_pad = rest.trim_start();
            let (active, content) = if let Some(stripped) = after_pad
                .strip_prefix("->")
                .or_else(|| after_pad.strip_prefix(">>"))
            {
                (
                    true,
                    stripped.strip_prefix(' ').unwrap_or(stripped).to_owned(),
                )
            } else {
                let code = rest.strip_prefix("     ").unwrap_or(after_pad);
                (false, code.to_owned())
            };
            Some((num, content, active))
        })
        .collect()
}
