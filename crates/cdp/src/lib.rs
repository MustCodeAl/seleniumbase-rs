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
#[cfg(feature = "gui")]
#[doc(inline)]
pub use seleniumbase_rs::sb_cdp::gui_captcha;
#[doc(inline)]
pub use seleniumbase_rs::sb_cdp::{
    AXE_CORE_VERSION, AccessibilityCheck, AccessibilityImpact, AccessibilityNode,
    AccessibilityOptions, AccessibilityOptionsBuilder, AccessibilityReport,
    AccessibilityRuleSummary, AccessibilitySource, AccessibilityViolation, AddressKind, ApiClient,
    ApiRequestBuilder, ApiResponse, AuthenticatorProtocol, AuthenticatorTransport, Behavior,
    BehaviorBuilder, Browser, BrowserContext, BrowserInterception, BrowserPolicy, BrowserPool,
    Button, CHROME_DEVTOOLS_MCP_VERSION, CandidateKind, Captcha, CdpEvent, CdpInbox, CdpRequest,
    CdpTransport, ColorScheme, ContextOptions, ContextOptionsBuilder, ContextRoute,
    CookieSecurityFinding, CookieSecurityPolicy, CookieSecurityReport, Cookies, CoverageOptions,
    CoverageRange, Ctap2Version, DEFAULT_MAX_CONTENT_BYTES, DevToolsEndpoint, ElementInfo,
    Emulation, Events, Evidence, FunctionCoverage, Har, HarCache, HarCapture, HarContent,
    HarCookie, HarCreator, HarEntry, HarExportFormat, HarLog, HarNameValue, HarOptions, HarPage,
    HarPageTimings, HarPostData, HarRecorder, HarReplayOptions, HarReplayer, HarRequest,
    HarResponse, HarStreamFormat, HarStreamStats, HarStreamWriter, HarTimings, HarUnmatchedPolicy,
    Human, Humanizer, IceCandidate, ImageFormat, InitScriptId, Interception, JsCoverageRecorder,
    JsCoverageReport, KeyAction, Keyboard, LaunchOptions, LaunchOptionsBuilder, Lease, LoadState,
    Locator, LocatorExpect, MAX_CONTENT_BYTES, MediaOptions, MediaType, MessageOptions,
    MessageStyle, MessengerLocation, MessengerSettings, MessengerTheme, Mouse,
    NetworkResponseEvent, OffsetFrom, Outcome, PLAYWRIGHT_MCP_VERSION, Page, PageExpect, PageInfo,
    PdfOptions, Permission, Point, PoolOptions, PoolOptionsBuilder, PoolStats, Proxy, Rect,
    ReducedMotion, Request, ResilientLocator, ResourceType, Response, Rng, RoleOptions, Rule,
    ScreenRect, ScreencastFormat, ScreenshotOptions, ScriptCoverage, Scroll, SecurityHeaderFinding,
    SecurityHeaderPolicy, SecurityHeaderReport, Seen, Session, SessionBuilder, SessionStore,
    SharedBuffer, SolveOptions, Solved, State, Step, Storage, StorageArea, TagSource, TextMatch,
    Trace, TraceOptions, TraceRecorder, TransportError, VideoCapture, VideoFormat, VideoFrame,
    VideoOptions, VideoRecorder, VirtualAuthenticator, VirtualAuthenticatorOptions, VirtualClock,
    VirtualTimePolicy, WcagLevel, WebAuthnCredential, WebRtcReport, WebVitals, WebVitalsBudget,
    WebVitalsReport, WebVitalsViolation, Window, WindowBounds, WindowState, WorkerOverrides,
    export_netscape_cookies, human, resilient, shell_single_quote, stream_to_jsonl,
};
#[cfg(feature = "test-util")]
#[doc(inline)]
pub use seleniumbase_rs::sb_cdp::{Call, MockCtrl};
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
    ErrorRemediation, Key, Keys, NetworkState, NetworkThrottle, ProxyPreset, Result, ResultExt,
    RetryPolicy, RunSettings, RunSettingsBuilder, SameSite, ScreenshotApi, SelectBy, Selector,
    SelectorRef, SeleniumBaseError, Settings, SettingsOverrides, TlsSettings, WebRtcPolicy,
    install_tls_provider, json, run_cdp_test, selector,
};
