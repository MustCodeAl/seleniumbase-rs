//! The prompt of `BaseCase::recorder_breakpoint`:
//! the loop that waits for a person to answer while the browser is watched.
//!
//! The loop knows nothing about a browser. It is given a way to read a line
//! and a way to look at the browser once per tick, so a test can drive it
//! with scripted input and no terminal.

use std::io::{self, Write};
use std::time::Duration;

use crate::common::color::{Color, Style, palette};

/// How often the browser is looked at while the prompt waits.
pub(crate) const WATCH_TICK: Duration = Duration::from_millis(500);

/// How a breakpoint ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BreakpointExit {
    /// The person typed `c` or `continue`.
    Continue,
    /// The person typed `q` or `quit`.
    Quit,
    /// There is no more input (nextest's null input, CI, Ctrl-D): the test
    /// goes on, so a breakpoint left in a test never hangs a run.
    InputClosed,
    /// The watch found no browser window left.
    WindowsGone,
}

/// What a typed line asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Answer {
    Continue,
    Quit,
    Again,
}

fn answer(line: &str) -> Answer {
    match line.trim().to_ascii_lowercase().as_str() {
        "c" | "continue" => Answer::Continue,
        "q" | "quit" => Answer::Quit,
        _ => Answer::Again,
    }
}

/// Formats the colored or plain CLI prompt instructing the operator to type `c` and press Enter.
pub(crate) fn prompt_text(message: &str, color: bool) -> String {
    if !color {
        return format!(
            "\n[RECORDER BREAKPOINT]: {message}\nPerform your manual actions in the browser now.\n\
             Type 'c' and press [ENTER] to continue execution: "
        );
    }
    let border = palette::DIM.paint_ansi("│");
    let top_corner = palette::DIM.paint_ansi("╭─");
    let bot_corner = palette::DIM.paint_ansi("╰─");
    let dot = palette::ERROR.paint_ansi("●");
    let label = palette::BANNER_LABEL.paint_ansi("[RECORDER BREAKPOINT]");
    let rule = palette::DIM.paint_ansi("──────────────────────────────");
    let prompt_tag = Style::PLAIN
        .fg(Color::Magenta)
        .bold()
        .paint_ansi("sbrs-rec");
    let sep = palette::DIM.paint_ansi("·");
    let key_c = palette::SUCCESS.paint_ansi("'c'");
    let key_enter = palette::KEYWORD.paint_ansi("[ENTER]");
    let key_q = palette::WARNING.paint_ansi("'q'");
    let caret = palette::BANNER_LABEL.paint_ansi("›");
    let styled_message = highlight_breakpoint_message(message);
    let hint = palette::DIM.paint_ansi("Perform your manual actions in the browser now.");
    format!(
        "\n{top_corner} {dot} {label} {rule}\n\
         {border} {styled_message}\n\
         {border} {hint}\n\
         {bot_corner} {prompt_tag} {sep} Type {key_c} + {key_enter} to continue ({key_q} to quit) {caret} "
    )
}

fn highlight_breakpoint_message(message: &str) -> String {
    let mut rendered = message.to_owned();
    for (needle, style) in [
        ("\"c\"", palette::SUCCESS),
        ("'c'", palette::SUCCESS),
        ("[Enter]", palette::KEYWORD),
        ("[ENTER]", palette::KEYWORD),
        ("\"q\"", palette::WARNING),
        ("'q'", palette::WARNING),
    ] {
        if rendered.contains(needle) {
            rendered = rendered.replace(needle, &style.paint_ansi(needle));
        }
    }
    rendered
}

/// Asks, and waits for the answer, looking at the browser every `interval`.
///
/// `read_line` starts reading one line (`None` is the end of the input). The
/// pending read is polled again after each tick, never dropped, so no line is
/// lost to an abandoned reader. `tick` looks at the browser and says whether
/// the watch is over because no window is left.
///
/// A line that is neither `c` nor `q` asks again.
///
/// # Errors
///
/// Returns the error of writing the prompt.
pub(crate) async fn run_prompt<R, F>(
    message: &str,
    out: &mut dyn Write,
    mut read_line: R,
    mut tick: impl AsyncFnMut() -> bool,
    interval: Duration,
    color: bool,
) -> io::Result<BreakpointExit>
where
    R: FnMut() -> F,
    F: Future<Output = io::Result<Option<String>>>,
{
    let ask = |out: &mut dyn Write| -> io::Result<()> {
        out.write_all(prompt_text(message, color).as_bytes())?;
        out.flush()
    };
    ask(out)?;
    let mut pending = Box::pin(read_line());
    let poll_timer = tokio::time::sleep(interval);
    tokio::pin!(poll_timer);
    loop {
        tokio::select! {
            line = &mut pending => match line {
                Ok(Some(text)) => match answer(&text) {
                    Answer::Continue => return Ok(BreakpointExit::Continue),
                    Answer::Quit => return Ok(BreakpointExit::Quit),
                    Answer::Again => {
                        ask(out)?;
                        pending = Box::pin(read_line());
                    }
                },
                Ok(None) | Err(_) => {
                    let notice = palette::DIM.paint("input closed: continuing", color);
                    writeln!(out, "{notice}")?;
                    return Ok(BreakpointExit::InputClosed);
                }
            },
            () = &mut poll_timer => {
                if tick().await {
                    return Ok(BreakpointExit::WindowsGone);
                }
                poll_timer.as_mut().reset(tokio::time::Instant::now() + interval);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::api::recording::breakpoint::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    use tokio::sync::Notify;

    /// A reader that answers with `lines`, each after `ticks_per_line` timer ticks, then ends.
    fn lines(
        lines: &[&str],
        tick_gate: Arc<Notify>,
        ticks_per_line: usize,
    ) -> impl FnMut() -> std::pin::Pin<Box<dyn Future<Output = io::Result<Option<String>>> + Send>> + use<>
    {
        let queue = Arc::new(Mutex::new(
            lines
                .iter()
                .map(|line| (*line).to_owned())
                .collect::<VecDeque<_>>(),
        ));
        move || {
            let next = queue.lock().expect("acquire mutex lock").pop_front();
            let tick_gate = Arc::clone(&tick_gate);
            Box::pin(async move {
                for _ in 0..ticks_per_line {
                    tick_gate.notified().await;
                }
                Ok(next)
            })
        }
    }

    async fn run(
        input: &[&str],
        ticks_until_over: Option<usize>,
    ) -> (BreakpointExit, String, usize) {
        let mut out = Vec::new();
        let mut ticks = 0;
        let tick_gate = Arc::new(Notify::new());
        let exit = run_prompt(
            "look here",
            &mut out,
            lines(input, Arc::clone(&tick_gate), 3),
            async || {
                ticks += 1;
                if ticks_until_over.is_some_and(|limit| ticks >= limit) {
                    return true;
                }
                tick_gate.notify_one();
                false
            },
            Duration::from_millis(10),
            false,
        )
        .await
        .expect("run prompt should succeed");
        (exit, String::from_utf8(out).expect("decode UTF-8"), ticks)
    }

    #[tokio::test]
    async fn the_label_is_coloured_only_when_asked() {
        let plain = prompt_text("look", false);
        assert!(
            plain.starts_with("\n[RECORDER BREAKPOINT]: look\nPerform your manual actions"),
            "{plain:?}"
        );
        assert!(!plain.contains('\x1b'), "{plain:?}");
        let coloured = prompt_text("look", true);
        assert!(coloured.contains('\x1b'), "{coloured:?}");
        assert!(
            coloured.contains("\x1b[36;1m[RECORDER BREAKPOINT]\x1b[0m"),
            "{coloured:?}"
        );
        let stripped = crate::common::color::strip_ansi(&coloured);
        assert!(stripped.contains("● [RECORDER BREAKPOINT]"), "{stripped:?}");
        assert!(stripped.contains("look"), "{stripped:?}");
        assert!(
            stripped.contains("sbrs-rec · Type 'c' + [ENTER] to continue ('q' to quit) › "),
            "{stripped:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn c_continues_and_the_prompt_names_the_message() {
        let (exit, said, ticks) = run(&["c"], None).await;
        assert_eq!(exit, BreakpointExit::Continue);
        assert!(said.contains("[RECORDER BREAKPOINT]: look here"), "{said}");
        assert!(
            said.contains("Type 'c' and press [ENTER] to continue execution: "),
            "{said}"
        );
        assert!(
            ticks >= 1,
            "the browser was watched while the prompt waited"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn other_text_asks_again_and_then_c_continues() {
        let (exit, said, _) = run(&["x", "what", "C"], None).await;
        assert_eq!(exit, BreakpointExit::Continue);
        assert_eq!(said.matches("[RECORDER BREAKPOINT]").count(), 3, "{said}");
    }

    #[tokio::test(start_paused = true)]
    async fn q_quits() {
        assert_eq!(run(&["quit"], None).await.0, BreakpointExit::Quit);
        assert_eq!(run(&["Q"], None).await.0, BreakpointExit::Quit);
    }

    #[tokio::test(start_paused = true)]
    async fn the_end_of_the_input_continues_and_says_so() {
        let (exit, said, _) = run(&[], None).await;
        assert_eq!(exit, BreakpointExit::InputClosed);
        assert!(said.ends_with("input closed: continuing\n"), "{said}");
    }

    #[tokio::test(start_paused = true)]
    async fn no_window_left_ends_the_wait() {
        let (exit, _, ticks) = run(&["c"], Some(2)).await;
        assert_eq!(exit, BreakpointExit::WindowsGone);
        assert_eq!(ticks, 2);
    }
}
