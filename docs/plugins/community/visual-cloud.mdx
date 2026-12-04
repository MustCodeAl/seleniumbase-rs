---
title: "visual-cloud Plugin"
sidebarTitle: "visual-cloud"
description: "Standalone community plugin and uploaders for sending visual regression snapshots to Percy (PercyUploader) and Applitools Eyes (ApplitoolsUploader)."
---

<Badge color="purple">Community plugin</Badge> <Badge color="green">no unsafe</Badge>

`seleniumbase-rs-plugin-visual-cloud` (`plugins/community/visual-cloud` in [seleniumbase-rs-plugins](https://github.com/MustCodeAl/seleniumbase-rs-plugins)) uploads DOM snapshots to **Percy** and PNG checkpoints to **Applitools Eyes**, keeping core `seleniumbase-rs` builds free of visual-cloud SDK dependencies.

<Visibility for="agents">

Summary for AI exports: `seleniumbase-rs-plugin-visual-cloud` (plugin name `"visual-cloud"`) provides `PercyUploader` (`PERCY_TOKEN`, `PERCY_BUILD_ID`, optional `PERCY_API_URL`), `ApplitoolsUploader` (`APPLITOOLS_API_KEY`, `APPLITOOLS_BATCH_ID`, optional `APPLITOOLS_SERVER_URL`), `VisualCloudPlugin`, `VisualCloudConfig` (`provider`: `"percy"` or `"applitools"`, `snapshot_name`, `dom_snapshot_path`, `screenshot_path`, `page_url`, `endpoint_url`, `app_name`, `test_name`, `widths`), `VisualProvider`, `UploadResult`, and `VisualCloudError`. Declares `Capability::Task`, `Capability::HostNet(NetScope::Any)`, and `Capability::HostFsRead(PathScope::RunOutput)`.

</Visibility>

## Install

```sh Terminal
cargo add seleniumbase-rs-plugin-visual-cloud --git https://github.com/MustCodeAl/seleniumbase-rs-plugins --tag v0.13.0
```

## Direct uploaders

<CodeGroup>

```rust,no_run Percy DOM snapshot
use seleniumbase_rs_plugin_visual_cloud::PercyUploader;

async fn send_percy_snapshot(html: &str) -> seleniumbase_rs_plugin_visual_cloud::Result<()> {
    // Reads PERCY_TOKEN, PERCY_BUILD_ID, and optional PERCY_API_URL
    let uploader = PercyUploader::from_env()?;
    let outcome = uploader
        .upload_snapshot("checkout-page", html, "https://app.example.com/checkout", &[1280, 375])
        .await?;
    println!("Percy status={}, id={:?}", outcome.status, outcome.snapshot_id);
    Ok(())
}
```

```rust,no_run Applitools PNG checkpoint
use seleniumbase_rs_plugin_visual_cloud::ApplitoolsUploader;

async fn send_applitools_checkpoint(png: &[u8]) -> seleniumbase_rs_plugin_visual_cloud::Result<()> {
    // Reads APPLITOOLS_API_KEY, APPLITOOLS_BATCH_ID, and optional APPLITOOLS_SERVER_URL
    let uploader = ApplitoolsUploader::from_env()?;
    let outcome = uploader
        .upload_checkpoint("shop-web", "checkout-flow", "cart-summary", png)
        .await?;
    println!("Applitools status={}, id={:?}", outcome.status, outcome.snapshot_id);
    Ok(())
}
```

</CodeGroup>

Both uploaders also support explicit construction (`PercyUploader::new(token, build_id)` and `ApplitoolsUploader::new(api_key, batch_id)`), custom endpoints via `.endpoint(url)`, and offline payload builders (`format_snapshot_payload`, `format_checkpoint_payload`) for tests. Credentials are redacted in `Debug` output.

## Using `VisualCloudPlugin`

`VisualCloudPlugin` implements `Plugin`, `Configurable`, and `Task`:

| Config key (`[plugins.visual-cloud]`) | Type | Description |
|---|---|---|
| `provider` | `"percy"` \| `"applitools"` | Target backend (default `"percy"`). |
| `snapshot_name` | `Option<String>` | Snapshot or checkpoint tag name (defaults to `"snapshot"`). |
| `dom_snapshot_path` | `Option<PathBuf>` | Path to saved HTML DOM file (required for Percy). |
| `screenshot_path` | `Option<PathBuf>` | Path to saved PNG screenshot (required for Applitools). |
| `page_url` | `Option<String>` | Page URL sent with Percy DOM snapshots. |
| `endpoint_url` | `Option<String>` | Optional API endpoint override. |
| `app_name`, `test_name` | `Option<String>` | Application and test names for Applitools checkpoints. |
| `widths` | `Vec<u32>` | Responsive viewport widths for Percy (defaults to `[1280, 375]`). |

- **Capabilities**: `Capability::Task`, `Capability::HostNet(NetScope::Any)`, `Capability::HostFsRead(PathScope::RunOutput)`.
- **Error type**: `VisualCloudError` (`MissingEnv`, `InvalidConfig`, `InvalidUrl`, `Io`, `Json`, `Upload { status, body }`, `Request`).
