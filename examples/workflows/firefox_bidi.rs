//! Driverless Firefox WebDriver BiDi example (no `geckodriver` binary required).

use seleniumbase_rs::firefox_bidi::{BidiAuthAction, FirefoxBidiBrowser, FirefoxBidiOptions};
use seleniumbase_rs::json::json;

#[seleniumbase_rs::tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    let options = FirefoxBidiOptions::builder().headless(true).build();
    println!(
        "Firefox BiDi options configured: headless={}, port={}",
        options.is_headless(),
        options.debugging_port()
    );

    // To run against a local Firefox installation, remove the early return:
    if std::env::var_os("RUN_LIVE_FIREFOX").is_none() {
        println!("Set RUN_LIVE_FIREFOX=1 to launch Firefox via driverless BiDi.");
        return Ok(());
    }

    let browser = FirefoxBidiBrowser::launch(options).await?;
    let ctx = match browser.default_context() {
        Some(id) => id.to_owned(),
        None => browser.create_context("tab").await?,
    };
    let preload_id = browser
        .add_preload_script("() => { globalThis.__bidiReady = true; }")
        .await?;
    let intercept_id = browser
        .add_intercept(
            &["authRequired"],
            &[json!({ "type": "string", "pattern": "https://example.com/*" })],
        )
        .await?;
    browser.navigate(&ctx, "https://example.com").await?;
    let ready = browser
        .evaluate(&ctx, "globalThis.__bidiReady", false)
        .await?;
    println!("BiDi preload check: {ready}");
    let _ = BidiAuthAction::Default;
    browser.remove_intercept(&intercept_id).await?;
    browser.remove_preload_script(&preload_id).await?;
    browser.close().await?;
    Ok(())
}
