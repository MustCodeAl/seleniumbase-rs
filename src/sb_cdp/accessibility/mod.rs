//! WCAG accessibility auditing backed by `axe-core`.
//!
//! [`Page::assert_accessibility`](crate::sb_cdp::Page::assert_accessibility) and
//! `BaseCase::assert_accessibility` inject the pinned `axe-core` `4.14.1` engine
//! and fail when WCAG violations are detected. Call
//! [`Page::accessibility_report`](crate::sb_cdp::Page::accessibility_report) or
//! `BaseCase::accessibility_report` to inspect violations, incomplete checks,
//! and optional passing rules without failing immediately.
//!
//! By default ([`AccessibilitySource::Bundled`]), `axe.min.js` (`MPL-2.0`; see
//! `THIRD_PARTY_NOTICES.md`) is evaluated directly in the page so audits work
//! offline and under strict `script-src` Content Security Policies.
//!
//! # Examples
//!
//! ```no_run
//! use seleniumbase_rs::sb_cdp::{
//!     AccessibilityImpact, AccessibilityOptions, Browser, LaunchOptions, WcagLevel,
//! };
//!
//! # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! let browser = Browser::launch(LaunchOptions::default()).await?;
//! let page = browser.default_page().await?;
//! page.goto("https://example.com").await?;
//!
//! page.assert_accessibility().await?;
//!
//! let options = AccessibilityOptions::builder()
//!     .wcag_level(WcagLevel::Wcag21Aa)
//!     .minimum_impact(AccessibilityImpact::Serious)
//!     .exclude(".third-party-widget")
//!     .build()?;
//! let report = page.accessibility_report_with(&options).await?;
//! assert!(report.violations_at_least(AccessibilityImpact::Serious).is_empty());
//! # Ok(())
//! # }
//! ```

mod engine;

use std::collections::HashSet;
use std::fmt::{self, Write as _};
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize};

use crate::error::SeleniumBaseError;
use crate::sb_cdp::page::Page;

#[cfg(feature = "webdriver")]
pub(crate) use engine::{
    AccessibilitySurface, accessibility_report, axe_inject_expression, axe_loaded_expression,
    ensure_accessibility_passes,
};

impl Page {
    /// Audits the current document with `axe-core` using default options
    /// ([`WcagLevel::Wcag22Aa`]).
    ///
    /// Returns the full [`AccessibilityReport`] without failing when violations
    /// are found. Call [`assert_accessibility`](Self::assert_accessibility) to
    /// assert zero violations.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if script
    /// injection or `axe.run` fails, or [`ErrorKind::Json`](crate::ErrorKind::Json)
    /// if the returned report cannot be parsed.
    pub async fn accessibility_report(&self) -> Result<AccessibilityReport, SeleniumBaseError> {
        self.accessibility_report_with(&AccessibilityOptions::default())
            .await
    }

    /// Audits the current document with `axe-core` using custom `options`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if script
    /// injection or `axe.run` fails, [`ErrorKind::Download`](crate::ErrorKind::Download)
    /// if [`AccessibilitySource::Url`] fails to load, or
    /// [`ErrorKind::Json`](crate::ErrorKind::Json) if the report cannot be parsed.
    pub async fn accessibility_report_with(
        &self,
        options: &AccessibilityOptions,
    ) -> Result<AccessibilityReport, SeleniumBaseError> {
        engine::accessibility_report(self, options).await
    }

    /// Asserts that the current document passes `axe-core` WCAG 2.2 Level AA
    /// checks ([`AccessibilityOptions::default`]).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`](crate::ErrorKind::AssertionFailed)
    /// detailing any violating rules and elements, or the errors of
    /// [`accessibility_report`](Self::accessibility_report).
    pub async fn assert_accessibility(&self) -> Result<(), SeleniumBaseError> {
        self.assert_accessibility_with(&AccessibilityOptions::default())
            .await
    }

    /// Asserts that the current document passes `axe-core` checks configured by
    /// `options`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`](crate::ErrorKind::AssertionFailed)
    /// when violations meet `options.minimum_impact()` (or any violation when
    /// unset), or the errors of
    /// [`accessibility_report_with`](Self::accessibility_report_with).
    pub async fn assert_accessibility_with(
        &self,
        options: &AccessibilityOptions,
    ) -> Result<(), SeleniumBaseError> {
        let report = self.accessibility_report_with(options).await?;
        engine::ensure_accessibility_passes(&report, options)
    }
}

/// The pinned `axe-core` release bundled with this crate (`MPL-2.0`).
pub const AXE_CORE_VERSION: &str = "4.14.1";

/// Maximum `frameWaitTime` accepted by [`AccessibilityOptionsBuilder::frame_wait`] (1 hour).
const MAX_FRAME_WAIT: Duration = Duration::from_secs(3_600);

/// Maximum HTML snippet length shown in [`AccessibilityReport::format_summary`].
const SUMMARY_HTML_LIMIT: usize = 160;

/// Maximum number of violations listed per report summary.
const SUMMARY_VIOLATION_LIMIT: usize = 10;

/// Maximum number of nodes listed per violation in a report summary.
const SUMMARY_NODE_LIMIT: usize = 3;

/// WCAG conformance preset mapped to `axe-core` rule tags.
///
/// Each WCAG preset includes the cumulative tags from earlier levels at the same
/// or lower conformance tier (for example, [`WcagLevel::Wcag22Aa`] runs
/// `wcag2a`, `wcag2aa`, `wcag21a`, `wcag21aa`, and `wcag22aa`).
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::sb_cdp::WcagLevel;
///
/// assert_eq!(WcagLevel::default(), WcagLevel::Wcag22Aa);
/// assert!(WcagLevel::Wcag22Aa.tags().contains(&"wcag22aa"));
/// assert!(WcagLevel::Wcag22Aa.tags().contains(&"wcag2a"));
/// ```
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum WcagLevel {
    /// WCAG 2.0 Level A (`wcag2a`).
    Wcag2A,
    /// WCAG 2.0 Level AA (`wcag2a`, `wcag2aa`).
    Wcag2Aa,
    /// WCAG 2.0 Level AAA (`wcag2a`, `wcag2aa`, `wcag2aaa`).
    Wcag2Aaa,
    /// WCAG 2.1 Level A (`wcag2a`, `wcag21a`).
    Wcag21A,
    /// WCAG 2.1 Level AA (`wcag2a`, `wcag2aa`, `wcag21a`, `wcag21aa`).
    Wcag21Aa,
    /// WCAG 2.2 Level AA (`wcag2a`, `wcag2aa`, `wcag21a`, `wcag21aa`, `wcag22aa`).
    #[default]
    Wcag22Aa,
    /// Run `axe-core`'s full default ruleset without a `runOnly` tag filter.
    All,
}

impl WcagLevel {
    /// Returns the `axe-core` rule tags corresponding to this level.
    ///
    /// [`WcagLevel::All`] returns an empty slice so `axe.run` executes its
    /// built-in default rule selection without tag filtering.
    #[must_use]
    pub const fn tags(self) -> &'static [&'static str] {
        match self {
            Self::Wcag2A => &["wcag2a"],
            Self::Wcag2Aa => &["wcag2a", "wcag2aa"],
            Self::Wcag2Aaa => &["wcag2a", "wcag2aa", "wcag2aaa"],
            Self::Wcag21A => &["wcag2a", "wcag21a"],
            Self::Wcag21Aa => &["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"],
            Self::Wcag22Aa => &["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"],
            Self::All => &[],
        }
    }

    /// Returns the canonical lowercase string identifier for this level.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wcag2A => "wcag2a",
            Self::Wcag2Aa => "wcag2aa",
            Self::Wcag2Aaa => "wcag2aaa",
            Self::Wcag21A => "wcag21a",
            Self::Wcag21Aa => "wcag21aa",
            Self::Wcag22Aa => "wcag22aa",
            Self::All => "all",
        }
    }
}

impl fmt::Display for WcagLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for WcagLevel {
    type Err = SeleniumBaseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "wcag2a" | "wcag2.0a" | "2a" | "2.0a" => Ok(Self::Wcag2A),
            "wcag2aa" | "wcag2.0aa" | "2aa" | "2.0aa" => Ok(Self::Wcag2Aa),
            "wcag2aaa" | "wcag2.0aaa" | "2aaa" | "2.0aaa" => Ok(Self::Wcag2Aaa),
            "wcag21a" | "wcag2.1a" | "21a" | "2.1a" => Ok(Self::Wcag21A),
            "wcag21aa" | "wcag2.1aa" | "21aa" | "2.1aa" => Ok(Self::Wcag21Aa),
            "wcag22aa" | "wcag2.2aa" | "22aa" | "2.2aa" => Ok(Self::Wcag22Aa),
            "all" => Ok(Self::All),
            _ => Err(SeleniumBaseError::parse(
                s,
                "a WCAG level such as wcag2a, wcag2aa, wcag21aa, wcag22aa, or all",
            )),
        }
    }
}

/// Severity of an `axe-core` accessibility violation, ordered from least to most severe.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::sb_cdp::AccessibilityImpact;
///
/// assert!(AccessibilityImpact::Serious < AccessibilityImpact::Critical);
/// assert_eq!(AccessibilityImpact::Moderate.to_string(), "moderate");
/// ```
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum AccessibilityImpact {
    /// Minor inconvenience for assistive technology users.
    Minor,
    /// Moderate barrier that requires workaround or extra effort.
    Moderate,
    /// Serious barrier that makes content difficult to use.
    Serious,
    /// Critical blocker that prevents access for affected users.
    Critical,
}

impl AccessibilityImpact {
    /// Returns the canonical lowercase `axe-core` impact label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Minor => "minor",
            Self::Moderate => "moderate",
            Self::Serious => "serious",
            Self::Critical => "critical",
        }
    }
}

impl fmt::Display for AccessibilityImpact {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AccessibilityImpact {
    type Err = SeleniumBaseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "minor" => Ok(Self::Minor),
            "moderate" => Ok(Self::Moderate),
            "serious" => Ok(Self::Serious),
            "critical" => Ok(Self::Critical),
            _ => Err(SeleniumBaseError::parse(
                s,
                "an impact level: minor, moderate, serious, or critical",
            )),
        }
    }
}

/// Where the `axe-core` runtime script comes from when auditing a page.
///
/// [`AccessibilitySource::Bundled`] is the default and embeds `axe.min.js`
/// directly into the library so audits require no network access and are not
/// blocked by page `script-src` Content Security Policies.
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum AccessibilitySource {
    /// Evaluate the bundled, pinned `axe.min.js` (`4.14.1`, `MPL-2.0`) directly.
    #[default]
    Bundled,
    /// Evaluate a caller-supplied `axe-core` JavaScript bundle directly.
    Script(String),
    /// Load `axe-core` via a `<script src="...">` tag from `url`.
    Url(String),
}

impl AccessibilitySource {
    /// Creates an [`AccessibilitySource::Script`] from custom JavaScript source.
    #[must_use]
    pub fn script(source: impl Into<String>) -> Self {
        Self::Script(source.into())
    }

    /// Creates an [`AccessibilitySource::Url`] pointing to a script URL.
    #[must_use]
    pub fn url(url: impl Into<String>) -> Self {
        Self::Url(url.into())
    }
}

/// Configuration for an `axe-core` accessibility audit.
///
/// Construct defaults with [`AccessibilityOptions::new`] or customize fields
/// through [`AccessibilityOptions::builder`].
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::sb_cdp::{AccessibilityImpact, AccessibilityOptions, WcagLevel};
///
/// # fn main() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
/// let options = AccessibilityOptions::builder()
///     .wcag_level(WcagLevel::Wcag21Aa)
///     .best_practices(true)
///     .minimum_impact(AccessibilityImpact::Serious)
///     .exclude("#ads")
///     .build()?;
/// assert_eq!(options.wcag_level(), WcagLevel::Wcag21Aa);
/// assert!(options.best_practices());
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct AccessibilityOptions {
    wcag_level: WcagLevel,
    best_practices: bool,
    extra_tags: Vec<String>,
    enabled_rules: Vec<String>,
    disabled_rules: Vec<String>,
    include: Vec<String>,
    exclude: Vec<String>,
    minimum_impact: Option<AccessibilityImpact>,
    iframes: bool,
    frame_wait: Option<Duration>,
    include_passes: bool,
    source: AccessibilitySource,
}

impl Default for AccessibilityOptions {
    fn default() -> Self {
        Self {
            wcag_level: WcagLevel::Wcag22Aa,
            best_practices: false,
            extra_tags: Vec::new(),
            enabled_rules: Vec::new(),
            disabled_rules: Vec::new(),
            include: Vec::new(),
            exclude: Vec::new(),
            minimum_impact: None,
            iframes: true,
            frame_wait: None,
            include_passes: false,
            source: AccessibilitySource::Bundled,
        }
    }
}

impl AccessibilityOptions {
    /// Default options: [`WcagLevel::Wcag22Aa`], `iframes = true`, bundled
    /// `axe-core`, and any violation causes assertion failure.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a builder starting from [`AccessibilityOptions::default`].
    #[must_use]
    pub fn builder() -> AccessibilityOptionsBuilder {
        AccessibilityOptionsBuilder::default()
    }

    /// Converts these options back into a builder for further edits.
    #[must_use]
    pub fn into_builder(self) -> AccessibilityOptionsBuilder {
        AccessibilityOptionsBuilder {
            wcag_level: self.wcag_level,
            best_practices: self.best_practices,
            extra_tags: self.extra_tags,
            enabled_rules: self.enabled_rules,
            disabled_rules: self.disabled_rules,
            include: self.include,
            exclude: self.exclude,
            minimum_impact: self.minimum_impact,
            iframes: self.iframes,
            frame_wait: self.frame_wait,
            include_passes: self.include_passes,
            source: self.source,
        }
    }

    /// Returns the configured WCAG conformance level preset.
    #[must_use]
    pub const fn wcag_level(&self) -> WcagLevel {
        self.wcag_level
    }

    /// Whether Deque `best-practice` rules are included alongside WCAG rules.
    #[must_use]
    pub const fn best_practices(&self) -> bool {
        self.best_practices
    }

    /// Extra `axe-core` tags added beyond [`wcag_level`](Self::wcag_level).
    #[must_use]
    pub fn extra_tags(&self) -> &[String] {
        &self.extra_tags
    }

    /// Rule IDs explicitly enabled for the audit.
    #[must_use]
    pub fn enabled_rules(&self) -> &[String] {
        &self.enabled_rules
    }

    /// Rule IDs explicitly disabled for the audit.
    #[must_use]
    pub fn disabled_rules(&self) -> &[String] {
        &self.disabled_rules
    }

    /// CSS selectors included in the audit scope (empty means whole document).
    #[must_use]
    pub fn include(&self) -> &[String] {
        &self.include
    }

    /// CSS selectors excluded from the audit scope.
    #[must_use]
    pub fn exclude(&self) -> &[String] {
        &self.exclude
    }

    /// Minimum violation impact required to fail `assert_accessibility_with`.
    #[must_use]
    pub const fn minimum_impact(&self) -> Option<AccessibilityImpact> {
        self.minimum_impact
    }

    /// Whether same-origin `<iframe>` elements are audited.
    #[must_use]
    pub const fn iframes(&self) -> bool {
        self.iframes
    }

    /// Custom timeout `axe-core` waits for embedded frames, if set.
    #[must_use]
    pub const fn frame_wait(&self) -> Option<Duration> {
        self.frame_wait
    }

    /// Whether passing and inapplicable rule summaries are collected.
    #[must_use]
    pub const fn include_passes(&self) -> bool {
        self.include_passes
    }

    /// Script source used to load `axe-core`.
    #[must_use]
    pub const fn source(&self) -> &AccessibilitySource {
        &self.source
    }

    /// Returns the deduplicated `axe-core` tag list sent in `runOnly`, or an
    /// empty vector when [`WcagLevel::All`] is active with no extra tags.
    #[must_use]
    pub fn resolved_tags(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut tags = Vec::new();
        let mut push_unique = |tag: &str| {
            let owned = tag.to_owned();
            if seen.insert(owned.clone()) {
                tags.push(owned);
            }
        };
        for &tag in self.wcag_level.tags() {
            push_unique(tag);
        }
        if self.best_practices {
            push_unique("best-practice");
        }
        for tag in &self.extra_tags {
            push_unique(tag);
        }
        tags
    }

    /// Ensures `axe-core` is loaded into `surface` according to `self.source`.
    pub(super) async fn inject_into<S: engine::AccessibilitySurface + Sync>(
        &self,
        surface: &S,
        bundled_js: &str,
    ) -> Result<(), SeleniumBaseError> {
        if surface.is_axe_loaded().await? {
            return Ok(());
        }
        match &self.source {
            AccessibilitySource::Bundled => surface.inject_axe_script(bundled_js).await,
            AccessibilitySource::Script(custom) => surface.inject_axe_script(custom).await,
            AccessibilitySource::Url(url) => {
                surface.inject_axe_url(url).await?;
                if !surface.is_axe_loaded().await? {
                    return Err(SeleniumBaseError::download(
                        url,
                        "script loaded but did not define window.axe.run",
                    ));
                }
                Ok(())
            }
        }
    }
}

/// Validates and assembles WCAG presets, rule overrides, DOM scopes, and script source into [`AccessibilityOptions`].
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct AccessibilityOptionsBuilder {
    wcag_level: WcagLevel,
    best_practices: bool,
    extra_tags: Vec<String>,
    enabled_rules: Vec<String>,
    disabled_rules: Vec<String>,
    include: Vec<String>,
    exclude: Vec<String>,
    minimum_impact: Option<AccessibilityImpact>,
    iframes: bool,
    frame_wait: Option<Duration>,
    include_passes: bool,
    source: AccessibilitySource,
}

impl Default for AccessibilityOptionsBuilder {
    fn default() -> Self {
        AccessibilityOptions::default().into_builder()
    }
}

impl AccessibilityOptionsBuilder {
    /// Creates a builder initialized with [`AccessibilityOptions::default`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the WCAG conformance preset (defaults to [`WcagLevel::Wcag22Aa`]).
    #[must_use]
    pub fn wcag_level(mut self, level: WcagLevel) -> Self {
        self.wcag_level = level;
        self
    }

    /// Includes or excludes `axe-core`'s `best-practice` rules (defaults to `false`).
    #[must_use]
    pub fn best_practices(mut self, include: bool) -> Self {
        self.best_practices = include;
        self
    }

    /// Appends one additional `axe-core` tag (for example `"section508"` or `"ACT"`).
    #[must_use]
    pub fn extra_tag(mut self, tag: impl Into<String>) -> Self {
        self.extra_tags.push(tag.into());
        self
    }

    /// Appends multiple additional `axe-core` tags.
    #[must_use]
    pub fn extra_tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.extra_tags.extend(tags.into_iter().map(Into::into));
        self
    }

    /// Explicitly enables an `axe-core` rule by ID (for example `"color-contrast"`).
    #[must_use]
    pub fn enable_rule(mut self, rule_id: impl Into<String>) -> Self {
        self.enabled_rules.push(rule_id.into());
        self
    }

    /// Explicitly enables multiple `axe-core` rules by ID.
    #[must_use]
    pub fn enabled_rules<I, S>(mut self, rules: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.enabled_rules.extend(rules.into_iter().map(Into::into));
        self
    }

    /// Explicitly disables an `axe-core` rule by ID.
    #[must_use]
    pub fn disable_rule(mut self, rule_id: impl Into<String>) -> Self {
        self.disabled_rules.push(rule_id.into());
        self
    }

    /// Explicitly disables multiple `axe-core` rules by ID.
    #[must_use]
    pub fn disabled_rules<I, S>(mut self, rules: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.disabled_rules
            .extend(rules.into_iter().map(Into::into));
        self
    }

    /// Restricts the audit to elements matching `css_selector`.
    ///
    /// Repeat to include multiple subtrees. When none are set, the entire
    /// `document` is audited.
    #[must_use]
    pub fn include(mut self, css_selector: impl Into<String>) -> Self {
        self.include.push(css_selector.into());
        self
    }

    /// Excludes elements matching `css_selector` from the audit.
    #[must_use]
    pub fn exclude(mut self, css_selector: impl Into<String>) -> Self {
        self.exclude.push(css_selector.into());
        self
    }

    /// Sets the minimum impact threshold for `assert_accessibility_with` to fail.
    ///
    /// Violations below this severity are still captured in [`AccessibilityReport`].
    #[must_use]
    pub fn minimum_impact(mut self, impact: AccessibilityImpact) -> Self {
        self.minimum_impact = Some(impact);
        self
    }

    /// Controls whether `axe-core` scans inside same-origin `<iframe>` elements
    /// (defaults to `true`).
    #[must_use]
    pub fn iframes(mut self, enabled: bool) -> Self {
        self.iframes = enabled;
        self
    }

    /// Sets how long `axe-core` waits for embedded frames (`frameWaitTime`).
    #[must_use]
    pub fn frame_wait(mut self, timeout: Duration) -> Self {
        self.frame_wait = Some(timeout);
        self
    }

    /// Collects passing and inapplicable rule summaries in addition to
    /// violations and incomplete checks (defaults to `false`).
    #[must_use]
    pub fn include_passes(mut self, include: bool) -> Self {
        self.include_passes = include;
        self
    }

    /// Selects how `axe-core` is loaded into the page.
    #[must_use]
    pub fn source(mut self, source: AccessibilitySource) -> Self {
        self.source = source;
        self
    }

    /// Validates invariants and constructs [`AccessibilityOptions`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) when:
    /// - any tag, rule ID, or `include`/`exclude` CSS selector is blank;
    /// - the same rule ID appears in both `enabled_rules` and `disabled_rules`;
    /// - `frame_wait` is zero or exceeds one hour;
    /// - [`AccessibilitySource::Script`] is blank or [`AccessibilitySource::Url`]
    ///   is not a valid `http://` or `https://` URL.
    pub fn build(self) -> Result<AccessibilityOptions, SeleniumBaseError> {
        let extra_tags = normalize_non_empty(self.extra_tags, "extra_tags")?;
        let enabled_rules = normalize_non_empty(self.enabled_rules, "enabled_rules")?;
        let disabled_rules = normalize_non_empty(self.disabled_rules, "disabled_rules")?;
        let include = normalize_non_empty(self.include, "include")?;
        let exclude = normalize_non_empty(self.exclude, "exclude")?;

        ensure_no_rule_conflict(&enabled_rules, &disabled_rules)?;
        validate_frame_wait(self.frame_wait)?;
        let source = validate_source(self.source)?;

        Ok(AccessibilityOptions {
            wcag_level: self.wcag_level,
            best_practices: self.best_practices,
            extra_tags,
            enabled_rules,
            disabled_rules,
            include,
            exclude,
            minimum_impact: self.minimum_impact,
            iframes: self.iframes,
            frame_wait: self.frame_wait,
            include_passes: self.include_passes,
            source,
        })
    }
}

fn normalize_non_empty(values: Vec<String>, field: &str) -> Result<Vec<String>, SeleniumBaseError> {
    let mut out = Vec::with_capacity(values.len());
    for value in values {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(SeleniumBaseError::invalid_config(format!(
                "accessibility option '{field}' cannot contain an empty value"
            )));
        }
        out.push(trimmed.to_owned());
    }
    Ok(out)
}

fn ensure_no_rule_conflict(
    enabled: &[String],
    disabled: &[String],
) -> Result<(), SeleniumBaseError> {
    let disabled_set: HashSet<&str> = disabled.iter().map(String::as_str).collect();
    if let Some(conflict) = enabled
        .iter()
        .find(|rule| disabled_set.contains(rule.as_str()))
    {
        return Err(SeleniumBaseError::invalid_config(format!(
            "accessibility rule '{conflict}' cannot be both enabled and disabled"
        )));
    }
    Ok(())
}

fn validate_frame_wait(wait: Option<Duration>) -> Result<(), SeleniumBaseError> {
    let Some(duration) = wait else {
        return Ok(());
    };
    if duration.is_zero() {
        return Err(SeleniumBaseError::invalid_config(
            "accessibility frame_wait must be greater than zero",
        ));
    }
    if duration > MAX_FRAME_WAIT {
        return Err(SeleniumBaseError::invalid_config(format!(
            "accessibility frame_wait ({} s) exceeds maximum of {} s",
            duration.as_secs(),
            MAX_FRAME_WAIT.as_secs()
        )));
    }
    Ok(())
}

fn validate_source(source: AccessibilitySource) -> Result<AccessibilitySource, SeleniumBaseError> {
    match source {
        AccessibilitySource::Bundled => Ok(AccessibilitySource::Bundled),
        AccessibilitySource::Script(code) => {
            if code.trim().is_empty() {
                return Err(SeleniumBaseError::invalid_config(
                    "accessibility script source cannot be empty",
                ));
            }
            Ok(AccessibilitySource::Script(code))
        }
        AccessibilitySource::Url(url) => {
            let trimmed = url.trim();
            if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
                return Err(SeleniumBaseError::invalid_config(format!(
                    "accessibility script URL must use http:// or https:// (got {url:?})"
                )));
            }
            Ok(AccessibilitySource::Url(trimmed.to_owned()))
        }
    }
}

/// One individual `axe-core` check evaluation (`any`, `all`, or `none`) on a node.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AccessibilityCheck {
    /// Check identifier (for example `"color-contrast"`).
    pub id: String,
    /// Severity reported for this check, when recognized.
    #[serde(default, deserialize_with = "deserialize_optional_impact")]
    pub impact: Option<AccessibilityImpact>,
    /// Human-readable reason explaining the check result.
    pub message: String,
}

/// A single DOM element flagged by an `axe-core` rule.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AccessibilityNode {
    /// Selector path(s) locating the element. Shadow DOM chains are joined with `" >>> "`.
    #[serde(default, deserialize_with = "deserialize_targets")]
    pub target: Vec<String>,
    /// Outer HTML snippet of the flagged element.
    #[serde(default)]
    pub html: String,
    /// Multi-line failure summary generated by `axe-core`.
    #[serde(default, alias = "failureSummary")]
    pub failure_summary: Option<String>,
    /// Checks where at least one must pass.
    #[serde(default)]
    pub any: Vec<AccessibilityCheck>,
    /// Checks where all must pass.
    #[serde(default)]
    pub all: Vec<AccessibilityCheck>,
    /// Checks where none may pass.
    #[serde(default)]
    pub none: Vec<AccessibilityCheck>,
}

impl AccessibilityNode {
    /// Returns the first CSS/shadow/frame selector path targeting this element, if present.
    #[must_use]
    pub fn primary_selector(&self) -> Option<&str> {
        self.target.first().map(String::as_str)
    }
}

/// One accessibility rule violation or incomplete check reported by `axe-core`.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AccessibilityViolation {
    /// Stable `axe-core` rule identifier (for example `"image-alt"`).
    pub id: String,
    /// Overall violation impact level.
    #[serde(default, deserialize_with = "deserialize_optional_impact")]
    pub impact: Option<AccessibilityImpact>,
    /// Rule classification tags (for example `"wcag2a"`, `"wcag111"`, `"cat.text-alternatives"`).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Detailed rule description.
    #[serde(default)]
    pub description: String,
    /// Short imperative summary of the requirement.
    #[serde(default)]
    pub help: String,
    /// Link to Deque University remediation guidance.
    #[serde(default, alias = "helpUrl")]
    pub help_url: String,
    /// Specific DOM elements that triggered this rule.
    #[serde(default)]
    pub nodes: Vec<AccessibilityNode>,
}

impl AccessibilityViolation {
    /// Number of DOM nodes flagged by this violation.
    #[must_use]
    pub const fn violating_node_count(&self) -> usize {
        self.nodes.len()
    }
}

/// Summary of a passing or inapplicable `axe-core` rule.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AccessibilityRuleSummary {
    /// Stable `axe-core` rule identifier.
    pub id: String,
    /// Rule classification tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Detailed rule description.
    #[serde(default)]
    pub description: String,
    /// Short imperative summary.
    #[serde(default)]
    pub help: String,
    /// Link to Deque University remediation guidance.
    #[serde(default, alias = "helpUrl")]
    pub help_url: String,
    /// Number of nodes evaluated for this rule.
    #[serde(default)]
    pub node_count: usize,
}

/// Complete accessibility audit report returned by `axe-core`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AccessibilityReport {
    /// Audited page URL reported by `axe-core`.
    #[serde(default)]
    pub url: String,
    /// ISO-8601 timestamp when `axe-core` finished the run.
    #[serde(default)]
    pub timestamp: String,
    /// Engine name (typically `"axe-core"`).
    #[serde(default)]
    pub engine_name: String,
    /// Engine version (for example `"4.14.1"`).
    #[serde(default)]
    pub engine_version: String,
    /// Rules that failed on one or more elements.
    #[serde(default)]
    pub violations: Vec<AccessibilityViolation>,
    /// Rules that could not be determined automatically and need manual review.
    #[serde(default)]
    pub incomplete: Vec<AccessibilityViolation>,
    /// Rules that passed (populated when [`AccessibilityOptionsBuilder::include_passes`] is `true`).
    #[serde(default)]
    pub passes: Vec<AccessibilityRuleSummary>,
    /// Inapplicable rules (populated when [`AccessibilityOptionsBuilder::include_passes`] is `true`).
    #[serde(default)]
    pub inapplicable: Vec<AccessibilityRuleSummary>,
    /// Number of inapplicable rules evaluated during the audit.
    #[serde(default)]
    pub inapplicable_count: usize,
}

impl AccessibilityReport {
    /// Returns `true` when zero violations were found.
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }

    /// Number of violated rules in this report.
    #[must_use]
    pub const fn violation_count(&self) -> usize {
        self.violations.len()
    }

    /// Total number of violating DOM nodes summed across all rules.
    #[must_use]
    pub fn total_violating_nodes(&self) -> usize {
        self.violations.iter().map(|v| v.nodes.len()).sum()
    }

    /// Returns all violations whose impact is at least `minimum`.
    #[must_use]
    pub fn violations_at_least(
        &self,
        minimum: AccessibilityImpact,
    ) -> Vec<&AccessibilityViolation> {
        self.violations
            .iter()
            .filter(|violation| violation.impact.is_some_and(|impact| impact >= minimum))
            .collect()
    }

    /// Returns `true` if at least one violation has impact `>= minimum`.
    #[must_use]
    pub fn has_violations_at_least(&self, minimum: AccessibilityImpact) -> bool {
        self.violations
            .iter()
            .any(|violation| violation.impact.is_some_and(|impact| impact >= minimum))
    }

    /// Formats a human-readable summary of all violations in this report.
    #[must_use]
    pub fn format_summary(&self) -> String {
        let refs: Vec<&AccessibilityViolation> = self.violations.iter().collect();
        self.format_selected_summary(&refs, None)
    }

    pub(crate) fn format_selected_summary(
        &self,
        violations: &[&AccessibilityViolation],
        minimum_impact: Option<AccessibilityImpact>,
    ) -> String {
        let location = if self.url.is_empty() {
            "the current page"
        } else {
            self.url.as_str()
        };
        if violations.is_empty() {
            return format!(
                "0 accessibility violations on {location} ({} {}",
                self.engine_name, self.engine_version
            ) + ")";
        }

        let total_nodes: usize = violations.iter().map(|v| v.nodes.len()).sum();
        let mut out = String::new();
        match minimum_impact {
            Some(min) => {
                let _ = write!(
                    out,
                    "{} accessibility violation(s) at or above {min} ({total_nodes} node(s); {} total rule(s)) on {location}:",
                    violations.len(),
                    self.violations.len()
                );
            }
            None => {
                let _ = write!(
                    out,
                    "{} accessibility violation(s) ({total_nodes} node(s)) on {location}:",
                    violations.len()
                );
            }
        }

        for violation in violations.iter().take(SUMMARY_VIOLATION_LIMIT) {
            append_violation_summary(&mut out, violation);
        }
        if violations.len() > SUMMARY_VIOLATION_LIMIT {
            let _ = write!(
                out,
                "\n... and {} more violation rule(s)",
                violations.len() - SUMMARY_VIOLATION_LIMIT
            );
        }
        out
    }

    /// Writes this report as pretty-printed JSON to `path`, creating parent
    /// directories if needed.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Json`](crate::ErrorKind::Json) if serialization fails,
    /// or [`ErrorKind::Io`](crate::ErrorKind::Io) if creating directories or
    /// writing the file fails.
    pub fn save_json(&self, path: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(self)?;
        std::fs::write(path, body)?;
        Ok(())
    }
}

impl fmt::Display for AccessibilityReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_summary())
    }
}

fn append_violation_summary(out: &mut String, violation: &AccessibilityViolation) {
    let impact = violation
        .impact
        .map_or("unknown", AccessibilityImpact::as_str);
    let _ = write!(
        out,
        "\n- [{}] {} ({} node(s)): {}",
        impact,
        violation.id,
        violation.nodes.len(),
        violation.help
    );
    if !violation.help_url.is_empty() {
        let _ = write!(out, " ({})", violation.help_url);
    }
    for node in violation.nodes.iter().take(SUMMARY_NODE_LIMIT) {
        let target = if node.target.is_empty() {
            "<unknown target>".to_owned()
        } else {
            node.target.join(", ")
        };
        let snippet = compact_snippet(&node.html, SUMMARY_HTML_LIMIT);
        let _ = write!(out, "\n  * target: {target} | html: {snippet}");
    }
    if violation.nodes.len() > SUMMARY_NODE_LIMIT {
        let _ = write!(
            out,
            "\n  * ... and {} more node(s)",
            violation.nodes.len() - SUMMARY_NODE_LIMIT
        );
    }
}

fn compact_snippet(raw: &str, max_chars: usize) -> String {
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawTargetEntry {
    Single(String),
    Shadow(Vec<String>),
}

fn deserialize_targets<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let entries = Option::<Vec<RawTargetEntry>>::deserialize(deserializer)?.unwrap_or_default();
    Ok(entries
        .into_iter()
        .map(|entry| match entry {
            RawTargetEntry::Single(selector) => selector,
            RawTargetEntry::Shadow(chain) => chain.join(" >>> "),
        })
        .collect())
}

fn deserialize_optional_impact<'de, D>(
    deserializer: D,
) -> Result<Option<AccessibilityImpact>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<String>::deserialize(deserializer)?;
    Ok(raw
        .as_deref()
        .and_then(|value| AccessibilityImpact::from_str(value).ok()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wcag_levels_expand_cumulatively_and_parse() {
        assert_eq!(WcagLevel::default(), WcagLevel::Wcag22Aa);
        assert_eq!(WcagLevel::Wcag2A.tags(), ["wcag2a"]);
        assert_eq!(WcagLevel::Wcag2Aa.tags(), ["wcag2a", "wcag2aa"]);
        assert_eq!(
            WcagLevel::Wcag21Aa.tags(),
            ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"]
        );
        assert_eq!(
            WcagLevel::Wcag22Aa.tags(),
            ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]
        );
        let no_tags: &[&str] = &[];
        assert_eq!(WcagLevel::All.tags(), no_tags);

        for level in [
            WcagLevel::Wcag2A,
            WcagLevel::Wcag2Aa,
            WcagLevel::Wcag2Aaa,
            WcagLevel::Wcag21A,
            WcagLevel::Wcag21Aa,
            WcagLevel::Wcag22Aa,
            WcagLevel::All,
        ] {
            let parsed: WcagLevel = level.to_string().parse().expect("round trip parses");
            assert_eq!(parsed, level);
        }
        assert_eq!(
            "WCAG2.2AA".parse::<WcagLevel>().expect("parse value"),
            WcagLevel::Wcag22Aa
        );
        assert!("bogus".parse::<WcagLevel>().is_err());
    }

    #[test]
    fn impact_ordering_and_parsing_work() {
        assert!(AccessibilityImpact::Minor < AccessibilityImpact::Moderate);
        assert!(AccessibilityImpact::Moderate < AccessibilityImpact::Serious);
        assert!(AccessibilityImpact::Serious < AccessibilityImpact::Critical);
        assert_eq!(
            "SERIOUS"
                .parse::<AccessibilityImpact>()
                .expect("parse value"),
            AccessibilityImpact::Serious
        );
        assert!("unknown".parse::<AccessibilityImpact>().is_err());
    }

    #[test]
    fn builder_validates_invariants_and_resolves_tags() {
        let built = AccessibilityOptions::builder()
            .wcag_level(WcagLevel::Wcag21Aa)
            .best_practices(true)
            .extra_tag("wcag21aa")
            .extra_tag("section508")
            .enable_rule("color-contrast")
            .disable_rule("region")
            .include("#main")
            .exclude(" .ads ")
            .minimum_impact(AccessibilityImpact::Serious)
            .iframes(false)
            .frame_wait(Duration::from_secs(5))
            .include_passes(true)
            .source(AccessibilitySource::url("https://example.com/axe.min.js"))
            .build()
            .expect("build instance");

        assert_eq!(
            built.resolved_tags(),
            [
                "wcag2a",
                "wcag2aa",
                "wcag21a",
                "wcag21aa",
                "best-practice",
                "section508"
            ]
        );
        assert_eq!(built.exclude(), [".ads"]);
        assert!(!built.iframes());
        assert!(built.include_passes());
        assert_eq!(built.frame_wait(), Some(Duration::from_secs(5)));

        let conflict = AccessibilityOptions::builder()
            .enable_rule("image-alt")
            .disable_rule("image-alt")
            .build();
        assert!(conflict.is_err());

        assert!(
            AccessibilityOptions::builder()
                .include("  ")
                .build()
                .is_err()
        );
        assert!(
            AccessibilityOptions::builder()
                .frame_wait(Duration::ZERO)
                .build()
                .is_err()
        );
        assert!(
            AccessibilityOptions::builder()
                .source(AccessibilitySource::script("   "))
                .build()
                .is_err()
        );
        assert!(
            AccessibilityOptions::builder()
                .source(AccessibilitySource::url("ftp://example.com/axe.js"))
                .build()
                .is_err()
        );
    }

    #[test]
    fn deserializes_shadow_dom_targets_and_unknown_check_impacts() {
        let json = serde_json::json!({
            "url": "https://example.test/app",
            "timestamp": "2026-12-01T00:00:00.000Z",
            "engine_name": "axe-core",
            "engine_version": "4.14.1",
            "violations": [{
                "id": "button-name",
                "impact": "critical",
                "tags": ["wcag2a", "wcag412"],
                "description": "Ensures buttons have discernible text",
                "help": "Buttons must have discernible text",
                "helpUrl": "https://dequeuniversity.com/rules/axe/4.14/button-name",
                "nodes": [{
                    "target": [["#widget-host", "button.icon-only"], "#fallback"],
                    "html": "<button class=\"icon-only\"></button>",
                    "failureSummary": "Fix any of the following:\n  Element does not have inner text",
                    "any": [{ "id": "button-has-visible-text", "impact": "critical", "message": "Element does not have inner text" }],
                    "all": [{ "id": "custom-check", "impact": "", "message": "Empty impact stays None" }],
                    "none": []
                }]
            }],
            "incomplete": [],
            "passes": [],
            "inapplicable": [],
            "inapplicable_count": 42
        });

        let report: AccessibilityReport =
            serde_json::from_value(json).expect("deserialize JSON value");
        assert!(!report.is_clean());
        assert_eq!(report.violation_count(), 1);
        assert_eq!(report.total_violating_nodes(), 1);
        assert_eq!(
            report.violations[0].nodes[0].target,
            ["#widget-host >>> button.icon-only", "#fallback"]
        );
        assert_eq!(
            report.violations[0].nodes[0].primary_selector(),
            Some("#widget-host >>> button.icon-only")
        );
        assert_eq!(report.violations[0].nodes[0].all[0].impact, None);
        assert!(report.has_violations_at_least(AccessibilityImpact::Serious));
        assert!(report.format_summary().contains("button-name"));
        assert!(
            report
                .format_summary()
                .contains("#widget-host >>> button.icon-only")
        );
    }

    #[test]
    fn report_saves_pretty_json_creating_parent_directory() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let out_path = dir.path().join("nested").join("a11y.json");
        let report = AccessibilityReport {
            url: "https://example.test".to_owned(),
            engine_name: "axe-core".to_owned(),
            engine_version: AXE_CORE_VERSION.to_owned(),
            ..AccessibilityReport::default()
        };

        report
            .save_json(&out_path)
            .expect("save json should succeed");
        let saved: AccessibilityReport =
            serde_json::from_str(&std::fs::read_to_string(&out_path).expect("read file to string"))
                .expect("parse JSON string");
        assert_eq!(saved, report);
    }
}
