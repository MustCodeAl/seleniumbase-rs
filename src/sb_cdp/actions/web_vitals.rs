//! Web Vitals capture and budget assertions (`LCP`, `CLS`, `INP`, `FCP`, `TTFB`).
//!
//! [`Page::web_vitals`](super::page::Page::web_vitals) and
//! [`Page::assert_web_vitals`](super::page::Page::assert_web_vitals) (plus the
//! matching `BaseCase` methods) evaluate a `PerformanceObserver` /
//! `PerformanceNavigationTiming` probe inside the page and fail with structured
//! diagnostics when any metric exceeds its [`WebVitalsBudget`].

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::page::Page;
use crate::error::SeleniumBaseError;

/// JavaScript probe that collects Core Web Vitals from the page's
/// `PerformanceObserver` and `performance.getEntriesByType` APIs.
pub(crate) const WEB_VITALS_PROBE_JS: &str = r"(() => {
    const perf = window.performance;
    if (!perf || typeof perf.getEntriesByType !== 'function') {
        return { lcp_ms: null, cls: null, inp_ms: null, fcp_ms: null, ttfb_ms: null };
    }
    const lcpEntries = perf.getEntriesByType('largest-contentful-paint') || [];
    const lcp = lcpEntries.length > 0 ? lcpEntries[lcpEntries.length - 1].startTime : null;

    const layoutShifts = perf.getEntriesByType('layout-shift') || [];
    let cls = layoutShifts.length > 0 ? 0 : null;
    for (const entry of layoutShifts) {
        if (!entry.hadRecentInput && typeof entry.value === 'number') {
            cls = (cls ?? 0) + entry.value;
        }
    }

    const eventEntries = perf.getEntriesByType('event') || [];
    let inp = null;
    for (const entry of eventEntries) {
        if (typeof entry.duration === 'number' && (inp === null || entry.duration > inp)) {
            inp = entry.duration;
        }
    }

    const paintEntries = perf.getEntriesByType('paint') || [];
    const fcpEntry = paintEntries.find((e) => e.name === 'first-contentful-paint');
    const fcp = fcpEntry ? fcpEntry.startTime : null;

    const navEntries = perf.getEntriesByType('navigation') || [];
    const nav = navEntries[0];
    const ttfb = nav && typeof nav.responseStart === 'number' && typeof nav.requestStart === 'number'
        ? Math.max(0, nav.responseStart - nav.requestStart)
        : null;

    return { lcp_ms: lcp, cls, inp_ms: inp, fcp_ms: fcp, ttfb_ms: ttfb };
})()";

/// Captured Core Web Vitals metrics for a page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct WebVitals {
    /// Largest Contentful Paint in milliseconds.
    pub lcp_ms: Option<f64>,
    /// Cumulative Layout Shift score.
    pub cls: Option<f64>,
    /// Interaction to Next Paint in milliseconds.
    pub inp_ms: Option<f64>,
    /// First Contentful Paint in milliseconds.
    pub fcp_ms: Option<f64>,
    /// Time to First Byte in milliseconds.
    pub ttfb_ms: Option<f64>,
}

/// Performance budget thresholds for [`WebVitals`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct WebVitalsBudget {
    /// Maximum allowed Largest Contentful Paint in milliseconds.
    pub max_lcp_ms: Option<f64>,
    /// Maximum allowed Cumulative Layout Shift score.
    pub max_cls: Option<f64>,
    /// Maximum allowed Interaction to Next Paint in milliseconds.
    pub max_inp_ms: Option<f64>,
    /// Maximum allowed First Contentful Paint in milliseconds.
    pub max_fcp_ms: Option<f64>,
    /// Maximum allowed Time to First Byte in milliseconds.
    pub max_ttfb_ms: Option<f64>,
}

impl WebVitalsBudget {
    /// Creates an empty budget with no thresholds configured.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            max_lcp_ms: None,
            max_cls: None,
            max_inp_ms: None,
            max_fcp_ms: None,
            max_ttfb_ms: None,
        }
    }

    /// Creates a budget matching Google's "Good" Core Web Vitals thresholds:
    /// `LCP <= 2500ms`, `CLS <= 0.1`, `INP <= 200ms`.
    #[must_use]
    pub const fn good() -> Self {
        Self {
            max_lcp_ms: Some(2500.0),
            max_cls: Some(0.1),
            max_inp_ms: Some(200.0),
            max_fcp_ms: None,
            max_ttfb_ms: None,
        }
    }

    /// Sets the maximum allowed LCP in milliseconds.
    #[must_use]
    pub const fn max_lcp_ms(mut self, ms: f64) -> Self {
        self.max_lcp_ms = Some(ms);
        self
    }

    /// Sets the maximum allowed CLS score.
    #[must_use]
    pub const fn max_cls(mut self, cls: f64) -> Self {
        self.max_cls = Some(cls);
        self
    }

    /// Sets the maximum allowed INP in milliseconds.
    #[must_use]
    pub const fn max_inp_ms(mut self, ms: f64) -> Self {
        self.max_inp_ms = Some(ms);
        self
    }

    /// Sets the maximum allowed FCP in milliseconds.
    #[must_use]
    pub const fn max_fcp_ms(mut self, ms: f64) -> Self {
        self.max_fcp_ms = Some(ms);
        self
    }

    /// Sets the maximum allowed TTFB in milliseconds.
    #[must_use]
    pub const fn max_ttfb_ms(mut self, ms: f64) -> Self {
        self.max_ttfb_ms = Some(ms);
        self
    }

    /// Evaluates `vitals` against this budget and returns a [`WebVitalsReport`],
    /// or [`SeleniumBaseError`] with [`ErrorKind::AssertionFailed`](crate::ErrorKind::AssertionFailed)
    /// when any configured threshold is exceeded.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] when one or more Web Vitals exceed their
    /// configured budget threshold.
    pub fn check(&self, vitals: &WebVitals) -> Result<WebVitalsReport, SeleniumBaseError> {
        let mut violations = Vec::new();
        check_metric("LCP", vitals.lcp_ms, self.max_lcp_ms, "ms", &mut violations);
        check_metric("CLS", vitals.cls, self.max_cls, "", &mut violations);
        check_metric("INP", vitals.inp_ms, self.max_inp_ms, "ms", &mut violations);
        check_metric("FCP", vitals.fcp_ms, self.max_fcp_ms, "ms", &mut violations);
        check_metric(
            "TTFB",
            vitals.ttfb_ms,
            self.max_ttfb_ms,
            "ms",
            &mut violations,
        );

        let passed = violations.is_empty();
        let report = WebVitalsReport {
            vitals: vitals.clone(),
            passed,
            violations,
        };
        if passed {
            return Ok(report);
        }
        let summary: Vec<String> = report
            .violations
            .iter()
            .map(|v| {
                format!(
                    "{}: {:.3}{} > budget {:.3}{}",
                    v.metric, v.actual, v.unit, v.budget, v.unit
                )
            })
            .collect();
        Err(SeleniumBaseError::assertion_failed(format!(
            "Web Vitals budget exceeded: {}",
            summary.join("; ")
        )))
    }
}

fn check_metric(
    metric: &str,
    actual: Option<f64>,
    budget: Option<f64>,
    unit: &str,
    out: &mut Vec<WebVitalsViolation>,
) {
    if let (Some(actual_val), Some(budget_val)) = (actual, budget)
        && actual_val > budget_val
    {
        out.push(WebVitalsViolation {
            metric: metric.to_owned(),
            actual: actual_val,
            budget: budget_val,
            unit: unit.to_owned(),
        });
    }
}

/// A single Web Vitals metric that exceeded its budget threshold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct WebVitalsViolation {
    /// Metric name (`"LCP"`, `"CLS"`, `"INP"`, `"FCP"`, or `"TTFB"`).
    pub metric: String,
    /// Measured value.
    pub actual: f64,
    /// Configured maximum allowed value.
    pub budget: f64,
    /// Unit suffix (`"ms"` or `""`).
    pub unit: String,
}

/// Result of evaluating [`WebVitals`] against a [`WebVitalsBudget`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct WebVitalsReport {
    /// Measured Web Vitals values.
    pub vitals: WebVitals,
    /// Whether all configured budgets passed.
    pub passed: bool,
    /// Threshold violations, empty when `passed` is `true`.
    pub violations: Vec<WebVitalsViolation>,
}

/// Parses a JSON value returned by [`WEB_VITALS_PROBE_JS`] into [`WebVitals`].
///
/// # Errors
///
/// Returns [`SeleniumBaseError`] if `value` cannot be deserialized as [`WebVitals`].
pub(crate) fn parse_web_vitals(value: Value) -> Result<WebVitals, SeleniumBaseError> {
    serde_json::from_value(value).map_err(|err| {
        SeleniumBaseError::assertion_failed("failed to parse Web Vitals payload").with_source(err)
    })
}

impl Page {
    /// Captures Core Web Vitals (`LCP`, `CLS`, `INP`, `FCP`, `TTFB`) from the
    /// active page's `PerformanceObserver` / `PerformanceNavigationTiming` entries.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if script evaluation fails or the returned
    /// payload cannot be parsed.
    pub async fn web_vitals(&self) -> Result<WebVitals, SeleniumBaseError> {
        let value = self.evaluate(WEB_VITALS_PROBE_JS).await?;
        parse_web_vitals(value)
    }

    /// Captures Web Vitals from the active page and asserts they satisfy `budget`.
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if script evaluation fails or any metric
    /// exceeds its configured threshold in `budget`.
    pub async fn assert_web_vitals(
        &self,
        budget: &WebVitalsBudget,
    ) -> Result<WebVitalsReport, SeleniumBaseError> {
        let vitals = self.web_vitals().await?;
        budget.check(&vitals)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::sb_cdp::Browser;

    #[test]
    fn budget_check_passes_and_fails_with_structured_diagnostics() {
        let budget = WebVitalsBudget::good().max_ttfb_ms(500.0);
        let good = WebVitals {
            lcp_ms: Some(1200.0),
            cls: Some(0.05),
            inp_ms: Some(80.0),
            fcp_ms: Some(600.0),
            ttfb_ms: Some(150.0),
        };
        let report = budget.check(&good).expect("good vitals pass");
        assert!(report.passed);
        assert_eq!(report.violations, Vec::<WebVitalsViolation>::new());

        let bad = WebVitals {
            lcp_ms: Some(3200.0),
            cls: Some(0.25),
            inp_ms: Some(100.0),
            fcp_ms: None,
            ttfb_ms: Some(650.0),
        };
        let err = budget.check(&bad).expect_err("regressions fail");
        let msg = err.to_string();
        assert!(msg.contains("LCP"), "expected LCP in {msg}");
        assert!(msg.contains("CLS"), "expected CLS in {msg}");
        assert!(msg.contains("TTFB"), "expected TTFB in {msg}");
        assert!(!msg.contains("INP"), "INP was within budget: {msg}");
    }

    #[tokio::test]
    async fn page_assert_web_vitals_uses_evaluated_probe() {
        let (browser, ctrl) = Browser::new_mocked();
        let page = browser.default_page().await.expect("mocked page");
        ctrl.reply(
            "Runtime.evaluate",
            json!({
                "result": {
                    "type": "object",
                    "value": {
                        "lcp_ms": 1800.0,
                        "cls": 0.02,
                        "inp_ms": 120.0,
                        "fcp_ms": 900.0,
                        "ttfb_ms": 110.0
                    }
                }
            }),
        );

        let report = page
            .assert_web_vitals(&WebVitalsBudget::good())
            .await
            .expect("mocked vitals pass");
        assert!(report.passed);
        assert_eq!(report.vitals.lcp_ms, Some(1800.0));
        assert_eq!(report.vitals.cls, Some(0.02));
        assert_eq!(report.vitals.inp_ms, Some(120.0));
    }
}
