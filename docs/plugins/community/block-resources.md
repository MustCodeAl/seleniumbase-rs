---
title: "block-resources Plugin"
sidebarTitle: "block-resources"
---

<Badge color="purple">Community plugin</Badge> <Badge color="gray">Chromium only</Badge>

A community seleniumbase-rs plugin that stops pages from loading selected resource types or URL patterns.

Blocking images, fonts or media makes pages load faster and use less data in
tests and scrapers that do not look at them. It uses the Chrome DevTools
Protocol (`Network.setBlockedURLs`) and declarative network interception rules,
so it needs a Chromium-based browser.

<Card color="#1a85d4" title="Quick reference" icon="ban">

Plugin name: `block-resources` (community plugin crate `seleniumbase-rs-plugin-block-resources`). Needs a Chromium browser.

Err(SeleniumBaseError::session_not_started())

</Card>

<Visibility for="agents">

Err(SeleniumBaseError::session_not_started())

</Visibility>

```sh Terminal
cargo add seleniumbase-rs-plugin-block-resources --git https://github.com/MustCodeAl/seleniumbase-rs-plugins
```

<Note>

Install it from the same revision of the plugins repository that your
seleniumbase-rs pins; see [Installing a plugin](/plugins/guide#installing-a-plugin).

</Note>

## Use it

```rust
use seleniumbase_rs_plugin::PluginSet;
use seleniumbase_rs_plugin_block_resources::BlockResources;

let plugins = PluginSet::new().with(BlockResources::images_and_fonts())?;
assert_eq!(plugins.names(), ["block-resources"]);
Ok::<(), seleniumbase_rs_plugin::PluginError>(())
```

Give the set to `LaunchOptionsBuilder::plugins`, as shown in the
[Browser Plugins guide](/plugins/guide#using-a-plugin).

## Constructors

| Constructor | Blocks |
|---|---|
| `BlockResources::images_and_fonts()` | Images (`*.png`, `*.jpg`, `*.jpeg`, `*.gif`, `*.webp`, `*.avif`, `*.svg`, `*.ico`) and web fonts (`*.woff`, `*.woff2`, `*.ttf`, `*.otf`) plus `ResourceKind::Image` & `ResourceKind::Font` |
| `BlockResources::media()` | Audio and video files (`*.mp4`, `*.webm`, `*.mp3`, `*.ogg`, `*.wav`, `*.m4a`) plus `ResourceKind::Media` |
| `BlockResources::stylesheets()` | CSS stylesheets (`*.css`) plus `ResourceKind::Stylesheet` |
| `BlockResources::all()` | Images, web fonts, media, and stylesheets by both `ResourceKind` and extension |
| `BlockResources::kinds(...)` | Declarative CDP `ResourceKind` blocking (`Image`, `Font`, `Media`, `Stylesheet`, `Script`, `Xhr`, `Fetch`, `WebSocket`, `Other`), catching extensionless CDN URLs like `/_next/image?url=...` |
| `BlockResources::new(kinds, patterns)` | Custom combination of `ResourceKind` filters and URL wildcard patterns |
| `BlockResources::patterns(...)` | URLs that match these patterns, such as `*://ads.example.com/*` (`*` matches anything) |

Use `blocked_kinds()` and `blocked_patterns()` to inspect configured filters.

## Options

Configure through `[plugins.block-resources]` in `sbase_config.toml` or `--plugin-opt`:

- **`preset`**: `"images-and-fonts"` (default), `"media"`, `"stylesheets"`, or `"all"`.
- **`strip`** (alias **`kinds`**): Array of resource kinds (`"image"`, `"font"`, `"media"`, `"stylesheet"`, `"script"`, `"xhr"`, `"fetch"`, `"websocket"`, `"other"`).
- **`patterns`**: Array of URL wildcard patterns.

## How it works

Err(SeleniumBaseError::session_not_started())

```mermaid
sequenceDiagram
    participant S as PluginSet
    participant P as block-resources
    participant T as Tab
    S->>P: on_page_created
    P->>T: Network.enable
    P->>T: Network.setBlockedURLs { urls: patterns }
```

*What block-resources sends to every tab*
