//! Curated prelude for ergonomic imports in tests, scripts, and AI-assisted code.
//!
//! Importing `seleniumbase_rs::prelude::*` brings the core session types,
//! configuration builders, selectors, error remediation types, and cross-engine
//! capability traits into scope without name collisions:
//!
//! ```no_run
//! use seleniumbase_rs::prelude::*;
//!
//! #[tokio::main]
//! async fn main() -> Result<()> {
//!     let config = BrowserConfig::builder().headless(true).build()?;
//!     run_browser_test(config, async |sb| {
//!         sb.open("https://example.com").await?;
//!         sb.assert_title("Example Domain").await
//!     })
//!     .await
//! }
//! ```
//!
//! Pure CDP's browser handle is re-exported here as [`CdpBrowser`] so it does
//! not collide with the [`Browser`] enum (`Browser::Chrome`, `Browser::Firefox`,
//! and so on).

#[doc(inline)]
pub use crate::api::base_case::BaseCase;
#[doc(inline)]
pub use crate::api::run_settings::{RunSettings, RunSettingsBuilder};
#[doc(inline)]
pub use crate::api::runner::{run_browser_test, run_cdp_test};
#[doc(inline)]
pub use crate::api::traits::{AssertionApi, BrowserApi, CaptchaApi, ElementApi, ScreenshotApi};
#[doc(inline)]
pub use crate::browser::config::{Browser, BrowserConfig, BrowserConfigBuilder, DriverMode};
#[doc(inline)]
pub use crate::browser::element::Element;
#[doc(inline)]
pub use crate::browser::session::BrowserSession;
#[doc(inline)]
pub use crate::cookie::{Cookie, SameSite};
#[doc(inline)]
pub use crate::error::{
    DriverError, DriverErrorKind, ErrorKind, ErrorRemediation, Result, ResultExt, SeleniumBaseError,
};
#[doc(inline)]
pub use crate::sb_cdp::{
    Browser as CdpBrowser, Captcha, Key, LaunchOptions, LaunchOptionsBuilder, Locator, Page,
    ResilientLocator, SelectBy, SolveOptions, Solved,
};
#[cfg(feature = "testing")]
#[doc(inline)]
pub use crate::testing::{Sb, SbCdp, rstest, sb, sb_cdp};
#[doc(inline)]
pub use crate::tokio;
#[doc(inline)]
pub use crate::utilities::retry::RetryPolicy;
#[doc(inline)]
pub use crate::utils::keys::Keys;
#[doc(inline)]
pub use crate::utils::selectors::{By, Selector, SelectorRef};
