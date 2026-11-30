---
title: "ADR 001: Stealth and Fingerprinting Architecture"
sidebarTitle: "001: Stealth architecture"
---

## Status
Accepted

## Context
Python SeleniumBase provides multiple undetected/stealth modes. The Rust port must support a similar capability without relying on Python-specific patches.

## Decision
Implement a layered stealth stack:

1. **Binary patching** (`src/evasion/patcher.rs`) removes `$cdc_` and other automation markers from the chromedriver executable (`ChromedriverPatcher`). `ChromeBinaryPatcher` does the same kind of work on a cached copy of the Chrome binary, for native spoofing (see 7).
2. **Launch arguments and preferences** (`StealthOptions`) disable automation indicators and harden the browser profile.
3. Err(SeleniumBaseError::session_not_started())
4. Err(SeleniumBaseError::session_not_started())
5. Err(SeleniumBaseError::session_not_started())
6. **Profiles** (`src/profile_payloads/`) translate an external anti-detect profile payload into a `BrowserConfig` carrying a concrete `Fingerprint`.
7. Err(SeleniumBaseError::session_not_started())

The pure CDP engine (`src/sb_cdp`, see ADR 002) does not use chromedriver, so layer 1's chromedriver patch does not apply to it. It reuses `safe_cdp_overrides` (the `cdp_overrides` without the proxy credential header) for layer 3 and `session_registry` for layer 4.

This stack works on what a page can read inside the browser. The TLS handshake, the HTTP/2 connection start and the header order are outside it; ADR 003 records how the separate stealth scraping layer handles them.

## Consequences
- Positive: Modular providers are easy to extend and test independently.
- Positive: Native spoofing reduces the amount of injected JavaScript and improves performance.
- Negative: Maintaining parity with evolving anti-bot systems requires ongoing provider updates.
