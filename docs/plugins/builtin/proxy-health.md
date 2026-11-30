---
title: "proxy-health Plugin"
sidebarTitle: "proxy-health"
---

<Badge color="blue">Registry: seleniumbase-rs-plugins-builtin</Badge> <Badge color="green">Pure CDP</Badge>

Tracks per-proxy health across browser responses, applies exponential cooldowns when thresholds trip (`Degraded`, `Banned`), rotates healthy proxies onto new contexts (`ContextSettings::proxy`), swaps bound proxies per profile without discarding session state, and records a bounded redacted `EgressLedgerEntry` ledger.

<Visibility for="agents">

Summary for AI exports: `proxy-health` (`seleniumbase-rs-plugin-proxy-health`, feature `proxy-health` in `seleniumbase-rs-plugins-builtin`) monitors HTTP status codes (`bad_statuses`, default `[403, 429, 503]`), challenge body markers, timeouts, and network failures via `record_signal_at` and `record_success`. Tracks `ProxyHealthStatus::{Healthy, Degraded, Banned}`, picks candidates via `next_healthy_at`, manages profile bindings via `bind_profile`, `proxy_for_profile`, `swap_proxy_for_profile`, and keeps up to `MAX_LEDGER_ENTRIES` (`4_096`) credential-redacted `EgressLedgerEntry` items exposed via `ledger()` and `drain_ledger()`. Add `seleniumbase-rs-plugin-proxy-health` directly from `seleniumbase-rs-plugins`.

</Visibility>

## Install

```toml Cargo.toml
[dependencies]
seleniumbase-rs-plugin-proxy-health = { git = "https://github.com/MustCodeAl/seleniumbase-rs-plugins" }
```

## Quick start

```rust,no_run
use seleniumbase_rs::plugin_api::{Configurable, PluginSet};
use seleniumbase_rs_plugin_proxy_health::ProxyHealth;

let health = ProxyHealth::configure(&serde_json::json!({
    "proxies": [
        "http://user:pass@proxy1.example:8080",
        "http://user:pass@proxy2.example:8080"
    ],
    "degrade_threshold": 1,
    "ban_threshold": 3,
    "base_backoff_ms": 5000,
    "max_backoff_ms": 300000
}))?;
let plugins = PluginSet::strict().with(health)?;
Ok::<(), seleniumbase_rs::plugin_api::PluginError>(())
```

## Egress ledger & profile swapping

- **Bounded redacted ledger**: `ledger()` and `drain_ledger()` return `Vec<EgressLedgerEntry>` (`url`, `status`, redacted `proxy`, `timestamp_epoch_ms`, `status_after`), capped at `MAX_LEDGER_ENTRIES` (`4_096`). Credentials in proxy URLs are stripped before storage.
- **Profile bindings**: `bind_profile(profile, proxy)`, `proxy_for_profile(profile)`, and `swap_proxy_for_profile(profile, now_ms)` rotate an active profile onto the next healthy proxy without tearing down saved profile state.
- **Signals & states**: `record_signal_at(proxy, signal, now_ms)` accepts `SignalKind::{HttpStatus, ChallengePage, Timeout, NetworkFailed, Denied}`, and `status_at(proxy, now_ms)` / `next_healthy_at(now_ms)` report `ProxyHealthStatus::{Healthy, Degraded, Banned}`.
