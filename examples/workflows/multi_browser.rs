//! Multi-browser configuration and binary discovery across all supported browsers.

use seleniumbase_rs::browser::binaries;
use seleniumbase_rs::{Browser, BrowserConfig};

fn main() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    let browsers = [
        Browser::Chrome,
        Browser::Chromium,
        Browser::Edge,
        Browser::Firefox,
        Browser::Brave,
        Browser::Opera,
        Browser::Vivaldi,
        Browser::Safari,
        Browser::ChromeForTesting,
        Browser::ChromeHeadlessShell,
    ];

    for browser in browsers {
        let config = BrowserConfig::builder()
            .browser(browser)
            .headless(true)
            .build()?;
        let located = binaries::locate(browser);
        println!(
            "{:?} -> binary={:?}, headless={}",
            config.browser.kind, located, config.browser.headless
        );
    }
    Ok(())
}
