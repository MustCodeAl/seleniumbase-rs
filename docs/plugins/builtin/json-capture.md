---
title: "json-capture Plugin"
sidebarTitle: "json-capture"
---

<Badge color="blue">Registry: seleniumbase-rs-plugins-builtin</Badge> <Badge color="green">Pure CDP</Badge>

Captures matching JSON API responses as pages load, streams parsed payloads to a [`Sink`](/plugins/api/tasks), and registers URL-keyed replay stubs that can optionally block matching live requests during playback.

<Visibility for="agents">

Summary for AI exports: `json-capture` (`seleniumbase-rs-plugin-json-capture`, feature `json-capture` in `seleniumbase-rs-plugins-builtin`) is a pure CDP plugin that observes `2xx`/JSON responses matching `url_patterns` up to `max_body_bytes` (default `DEFAULT_MAX_BODY_BYTES` = 1 MiB, hard cap `MAX_BODY_CAP_BYTES` = 16 MiB), parses valid JSON into `CapturedJson { url, method, status, mime, body }`, streams records to an optional `Sink` via `with_sink`, and supports offline replay via `register_stub`, `stub_for`, `load_captured_into_replay`, `captured`, `drain_captured`, and `block_live_on_replay`. Add `seleniumbase-rs-plugin-json-capture` directly from `seleniumbase-rs-plugins`.

</Visibility>

## Install

`seleniumbase-rs-plugin-json-capture` ships in the `seleniumbase-rs-plugins` workspace (`seleniumbase-rs-plugins-builtin` feature `json-capture`). Add it directly in `Cargo.toml`:

```toml Cargo.toml
[dependencies]
seleniumbase-rs-plugin-json-capture = { git = "https://github.com/MustCodeAl/seleniumbase-rs-plugins" }
```

## Quick start

```rust,no_run
use seleniumbase_rs::plugin_api::PluginSet;
use seleniumbase_rs_plugin_json_capture::{JsonCapture, JsonCaptureConfig};

let capture = JsonCapture::configure(&serde_json::json!({
    "url_patterns": ["*/api/*"],
    "max_body_bytes": 1_048_576,
    "block_live_on_replay": false
}))?;
let plugins = PluginSet::strict().with(capture)?;
Ok::<(), seleniumbase_rs::plugin_api::PluginError>(())
```

## Configuration & methods

| Field / Method | Default / Signature | Description |
|---|---|---|
| `url_patterns` | `["*"]` | URL glob patterns inspected during `on_response` |
| `max_body_bytes` | `1_048_576` (cap `16 MiB`) | Maximum captured body size per JSON response |
| `block_live_on_replay` | `false` | When `true`, blocks live requests that already have a registered replay stub |
| `headers` | `{}` | Optional request headers added to matching requests |
| `with_sink(sink)` | `Arc<dyn Sink>` | Streams each captured JSON record as a JSON line |
| `captured()` / `drain_captured()` | `Vec<CapturedJson>` | Read or drain captured payloads |
| `register_stub(pattern, status, body)` | — | Register a mocked JSON response for `pattern` |
| `stub_for(url)` | `Option<CapturedJson>` | Look up a matching registered stub for `url` |
| `load_captured_into_replay()` | `usize` | Populate replay stubs from currently captured records |
