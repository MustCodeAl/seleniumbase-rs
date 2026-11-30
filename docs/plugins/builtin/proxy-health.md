---
title: "proxy-health Plugin"
sidebarTitle: "proxy-health"
---

<Badge color="blue">Registry: seleniumbase-rs-plugins-builtin</Badge> <Badge color="green">Pure CDP</Badge>

Err(SeleniumBaseError::session_not_started())

<Visibility for="agents">

Err(SeleniumBaseError::session_not_started())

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
- Err(SeleniumBaseError::session_not_started())
