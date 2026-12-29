//! Frontend JavaScript precise code coverage via CDP `Profiler` and LCOV export.
//!
//! [`Page::start_js_coverage`] enables `Profiler.startPreciseCoverage` and returns a
//! [`JsCoverageRecorder`]. Calling [`JsCoverageRecorder::stop`] (or [`take`](JsCoverageRecorder::take))
//! collects `Profiler.takePreciseCoverage` ranges and returns a [`JsCoverageReport`]
//! that can be exported as LCOV via [`JsCoverageReport::to_lcov`].

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::core::TabCore;
use super::page::Page;
use crate::error::SeleniumBaseError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceCollection {
    Include,
    Omit,
}

/// Configuration for [`Page::start_js_coverage_with`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct CoverageOptions {
    /// Collect function call counts in addition to binary execution coverage.
    pub call_count: bool,
    /// Collect block-level detailed coverage ranges.
    pub detailed: bool,
    /// Allow V8 to update coverage counters on demand.
    pub allow_triggered_updates: bool,
    source_collection: SourceCollection,
}

impl Default for CoverageOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl CoverageOptions {
    /// Default options: `call_count = true`, `detailed = true`, `include_sources = true`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            call_count: true,
            detailed: true,
            allow_triggered_updates: false,
            source_collection: SourceCollection::Include,
        }
    }

    /// Sets whether call counts are collected.
    #[must_use]
    pub fn call_count(mut self, enabled: bool) -> Self {
        self.call_count = enabled;
        self
    }

    /// Sets whether block-level detailed ranges are collected.
    #[must_use]
    pub fn detailed(mut self, enabled: bool) -> Self {
        self.detailed = enabled;
        self
    }

    /// Sets `allowTriggeredUpdates` for `Profiler.startPreciseCoverage`.
    #[must_use]
    pub fn allow_triggered_updates(mut self, enabled: bool) -> Self {
        self.allow_triggered_updates = enabled;
        self
    }

    /// Sets whether script sources are fetched for line-level LCOV `DA:` mapping.
    #[must_use]
    pub fn include_sources(mut self, enabled: bool) -> Self {
        self.source_collection = if enabled {
            SourceCollection::Include
        } else {
            SourceCollection::Omit
        };
        self
    }

    fn includes_sources(self) -> bool {
        self.source_collection == SourceCollection::Include
    }
}

/// A single V8 coverage offset range inside a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct CoverageRange {
    /// Inclusive UTF-16 / byte start offset in the script.
    pub start_offset: u64,
    /// Exclusive end offset in the script.
    pub end_offset: u64,
    /// Execution count for this range.
    pub count: u64,
}

/// Coverage ranges for a single JavaScript function.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct FunctionCoverage {
    /// Function name (empty string for top-level / anonymous scripts).
    pub function_name: String,
    /// Executed and unexecuted ranges inside the function.
    pub ranges: Vec<CoverageRange>,
    /// Whether `ranges` represent block-level coverage.
    pub is_block_coverage: bool,
}

/// Coverage data for a single JavaScript script.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ScriptCoverage {
    /// CDP script identifier.
    pub script_id: String,
    /// Script URL (empty for eval/inline scripts without a URL).
    pub url: String,
    /// Functions covered in this script.
    pub functions: Vec<FunctionCoverage>,
    /// Optional script source text used for offset-to-line LCOV mapping.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Collected JavaScript coverage report from CDP `Profiler.takePreciseCoverage`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct JsCoverageReport {
    /// Per-script coverage entries.
    pub scripts: Vec<ScriptCoverage>,
    /// Optional V8 timestamp when coverage was taken.
    pub timestamp: Option<f64>,
}

impl JsCoverageReport {
    /// Number of scripts in the report.
    #[must_use]
    pub fn script_count(&self) -> usize {
        self.scripts.len()
    }

    /// Returns `true` if no scripts were recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.scripts.is_empty()
    }

    /// Formats the coverage report as standard LCOV tracefile text.
    ///
    /// Scripts with an empty `url` are skipped because LCOV `SF:` records require a source path.
    #[must_use]
    pub fn to_lcov(&self) -> String {
        let mut out = String::new();
        for script in &self.scripts {
            if script.url.is_empty() {
                continue;
            }
            write_script_lcov(&mut out, script);
        }
        out
    }

    /// Writes the LCOV report to `path`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if writing `path` fails.
    pub fn save_lcov(&self, path: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        std::fs::write(path, self.to_lcov())?;
        Ok(())
    }
}

/// Active CDP JavaScript precise coverage session on a [`Page`].
#[derive(Debug)]
pub struct JsCoverageRecorder {
    tab: TabCore,
    options: CoverageOptions,
}

impl Page {
    /// Starts precise JavaScript coverage collection with [`CoverageOptions::default`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if `Profiler` commands fail.
    pub async fn start_js_coverage(&self) -> Result<JsCoverageRecorder, SeleniumBaseError> {
        self.start_js_coverage_with(CoverageOptions::default())
            .await
    }

    /// Starts precise JavaScript coverage collection with custom [`CoverageOptions`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if `Profiler` commands fail.
    pub async fn start_js_coverage_with(
        &self,
        options: CoverageOptions,
    ) -> Result<JsCoverageRecorder, SeleniumBaseError> {
        let tab = self.core().clone();
        let mut commands = Vec::with_capacity(3);
        commands.push(("Profiler.enable", json!({})));
        if options.includes_sources() {
            commands.push(("Debugger.enable", json!({})));
        }
        commands.push((
            "Profiler.startPreciseCoverage",
            json!({
                "callCount": options.call_count,
                "detailed": options.detailed,
                "allowTriggeredUpdates": options.allow_triggered_updates,
            }),
        ));
        tab.execute_ordered(commands).await?;
        Ok(JsCoverageRecorder { tab, options })
    }
}

impl JsCoverageRecorder {
    /// Snapshots current coverage without stopping the profiler.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) or
    /// [`ErrorKind::Json`](crate::ErrorKind::Json) if taking or parsing coverage fails.
    pub async fn take(&self) -> Result<JsCoverageReport, SeleniumBaseError> {
        let raw = self
            .tab
            .execute("Profiler.takePreciseCoverage", json!({}))
            .await?;
        let timestamp = raw["timestamp"].as_f64();
        let mut scripts: Vec<ScriptCoverage> = if raw["result"].is_array() {
            serde_json::from_value(raw["result"].clone())?
        } else {
            Vec::new()
        };
        if self.options.includes_sources() {
            populate_sources(&self.tab, &mut scripts).await;
        }
        Ok(JsCoverageReport { scripts, timestamp })
    }

    /// Collects final coverage, stops `Profiler.stopPreciseCoverage`, and returns the report.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) or
    /// [`ErrorKind::Json`](crate::ErrorKind::Json) if taking or stopping coverage fails.
    pub async fn stop(self) -> Result<JsCoverageReport, SeleniumBaseError> {
        let report = self.take().await?;
        self.tab
            .execute("Profiler.stopPreciseCoverage", json!({}))
            .await?;
        Ok(report)
    }
}

async fn populate_sources(tab: &TabCore, scripts: &mut [ScriptCoverage]) {
    let mut cache: HashMap<String, Option<String>> = HashMap::new();
    for script in scripts {
        if script.url.is_empty() || script.script_id.is_empty() {
            continue;
        }
        if let Some(cached) = cache.get(&script.script_id) {
            script.source.clone_from(cached);
            continue;
        }
        let fetched = match tab
            .execute(
                "Debugger.getScriptSource",
                json!({ "scriptId": script.script_id }),
            )
            .await
        {
            Ok(val) => val["scriptSource"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            Err(error) => {
                tracing::debug!(%error, script_id = %script.script_id, "Debugger.getScriptSource failed");
                None
            }
        };
        cache.insert(script.script_id.clone(), fetched.clone());
        script.source = fetched;
    }
}

struct LcovMetrics {
    functions: Vec<(usize, String, u64)>,
    line_hits: BTreeMap<usize, u64>,
}

fn write_script_lcov(out: &mut String, script: &ScriptCoverage) {
    let line_starts = script.source.as_deref().map(compute_line_starts);
    let _ = writeln!(out, "TN:");
    let _ = writeln!(out, "SF:{}", script.url);

    let metrics = collect_lcov_metrics(script, line_starts.as_deref());
    for (line, name, _) in &metrics.functions {
        let _ = writeln!(out, "FN:{line},{name}");
    }
    for (_, name, count) in &metrics.functions {
        let _ = writeln!(out, "FNDA:{count},{name}");
    }
    let fn_hit = metrics.functions.iter().filter(|(_, _, c)| *c > 0).count();
    let _ = writeln!(out, "FNF:{}", metrics.functions.len());
    let _ = writeln!(out, "FNH:{fn_hit}");

    for (line, count) in &metrics.line_hits {
        let _ = writeln!(out, "DA:{line},{count}");
    }
    let lines_hit = metrics.line_hits.values().filter(|c| **c > 0).count();
    let _ = writeln!(out, "LF:{}", metrics.line_hits.len());
    let _ = writeln!(out, "LH:{lines_hit}");
    let _ = writeln!(out, "end_of_record");
}

fn collect_lcov_metrics(script: &ScriptCoverage, line_starts: Option<&[u64]>) -> LcovMetrics {
    let mut functions = Vec::new();
    let mut line_hits: BTreeMap<usize, u64> = BTreeMap::new();

    for (idx, func) in script.functions.iter().enumerate() {
        let name = if func.function_name.is_empty() {
            format!("(anonymous_{idx})")
        } else {
            func.function_name.clone()
        };
        let fn_count = func.ranges.first().map_or(0, |r| r.count);
        let fn_line = func
            .ranges
            .first()
            .and_then(|r| line_starts.map(|starts| offset_to_line(starts, r.start_offset)))
            .unwrap_or(1);
        functions.push((fn_line, name, fn_count));

        if let Some(starts) = line_starts {
            record_range_lines(starts, &func.ranges, &mut line_hits);
        }
    }
    LcovMetrics {
        functions,
        line_hits,
    }
}

fn record_range_lines(
    line_starts: &[u64],
    ranges: &[CoverageRange],
    line_hits: &mut BTreeMap<usize, u64>,
) {
    for range in ranges {
        if range.end_offset <= range.start_offset {
            continue;
        }
        let start_line = offset_to_line(line_starts, range.start_offset);
        let end_line = offset_to_line(line_starts, range.end_offset.saturating_sub(1));
        for line in start_line..=end_line {
            line_hits
                .entry(line)
                .and_modify(|existing| *existing = (*existing).max(range.count))
                .or_insert(range.count);
        }
    }
}

fn compute_line_starts(source: &str) -> Vec<u64> {
    let mut starts = vec![0u64];
    for (idx, byte) in source.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(u64::try_from(idx + 1).unwrap_or(u64::MAX));
        }
    }
    starts
}

fn offset_to_line(line_starts: &[u64], offset: u64) -> usize {
    match line_starts.binary_search(&offset) {
        Ok(idx) => idx + 1,
        Err(idx) => idx.max(1),
    }
}
