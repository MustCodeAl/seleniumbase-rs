//! Run-wide settings for a `BaseCase` (feature `webdriver`): the Python
//! `--demo`, `--slow`, `--demo-sleep`, `--message-duration`,
//! `--skip-js-waits`, `--record-sleep`, `--visual-baseline`, `--highlights`,
//! `--interval`, `--verify-delay`, `--check-js`, `--wfa`,
//! `--disable-beforeunload` and `--timeout-multiplier` options.
//!
//! Python reads these from the pytest command line. Here they are plain data a
//! test hands to `BaseCase::set_run_settings`:
//!
//! ```
//! use std::time::Duration;
//! use seleniumbase_rs::api::run_settings::{PauseKind, RunSettings};
//!
//! let settings = RunSettings::builder()
//!     .slow_mode(true)
//!     .demo_sleep(Duration::from_millis(500))
//!     .build();
//! assert_eq!(settings.pause_for(PauseKind::Full), Duration::from_millis(500));
//! ```

#[cfg(feature = "webdriver")]
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
#[cfg(feature = "webdriver")]
use serde_json::{Value, json};

#[cfg(feature = "webdriver")]
use crate::artifacts::{confined_path, safe_stem};
#[cfg(feature = "webdriver")]
use crate::base::html::BeautifulSoup;
#[cfg(doc)]
use crate::error::ErrorKind;
#[cfg(any(feature = "webdriver", test))]
use crate::error::SeleniumBaseError;

/// How long demo mode and slow mode pause after an action unless
/// [`RunSettingsBuilder::demo_sleep`] says otherwise (Python's
/// `DEFAULT_DEMO_MODE_TIMEOUT`, 0.5 s in 4.55.2).
pub const DEFAULT_DEMO_PAUSE: Duration = Duration::from_millis(500);

/// How long a message stays on the page unless
/// [`RunSettingsBuilder::message_duration`] says otherwise (Python's
/// `DEFAULT_MESSAGE_DURATION`, 2.55 s in 4.55.2).
pub const DEFAULT_MESSAGE_DURATION: Duration = Duration::from_millis(2550);

/// How many times the highlight calls outline an element unless
/// [`RunSettingsBuilder::highlights`] says otherwise (Python's
/// `settings.HIGHLIGHTS`, 4 in 4.55.2).
pub const DEFAULT_HIGHLIGHT_LOOPS: u32 = 4;

/// How long MasterQA waits before it asks for a verdict unless
/// [`RunSettingsBuilder::verify_delay`] says otherwise (Python's
/// `MASTERQA_WAIT_TIME_BEFORE_VERIFY`, 0.5 s in 4.55.2).
pub const DEFAULT_VERIFY_DELAY: Duration = Duration::from_millis(500);

/// The smallest timeout multiplier: a smaller one is raised to it, as Python
/// does (`--timeout-multiplier=0.1` waits half as long, not a tenth).
pub const MIN_TIMEOUT_MULTIPLIER: f64 = 0.5;

/// The longest a default wait lasts after the multiplier, in seconds (one
/// day), so a multiplier typed with a stray zero cannot overflow a deadline.
const MAX_SCALED_TIMEOUT_SECS: u64 = 24 * 60 * 60;

/// The longest a message stays in a headless browser, where nobody watches
/// (Python cuts it to 0.75 s).
pub(crate) const HEADLESS_MESSAGE_CAP: Duration = Duration::from_millis(750);

/// How long an action's pause lasts in demo mode.
///
/// Python pauses in full when an action changed the page (it navigated, or the
/// URL changed) and for 1/3.4 of the time when it did not. Slow mode always
/// pauses in full.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PauseKind {
    /// The whole [`DEFAULT_DEMO_PAUSE`] or `--demo-sleep` time.
    Full,
    /// 1/3.4 of it in demo mode; the whole time in slow mode.
    Short,
}

/// The settings that change how a whole test run behaves.
///
/// The default changes nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RunSettings {
    /// Highlight and pause after each action (`SB_DEMO`).
    pub(crate) demo_mode: bool,
    /// Pause after each action without highlighting (`SB_SLOW`).
    pub(crate) slow_mode: bool,
    /// The pause of demo and slow mode, in seconds (`SB_DEMO_SLEEP`).
    #[serde(with = "seconds")]
    pub(crate) demo_sleep: Option<Duration>,
    /// How long a message stays on the page, in seconds (`SB_MESSAGE_DURATION`).
    #[serde(with = "seconds")]
    pub(crate) message_duration: Option<Duration>,
    /// The default wait, in seconds (`SB_TIMEOUT`).
    #[serde(with = "seconds")]
    pub(crate) default_timeout: Option<Duration>,
    /// Do not wait for the page's JavaScript (`SB_SKIP_JS_WAITS`).
    pub(crate) skip_js_waits: bool,
    /// Keep the sleeps of a recording (`SB_REC_SLEEP`).
    pub(crate) record_sleep: bool,
    /// Set the visual baselines again (`SB_VISUAL_BASELINE`).
    pub(crate) reset_visual_baseline: bool,
    /// How many times a highlighted element flashes (`SB_HIGHLIGHTS`).
    pub(crate) highlights: Option<u32>,
    /// Seconds between the steps of a tour or a presentation (`SB_INTERVAL`).
    #[serde(with = "seconds")]
    pub(crate) interval: Option<Duration>,
    /// Seconds before a MasterQA verification (`SB_VERIFY_DELAY`).
    #[serde(with = "seconds")]
    pub(crate) verify_delay: Option<Duration>,
    /// Check each page for JavaScript errors (`SB_CHECK_JS`).
    pub(crate) check_js: bool,
    /// Wait for AngularJS (`SB_WAIT_FOR_ANGULARJS`).
    pub(crate) wait_for_angularjs: bool,
    /// Remove the beforeunload prompt (`SB_DISABLE_BEFOREUNLOAD`).
    pub(crate) disable_beforeunload: bool,
    /// Multiplies the default waits (`SB_TIMEOUT_MULTIPLIER`).
    pub(crate) timeout_multiplier: Option<f64>,
}

/// `Option<Duration>` as a number of seconds, 0 or more, in a settings file.
mod seconds {
    use std::time::Duration;

    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(
        value: &Option<Duration>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(duration) => serializer.serialize_some(&duration.as_secs_f64()),
            None => serializer.serialize_none(),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Duration>, D::Error> {
        Option::<f64>::deserialize(deserializer)?
            .map(|seconds| match Duration::try_from_secs_f64(seconds) {
                Ok(duration) => Ok(duration),
                Err(error) => {
                    tracing::debug!(%error, seconds, "invalid duration in RunSettings");
                    Err(D::Error::custom(format!(
                        "expected a number of seconds, 0 or more, not {seconds}"
                    )))
                }
            })
            .transpose()
    }
}

impl RunSettings {
    /// Starts building settings that change nothing, as
    /// [`RunSettings::default`] does.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::time::Duration;
    /// use seleniumbase_rs::api::run_settings::{PauseKind, RunSettings};
    ///
    /// let settings = RunSettings::builder()
    ///     .slow_mode(true)
    ///     .demo_sleep(Duration::from_millis(500))
    ///     .build();
    /// assert_eq!(settings.pause_for(PauseKind::Full), Duration::from_millis(500));
    /// ```
    #[must_use]
    pub fn builder() -> RunSettingsBuilder {
        RunSettingsBuilder::default()
    }

    /// Starts building from these settings, to change some of them.
    #[must_use]
    pub fn into_builder(self) -> RunSettingsBuilder {
        RunSettingsBuilder { settings: self }
    }
}

/// Builds [`RunSettings`]: [`RunSettings::builder`] starts from the default,
/// which changes nothing, [`RunSettings::into_builder`] from settings you hold.
/// A setter takes the builder and gives it back; [`build`](Self::build) returns
/// the settings. The settings are read back with the getters of
/// [`RunSettings`].
///
/// # Examples
///
/// ```
/// use std::time::Duration;
/// use seleniumbase_rs::api::run_settings::RunSettings;
///
/// let settings = RunSettings::builder().timeout_multiplier(1.5).build();
/// assert_eq!(
///     settings.scale_timeout(Duration::from_secs(10)),
///     Duration::from_secs(15)
/// );
///
/// let slower = settings.into_builder().timeout_multiplier(2.0).build();
/// assert_eq!(
///     slower.scale_timeout(Duration::from_secs(10)),
///     Duration::from_secs(20)
/// );
/// ```
#[derive(Clone, Debug, Default)]
pub struct RunSettingsBuilder {
    settings: RunSettings,
}

impl RunSettingsBuilder {
    /// Finalizes and returns the configured [`RunSettings`] snapshot.
    #[must_use]
    pub fn build(self) -> RunSettings {
        self.settings
    }

    /// Highlight each element and pause after an action, so a person can
    /// follow the run (`--demo`).
    ///
    /// The actions are those Python's demo mode covers: `open`, `go_back` and
    /// `go_forward`, the clicks (`click`, `double_click`, `context_click`, the
    /// link clicks, `click_active_element`, `choose_file`, the selects, the JS
    /// and jQuery clicks), typing (`type_text`, `update_text`, `add_text`,
    /// `press_keys`, `set_value`), `submit`, `focus`, `drag_and_drop`, the
    /// offset clicks and the window size and position calls. The pause is
    /// [`PauseKind::Full`] after an action that changed the page's URL and
    /// [`PauseKind::Short`] after one that did not; the actions that always
    /// pause in full or short in Python do the same here.
    #[must_use]
    pub fn demo_mode(mut self, on: bool) -> Self {
        self.settings.demo_mode = on;
        self
    }

    /// Pause after those same actions without highlighting (`--slow`). Every
    /// pause is [`PauseKind::Full`].
    #[must_use]
    pub fn slow_mode(mut self, on: bool) -> Self {
        self.settings.slow_mode = on;
        self
    }

    /// The pause demo mode and slow mode make after an action, instead of
    /// [`DEFAULT_DEMO_PAUSE`] (`--demo-sleep`).
    #[must_use]
    pub fn demo_sleep(mut self, pause: Duration) -> Self {
        self.settings.demo_sleep = Some(pause);
        self
    }

    /// How long `post_message` keeps a message on the page
    /// (`--message-duration`), to the millisecond. See
    /// [`RunSettings::message_duration`].
    #[must_use]
    pub fn message_duration(mut self, duration: Duration) -> Self {
        self.settings.message_duration = Some(duration);
        self
    }

    /// How long waits last unless a call names a time: the default of
    /// `BaseCase::set_timeout`, in whole
    /// seconds, so a part of a second rounds up. Python has no such option;
    /// its constants (`SMALL_TIMEOUT`, `LARGE_TIMEOUT`) are per call.
    #[must_use]
    pub fn default_timeout(mut self, timeout: Duration) -> Self {
        self.settings.default_timeout = Some(timeout);
        self
    }

    /// Make `wait_for_ready_state_complete` return at once (`--skip-js-waits`).
    /// A direct call to `wait_for_angularjs` still waits.
    #[must_use]
    pub fn skip_js_waits(mut self, on: bool) -> Self {
        self.settings.skip_js_waits = on;
        self
    }

    /// Put `BaseCase::sleep` calls into the recording (`--record-sleep`).
    #[must_use]
    pub fn record_sleep(mut self, on: bool) -> Self {
        self.settings.record_sleep = on;
        self
    }

    /// Make `check_window` replace its stored baseline screenshot instead of
    /// comparing with it (`--visual-baseline`).
    #[must_use]
    pub fn reset_visual_baseline(mut self, on: bool) -> Self {
        self.settings.reset_visual_baseline = on;
        self
    }

    /// How many times a highlight call outlines its element when the call
    /// names no count (`--highlights`). Zero puts back the default,
    /// [`DEFAULT_HIGHLIGHT_LOOPS`]. Python lets this setting win over a count
    /// a call names itself.
    #[must_use]
    pub fn highlights(mut self, loops: u32) -> Self {
        self.settings.highlights = (loops > 0).then_some(loops);
        self
    }

    /// How long each tour step and presentation slide stays when the tour or
    /// presentation plays by itself (`--interval`). Zero turns the autoplay
    /// off, which is the default.
    #[must_use]
    pub fn interval(mut self, interval: Duration) -> Self {
        self.settings.interval = (!interval.is_zero()).then_some(interval);
        self
    }

    /// How long a MasterQA session waits before it asks for a verdict
    /// (`--verify-delay`), instead of [`DEFAULT_VERIFY_DELAY`]. Zero asks at
    /// once.
    #[must_use]
    pub fn verify_delay(mut self, delay: Duration) -> Self {
        self.settings.verify_delay = Some(delay);
        self
    }

    /// Check the browser's log for JavaScript errors after every page load
    /// (`--check-js`), as `BaseCase::assert_no_js_errors`
    /// does. Only Chromium-based browsers have such a log; for the others
    /// this does nothing.
    #[must_use]
    pub fn check_js(mut self, on: bool) -> Self {
        self.settings.check_js = on;
        self
    }

    /// Wait for the AngularJS requests of a page to finish after every page
    /// load and click (`--wfa`, `--wait-for-angularjs`), as
    /// `BaseCase::wait_for_angularjs`
    /// does. A page without AngularJS does not wait.
    #[must_use]
    pub fn wait_for_angularjs(mut self, on: bool) -> Self {
        self.settings.wait_for_angularjs = on;
        self
    }

    /// Switch off the page's `beforeunload` dialog after every page load
    /// (`--disable-beforeunload`), as
    /// `BaseCase::disable_beforeunload`
    /// does. Only Chromium-based browsers show that dialog; for the others
    /// this does nothing.
    #[must_use]
    pub fn disable_beforeunload(mut self, on: bool) -> Self {
        self.settings.disable_beforeunload = on;
        self
    }

    /// Lengthen or shorten every wait that has no time of its own
    /// (`--timeout-multiplier`): the default wait becomes `ceil(multiplier *
    /// seconds)`. A time a call names itself is kept as it is, which is what
    /// Python does. A multiplier below [`MIN_TIMEOUT_MULTIPLIER`] (0.5) is
    /// raised to it, as in Python; one that is not a finite number is
    /// ignored, and any earlier multiplier is cleared.
    #[must_use]
    pub fn timeout_multiplier(mut self, multiplier: f64) -> Self {
        self.settings.timeout_multiplier = multiplier
            .is_finite()
            .then(|| multiplier.max(MIN_TIMEOUT_MULTIPLIER));
        self
    }
}

impl RunSettings {
    /// Whether demo mode is on.
    #[must_use]
    pub fn demo_mode(&self) -> bool {
        self.demo_mode
    }

    /// Whether slow mode is on.
    #[must_use]
    pub fn slow_mode(&self) -> bool {
        self.slow_mode
    }

    /// The wait [`default_timeout`](RunSettingsBuilder::default_timeout) set, if
    /// any.
    #[must_use]
    pub fn default_timeout(&self) -> Option<Duration> {
        self.default_timeout
    }

    /// The pause [`demo_sleep`](RunSettingsBuilder::demo_sleep) set, if any.
    #[must_use]
    pub fn demo_sleep(&self) -> Option<Duration> {
        self.demo_sleep
    }

    /// Whether `wait_for_ready_state_complete` returns at once.
    #[must_use]
    pub fn skip_js_waits(&self) -> bool {
        self.skip_js_waits
    }

    /// Whether `sleep` calls are recorded.
    #[must_use]
    pub fn record_sleep(&self) -> bool {
        self.record_sleep
    }

    /// Whether `check_window` replaces its baseline.
    #[must_use]
    pub fn reset_visual_baseline(&self) -> bool {
        self.reset_visual_baseline
    }

    /// The count [`highlights`](RunSettingsBuilder::highlights) set, if any. A
    /// highlight call without a count of its own uses
    /// [`DEFAULT_HIGHLIGHT_LOOPS`] when this is `None`.
    #[must_use]
    pub fn highlights(&self) -> Option<u32> {
        self.highlights
    }

    /// The autoplay time [`interval`](RunSettingsBuilder::interval) set, if any.
    #[must_use]
    pub fn interval(&self) -> Option<Duration> {
        self.interval
    }

    /// How long MasterQA waits before it asks for a verdict: what
    /// [`verify_delay`](RunSettingsBuilder::verify_delay) set, else
    /// [`DEFAULT_VERIFY_DELAY`].
    #[must_use]
    pub fn verify_delay(&self) -> Duration {
        self.verify_delay.unwrap_or(DEFAULT_VERIFY_DELAY)
    }

    /// Whether the browser's log is checked for JavaScript errors after every
    /// page load.
    #[must_use]
    pub fn check_js(&self) -> bool {
        self.check_js
    }

    /// Whether AngularJS requests are waited for after every page load and
    /// click.
    #[must_use]
    pub fn wait_for_angularjs(&self) -> bool {
        self.wait_for_angularjs
    }

    /// Whether the `beforeunload` dialog is switched off after every page
    /// load.
    #[must_use]
    pub fn disable_beforeunload(&self) -> bool {
        self.disable_beforeunload
    }

    /// The multiplier [`timeout_multiplier`](RunSettingsBuilder::timeout_multiplier)
    /// set, if any, after it was raised to [`MIN_TIMEOUT_MULTIPLIER`].
    #[must_use]
    pub fn timeout_multiplier(&self) -> Option<f64> {
        self.timeout_multiplier
    }

    /// `timeout`, the default wait, after the timeout multiplier, capped at
    /// one day. Without a multiplier it is `timeout` unchanged.
    ///
    /// ```
    /// use std::time::Duration;
    /// use seleniumbase_rs::api::run_settings::RunSettings;
    ///
    /// let settings = RunSettings::builder().timeout_multiplier(1.5).build();
    /// assert_eq!(settings.scale_timeout(Duration::from_secs(10)), Duration::from_secs(15));
    /// assert_eq!(settings.scale_timeout(Duration::from_secs(3)), Duration::from_millis(4500));
    /// ```
    #[must_use]
    pub fn scale_timeout(&self, timeout: Duration) -> Duration {
        match self.timeout_multiplier {
            Some(multiplier) => {
                let max = Duration::from_secs(MAX_SCALED_TIMEOUT_SECS);
                Duration::try_from_secs_f64(timeout.as_secs_f64() * multiplier)
                    .unwrap_or(max)
                    .min(max)
            }
            None => timeout,
        }
    }

    /// How long to pause after an action.
    ///
    /// Zero when neither demo nor slow mode is on. In demo mode a
    /// [`PauseKind::Short`] action pauses for 1/3.4 of the full time, as in
    /// Python. Slow mode always pauses for the full time.
    #[must_use]
    pub fn pause_for(&self, kind: PauseKind) -> Duration {
        if !(self.demo_mode || self.slow_mode) {
            return Duration::ZERO;
        }
        let full = self.demo_sleep.unwrap_or(DEFAULT_DEMO_PAUSE);
        if self.demo_mode && kind == PauseKind::Short {
            full.div_f64(3.4)
        } else {
            full
        }
    }

    /// How long `post_message` keeps a message on the page: what
    /// [`message_duration`](RunSettingsBuilder::message_duration) set, else
    /// [`DEFAULT_MESSAGE_DURATION`].
    #[must_use]
    pub fn message_duration(&self) -> Duration {
        self.message_duration.unwrap_or(DEFAULT_MESSAGE_DURATION)
    }

    /// [`message_duration`](Self::message_duration) in a headless browser,
    /// cut to 0.75 s as Python does.
    #[must_use]
    pub fn message_duration_headless(&self) -> Duration {
        self.message_duration().min(HEADLESS_MESSAGE_CAP)
    }
}

/// The `level` argument of `check_window`: 0 (a dry run), 1, 2 or 3.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`] for any other value.
#[cfg(feature = "webdriver")]
pub(crate) fn check_level(level: f64) -> Result<u8, SeleniumBaseError> {
    (0..=3)
        .find(|&allowed| f64::from(allowed) == level)
        .ok_or_else(|| {
            SeleniumBaseError::invalid_config(format!(
                "Parameter \"level\" must be set to 0, 1, 2, or 3, not {level}!"
            ))
        })
}

/// The folder of the baseline `check_window` keeps for the check `name`:
/// `visual_baseline/<test>/<name>`.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`] if `name` is not a plain name.
#[cfg(feature = "webdriver")]
pub(crate) fn baseline_dir(name: &str) -> Result<PathBuf, SeleniumBaseError> {
    let name = if name.is_empty() { "default" } else { name };
    confined_path(&test_baseline_folder(), name)
}

/// The running test's folder of visual baselines: `visual_baseline/<test>`.
#[cfg(feature = "webdriver")]
pub(crate) fn test_baseline_folder() -> PathBuf {
    // Python's test id is the test's name. Rust has no such thing, but the
    // test harness names the thread that runs a test after it.
    let thread = std::thread::current();
    let path = thread.name().unwrap_or_default();
    let test = safe_stem(path.rsplit("::").next().unwrap_or(path), "default");
    Path::new("visual_baseline").join(test)
}

/// The running test's folder of pixel baselines for
/// `BaseCase::assert_visual_match`:
/// `visual_baseline/<test id>`, the [`current_test_id`](crate::common::test_id::current_test_id).
///
/// Unlike `check_window`'s folder, which keeps Python's name (the test
/// function alone), it tells apart tests of the same name in other modules
/// or test files, so none compares its screenshot with another's.
#[cfg(all(feature = "visual", feature = "webdriver"))]
pub(crate) fn visual_match_folder() -> PathBuf {
    Path::new("visual_baseline").join(crate::common::test_id::current_test_id())
}

/// The files of a baseline that must all be there for it to be compared.
#[cfg(feature = "webdriver")]
const BASELINE_FILES: [&str; 5] = [
    "baseline.png",
    "page_url.txt",
    "tags_level_1.txt",
    "tags_level_2.txt",
    "tags_level_3.txt",
];

/// What each level of `tags_level_N.txt` fails on, as Python words it.
#[cfg(feature = "webdriver")]
const LEVEL_FAILURES: [&str; 3] = [
    "HTML tags don't match the baseline!",
    "HTML tag attribute names don't match the baseline!",
    "HTML tag attribute values don't match the baseline!",
];

/// The tags below `<body>` in document order, at the three levels: `[tag]`,
/// `[tag, [attribute names]]` and `[tag, [[name, value]]]`, attributes sorted
/// by name. These are the entries of Python's `tags_level_1.txt` to
/// `tags_level_3.txt`.
#[cfg(feature = "webdriver")]
pub(crate) fn tag_levels(html: &str) -> Result<[Vec<Value>; 3], SeleniumBaseError> {
    let mut levels: [Vec<Value>; 3] = Default::default();
    for node in BeautifulSoup::parse(html).find_all("body *")? {
        let tag = &node.tag_name;
        let mut attributes: Vec<_> = node.attributes.iter().collect();
        attributes.sort();
        let names: Vec<_> = attributes.iter().map(|(name, _)| name).collect();
        let pairs: Vec<_> = attributes
            .iter()
            .map(|(name, value)| json!([name, attribute_value(tag, name, value)]))
            .collect();
        levels[0].push(json!([tag]));
        levels[1].push(json!([tag, names]));
        levels[2].push(json!([tag, pairs]));
    }
    Ok(levels)
}

/// An attribute's value as BeautifulSoup gives it: a list of words for the
/// attributes that hold a list (`class`, `rel` on a link, ...), else a string.
#[cfg(feature = "webdriver")]
fn attribute_value(tag: &str, name: &str, value: &str) -> Value {
    let is_list = matches!(
        (tag, name),
        (_, "class" | "accesskey" | "dropzone")
            | ("a" | "link" | "area", "rel")
            | ("a" | "link", "rev")
            | ("td" | "th", "headers")
            | ("form", "accept-charset")
            | ("object", "archive")
            | ("icon", "sizes")
            | ("iframe", "sandbox")
            | ("output", "for")
    );
    if is_list {
        json!(value.split_whitespace().collect::<Vec<_>>())
    } else {
        json!(value)
    }
}

/// `scheme://host[:port]` of `url`, as Python's `get_domain_url` gives it.
#[cfg(feature = "webdriver")]
fn domain(url: &str) -> String {
    match reqwest::Url::parse(url) {
        Ok(parsed) if parsed.origin().is_tuple() => parsed.origin().ascii_serialization(),
        Ok(parsed) => format!("{}://", parsed.scheme()),
        Err(_) => url.to_owned(),
    }
}

/// Where the entries first differ, if they do.
#[cfg(feature = "webdriver")]
fn first_difference(saved: &[Value], current: &[Value]) -> Option<String> {
    match saved.iter().zip(current).position(|(old, new)| old != new) {
        Some(at) => Some(format!(
            "The first difference is at element {}: the baseline has {} and the page has {}.",
            at + 1,
            saved[at],
            current[at]
        )),
        None if saved.len() != current.len() => Some(format!(
            "The baseline has {} elements and the page has {}.",
            saved.len(),
            current.len()
        )),
        None => None,
    }
}

#[cfg(feature = "webdriver")]
fn write_baseline(dir: &Path, file: &str, bytes: &[u8]) -> Result<(), SeleniumBaseError> {
    std::fs::write(dir.join(file), bytes).map_err(|e| {
        SeleniumBaseError::invalid_config(format!("failed to write {file} of the baseline: {e:#}"))
            .with_source(e)
    })
}

#[cfg(feature = "webdriver")]
fn read_baseline(dir: &Path, file: &str) -> Result<String, SeleniumBaseError> {
    std::fs::read_to_string(dir.join(file)).map_err(|e| {
        SeleniumBaseError::invalid_config(format!("failed to read {file} of the baseline: {e:#}"))
            .with_source(e)
    })
}

/// Whether [`check_page_structure`] compares against the existing baseline or overwrites it.
#[cfg(feature = "webdriver")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BaselineAction {
    /// Compare against the stored baseline (saving one if missing).
    Compare,
    /// Overwrite the stored baseline with the current page structure.
    Reset,
}

/// Saves the structure of the page in `dir` as the baseline, or compares it
/// with the baseline that is there.
///
/// # Errors
///
/// Returns [`ErrorKind::AssertionFailed`] for a difference and another
/// error if the baseline cannot be read or written.
#[cfg(feature = "webdriver")]
pub(crate) fn check_page_structure(
    dir: &Path,
    url: &str,
    html: &str,
    png: &[u8],
    action: BaselineAction,
    level: u8,
) -> Result<(), SeleniumBaseError> {
    let current = tag_levels(html)?;
    if action == BaselineAction::Reset
        || !BASELINE_FILES.iter().all(|file| dir.join(file).is_file())
    {
        std::fs::create_dir_all(dir).map_err(|e| {
            SeleniumBaseError::invalid_config(format!(
                "failed to create the baseline folder: {e:#}"
            ))
            .with_source(e)
        })?;
        write_baseline(dir, "baseline.png", png)?;
        write_baseline(dir, "page_url.txt", url.as_bytes())?;
        for (file, entries) in BASELINE_FILES[2..].iter().zip(&current) {
            write_baseline(dir, file, serde_json::to_string(entries)?.as_bytes())?;
        }
        return Ok(());
    }
    write_baseline(dir, "latest.png", png)?;
    if domain(read_baseline(dir, "page_url.txt")?.trim()) != domain(url) {
        return Err(SeleniumBaseError::assertion_failed(
            "Page Domain Mismatch Failure: Current Page Domain doesn't match the Page Domain \
         of the Baseline! Can't compare two completely different sites! Reset the \
         baseline with RunSettingsBuilder::reset_visual_baseline."
                .to_owned(),
        ));
    }
    // Level 0 is the dry run: it compares all three and reports every difference.
    let compared = if level == 0 {
        0..3
    } else {
        usize::from(level) - 1..usize::from(level)
    };
    let mut failures = Vec::new();
    for index in compared {
        let saved: Vec<Value> =
            serde_json::from_str(&read_baseline(dir, BASELINE_FILES[index + 2])?)?;
        if let Some(difference) = first_difference(&saved, &current[index]) {
            failures.push(format!(
                "<Level {}> Visual Diff Failure: {} {difference}",
                index + 1,
                LEVEL_FAILURES[index]
            ));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(SeleniumBaseError::assertion_failed(failures.join("\n")))
    }
}

/// What `check_window` does with the outcome of comparing a window with its
/// baseline, given the `level` the caller asked for.
///
/// Level 0 is a dry run, as in Python SeleniumBase: a difference is reported
/// on stderr but does not fail the test. Any other level fails on a difference.
/// A baseline that cannot be read or written is a real error at every level.
///
/// # Errors
///
/// Returns `result`'s error unless it is a difference found at level 0.
#[cfg(any(feature = "webdriver", test))]
pub(crate) fn apply_check_level(
    result: Result<(), SeleniumBaseError>,
    level: f64,
) -> Result<(), SeleniumBaseError> {
    match result {
        Err(error) if level <= 0.0 => {
            if let Some(difference) = error.assertion_failed_message() {
                tracing::warn!(%difference, "check_window found a difference at level 0 (a dry run)");
                Ok(())
            } else {
                Err(error)
            }
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    fn difference() -> Result<(), SeleniumBaseError> {
        Err(SeleniumBaseError::assertion_failed(
            "Visual regression detected for 'home'".to_owned(),
        ))
    }

    #[test]
    fn level_zero_is_a_dry_run_that_does_not_fail_on_a_difference() {
        assert!(apply_check_level(difference(), 0.0).is_ok());
        assert!(apply_check_level(Ok(()), 0.0).is_ok());
    }

    #[test]
    fn every_other_level_fails_on_a_difference() {
        for level in [1.0, 2.0, 3.0] {
            let error =
                apply_check_level(difference(), level).expect_err("apply check level should fail");
            assert!(
                matches!(error.kind(), ErrorKind::AssertionFailed(_)),
                "level {level}: {error:?}"
            );
        }
        assert!(apply_check_level(Ok(()), 3.0).is_ok());
    }

    #[test]
    fn level_zero_still_fails_when_the_baseline_cannot_be_read() {
        let unreadable = Err(SeleniumBaseError::invalid_config(
            "failed to read baseline: denied".to_owned(),
        ));
        assert!(matches!(
            apply_check_level(unreadable, 0.0).map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::InvalidConfig(_))
        ));
    }

    #[test]
    fn the_default_demo_pause_is_python_half_a_second() {
        let settings = RunSettings::builder().demo_mode(true).build();
        assert_eq!(
            settings.pause_for(PauseKind::Full),
            Duration::from_millis(500)
        );
        assert_eq!(DEFAULT_DEMO_PAUSE, Duration::from_millis(500));
    }

    #[test]
    fn a_full_pause_is_the_whole_time_and_a_short_one_a_third_of_it_in_demo_mode() {
        let demo = RunSettings::builder()
            .demo_mode(true)
            .demo_sleep(Duration::from_secs(34))
            .build();
        assert_eq!(demo.pause_for(PauseKind::Full), Duration::from_secs(34));
        assert_eq!(demo.pause_for(PauseKind::Short), Duration::from_secs(10));
        let slow = RunSettings::builder()
            .slow_mode(true)
            .demo_sleep(Duration::from_secs(34))
            .build();
        assert_eq!(slow.pause_for(PauseKind::Short), Duration::from_secs(34));
        assert_eq!(
            RunSettings::default().pause_for(PauseKind::Full),
            Duration::ZERO
        );
    }

    #[test]
    fn a_message_lasts_python_2_55_seconds_unless_told_otherwise() {
        let settings = RunSettings::default();
        assert_eq!(settings.message_duration(), Duration::from_millis(2550));
        assert_eq!(DEFAULT_MESSAGE_DURATION, Duration::from_millis(2550));
    }

    #[test]
    fn a_message_keeps_its_milliseconds() {
        let settings = RunSettings::builder()
            .message_duration(Duration::from_millis(1500))
            .build();
        assert_eq!(settings.message_duration(), Duration::from_millis(1500));
    }

    #[test]
    fn a_headless_message_is_cut_to_three_quarters_of_a_second() {
        let settings = RunSettings::default();
        assert_eq!(
            settings.message_duration_headless(),
            Duration::from_millis(750)
        );
        let short = settings
            .into_builder()
            .message_duration(Duration::from_millis(300))
            .build();
        assert_eq!(
            short.message_duration_headless(),
            Duration::from_millis(300)
        );
    }

    #[test]
    fn the_default_timeout_is_unset_until_asked_for() {
        assert_eq!(RunSettings::default().default_timeout(), None);
        let settings = RunSettings::builder()
            .default_timeout(Duration::from_secs(5))
            .build();
        assert_eq!(settings.default_timeout(), Some(Duration::from_secs(5)));
    }

    #[test]
    fn the_getters_give_back_what_was_set() {
        let settings = RunSettings::builder()
            .slow_mode(true)
            .demo_sleep(Duration::from_millis(250))
            .build();
        assert!(settings.slow_mode() && !settings.demo_mode());
        assert_eq!(settings.demo_sleep(), Some(Duration::from_millis(250)));
        assert_eq!(RunSettings::default().demo_sleep(), None);
    }

    #[test]
    fn the_default_changes_nothing() {
        let settings = RunSettings::default();
        assert_eq!(settings.pause_for(PauseKind::Full), Duration::ZERO);
        assert_eq!(settings.pause_for(PauseKind::Short), Duration::ZERO);
        assert!(!settings.skip_js_waits() && !settings.record_sleep());
    }

    #[test]
    fn slow_mode_pauses_for_the_full_time_even_for_typing() {
        let settings = RunSettings::builder().slow_mode(true).build();
        assert_eq!(settings.pause_for(PauseKind::Full), DEFAULT_DEMO_PAUSE);
        assert_eq!(settings.pause_for(PauseKind::Short), DEFAULT_DEMO_PAUSE);
    }

    #[test]
    fn demo_mode_pauses_a_shorter_time_for_typing() {
        let settings = RunSettings::builder()
            .demo_mode(true)
            .demo_sleep(Duration::from_secs(34))
            .build();
        assert_eq!(settings.pause_for(PauseKind::Full), Duration::from_secs(34));
        assert_eq!(
            settings.pause_for(PauseKind::Short),
            Duration::from_secs(10)
        );
    }

    #[test]
    fn the_page_and_wait_settings_change_nothing_until_asked_for() {
        let settings = RunSettings::default();
        assert_eq!(settings.highlights(), None);
        assert_eq!(settings.interval(), None);
        assert_eq!(settings.verify_delay(), DEFAULT_VERIFY_DELAY);
        assert_eq!(DEFAULT_VERIFY_DELAY, Duration::from_millis(500));
        assert_eq!(DEFAULT_HIGHLIGHT_LOOPS, 4);
        assert!(!settings.check_js());
        assert!(!settings.wait_for_angularjs());
        assert!(!settings.disable_beforeunload());
        assert_eq!(settings.timeout_multiplier(), None);
        assert_eq!(
            settings.scale_timeout(Duration::from_secs(10)),
            Duration::from_secs(10)
        );
    }

    #[test]
    fn the_page_and_wait_getters_give_back_what_was_set() {
        let settings = RunSettings::builder()
            .highlights(7)
            .interval(Duration::from_millis(1500))
            .verify_delay(Duration::from_secs(2))
            .check_js(true)
            .wait_for_angularjs(true)
            .disable_beforeunload(true)
            .timeout_multiplier(2.0)
            .build();
        assert_eq!(settings.highlights(), Some(7));
        assert_eq!(settings.interval(), Some(Duration::from_millis(1500)));
        assert_eq!(settings.verify_delay(), Duration::from_secs(2));
        assert!(settings.check_js());
        assert!(settings.wait_for_angularjs());
        assert!(settings.disable_beforeunload());
        assert_eq!(settings.timeout_multiplier(), Some(2.0));
    }

    #[test]
    fn zero_highlights_and_a_zero_interval_put_the_defaults_back() {
        let settings = RunSettings::builder()
            .highlights(7)
            .interval(Duration::from_secs(3))
            .highlights(0)
            .interval(Duration::ZERO)
            .build();
        assert_eq!(settings.highlights(), None);
        assert_eq!(settings.interval(), None);
    }

    #[test]
    fn a_zero_verify_delay_asks_at_once_and_is_not_the_default() {
        let settings = RunSettings::builder().verify_delay(Duration::ZERO).build();
        assert_eq!(settings.verify_delay(), Duration::ZERO);
    }

    #[test]
    fn a_multiplier_below_half_is_raised_to_half() {
        for small in [0.3, 0.0, -2.0, 0.5] {
            let settings = RunSettings::builder().timeout_multiplier(small).build();
            assert_eq!(settings.timeout_multiplier(), Some(0.5), "{small}");
            assert_eq!(
                settings.scale_timeout(Duration::from_secs(10)),
                Duration::from_secs(5),
                "{small}"
            );
        }
    }

    #[test]
    fn the_multiplier_scales_the_default_wait_preserving_subsecond_precision() {
        let settings = RunSettings::builder().timeout_multiplier(1.5).build();
        assert_eq!(
            settings.scale_timeout(Duration::from_secs(10)),
            Duration::from_secs(15)
        );
        assert_eq!(
            settings.scale_timeout(Duration::from_secs(3)),
            Duration::from_millis(4_500)
        );
        assert_eq!(settings.scale_timeout(Duration::ZERO), Duration::ZERO);
        let double = RunSettings::builder().timeout_multiplier(2.0).build();
        assert_eq!(
            double.scale_timeout(Duration::from_secs(10)),
            Duration::from_secs(20)
        );
    }

    #[test]
    fn a_multiplier_that_is_not_a_finite_number_clears_the_earlier_one() {
        for odd in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let settings = RunSettings::builder()
                .timeout_multiplier(2.0)
                .timeout_multiplier(odd)
                .build();
            assert_eq!(settings.timeout_multiplier(), None, "{odd}");
            assert_eq!(
                settings.scale_timeout(Duration::from_secs(10)),
                Duration::from_secs(10),
                "{odd}"
            );
        }
    }

    #[test]
    fn a_huge_multiplier_stops_at_one_day() {
        let settings = RunSettings::builder().timeout_multiplier(1e300).build();
        assert_eq!(
            settings.scale_timeout(Duration::from_secs(10)),
            Duration::from_secs(24 * 60 * 60)
        );
    }
}
