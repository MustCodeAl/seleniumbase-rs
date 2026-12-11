//! Optional HDR latency-percentile profiling for browser operations.
//!
//! When the `profiling` Cargo feature is disabled (the default), [`scope`] and
//! [`record`] compile to zero-sized no-ops with zero runtime overhead and zero
//! extra dependencies.
//!
//! When the `profiling` feature is enabled, measurements are recorded in
//! `quantum-pulse` HDR histograms (`p50`, `p95`, `p99`, `p99.9`) and can be
//! read back with `report()` and cleared with `reset()`.
//!
//! # Examples
//!
//! ```
//! use seleniumbase_rs::common::profiling::{BrowserOp, scope};
//!
//! let _guard = scope(BrowserOp::Navigate);
//! // Perform navigation work here; elapsed time is recorded on drop when
//! // the `profiling` feature is enabled, and compiled away otherwise.
//! ```

use std::fmt;
use std::time::Duration;

/// Categories of browser automation work tracked by [`scope`] and [`record`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BrowserOp {
    /// Browser or driver process launch and initial connection.
    Launch,
    /// Page navigation (`open`, `goto`, reload, history traversal).
    Navigate,
    /// Element lookup and locator resolution.
    Locate,
    /// User interaction (click, type, scroll, select, drag).
    Action,
    /// JavaScript evaluation (`evaluate`, `execute_script`).
    Evaluate,
    /// Screenshot and visual capture.
    Screenshot,
    /// Explicit or retrying wait and assertion polling.
    Wait,
    /// CAPTCHA detection and solving.
    Captcha,
}

impl BrowserOp {
    /// All [`BrowserOp`] variants in canonical reporting order.
    pub const ALL: [Self; 8] = [
        Self::Launch,
        Self::Navigate,
        Self::Locate,
        Self::Action,
        Self::Evaluate,
        Self::Screenshot,
        Self::Wait,
        Self::Captcha,
    ];

    /// Short lowercase identifier for this operation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Launch => "launch",
            Self::Navigate => "navigate",
            Self::Locate => "locate",
            Self::Action => "action",
            Self::Evaluate => "evaluate",
            Self::Screenshot => "screenshot",
            Self::Wait => "wait",
            Self::Captcha => "captcha",
        }
    }

    /// Collector category label shared by browser automation operations.
    #[must_use]
    pub const fn category(self) -> &'static str {
        let _ = self;
        "browser"
    }

    /// Fully qualified collector metric key (`"browser::<op>"`).
    #[must_use]
    pub const fn metric_key(self) -> &'static str {
        match self {
            Self::Launch => "browser::launch",
            Self::Navigate => "browser::navigate",
            Self::Locate => "browser::locate",
            Self::Action => "browser::action",
            Self::Evaluate => "browser::evaluate",
            Self::Screenshot => "browser::screenshot",
            Self::Wait => "browser::wait",
            Self::Captcha => "browser::captcha",
        }
    }
}

impl fmt::Display for BrowserOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(feature = "profiling")]
#[derive(Debug)]
struct BrowserCategory;

#[cfg(feature = "profiling")]
impl quantum_pulse::Category for BrowserCategory {
    fn get_name(&self) -> &'static str {
        "browser"
    }

    fn get_description(&self) -> &'static str {
        "Browser automation operations"
    }
}

#[cfg(feature = "profiling")]
impl quantum_pulse::Operation for BrowserOp {
    fn get_category(&self) -> &dyn quantum_pulse::Category {
        &BrowserCategory
    }

    fn to_str(&self) -> String {
        self.as_str().to_owned()
    }
}

/// RAII timing guard returned by [`scope`].
///
/// With the `profiling` feature enabled, dropping this guard records the
/// elapsed duration in microseconds into `quantum-pulse`'s HDR histogram for
/// the associated [`BrowserOp`]. Safe to hold across `.await` points.
///
/// Without the `profiling` feature, this is a zero-sized type whose drop is a
/// no-op.
pub struct ProfileScope {
    #[cfg(feature = "profiling")]
    op: BrowserOp,
    #[cfg(feature = "profiling")]
    start: std::time::Instant,
    #[cfg(not(feature = "profiling"))]
    _private: (),
}

impl fmt::Debug for ProfileScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        #[cfg(feature = "profiling")]
        {
            f.debug_struct("ProfileScope")
                .field("op", &self.op)
                .field("elapsed", &self.start.elapsed())
                .finish()
        }
        #[cfg(not(feature = "profiling"))]
        {
            f.debug_struct("ProfileScope")
                .field("enabled", &false)
                .finish()
        }
    }
}

#[cfg(feature = "profiling")]
impl Drop for ProfileScope {
    fn drop(&mut self) {
        record(self.op, self.start.elapsed());
    }
}

/// Starts a scoped latency measurement for `op`.
///
/// The elapsed duration is recorded automatically when the returned
/// [`ProfileScope`] is dropped (when the `profiling` feature is enabled). When
/// `profiling` is disabled, this compiles to a zero-sized no-op.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::common::profiling::{BrowserOp, scope};
///
/// {
///     let _scope = scope(BrowserOp::Locate);
///     // locator work
/// }
/// ```
#[inline]
#[must_use]
pub fn scope(op: BrowserOp) -> ProfileScope {
    #[cfg(feature = "profiling")]
    {
        ProfileScope {
            op,
            start: std::time::Instant::now(),
        }
    }
    #[cfg(not(feature = "profiling"))]
    {
        let _ = op;
        ProfileScope { _private: () }
    }
}

/// Records a pre-measured `duration` for `op`.
///
/// Compiles to a no-op when the `profiling` feature is disabled.
#[inline]
pub fn record(op: BrowserOp, duration: Duration) {
    #[cfg(feature = "profiling")]
    {
        let micros = u64::try_from(duration.as_micros()).unwrap_or(u64::MAX);
        quantum_pulse::ProfileCollector::record(op.metric_key(), micros);
    }
    #[cfg(not(feature = "profiling"))]
    {
        let _ = (op, duration);
    }
}

/// Structured HDR latency-percentile statistics for one [`BrowserOp`].
#[cfg(feature = "profiling")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpStats {
    /// Operation measured.
    pub op: BrowserOp,
    /// Number of recorded samples.
    pub count: usize,
    /// Sum of recorded durations, in microseconds.
    pub total_micros: u64,
    /// Mean duration, in microseconds.
    pub mean_micros: u64,
    /// Minimum recorded duration, in microseconds.
    pub min_micros: u64,
    /// Maximum recorded duration, in microseconds.
    pub max_micros: u64,
    /// 50th percentile (median) latency, in microseconds.
    pub p50_micros: u64,
    /// 95th percentile latency, in microseconds.
    pub p95_micros: u64,
    /// 99th percentile latency, in microseconds.
    pub p99_micros: u64,
    /// 99.9th percentile latency, in microseconds.
    pub p999_micros: u64,
}

/// Snapshot of collected [`BrowserOp`] latency statistics.
#[cfg(feature = "profiling")]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProfileReport {
    operations: Vec<OpStats>,
}

#[cfg(feature = "profiling")]
impl ProfileReport {
    /// Recorded operations in canonical [`BrowserOp::ALL`] order.
    #[must_use]
    pub fn operations(&self) -> &[OpStats] {
        &self.operations
    }

    /// Looks up statistics for a specific [`BrowserOp`], if any samples were recorded.
    #[must_use]
    pub fn operation(&self, op: BrowserOp) -> Option<&OpStats> {
        self.operations.iter().find(|entry| entry.op == op)
    }

    /// Total number of recorded samples across all operations.
    #[must_use]
    pub fn total_samples(&self) -> usize {
        self.operations
            .iter()
            .fold(0_usize, |acc, entry| acc.saturating_add(entry.count))
    }

    /// Whether no operations have recorded samples yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.operations.is_empty()
    }

    /// Formats the snapshot as a Markdown latency-percentile table.
    #[must_use]
    pub fn to_markdown_table(&self) -> String {
        use std::fmt::Write as _;

        if self.operations.is_empty() {
            return "No profiling samples recorded.\n".to_owned();
        }
        let mut out = String::from(
            "| Operation | Count | p50 (us) | p95 (us) | p99 (us) | p99.9 (us) | Mean (us) | Max (us) |\n\
             |-----------|------:|---------:|---------:|---------:|-----------:|----------:|---------:|\n",
        );
        for row in &self.operations {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} |",
                row.op,
                row.count,
                row.p50_micros,
                row.p95_micros,
                row.p99_micros,
                row.p999_micros,
                row.mean_micros,
                row.max_micros,
            );
        }
        out
    }
}

#[cfg(feature = "profiling")]
impl fmt::Display for ProfileReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_markdown_table())
    }
}

/// Returns a structured snapshot of HDR latency percentiles for every recorded
/// [`BrowserOp`].
///
/// # Examples
///
/// ```
/// use std::time::Duration;
/// use seleniumbase_rs::common::profiling::{BrowserOp, record, report, reset};
///
/// reset();
/// record(BrowserOp::Evaluate, Duration::from_micros(250));
/// let snapshot = report();
/// assert!(snapshot.operation(BrowserOp::Evaluate).is_some());
/// ```
#[cfg(feature = "profiling")]
#[must_use]
pub fn report() -> ProfileReport {
    let mut operations = Vec::new();
    for op in BrowserOp::ALL {
        if let Some(stats) = quantum_pulse::ProfileCollector::get_stats(op.metric_key())
            && stats.count > 0
        {
            operations.push(OpStats {
                op,
                count: stats.count,
                total_micros: stats.total_time_micros(),
                mean_micros: stats.mean_time_micros(),
                min_micros: stats.min_time_micros,
                max_micros: stats.max_time_micros,
                p50_micros: stats.p50_micros(),
                p95_micros: stats.p95_micros(),
                p99_micros: stats.p99_micros(),
                p999_micros: stats.p999_micros(),
            });
        }
    }
    ProfileReport { operations }
}

/// Clears all recorded profiling statistics from the global collector.
#[cfg(feature = "profiling")]
pub fn reset() {
    quantum_pulse::ProfileCollector::reset_all();
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::time::Duration;

    use super::*;

    #[test]
    fn browser_op_names_and_keys_are_distinct() {
        let mut names = HashSet::new();
        let mut keys = HashSet::new();
        for op in BrowserOp::ALL {
            assert!(names.insert(op.as_str()), "duplicate name: {op}");
            assert!(keys.insert(op.metric_key()), "duplicate key: {op}");
            assert_eq!(op.to_string(), op.as_str());
            assert_eq!(
                op.metric_key(),
                format!("{}::{}", op.category(), op.as_str())
            );
        }
        assert_eq!(names.len(), 8);
    }

    #[test]
    fn scope_and_record_work_in_all_feature_configurations() {
        {
            let guard = scope(BrowserOp::Action);
            let debug = format!("{guard:?}");
            assert!(debug.contains("ProfileScope"), "{debug}");
        }
        record(BrowserOp::Wait, Duration::from_micros(50));
    }

    #[cfg(not(feature = "profiling"))]
    #[test]
    fn scope_is_zero_sized_when_profiling_is_disabled() {
        assert_eq!(std::mem::size_of::<ProfileScope>(), 0);
    }

    #[cfg(feature = "profiling")]
    #[serial_test::serial(profiling)]
    #[test]
    fn scope_records_samples_into_report() {
        reset();
        assert!(report().is_empty());

        {
            let _guard = scope(BrowserOp::Navigate);
            let started = std::time::Instant::now();
            while started.elapsed().is_zero() {
                std::hint::spin_loop();
            }
        }

        let snapshot = report();
        let nav = snapshot
            .operation(BrowserOp::Navigate)
            .expect("Navigate recorded");
        assert_eq!(nav.count, 1);
        assert!(nav.max_micros >= nav.min_micros);
        assert_eq!(snapshot.total_samples(), 1);
    }

    #[cfg(feature = "profiling")]
    #[serial_test::serial(profiling)]
    #[test]
    fn record_populates_hdr_percentiles_and_markdown_table() {
        reset();
        for micros in 1_u64..=100 {
            record(BrowserOp::Evaluate, Duration::from_micros(micros * 10));
        }
        record(BrowserOp::Captcha, Duration::from_micros(500));

        let snapshot = report();
        let eval = snapshot
            .operation(BrowserOp::Evaluate)
            .expect("Evaluate recorded");
        assert_eq!(eval.count, 100);
        assert_eq!(eval.min_micros, 10);
        assert_eq!(eval.max_micros, 1000);
        assert!(eval.p50_micros <= eval.p95_micros);
        assert!(eval.p95_micros <= eval.p99_micros);
        assert!(eval.p99_micros <= eval.p999_micros);
        assert!(eval.p50_micros >= 450 && eval.p50_micros <= 550);
        assert!(eval.p95_micros >= 900 && eval.p95_micros <= 1000);

        let table = snapshot.to_markdown_table();
        assert!(table.contains("| Operation | Count |"), "{table}");
        assert!(table.contains("| evaluate | 100 |"), "{table}");
        assert!(table.contains("| captcha | 1 |"), "{table}");
    }

    #[cfg(feature = "profiling")]
    #[serial_test::serial(profiling)]
    #[test]
    fn reset_clears_collected_stats() {
        reset();
        record(BrowserOp::Screenshot, Duration::from_micros(420));
        assert!(!report().is_empty());

        reset();
        let empty = report();
        assert!(empty.is_empty());
        assert_eq!(empty.total_samples(), 0);
        assert!(empty.to_markdown_table().contains("No profiling samples"));
    }
}
