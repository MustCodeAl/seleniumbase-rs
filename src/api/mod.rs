//! Public test API: `BaseCase` and helpers for tours, charts, presentations,
//! deferred assertions, scenario management, and action recording.
//!
//! | Module | What it is |
//! |--------|------------|
//! | `base_case` | `BaseCase`, the WebDriver-backed test API (feature `webdriver`) |
//! | [`traits`] | The capability traits `BaseCase` and `Page` implement |
//! | [`runner`] | Test lifecycle helpers |
//! | `cdp_driver` | Small helper for a browser driven over CDP (feature `webdriver`); prefer [`crate::sb_cdp`] |
//! | `deferred` | Soft assertions, reported together (feature `webdriver`) |
//! | `scenario` | JSON scenarios, replayed against a `BaseCase` (feature `webdriver`) |
//! | `recorder` | Recording of actions, Rust test generation and replay (feature `webdriver`) |
//! | [`html`], [`html_inspector`] | Parsing page source, and static HTML/accessibility checks |
//! | `pdf` | PDF text extraction (feature `pdf`) |
//! | `chart`, `presentation` | Chart.js and reveal.js pages (feature `webdriver`) |
//! | `tour`, `master_qa` | Website tours and manual verification sessions (feature `webdriver`) |
//! | `call` | `CallFuture`, the future of a call that takes Python's keyword arguments (feature `webdriver`) |
//! | `membership` | `Contains`, what `assert_in` can look in: a list or a string (feature `webdriver`) |
//! | `switching` | The calls that switch into frames, windows and alerts: `FrameRef`, `WindowRef` and the `Alert` handle (feature `webdriver`) |
//! | `demo`, `messages`, `jqc` | Demo mode and the highlight family, Messenger alerts and jquery-confirm dialog boxes (feature `webdriver`) |
//!
//! Some modules are behind Cargo features, because they pull in platform
//! libraries or large dependency trees that a headless test run does not need:
//!
//! | Feature | Module | What it is |
//! |---------|--------|------------|
//! | `gui` | `dialog` | Native message, confirm, text-prompt and file dialogs |
//! | `gui` | `gui` | Mouse and keyboard input at the OS level |
//! | `pdf` | `pdf` | PDF text extraction, and `BaseCase::get_pdf_text` / `assert_pdf_text` |

#[cfg(all(test, feature = "webdriver", feature = "plugins"))]
#[path = "helpers/plugin_session_tests.rs"]
mod plugin_session_tests;
#[cfg(all(test, feature = "webdriver"))]
#[path = "helpers/reuse_session_tests.rs"]
mod reuse_session_tests;

/// High-level WebDriver test driver ([`BaseCase`](base_case::BaseCase)) and session helpers.
#[cfg(feature = "webdriver")]
pub mod base_case;
#[cfg(feature = "webdriver")]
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
#[path = "builders/call.rs"]
pub mod call;
#[cfg(feature = "webdriver")]
#[path = "engines/cdp_driver.rs"]
pub mod cdp_driver;
#[cfg(feature = "webdriver")]
#[path = "engines/cdp_page.rs"]
pub(crate) mod cdp_page;
#[cfg(feature = "webdriver")]
#[path = "helpers/chart.rs"]
pub mod chart;
#[cfg(all(test, feature = "webdriver"))]
#[path = "engines/chrome_support.rs"]
pub(crate) mod chrome_support;
#[cfg(feature = "webdriver")]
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
#[path = "builders/deferred.rs"]
pub mod deferred;
#[cfg(feature = "webdriver")]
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
#[path = "builders/deferred_model.rs"]
pub(crate) mod deferred_model;
#[cfg(feature = "webdriver")]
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
#[path = "builders/demo.rs"]
pub mod demo;
#[cfg(feature = "webdriver")]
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
#[path = "builders/demo_helpers.rs"]
pub(crate) mod demo_helpers;
#[cfg(feature = "gui")]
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
#[path = "helpers/dialog.rs"]
pub mod dialog;
#[cfg(feature = "gui")]
pub use crate::common::gui;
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
#[path = "helpers/html.rs"]
pub mod html;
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
#[path = "helpers/html_inspector/mod.rs"]
pub mod html_inspector;
#[cfg(feature = "webdriver")]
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
#[path = "builders/jqc.rs"]
pub mod jqc;
#[cfg(feature = "webdriver")]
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
#[path = "builders/jqc_model.rs"]
pub(crate) mod jqc_model;
#[cfg(feature = "webdriver")]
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
#[path = "master_qa/mod.rs"]
pub mod master_qa;
#[cfg(feature = "webdriver")]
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
#[path = "helpers/master_qa_model.rs"]
pub(crate) mod master_qa_model;
#[cfg(feature = "webdriver")]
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
#[path = "helpers/membership.rs"]
pub mod membership;
#[cfg(feature = "webdriver")]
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
#[path = "builders/messages.rs"]
pub mod messages;
#[cfg(feature = "webdriver")]
#[path = "builders/misc_calls.rs"]
pub mod misc_calls;
#[cfg(feature = "webdriver")]
#[path = "builders/misc_types.rs"]
pub(crate) mod misc_types;
#[cfg(feature = "webdriver")]
#[path = "helpers/page_scripts.rs"]
pub(crate) mod page_scripts;
#[cfg(feature = "pdf")]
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
#[path = "helpers/pdf.rs"]
pub mod pdf;
#[cfg(feature = "webdriver")]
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
#[path = "helpers/presentation.rs"]
pub mod presentation;
#[cfg(feature = "webdriver")]
pub mod recorder;
#[cfg(feature = "webdriver")]
pub(crate) mod recording;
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
#[path = "helpers/run_settings.rs"]
pub mod run_settings;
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
#[path = "engines/runner.rs"]
pub mod runner;
#[cfg(feature = "webdriver")]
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
pub mod scenario;
#[cfg(feature = "webdriver")]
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
#[path = "builders/switching.rs"]
pub mod switching;
#[cfg(feature = "webdriver")]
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
#[path = "builders/switching_types.rs"]
pub(crate) mod switching_types;
#[cfg(feature = "webdriver")]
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
#[path = "helpers/tour/mod.rs"]
pub mod tour;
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
#[path = "engines/traits.rs"]
pub mod traits;
