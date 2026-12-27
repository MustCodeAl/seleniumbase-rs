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
//! `BaseCase` (feature `webdriver`) and `sb_cdp::Page`.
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
use std::path::PathBuf;

use async_trait::async_trait;
use serde_json::Value;

use crate::artifacts::LATEST_LOGS_DIR;
use crate::common::color::{Style, sanitize, use_color};
use crate::error::SeleniumBaseError;

mod render;

pub use render::{Failure, Scene, SceneBuilder, SourceSpot};
#[cfg(feature = "tui")]
pub(crate) use render::{RustSpanKind, rust_line_spans};

mod commands;
#[cfg(test)]
mod tests;
#[cfg(feature = "tui")]
pub mod tui;

pub use commands::breakpoint_prompt;
pub(crate) use commands::folder_name;
#[cfg(all(test, feature = "webdriver"))]
pub(crate) use commands::{BreakpointPolicy, TerminalAttachment, breakpoint_prompt_with};
use commands::{ColorMode, PageInfo, PauseContext, banner_async, parse, save_screenshot};

/// The environment variable that turns `breakpoint()` off: `0`, `false`, `no`
/// or `off`, as Python's `PYTHONBREAKPOINT=0` does.
pub const BREAKPOINTS_VARIABLE: &str = "SB_BREAKPOINTS";

/// The most characters of a test id used as a folder name; a longer id keeps
/// its end, the most specific part.
pub(super) const MAX_FOLDER_LEN: usize = 120;

/// How many numbered files one test may save before the prompt gives up.
pub(super) const MAX_NUMBERED_FILES: u32 = 10_000;

/// The prompt that asks for the next command.
const COMMAND_PROMPT: &str = "(sbdb) ";

/// The command summary every banner ends with.
pub(super) const COMMANDS: &str = "Commands: c continue | s screenshot | src page source | u url | js <expr> | find <css> | cookies | storage | l list | w where | dt devtools | q quit | h help";

/// The same after a failure, where `r` runs the test again.
pub(super) const POST_MORTEM_COMMANDS: &str = "Commands: c continue | r retry | s screenshot | src page source | u url | js <expr> | find <css> | cookies | storage | l list | w where | dt devtools | q quit | h help";

/// What `l` and `w` say when the pause has no place in the test's source.
pub(super) const NO_POSITION: &str = "the source position of this pause is not known";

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
/// `sb_cdp::Page`. A command that fails is reported at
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
    pub(super) color: bool,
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
        let color = if self.color {
            ColorMode::Colored
        } else {
            ColorMode::Plain
        };
        let banner = banner_async(
            kind,
            test_id.to_owned(),
            message.to_owned(),
            info,
            scene.clone(),
            color,
        )
        .await?;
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
}
