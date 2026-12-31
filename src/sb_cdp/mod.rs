//! Pure CDP Mode: drive Chrome over the DevTools Protocol, with no WebDriver.
//!
//! A [`Browser`] launches Chrome directly, so there is no chromedriver and none
//! of the markers WebDriver leaves behind. The pieces nest the way a browser
//! does:
//!
//! * [`Browser`] owns the process and its tabs, and holds browser-wide settings
//!   such as permissions and the download directory.
//! * [`Page`] is one tab. It navigates, evaluates scripts, captures the screen,
//!   and hands out the handles below.
//! * [`Locator`] finds elements lazily and waits for them before it acts, so it
//!   keeps working when the page re-renders. Narrow it with
//!   [`nth`](Locator::nth), [`visible`](Locator::visible) and
//!   [`locator`](Locator::locator).
//! * [`Mouse`] and [`Keyboard`] deliver trusted input events (`isTrusted`).
//! * [`Cookies`], [`Storage`], [`Window`] and [`Emulation`] cover the state and
//!   environment attached to a tab.
//! * [`LocatorExpect`] and [`PageExpect`] are assertions that retry until they
//!   hold.
//! * [`HarRecorder`] records a tab's network traffic as a HAR file
//!   ([`Page::start_har`]).
//! * [`TraceRecorder`] records a tab's actions, console and network into a
//!   folder with a viewer to open in a browser ([`Page::start_trace`]).
//!
//! Selectors are plain strings classified the way SeleniumBase classifies
//! them: `"#id"` is CSS, `"//div"` is XPath, `"link=Home"` is a link. Use
//! `Selector` to state the kind
//! explicitly.
//!
//! # Examples
//!
//! ```no_run
//! use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions};
//!
//! # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! let browser = Browser::launch(LaunchOptions::builder().headless(true).build()?).await?;
//! let page = browser.default_page().await?;
//!
//! page.goto("https://seleniumbase.io/simple/login").await?;
//! page.locator("#username").fill("demo_user").await?;
//! page.locator("#password").fill("secret_pass").await?;
//! page.locator("#log-in").click().await?;
//! page.locator("h1").expect().to_contain_text("Welcome").await?;
//!
//! browser.close().await?;
//! # Ok(())
//! # }
//! ```
//!
//! # Testing without a browser
//!
//! With the `test-util` feature, `Browser::new_mocked` returns a browser
//! backed by a scripted `MockCtrl`, so code that drives pages can be tested
//! without launching Chrome.
//!
//! # A webview embedded in an app
//!
//! An app that embeds Chromium (CEF, or WebView2 on Windows) reaches its
//! webview's DevTools agent through a channel in its own process, with no
//! debugging port. [`Browser::over_channel`] drives that page through a
//! [`CdpTransport`] the app implements, and `seleniumbase-rs-stealth` (`StealthPlan`) gives it a
//! fingerprint's script and overrides to send.
//!
//! # Coming from SeleniumBase
//!
//! The Python `sb.cdp` API is a flat set of methods that each take a selector.
//! Here the selector lives in a [`Locator`], so `sb.cdp.click(sel)` is
//! `page.locator(sel).click()`, and `click_if_visible`, `click_nth_element` and
//! the like are compositions such as `page.locator(sel).visible().first()`.
//! The full mapping is in the parity table in the documentation.

mod accessibility;
#[path = "actions/api_client.rs"]
mod api_client;
#[path = "actions/breakpoint.rs"]
mod breakpoint;
mod browser;
#[path = "tabs/controls.rs"]
mod browser_controls;
mod captcha;
#[path = "proto/channel.rs"]
mod channel;
#[path = "proto/client.rs"]
pub(crate) mod client;
#[path = "session/clock.rs"]
mod clock;
#[path = "session/context.rs"]
mod context;
#[path = "session/context_options.rs"]
mod context_options;
#[path = "proto/core/mod.rs"]
pub(crate) mod core;
#[path = "session/coverage.rs"]
mod coverage;
#[path = "session/device_emulation.rs"]
mod device_emulation;
#[path = "session/download.rs"]
mod download;
#[path = "proto/endpoint.rs"]
pub mod endpoint;
#[path = "actions/expect.rs"]
pub(crate) mod expect;
mod frames;
#[cfg(feature = "gui")]
#[path = "captcha/gui.rs"]
pub mod gui_captcha;
#[path = "dom/handles.rs"]
mod handles;
mod har;
pub mod human;
#[path = "actions/inject.rs"]
mod inject;
#[path = "actions/input.rs"]
mod input;
#[path = "actions/intercept.rs"]
mod intercept;
#[path = "actions/intercept_types.rs"]
pub(crate) mod intercept_types;
mod launch;
pub(crate) use launch::DEFAULT_STARTUP_TIMEOUT;
#[path = "dom/locator.rs"]
mod locator;
#[path = "dom/locator_core.rs"]
pub(crate) mod locator_core;
#[path = "actions/messenger.rs"]
pub(crate) mod messenger;
#[cfg(any(test, feature = "test-util"))]
#[path = "proto/mock.rs"]
mod mock;
#[path = "actions/network_mock.rs"]
mod network_mock;
#[path = "dom/page.rs"]
mod page;
#[cfg(feature = "plugins")]
#[path = "hooks/plugin_hooks.rs"]
pub(crate) mod plugin_hooks;
#[cfg(feature = "plugins")]
#[path = "hooks/plugin_network.rs"]
mod plugin_network;
#[path = "session/policy.rs"]
mod policy;
#[path = "session/pool/mod.rs"]
mod pool;
#[path = "proto/proxy_auth.rs"]
mod proxy_auth;
#[path = "dom/resilient.rs"]
pub mod resilient;
#[path = "actions/security_asserts.rs"]
mod security_asserts;
#[path = "session/session_store.rs"]
mod session_store;
#[path = "session/state.rs"]
mod state;
#[path = "proto/sync.rs"]
pub(crate) mod sync;
#[path = "tabs/ops.rs"]
mod tab_ops;
pub(crate) mod tabs;
mod trace;
#[path = "proto/types.rs"]
pub(crate) mod types;
#[path = "trace/video.rs"]
mod video;
#[path = "actions/web_vitals.rs"]
pub(crate) mod web_vitals;
#[path = "session/webauthn.rs"]
mod webauthn;
#[path = "session/webrtc.rs"]
mod webrtc;

#[doc(inline)]
pub use crate::cookie::{Cookie, SameSite};
#[doc(inline)]
pub use accessibility::{
    AXE_CORE_VERSION, AccessibilityCheck, AccessibilityImpact, AccessibilityNode,
    AccessibilityOptions, AccessibilityOptionsBuilder, AccessibilityReport,
    AccessibilityRuleSummary, AccessibilitySource, AccessibilityViolation, WcagLevel,
};
#[cfg(feature = "webdriver")]
pub(crate) use accessibility::{
    AccessibilitySurface, accessibility_report, axe_inject_expression, axe_loaded_expression,
    ensure_accessibility_passes,
};
#[doc(inline)]
pub use api_client::{ApiClient, ApiRequestBuilder, ApiResponse};
#[doc(inline)]
pub use browser::{Browser, NewTabInterception};
#[doc(inline)]
pub use captcha::{Captcha, Evidence, SolveOptions, Solved};
#[cfg(feature = "webdriver")]
pub(crate) use captcha::{Surface as CaptchaSurface, solve as solve_captcha};
#[doc(inline)]
pub use channel::{CdpInbox, CdpRequest, CdpTransport, TransportError};
#[doc(inline)]
pub use client::{CdpEvent, Events};
#[doc(inline)]
pub use clock::{VirtualClock, VirtualTimePolicy};
#[doc(inline)]
pub use context::BrowserContext;
#[doc(inline)]
pub use context_options::{ContextOptions, ContextOptionsBuilder, ContextRoute};
#[doc(inline)]
pub use coverage::{
    CoverageOptions, CoverageRange, FunctionCoverage, JsCoverageRecorder, JsCoverageReport,
    ScriptCoverage,
};
#[doc(inline)]
pub use device_emulation::{DeviceEmulation, DeviceFormFactor, EmulationGuard, TouchSupport};
#[doc(inline)]
pub use endpoint::{
    CHROME_DEVTOOLS_MCP_VERSION, DevToolsEndpoint, PLAYWRIGHT_MCP_VERSION, probe_list,
    probe_version,
};
#[doc(inline)]
pub use expect::{LocatorExpect, PageExpect};
#[doc(inline)]
pub use har::{
    DEFAULT_MAX_CONTENT_BYTES, Har, HarCache, HarCapture, HarContent, HarCookie, HarCreator,
    HarEntry, HarExportFormat, HarLog, HarNameValue, HarOptions, HarPage, HarPageTimings,
    HarPostData, HarRecorder, HarReplayOptions, HarReplayer, HarRequest, HarResponse,
    HarStreamFormat, HarStreamStats, HarStreamWriter, HarTimings, HarUnmatchedPolicy,
    MAX_CONTENT_BYTES, SharedBuffer, export_netscape_cookies, shell_single_quote, stream_to_jsonl,
};
#[cfg(feature = "webdriver")]
pub(crate) use human::PointerSink;
#[doc(inline)]
pub use human::{Behavior, BehaviorBuilder, Human, Humanizer, KeyAction, Rng, Step};
#[doc(inline)]
pub use inject::{InitScriptId, TagSource};
#[doc(inline)]
pub use input::{Button, Key, Keyboard, Mouse};
#[doc(inline)]
pub use intercept::{
    BrowserInterception, Interception, Outcome, Request, ResourceType, Response, Rule, Seen,
};
#[doc(inline)]
pub use launch::{LaunchOptions, LaunchOptionsBuilder, Proxy, WorkerOverrides};
#[doc(inline)]
pub use locator::{CheckState, Locator};
#[doc(inline)]
pub use messenger::{
    MessageOptions, MessageStyle, MessengerLocation, MessengerSettings, MessengerTheme,
};
#[cfg(any(test, feature = "test-util"))]
#[doc(inline)]
pub use mock::{Call, MockCtrl};
#[doc(inline)]
pub use network_mock::NetworkMock;
#[doc(inline)]
pub use page::Page;
#[cfg(feature = "webdriver")]
pub(crate) use page::without_final_return;
#[doc(inline)]
pub use policy::BrowserPolicy;
#[doc(inline)]
pub use pool::{BrowserPool, Lease, PoolOptions, PoolOptionsBuilder, PoolStats};
#[doc(inline)]
pub use resilient::ResilientLocator;
#[doc(inline)]
pub use security_asserts::{
    CookieSecurityFinding, CookieSecurityPolicy, CookieSecurityReport, SecurityHeaderFinding,
    SecurityHeaderPolicy, SecurityHeaderReport,
};
#[doc(inline)]
pub use session_store::{Session, SessionBuilder, SessionStore};
#[doc(inline)]
pub use state::{
    ColorScheme, Cookies, Emulation, Storage, StorageArea, Window, WindowBounds, WindowState,
};
#[doc(inline)]
pub use trace::{Trace, TraceOptions, TraceRecorder};
#[doc(inline)]
pub use types::{
    ElementInfo, ImageFormat, LoadState, MediaOptions, MediaType, NetworkResponseEvent, OffsetFrom,
    PageInfo, PdfOptions, Permission, Point, Rect, ReducedMotion, RoleOptions, ScreenRect,
    ScreenshotOptions, Scroll, SelectBy, State, TextMatch,
};
#[doc(inline)]
pub use video::{
    ScreencastFormat, VideoCapture, VideoFormat, VideoFrame, VideoOptions, VideoRecorder,
};
#[doc(inline)]
pub use web_vitals::{WebVitals, WebVitalsBudget, WebVitalsReport, WebVitalsViolation};
#[doc(inline)]
pub use webauthn::{
    AuthenticatorProtocol, AuthenticatorTransport, Ctap2Version, PresenceSimulation,
    UserVerification, VirtualAuthenticator, VirtualAuthenticatorOptions, WebAuthnCredential,
};
#[doc(inline)]
pub use webrtc::{AddressKind, CandidateKind, IceCandidate, WebRtcReport};
