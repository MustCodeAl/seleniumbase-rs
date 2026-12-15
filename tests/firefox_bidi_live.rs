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
    let browser = FirefoxBidiBrowser::launch(opts).await.unwrap();
    let ctx = match browser.default_context() {
        Some(existing) => existing.to_owned(),
        None => browser.create_context("tab").await.unwrap(),
    };

    let preload = browser
        .add_preload_script("() => { globalThis.__sbrsBidi = 42; }")
        .await
        .unwrap();
    browser.navigate(&ctx, "about:blank").await.unwrap();
    let eval = browser
        .evaluate(&ctx, "globalThis.__sbrsBidi", false)
        .await
        .unwrap();
    assert_eq!(eval["result"]["value"], 42);

    browser.remove_preload_script(&preload).await.unwrap();
    browser.close().await.unwrap();
}
