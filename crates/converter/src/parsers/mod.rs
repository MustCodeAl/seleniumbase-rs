//! Parsers for Selenium IDE, Playwright, Puppeteer / Recorder JSON, and Python SeleniumBase.

pub mod common;
pub mod playwright;
mod playwright_locators;
pub mod puppeteer;
pub mod python_sb;
mod python_sb_methods;
mod selectors;
pub mod selenium_ide;
mod selenium_ide_util;
mod statements;

pub use playwright::parse_playwright;
pub use puppeteer::parse_puppeteer;
pub use python_sb::parse_python_sb;
pub use selenium_ide::parse_selenium_ide;
