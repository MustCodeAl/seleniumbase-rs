//! Lean pure-CDP browser automation engine without WebDriver (`thirtyfour`)
//! or driver binaries.
//!
//! `seleniumbase-rs-cdp` compiles `seleniumbase-rs` with `default-features = false`
//! and re-exports the pure Chrome DevTools Protocol engine (`sb_cdp`), shared
//! selectors, cookies, error remediation, capability traits, Layer 0 stealth
//! helpers, and a curated [`prelude`].
//!
//! ## Included capabilities
//!
//! - [`Browser`], [`BrowserContext`], [`Page`], [`Locator`], and [`BrowserPool`]
//!   over a multiplexed DevTools WebSocket transport.
//! - Retrying assertions via [`PageExpect`] (`page.expect()`) and
//!   [`LocatorExpect`] (`locator.expect()`).
//! - Request/response interception ([`Interception`]), HAR 1.2 recording and
//!   deterministic offline replay ([`HarRecorder`], [`HarReplayer`]), trace
//!   bundles ([`TraceRecorder`]), and screencast video capture ([`VideoRecorder`]).
//! - Offline `axe-core` WCAG accessibility audits ([`AccessibilityOptions`]),
//!   Core Web Vitals budgets ([`WebVitalsBudget`]), WebAuthn virtual
//!   authenticators ([`VirtualAuthenticator`]), and deterministic virtual time
//!   ([`VirtualClock`]).
//! - Human-paced Bezier mouse paths and Gaussian keystroke cadence ([`Humanizer`],
//!   [`Behavior`]) plus offline scripted transport mocks (`Browser::new_mocked`
//!   behind feature `test-util`).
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

#[cfg(feature = "gui")]
#[doc(inline)]
pub use seleniumbase_rs::Gui;
#[cfg(feature = "gui")]
#[doc(inline)]
pub use seleniumbase_rs::api::dialog;
#[cfg(feature = "pdf")]
#[doc(inline)]
pub use seleniumbase_rs::api::pdf;
#[cfg(feature = "profiling")]
#[doc(inline)]
pub use seleniumbase_rs::common::profiling;
#[doc(inline)]
pub use seleniumbase_rs::core;
#[doc(inline)]
pub use seleniumbase_rs::firefox_bidi;
#[doc(inline)]
pub use seleniumbase_rs::plugins;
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
    CdpTransport, CheckState, ColorScheme, ContextOptions, ContextOptionsBuilder, ContextRoute,
    CookieSecurityFinding, CookieSecurityPolicy, CookieSecurityReport, Cookies, CoverageOptions,
    CoverageRange, Ctap2Version, DEFAULT_MAX_CONTENT_BYTES, DevToolsEndpoint, DeviceEmulation,
    DeviceFormFactor, ElementInfo, Emulation, EmulationGuard, Events, Evidence, FunctionCoverage,
    Har, HarCache, HarCapture, HarContent, HarCookie, HarCreator, HarEntry, HarExportFormat,
    HarLog, HarNameValue, HarOptions, HarPage, HarPageTimings, HarPostData, HarRecorder,
    HarReplayOptions, HarReplayer, HarRequest, HarResponse, HarStreamFormat, HarStreamStats,
    HarStreamWriter, HarTimings, HarUnmatchedPolicy, Human, Humanizer, IceCandidate, ImageFormat,
    InitScriptId, Interception, JsCoverageRecorder, JsCoverageReport, KeyAction, Keyboard,
    LaunchOptions, LaunchOptionsBuilder, Lease, LoadState, Locator, LocatorExpect,
    MAX_CONTENT_BYTES, MediaOptions, MediaType, MessageOptions, MessageStyle, MessengerLocation,
    MessengerSettings, MessengerTheme, Mouse, NetworkMock, NetworkResponseEvent,
    NewTabInterception, OffsetFrom, Outcome, PLAYWRIGHT_MCP_VERSION, Page, PageExpect, PageInfo,
    PdfOptions, Permission, Point, PoolOptions, PoolOptionsBuilder, PoolStats, PresenceSimulation,
    Proxy, Rect, ReducedMotion, Request, ResilientLocator, ResourceType, Response, Rng,
    RoleOptions, Rule, ScreenRect, ScreencastFormat, ScreenshotOptions, ScriptCoverage, Scroll,
    SecurityHeaderFinding, SecurityHeaderPolicy, SecurityHeaderReport, Seen, Session,
    SessionBuilder, SessionStore, SharedBuffer, SolveOptions, Solved, State, Step, Storage,
    StorageArea, TagSource, TextMatch, TouchSupport, Trace, TraceOptions, TraceRecorder,
    TransportError, UserVerification, VideoCapture, VideoFormat, VideoFrame, VideoOptions,
    VideoRecorder, VirtualAuthenticator, VirtualAuthenticatorOptions, VirtualClock,
    VirtualTimePolicy, WcagLevel, WebAuthnCredential, WebRtcReport, WebVitals, WebVitalsBudget,
    WebVitalsReport, WebVitalsViolation, Window, WindowBounds, WindowState, WorkerOverrides,
    endpoint, export_netscape_cookies, human, probe_list, probe_version, resilient,
    shell_single_quote, stream_to_jsonl,
};
#[cfg(feature = "test-util")]
#[doc(inline)]
pub use seleniumbase_rs::sb_cdp::{Call, MockCtrl};
#[cfg(feature = "turso")]
#[doc(inline)]
pub use seleniumbase_rs::storage;
#[cfg(feature = "testing")]
#[doc(inline)]
pub use seleniumbase_rs::testing;
#[doc(inline)]
pub use seleniumbase_rs::tokio;
#[doc(inline)]
pub use seleniumbase_rs::undetected;
#[cfg(feature = "visual")]
#[doc(inline)]
pub use seleniumbase_rs::visual;
#[doc(inline)]
pub use seleniumbase_rs::{
    AssertionApi, Browser as BrowserKind, BrowserApi, BrowserConfig, BrowserConfigBuilder, By,
    CaptchaApi, Color, Cookie, DriverError, DriverErrorKind, DriverMode, ElementApi, ErrorKind,
    ErrorRemediation, Key, Keys, LogFormat, NetworkState, NetworkThrottle, PauseKind, ProxyPreset,
    Result, ResultExt, RetryPolicy, RunSettings, RunSettingsBuilder, RuntimeConfig, SameSite,
    ScreenSize, ScreenshotApi, SelectBy, Selector, SelectorRef, SeleniumBaseError, Settings,
    SettingsOverrides, TlsSettings, UPSTREAM_SELENIUMBASE_VERSION, WebRtcPolicy, WindowPosition,
    WindowRect, WindowSize, init_tracing, init_tracing_from_runtime, init_tracing_json,
    init_tracing_json_with_filter, init_tracing_with_filter, install_panic_hook,
    install_tls_provider, is_loopback_host, is_public_ip, json, run_cdp_test,
    run_cdp_test_with_report, selector,
};
#[cfg(feature = "plugins")]
#[doc(inline)]
pub use seleniumbase_rs::{plugin_api, plugin_host};
