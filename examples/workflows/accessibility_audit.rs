//! WCAG accessibility auditing with vendored `axe-core` in Pure CDP Mode.

use seleniumbase_rs::sb_cdp::{
    AXE_CORE_VERSION, AccessibilityOptions, Browser, LaunchOptions, WcagLevel,
};

#[seleniumbase_rs::tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    let opts = AccessibilityOptions::builder()
        .wcag_level(WcagLevel::Wcag22Aa)
        .build()?;
    println!("axe-core {AXE_CORE_VERSION} configured for {:?}", opts);

    if std::env::var_os("RUN_LIVE_CHROME").is_none() {
        println!("Set RUN_LIVE_CHROME=1 to run a live accessibility audit.");
        return Ok(());
    }

    let browser = Browser::launch(LaunchOptions::builder().headless(true).build()?).await?;
    let page = browser.default_page().await?;
    page.goto("https://example.com").await?;
    let report = page.accessibility_report_with(&opts).await?;
    println!("Violations: {}", report.violations.len());
    page.assert_accessibility_with(&opts).await?;
    browser.close().await?;
    Ok(())
}
