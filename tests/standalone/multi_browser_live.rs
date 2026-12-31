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
            .expect("build instance");
        let browser = CdpBrowser::launch(opts).await.expect("launch instance");
        let page = browser
            .default_page()
            .await
            .expect("default page should succeed");
        page.goto("about:blank").await.expect("goto should succeed");
        browser.close().await.expect("close handle");
    }

    if binaries::locate(Browser::Firefox).is_some() {
        let ff = FirefoxBidiBrowser::launch(FirefoxBidiOptions::builder().headless(true).build())
            .await
            .expect("launch instance");
        if let Some(ctx) = ff.default_context().map(str::to_owned) {
            ff.navigate(&ctx, "about:blank")
                .await
                .expect("navigate page");
        }
        ff.close().await.expect("close handle");
    } else {
        eprintln!("skipping Firefox BiDi: Firefox binary not installed");
    }
}
