//! Lean pure-CDP browser automation engine without WebDriver (`thirtyfour`)
//! or driver binaries.
//!
//! `seleniumbase-rs-cdp` compiles `seleniumbase-rs` with `default-features = false`
//! and re-exports the pure Chrome DevTools Protocol engine (`sb_cdp`), shared
//! selectors, cookies, error remediation, capability traits, Layer 0 stealth
//! helpers, and a curated [`prelude`].
//!
//! # Examples
//!
//! ```no_run
//! use seleniumbase_rs_cdp::prelude::*;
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

#[doc(inline)]
pub use seleniumbase_rs::prelude;
#[doc(inline)]
pub use seleniumbase_rs::sb_cdp::*;
#[cfg(feature = "testing")]
#[doc(inline)]
pub use seleniumbase_rs::testing;
#[doc(inline)]
pub use seleniumbase_rs::tokio;
#[doc(inline)]
pub use seleniumbase_rs::undetected;
#[doc(inline)]
pub use seleniumbase_rs::{
    AssertionApi, Browser as BrowserKind, BrowserApi, BrowserConfig, BrowserConfigBuilder, By,
    CaptchaApi, Color, Cookie, DriverError, DriverErrorKind, DriverMode, ElementApi, ErrorKind,
    ErrorRemediation, Key, Keys, NetworkThrottle, Result, ResultExt, RetryPolicy, RunSettings,
    RunSettingsBuilder, SameSite, ScreenshotApi, SelectBy, Selector, SelectorRef,
    SeleniumBaseError, Settings, SettingsOverrides, WebRtcPolicy, install_tls_provider, json,
    run_cdp_test, selector,
};
