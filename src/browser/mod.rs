//! Browser lifecycle: configuration, driver download/launch, session management,
//! and connection handling for WebDriver and CDP/UC modes.

pub mod binaries;
pub mod chrome_for_testing;
pub mod chromium_snapshots;

pub mod config;
pub mod devtools;
pub(crate) mod dialogs;
pub(crate) mod download_progress;
pub mod downloader;
pub mod downloads;
pub mod driver_access;
pub mod driver_install;
pub mod driver_version;
pub mod element;
pub(crate) mod kind;

pub mod launcher;

pub mod options;
pub(crate) mod password_prompts;
#[cfg(feature = "plugins")]
mod plugin_hooks;
mod proxy_auth;
pub mod reuse;
pub(crate) mod shadow_find;

pub mod session;
pub mod virtual_display;
