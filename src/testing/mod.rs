//! The `sb` and `sb_cdp` fixtures for `cargo test` (feature `testing`).
//!
//! `cargo test` is the one runner and [`rstest`](https://docs.rs/rstest)
//! supplies the fixtures: a test asks for `sb: Sb` and calls
//! [`Sb::run`](crate::testing::Sb::run) with its body, and the library does the rest with the run
//! configuration (the settings file, `SB_SETTINGS_FILE` and the `SB_*`
//! variables that `sbrs test` sets from its flags):
//!
//! - the browser options, the test data (`--env`, `--data`, `--var1`, ...)
//!   and the run settings;
//! - reruns (`--reruns`, `--reruns-delay`) and a hard time limit
//!   (`--time-limit`);
//! - on a failure, `latest_logs/<test id>/` with `screenshot.png`,
//!   `page_source.html` and `basic_test_info.txt`, taken while the browser is
//!   still open (`--no-screenshot`, `--screenshot` and `--list-fail-page`);
//! - the `sbdb` debug prompts (`--debug-on-start`, `--sbdb`, `--debug-on-exit`) and the
//!   browser closed whatever happened.
//! - the reports the settings ask for (`--dashboard`, `--html`, `--junit-xml`,
//!   `--alluredir`, `--with-db-reporting`): every test is started in the
//!   run of the process, so a live `dashboard.html` shows it while it runs,
//!   and ended with its result (see [`TestRun`](crate::core::test_run::TestRun)
//!   and, for what a plain `cargo test` leaves to `sbrs report finish`,
//!   the module's `report` documentation in the source).

//!
//! ```no_run
//! use seleniumbase_rs::testing::{rstest, sb, Sb};
//! use seleniumbase_rs::{tokio, Result};
//!
//! #[rstest]
//! #[tokio::test]
//! async fn valid_login(sb: Sb) -> Result<()> {
//!     sb.run(async |sb| {
//!         sb.open("https://example.com/login").await?;
//!         sb.type_text("#user", sb.account().unwrap_or("demo")).await?;
//!         sb.assert_title("Example Domain").await
//!     })
//!     .await
//! }
//! ```
//!
//! A test crate lists `seleniumbase-rs` (feature `testing`) and no other dependency: the
//! `rstest` attribute comes from here, and so does the Tokio runtime
//! (`seleniumbase_rs::tokio`). Both attributes expand to paths that start with `rstest::`
//! and `tokio::`, which resolve to those imports.
//!

//! `sb_cdp: SbCdp` is the same for the pure CDP engine, with a
//! [`Page`](crate::sb_cdp::Page) in place of the `BaseCase`. Per-test
//! overrides, the Rust form of Python's `SB(...)` arguments, go through
//! [`Sb::configure`](crate::testing::Sb::configure). Anything that wants to know how each attempt ended (the
//! reports, the plugin host, the recorder) is a [`Finalizer`].

#[cfg(feature = "bdd")]
pub mod bdd;

mod evidence;
mod finalizer;
mod fixture;
mod lifecycle;
mod report;

#[cfg(feature = "turso")]
pub use finalizer::ResultStoreFinalizer;
pub use finalizer::RunFinalizer;

/// The `rstest` crate under its own name. What `#[rstest]` and `#[fixture]` expand to
/// starts with `rstest::`, which resolves here when a test file imports
/// `seleniumbase_rs::testing::rstest`; it is not meant to be named.
#[doc(hidden)]
pub use ::rstest;
/// rstest's attribute for a fixture of your own, so a test file needs one import.
pub use ::rstest::fixture;
/// rstest's attribute for a test that asks for fixtures (`#[rstest]`), so a test crate
/// needs no `rstest` line in its manifest: `use seleniumbase_rs::testing::rstest;`.
pub use ::rstest::rstest;
#[cfg(feature = "webdriver")]
pub use fixture::{Sb, sb};
pub use fixture::{SbCdp, sb_cdp};
pub use lifecycle::{AttemptEnd, Finalizer, Outcome};

#[cfg(feature = "webdriver")]
pub(crate) use crate::core::deadline::Deadline;
