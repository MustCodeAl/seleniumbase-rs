//! Code generators for `seleniumbase-rs` (`BaseCase`, `sb_cdp`) and Chrome DevTools Replay JSON.

pub mod basecase;
pub mod cdp;
pub mod common;
pub mod replay;
mod replay_parse;

pub use basecase::{BasecaseStatements, basecase_program, basecase_statements};
pub use cdp::{CdpStatements, cdp_program, cdp_statements};
pub use common::{Entry, ProgramOptions, SecretNote, is_cdp_key, selenium_key};
pub use replay::{ReplayOptions, ReplayRecording, Viewport, from_replay, to_replay};
