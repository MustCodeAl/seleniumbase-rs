---
title: "Humanized Input & WebRTC Shield"
sidebarTitle: "Human input & WebRTC"
description: "API reference for seleniumbase_rs::sb_cdp::human (Behavior, Humanizer, Human, bezier_mouse_path, keystroke_delays) and Pure CDP WebRTC shielding (shield_webrtc, webrtc_report, WebRtcPolicy)."
---

<Badge color="blue">Layer 0: core</Badge> <Badge color="green">Pure Rust</Badge>

`seleniumbase_rs::sb_cdp::human` simulates human pointer kinematics and typing cadence on top of Pure CDP trusted input events (`Input.dispatchMouseEvent` / `Input.dispatchKeyEvent`). Alongside it, `seleniumbase_rs::sb_cdp` provides built-in WebRTC leak protection and ICE candidate probing.

Also re-exported as `seleniumbase_rs_stealth::client::{behavior, humanize}`.

---

## Configuring a simulated person (`Behavior` & `BehaviorBuilder`)

`Behavior` (`Debug`, `Clone`, `Copy`, `PartialEq`, `Default`) defines typing speed, burst variability, optional typo-and-correction frequency, pointer speed multiplier, overshoot probability, and an optional PRNG seed for deterministic replay in tests.

`Behavior::default()` configures a 55 WPM typist (`variability = 0.35`, `typo_rate = 0.0`, `pointer_speed = 1.0`, `overshoot = 0.2`, entropy-seeded).

### Builder validation (`BehaviorBuilder::build`)

| Setter | Signature | Valid range & default |
|---|---|---|
| `typing_wpm` | `pub fn typing_wpm(self, wpm: f64) -> Self` | `5.0..=400.0` (default `55.0`; 5 chars/word) |
| `typing_variability` | `pub fn typing_variability(self, fraction: f64) -> Self` | `0.0..=1.5` (default `0.35`) |
| `typo_rate` | `pub fn typo_rate(self, probability: f64) -> Self` | `0.0..=0.2` (default `0.0`) |
| `pointer_speed` | `pub fn pointer_speed(self, factor: f64) -> Self` | `0.1..=5.0` (default `1.0`) |
| `overshoot` | `pub fn overshoot(self, probability: f64) -> Self` | `0.0..=1.0` (default `0.2`) |
| `seed` | `pub fn seed(self, seed: u64) -> Self` | Optional `u64` deterministic seed |
| `build` | `pub fn build(self) -> Result<Behavior, SeleniumBaseError>` | Returns `ErrorKind::InvalidConfig` if any value is out of range or non-finite. |

Inspect the resolved typing interval with `behavior.mean_keystroke_ms() -> f64`.

---

## Driving a page (`Page::human`, `Human`, `Page::human_*`)

Calling `page.human(behavior)` returns a `Human` (`Debug`, `Clone`). Cloning `Human` shares the pointer position and `Humanizer` PRNG state across clones so consecutive actions continue smoothly from where the cursor last landed.

| Method | Signature | Behaviour |
|---|---|---|
| `Page::human` | `pub fn human(&self, behavior: Behavior) -> Human` | Creates a human input actor attached to `self`. |
| `Page::human_click` | `pub async fn human_click(&self, selector: &str) -> Result<(), SeleniumBaseError>` | Convenience shorthand: `self.human(Behavior::default()).click(&self.locator(selector)).await`. |
| `Page::human_type` | `pub async fn human_type(&self, selector: &str, text: &str) -> Result<(), SeleniumBaseError>` | Convenience shorthand: `self.human(Behavior::default()).type_text(&self.locator(selector), text).await`. |
| `Human::move_to` | `pub async fn move_to(&self, to: Point, target_width: f64) -> Result<(), SeleniumBaseError>` | Moves along a minimum-jerk Bézier curve (with physiological hand tremor and occasional overshoot) following Fitts's law timing for `target_width`. |
| `Human::click` | `pub async fn click(&self, target: &Locator) -> Result<(), SeleniumBaseError>` | Scrolls `target` into view, picks a normally-distributed point inside its box, moves there, presses, dwells naturally, and releases. |
| `Human::click_at` | `pub async fn click_at(&self, aim: Point, tolerance: f64) -> Result<Point, SeleniumBaseError>` | Clicks near `aim` within a square of side `tolerance` (useful inside cross-origin frames or canvas UIs) and returns the clicked `Point`. |
| `Human::drag` | `pub async fn drag(&self, press: Point, release: Point, tolerance: f64) -> Result<(), SeleniumBaseError>` | Moves near `press`, holds the left button down across a human drag path to `release`, and releases. |
| `Human::type_text` | `pub async fn type_text(&self, target: &Locator, text: impl AsRef<str>) -> Result<(), SeleniumBaseError>` | Clicks `target`, pauses for a natural reaction delay, then types `text` via `type_focused`. |
| `Human::type_focused` | `pub async fn type_focused(&self, text: impl AsRef<str>) -> Result<(), SeleniumBaseError>` | Types `text` with bursty Gaussian cadence, punctuation pauses, and optional self-corrected typos into the focused element. |
| `Human::scroll_by` | `pub async fn scroll_by(&self, dy: f64) -> Result<(), SeleniumBaseError>` | Scrolls vertically by `dy` pixels (`< 0.0` scrolls up) using eased mouse-wheel notches. |

---

## Pure-logic planner (`Humanizer`, `Rng`, `humanize`)

When you only need trajectories, delays, or keystroke schedules without driving a live CDP page (for custom backends or WebDriver dispatch):

### `Humanizer` (`sb_cdp::human::behavior`)

| Item | Signature | Role |
|---|---|---|
| `Humanizer::new` | `pub fn new(behavior: Behavior) -> Self` | Initializes PRNG from `behavior.seed` or OS entropy. |
| `behavior` | `pub fn behavior(&self) -> &Behavior` | Returns the configured `Behavior`. |
| `mouse_path` | `pub fn mouse_path(&mut self, from: Point, to: Point, target_width: f64) -> Vec<Step>` | Generates `Step { at: Point, wait: Duration }` trajectory samples. |
| `target_point` | `pub fn target_point(&mut self, rect: Rect) -> Point` | Samples a bounded Gaussian landing point inside `rect`. |
| `resting_point` | `pub fn resting_point(&mut self, width: f64, height: f64) -> Point` | Plausible starting cursor location inside the middle region of a viewport. |
| `click_dwell` | `pub fn click_dwell(&mut self) -> Duration` | Button hold duration (~30–160 ms). |
| `reaction` | `pub fn reaction(&mut self) -> Duration` | Reaction pause before typing (~80–450 ms). |
| `typing_plan` | `pub fn typing_plan(&mut self, text: &str) -> Vec<Keystroke>` | Sequence of `Keystroke { action: KeyAction, wait: Duration }` (`KeyAction::Type(char)` / `KeyAction::Backspace`). |
| `scroll_plan` | `pub fn scroll_plan(&mut self, total_dy: f64) -> Vec<WheelNotch>` | Sequence of `WheelNotch { dy: f64, wait: Duration }`. |

### Lightweight seeded helpers (`sb_cdp::human::humanize`)

| Item | Signature | Role |
|---|---|---|
| `Rng` | `Rng::new(seed: u64)` (`from_entropy`, `next_u64`, `pick(&[T])`, etc.) | SplitMix64 PRNG used for reproducible jitter. |
| `bezier_mouse_path` | `pub fn bezier_mouse_path(start: Point, end: Point, steps: u32, seed: u64) -> Vec<Point>` | Deterministic `steps`-point (`>= 2`) cubic Bézier arc from `start` to `end`. |
| `keystroke_delays` | `pub fn keystroke_delays(text: &str, min_ms: u64, max_ms: u64, seed: u64) -> Vec<u64>` | Seeded per-character delays in milliseconds with longer whitespace pauses. |
| `keystroke_delay` | `pub fn keystroke_delay(min_ms: u64, max_ms: u64, seed: u64) -> u64` | Single seeded delay in `[min_ms, max_ms]`. |

---

## WebRTC relay shielding & ICE probe (`sb_cdp::webrtc`)

Even with Chrome's `--force-webrtc-ip-handling-policy` flag (`WebRtcPolicy`), Chromium can still surface `.local` mDNS host candidates to a script opening an `RTCPeerConnection`. Making WebRTC relay-only prevents any local, `.local`, or STUN IP discovery unless an explicit TURN (`turn:` / `turns:`) relay is provided.

### Launch options & per-page controls

| Item | Signature | Role |
|---|---|---|
| `WebRtcPolicy` | `DisableNonProxiedUdp` \| `PublicInterfaceOnly` \| `PublicAndPrivateInterfaces` | Top-level enum (`crate::WebRtcPolicy`) controlling Chrome's `--force-webrtc-ip-handling-policy` launch flag. |
| `LaunchOptionsBuilder::webrtc_policy` | `pub fn webrtc_policy(self, policy: WebRtcPolicy) -> Self` | Passes `--force-webrtc-ip-handling-policy=...` when launching Chrome. |
| `LaunchOptionsBuilder::shield_webrtc` | `pub fn shield_webrtc(self, shield: bool) -> Self` | Wraps `RTCPeerConnection` and `webkitRTCPeerConnection` on every page in the browser as relay-only (stripping non-TURN ICE servers). |
| `Page::shield_webrtc` | `pub async fn shield_webrtc(&self) -> Result<(), SeleniumBaseError>` | Applies the relay-only WebRTC shield to the current tab immediately and across future navigations (`Page.addScriptToEvaluateOnNewDocument`). |
| `Page::webrtc_report` | `pub async fn webrtc_report(&self) -> Result<WebRtcReport, SeleniumBaseError>` | Probes local ICE candidate gathering (zero STUN servers, nothing leaves the machine) and parses every discovered candidate. |

### `WebRtcReport`, `IceCandidate`, `CandidateKind` & `AddressKind`

| Type / item | Variants / methods | Role |
|---|---|---|
| `CandidateKind` | `Host` \| `ServerReflexive` \| `PeerReflexive` \| `Relay` *(non-exhaustive)* | How the ICE candidate was produced. |
| `AddressKind` | `Mdns` \| `Private` \| `Public` *(non-exhaustive)* | Address class revealed (`Mdns` matches `*.local`). |
| `IceCandidate` | Fields: `raw: String`, `kind: CandidateKind`, `address: String`, `address_kind: AddressKind`<br/>Methods: `parse(line: &str) -> Option<Self>`, `leaks(&self) -> bool` | Parses a WebRTC SDP candidate line; `leaks()` is `true` for anything other than `CandidateKind::Relay`. |
| `WebRtcReport` | `new(Vec<IceCandidate>)`, `candidates(&self) -> &[IceCandidate]`, `leaks(&self) -> Vec<&IceCandidate>`, `is_clean(&self) -> bool` | Summarizes gathered candidates and confirms whether the tab leaks any host, `.local`, or public IP address. |
