//! Test-run observer hooks and failure-evidence/reporting helpers.
//!
//! These [`observer::TestPlugin`] hooks observe test lifecycle events
//! (`test_started`, `test_failed`, `test_finished`) for failure screenshots,
//! page-source capture, and HTML/JUnit/database reporting. They are distinct
//! from browser-session plugins in `seleniumbase-rs-plugin` (re-exported as
//! `plugin_api` under feature `plugins`), which hook browser launch, connect,
//! page creation, and close.
//!
//! Cloud artifact uploaders (Amazon S3 / S3-compatible, Azure Blob Storage,
//! and Google Cloud Storage) live in the standalone
//! `seleniumbase-rs-plugin-cloud-logging` crate in `seleniumbase-rs-plugins`.

pub mod driver_manager;
pub mod observer;
pub mod page_source;
pub mod reports;
pub mod screen_shots;
