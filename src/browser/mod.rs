//! Browser lifecycle: configuration, driver download/launch, session management,
//! and connection handling for WebDriver and CDP/UC modes.

pub use crate::base::binaries;
#[cfg(feature = "webdriver")]
pub(crate) mod binary_async;
#[cfg(feature = "webdriver")]
pub mod chrome_for_testing;
#[cfg(feature = "webdriver")]
pub mod chromium_snapshots;

pub use crate::base::config;
#[cfg(feature = "webdriver")]
pub use crate::base::devtools;
#[cfg(feature = "webdriver")]
pub(crate) mod dialogs;
#[cfg(feature = "webdriver")]
pub(crate) mod download_progress;
/// WebDriver binary download and archive extraction helpers.
#[cfg(feature = "webdriver")]
pub mod downloader;
pub use crate::base::downloads;
pub use crate::base::driver_access;
#[cfg(feature = "webdriver")]
pub mod driver_install;
pub use crate::base::driver_version;
#[cfg(feature = "webdriver")]
pub mod element;

#[cfg(feature = "webdriver")]
pub mod launcher;

pub use crate::base::options;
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
pub use crate::base::virtual_display;
