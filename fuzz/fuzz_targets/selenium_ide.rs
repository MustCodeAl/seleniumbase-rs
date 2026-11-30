//! A Selenium IDE HTML file, however malformed, must parse into commands without panicking.
#![no_main]

use libfuzzer_sys::fuzz_target;
use seleniumbase_rs::utilities::selenium_ide::parse_ide_html;

fuzz_target!(|html: &str| {
    let _ = parse_ide_html(html);
});
