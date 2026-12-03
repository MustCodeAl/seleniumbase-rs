---
title: "UC Stealth, CdpReactor & DevTools Client"
sidebarTitle: "UC, reactor & CDP"
description: "API reference for seleniumbase_rs::undetected::uc, seleniumbase_rs::undetected::reactor, and seleniumbase_rs::browser::devtools::CdpClient."
---

<Badge color="blue">Layer 0: core</Badge> <Badge color="green">Pure Rust</Badge>

When you attach directly to a WebDriver or DevTools session without loading `seleniumbase-rs-stealth`, Layer 0 provides lightweight undetected-chrome scripts (`undetected::uc`), a background `Fetch.requestPaused` header mutator (`undetected::reactor`), and a WebDriver CDP passthrough (`browser::devtools::CdpClient`) designed not to trigger anti-bot domain probes.

---

## Undetected-Chrome CDP helpers (`undetected::uc`)

Also re-exported at the root of `crate::undetected`.

| Item | Signature | Role |
|---|---|---|
| `UC_STEALTH_SCRIPT` | `pub const UC_STEALTH_SCRIPT: &str` | Minimal init script that strips `cdc_` properties from `window` and `document` prototypes and sets `navigator.webdriver = false` on `Navigator.prototype` when not already `false`. |
| `CLEAR_CDC_SCRIPT` | `pub const CLEAR_CDC_SCRIPT: &str` | Inline script evaluated on the current document to delete `cdc_` properties on `window` and `document`. |
| `apply_uc_stealth` | `pub async fn apply_uc_stealth(cdp: &CdpClient) -> Result<(), SeleniumBaseError>` | Registers `UC_STEALTH_SCRIPT` on every new document via `Page.addScriptToEvaluateOnNewDocument`. |
| `clear_cdc_properties` | `pub async fn clear_cdc_properties(cdp: &CdpClient) -> Result<(), SeleniumBaseError>` | Evaluates `CLEAR_CDC_SCRIPT` on the current document via `Runtime.evaluate`. |
| `override_user_agent` | `pub async fn override_user_agent(cdp: &CdpClient, user_agent: &str, platform: Option<&str>, accept_language: Option<&str>) -> Result<(), SeleniumBaseError>` | Calls `Network.setUserAgentOverride` with optional `platform` and `acceptLanguage`. |
| `override_timezone` | `pub async fn override_timezone(cdp: &CdpClient, timezone_id: &str) -> Result<(), SeleniumBaseError>` | Calls `Emulation.setTimezoneOverride`. |
| `override_geolocation` | `pub async fn override_geolocation(cdp: &CdpClient, latitude: f64, longitude: f64, accuracy: Option<f64>) -> Result<(), SeleniumBaseError>` | Calls `Emulation.setGeolocationOverride` (defaults `accuracy` to `100.0`). |

<Tip>
For full 42-surface WebIDL/JS spoofing, seeded canvas/audio noise, Client Hints, and `StealthPolicy` coordination, use [`seleniumbase_rs_stealth::client`](/stealth/api/client/overview).
</Tip>

---

## Background CDP Fetch header mutator (`undetected::reactor`)

`CdpReactor` connects directly to Chrome's debugger WebSocket at `host:port`, enables `Fetch.enable` across `*`, and runs a background Tokio task answering every `Fetch.requestPaused` event with `header_overrides` merged into outgoing request headers. Dropping `CdpReactor` aborts the background task automatically.

Also re-exported as `seleniumbase_rs_stealth::client::reactor::CdpReactor`.

| Method | Signature | Role |
|---|---|---|
| `CdpReactor::start` | `pub async fn start(host: &str, port: u16, header_overrides: HashMap<String, String>) -> Result<Self, SeleniumBaseError>` | Discovers the debugger WebSocket, enables `Fetch`, and spawns the paused-request responder task. |
| `CdpReactor::stop` | `pub fn stop(&mut self)` | Aborts the background reactor task immediately. |

```rust Rewrite Accept-Language across all paused requests
use std::collections::HashMap;
use seleniumbase_rs::undetected::CdpReactor;
use seleniumbase_rs::Result;

async fn attach_header_reactor(port: u16) -> Result<CdpReactor> {
    let mut headers = HashMap::new();
    headers.insert("Accept-Language".to_owned(), "en-US,en;q=0.9".to_owned());
    CdpReactor::start("127.0.0.1", port, headers).await
}
```

On Pure CDP (`sb_cdp::Page`), per-page request interception and header/body rewriting are built directly into [`Page::intercept`](/api/pure-cdp/network).

---

## Safe DevTools client (`browser::devtools`)

`BrowserSession::devtools()` returns a `CdpClient` backed by the WebDriver `/goog/cdp/execute` passthrough, using the same `ErrorKind::CdpDriver` error shape as `sb_cdp::Page::execute`.

Also re-exported as `seleniumbase_rs_stealth::client::cdp`.

### Why `DETECTABLE_DOMAINS` stay disabled

Calling `<Domain>.enable` on certain CDP domains causes Chromium to emit console/execution-context/DOM events over the DevTools channel — which bot-detection scripts probe for (for example by logging objects with custom `getter` properties that only fire when a DevTools serializer inspects them).

- `DETECTABLE_DOMAINS`: `["Runtime", "DOM", "Log", "Debugger", "Profiler"]`
- `is_detectable_enable(method: &str) -> bool`: returns `true` for any `<Domain>.enable` in `DETECTABLE_DOMAINS`.
- `CdpClient::enable_default_domains(&self)` enables only `Page.enable` and `Network.enable`. One-shot commands like `Runtime.evaluate` work without calling `Runtime.enable`.
- Calling `CdpClient::execute` with a detectable `.enable` logs a warning, while still forwarding the command if you asked for it explicitly.

### `CdpClient` methods

| Method | Signature | Role |
|---|---|---|
| `execute` | `pub async fn execute(&self, method: &str, params: Value) -> Result<Value, SeleniumBaseError>` | Raw CDP command matching `sb_cdp::Page::execute`, warning on detectable `.enable` calls. |
| `add_init_script` | `pub async fn add_init_script(&self, script: &str) -> Result<(), SeleniumBaseError>` | Sends `Page.addScriptToEvaluateOnNewDocument`. |
| `enable_default_domains` | `pub async fn enable_default_domains(&self) -> Result<(), SeleniumBaseError>` | Enables `Page` and `Network` only. |
| `clear_cache` | `pub async fn clear_cache(&self) -> Result<(), SeleniumBaseError>` | Sends `Network.clearBrowserCache`. |
| `clear_cookies` | `pub async fn clear_cookies(&self) -> Result<(), SeleniumBaseError>` | Sends `Network.clearBrowserCookies`. |
| `cookies` | `pub async fn cookies(&self, url: &str) -> Result<Value, SeleniumBaseError>` | Sends `Network.getCookies` scoped to `url`. |
| `mouse_click` | `pub async fn mouse_click(&self, x: f64, y: f64) -> Result<(), SeleniumBaseError>` | Dispatches `mouseMoved`, `mousePressed`, and `mouseReleased` at viewport coordinates. |
| `keyboard_insert_text` | `pub async fn keyboard_insert_text(&self, text: &str) -> Result<(), SeleniumBaseError>` | Sends `Input.insertText` without synthetic key events. |
