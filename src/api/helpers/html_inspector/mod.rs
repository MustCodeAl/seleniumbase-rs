//! Deterministic static checks for common HTML and accessibility defects.
//!
//! [`HtmlInspector::inspect`] parses a document and reports an
//! [`InspectionIssue`] for each defect it finds. It does not run JavaScript,
//! so it sees the markup as served, not as a script later changes it. The same
//! input always gives the same issues in the same order, which makes the
//! output safe to diff in CI.
//!
//! Each issue carries a stable `rule` identifier:
//!
//! | Rule | Severity | Reports |
//! |------|----------|---------|
//! | `document-lang` | error | `<html>` has no `lang` |
//! | `document-title` | error | the page has no `<title>`, or an empty one (an SVG `<title>` does not count) |
//! | `skip-link` | warning | no working skip link to the main content |
//! | `meta-viewport` | warning | no `width=device-width` viewport |
//! | `image-alt` | error | an `<img>` has no `alt` attribute |
//! | `interactive-name` | error | a link or button has no accessible name |
//! | `nested-interactive` | error | a `<button>` is inside a link |
//! | `form-control-label` | error | an input, select or textarea has no label |
//! | `radio-group-legend` | warning | a radio group is not in a fieldset with a legend |
//! | `duplicate-id` | error | an `id` is used more than once |
//! | `invalid-aria-reference` | error | `aria-labelledby`/`-describedby` names a missing id |
//! | `empty-heading` | warning | a heading has no text |
//! | `heading-order` | warning | a heading level is skipped |
//! | `page-h1` | warning | the page has no `<h1>`, or more than one |
//! | `table-headers` | warning | a table has no `<th>` (`role="presentation"` layout tables are skipped) |
//! | `main-landmark` | warning | no `<main>` landmark |
//! | `link-text` | warning | a link has no name, or one that says nothing out of context |
//!
//! # Examples
//!
//! ```
//! use seleniumbase_rs::api::html_inspector::HtmlInspector;
//!
//! let html = r#"<html><head><title>Shop</title></head>
//!     <body><main><h1>Shop</h1><img src="logo.png"></main></body></html>"#;
//! let result = HtmlInspector::inspect(html)?;
//!
//! assert!(result.has_errors());
//! let issue = result
//!     .issues
//!     .iter()
//!     .find(|i| i.rule == "image-alt")
//!     .ok_or("expected image-alt issue")?;
//! assert_eq!(
//!     issue.selector.as_deref(),
//!     Some("html:nth-of-type(1) > body:nth-of-type(1) > main:nth-of-type(1) > img:nth-of-type(1)")
//! );
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod rules;
mod selectors;
#[cfg(test)]
mod tests;

use scraper::Html;

use crate::SeleniumBaseError;

/// Importance of an inspection issue.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[non_exhaustive]
pub enum InspectionSeverity {
    /// A problem that should not reach production.
    Warning,
    /// A problem that blocks accessibility or validity.
    Error,
}

/// A single HTML inspection issue.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct InspectionIssue {
    /// Stable rule identifier suitable for CI allowlists.
    pub rule: String,
    /// Whether the issue is a warning or an error.
    pub severity: InspectionSeverity,
    /// Human-readable explanation of the problem.
    pub message: String,
    /// A CSS selector that matches the affected element in the inspected
    /// document, when the issue is about one element.
    pub selector: Option<String>,
}

impl InspectionIssue {
    /// Creates an inspection issue.
    #[must_use]
    pub fn new(
        rule: impl Into<String>,
        severity: InspectionSeverity,
        message: impl Into<String>,
        selector: Option<impl Into<String>>,
    ) -> Self {
        Self {
            rule: rule.into(),
            severity,
            message: message.into(),
            selector: selector.map(Into::into),
        }
    }
}

/// Result of inspecting one HTML document.
#[derive(Clone, Debug, Default)]
pub struct InspectionResult {
    /// All issues discovered during inspection.
    pub issues: Vec<InspectionIssue>,
}

/// Backwards-compatible name for an HTML inspection result.
pub type HtmlInspection = InspectionResult;

impl InspectionResult {
    /// Returns true when no issues were found.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.issues.is_empty()
    }

    /// Returns true when at least one error-level issue exists.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.issues
            .iter()
            .any(|issue| issue.severity == InspectionSeverity::Error)
    }
}

/// Static HTML inspector backed by an HTML5 parser and CSS selectors.
#[derive(Clone, Copy, Debug, Default)]
pub struct HtmlInspector;

impl HtmlInspector {
    /// Inspects HTML without executing JavaScript.
    ///
    /// The issues come in a fixed order: the rules in the order the module
    /// documentation lists them, each in document order.
    ///
    /// # Errors
    ///
    /// Infallible in the current implementation; returns `Result` for forward
    /// compatibility if rule parsing or DOM traversal reports errors later.
    pub fn inspect(html: &str) -> Result<InspectionResult, SeleniumBaseError> {
        let document = Html::parse_document(html);
        Ok(InspectionResult {
            issues: rules::run_all(&document),
        })
    }
}
