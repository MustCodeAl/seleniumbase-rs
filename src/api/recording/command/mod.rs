//! The recorded command: what one recorded action does, as a type.
//!
//! [`RecordedCommand`] has one variant for every action the recorder knows.
//! Each variant holds the arguments of its `BaseCase` call as typed fields (a
//! selector, a URL, a number of pixels, ...), so a generator or the replay
//! matches on the variant and cannot read the wrong argument. The code
//! generators, the Gherkin writers and the replay all work on this type.
//!
//! A recording is saved and loaded as `name`, `target` and `value`, the form
//! the page script and Python's recorder use ([`RecordedCommand::from_parts`]
//! reads it and [`RecordedCommand::parts`] writes it). That is the only place
//! where an action is told from its name.

mod model;
mod parse;
mod parts;
#[cfg(test)]
mod tests;

pub use model::{CommandError, RecordedCommand};
pub(crate) use parts::{ALIASES, CALLABLE_NAMES};
