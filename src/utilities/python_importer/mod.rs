//! Static migration of SeleniumBase and Selenium WebDriver Python tests to Rust.
//!
//! Thin public facade over [`crate::utilities::importer::pyconv`], which parses
//! Python ASTs and translates both SeleniumBase (`BaseCase`, `SB`, `sb_cdp`)
//! and raw Selenium WebDriver (`driver.*`, `By.*`) scripts into Rust tests.

use crate::utilities::importer::pyconv;

pub use crate::utilities::importer::script_import_options::{ImportDiagnostic, ImportSeverity};

/// Python API family used by the input file.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum PythonSource {
    /// Detect the API family from imports and calls.
    #[default]
    Auto,
    /// Python SeleniumBase (`BaseCase`, `SB`, or `self` calls).
    SeleniumBase,
    /// Selenium WebDriver Python.
    Selenium,
}

/// Import configuration.
#[derive(Clone, Debug)]
pub struct ImportOptions {
    /// Python API family to assume, or [`PythonSource::Auto`] to detect from the source.
    pub source: PythonSource,
    /// Name of the generated Rust test function when the input has no named test.
    pub test_name: String,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            source: PythonSource::Auto,
            test_name: "imported_python_test".to_owned(),
        }
    }
}

/// Generated Rust and diagnostics from one Python source file.
#[derive(Clone, Debug)]
pub struct ImportResult {
    /// Generated Rust test source code.
    pub rust: String,
    /// Warnings and errors collected for statements that could not be translated cleanly.
    pub diagnostics: Vec<ImportDiagnostic>,
    /// Python API family detected (or configured) for the input.
    pub detected_source: PythonSource,
}

impl ImportResult {
    /// Returns true when no error-level diagnostics were emitted.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        !self
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == ImportSeverity::Error)
    }
}

/// Converts SeleniumBase or Selenium WebDriver Python statements into a Rust test.
///
/// Dynamic Python, custom helpers, and unsupported locators remain visible as
/// source-located placeholder comments and diagnostics.
#[must_use]
pub fn import_python(source: &str, options: &ImportOptions) -> ImportResult {
    let detected_source = detect_source(source, options.source);
    let converted = pyconv::convert(source, &options.test_name);
    ImportResult {
        rust: converted.rust,
        diagnostics: converted.diagnostics,
        detected_source,
    }
}

fn detect_source(source: &str, requested: PythonSource) -> PythonSource {
    if requested != PythonSource::Auto {
        return requested;
    }
    // The import line, not the word: a Selenium script can mention
    // `seleniumbase.io` in a URL.
    if source.contains("from seleniumbase")
        || source.contains("import seleniumbase")
        || source.contains("BaseCase")
        || source.contains("with SB(")
        || source.contains("playwright")
        || source.contains("sync_playwright")
        || source.contains("async_playwright")
    {
        PythonSource::SeleniumBase
    } else {
        PythonSource::Selenium
    }
}

// Compile check. `cargo test --doc --features testing` builds what the importer
// writes for the Python examples exactly as a user's crate would, so a mapping
// that drifts from the API fails here. Each golden is a module of its own, as
// every file is a test target. The Python files are beside them, and
// `pyconv::tests` checks that the importer still writes these goldens.
#[cfg(all(doctest, feature = "testing"))]
#[doc = concat!(
    "```no_run,test_harness\n",
    "mod handle_alert_test {\n",
    include_str!("../../../tests/golden/import_python/handle_alert_test.rs.golden"),
    "}\n",
    "mod iframe_tests {\n",
    include_str!("../../../tests/golden/import_python/iframe_tests.rs.golden"),
    "}\n",
    "mod my_first_test {\n",
    include_str!("../../../tests/golden/import_python/my_first_test.rs.golden"),
    "}\n",
    "mod raw_basic_cdp {\n",
    include_str!("../../../tests/golden/import_python/raw_basic_cdp.rs.golden"),
    "}\n",
    "mod raw_cdp_swag {\n",
    include_str!("../../../tests/golden/import_python/raw_cdp_swag.rs.golden"),
    "}\n",
    "mod raw_cdp_tabs {\n",
    include_str!("../../../tests/golden/import_python/raw_cdp_tabs.rs.golden"),
    "}\n",
    "mod raw_cdp_xpath {\n",
    include_str!("../../../tests/golden/import_python/raw_cdp_xpath.rs.golden"),
    "}\n",
    "mod raw_demo_site {\n",
    include_str!("../../../tests/golden/import_python/raw_demo_site.rs.golden"),
    "}\n",
    "mod raw_drag_and_drop {\n",
    include_str!("../../../tests/golden/import_python/raw_drag_and_drop.rs.golden"),
    "}\n",
    "mod shadow_root_test {\n",
    include_str!("../../../tests/golden/import_python/shadow_root_test.rs.golden"),
    "}\n",
    "mod test_assert_elements {\n",
    include_str!("../../../tests/golden/import_python/test_assert_elements.rs.golden"),
    "}\n",
    "mod test_checkboxes {\n",
    include_str!("../../../tests/golden/import_python/test_checkboxes.rs.golden"),
    "}\n",
    "mod test_coffee_cart {\n",
    include_str!("../../../tests/golden/import_python/test_coffee_cart.rs.golden"),
    "}\n",
    "mod test_contains_selector {\n",
    include_str!("../../../tests/golden/import_python/test_contains_selector.rs.golden"),
    "}\n",
    "mod test_cycle_elements {\n",
    include_str!("../../../tests/golden/import_python/test_cycle_elements.rs.golden"),
    "}\n",
    "mod test_deferred_asserts {\n",
    include_str!("../../../tests/golden/import_python/test_deferred_asserts.rs.golden"),
    "}\n",
    "mod test_demo_site {\n",
    include_str!("../../../tests/golden/import_python/test_demo_site.rs.golden"),
    "}\n",
    "mod test_double_click {\n",
    include_str!("../../../tests/golden/import_python/test_double_click.rs.golden"),
    "}\n",
    "mod test_drag_and_drop {\n",
    include_str!("../../../tests/golden/import_python/test_drag_and_drop.rs.golden"),
    "}\n",
    "mod test_highlight_elements {\n",
    include_str!("../../../tests/golden/import_python/test_highlight_elements.rs.golden"),
    "}\n",
    "mod test_select_options {\n",
    include_str!("../../../tests/golden/import_python/test_select_options.rs.golden"),
    "}\n",
    "mod test_shadow_dom {\n",
    include_str!("../../../tests/golden/import_python/test_shadow_dom.rs.golden"),
    "}\n",
    "mod test_simple_login {\n",
    include_str!("../../../tests/golden/import_python/test_simple_login.rs.golden"),
    "}\n",
    "mod test_tinymce {\n",
    include_str!("../../../tests/golden/import_python/test_tinymce.rs.golden"),
    "}\n",
    "mod test_todomvc {\n",
    include_str!("../../../tests/golden/import_python/test_todomvc.rs.golden"),
    "}\n",
    "mod test_url_asserts {\n",
    include_str!("../../../tests/golden/import_python/test_url_asserts.rs.golden"),
    "}\n",
    "mod test_window_switching {\n",
    include_str!("../../../tests/golden/import_python/test_window_switching.rs.golden"),
    "}\n",
    "mod xpath_test {\n",
    include_str!("../../../tests/golden/import_python/xpath_test.rs.golden"),
    "}\n",
    "fn main() {}\n```"
)]
struct ImportGoldensCompile;

#[cfg(test)]
mod tests;
