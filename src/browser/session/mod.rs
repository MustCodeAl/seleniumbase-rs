//! `BrowserSession`: a WebDriver session, its optional CDP client and its
//! optional auto-started driver process.
//!
//! The struct and its accessors live here; the methods are grouped by concern
//! in the submodules, each an `impl BrowserSession` block:
//!
//! * `connect`: starting a session, a leased one, or a direct CDP attachment;
//! * `lifecycle`: `reconnect`, `quit` and the cleanup on drop;
//! * `loopback_http`: pooled HTTP/1.1 keep-alive transport for loopback WebDriver endpoints;
//! * `launch`: what is done before a WebDriver session exists (the driver, the
//!   browser program, the virtual screen);
//! * `capabilities`: the capabilities each browser is asked for;
//! * `navigation`, `elements`, `waits`, `page`: what a test does in the page;
//! * `cdp`, `fingerprint`, `emulation`: DevTools, the fingerprint, the ad block
//!   and the phone emulation;
//! * `plugins`: browser plugins (feature `plugins`).

mod bidi;
mod browser_session;
mod capabilities;
mod cdp;
mod connect;
#[path = "ops/elements.rs"]
mod elements;
mod emulation;
mod entry;
mod launch;
mod lifecycle;
mod loopback_http;
#[path = "ops/navigation.rs"]
mod navigation;
#[path = "ops/page.rs"]
mod page;
#[cfg(feature = "plugins")]
mod plugins;
mod pure_cdp;
#[path = "ops/waits.rs"]
mod waits;

pub use bidi::{
    AuthAction, AuthCredentials, BidiNetworkEvent, BidiUrlPattern, DEFAULT_BIDI_BUFFER_SIZE,
    ForcedColorsModeTheme, GeolocationCoordinates, InterceptGuard, InterceptPhase, PreloadScriptId,
    RequestId, WebDriverBidiPolicyHandle,
};
pub use browser_session::BrowserSession;
