//! Standalone `deslopfy` CLI binary preloaded with `seleniumbase-rs` R1-R50 API rules.

use std::process::ExitCode;

fn main() -> ExitCode {
    deslopfy::cli::run_with(seleniumbase_rs_deslopfy::api_rules::checks())
}
