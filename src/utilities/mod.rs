//! Larger helpers beside the two engines: retry, Selenium Grid, Selenium IDE
//! files, and the Python importers.

/// Pure-Rust test script converter and `BaseCase` / `sb_cdp` / DevTools Replay code generator.
pub use seleniumbase_rs_converter as converter;

pub mod grid_server;
#[cfg(feature = "cli")]
pub mod importer;
#[cfg(feature = "cli")]
pub mod python_importer;
pub mod retry;
pub mod selenium_grid;
/// Selenium IDE `.side` project parser and Rust test code generator.
#[cfg(feature = "cli")]
pub mod selenium_ide;
