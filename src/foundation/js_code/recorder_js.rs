//! The script that records what happens in a page.

/// The Recorder Mode page script (`src/js_code/recorder.js`).
///
/// This was a smaller script of its own (`window.recordedActions`); since
/// Recorder Mode is the Python recorder it returns that one. It records what
/// a person does as `[kind, a, b, time]` actions in sessionStorage
/// `recorded_actions` (`RawAction`).
/// It is written as the body of a function, the form WebDriver's Execute
/// Script takes.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::js_code::recorder_js::RECORDER_JS;
///
/// assert!(RECORDER_JS.contains("recorded_actions"));
/// ```
pub const RECORDER_JS: &str = concat!(
    "if (window.self !== window.top) return;\n",
    "if (document.__sbRecorderRan === true) return;\n",
    "document.__sbRecorderRan = true;\n\n",
    include_str!("best_selector.js"),
    "\n",
    include_str!("recorder.js"),
);

/// The script that ends a recording made with `mkrec --ee`: it sets
/// `document.sb_esc_end` to `"yes"` when SHIFT+ESC is pressed.
pub const SHIFT_ESC_JS: &str = include_str!("shift_esc.js");
