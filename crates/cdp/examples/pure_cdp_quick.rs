//! Lean zero-WebDriver Pure CDP example via `seleniumbase-rs-cdp`.

use seleniumbase_rs_cdp::{Browser, LaunchOptions, tokio};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), seleniumbase_rs_cdp::SeleniumBaseError> {
    let options = LaunchOptions::builder().headless(true).build()?;
    println!(
        "seleniumbase-rs-cdp ready (headless={})",
        options.is_headless()
    );

    if std::env::var_os("RUN_LIVE_CHROME").is_none() {
        return Ok(());
    }

    let browser = Browser::launch(options).await?;
    let page = browser.default_page().await?;
    page.goto("https://example.com").await?;
    println!("Title: {}", page.title().await?);
    browser.close().await?;
    Ok(())
}
