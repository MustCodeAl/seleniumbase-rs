//! Fixture tests for custom `seleniumbase-rs` API guideline checks via `deslopfy::testing::check_fixtures`.

use std::path::Path;

use seleniumbase_rs_deslopfy::api_rules;

#[test]
fn api_guideline_rule_fixtures_pass() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let problems = deslopfy::testing::check_fixtures(&dir, &api_rules::checks());
    assert!(
        problems.is_empty(),
        "fixture check failed:\n{}",
        problems.join("\n")
    );
}
