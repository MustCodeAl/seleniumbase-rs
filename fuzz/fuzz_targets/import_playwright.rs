//! The Playwright and Puppeteer importers must answer any text with a result or an error,
//! never a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use seleniumbase_rs::utilities::importer::{
    ScriptImportOptions, import_playwright, import_puppeteer,
};

fuzz_target!(|source: &str| {
    let options = ScriptImportOptions::default();
    let _ = import_playwright(source, &options);
    let _ = import_puppeteer(source, &options);
});
