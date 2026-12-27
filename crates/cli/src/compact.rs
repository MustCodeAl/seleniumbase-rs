//! Standalone token-efficient compact report renderer for `sbrs`, `sbrs-mcp`, and `sbrs-dev`.
//!
//! Produces deterministic, zero-ANSI structured output tailored for AI agents and piped
//! workflows:
//! - single-line summary header (`<TAG> | status=<OK|WARN|FAIL> | key=value ...`)
//! - ranked `HOTSPOTS:` counts for the dominant categories
//! - grouped and deduplicated item sections with bounded display caps and explicit
//!   `+N more [run: <filter>]` expansion hints
//! - actionable `NEXT:` commands
//!
//! Pure standalone Rust with zero runtime dependencies on external wrappers.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use seleniumbase_rs::cli::scripts::rich_helper::sanitize;

/// Default maximum number of items displayed per group before capping with a filter hint.
pub(crate) const DEFAULT_CAP: usize = 20;

/// Maximum number of hotspot buckets shown on the `HOTSPOTS:` summary line.
const MAX_HOTSPOTS: usize = 5;

/// High-level verdict printed in the compact report header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReportStatus {
    Ok,
    Warn,
    Fail,
}

impl ReportStatus {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Warn => "WARN",
            Self::Fail => "FAIL",
        }
    }
}

/// One grouped section inside a [`CompactReport`], bounded to `cap` items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompactGroup {
    label: String,
    total: usize,
    items: Vec<String>,
    cap: usize,
    overflow_hint: Option<String>,
}

impl CompactGroup {
    /// Creates a group whose items are displayed up to `cap`, with `total` representing the
    /// full pre-filter or pre-cap count.
    #[must_use]
    pub(crate) fn new(label: impl Into<String>, items: Vec<String>, total: usize) -> Self {
        Self {
            label: label.into(),
            total,
            items,
            cap: DEFAULT_CAP,
            overflow_hint: None,
        }
    }

    /// Overrides the per-group display cap.
    #[must_use]
    pub(crate) fn with_cap(mut self, cap: usize) -> Self {
        self.cap = cap;
        self
    }

    /// Attaches an explicit command hint printed when entries are omitted.
    #[must_use]
    pub(crate) fn with_overflow_hint(mut self, hint: impl Into<String>) -> Self {
        self.overflow_hint = Some(hint.into());
        self
    }
}

/// Builder for a deterministic, zero-ANSI compact CLI report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompactReport {
    tag: &'static str,
    status: ReportStatus,
    metrics: Vec<(String, String)>,
    hotspots: Vec<(String, usize)>,
    groups: Vec<CompactGroup>,
    next: Vec<String>,
}

impl CompactReport {
    /// Starts a new compact report with header `tag` and `status`.
    #[must_use]
    pub(crate) fn new(tag: &'static str, status: ReportStatus) -> Self {
        Self {
            tag,
            status,
            metrics: Vec::new(),
            hotspots: Vec::new(),
            groups: Vec::new(),
            next: Vec::new(),
        }
    }

    /// Appends a `key=value` metric to the single-line header.
    pub(crate) fn metric(&mut self, key: impl Into<String>, value: impl ToString) -> &mut Self {
        self.metrics
            .push((sanitize(&key.into()), sanitize(&value.to_string())));
        self
    }

    /// Sets ranked `(label, count)` hotspot buckets.
    pub(crate) fn hotspots(&mut self, hotspots: Vec<(String, usize)>) -> &mut Self {
        self.hotspots = hotspots;
        self
    }

    /// Appends a grouped section to the report body.
    pub(crate) fn group(&mut self, group: CompactGroup) -> &mut Self {
        self.groups.push(group);
        self
    }

    /// Appends an actionable follow-up command under `NEXT:`.
    pub(crate) fn next(&mut self, command: impl Into<String>) -> &mut Self {
        let clean = sanitize(&command.into());
        if !clean.is_empty() && !self.next.contains(&clean) {
            self.next.push(clean);
        }
        self
    }

    /// Renders the report as plain, zero-ANSI text ending with a single newline.
    #[must_use]
    pub(crate) fn render(&self) -> String {
        let mut out = String::new();
        let _ = write!(out, "{} | status={}", self.tag, self.status.as_str());
        for (key, value) in &self.metrics {
            let _ = write!(out, " | {key}={value}");
        }
        out.push('\n');

        let non_zero_hotspots: Vec<(&str, usize)> = self
            .hotspots
            .iter()
            .filter(|(_, count)| *count > 0)
            .map(|(label, count)| (label.as_str(), *count))
            .collect();
        if !non_zero_hotspots.is_empty() {
            out.push_str("HOTSPOTS: ");
            let shown = non_zero_hotspots.len().min(MAX_HOTSPOTS);
            for (idx, (label, count)) in non_zero_hotspots.iter().take(shown).enumerate() {
                if idx > 0 {
                    out.push_str(" | ");
                }
                let _ = write!(out, "{} ({count})", sanitize(label));
            }
            if non_zero_hotspots.len() > shown {
                let _ = write!(out, " (+{} more)", non_zero_hotspots.len() - shown);
            }
            out.push('\n');
        }

        for group in &self.groups {
            let label = sanitize(&group.label);
            let _ = writeln!(out, "{label} ({}):", group.total);
            let shown = group.items.len().min(group.cap);
            for item in group.items.iter().take(shown) {
                let _ = writeln!(out, "  - {}", sanitize(item));
            }
            let omitted = group.total.saturating_sub(shown);
            if omitted > 0 {
                match &group.overflow_hint {
                    Some(hint) => {
                        let _ = writeln!(out, "  +{omitted} more [run: {}]", sanitize(hint));
                    }
                    None => {
                        let _ = writeln!(out, "  +{omitted} more");
                    }
                }
            }
        }

        if !self.next.is_empty() {
            out.push_str("NEXT:\n");
            for cmd in &self.next {
                let _ = writeln!(out, "  - {cmd}");
            }
        }

        out
    }
}

/// Counts occurrences of each category label and sorts descending by count, then alphabetically.
#[must_use]
pub(crate) fn rank_hotspots<'a>(labels: impl IntoIterator<Item = &'a str>) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<&'a str, usize> = BTreeMap::new();
    for label in labels {
        *counts.entry(label).or_insert(0) += 1;
    }
    let mut ranked: Vec<(String, usize)> = counts
        .into_iter()
        .map(|(label, count)| (label.to_owned(), count))
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked
}

/// Deduplicates `items` while preserving first-seen order and annotating repeated entries
/// with `(xN)`.
#[must_use]
pub(crate) fn dedup_lines(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut order: Vec<String> = Vec::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for item in items {
        let clean = sanitize(&item);
        let entry = counts.entry(clean.clone()).or_insert(0);
        if *entry == 0 {
            order.push(clean);
        }
        *entry += 1;
    }
    order
        .into_iter()
        .map(|line| {
            let count = counts.get(&line).copied().unwrap_or(1);
            if count > 1 {
                format!("{line} (x{count})")
            } else {
                line
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_report_renders_zero_ansi_hotspots_capped_groups_and_hints() {
        let mut report = CompactReport::new("SBRS_TEST", ReportStatus::Warn);
        report.metric("total", 5).metric("issues", 3);
        report.hotspots(rank_hotspots(["chrome", "edge", "chrome", "firefox", "chrome"]));
        let deduped = dedup_lines(vec![
            "missing driver".to_owned(),
            "missing driver".to_owned(),
            "stale \x1b[31mcache\x1b[0m".to_owned(),
            "extra warning".to_owned(),
        ]);
        report.group(
            CompactGroup::new("ISSUES", deduped, 4)
                .with_cap(2)
                .with_overflow_hint("sbrs doctor"),
        );
        report.next("sbrs doctor --fix");

        let text = report.render();
        assert!(!text.contains('\x1b'), "must be zero-ANSI: {text:?}");
        assert!(text.starts_with("SBRS_TEST | status=WARN | total=5 | issues=3\n"));
        assert!(text.contains("HOTSPOTS: chrome (3) | edge (1) | firefox (1)\n"));
        assert!(text.contains("ISSUES (4):\n"));
        assert!(text.contains("  - missing driver (x2)\n"));
        assert!(text.contains("  - stale cache\n"));
        assert!(text.contains("  +2 more [run: sbrs doctor]\n"));
        assert!(text.contains("NEXT:\n  - sbrs doctor --fix\n"));
    }

    #[test]
    fn rank_hotspots_caps_at_five_and_notes_overflow() {
        let mut report = CompactReport::new("SBRS_HOT", ReportStatus::Ok);
        report.hotspots(rank_hotspots(["a", "b", "c", "d", "e", "f", "g"]));
        let text = report.render();
        assert!(text.contains("HOTSPOTS: a (1) | b (1) | c (1) | d (1) | e (1) (+2 more)\n"));
    }
}
