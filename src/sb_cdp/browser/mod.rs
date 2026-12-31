//! The [`Browser`]: a Chrome process, its tabs, and browser-wide settings.

mod lifecycle;
mod state;
#[cfg(test)]
mod tests;

pub use state::{Browser, NewTabInterception};
