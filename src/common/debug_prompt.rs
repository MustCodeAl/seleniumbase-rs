//! The interactive `sbdb` debugger for test pauses: `breakpoint()` in a test,
//! `--debug-on-start`, `--sbdb` (`--debug-on-fail`) and `--debug-on-exit`, with the browser left open.
//!
//! A [`DebugPrompt`] writes a banner, reads commands and acts on the open page
//! through a [`PromptPage`] until the person types `c` (continue) or `q`
//! (quit). It reads from any [`LineInput`] and writes to any [`Write`], so the
//! tests drive it with a script; [`DebugPrompt::from_terminal`] is the one that
//! talks to a person, and is `None` when nobody can answer (CI, a pipe).
//!
//! ```text
//! [BREAKPOINT]: Paused at login page setup.
//!   test:  login.valid_login   page: https://example.com/login  "Login"
//! > tests/login.rs(11)
//!    ...
//!    9             sb.type_text("#user", "demo").await?;
//!   10             sb.click("#go").await?;
//!   11  ->         sb.breakpoint("Paused at login page setup.").await?;
//!   12             Ok(())
//!

//! Perform your manual actions in the browser now.
//! Commands: c continue | s screenshot | src page source | u url | js <expr> | find <css> | cookies | storage | l list | w where | dt devtools | q quit | h help
//! Type 'c' and press [ENTER] to continue execution:
//! ```
//!
//! The `sbdb` debugger shows a coloured status banner, the code around the pause
//! as a numbered listing with `->` on the current line, and short commands (`c`,
//! `l`, `ll`, `w`, `p`, `pp`, `q`, `h`). A post-mortem adds the error, the step
//! it was about (with its selector and address highlighted), a remediation badge,
//! and recovery hint, marking the lines of the test that name them with `>>`.
//! Colour is on only when standard error is
//! a terminal, `NO_COLOR` is unset or empty and `TERM` is not `dumb`; anything
//! else gets the same text without escape sequences, and text that came from
//! the page or the file never reaches the terminal as a control sequence.
//!
//! The text goes to the raw standard error handle, not through `eprintln!`, so
//! the output capture of `cargo test` does not hide it. Several tests running
//! at once take turns: one prompt at a time. Pass `--test-threads 1` (and
//! `--nocapture` for a person typing at the terminal) so the answers reach the
//! test that is waiting; `cargo nextest` gives tests no standard input at all.
//!
//! The page is read and driven through [`PromptPage`], implemented for
//! `BaseCase` (feature `webdriver`) and [`sb_cdp::Page`](crate::sb_cdp::Page).
//! `BaseCase::breakpoint` and `Page::breakpoint` are the calls a test makes.
//!
//! # Examples
//!
//! A scripted prompt, as the tests use it:
//!
//! ```
//! use async_trait::async_trait;
//! use seleniumbase_rs::common::debug_prompt::{
//!     DebugPrompt, PromptKind, PromptOutcome, PromptPage,
//! };
//! use seleniumbase_rs::SeleniumBaseError;
//!
//! struct Fixed;
//!
//! #[async_trait]
//! impl PromptPage for Fixed {
//!     async fn url(&self) -> Result<String, SeleniumBaseError> {
//!         Ok("https://example.com/".to_owned())
//!     }
//!     async fn title(&self) -> Result<String, SeleniumBaseError> {
//!         Ok("Example".to_owned())
//!     }
//!     async fn screenshot_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
//!         Ok(Vec::new())
//!     }
//!     async fn page_source(&self) -> Result<String, SeleniumBaseError> {
//!         Ok("<html></html>".to_owned())
//!     }
//!     async fn evaluate(&self, _expression: &str) -> Result<serde_json::Value, SeleniumBaseError> {
//!         Ok(serde_json::json!(2))
//!     }
//! }
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), SeleniumBaseError> {
//! let mut prompt = DebugPrompt::from_reader("u\nc\n".as_bytes(), Vec::new());
//! let outcome = prompt
//!     .pause(PromptKind::Breakpoint, "demo.test", "look around", &Fixed)
//!     .await?;
//! assert_eq!(outcome, PromptOutcome::Continue);
//! assert!(String::from_utf8_lossy(prompt.output()).contains("[BREAKPOINT]: look around"));
//! # Ok(())
//! # }
//! ```

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde_json::Value;
use tokio::io::AsyncWriteExt;

use crate::artifacts::LATEST_LOGS_DIR;
use crate::common::color::{Style, palette, sanitize, use_color};

use crate::error::{ErrorRemediation, SeleniumBaseError};

mod render;

pub use render::{Failure, Scene, SceneBuilder, SourceSpot};
#[cfg(feature = "tui")]
pub(crate) use render::{RustSpanKind, rust_line_spans};
use render::{code_block, highlight_html, highlight_json, render_table, where_header};

/// The environment variable that turns `breakpoint()` off: `0`, `false`, `no`
/// or `off`, as Python's `PYTHONBREAKPOINT=0` does.
pub const BREAKPOINTS_VARIABLE: &str = "SB_BREAKPOINTS";

/// The most characters of a test id used as a folder name; a longer id keeps
/// its end, the most specific part.
const MAX_FOLDER_LEN: usize = 120;

/// How many numbered files one test may save before the prompt gives up.
const MAX_NUMBERED_FILES: u32 = 10_000;

/// The prompt that asks for the next command.
const COMMAND_PROMPT: &str = "(sbdb) ";

/// The command summary every banner ends with.
const COMMANDS: &str = "Commands: c continue | s screenshot | src page source | u url | js <expr> | find <css> | cookies | storage | l list | w where | dt devtools | q quit | h help";

/// The same after a failure, where `r` runs the test again.
const POST_MORTEM_COMMANDS: &str = "Commands: c continue | r retry | s screenshot | src page source | u url | js <expr> | find <css> | cookies | storage | l list | w where | dt devtools | q quit | h help";

/// What `l` and `w` say when the pause has no place in the test's source.
const NO_POSITION: &str = "the source position of this pause is not known";

/// One prompt at a time, whichever runtime or test asks.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Why the test is paused; it names the banner.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PromptKind {
    /// A `breakpoint()` call in the test (`[BREAKPOINT]`).
    Breakpoint,
    /// A breakpoint where a person records actions by hand
    /// (`[RECORDER BREAKPOINT]`). Continuing saves a screenshot.
    RecorderBreakpoint,
    /// `--debug-on-start`: before the test body (`[TRACE]`).
    Trace,
    /// `--sbdb` / `--debug-on-fail`: after a failed test, the browser still open (`[POST MORTEM]`).
    PostMortem,
    /// `--debug-on-exit`: after every test, before the browser closes
    /// (`[FINAL TRACE]`).
    FinalTrace,
}

impl PromptKind {
    /// The words in the brackets of the banner, such as `POST MORTEM`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Breakpoint => "BREAKPOINT",
            Self::RecorderBreakpoint => "RECORDER BREAKPOINT",
            Self::Trace => "TRACE",
            Self::PostMortem => "POST MORTEM",
            Self::FinalTrace => "FINAL TRACE",
        }
    }

    /// Whether the banner tells the person to work in the browser now.
    const fn invites_manual_actions(self) -> bool {
        matches!(self, Self::Breakpoint | Self::RecorderBreakpoint)
    }
}

/// How a pause ended.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PromptOutcome {
    /// Go on with the test: `c`, `continue`, or the end of the input.
    Continue,
    /// Run the test again with a new browser: `r` or `retry`, offered only at
    /// the [`PromptKind::PostMortem`] prompt.
    Retry,

    /// Stop the test: `q` or `quit`.
    Quit,
}

/// What the prompt can do with the open page.
///
/// Implemented for `BaseCase` (feature `webdriver`) and
/// [`sb_cdp::Page`](crate::sb_cdp::Page). A command that fails is reported at
/// the prompt and the pause goes on.
#[async_trait]
pub trait PromptPage: Sync {
    /// The page's current address.
    ///
    /// # Errors
    ///
    /// Returns the browser's error when the page cannot be asked.
    async fn url(&self) -> Result<String, SeleniumBaseError>;

    /// The page's title.
    ///
    /// # Errors
    ///
    /// Returns the browser's error when the page cannot be asked.
    async fn title(&self) -> Result<String, SeleniumBaseError>;

    /// The viewport as PNG bytes.
    ///
    /// # Errors
    ///
    /// Returns the browser's error when it cannot capture the screen.
    async fn screenshot_png(&self) -> Result<Vec<u8>, SeleniumBaseError>;

    /// The page's current HTML.
    ///
    /// # Errors
    ///
    /// Returns the browser's error when the page cannot be asked.
    async fn page_source(&self) -> Result<String, SeleniumBaseError>;

    /// Evaluates one JavaScript expression and returns its JSON value.
    ///
    /// # Errors
    ///
    /// Returns the browser's error when the script throws.
    async fn evaluate(&self, expression: &str) -> Result<Value, SeleniumBaseError>;

    /// The address of Chrome's DevTools front end for this tab, or `None`
    /// where the browser has no DevTools endpoint to point at (the default).
    ///
    /// # Errors
    ///
    /// Returns the browser's error when the endpoint cannot be asked.
    async fn devtools_url(&self) -> Result<Option<String>, SeleniumBaseError> {
        Ok(None)
    }
}

/// Where a prompt reads the person's answers from, one line at a time.
#[async_trait]
pub trait LineInput: Send {
    /// The next line without its line end, or `None` at the end of the input.
    ///
    /// # Errors
    ///
    /// Returns the error of the underlying reader.
    async fn read_line(&mut self) -> io::Result<Option<String>>;
}

/// The standard input of the process, read on a thread of its own so a pause
/// never holds up the runtime's workers.
///
/// A line that is being waited for cannot be taken back: if the test is
/// stopped while the prompt waits, the thread ends only when a line (or the
/// end of the input) arrives.
#[derive(Debug)]
pub struct TerminalInput(());

#[async_trait]
impl LineInput for TerminalInput {
    async fn read_line(&mut self) -> io::Result<Option<String>> {
        read_stdin_line().await
    }
}

/// Lines from any reader, for scripts, pipes and tests. Reading is done on the
/// calling task, so use [`TerminalInput`] for a terminal.
#[derive(Debug)]
pub struct ReaderInput<R>(R);

#[async_trait]
impl<R: BufRead + Send> LineInput for ReaderInput<R> {
    async fn read_line(&mut self) -> io::Result<Option<String>> {
        let mut line = String::new();
        let read = self.0.read_line(&mut line)?;
        Ok((read > 0).then(|| trim_line_end(&line).to_owned()))
    }
}

/// `line` without its `\n` or `\r\n`.
fn trim_line_end(line: &str) -> &str {
    line.trim_end_matches(['\r', '\n'])
}

/// Reads one line of the process's standard input without blocking a runtime
/// worker. `None` at the end of the input (a closed pipe, Ctrl-D, nextest's
/// null input).
///
/// Crate-private so the other prompts that ask a person a question (the
/// recorder's breakpoint, `MasterQA`) read the same way.
pub(crate) async fn read_stdin_line() -> io::Result<Option<String>> {
    tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        let read = io::stdin().lock().read_line(&mut line)?;
        Ok((read > 0).then(|| trim_line_end(&line).to_owned()))
    })
    .await
    .map_err(io::Error::other)?
}

/// An interactive pause. See the [module documentation](self).
#[derive(Debug)]
pub struct DebugPrompt<I, W> {
    input: I,
    output: W,
    logs_dir: PathBuf,
    /// Whether the text is painted. Off for anything that is not a terminal.
    color: bool,
}

impl DebugPrompt<TerminalInput, io::Stderr> {
    /// A prompt that talks to the person at the terminal, or `None` when
    /// standard input is not a terminal (CI, a pipe, nextest): the caller logs
    /// a warning and goes on, so a test never hangs.
    #[must_use]
    pub fn from_terminal() -> Option<Self> {
        io::stdin()
            .is_terminal()
            .then(|| Self::new(TerminalInput(()), io::stderr()).color(use_color(&io::stderr())))
    }
}

impl<R: BufRead + Send, W: Write + Send> DebugPrompt<ReaderInput<R>, W> {
    /// A prompt that reads its commands from `input` and writes to `output`.
    pub fn from_reader(input: R, output: W) -> Self {
        Self::new(ReaderInput(input), output)
    }
}

impl<I: LineInput, W: Write + Send> DebugPrompt<I, W> {
    /// A prompt that reads its commands from `input` and writes to `output`.
    ///
    /// Files the commands save go to `latest_logs/<test id>/`; see
    /// [`logs_dir`](Self::logs_dir).
    pub fn new(input: I, output: W) -> Self {
        Self {
            input,
            output,
            logs_dir: PathBuf::from(LATEST_LOGS_DIR),
            color: false,
        }
    }

    /// Saves the files of `s` and `src` under `dir` instead of `latest_logs`.
    #[must_use]
    pub fn logs_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.logs_dir = dir.into();
        self
    }

    /// Paints the banner, the code and the prompt when `on` is set.
    ///
    /// A prompt starts plain. [`from_terminal`](DebugPrompt::from_terminal)
    /// turns colour on only when standard error is a terminal, `NO_COLOR` is
    /// unset or empty and `TERM` is not `dumb` (see
    /// [`use_color`]); a script or a test
    /// that wants to see the escape sequences asks for them here.
    #[must_use]
    pub fn color(mut self, on: bool) -> Self {
        self.color = on;
        self
    }

    /// What the prompt has written so far.
    pub fn output(&self) -> &W {
        &self.output
    }

    /// Pauses until the person says `c` or `q`.
    ///
    /// Writes the banner for `kind`, naming `test_id`, `message` and the page,
    /// then reads commands: `c` or `continue`, `s` (saves
    /// `breakpoint_<n>.png`), `src` (saves `page_source_<n>.html`), `u`, `js
    /// <expr>`, `q` or `quit`, `h`. Both files go to `<logs>/<test id>/`. The end
    /// of the input counts as `c`, so a closed input never hangs the test.
    /// Continuing from a [`PromptKind::RecorderBreakpoint`] also saves a
    /// screenshot.
    ///
    /// A command that fails (the browser is gone, the script throws) is
    /// reported and the pause goes on.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) when the input cannot be read or the
    /// output cannot be written.
    pub async fn pause(
        &mut self,
        kind: PromptKind,
        test_id: &str,
        message: &str,
        page: &dyn PromptPage,
    ) -> Result<PromptOutcome, SeleniumBaseError> {
        self.pause_in(kind, test_id, message, page, &Scene::default())
            .await
    }

    /// Pauses as [`pause`](Self::pause) does, and shows `scene` with the
    /// banner: the place in the test's source as a numbered listing, and the
    /// failure that led to a post-mortem.
    ///
    /// Besides the commands of [`pause`](Self::pause) the prompt reads `p
    /// <expr>` and `pp <expr>` (print a value on one line, or indented), `l`
    /// and `ll` (list the code again, or more of it), `w` (where the pause
    /// is), `dt` (the address of Chrome's DevTools for the tab) and, at a
    /// [`PromptKind::PostMortem`] prompt, `r` (run the test again; the
    /// outcome is [`PromptOutcome::Retry`]).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) when the input cannot be read or the
    /// output cannot be written.
    pub async fn pause_in(
        &mut self,
        kind: PromptKind,
        test_id: &str,
        message: &str,
        page: &dyn PromptPage,
        scene: &Scene,
    ) -> Result<PromptOutcome, SeleniumBaseError> {
        let _turn = TURN.lock().await;
        let folder = self.logs_dir.join(folder_name(test_id));
        let info = PageInfo::read(page).await;
        let banner = banner(kind, test_id, message, &info, scene, self.color);
        self.say(&banner)?;
        let ctx = PauseContext {
            kind,
            test_id,
            #[cfg(feature = "tui")]
            message,
            scene,
            folder: &folder,
        };
        let outcome = loop {
            let Some(line) = self.input.read_line().await? else {
                self.say("\ninput closed: continuing\n")?;
                break PromptOutcome::Continue;
            };
            if let Some(outcome) = self.run_command(parse(&line), page, &ctx).await? {
                break outcome;
            }
            self.say(&Style::PLAIN.bold().paint(COMMAND_PROMPT, self.color))?;
        };
        if kind == PromptKind::RecorderBreakpoint && outcome == PromptOutcome::Continue {
            let report = save_screenshot(page, &folder).await;
            self.say(&format!("{}\n", sanitize(&report)))?;
        }
        Ok(outcome)
    }

    /// Executes one parsed prompt command and returns `Some(outcome)` when the
    /// pause loop should finish.
    async fn run_command(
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
                let report = evaluate(page, expression, true, color).await;
                self.say(&format!("{report}\n"))?;
            }
            Command::Print(expression) => {
                let report = evaluate(page, expression, false, color).await;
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
            Command::List => self.say(&listing(ctx.kind, ctx.scene, false, color))?,
            Command::LongList => self.say(&listing(ctx.kind, ctx.scene, true, color))?,
            Command::Where => {
                let info = PageInfo::read(page).await;
                self.say(&where_text(ctx.kind, ctx.test_id, &info, ctx.scene, color))?;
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
    fn say(&mut self, text: &str) -> io::Result<()> {
        self.output.write_all(text.as_bytes())?;
        self.output.flush()
    }
}

struct PauseContext<'a> {
    kind: PromptKind,
    test_id: &'a str,
    #[cfg(feature = "tui")]
    message: &'a str,
    scene: &'a Scene,
    folder: &'a Path,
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
    use crate::cli::scripts::debug_tui::{DebugEffect, DebugMsg, DebugTui, run_debug_tui};

    let info = PageInfo::read(page).await;
    let source_lines = parse_scene_lines(&listing(kind, scene, false, false));
    let mut tui = DebugTui::new(
        kind.label(),
        test_id,
        message,
        source_lines,
        info.url.clone().unwrap_or_default(),
        info.title.clone().unwrap_or_default(),
    );

    let (eff_tx, mut eff_rx) = tokio::sync::mpsc::unbounded_channel::<(
        DebugEffect,
        std::sync::mpsc::Sender<Option<DebugMsg>>,
    )>();

    let handle = std::thread::spawn(move || {
        run_debug_tui(&mut tui, |effect| {
            let (reply_tx, reply_rx) = std::sync::mpsc::channel();
            if eff_tx.send((effect, reply_tx)).is_err() {
                return None;
            }
            reply_rx.recv().ok().flatten()
        })
    });

    while let Some((effect, reply_tx)) = eff_rx.recv().await {
        let msg = match effect {
            DebugEffect::RefreshPage => {
                let refreshed = PageInfo::read(page).await;
                Some(DebugMsg::PageSummary {
                    url: refreshed.url.unwrap_or_default(),
                    title: refreshed.title.unwrap_or_default(),
                })
            }
            DebugEffect::RunCommand(cmd) => {
                Some(run_tui_command(&cmd, kind, test_id, scene, folder, page).await)
            }
        };
        let _ = reply_tx.send(msg);
    }

    handle
        .join()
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
) -> crate::cli::scripts::debug_tui::DebugMsg {
    use crate::cli::scripts::debug_tui::DebugMsg;

    match parse(cmd) {
        Command::Find(sel) => DebugMsg::Inspector {
            title: format!("find {}", sanitize(sel)),
            body: inspect_find(page, sel, false).await,
        },
        Command::Cookies => DebugMsg::Inspector {
            title: "cookies".to_owned(),
            body: inspect_cookies(page, false).await,
        },
        Command::Storage => DebugMsg::Inspector {
            title: "storage".to_owned(),
            body: inspect_storage(page, false).await,
        },
        Command::Html(sel) => {
            let title = if sel.is_empty() {
                "html".to_owned()
            } else {
                format!("html {}", sanitize(sel))
            };
            DebugMsg::Inspector {
                title,
                body: evaluate_html(page, sel, false).await,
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
                body: evaluate_text(page, sel, false).await,
            }
        }
        Command::Js(expr) => DebugMsg::Inspector {
            title: format!("js {}", sanitize(expr)),
            body: evaluate(page, expr, true, false).await,
        },
        Command::Print(expr) => DebugMsg::Inspector {
            title: format!("p {}", sanitize(expr)),
            body: evaluate(page, expr, false, false).await,
        },
        Command::Screenshot => DebugMsg::Output(sanitize(&save_screenshot(page, folder).await)),
        Command::Source => DebugMsg::Output(sanitize(&save_source(page, folder).await)),
        Command::Url => DebugMsg::Output(PageInfo::read(page).await.line(false)),
        Command::Devtools => DebugMsg::Output(devtools_report(page, false).await),
        Command::List => DebugMsg::Output(listing(kind, scene, false, false)),
        Command::LongList => DebugMsg::Output(listing(kind, scene, true, false)),
        Command::Where => {
            let info = PageInfo::read(page).await;
            DebugMsg::Output(where_text(kind, test_id, &info, scene, false))
        }
        Command::JsUsage => DebugMsg::Output(
            "usage: js <expression>   (p and pp take an expression too)".to_owned(),
        ),
        Command::FindUsage => DebugMsg::Output(
            "usage: find <css selector>   (t [css] shows text, html [css] shows HTML)".to_owned(),
        ),
        Command::Help => DebugMsg::Output(help(kind, false)),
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
fn parse_scene_lines(raw: &str) -> Vec<(usize, String, bool)> {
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
enum Command<'a> {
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

/// The command in `line`.
fn parse(line: &str) -> Command<'_> {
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

    text.push_str(&code_block(kind, scene, false, color));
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

/// Semantic badge label and style for a failure's [`ErrorRemediation`].
const fn remediation_badge(remediation: ErrorRemediation) -> (&'static str, Style) {
    match remediation {
        ErrorRemediation::Retry => ("[RETRY]", palette::WARNING),
        ErrorRemediation::RestartSession => ("[RESTART SESSION]", palette::ERROR),
        ErrorRemediation::SolveChallenge => ("[SOLVE CHALLENGE]", palette::STEP),
        ErrorRemediation::FixInput => ("[FIX INPUT]", palette::BANNER_LABEL),
        ErrorRemediation::Terminal => ("[TERMINAL]", palette::ERROR),
    }
}

/// The lines that say what failed: the error, the step it was about with its
/// selector and address highlighted, the remediation badge, and the recovery hint.
fn failure_lines(failure: &Failure, color: bool) -> String {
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
struct PageInfo {
    /// The address, or why the page cannot be asked.
    url: Result<String, String>,
    /// The title, when it could be read.
    title: Option<String>,
}

impl PageInfo {
    async fn read(page: &dyn PromptPage) -> Self {
        let url = page.url().await.map_err(|error| error.to_string());
        let title = page.title().await.ok();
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
            (Err(error), _) => format!("page: (unavailable: {})", sanitize(error)),
        }
    }
}

/// The expression `find` evaluates: the total match count, up to 10 matching
/// elements (tag, id, class, visibility, enabled state, text), and the first
/// element's bounding box and viewport status, or the selector's syntax error.
fn find_script(selector: &str) -> String {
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
async fn save_screenshot(page: &dyn PromptPage, folder: &Path) -> String {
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
    match page.evaluate(&text_script(selector, false)).await {
        Ok(Value::String(text)) => sanitize(&text),
        Ok(value) => highlight_json(&value.to_string(), color),
        Err(error) => format_eval_error(&error, color),
    }
}

/// Evaluates `html [css]` and returns syntax-highlighted HTML when `color` is on.
async fn evaluate_html(page: &dyn PromptPage, selector: &str, color: bool) -> String {
    match page.evaluate(&text_script(selector, true)).await {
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
    if let Some(n) = value.as_i64() {
        return n.to_string();
    }
    if let Some(f) = value.as_f64()
        && f.is_finite()
    {
        let rounded = f.round();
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
    if let Some([x, y, w, h]) = value
        .get("firstBox")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    {
        let x = format_coord(x);
        let y = format_coord(y);
        let w = format_coord(w);
        let h = format_coord(h);
        let vp = match value.get("inViewport").and_then(Value::as_bool) {
            Some(true) => "in viewport",
            Some(false) => "off-screen",
            None => "viewport unknown",
        };
        header.push_str(&format!("  first box: ({x}, {y}) {w}x{h} [{vp}]"));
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
    let table = render_table(&["Name", "Value"], &rows, &[28, 56], EMPTY, color);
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
    let table = render_table(
        &["Area", "Key", "Value"],
        &rows,
        &[10, 28, 48],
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
fn enabled_by(value: Option<&str>) -> bool {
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

/// The prompt for a `breakpoint()` call, or `None` (after saying why in the
/// log) when it should not wait: the variable turns it off, or nobody is at
/// the terminal.
pub(crate) fn breakpoint_prompt() -> Option<DebugPrompt<TerminalInput, io::Stderr>> {
    if !breakpoints_enabled() {
        tracing::debug!("breakpoint skipped: {BREAKPOINTS_VARIABLE} turns breakpoints off");
        return None;
    }
    let prompt = DebugPrompt::from_terminal();
    if prompt.is_none() {
        tracing::warn!(
            "breakpoint skipped: standard input is not a terminal (run with --test-threads 1 and --nocapture in a terminal to pause)"
        );
    }
    prompt
}

#[cfg(test)]
mod tests {
    use crate::error::ErrorKind;
    use std::io::Cursor;
    use std::sync::Mutex;

    use super::*;

    /// A page whose answers are fixed and whose calls are recorded.
    struct FakePage {
        url: Result<String, String>,
        screenshot: Result<Vec<u8>, String>,
        calls: Mutex<Vec<String>>,
    }

    impl FakePage {
        fn new() -> Self {
            Self {
                url: Ok("https://example.com/login".to_owned()),
                screenshot: Ok(b"\x89PNG-bytes".to_vec()),
                calls: Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }

        fn note(&self, call: &str) {
            self.calls.lock().unwrap().push(call.to_owned());
        }
    }

    fn browser_error(text: &str) -> SeleniumBaseError {
        SeleniumBaseError::test_lifecycle(text)
    }

    #[async_trait]
    impl PromptPage for FakePage {
        async fn url(&self) -> Result<String, SeleniumBaseError> {
            self.url.clone().map_err(|text| browser_error(&text))
        }

        async fn title(&self) -> Result<String, SeleniumBaseError> {
            Ok("Login".to_owned())
        }

        async fn screenshot_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
            self.note("screenshot");
            self.screenshot.clone().map_err(|text| browser_error(&text))
        }

        async fn page_source(&self) -> Result<String, SeleniumBaseError> {
            self.note("source");
            Ok("<html><body>hi</body></html>".to_owned())
        }

        async fn evaluate(&self, expression: &str) -> Result<Value, SeleniumBaseError> {
            self.note(&format!("evaluate {expression}"));
            match expression {
                "1 + 1" => Ok(serde_json::json!(2)),
                "document.title" => Ok(serde_json::json!("Login")),
                "obj" => Ok(serde_json::json!({ "a": 1, "b": [1, 2] })),

                other => Err(browser_error(&format!("ReferenceError: {other}"))),
            }
        }
    }

    /// A prompt that reads `script` and keeps its files in `logs`.
    fn prompt(script: &str, logs: &Path) -> DebugPrompt<ReaderInput<Cursor<Vec<u8>>>, Vec<u8>> {
        DebugPrompt::from_reader(Cursor::new(script.as_bytes().to_vec()), Vec::new()).logs_dir(logs)
    }

    fn written(prompt: &DebugPrompt<ReaderInput<Cursor<Vec<u8>>>, Vec<u8>>) -> String {
        String::from_utf8_lossy(prompt.output()).into_owned()
    }

    async fn run(
        script: &str,
        kind: PromptKind,
        page: &FakePage,
        logs: &Path,
    ) -> (PromptOutcome, String) {
        let mut prompt = prompt(script, logs);
        let outcome = prompt
            .pause(
                kind,
                "login.valid_login",
                "Paused at login page setup.",
                page,
            )
            .await
            .unwrap();
        (outcome, written(&prompt))
    }

    #[tokio::test]
    async fn the_banner_names_the_kind_the_test_and_the_page() {
        let logs = tempfile::tempdir().unwrap();

        let (outcome, text) =
            run("c\n", PromptKind::Breakpoint, &FakePage::new(), logs.path()).await;

        assert_eq!(outcome, PromptOutcome::Continue);
        assert!(
            text.contains("[BREAKPOINT]: Paused at login page setup."),
            "{text}"
        );
        assert!(
            text.contains("test:  login.valid_login   page: https://example.com/login  \"Login\""),
            "{text}"
        );
        assert!(
            text.contains("Perform your manual actions in the browser now."),
            "{text}"
        );
        assert!(text.contains(COMMANDS), "{text}");
        assert!(
            text.ends_with("Type 'c' and press [ENTER] to continue execution: "),
            "{text}"
        );
    }

    #[tokio::test]
    async fn every_kind_has_its_own_label_and_only_breakpoints_invite_manual_actions() {
        let logs = tempfile::tempdir().unwrap();
        let cases = [
            (PromptKind::Breakpoint, "[BREAKPOINT]", true),
            (
                PromptKind::RecorderBreakpoint,
                "[RECORDER BREAKPOINT]",
                true,
            ),
            (PromptKind::Trace, "[TRACE]", false),
            (PromptKind::PostMortem, "[POST MORTEM]", false),
            (PromptKind::FinalTrace, "[FINAL TRACE]", false),
        ];

        for (kind, label, invites) in cases {
            let page = FakePage::new();
            let (_, text) = run("c\n", kind, &page, logs.path()).await;

            assert!(text.contains(label), "{kind:?}: {text}");
            assert_eq!(
                text.contains("Perform your manual actions"),
                invites,
                "{kind:?}: {text}"
            );
        }
    }

    #[tokio::test]
    async fn a_banner_without_a_message_has_no_colon() {
        let logs = tempfile::tempdir().unwrap();
        let mut prompt = prompt("c\n", logs.path());

        prompt
            .pause(PromptKind::Trace, "t", "", &FakePage::new())
            .await
            .unwrap();

        let text = written(&prompt);
        assert!(text.starts_with("\n[TRACE]\n"), "{text}");
    }

    #[tokio::test]
    async fn c_and_continue_in_any_case_continue() {
        let logs = tempfile::tempdir().unwrap();

        for script in ["c\n", "continue\n", "C\n", "  Continue  \r\n"] {
            let (outcome, _) = run(
                script,
                PromptKind::Breakpoint,
                &FakePage::new(),
                logs.path(),
            )
            .await;

            assert_eq!(outcome, PromptOutcome::Continue, "{script:?}");
        }
    }

    #[tokio::test]
    async fn q_and_quit_stop_the_test() {
        let logs = tempfile::tempdir().unwrap();

        for script in ["q\n", "quit\n", "u\nq\nc\n"] {
            let (outcome, _) = run(
                script,
                PromptKind::Breakpoint,
                &FakePage::new(),
                logs.path(),
            )
            .await;

            assert_eq!(outcome, PromptOutcome::Quit, "{script:?}");
        }
    }

    #[tokio::test]
    async fn the_end_of_the_input_continues_instead_of_hanging() {
        let logs = tempfile::tempdir().unwrap();

        let (outcome, text) = run("", PromptKind::PostMortem, &FakePage::new(), logs.path()).await;

        assert_eq!(outcome, PromptOutcome::Continue);
        assert!(text.contains("input closed: continuing"), "{text}");
    }

    #[tokio::test]
    async fn s_saves_numbered_screenshots_in_the_test_folder() {
        let logs = tempfile::tempdir().unwrap();
        let page = FakePage::new();

        let (outcome, text) = run("s\ns\nc\n", PromptKind::Breakpoint, &page, logs.path()).await;

        assert_eq!(outcome, PromptOutcome::Continue);
        let folder = logs.path().join("login.valid_login");
        assert_eq!(
            std::fs::read(folder.join("breakpoint_1.png")).unwrap(),
            b"\x89PNG-bytes"
        );
        assert!(folder.join("breakpoint_2.png").exists());
        assert!(
            text.contains("breakpoint_1.png"),
            "the path is printed: {text}"
        );
        assert!(text.contains("breakpoint_2.png"), "{text}");
    }

    #[tokio::test]
    async fn src_saves_the_page_source() {
        let logs = tempfile::tempdir().unwrap();

        let (_, text) = run(
            "src\nc\n",
            PromptKind::Breakpoint,
            &FakePage::new(),
            logs.path(),
        )
        .await;

        let file = logs
            .path()
            .join("login.valid_login")
            .join("page_source_1.html");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "<html><body>hi</body></html>"
        );
        assert!(text.contains("page_source_1.html"), "{text}");
    }

    #[tokio::test]
    async fn a_saved_file_is_never_replaced() {
        let logs = tempfile::tempdir().unwrap();
        let folder = logs.path().join("login.valid_login");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("breakpoint_1.png"), b"earlier").unwrap();

        run(
            "s\nc\n",
            PromptKind::Breakpoint,
            &FakePage::new(),
            logs.path(),
        )
        .await;

        assert_eq!(
            std::fs::read(folder.join("breakpoint_1.png")).unwrap(),
            b"earlier"
        );
        assert!(folder.join("breakpoint_2.png").exists());
    }

    #[tokio::test]
    async fn u_shows_the_address_and_the_title() {
        let logs = tempfile::tempdir().unwrap();

        let (_, text) = run(
            "u\nc\n",
            PromptKind::Breakpoint,
            &FakePage::new(),
            logs.path(),
        )
        .await;

        // Once in the banner, once for the command.
        assert_eq!(
            text.matches("page: https://example.com/login  \"Login\"")
                .count(),
            2,
            "{text}"
        );
    }

    #[tokio::test]
    async fn js_prints_the_value_as_json_and_survives_an_error() {
        let logs = tempfile::tempdir().unwrap();
        let page = FakePage::new();

        let (outcome, text) = run(
            "js 1 + 1;\njs document.title\njs nope\nc\n",
            PromptKind::Breakpoint,
            &page,
            logs.path(),
        )
        .await;

        assert_eq!(
            outcome,
            PromptOutcome::Continue,
            "an error does not end the pause"
        );
        assert_eq!(
            page.calls(),
            ["evaluate 1 + 1", "evaluate document.title", "evaluate nope"]
        );
        assert!(text.contains("execution: 2\n"), "{text}");
        assert!(text.contains("(sbdb) \"Login\"\n"), "{text}");
        assert!(
            text.contains("error: ") && text.contains("ReferenceError: nope"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn js_without_an_expression_says_how_to_use_it() {
        let logs = tempfile::tempdir().unwrap();
        let page = FakePage::new();

        let (_, text) = run("js\nc\n", PromptKind::Breakpoint, &page, logs.path()).await;

        assert!(text.contains("usage: js <expression>"), "{text}");
        assert!(page.calls().is_empty());
    }

    #[tokio::test]
    async fn h_lists_the_commands_and_an_unknown_one_is_refused() {
        let logs = tempfile::tempdir().unwrap();

        let (outcome, text) = run(
            "h\nfrobnicate\n\nc\n",
            PromptKind::Breakpoint,
            &FakePage::new(),
            logs.path(),
        )
        .await;

        assert_eq!(outcome, PromptOutcome::Continue);
        assert!(
            text.contains("save the viewport as breakpoint_<n>.png"),
            "{text}"
        );
        assert!(text.contains("unknown command 'frobnicate'"), "{text}");
    }

    #[tokio::test]
    async fn a_page_that_cannot_be_asked_does_not_stop_the_pause() {
        let logs = tempfile::tempdir().unwrap();
        let mut page = FakePage::new();
        page.url = Err("no such window".to_owned());
        page.screenshot = Err("no such window".to_owned());

        let (outcome, text) = run("s\nc\n", PromptKind::Breakpoint, &page, logs.path()).await;

        assert_eq!(outcome, PromptOutcome::Continue);
        assert!(text.contains("page: (unavailable: "), "{text}");
        assert!(text.contains("could not take a screenshot: "), "{text}");
        assert!(
            !logs.path().join("login.valid_login").exists(),
            "nothing was written"
        );
    }

    #[tokio::test]
    async fn continuing_from_a_recorder_breakpoint_saves_a_screenshot() {
        let logs = tempfile::tempdir().unwrap();
        let page = FakePage::new();

        run("c\n", PromptKind::RecorderBreakpoint, &page, logs.path()).await;

        assert_eq!(page.calls(), ["screenshot"]);
        assert!(
            logs.path()
                .join("login.valid_login")
                .join("breakpoint_1.png")
                .exists()
        );
    }

    #[tokio::test]
    async fn quitting_or_another_kind_saves_nothing() {
        let logs = tempfile::tempdir().unwrap();
        let page = FakePage::new();

        run("q\n", PromptKind::RecorderBreakpoint, &page, logs.path()).await;
        run("c\n", PromptKind::Breakpoint, &page, logs.path()).await;

        assert!(page.calls().is_empty(), "{:?}", page.calls());
    }

    #[tokio::test]
    async fn a_test_id_cannot_name_a_folder_outside_the_logs() {
        let logs = tempfile::tempdir().unwrap();
        let page = FakePage::new();
        let mut prompt = prompt("s\nc\n", logs.path());

        prompt
            .pause(PromptKind::Breakpoint, "../../etc/passwd", "m", &page)
            .await
            .unwrap();

        let entries: Vec<_> = std::fs::read_dir(logs.path()).unwrap().collect();
        assert_eq!(entries.len(), 1, "one folder inside the logs");
        let name = entries[0].as_ref().unwrap().file_name();
        assert_eq!(name.to_str().unwrap(), "_.._etc_passwd");
    }

    #[test]
    fn folder_names_keep_dots_but_not_a_leading_one() {
        assert_eq!(folder_name("login.valid_login"), "login.valid_login");
        assert_eq!(folder_name("a::b c"), "a__b_c");
        assert_eq!(folder_name(".."), "test");
        assert_eq!(folder_name(""), "test");
        assert_eq!(folder_name(&"x".repeat(500)).len(), MAX_FOLDER_LEN);
    }

    #[test]
    fn breakpoints_are_on_unless_the_variable_says_off() {
        assert!(enabled_by(None));
        assert!(enabled_by(Some("1")));
        assert!(enabled_by(Some("")));
        for off in ["0", "false", "FALSE", "no", "off", " 0 "] {
            assert!(!enabled_by(Some(off)), "{off:?}");
        }
    }

    #[test]
    fn a_pipe_is_not_a_terminal() {
        // Under `cargo test` and nextest standard input is not a person.
        if !io::stdin().is_terminal() {
            assert!(DebugPrompt::from_terminal().is_none());
            assert!(breakpoint_prompt().is_none());
        }
    }

    #[test]
    fn a_line_loses_only_its_line_end() {
        assert_eq!(trim_line_end("c\n"), "c");
        assert_eq!(trim_line_end("c\r\n"), "c");
        assert_eq!(trim_line_end("  c "), "  c ");
    }

    #[test]
    fn commands_are_recognised() {
        assert_eq!(parse("c"), Command::Continue);
        assert_eq!(parse("QUIT"), Command::Quit);
        assert_eq!(parse("src"), Command::Source);
        assert_eq!(parse("source"), Command::Source);
        assert_eq!(parse("s"), Command::Screenshot);
        assert_eq!(parse("u"), Command::Url);
        assert_eq!(parse("js  1 + 1 "), Command::Js("1 + 1"));
        assert_eq!(parse("js"), Command::JsUsage);
        assert_eq!(parse("?"), Command::Help);
        assert_eq!(parse("   "), Command::Empty);
        assert_eq!(parse("go now"), Command::Unknown("go"));
        // Short debugger command aliases.
        assert_eq!(parse("r"), Command::Retry);
        assert_eq!(parse("retry"), Command::Retry);
        assert_eq!(parse("l"), Command::List);
        assert_eq!(parse("ll"), Command::LongList);
        assert_eq!(parse("w"), Command::Where);
        assert_eq!(parse("where"), Command::Where);
        assert_eq!(parse("dt"), Command::Devtools);
        assert_eq!(parse("p 1 + 1"), Command::Print("1 + 1"));
        assert_eq!(parse("pp obj"), Command::Js("obj"));
        assert_eq!(parse("p"), Command::JsUsage);
        assert_eq!(parse("pp"), Command::JsUsage);
        assert_eq!(parse("find #go"), Command::Find("#go"));
        assert_eq!(parse("f .a .b"), Command::Find(".a .b"));
        assert_eq!(parse("find"), Command::FindUsage);
        assert_eq!(parse("t"), Command::Text(""));
        assert_eq!(parse("text h1"), Command::Text("h1"));
        assert_eq!(parse("html #x"), Command::Html("#x"));
        let script = find_script("a[href=\"x\"]");
        assert!(script.ends_with("(\"a[href=\\\"x\\\"]\")"), "{script}");
    }

    // ---- the frame, the source listing and the short commands ----

    /// A page with fixed answers, for the commands that only read.
    struct StubPage {
        url: String,
        title: String,
        devtools: Option<String>,
    }

    impl StubPage {
        fn new(url: &str, title: &str) -> Self {
            Self {
                url: url.to_owned(),
                title: title.to_owned(),
                devtools: None,
            }
        }
    }

    #[async_trait]
    impl PromptPage for StubPage {
        async fn url(&self) -> Result<String, SeleniumBaseError> {
            Ok(self.url.clone())
        }

        async fn title(&self) -> Result<String, SeleniumBaseError> {
            Ok(self.title.clone())
        }

        async fn screenshot_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
            Ok(Vec::new())
        }

        async fn page_source(&self) -> Result<String, SeleniumBaseError> {
            Ok(String::new())
        }

        async fn evaluate(&self, _expression: &str) -> Result<Value, SeleniumBaseError> {
            Ok(Value::Null)
        }

        async fn devtools_url(&self) -> Result<Option<String>, SeleniumBaseError> {
            Ok(self.devtools.clone())
        }
    }

    /// The test of the docs' example, nine lines.
    const TEST_SOURCE: [&str; 9] = [
        "async fn login(sb: Sb) -> Result<()> {",
        "    sb.run(async |sb| {",
        "        sb.open(\"https://example.com/login\").await?;",
        "        sb.type_text(\"#user\", \"demo\").await?;",
        "        sb.click(\"#go\").await?;",
        "        Ok(())",
        "    })",
        "    .await",
        "}",
    ];

    /// Writes `lines` to a file in `dir` and returns a scene pointing at its
    /// line `line`, with the file's path.
    fn scene_in(dir: &Path, lines: &[String], line: u32) -> (Scene, String) {
        let file = dir.join("login.rs");
        std::fs::write(&file, lines.join("\n")).unwrap();
        let path = file.to_str().unwrap().to_owned();
        (Scene::at(SourceSpot::new(path.clone(), line, 1)), path)
    }

    fn numbered(count: usize) -> Vec<String> {
        (1..=count)
            .map(|n| format!("let step_{n} = {n};"))
            .collect()
    }

    fn the_test() -> Vec<String> {
        TEST_SOURCE.iter().map(|line| (*line).to_owned()).collect()
    }

    /// Runs `script` against `page` with `scene`, with colour on or off.
    async fn run_in(
        script: &str,
        kind: PromptKind,
        page: &dyn PromptPage,
        scene: &Scene,
        color: bool,
    ) -> (PromptOutcome, String) {
        let logs = tempfile::tempdir().unwrap();
        let mut prompt = prompt(script, logs.path()).color(color);
        let outcome = prompt
            .pause_in(
                kind,
                "login.valid_login",
                "Paused at login page setup.",
                page,
                scene,
            )
            .await
            .unwrap();
        (outcome, written(&prompt))
    }

    #[tokio::test]
    async fn the_plain_banner_of_a_breakpoint_lists_the_code_around_the_call() {
        let dir = tempfile::tempdir().unwrap();
        let (scene, path) = scene_in(dir.path(), &numbered(10), 8);

        let (_, text) = run_in(
            "c\n",
            PromptKind::Breakpoint,
            &FakePage::new(),
            &scene,
            false,
        )
        .await;

        let expected = [
            "".to_owned(),
            "[BREAKPOINT]: Paused at login page setup.".to_owned(),
            "  test:  login.valid_login   page: https://example.com/login  \"Login\"".to_owned(),
            format!("> {path}(8)"),
            "   ...".to_owned(),
            "   3     let step_3 = 3;".to_owned(),
            "   4     let step_4 = 4;".to_owned(),
            "   5     let step_5 = 5;".to_owned(),
            "   6     let step_6 = 6;".to_owned(),
            "   7     let step_7 = 7;".to_owned(),
            "   8  -> let step_8 = 8;".to_owned(),
            "   9     let step_9 = 9;".to_owned(),
            "  10     let step_10 = 10;".to_owned(),
            "".to_owned(),
            "Perform your manual actions in the browser now.".to_owned(),
            COMMANDS.to_owned(),
            "Type 'c' and press [ENTER] to continue execution: ".to_owned(),
        ]
        .join("\n");
        assert_eq!(text, expected);
    }

    #[tokio::test]
    async fn the_coloured_banner_paints_the_label_the_test_the_page_and_the_commands() {
        let (outcome, text) = run_in(
            "c\n",
            PromptKind::Breakpoint,
            &FakePage::new(),
            &Scene::default(),
            true,
        )
        .await;

        assert_eq!(outcome, PromptOutcome::Continue);
        let expected = [
            "".to_owned(),
            // The label in bold cyan.
            "\x1b[36;1m[BREAKPOINT]\x1b[0m: Paused at login page setup.".to_owned(),
            "  \x1b[2mtest:\x1b[0m  \x1b[35;1mlogin.valid_login\x1b[0m   page: \x1b[36mhttps://example.com/login\x1b[0m  \x1b[2m\"Login\"\x1b[0m".to_owned(),
            "Perform your manual actions in the browser now.".to_owned(),
            format!("\x1b[2m{COMMANDS}\x1b[0m"),
            "Type 'c' and press [ENTER] to continue execution: ".to_owned(),
        ]
        .join("\n");
        assert_eq!(text, expected);
    }

    #[tokio::test]
    async fn a_post_mortem_names_the_error_the_step_and_marks_the_failing_line() {
        let dir = tempfile::tempdir().unwrap();
        let (scene, path) = scene_in(dir.path(), &the_test(), 2);
        let err = SeleniumBaseError::from(ErrorKind::ElementNotFound {
            selector: "#go".to_owned(),
            strategy: "css".to_owned(),
        });
        let hint = err.hint().unwrap();
        let scene = scene
            .into_builder()
            .failure(Failure::from_error(&err))
            .build();

        let (_, text) = run_in(
            "c\n",
            PromptKind::PostMortem,
            &FakePage::new(),
            &scene,
            false,
        )
        .await;

        let expected = [
            "".to_owned(),
            "[POST MORTEM]: Paused at login page setup.".to_owned(),
            "  test:  login.valid_login   page: https://example.com/login  \"Login\"".to_owned(),
            format!("> {path}(2) test body"),
            "   2         sb.run(async |sb| {".to_owned(),
            "   3             sb.open(\"https://example.com/login\").await?;".to_owned(),
            "   4             sb.type_text(\"#user\", \"demo\").await?;".to_owned(),
            "   5  >>         sb.click(\"#go\").await?;".to_owned(),
            "   6             Ok(())".to_owned(),
            "   7         })".to_owned(),
            "".to_owned(),
            "  error: element not found: #go (strategy: css)".to_owned(),
            "  step:  element not found   selector #go".to_owned(),
            "  next:  [TERMINAL]".to_owned(),
            format!("  hint:  {hint}"),
            POST_MORTEM_COMMANDS.to_owned(),
            "Type 'c' and press [ENTER] to continue execution: ".to_owned(),
        ]
        .join("\n");
        assert_eq!(text, expected);
    }

    #[tokio::test]
    async fn the_coloured_post_mortem_highlights_the_error_the_selector_and_the_address() {
        let scene = Scene::builder()
            .failure(Failure::from_error(&SeleniumBaseError::from(
                ErrorKind::Navigation {
                    url: "https://example.com/gone".to_owned(),
                    reason: "net::ERR_NAME_NOT_RESOLVED".to_owned(),
                },
            )))
            .build();

        let (_, text) = run_in(
            "c\n",
            PromptKind::PostMortem,
            &FakePage::new(),
            &scene,
            true,
        )
        .await;

        assert!(
            text.contains("\x1b[31;1m[POST MORTEM]\x1b[0m: "),
            "bold red: {text:?}"
        );
        assert!(
            text.contains("\x1b[31;1mnavigation to 'https://example.com/gone' failed: net::ERR_NAME_NOT_RESOLVED\x1b[0m"),
            "the error is bold red: {text:?}"
        );
        assert!(
            text.contains("url \x1b[36mhttps://example.com/gone\x1b[0m"),
            "the address is cyan: {text:?}"
        );
        assert!(
            text.contains("\x1b[33;1m[RETRY]\x1b[0m"),
            "retry badge in bold yellow: {text:?}"
        );
        assert!(
            text.contains("\x1b[33;1mhint:\x1b[0m"),
            "hint label in bold yellow: {text:?}"
        );
    }

    #[tokio::test]
    async fn l_lists_the_code_again_and_ll_lists_more_of_it() {
        let dir = tempfile::tempdir().unwrap();
        let (scene, path) = scene_in(dir.path(), &numbered(100), 50);

        let (_, text) = run_in(
            "l\nll\nc\n",
            PromptKind::Breakpoint,
            &FakePage::new(),
            &scene,
            false,
        )
        .await;

        assert_eq!(
            text.matches(&format!("> {path}(50)\n")).count(),
            3,
            "the banner, l and ll each show the code: {text}"
        );
        assert_eq!(
            text.matches("  45     let step_45 = 45;\n").count(),
            3,
            "five lines before the call, three times"
        );
        assert_eq!(
            text.matches("  25     let step_25 = 25;\n").count(),
            1,
            "only ll reaches that far"
        );
        assert!(text.contains("  50  -> let step_50 = 50;\n"), "{text}");
    }

    #[tokio::test]
    async fn l_without_a_known_place_says_so_and_goes_on() {
        let (outcome, text) = run_in(
            "l\nw\nc\n",
            PromptKind::Breakpoint,
            &FakePage::new(),
            &Scene::default(),
            false,
        )
        .await;

        assert_eq!(outcome, PromptOutcome::Continue);
        assert_eq!(
            text.matches("the source position of this pause is not known")
                .count(),
            2,
            "l and w: {text}"
        );
    }

    #[tokio::test]
    async fn w_shows_where_the_pause_is_and_on_which_page() {
        let dir = tempfile::tempdir().unwrap();
        let (scene, path) = scene_in(dir.path(), &numbered(10), 8);

        let (_, text) = run_in(
            "w\nc\n",
            PromptKind::Breakpoint,
            &FakePage::new(),
            &scene,
            false,
        )
        .await;

        let after_banner = text.split("continue execution: ").nth(1).unwrap();
        assert_eq!(
            after_banner,
            format!(
                "> {path}(8)\n  test:  login.valid_login   page: https://example.com/login  \"Login\"\n(sbdb) "
            )
        );
    }

    #[tokio::test]
    async fn p_prints_one_line_and_pp_and_js_print_it_indented() {
        let (_, text) = run_in(
            "p obj\npp obj\njs obj\nc\n",
            PromptKind::Breakpoint,
            &FakePage::new(),
            &Scene::default(),
            false,
        )
        .await;

        assert_eq!(
            text.matches("{\"a\":1,\"b\":[1,2]}\n").count(),
            1,
            "p is compact: {text}"
        );
        assert_eq!(
            text.matches("{\n  \"a\": 1,\n  \"b\": [\n    1,\n    2\n  ]\n}\n")
                .count(),
            2,
            "pp and js are pretty: {text}"
        );
    }

    #[tokio::test]
    async fn r_retries_after_a_failure_and_only_then() {
        let (outcome, _) = run_in(
            "r\n",
            PromptKind::PostMortem,
            &FakePage::new(),
            &Scene::default(),
            false,
        )
        .await;
        assert_eq!(outcome, PromptOutcome::Retry);

        let (outcome, text) = run_in(
            "retry\nc\n",
            PromptKind::Breakpoint,
            &FakePage::new(),
            &Scene::default(),
            false,
        )
        .await;
        assert_eq!(outcome, PromptOutcome::Continue);
        assert!(
            text.contains("retry is only possible after a failed test (--sbdb)"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn dt_prints_the_devtools_address_or_says_there_is_none() {
        let mut page = StubPage::new("https://example.com/", "Example");
        let (_, none) = run_in(
            "dt\nc\n",
            PromptKind::Breakpoint,
            &page,
            &Scene::default(),
            false,
        )
        .await;
        assert!(
            none.contains("DevTools is not reachable from this browser"),
            "{none}"
        );

        page.devtools = Some(
            "http://127.0.0.1:9222/devtools/inspector.html?ws=127.0.0.1:9222/devtools/page/AB"
                .to_owned(),
        );
        let (_, some) = run_in(
            "devtools\nc\n",
            PromptKind::Breakpoint,
            &page,
            &Scene::default(),
            false,
        )
        .await;
        assert!(
            some.contains("DevTools: http://127.0.0.1:9222/devtools/inspector.html?ws=127.0.0.1:9222/devtools/page/AB\n"),
            "{some}"
        );
    }

    #[tokio::test]
    async fn the_prompt_after_a_command_is_the_sb_prompt() {
        let (_, text) = run_in(
            "u\nc\n",
            PromptKind::Breakpoint,
            &FakePage::new(),
            &Scene::default(),
            false,
        )
        .await;
        assert!(text.ends_with("\n(sbdb) "), "{text:?}");

        let (_, coloured) = run_in(
            "u\nc\n",
            PromptKind::Breakpoint,
            &FakePage::new(),
            &Scene::default(),
            true,
        )
        .await;
        assert!(
            coloured.ends_with("\n\x1b[1m(sbdb) \x1b[0m"),
            "{coloured:?}"
        );
    }

    #[tokio::test]
    async fn plain_output_never_holds_an_escape_even_for_hostile_text() {
        let page = StubPage::new("https://x.test/\x1b[2J", "T\x1b]0;pwned\x07");
        let scene = Scene::at(SourceSpot::new("gone.rs", 1, 1))
            .into_builder()
            .failure(Failure::from_error(&SeleniumBaseError::assertion_failed(
                "a\x1b[31mb".to_owned(),
            )))
            .build();

        let (_, text) = run_in("u\nw\nl\nc\n", PromptKind::PostMortem, &page, &scene, false).await;

        assert!(!text.contains('\x1b') && !text.contains('\x07'), "{text:?}");
    }

    #[tokio::test]
    async fn coloured_output_holds_only_the_prompts_own_escapes() {
        let page = StubPage::new("https://x.test/\x1b[2J", "T\x1b]0;pwned\x07");
        let scene = Scene::at(SourceSpot::new("gone.rs", 1, 1))
            .into_builder()
            .failure(Failure::from_error(&SeleniumBaseError::assertion_failed(
                "a\x1b[31mb".to_owned(),
            )))
            .build();

        let (_, text) = run_in("u\nc\n", PromptKind::PostMortem, &page, &scene, true).await;

        assert!(!text.contains("\x1b[2J"), "{text:?}");
        assert!(!text.contains("\x1b]0;"), "{text:?}");
        assert!(!text.contains('\x07'), "{text:?}");
        assert!(text.contains("\u{fffd}"), "replaced, not dropped: {text:?}");
    }

    #[tokio::test]
    async fn a_prompt_made_with_new_is_plain_until_colour_is_asked_for() {
        let logs = tempfile::tempdir().unwrap();
        let scene = Scene::default();
        let mut plain = prompt("c\n", logs.path());
        plain
            .pause_in(PromptKind::Trace, "t", "m", &FakePage::new(), &scene)
            .await
            .unwrap();
        let mut painted = prompt("c\n", logs.path()).color(true);
        painted
            .pause_in(PromptKind::Trace, "t", "m", &FakePage::new(), &scene)
            .await
            .unwrap();

        assert!(!written(&plain).contains('\x1b'));
        assert!(written(&painted).contains('\x1b'));
    }

    /// Two prompts started together both finish, one turn after the other:
    /// the turn is released when a pause ends, so neither waits for ever.
    #[tokio::test]
    async fn prompts_take_turns() {
        let logs = tempfile::tempdir().unwrap();
        let first_page = FakePage::new();
        let second_page = FakePage::new();
        let mut first = prompt("c\n", logs.path());
        let mut second = prompt("c\n", logs.path());

        let (a, b) = tokio::join!(
            first.pause(PromptKind::Breakpoint, "one", "first", &first_page),
            second.pause(PromptKind::Breakpoint, "two", "second", &second_page),
        );

        assert_eq!(a.unwrap(), PromptOutcome::Continue);
        assert_eq!(b.unwrap(), PromptOutcome::Continue);
    }

    /// A page whose `evaluate` handler is scripted per test.
    struct EvalPage<F> {
        handler: F,
    }

    #[async_trait]
    impl<F> PromptPage for EvalPage<F>
    where
        F: Fn(&str) -> Result<Value, SeleniumBaseError> + Sync,
    {
        async fn url(&self) -> Result<String, SeleniumBaseError> {
            Ok("https://example.com/app".to_owned())
        }

        async fn title(&self) -> Result<String, SeleniumBaseError> {
            Ok("App".to_owned())
        }

        async fn screenshot_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
            Ok(Vec::new())
        }

        async fn page_source(&self) -> Result<String, SeleniumBaseError> {
            Ok(String::new())
        }

        async fn evaluate(&self, expression: &str) -> Result<Value, SeleniumBaseError> {
            (self.handler)(expression)
        }
    }

    #[test]
    fn cookies_and_storage_commands_parse_aliases() {
        assert_eq!(parse("cookies"), Command::Cookies);
        assert_eq!(parse("ck"), Command::Cookies);
        assert_eq!(parse("COOKIES"), Command::Cookies);
        assert_eq!(parse("storage"), Command::Storage);
        assert_eq!(parse("ls"), Command::Storage);
        assert_eq!(parse("STORAGE"), Command::Storage);
    }

    #[tokio::test]
    async fn find_command_renders_unicode_table_and_handles_empty_and_errors() {
        let page = EvalPage {
            handler: |expr: &str| {
                if expr.contains("\".btn\"") {
                    Ok(serde_json::json!({
                        "selector": ".btn",
                        "count": 12,
                        "firstBox": [10.0, 20.0, 120.0, 36.0],
                        "inViewport": true,
                        "items": [
                            {
                                "index": 1,
                                "tag": "button",
                                "id": "submit",
                                "className": "btn primary",
                                "visible": true,
                                "enabled": true,
                                "text": "Sign in"
                            },
                            {
                                "index": 2,
                                "tag": "a",
                                "id": "",
                                "className": "btn secondary",
                                "visible": false,
                                "enabled": true,
                                "text": "Cancel"
                            }
                        ]
                    }))
                } else if expr.contains("\".missing\"") {
                    Ok(serde_json::json!({
                        "selector": ".missing",
                        "count": 0,
                        "items": []
                    }))
                } else {
                    Ok(serde_json::json!({
                        "error": "SyntaxError: invalid selector"
                    }))
                }
            },
        };

        let (_, text) = run_in(
            "find .btn\nf .missing\nfind [\nc\n",
            PromptKind::Breakpoint,
            &page,
            &Scene::default(),
            false,
        )
        .await;

        assert!(
            text.contains(
                "find .btn (12 matches, showing first 2)  first box: (10, 20) 120x36 [in viewport]"
            ),
            "{text}"
        );
        assert!(
            text.contains('┌') && text.contains('│') && text.contains('└'),
            "{text}"
        );
        assert!(
            text.contains("button") && text.contains("submit") && text.contains("Sign in"),
            "{text}"
        );
        assert!(text.contains("no elements matched .missing"), "{text}");
        assert!(
            text.contains("selector error: SyntaxError: invalid selector"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn cookies_command_renders_table_and_honest_empty_state() {
        let filled = EvalPage {
            handler: |_: &str| {
                Ok(serde_json::json!([
                    { "name": "session_hint", "value": "v1" },
                    { "name": "theme", "value": "dark" }
                ]))
            },
        };
        let (_, text) = run_in(
            "cookies\nc\n",
            PromptKind::Breakpoint,
            &filled,
            &Scene::default(),
            false,
        )
        .await;
        assert!(
            text.contains("Cookies (2 visible to JS; HttpOnly cookies omitted)"),
            "{text}"
        );
        assert!(
            text.contains("┌") && text.contains("session_hint") && text.contains("dark"),
            "{text}"
        );

        let empty = EvalPage {
            handler: |_: &str| Ok(serde_json::json!([])),
        };
        let (_, empty_text) = run_in(
            "ck\nc\n",
            PromptKind::Breakpoint,
            &empty,
            &Scene::default(),
            false,
        )
        .await;
        assert!(
            empty_text.contains("No cookies visible to JavaScript (HttpOnly cookies are hidden from document.cookie)."),
            "{empty_text}"
        );
    }

    #[tokio::test]
    async fn storage_command_renders_table_and_empty_state() {
        let filled = EvalPage {
            handler: |_: &str| {
                Ok(serde_json::json!([
                    { "area": "local", "key": "token", "value": "abc" },
                    { "area": "session", "key": "step", "value": "2" }
                ]))
            },
        };
        let (_, text) = run_in(
            "storage\nc\n",
            PromptKind::Breakpoint,
            &filled,
            &Scene::default(),
            false,
        )
        .await;
        assert!(text.contains("Web Storage (2 entries)"), "{text}");
        assert!(
            text.contains("Area") && text.contains("local") && text.contains("session"),
            "{text}"
        );

        let empty = EvalPage {
            handler: |_: &str| Ok(serde_json::json!([])),
        };
        let (_, empty_text) = run_in(
            "ls\nc\n",
            PromptKind::Breakpoint,
            &empty,
            &Scene::default(),
            false,
        )
        .await;
        assert!(
            empty_text.contains("No entries in localStorage or sessionStorage."),
            "{empty_text}"
        );
    }

    #[tokio::test]
    async fn js_print_and_html_commands_apply_syntax_highlighting_when_colored() {
        let page = EvalPage {
            handler: |expr: &str| {
                if expr == "obj" {
                    Ok(serde_json::json!({ "ok": true, "n": 42, "msg": "hi\x1b[2J" }))
                } else {
                    Ok(serde_json::json!("<div id=\"app\">ok\x1b[31m</div>"))
                }
            },
        };

        let (_, colored) = run_in(
            "js obj\np obj\nhtml #app\nc\n",
            PromptKind::Breakpoint,
            &page,
            &Scene::default(),
            true,
        )
        .await;
        assert!(
            colored.contains("\x1b[36m\"ok\"\x1b[0m"),
            "JSON key cyan: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[33mtrue\x1b[0m"),
            "JSON bool yellow: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[35m42\x1b[0m"),
            "JSON number magenta: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[94m<div\x1b[0m"),
            "HTML tag light-blue: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[33mid\x1b[0m"),
            "HTML attr name yellow: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[32m\"app\"\x1b[0m"),
            "HTML attr value green: {colored:?}"
        );
        assert!(
            !colored.contains("\x1b[2J"),
            "hostile JSON escape stripped: {colored:?}"
        );
        assert!(
            !colored.contains("ok\x1b[31m"),
            "hostile HTML escape stripped: {colored:?}"
        );

        let (_, plain) = run_in(
            "html #app\nc\n",
            PromptKind::Breakpoint,
            &page,
            &Scene::default(),
            false,
        )
        .await;
        assert!(
            !plain.contains('\x1b'),
            "plain output has no escapes: {plain:?}"
        );
        assert!(plain.contains("<div id=\"app\">ok"), "{plain}");
    }

    #[test]
    fn failure_lines_renders_every_remediation_badge_and_hint() {
        let cases = [
            (
                SeleniumBaseError::wait_timeout("visible #save", None),
                "[RETRY]",
                "\x1b[33;1m[RETRY]\x1b[0m",
            ),
            (
                SeleniumBaseError::session_not_started(),
                "[RESTART SESSION]",
                "\x1b[31;1m[RESTART SESSION]\x1b[0m",
            ),
            (
                SeleniumBaseError::captcha("Turnstile", 1, "still present"),
                "[SOLVE CHALLENGE]",
                "\x1b[35;1m[SOLVE CHALLENGE]\x1b[0m",
            ),
            (
                SeleniumBaseError::invalid_selector("["),
                "[FIX INPUT]",
                "\x1b[36;1m[FIX INPUT]\x1b[0m",
            ),
            (
                SeleniumBaseError::assertion_failed("mismatch"),
                "[TERMINAL]",
                "\x1b[31;1m[TERMINAL]\x1b[0m",
            ),
        ];

        for (error, plain_badge, colored_badge) in cases {
            let failure = Failure::from_error(&error);
            let plain = failure_lines(&failure, false);
            assert!(
                plain.contains(&format!("  next:  {plain_badge}\n")),
                "{plain}"
            );
            assert!(plain.contains("  hint:  "), "{plain}");
            assert!(!plain.contains('\x1b'), "{plain:?}");

            let colored = failure_lines(&failure, true);
            assert!(colored.contains(colored_badge), "{colored:?}");
            assert!(colored.contains("\x1b[33;1mhint:\x1b[0m"), "{colored:?}");
        }
    }

    #[cfg(feature = "tui")]
    #[test]
    fn tui_command_and_scene_lines_parse_cleanly() {
        assert_eq!(parse("tui"), Command::Tui);
        let parsed = parse_scene_lines(
            "   1     async fn login(sb: Sb) -> Result<()> {\n   9  sb.open(url).await?;\n  10 -> sb.click(\"#go\").await?;\n  11 >> sb.assert_text(\"ok\", \"#msg\").await?;",
        );
        assert_eq!(parsed.len(), 4);
        assert!(
            !parsed[0].2,
            "return arrow in fn signature is not an active marker"
        );
        assert!(!parsed[1].2);
        assert!(parsed[2].2);
        assert_eq!(parsed[2].0, 10);
        assert!(parsed[3].2, "post-mortem >> marker is active");
        assert_eq!(parsed[3].0, 11);
    }
}
