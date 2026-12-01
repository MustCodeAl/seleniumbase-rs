---
title: "core (Layer 0: Undetected, Humanizer, WebRTC Shield & CDP Primitives)"
sidebarTitle: "Overview"
description: "API reference for Layer 0 of the stealth stack in seleniumbase-rs: binary patching (undetected::patcher), detached process launch (undetected::dprocess), CdpReactor, UC script injection (undetected::uc), low-level CdpClient (browser::devtools), human-paced input (sb_cdp::human), and WebRTC relay shielding."
---

<Badge color="blue">Layer 0: core</Badge> <Badge color="green">Pure Rust (always compiled)</Badge>

Layer 0 lives directly inside **`seleniumbase-rs`** (`crate::undetected`, `crate::sb_cdp`, and `crate::browser`). It provides the low-level engine mechanisms that work without pulling in `seleniumbase-rs-stealth`:

- **Binary & driver patching** ([`undetected::patcher`](/stealth/api/core/patcher-process)) — removes `cdc_` variables, automation markers, and testing tells from `chromedriver` and cached copies of Chrome/Chromium binaries, and adds stealth launch flags (`engine_spoofing_args()`).
- **Detached launcher & OS repair** ([`undetected::dprocess` & `browser::driver_access`](/stealth/api/core/patcher-process#detached-process-launch--binary-repair)) — spawns processes in their own process group and repairs Unix execute bits, macOS quarantine extended attributes, and ad hoc code signatures after patching.
- **UC scripts, CDP header reactor & DevTools client** ([`undetected::uc`, `undetected::reactor`, `browser::devtools`](/stealth/api/core/uc-reactor-cdp)) — lightweight `UC_STEALTH_SCRIPT` injection, real-time `Fetch.requestPaused` header rewriting (`CdpReactor`), and WebDriver-bridged `CdpClient` helpers that avoid enabling detectable domains such as `Runtime` or `Debugger`.
- **Humanized input & WebRTC leak shielding** ([`sb_cdp::human` & `sb_cdp::webrtc`](/stealth/api/core/human-webrtc)) — minimum-jerk Bézier pointer paths, overshoot/correction, Gaussian typing rhythm with optional self-corrected typos (`Behavior`, `Humanizer`, `Human`), plus relay-only `RTCPeerConnection` enforcement and local ICE leak probing (`Page::shield_webrtc`, `Page::webrtc_report`).

When you also depend on **`seleniumbase-rs-stealth`** (Layers 1–5), `seleniumbase_rs_stealth::client` re-exports Layer 0 modules directly alongside Layer 2 masking (`client::patcher`, `client::dprocess`, `client::reactor`, `client::behavior`, `client::humanize`, `client::cdp`).

<RequestExample>

```rust Combine Layer 0 primitives on Pure CDP
use seleniumbase_rs::sb_cdp::human::Behavior;
use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions};
use seleniumbase_rs::Result;

async fn run_stealth_core() -> Result<()> {
    let options = LaunchOptions::builder()
        .headless(true)
        .shield_webrtc(true)
        .build()?;
    let browser = Browser::launch(options).await?;
    let page = browser.default_page().await?;

    let outcome = async {
        page.goto("https://example.com").await?;
        assert!(page.webrtc_report().await?.is_clean());

        let human = page.human(Behavior::builder().typing_wpm(60.0).seed(42).build()?);
        human.click(&page.locator("a")).await?;
        Ok(())
    }
    .await;

    browser.close().await?;
    outcome
}
```

</RequestExample>

## Module map

| Page | Core module(s) | `seleniumbase_rs_stealth` re-export | Highlights |
|---|---|---|---|
| [Binary patching & process launch](/stealth/api/core/patcher-process) | `seleniumbase_rs::undetected::{patcher, dprocess}`<br/>`seleniumbase_rs::browser::driver_access` | `client::patcher`, `client::dprocess` | `ChromedriverPatcher`, `ChromeBinaryPatcher`, `EnginePatch`, `PatchPreset`, `BinaryMarkerReport`, `start_detached`, `make_runnable` |
| [UC stealth, CdpReactor & DevTools client](/stealth/api/core/uc-reactor-cdp) | `seleniumbase_rs::undetected::{uc, reactor}`<br/>`seleniumbase_rs::browser::devtools` | `client::reactor`, `client::cdp` | `UC_STEALTH_SCRIPT`, `apply_uc_stealth`, `clear_cdc_properties`, `CdpReactor`, `CdpClient`, `DETECTABLE_DOMAINS` |
| [Humanized input & WebRTC shield](/stealth/api/core/human-webrtc) | `seleniumbase_rs::sb_cdp::human`<br/>`seleniumbase_rs::sb_cdp::{Page, LaunchOptionsBuilder}` | `client::behavior`, `client::humanize` | `Behavior`, `BehaviorBuilder`, `Humanizer`, `Human`, `Page::human_click`, `Page::human_type`, `Page::shield_webrtc`, `WebRtcReport` |

## Depend on Layer 0

Layer 0 is always enabled with default `seleniumbase-rs` features (no feature flags and no C/BoringSSL build dependencies required):

```toml Cargo.toml
[dependencies]
seleniumbase-rs = { git = "https://github.com/MustCodeAl/seleniumbase-rs" }
```

## Layer progression

| Layer | Crate / module | Responsibility |
|---|---|---|
| **Layer 0 (core)** | `seleniumbase_rs::{undetected, sb_cdp::human, browser::{devtools, driver_access}}` | Binary patching, detached launch, `CdpReactor`, `CdpClient`, `UC_STEALTH_SCRIPT`, human mouse/typing kinematics, WebRTC relay shield |
| **[Layer 1 (identity)](/stealth/api/identity/overview)** | `seleniumbase_rs_stealth::identity` | Typed `Fingerprint`, `Spoof<T>`, `StealthPolicy`, `BayesianSampler`, `Mimic`, and capture diagnostics |
| **[Layer 2 (client)](/stealth/api/client/overview)** | `seleniumbase_rs_stealth::client` | `StealthLayer` presets, 42-surface `StealthScriptBundle`, `StealthPlan`, and engine extension traits |
| **[Layer 3 (session)](/stealth/api/session/overview)** | `seleniumbase_rs_stealth::session` | `CdpSession`, challenge detection, `ProxyPool`, `CookieJar`, and `Ledger` |
| **[Layers 4–5 (network)](/stealth/api/network/overview)** | `seleniumbase_rs_stealth::network` | TLS/H2/H3 wire emulation, `HttpSession`, and `HybridSession` |
