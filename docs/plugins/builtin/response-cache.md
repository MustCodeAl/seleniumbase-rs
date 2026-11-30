---
title: "response-cache Plugin"
sidebarTitle: "response-cache"
---

<Badge color="blue">Registry: seleniumbase-rs-plugins-builtin</Badge> <Badge color="green">Pure CDP</Badge>

Persistent disk-backed HTTP/browser response cache and URL deduplicator keyed by normalized URL (plus optional `fingerprint_bucket` and `proxy_bucket`), with TTL expiration, atomic `0600` writes, and a 4 MiB entry cap (`MAX_CACHE_ENTRY_BYTES`).

<Visibility for="agents">

Summary for AI exports: `response-cache` (`seleniumbase-rs-plugin-response-cache`, feature `response-cache` in `seleniumbase-rs-plugins-builtin`) caches `2xx` responses matching `url_patterns` via `ResponseCache` / `ResponseCacheConfig { cache_dir, ttl_secs, url_patterns, max_body_bytes, fingerprint_bucket, proxy_bucket }`. Exposes `ResponseCacheStore` with `normalize_key`, `normalize_bucket_key`, `dedup_urls`, `get`, `get_bucketed`, `get_at`, `put`, `put_bucketed`, and `put_at`. Entries are JSON files written atomically at `0600` and reject payloads larger than `MAX_CACHE_ENTRY_BYTES` (`4 MiB`) with `ResponseCacheError::TooLarge`. Add `seleniumbase-rs-plugin-response-cache` directly from `seleniumbase-rs-plugins`.

</Visibility>

## Install

```toml Cargo.toml
[dependencies]
seleniumbase-rs-plugin-response-cache = { git = "https://github.com/MustCodeAl/seleniumbase-rs-plugins" }
```

## Quick start

```rust,no_run
use seleniumbase_rs::plugin_api::{Configurable, PluginSet};
use seleniumbase_rs_plugin_response_cache::ResponseCache;

let cache = ResponseCache::configure(&serde_json::json!({
    "cache_dir": "saved_cache",
    "ttl_secs": 300,
    "url_patterns": ["https://example.com/api/*"],
    "fingerprint_bucket": "win-chrome-1",
    "proxy_bucket": "us-east"
}))?;
let plugins = PluginSet::strict().with(cache)?;
Ok::<(), seleniumbase_rs::plugin_api::PluginError>(())
```

## Store & key isolation

- **Normalized keys**: `ResponseCacheStore::normalize_key(url)` canonicalizes URLs (dropping fragments and normalizing scheme/host case), while `normalize_bucket_key(url, fingerprint_bucket, proxy_bucket)` isolates cached entries across identity and proxy buckets.
- **URL deduplication**: `ResponseCacheStore::dedup_urls(&urls)` deduplicates candidate URL lists by normalized key while keeping original order.
- **Safety limits**: `put` / `put_bucketed` enforce the 4 MiB limit (`MAX_CACHE_ENTRY_BYTES`) and write files via temporary sibling + rename with `0600` permissions on Unix.
