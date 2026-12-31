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
//!     run_cdp_test(LaunchOptions::default(), async |page| {
//!         page.goto("https://example.com").await?;
//!         page.expect().to_have_title("Example Domain").await
//!     })
//!     .await
//! }
//! ```
//!
//! Pure CDP's browser handle is re-exported here as [`CdpBrowser`] so it does
//! not collide with the [`Browser`] enum (`Browser::Chrome`, `Browser::Firefox`,
//! and so on).

#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use crate::api::base_case::BaseCase;
#[doc(inline)]
pub use crate::api::run_settings::{RunSettings, RunSettingsBuilder};
#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use crate::api::runner::{run_browser_test, run_browser_test_with_report};
#[doc(inline)]
pub use crate::api::runner::{run_cdp_test, run_cdp_test_with_report};
#[doc(inline)]
pub use crate::api::traits::{
    AssertionApi, BrowserApi, CaptchaApi, ElementApi, NetworkState, ScreenshotApi,
};
#[doc(inline)]
pub use crate::browser::config::{
    Browser, Browser as BrowserKind, BrowserConfig, BrowserConfigBuilder, DriverMode,
};
#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use crate::browser::element::Element;
#[doc(inline)]
pub use crate::browser::options::{
    NetworkThrottle, ProxyPreset, ScreenSize, TlsSettings, WebRtcPolicy, WindowPosition,
    WindowRect, WindowSize,
};
#[cfg(feature = "webdriver")]
#[doc(inline)]
pub use crate::browser::session::{BidiUrlPattern, BrowserSession};
#[doc(inline)]
pub use crate::common::color::install_panic_hook;
#[doc(inline)]
pub use crate::cookie::{Cookie, SameSite};
#[doc(inline)]
pub use crate::error::{
    DriverError, DriverErrorKind, ErrorKind, ErrorRemediation, Result, ResultExt, SeleniumBaseError,
};
#[doc(inline)]
pub use crate::firefox_bidi::{FirefoxBidiBrowser, FirefoxBidiOptions, FirefoxBidiOptionsBuilder};
#[doc(inline)]
pub use crate::sb_cdp::{
    AccessibilityImpact, AccessibilityOptions, AccessibilityOptionsBuilder, AccessibilityReport,
    AccessibilitySource, AccessibilityViolation, ApiClient, ApiResponse, Browser as CdpBrowser,
    BrowserPolicy, Button, Captcha, CheckState, ColorScheme, CookieSecurityPolicy, Cookies,
    CoverageOptions, Emulation, Har, HarExportFormat, HarOptions, HarReplayOptions,
    HarUnmatchedPolicy, ImageFormat, JsCoverageReport, Key, LaunchOptions, LaunchOptionsBuilder,
    LoadState, Locator, LocatorExpect, MediaOptions, MediaType, NetworkResponseEvent,
    NewTabInterception, OffsetFrom, Page, PageExpect, PdfOptions, Permission, Point,
    PresenceSimulation, Proxy, Rect, ReducedMotion, ResilientLocator, RoleOptions, Rule,
    ScreenRect, ScreenshotOptions, Scroll, SecurityHeaderPolicy, SelectBy, SolveOptions, Solved,
    State, Storage, TextMatch, TraceOptions, UserVerification, VideoFormat, VideoOptions,
    VirtualAuthenticator, VirtualAuthenticatorOptions, VirtualClock, VirtualTimePolicy, WcagLevel,
    WebVitals, WebVitalsBudget, Window,
};
#[cfg(all(feature = "testing", feature = "webdriver"))]
#[doc(inline)]
pub use crate::testing::{Sb, sb};
#[cfg(feature = "testing")]
#[doc(inline)]
pub use crate::testing::{SbCdp, rstest, sb_cdp};
#[doc(inline)]
pub use crate::tokio;
#[doc(inline)]
pub use crate::utilities::retry::RetryPolicy;
#[doc(inline)]
pub use crate::utils::keys::Keys;
#[doc(inline)]
pub use crate::utils::selectors::{By, Selector, SelectorRef};
