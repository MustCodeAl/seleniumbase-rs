//! `sbrs caseplans` as a terminal app (feature `tui`): the Python Case Plans
//! Generator without Tkinter.
//!
//! It lists the tests found under a folder, marks which already have a case
//! plan, creates boilerplate plans for the marked ones, opens a plan in a small
//! editor and saves it, and writes a summary of all plans to `case_summary.md`.
//! What a plan is and where it lives is in [`super::case_plans`]; this module is
//! the state machine (`CasePlans`) and its drawing.

use std::io;
use std::path::Path;

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Text};
use ratatui::widgets::{
    Block, Borders, Clear, HighlightSpacing, List, ListItem, ListState, Paragraph, Wrap,
};

use super::case_plans;
use crate::common::tui_kit::{
    DEFAULT_SIZE, HEADER_HEIGHT, Input, LIST_CHROME, Machine, TextBuffer, centered_size, clip,
    draw_hints, follow,
};

/// Rows of the screen that are not the editor's text: the header (3), the
/// borders (2), and the status and hint rows (2).
const EDITOR_CHROME: u16 = 7;

/// One test in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    id: String,
    /// Whether a case plan exists for it.
    plan: bool,
    marked: bool,
}

impl Entry {
    fn row(&self) -> String {
        format!(
            "{} {} {}",
            if self.marked { "[x]" } else { "[ ]" },
            if self.plan { "[plan]" } else { "[    ]" },
            self.id
        )
    }
}

/// How serious the message in the status row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Status {
    level: Level,
    text: String,
}

/// What to do once the plan being edited has been saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfterSave {
    /// Keep editing.
    Nothing,
    /// Go back to the list.
    Close,
    /// Leave the app.
    Quit,
}

/// A plan open in the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Editor {
    id: String,
    text: TextBuffer,
    top: usize,
    dirty: bool,
    /// Set while the app asks what to do with unsaved changes: `Close` or
    /// `Quit`, whichever the key that raised the question was for.
    asking: Option<AfterSave>,
    /// Set from the moment the save is asked for until the answer comes.
    saving: Option<AfterSave>,
}

/// What a key did to the editor that the app has to act on.
#[derive(Debug, Clone, PartialEq, Eq)]
enum EditorOutcome {
    Stay,
    Save(Effect),
    Close,
    Quit,
}

impl Editor {
    /// The text as saved: LF line ends and a newline at the end.
    fn text_to_save(&self) -> String {
        let mut text = self.text.to_text();
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text
    }

    fn save(&mut self, after: AfterSave) -> EditorOutcome {
        self.asking = None;
        self.saving = Some(after);
        EditorOutcome::Save(Effect::Save {
            id: self.id.clone(),
            text: self.text_to_save(),
        })
    }

    /// Leaves the editor, or asks first when there is something to lose.
    fn leave(&mut self, then: AfterSave) -> EditorOutcome {
        if self.dirty {
            self.asking = Some(then);
            EditorOutcome::Stay
        } else if then == AfterSave::Quit {
            EditorOutcome::Quit
        } else {
            EditorOutcome::Close
        }
    }

    /// Applies a key; `rows` is how many lines of text fit on the screen.
    fn key(&mut self, input: Input, rows: usize) -> EditorOutcome {
        if let Some(after) = self.asking {
            return match input {
                Input::Char('s' | 'S') => self.save(after),
                Input::Char('d' | 'D') if after == AfterSave::Quit => EditorOutcome::Quit,
                Input::Char('d' | 'D') => EditorOutcome::Close,
                Input::Esc => {
                    self.asking = None;
                    EditorOutcome::Stay
                }
                _ => EditorOutcome::Stay,
            };
        }
        let page = isize::try_from(rows.saturating_sub(1).max(1)).unwrap_or(1);
        match input {
            Input::Ctrl('c') => return self.leave(AfterSave::Quit),
            Input::Esc => return self.leave(AfterSave::Close),
            Input::Ctrl('s') => return self.save(AfterSave::Nothing),
            Input::Char(ch) => self.dirty |= self.text.insert(ch),
            Input::Enter => {
                self.text.newline();
                self.dirty = true;
            }
            Input::Backspace => self.dirty |= self.text.backspace(),
            Input::Delete => self.dirty |= self.text.delete(),
            Input::Left => self.text.left(),
            Input::Right => self.text.right(),
            Input::Up => self.text.vertical(-1),
            Input::Down => self.text.vertical(1),
            Input::PageUp => self.text.vertical(-page),
            Input::PageDown => self.text.vertical(page),
            Input::Home => self.text.home(),
            Input::End => self.text.end(),
            Input::Tab | Input::Ctrl(_) => {}
        }
        self.top = follow(self.top, self.text.row(), rows);
        EditorOutcome::Stay
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Screen {
    List,
    Editor(Box<Editor>),
}

/// What happens to the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Msg {
    Key(Input),
    /// Boilerplate plans were written for these tests; `kept` others had one.
    Created {
        ids: Vec<String>,
        kept: usize,
    },
    /// The plan of a test was read.
    Opened {
        id: String,
        text: String,
    },
    /// The plan of a test was saved to `path`.
    Saved {
        id: String,
        path: String,
    },
    /// The summary was written to `path`.
    SummaryWritten {
        path: String,
        customized: usize,
        boilerplate: usize,
        unfinished: usize,
    },
    /// There is no plan to summarise.
    NoPlans,
    /// The tests were listed again.
    Scanned(Vec<(String, bool)>),
    /// Something failed; the text says what.
    Failed(String),
}

impl From<Input> for Msg {
    fn from(input: Input) -> Self {
        Self::Key(input)
    }
}

/// What the app asks the outside world to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Write boilerplate plans for these tests.
    Create(Vec<String>),
    /// Read the plan of this test.
    Open(String),
    /// Save `text` as the plan of this test.
    Save { id: String, text: String },
    /// Write `case_summary.md`.
    Summarize,
    /// List the tests again.
    Rescan,
}

/// The Case Plans Generator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CasePlans {
    entries: Vec<Entry>,
    /// Where the tests were looked for, for the empty screen.
    looked_in: String,
    /// The row of the visible list the cursor is on.
    cursor: usize,
    top: usize,
    filter: String,
    filtering: bool,
    screen: Screen,
    status: Option<Status>,
    size: (u16, u16),
    done: bool,
}

impl CasePlans {
    /// An app listing `tests`, pairs of a test id and whether it has a plan.
    /// `looked_in` says where they were looked for.
    pub(crate) fn new(tests: Vec<(String, bool)>, looked_in: &str) -> Self {
        Self {
            entries: entries_of(tests, &[]),
            looked_in: looked_in.to_owned(),
            cursor: 0,
            top: 0,
            filter: String::new(),
            filtering: false,
            screen: Screen::List,
            status: None,
            size: DEFAULT_SIZE,
            done: false,
        }
    }

    /// The same app with the list narrowed to the ids that contain `filter`, as if it had been
    /// typed after `/` (the filter box itself is closed).
    pub(crate) fn with_filter(mut self, filter: &str) -> Self {
        self.filter = filter.to_owned();
        self.settle_cursor();
        self
    }

    /// The indexes of the entries the filter lets through.
    fn visible(&self) -> Vec<usize> {
        let query = self.filter.to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| query.is_empty() || entry.id.to_lowercase().contains(&query))
            .map(|(index, _)| index)
            .collect()
    }

    fn list_rows(&self) -> usize {
        usize::from(self.size.1.saturating_sub(LIST_CHROME))
    }

    fn editor_rows(&self) -> usize {
        usize::from(self.size.1.saturating_sub(EDITOR_CHROME))
    }

    fn say(&mut self, level: Level, text: impl Into<String>) {
        self.status = Some(Status {
            level,
            text: text.into(),
        });
    }

    /// Keeps the cursor inside the visible list and the window on the cursor.
    fn settle_cursor(&mut self) {
        let count = self.visible().len();
        self.cursor = self.cursor.min(count.saturating_sub(1));
        self.top = follow(self.top, self.cursor, self.list_rows());
    }

    /// Puts the cursor on row `row` of the shown list, or on its last row.
    fn go_to(&mut self, row: usize) {
        let count = self.visible().len();
        if count == 0 {
            return;
        }
        self.cursor = row.min(count - 1);
        self.top = follow(self.top, self.cursor, self.list_rows());
    }

    /// Moves one row, going round at either end.
    fn step(&mut self, direction: StepDirection) {
        let count = self.visible().len();
        if count == 0 {
            return;
        }
        self.cursor = if direction == StepDirection::Forward {
            (self.cursor + 1) % count
        } else {
            (self.cursor + count - 1) % count
        };
        self.top = follow(self.top, self.cursor, self.list_rows());
    }

    fn cursor_entry(&self) -> Option<&Entry> {
        self.visible()
            .get(self.cursor)
            .and_then(|&index| self.entries.get(index))
    }

    fn on_key(&mut self, input: Input) -> Vec<Effect> {
        if matches!(self.screen, Screen::Editor(_)) {
            return self.editor_key(input);
        }
        // In raw mode Ctrl-C is a key, not a signal; in the filter box it
        // would otherwise type a `c`.
        if input == Input::Ctrl('c') {
            self.done = true;
            return Vec::new();
        }
        if self.filtering {
            self.filter_key(input);
            return Vec::new();
        }
        self.list_key(input)
    }

    fn list_key(&mut self, input: Input) -> Vec<Effect> {
        let page = self.list_rows().saturating_sub(1).max(1);
        match input {
            Input::Char('q' | 'Q') => self.done = true,
            Input::Down | Input::Char('j') => self.step(StepDirection::Forward),
            Input::Up | Input::Char('k') => self.step(StepDirection::Backward),
            Input::PageDown => self.go_to(self.cursor.saturating_add(page)),
            Input::PageUp => self.go_to(self.cursor.saturating_sub(page)),
            Input::Home => self.go_to(0),
            Input::End => self.go_to(usize::MAX),
            Input::Char(' ') => {
                if let Some(&index) = self.visible().get(self.cursor) {
                    self.entries[index].marked ^= true;
                }
            }
            Input::Char('a') => {
                for index in self.visible() {
                    self.entries[index].marked = true;
                }
            }
            Input::Char('n') => {
                for entry in &mut self.entries {
                    entry.marked = false;
                }
            }
            Input::Char('c') => return self.create(),
            Input::Enter | Input::Char('e') => return self.open(),
            Input::Char('s') => return self.summarize(),
            Input::Char('/' | 'f') => self.filtering = true,
            Input::Char('r') => return vec![Effect::Rescan],
            _ => {}
        }
        Vec::new()
    }

    /// Asks for boilerplate plans for the marked tests, or the one under the
    /// cursor when none is marked, leaving out those that have a plan.
    fn create(&mut self) -> Vec<Effect> {
        let mut chosen: Vec<&Entry> = self.entries.iter().filter(|entry| entry.marked).collect();
        if chosen.is_empty() {
            chosen.extend(self.cursor_entry());
        }
        let nothing_listed = chosen.is_empty();
        let missing: Vec<String> = chosen
            .iter()
            .filter(|entry| !entry.plan)
            .map(|entry| entry.id.clone())
            .collect();
        if nothing_listed {
            return Vec::new();
        }
        if missing.is_empty() {
            self.say(
                Level::Warning,
                "No new Case Plans were generated: the selected tests already have Case Plans",
            );
            return Vec::new();
        }
        vec![Effect::Create(missing)]
    }

    /// Asks for the plan of the row under the cursor to be opened.
    fn open(&mut self) -> Vec<Effect> {
        match self.cursor_entry() {
            Some(entry) if entry.plan => vec![Effect::Open(entry.id.clone())],
            Some(entry) => {
                let text = format!("{} has no Case Plan yet: press c to create one", entry.id);
                self.say(Level::Warning, text);
                Vec::new()
            }
            None => Vec::new(),
        }
    }

    fn summarize(&mut self) -> Vec<Effect> {
        if self.entries.iter().any(|entry| entry.plan) {
            vec![Effect::Summarize]
        } else {
            self.say(Level::Warning, NO_PLANS);
            Vec::new()
        }
    }

    fn filter_key(&mut self, input: Input) {
        match input {
            Input::Enter => self.filtering = false,
            Input::Esc => {
                self.filtering = false;
                self.filter.clear();
            }
            Input::Backspace => {
                self.filter.pop();
            }
            Input::Char(ch) => self.filter.push(ch),
            _ => {}
        }
        self.settle_cursor();
    }

    fn editor_key(&mut self, input: Input) -> Vec<Effect> {
        let rows = self.editor_rows();
        let Screen::Editor(editor) = &mut self.screen else {
            return Vec::new();
        };
        match editor.key(input, rows) {
            EditorOutcome::Stay => Vec::new(),
            EditorOutcome::Save(effect) => vec![effect],
            EditorOutcome::Close => {
                self.screen = Screen::List;
                Vec::new()
            }
            EditorOutcome::Quit => {
                self.done = true;
                Vec::new()
            }
        }
    }

    /// A plan was saved: it is no longer modified, and what was to follow the
    /// save (closing, quitting) happens now.
    fn saved(&mut self, id: &str, path: &str) {
        for entry in &mut self.entries {
            if entry.id == id {
                entry.plan = true;
            }
        }
        self.say(Level::Info, format!("Saved {path}"));
        let after = match &mut self.screen {
            Screen::Editor(editor) if editor.id == id => {
                editor.dirty = false;
                editor.saving.take()
            }
            _ => None,
        };
        match after {
            Some(AfterSave::Close) => self.screen = Screen::List,
            Some(AfterSave::Quit) => self.done = true,
            Some(AfterSave::Nothing) | None => {}
        }
    }
}

/// What the status row says when there is no plan to summarise.
const NO_PLANS: &str = "No existing Case Plans found! Create some boilerplates first!";

/// The entries for `tests`, with the marks `earlier` entries had.
fn entries_of(tests: Vec<(String, bool)>, earlier: &[Entry]) -> Vec<Entry> {
    tests
        .into_iter()
        .map(|(id, plan)| {
            let marked = earlier.iter().any(|entry| entry.marked && entry.id == id);
            Entry { id, plan, marked }
        })
        .collect()
}

impl Machine for CasePlans {
    type Msg = Msg;
    type Effect = Effect;

    fn update(&mut self, msg: Msg) -> Vec<Effect> {
        match msg {
            Msg::Key(input) => return self.on_key(input),
            Msg::Created { ids, kept } => {
                for entry in &mut self.entries {
                    if ids.contains(&entry.id) {
                        entry.plan = true;
                    }
                }
                let text = match ids.len() {
                    0 => format!("No Case Plans were generated: {kept} already existed"),
                    1 => "1 new boilerplate Case Plan was generated".to_owned(),
                    count => format!("{count} new boilerplate Case Plans were generated"),
                };
                self.say(Level::Info, text);
            }
            Msg::Opened { id, text } => {
                self.screen = Screen::Editor(Box::new(Editor {
                    id,
                    text: TextBuffer::from_text(&text),
                    top: 0,
                    dirty: false,
                    asking: None,
                    saving: None,
                }));
                self.status = None;
            }
            Msg::Saved { id, path } => self.saved(&id, &path),
            Msg::SummaryWritten {
                path,
                customized,
                boilerplate,
                unfinished,
            } => self.say(
                Level::Info,
                format!(
                    "Summary written to {path}: {customized} customized, \
                     {boilerplate} boilerplate, {unfinished} unfinished"
                ),
            ),
            Msg::NoPlans => self.say(Level::Warning, NO_PLANS),
            Msg::Scanned(tests) => {
                self.entries = entries_of(tests, &self.entries);
                self.settle_cursor();
                let count = self.entries.len();
                let noun = if count == 1 { "test" } else { "tests" };
                self.say(Level::Info, format!("Found {count} {noun}"));
            }
            Msg::Failed(text) => {
                if let Screen::Editor(editor) = &mut self.screen {
                    editor.saving = None;
                }
                self.say(Level::Error, text);
            }
        }
        Vec::new()
    }

    fn resize(&mut self, width: u16, height: u16) {
        self.size = (width, height);
        self.settle_cursor();
        let rows = self.editor_rows();
        if let Screen::Editor(editor) = &mut self.screen {
            editor.top = follow(editor.top, editor.text.row(), rows);
        }
    }

    fn view(&self, frame: &mut Frame) {
        match &self.screen {
            Screen::List => self.view_list(frame),
            Screen::Editor(editor) => self.view_editor(frame, editor),
        }
    }

    fn finished(&self) -> bool {
        self.done
    }
}

const CONFIRM_POPUP_WIDTH: u16 = 64;
const CONFIRM_POPUP_HEIGHT: u16 = 5;

impl CasePlans {
    fn view_list(&self, frame: &mut Frame) {
        let [header_area, list_area, filter_area, status_area, hints_area] = Layout::vertical([
            Constraint::Length(HEADER_HEIGHT),
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        draw_header(frame, header_area);

        let marked = self.entries.iter().filter(|entry| entry.marked).count();
        let visible = self.visible();
        let title = if self.filter.is_empty() {
            format!("Tests: {} found, {marked} marked", self.entries.len())
        } else {
            format!(
                "Tests: {} of {} shown, {marked} marked",
                visible.len(),
                self.entries.len()
            )
        };
        let block = Block::default().borders(Borders::ALL).title(title);
        if self.entries.is_empty() {
            let text = [
                "No tests found.",
                "",
                &format!("Looked in: {}", self.looked_in),
                "Test files are the *.rs files of tests/ and examples/,",
                "or of the folder given: sbrs caseplans <folder>",
            ]
            .join("\n");
            let empty = Paragraph::new(text)
                .alignment(Alignment::Center)
                .block(block);
            frame.render_widget(empty, list_area);
        } else if visible.is_empty() {
            let none = Paragraph::new("No tests match the filter.")
                .alignment(Alignment::Center)
                .block(block);
            frame.render_widget(none, list_area);
        } else {
            let items: Vec<ListItem> = visible
                .iter()
                .skip(self.top)
                .take(self.list_rows().max(1))
                .map(|&index| ListItem::new(self.entries[index].row()))
                .collect();
            let list = List::new(items)
                .block(block)
                .highlight_symbol("> ")
                .highlight_spacing(HighlightSpacing::Always)
                .highlight_style(
                    Style::default()
                        .bg(Color::Blue)
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                );
            let mut state =
                ListState::default().with_selected(Some(self.cursor.saturating_sub(self.top)));
            frame.render_stateful_widget(list, list_area, &mut state);
        }

        let width = usize::from(filter_area.width);
        let filter_text = if self.filtering {
            format!("/{}", self.filter)
        } else if self.filter.is_empty() {
            String::new()
        } else {
            format!("filter: {}", self.filter)
        };
        frame.render_widget(
            Paragraph::new(clip(&filter_text, width)).style(Style::default().fg(Color::Yellow)),
            filter_area,
        );
        if self.filtering {
            let typed = u16::try_from(filter_text.chars().count()).unwrap_or(u16::MAX);
            let x = (filter_area.x + typed).min(filter_area.right().saturating_sub(1));
            frame.set_cursor_position(Position::new(x, filter_area.y));
        }
        self.draw_status(frame, status_area);
        let hints = if self.filtering {
            "Enter keep  Esc clear  Backspace delete"
        } else if self.entries.is_empty() {
            "q quit  r rescan"
        } else {
            "q quit  \u{2191}\u{2193} move  Space mark  c create  Enter open  s summary  / filter  r rescan"
        };
        draw_hints(frame, hints_area, hints);
    }

    fn view_editor(&self, frame: &mut Frame, editor: &Editor) {
        let [header_area, editor_area, status_area, hints_area] = Layout::vertical([
            Constraint::Length(HEADER_HEIGHT),
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        draw_header(frame, header_area);

        let title = if editor.dirty {
            format!("{} *", editor.id)
        } else {
            editor.id.clone()
        };
        let block = Block::default().borders(Borders::ALL).title(title);
        let inner = block.inner(editor_area);
        frame.render_widget(block, editor_area);
        let width = usize::from(inner.width);
        let rows = usize::from(inner.height);
        // Pan horizontally so long lines keep the cursor visible at the right edge.
        let left = editor.text.col().saturating_sub(width.saturating_sub(1));
        let lines: Vec<Line> = editor
            .text
            .lines()
            .iter()
            .skip(editor.top)
            .take(rows)
            .map(|line| Line::raw(line.chars().skip(left).take(width).collect::<String>()))
            .collect();
        frame.render_widget(Paragraph::new(lines), inner);
        self.draw_status(frame, status_area);

        if let Some(after) = editor.asking {
            draw_hints(frame, hints_area, "s save  d discard  Esc keep editing");
            let verb = if after == AfterSave::Quit {
                "quit"
            } else {
                "close"
            };
            let area = centered_size(CONFIRM_POPUP_WIDTH, CONFIRM_POPUP_HEIGHT, frame.area());
            let text = format!(
                "Save the changes to {}?\n\ns save and {verb}   d discard   Esc keep editing",
                editor.id
            );
            let popup = Paragraph::new(text)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title("Unsaved changes")
                        .border_style(Style::default().fg(Color::Yellow)),
                )
                .wrap(Wrap { trim: true });
            frame.render_widget(Clear, area);
            frame.render_widget(popup, area);
        } else {
            draw_hints(
                frame,
                hints_area,
                "Ctrl-S save  Esc back  Ctrl-C quit  \u{2191}\u{2193}\u{2190}\u{2192} Home End move",
            );
            let column = u16::try_from(editor.text.col() - left).unwrap_or(u16::MAX);
            let row =
                u16::try_from(editor.text.row().saturating_sub(editor.top)).unwrap_or(u16::MAX);
            frame.set_cursor_position(Position::new(
                (inner.x + column).min(inner.right().saturating_sub(1)),
                (inner.y + row).min(inner.bottom().saturating_sub(1)),
            ));
        }
    }

    /// The status message, in the colour of its level.
    fn draw_status(&self, frame: &mut Frame, area: Rect) {
        if let Some(status) = &self.status {
            let color = match status.level {
                Level::Info => Color::Green,
                Level::Warning => Color::Yellow,
                Level::Error => Color::Red,
            };
            frame.render_widget(
                Paragraph::new(clip(&status.text, usize::from(area.width)))
                    .style(Style::default().fg(color)),
                area,
            );
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum StepDirection {
    Forward,
    Backward,
}

fn draw_header(frame: &mut Frame, area: Rect) {
    let header = Paragraph::new(Text::styled(
        "SeleniumBase Case Plans Generator",
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    ))
    .alignment(Alignment::Center)
    .block(Block::default().borders(Borders::ALL).title("Case Plans"));
    frame.render_widget(header, area);
}

/// Carries out an effect in `base`, the folder the test ids are relative to,
/// and says what came of it. `target` is what was asked to be listed.
pub(crate) fn perform(base: &Path, target: &Path, effect: Effect) -> Option<Msg> {
    Some(match effect {
        Effect::Create(ids) => {
            let missing: Vec<String> = ids
                .iter()
                .filter(|id| !case_plans::has_plan(base, id))
                .cloned()
                .collect();
            match case_plans::create_boilerplates(base, &ids) {
                Ok(made) => Msg::Created {
                    ids: missing,
                    kept: made.kept,
                },
                Err(error) => Msg::Failed(format!("cannot create the Case Plans: {error}")),
            }
        }
        Effect::Open(id) => match case_plans::read_plan(base, &id) {
            Ok(text) => Msg::Opened { id, text },
            Err(error) => Msg::Failed(format!("cannot open the Case Plan of {id}: {error}")),
        },
        Effect::Save { id, text } => match case_plans::write_plan(base, &id, &text) {
            Ok(path) => Msg::Saved {
                path: path
                    .strip_prefix(base)
                    .unwrap_or(&path)
                    .display()
                    .to_string(),
                id,
            },
            Err(error) => Msg::Failed(format!("cannot save the Case Plan of {id}: {error}")),
        },
        Effect::Summarize => match scan(base, target).and_then(|tests| {
            let ids: Vec<String> = tests.into_iter().map(|(id, _)| id).collect();
            case_plans::write_summary(base, &ids)
        }) {
            Ok(Some((path, summary))) => Msg::SummaryWritten {
                path: path
                    .strip_prefix(base)
                    .unwrap_or(&path)
                    .display()
                    .to_string(),
                customized: summary.customized,
                boilerplate: summary.boilerplate,
                unfinished: summary.unfinished,
            },
            Ok(None) => Msg::NoPlans,
            Err(error) => Msg::Failed(format!("cannot write the summary: {error}")),
        },
        Effect::Rescan => match scan(base, target) {
            Ok(tests) => Msg::Scanned(tests),
            Err(error) => Msg::Failed(format!("cannot list the tests: {error}")),
        },
    })
}

/// Runs the Case Plans Generator over the tests under `target` (a folder or a
/// file; `.` for the project in the current folder) until the user quits. With a `filter`
/// the list starts narrowed to the test ids that contain it, as if it were typed after `/`.
///
/// # Errors
///
/// Returns the error of listing the tests or of the terminal.
pub fn run(target: &Path, filter: Option<&str>) -> io::Result<()> {
    let base = std::env::current_dir()?;
    let tests = scan(&base, target)?;
    let mut app = CasePlans::new(tests, &target.display().to_string());
    if let Some(filter) = filter {
        app = app.with_filter(filter);
    }
    crate::common::tui_kit::run(&mut app, |effect| perform(&base, target, effect))
}

/// The tests under `target` with whether each has a plan.
fn scan(base: &Path, target: &Path) -> io::Result<Vec<(String, bool)>> {
    Ok(case_plans::test_ids(base, target)?
        .into_iter()
        .map(|id| {
            let plan = case_plans::has_plan(base, &id);
            (id, plan)
        })
        .collect())
}

#[cfg(test)]
#[path = "caseplans_tui_tests.rs"]
mod tests;
