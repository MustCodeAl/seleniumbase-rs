use base64::prelude::*;
use rand::RngExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tracing::{debug, info, instrument};

pub use crate::api::cdp_page::CdpNode;
use crate::api::deferred_model::DeferredAsserts;
use crate::api::html::BeautifulSoup;
use crate::api::jqc_model::JqcDefaults;
use crate::api::master_qa_model::MasterQaSession;
use crate::api::membership::Contains;
pub use crate::api::misc_types::CookieExpiry;
use crate::api::misc_types::scroll_distance;
use crate::api::switching_types::{Alert, FrameRef, FrameVisibility, WindowRef};

use crate::api::page_scripts::{self, TextMatch};
#[cfg(feature = "pdf")]
use crate::api::pdf;
use crate::api::recording::{
    ActionRecorder, RawAction, RecordedAction, RecordedCommand, RecorderEnd, RecorderSession,
    RecorderState, RecordingFormat, RecordingOptions, RecordingTarget, SavedRecording,
};
use crate::api::run_settings::{HEADLESS_MESSAGE_CAP, PauseKind, RunSettings};
use crate::api::tour::Tour;
use crate::artifacts::{artifact_path, ensure_latest_logs_dir, ensure_latest_logs_dir_async};
use crate::base::config::BrowserConfig;
use crate::base::options::NetworkThrottle;
use crate::base::selectors::{Selector, SelectorRef, css_to_xpath};
use crate::browser::element::Element;
use crate::browser::session::BrowserSession;
use crate::browser::shadow_find;
use crate::cookie::Cookie;
use crate::error::{ErrorKind, SeleniumBaseError};
use crate::js_code::quote;
use crate::sb_cdp::DevToolsEndpoint;
use serde_json::Value;
use std::collections::HashMap;
use thirtyfour::common::keys::Key;
use thirtyfour::prelude::By;

/// The page script of [`BaseCase::set_value`]: sets the value of the element
/// `arguments[0]` to `arguments[1]` and answers the element's `type` attribute.
const SET_VALUE_SCRIPT: &str =
    "arguments[0].value = arguments[1]; return arguments[0].getAttribute('type');";

/// How much longer than the message lasts Python's `post_message` waits.
const MESSAGE_SETTLE: Duration = Duration::from_millis(150);

/// Formats a wait duration concisely for timeout and assertion messages
/// (`"5s"`, `"250ms"`, `"1.5s"`).
pub(crate) fn format_timeout_short(timeout: Duration) -> String {
    if timeout.subsec_nanos() == 0 {
        format!("{}s", timeout.as_secs())
    } else if timeout.as_secs() == 0 {
        format!("{}ms", timeout.as_millis())
    } else {
        let secs = timeout.as_secs_f64();
        let formatted = format!("{secs:.2}");
        let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
        format!("{trimmed}s")
    }
}

/// Paths written by [`BaseCase::save_recording_to_logs`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedRecordingLogs {
    /// Path to the serialized JSON actions file (`recording.json`).
    pub json_path: PathBuf,
    /// Path to the generated Rust test script (`recording.rs`).
    pub rust_path: PathBuf,
}

/// High-level browser test driver providing SeleniumBase-style actions, waits,
/// assertions, frames, windows, storage, and CDP/UC helpers.
///
/// Tests normally receive a configured `BaseCase` via the `testing` fixtures
/// (`sb.run(async |sb| { ... })`) or [`run_browser_test`](crate::run_browser_test),
/// which manage browser lifecycle, failure artifacts, and cleanup automatically.
pub struct BaseCase {
    session: BrowserSession,
    config: BrowserConfig,
    recorder: Arc<Mutex<ActionRecorder>>,
    /// Index into the recorder marking where the active recording window began.
    recording_start: Option<usize>,
    /// The tours, by name (`default` when none is given).
    tours: std::collections::BTreeMap<String, Tour>,
    deferred: DeferredAsserts,
    /// The colours of the buttons of IntroJS tours, from
    /// [`BaseCase::set_introjs_colors`]. Kept per case (Python keeps them
    /// process-wide).
    introjs_colors: IntroJsColors,
    /// The presentations, by name (`default` when none is given).
    presentations: std::collections::BTreeMap<String, crate::api::presentation::Presentation>,
    /// The charts, by name (`default` when none is given).
    charts: std::collections::BTreeMap<String, crate::api::chart::Chart>,
    qa_session: Option<MasterQaSession>,
    /// How long the whole test may run, from [`BaseCase::set_time_limit`].
    time_limit: Option<Duration>,
    /// The hard stop of the test lifecycle (`testing::Sb::run`), which a prompt
    /// suspends and [`BaseCase::set_time_limit`] moves.
    #[cfg(feature = "testing")]
    deadline: Option<Arc<crate::core::deadline::Deadline>>,
    /// When this test case was created, which is where the time limit counts from.
    started: tokio::time::Instant,
    /// Default implicit wait timeout used by actions and assertions.
    default_timeout: Duration,
    /// The default timeout that [`BaseCase::set_default_timeout`] replaced, so
    /// [`BaseCase::reset_default_timeout`] can put it back.
    default_timeout_before: Option<Duration>,
    #[cfg(feature = "gui")]
    gui_held: Option<(i32, i32)>,
    /// The browsers of this case other than the active one, which is
    /// `session`: the extra ones [`BaseCase::new_driver`] opened, and the
    /// default one while another is active.
    drivers: DriverTable<BrowserSession>,
    /// The name of the test this case runs, from [`BaseCase::set_test_name`].
    test_name: Option<String>,
    /// Run-wide demo, slow, fast and similar settings.
    run_settings: RunSettings,
    /// The theme, border colour and width of the next jquery-confirm dialogs,
    /// from [`BaseCase::set_jqc_theme`]. Kept per case (Python keeps them
    /// process-wide).
    jqc: JqcDefaults,
    /// Makes [`BaseCase::nobody_watches`] false in a headless browser, so a
    /// test can run the dialogs that wait for a person.
    #[cfg(any(test, feature = "test-util"))]
    somebody_watching: bool,
    /// The pauses demo and slow mode made, oldest first, for
    /// [`BaseCase::demo_pauses`].
    #[cfg(any(test, feature = "test-util"))]
    demo_pauses_made: Mutex<Vec<PauseKind>>,
    /// The pages [`BaseCase::set_content_to_frame`] replaced, oldest first, for
    /// [`BaseCase::set_content_to_default`] to bring back.
    swapped_pages: Vec<SwappedPage>,
    /// What Recorder Mode keeps while it is on (see `base_case_impl_recorder`).
    recording: RecorderState,
    /// Why this test asked to skip, set by `skip_test`, `--esc-end`, or `q` at a recorder prompt.
    skip_reason: Mutex<Option<String>>,
}

impl std::fmt::Debug for BaseCase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BaseCase")
            .field("test_name", &self.test_name)
            .field("session", &self.session)
            .field("default_timeout", &self.default_timeout)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy)]
enum VisibilityOnError {
    Hidden,
    Visible,
}

impl BaseCase {
    /// Connects to the browser described by `config` and returns a new `BaseCase`.
    ///
    /// This is the canonical async constructor for starting or attaching to a
    /// WebDriver session. If the configuration names a start page (`start_page`,
    /// Python's `--start-page`), the browser is taken there before this returns.
    ///
    /// # Errors
    ///
    /// Returns an error if the browser cannot be started or the start page
    /// cannot be opened; the browser is closed again in the second case.
    #[instrument(skip(config))]
    pub async fn connect(config: BrowserConfig) -> Result<Self, SeleniumBaseError> {
        info!(browser = ?config.browser.kind, headless = config.browser.headless, "creating BaseCase");
        Self::check_recorder_browser(&config)?;

        let session = BrowserSession::connect(config.clone()).await?;
        let mut case = Self::with_session(config, session);
        if let Err(error) = case.start_recorder().await {
            // Do not leave a browser running that nobody holds.
            if let Err(quit_error) = case.quit_session().await {
                tracing::warn!(%quit_error, "failed to quit browser after recorder start error");
            }
            return Err(error);
        }

        if case.config.browser.url.is_some()
            && let Err(error) = case.open_start_page().await
        {
            // Do not leave a browser running that nobody holds.
            if let Err(quit_error) = case.quit_session().await {
                tracing::warn!(%quit_error, "failed to quit browser after start page error");
            }
            return Err(error);
        }
        Ok(case)
    }

    /// Creates a new test case and connects to the browser described by `config`.
    ///
    /// Delegates to [`connect`](Self::connect); prefer `BaseCase::connect` in
    /// new code so browser startup and I/O are explicit at the call site.
    ///
    /// # Errors
    ///
    /// As [`connect`](Self::connect).
    #[instrument(skip(config))]
    pub async fn new(config: BrowserConfig) -> Result<Self, SeleniumBaseError> {
        Self::connect(config).await
    }

    /// Creates a `BaseCase` from an existing browser session. Used internally for
    /// reconnecting and for test-only construction.
    ///
    /// The case starts with the run settings of `config`
    /// ([`run_settings`](crate::BrowserConfigBuilder::run_settings)): demo and slow mode, the message
    /// duration and, if they carry one, the default timeout that
    /// [`set_timeout`](Self::set_timeout) would set.
    #[instrument(skip(config, session))]
    pub fn with_session(config: BrowserConfig, session: BrowserSession) -> Self {
        let run_settings = config.run_settings().clone();
        let default_timeout = run_settings
            .default_timeout()
            .unwrap_or(Duration::from_secs(10));
        Self {
            session,
            config,
            recorder: Arc::new(Mutex::new(ActionRecorder::default())),
            recording_start: None,
            tours: std::collections::BTreeMap::new(),
            introjs_colors: IntroJsColors::default(),
            deferred: DeferredAsserts::default(),
            presentations: std::collections::BTreeMap::new(),
            charts: std::collections::BTreeMap::new(),
            qa_session: None,
            time_limit: None,
            #[cfg(feature = "testing")]
            deadline: None,
            started: tokio::time::Instant::now(),
            default_timeout,
            default_timeout_before: None,
            #[cfg(feature = "gui")]
            gui_held: None,
            drivers: DriverTable::new(),
            test_name: None,
            run_settings,
            jqc: JqcDefaults::default(),
            #[cfg(any(test, feature = "test-util"))]
            somebody_watching: false,
            #[cfg(any(test, feature = "test-util"))]
            demo_pauses_made: Mutex::new(Vec::new()),
            swapped_pages: Vec::new(),
            recording: RecorderState::default(),
            skip_reason: Mutex::new(None),
        }
    }
}

impl BaseCase {
    /// Names the test this case runs. [`check_window`](Self::check_window)
    /// keeps its baselines in `visual_baseline/<name>`, so tests of the same function name in different modules or files, and tests that do not run on a thread named after them (`#[tokio::main]`, `tokio::spawn`), keep separate baselines. [`sb_test!`](crate::sb_test)
    /// names its test. Without a name the folder is the function name of the thread that runs the test, as in Python.
    pub fn set_test_name(&mut self, name: impl Into<String>) {
        self.test_name = Some(name.into());
    }

    /// The name given by [`set_test_name`](Self::set_test_name), if any.
    #[must_use]
    pub fn test_name(&self) -> Option<&str> {
        self.test_name.as_deref()
    }

    /// The run-wide settings in force.
    pub fn run_settings(&self) -> &RunSettings {
        &self.run_settings
    }

    /// Replaces the run-wide settings: demo and slow mode, how long
    /// messages last, whether the JavaScript waits are skipped, whether `sleep`
    /// is recorded, whether `check_window` resets its baseline, the page-load
    /// hooks (`check_js`, AngularJS, `beforeunload`), the highlight count, the
    /// tour interval, the MasterQA delay and the timeout multiplier.
    pub fn set_run_settings(&mut self, settings: RunSettings) {
        self.run_settings = settings;
    }

    /// Ends the test if ESC was pressed (`--esc-end`), then, in demo mode,
    /// scrolls to the element `css` picks and plays the highlight animation on
    /// it, or, in slow mode, only scrolls to it (Python's
    /// `__demo_mode_highlight_if_active`).
    async fn demo_highlight(&self, css: &Selector) -> Result<(), SeleniumBaseError> {
        self.skip_if_esc().await?;
        // A selector the page cannot show is for the action to report, so what
        // goes wrong here is ignored.
        if self.run_settings.demo_mode() {
            if let Err(error) = self.demo_outline(css).await {
                tracing::debug!(%error, "demo_outline skipped after probe failure");
            }
        } else if self.run_settings.slow_mode()
            && let Err(error) = self.slow_mode_scroll(css).await
        {
            tracing::debug!(%error, "slow_mode_scroll skipped after probe failure");
        }
        Ok(())
    }

    /// Pauses for the time demo or slow mode asks for after an action, and
    /// does nothing when neither is on.
    async fn demo_pause(&self, kind: PauseKind) {
        if !(self.run_settings.demo_mode() || self.run_settings.slow_mode()) {
            return;
        }
        #[cfg(any(test, feature = "test-util"))]
        if let Ok(mut made) = self.demo_pauses_made.lock() {
            made.push(kind);
        }
        let pause = self.run_settings.pause_for(kind);
        if !pause.is_zero() {
            tokio::time::sleep(pause).await;
        }
    }

    /// The URL the page is on before an action that may navigate, for
    /// [`demo_pause_after`](Self::demo_pause_after). Read only in demo mode,
    /// the one mode whose pause depends on it; `None` otherwise, and when the
    /// URL cannot be read.
    async fn demo_page_before(&self) -> Option<String> {
        if !self.run_settings.demo_mode() {
            return None;
        }
        match self.session.current_url().await {
            Ok(url) => Some(url),
            Err(error) => {
                tracing::debug!(%error, "demo_page_before could not read current URL");
                None
            }
        }
    }

    /// Pauses after an action as Python's demo mode does: in full when the
    /// action changed the page's URL (or the URL cannot be told), for 1/3.4 of
    /// the time when it did not. Slow mode pauses in full either way.
    /// `before` is [`demo_page_before`](Self::demo_page_before)'s answer from
    /// before the action.
    async fn demo_pause_after(&self, before: Option<String>) {
        let kind = if self.run_settings.demo_mode() {
            match (before, self.session.current_url().await) {
                (Some(before), Ok(now)) if before == now => PauseKind::Short,
                _ => PauseKind::Full,
            }
        } else {
            PauseKind::Full
        };
        self.demo_pause(kind).await;
    }

    /// The pauses that demo mode and slow mode have made so far, oldest first,
    /// so a test can say which actions paused, and how, without timing them.
    /// A pause is listed when the mode is on, whatever its length
    /// ([`RunSettingsBuilder::demo_sleep`](crate::RunSettingsBuilder::demo_sleep)).
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn demo_pauses(&self) -> Vec<PauseKind> {
        self.demo_pauses_made
            .lock()
            .map(|made| made.clone())
            .unwrap_or_default()
    }

    /// Creates a `BaseCase` without a live browser session. Useful for unit tests
    /// of helper methods that do not interact with the browser.
    #[must_use]
    pub fn without_session(config: BrowserConfig) -> Self {
        Self::with_session(config, BrowserSession::disconnected())
    }

    /// Sets the default implicit wait timeout used by actions and assertions and
    /// returns the previous value.
    ///
    /// The timeout is capped by the time left of the optional test time limit
    /// ([`set_time_limit`](Self::set_time_limit)).
    ///
    /// # Errors
    ///
    /// Never fails; returns `Result` for async API consistency.
    pub async fn set_timeout(&mut self, timeout: Duration) -> Result<Duration, SeleniumBaseError> {
        let old = self.default_timeout;
        self.default_timeout = timeout;
        Ok(old)
    }

    /// Returns the current default implicit wait timeout.
    #[must_use]
    pub const fn timeout(&self) -> Duration {
        self.default_timeout
    }

    /// Runs `action` with the default action timeout temporarily set to `timeout`,
    /// restoring the previous timeout once `action` completes (whether it
    /// succeeds, returns an error, or is dropped/cancelled mid-await).
    ///
    /// Sub-second durations are preserved without rounding and remain capped by
    /// any test-level [`set_time_limit`](Self::set_time_limit).
    ///
    /// # Errors
    ///
    /// Returns whatever error `action` produces.
    pub async fn with_timeout<T, F>(
        &mut self,
        timeout: Duration,
        action: F,
    ) -> Result<T, SeleniumBaseError>
    where
        F: AsyncFnOnce(&mut Self) -> Result<T, SeleniumBaseError>,
    {
        struct TimeoutGuard<'a> {
            case: &'a mut BaseCase,
            previous: Duration,
        }

        impl Drop for TimeoutGuard<'_> {
            fn drop(&mut self) {
                self.case.restore_default_timeout(self.previous);
            }
        }

        let guard = TimeoutGuard {
            previous: self.default_timeout,
            case: self,
        };
        guard.case.restore_default_timeout(timeout);
        action(&mut *guard.case).await
    }

    const fn restore_default_timeout(&mut self, timeout: Duration) {
        self.default_timeout = timeout;
    }

    /// Asserts that `text` is visible inside the element selected by `css`.
    /// The same as [`assert_text`](Self::assert_text), as in Python, where
    /// `assert_text_visible` is its alias.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`assert_text`](Self::assert_text).
    pub async fn assert_text_visible(
        &self,
        text: &str,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.assert_text_inner(text, css, None).await
    }

    /// Asserts that `text` is not visible inside the element selected by
    /// `css`, giving the text up to the default timeout to go away.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the text is still
    /// visible when the timeout ends.
    pub async fn assert_text_not_visible(
        &self,
        text: &str,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_text_not_visible_inner(text, &selector.into())
            .await
    }

    async fn assert_text_not_visible_inner(
        &self,
        text: &str,
        css: &Selector,
    ) -> Result<(), SeleniumBaseError> {
        self.check_time_limit()?;
        poll_until_true(self.default_wait(), String::new(), || async {
            Ok(!self.is_text_visible(text, css).await?)
        })
        .await
        .map_err(|error| {
            if error.is_wait_timeout() {
                SeleniumBaseError::assertion_failed(format!(
                    "Text '{text}' was unexpectedly visible in element '{css}'"
                ))
            } else {
                error
            }
        })
    }

    /// Asserts that `attribute` on `css` equals `value`, polling until the timeout.
    ///
    /// The wait is the default timeout ([`set_timeout`](Self::set_timeout)),
    /// the same one [`assert_text`](Self::assert_text) uses. An element that is
    /// not there yet does not fail the check; the assertion keeps looking.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when the attribute still
    /// differs at the end of the timeout. The message names the selector, the
    /// attribute, the expected value and the value last seen.
    pub async fn assert_attribute(
        &self,
        selector: impl Into<Selector>,
        attribute: &str,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_attribute_inner(&selector.into(), attribute, value, None)
            .await
    }

    /// Asserts that `attribute` on `selector` equals `value`, polling for at
    /// most `timeout` instead of the case's default timeout.
    ///
    /// # Errors
    ///
    /// As [`assert_attribute`](Self::assert_attribute).
    pub async fn assert_attribute_with_timeout(
        &self,
        selector: impl Into<Selector>,
        attribute: &str,
        value: &str,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_attribute_inner(&selector.into(), attribute, value, Some(timeout))
            .await
    }

    async fn assert_attribute_inner(
        &self,
        css: &Selector,
        attribute: &str,
        value: &str,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        self.check_time_limit()?;
        let seen_slot = std::sync::Mutex::new(String::new());
        let seen = &seen_slot;
        poll_until_true(self.wait_duration(timeout), String::new(), || async {
            let selector = shadow_find::checked(css)?;
            let actual = match self.session.find(selector).await {
                Ok(element) => {
                    self.session
                        .attribute_or_property(&element, attribute)
                        .await?
                }
                Err(error) => {
                    tracing::debug!(%error, %css, attribute, "element lookup failed while polling attribute");
                    None
                }
            };
            let held = actual.as_deref() == Some(value);
            if !held && let Ok(mut slot) = seen.lock() {
                *slot = actual.unwrap_or_default();
            }
            Ok(held)
        })
        .await
        .map_err(|error| {
            if error.is_wait_timeout() {
                let got = seen.lock().map(|slot| slot.clone()).unwrap_or_default();
                SeleniumBaseError::assertion_failed(format!(
                    "Expected attribute '{}' of '{}' to be '{}', but got '{}'",
                    attribute, css, value, got
                ))
            } else {
                error
            }
        })?;
        let message = demo::attribute_message(css, attribute, Some(value));
        self.demo_assert_success(&message, Some(css)).await;
        Ok(())
    }

    /// Asserts that the current page title equals `expected`, waiting up to
    /// the default timeout for it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the page title does not equal
    /// `expected` before the default timeout expires.
    pub async fn assert_title(&self, expected: &str) -> Result<(), SeleniumBaseError> {
        let timeout = self.default_wait();
        let started = tokio::time::Instant::now();
        let mut last_title = String::new();
        let mut delay = Duration::from_millis(25);
        loop {
            match self.session.current_title().await {
                Ok(title) => {
                    if title == expected {
                        self.demo_assert_success(
                            &demo::braced_message("ASSERT TITLE", expected),
                            Some(&Selector::css("html")),
                        )
                        .await;
                        return Ok(());
                    }
                    last_title = title;
                }
                Err(error) => {
                    tracing::debug!(%error, "retrying assert_title after current_title error");
                }
            }
            let elapsed = started.elapsed();
            if elapsed >= timeout {
                break;
            }
            tokio::time::sleep(delay.min(timeout - elapsed)).await;
            delay = Duration::from_millis(50);
        }
        Err(SeleniumBaseError::assertion_failed(format!(
            "Expected title to be '{}', but got '{}'",
            expected, last_title
        )))
    }

    /// Waits until `document.readyState` is `complete`, for up to the default
    /// wait: the timeout [`set_timeout`](Self::set_timeout) and
    /// [`set_default_timeout`](Self::set_default_timeout) set (10 seconds
    /// until either is called), cut to the time the test has left if it has a
    /// [time limit](Self::set_time_limit). Returns at once if the run settings
    /// skip the JavaScript waits.
    /// The wait is `ceil(multiplier * seconds)` with the run settings'
    /// [timeout multiplier](crate::RunSettingsBuilder::timeout_multiplier). Once the
    /// page is ready, the run settings' page-load hooks run (see
    /// [`open`](Self::open)).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::TestLifecycle`] if the test is already
    /// past its time limit, and [`ErrorKind::WaitTimeout`] if the page
    /// is still loading when the wait ends.
    pub async fn wait_for_ready_state_complete(&self) -> Result<(), SeleniumBaseError> {
        self.skip_if_esc().await?;
        if self.run_settings.skip_js_waits() {
            self.arm_esc_end().await;
            return Ok(());
        }
        self.check_time_limit()?;
        poll_until_true(
            self.default_wait(),
            "Page readyState did not become 'complete'".to_owned(),
            || async {
                let state = self.execute_script("return document.readyState;").await?;
                Ok(state.as_str() == Some("complete"))
            },
        )
        .await?;
        self.run_page_load_hooks().await?;
        self.arm_esc_end().await;
        Ok(())
    }

    /// Returns the current browser window position in screen pixels.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when reading the window rectangle.
    pub async fn window_position(
        &self,
    ) -> Result<crate::base::options::WindowPosition, SeleniumBaseError> {
        Ok(self.session.window_rect().await?.position())
    }

    /// Moves the browser window to `(x, y)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when reading or updating the window position.
    pub async fn set_window_position(&self, x: u32, y: u32) -> Result<(), SeleniumBaseError> {
        let rect = self.session.window_rect().await?;
        let size = rect.size();
        self.session
            .set_window_rect(x.into(), y.into(), size.width, size.height)
            .await?;
        self.demo_pause(PauseKind::Short).await;
        Ok(())
    }

    /// Closes the current browser window or tab.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when closing the window or tab.
    pub async fn close_window(&mut self) -> Result<(), SeleniumBaseError> {
        self.session.close_window().await
    }

    /// Switches the context to the parent frame.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when switching to the parent frame.
    pub async fn switch_to_parent_frame(&mut self) -> Result<(), SeleniumBaseError> {
        self.session.switch_to_parent_frame().await
    }

    /// Returns `true` if `css` is visible on the page.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid.
    pub async fn is_element_visible(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_element_visible_inner(&selector.into()).await
    }

    async fn elem_is_visible(elem: &Element, fallback: VisibilityOnError, context: &str) -> bool {
        match elem.is_visible().await {
            Ok(visible) => visible,
            Err(error) => {
                let default = matches!(fallback, VisibilityOnError::Visible);
                tracing::debug!(%error, context, default, "element visibility probe failed");
                default
            }
        }
    }

    async fn elem_is_enabled(elem: &Element, context: &str) -> bool {
        match elem.is_enabled().await {
            Ok(enabled) => enabled,
            Err(error) => {
                tracing::debug!(%error, context, "element enabled probe failed; treating as false");
                false
            }
        }
    }

    async fn elem_text_or_log(elem: &Element, context: &str) -> String {
        match elem.text().await {
            Ok(text) => text,
            Err(error) => {
                tracing::debug!(%error, context, "element text read failed; treating as empty");
                String::new()
            }
        }
    }

    async fn displayed_or_log(&self, css: &Selector, context: &str) -> bool {
        match self.is_displayed(css).await {
            Ok(shown) => shown,
            Err(error) => {
                tracing::debug!(%error, %css, context, "element display probe failed; treating as false");
                false
            }
        }
    }

    async fn present_or_log(&self, css: &Selector, context: &str) -> bool {
        match self.is_element_present(css).await {
            Ok(present) => present,
            Err(error) => {
                tracing::debug!(%error, %css, context, "element presence probe failed; treating as false");
                false
            }
        }
    }

    async fn visible_or_log(&self, css: &Selector, context: &str) -> bool {
        match self.is_element_visible(css).await {
            Ok(visible) => visible,
            Err(error) => {
                tracing::debug!(%error, %css, context, "element visibility check failed; treating as false");
                false
            }
        }
    }

    async fn is_element_visible_inner(&self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        match self.session.find(selector).await {
            Ok(elem) => {
                Ok(
                    Self::elem_is_visible(&elem, VisibilityOnError::Hidden, "is_element_visible")
                        .await,
                )
            }
            Err(_) => Ok(false),
        }
    }

    /// Returns `true` if `text` is visible inside the element selected by `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid.
    pub async fn is_text_visible(
        &self,
        text: &str,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_text_visible_inner(text, &selector.into()).await
    }

    async fn is_text_visible_inner(
        &self,
        text: &str,
        css: &Selector,
    ) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        match self.session.find(selector).await {
            Ok(elem) => {
                if !Self::elem_is_visible(&elem, VisibilityOnError::Hidden, "is_text_visible").await
                {
                    return Ok(false);
                }
                let elem_text = Self::elem_text_or_log(&elem, "is_text_visible").await;
                Ok(elem_text.contains(text))
            }
            Err(_) => Ok(false),
        }
    }

    /// Waits up to `timeout` for the element at `selector` to become invisible.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::TestLifecycle`] if the test time limit has elapsed,
    /// [`ErrorKind::InvalidSelector`] if `selector` is invalid, or
    /// [`ErrorKind::WaitTimeout`] if the element remains visible after `timeout`.
    pub async fn wait_for_element_not_visible(
        &self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_element_not_visible_inner(&selector.into(), timeout)
            .await
    }

    async fn wait_for_element_not_visible_inner(
        &self,
        css: &Selector,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.check_time_limit()?;
        self.record_selector("wait_for_element_not_visible", css, None);
        let selector = shadow_find::checked(css)?;
        let start = tokio::time::Instant::now();
        let timeout_dur = self.effective_timeout(timeout);
        let mut delay = Duration::from_millis(25);
        loop {
            if start.elapsed() > timeout_dur {
                let shown = format_timeout_short(timeout_dur);
                return Err(SeleniumBaseError::wait_timeout(
                    format!("Element {css} did not become invisible within {shown}"),
                    Some(timeout_dur),
                ));
            }
            match self.session.find(selector.clone()).await {
                Ok(elem) => {
                    if !Self::elem_is_visible(
                        &elem,
                        VisibilityOnError::Visible,
                        "wait_for_element_not_visible",
                    )
                    .await
                    {
                        return Ok(());
                    }
                }
                Err(_) => return Ok(()), // Not present means not visible
            }
            tokio::time::sleep(delay).await;
            delay = Duration::from_millis(50);
        }
    }

    /// Saves the page's cookies, as JSON, to `saved_cookies/<name>.txt` in the
    /// working directory, and returns that path. Corresponds to Python's
    /// `save_cookies(name)`: only the last part of `name` is used and `.txt`
    /// is added when it is missing, so `"login"` and `"login.txt"` name the
    /// same file and a name cannot leave the folder. Use
    /// [`save_cookies_in`](Self::save_cookies_in) to pick the base directory
    /// without relying on the process working directory, or
    /// [`save_cookies_to_path`](Self::save_cookies_to_path) for an arbitrary
    /// file path.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `name` ends with a
    /// separator or has no file name, and the browser's or the file system's
    /// error otherwise.
    pub async fn save_cookies(&self, name: &str) -> Result<PathBuf, SeleniumBaseError> {
        self.save_cookies_in(std::env::current_dir()?, name).await
    }

    /// Saves the page's cookies, as JSON, to `<base_dir>/saved_cookies/<name>.txt`
    /// and returns that path.
    ///
    /// Like [`save_cookies`](Self::save_cookies), `name` is confined to a single
    /// file name under `saved_cookies/` and `.txt` is appended when missing,
    /// without reading the process working directory.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `name` ends with a separator or
    /// has no file name, or if the file cannot be written; returns the browser's
    /// error when reading cookies fails.
    pub async fn save_cookies_in(
        &self,
        base_dir: impl AsRef<Path>,
        name: &str,
    ) -> Result<PathBuf, SeleniumBaseError> {
        self.save_cookies_in_inner(base_dir.as_ref(), name).await
    }

    async fn save_cookies_in_inner(
        &self,
        base_dir: &Path,
        name: &str,
    ) -> Result<PathBuf, SeleniumBaseError> {
        let path = saved_cookies_path(base_dir, name)?;
        self.save_cookies_to_path(&path).await?;
        Ok(path)
    }

    /// Saves the page's cookies to `path` as JSON, creating the folder it is
    /// in. The file is the one [`load_cookies_from_path`](Self::load_cookies_from_path)
    /// reads, and the format Python's `save_cookies` writes.
    ///
    /// # Errors
    ///
    /// Returns the browser's error, or [`ErrorKind::InvalidConfig`] if
    /// the file cannot be written.
    pub async fn save_cookies_to_path(&self, path: &Path) -> Result<(), SeleniumBaseError> {
        let cookies = self.session.all_cookies().await?;
        let json = serde_json::to_string_pretty(&cookies).map_err(|e| {
            SeleniumBaseError::invalid_config(format!("Failed to serialize cookies: {e:#}"))
                .with_source(e)
        })?;
        if let Some(folder) = path.parent() {
            tokio::fs::create_dir_all(folder).await.map_err(|e| {
                SeleniumBaseError::invalid_config(format!(
                    "Failed to write cookies to {}: {e:#}",
                    path.display()
                ))
                .with_source(e)
            })?;
        }
        tokio::fs::write(path, json).await.map_err(|e| {
            SeleniumBaseError::invalid_config(format!(
                "Failed to write cookies to {}: {e:#}",
                path.display()
            ))
            .with_source(e)
        })
    }

    /// Adds the cookies saved in `saved_cookies/<name>.txt` to the browser.
    /// Corresponds to Python's `load_cookies(name)`: the cookies of another
    /// domain are given the current page's, and their expiry is dropped, so
    /// they last for the browser session (see
    /// [`load_cookies_with`](Self::load_cookies_with) to change that). Open a
    /// page of the right site first; the browser refuses a cookie of another
    /// site.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `name` is not a usable
    /// file name or the file is missing or is not a list of cookies, and the
    /// browser's error otherwise.
    pub async fn load_cookies(&self, name: &str) -> Result<(), SeleniumBaseError> {
        self.load_cookies_with(name, CookieExpiry::default()).await
    }

    /// [`load_cookies`](Self::load_cookies) with a say in what happens to the
    /// expiry of the cookies, as Python's `expiry` argument.
    ///
    /// Use [`load_cookies_in`](Self::load_cookies_in) to specify the base
    /// directory explicitly instead of reading the process working directory.
    ///
    /// # Errors
    ///
    /// As for [`load_cookies`](Self::load_cookies).
    pub async fn load_cookies_with(
        &self,
        name: &str,
        expiry: CookieExpiry,
    ) -> Result<(), SeleniumBaseError> {
        self.load_cookies_in(std::env::current_dir()?, name, expiry)
            .await
    }

    /// Adds the cookies saved in `<base_dir>/saved_cookies/<name>.txt` to the
    /// browser without relying on the process working directory.
    ///
    /// # Errors
    ///
    /// As for [`load_cookies`](Self::load_cookies).
    pub async fn load_cookies_in(
        &self,
        base_dir: impl AsRef<Path>,
        name: &str,
        expiry: CookieExpiry,
    ) -> Result<(), SeleniumBaseError> {
        self.load_cookies_in_inner(base_dir.as_ref(), name, expiry)
            .await
    }

    async fn load_cookies_in_inner(
        &self,
        base_dir: &Path,
        name: &str,
        expiry: CookieExpiry,
    ) -> Result<(), SeleniumBaseError> {
        let path = saved_cookies_path(base_dir, name)?;
        self.load_cookies_from_path(&path, expiry).await
    }

    /// Adds the cookies in the JSON file `path` (written by
    /// [`save_cookies_to_path`](Self::save_cookies_to_path) or Python's
    /// `save_cookies`) to the browser; see
    /// [`load_cookies`](Self::load_cookies) for how.
    ///
    /// # Errors
    ///
    /// As for [`load_cookies`](Self::load_cookies).
    pub async fn load_cookies_from_path(
        &self,
        path: &Path,
        expiry: CookieExpiry,
    ) -> Result<(), SeleniumBaseError> {
        let Value::Array(saved) = read_saved_cookies(path)? else {
            return Err(SeleniumBaseError::invalid_config(format!(
                "{} does not hold a list of cookies",
                path.display()
            )));
        };
        // The file holds W3C cookie objects, as Python writes them. Read them all before
        // the first one goes in, so a bad file adds nothing.
        let mut cookies = saved
            .into_iter()
            .map(|cookie| saved_cookie(cookie, path))
            .collect::<Result<Vec<Cookie>, SeleniumBaseError>>()?;
        // As Python does, let the page finish loading before the cookies go in.
        self.wait_for_ready_state_complete().await?;
        let url = self.session.current_url().await?;
        let origin = origin_of_url(url.as_str())?;
        let now = unix_seconds();
        for cookie in &mut cookies {
            prepare_cookie(cookie, &origin, expiry, now);
            self.session.add_cookie(cookie).await?;
        }
        Ok(())
    }

    /// Executes the `is_checked` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`property`](Self::property).
    pub async fn is_checked(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_checked_inner(&selector.into()).await
    }

    async fn is_checked_inner(&self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let is_checked = self.property(css, "checked").await?;
        Ok(is_checked.as_deref() == Some("true"))
    }

    /// Checks a checkbox or radio button if it is not checked, as Python's
    /// `check_if_unchecked` does.
    ///
    /// A box that is not displayed, such as the toggle of a styled list (TodoMVC)
    /// at zero opacity, is clicked as Python clicks it: the element's opacity is
    /// raised a little so that the click can reach it, and put back after; a
    /// box that is still not displayed, because it has `display: none`, is
    /// clicked with a script.
    ///
    /// # Errors
    ///
    /// Returns an error if the element is missing or cannot be clicked.
    pub async fn check_if_unchecked(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.check_if_unchecked_inner(&selector.into()).await
    }

    async fn check_if_unchecked_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        if !self.is_checked_inner(css).await? {
            self.click_toggle(css).await?;
        }
        Ok(())
    }

    /// Unchecks a checkbox if it is checked, as Python's `uncheck_if_checked`
    /// does. A box that is not displayed is clicked as
    /// [`check_if_unchecked`](Self::check_if_unchecked) clicks it.
    ///
    /// # Errors
    ///
    /// Returns an error if the element is missing or cannot be clicked.
    pub async fn uncheck_if_checked(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.uncheck_if_checked_inner(&selector.into()).await
    }

    async fn uncheck_if_checked_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        if self.is_checked_inner(css).await? {
            self.click_toggle(css).await?;
        }
        Ok(())
    }

    /// Clicks a checkbox or radio button, the way Python's `check_if_unchecked`
    /// and `uncheck_if_checked` click one that may not be displayed.
    ///
    /// A displayed box gets a click. Otherwise its opacity is set to 0.001,
    /// which makes a switch that sits at zero opacity clickable, and a box that
    /// is displayed then is clicked and one that is not (`display: none`) is
    /// clicked with a script. The opacity is put back after.
    async fn click_toggle(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        if self.is_element_visible(css).await? {
            return self.click_inner(css, None).await;
        }
        let element = self.await_element(css, Ready::Present).await?;
        let opacity = match element
            .run_script("return arguments[0].style.opacity;", &[])
            .await
        {
            Ok(returned) => returned.as_str().unwrap_or_default().to_owned(),
            Err(error) => {
                tracing::debug!(%error, "failed to read element opacity before click_toggle");
                String::new()
            }
        };
        // Change the opacity a bit to let the click succeed.
        if let Err(error) = element
            .run_script("arguments[0].style.opacity = '0.001';", &[])
            .await
        {
            tracing::debug!(%error, "failed to set temporary opacity before obscure_click");
        }
        let clicked = if self.is_element_visible(css).await? {
            self.click_inner(css, None).await
        } else {
            self.session.js_click_element(&element).await
        };
        if let Err(error) = element
            .run_script(
                "arguments[0].style.opacity = arguments[1];",
                &[Value::String(opacity)],
            )
            .await
        {
            tracing::debug!(%error, "failed to restore opacity after obscure_click");
        }
        clicked
    }

    /// The work of `open_new_window` and `open_new_tab`.
    pub(crate) async fn run_open_new_window(
        &mut self,
        switch_to: bool,
    ) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.session.pure_cdp_page() {
            // A page script cannot open a tab without a click behind it; the browser can.
            let tab = page.new_tab().await?;
            return if switch_to {
                self.session.switch_to_tab(tab).await
            } else {
                Ok(())
            };
        }
        self.execute_script("window.open('');").await?;
        if !switch_to {
            return Ok(());
        }
        self.switch_to_newest_window().await?;
        #[cfg(feature = "plugins")]
        self.session.apply_plugins_to_window().await?;
        Ok(())
    }

    /// Opens a new tab, switches to it, and navigates to `url`.
    ///
    /// This is the SeleniumBase `open_new_tab(url)` form. As with
    /// [`open`][Self::open], a URL without a scheme is opened over HTTPS.
    ///
    /// # Errors
    ///
    /// Returns an error if the tab cannot be opened, or if `url` is empty or
    /// cannot be made into a valid URL.
    pub async fn open_new_tab_url(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        let url = crate::base::urls::normalize_page_url(url)?;
        self.record("open_new_tab", Some(&url), None);
        self.run_open_new_window(/* switch_to = */ true).await?;
        self.switch_to_newest_window().await?;
        self.session.goto(&url).await
    }

    /// Executes the `switch_to_default_window` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when listing or switching windows.
    pub async fn switch_to_default_window(&mut self) -> Result<(), SeleniumBaseError> {
        if self.session.pure_cdp_page().is_some() {
            let handles = self.session.window_handles().await?;
            if let Some(first) = handles.first() {
                self.session.switch_to_window(first).await?;
            }
            return Ok(());
        }
        let handles = self.session.webdriver()?.windows().await?;
        if let Some(first) = handles.first() {
            self.session
                .webdriver()?
                .switch_to_window(first.clone())
                .await?;
        }
        Ok(())
    }

    /// Executes the `switch_to_newest_window` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when listing or switching windows.
    pub async fn switch_to_newest_window(&mut self) -> Result<(), SeleniumBaseError> {
        if self.session.pure_cdp_page().is_some() {
            let handles = self.session.window_handles().await?;
            if let Some(last) = handles.last() {
                self.session.switch_to_window(last).await?;
            }
            return Ok(());
        }
        let handles = self.session.webdriver()?.windows().await?;
        if let Some(last) = handles.last() {
            self.session
                .webdriver()?
                .switch_to_window(last.clone())
                .await?;
        }
        Ok(())
    }

    /// Gives the window the session is on the packages and `on_page_created`
    /// of its browser plugins (feature `plugins`,
    /// [`BrowserConfigBuilder::plugins`](crate::BrowserConfigBuilder::plugins)).
    ///
    /// `BaseCase::new` does this for the first window, and
    /// [`open_new_window`](Self::open_new_window), `open_new_tab` and
    /// [`switch_to_new_window`](Self::switch_to_new_window) for the windows
    /// they open. Call it after switching to a window the page opened, such
    /// as a pop-up: switching alone runs no hook. It does nothing without
    /// plugins.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Plugin`] for the first package or hook that
    /// fails.
    #[cfg(feature = "plugins")]
    pub async fn apply_plugins_to_window(&self) -> Result<(), SeleniumBaseError> {
        self.session.apply_plugins_to_window().await
    }

    /// Executes the `active_element_css` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn active_element_css(&self) -> Result<String, SeleniumBaseError> {
        let script = r#"
            let el = document.activeElement;
            if (!el) return '';
            let path = [];
            while (el.nodeType === Node.ELEMENT_NODE) {
                let selector = el.nodeName.toLowerCase();
                if (el.id) {
                    selector += '#' + el.id;
                    path.unshift(selector);
                    break;
                } else {
                    let sib = el, nth = 1;
                    while (sib = sib.previousElementSibling) {
                        if (sib.nodeName.toLowerCase() == selector)
                           nth++;
                    }
                    if (nth != 1) selector += ":nth-of-type("+nth+")";
                }
                path.unshift(selector);
                el = el.parentNode;
            }
            return path.join(' > ');
        "#;
        match self.execute_script(script).await? {
            Value::String(s) => Ok(s),
            _ => Ok(String::new()),
        }
    }

    /// Waits up to `timeout` for `css` to appear in the DOM.
    ///
    /// The element is looked for at least once, so an element that is already
    /// there is found even with a `timeout` of [`Duration::ZERO`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid, or
    /// [`ErrorKind::WaitTimeout`] if no matching element appears in the DOM within
    /// `timeout`.
    pub async fn wait_for_element_present(
        &self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_element_present_inner(&selector.into(), timeout)
            .await
    }

    async fn wait_for_element_present_inner(
        &self,
        css: &Selector,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let start = tokio::time::Instant::now();
        let timeout_dur = self.effective_timeout(timeout);
        let mut delay = Duration::from_millis(25);
        loop {
            if self.session.find(selector.clone()).await.is_ok() {
                return Ok(());
            }
            if start.elapsed() > timeout_dur {
                let shown = format_timeout_short(timeout_dur);
                return Err(SeleniumBaseError::wait_timeout(
                    format!("Element {css} not present after {shown}"),
                    Some(timeout_dur),
                ));
            }
            tokio::time::sleep(delay).await;
            delay = Duration::from_millis(50);
        }
    }

    #[instrument(skip(self))]
    /// Navigates to `url`.
    ///
    /// A URL without a scheme is opened over HTTPS, so `"seleniumbase.io"` and
    /// `"https://seleniumbase.io"` are equivalent.
    ///
    /// Once the page has loaded, the run settings' page-load hooks run, unless
    /// they skip the JavaScript waits ([`RunSettingsBuilder::skip_js_waits`](crate::RunSettingsBuilder::skip_js_waits)): the
    /// AngularJS wait ([`RunSettingsBuilder::wait_for_angularjs`](crate::RunSettingsBuilder::wait_for_angularjs)), the check of
    /// the browser log for JavaScript errors ([`RunSettingsBuilder::check_js`](crate::RunSettingsBuilder::check_js))
    /// and the switch-off of the `beforeunload` dialog
    /// ([`RunSettingsBuilder::disable_beforeunload`](crate::RunSettingsBuilder::disable_beforeunload)). The last two apply to
    /// Chromium-based browsers only. `go_back`, `go_forward`, `refresh` and
    /// [`wait_for_ready_state_complete`](Self::wait_for_ready_state_complete)
    /// run them too.
    ///
    /// # Errors
    ///
    /// Returns an error if `url` is empty or cannot be made into a valid URL.
    pub async fn open(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.check_time_limit()?;
        self.skip_if_esc().await?;
        let url = crate::base::urls::normalize_page_url(url)?;
        info!(%url, "opening url");
        self.record("open", Some(&url), None);
        self.session.goto(&url).await?;
        self.run_page_load_hooks().await?;
        self.demo_pause(PauseKind::Full).await;
        self.arm_esc_end().await;
        Ok(())
    }
}

include!("base_case_parts/actions.rs");
include!("base_case_parts/storage_waits.rs");
include!("base_case_parts/checks.rs");
include!("base_case_parts/aliases.rs");

// Additional BaseCase implementations split out to keep the file manageable.
include!("base_case_impls/features/base_case_impl_pdf_html.rs");
include!("base_case_impls/features/base_case_impl_extra.rs");
include!("base_case_impls/features/base_case_impl_extra_ops.rs");
#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_extra_tests.rs");
include!("base_case_impls/engines/base_case_impl_cdp_page.rs");
include!("base_case_impls/features/base_case_impl_dialog_inspector.rs");
include!("base_case_impls/dom/base_case_impl_shadow.rs");
#[cfg(feature = "gui")]
include!("base_case_impls/features/base_case_impl_gui.rs");
include!("base_case_impls/features/base_case_impl_masterqa.rs");
include!("base_case_impls/dom/base_case_impl_common.rs");
include!("base_case_impls/dom/base_case_impl_links.rs");
include!("base_case_impls/dom/base_case_impl_downloads.rs");
include!("base_case_impls/dom/base_case_impl_storage.rs");
include!("base_case_impls/dom/base_case_impl_dom.rs");
include!("base_case_impls/dom/base_case_impl_window.rs");
include!("base_case_impls/engines/base_case_impl_drivers.rs");
include!("base_case_impls/dom/base_case_impl_mouse.rs");
include!("base_case_impls/dom/base_case_impl_highlight.rs");
include!("base_case_impls/dom/base_case_impl_alerts.rs");
include!("base_case_impls/dom/base_case_impl_switching.rs");

include!("base_case_impls/engines/base_case_impl_browser.rs");
include!("base_case_impls/dom/base_case_impl_nav.rs");
include!("base_case_impls/dom/base_case_impl_media.rs");
include!("base_case_impls/features/base_case_impl_tours.rs");
include!("base_case_impls/features/base_case_impl_charts.rs");
include!("base_case_impls/features/base_case_impl_presentations.rs");
include!("base_case_impls/features/base_case_impl_jslibs.rs");
include!("base_case_impls/features/base_case_impl_misc.rs");
include!("base_case_impls/engines/base_case_impl_addon.rs");
include!("base_case_impls/features/base_case_impl_parity.rs");
include!("base_case_impls/engines/base_case_impl_esc.rs");
include!("base_case_impls/engines/base_case_impl_rec_cdp.rs");
include!("base_case_impls/engines/base_case_impl_recorder.rs");
include!("base_case_impls/engines/base_case_impl_debug.rs");
include!("base_case_impls/features/base_case_impl_test_data.rs");
include!("base_case_impls/engines/base_case_impl_bidi.rs");
include!("base_case_impls/dom/base_case_impl_actions.rs");
include!("base_case_impls/engines/base_case_impl_builders.rs");
include!("base_case_impls/engines/base_case_impl_replay.rs");
include!("base_case_impls/engines/base_case_impl_evidence.rs");
include!("base_case_impls/engines/base_case_impl_runtime.rs");
#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_driver_tests.rs");
#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_text_tests.rs");
#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_element_tests.rs");
#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_form_tests.rs");

#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_demo_tests.rs");
#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_highlight_tests.rs");

#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_cdp_tests.rs");
#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_mouse_tests.rs");
#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_misc_calls_tests.rs");

#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_traffic_tests.rs");
#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_frame_tests.rs");
#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_switch_tests.rs");

#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_logs_tests.rs");

#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_cookie_tests.rs");
#[cfg(test)]
include!("base_case_impls/tests/base_case_impl_pure_cdp_tests.rs");
