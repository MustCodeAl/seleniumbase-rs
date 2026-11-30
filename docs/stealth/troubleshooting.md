---
title: "Troubleshooting stealth"
sidebarTitle: "Troubleshooting"
---

When a site still flags your browser, capture a live fingerprint report and inspect any cross-surface contradictions before tuning individual flags:

```rust,no_run
use seleniumbase_rs_stealth::client::{
    LaunchOptionsFingerprintExt, PageFingerprintExt, StealthLayer,
};
use seleniumbase_rs_stealth::identity::{Fingerprint, OsType};
use seleniumbase_rs_stealth::sb_cdp::{Browser, LaunchOptions};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let expected = Fingerprint::randomized(OsType::Macos, 42);
    let layer = StealthLayer::new(expected.clone());
    let options = LaunchOptions::builder().headless(true).build()?.with_stealth(&layer)?;
    let browser = Browser::launch(options).await?;
    let page = browser.default_page().await?;
    page.goto("https://example.com").await?;

    let diff = page.compare_fingerprint(&expected).await?;
    for contradiction in diff.contradictions() {
        eprintln!("contradiction: {contradiction}");
    }
    browser.close().await?;
    Ok(())
}
```

UC mode has its own list in [Still detected?](/stealth/core/uc-mode#still-detected), and the scraping tools have theirs in [Limits and troubleshooting](/stealth/advanced/session/limits).

<AccordionGroup>

<Accordion title="Still flagged by bot detection" icon="flag">

Err(SeleniumBaseError::session_not_started())

Err(SeleniumBaseError::session_not_started())

</Accordion>

<Accordion title="A value was given and the page does not show it" icon="eye-slash">

**Likely cause.** A later call for the same setting replaced it (`Natural` included), or the profile payload's flag for it is a `natural` word, which beats the values the payload holds.

**Fix.** Read the setting back (`fp.timezone()`), and remove the later call or the `natural` word.

</Accordion>

<Accordion title='`build()` fails with "cannot be Off" or "cannot be Random"' icon="circle-xmark">

**Likely cause.** `Off` was given to a setting with no off state, or `Random` to one with nothing to draw (`proxy`, `oscpu`, `build_id`).

**Fix.** Give a value or leave it `Natural`; the message names the setting.

</Accordion>

<Accordion title='`build()` fails with "no coherent random"' icon="circle-xmark">

**Likely cause.** A random locale, language or position next to a time zone or locale the table of places lacks.

Err(SeleniumBaseError::session_not_started())

</Accordion>

<Accordion title="`navigator.webdriver` still `true`" icon="robot">

**Likely cause.** The bootstrap script did not run: `DriverMode::WebDriver`, or no fingerprint on the config. The `webdriver` provider has no flag that turns it off.

**Fix.** Use `DriverMode::Uc` or `Cdp`, or `Page::apply_fingerprint` on the Pure CDP engine. For driver-level markers, see binary patching.

</Accordion>

<Accordion title="Geolocation is wrong or never answers" icon="location-dot">

**Likely cause.** The `geolocation` setting is `Natural` or `Off`, or there is no CDP session.

**Fix.** Set `.geolocation((lat, lon))` and use `DriverMode::Uc` or `Cdp`. The position grants the permission itself; `Off` refuses it on purpose.

</Accordion>

<Accordion title="Inconsistent locale and time zone" icon="clock">

**Likely cause.** `locale` and `timezone` come from different countries. `validate()` warns about this pair.

**Fix.** Align both, or use `Fingerprint::randomized`, which draws them from one place.

</Accordion>

<Accordion title="WebRTC leaks local IP" icon="network-wired">

**Likely cause.** The policy has no `webrtc_policy` or a looser one, and the `webrtc` setting is `Natural`.

**Fix.** Use `StealthPolicy::balanced()` (the presets do), which keeps `WebRtcPolicy::DisableNonProxiedUdp`, or turn WebRTC `Off`.

</Accordion>

<Accordion title="Two surfaces of the page disagree" icon="code-compare">

**Likely cause.** A setting reaches one surface and not another that reports the same fact: the WebGL renderer was replaced and the WebGPU adapter was not, `navigator.hardwareConcurrency` in the window and not in a worker, `matchMedia` and not the `@media` rules, a phone persona whose pointer is `fine`. A detector needs no fingerprint to see this, only the two readings.

Err(SeleniumBaseError::session_not_started())

</Accordion>

</AccordionGroup>

---

This page was brought up to date with the change that makes a setting one `Spoof`.
