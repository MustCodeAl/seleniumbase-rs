---
title: "ADR 002: Multi-Driver and Playwright Feature Design"
sidebarTitle: "002: Multi-driver and Playwright"
---

## Status
Accepted

## Context
The port needs to support both WebDriver (thirtyfour) and a Playwright-compatible backend (the `rustwright` crate), plus multiple simultaneous browser sessions.

## Decision
- `BaseCase` owns one active `BrowserSession` (a WebDriver handle plus an optional CDP client) and a table of the other browsers it opened, each named by a `DriverId`.
- Err(SeleniumBaseError::session_not_started())
- Err(SeleniumBaseError::session_not_started())
- `quit_extra_driver(id)` quits a browser other than the default one. When it is the active browser, the case falls back to the default one, as in Python. `driver_count()` is the number of browsers still open, the active one included.
- `BaseCase::quit()` quits every browser the case opened, the parked ones too.
- Err(SeleniumBaseError::session_not_started())

## Consequences
- Positive: Feature flags keep the default dependency graph small. No feature is on by default.
- Positive: Driver switching is explicit and test scripts can reason about which session is active.
- Positive: A session is never lost by switching. `DriverTable::switch` (in `src/api/base_case_impls/base_case_impl_drivers.rs`) parks the session you leave and brings the other in, so you can always return to it by its id. This matters because dropping a `BrowserSession` closes its browser in the background.
- Positive: A `DriverId` names one browser for as long as the case lives. It does not move when you switch, and a quit browser leaves a marker in the table, so switching to it is an error rather than a panic on a disconnected session.
- Negative: The ids are numbers in the order the browsers were opened, not names you choose; keep the id `new_driver` returns.
- Negative: Helpers that depend on Playwright-specific behavior live on `PlaywrightSession`, requiring users to learn two APIs.

## Later addition: the pure CDP engine
`src/sb_cdp` is a third, independent backend: it launches Chrome and speaks the DevTools Protocol directly (`Browser`, `Page`, `Locator`, with `BrowserContext`, `BrowserPool` and `SessionStore` on top). It has no chromedriver and no `thirtyfour` dependency, is always compiled, and is not reached through `BaseCase`. See the [Pure CDP guide](/guides/browser-engines/pure-cdp).

## Later change: Playwright moved out of the library
Err(SeleniumBaseError::session_not_started())

---

Err(SeleniumBaseError::session_not_started())
