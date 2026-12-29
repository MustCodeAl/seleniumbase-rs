//! What the terminal apps (`sbrs caseplans`, `sbrs bdd`) share: the
//! key presses they understand, the message pump that drives a state machine,
//! and the terminal itself.
//!
//! An app is a [`Machine`]: a message goes in, the state changes, and a list of
//! **effects** (read this file, run these scenarios) comes out. The machine
//! never touches the file system or the terminal, so what it does is tested
//! with plain values; [`run`] is the thin shell that reads keys, draws the
//! state and performs the effects.

use std::collections::VecDeque;
use std::io::{self, Stdout, stdout};
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::cursor::Show;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::widgets::Paragraph;
use ratatui::{Frame, Terminal};

#[path = "tui_text_buffer.rs"]
mod text_buffer;
pub(crate) use text_buffer::TextBuffer;

/// The screen size assumed until the terminal reports its dimensions.
pub(crate) const DEFAULT_SIZE: (u16, u16) = (80, 24);

/// Rows of a standard list screen taken by chrome (header, borders, filter/status/hint rows).
pub(crate) const LIST_CHROME: u16 = 8;

/// Row height of the bordered title bar shared by terminal apps.
pub(crate) const HEADER_HEIGHT: u16 = 3;

/// A key press, reduced to what the apps react to.
///
/// In raw mode Ctrl-C is a key, not a signal, so it is an [`Input`] like the
/// others: every app treats it as quit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Input {
    /// A character, typed with or without Shift.
    Char(char),
    /// A character with Ctrl held, in lower case.
    Ctrl(char),
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Esc,
    Backspace,
    Delete,
    Tab,
}

impl Input {
    /// The input for a key event, or `None` for a key the apps ignore. Only
    /// presses count: a terminal that reports releases and repeats would
    /// otherwise type every character twice.
    pub(crate) fn from_key(key: KeyEvent) -> Option<Self> {
        if key.kind != KeyEventKind::Press {
            return None;
        }
        Some(match key.code {
            KeyCode::Char(c) if key.modifiers.contains(KeyModifiers::CONTROL) => {
                Self::Ctrl(c.to_ascii_lowercase())
            }
            KeyCode::Char(c) => Self::Char(c),
            KeyCode::Up => Self::Up,
            KeyCode::Down => Self::Down,
            KeyCode::Left => Self::Left,
            KeyCode::Right => Self::Right,
            KeyCode::Home => Self::Home,
            KeyCode::End => Self::End,
            KeyCode::PageUp => Self::PageUp,
            KeyCode::PageDown => Self::PageDown,
            KeyCode::Enter => Self::Enter,
            KeyCode::Esc => Self::Esc,
            KeyCode::Backspace => Self::Backspace,
            KeyCode::Delete => Self::Delete,
            KeyCode::Tab => Self::Tab,
            _ => return None,
        })
    }
}

/// A terminal app as a state machine.
pub(crate) trait Machine {
    /// What can happen to the app: a key, or the result of an effect.
    type Msg: From<Input>;
    /// What the app asks the outside world to do.
    type Effect;

    /// Applies `msg` and returns the effects it asks for.
    fn update(&mut self, msg: Self::Msg) -> Vec<Self::Effect>;
    /// Tells the app how big its screen is, at the start and when it changes.
    fn resize(&mut self, width: u16, height: u16);
    /// Draws the state.
    fn view(&self, frame: &mut Frame);
    /// Whether the app has been told to quit.
    fn finished(&self) -> bool;
}

/// Applies `msg`, performs the effects it asks for, and feeds the results back
/// in, until nothing is left to do or the app is finished.
///
/// `before_effects` is called with the state after each message that asks for
/// effects, before they run: that is when to redraw, so that a long effect
/// (running scenarios) shows what it is doing instead of a stale screen.
pub(crate) fn settle<M: Machine>(
    machine: &mut M,
    msg: M::Msg,
    perform: &mut impl FnMut(M::Effect) -> Option<M::Msg>,
    mut before_effects: impl FnMut(&M),
) {
    let mut queue = VecDeque::from([msg]);
    while let Some(msg) = queue.pop_front() {
        let effects = machine.update(msg);
        if machine.finished() {
            return;
        }
        if effects.is_empty() {
            continue;
        }
        before_effects(machine);
        for effect in effects {
            if let Some(next) = perform(effect) {
                queue.push_back(next);
            }
        }
    }
}

/// The terminal in the alternate screen and raw mode. Dropping it puts the
/// terminal back, also when the app fails or panics.
struct Screen {
    terminal: Terminal<CrosstermBackend<Stdout>>,
}

impl Screen {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut out = stdout();
        if let Err(error) = execute!(out, EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(error);
        }
        match Terminal::new(CrosstermBackend::new(out)) {
            Ok(terminal) => Ok(Self { terminal }),
            Err(error) => {
                let _ = disable_raw_mode();
                let _ = execute!(stdout(), LeaveAlternateScreen);
                Err(error)
            }
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // Nothing can be done about a terminal that will not be restored.
        let _ = disable_raw_mode();
        let _ = execute!(self.terminal.backend_mut(), LeaveAlternateScreen);
        let _ = self.terminal.show_cursor();
    }
}

/// Runs `machine` full screen until it is finished, performing its effects
/// with `perform`.
///
/// # Errors
///
/// Returns the error of setting up or drawing on the terminal, or of reading a
/// key.
pub(crate) fn run<M: Machine>(
    machine: &mut M,
    mut perform: impl FnMut(M::Effect) -> Option<M::Msg>,
) -> io::Result<()> {
    let mut screen = Screen::enter()?;
    let size = screen.terminal.size()?;
    machine.resize(size.width, size.height);
    loop {
        screen.terminal.draw(|frame| machine.view(frame))?;
        if machine.finished() {
            return Ok(());
        }
        match event::read()? {
            Event::Key(key) => {
                let Some(input) = Input::from_key(key) else {
                    continue;
                };
                let mut drawn = Ok(());
                settle(machine, input.into(), &mut perform, |state| {
                    if drawn.is_ok() {
                        drawn = screen.terminal.draw(|frame| state.view(frame)).map(|_| ());
                    }
                });
                drawn?;
                // The terminal was left and entered again (`suspend`): what it
                // shows is not what was drawn last, so start from a new terminal
                // that knows nothing of it and draw every cell again.
                if REPAINT.swap(false, Ordering::Relaxed) {
                    screen.terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
                }
            }
            Event::Resize(width, height) => machine.resize(width, height),
            _ => {}
        }
    }
}

/// Whether the terminal was left and entered again while [`run`] was drawing,
/// so that the next draw has to paint every cell.
static REPAINT: AtomicBool = AtomicBool::new(false);

/// Gives the terminal back for as long as `work` takes: the alternate screen
/// and raw mode are left, `work` runs on the ordinary terminal (it can print,
/// read a line and start a program that owns the terminal), and the app comes
/// back. [`run`] then draws the whole screen again.
///
/// Call it only from the function that performs an app's effects.
///
/// # Errors
///
/// Returns the error of leaving or entering the full-screen terminal. When
/// leaving it fails, `work` does not run.
pub(crate) fn suspend<T>(work: impl FnOnce() -> T) -> io::Result<T> {
    disable_raw_mode()?;
    execute!(stdout(), LeaveAlternateScreen, Show)?;
    let result = work();
    execute!(stdout(), EnterAlternateScreen)?;
    enable_raw_mode()?;
    REPAINT.store(true, Ordering::Relaxed);
    Ok(result)
}

/// How serious a status-row message is across terminal apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusLevel {
    Info,
    Warning,
    Error,
}

/// A status-row message paired with its severity level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StatusMessage {
    pub(crate) level: StatusLevel,
    pub(crate) text: String,
}

/// Cursor movement direction within a scrollable list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepDirection {
    Forward,
    Backward,
}

/// Records a status message into `slot`.
pub(crate) fn say(slot: &mut Option<StatusMessage>, level: StatusLevel, text: impl Into<String>) {
    *slot = Some(StatusMessage {
        level,
        text: text.into(),
    });
}

/// Draws a status message, if set, in the color for its severity level.
pub(crate) fn draw_status(frame: &mut Frame, area: Rect, status: Option<&StatusMessage>) {
    if let Some(status) = status {
        let color = match status.level {
            StatusLevel::Info => Color::Green,
            StatusLevel::Warning => Color::Yellow,
            StatusLevel::Error => Color::Red,
        };
        frame.render_widget(
            Paragraph::new(clip(&status.text, usize::from(area.width)))
                .style(Style::default().fg(color)),
            area,
        );
    }
}

/// Moves `cursor` by one row in a list of `count` items, wrapping at either end,
/// and updates `top` so `cursor` stays inside the visible `rows`-tall window.
pub(crate) fn step_cursor(
    cursor: &mut usize,
    top: &mut usize,
    count: usize,
    rows: usize,
    direction: StepDirection,
) {
    if count == 0 {
        return;
    }
    *cursor = match direction {
        StepDirection::Forward => (*cursor + 1) % count,
        StepDirection::Backward => (*cursor + count - 1) % count,
    };
    *top = follow(*top, *cursor, rows);
}

/// The first row to show, in a window of `rows` rows over a list, so that the
/// row `cursor` is visible. The window stays where it is while the cursor
/// moves inside it.
pub(crate) fn follow(top: usize, cursor: usize, rows: usize) -> usize {
    if rows == 0 {
        0
    } else if cursor < top {
        cursor
    } else if cursor >= top + rows {
        cursor + 1 - rows
    } else {
        top
    }
}

/// A rectangle of `width` by `height` characters in the middle of `area`, or
/// as much of that as `area` has room for.
pub(crate) fn centered_size(width: u16, height: u16, area: Rect) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

/// The rows of `text` that fit in `rows` rows of `width` columns, cut at the
/// width: a plain stand-in for wrapping that keeps the layout predictable.
pub(crate) fn clip(text: &str, width: usize) -> String {
    text.chars().take(width).collect()
}

/// Draws a single clipped hint line in muted gray across `area`.
pub(crate) fn draw_hints(frame: &mut Frame, area: Rect, hints: &str) {
    frame.render_widget(
        Paragraph::new(clip(hints, usize::from(area.width)))
            .style(Style::default().fg(Color::Gray)),
        area,
    );
}

/// Draws `machine` on a screen of `width` by `height` characters and returns
/// the text on it: one line per row, without the spaces that end a row.
#[cfg(test)]
pub(crate) fn render<M: Machine>(machine: &M, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(width, height))
        .expect("a test terminal can be made");
    terminal
        .draw(|frame| machine.view(frame))
        .expect("drawing on a test terminal cannot fail");
    snapshot(terminal.backend().buffer())
}

/// Draws `machine` on a screen of `width` by `height` characters and returns
/// where the cursor is, or `None` if the app left it hidden.
#[cfg(test)]
pub(crate) fn render_cursor<M: Machine>(
    machine: &M,
    width: u16,
    height: u16,
) -> Option<(u16, u16)> {
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(width, height))
        .expect("a test terminal can be made");
    terminal
        .draw(|frame| machine.view(frame))
        .expect("drawing on a test terminal cannot fail");
    let backend = terminal.backend();
    backend.cursor_visible().then(|| {
        let at = backend.cursor_position();
        (at.x, at.y)
    })
}

/// `text` centered inside a bordered frame `width` columns wide; when the
/// remaining space is odd, ratatui places the extra column on the left.
#[cfg(test)]
pub(crate) fn centered_in_frame(text: &str, width: usize) -> String {
    format!(
        "{}{text}",
        " ".repeat((width - 2 - text.chars().count()).div_ceil(2))
    )
}

/// A bordered block `width` columns wide, with `title` in its top edge and
/// `rows` padded inside.
#[cfg(test)]
pub(crate) fn framed_box(title: &str, rows: &[&str], width: usize) -> Vec<String> {
    let mut block = vec![format!(
        "┌{title}{}┐",
        "─".repeat(width - 2 - title.chars().count())
    )];
    block.extend(rows.iter().map(|row| format!("│{row:<0$}│", width - 2)));
    block.push(format!("└{}┘", "─".repeat(width - 2)));
    block
}

/// The text of a buffer, one line per row, without the spaces that end a row.
#[cfg(test)]
pub(crate) fn snapshot(buffer: &ratatui::buffer::Buffer) -> String {
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode, modifiers: KeyModifiers) -> Option<Input> {
        Input::from_key(KeyEvent::new(code, modifiers))
    }

    #[test]
    fn keys_become_inputs_and_ctrl_chords_are_told_apart_from_text() {
        assert_eq!(
            press(KeyCode::Char('a'), KeyModifiers::NONE),
            Some(Input::Char('a'))
        );
        assert_eq!(
            press(KeyCode::Char('A'), KeyModifiers::SHIFT),
            Some(Input::Char('A'))
        );
        assert_eq!(
            press(KeyCode::Char('c'), KeyModifiers::CONTROL),
            Some(Input::Ctrl('c'))
        );
        assert_eq!(
            press(KeyCode::Char('S'), KeyModifiers::CONTROL),
            Some(Input::Ctrl('s'))
        );
        assert_eq!(press(KeyCode::Down, KeyModifiers::NONE), Some(Input::Down));
        assert_eq!(press(KeyCode::Esc, KeyModifiers::NONE), Some(Input::Esc));
        assert_eq!(press(KeyCode::F(5), KeyModifiers::NONE), None);
    }

    #[test]
    fn only_presses_count_not_releases() {
        let mut release = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE);
        release.kind = KeyEventKind::Release;

        assert_eq!(Input::from_key(release), None);
    }

    #[test]
    fn the_window_follows_the_cursor_and_stays_put_while_it_is_inside() {
        // Ten rows visible.
        assert_eq!(follow(0, 3, 10), 0);
        assert_eq!(follow(0, 9, 10), 0);
        assert_eq!(follow(0, 10, 10), 1, "one past the bottom scrolls one row");
        assert_eq!(follow(5, 14, 10), 5);
        assert_eq!(follow(5, 4, 10), 4, "above the top scrolls up to it");
        assert_eq!(follow(5, 40, 10), 31);
        assert_eq!(follow(7, 7, 0), 0, "no room, no scroll");
    }

    #[test]
    fn a_centered_rectangle_is_in_the_middle_and_never_bigger_than_the_area() {
        let area = Rect::new(10, 5, 100, 40);

        assert_eq!(centered_size(50, 20, area), Rect::new(35, 15, 50, 20));
        assert_eq!(centered_size(500, 90, area), area);
    }

    #[test]
    fn clipping_cuts_at_the_width_in_characters() {
        assert_eq!(clip("abcdef", 3), "abc");
        assert_eq!(clip("ab", 3), "ab");
        assert_eq!(clip("h\u{e9}llo", 2), "h\u{e9}");
    }

    /// A counter that asks for a doubling and quits at 8.
    #[derive(Default)]
    struct Doubler {
        value: u32,
        done: bool,
    }

    enum Msg {
        Key(Input),
        Doubled(u32),
    }

    impl From<Input> for Msg {
        fn from(input: Input) -> Self {
            Self::Key(input)
        }
    }

    impl Machine for Doubler {
        type Msg = Msg;
        type Effect = u32;

        fn update(&mut self, msg: Msg) -> Vec<u32> {
            match msg {
                Msg::Key(Input::Char('1')) => {
                    self.value = 1;
                    vec![self.value]
                }
                Msg::Key(_) => Vec::new(),
                Msg::Doubled(value) => {
                    self.value = value;
                    self.done = value >= 8;
                    vec![value]
                }
            }
        }

        fn resize(&mut self, _: u16, _: u16) {}

        fn view(&self, _: &mut Frame) {}

        fn finished(&self) -> bool {
            self.done
        }
    }

    #[test]
    fn the_results_of_effects_are_fed_back_until_the_app_is_done() {
        let mut machine = Doubler::default();
        let mut performed = Vec::new();
        let mut redraws = 0;

        settle(
            &mut machine,
            Msg::Key(Input::Char('1')),
            &mut |effect| {
                performed.push(effect);
                Some(Msg::Doubled(effect * 2))
            },
            |_| redraws += 1,
        );

        // 1 is performed first; its result 2 is fed back, then 4, then 8, which
        // finishes the app before its effect runs.
        assert_eq!(performed, [1, 2, 4]);
        assert_eq!(machine.value, 8);
        assert!(machine.finished());
        assert_eq!(
            redraws, 3,
            "the screen is redrawn before each batch of effects"
        );
    }

    #[test]
    fn a_message_with_no_effects_changes_state_and_nothing_else() {
        let mut machine = Doubler::default();
        let mut performed = 0;

        settle(
            &mut machine,
            Msg::Key(Input::Char('x')),
            &mut |_| {
                performed += 1;
                None
            },
            |_| panic!("nothing to redraw for"),
        );

        assert_eq!(performed, 0);
        assert_eq!(machine.value, 0);
    }

    #[test]
    fn an_effect_with_no_result_ends_the_chain() {
        let mut machine = Doubler::default();

        settle(
            &mut machine,
            Msg::Key(Input::Char('1')),
            &mut |_| None,
            |_| {},
        );

        assert_eq!(machine.value, 1);
        assert!(!machine.finished());
    }

    #[test]
    fn a_snapshot_is_the_text_of_the_buffer_row_by_row() {
        let mut buffer = ratatui::buffer::Buffer::empty(Rect::new(0, 0, 6, 3));
        buffer.set_string(0, 0, "ab", ratatui::style::Style::default());
        buffer.set_string(2, 2, "cd", ratatui::style::Style::default());

        assert_eq!(snapshot(&buffer), "ab\n\n  cd");
    }
}
