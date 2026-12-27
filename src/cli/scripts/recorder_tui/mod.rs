//! `sbrs recorder` as a terminal app (feature `tui`): Python's Recorder
//! Desktop App without Tkinter.
//!
//! A form asks for what `sbrs mkrec` needs (the file, the start page, the
//! browser, the output format) and has three actions:
//!
//! * **Record** hands the terminal to `sbrs mkrec ...` (a child process) and
//!   takes it back when the recording is over, then shows the files it wrote.
//!   The child needs the terminal: `mkrec` waits for `c` and Enter, or for
//!   SHIFT+ESC in the browser.
//! * **Run** runs the recorded test: `cargo test --test NAME` for a file in
//!   `tests/`, `cargo run --example NAME` for one in `examples/`.
//! * **Replay** runs `sbrs replay recordings/NAME_rec.json` in a fresh
//!   browser, with nothing to compile.
//!
//! The form (`RecorderForm`) checks the answers and builds the command lines;
//! the state machine (`RecorderApp`) handles keys; `Env` starts the
//! processes. Only the last one touches the terminal, so the rest is tested
//! with plain values.

use std::io::{self, BufRead, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Paragraph};

use super::sb_recorder::{MkrecOptions, validate_file_name};
use crate::common::shutdown::Shutdown;
use crate::common::tui_kit::{self, DEFAULT_SIZE, Input, Machine, TextBuffer, clip};
use crate::utils::urls::normalize_page_url;

/// The file the form starts with (Python's `new_recording.py`).
const DEFAULT_FILE: &str = "new_recording.rs";

/// What Python says when the URL is not one.
const INVALID_URL: &str = "Enter a valid URL! (Eg. seleniumbase.io)";

/// What Python says when MS Edge is asked for with UC Mode.
const EDGE_WITH_UC: &str = "MS Edge cannot be combined with UC Mode \
    because it uses msedgedriver, not chromedriver!";

/// The rows of the form, one for each [`Field`].
const FORM_ROWS: u16 = 9;

/// Rows of the screen that are not the output: the header (3), the form with
/// its borders, the borders of the output (2) and the status and hint rows (2).
const OUTPUT_CHROME: u16 = 3 + FORM_ROWS + 2 + 2 + 2;

/// The width of the marker in front of a row of the form (`> `).
const MARK_WIDTH: usize = 2;

/// The width of the label of a row that has one.
const LABEL_WIDTH: usize = 16;

/// The most lines of output kept.
const OUTPUT_LIMIT: usize = 1000;

/// What the output shows before anything was done.
const HELP: [&str; 6] = [
    "Record gives this terminal to `sbrs mkrec`. Use the browser, then type c",
    "and press Enter here, or press SHIFT+ESC in the browser (--ee box ticked).",
    "The recording goes to recordings/NAME_rec.rs and .json and to the file.",
    "Run starts `cargo test --test NAME` for a file in tests/ (or an example).",
    "Replay runs recordings/NAME_rec.json in a fresh browser, no compiling.",
    "Ctrl-R records, Ctrl-T runs, Ctrl-P replays, from any box.",
];

#[derive(Clone, Copy, Eq, PartialEq)]
enum CycleDirection {
    Forward,
    Backward,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum ScrollDirection {
    Older,
    Newer,
}

/// Takes the item after (or before) `current` in `all`, going round.
fn cycle<T: Copy + PartialEq, const N: usize>(
    all: [T; N],
    current: T,
    direction: CycleDirection,
) -> T {
    let at = all.iter().position(|&item| item == current).unwrap_or(0);
    all[if direction == CycleDirection::Forward {
        (at + 1) % N
    } else {
        (at + N - 1) % N
    }]
}

/// A text box that starts with `text` and has the cursor after it.
fn typed(text: &str) -> TextBuffer {
    let mut buffer = TextBuffer::from_text(text);
    buffer.end();
    buffer
}

/// The Chromium-based browsers `mkrec` can record in, in the order of the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrowserChoice {
    Chrome,
    Chromium,
    Edge,
    Opera,
    Brave,
    Comet,
}

impl BrowserChoice {
    const ALL: [Self; 6] = [
        Self::Chrome,
        Self::Chromium,
        Self::Edge,
        Self::Opera,
        Self::Brave,
        Self::Comet,
    ];

    /// The browser a `--browser` word names, if the recorder can use it.
    fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|browser| browser.name().eq_ignore_ascii_case(name))
    }

    /// The word of `--browser` and `SB_BROWSER`.
    const fn name(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Chromium => "chromium",
            Self::Edge => "edge",
            Self::Opera => "opera",
            Self::Brave => "brave",
            Self::Comet => "comet",
        }
    }

    /// The name in the menu, as Python's app words it.
    const fn label(self) -> &'static str {
        match self {
            Self::Chrome => "Google Chrome",
            Self::Chromium => "Chromium Browser",
            Self::Edge => "MS Edge (No Stealth)",
            Self::Opera => "Opera Browser",
            Self::Brave => "Brave Browser",
            Self::Comet => "Comet Browser",
        }
    }
}

/// What the recording is written as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    /// A test for `cargo test` (the default).
    Test,
    /// A script that opens the browser itself (`--rec-script`).
    Script,
    /// Pure CDP code (`--rec-sb-cdp`).
    Cdp,
    /// A test and a Gherkin feature (`--gherkin`).
    Gherkin,
}

impl OutputFormat {
    const ALL: [Self; 4] = [Self::Test, Self::Script, Self::Cdp, Self::Gherkin];

    const fn label(self) -> &'static str {
        match self {
            Self::Test => "Test (rstest / BaseCase)",
            Self::Script => "Script (--rec-script)",
            Self::Cdp => "Pure CDP Mode / sb_cdp",
            Self::Gherkin => "Test + Gherkin feature",
        }
    }
}

/// What `sbrs recorder` was started with: the options of the command line
/// that the form shows (`--uc`, `--gherkin`, `--ee`, `--rec-script`, etc.).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Start {
    /// The start page (`--url`).
    pub url: Option<String>,
    /// The browser (`--browser`), when it is one the recorder can use.
    pub browser: Option<String>,
    /// Stealth Mode (`--uc`, or `--cdp` as Python takes it).
    pub uc: bool,
    /// End the recording with SHIFT+ESC (`--ee`).
    pub esc_end: bool,
    /// Also write a Gherkin feature (`--rec-gherkin`).
    pub behave: bool,
    /// Write a script (`--rec-script`).
    pub sb_mgr: bool,
    /// Write pure CDP code (`--rec-sb-cdp`).
    pub sb_cdp: bool,
}

impl Start {
    /// The form these options fill in. As in Python, a script wins over pure
    /// CDP code and that over the feature, and Edge has no Stealth Mode.
    pub(crate) fn form(&self) -> RecorderForm {
        let mut form = RecorderForm::default();
        if let Some(url) = &self.url {
            form.url = typed(url);
        }
        if let Some(browser) = self.browser.as_deref().and_then(BrowserChoice::from_name) {
            form.browser = browser;
        }
        form.uc = self.uc && form.browser != BrowserChoice::Edge;
        form.esc_end = self.esc_end;
        form.format = if self.sb_mgr {
            OutputFormat::Script
        } else if self.sb_cdp {
            OutputFormat::Cdp
        } else if self.behave {
            OutputFormat::Gherkin
        } else {
            OutputFormat::Test
        };
        form
    }
}

/// A program to start, with what it is given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Job {
    program: Program,
    args: Vec<String>,
    env: Vec<(&'static str, &'static str)>,
}

/// The program of a [`Job`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Program {
    /// This very program, `sbrs`.
    ThisProgram,
    Cargo,
}

impl Job {
    fn sbrs(args: Vec<String>) -> Self {
        Self {
            program: Program::ThisProgram,
            args,
            env: Vec::new(),
        }
    }

    fn cargo(args: &[&str]) -> Self {
        Self {
            program: Program::Cargo,
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            env: Vec::new(),
        }
    }

    /// The command as a shell would take it, for showing and for copying.
    fn line(&self) -> String {
        let mut words: Vec<String> = self
            .env
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        words.push(
            match self.program {
                Program::ThisProgram => "sbrs",
                Program::Cargo => "cargo",
            }
            .to_owned(),
        );
        words.extend(self.args.iter().map(|arg| quote(arg)));
        words.join(" ")
    }
}

/// `word` as a shell takes it: as it is when it holds nothing a shell reads,
/// else in single quotes.
fn quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// The folders and the file of a relative path, `.` left out.
fn normal_parts(file: &str) -> Vec<&str> {
    Path::new(file)
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect()
}

/// The answers of the form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RecorderForm {
    file: TextBuffer,
    url: TextBuffer,
    overwrite: bool,
    browser: BrowserChoice,
    uc: bool,
    format: OutputFormat,
    esc_end: bool,
    demo: bool,
}

impl Default for RecorderForm {
    /// Python's start: `new_recording.py` that may be overwritten, Chrome, no
    /// Stealth Mode, a test.
    fn default() -> Self {
        Self {
            file: typed(DEFAULT_FILE),
            url: typed(""),
            overwrite: true,
            browser: BrowserChoice::Chrome,
            uc: false,
            format: OutputFormat::Test,
            esc_end: false,
            demo: false,
        }
    }
}

impl RecorderForm {
    /// The file name asked for, if `mkrec` takes it.
    fn checked_file(&self) -> Result<String, String> {
        let file = self.file.to_text().trim().to_owned();
        validate_file_name(&file).map_err(|message| format!("Invalid filename: {message:#}"))?;
        Ok(file)
    }

    /// The start page with `https://` where it was left out.
    fn checked_url(&self) -> Result<String, String> {
        normalize_page_url(&self.url.to_text()).map_err(|error| {
            tracing::debug!(%error, "recorder TUI rejected URL");
            INVALID_URL.to_owned()
        })
    }

    fn check_browser(&self) -> Result<(), String> {
        if self.browser == BrowserChoice::Edge && self.uc {
            return Err(EDGE_WITH_UC.to_owned());
        }
        Ok(())
    }

    /// What Record starts: `sbrs mkrec FILE --url=URL ...`, run from `dir`.
    ///
    /// # Errors
    ///
    /// Returns what to tell the person when an answer is wrong, or when the
    /// file exists and may not be overwritten.
    pub(crate) fn record(&self, dir: &Path) -> Result<Effect, String> {
        let file = self.checked_file()?;
        let url = self.checked_url()?;
        self.check_browser()?;
        if !self.overwrite && dir.join(&file).exists() {
            return Err(format!(
                "\"{file}\" already exists; tick \"Overwrite\" to replace it."
            ));
        }
        let mut args = vec![
            "mkrec".to_owned(),
            file.clone(),
            format!("--url={url}"),
            "--headed".to_owned(),
            format!("--browser={}", self.browser.name()),
        ];
        let flags = [
            (self.uc, "--uc"),
            (self.esc_end, "--ee"),
            (self.format == OutputFormat::Script, "--rec-script"),
            (self.format == OutputFormat::Cdp, "--rec-sb-cdp"),
            (self.overwrite, "--overwrite"),
            (self.format == OutputFormat::Gherkin, "--gherkin"),
        ];
        args.extend(
            flags
                .into_iter()
                .filter(|(on, _)| *on)
                .map(|(_, flag)| flag.to_owned()),
        );
        Ok(Effect::Record {
            job: Job::sbrs(args),
            stem: MkrecOptions::new(file.clone()).stem(),
            behave: self.format == OutputFormat::Gherkin,
            file,
        })
    }

    /// What Run starts: the recorded test, by the name of its file in `dir`.
    ///
    /// # Errors
    ///
    /// Returns what to tell the person when the file is not there, or is not
    /// a test or an example that cargo can run by name.
    pub(crate) fn run(&self, dir: &Path) -> Result<Effect, String> {
        let file = self.checked_file()?;
        self.check_browser()?;
        if !dir.join(&file).is_file() {
            return Err(format!("\"{file}\" does not exist yet; record it first."));
        }
        let stem = MkrecOptions::new(file.clone()).stem();
        let mut job = match normal_parts(&file).as_slice() {
            ["tests", _] => Job::cargo(&["test", "--test", &stem]),
            ["examples", _] => Job::cargo(&["run", "--example", &stem]),
            _ => {
                return Err(format!(
                    "Run needs a file in tests/ or in examples/, not \"{file}\"; Replay works for any recording."
                ));
            }
        };
        job.env.push(("SB_BROWSER", self.browser.name()));
        if self.uc {
            job.env.push(("SB_MODE", "uc"));
        }
        if self.demo {
            job.env.push(("SB_DEMO", "true"));
        }
        Ok(Effect::Run { job })
    }

    /// What Replay starts: `sbrs replay recordings/NAME_rec.json`, with the
    /// recording named after the file, looked for in `dir`.
    ///
    /// # Errors
    ///
    /// Returns what to tell the person when there is no recording to replay.
    pub(crate) fn replay(&self, dir: &Path) -> Result<Effect, String> {
        let file = self.checked_file()?;
        self.check_browser()?;
        let json = format!("recordings/{}_rec.json", MkrecOptions::new(file).stem());
        if !dir.join(&json).is_file() {
            return Err(format!("\"{json}\" does not exist yet; record first."));
        }
        let mut args = vec![
            "replay".to_owned(),
            json,
            "--headed".to_owned(),
            format!("--browser={}", self.browser.name()),
        ];
        if self.uc {
            args.push("--uc".to_owned());
        }
        if self.demo {
            args.push("--demo".to_owned());
        }
        Ok(Effect::Replay {
            job: Job::sbrs(args),
        })
    }
}

/// The rows of the form, in the order Tab visits them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    File,
    Url,
    Overwrite,
    Browser,
    Uc,
    Format,
    EscEnd,
    Demo,
    Buttons,
}

impl Field {
    const ALL: [Self; FORM_ROWS as usize] = [
        Self::File,
        Self::Url,
        Self::Overwrite,
        Self::Browser,
        Self::Uc,
        Self::Format,
        Self::EscEnd,
        Self::Demo,
        Self::Buttons,
    ];
}

/// What a button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Record,
    Run,
    Replay,
}

impl Action {
    const ALL: [Self; 3] = [Self::Record, Self::Run, Self::Replay];

    const fn label(self) -> &'static str {
        match self {
            Self::Record => "Record",
            Self::Run => "Run",
            Self::Replay => "Replay",
        }
    }

    const fn color(self) -> Color {
        match self {
            Self::Record => Color::Red,
            Self::Run => Color::Green,
            Self::Replay => Color::Cyan,
        }
    }
}

/// How serious the message in the status row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Info,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Status {
    level: Level,
    text: String,
}

/// What the output pane shows.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Output {
    title: String,
    lines: Vec<String>,
    /// How many lines the view is scrolled back from the end.
    back: usize,
}

impl Output {
    fn help() -> Self {
        Self {
            title: "Output".to_owned(),
            lines: HELP.iter().map(|line| (*line).to_owned()).collect(),
            back: 0,
        }
    }

    /// The `rows` lines to show: the last ones, or those `back` lines earlier.
    fn visible(&self, rows: usize) -> &[String] {
        let back = self.back.min(self.lines.len().saturating_sub(rows));
        let end = self.lines.len() - back;
        &self.lines[end.saturating_sub(rows)..end]
    }
}

/// What happens to the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Msg {
    Key(Input),
    /// An action is over.
    Finished(Finished),
}

impl From<Input> for Msg {
    fn from(input: Input) -> Self {
        Self::Key(input)
    }
}

/// How an action ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finished {
    action: Action,
    ok: bool,
    /// The line for the status row.
    summary: String,
    /// What the output pane shows.
    lines: Vec<String>,
}

/// What the app asks the outside world to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Record: hand the terminal to `mkrec`, then report the files `file`
    /// and `stem` stand for.
    Record {
        job: Job,
        file: String,
        stem: String,
        behave: bool,
    },
    /// Run the recorded test and capture what it prints.
    Run { job: Job },
    /// Replay the recording and capture what it prints.
    Replay { job: Job },
}

/// Terminal state machine driving the interactive script recorder form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RecorderApp {
    form: RecorderForm,
    focus: Field,
    /// The button the Enter key presses when the buttons have the focus.
    button: Action,
    /// The folder the files are in: the current one.
    dir: PathBuf,
    output: Output,
    status: Option<Status>,
    size: (u16, u16),
    done: bool,
}

/// Edits a one-line text box.
fn edit(text: &mut TextBuffer, input: Input) {
    match input {
        Input::Char(c) => {
            text.insert(c);
        }
        Input::Backspace => {
            text.backspace();
        }
        Input::Delete => {
            text.delete();
        }
        Input::Left => text.left(),
        Input::Right => text.right(),
        Input::Home => text.home(),
        Input::End => text.end(),
        _ => {}
    }
}

impl RecorderApp {
    /// An app showing `form`, whose files are in `dir`.
    pub(crate) fn new(form: RecorderForm, dir: PathBuf) -> Self {
        Self {
            form,
            focus: Field::File,
            button: Action::Record,
            dir,
            output: Output::help(),
            status: None,
            size: DEFAULT_SIZE,
            done: false,
        }
    }

    fn output_rows(&self) -> usize {
        usize::from(self.size.1.saturating_sub(OUTPUT_CHROME))
    }

    fn say(&mut self, level: Level, text: impl Into<String>) {
        self.status = Some(Status {
            level,
            text: text.into(),
        });
    }

    /// Scrolls the output a page back (`ScrollDirection::Older`) or forward.
    fn scroll(&mut self, direction: ScrollDirection) {
        let rows = self.output_rows();
        let page = rows.saturating_sub(1).max(1);
        let most = self.output.lines.len().saturating_sub(rows);
        self.output.back = if direction == ScrollDirection::Older {
            self.output.back.saturating_add(page).min(most)
        } else {
            self.output.back.saturating_sub(page)
        };
    }

    /// Starts `action`, or says what is wrong with the form.
    fn start(&mut self, action: Action) -> Vec<Effect> {
        let made = match action {
            Action::Record => self.form.record(&self.dir),
            Action::Run => self.form.run(&self.dir),
            Action::Replay => self.form.replay(&self.dir),
        };
        match made {
            Ok(effect) => {
                let (Effect::Record { job, .. } | Effect::Run { job } | Effect::Replay { job }) =
                    &effect;
                let verb = match action {
                    Action::Record => "Recording with",
                    Action::Run => "Running",
                    Action::Replay => "Replaying with",
                };
                let text = format!("{verb}: {}", job.line());
                self.say(Level::Info, text);
                vec![effect]
            }
            Err(message) => {
                self.say(Level::Error, message);
                Vec::new()
            }
        }
    }

    fn on_key(&mut self, input: Input) -> Vec<Effect> {
        match input {
            // In raw mode Ctrl-C is a key, not a signal.
            Input::Ctrl('c') | Input::Esc => {
                self.done = true;
                return Vec::new();
            }
            Input::Ctrl('r') => return self.start(Action::Record),
            Input::Ctrl('t') => return self.start(Action::Run),
            Input::Ctrl('p') => return self.start(Action::Replay),
            Input::Tab | Input::Down => {
                self.focus = cycle(Field::ALL, self.focus, CycleDirection::Forward);
                return Vec::new();
            }
            Input::Up => {
                self.focus = cycle(Field::ALL, self.focus, CycleDirection::Backward);
                return Vec::new();
            }
            Input::PageUp => {
                self.scroll(ScrollDirection::Older);
                return Vec::new();
            }
            Input::PageDown => {
                self.scroll(ScrollDirection::Newer);
                return Vec::new();
            }
            _ => {}
        }
        match self.focus {
            Field::File => {
                if input == Input::Enter {
                    self.focus = Field::Url;
                } else {
                    edit(&mut self.form.file, input);
                }
            }
            // Return in the URL box starts the recording, as in Python's app.
            Field::Url => {
                if input == Input::Enter {
                    return self.start(Action::Record);
                }
                edit(&mut self.form.url, input);
            }
            Field::Overwrite => toggle(&mut self.form.overwrite, input),
            Field::Uc => toggle(&mut self.form.uc, input),
            Field::EscEnd => toggle(&mut self.form.esc_end, input),
            Field::Demo => toggle(&mut self.form.demo, input),
            Field::Browser => match input {
                Input::Char(' ') | Input::Right | Input::Enter => {
                    self.form.browser = cycle(
                        BrowserChoice::ALL,
                        self.form.browser,
                        CycleDirection::Forward,
                    );
                }
                Input::Left => {
                    self.form.browser = cycle(
                        BrowserChoice::ALL,
                        self.form.browser,
                        CycleDirection::Backward,
                    );
                }
                _ => {}
            },
            Field::Format => match input {
                Input::Char(' ') | Input::Right | Input::Enter => {
                    self.form.format =
                        cycle(OutputFormat::ALL, self.form.format, CycleDirection::Forward);
                }
                Input::Left => {
                    self.form.format = cycle(
                        OutputFormat::ALL,
                        self.form.format,
                        CycleDirection::Backward,
                    );
                }
                _ => {}
            },
            Field::Buttons => match input {
                Input::Right => {
                    self.button = cycle(Action::ALL, self.button, CycleDirection::Forward)
                }
                Input::Left => {
                    self.button = cycle(Action::ALL, self.button, CycleDirection::Backward)
                }
                Input::Enter | Input::Char(' ') => return self.start(self.button),
                _ => {}
            },
        }
        Vec::new()
    }
}

/// Space or Enter ticks or unticks a box.
fn toggle(value: &mut bool, input: Input) {
    if matches!(input, Input::Char(' ') | Input::Enter) {
        *value = !*value;
    }
}

impl Machine for RecorderApp {
    type Msg = Msg;
    type Effect = Effect;

    fn update(&mut self, msg: Msg) -> Vec<Effect> {
        match msg {
            Msg::Key(input) => return self.on_key(input),
            Msg::Finished(finished) => {
                let level = if finished.ok {
                    Level::Info
                } else {
                    Level::Error
                };
                self.output = Output {
                    title: format!("Output: {}", finished.action.label()),
                    lines: finished.lines,
                    back: 0,
                };
                self.say(level, finished.summary);
            }
        }
        Vec::new()
    }

    fn resize(&mut self, width: u16, height: u16) {
        self.size = (width, height);
        let most = self.output.lines.len().saturating_sub(self.output_rows());
        self.output.back = self.output.back.min(most);
    }

    fn view(&self, frame: &mut Frame) {
        let chunks = Layout::vertical([
            Constraint::Length(3),
            Constraint::Length(FORM_ROWS + 2),
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(frame.area());
        draw_header(frame, chunks[0]);
        self.draw_form(frame, chunks[1]);
        self.draw_output(frame, chunks[2]);
        if let Some(status) = &self.status {
            let color = match status.level {
                Level::Info => Color::Green,
                Level::Error => Color::Red,
            };
            frame.render_widget(
                Paragraph::new(clip(&status.text, usize::from(chunks[3].width)))
                    .style(Style::default().fg(color)),
                chunks[3],
            );
        }
        let hints = match self.focus {
            Field::File | Field::Url => {
                "Esc quit  Tab next  Enter next/record  ^R record  ^T run  ^P replay  PgUp/PgDn"
            }
            Field::Buttons => {
                "Esc quit  Tab next  \u{2190}\u{2192} choose  Enter go  ^R record  ^T run  ^P replay"
            }
            _ => "Esc quit  Tab next  Space change  ^R record  ^T run  ^P replay  PgUp/PgDn output",
        };
        frame.render_widget(
            Paragraph::new(clip(hints, usize::from(chunks[4].width)))
                .style(Style::default().fg(Color::Gray)),
            chunks[4],
        );
    }

    fn finished(&self) -> bool {
        self.done
    }
}

fn draw_header(frame: &mut Frame, area: Rect) {
    let header = Paragraph::new(Text::styled(
        "SeleniumBase Recorder",
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    ))
    .alignment(Alignment::Center)
    .block(Block::default().borders(Borders::ALL).title("Recorder"));
    frame.render_widget(header, area);
}

/// The part of `text` that shows in a box `width` characters wide with the
/// cursor at character `col`, and the cursor's place in that part.
fn window(text: &str, col: usize, width: usize) -> (String, usize) {
    let width = width.max(1);
    let start = (col + 1).saturating_sub(width);
    (text.chars().skip(start).take(width).collect(), col - start)
}

impl RecorderApp {
    fn draw_form(&self, frame: &mut Frame, area: Rect) {
        let block = Block::default()
            .borders(Borders::ALL)
            .title("Record a test");
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let value_width = usize::from(inner.width).saturating_sub(MARK_WIDTH + LABEL_WIDTH);
        let mut lines = Vec::new();
        let mut cursor = None;
        for (row, field) in Field::ALL.into_iter().enumerate() {
            let focused = field == self.focus;
            let marker = if focused { "> " } else { "  " };
            let on = |value: bool| if value { "[x]" } else { "[ ]" };
            let line = match field {
                Field::File | Field::Url => {
                    let (label, text) = if field == Field::File {
                        ("File name:", &self.form.file)
                    } else {
                        ("Start URL:", &self.form.url)
                    };
                    let (shown, at) = window(&text.to_text(), text.col(), value_width);
                    if focused {
                        cursor = Some((row, at));
                    }
                    let mut spans = vec![Span::raw(format!("{marker}{label:<LABEL_WIDTH$}"))];
                    if shown.is_empty() && !focused {
                        spans.push(Span::styled(
                            "e.g. seleniumbase.io/demo_page",
                            Style::default().fg(Color::DarkGray),
                        ));
                    } else {
                        spans.push(Span::raw(shown));
                    }
                    Line::from(spans)
                }
                Field::Overwrite => Line::from(format!(
                    "{marker}{} Overwrite the file if it exists",
                    on(self.form.overwrite)
                )),
                Field::Browser => Line::from(format!(
                    "{marker}{:<LABEL_WIDTH$}< {} >",
                    "Browser:",
                    self.form.browser.label()
                )),
                Field::Uc => Line::from(format!(
                    "{marker}{} Stealth Mode / UC + CDP Mode",
                    on(self.form.uc)
                )),
                Field::Format => Line::from(format!(
                    "{marker}{:<LABEL_WIDTH$}< {} >",
                    "Output format:",
                    self.form.format.label()
                )),
                Field::EscEnd => Line::from(format!(
                    "{marker}{} End with SHIFT+ESC in the browser (--ee)",
                    on(self.form.esc_end)
                )),
                Field::Demo => Line::from(format!(
                    "{marker}{} Demo Mode for Run and Replay",
                    on(self.form.demo)
                )),
                Field::Buttons => {
                    let mut spans = vec![Span::raw(marker)];
                    for action in Action::ALL {
                        let style = if focused && action == self.button {
                            Style::default()
                                .bg(action.color())
                                .fg(Color::Black)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(action.color())
                        };
                        spans.push(Span::styled(format!("[ {} ]", action.label()), style));
                        spans.push(Span::raw("  "));
                    }
                    Line::from(spans)
                }
            };
            lines.push(if focused && field != Field::Buttons {
                line.style(
                    Style::default()
                        .bg(Color::Blue)
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                )
            } else {
                line
            });
        }
        frame.render_widget(Paragraph::new(lines), inner);
        if let Some((row, at)) = cursor {
            let x = inner.x + u16::try_from(MARK_WIDTH + LABEL_WIDTH + at).unwrap_or(u16::MAX);
            let y = inner.y + u16::try_from(row).unwrap_or(u16::MAX);
            frame.set_cursor_position(Position::new(
                x.min(inner.right().saturating_sub(1)),
                y.min(inner.bottom().saturating_sub(1)),
            ));
        }
    }

    fn draw_output(&self, frame: &mut Frame, area: Rect) {
        let mut title = self.output.title.clone();
        if self.output.back > 0 {
            title.push_str(" (scrolled back; PgDn goes forward)");
        }
        let block = Block::default().borders(Borders::ALL).title(title);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let width = usize::from(inner.width);
        let lines: Vec<Line> = self
            .output
            .visible(usize::from(inner.height))
            .iter()
            .map(|line| Line::from(clip(line, width)))
            .collect();
        frame.render_widget(Paragraph::new(lines), inner);
    }
}

/// `line` without the escape sequences of colours and cursor moves, and
/// without other control characters.
fn strip_ansi(line: &str) -> String {
    let mut plain = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.next() == Some('[') {
                for end in chars.by_ref() {
                    if ('@'..='~').contains(&end) {
                        break;
                    }
                }
            }
        } else if c == '\t' {
            plain.push_str("    ");
        } else if !c.is_control() {
            plain.push(c);
        }
    }
    plain
}

/// The lines of what a program printed, as text to show: of a line redrawn
/// with carriage returns only the last drawing is kept.
fn plain_lines(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(|line| strip_ansi(line.rsplit('\r').next().unwrap_or(line)))
        .collect()
}

/// Whether a captured command exited cleanly or failed.
#[derive(Clone, Copy, Eq, PartialEq)]
enum CommandOutcome {
    Passed,
    Failed,
}

/// Whether `mkrec` was asked to also write a Gherkin `.feature` file.
#[derive(Clone, Copy, Eq, PartialEq)]
enum BehaveFeature {
    Excluded,
    Included,
}

/// The status line for a captured run: its result line, else how it ended.
fn summarize(action: Action, outcome: CommandOutcome, ended: &str, lines: &[String]) -> String {
    let marker = match action {
        Action::Run => "test result:",
        Action::Replay => "Replayed ",
        Action::Record => "",
    };
    let detail = lines
        .iter()
        .rev()
        .find(|line| !marker.is_empty() && line.trim_start().starts_with(marker))
        .map_or_else(|| ended.to_owned(), |line| line.trim().to_owned());
    let status = match outcome {
        CommandOutcome::Passed => "passed",
        CommandOutcome::Failed => "failed",
    };
    format!("{} {status}: {detail}", action.label())
}

/// The files `mkrec` wrote for `file` (and the feature, when asked for),
/// found in `dir`, and the test itself with line numbers.
fn recording_report(dir: &Path, file: &str, stem: &str, behave: BehaveFeature) -> Vec<String> {
    let mut candidates = vec![
        file.to_owned(),
        format!("recordings/{stem}_rec.rs"),
        format!("recordings/{stem}_rec.json"),
    ];
    if behave == BehaveFeature::Included {
        candidates.push(format!("recordings/features/{stem}_rec.feature"));
    }
    let made: Vec<String> = candidates
        .into_iter()
        .filter(|path| dir.join(path).is_file())
        .collect();
    if made.is_empty() {
        return vec!["Nothing was recorded.".to_owned()];
    }
    let mut lines = vec!["Files:".to_owned()];
    lines.extend(made.iter().map(|path| format!("  {path}")));
    match std::fs::read_to_string(dir.join(file)) {
        Ok(text) => {
            lines.push(String::new());
            lines.push(format!("{file}:"));
            lines.extend(
                text.lines()
                    .enumerate()
                    .map(|(number, line)| format!("{:>4}  {line}", number + 1)),
            );
        }
        Err(error) => {
            tracing::debug!(%error, file, "recorded file preview unavailable");
        }
    }
    lines.truncate(OUTPUT_LIMIT);
    lines
}

/// The process `job` describes.
fn command(job: &Job) -> io::Result<Command> {
    let program = match job.program {
        Program::ThisProgram => std::env::current_exe()?,
        Program::Cargo => PathBuf::from("cargo"),
    };
    let mut command = Command::new(program);
    command.args(&job.args);
    for (name, value) in &job.env {
        command.env(name, value);
    }
    Ok(command)
}

/// What the effects of the app work on.
#[derive(Default)]
pub(crate) struct Env {
    /// Listens for Ctrl-C and SIGTERM once a recording was started. On the
    /// ordinary terminal Ctrl-C goes to this process as well as to `mkrec`,
    /// which saves the recording on it; this process must not die before
    /// `mkrec` has said so.
    signals: Option<Shutdown>,
}

impl Env {
    /// Carries out an effect and says how it ended.
    pub(crate) fn perform(&mut self, effect: Effect) -> Option<Msg> {
        Some(Msg::Finished(match effect {
            Effect::Record {
                job,
                file,
                stem,
                behave,
            } => {
                if self.signals.is_none() {
                    match Shutdown::install() {
                        Ok(signals) => self.signals = Some(signals),
                        Err(error) => {
                            tracing::warn!(%error, "failed to install Ctrl+C handler for recorder TUI")
                        }
                    }
                }
                let behave_feature = if behave {
                    BehaveFeature::Included
                } else {
                    BehaveFeature::Excluded
                };
                record(&job, &file, &stem, behave_feature)
            }
            Effect::Run { job } => capture(Action::Run, &job),
            Effect::Replay { job } => capture(Action::Replay, &job),
        }))
    }
}

/// Hands the terminal to `mkrec` and reports what it wrote.
fn record(job: &Job, file: &str, stem: &str, behave: BehaveFeature) -> Finished {
    let ran = tui_kit::suspend(|| {
        {
            let mut stdout = io::stdout().lock();
            if let Err(error) = writeln!(stdout, "$ {}\n", job.line()).and_then(|()| stdout.flush())
            {
                tracing::debug!(%error, "stdout write or flush failed");
            }
        }
        let status = command(job).and_then(|mut command| command.status());
        {
            let mut stdout = io::stdout().lock();
            let result = match &status {
                Ok(status) => writeln!(stdout, "\n[sbrs recorder] mkrec ended: {status}"),
                Err(error) => writeln!(stdout, "\n[sbrs recorder] mkrec could not start: {error}"),
            }
            .and_then(|()| writeln!(stdout, "Press Enter to go back to the recorder."))
            .and_then(|()| stdout.flush());
            if let Err(error) = result {
                tracing::debug!(%error, "stdout write or flush failed");
            }
        }
        let _ = io::stdin().lock().read_line(&mut String::new());
        status
    });
    let finished = |ok: bool, summary: String, lines: Vec<String>| Finished {
        action: Action::Record,
        ok,
        summary,
        lines,
    };
    match ran.and_then(|status| status) {
        Ok(status) if status.success() => finished(
            true,
            format!("Recorded {file}"),
            recording_report(Path::new("."), file, stem, behave),
        ),
        Ok(status) => finished(
            false,
            format!("Record failed: mkrec ended with {status}"),
            vec![
                "Its messages were printed on the terminal before this screen came back."
                    .to_owned(),
                "To see them again, run:".to_owned(),
                format!("  {}", job.line()),
            ],
        ),
        Err(error) => finished(
            false,
            format!("Record failed: {error}"),
            vec![format!("  {}", job.line())],
        ),
    }
}

/// Runs `job` with its output captured, and reports what it printed.
fn capture(action: Action, job: &Job) -> Finished {
    let output = command(job).and_then(|mut command| {
        command
            .stdin(Stdio::null())
            .env("NO_COLOR", "1")
            .env("CARGO_TERM_COLOR", "never")
            .output()
    });
    match output {
        Err(error) => Finished {
            action,
            ok: false,
            summary: format!(
                "{} failed: cannot start {}: {error}",
                action.label(),
                job.line()
            ),
            lines: Vec::new(),
        },
        Ok(output) => {
            // The results of `cargo test` come last, on the standard output;
            // the messages of `sbrs` that explain a failure, on the error.
            let (first, second) = if action == Action::Run {
                (&output.stderr, &output.stdout)
            } else {
                (&output.stdout, &output.stderr)
            };
            let mut lines = plain_lines(first);
            lines.extend(plain_lines(second));
            let skip = lines.len().saturating_sub(OUTPUT_LIMIT);
            lines.drain(..skip);
            let ok = output.status.success();
            let outcome = if ok {
                CommandOutcome::Passed
            } else {
                CommandOutcome::Failed
            };
            Finished {
                action,
                ok,
                summary: summarize(action, outcome, &ended(&output.status), &lines),
                lines,
            }
        }
    }
}

fn ended(status: &ExitStatus) -> String {
    status.to_string()
}

/// Runs the Recorder app until the user quits.
///
/// # Errors
///
/// Returns the error of the terminal.
pub fn run(start: &Start) -> io::Result<()> {
    let mut app = RecorderApp::new(start.form(), PathBuf::from("."));
    let mut env = Env::default();
    tui_kit::run(&mut app, |effect| env.perform(effect))
}

#[cfg(test)]
mod tests;
