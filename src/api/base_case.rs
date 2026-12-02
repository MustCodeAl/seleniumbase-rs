use base64::prelude::*;
use rand::RngExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tracing::{debug, info, instrument};

use crate::api::deferred::DeferredAsserts;
use crate::api::html::BeautifulSoup;
use crate::api::jqc::JqcDefaults;
use crate::api::master_qa::MasterQaSession;
use crate::api::membership::Contains;
use crate::api::misc_calls::{
    AddCookie, GetSelectOptions, OpenNewTab, Scroll, WaitForElement, scroll_distance,
};
use crate::api::switching::{
    Alert, FrameRef, FrameSwitch, SwitchToAlert, SwitchToFrame, SwitchToWindow, WindowRef,
};

use crate::api::page_scripts::{self, TextMatch};
#[cfg(feature = "pdf")]
use crate::api::pdf;
use crate::api::recorder::{
    ActionRecorder, RawAction, RecordedAction, RecordedCommand, RecorderEnd, RecorderSession,
    RecorderState, RecordingFormat, RecordingOptions, RecordingTarget, SavedRecording,
};
use crate::api::run_settings::{HEADLESS_MESSAGE_CAP, PauseKind, RunSettings};
use crate::api::tour::Tour;
use crate::artifacts::{artifact_path, ensure_latest_logs_dir};
use crate::browser::config::{BrowserConfig, whole_seconds};
use crate::browser::element::Element;
use crate::browser::options::NetworkThrottle;
use crate::browser::session::BrowserSession;
use crate::browser::shadow_find;
use crate::cookie::Cookie;
use crate::error::{ErrorKind, SeleniumBaseError};
use crate::js_code::quote;
use crate::sb_cdp::DevToolsEndpoint;
use crate::utils::selectors::{Selector, SelectorRef, css_to_xpath};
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
    deadline: Option<Arc<crate::testing::Deadline>>,
    /// When this test case was created, which is where the time limit counts from.
    started: std::time::Instant,
    /// Default implicit wait timeout used by [`wait_for_element_visible_default`].
    timeout_secs: u64,
    /// The default timeout that [`BaseCase::set_default_timeout`] replaced, so
    /// [`BaseCase::reset_default_timeout`] can put it back.
    default_timeout_before: Option<u64>,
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
            .field("timeout_secs", &self.timeout_secs)
            .finish_non_exhaustive()
    }
}

impl BaseCase {
    /// Creates a new test case and connects to the browser described by `config`.
    ///
    /// If the configuration names a start page (`start_page`, Python's
    /// `--start-page`), the browser is taken there before this returns.
    ///
    /// # Errors
    ///
    /// Returns an error if the browser cannot be started or the start page
    /// cannot be opened; the browser is closed again in the second case.
    #[instrument(skip(config))]
    pub async fn new(config: BrowserConfig) -> Result<Self, SeleniumBaseError> {
        info!(browser = ?config.browser.kind, headless = config.browser.headless, "creating BaseCase");
        Self::check_recorder_browser(&config)?;

        let session = BrowserSession::connect(config.clone()).await?;
        let mut case = Self::with_session(config, session);
        if let Err(error) = case.start_recorder().await {
            // Do not leave a browser running that nobody holds.
            let _ = case.quit().await;
            return Err(error);
        }

        if case.config.browser.url.is_some()
            && let Err(error) = case.open_start_page().await
        {
            // Do not leave a browser running that nobody holds.
            let _ = case.quit().await;
            return Err(error);
        }
        Ok(case)
    }

    /// Creates a `BaseCase` from an existing browser session. Used internally for
    /// reconnecting and for test-only construction.
    ///
    /// The case starts with the run settings of `config`
    /// ([`run_settings`](crate::BrowserConfigBuilder::run_settings)): demo and slow mode, the message
    /// duration and, if they carry one, the default timeout, in whole seconds
    /// rounded up, that [`set_timeout`](Self::set_timeout) would set.
    #[instrument(skip(config, session))]
    pub fn with_session(config: BrowserConfig, session: BrowserSession) -> Self {
        let run_settings = config.run_settings().clone();
        let timeout_secs = run_settings.default_timeout().map_or(10, whole_seconds);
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
            started: std::time::Instant::now(),
            timeout_secs,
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
            let _ = self.demo_outline(css).await;
        } else if self.run_settings.slow_mode() {
            let _ = self.slow_mode_scroll(css).await;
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
        self.current_url().await.ok()
    }

    /// Pauses after an action as Python's demo mode does: in full when the
    /// action changed the page's URL (or the URL cannot be told), for 1/3.4 of
    /// the time when it did not. Slow mode pauses in full either way.
    /// `before` is [`demo_page_before`](Self::demo_page_before)'s answer from
    /// before the action.
    async fn demo_pause_after(&self, before: Option<String>) {
        let kind = if self.run_settings.demo_mode() {
            match (before, self.current_url().await) {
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

    /// Sets the default implicit wait timeout used by helper macros and returns
    /// the previous value.
    ///
    /// The timeout is capped by the time left of the optional test time limit
    /// ([`set_time_limit`](Self::set_time_limit)).
    ///
    /// # Errors
    ///
    /// Never fails; returns `Result` for async API consistency.
    pub async fn set_timeout(&mut self, secs: u64) -> Result<u64, SeleniumBaseError> {
        let old = self.timeout_secs;
        self.timeout_secs = secs;
        Ok(old)
    }

    /// Returns the current default implicit wait timeout.
    pub fn timeout_secs(&self) -> u64 {
        self.timeout_secs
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
        self.assert_text(text, css).await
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
        poll_until_true(self.default_wait_secs(), String::new(), || async {
            Ok(!self.is_text_visible(text, css).await?)
        })
        .await
        .map_err(|error| match error {
            error if matches!(error.kind(), ErrorKind::WaitTimeout(_)) => {
                SeleniumBaseError::assertion_failed(format!(
                    "Text '{text}' was unexpectedly visible in element '{css}'"
                ))
            }
            other => other,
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
        &mut self,
        selector: impl Into<Selector>,
        attribute: &str,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_attribute_inner(&selector.into(), attribute, value)
            .await
    }

    async fn assert_attribute_inner(
        &mut self,
        css: &Selector,
        attribute: &str,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        // `get_attribute` takes `&mut self`, which a poll cannot hold across
        // tries. Finding the element and reading the attribute only need a
        // shared borrow, the same one the text assertions poll with.
        let this = &*self;
        this.check_time_limit()?;
        let seen_slot = std::sync::Mutex::new(String::new());
        let seen = &seen_slot;
        poll_until_true(this.default_wait_secs(), String::new(), || async {
            let selector = shadow_find::checked(css)?;
            let actual = match this.session.find(selector).await {
                Ok(element) => {
                    this.session
                        .attribute_or_property(&element, attribute)
                        .await?
                }
                // Not there yet, same as a text assertion: keep looking.
                Err(_) => None,
            };
            let held = actual.as_deref() == Some(value);
            if !held && let Ok(mut slot) = seen.lock() {
                *slot = actual.unwrap_or_default();
            }
            Ok(held)
        })
        .await
        .map_err(|error| match error.kind() {
            ErrorKind::WaitTimeout(_) => {
                let got = seen.lock().map(|slot| slot.clone()).unwrap_or_default();
                SeleniumBaseError::assertion_failed(format!(
                    "Expected attribute '{}' of '{}' to be '{}', but got '{}'",
                    attribute, css, value, got
                ))
            }
            _ => error,
        })?;
        let message = demo::attribute_message(css, attribute, Some(value));
        this.demo_assert_success(&message, Some(css)).await;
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
        let timeout = std::time::Duration::from_secs(self.default_wait_secs());
        let started = std::time::Instant::now();
        let mut last_title = String::new();
        loop {
            if let Ok(title) = self.title().await {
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
            if started.elapsed() >= timeout {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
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
            self.default_wait_secs(),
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

    /// Returns the current browser window position as `(x, y)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when reading the window rectangle.
    pub async fn window_position(&self) -> Result<(i64, i64), SeleniumBaseError> {
        let (x, y, _, _) = self.session.window_rect().await?;
        Ok((x, y))
    }

    /// Moves the browser window to `(x, y)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when reading or updating the window position.
    pub async fn set_window_position(&self, x: u32, y: u32) -> Result<(), SeleniumBaseError> {
        let (_, _, width, height) = self.session.window_rect().await?;
        self.session
            .set_window_rect(
                x.into(),
                y.into(),
                width.try_into().unwrap_or(0),
                height.try_into().unwrap_or(0),
            )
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

    async fn is_element_visible_inner(&self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        match self.session.find(selector).await {
            Ok(elem) => Ok(elem.is_visible().await.unwrap_or(false)),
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
                if !elem.is_visible().await.unwrap_or(false) {
                    return Ok(false);
                }
                let elem_text = elem.text().await.unwrap_or_default();
                Ok(elem_text.contains(text))
            }
            Err(_) => Ok(false),
        }
    }

    /// Waits up to `timeout` seconds for the element at `selector` to become invisible.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::TestLifecycle`] if the test time limit has elapsed,
    /// [`ErrorKind::InvalidSelector`] if `selector` is invalid, or
    /// [`ErrorKind::WaitTimeout`] if the element remains visible after `timeout`
    /// seconds.
    pub async fn wait_for_element_not_visible(
        &mut self,
        selector: impl Into<Selector>,
        timeout: u64,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_element_not_visible_inner(&selector.into(), timeout)
            .await
    }

    async fn wait_for_element_not_visible_inner(
        &mut self,
        css: &Selector,
        timeout: u64,
    ) -> Result<(), SeleniumBaseError> {
        self.check_time_limit()?;
        self.record_selector("wait_for_element_not_visible", css, None);
        let selector = shadow_find::checked(css)?;
        let start = std::time::Instant::now();
        let timeout_dur = Duration::from_secs(self.effective_timeout(timeout));
        loop {
            if start.elapsed() > timeout_dur {
                return Err(SeleniumBaseError::wait_timeout(
                    format!(
                        "Element {} did not become invisible within {} seconds",
                        css, timeout
                    ),
                    None,
                ));
            }
            match self.session.find(selector.clone()).await {
                Ok(elem) => {
                    if !elem.is_visible().await.unwrap_or(true) {
                        return Ok(());
                    }
                }
                Err(_) => return Ok(()), // Not present means not visible
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Saves the page's cookies, as JSON, to `saved_cookies/<name>.txt` in the
    /// working directory, and returns that path. Corresponds to Python's
    /// `save_cookies(name)`: only the last part of `name` is used and `.txt`
    /// is added when it is missing, so `"login"` and `"login.txt"` name the
    /// same file and a name cannot leave the folder. Use
    /// [`save_cookies_to_path`](Self::save_cookies_to_path) for a file
    /// somewhere else.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `name` ends with a
    /// separator or has no file name, and the browser's or the file system's
    /// error otherwise.
    pub async fn save_cookies(&self, name: &str) -> Result<PathBuf, SeleniumBaseError> {
        let path = saved_cookies_path(&std::env::current_dir()?, name)?;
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
            SeleniumBaseError::invalid_config(format!("Failed to serialize cookies: {e}"))
        })?;
        let write = || -> std::io::Result<()> {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)?;
            }
            std::fs::write(path, json)
        };
        write().map_err(|e| {
            SeleniumBaseError::invalid_config(format!(
                "Failed to write cookies to {}: {e}",
                path.display()
            ))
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
    /// # Errors
    ///
    /// As for [`load_cookies`](Self::load_cookies).
    pub async fn load_cookies_with(
        &self,
        name: &str,
        expiry: CookieExpiry,
    ) -> Result<(), SeleniumBaseError> {
        let path = saved_cookies_path(&std::env::current_dir()?, name)?;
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
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_checked_inner(&selector.into()).await
    }

    async fn is_checked_inner(&mut self, css: &Selector) -> Result<bool, SeleniumBaseError> {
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
            return self.click(css).await;
        }
        self.await_ready(css, Ready::Present).await?;
        let selector = shadow_find::checked(css)?;
        let element = self.session.find(selector).await?;
        let opacity = element
            .run_script("return arguments[0].style.opacity;", &[])
            .await
            .ok()
            .and_then(|returned| returned.as_str().map(str::to_owned))
            .unwrap_or_default();
        // Change the opacity a bit to let the click succeed.
        let _ = element
            .run_script("arguments[0].style.opacity = '0.001';", &[])
            .await;
        let clicked = if self.is_element_visible(css).await? {
            self.click(css).await
        } else {
            self.session.js_click_element(&element).await
        };
        let _ = element
            .run_script(
                "arguments[0].style.opacity = arguments[1];",
                &[Value::String(opacity)],
            )
            .await;
        clicked
    }

    /// Opens a new browser tab and switches to it, as Python's
    /// `open_new_window(switch_to=True)` does; the keyword is
    /// [`OpenNewTab::switch_to`]. Opening a window you do not switch to leaves
    /// it without the plugin hooks described below until you switch to it and
    /// call `apply_plugins_to_window` (feature `plugins`).
    ///
    /// With browser plugins (feature `plugins`), the new window gets their
    /// packages and `on_page_created`, as the first window did.
    pub fn open_new_window(&mut self) -> OpenNewTab<'_> {
        OpenNewTab::new(self)
    }

    /// The work of [`open_new_window`](Self::open_new_window) and
    /// [`open_new_tab`](Self::open_new_tab).
    pub(crate) async fn run_open_new_window(
        &mut self,
        switch_to: bool,
    ) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.session.pure_cdp_page() {
            // A page script cannot open a tab without a click behind it; the browser can.
            let tab = page.browser().new_page().await?;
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

    /// Opens a new browser tab; the same call as
    /// [`open_new_window`](Self::open_new_window), as in Python.
    pub fn open_new_tab(&mut self) -> OpenNewTab<'_> {
        OpenNewTab::new(self)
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
        let url = crate::utils::urls::normalize_page_url(url)?;
        self.record("open_new_tab", Some(&url), None);
        self.open_new_tab().await?;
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

    /// Waits up to `timeout` seconds for `css` to appear in the DOM.
    ///
    /// The element is looked for at least once, so an element that is already
    /// there is found even with a `timeout` of zero.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid, or
    /// [`ErrorKind::WaitTimeout`] if no matching element appears in the DOM within
    /// `timeout` seconds.
    pub async fn wait_for_element_present(
        &self,
        selector: impl Into<Selector>,
        timeout: u64,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_element_present_inner(&selector.into(), timeout)
            .await
    }

    async fn wait_for_element_present_inner(
        &self,
        css: &Selector,
        timeout: u64,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let start = std::time::Instant::now();
        let timeout_dur = Duration::from_secs(self.effective_timeout(timeout));
        loop {
            if self.session.find(selector.clone()).await.is_ok() {
                return Ok(());
            }
            if start.elapsed() > timeout_dur {
                return Err(SeleniumBaseError::wait_timeout(
                    format!("Element {} not present after {} seconds", css, timeout),
                    None,
                ));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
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
        let url = crate::utils::urls::normalize_page_url(url)?;
        info!(%url, "opening url");
        self.record("open", Some(&url), None);
        self.session.goto(&url).await?;
        self.run_page_load_hooks().await?;
        self.demo_pause(PauseKind::Full).await;
        self.arm_esc_end().await;
        Ok(())
    }

    /// Executes the `refresh` action.
    ///
    /// # Errors
    ///
    /// Returns the driver error when refreshing the page, or any failure from the
    /// post-load hooks (such as [`ErrorKind::AssertionFailed`] when `check_js`
    /// detects JavaScript errors).
    pub async fn refresh(&self) -> Result<(), SeleniumBaseError> {
        self.session.refresh().await?;
        self.run_page_load_hooks().await?;
        self.arm_esc_end().await;
        Ok(())
    }

    /// Navigates back in browser history.
    ///
    /// # Errors
    ///
    /// Returns the driver error when navigating back, or any failure from the
    /// post-load hooks.
    pub async fn go_back(&self) -> Result<(), SeleniumBaseError> {
        self.session.back().await?;
        self.run_page_load_hooks().await?;
        self.demo_pause(PauseKind::Full).await;
        self.arm_esc_end().await;
        Ok(())
    }

    /// Alias of [`go_back`](Self::go_back) (Python Selenium `driver.back()`).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`go_back`](Self::go_back).
    pub async fn back(&self) -> Result<(), SeleniumBaseError> {
        self.go_back().await
    }

    /// Navigates forward in browser history.
    ///
    /// # Errors
    ///
    /// Returns the driver error when navigating forward, or any failure from the
    /// post-load hooks.
    pub async fn go_forward(&self) -> Result<(), SeleniumBaseError> {
        self.session.forward().await?;
        self.run_page_load_hooks().await?;
        self.demo_pause(PauseKind::Full).await;
        self.arm_esc_end().await;
        Ok(())
    }

    /// Alias of [`go_forward`](Self::go_forward) (Python Selenium `driver.forward()`).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`go_forward`](Self::go_forward).
    pub async fn forward(&self) -> Result<(), SeleniumBaseError> {
        self.go_forward().await
    }

    /// Clicks the element selected by `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::TestLifecycle`] if the run was skipped or timed out,
    /// [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element is not clickable in time, or the
    /// driver error when clicking.
    #[instrument(skip(self, selector))]
    pub async fn click(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        self.click_inner(&selector.into()).await
    }

    async fn click_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        debug!(%css, "clicking element");
        self.skip_if_esc().await?;
        let selector = shadow_find::checked(css)?;
        self.await_ready(css, Ready::Clickable).await?;
        self.record_selector("click", css, None);
        self.demo_highlight(css).await?;
        let before = self.demo_page_before().await;
        self.session.click(selector).await?;
        self.wait_for_angularjs_if_asked().await?;
        self.demo_pause_after(before).await;
        self.arm_esc_end().await;
        Ok(())
    }

    /// Executes the `type_text` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not become visible in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed or Escape
    /// skipped the run, or the driver error when typing.
    #[instrument(skip(self, selector, text))]
    pub async fn type_text(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.type_text_inner(&selector.into(), text).await
    }

    async fn type_text_inner(
        &mut self,
        css: &Selector,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        debug!(%css, text_len = text.len(), "typing text");
        let selector = shadow_find::checked(css)?;
        self.await_ready(css, Ready::Visible).await?;
        self.record_selector("type_text", css, Some(text));
        self.demo_highlight(css).await?;
        let before = self.demo_page_before().await;
        self.session.type_text(selector, text).await?;
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Clears the value of the element selected by `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not become visible in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed, or the driver
    /// error when clearing the field.
    pub async fn clear(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        self.clear_inner(&selector.into()).await
    }

    async fn clear_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.await_ready(css, Ready::Visible).await?;
        self.record_selector("clear", css, None);
        self.session.clear(selector).await
    }

    /// Executes the `click_link_text` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::TestLifecycle`] if skipped via Escape,
    /// [`ErrorKind::ElementNotFound`] if no link matches `link_text`, or the
    /// driver error when clicking.
    pub async fn click_link_text(&mut self, link_text: &str) -> Result<(), SeleniumBaseError> {
        self.skip_if_esc().await?;
        let selector = Selector::link_text(link_text.to_owned());
        self.record("click_link_text", Some(link_text), None);
        let before = self.demo_page_before().await;
        self.session.click(selector).await?;
        self.demo_pause_after(before).await;
        self.arm_esc_end().await;
        Ok(())
    }

    /// Submits the form containing the element selected by `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not appear in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed, or the driver
    /// error when submitting.
    pub async fn submit(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        self.submit_inner(&selector.into()).await
    }

    async fn submit_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.await_ready(css, Ready::Present).await?;
        self.record_selector("submit", css, None);
        self.session.submit(selector).await?;
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Returns the visible text of the element at `selector`, or the value of an `<input>` or a `<textarea>`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not appear in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed, or the driver
    /// error when reading the text.
    pub async fn text(&self, selector: impl Into<Selector>) -> Result<String, SeleniumBaseError> {
        self.text_inner(&selector.into()).await
    }

    async fn text_inner(&self, css: &Selector) -> Result<String, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.await_ready(css, Ready::Present).await?;
        self.session.text(selector).await
    }

    /// Hovers over the element selected by `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not become visible in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed or Escape
    /// skipped the run, or the driver error when hovering.
    pub async fn hover(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        self.hover_inner(&selector.into()).await
    }

    async fn hover_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.await_ready(css, Ready::Visible).await?;
        self.record_selector("hover", css, None);
        self.demo_highlight(css).await?;
        self.session.hover(selector).await
    }

    /// Executes the `hover_and_click` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`hover`](Self::hover) or [`click`](Self::click).
    pub async fn hover_and_click(
        &mut self,
        hover_selector: impl Into<Selector>,
        click_selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.hover_and_click_inner(&hover_selector.into(), &click_selector.into())
            .await
    }

    async fn hover_and_click_inner(
        &mut self,
        hover_css: &Selector,
        click_css: &Selector,
    ) -> Result<(), SeleniumBaseError> {
        self.hover_inner(hover_css).await?;
        self.sleep(0.1).await;
        self.click_inner(click_css).await
    }

    /// Selects the `<option>` with visible text `text`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not appear in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed or Escape
    /// skipped the run, or the driver error when selecting the option.
    pub async fn select_option_by_text(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.select_option_by_text_inner(&selector.into(), text)
            .await
    }

    async fn select_option_by_text_inner(
        &mut self,
        css: &Selector,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.await_ready(css, Ready::Present).await?;
        self.record_selector("select_option_by_text", css, Some(text));
        self.demo_highlight(css).await?;
        let before = self.demo_page_before().await;
        self.session.select_option_by_text(selector, text).await?;
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Selects the `<option>` whose `value` matches.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not appear in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed or Escape
    /// skipped the run, or the driver error when selecting the option.
    pub async fn select_option_by_value(
        &mut self,
        selector: impl Into<Selector>,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.select_option_by_value_inner(&selector.into(), value)
            .await
    }

    async fn select_option_by_value_inner(
        &mut self,
        css: &Selector,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.await_ready(css, Ready::Present).await?;
        self.record_selector("select_option_by_value", css, Some(value));
        self.demo_highlight(css).await?;
        let before = self.demo_page_before().await;
        self.session.select_option_by_value(selector, value).await?;
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Waits for a frame and switches into it. Corresponds to Python's `switch_to_frame`.
    ///
    /// `frame` is a selector (CSS or XPath), the `id` or the `name` of the frame, or its
    /// position among the frames of the current document (`0` is the first). A text is
    /// tried as an `id`, then as a `name`, then as a selector, as Python does; a selector
    /// needs a frame that is displayed. The call waits for the frame for the case's
    /// timeout. Python's keyword arguments are builder methods:
    /// [`timeout`](SwitchToFrame::timeout) and [`invisible`](SwitchToFrame::invisible).
    ///
    /// Leave the frame with [`switch_to_parent_frame`](Self::switch_to_parent_frame) or
    /// [`switch_to_default_content`](Self::switch_to_default_content), or use
    /// [`frame_switch`](Self::frame_switch), which leaves it for you.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if no such frame appears in time.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # async fn demo(sb: &mut seleniumbase_rs::BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// sb.switch_to_frame("iframeResult").await?;                   // an id or a name
    /// sb.assert_text("HTML Iframes", "h2").await?;
    /// sb.switch_to_frame("iframe[title*=\"Iframe\"]").await?;       // a selector, one level down
    /// sb.switch_to_default_content().await?;
    /// sb.switch_to_frame(0).await?;                                // the first frame
    /// # Ok(())
    /// # }
    /// ```
    pub fn switch_to_frame(&mut self, frame: impl Into<FrameRef>) -> SwitchToFrame<'_> {
        SwitchToFrame::new(self, frame.into())
    }

    /// Switches context back to the top-level document.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when switching back to the top-level document.
    pub async fn switch_to_default_content(&mut self) -> Result<(), SeleniumBaseError> {
        self.record("switch_to_default_content", None, None);
        self.session.switch_to_default_content().await
    }

    /// Drags the source element onto the target element.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if either selector is invalid,
    /// [`ErrorKind::WaitTimeout`] if either element does not become visible in
    /// time, [`ErrorKind::TestLifecycle`] if the test time limit elapsed or
    /// Escape skipped the run, or the driver error when performing the drag.
    pub async fn drag_and_drop(
        &mut self,
        source_selector: impl Into<Selector>,
        target_selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.drag_and_drop_inner(&source_selector.into(), &target_selector.into())
            .await
    }

    async fn drag_and_drop_inner(
        &mut self,
        source_css: &Selector,
        target_css: &Selector,
    ) -> Result<(), SeleniumBaseError> {
        let source = shadow_find::checked(source_css)?;
        let target = shadow_find::checked(target_css)?;
        self.await_ready(source_css, Ready::Visible).await?;
        self.await_ready(target_css, Ready::Visible).await?;
        self.record_selector("drag_and_drop", source_css, Some(&target_css.to_string()));
        self.demo_highlight(source_css).await?;
        self.demo_highlight(target_css).await?;
        self.session.drag_and_drop(source, target).await?;
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Returns `true` if `css` exists in the DOM.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid, or the
    /// driver error when querying the DOM.
    pub async fn is_element_present(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_element_present_inner(&selector.into()).await
    }

    async fn is_element_present_inner(&self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.session.element_present(selector).await
    }

    /// Asserts that the element at `selector` is displayed, waiting up to the default
    /// timeout ([`set_timeout`](Self::set_timeout)) for it, as Python's
    /// `assert_element` does. Use
    /// [`assert_element_present`](Self::assert_element_present) for an element
    /// that only has to be in the DOM.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the element is not
    /// displayed when the timeout ends.
    pub async fn assert_element(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_element_inner(&selector.into()).await
    }

    async fn assert_element_inner(&self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let timeout = self.default_wait_secs();
        let seen = match self.wait_for_element_visible(css, timeout).await {
            Err(error) if matches!(error.kind(), ErrorKind::WaitTimeout(_)) => {
                Err(SeleniumBaseError::assertion_failed(format!(
                    "expected element '{css}' to be visible after {timeout}s"
                )))
            }
            other => other,
        };
        if seen.is_ok() {
            self.demo_assert_success(&demo::element_message(css), Some(css))
                .await;
        }
        seen
    }

    /// Asserts that the element `selector` is absent from the DOM, waiting up to
    /// the default timeout for it to be removed.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the element is still present
    /// when the default timeout expires, [`ErrorKind::InvalidSelector`] if
    /// `selector` is invalid, or the driver error when querying the DOM.
    pub async fn assert_element_absent(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_element_absent_inner(&selector.into()).await
    }

    async fn assert_element_absent_inner(&self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let timeout = self.default_wait_secs();
        match self.wait_for_element_absent(css, timeout).await {
            Err(error) if matches!(error.kind(), ErrorKind::WaitTimeout(_)) => {
                Err(SeleniumBaseError::assertion_failed(format!(
                    "expected element '{css}' to be absent after {timeout}s"
                )))
            }
            other => other,
        }
    }

    /// Returns the current page title.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when reading the page title.
    pub async fn title(&self) -> Result<String, SeleniumBaseError> {
        self.session.current_title().await
    }

    /// Returns the current page URL.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when reading the current URL.
    pub async fn current_url(&self) -> Result<String, SeleniumBaseError> {
        self.session.current_url().await
    }

    /// Executes the `assert_url_contains` action, waiting up to the default timeout.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the URL still does not contain
    /// `expected` when the default timeout expires.
    pub async fn assert_url_contains(&self, expected: &str) -> Result<(), SeleniumBaseError> {
        let timeout = std::time::Duration::from_secs(self.default_wait_secs());
        let started = std::time::Instant::now();
        let mut last_url = String::new();
        loop {
            if let Ok(url) = self.current_url().await {
                if url.contains(expected) {
                    let message = demo::braced_message("ASSERT URL CONTAINS", expected);
                    self.demo_assert_success(&message, Some(&Selector::css("html")))
                        .await;
                    return Ok(());
                }
                last_url = url;
            }
            if started.elapsed() >= timeout {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Err(SeleniumBaseError::assertion_failed(format!(
            "expected URL to contain '{expected}', got '{last_url}'"
        )))
    }

    /// Executes the `page_source` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when reading the page source.
    pub async fn page_source(&self) -> Result<String, SeleniumBaseError> {
        self.session.page_source().await
    }

    /// Executes arbitrary JavaScript and returns the result.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver/CDP error when evaluating `script`.
    pub async fn execute_script(&self, script: &str) -> Result<Value, SeleniumBaseError> {
        self.session.execute_script(script).await
    }

    /// Activates CDP domains on the current session.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if the driver does not expose a CDP
    /// connection, or [`ErrorKind::CdpDriver`] if attaching fails.
    pub async fn activate_cdp_mode(&self) -> Result<(), SeleniumBaseError> {
        self.session.activate_cdp_mode().await
    }

    /// The DevTools endpoint of the browser this case drives: the addresses
    /// another DevTools client attaches to, Python's `get_endpoint_url()`. The
    /// Playwright bridge (`PlaywrightSidecar`) attaches with it.
    ///
    /// A WebDriver Chromium session (UC mode included) answers the address its
    /// driver reported; a direct CDP attachment
    /// ([`cdp_url`](crate::BrowserConfigBuilder::cdp_url)) answers its browser's.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Unsupported`] when the driver reported no DevTools
    /// address (Firefox, Safari, a grid that hides it),
    /// [`ErrorKind::SessionNotStarted`] after [`quit`](Self::quit),
    /// [`ErrorKind::CdpDriver`] when the browser does not answer there.
    pub async fn devtools_endpoint(&self) -> Result<DevToolsEndpoint, SeleniumBaseError> {
        self.session.devtools_endpoint().await
    }

    /// Reconnects the underlying WebDriver session (useful in UC mode for a clean session).
    ///
    /// # Errors
    ///
    /// Returns the driver or browser launch error if disconnecting or
    /// reconnecting the session fails.
    pub async fn reconnect(&mut self) -> Result<(), SeleniumBaseError> {
        self.session.reconnect(&self.config).await
    }

    /// Executes a CDP command without parameters.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if the CDP command fails.
    pub async fn execute_cdp(&self, method: &str) -> Result<Value, SeleniumBaseError> {
        self.session.execute_cdp(method).await
    }

    /// Executes a CDP command with the given JSON parameters.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if the CDP command fails.
    pub async fn execute_cdp_with_params(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Value, SeleniumBaseError> {
        self.session.execute_cdp_with_params(method, params).await
    }

    /// Clears the browser cache via CDP.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if clearing the cache fails.
    pub async fn clear_browser_cache(&self) -> Result<(), SeleniumBaseError> {
        self.session.clear_browser_cache().await
    }

    /// Clears all browser cookies via CDP.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if clearing cookies fails.
    pub async fn clear_browser_cookies(&self) -> Result<(), SeleniumBaseError> {
        self.session.clear_browser_cookies().await
    }

    /// Returns the cookies of the current page, as Python's `get_cookies` does.
    ///
    /// The result is the same in every mode: the DevTools Protocol (modes `cdp` and `uc`) and
    /// plain WebDriver both answer the cookies the browser would send to the current URL, not
    /// every cookie it holds (a frame of another origin adds none), and a session cookie has no
    /// `expires`. Feed one to [`add_cookie`](Self::add_cookie) to set it again as a session cookie.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::BaseCase;
    /// # async fn demo(sb: &BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// for cookie in sb.cookies().await? {
    ///     println!("{} expires {:?}", cookie.name, cookie.expires);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns the browser's or the driver's error if the cookies cannot be read.
    pub async fn cookies(&self) -> Result<Vec<Cookie>, SeleniumBaseError> {
        self.session.cookies().await
    }

    /// Dispatches a CDP mouse click at `(x, y)`, in CSS pixels from the
    /// top-left corner of the visible part of the page (the viewport). The
    /// scroll position is not added: for an element's place on a page that may
    /// be scrolled, use [`cdp_click`](Self::cdp_click).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if dispatching the mouse events fails.
    pub async fn cdp_mouse_click(&self, x: f64, y: f64) -> Result<(), SeleniumBaseError> {
        self.session.cdp_mouse_click(x, y).await
    }

    /// Inserts `text` into whatever has focus with one CDP `Input.insertText`
    /// command. It sends no key events, so it is the wrong choice under
    /// stealth; [`cdp_type`](Self::cdp_type) types key by key. Unlike
    /// `cdp_type` it takes no selector and clears nothing.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if `Input.insertText` fails.
    pub async fn cdp_insert_text(&self, text: &str) -> Result<(), SeleniumBaseError> {
        self.session.cdp_type_text(text).await
    }

    /// Slows the network of the window the browser is on, cuts it off, or puts it back, as
    /// `throttle` says. The default [`NetworkThrottle`] changes nothing, so it ends a throttle.
    ///
    /// It works in every [`DriverMode`](crate::DriverMode), the plain WebDriver mode included,
    /// on a Chromium browser, and on a session attached over CDP. The throttle belongs to the
    /// window it was set on, as the rest of the DevTools emulation does: a window the session
    /// switches to afterwards is not throttled until it is told so.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use std::time::Duration;
    ///
    /// use seleniumbase_rs::{BaseCase, NetworkThrottle};
    ///
    /// # async fn demo(sb: &mut BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// sb.set_network_throttle(&NetworkThrottle {
    ///     latency: Duration::from_millis(400),
    ///     download: Some(200_000),
    ///     ..NetworkThrottle::default()
    /// })
    /// .await?;
    /// sb.open("https://example.com").await?;
    ///
    /// // Back to the connection as it is.
    /// sb.set_network_throttle(&NetworkThrottle::default()).await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// See [`BrowserSession::set_network_throttle`](crate::BrowserSession::set_network_throttle):
    /// [`ErrorKind::Unsupported`] for Firefox, Safari and Internet Explorer,
    /// [`ErrorKind::CdpDriver`] if the browser refuses a command.
    pub async fn set_network_throttle(
        &self,
        throttle: &NetworkThrottle,
    ) -> Result<(), SeleniumBaseError> {
        self.session.set_network_throttle(throttle).await
    }

    /// Sets the browser timezone via CDP (e.g. "America/New_York").
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if setting the timezone override fails.
    pub async fn set_timezone(&self, timezone_id: &str) -> Result<(), SeleniumBaseError> {
        self.session.set_timezone(timezone_id).await
    }

    /// Sets the browser geolocation via CDP.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Unsupported`] if CDP is unavailable, or
    /// [`ErrorKind::CdpDriver`] if setting the geolocation override fails.
    pub async fn set_geolocation(
        &self,
        latitude: f64,
        longitude: f64,
        accuracy: f64,
    ) -> Result<(), SeleniumBaseError> {
        self.session
            .set_geolocation(latitude, longitude, accuracy)
            .await
    }

    /// Waits for the element `css` to be displayed, for up to the default
    /// timeout ([`set_timeout`](Self::set_timeout)) or the
    /// [`timeout`](WaitForElement::timeout) of the call, as Python's
    /// `wait_for_element(selector, by, timeout=None)` does. The
    /// same as [`wait_for_element_visible`](Self::wait_for_element_visible), as
    /// in Python, where `wait_for_element` is its alias; use
    /// [`wait_for_element_present`](Self::wait_for_element_present) for an
    /// element that only has to be in the DOM.
    pub fn wait_for_element<'a>(&'a self, css: &'a str) -> WaitForElement<'a> {
        WaitForElement::new(self, css)
    }

    /// The work of [`wait_for_element`](Self::wait_for_element).
    pub(crate) async fn run_wait_for_element(
        &self,
        css: &Selector,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_element_visible(css, self.wait_secs(timeout))
            .await
    }

    /// Returns the value of `attribute_name` on the element at `selector`, if there is
    /// one: the HTML attribute, and when the element has none the DOM property
    /// of that name, as Selenium's (and so Python's) `get_attribute` does. So
    /// the `value` of a `<select>` is the chosen option's value, and the
    /// `value` of an `<input>` is what was typed into it. A property that is
    /// `false` (`selected`, `disabled`) gives `None`.
    ///
    /// Python raises when there is no such attribute; this returns `None`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not appear in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed, or the driver
    /// error when reading the attribute.
    pub async fn attribute(
        &self,
        selector: impl Into<Selector>,
        attribute_name: &str,
    ) -> Result<Option<String>, SeleniumBaseError> {
        self.attribute_inner(&selector.into(), attribute_name).await
    }

    async fn attribute_inner(
        &self,
        css: &Selector,
        attribute_name: &str,
    ) -> Result<Option<String>, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.await_ready(css, Ready::Present).await?;
        self.session.attribute(selector, attribute_name).await
    }

    /// Executes the `property` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::ElementNotFound`] if no element matches, or the driver error
    /// when reading the property.
    pub async fn property(
        &mut self,
        selector: impl Into<Selector>,
        property_name: &str,
    ) -> Result<Option<String>, SeleniumBaseError> {
        self.property_inner(&selector.into(), property_name).await
    }

    async fn property_inner(
        &mut self,
        css: &Selector,
        property_name: &str,
    ) -> Result<Option<String>, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.session.property(selector, property_name).await
    }

    /// Waits up to `timeout` seconds for `css` to become visible.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::TestLifecycle`] if skipped via Escape,
    /// [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not become visible within
    /// `timeout_secs`, or the underlying driver error.
    pub async fn wait_for_element_visible(
        &self,
        selector: impl Into<Selector>,
        timeout_secs: u64,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_element_visible_inner(&selector.into(), timeout_secs)
            .await
    }

    async fn wait_for_element_visible_inner(
        &self,
        css: &Selector,
        timeout_secs: u64,
    ) -> Result<(), SeleniumBaseError> {
        self.skip_if_esc().await?;
        let selector = shadow_find::checked(css)?;
        self.record_selector("wait_for_element_visible", css, None);
        self.session
            .wait_for_element_visible(selector, timeout_secs)
            .await?;
        Ok(())
    }

    /// Waits up to the configured default timeout for `css` to become visible.
    ///
    /// Use [`set_timeout`](BaseCase::set_timeout) to adjust the default.
    ///
    /// # Errors
    ///
    /// Returns the errors of
    /// [`wait_for_element_visible`](Self::wait_for_element_visible).
    pub async fn wait_for_element_visible_default(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.wait_for_element_visible_inner(css, self.default_wait_secs())
            .await
    }

    /// Waits up to `timeout` seconds for `css` to be removed from the DOM.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element remains in the DOM after
    /// `timeout_secs`, or the underlying driver error.
    pub async fn wait_for_element_absent(
        &self,
        selector: impl Into<Selector>,
        timeout_secs: u64,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_element_absent_inner(&selector.into(), timeout_secs)
            .await
    }

    async fn wait_for_element_absent_inner(
        &self,
        css: &Selector,
        timeout_secs: u64,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.record_selector("wait_for_element_absent", css, None);
        self.session
            .wait_for_element_absent(selector, timeout_secs)
            .await
    }

    /// Waits up to `timeout_secs` for the element at `selector` to be displayed and
    /// contain `text`. The same as
    /// [`wait_for_text_visible`](Self::wait_for_text_visible), as in Python,
    /// where `wait_for_text(text, selector)` is its alias.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] naming the text and the
    /// selector if the text does not show up in time.
    pub async fn wait_for_text(
        &self,
        text: &str,
        selector: impl Into<Selector>,
        timeout_secs: u64,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_text_inner(text, &selector.into(), timeout_secs)
            .await
    }

    async fn wait_for_text_inner(
        &self,
        text: &str,
        css: &Selector,
        timeout_secs: u64,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_text_visible(text, css, timeout_secs).await
    }

    /// Executes the `assert_title_contains` action, waiting up to the default timeout.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the page title still does not
    /// contain `expected` when the default timeout expires.
    pub async fn assert_title_contains(&self, expected: &str) -> Result<(), SeleniumBaseError> {
        let timeout = std::time::Duration::from_secs(self.default_wait_secs());
        let started = std::time::Instant::now();
        let mut last_title = String::new();
        loop {
            if let Ok(title) = self.title().await {
                if title.contains(expected) {
                    let message = demo::braced_message("ASSERT TITLE CONTAINS", expected);
                    self.demo_assert_success(&message, Some(&Selector::css("html")))
                        .await;
                    return Ok(());
                }
                last_title = title;
            }
            if started.elapsed() >= timeout {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Err(SeleniumBaseError::assertion_failed(format!(
            "expected title to contain '{expected}', got '{last_title}'"
        )))
    }

    /// Asserts that the element selected by `css` is displayed and its text
    /// contains `expected`, waiting for it for up to the default timeout
    /// ([`set_timeout`](Self::set_timeout)), as Python's `assert_text` does.
    ///
    /// The text comes first and the selector second, as in Python's
    /// `assert_text(text, selector)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when the text is not
    /// there when the timeout ends. If the two arguments look swapped
    /// (`expected` selects an element whose text contains `css`), the message
    /// says so.
    pub async fn assert_text(
        &self,
        expected: &str,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_text_inner(expected, &selector.into()).await
    }

    async fn assert_text_inner(
        &self,
        expected: &str,
        css: &Selector,
    ) -> Result<(), SeleniumBaseError> {
        self.record_selector("assert_text", css, Some(expected));
        self.assert_shown_text(expected, css, TextMatch::Contains, self.default_wait_secs())
            .await?;
        let message = demo::text_message(css, expected, false);
        self.demo_assert_success(&message, Some(css)).await;
        Ok(())
    }

    /// Asserts that the element selected by `css` is displayed and its text
    /// is exactly `expected`, ignoring whitespace at the ends of both, and
    /// waiting for it for up to the default timeout, as Python's
    /// `assert_exact_text` does.
    ///
    /// The text comes first and the selector second, as in Python's
    /// `assert_exact_text(text, selector)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when the text differs
    /// when the timeout ends; the message says so if the two arguments look
    /// swapped.
    pub async fn assert_exact_text(
        &self,
        expected: &str,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_exact_text_inner(expected, &selector.into())
            .await
    }

    async fn assert_exact_text_inner(
        &self,
        expected: &str,
        css: &Selector,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_shown_text(expected, css, TextMatch::Exact, self.default_wait_secs())
            .await?;
        let message = demo::text_message(css, expected, true);
        self.demo_assert_success(&message, Some(css)).await;
        Ok(())
    }

    /// Polls for up to `timeout_secs` until the element `css` is displayed
    /// with text that `kind` finds in `expected`, and fails with the text it
    /// last saw, or says that no displayed element matched.
    pub(crate) async fn assert_shown_text(
        &self,
        expected: &str,
        css: &Selector,
        kind: TextMatch,
        timeout_secs: u64,
    ) -> Result<(), SeleniumBaseError> {
        self.check_time_limit()?;
        let shown = self
            .poll_shown_text(css, timeout_secs, |text| kind.holds(text, expected))
            .await?;
        if shown.held {
            return Ok(());
        }
        let what = if kind == TextMatch::Exact {
            "exact text"
        } else {
            "text"
        };
        let message = match shown.seen {
            Some(text) => format!("expected {what} '{expected}' in element '{css}', got '{text}'"),
            None => format!(
                "expected {what} '{expected}' in element '{css}', but no element matched or it was not displayed"
            ),
        };
        Err(self
            .text_assertion_failed(message, expected, css, kind == TextMatch::Exact)
            .await)
    }

    /// Looks at the element `css` until it is displayed and `holds` of its
    /// text, or `timeout_secs` have passed. The check runs at least once.
    async fn poll_shown_text(
        &self,
        css: &Selector,
        timeout_secs: u64,
        holds: impl Fn(&str) -> bool,
    ) -> Result<ShownText, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);
        loop {
            let seen = match self.session.find(selector.clone()).await {
                Ok(element) if element.is_visible().await.unwrap_or(false) => {
                    element.text().await.ok()
                }
                _ => None,
            };
            let held = seen.as_deref().is_some_and(&holds);
            let now = tokio::time::Instant::now();
            if held || now >= deadline {
                return Ok(ShownText { held, seen });
            }
            tokio::time::sleep(WAIT_POLL_INTERVAL.min(deadline - now)).await;
        }
    }

    /// A failed text assertion, with the hint about swapped arguments added
    /// when it applies.
    async fn text_assertion_failed(
        &self,
        message: String,
        expected: &str,
        css: &Selector,
        exact: bool,
    ) -> SeleniumBaseError {
        match self.swapped_text_hint(expected, css, exact).await {
            Some(hint) => SeleniumBaseError::assertion_failed(format!("{message}; {hint}")),
            None => SeleniumBaseError::assertion_failed(message),
        }
    }

    /// Says that a text assertion was called with its arguments the wrong way
    /// round, if it was: `expected` selects an element whose text is `css`.
    /// Looked at only after an assertion failed, so a passing one costs
    /// nothing.
    async fn swapped_text_hint(
        &self,
        expected: &str,
        css: &Selector,
        exact: bool,
    ) -> Option<String> {
        let selector = shadow_find::checked(expected).ok()?;
        let shown = self.session.find(selector).await.ok()?.text().await.ok()?;
        let fits = if exact {
            shown.trim() == css.as_str().trim()
        } else {
            shown.contains(css.as_str())
        };
        fits.then(|| {
            format!(
                "the arguments look swapped: the order is (text, selector), as in Python, \
                 and '{expected}' selects an element whose text is '{css}'"
            )
        })
    }

    /// How long a message stays on the page: `requested`, else the run's
    /// message duration ([`RunSettings::message_duration`]); cut to 0.75 s where
    /// nobody watches (see [`nobody_watches`](Self::nobody_watches)).
    fn message_time(&self, requested: Option<Duration>) -> Duration {
        match (requested, self.nobody_watches()) {
            (None, false) => self.run_settings.message_duration(),
            (None, true) => self.run_settings.message_duration_headless(),
            (Some(duration), false) => duration,
            (Some(duration), true) => duration.min(HEADLESS_MESSAGE_CAP),
        }
    }

    /// Makes the case behave as if somebody watches the browser even when it
    /// is headless or on a virtual display, so a test can run the dialogs that
    /// wait for a person ([`jqc_button_input`](Self::jqc_button_input)
    /// and the others) in a browser nobody sits at. A test script then plays
    /// the person.
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn somebody_watching(mut self) -> Self {
        self.somebody_watching = true;
        self
    }

    /// Whether nobody watches the browser: it is headless (`--headless` or
    /// `--headless2`) or runs on a virtual display (`--xvfb`), as Python tests
    /// `self.headless or self.xvfb`.
    ///
    /// Where nobody watches, the helpers that wait for a person skip the wait or
    /// shorten it: a message stays at most 0.75 s, the highlight loops are
    /// halved, and the dialogs and tours that need an answer do not open.
    pub(crate) fn nobody_watches(&self) -> bool {
        #[cfg(any(test, feature = "test-util"))]
        if self.somebody_watching {
            return false;
        }
        self.config.browser.headless || self.config.browser.virtual_display.is_some()
    }

    /// Captures a screenshot and writes it to `path`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Screenshot`], [`ErrorKind::Io`], or the driver error
    /// if capturing or writing the screenshot fails.
    pub async fn save_screenshot_to_path<P: AsRef<Path>>(
        &self,
        path: P,
    ) -> Result<(), SeleniumBaseError> {
        self.session.screenshot(path.as_ref()).await
    }

    /// Returns the current screenshot as PNG bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Screenshot`] or the driver error if capturing the
    /// screenshot fails.
    pub async fn screenshot_as_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.session.screenshot_as_png().await
    }

    /// Saves the current page source to `path`.
    async fn save_page_source_to_path<P: AsRef<Path>>(
        &self,
        path: P,
    ) -> Result<(), SeleniumBaseError> {
        let html = self.page_source().await?;
        std::fs::write(path.as_ref(), html).map_err(|e| {
            SeleniumBaseError::invalid_config(format!(
                "failed to write page source '{}': {e}",
                path.as_ref().display()
            ))
        })?;
        Ok(())
    }

    /// Saves a screenshot in the log folder of the running test and returns its path.
    ///
    /// Corresponds to Python's `save_screenshot_to_logs`. The folder is
    /// `latest_logs/<test id>` while a test run records the test (the `sb`
    /// fixture, the Gherkin harness and the `Plugins` runner do), found by
    /// [`test_id`](Self::test_id) when another thread records it, and
    /// `latest_logs` without a recorder. The file is `screenshot.png`, or the
    /// first of `screenshot_1.png`, `screenshot_2.png` and so on that is free.
    ///
    /// # Errors
    ///
    /// Returns an error if the folder cannot be made or the screenshot cannot
    /// be taken or written.
    pub async fn save_screenshot_to_logs(&self) -> Result<PathBuf, SeleniumBaseError> {
        let dir = self.test_logs_dir()?;
        let path = artifact_path(&dir, "screenshot", "png");
        self.save_screenshot_to_path(&path).await?;
        Ok(path)
    }

    /// Saves the page source in the log folder of the running test and returns its path.
    ///
    /// The folder is the one [`save_screenshot_to_logs`](Self::save_screenshot_to_logs)
    /// writes to. The file is `page_source.html`, or the first of
    /// `page_source_1.html`, `page_source_2.html` and so on that is free.
    ///
    /// # Errors
    ///
    /// Returns an error if the folder cannot be made or the source cannot be
    /// read or written.
    pub async fn save_page_source_to_logs(&self) -> Result<PathBuf, SeleniumBaseError> {
        let dir = self.test_logs_dir()?;
        let path = artifact_path(&dir, "page_source", "html");
        self.save_page_source_to_path(&path).await?;
        Ok(path)
    }

    /// The folder of the files this case saves "to the logs": that of the test
    /// it runs, as Python's `log_path/<test id>` is.
    ///
    /// It is `latest_logs/<test id>` while a test run records the test, found
    /// on the calling thread or, for a test recorded on another thread (a
    /// Gherkin scenario), by [`test_id`](Self::test_id); without a recorder it
    /// is `latest_logs` itself. See
    /// [`ensure_test_logs_dir_for`](crate::artifacts::ensure_test_logs_dir_for).
    pub(crate) fn test_logs_dir(&self) -> Result<PathBuf, SeleniumBaseError> {
        crate::artifacts::ensure_test_logs_dir_for(&self.test_id())
    }

    /// Executes the `recorded_actions` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] if the internal recorder mutex is
    /// poisoned.
    pub fn recorded_actions(&self) -> Result<Vec<RecordedAction>, SeleniumBaseError> {
        let recorder = self
            .recorder
            .lock()
            .map_err(|_| SeleniumBaseError::unsupported("recorder mutex poisoned".to_owned()))?;
        Ok(recorder.actions.clone())
    }

    /// Starts a new recording window.
    ///
    /// Actions performed after this call are captured by
    /// [`stop_recording`](Self::stop_recording). Calling it again resets the
    /// window to the current point in the action log.
    ///
    /// ```no_run
    /// # use seleniumbase_rs::{BaseCase, BrowserConfig};
    /// # async fn demo() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut sb = BaseCase::new(BrowserConfig::default()).await?;
    /// sb.start_recording();
    /// sb.open("https://seleniumbase.io/demo_page").await?;
    /// let actions = sb.stop_recording()?;
    /// assert_eq!(actions.len(), 1);
    /// # Ok(())
    /// # }
    /// ```
    pub fn start_recording(&mut self) {
        let start = self
            .recorder
            .lock()
            .map(|recorder| recorder.actions.len())
            .unwrap_or(0);
        self.recording_start = Some(start);
    }

    /// Returns `true` when [`start_recording`](Self::start_recording) is active.
    pub fn is_recording(&self) -> bool {
        self.recording_start.is_some()
    }

    /// Returns the actions captured since [`start_recording`](Self::start_recording).
    ///
    /// When recording was never started, every recorded action is returned.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] if the internal recorder mutex is
    /// poisoned.
    pub fn stop_recording(&self) -> Result<Vec<RecordedAction>, SeleniumBaseError> {
        let actions = self.recorded_actions()?;
        let start = self.recording_start.unwrap_or(0).min(actions.len());
        Ok(actions[start..].to_vec())
    }

    /// Returns the current recording window as a [`RecorderSession`], ready to
    /// be serialized to JSON/YAML or replayed.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] if the internal recorder mutex is
    /// poisoned.
    pub fn recorder_session(&self) -> Result<RecorderSession, SeleniumBaseError> {
        Ok(RecorderSession::from_actions(self.stop_recording()?))
    }

    /// Replays a list of recorded actions against this test case.
    ///
    /// # Errors
    ///
    /// Returns any error produced by the replayed browser actions, or
    /// [`ErrorKind::Unsupported`] if a recorded command is not supported for
    /// replay.
    pub async fn replay_actions(
        &mut self,
        actions: &[RecordedAction],
    ) -> Result<crate::api::recorder::ReplayReport, SeleniumBaseError> {
        RecorderSession::replay(self, actions).await
    }

    /// Executes the `export_recording_as_rust` action: the recording as a
    /// standalone Rust program that calls `BaseCase`. When
    /// [`rec_sb_cdp`](Self::rec_sb_cdp) is on (`--rec-sb-cdp`) the program
    /// calls the pure CDP engine instead, as
    /// [`export_recording_as_cdp_rust`](Self::export_recording_as_cdp_rust)
    /// writes it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Unsupported`] if the internal recorder mutex is
    /// poisoned (or the errors of
    /// [`export_recording_as_cdp_rust`](Self::export_recording_as_cdp_rust) when
    /// CDP export mode is enabled).
    pub fn export_recording_as_rust(&self) -> Result<String, SeleniumBaseError> {
        if self.rec_sb_cdp() {
            return self.export_recording_as_cdp_rust();
        }
        let recorder = self
            .recorder
            .lock()
            .map_err(|_| SeleniumBaseError::unsupported("recorder mutex poisoned".to_owned()))?;
        Ok(recorder.to_rust_script())
    }

    /// Saves the recording as `recording.json` and `recording.rs` (or the first
    /// free `recording_1.json` and so on) in the log folder of the running test,
    /// and returns both paths.
    ///
    /// The folder is the one [`save_screenshot_to_logs`](Self::save_screenshot_to_logs)
    /// writes to; the `.rs` file is [`export_recording_as_rust`](Self::export_recording_as_rust).
    ///
    /// # Errors
    ///
    /// Returns an error if the folder cannot be made or a file cannot be written.
    pub fn save_recording_to_logs(&self) -> Result<(PathBuf, PathBuf), SeleniumBaseError> {
        let dir = self.test_logs_dir()?;
        let json_path = artifact_path(&dir, "recording", "json");
        let rust_path = artifact_path(&dir, "recording", "rs");

        let actions = self.recorded_actions()?;
        let json_data = serde_json::to_string_pretty(&actions).map_err(|e| {
            SeleniumBaseError::invalid_config(format!("failed to serialize recording json: {e}"))
        })?;
        std::fs::write(&json_path, json_data).map_err(|e| {
            SeleniumBaseError::invalid_config(format!("failed to write recording json: {e}"))
        })?;

        let rust_script = self.export_recording_as_rust()?;
        std::fs::write(&rust_path, rust_script).map_err(|e| {
            SeleniumBaseError::invalid_config(format!("failed to write recording rust file: {e}"))
        })?;

        Ok((json_path, rust_path))
    }

    /// Pauses execution for `seconds`.
    ///
    /// With [`RunSettingsBuilder::record_sleep`](crate::RunSettingsBuilder::record_sleep) on, the pause goes into the
    /// recording as a `sleep` action.
    pub async fn sleep(&self, seconds: f64) {
        if self.run_settings.record_sleep() {
            self.record("sleep", None, Some(&seconds.to_string()));
        }
        let millis = if seconds <= 0.0 {
            0_u64
        } else {
            (seconds * 1000.0) as u64
        };
        tokio::time::sleep(Duration::from_millis(millis)).await;
    }

    /// Executes the `execute_async_script` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver/CDP error when evaluating `script`.
    pub async fn execute_async_script(&self, script: &str) -> Result<Value, SeleniumBaseError> {
        self.session.execute_async_script(script).await
    }

    /// Maximizes the browser window.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when maximizing the window.
    pub async fn maximize_window(&self) -> Result<(), SeleniumBaseError> {
        self.record("maximize_window", None, None);
        self.session.maximize_window().await?;
        self.demo_pause(PauseKind::Short).await;
        Ok(())
    }

    /// Resizes the browser window to `width` x `height`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when resizing the window.
    pub async fn set_window_size(&self, width: u32, height: u32) -> Result<(), SeleniumBaseError> {
        self.record(
            "set_window_size",
            Some(&format!("{},{}", width, height)),
            None,
        );
        self.session.set_window_size(width, height).await?;
        self.demo_pause(PauseKind::Short).await;
        Ok(())
    }

    /// Executes the `window_size` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when querying the window size.
    pub async fn window_size(&self) -> Result<(u32, u32), SeleniumBaseError> {
        self.session.window_size().await
    }

    /// Waits for a window and switches to it. Corresponds to Python's `switch_to_window`.
    ///
    /// `window` is a window handle, or the position of the window among the open ones:
    /// `0` is the first tab, `1` the second and `-1` the newest (see [`WindowRef`]). The
    /// call waits for the window for the case's timeout, or for
    /// [`timeout`](SwitchToWindow::timeout), as Python's `timeout` does.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if no such window is open in time.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # async fn demo(sb: &mut seleniumbase_rs::BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// sb.open_new_window().await?;
    /// sb.switch_to_window(0).await?;                  // back to the first tab
    /// sb.switch_to_window(-1).await?;                 // the newest tab
    /// let handles = sb.all_window_handles().await?;
    /// sb.switch_to_window(&handles[0]).await?;        // a handle
    /// # Ok(())
    /// # }
    /// ```
    pub fn switch_to_window(&self, window: impl Into<WindowRef>) -> SwitchToWindow<'_> {
        SwitchToWindow::new(self, window.into())
    }

    /// Double-clicks the element selected by `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element is not clickable in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed or Escape
    /// skipped the run, or the driver error when double-clicking.
    pub async fn double_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.double_click_inner(&selector.into()).await
    }

    async fn double_click_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.await_ready(css, Ready::Clickable).await?;
        self.record_selector("double_click", css, None);
        self.demo_highlight(css).await?;
        let before = self.demo_page_before().await;
        self.session.double_click(selector).await?;
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Right-clicks the element selected by `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element is not clickable in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed or Escape
    /// skipped the run, or the driver error when right-clicking.
    pub async fn context_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.context_click_inner(&selector.into()).await
    }

    async fn context_click_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.await_ready(css, Ready::Clickable).await?;
        self.record_selector("context_click", css, None);
        self.demo_highlight(css).await?;
        let before = self.demo_page_before().await;
        self.session.context_click(selector).await?;
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Executes the `is_enabled` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::ElementNotFound`] if no element matches, or the driver error
    /// when querying the enabled state.
    pub async fn is_enabled(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_enabled_inner(&selector.into()).await
    }

    async fn is_enabled_inner(&mut self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.session.is_enabled(selector).await
    }

    /// Whether the option, checkbox or radio button `css` selects is selected,
    /// as Python's `is_selected` says. It takes `&self`, so it can sit inside
    /// another call on the case, as in Python's `self.assert_true(self.is_selected(..))`.
    ///
    /// # Errors
    ///
    /// Returns an error if the element is missing.
    pub async fn is_selected(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_selected_inner(&selector.into()).await
    }

    async fn is_selected_inner(&self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.session.is_selected(selector).await
    }

    /// Executes the `is_displayed` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::ElementNotFound`] if no element matches, or the driver error
    /// when querying visibility.
    pub async fn is_displayed(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_displayed_inner(&selector.into()).await
    }

    async fn is_displayed_inner(&mut self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.session.is_displayed(selector).await
    }

    /// Executes the `accept_alert` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error if no alert is present or accepting it fails.
    pub async fn accept_alert(&self) -> Result<(), SeleniumBaseError> {
        self.record("accept_alert", None, None);
        self.session.switch_to_alert_accept().await
    }

    /// Executes the `dismiss_alert` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error if no alert is present or dismissing it fails.
    pub async fn dismiss_alert(&self) -> Result<(), SeleniumBaseError> {
        self.record("dismiss_alert", None, None);
        self.session.switch_to_alert_dismiss().await
    }

    /// Executes the `alert_text` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error if no alert is present or reading its text fails.
    pub async fn alert_text(&self) -> Result<String, SeleniumBaseError> {
        self.session.alert_text().await
    }

    /// Executes the `type_alert_text` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error if no prompt alert is present or sending keys fails.
    pub async fn type_alert_text(&self, text: &str) -> Result<(), SeleniumBaseError> {
        self.record("type_alert_text", Some(text), None);
        self.session.type_alert_text(text).await
    }

    /// Executes the `set_local_storage_item` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn set_local_storage_item(
        &self,
        key: &str,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        let script = format!(
            "window.localStorage.setItem({}, {});",
            quote(key),
            quote(value)
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Executes the `local_storage_item` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn local_storage_item(&self, key: &str) -> Result<Value, SeleniumBaseError> {
        let script = format!("return window.localStorage.getItem({});", quote(key));
        self.execute_script(&script).await
    }

    /// Executes the `remove_local_storage_item` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn remove_local_storage_item(&self, key: &str) -> Result<(), SeleniumBaseError> {
        let script = format!("window.localStorage.removeItem({});", quote(key));
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Executes the `clear_local_storage` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn clear_local_storage(&self) -> Result<(), SeleniumBaseError> {
        self.execute_script("window.localStorage.clear();").await?;
        Ok(())
    }

    /// Executes the `scroll_to_bottom` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn scroll_to_bottom(&self) -> Result<(), SeleniumBaseError> {
        self.record("scroll_to_bottom", None, None);
        self.execute_script("window.scrollTo(0, document.body.scrollHeight);")
            .await?;
        Ok(())
    }

    /// Executes the `scroll_to_top` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn scroll_to_top(&self) -> Result<(), SeleniumBaseError> {
        self.record("scroll_to_top", None, None);
        self.execute_script("window.scrollTo(0, 0);").await?;
        Ok(())
    }

    /// Executes the `scroll_to` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn scroll_to(&self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        self.scroll_to_inner(&selector.into()).await
    }

    async fn scroll_to_inner(&self, css: &Selector) -> Result<(), SeleniumBaseError> {
        self.record_selector("scroll_to", css, None);
        let script = format!(
            "document.querySelector({}).scrollIntoView();",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Asserts that the element at `selector` is displayed. The same as
    /// [`assert_element`](Self::assert_element), as in Python.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`assert_element`](Self::assert_element).
    pub async fn assert_element_visible(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.assert_element(css).await
    }

    /// Asserts that the element `selector` is not visible, waiting up to the default
    /// timeout for it to become hidden.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the element remains visible
    /// after the default timeout, [`ErrorKind::InvalidSelector`] if `selector`
    /// is invalid, or [`ErrorKind::TestLifecycle`] if the test time limit has
    /// elapsed.
    pub async fn assert_element_not_visible(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_element_not_visible_inner(&selector.into())
            .await
    }

    async fn assert_element_not_visible_inner(
        &mut self,
        css: &Selector,
    ) -> Result<(), SeleniumBaseError> {
        let timeout = self.default_wait_secs();
        match self.wait_for_element_not_visible(css, timeout).await {
            Err(error) if matches!(error.kind(), ErrorKind::WaitTimeout(_)) => {
                Err(SeleniumBaseError::assertion_failed(format!(
                    "expected element '{css}' to not be visible after {timeout}s"
                )))
            }
            other => other,
        }
    }

    /// Clicks `css` if it is displayed now, and does nothing if it is not, as
    /// Python's `click_if_visible(selector)` does with its default
    /// `timeout=0`. To give an element time to show up, see
    /// [`click_if_visible_with_timeout`](Self::click_if_visible_with_timeout).
    ///
    /// # Errors
    ///
    /// Returns the errors of
    /// [`click_if_visible_with_timeout`](Self::click_if_visible_with_timeout).
    pub async fn click_if_visible(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.click_if_visible_with_timeout(css, Duration::ZERO)
            .await
    }

    /// Clicks `css` if it is displayed, waiting up to `timeout` for it to show
    /// up; if it does not, nothing is clicked and the call succeeds. This is
    /// Python's `click_if_visible(selector, timeout=...)`: once the element has
    /// appeared it waits 0.2 s and looks again before it clicks.
    ///
    /// # Errors
    ///
    /// Returns the error of the click itself. An element that cannot be looked
    /// up (a selector the browser rejects) is one that is not displayed.
    pub async fn click_if_visible_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.click_if_visible_with_timeout_inner(&selector.into(), timeout)
            .await
    }

    async fn click_if_visible_with_timeout_inner(
        &mut self,
        css: &Selector,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        if self.is_displayed(css).await.unwrap_or(false) {
            return self.click(css).await;
        }
        let deadline = std::time::Instant::now() + timeout;
        while std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if self.is_displayed(css).await.unwrap_or(false) {
                tokio::time::sleep(Duration::from_millis(200)).await;
                if self.is_displayed(css).await.unwrap_or(false) {
                    self.click(css).await?;
                }
                break;
            }
        }
        Ok(())
    }

    /// Waits up to `timeout` seconds for `css` to become clickable.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element is not clickable within
    /// `timeout_secs`, or the underlying driver error.
    pub async fn wait_for_element_clickable(
        &mut self,
        selector: impl Into<Selector>,
        timeout_secs: u64,
    ) -> Result<(), SeleniumBaseError> {
        self.wait_for_element_clickable_inner(&selector.into(), timeout_secs)
            .await
    }

    async fn wait_for_element_clickable_inner(
        &mut self,
        css: &Selector,
        timeout_secs: u64,
    ) -> Result<(), SeleniumBaseError> {
        self.record_selector("wait_for_element_clickable", css, None);
        let selector = shadow_find::checked(css)?;
        self.session
            .wait_for_element_clickable(selector, timeout_secs)
            .await?;
        Ok(())
    }

    /// Adds a cookie, as Python's `add_cookie(cookie_dict, expiry=False)` does.
    /// A cookie that [`cookies`](Self::cookies) returned goes in with its expiry
    /// dropped, so it lasts for the browser session, unless [`CookieExpiry::Saved`] is given.
    /// The W3C cookie object of Python reads as a [`Cookie`] with
    /// `seleniumbase_rs::json::from_value`. The keyword is [`AddCookie::expiry`]; see
    /// [`AddCookie`] for what the call does to the cookie before it goes in.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::api::base_case::BaseCase;
    /// # async fn demo(sb: &BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// let cookie = seleniumbase_rs::Cookie::new("session", "abc123").http_only(true);
    /// sb.add_cookie(&cookie).await?;
    /// sb.add_cookie(&cookie).expiry(true).await?; // expires in a day
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if the cookie has a domain and the page's
    /// address cannot be read to move it to, and the browser's error if it
    /// refuses the cookie.
    pub fn add_cookie<'a>(&'a self, cookie: &'a Cookie) -> AddCookie<'a> {
        AddCookie::new(self, cookie)
    }

    /// The work of [`add_cookie`](Self::add_cookie).
    pub(crate) async fn run_add_cookie(
        &self,
        cookie: &Cookie,
        expiry: CookieExpiry,
    ) -> Result<(), SeleniumBaseError> {
        let mut cookie = cookie.clone();
        // Only a cookie with a domain needs to know which page it is added from.
        let origin = if cookie.domain.is_empty() {
            String::new()
        } else {
            let url = self.session.current_url().await?;
            origin_of_url(url.as_str())?
        };
        prepare_cookie(&mut cookie, &origin, expiry, unix_seconds());
        self.record("add_cookie", Some(&cookie.name), Some(&cookie.value));
        self.session.add_cookie(&cookie).await
    }

    /// The cookie of the current page called `name`, or `None` when the page has no such
    /// cookie, as Python's `get_cookie` answers.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use seleniumbase_rs::BaseCase;
    /// # async fn demo(sb: &BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// if let Some(session) = sb.cookie("session").await? {
    ///     println!("{}", session.value);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns the driver's error for any failure other than a missing cookie.
    pub async fn cookie(&self, name: &str) -> Result<Option<Cookie>, SeleniumBaseError> {
        self.session.cookie(name).await
    }

    /// Executes the `delete_cookie` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when deleting the cookie.
    pub async fn delete_cookie(&self, name: &str) -> Result<(), SeleniumBaseError> {
        self.record("delete_cookie", Some(name), None);
        self.session.delete_cookie(name).await
    }

    /// Clicks the element selected by `css` with JavaScript, which also reaches
    /// an element that is hidden or that another element covers, as Python's
    /// `js_click` does.
    ///
    /// `css` is any selector this crate reads: CSS, `:contains()`, XPath, link
    /// text. The element is waited for up to the default timeout
    /// ([`set_timeout`](Self::set_timeout)), but not for it to be displayed.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if no element matches in time.
    pub async fn js_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.js_click_inner(&selector.into()).await
    }

    async fn js_click_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        self.record_selector("js_click", css, None);
        let selector = shadow_find::checked(css)?;
        self.await_ready(css, Ready::Present).await?;
        self.demo_highlight(css).await?;
        let element = self.session.find(selector).await?;
        self.session.js_click_element(&element).await?;
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Executes the `js_type` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script) (for
    /// instance if no element matches `selector`).
    pub async fn js_type(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.js_type_inner(&selector.into(), text).await
    }

    async fn js_type_inner(&mut self, css: &Selector, text: &str) -> Result<(), SeleniumBaseError> {
        self.record_selector("js_type", css, Some(text));
        let script = format!(
            "document.querySelector({}).value = {};",
            quote(css.as_str()),
            quote(text)
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Executes the `set_attribute` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script) (for
    /// instance if no element matches `selector`).
    pub async fn set_attribute(
        &mut self,
        selector: impl Into<Selector>,
        attribute: &str,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.set_attribute_inner(&selector.into(), attribute, value)
            .await
    }

    async fn set_attribute_inner(
        &mut self,
        css: &Selector,
        attribute: &str,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.record_selector(
            "set_attribute",
            css,
            Some(&format!("{}={}", attribute, value)),
        );
        let script = format!(
            "document.querySelector({}).setAttribute({}, {});",
            quote(css.as_str()),
            quote(attribute),
            quote(value)
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Executes the `remove_attribute` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script) (for
    /// instance if no element matches `selector`).
    pub async fn remove_attribute(
        &mut self,
        selector: impl Into<Selector>,
        attribute: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.remove_attribute_inner(&selector.into(), attribute)
            .await
    }

    async fn remove_attribute_inner(
        &mut self,
        css: &Selector,
        attribute: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.record_selector("remove_attribute", css, Some(attribute));
        let script = format!(
            "document.querySelector({}).removeAttribute({});",
            quote(css.as_str()),
            quote(attribute)
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Executes the `choose_file` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the file input is not found within 10
    /// seconds, [`ErrorKind::AssertionFailed`] if `file_path` cannot be
    /// canonicalized, or the driver error when sending the file path.
    pub async fn choose_file(
        &mut self,
        selector: impl Into<Selector>,
        file_path: impl AsRef<Path>,
    ) -> Result<(), SeleniumBaseError> {
        self.choose_file_inner(&selector.into(), file_path.as_ref())
            .await
    }

    async fn choose_file_inner(
        &mut self,
        css: &Selector,
        path: &Path,
    ) -> Result<(), SeleniumBaseError> {
        self.record_selector("choose_file", css, Some(&path.to_string_lossy()));
        let selector = shadow_find::checked(css)?;
        let element = self.session.wait_for_element(selector, 10).await?;

        let abs_path = std::fs::canonicalize(path)
            .map_err(|e| SeleniumBaseError::assertion_failed(format!("File not found: {}", e)))?;

        // For choose_file, we use send_keys with the absolute file path on an <input type="file">
        let before = self.demo_page_before().await;
        element
            .send_keys(abs_path.to_string_lossy().as_ref())
            .await?;
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Executes the `delete_all_cookies` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when deleting cookies.
    pub async fn delete_all_cookies(&mut self) -> Result<(), SeleniumBaseError> {
        self.record("delete_all_cookies", None, None);
        self.session.delete_all_cookies().await
    }

    /// Executes the `switch_to_new_window` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when opening or switching to a new window.
    pub async fn switch_to_new_window(&mut self) -> Result<(), SeleniumBaseError> {
        self.record("switch_to_new_window", None, None);
        self.session.switch_to_new_window().await
    }

    /// Returns the first element matching `css` as an [`Element`], waiting up to 10 seconds for it.
    ///
    /// The `Element` is the node the browser found at that moment: it does not wait and goes
    /// stale when the page replaces the node (see [`Element`]). A `host::shadow inner` selector
    /// finds the element inside the shadow root. For a `thirtyfour` call that `Element` has no
    /// method for, see [`Element::as_webdriver_element`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if no element appears within 10 seconds, or
    /// the underlying driver error.
    pub async fn find_element(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<Element, SeleniumBaseError> {
        self.find_element_inner(&selector.into()).await
    }

    async fn find_element_inner(&mut self, css: &Selector) -> Result<Element, SeleniumBaseError> {
        self.record_selector("find_element", css, None);
        self.session.wait_for_element(css, 10).await
    }

    /// Returns all elements matching `css`, as [`Element`]s, possibly none.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid, or the
    /// underlying driver error.
    pub async fn find_elements(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<Vec<Element>, SeleniumBaseError> {
        self.find_elements_inner(&selector.into()).await
    }

    async fn find_elements_inner(
        &mut self,
        css: &Selector,
    ) -> Result<Vec<Element>, SeleniumBaseError> {
        self.record_selector("find_elements", css, None);
        self.session.find_elements(css).await
    }

    /// Executes the `slow_click` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element is not clickable within 10
    /// seconds, or the driver error when hovering or clicking.
    pub async fn slow_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.slow_click_inner(&selector.into()).await
    }

    async fn slow_click_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        self.record_selector("slow_click", css, None);
        let selector = shadow_find::checked(css)?;
        let element = self
            .session
            .wait_for_element_clickable(selector, 10)
            .await?;
        self.hover(css).await?;
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        element.click().await?;
        Ok(())
    }

    /// Closes the browser and ends the session.
    ///
    /// With [`SessionSettings::reuse`](crate::browser::options::SessionSettings::reuse) on, the browser is given back,
    /// open, for the next test instead (see [`crate::browser::reuse`]).
    ///
    /// Every browser the case opened is closed, those that
    /// [`new_driver`](Self::new_driver) added too. The first error is returned
    /// after all of them have been tried.
    ///
    /// # Errors
    ///
    /// Returns the first error encountered while closing the active session or
    /// any parked driver.
    #[instrument(skip(self))]
    pub async fn quit(&mut self) -> Result<(), SeleniumBaseError> {
        info!("quitting BaseCase");
        self.finish_recording_at_quit().await;

        let mut result = self.session.quit().await;

        for mut parked in self.drivers.take_all_parked() {
            if let Err(error) = parked.quit().await {
                result = result.and(Err(error));
            }
        }
        result
    }

    /// The WebDriver session id of the active browser (Python's
    /// `self.driver.session_id`), or `None` without a session. Tests that
    /// reuse a browser see the same id.
    #[must_use]
    pub fn session_id(&self) -> Option<String> {
        self.session.session_id()
    }

    /// Returns the WebDriver BiDi handle for bidirectional browser interaction (W3C BiDi).
    ///
    /// Requires WebDriver BiDi to be enabled in session capabilities (e.g. `config.session.bidi = true` or `webSocketUrl: true`).
    ///
    /// # Errors
    ///
    /// Returns [`SeleniumBaseError`] if no driver session is active or the BiDi connection fails.
    pub async fn bidi(&self) -> Result<thirtyfour::bidi::BiDi, SeleniumBaseError> {
        self.session.bidi().await
    }

    /// Records a command that acts on `selector`, in the text the user wrote
    /// (`Display`), so a `p:contains("x")` selector is recorded as written.
    pub(crate) fn record_selector(&self, name: &str, selector: &Selector, value: Option<&str>) {
        self.record(name, Some(&selector.to_string()), value);
    }

    fn record(&self, name: &str, target: Option<&str>, value: Option<&str>) {
        if let Ok(mut recorder) = self.recorder.lock() {
            recorder.record(RecordedCommand::from_parts(name, target, value));
        }
    }

    /// Appends `text` to the element selected by `css`, waiting for it to be
    /// displayed first, as Python's `add_text` does. Unlike
    /// [`type_text`](Self::type_text) it does not clear the field.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid,
    /// [`ErrorKind::WaitTimeout`] if the element does not become visible in time,
    /// [`ErrorKind::TestLifecycle`] if the test time limit elapsed or Escape
    /// skipped the run, or the driver error when sending keys.
    pub async fn add_text(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.add_text_inner(&selector.into(), text).await
    }

    async fn add_text_inner(
        &mut self,
        css: &Selector,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.await_ready(css, Ready::Visible).await?;
        self.record_selector("add_text", css, Some(text));
        self.demo_highlight(css).await?;
        let before = self.demo_page_before().await;
        let elem = self.session.find(selector).await?;
        elem.send_keys(text).await?;
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Appends `text` to the element selected by `css`. The same as
    /// [`add_text`](Self::add_text), as in Python, where `send_keys` is its
    /// alias.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`add_text`](Self::add_text).
    pub async fn send_keys(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.add_text_inner(&selector.into(), text).await
    }

    /// Executes the `value` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`property`](Self::property) or
    /// [`attribute`](Self::attribute).
    pub async fn value(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<String, SeleniumBaseError> {
        self.value_inner(&selector.into()).await
    }

    async fn value_inner(&mut self, css: &Selector) -> Result<String, SeleniumBaseError> {
        // The live `value` property reflects typed input; the HTML `value`
        // attribute only reflects the initial markup.
        if let Some(value) = self.property(css, "value").await? {
            return Ok(value);
        }
        Ok(self.attribute(css, "value").await?.unwrap_or_default())
    }

    /// Executes the `click_visible_elements` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `selector` is invalid, or the
    /// driver error when querying elements or clicking a visible match.
    pub async fn click_visible_elements(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.click_visible_elements_inner(&selector.into()).await
    }

    async fn click_visible_elements_inner(
        &mut self,
        css: &Selector,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let elems = self.session.find_all(selector).await?;
        for elem in elems {
            if elem.is_visible().await.unwrap_or(false) {
                elem.click().await?;
            }
        }
        Ok(())
    }

    /// Executes the `wait_for_and_accept_alert` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if no alert appears within `timeout`
    /// seconds, or the driver error when accepting the alert.
    pub async fn wait_for_and_accept_alert(&self, timeout: u64) -> Result<(), SeleniumBaseError> {
        let start = std::time::Instant::now();
        let timeout_dur = Duration::from_secs(timeout);
        loop {
            if start.elapsed() > timeout_dur {
                return Err(SeleniumBaseError::wait_timeout(
                    format!("Alert not present after {} seconds", timeout),
                    None,
                ));
            }
            if self.session.alert_text().await.is_ok() {
                self.session.switch_to_alert_accept().await?;
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Executes the `wait_for_and_dismiss_alert` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if no alert appears within `timeout`
    /// seconds, or the driver error when dismissing the alert.
    pub async fn wait_for_and_dismiss_alert(&self, timeout: u64) -> Result<(), SeleniumBaseError> {
        let start = std::time::Instant::now();
        let timeout_dur = Duration::from_secs(timeout);
        loop {
            if start.elapsed() > timeout_dur {
                return Err(SeleniumBaseError::wait_timeout(
                    format!("Alert not present after {} seconds", timeout),
                    None,
                ));
            }
            if self.session.alert_text().await.is_ok() {
                self.session.switch_to_alert_dismiss().await?;
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Executes the `is_link_text_visible` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if building the link-text selector
    /// fails.
    pub async fn is_link_text_visible(&self, link_text: &str) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(Selector::link_text(link_text))?;
        match self.session.find(selector).await {
            Ok(elem) => Ok(elem.is_visible().await.unwrap_or(false)),
            Err(_) => Ok(false),
        }
    }

    /// Executes the `is_partial_link_text_visible` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if building the partial-link-text
    /// selector fails.
    pub async fn is_partial_link_text_visible(
        &self,
        partial_link_text: &str,
    ) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(Selector::partial_link_text(partial_link_text))?;
        match self.session.find(selector).await {
            Ok(elem) => Ok(elem.is_visible().await.unwrap_or(false)),
            Err(_) => Ok(false),
        }
    }

    /// Executes the `assert_link_text` action, waiting up to the default timeout.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if a link with `link_text` is not
    /// visible before the default timeout expires, [`ErrorKind::TestLifecycle`]
    /// if skipped via Escape, or the underlying driver error.
    pub async fn assert_link_text(&self, link_text: &str) -> Result<(), SeleniumBaseError> {
        let selector = Selector::link_text(link_text);
        self.wait_for_element_visible(&selector, self.default_wait_secs())
            .await?;
        let message = demo::braced_message("ASSERT LINK TEXT", link_text);
        self.demo_assert_success(&message, Some(&selector)).await;
        Ok(())
    }

    /// Executes the `click_partial_link_text` action.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`] if no matching link is found, or
    /// the driver error when clicking.
    pub async fn click_partial_link_text(
        &mut self,
        partial_link_text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(Selector::partial_link_text(partial_link_text))?;
        self.record("click_partial_link_text", Some(partial_link_text), None);
        let before = self.demo_page_before().await;
        self.session.find(selector).await?.click().await?;
        self.demo_pause_after(before).await;
        Ok(())
    }

    /// Executes the `smooth_scroll_to` action.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn smooth_scroll_to(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.smooth_scroll_to_inner(&selector.into()).await
    }

    async fn smooth_scroll_to_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let script = format!(
            "document.querySelector({}).scrollIntoView({{behavior: 'smooth', block: 'center'}});",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        tokio::time::sleep(Duration::from_millis(800)).await;
        Ok(())
    }

    /// Executes the `uc_click` action (alias for human_click, often used in UC mode stealth).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`human_click`](Self::human_click).
    pub async fn uc_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let sel = selector.into();
        self.human_click(sel.as_str()).await
    }

    /// Executes the `uc_type` action (alias for human_type, often used in UC mode stealth).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`human_type`](Self::human_type).
    pub async fn uc_type(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let sel = selector.into();
        self.human_type(sel.as_str(), text).await
    }

    /// Opens `url` in UC mode after reconnecting the session.
    ///
    /// Reconnecting can help evade detection schemes that fingerprint the
    /// WebDriver session state across navigations.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`reconnect`](Self::reconnect) or
    /// [`open`](Self::open).
    pub async fn uc_open_with_reconnect(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.reconnect().await?;
        self.open(url).await?;
        Ok(())
    }

    /// Opens `url` in UC mode after a brief disconnect/reconnect cycle.
    ///
    /// This is a best-effort anti-detection helper: it quits the current
    /// WebDriver session, creates a fresh one with the same config, and then
    /// navigates to `url`.
    ///
    /// # Errors
    ///
    /// Returns the driver or browser launch error if closing or reopening the
    /// session fails, or the errors of [`open`](Self::open).
    pub async fn uc_open_with_disconnect(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        // Only the active browser is replaced; the others stay open.
        self.session.quit().await?;
        let session = BrowserSession::connect(self.config.clone()).await?;
        self.session = session;
        self.open(url).await?;
        Ok(())
    }

    // --- JS Code Execution Helpers ---

    /// Injects the active-CSS helper script into the current page.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn execute_active_css_js(&mut self) -> Result<(), SeleniumBaseError> {
        let js = crate::js_code::active_css_js::ACTIVE_CSS_JS;
        self.execute_script(js).await?;
        Ok(())
    }

    // --- Tour Helpers ---

    // --- Visual Testing ---

    /// Compares the structure of the page with the baseline saved under
    /// `name`, or saves it as the baseline when there is none (or when the run
    /// resets baselines).
    ///
    /// Corresponds to Python's `check_window`. The baseline is the folder
    /// `visual_baseline/<test>/<name>` in the working directory, where the
    /// test is the name given by [`set_test_name`](Self::set_test_name)
    /// (what [`sb_test!`](crate::sb_test) does), or else the name of the
    /// running test (the last part of the thread's name under `cargo test`,
    /// the function), as in Python: two tests of the same function name
    /// share their baselines, so give each a test name or a `name` of its
    /// own. It
    /// holds `page_url.txt`, `baseline.png` and
    /// `tags_level_1.txt` to `tags_level_3.txt`, one entry for each tag below
    /// `<body>`: the tag names (level 1), with the sorted names of its
    /// attributes (level 2), with the attribute values (level 3).
    ///
    /// The levels work as in Python. A `level` of 0 is a dry run that compares
    /// everything and logs a difference without failing. Level 1 compares the
    /// tags, level 2 the tags and attribute names and level 3 the tags and
    /// attribute values. At every level a page on another domain than the
    /// baseline's is a difference too. The screenshot is saved for a person to
    /// look at and is not compared, so a repainted pixel is no difference. The
    /// `baseline`, `check_domain` and `full_diff` arguments are not ported;
    /// [`RunSettingsBuilder::reset_visual_baseline`](crate::RunSettingsBuilder::reset_visual_baseline) sets the baseline again.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the page differs from
    /// the baseline at a `level` above 0, and
    /// [`ErrorKind::InvalidConfig`] if `level` is not 0, 1, 2 or 3,
    /// `name` is not a plain name or the baseline cannot be read or written.
    pub async fn check_window(&mut self, name: &str, level: u8) -> Result<(), SeleniumBaseError> {
        use crate::api::run_settings::{apply_check_level, check_level, check_page_structure};
        let checked = check_level(f64::from(level))?;
        let dir = check_window_folder(self.test_name.as_deref(), name)?;
        // Python waits for the page to settle before it reads it.
        let _ = self.wait_for_ready_state_complete().await;
        let url = self.current_url().await?;
        let html = self.page_source().await?;
        let png = self.screenshot_as_png().await?;
        let outcome = check_page_structure(
            &dir,
            &url,
            &html,
            &png,
            self.run_settings.reset_visual_baseline(),
            checked,
        );
        apply_check_level(outcome, f64::from(level))
    }

    /// Compares a screenshot of the page with the baseline image saved under
    /// `name` (feature `visual`), or saves it as the baseline when there is
    /// none (or when the run resets baselines).
    ///
    /// Unlike [`check_window`](Self::check_window), which compares the HTML
    /// structure, this compares pixels, by structural similarity with the
    /// default threshold; see [`crate::visual`]. The baseline is
    /// `visual_baseline/<test>/<name>.png`, and a mismatch leaves
    /// `<name>.actual.png` and `<name>.diff.png` beside it. `<test>` names the
    /// running test by its whole path, from the thread `cargo test` runs it
    /// on: the test binary (the crate or the file in `tests/`), the module
    /// path and the function, joined with `.`, such as
    /// `cart.checkout.renders`, so tests of the same name in other modules or
    /// files keep separate baselines. (`check_window` names its folder after
    /// the function alone, as Python does.)
    /// [`RunSettingsBuilder::reset_visual_baseline`](crate::RunSettingsBuilder::reset_visual_baseline) saves new baselines instead
    /// of comparing. For another folder or threshold, use a
    /// [`VisualBaseline`](crate::visual::VisualBaseline) with
    /// [`check_page`](crate::visual::VisualBaseline::check_page).
    ///
    /// # Errors
    ///
    /// [`ErrorKind::AssertionFailed`] when the page looks different
    /// from the baseline or the screenshot has another size,
    /// [`ErrorKind::InvalidConfig`] when `name` is not 1 to 80 ASCII
    /// letters, digits, `-` or `_`, and the screenshot's or the file system's
    /// error otherwise.
    #[cfg(feature = "visual")]
    pub async fn assert_visual_match(&mut self, name: &str) -> Result<(), SeleniumBaseError> {
        use crate::api::run_settings::visual_match_folder;
        use crate::visual::VisualBaseline;

        let baselines = VisualBaseline::builder()
            .dir(visual_match_folder())
            .update_baselines(self.run_settings.reset_visual_baseline())
            .build()?;
        // As check_window does, let the page settle before it is captured.
        let _ = self.wait_for_ready_state_complete().await;
        baselines.check_page(name, &*self).await.map(|_| ())
    }

    // --- MasterQA Integration ---

    /// Asks `statement` in the terminal and fails the test unless the answer is yes. For a box in
    /// the browser, see [`MasterQA`](crate::api::master_qa::MasterQA).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the prompt is rejected.
    pub async fn verify(&mut self, statement: &str) -> Result<(), SeleniumBaseError> {
        if !MasterQaSession::new("Standalone verification").verify(statement) {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Manual QA verification failed for: {statement}"
            )));
        }
        Ok(())
    }

    // --- Deferred Asserts ---

    /// Checks now that `css` is visible, and records a failure, with the
    /// page's URL, for [`process_deferred_asserts`](Self::process_deferred_asserts)
    /// to report. Waits a couple of seconds for the element, as Python does.
    /// Corresponds to Python's `deferred_assert_element`.
    ///
    /// # Errors
    ///
    /// Never fails; records any element failure for
    /// [`process_deferred_asserts`](Self::process_deferred_asserts) and returns
    /// `Result` for async API consistency.
    pub async fn deferred_assert_element(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        let mut deferred = std::mem::take(&mut self.deferred);
        deferred.check_element(self, css).await;
        self.deferred = deferred;
        Ok(())
    }

    /// Checks now that `css` contains `text`, and records a failure, with the
    /// page's URL, for [`process_deferred_asserts`](Self::process_deferred_asserts)
    /// to report. Corresponds to Python's `deferred_assert_text`.
    ///
    /// # Errors
    ///
    /// Never fails; records any text failure for
    /// [`process_deferred_asserts`](Self::process_deferred_asserts) and returns
    /// `Result` for async API consistency.
    pub async fn deferred_assert_text(
        &mut self,
        text: &str,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        let mut deferred = std::mem::take(&mut self.deferred);
        deferred.check_text(self, text, css).await;
        self.deferred = deferred;
        Ok(())
    }

    /// Fails with every deferred assertion that failed since the last call, then starts a
    /// new list (Python's `process_deferred_asserts`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if one or more deferred assertions
    /// failed.
    pub async fn process_deferred_asserts(&mut self) -> Result<(), SeleniumBaseError> {
        let mut deferred = std::mem::take(&mut self.deferred);
        let result = deferred.process(self).await;
        self.deferred = deferred;
        result
    }

    // --- Additional Python parity methods ---

    /// Clears the field `css` and types `text` into it. The same as
    /// [`type_text`](Self::type_text), as in Python, where `update_text` and
    /// `type` are one method: it waits for the element to be displayed, and a
    /// trailing newline presses Enter.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`type_text`](Self::type_text).
    pub async fn update_text(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.type_text(css, text).await
    }

    /// Focus the element matching `css`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn focus(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        self.focus_inner(&selector.into()).await
    }

    async fn focus_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let script = format!("document.querySelector({}).focus();", quote(css.as_str()));
        self.execute_script(&script).await?;
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Minimize the browser window.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when minimizing the window.
    pub async fn minimize_window(&self) -> Result<(), SeleniumBaseError> {
        self.session.minimize_window().await?;
        self.demo_pause(PauseKind::Short).await;
        Ok(())
    }

    /// Set the window rectangle directly.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or the
    /// driver error when updating the window rectangle.
    pub async fn set_window_rect(
        &self,
        x: i64,
        y: i64,
        width: u32,
        height: u32,
    ) -> Result<(), SeleniumBaseError> {
        self.session.set_window_rect(x, y, width, height).await?;
        self.demo_pause(PauseKind::Short).await;
        Ok(())
    }

    /// Reset window size to the default 1280x720.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`set_window_size`](Self::set_window_size).
    pub async fn reset_window_size(&self) -> Result<(), SeleniumBaseError> {
        self.set_window_size(1280, 720).await
    }

    /// Scroll vertically by `delta_y` pixels.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn scroll_by_y(&self, delta_y: i64) -> Result<(), SeleniumBaseError> {
        self.execute_script(&format!("window.scrollBy(0, {delta_y});"))
            .await?;
        Ok(())
    }

    /// Scrolls up by a percentage of the window's height (25 by default), as Python's
    /// `scroll_up(amount=25)` does; the keyword is [`Scroll::amount`].
    pub fn scroll_up(&self) -> Scroll<'_> {
        Scroll::new(self, true)
    }

    /// Scrolls down by a percentage of the window's height (25 by default), as Python's
    /// `scroll_down(amount=25)` does; the keyword is [`Scroll::amount`].
    pub fn scroll_down(&self) -> Scroll<'_> {
        Scroll::new(self, false)
    }

    /// The work of [`scroll_up`](Self::scroll_up) and [`scroll_down`](Self::scroll_down):
    /// scrolls by `amount` percent of the window's height.
    pub(crate) async fn run_scroll(&self, up: bool, amount: f64) -> Result<(), SeleniumBaseError> {
        if !amount.is_finite() {
            return Err(SeleniumBaseError::invalid_config(format!(
                "the scroll amount must be a number, got {amount}"
            )));
        }
        let (_, height) = self.window_size().await?;
        let pixels = scroll_distance(f64::from(height), amount, up);
        self.execute_script(&format!("window.scrollBy(0, {pixels});"))
            .await?;
        Ok(())
    }

    /// Click the element matching the given XPath.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] if `xpath` is invalid,
    /// [`ErrorKind::ElementNotFound`] if no element matches, or the driver error
    /// when clicking.
    pub async fn click_xpath(&mut self, xpath: &str) -> Result<(), SeleniumBaseError> {
        self.record("click_xpath", Some(xpath), None);
        let selector = Selector::xpath(xpath);
        self.session.click(selector).await
    }

    /// JavaScript-click the element only if it is present in the DOM.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`is_element_present`](Self::is_element_present) or
    /// [`js_click`](Self::js_click).
    pub async fn js_click_if_present(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        if self.is_element_present(css).await? {
            self.js_click(css).await?;
        }
        Ok(())
    }

    /// JavaScript-click all elements matching `css`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn js_click_all(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.record_selector("js_click_all", css, None);
        let script = format!(
            "document.querySelectorAll({}).forEach(e => e.click());",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Click the element using jQuery if available, otherwise fall back to JS click.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::TestLifecycle`] if skipped via Escape, or the errors
    /// of [`execute_script`](Self::execute_script).
    pub async fn jquery_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.record_selector("jquery_click", css, None);
        self.demo_highlight(css).await?;
        let literal = quote(css.as_str());
        let script = format!(
            "(function(){{
                if (window.jQuery && jQuery({literal}).length) {{ jQuery({literal})[0].click(); }}
                else {{ document.querySelector({literal}).click(); }}
            }})();"
        );
        self.execute_script(&script).await?;
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Hide the element matching `css` by setting `display:none`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn hide_element(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.hide_element_inner(&selector.into()).await
    }

    async fn hide_element_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let script = format!(
            "document.querySelector({}).style.display='none';",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Show the element matching `css` by setting `display:block`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn show_element(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.show_element_inner(&selector.into()).await
    }

    async fn show_element_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let script = format!(
            "document.querySelector({}).style.display='block';",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Remove the element matching `css` from the DOM.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn remove_element(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.remove_element_inner(&selector.into()).await
    }

    async fn remove_element_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let script = format!(
            "var e=document.querySelector({}); if(e) e.parentNode.removeChild(e);",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Block common ad elements on the current page.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn block_ads(&mut self) -> Result<(), SeleniumBaseError> {
        let selectors = [
            "[id*='google_ads']",
            "[id*='ad-']",
            "[class*='ad-']",
            "[class*='ads ']",
            "iframe[src*='ads']",
            "iframe[src*='doubleclick']",
        ];
        let joined = selectors.join(",");
        let script = format!(
            "document.querySelectorAll({}).forEach(e => e.remove());",
            quote(&joined)
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Assert that the current URL equals `expected`, waiting up to the default timeout.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when the URL is still not `expected` after
    /// the default timeout.
    pub async fn assert_url(&self, expected: &str) -> Result<(), SeleniumBaseError> {
        let timeout = std::time::Duration::from_secs(self.default_wait_secs());
        let started = std::time::Instant::now();
        let mut last_url = String::new();
        loop {
            if let Ok(url) = self.current_url().await {
                if crate::utils::urls::is_same_page_url(&url, expected) {
                    let message = demo::braced_message("ASSERT URL", expected);
                    self.demo_assert_success(&message, Some(&Selector::css("html")))
                        .await;
                    return Ok(());
                }
                last_url = url;
            }
            if started.elapsed() >= timeout {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Err(SeleniumBaseError::assertion_failed(format!(
            "expected URL '{expected}', got '{last_url}'"
        )))
    }

    /// Return the unique absolute links on the current page.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn unique_links(&self) -> Result<Vec<String>, SeleniumBaseError> {
        let script = r#"
            return Array.from(document.querySelectorAll('a[href]'))
                .map(a => a.href)
                .filter((v, i, a) => a.indexOf(v) === i);
        "#;
        match self.execute_script(script).await? {
            Value::Array(arr) => Ok(arr
                .into_iter()
                .filter_map(|v| v.as_str().map(|s| s.to_owned()))
                .collect()),
            _ => Ok(Vec::new()),
        }
    }

    /// Fail if any link on the page returns HTTP 404.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when a link answers a `HEAD` request with
    /// 404, [`ErrorKind::Unsupported`] when the HTTP client cannot be built, and the
    /// errors of [`unique_links`](Self::unique_links).
    pub async fn assert_no_404_errors(&mut self) -> Result<(), SeleniumBaseError> {
        let links = self.unique_links().await?;
        crate::install_tls_provider();
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|e| SeleniumBaseError::unsupported(e.to_string()))?;
        let mut broken = Vec::new();
        for link in links {
            if link.starts_with("http://") || link.starts_with("https://") {
                match client.head(&link).send().await {
                    Ok(resp) if resp.status().as_u16() == 404 => broken.push(link),
                    _ => {}
                }
            }
        }
        if broken.is_empty() {
            let message = demo::label_message("ASSERT NO 404 ERRORS");
            self.demo_assert_success(&message, Some(&Selector::css("html")))
                .await;
            Ok(())
        } else {
            Err(SeleniumBaseError::assertion_failed(format!(
                "found {} broken link(s) with 404: {:?}",
                broken.len(),
                broken
            )))
        }
    }

    /// Alias for `assert_no_404_errors`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`assert_no_404_errors`](Self::assert_no_404_errors).
    pub async fn assert_no_broken_links(&mut self) -> Result<(), SeleniumBaseError> {
        self.assert_no_404_errors().await
    }

    /// The options of a `<select>` element, each as its text, as Python's
    /// `select_options(dropdown_selector, attribute="text", by,
    /// timeout=None)` gives them.
    ///
    /// The keywords are [`attribute`](GetSelectOptions::attribute) (`"text"` by
    /// default, or `"value"` or `"index"`, which are read the way
    /// [`attribute`](Self::attribute) reads them) and
    /// [`timeout`](GetSelectOptions::timeout). Python's `attribute=None`, which
    /// gives the option elements, has no equal here.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] for any other attribute, and
    /// an error if the element is missing or is not a `<select>`.
    pub fn select_options<'a>(&'a mut self, css: &'a str) -> GetSelectOptions<'a> {
        GetSelectOptions::new(self, css)
    }

    /// The work of [`select_options`](Self::select_options).
    pub(crate) async fn run_get_select_options(
        &mut self,
        css: &Selector,
        attribute: &str,
        timeout: Option<Duration>,
    ) -> Result<Vec<String>, SeleniumBaseError> {
        if !matches!(attribute, "text" | "index" | "value") {
            return Err(SeleniumBaseError::invalid_config(format!(
                "The attribute must be \"text\", \"index\" or \"value\", not \"{attribute}\""
            )));
        }
        let selector = shadow_find::checked(css)?;
        let seconds = self.wait_secs(timeout);
        let element = self.session.wait_for_element(selector, seconds).await?;
        let tag = element.tag().await?;
        if !tag.eq_ignore_ascii_case("select") {
            return Err(SeleniumBaseError::invalid_config(format!(
                "Element tag_name for get_select_options must be \"select\", not \"{tag}\""
            )));
        }

        let mut options = Vec::new();
        for option in element.find_all("option").await? {
            options.push(if attribute == "text" {
                option.text().await.unwrap_or_default()
            } else {
                self.session
                    .attribute_or_property(&option, attribute)
                    .await?
                    .unwrap_or_default()
            });
        }
        Ok(options)
    }

    /// Sets the `value` property of the element at `selector` with a script, as
    /// Python's `set_value` does: no key events fire, so it is fast and does not
    /// trigger a page that listens for keys.
    ///
    /// A value that ends with a newline presses Enter in the element, and the
    /// newline is not part of the value. On a range input (a slider) a
    /// `mousemove` event is fired after the value is set, because the page's
    /// listeners often run on the mouse; that is what moves a progress bar.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the element does not appear
    /// in time.
    pub async fn set_value(
        &mut self,
        selector: impl Into<Selector>,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.set_value_inner(&selector.into(), value).await
    }

    async fn set_value_inner(
        &mut self,
        css: &Selector,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.await_ready(css, Ready::Present).await?;
        self.demo_highlight(css).await?;
        let (value, enter) = match value.strip_suffix('\n') {
            Some(value) => (value, true),
            None => (value, false),
        };
        let element = self.session.find(selector).await?;
        let kind = element
            .run_script(SET_VALUE_SCRIPT, &[Value::String(value.to_owned())])
            .await?;
        if enter {
            element.press_return().await?;
        } else if kind.as_str() == Some("range") {
            // Some sliders need a mouse event to run their listeners.
            let _ = element
                .run_script("arguments[0].dispatchEvent(new Event('mousemove'));", &[])
                .await;
        }
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Sets the text of the element at `selector` with a script: the `value` of an
    /// `<input>` or `<textarea>` (firing `input` and `change`, as a user's
    /// typing would), the `textContent` of any other element. Waits for the
    /// element to exist first. Corresponds to Python's `set_text`; unlike
    /// Python it presses no Enter for a trailing newline.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the element does not
    /// appear.
    pub async fn set_text(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.set_text_inner(&selector.into(), text).await
    }

    async fn set_text_inner(
        &mut self,
        css: &Selector,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.await_ready(css, Ready::Present).await?;
        let found = self
            .execute_script(&page_scripts::set_text_script(css.as_str(), text))
            .await?;
        if found.as_bool() != Some(true) {
            return Err(SeleniumBaseError::element_not_found(css.to_string()));
        }
        self.demo_pause(PauseKind::Full).await;
        Ok(())
    }

    /// Get the `src` URL of an image element.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when the element has no `src` attribute,
    /// and the errors of [`attribute`](Self::attribute).
    pub async fn image_url(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<String, SeleniumBaseError> {
        self.image_url_inner(&selector.into()).await
    }

    async fn image_url_inner(&mut self, css: &Selector) -> Result<String, SeleniumBaseError> {
        self.attribute(css, "src").await?.ok_or_else(|| {
            SeleniumBaseError::assertion_failed(format!("element '{css}' has no src attribute"))
        })
    }

    /// Extracts the domain (scheme, host and a port that is not the scheme's
    /// default) from `url`, as Python's `get_domain_url(url)` does: `http://localhost:8080` for
    /// `http://localhost:8080/a/b?c=d`. A string that is not an http(s) URL comes back as is.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] when `url` starts with `http://` or
    /// `https://` but cannot be parsed as a URL.
    pub fn domain_url(&self, url: &str) -> Result<String, SeleniumBaseError> {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Ok(url.to_owned());
        }
        let parsed = reqwest::Url::parse(url).map_err(|e| {
            SeleniumBaseError::invalid_config(format!("'{url}' is not a valid URL: {e}"))
        })?;
        let host = parsed.host_str().unwrap_or("");
        Ok(match parsed.port() {
            Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
            None => format!("{}://{host}", parsed.scheme()),
        })
    }

    /// Convert a simple XPath expression to an approximate CSS selector.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] when `xpath` is empty or uses a form that
    /// has no CSS equivalent here.
    pub fn convert_xpath_to_css(&self, xpath: &str) -> Result<String, SeleniumBaseError> {
        crate::utils::selectors::xpath_to_css(xpath)
    }

    /// Fails the test once it has run for more than `seconds`.
    ///
    /// The clock started when this test case was created. The limit is checked
    /// whenever the test opens a page, waits for the page to be ready or waits
    /// for an element, and the next of those fails with a
    /// [`ErrorKind::TestLifecycle`] error saying that the limit was
    /// exceeded. Waits are also cut short so that none outlasts the limit by
    /// more than a second. `0` removes the limit, as in Python.
    ///
    /// A test that never does one of those things is not interrupted; wrap
    /// the test in `tokio::time::timeout` for a hard stop.
    ///
    /// # Errors
    ///
    /// Never fails; the `Result` keeps the signature the method always had.
    pub fn set_time_limit(&mut self, seconds: u64) -> Result<(), SeleniumBaseError> {
        self.time_limit = (seconds > 0).then(|| Duration::from_secs(seconds));
        #[cfg(feature = "testing")]
        if let Some(deadline) = &self.deadline {
            deadline.set_limit((seconds > 0).then(|| Duration::from_secs(seconds)));
        }
        Ok(())
    }

    /// Fails with a time-limit error if the test has run past its limit.
    fn check_time_limit(&self) -> Result<(), SeleniumBaseError> {
        match self.time_limit {
            Some(limit) if self.started.elapsed() > limit => {
                let plural = if limit.as_secs() == 1 { "" } else { "s" };
                Err(SeleniumBaseError::test_lifecycle(format!(
                    "This test has exceeded the time limit of {} second{plural}!",
                    limit.as_secs()
                )))
            }
            _ => Ok(()),
        }
    }

    /// Return whether a JavaScript alert is currently present.
    ///
    /// # Errors
    ///
    /// Never fails in practice: a missing alert, or a session that cannot be asked, gives
    /// `Ok(false)`.
    pub async fn is_alert_present(&self) -> Result<bool, SeleniumBaseError> {
        Ok(self.session.alert_text().await.is_ok())
    }

    /// Get the browser user agent string.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn user_agent(&self) -> Result<String, SeleniumBaseError> {
        match self.execute_script("return navigator.userAgent;").await? {
            Value::String(ua) => Ok(ua),
            _ => Ok(String::new()),
        }
    }

    /// Get the browser locale code: `navigator.language`, else the first of
    /// `navigator.languages`, as Python's `get_locale_code` does. The empty
    /// string if the browser reports neither; no locale is made up.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn locale_code(&self) -> Result<String, SeleniumBaseError> {
        match self
            .execute_script("return navigator.language || navigator.languages[0];")
            .await?
        {
            Value::String(locale) => Ok(locale),
            _ => Ok(String::new()),
        }
    }

    /// Return whether the element is clickable (visible and enabled).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] when `selector` cannot be used. An element
    /// that is not found gives `Ok(false)`, not an error.
    pub async fn is_element_clickable(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_element_clickable_inner(&selector.into()).await
    }

    async fn is_element_clickable_inner(&self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        match self.session.find(selector).await {
            Ok(elem) => Ok(elem.is_visible().await.unwrap_or(false)
                && elem.is_enabled().await.unwrap_or(false)),
            Err(_) => Ok(false),
        }
    }

    /// Return whether the element is enabled.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] when `selector` cannot be used, and
    /// [`ErrorKind::ElementNotFound`] when no element matches it.
    pub async fn is_element_enabled(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_element_enabled_inner(&selector.into()).await
    }

    async fn is_element_enabled_inner(&self, css: &Selector) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.session.is_enabled(selector).await
    }

    /// `requested` seconds, cut to the time the test has left if it has a time
    /// limit (rounded up to a whole second).
    fn effective_timeout(&self, requested: u64) -> u64 {
        match self.time_limit {
            Some(limit) => {
                let left = limit.saturating_sub(self.started.elapsed());
                let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
                requested.min(seconds)
            }
            None => requested,
        }
    }

    /// How long a wait that has no time of its own lasts, in seconds: the
    /// default [`set_timeout`](Self::set_timeout) and
    /// [`set_default_timeout`](Self::set_default_timeout) set (10 until either
    /// is called), made `ceil(multiplier * seconds)` by the run settings'
    /// [timeout multiplier](crate::RunSettingsBuilder::timeout_multiplier), then cut
    /// to the time the test has left if it has a
    /// [time limit](Self::set_time_limit).
    fn default_wait_secs(&self) -> u64 {
        self.effective_timeout(self.run_settings.scale_timeout(self.timeout_secs))
    }

    /// The seconds a wait with the optional per-call `timeout` lasts: the
    /// timeout rounded up, or the case's default timeout when the call named
    /// none. Both are cut short by `--time-limit`.
    pub(crate) fn wait_secs(&self, timeout: Option<Duration>) -> u64 {
        timeout.map_or_else(
            || self.default_wait_secs(),
            |timeout| self.effective_timeout(crate::api::demo::whole_seconds_up(timeout)),
        )
    }

    /// Return whether `text` exactly matches the visible text of the element.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] when `selector` cannot be used. An element
    /// that is not found gives `Ok(false)`, not an error.
    pub async fn is_exact_text_visible(
        &self,
        text: &str,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_exact_text_visible_inner(text, &selector.into())
            .await
    }

    async fn is_exact_text_visible_inner(
        &self,
        text: &str,
        css: &Selector,
    ) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        match self.session.find(selector).await {
            Ok(elem) => Ok(elem.is_visible().await.unwrap_or(false)
                && elem.text().await.unwrap_or_default().trim() == text.trim()),
            Err(_) => Ok(false),
        }
    }

    /// Return whether the element has any non-empty visible text.
    /// The text of an `<input>` or a `<textarea>` is its value, as in Python.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] when `selector` cannot be used. An element
    /// that is not found gives `Ok(false)`, not an error.
    pub async fn is_non_empty_text_visible(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<bool, SeleniumBaseError> {
        self.is_non_empty_text_visible_inner(&selector.into()).await
    }

    async fn is_non_empty_text_visible_inner(
        &self,
        css: &Selector,
    ) -> Result<bool, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        match self.session.find(selector).await {
            Ok(elem) => {
                let text = elem.text().await.unwrap_or_default();
                Ok(elem.is_visible().await.unwrap_or(false) && !text.trim().is_empty())
            }
            Err(_) => Ok(false),
        }
    }

    /// Alias for `assert_element_absent`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`assert_element_absent`](Self::assert_element_absent).
    pub async fn assert_element_not_present(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.assert_element_absent(css).await
    }

    /// Asserts that every selector in `selectors` is in the DOM, waiting for
    /// each up to the default timeout.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`assert_element_present`](Self::assert_element_present) for the
    /// first selector that fails.
    pub async fn assert_elements_present(
        &self,
        selectors: &[&str],
    ) -> Result<(), SeleniumBaseError> {
        for css in selectors {
            self.assert_element_present(*css).await?;
        }
        Ok(())
    }

    /// Wait until any of the provided selectors is visible, then return it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] when none of `selectors` is visible within
    /// `timeout_secs`.
    pub async fn wait_for_any_of_elements_visible(
        &self,
        selectors: &[&str],
        timeout_secs: u64,
    ) -> Result<String, SeleniumBaseError> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
        loop {
            for css in selectors {
                if self.is_element_visible(*css).await.unwrap_or(false) {
                    return Ok((*css).to_owned());
                }
            }
            if std::time::Instant::now() >= deadline {
                return Err(SeleniumBaseError::wait_timeout(
                    "none of the selectors became visible".to_owned(),
                    None,
                ));
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }

    /// Assert that at least one of the selectors is visible.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when none of `selectors` is visible.
    pub async fn assert_any_of_elements_visible(
        &self,
        selectors: &[&str],
    ) -> Result<(), SeleniumBaseError> {
        for css in selectors {
            if self.is_element_visible(*css).await.unwrap_or(false) {
                return Ok(());
            }
        }
        Err(SeleniumBaseError::assertion_failed(
            "none of the selectors is visible".to_owned(),
        ))
    }

    /// Return the inner text of the element.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] when `selector` cannot be used, and
    /// [`ErrorKind::ElementNotFound`] when no element matches it.
    pub async fn text_content(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<String, SeleniumBaseError> {
        self.text_content_inner(&selector.into()).await
    }

    async fn text_content_inner(&mut self, css: &Selector) -> Result<String, SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        let elem = self.session.find(selector).await?;
        Ok(elem.rendered_text().await.unwrap_or_default())
    }

    /// Types `text` into the element at `selector`, one key at a time, so the page
    /// sees every key press. A trailing newline presses Enter instead of
    /// being typed. Corresponds to Python's `press_keys(selector, text)`.
    ///
    /// To press one named key such as `Escape` on whatever has focus, use
    /// [`press_key`](Self::press_key).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the element does not
    /// appear.
    pub async fn press_keys(
        &self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.press_keys_inner(&selector.into(), text).await
    }

    async fn press_keys_inner(&self, css: &Selector, text: &str) -> Result<(), SeleniumBaseError> {
        self.await_ready(css, Ready::Present).await?;
        let selector = shadow_find::checked(css)?;
        let element = self.session.find(selector).await?;
        self.demo_highlight(css).await?;
        let (body, enter) = split_trailing_enter(text);
        for key in body.chars() {
            element.send_keys(key.to_string()).await?;
        }
        if enter {
            element.press_enter().await?;
        }
        // Python pauses in full after a typed Enter, which sends the page on.
        self.demo_pause(if enter {
            PauseKind::Full
        } else {
            PauseKind::Short
        })
        .await;
        Ok(())
    }

    /// [`press_key`](Self::press_key) on a direct CDP attachment: the key goes
    /// to the page's keyboard as a real key event.
    async fn press_cdp_key(page: &crate::sb_cdp::Page, key: Key) -> Result<(), SeleniumBaseError> {
        use crate::sb_cdp::Key as DevToolsKey;
        let keyboard = page.keyboard();
        match key {
            Key::Enter | Key::Return => keyboard.press(DevToolsKey::Enter).await,
            Key::Tab => keyboard.press(DevToolsKey::Tab).await,
            Key::Escape => keyboard.press(DevToolsKey::Escape).await,
            Key::Up => keyboard.press(DevToolsKey::ArrowUp).await,
            Key::Down => keyboard.press(DevToolsKey::ArrowDown).await,
            Key::Left => keyboard.press(DevToolsKey::ArrowLeft).await,
            Key::Right => keyboard.press(DevToolsKey::ArrowRight).await,
            Key::Space => keyboard.type_char(' ').await,
            other => Err(SeleniumBaseError::unsupported(format!(
                "press_key cannot press {other:?} on a direct CDP attachment: use \
                 `locator.press(sb_cdp::Key::..)` for the keys of the DevTools engine"
            ))),
        }
    }

    /// Presses one named key on the element that has focus: `enter`,
    /// `return`, `tab`, `escape` (or `esc`), `space`, `up`, `down`, `left` or
    /// `right`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidSelector`] for any other name.
    pub async fn press_key(&self, key_name: &str) -> Result<(), SeleniumBaseError> {
        let key = match key_name.to_ascii_lowercase().as_str() {
            "enter" => Key::Enter,
            "return" => Key::Return,
            "tab" => Key::Tab,
            "escape" => Key::Escape,
            "esc" => Key::Escape,
            "space" => Key::Space,
            "up" => Key::Up,
            "down" => Key::Down,
            "left" => Key::Left,
            "right" => Key::Right,
            _ => {
                return Err(SeleniumBaseError::invalid_selector(format!(
                    "unknown key '{key_name}'"
                )));
            }
        };
        if let Some(page) = self.session.pure_cdp_page() {
            return Self::press_cdp_key(&page, key).await;
        }
        self.session
            .webdriver()?
            .action_chain()
            .send_keys(key.value().to_string())
            .perform()
            .await?;
        Ok(())
    }

    // --- Session storage helpers ---

    /// Stores `value` under `key` in the page's `sessionStorage`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn set_session_storage_item(
        &self,
        key: &str,
        value: &str,
    ) -> Result<(), SeleniumBaseError> {
        let script = format!(
            "window.sessionStorage.setItem({}, {});",
            quote(key),
            quote(value)
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// The value stored under `key` in the page's `sessionStorage` (`null` when it is missing).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn session_storage_item(&self, key: &str) -> Result<Value, SeleniumBaseError> {
        let script = format!("return window.sessionStorage.getItem({});", quote(key));
        self.execute_script(&script).await
    }

    /// Removes `key` from the page's `sessionStorage`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn remove_session_storage_item(&self, key: &str) -> Result<(), SeleniumBaseError> {
        let script = format!("window.sessionStorage.removeItem({});", quote(key));
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Removes every item from the page's `sessionStorage`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn clear_session_storage(&self) -> Result<(), SeleniumBaseError> {
        self.execute_script("window.sessionStorage.clear();")
            .await?;
        Ok(())
    }

    /// The keys in the page's `sessionStorage`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn session_storage_keys(&self) -> Result<Vec<String>, SeleniumBaseError> {
        match self
            .execute_script("return Object.keys(window.sessionStorage);")
            .await?
        {
            Value::Array(arr) => Ok(arr
                .into_iter()
                .filter_map(|v| v.as_str().map(|s| s.to_owned()))
                .collect()),
            _ => Ok(Vec::new()),
        }
    }

    /// Every key of the page's `sessionStorage` with its value.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn session_storage_items(
        &self,
    ) -> Result<HashMap<String, String>, SeleniumBaseError> {
        let script = r#"
            const items = {};
            for (let i = 0; i < window.sessionStorage.length; i++) {
                const k = window.sessionStorage.key(i);
                items[k] = window.sessionStorage.getItem(k);
            }
            return items;
        "#;
        match self.execute_script(script).await? {
            Value::Object(map) => Ok(map
                .into_iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_owned())))
                .collect()),
            _ => Ok(HashMap::new()),
        }
    }

    /// The keys in the page's `localStorage`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn local_storage_keys(&self) -> Result<Vec<String>, SeleniumBaseError> {
        match self
            .execute_script("return Object.keys(window.localStorage);")
            .await?
        {
            Value::Array(arr) => Ok(arr
                .into_iter()
                .filter_map(|v| v.as_str().map(|s| s.to_owned()))
                .collect()),
            _ => Ok(Vec::new()),
        }
    }

    /// Every key of the page's `localStorage` with its value.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`execute_script`](Self::execute_script).
    pub async fn local_storage_items(&self) -> Result<HashMap<String, String>, SeleniumBaseError> {
        let script = r#"
            const items = {};
            for (let i = 0; i < window.localStorage.length; i++) {
                const k = window.localStorage.key(i);
                items[k] = window.localStorage.getItem(k);
            }
            return items;
        "#;
        match self.execute_script(script).await? {
            Value::Object(map) => Ok(map
                .into_iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_owned())))
                .collect()),
            _ => Ok(HashMap::new()),
        }
    }

    // --- Navigation aliases ---

    /// Alias of `open` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open`](Self::open).
    pub async fn get(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open(url).await
    }

    /// Alias of `open` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open`](Self::open).
    pub async fn goto(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open(url).await
    }

    /// Alias of `open` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open`](Self::open).
    pub async fn go_to(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open(url).await
    }

    /// Alias of `open` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open`](Self::open).
    pub async fn open_url(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open(url).await
    }

    /// Alias of `open` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open`](Self::open).
    pub async fn visit(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open(url).await
    }

    /// Alias of `open` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open`](Self::open).
    pub async fn visit_url(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open(url).await
    }

    /// Alias of `refresh` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`refresh`](Self::refresh).
    pub async fn reload(&mut self) -> Result<(), SeleniumBaseError> {
        self.refresh().await
    }

    /// Alias of `refresh` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`refresh`](Self::refresh).
    pub async fn reload_page(&mut self) -> Result<(), SeleniumBaseError> {
        self.refresh().await
    }

    /// Open `url` only if the current URL is not already `url`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] when `url` is empty, looks like a path or
    /// names a scheme that cannot be opened, and the errors of [`open`](Self::open) when the
    /// page has to be opened.
    pub async fn open_if_not_url(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        let normalized = crate::utils::urls::normalize_page_url(url)?;
        let started = std::time::Instant::now();
        loop {
            if self
                .current_url()
                .await
                .is_ok_and(|curr| crate::utils::urls::is_same_page_url(&curr, &normalized))
            {
                return Ok(());
            }
            // If a previous action opened a new tab, check whether another open window is at the URL
            if let Ok(driver) = self.session.webdriver()
                && let Ok(handles) = driver.windows().await
            {
                for handle in handles {
                    let matches_window = async {
                        driver.switch_to_window(handle).await.ok()?;
                        let u = driver.current_url().await.ok()?;
                        if crate::utils::urls::is_same_page_url(u.as_str(), &normalized) {
                            Some(())
                        } else {
                            None
                        }
                    };
                    if matches_window.await.is_some() {
                        return Ok(());
                    }
                }
            }
            if started.elapsed() >= std::time::Duration::from_millis(1500) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        self.open(&normalized).await?;
        Ok(())
    }

    /// Alias of `open_if_not_url` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`open_if_not_url`](Self::open_if_not_url).
    pub async fn goto_if_not_url(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        self.open_if_not_url(url).await
    }

    // --- Input aliases ---

    /// Alias of `type_text` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`type_text`](Self::type_text).
    pub async fn input(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.type_text(css, text).await
    }

    /// Alias of `type_text` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`type_text`](Self::type_text).
    pub async fn fill(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.type_text(css, text).await
    }

    /// Alias of `type_text` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`type_text`](Self::type_text).
    pub async fn write(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.type_text(css, text).await
    }

    /// Alias of `select_option_by_text` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`select_option_by_text`](Self::select_option_by_text).
    pub async fn select(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.select_option_by_text(css, text).await
    }

    /// Alias of `context_click` (Python parity).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`context_click`](Self::context_click).
    pub async fn right_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.context_click(css).await
    }

    /// Alias to find an element that can be used for further chaining.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`find_element`](Self::find_element).
    pub async fn element(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<Element, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.find_element(css).await
    }

    /// Alias for `wait_for_element_visible`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`wait_for_element_visible`](Self::wait_for_element_visible).
    pub async fn wait_for_selector(
        &self,
        selector: impl Into<Selector>,
        timeout_secs: u64,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.wait_for_element_visible(css, timeout_secs).await
    }

    /// Waits up to `timeout_secs` for `css` to be in the DOM. The same as
    /// [`wait_for_element_present`](Self::wait_for_element_present), as in
    /// Python.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`wait_for_element_present`](Self::wait_for_element_present).
    pub async fn wait_for_query_selector(
        &self,
        selector: impl Into<Selector>,
        timeout_secs: u64,
    ) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.wait_for_element_present(css, timeout_secs).await
    }
}

// Additional BaseCase implementations split out to keep the file manageable.
include!("base_case_impls/base_case_impl_pdf_html.rs");
include!("base_case_impls/base_case_impl_extra.rs");
include!("base_case_impls/base_case_impl_cdp_page.rs");
include!("base_case_impls/base_case_impl_dialog_inspector.rs");
include!("base_case_impls/base_case_impl_shadow.rs");
#[cfg(feature = "gui")]
include!("base_case_impls/base_case_impl_gui.rs");
include!("base_case_impls/base_case_impl_masterqa.rs");
include!("base_case_impls/base_case_impl_common.rs");
include!("base_case_impls/base_case_impl_links.rs");
include!("base_case_impls/base_case_impl_downloads.rs");
include!("base_case_impls/base_case_impl_storage.rs");
include!("base_case_impls/base_case_impl_dom.rs");
include!("base_case_impls/base_case_impl_window.rs");
include!("base_case_impls/base_case_impl_drivers.rs");
include!("base_case_impls/base_case_impl_mouse.rs");
include!("base_case_impls/base_case_impl_highlight.rs");
include!("base_case_impls/base_case_impl_alerts.rs");
include!("base_case_impls/base_case_impl_switching.rs");

include!("base_case_impls/base_case_impl_browser.rs");
include!("base_case_impls/base_case_impl_nav.rs");
include!("base_case_impls/base_case_impl_media.rs");
include!("base_case_impls/base_case_impl_tours.rs");
include!("base_case_impls/base_case_impl_charts.rs");
include!("base_case_impls/base_case_impl_presentations.rs");
include!("base_case_impls/base_case_impl_jslibs.rs");
include!("base_case_impls/base_case_impl_misc.rs");
include!("base_case_impls/base_case_impl_addon.rs");
include!("base_case_impls/base_case_impl_parity.rs");
include!("base_case_impls/base_case_impl_esc.rs");
include!("base_case_impls/base_case_impl_rec_cdp.rs");
include!("base_case_impls/base_case_impl_recorder.rs");
include!("base_case_impls/base_case_impl_debug.rs");
include!("base_case_impls/base_case_impl_test_data.rs");
include!("base_case_impls/base_case_impl_bidi.rs");
include!("base_case_impls/base_case_impl_actions.rs");
#[cfg(test)]
include!("base_case_impls/base_case_impl_driver_tests.rs");
#[cfg(test)]
include!("base_case_impls/base_case_impl_text_tests.rs");
#[cfg(test)]
include!("base_case_impls/base_case_impl_element_tests.rs");
#[cfg(test)]
include!("base_case_impls/base_case_impl_form_tests.rs");

#[cfg(test)]
include!("base_case_impls/base_case_impl_demo_tests.rs");
#[cfg(test)]
include!("base_case_impls/base_case_impl_highlight_tests.rs");

#[cfg(test)]
include!("base_case_impls/base_case_impl_cdp_tests.rs");
#[cfg(test)]
include!("base_case_impls/base_case_impl_mouse_tests.rs");
#[cfg(test)]
include!("base_case_impls/base_case_impl_misc_calls_tests.rs");

#[cfg(test)]
include!("base_case_impls/base_case_impl_traffic_tests.rs");
#[cfg(test)]
include!("base_case_impls/base_case_impl_frame_tests.rs");
#[cfg(test)]
include!("base_case_impls/base_case_impl_switch_tests.rs");

#[cfg(test)]
include!("base_case_impls/base_case_impl_logs_tests.rs");

#[cfg(test)]
include!("base_case_impls/base_case_impl_cookie_tests.rs");
#[cfg(test)]
include!("base_case_impls/base_case_impl_pure_cdp_tests.rs");
