---
title: "Cookies, Identity and Challenges"
sidebarTitle: "Identity and cookies"
---

<Badge color="orange">Experimental</Badge>

## The cookie jar

`scrape::jar::store::CookieJar` is an RFC 6265 cookie store with the RFC 6265bis
rules Chrome ships. It does the storage model of section 5.3 and the header
building of section 5.4, checks domains against the Public Suffix List (`psl`),
and converts to and from CDP cookies. Every function that needs the time takes
`now` in seconds since the Unix epoch.

```rust
use seleniumbase_rs_stealth::session::jar::store::{CookieJar, SiteContext};
use url::Url;

fn demo() -> Result<(), Box<dyn std::error::Error>> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let url = Url::parse("https://shop.example.com/cart")?;

    let mut jar = CookieJar::new();
    jar.receive(&url, "sid=abc; Path=/; Secure; HttpOnly; SameSite=Lax", now);
    let header = jar.header_for(&url, SiteContext::SameSite { top_level: true }, now);
    assert_eq!(header.as_deref(), Some("sid=abc"));
    Ok(())
}
```

Err(SeleniumBaseError::session_not_started())

`CookieJar::from_cdp(&cookies, now)` and `to_cdp(now)` convert to and from the
cookies a CDP browser reports, which is how `CdpSession` moves an identity
between runs.

## Identity, session policy and the identity file

Err(SeleniumBaseError::session_not_started())

```rust
use seleniumbase_rs_stealth::session::passport::identity::{WireMeasurementRef, Identity};
use seleniumbase_rs_stealth::session::io::identity_file;
use seleniumbase_rs_stealth::identity::fingerprint::{Fingerprint, OsType};
use seleniumbase_rs::browser::config::Browser;

async fn demo(now: u64) -> Result<(), Box<dyn std::error::Error>> {
    let fingerprint = Fingerprint::randomized_with_major(OsType::Macos, 7, 155);
    let measurement = WireMeasurementRef { kind: Browser::Chrome, major: 155, os: OsType::Macos };
    let identity = Identity::new(fingerprint, measurement, None, now)?;

    identity_file::save("identity.json", &identity).await?;
    let again = identity_file::load("identity.json").await?;
    drop(again);
    Ok(())
}
```

Things to know:

<AccordionGroup>

<Accordion title="A clearance belongs to the address that earned it" icon="globe">

A clearance cookie is
bound to the exit address, so an identity is used again only through the same
egress. `check_proxy` returns `IdentityError::ProxyMismatch` for any other.
`check_wire_measurement` refuses an identity made for another Chrome major than the
measured one.

</Accordion>

<Accordion title="It never holds a proxy" icon="shield">

A proxy can carry a password, so
`Identity::new` clears it, serialization leaves it out, and `validate`
refuses an identity that has one. `Debug` prints the cookie count and the
egress key only. A clearance records the cookie's name, never its value.

</Accordion>

<Accordion title="The identity file is private" icon="lock">

Err(SeleniumBaseError::session_not_started())

</Accordion>

</AccordionGroup>

Err(SeleniumBaseError::session_not_started())

```rust
use seleniumbase_rs_stealth::session::challenge::mitigation::FetchKind;
use seleniumbase_rs_stealth::session::passport::identity::Identity;
use seleniumbase_rs_stealth::session::passport::policy::{EscalationPolicy, Escalation};

fn demo(identity: &Identity, now: u64) {
    let policy = EscalationPolicy {
        require_clearance_for_http: true,
        ..EscalationPolicy::default()
    };
    // An HTTP session whose identity holds no clearance for the site goes to the browser.
    let step = policy.before_fetch(FetchKind::Http, identity, "example.com", None, now);
    assert!(matches!(step, Escalation::Escalate(_)));
}
```

The defaults are a margin of 120 seconds before a clearance expires, demotion
back to HTTP after a solve, and a preference for HTTP. `after_fetch` turns an
`Mitigation::Escalate` seen in HTTP mode into an escalation and a solved challenge in
the browser into a demotion when the identity now holds a clearance. The tables
are in the module documentation. `CdpSession` stays in the browser and never
applies them. [`HttpSession`](/stealth/advanced/session/http-session) offers `preflight` and `assess` for a
caller that runs its own loop, and [`HybridSession`](/stealth/advanced/session/hybrid-session) applies
them for you.

```mermaid
flowchart LR
  H["HTTP"] -- "Escalate" --> B["Browser"]
  B -- "Demote after a solve, once the identity holds a clearance" --> H
```

*How EscalationPolicy moves a session*

## Challenge detection and mitigation

`scrape::challenge::detect::detect` reads a `ResponseView` (URL, status, headers,
body) and returns a `Detection`: a `ChallengeKind` and the `ChallengeEvidence` behind it.

- The kinds are `None`, `JsChallenge` (a script must run), `Interactive` (a widget
  must be completed), `Blocked` and `RateLimited { retry_after_secs }`.
- The vendors are Cloudflare, DataDome, PerimeterX, Akamai, Imperva, Kasada and
  AWS WAF, with the clearance cookie each one sets (`clearance_cookie(vendor)`;
  Kasada has none).
- A response is a challenge only when it carries an <Tooltip tip="A page shown instead of the content you asked for, such as a check page.">interstitial</Tooltip> marker. A vendor
  header, a CAPTCHA widget on a normal page, or a bare 403 is evidence and
  nothing more. A 429 with no marker is `RateLimited`; the `Retry-After` header
  is read only as a number of seconds, not as a date.
- Only the first 256 KiB of a body is scanned.

`MitigationPolicy::decide(&detection, &AttemptContext)` turns a detection into one
`Mitigation`. It is a pure function; the caller passes the attempt number, the mode,
the streak of challenges the site has shown, whether another egress exists, and
`now`.

| Detection | Decision |
|---|---|
| `None` | `Proceed` |
| Anything else, once `attempt >= max_challenge_attempts` (default 3) | `GiveUp` |
| `RateLimited` | `Cooldown` for `Retry-After` (capped at one hour), or 60 s |
| `Blocked` | `RotateProxy`, or `Cooldown` (900 s by default) when there is nothing to rotate to |
| Script or interactive challenge, HTTP mode | `Escalate` to the browser when it can; otherwise retry, rotate, or give up |
| Script or interactive challenge, browser mode | `Solve`; a streak of 2 rotates the egress (when another exists) and a streak of 3 rotates the profile |

<Warning>

Err(SeleniumBaseError::session_not_started())

</Warning>

## How these types are imported

`CookieJar`, `Identity`, `EscalationPolicy`, `MitigationPolicy`, `Detection`,
`ChallengeKind` and `CountryCode` are re-exported at
`seleniumbase_rs_stealth::session`, so `use seleniumbase_rs_stealth::session::CookieJar`
is the same type as the module paths used above. `identity_file` is not
re-exported: it stays `scrape::runtime::identity_file`. An identity file written
before fingerprint API v2, in the flat layout (`screen_width`, `flags`), no longer
loads. `identity_file::load` reports it as a corrupt file and names no value from
it. Make a new identity.

## Where to go next

<Columns cols={2}>

<Card title="CdpSession" icon="globe" color="#1a85d4" href="/stealth/session/cdp-session">
  The loop that stores these cookies and rotates this identity.
</Card>

<Card title="HttpSession" icon="network-wired" color="#a631be" href="/stealth/advanced/session/http-session">
  The same jar, carried on plain HTTP. Needs `wire`.
</Card>

</Columns>
