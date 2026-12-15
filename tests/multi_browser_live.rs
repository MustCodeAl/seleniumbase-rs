//! Live multi-browser smoke tests (`#[ignore]`).
//!
//! Gracefully skips any browser binary not installed on the current machine.

use seleniumbase_rs::Browser;
use seleniumbase_rs::browser::binaries;
use seleniumbase_rs::firefox_bidi::{FirefoxBidiBrowser, FirefoxBidiOptions};
use seleniumbase_rs::sb_cdp::{Browser as CdpBrowser, LaunchOptions};

#[tokio::test]
#[ignore = "requires local browser binaries"]
async fn multi_browser_live_smoke_skips_absent_browsers() {
    for kind in [
        Browser::Chrome,
        Browser::Chromium,
        Browser::Edge,
        Browser::Brave,
    ] {
        let Some(binary) = binaries::locate(kind) else {
            eprintln!("skipping {kind:?}: binary not installed");
            continue;
        };
        let opts = LaunchOptions::builder()
            .headless(true)
            .executable_path(binary)
            .build()
            .unwrap();
        let browser = CdpBrowser::launch(opts).await.unwrap();
        let page = browser.default_page().await.unwrap();
        page.goto("about:blank").await.unwrap();
        browser.close().await.unwrap();
    }

    if binaries::locate(Browser::Firefox).is_some() {
        let ff = FirefoxBidiBrowser::launch(FirefoxBidiOptions::builder().headless(true).build())
            .await
            .unwrap();
        if let Some(ctx) = ff.default_context().map(str::to_owned) {
            ff.navigate(&ctx, "about:blank").await.unwrap();
        }
        ff.close().await.unwrap();
    } else {
        eprintln!("skipping Firefox BiDi: Firefox binary not installed");
    }
}
