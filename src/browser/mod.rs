//! Browser lifecycle: configuration, driver download/launch, session management,
//! and connection handling for WebDriver and CDP/UC modes.

pub mod binaries;
#[cfg(feature = "webdriver")]
pub mod chrome_for_testing;
#[cfg(feature = "webdriver")]
pub mod chromium_snapshots;

pub mod config;
#[cfg(feature = "webdriver")]
pub mod devtools;
#[cfg(feature = "webdriver")]
pub(crate) mod dialogs;
#[cfg(feature = "webdriver")]
pub(crate) mod download_progress;
#[cfg(feature = "webdriver")]
pub mod downloader;
pub mod downloads;
pub mod driver_access;
#[cfg(feature = "webdriver")]
pub mod driver_install;
#[cfg(feature = "webdriver")]
pub mod driver_version;
#[cfg(feature = "webdriver")]
pub mod element;
pub(crate) mod kind;

#[cfg(feature = "webdriver")]
pub mod launcher;

pub mod options;
pub(crate) mod password_prompts;
#[cfg(all(feature = "webdriver", feature = "plugins"))]
mod plugin_hooks;
#[cfg(feature = "webdriver")]
mod proxy_auth;
#[cfg(feature = "webdriver")]
pub mod reuse;
#[cfg(feature = "webdriver")]
pub(crate) mod shadow_find;

#[cfg(feature = "webdriver")]
pub mod session;
pub mod virtual_display;
