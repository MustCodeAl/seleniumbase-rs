mod format;
mod inspect;
#[cfg(feature = "tui")]
mod tui_bridge;

use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use tokio::io::AsyncWriteExt;

use super::{
    BREAKPOINTS_VARIABLE, DebugPrompt, LineInput, MAX_FOLDER_LEN, MAX_NUMBERED_FILES, PromptKind,
    PromptOutcome, PromptPage, Scene, TerminalInput,
};
use crate::common::color::{sanitize, use_color};
use crate::error::SeleniumBaseError;

#[cfg(test)]
pub(super) use format::failure_lines;
pub(super) use format::{ColorMode, PageInfo, banner_async};
#[cfg(test)]
pub(super) use inspect::find_script;
#[cfg(all(test, feature = "tui"))]
pub(super) use tui_bridge::parse_scene_lines;

use format::{ListingLength, devtools_report, help, listing_async, where_text_async};
use inspect::{
    JsonFormat, evaluate, evaluate_html, evaluate_text, inspect_cookies, inspect_find,
    inspect_storage,
};
#[cfg(feature = "tui")]
use tui_bridge::run_tui_debugger;

impl<I: LineInput, W: Write + Send> DebugPrompt<I, W> {
    /// Executes one parsed prompt command and returns `Some(outcome)` when the
    /// pause loop should finish.
    pub(super) async fn run_command(
        &mut self,
        command: Command<'_>,
        page: &dyn PromptPage,
        ctx: &PauseContext<'_>,
    ) -> Result<Option<PromptOutcome>, SeleniumBaseError> {
        let color = if self.color {
            ColorMode::Colored
        } else {
            ColorMode::Plain
        };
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
                let report = evaluate(page, expression, JsonFormat::Pretty, color).await;
                self.say(&format!("{report}\n"))?;
            }
            Command::Print(expression) => {
                let report = evaluate(page, expression, JsonFormat::Compact, color).await;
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
                    listing_async(ctx.kind, ctx.scene.clone(), ListingLength::Short, color).await?;
                self.say(&text)?;
            }
            Command::LongList => {
                let text =
                    listing_async(ctx.kind, ctx.scene.clone(), ListingLength::Long, color).await?;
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

/// Whether `SB_BREAKPOINTS` permits interactive pauses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BreakpointPolicy {
    Enabled,
    Disabled,
}

/// Whether standard input is attached to an interactive terminal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TerminalAttachment {
    Interactive,
    Detached,
}

/// The prompt for a `breakpoint()` call given whether `SB_BREAKPOINTS` enables
/// breakpoints and whether `stdin` is a terminal.
pub(crate) fn breakpoint_prompt_with(
    policy: BreakpointPolicy,
    terminal: TerminalAttachment,
) -> Option<DebugPrompt<TerminalInput, io::Stderr>> {
    if policy == BreakpointPolicy::Disabled {
        tracing::debug!("breakpoint skipped: {BREAKPOINTS_VARIABLE} turns breakpoints off");
        return None;
    }
    if terminal == TerminalAttachment::Detached {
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
    let policy = if breakpoints_enabled() {
        BreakpointPolicy::Enabled
    } else {
        BreakpointPolicy::Disabled
    };
    let terminal = if io::stdin().is_terminal() {
        TerminalAttachment::Interactive
    } else {
        TerminalAttachment::Detached
    };
    breakpoint_prompt_with(policy, terminal)
}
