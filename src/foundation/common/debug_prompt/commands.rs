use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;
use tokio::io::AsyncWriteExt;

use super::BREAKPOINTS_VARIABLE;
use super::render::{code_block, highlight_html, highlight_json, render_table, where_header};
use super::{
    COMMANDS, DebugPrompt, Failure, LineInput, MAX_FOLDER_LEN, MAX_NUMBERED_FILES, NO_POSITION,
    POST_MORTEM_COMMANDS, PromptKind, PromptOutcome, PromptPage, Scene, TerminalInput,
};
use crate::common::color::{Style, palette, sanitize, use_color};
use crate::error::{SeleniumBaseError, remediation_badge};

impl<I: LineInput, W: Write + Send> DebugPrompt<I, W> {
    /// Executes one parsed prompt command and returns `Some(outcome)` when the
    /// pause loop should finish.
    pub(super) async fn run_command(
        &mut self,
        command: Command<'_>,
        page: &dyn PromptPage,
        ctx: &PauseContext<'_>,
    ) -> Result<Option<PromptOutcome>, SeleniumBaseError> {
        let color = self.color;
        match command {
            Command::Continue => return Ok(Some(PromptOutcome::Continue)),
            Command::Quit => return Ok(Some(PromptOutcome::Quit)),
            Command::Retry if ctx.kind == PromptKind::PostMortem => {
                return Ok(Some(PromptOutcome::Retry));
            }
            Command::Retry => {
                self.say("retry is only possible after a failed test (--sbdb)\n")?;
            }
            Command::Screenshot => {
                let report = save_screenshot(page, ctx.folder).await;
                self.say(&format!("{}\n", sanitize(&report)))?;
            }
            Command::Source => {
                let report = save_source(page, ctx.folder).await;
                self.say(&format!("{}\n", sanitize(&report)))?;
            }
            Command::Url => {
                let info = PageInfo::read(page).await;
                self.say(&format!("{}\n", info.line(color)))?;
            }
            Command::Js(expression) => {
                let report = evaluate(page, expression, /* pretty = */ true, color).await;
                self.say(&format!("{report}\n"))?;
            }
            Command::Print(expression) => {
                let report = evaluate(page, expression, /* pretty = */ false, color).await;
                self.say(&format!("{report}\n"))?;
            }
            Command::JsUsage => {
                self.say("usage: js <expression>   (p and pp take an expression too)\n")?;
            }
            Command::FindUsage => {
                self.say(
                    "usage: find <css selector>   (t [css] shows text, html [css] shows HTML)\n",
                )?;
            }
            Command::Find(selector) => {
                let report = inspect_find(page, selector, color).await;
                self.say(&format!("{report}\n"))?;
            }
            Command::Text(selector) => {
                let report = evaluate_text(page, selector, color).await;
                self.say(&format!("{report}\n"))?;
            }
            Command::Html(selector) => {
                let report = evaluate_html(page, selector, color).await;
                self.say(&format!("{report}\n"))?;
            }
            Command::Cookies => {
                let report = inspect_cookies(page, color).await;
                self.say(&format!("{report}\n"))?;
            }
            Command::Storage => {
                let report = inspect_storage(page, color).await;
                self.say(&format!("{report}\n"))?;
            }
            Command::List => {
                let text =
                    listing_async(ctx.kind, ctx.scene.clone(), /* long = */ false, color).await?;
                self.say(&text)?;
            }
            Command::LongList => {
                let text =
                    listing_async(ctx.kind, ctx.scene.clone(), /* long = */ true, color).await?;
                self.say(&text)?;
            }
            Command::Where => {
                let info = PageInfo::read(page).await;
                let text = where_text_async(
                    ctx.kind,
                    ctx.test_id.to_owned(),
                    info,
                    ctx.scene.clone(),
                    color,
                )
                .await?;
                self.say(&text)?;
            }
            Command::Devtools => {
                let report = devtools_report(page, color).await;
                self.say(&report)?;
            }
            #[cfg(feature = "tui")]
            Command::Tui => {
                match run_tui_debugger(
                    ctx.kind,
                    ctx.test_id,
                    ctx.message,
                    ctx.scene,
                    ctx.folder,
                    page,
                )
                .await
                {
                    Ok(PromptOutcome::Continue) => return Ok(Some(PromptOutcome::Continue)),
                    Ok(PromptOutcome::Quit) => return Ok(Some(PromptOutcome::Quit)),
                    Ok(PromptOutcome::Retry) if ctx.kind == PromptKind::PostMortem => {
                        return Ok(Some(PromptOutcome::Retry));
                    }
                    Ok(PromptOutcome::Retry) => {
                        self.say("retry is only possible after a failed test (--sbdb)\n")?;
                    }
                    Err(err) => self.say(&format!("failed to open TUI debugger: {err}\n"))?,
                }
            }
            Command::Help => self.say(&help(ctx.kind, color))?,
            Command::Empty => {}
            Command::Unknown(word) => {
                self.say(&format!(
                    "unknown command '{}'; h shows the commands\n",
                    sanitize(word)
                ))?;
            }
        }
        Ok(None)
    }

    /// Writes `text` in one piece, so a prompt of another process does not
    /// interleave with it, and flushes.
    pub(super) fn say(&mut self, text: &str) -> io::Result<()> {
        self.output.write_all(text.as_bytes())?;
        self.output.flush()
    }
}

pub(super) struct PauseContext<'a> {
    pub(super) kind: PromptKind,
    pub(super) test_id: &'a str,
    #[cfg(feature = "tui")]
    pub(super) message: &'a str,
    pub(super) scene: &'a Scene,
    pub(super) folder: &'a Path,
}

#[cfg(feature = "tui")]
async fn run_tui_debugger(
    kind: PromptKind,
    test_id: &str,
    message: &str,
    scene: &Scene,
    folder: &Path,
    page: &dyn PromptPage,
) -> io::Result<PromptOutcome> {
    use crate::common::debug_prompt::tui::{DebugEffect, DebugMsg, DebugTui, run_debug_tui};

    let info = PageInfo::read(page).await;
    let rendered_listing = listing_async(
        kind,
        scene.clone(),
        /* long = */ false,
        /* color = */ false,
    )
    .await?;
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
        .map_err(|_| io::Error::other("debugger TUI thread panicked"))?
}

#[cfg(feature = "tui")]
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
            body: inspect_find(page, sel, /* color = */ false).await,
        },
        Command::Cookies => DebugMsg::Inspector {
            title: "cookies".to_owned(),
            body: inspect_cookies(page, /* color = */ false).await,
        },
        Command::Storage => DebugMsg::Inspector {
            title: "storage".to_owned(),
            body: inspect_storage(page, /* color = */ false).await,
        },
        Command::Html(sel) => {
            let title = if sel.is_empty() {
                "html".to_owned()
            } else {
                format!("html {}", sanitize(sel))
            };
            DebugMsg::Inspector {
                title,
                body: evaluate_html(page, sel, /* color = */ false).await,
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
                body: evaluate_text(page, sel, /* color = */ false).await,
            }
        }
        Command::Js(expr) => DebugMsg::Inspector {
            title: format!("js {}", sanitize(expr)),
            body: evaluate(
                page, expr, /* pretty = */ true, /* color = */ false,
            )
            .await,
        },
        Command::Print(expr) => DebugMsg::Inspector {
            title: format!("p {}", sanitize(expr)),
            body: evaluate(
                page, expr, /* pretty = */ false, /* color = */ false,
            )
            .await,
        },
        Command::Screenshot => DebugMsg::Output(sanitize(&save_screenshot(page, folder).await)),
        Command::Source => DebugMsg::Output(sanitize(&save_source(page, folder).await)),
        Command::Url => DebugMsg::Output(PageInfo::read(page).await.line(/* color = */ false)),
        Command::Devtools => DebugMsg::Output(devtools_report(page, /* color = */ false).await),
        Command::List => {
            let text = match listing_async(
                kind,
                scene.clone(),
                /* long = */ false,
                /* color = */ false,
            )
            .await
            {
                Ok(text) => text,
                Err(error) => format!("failed to render listing: {error}\n"),
            };
            DebugMsg::Output(text)
        }
        Command::LongList => {
            let text = match listing_async(
                kind,
                scene.clone(),
                /* long = */ true,
                /* color = */ false,
            )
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
                /* color = */ false,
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
        Command::Help => DebugMsg::Output(help(kind, /* color = */ false)),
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

#[cfg(feature = "tui")]
pub(super) fn parse_scene_lines(raw: &str) -> Vec<(usize, String, bool)> {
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

/// What a line typed at the prompt asks for.
#[derive(Debug, Eq, PartialEq)]
pub(super) enum Command<'a> {
    Continue,
    Retry,
    Quit,
    Screenshot,
    Source,
    Url,
    /// `js <expr>` and `pp <expr>`: the value, indented.
    Js(&'a str),
    /// `p <expr>`: the value on one line.
    Print(&'a str),
    JsUsage,
    /// `find <css>`: inspect up to 10 matching elements as a table.
    Find(&'a str),
    /// `text [css]`: the visible text of an element, or of the page.
    Text(&'a str),
    /// `html [css]`: the HTML of an element, or of the page.
    Html(&'a str),
    /// `cookies` / `ck`: list `document.cookie` entries visible to JavaScript.
    Cookies,
    /// `storage` / `ls`: list `localStorage` and `sessionStorage` entries.
    Storage,
    FindUsage,
    List,
    LongList,
    Where,
    Devtools,
    #[cfg(feature = "tui")]
    Tui,
    Help,
    Empty,
    Unknown(&'a str),
}

/// Parses one interactive debugger line into an action, matching short aliases case-insensitively.
pub(super) fn parse(line: &str) -> Command<'_> {
    let line = line.trim();
    let (word, rest) = line
        .split_once(char::is_whitespace)
        .map_or((line, ""), |(word, rest)| (word, rest.trim()));
    match word.to_ascii_lowercase().as_str() {
        "" => Command::Empty,
        "c" | "cont" | "continue" => Command::Continue,
        "q" | "quit" => Command::Quit,
        "r" | "retry" => Command::Retry,
        "s" | "screenshot" => Command::Screenshot,
        "src" | "source" => Command::Source,
        "u" | "url" => Command::Url,
        "js" | "p" | "pp" if rest.is_empty() => Command::JsUsage,
        "js" | "pp" => Command::Js(rest),
        "p" => Command::Print(rest),
        "f" | "find" if rest.is_empty() => Command::FindUsage,
        "f" | "find" => Command::Find(rest),
        "t" | "text" => Command::Text(rest),
        "html" => Command::Html(rest),
        "ck" | "cookies" => Command::Cookies,
        "ls" | "storage" => Command::Storage,
        "l" | "list" => Command::List,
        "ll" | "longlist" => Command::LongList,
        "w" | "where" => Command::Where,
        "dt" | "devtools" => Command::Devtools,
        #[cfg(feature = "tui")]
        "tui" => Command::Tui,
        "h" | "help" | "?" => Command::Help,
        _ => Command::Unknown(word),
    }
}

/// Async wrapper around [`banner`] so source loading never runs on an async worker.
pub(super) async fn banner_async(
    kind: PromptKind,
    test_id: String,
    message: String,
    page: PageInfo,
    scene: Scene,
    color: bool,
) -> io::Result<String> {
    tokio::task::spawn_blocking(move || banner(kind, &test_id, &message, &page, &scene, color))
        .await
        .map_err(io::Error::other)
}

/// Async wrapper around [`listing`] so source loading never runs on an async worker.
async fn listing_async(
    kind: PromptKind,
    scene: Scene,
    long: bool,
    color: bool,
) -> io::Result<String> {
    tokio::task::spawn_blocking(move || listing(kind, &scene, long, color))
        .await
        .map_err(io::Error::other)
}

/// Async wrapper around [`where_text`] so source loading never runs on an async worker.
async fn where_text_async(
    kind: PromptKind,
    test_id: String,
    page: PageInfo,
    scene: Scene,
    color: bool,
) -> io::Result<String> {
    tokio::task::spawn_blocking(move || where_text(kind, &test_id, &page, &scene, color))
        .await
        .map_err(io::Error::other)
}

/// The text a pause starts with, ending at the prompt for the first command.
fn banner(
    kind: PromptKind,
    test_id: &str,
    message: &str,
    page: &PageInfo,
    scene: &Scene,
    color: bool,
) -> String {
    let mut text = String::from("\n");
    text.push_str(&label_style(kind).paint(format!("[{}]", kind.label()), color));
    if !message.is_empty() {
        text.push_str(": ");
        text.push_str(&sanitize(message));
    }
    text.push('\n');
    text.push_str(&test_line(test_id, page, color));

    text.push_str(&code_block(kind, scene, /* long = */ false, color));
    // Under the code and next to the prompt, where sbdb prints the failure details.
    if let Some(failure) = scene.failure() {
        text.push_str(&failure_lines(failure, color));
    }
    if kind.invites_manual_actions() {
        text.push_str("Perform your manual actions in the browser now.\n");
    }
    text.push_str(&palette::DIM.paint(commands(kind), color));
    text.push_str("\nType 'c' and press [ENTER] to continue execution: ");
    text
}

/// The commands line of a banner or of `h`.
const fn commands(kind: PromptKind) -> &'static str {
    match kind {
        PromptKind::PostMortem => POST_MORTEM_COMMANDS,
        _ => COMMANDS,
    }
}

/// The style of the `[LABEL]` that starts a banner: bold cyan for breakpoints
/// and bold red for a post-mortem, adapting cleanly to dark and light terminal
/// backgrounds.
const fn label_style(kind: PromptKind) -> Style {
    match kind {
        PromptKind::PostMortem => palette::ERROR,
        _ => palette::BANNER_LABEL,
    }
}

/// The test and the page, as the second line of a banner.
fn test_line(test_id: &str, page: &PageInfo, color: bool) -> String {
    format!(
        "  {}  {}   {}\n",
        palette::DIM.paint("test:", color),
        palette::STEP.paint(sanitize(test_id), color),
        page.line(color)
    )
}

/// The lines that say what failed: the error, the step it was about with its
/// selector and address highlighted, the remediation badge, and the recovery hint.
pub(super) fn failure_lines(failure: &Failure, color: bool) -> String {
    let mut text = format!(
        "  {} {}\n",
        palette::DIM.paint("error:", color),
        palette::ERROR.paint(sanitize(failure.message()), color)
    );
    if failure.selector().is_some() || failure.url().is_some() {
        text.push_str(&format!(
            "  {}  {}",
            palette::DIM.paint("step:", color),
            palette::WARNING.paint(sanitize(failure.label()), color)
        ));
        if let Some(selector) = failure.selector() {
            text.push_str(&format!(
                "   selector {}",
                palette::STEP.paint(sanitize(selector), color)
            ));
        }
        if let Some(url) = failure.url() {
            text.push_str(&format!(
                "   url {}",
                palette::PATH.paint(sanitize(url), color)
            ));
        }
        text.push('\n');
    }
    if let Some(remediation) = failure.remediation() {
        let (badge, style) = remediation_badge(remediation);
        text.push_str(&format!(
            "  {}  {}\n",
            palette::DIM.paint("next:", color),
            style.paint(badge, color)
        ));
    }
    if let Some(hint) = failure.hint() {
        text.push_str(&format!(
            "  {}  {}\n",
            palette::WARNING.paint("hint:", color),
            sanitize(hint)
        ));
    }
    text
}

/// The answer to `l` and `ll`: the code of the scene, or why there is none.
fn listing(kind: PromptKind, scene: &Scene, long: bool, color: bool) -> String {
    let block = code_block(kind, scene, long, color);
    if block.is_empty() {
        format!("{NO_POSITION}\n")
    } else {
        block
    }
}

/// The answer to `w`: where the pause is, and the test and page.
fn where_text(
    kind: PromptKind,
    test_id: &str,
    page: &PageInfo,
    scene: &Scene,
    color: bool,
) -> String {
    let mut text = match scene.spot() {
        Some(spot) => where_header(kind, spot, color),
        None => format!("{NO_POSITION}\n"),
    };
    text.push_str(&test_line(test_id, page, color));
    text
}

/// The answer to `dt`.
async fn devtools_report(page: &dyn PromptPage, color: bool) -> String {
    match page.devtools_url().await {
        Ok(Some(url)) => format!(
            "DevTools: {}\nOpen it in a Chrome window; the prompt does not open one.\n",
            palette::PATH.paint(sanitize(&url), color)
        ),
        Ok(None) => "DevTools is not reachable from this browser: the pure CDP engine (sb_cdp) has an endpoint to point at, and `sbrs devtools` starts a browser that has one.\n".to_owned(),
        Err(error) => format!("could not look for DevTools: {}\n", sanitize(&error.to_string())),
    }
}

/// What the page answered when the prompt asked for its address and title.
pub(super) struct PageInfo {
    /// The address, or why the page cannot be asked.
    url: Result<String, SeleniumBaseError>,
    /// The title, when it could be read.
    title: Option<String>,
}

impl PageInfo {
    pub(super) async fn read(page: &dyn PromptPage) -> Self {
        let url = page.url().await;
        let title = match page.title().await {
            Ok(title) => Some(title),
            Err(error) => {
                tracing::debug!(%error, "debug prompt could not read page title");
                None
            }
        };
        Self { url, title }
    }

    /// `page: <url>  "<title>"`, or why the page cannot be asked.
    fn line(&self, color: bool) -> String {
        match (&self.url, &self.title) {
            (Ok(url), Some(title)) => format!(
                "page: {}  {}",
                palette::PATH.paint(sanitize(url), color),
                palette::DIM.paint(format!("\"{}\"", sanitize(title)), color)
            ),
            (Ok(url), None) => format!("page: {}", palette::PATH.paint(sanitize(url), color)),
            (Err(error), _) => format!("page: (unavailable: {})", sanitize(&error.to_string())),
        }
    }
}

/// The expression `find` evaluates: the total match count, up to 10 matching
/// elements (tag, id, class, visibility, enabled state, text), and the first
/// element's bounding box and viewport status, or the selector's syntax error.
pub(super) fn find_script(selector: &str) -> String {
    let selector = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".to_owned());
    format!(
        "(function(s){{var n;try{{n=document.querySelectorAll(s)}}catch(e){{return {{error:String(e)}}}}\
         var items=[],limit=Math.min(n.length,10);\
         for(var i=0;i<limit;i++){{var e=n[i],b=e.getBoundingClientRect(),c=getComputedStyle(e);\
         var cls=typeof e.className==='string'?e.className.trim():(e.getAttribute&&e.getAttribute('class')||'').trim();\
         items.push({{index:i+1,tag:e.tagName.toLowerCase(),id:e.id||'',className:cls,\
         visible:!!(b.width&&b.height)&&c.visibility!=='hidden'&&c.display!=='none',\
         enabled:!e.disabled,\
         text:(e.innerText||e.textContent||'').trim().replace(/\\s+/g,' ').slice(0,120)}})}};\
         var r={{selector:s,count:n.length,items:items}};\
         if(n.length){{var fb=n[0].getBoundingClientRect();\
         r.firstBox=[Math.round(fb.x),Math.round(fb.y),Math.round(fb.width),Math.round(fb.height)];\
         r.inViewport=fb.bottom>0&&fb.right>0&&fb.top<innerHeight&&fb.left<innerWidth}}\
         return r}})({selector})"
    )
}

/// The expression `cookies` evaluates: every non-HttpOnly cookie visible to
/// `document.cookie` as `{name, value}` objects.
const fn cookies_script() -> &'static str {
    "(function(){var raw=document.cookie||'';if(!raw.trim())return [];\
     return raw.split(';').map(function(p){var i=p.indexOf('=');\
     if(i<0)return {name:p.trim(),value:''};\
     return {name:p.slice(0,i).trim(),value:p.slice(i+1).trim()}}).filter(function(c){return c.name.length>0})})()"
}

/// The expression `storage` evaluates: all keys and values from `localStorage`
/// and `sessionStorage`, catching security errors on restricted origins.
const fn storage_script() -> &'static str {
    "(function(){var rows=[];function collect(area,store){try{\
     for(var i=0;i<store.length;i++){var k=store.key(i);\
     if(k!==null)rows.push({area:area,key:k,value:String(store.getItem(k)||'')})}}\
     catch(e){rows.push({area:area,key:'<inaccessible>',value:String(e)})}}\
     collect('local',window.localStorage);collect('session',window.sessionStorage);return rows})()"
}

/// The expression `text` and `html` evaluate: the first 2000 characters of the
/// visible text or the HTML of `selector`, or of the whole page when it is empty.
fn text_script(selector: &str, html: bool) -> String {
    let selector = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".to_owned());
    let read = if html {
        "e.outerHTML"
    } else {
        "(e.innerText||e.textContent||'')"
    };
    format!(
        "(function(s){{var e;try{{e=s?document.querySelector(s):\
         (document.body||document.documentElement)}}catch(x){{return 'error: '+x}}\
         if(!e)return 'no element matches '+s;\
         var t=String({read});return t.length>2000?t.slice(0,2000)+' ... ('+t.length+' characters)':t}})({selector})"
    )
}

/// The answer to `h`.
fn help(kind: PromptKind, color: bool) -> String {
    let mut text = format!("{}\n", palette::DIM.paint(commands(kind), color));
    text.push_str("  c, continue   go on with the test\n");
    if kind == PromptKind::PostMortem {
        text.push_str("  r, retry      run the test again with a new browser\n");
    }
    text.push_str(
        "  s, screenshot save the viewport as breakpoint_<n>.png\n  src, source   save the page's HTML as page_source_<n>.html\n  u, url        show the page's address and title\n  js <expr>     evaluate a JavaScript expression and show its value\n  pp <expr>     the same as js\n  p <expr>      the same, on one line\n  find <css>    inspect up to 10 matching elements as a table (f)\n  text [css]    the visible text of an element or the page (t)\n  html [css]    the HTML of an element or the page\n  cookies, ck   list document.cookie entries visible to JavaScript\n  storage, ls   list localStorage and sessionStorage entries\n  l, list       list the code around the pause again\n  ll, longlist  list more of it\n  w, where      show where in the test the pause is\n  dt, devtools  show the address of Chrome's DevTools for this tab\n  tui           open the interactive terminal debugger UI (when built with feature tui)\n  q, quit       stop the test\n",
    );
    text
}

/// Saves the viewport as `breakpoint_<n>.png` in `folder`; what to tell the
/// person.
pub(super) async fn save_screenshot(page: &dyn PromptPage, folder: &Path) -> String {
    match page.screenshot_png().await {
        Ok(bytes) => match save_numbered(folder, "breakpoint", "png", &bytes).await {
            Ok(path) => format!("saved {}", path.display()),
            Err(error) => format!("could not save the screenshot: {error}"),
        },
        Err(error) => format!("could not take a screenshot: {error}"),
    }
}

/// Saves the page's HTML as `page_source_<n>.html` in `folder`; what to tell
/// the person.
async fn save_source(page: &dyn PromptPage, folder: &Path) -> String {
    match page.page_source().await {
        Ok(html) => match save_numbered(folder, "page_source", "html", html.as_bytes()).await {
            Ok(path) => format!("saved {}", path.display()),
            Err(error) => format!("could not save the page source: {error}"),
        },
        Err(error) => format!("could not read the page source: {error}"),
    }
}

/// Formats an evaluation failure safely with optional color on the label.
fn format_eval_error(error: &SeleniumBaseError, color: bool) -> String {
    format!(
        "{} {}",
        palette::ERROR.paint("error:", color),
        sanitize(&error.to_string())
    )
}

/// The value of `expression` as JSON (highlighted when `color` is on), or the error.
async fn evaluate(page: &dyn PromptPage, expression: &str, pretty: bool, color: bool) -> String {
    // A trailing `;` is fine at a prompt, but not inside `return (..)`.
    let expression = expression.trim_end_matches(|c: char| c == ';' || c.is_whitespace());
    match page.evaluate(expression).await {
        Ok(value) => {
            let json = if pretty {
                serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
            } else {
                value.to_string()
            };
            highlight_json(&json, color)
        }
        Err(error) => format_eval_error(&error, color),
    }
}

/// Evaluates `text [css]` and returns sanitized plain text.
async fn evaluate_text(page: &dyn PromptPage, selector: &str, color: bool) -> String {
    match page
        .evaluate(&text_script(selector, /* html = */ false))
        .await
    {
        Ok(Value::String(text)) => sanitize(&text),
        Ok(value) => highlight_json(&value.to_string(), color),
        Err(error) => format_eval_error(&error, color),
    }
}

/// Evaluates `html [css]` and returns syntax-highlighted HTML when `color` is on.
async fn evaluate_html(page: &dyn PromptPage, selector: &str, color: bool) -> String {
    match page
        .evaluate(&text_script(selector, /* html = */ true))
        .await
    {
        Ok(Value::String(html)) => highlight_html(&html, color),
        Ok(value) => highlight_json(&value.to_string(), color),
        Err(error) => format_eval_error(&error, color),
    }
}

/// Evaluates `find <css>` and renders matching elements as a Unicode table.
async fn inspect_find(page: &dyn PromptPage, selector: &str, color: bool) -> String {
    match page.evaluate(&find_script(selector)).await {
        Ok(value) => format_find_result(selector, &value, color),
        Err(error) => format_eval_error(&error, color),
    }
}

/// Evaluates `cookies` / `ck` and renders a `Name | Value` Unicode table.
async fn inspect_cookies(page: &dyn PromptPage, color: bool) -> String {
    match page.evaluate(cookies_script()).await {
        Ok(value) => format_cookies_result(&value, color),
        Err(error) => format_eval_error(&error, color),
    }
}

/// Evaluates `storage` / `ls` and renders an `Area | Key | Value` Unicode table.
async fn inspect_storage(page: &dyn PromptPage, color: bool) -> String {
    match page.evaluate(storage_script()).await {
        Ok(value) => format_storage_result(&value, color),
        Err(error) => format_eval_error(&error, color),
    }
}

fn non_empty_or_dash(value: Option<&str>) -> String {
    match value.map(str::trim) {
        Some(text) if !text.is_empty() => text.to_owned(),
        _ => "-".to_owned(),
    }
}

fn bool_cell(value: Option<bool>) -> String {
    match value {
        Some(true) => "yes".to_owned(),
        Some(false) => "no".to_owned(),
        None => "-".to_owned(),
    }
}

fn format_coord(value: &Value) -> String {
    if let Some(int_val) = value.as_i64() {
        return int_val.to_string();
    }
    if let Some(float_val) = value.as_f64()
        && float_val.is_finite()
    {
        let rounded = float_val.round();
        let normalized = if rounded == 0.0 { 0.0 } else { rounded };
        return format!("{normalized:.0}");
    }
    "0".to_owned()
}

/// Formats the structured JSON returned by `find_script` as a summary line
/// and a Unicode table of up to 10 matched elements.
fn format_find_result(selector: &str, value: &Value, color: bool) -> String {
    const HEADERS: [&str; 7] = ["#", "Tag", "Id", "Class", "Vis", "En", "Text"];
    const WIDTHS: [usize; 7] = [3, 12, 18, 22, 3, 3, 36];

    if let Some(err) = value.get("error").and_then(Value::as_str) {
        return format!(
            "{} {}",
            palette::ERROR.paint("selector error:", color),
            sanitize(err)
        );
    }
    let Some(count) = value.get("count").and_then(Value::as_u64) else {
        if value.is_null() {
            return render_table(
                &HEADERS,
                &[],
                &WIDTHS,
                &format!("no elements matched {}", sanitize(selector)),
                color,
            );
        }
        let pretty = serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string());
        return highlight_json(&pretty, color);
    };

    let items = value
        .get("items")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let shown = u64::try_from(items.len()).unwrap_or(u64::MAX);
    let showing = if count > shown {
        format!("{count} matches, showing first {}", items.len())
    } else if count == 1 {
        "1 match".to_owned()
    } else {
        format!("{count} matches")
    };
    let mut header = format!(
        "find {} ({showing})",
        palette::STEP.paint(sanitize(selector), color)
    );
    if let Some([x, y, width, height]) = value
        .get("firstBox")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    {
        let x = format_coord(x);
        let y = format_coord(y);
        let width_str = format_coord(width);
        let height_str = format_coord(height);
        let vp = match value.get("inViewport").and_then(Value::as_bool) {
            Some(true) => "in viewport",
            Some(false) => "off-screen",
            None => "viewport unknown",
        };
        header.push_str(&format!(
            "  first box: ({x}, {y}) {width_str}x{height_str} [{vp}]"
        ));
    }

    let rows: Vec<Vec<String>> = items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let num = item
                .get("index")
                .and_then(Value::as_u64)
                .map_or_else(|| (idx + 1).to_string(), |n| n.to_string());
            let tag = non_empty_or_dash(item.get("tag").and_then(Value::as_str));
            let id = non_empty_or_dash(item.get("id").and_then(Value::as_str));
            let class = non_empty_or_dash(item.get("className").and_then(Value::as_str));
            let visible = bool_cell(item.get("visible").and_then(Value::as_bool));
            let enabled = bool_cell(item.get("enabled").and_then(Value::as_bool));
            let text = item
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            vec![num, tag, id, class, visible, enabled, text]
        })
        .collect();

    let table = render_table(
        &HEADERS,
        &rows,
        &WIDTHS,
        &format!("no elements matched {}", sanitize(selector)),
        color,
    );
    format!("{header}\n{table}")
}

/// Formats `cookies_script` output (or a raw `document.cookie` string) as a
/// `Name | Value` Unicode table.
fn format_cookies_result(value: &Value, color: bool) -> String {
    const EMPTY: &str =
        "No cookies visible to JavaScript (HttpOnly cookies are hidden from document.cookie).";
    let rows: Vec<Vec<String>> = match value {
        Value::Array(items) => items
            .iter()
            .filter_map(|item| {
                let name = item.get("name").and_then(Value::as_str)?.trim();
                if name.is_empty() {
                    return None;
                }
                let val = item
                    .get("value")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                Some(vec![name.to_owned(), val])
            })
            .collect(),
        Value::String(raw) => raw
            .split(';')
            .filter_map(|part| {
                let part = part.trim();
                if part.is_empty() {
                    return None;
                }
                let (name, val) = part.split_once('=').unwrap_or((part, ""));
                let name = name.trim();
                if name.is_empty() {
                    return None;
                }
                Some(vec![name.to_owned(), val.trim().to_owned()])
            })
            .collect(),
        _ => Vec::new(),
    };
    const COOKIE_COL_WIDTHS: [usize; 2] = [28, 56];
    let table = render_table(&["Name", "Value"], &rows, &COOKIE_COL_WIDTHS, EMPTY, color);
    if rows.is_empty() {
        table
    } else {
        format!(
            "Cookies ({} visible to JS; HttpOnly cookies omitted)\n{table}",
            rows.len()
        )
    }
}

/// Formats `storage_script` output as an `Area | Key | Value` Unicode table.
fn format_storage_result(value: &Value, color: bool) -> String {
    const EMPTY: &str = "No entries in localStorage or sessionStorage.";
    let rows: Vec<Vec<String>> = value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let area = item.get("area").and_then(Value::as_str)?;
                    let key = item.get("key").and_then(Value::as_str)?;
                    let val = item
                        .get("value")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    Some(vec![area.to_owned(), key.to_owned(), val])
                })
                .collect()
        })
        .unwrap_or_default();
    const STORAGE_COL_WIDTHS: [usize; 3] = [10, 28, 48];
    let table = render_table(
        &["Area", "Key", "Value"],
        &rows,
        &STORAGE_COL_WIDTHS,
        EMPTY,
        color,
    );
    if rows.is_empty() {
        table
    } else {
        let unit = if rows.len() == 1 { "entry" } else { "entries" };
        format!("Web Storage ({} {unit})\n{table}", rows.len())
    }
}

/// Writes `bytes` to the first of `<stem>_1.<extension>`, `<stem>_2...` in `dir`
/// that does not exist, creating `dir`. An existing file is never replaced.
async fn save_numbered(
    dir: &Path,
    stem: &str,
    extension: &str,
    bytes: &[u8],
) -> io::Result<PathBuf> {
    tokio::fs::create_dir_all(dir).await?;
    for number in 1..=MAX_NUMBERED_FILES {
        let path = dir.join(format!("{stem}_{number}.{extension}"));
        match tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .await
        {
            Ok(mut file) => {
                file.write_all(bytes).await?;
                file.flush().await?;
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other(format!(
        "{MAX_NUMBERED_FILES} files named like {stem}_<n>.{extension} in {}",
        dir.display()
    )))
}

/// A folder name for `test_id`: letters, digits, `.`, `-` and `_` only, so it
/// cannot name a place outside `latest_logs`; `test` when nothing is left.
pub(crate) fn folder_name(test_id: &str) -> String {
    let cleaned: String = test_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let start = cleaned.len().saturating_sub(MAX_FOLDER_LEN);
    // Only ASCII is left, so any byte index is a character boundary.
    let name = cleaned[start..].trim_start_matches('.');
    if name.is_empty() {
        "test".to_owned()
    } else {
        name.to_owned()
    }
}

/// Whether `breakpoint()` should pause, given the value of
/// [`BREAKPOINTS_VARIABLE`]: it should unless that is `0`, `false`, `no` or
/// `off`.
pub(super) fn enabled_by(value: Option<&str>) -> bool {
    !value.is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "no" | "off"
        )
    })
}

/// Whether `SB_BREAKPOINTS` leaves `breakpoint()` on.
pub(crate) fn breakpoints_enabled() -> bool {
    enabled_by(std::env::var(BREAKPOINTS_VARIABLE).ok().as_deref())
}

/// The prompt for a `breakpoint()` call given whether `SB_BREAKPOINTS` enables
/// breakpoints and whether `stdin` is a terminal.
pub(crate) fn breakpoint_prompt_with(
    enabled: bool,
    is_terminal: bool,
) -> Option<DebugPrompt<TerminalInput, io::Stderr>> {
    if !enabled {
        tracing::debug!("breakpoint skipped: {BREAKPOINTS_VARIABLE} turns breakpoints off");
        return None;
    }
    if !is_terminal {
        tracing::warn!(
            "breakpoint skipped: standard input is not a terminal (run with --test-threads 1 and --nocapture in a terminal to pause)"
        );
        return None;
    }
    Some(DebugPrompt::new(TerminalInput(()), io::stderr()).color(use_color(&io::stderr())))
}

/// The prompt for a `breakpoint()` call, or `None` (after saying why in the
/// log) when it should not wait: the variable turns it off, or nobody is at
/// the terminal.
#[must_use]
pub fn breakpoint_prompt() -> Option<DebugPrompt<TerminalInput, io::Stderr>> {
    breakpoint_prompt_with(breakpoints_enabled(), io::stdin().is_terminal())
}
