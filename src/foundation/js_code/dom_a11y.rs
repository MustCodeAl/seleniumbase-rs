//! Shared DOM and accessibility inspection JavaScript helpers.
//!
//! Embedded by both the MCP developer tools script (`src/mcp/devtools.js`) and
//! `sbrs session snapshot` (`crates/cli/src/commands/session/snapshot.rs`) so
//! visibility, ARIA role inference, accessible naming, and interactive-element
//! rules stay in one place.

/// Reusable DOM/a11y helper definitions (no global bindings; meant to be inlined
/// inside a function body).
pub const DOM_A11Y_JS: &str = include_str!("dom_a11y.js");

/// Which DOM nodes [`snapshot_script`] collects from the current page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SnapshotScope {
    /// Collect only visible interactive controls (buttons, links, inputs, and ARIA widgets).
    #[default]
    Interactive,
    /// Collect interactive controls plus visible semantic content nodes (headings, paragraphs, cells).
    Full,
}

impl From<bool> for SnapshotScope {
    fn from(full: bool) -> Self {
        if full { Self::Full } else { Self::Interactive }
    }
}

/// Builds the self-contained JavaScript expression that captures a bounded DOM
/// and accessibility snapshot of the current page.
#[must_use]
pub fn snapshot_script(scope: impl Into<SnapshotScope>, limit: usize) -> String {
    let full = matches!(scope.into(), SnapshotScope::Full);
    format!(
        "((FULL, LIMIT) => {{\n{DOM_A11Y_JS}\nreturn sbSnapshotDom(FULL, LIMIT);\n}})({full}, {limit})"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_dom_a11y_script_defines_core_helpers_and_snapshot_wrapper() {
        for symbol in [
            "function sbIsVisible(",
            "function sbIsEnabled(",
            "function sbRoleOf(",
            "function sbIsInteractive(",
            "function sbAccessibleName(",
            "function sbSnapshotDom(",
        ] {
            assert!(
                DOM_A11Y_JS.contains(symbol),
                "missing `{symbol}` in dom_a11y.js"
            );
        }
        let full = snapshot_script(SnapshotScope::Full, 250);
        assert!(full.starts_with("((FULL, LIMIT) => {"));
        assert!(full.ends_with("})(true, 250)"));
        assert!(full.contains("return sbSnapshotDom(FULL, LIMIT);"));

        let interactive = snapshot_script(SnapshotScope::Interactive, 100);
        assert!(interactive.ends_with("})(false, 100)"));

        assert_eq!(SnapshotScope::from(true), SnapshotScope::Full);
        assert_eq!(SnapshotScope::from(false), SnapshotScope::Interactive);
    }
}
