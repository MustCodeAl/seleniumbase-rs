//! Interactive Ratatui `sbdb` debugger (`sbrs record` / `--sbdb`).
//!
//! Renders a responsive split-pane layout inside the alternate screen via
//! `tui_kit`: on wide terminals (`width >= 96`) Source and Console stack on the
//! left (55%) beside a full-height Live Inspector on the right (45%); on narrow
//! terminals (`width < 96`) the three panes stack vertically so nothing clips.

use std::io;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

use crate::common::color::sanitize;
use crate::common::debug_prompt::{PromptOutcome, RustSpanKind, rust_line_spans};

use crate::common::tui_kit::{Input, Machine};

/// Sanitizes untrusted text for single-line UI fields (header, titles, URL) so
/// control sequences and embedded line breaks cannot corrupt the layout.
fn sanitize_inline(raw: &str) -> String {
    sanitize(raw)
        .chars()
        .map(|c| match c {
            '\n' | '\r' | '\t' => ' ',
            other => other,
        })
        .collect()
}

/// Minimum terminal width for the side-by-side split-pane layout.
const SPLIT_MIN_WIDTH: u16 = 96;

/// Maximum number of lines retained in the console scrollback buffer.
const MAX_LOG_LINES: usize = 300;

/// Default page-scroll step before the terminal reports its viewport height.
const DEFAULT_PAGE_STEP: usize = 8;

const DEFAULT_VIEWPORT: (u16, u16) = (100, 30);
const PAGE_STEP_DIVISOR: u16 = 3;
const HEADER_HEIGHT: u16 = 4;
const BODY_MIN_HEIGHT: u16 = 8;
const PROMPT_HEIGHT: u16 = 3;

/// Which scrollable pane currently receives keyboard scroll navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FocusPane {
    Console,
    Inspector,
}

impl FocusPane {
    const fn toggle(self) -> Self {
        match self {
            Self::Console => Self::Inspector,
            Self::Inspector => Self::Console,
        }
    }
}

/// Messages handled by [`DebugTui`].
#[derive(Debug, Clone)]
pub(crate) enum DebugMsg {
    Key(Input),
    Output(String),
    Inspector { title: String, body: String },
    PageSummary { url: String, title: String },
}

impl From<Input> for DebugMsg {
    fn from(key: Input) -> Self {
        Self::Key(key)
    }
}

/// Side effects requested by [`DebugTui`] for the live browser page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DebugEffect {
    RunCommand(String),
    RefreshPage,
}

/// Structured output currently displayed in the Live Inspector pane.
#[derive(Debug, Clone)]
struct InspectorContent {
    title: String,
    lines: Vec<String>,
    is_error: bool,
    is_table: bool,
}

/// Full-screen interactive debugger state machine.
#[derive(Debug)]
pub(crate) struct DebugTui {
    title: String,
    test_id: String,
    message: String,
    source_lines: Vec<(usize, String, bool)>,
    url: String,
    page_title: String,
    input: String,
    log: Vec<String>,
    inspector: Option<InspectorContent>,
    pending_command: Option<String>,
    focus: FocusPane,
    console_scroll_back: usize,
    inspector_scroll: u16,
    viewport: (u16, u16),
    outcome: Option<PromptOutcome>,
}

impl DebugTui {
    /// Creates a debugger TUI pre-populated with context lines and header text.
    #[must_use]
    pub(crate) fn new(
        title: impl Into<String>,
        test_id: impl Into<String>,
        message: impl Into<String>,
        source_lines: Vec<(usize, String, bool)>,
        url: impl Into<String>,
        page_title: impl Into<String>,
    ) -> Self {
        let source_lines = source_lines
            .into_iter()
            .map(|(num, line, active)| (num, sanitize_inline(&line), active))
            .collect();
        Self {
            title: sanitize_inline(&title.into()),
            test_id: sanitize_inline(&test_id.into()),
            message: sanitize_inline(&message.into()),
            source_lines,
            url: sanitize_inline(&url.into()),
            page_title: sanitize_inline(&page_title.into()),
            input: String::new(),
            log: vec![String::from(
                "Commands: c continue | find <css> | cookies | storage | html [css] | js <expr> | u url | s screenshot | q quit",
            )],
            inspector: None,
            pending_command: None,
            focus: FocusPane::Console,
            console_scroll_back: 0,
            inspector_scroll: 0,
            viewport: DEFAULT_VIEWPORT,
            outcome: None,
        }
    }

    /// Outcome once the user leaves the debugger.
    #[must_use]
    pub(crate) fn outcome(&self) -> PromptOutcome {
        self.outcome.unwrap_or(PromptOutcome::Continue)
    }

    /// Currently focused scrollable pane (`Console` or `Inspector`).
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn focus(&self) -> FocusPane {
        self.focus
    }

    fn page_step(&self) -> usize {
        usize::from(self.viewport.1 / PAGE_STEP_DIVISOR).max(DEFAULT_PAGE_STEP)
    }

    fn max_inspector_scroll(&self) -> u16 {
        let count = self
            .inspector
            .as_ref()
            .map_or(0, |content| content.lines.len().saturating_sub(1));
        u16::try_from(count).unwrap_or(u16::MAX)
    }

    fn scroll_focused(&mut self, delta: isize) {
        match self.focus {
            FocusPane::Console => {
                // Console scrolls upward (increasing offset from bottom) when delta < 0.
                let max_back = self.log.len().saturating_sub(1);
                let next = if delta < 0 {
                    self.console_scroll_back
                        .saturating_add(delta.unsigned_abs())
                } else {
                    self.console_scroll_back
                        .saturating_sub(delta.unsigned_abs())
                };
                self.console_scroll_back = next.min(max_back);
            }
            FocusPane::Inspector => {
                let max_scroll = self.max_inspector_scroll();
                let step = u16::try_from(delta.unsigned_abs()).unwrap_or(u16::MAX);
                self.inspector_scroll = if delta < 0 {
                    self.inspector_scroll.saturating_sub(step)
                } else {
                    self.inspector_scroll.saturating_add(step).min(max_scroll)
                };
            }
        }
    }

    fn push_log(&mut self, text: impl Into<String>) {
        let safe = sanitize(&text.into());
        for line in safe.lines() {
            self.log.push(line.replace('\t', "    "));
        }
        if self.log.len() > MAX_LOG_LINES {
            let drain = self.log.len() - MAX_LOG_LINES;
            self.log.drain(0..drain);
        }
        self.console_scroll_back = 0;
    }

    fn set_inspector(&mut self, title: String, body: String) {
        let title = sanitize_inline(&title);
        let body = sanitize(&body);
        let is_error = body.starts_with("error:") || body.starts_with("selector error:");
        let is_table = body.contains('┌') && body.contains('│') && body.contains('└');
        let mut lines: Vec<String> = body
            .lines()
            .map(|line| line.replace('\t', "    "))
            .collect();
        if lines.is_empty() {
            lines.push(String::from("(empty result)"));
        }
        let count = lines.len();
        let unit = if count == 1 { "line" } else { "lines" };
        let summary_title = title.clone();
        self.inspector = Some(InspectorContent {
            title,
            lines,
            is_error,
            is_table,
        });
        self.inspector_scroll = 0;
        self.push_log(format!("  inspector: {summary_title} ({count} {unit})"));
    }

    fn render_header(&self, frame: &mut Frame, area: Rect) {
        let is_post_mortem = self.title.eq_ignore_ascii_case("POST MORTEM");
        let badge_style = if is_post_mortem {
            Style::default()
                .fg(Color::White)
                .bg(Color::Red)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        };

        let mut top_spans = vec![
            Span::styled(format!(" {} ", self.title), badge_style),
            Span::raw(" "),
            Span::styled(
                &self.test_id,
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
        ];
        if !self.message.is_empty() {
            top_spans.push(Span::styled(": ", Style::default().fg(Color::DarkGray)));
            top_spans.push(Span::styled(
                &self.message,
                Style::default().fg(Color::Gray),
            ));
        }

        let url_text = if self.url.is_empty() {
            "(unavailable)"
        } else {
            self.url.as_str()
        };
        let url_style = if self.url.is_empty() {
            Style::default().fg(Color::DarkGray)
        } else {
            Style::default().fg(Color::Cyan)
        };
        let mut url_spans = vec![
            Span::styled(
                " URL: ",
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(url_text, url_style),
        ];
        if !self.page_title.is_empty() {
            url_spans.push(Span::styled("  |  ", Style::default().fg(Color::DarkGray)));
            url_spans.push(Span::styled(
                &self.page_title,
                Style::default().fg(Color::Gray),
            ));
        }

        let header = Paragraph::new(vec![Line::from(top_spans), Line::from(url_spans)]).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::DarkGray)),
        );
        frame.render_widget(header, area);
    }

    fn render_source(&self, frame: &mut Frame, area: Rect) {
        let inner_height = usize::from(area.height.saturating_sub(2));
        let lines: Vec<Line> = if self.source_lines.is_empty() {
            vec![Line::styled(
                "  (no source location attached)",
                Style::default().fg(Color::DarkGray),
            )]
        } else {
            visible_source_window(&self.source_lines, inner_height)
                .iter()
                .map(|(num, text, active)| {
                    let mut spans = Vec::new();
                    if *active {
                        spans.push(Span::styled(
                            format!("{num:>4} -> "),
                            Style::default()
                                .fg(Color::Yellow)
                                .add_modifier(Modifier::BOLD),
                        ));
                    } else {
                        spans.push(Span::styled(
                            format!("{num:>4}    "),
                            Style::default().fg(Color::DarkGray),
                        ));
                    }
                    spans.extend(rust_styled_spans(text, *active));
                    Line::from(spans)
                })
                .collect()
        };

        let code = Paragraph::new(lines).block(
            Block::default()
                .title(" Source ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::DarkGray)),
        );
        frame.render_widget(code, area);
    }

    fn render_console(&self, frame: &mut Frame, area: Rect) {
        let focused = self.focus == FocusPane::Console;
        let inner_height = usize::from(area.height.saturating_sub(2));
        let len = self.log.len();
        let show_pending =
            self.pending_command.is_some() && self.console_scroll_back == 0 && inner_height > 0;
        let visible_log_rows = if show_pending {
            inner_height.saturating_sub(1)
        } else {
            inner_height
        };
        let max_offset = len.saturating_sub(visible_log_rows);
        let offset = self.console_scroll_back.min(max_offset);
        let end = len.saturating_sub(offset);
        let start = end.saturating_sub(visible_log_rows);

        let mut log_lines: Vec<Line> = self
            .log
            .get(start..end)
            .unwrap_or_default()
            .iter()
            .map(|line| {
                let style = if line.starts_with("> ") {
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD)
                } else if line.starts_with("error:") || line.starts_with("selector error:") {
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
                } else if line.starts_with("  inspector:") {
                    Style::default().fg(Color::DarkGray)
                } else {
                    Style::default().fg(Color::White)
                };
                Line::styled(line.as_str(), style)
            })
            .collect();

        if show_pending && let Some(pending) = &self.pending_command {
            log_lines.push(Line::styled(
                format!("  running: {pending}..."),
                Style::default().fg(Color::Yellow),
            ));
        }

        let title = match (focused, offset > 0) {
            (true, true) => format!(" Console Output [FOCUSED] (+{offset} up) "),
            (true, false) => String::from(" Console Output [FOCUSED] "),
            (false, true) => format!(" Console Output (+{offset} up) "),
            (false, false) => String::from(" Console Output "),
        };
        let border_color = if focused {
            Color::Cyan
        } else {
            Color::DarkGray
        };

        let output = Paragraph::new(log_lines).wrap(Wrap { trim: false }).block(
            Block::default()
                .title(title)
                .borders(Borders::ALL)
                .border_style(Style::default().fg(border_color)),
        );
        frame.render_widget(output, area);
    }

    fn render_inspector(&self, frame: &mut Frame, area: Rect) {
        let focused = self.focus == FocusPane::Inspector;
        let focus_tag = if focused { " [FOCUSED]" } else { "" };

        if let Some(pending) = &self.pending_command
            && self.inspector.is_none()
        {
            let loading = Paragraph::new(vec![Line::styled(
                format!("  Running `{pending}`..."),
                Style::default().fg(Color::Yellow),
            )])
            .block(
                Block::default()
                    .title(format!(" Inspector{focus_tag} "))
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(if focused {
                        Color::Cyan
                    } else {
                        Color::DarkGray
                    })),
            );
            frame.render_widget(loading, area);
            return;
        }

        let Some(content) = &self.inspector else {
            let empty_lines = vec![
                Line::styled(
                    "  No inspection output yet.",
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                ),
                Line::raw(""),
                Line::styled(
                    "  Run a command below to inspect the live page:",
                    Style::default().fg(Color::Gray),
                ),
                Line::styled(
                    "    find <css>   match elements as a table",
                    Style::default().fg(Color::DarkGray),
                ),
                Line::styled(
                    "    cookies      list JS-visible cookies",
                    Style::default().fg(Color::DarkGray),
                ),
                Line::styled(
                    "    storage      list localStorage & sessionStorage",
                    Style::default().fg(Color::DarkGray),
                ),
                Line::styled(
                    "    html [css]   inspect element or page HTML",
                    Style::default().fg(Color::DarkGray),
                ),
                Line::styled(
                    "    js <expr>    evaluate JavaScript expression",
                    Style::default().fg(Color::DarkGray),
                ),
            ];
            let border_color = if focused {
                Color::Cyan
            } else {
                Color::DarkGray
            };
            let empty = Paragraph::new(empty_lines)
                .wrap(Wrap { trim: false })
                .block(
                    Block::default()
                        .title(format!(" Inspector{focus_tag} "))
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(border_color)),
                );
            frame.render_widget(empty, area);
            return;
        };

        let scroll_tag = if self.inspector_scroll > 0 {
            format!(" (line {})", usize::from(self.inspector_scroll) + 1)
        } else {
            String::new()
        };
        let running_tag = if self.pending_command.is_some() {
            " (running...)"
        } else {
            ""
        };
        let title = format!(
            " Inspector: {}{focus_tag}{scroll_tag}{running_tag} ",
            content.title
        );
        let border_color = if content.is_error {
            Color::Red
        } else if focused {
            Color::Cyan
        } else {
            Color::DarkGray
        };

        let header_line_idx = content
            .lines
            .iter()
            .position(|line| line.starts_with('┌'))
            .map(|idx| idx + 1);

        let lines: Vec<Line> = content
            .lines
            .iter()
            .enumerate()
            .map(|(idx, line)| {
                let is_header = header_line_idx == Some(idx);
                inspector_styled_line(line, is_header, content.is_error)
            })
            .collect();

        let block = Block::default()
            .title(title)
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color));
        let widget = Paragraph::new(lines)
            .scroll((self.inspector_scroll, 0))
            .block(block);
        let widget = if content.is_table {
            widget
        } else {
            widget.wrap(Wrap { trim: false })
        };
        frame.render_widget(widget, area);
    }

    fn render_prompt(&self, frame: &mut Frame, area: Rect) {
        const PREFIX: &str = "(sbdb) ";
        let prompt = Paragraph::new(Line::from(vec![
            Span::styled(
                PREFIX,
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(&self.input, Style::default().fg(Color::White)),
        ]))
        .block(
            Block::default()
                .title(" Tab: focus | Up/Down/PgUp/PgDn: scroll | c: continue | q: quit ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::DarkGray)),
        );
        frame.render_widget(prompt, area);

        if area.width > 2 && area.height > 2 {
            let input_chars = u16::try_from(self.input.chars().count()).unwrap_or(u16::MAX);
            let prefix_chars = u16::try_from(PREFIX.len()).unwrap_or(u16::MAX);
            let cursor_x = area
                .x
                .saturating_add(1)
                .saturating_add(prefix_chars)
                .saturating_add(input_chars)
                .min(area.right().saturating_sub(2));
            let cursor_y = area.y.saturating_add(1);
            frame.set_cursor_position(Position::new(cursor_x, cursor_y));
        }
    }
}

/// Slices `lines` to a window of `height` rows centered around the active line.
fn visible_source_window(
    lines: &[(usize, String, bool)],
    height: usize,
) -> &[(usize, String, bool)] {
    if height == 0 || lines.len() <= height {
        return lines;
    }
    let active_idx = lines.iter().position(|(_, _, active)| *active).unwrap_or(0);
    let mut start = active_idx.saturating_sub(height / 2);
    if start + height > lines.len() {
        start = lines.len() - height;
    }
    &lines[start..start + height]
}

/// Colors one line of Rust source using the shared debugger lexer.
fn rust_styled_spans(text: &str, active: bool) -> Vec<Span<'_>> {
    rust_line_spans(text)
        .into_iter()
        .map(|(kind, slice)| {
            let mut style = match kind {
                RustSpanKind::Keyword => Style::default().fg(Color::LightBlue),
                RustSpanKind::Str => Style::default().fg(Color::Green),
                RustSpanKind::Comment => Style::default().fg(Color::DarkGray),
                RustSpanKind::Number => Style::default().fg(Color::Magenta),
                RustSpanKind::Macro => Style::default().fg(Color::Cyan),
                RustSpanKind::Plain => {
                    if active {
                        Style::default().fg(Color::White)
                    } else {
                        Style::default().fg(Color::Gray)
                    }
                }
            };
            if active {
                style = style.add_modifier(Modifier::BOLD);
            }
            Span::styled(slice, style)
        })
        .collect()
}

/// Styles one line of Inspector content (table borders, table headers, errors, or plain text).
fn inspector_styled_line(line: &str, is_table_header: bool, is_error: bool) -> Line<'_> {
    if is_error {
        return Line::styled(
            line,
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        );
    }
    if line.starts_with('┌') || line.starts_with('├') || line.starts_with('└') {
        return Line::styled(line, Style::default().fg(Color::DarkGray));
    }
    if line.starts_with('│') {
        let text_style = if is_table_header {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };
        let border_style = Style::default().fg(Color::DarkGray);
        let mut spans = Vec::new();
        for (idx, segment) in line.split('│').enumerate() {
            if idx > 0 {
                spans.push(Span::styled("│", border_style));
            }
            if !segment.is_empty() {
                spans.push(Span::styled(segment, text_style));
            }
        }
        return Line::from(spans);
    }
    Line::styled(line, Style::default().fg(Color::White))
}

impl Machine for DebugTui {
    type Msg = DebugMsg;
    type Effect = DebugEffect;

    fn update(&mut self, msg: Self::Msg) -> Vec<Self::Effect> {
        match msg {
            DebugMsg::Output(text) => {
                self.pending_command = None;
                self.push_log(text);
                Vec::new()
            }
            DebugMsg::Inspector { title, body } => {
                self.pending_command = None;
                self.set_inspector(title, body);
                Vec::new()
            }
            DebugMsg::PageSummary { url, title } => {
                self.url = sanitize_inline(&url);
                self.page_title = sanitize_inline(&title);
                Vec::new()
            }
            DebugMsg::Key(input) => match input {
                Input::Ctrl('c') | Input::Esc => {
                    self.outcome = Some(PromptOutcome::Quit);
                    Vec::new()
                }
                Input::Tab => {
                    self.focus = self.focus.toggle();
                    Vec::new()
                }
                Input::Up => {
                    self.scroll_focused(-1);
                    Vec::new()
                }
                Input::Down => {
                    self.scroll_focused(1);
                    Vec::new()
                }
                Input::PageUp => {
                    let step = isize::try_from(self.page_step()).unwrap_or(isize::MAX);
                    self.scroll_focused(-step);
                    Vec::new()
                }
                Input::PageDown => {
                    let step = isize::try_from(self.page_step()).unwrap_or(isize::MAX);
                    self.scroll_focused(step);
                    Vec::new()
                }
                Input::Backspace => {
                    self.input.pop();
                    Vec::new()
                }
                Input::Enter => {
                    let cmd = self.input.trim().to_owned();
                    self.input.clear();
                    match cmd.as_str() {
                        "" => Vec::new(),
                        "c" | "continue" => {
                            self.outcome = Some(PromptOutcome::Continue);
                            Vec::new()
                        }
                        "q" | "quit" => {
                            self.outcome = Some(PromptOutcome::Quit);
                            Vec::new()
                        }
                        "r" | "retry" => {
                            self.outcome = Some(PromptOutcome::Retry);
                            Vec::new()
                        }
                        "u" | "url" => {
                            self.pending_command = Some(cmd.clone());
                            self.push_log(format!("> {cmd}"));
                            vec![DebugEffect::RefreshPage, DebugEffect::RunCommand(cmd)]
                        }
                        _ => {
                            self.pending_command = Some(cmd.clone());
                            self.push_log(format!("> {cmd}"));
                            vec![DebugEffect::RunCommand(cmd)]
                        }
                    }
                }
                Input::Char(ch) if !ch.is_control() => {
                    self.input.push(ch);
                    Vec::new()
                }
                _ => Vec::new(),
            },
        }
    }

    fn resize(&mut self, width: u16, height: u16) {
        self.viewport = (width, height);
    }

    fn view(&self, frame: &mut Frame) {
        let area = frame.area();
        let outer = Layout::vertical([
            Constraint::Length(HEADER_HEIGHT),
            Constraint::Min(BODY_MIN_HEIGHT),
            Constraint::Length(PROMPT_HEIGHT),
        ])
        .split(area);

        self.render_header(frame, outer[0]);

        if area.width >= SPLIT_MIN_WIDTH {
            let columns =
                Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)])
                    .split(outer[1]);
            let left = Layout::vertical([Constraint::Percentage(45), Constraint::Percentage(55)])
                .split(columns[0]);
            self.render_source(frame, left[0]);
            self.render_console(frame, left[1]);
            self.render_inspector(frame, columns[1]);
        } else {
            let stacked = Layout::vertical([
                Constraint::Percentage(30),
                Constraint::Percentage(35),
                Constraint::Percentage(35),
            ])
            .split(outer[1]);
            self.render_source(frame, stacked[0]);
            self.render_console(frame, stacked[1]);
            self.render_inspector(frame, stacked[2]);
        }

        self.render_prompt(frame, outer[2]);
    }

    fn finished(&self) -> bool {
        self.outcome.is_some()
    }
}

/// Runs [`DebugTui`] in the terminal with `perform` executing page commands cleanly.
///
/// # Errors
///
/// Returns `io::Error` if terminal initialization fails.
pub(crate) fn run_debug_tui(
    machine: &mut DebugTui,
    perform: impl FnMut(DebugEffect) -> Option<DebugMsg>,
) -> io::Result<PromptOutcome> {
    crate::common::tui_kit::run(machine, perform)?;
    Ok(machine.outcome())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::tui_kit::render;

    fn sample_tui() -> DebugTui {
        DebugTui::new(
            "BREAKPOINT",
            "login.rs",
            "Inspect form state",
            vec![
                (10, String::from("let sel = \"#ok\";"), false),
                (11, String::from("sb.click(\"#ok\").await?;"), true),
            ],
            "https://example.test/login",
            "Login",
        )
    }

    #[test]
    fn continue_and_quit_commands_resolve_outcome() {
        let mut tui = sample_tui();
        tui.update(DebugMsg::Key(Input::Char('c')));
        tui.update(DebugMsg::Key(Input::Enter));
        assert!(tui.finished());
        assert_eq!(tui.outcome(), PromptOutcome::Continue);

        let mut quit_tui = sample_tui();
        quit_tui.update(DebugMsg::Key(Input::Esc));
        assert!(quit_tui.finished());
        assert_eq!(quit_tui.outcome(), PromptOutcome::Quit);
    }

    #[test]
    fn render_draws_cleanly() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        let tui = DebugTui::new(
            "RECORDER BREAKPOINT",
            "login.rs",
            "Inspect page",
            vec![(12, String::from("sb.open(url).await?;"), true)],
            "https://example.test",
            "Example",
        );
        let backend = TestBackend::new(90, 26);
        let mut terminal = Terminal::new(backend).expect("construct instance");
        terminal.draw(|f| tui.view(f)).expect("draw should succeed");
    }

    #[test]
    fn wide_terminal_renders_side_by_side_split_pane_layout() {
        let mut tui = sample_tui();
        tui.resize(120, 32);
        let text = render(&tui, 120, 32);

        // On wide terminals (>= 96), Source and Inspector start on the exact same row.
        let same_row = text
            .lines()
            .any(|line| line.contains("Source") && line.contains("Inspector"));
        assert!(
            same_row,
            "expected Source and Inspector side-by-side:\n{text}"
        );
        assert!(text.contains("(sbdb)"), "{text}");
        assert!(text.contains("No inspection output yet."), "{text}");
    }

    #[test]
    fn narrow_terminal_falls_back_to_stacked_vertical_layout() {
        let mut tui = sample_tui();
        tui.resize(80, 28);
        let text = render(&tui, 80, 28);

        let source_row = text
            .lines()
            .position(|l| l.contains("Source"))
            .expect("matching element position should exist");
        let console_row = text
            .lines()
            .position(|l| l.contains("Console Output"))
            .expect("matching element position should exist");
        let inspector_row = text
            .lines()
            .position(|l| l.contains("Inspector"))
            .expect("matching element position should exist");
        assert!(
            source_row < console_row && console_row < inspector_row,
            "expected stacked Source < Console < Inspector:\n{text}"
        );
    }

    #[test]
    fn tab_cycles_focus_and_scrolls_only_focused_pane() {
        let mut tui = sample_tui();
        tui.resize(120, 28);
        for idx in 1..=25 {
            tui.update(DebugMsg::Output(format!("log line {idx}")));
        }
        let body = (1..=25)
            .map(|idx| format!("inspector row {idx}"))
            .collect::<Vec<_>>()
            .join("\n");
        tui.update(DebugMsg::Inspector {
            title: String::from("find .row"),
            body,
        });

        assert_eq!(tui.focus(), FocusPane::Console);
        tui.update(DebugMsg::Key(Input::Up));
        tui.update(DebugMsg::Key(Input::PageUp));
        assert!(tui.console_scroll_back > 0);
        assert_eq!(tui.inspector_scroll, 0);

        let console_focused = render(&tui, 120, 28);
        assert!(
            console_focused.contains("Console Output [FOCUSED]"),
            "{console_focused}"
        );

        // Switch focus to Inspector and scroll it down.
        tui.update(DebugMsg::Key(Input::Tab));
        assert_eq!(tui.focus(), FocusPane::Inspector);
        let saved_console_scroll = tui.console_scroll_back;
        tui.update(DebugMsg::Key(Input::Down));
        tui.update(DebugMsg::Key(Input::PageDown));
        assert!(tui.inspector_scroll > 0);
        assert_eq!(tui.console_scroll_back, saved_console_scroll);

        let inspector_focused = render(&tui, 120, 28);
        assert!(
            inspector_focused.contains("Inspector: find .row [FOCUSED]"),
            "{inspector_focused}"
        );

        // PageUp returns Inspector to the top; second Tab returns focus to Console.
        tui.update(DebugMsg::Key(Input::PageUp));
        tui.update(DebugMsg::Key(Input::Up));
        assert_eq!(tui.inspector_scroll, 0);
        tui.update(DebugMsg::Key(Input::Tab));
        assert_eq!(tui.focus(), FocusPane::Console);
    }

    #[test]
    fn inspector_updates_render_tables_and_error_states() {
        let mut tui = sample_tui();
        let table = [
            "Cookies (1 visible to JS; HttpOnly cookies omitted)",
            "┌──────┬───────┐",
            "│ Name │ Value │",
            "├──────┼───────┤",
            "│ sid  │ xyz   │",
            "└──────┴───────┘",
        ]
        .join("\n");
        tui.update(DebugMsg::Inspector {
            title: String::from("cookies"),
            body: table,
        });

        let shown = render(&tui, 120, 28);
        assert!(shown.contains("Inspector: cookies"), "{shown}");
        assert!(shown.contains("┌──────┬───────┐"), "{shown}");
        assert!(shown.contains("sid"), "{shown}");
        assert!(shown.contains("inspector: cookies"), "{shown}");

        tui.update(DebugMsg::Inspector {
            title: String::from("find ["),
            body: String::from("selector error: invalid selector"),
        });
        let err_view = render(&tui, 120, 28);
        assert!(err_view.contains("Inspector: find ["), "{err_view}");
        assert!(
            err_view.contains("selector error: invalid selector"),
            "{err_view}"
        );
    }

    #[test]
    fn source_pane_highlights_rust_keywords_and_strings() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        let tui = sample_tui();
        let mut terminal = Terminal::new(TestBackend::new(120, 28)).expect("construct instance");
        terminal.draw(|f| tui.view(f)).expect("draw should succeed");
        let buf = terminal.backend().buffer();

        let mut saw_keyword_blue = false;
        let mut saw_string_green = false;
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                let cell = &buf[(x, y)];
                if cell.fg == Color::LightBlue {
                    saw_keyword_blue = true;
                }
                if cell.fg == Color::Green {
                    saw_string_green = true;
                }
            }
        }
        assert!(
            saw_keyword_blue,
            "expected Rust keywords highlighted in LightBlue"
        );
        assert!(
            saw_string_green,
            "expected Rust string literals highlighted in Green"
        );
    }

    #[test]
    fn tui_sanitizes_hostile_escapes_in_header_console_and_inspector() {
        let mut tui = DebugTui::new(
            "BREAKPOINT\x1b[31m",
            "test\x07.rs",
            "msg\nline2\x1b[2J",
            vec![(1, String::from("let x = \"\x1b[2J\";"), true)],
            "https://example.test/\x1b]0;owned\x07",
            "Title\x1b[31m\nInjected",
        );
        tui.update(DebugMsg::PageSummary {
            url: String::from("https://x.test/\x1b[2J"),
            title: String::from("T\x1b]0;pwned\x07"),
        });
        tui.update(DebugMsg::Output(String::from("out\x1b[31m\x07")));
        tui.update(DebugMsg::Inspector {
            title: String::from("find \x1b[2J"),
            body: String::from("body\x1b]0;owned\x07"),
        });

        let screen = render(&tui, 120, 28);
        assert!(
            !screen.contains('\x1b') && !screen.contains('\x07'),
            "rendered screen must not contain raw control sequences: {screen:?}"
        );
        assert!(screen.contains('\u{fffd}'), "{screen:?}");
    }

    #[test]
    fn loading_indicator_stays_visible_when_console_is_full() {
        let mut tui = sample_tui();
        tui.resize(120, 24);
        for idx in 1..=30 {
            tui.update(DebugMsg::Output(format!("line {idx}")));
        }
        tui.update(DebugMsg::Inspector {
            title: String::from("cookies"),
            body: String::from("  No cookies."),
        });
        for ch in "find .btn".chars() {
            tui.update(DebugMsg::Key(Input::Char(ch)));
        }
        let effects = tui.update(DebugMsg::Key(Input::Enter));
        assert_eq!(
            effects,
            vec![DebugEffect::RunCommand(String::from("find .btn"))]
        );

        let screen = render(&tui, 120, 24);
        assert!(
            screen.contains("running: find .btn..."),
            "loading line must not clip off the bottom of a full console:\n{screen}"
        );
        assert!(
            screen.contains("(running...)"),
            "inspector title should also indicate running state:\n{screen}"
        );
    }
}
