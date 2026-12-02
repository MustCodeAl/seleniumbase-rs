//! Public test API: `BaseCase` and helpers for tours, charts, presentations,
//! deferred assertions, scenario management, and action recording.
//!
//! | Module | What it is |
//! |--------|------------|
//! | `base_case` | `BaseCase`, the WebDriver-backed test API (feature `webdriver`) |
//! | [`traits`] | The capability traits `BaseCase` and `Page` implement |
//! | [`runner`] | Test lifecycle helpers |
//! | `cdp_driver`, `cdp_page` | Small helpers for a browser driven over CDP (feature `webdriver`); prefer [`crate::sb_cdp`] |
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

#[cfg(feature = "webdriver")]
pub mod base_case;
#[cfg(feature = "webdriver")]
pub mod call;
#[cfg(feature = "webdriver")]
pub mod cdp_driver;
#[cfg(feature = "webdriver")]
pub mod cdp_page;
#[cfg(feature = "webdriver")]
pub mod chart;
#[cfg(feature = "webdriver")]
pub mod deferred;
#[cfg(feature = "webdriver")]
pub mod demo;
#[cfg(feature = "gui")]
pub mod dialog;
#[cfg(feature = "gui")]
pub mod gui;
pub mod html;
pub mod html_inspector;
#[cfg(feature = "webdriver")]
pub mod jqc;
#[cfg(feature = "webdriver")]
pub mod master_qa;
#[cfg(feature = "webdriver")]
pub mod membership;
#[cfg(feature = "webdriver")]
pub mod messages;
#[cfg(feature = "webdriver")]
pub mod misc_calls;
#[cfg(feature = "webdriver")]
pub(crate) mod page_scripts;
#[cfg(feature = "pdf")]
pub mod pdf;
#[cfg(feature = "webdriver")]
pub mod presentation;
#[cfg(feature = "webdriver")]
pub mod recorder;
pub mod run_settings;
pub mod runner;
#[cfg(feature = "webdriver")]
pub mod scenario;
#[cfg(feature = "webdriver")]
pub mod switching;

#[cfg(feature = "webdriver")]
pub mod tour;
pub mod traits;
