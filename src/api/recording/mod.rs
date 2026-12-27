//! Pure action-recording model, pipeline, and code generators.

mod breakpoint;
mod cdp;
pub(crate) mod command;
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
pub(crate) use rust_code::parse_drag_offset;
pub use state::RecorderEnd;
pub(crate) use state::RecorderState;
#[cfg(test)]
pub(crate) use types::SECRET_VARIABLE;
pub use types::{RecordedAction, ReplayReport, ReplayStep, UnsupportedAction, recorded_secret};
pub(crate) use types::{SECRET_PLACEHOLDER, revealed};
