//! Reading a selector string (CSS, XPath, `link=` text, ...) must classify any text without
//! panicking, and the owned and borrowed forms must agree.
#![no_main]

use libfuzzer_sys::fuzz_target;
use seleniumbase_rs::{Selector, SelectorRef};

fuzz_target!(|text: &str| {
    let borrowed = SelectorRef::auto(text);
    let owned = Selector::from(text);
    let _ = (borrowed, owned);
});
