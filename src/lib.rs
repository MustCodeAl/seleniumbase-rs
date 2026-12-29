//! # SeleniumBaseRust
//!
//! Async browser automation and end-to-end testing in Rust, tracking Python
//! SeleniumBase 4.60.4.
//!
//! `seleniumbase-rs` ships two engines in one crate:
//!
//! - **Pure CDP** ([`sb_cdp`], always available): drives Chromium directly over
//!   a DevTools WebSocket with no `chromedriver` binary and no HTTP hop. Disable
//!   default features (`default-features = false`) or depend on
//!   `seleniumbase-rs-cdp` when you only need Pure CDP.
//! - **WebDriver `BaseCase`** (`BaseCase` under feature `webdriver`, enabled by
//!   default): mirrors Python SeleniumBase's `BaseCase` API across Chrome, Edge,
//!   Firefox, and Safari, plus undetected-Chrome (`DriverMode::Uc`) and CDP
//!   attachment (`activate_cdp_mode`).
//!
//! ## Pure CDP quick start
//!
//! ```no_run
//! use seleniumbase_rs::prelude::*;
//! use seleniumbase_rs::sb_cdp::LaunchOptions;
//!
//! #[tokio::main]
//! async fn main() -> Result<()> {
//!     run_cdp_test(LaunchOptions::default(), async |page| {
//!         page.goto("https://example.com").await?;
//!         page.expect().to_have_title("Example Domain").await
//!     })
//!     .await
//! }
//! ```
//!
//! ## WebDriver `BaseCase` quick start
//!
//! ```no_run
//! # #[cfg(feature = "webdriver")]
//! # mod quick_start {
//! use seleniumbase_rs::{BaseCase, BrowserConfig, DriverMode};
//!
//! #[tokio::main]
//! async fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let config = BrowserConfig::builder().mode(DriverMode::Uc).build()?;
//!     let mut sb = BaseCase::new(config).await?;
//!     sb.open("https://example.com").await?;
//!     sb.assert_title("Example Domain").await?;
//!     sb.quit().await?;
//!     Ok(())
//! }
//! # }
//! ```
//!
//! ## Cargo feature flags
//!
//! Optional subsystems stay off by default so downstream builds only compile
//! what they enable:
//!
//! - `webdriver` *(default)*: `BaseCase`, `BrowserSession`, `thirtyfour`, and
//!   driver installers.
//! - `testing` and `bdd`: `rstest` (`sb` / `sb_cdp`) and Gherkin (`rstest-bdd`)
//!   test fixtures.
//! - `test-util`: offline scripted mock browsers (`sb_cdp::Browser::new_mocked`)
//!   for fast unit tests without launching Chromium.
//! - `mcp-server` and `mcp-client`: embedded `rmcp` MCP servers (`cdp`,
//!   `sb`, `dev`) and client over stdio or streamable HTTP.
//! - `visual`, `pdf`, `allure`, `turso`, `gui`, `tui`, `plugins`, and
//!   `profiling`: opt-in capabilities for visual regression diffs, PDF text
//!   assertions, Allure / Turso reporting, native dialogs, terminal UIs,
//!   browser plugins, and HDR latency histograms.
//!
//! ## Helpers
//!
//! The [`selector!`] macro (and `sb_test!` when `webdriver` is enabled) are
//! exported at the crate root, alongside [`prelude`] for common traits and types.
//!
//! ## Stealth and wire impersonation
//!
//! Browser fingerprinting, JS evasion providers, wire-level TLS/HTTP/2/HTTP/3
//! impersonation, loopback MitM proxying, and hybrid sessions (`CdpSession`,
//! `HttpSession`, `HybridSession`, `MitmProxy`) live in the companion crate
//! [seleniumbase-rs-stealth](https://github.com/MustCodeAl/seleniumbase-rs-stealth),
//! organized into four layers (`identity`, `client`, `network`, `session`) on
//! top of this crate's public API.
//!
//! ## Process-wide state
//!
//! A few functions change state for the whole process, so two tests in one
//! process can disturb each other. [`install_tls_provider`] installs the TLS
//! backend. [`init_tracing`], [`init_tracing_json`], [`init_tracing_from_runtime`],
//! [`init_tracing_with_filter`] and [`init_tracing_json_with_filter`] install
//! the log subscriber. `shutdown_reused_sessions` (feature `webdriver`) closes browsers another
//! test may still be using. The failure-log registry, the shutdown registry
//! and the reused-session table are process-wide as well.

// Every public type has `Debug` (C-DEBUG, M-PUBLIC-DEBUG), no `pub` item hides in a private module,
// and production code documents `# Errors` and carries `#[must_use]` where pure; the gate builds with `-D warnings`.
#![warn(missing_debug_implementations)]
#![cfg_attr(
    not(test),
    warn(
        missing_docs,
        unreachable_pub,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::missing_errors_doc,
        clippy::must_use_candidate
    )
)]
// Every lint exception says why; prefer `#[expect]`, which fails once the exception is no longer needed.
#![cfg_attr(not(test), warn(clippy::allow_attributes_without_reason))]

/// The version of Python SeleniumBase whose API this crate tracks.
pub const UPSTREAM_SELENIUMBASE_VERSION: &str = "4.60.4";

pub mod api;
#[path = "foundation/artifacts.rs"]
pub mod artifacts;

pub mod browser;
pub mod cli;
#[path = "foundation/common/mod.rs"]
pub mod common;
pub mod config;
// The Microsoft Pragmatic Rust Guidelines lint set, held to for this module.
#[path = "foundation/base/mod.rs"]
mod base;
#[warn(
    clippy::pedantic,
    clippy::allow_attributes_without_reason,
    clippy::clone_on_ref_ptr,
    clippy::map_err_ignore,
    clippy::semicolon_outside_block,
    clippy::unused_result_ok,
    clippy::too_long_first_doc_paragraph,
    missing_debug_implementations,
    redundant_imports,
    redundant_lifetimes,
    trivial_numeric_casts,
    unused_lifetimes
)]
#[path = "foundation/cookie.rs"]
mod cookie;
// The Microsoft Pragmatic Rust Guidelines lint set, held to for this module.
#[warn(
    clippy::pedantic,
    clippy::allow_attributes_without_reason,
    clippy::clone_on_ref_ptr,
    clippy::map_err_ignore,
    clippy::semicolon_outside_block,
    clippy::unused_result_ok,
    clippy::too_long_first_doc_paragraph,
    missing_debug_implementations,
    redundant_imports,
    redundant_lifetimes,
    trivial_numeric_casts,
    unused_lifetimes
)]
#[path = "foundation/core/mod.rs"]
pub mod core;
#[cfg(feature = "webdriver")]
pub mod drivers;
#[path = "foundation/error/mod.rs"]
pub mod error;
pub mod firefox_bidi;
#[path = "foundation/js_code/mod.rs"]
pub mod js_code;
#[path = "foundation/json.rs"]
pub mod json;
#[path = "foundation/macros.rs"]
mod macros;
// The Microsoft Pragmatic Rust Guidelines lint set, held to for this module.
#[cfg(feature = "mcp-server")]
#[warn(
    clippy::pedantic,
    clippy::allow_attributes_without_reason,
    clippy::clone_on_ref_ptr,
    clippy::map_err_ignore,
    clippy::semicolon_outside_block,
    clippy::unused_result_ok,
    clippy::too_long_first_doc_paragraph,
    missing_debug_implementations,
    redundant_imports,
    redundant_lifetimes,
    trivial_numeric_casts,
    unused_lifetimes
)]
pub mod mcp;
/// The plugin API crate `seleniumbase-rs-plugin` (feature
/// `plugins`): the `Plugin` trait, `PluginSet`, `LaunchSettings` and the
/// `BrowserHandle` and `PageHandle` traits.
///
/// Give a set of plugins to
/// [`LaunchOptionsBuilder::plugins`](sb_cdp::LaunchOptionsBuilder::plugins)
/// for the pure CDP engine, or to
/// [`BrowserConfigBuilder::plugins`](crate::BrowserConfigBuilder::plugins) for the
/// WebDriver engine (`BaseCase`). A plugin crate depends on `seleniumbase-rs-plugin` itself, never on this
/// crate. Not to be confused with [`plugins`], the test-reporting plugins.
#[cfg(feature = "plugins")]
pub use seleniumbase_rs_plugin as plugin_api;
/// The built-in plugins, one cargo feature each (`plugin-shield`,
/// `plugin-crx`, `plugin-fetcher`, `plugin-extractor`, `plugin-batcher`,
/// `plugin-crawler`, `plugin-browser`, `plugin-json-capture`,
/// `plugin-proxy-health`, `plugin-response-cache`, `plugin-tor`;
/// `plugins-builtin` for all): the crate `seleniumbase-rs-plugins-builtin`,
/// with each plugin's own types and its `registry()`. Most programs enable them
/// by name instead; see [`plugin_host`].
#[cfg(any(
    feature = "plugin-shield",
    feature = "plugin-crx",
    feature = "plugin-fetcher",
    feature = "plugin-extractor",
    feature = "plugin-batcher",
    feature = "plugin-crawler",
    feature = "plugin-browser",
    feature = "plugin-json-capture",
    feature = "plugin-proxy-health",
    feature = "plugin-response-cache",
    feature = "plugin-tor"
))]
pub use seleniumbase_rs_plugins_builtin as builtin_plugins;
/// Plugin names and options turned into a `PluginSet` (feature `plugins`): the
/// registry of the built-in plugins, and the functions the launch builders
/// call for `plugins_named` and `plugin_selection`.
#[cfg(feature = "plugins")]
#[path = "ext/plugin_host/mod.rs"]
pub mod plugin_host;
#[path = "ext/plugins/mod.rs"]
pub mod plugins;
pub mod prelude;
#[path = "foundation/resources/mod.rs"]
pub mod resources;
#[cfg(feature = "turso")]
#[path = "foundation/storage/mod.rs"]
pub mod storage;
#[path = "ext/undetected/mod.rs"]
pub mod undetected;
// The Microsoft Pragmatic Rust Guidelines lint set, held to for this module.
#[warn(
    clippy::pedantic,
    clippy::allow_attributes_without_reason,
    clippy::clone_on_ref_ptr,
    clippy::map_err_ignore,
    clippy::semicolon_outside_block,
    clippy::unused_result_ok,
    clippy::too_long_first_doc_paragraph,
    missing_debug_implementations,
    redundant_imports,
    redundant_lifetimes,
    trivial_numeric_casts,
    unused_lifetimes
)]
pub mod sb_cdp;
// The Microsoft Pragmatic Rust Guidelines lint set, held to for this module.
#[cfg(feature = "testing")]
#[warn(
    clippy::pedantic,
    clippy::allow_attributes_without_reason,
    clippy::clone_on_ref_ptr,
    clippy::map_err_ignore,
    clippy::semicolon_outside_block,
    clippy::unused_result_ok,
    clippy::too_long_first_doc_paragraph,
    missing_debug_implementations,
    redundant_imports,
    redundant_lifetimes,
    trivial_numeric_casts,
    unused_lifetimes
)]
pub mod testing;

#[path = "foundation/tracing_util/mod.rs"]
pub mod tracing_util;
pub mod utilities;
pub mod utils;
// The Microsoft Pragmatic Rust Guidelines lint set, held to for this module.
#[cfg(feature = "visual")]
#[warn(
    clippy::pedantic,
    clippy::allow_attributes_without_reason,
    clippy::clone_on_ref_ptr,
    clippy::map_err_ignore,
    clippy::semicolon_outside_block,
    clippy::unused_result_ok,
    clippy::too_long_first_doc_paragraph,
    missing_debug_implementations,
    redundant_imports,
    redundant_lifetimes,
    trivial_numeric_casts,
    unused_lifetimes
)]
#[path = "foundation/visual.rs"]
pub mod visual;

/// The Tokio runtime this crate runs on, under its own name, so a program or a test needs
/// no `tokio` line in its manifest: `use seleniumbase_rs::tokio;` and then
/// `#[tokio::main]` or `#[tokio::test]`. The attribute macros expand to paths that start
/// with `tokio::`, which resolve to this import. It has the features this crate
/// enables (`macros`, `rt-multi-thread`, `time`, `signal`, `sync`, `process`, `net`,
/// `io-util` and `fs`); a program that needs another one lists `tokio` itself.
pub use tokio;

#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use api::base_case::{BaseCase, CdpNode, CookieExpiry, DriverId, PolicyHandle};
#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use api::chart::{Chart, ChartType};
#[cfg(feature = "gui")]
#[doc(inline)]
pub use api::gui::Gui;
#[doc(inline)]
pub use api::run_settings::{PauseKind, RunSettings, RunSettingsBuilder};
#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use api::runner::{run_browser_test, run_browser_test_with_report};
#[doc(inline)]
pub use api::runner::{run_cdp_test, run_cdp_test_with_report};
#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use api::switching::Alert;
#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use api::tour::TourTheme;
#[doc(inline)]
pub use api::traits::{
    AssertionApi, BrowserApi, CaptchaApi, ElementApi, NetworkState, ScreenshotApi,
};
#[doc(inline)]
pub use browser::config::{
    Browser, Browser as BrowserKind, BrowserConfig, BrowserConfigBuilder, DriverMode,
};
#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use browser::element::Element;
#[doc(inline)]
pub use browser::options::{
    NetworkThrottle, ProxyPreset, TlsSettings, WebRtcPolicy, is_loopback_host, is_public_ip,
};
#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use browser::reuse::shutdown_reused_sessions;
#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use browser::session::BrowserSession;
#[cfg(feature = "webdriver")]
pub use browser::session::{
    AuthAction, AuthCredentials, ForcedColorsModeTheme, GeolocationCoordinates, InterceptGuard,
    InterceptPhase, PreloadScriptId, RequestId, WebDriverBidiPolicyHandle,
};
#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use browser::session::{BidiNetworkEvent, DEFAULT_BIDI_BUFFER_SIZE};
#[doc(inline)]
pub use common::color::install_panic_hook;
#[doc(inline)]
pub use common::tls::install_tls_provider;
#[doc(inline)]
pub use config::settings::{Settings, SettingsOverrides};
#[doc(inline)]
pub use config::{LogFormat, RuntimeConfig};
#[doc(inline)]
pub use cookie::{Cookie, SameSite};
#[doc(inline)]
pub use error::{
    DriverError, DriverErrorKind, ErrorKind, ErrorRemediation, Result, ResultExt, SeleniumBaseError,
};
#[doc(inline)]
pub use sb_cdp::ResilientLocator;
#[doc(inline)]
pub use sb_cdp::{Key, Proxy, SelectBy};
#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use thirtyfour::bidi::BiDi;
#[doc(inline)]
pub use tracing_util::{
    init_tracing, init_tracing_from_runtime, init_tracing_json, init_tracing_json_with_filter,
    init_tracing_with_filter,
};
#[doc(inline)]
pub use undetected::{
    BinaryFormat, BinaryMarkerReport, BinaryPatchRule, ChromeBinaryPatcher, ChromedriverPatcher,
    EnginePatch, MarkerCounts, PatchPreset, patch_chromedriver,
};
#[doc(inline)]
#[cfg(feature = "cli")]
pub use utilities::python_importer::{
    ImportDiagnostic, ImportOptions, ImportResult, ImportSeverity, PythonSource, import_python,
};
#[doc(inline)]
pub use utilities::retry::RetryPolicy;
#[doc(inline)]
pub use utils::color::Color;
#[doc(inline)]
pub use utils::keys::Keys;
#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use utils::select::Select;
#[doc(inline)]
pub use utils::selectors::{By, Selector, SelectorRef};
