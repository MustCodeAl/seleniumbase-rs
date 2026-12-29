//! The settings a launch is asked for, kept in layers, and the one rule that turns them into
//! the options a launch reads.
//!
//! `LaunchOptionsBuilder` writes the settings of the caller into
//! one [`Layer`]. `LaunchOptionsBuilder::browser_config` fills a second
//! with what a [`BrowserConfig`](crate::BrowserConfig) says, and a fingerprint implies a third.
//! The layers are merged when the options are built, by one rule that does not depend on the
//! order of the calls:
//!
//! > A value set on the builder wins; else the value of the `BrowserConfig`; else the
//! > fingerprint's; else the default.
//!
//! The lists of values (arguments, extensions, preferences, features) are added together, the
//! config's first and the builder's after it, so the builder's arguments come last and Chrome
//! keeps them. A switch the builder turns on or off is decided by the builder.

mod assemble;
mod state;

pub(super) use assemble::AssembledOptions;
pub(super) use state::{Layer, Layers, ProxySpec, SwitchState};
#[cfg(test)]
pub(super) use state::{ProxyValidation, parse_proxy};
