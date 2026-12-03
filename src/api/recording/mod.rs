//! Pure action-recording model, pipeline, and code generators.

mod breakpoint;
mod cdp;
pub mod command;
mod extras;
mod generate;
mod model;
mod output;
mod process;
mod raw;
mod rust_code;
mod state;
#[cfg(test)]
mod tests;
mod types;

pub use crate::js_code::recorder_js::{RECORDER_JS, SHIFT_ESC_JS};
pub(crate) use breakpoint::{BreakpointExit, WATCH_TICK, run_prompt};
pub use command::{CommandError, RecordedCommand};
pub(crate) use extras::{extra_raw_actions, origin_of, recordable};
pub use generate::to_actions;
pub use model::{ActionRecorder, RecorderSession, recorder_injection};
pub use output::{
    RECORDINGS_FOLDER, RecordingFormat, RecordingOptions, RecordingTarget, SavedRecording,
    write_recording,
};
pub use process::{add_parent_frame_switches, process};
pub use raw::RawAction;
pub use state::RecorderEnd;
pub(crate) use state::RecorderState;
pub(crate) use types::revealed;
pub use types::{
    RSTEST_PRELUDE, RecordedAction, ReplayReport, ReplayStep, SECRET_PLACEHOLDER, SECRET_VARIABLE,
    UnsupportedAction, recorded_secret,
};
