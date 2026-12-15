//! Recorder Mode facade: re-exports `api::recording` alongside browser replay helpers.

mod breakpoint;
mod replay;

pub use crate::api::recording::{
    ActionRecorder, CommandError, RECORDER_JS, RECORDINGS_FOLDER, RawAction, RecordedAction,
    RecordedCommand, RecorderEnd, RecorderSession, RecordingFormat, RecordingOptions,
    RecordingTarget, ReplayReport, ReplayStep, SHIFT_ESC_JS, SavedRecording, UnsupportedAction,
    add_parent_frame_switches, process, recorded_secret, recorder_injection, to_actions,
    write_recording,
};
pub use breakpoint::recorder_breakpoint;
pub use replay::ReplayHost;
pub(crate) use replay::sealed as replay_sealed;

// Compile check. `cargo test --doc --features testing` builds the rstest test that
// `to_rstest_test` writes (`tests/golden_rust/rstest_recording.rs`, kept equal to the
// generator's output by `tests/recorder_rstest_compiles.rs`) as a user's crate would,
// and does not run it: it would start a browser.
#[cfg(all(doctest, feature = "testing"))]
#[doc = concat!(
    "```no_run,test_harness\n",
    include_str!("../../../tests/golden_rust/rstest_recording.rs"),
    "\nfn main() {}\n```"
)]
struct RstestRecordingCompiles;
