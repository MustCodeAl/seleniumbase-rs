//@ rules: api-pre-main-ctor
//@ file: src/foundation/state.rs

use std::sync::OnceLock;

static STATE: OnceLock<String> = OnceLock::new();

pub fn global_state() -> &'static str {
    STATE.get_or_init(|| String::from("ready"))
}
