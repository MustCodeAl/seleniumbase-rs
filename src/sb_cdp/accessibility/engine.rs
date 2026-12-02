//! Shared `axe-core` injection, execution, and result parsing for
//! [`Page`](crate::sb_cdp::Page) and `BaseCase`.

use std::future::Future;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{
    AccessibilityOptions, AccessibilityReport, AccessibilitySource, AccessibilityViolation,
};
use crate::error::SeleniumBaseError;
use crate::sb_cdp::inject::TagSource;
use crate::sb_cdp::page::Page;

/// Bundled `axe-core` 4.14.1 (`MPL-2.0`; see `THIRD_PARTY_NOTICES.md`).
const AXE_MIN_JS: &str = include_str!("axe.min.js");

/// Minimal browser surface needed to inject and run `axe-core`.
pub(crate) trait AccessibilitySurface {
    /// Returns `true` when `window.axe.run` is already defined in the active document.
    fn is_axe_loaded(&self) -> impl Future<Output = Result<bool, SeleniumBaseError>> + Send;

    /// Evaluates inline `axe-core` JavaScript and verifies `window.axe.run` exists.
    fn inject_axe_script(
        &self,
        script: &str,
    ) -> impl Future<Output = Result<(), SeleniumBaseError>> + Send;

    /// Loads `axe-core` from a script URL via a `<script>` tag.
    fn inject_axe_url(
        &self,
        url: &str,
    ) -> impl Future<Output = Result<(), SeleniumBaseError>> + Send;

    /// Evaluates an async JS promise expression returning `{ ok, report?, error? }`.
    fn run_axe(
        &self,
        promise_expression: &str,
    ) -> impl Future<Output = Result<Value, SeleniumBaseError>> + Send;
}

impl AccessibilitySurface for Page {
    async fn is_axe_loaded(&self) -> Result<bool, SeleniumBaseError> {
        Ok(self
            .eval_labelled("", axe_loaded_expression())
            .await?
            .as_bool()
            == Some(true))
    }

    async fn inject_axe_script(&self, script: &str) -> Result<(), SeleniumBaseError> {
        let expr = axe_inject_expression(script);
        if self.eval_labelled("", &expr).await?.as_bool() == Some(true) {
            return Ok(());
        }
        Err(SeleniumBaseError::cdp_driver(
            "axe-core script ran but did not expose window.axe.run",
        ))
    }

    async fn inject_axe_url(&self, url: &str) -> Result<(), SeleniumBaseError> {
        self.add_script_tag(TagSource::url(url)).await?;
        if self.is_axe_loaded().await? {
            return Ok(());
        }
        Err(SeleniumBaseError::download(
            url,
            "script loaded but did not define window.axe.run",
        ))
    }

    async fn run_axe(&self, promise_expression: &str) -> Result<Value, SeleniumBaseError> {
        self.eval_labelled("", promise_expression).await
    }
}

/// JavaScript expression checking whether `window.axe.run` is already loaded.
#[must_use]
pub(crate) const fn axe_loaded_expression() -> &'static str {
    "typeof window.axe === 'object' && window.axe !== null && typeof window.axe.run === 'function'"
}

/// Wraps `source` so host AMD/CommonJS globals cannot hijack `window.axe`.
#[must_use]
pub(crate) fn axe_inject_expression(source: &str) -> String {
    format!(
        "(function(module, exports, define) {{\n{source}\nreturn {};\n}}).call(window, undefined, undefined, undefined)",
        axe_loaded_expression()
    )
}

/// Ensures `axe-core` is loaded and executes an audit against `surface`.
pub(crate) async fn accessibility_report<S: AccessibilitySurface + Sync>(
    surface: &S,
    options: &AccessibilityOptions,
) -> Result<AccessibilityReport, SeleniumBaseError> {
    if !surface.is_axe_loaded().await? {
        match options.source() {
            AccessibilitySource::Bundled => surface.inject_axe_script(AXE_MIN_JS).await?,
            AccessibilitySource::Script(custom) => surface.inject_axe_script(custom).await?,
            AccessibilitySource::Url(url) => surface.inject_axe_url(url).await?,
        }
    }
    let expr = build_axe_run_expression(options);
    let outcome = surface.run_axe(&expr).await?;
    parse_axe_outcome(outcome)
}

/// Checks `report` against `options.minimum_impact()`, failing with
/// [`ErrorKind::AssertionFailed`](crate::ErrorKind::AssertionFailed) if violations breach it.
pub(crate) fn ensure_accessibility_passes(
    report: &AccessibilityReport,
    options: &AccessibilityOptions,
) -> Result<(), SeleniumBaseError> {
    let failing: Vec<&AccessibilityViolation> = match options.minimum_impact() {
        Some(min) => report.violations_at_least(min),
        None => report.violations.iter().collect(),
    };
    if failing.is_empty() {
        return Ok(());
    }
    Err(SeleniumBaseError::assertion_failed(
        report.format_selected_summary(&failing, options.minimum_impact()),
    ))
}

/// Builds the async IIFE sent to `Runtime.evaluate` or `execute_async_script`.
#[must_use]
pub(crate) fn build_axe_run_expression(options: &AccessibilityOptions) -> String {
    let context_js = build_context_arg(options);
    let options_js = build_options_arg(options).to_string();
    format!(
        "(async () => {{\n\
         try {{\n\
         const res = await window.axe.run({context_js}, {options_js});\n\
         const mapCheck = (c) => ({{ id: c.id || '', impact: c.impact || null, message: c.message || '' }});\n\
         const mapRule = (rule) => ({{\n\
           id: rule.id || '',\n\
           impact: rule.impact || null,\n\
           tags: Array.isArray(rule.tags) ? rule.tags : [],\n\
           description: rule.description || '',\n\
           help: rule.help || '',\n\
           help_url: rule.helpUrl || '',\n\
           nodes: Array.isArray(rule.nodes) ? rule.nodes.map((n) => ({{\n\
             target: Array.isArray(n.target) ? n.target : [],\n\
             html: n.html || '',\n\
             failure_summary: n.failureSummary || null,\n\
             any: Array.isArray(n.any) ? n.any.map(mapCheck) : [],\n\
             all: Array.isArray(n.all) ? n.all.map(mapCheck) : [],\n\
             none: Array.isArray(n.none) ? n.none.map(mapCheck) : []\n\
           }})) : []\n\
         }});\n\
         const mapSummary = (rule) => ({{\n\
           id: rule.id || '',\n\
           tags: Array.isArray(rule.tags) ? rule.tags : [],\n\
           description: rule.description || '',\n\
           help: rule.help || '',\n\
           help_url: rule.helpUrl || '',\n\
           node_count: Array.isArray(rule.nodes) ? rule.nodes.length : 0\n\
         }});\n\
         const inapplicable = Array.isArray(res.inapplicable) ? res.inapplicable : [];\n\
         return {{\n\
           ok: true,\n\
           report: {{\n\
             url: res.url || window.location.href || '',\n\
             timestamp: res.timestamp || '',\n\
             engine_name: (res.testEngine && res.testEngine.name) ? res.testEngine.name : 'axe-core',\n\
             engine_version: (res.testEngine && res.testEngine.version) ? res.testEngine.version : '',\n\
             violations: Array.isArray(res.violations) ? res.violations.map(mapRule) : [],\n\
             incomplete: Array.isArray(res.incomplete) ? res.incomplete.map(mapRule) : [],\n\
             passes: Array.isArray(res.passes) ? res.passes.map(mapSummary) : [],\n\
             inapplicable: inapplicable.map(mapSummary),\n\
             inapplicable_count: inapplicable.length\n\
           }}\n\
         }};\n\
         }} catch (err) {{\n\
           return {{ ok: false, error: (err && err.message) ? String(err.message) : String(err) }};\n\
         }}\n\
         }})()"
    )
}

fn build_context_arg(options: &AccessibilityOptions) -> String {
    if options.include().is_empty() && options.exclude().is_empty() {
        return "document".to_owned();
    }
    let mut obj = Map::new();
    if !options.include().is_empty() {
        obj.insert("include".to_owned(), json!(options.include()));
    }
    if !options.exclude().is_empty() {
        obj.insert("exclude".to_owned(), json!(options.exclude()));
    }
    Value::Object(obj).to_string()
}

fn build_options_arg(options: &AccessibilityOptions) -> Value {
    let mut obj = Map::new();
    let tags = options.resolved_tags();
    if !tags.is_empty() {
        obj.insert(
            "runOnly".to_owned(),
            json!({
                "type": "tag",
                "values": tags,
            }),
        );
    }

    if !options.enabled_rules().is_empty() || !options.disabled_rules().is_empty() {
        let mut rules = Map::new();
        for rule in options.enabled_rules() {
            rules.insert(rule.clone(), json!({ "enabled": true }));
        }
        for rule in options.disabled_rules() {
            rules.insert(rule.clone(), json!({ "enabled": false }));
        }
        obj.insert("rules".to_owned(), Value::Object(rules));
    }

    let result_types = if options.include_passes() {
        json!(["violations", "incomplete", "passes", "inapplicable"])
    } else {
        json!(["violations", "incomplete"])
    };
    obj.insert("resultTypes".to_owned(), result_types);
    obj.insert("iframes".to_owned(), Value::Bool(options.iframes()));

    if let Some(wait) = options.frame_wait()
        && let Ok(ms) = u64::try_from(wait.as_millis())
    {
        obj.insert("frameWaitTime".to_owned(), Value::from(ms));
    }

    Value::Object(obj)
}

#[derive(Deserialize)]
struct RawOutcome {
    ok: bool,
    report: Option<AccessibilityReport>,
    error: Option<String>,
}

pub(crate) fn parse_axe_outcome(value: Value) -> Result<AccessibilityReport, SeleniumBaseError> {
    let outcome: RawOutcome = serde_json::from_value(value)?;
    if !outcome.ok {
        let message = outcome
            .error
            .unwrap_or_else(|| "axe.run failed without an error message".to_owned());
        return Err(SeleniumBaseError::cdp_driver(format!(
            "axe-core audit failed: {message}"
        )));
    }
    outcome.report.ok_or_else(|| {
        SeleniumBaseError::parse(
            "missing report object",
            "an AccessibilityReport from axe.run",
        )
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::ErrorKind;
    use crate::sb_cdp::accessibility::{AccessibilityImpact, WcagLevel};

    #[test]
    fn bundled_axe_contains_mpl_header_and_expected_version() {
        assert!(AXE_MIN_JS.contains("Mozilla Public License"));
        assert!(AXE_MIN_JS.contains("4.14.1"));
        assert!(AXE_MIN_JS.contains("window.axe=axe"));
    }

    #[test]
    fn options_serialize_run_only_rules_and_context() {
        let opts = AccessibilityOptions::builder()
            .wcag_level(WcagLevel::Wcag21Aa)
            .include("#main")
            .exclude(".ads")
            .disable_rule("region")
            .frame_wait(Duration::from_millis(2500))
            .build()
            .unwrap();

        let expr = build_axe_run_expression(&opts);
        assert!(expr.contains(r#""include":["#main"]"#));
        assert!(expr.contains(r#""exclude":[".ads"]"#));
        assert!(expr.contains(r#""values":["wcag2a","wcag2aa","wcag21a","wcag21aa"]"#));
        assert!(expr.contains(r#""region":{"enabled":false}"#));
        assert!(expr.contains(r#""frameWaitTime":2500"#));
        assert!(expr.contains(r#""resultTypes":["violations","incomplete"]"#));
    }

    #[test]
    fn parse_outcome_maps_errors_and_minimum_impact_filtering() {
        let err = parse_axe_outcome(json!({ "ok": false, "error": "boom" })).unwrap_err();
        assert!(matches!(err.kind(), ErrorKind::CdpDriver(_)));

        let report: AccessibilityReport = serde_json::from_value(json!({
            "url": "https://example.test",
            "violations": [{
                "id": "link-in-text-block",
                "impact": "minor",
                "help": "Links must be distinguishable",
                "nodes": [{ "target": ["a"], "html": "<a href='/'>x</a>" }]
            }]
        }))
        .unwrap();

        let strict_minor = AccessibilityOptions::builder()
            .minimum_impact(AccessibilityImpact::Serious)
            .build()
            .unwrap();
        assert!(ensure_accessibility_passes(&report, &strict_minor).is_ok());

        let default_opts = AccessibilityOptions::default();
        let failed = ensure_accessibility_passes(&report, &default_opts).unwrap_err();
        assert!(matches!(failed.kind(), ErrorKind::AssertionFailed(_)));
    }
}
