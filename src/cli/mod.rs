//! Command-line surface: `sbrs` subcommand helpers and bundled scripts.

pub mod commands;
#[cfg(feature = "cli")]
pub mod devtools;
#[cfg(feature = "cli")]
pub mod plugin_cmd;
#[cfg(feature = "cli")]
pub mod plugin_manager;
#[cfg(feature = "cli")]
pub mod plugin_scaffold;
#[cfg(feature = "cli")]
pub mod prompt;
#[cfg(feature = "cli")]
pub mod scaffold;
/// Subcommand script implementations backing `sbrs` generators, runners, and TUIs.
pub mod scripts;
