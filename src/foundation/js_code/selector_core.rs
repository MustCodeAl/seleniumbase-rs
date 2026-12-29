//! Shared selector classification, escaping, and generated-token detection helpers.
//!
//! Embedded by both the MCP developer tools script (`src/mcp/devtools.js`) and
//! `seleniumbase-rs-companion` (`src/shared/selector-core.js`) so test-attribute
//! rankings, generated-class heuristics, CSS escaping, and XPath literal quoting
//! stay in one canonical place.

/// Reusable selector core helper definitions (no global bindings; meant to be
/// inlined inside a function body).
pub const SELECTOR_CORE_JS: &str = include_str!("selector_core.js");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_selector_core_defines_all_canonical_helpers() {
        for symbol in [
            "var SB_TESTID_ATTRIBUTES =",
            "function sbNormalizeSpace(",
            "function sbCssEscape(",
            "function sbCssQuote(",
            "function sbXpathLiteral(",
            "function sbLooksGenerated(",
            "function sbSelectorSyntax(",
        ] {
            assert!(
                SELECTOR_CORE_JS.contains(symbol),
                "missing `{symbol}` in selector_core.js"
            );
        }
    }
}
