//! Isolated browser contexts: separate cookies, storage and cache in one Chrome.
//!
//! A [`BrowserContext`] is what an incognito window is: tabs opened in it share
//! nothing with tabs in the default profile or in any other context, and
//! disposing it throws everything away. It is far cheaper than a second Chrome
//! process, which is why `BrowserPool` hands one out per
//! lease.
//!
//! # Examples
//!
//! ```no_run
//! use seleniumbase_rs::sb_cdp::Browser;
//!
//! # async fn demo(browser: Browser) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! let context = browser.new_context().await?;
//! let page = context.new_page_at("https://example.com").await?;
//! // ... cookies set here are invisible to every other tab ...
//! context.dispose().await?;
//! # Ok(())
//! # }
//! ```

pub use super::handles::BrowserContext;
