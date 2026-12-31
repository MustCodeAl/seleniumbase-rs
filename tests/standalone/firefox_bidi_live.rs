//! Live driverless Firefox WebDriver BiDi smoke test (`#[ignore]`).
//!
//! Run with `cargo test --test firefox_bidi_live -- --ignored` when Firefox is installed.

use seleniumbase_rs::Browser;
use seleniumbase_rs::browser::binaries;
use seleniumbase_rs::firefox_bidi::{FirefoxBidiBrowser, FirefoxBidiOptions};

#[tokio::test]
#[ignore = "requires a local Firefox binary"]
async fn driverless_firefox_bidi_live_smoke() {
    if binaries::locate(Browser::Firefox).is_none() {
        eprintln!("skipping driverless_firefox_bidi_live_smoke: Firefox binary not found");
        return;
    }

    let opts = FirefoxBidiOptions::builder().headless(true).build();
    let browser = FirefoxBidiBrowser::launch(opts)
        .await
        .expect("launch instance");
    let ctx = match browser.default_context() {
        Some(existing) => existing.to_owned(),
        None => browser
            .create_context("tab")
            .await
            .expect("create context should succeed"),
    };

    let preload = browser
        .add_preload_script("() => { globalThis.__sbrsBidi = 42; }")
        .await
        .expect("add preload script should succeed");
    browser
        .navigate(&ctx, "about:blank")
        .await
        .expect("navigate page");
    let eval = browser
        .evaluate(&ctx, "globalThis.__sbrsBidi", false)
        .await
        .expect("evaluate script on page");
    assert_eq!(eval["result"]["value"], 42);

    browser
        .remove_preload_script(&preload)
        .await
        .expect("remove preload script should succeed");
    browser.close().await.expect("close handle");
}
