//! The Python importer must turn any text into a result (code, TODOs and diagnostics)
//! without panicking, looping or overflowing its stack.
#![no_main]

use libfuzzer_sys::fuzz_target;
use seleniumbase_rs::utilities::python_importer::{ImportOptions, import_python};

fuzz_target!(|source: &str| {
    let _ = import_python(source, &ImportOptions::default());
});
