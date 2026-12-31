//! The `sb` and `sb_cdp` fixtures and the handles they give a test.
//!
//! `Drop` cannot await and the runtime of a `#[tokio::test]` is gone when a
//! background clean-up would run, so a fixture cannot close a browser after the
//! test. The fixture is a handle instead: `Sb` (with the `webdriver` feature)
//! and [`SbCdp`] hold the
//! configuration and the identity of the test, and their `run` owns the whole
//! browser lifecycle ([`lifecycle`](super::lifecycle)). That also gives reruns
//! (the body is an `AsyncFn`, called again) and evidence of an `Err` return,
//! which a guard could not see.

use std::fmt;

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
#[cfg(feature = "webdriver")]
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

#[cfg(feature = "webdriver")]
use super::Deadline;
use super::lifecycle::{Finalizer, Lifecycle, Plan, TerminalPrompter, TestCase, say_on_stderr};
#[cfg(feature = "plugins")]
use super::lifecycle::{TestPluginPage, TestPlugins};
use super::report::{self, Reporting};
#[cfg(feature = "webdriver")]
use crate::BaseCase;
#[cfg(feature = "webdriver")]
use crate::api::recorder::RecordingTarget;
use crate::api::runner::CdpCase;
use crate::base::test_settings::TestData;
use crate::common::debug_prompt::{PromptPage, SourceSpot};
use crate::config::settings::Settings;
use crate::core::log_helper::TestId;
use crate::core::test_run::TestRun;
#[cfg(doc)]
use crate::error::ErrorKind;
use crate::error::{Result, SeleniumBaseError};
use crate::sb_cdp::{Browser, Page};

/// What `Sb` and `SbCdp` share: the settings (or why they could not be read),
/// the id of the test and what is registered to see it end.
struct Config {
    settings: std::result::Result<Settings, Arc<SeleniumBaseError>>,
    test: TestId,
    reporting: Reporting,
    logs_dir: Option<PathBuf>,
    finalizers: Vec<Arc<dyn Finalizer>>,
}

impl Config {
    fn from_env() -> Self {
        // The id is read here, on the thread the harness named after the test.
        let test = TestId::current();
        let settings = Settings::load().map_err(Arc::new);
        Self::with(settings, test)
    }

    fn new(settings: Settings) -> Self {
        Self::with(Ok(settings), TestId::current())
    }

    fn with(settings: std::result::Result<Settings, Arc<SeleniumBaseError>>, test: TestId) -> Self {
        Self {
            settings,
            test,
            reporting: Reporting::Auto,
            logs_dir: None,
            finalizers: Vec::new(),
        }
    }

    fn configure(mut self, change: impl FnOnce(&mut Settings)) -> Self {
        if let Ok(settings) = &mut self.settings {
            change(settings);
        }
        self
    }

    fn settings(&self) -> Result<&Settings> {
        self.settings.as_ref().map_err(|error| {
            let message = error
                .invalid_config_message()
                .map_or_else(|| format!("{error:#}"), str::to_owned);
            SeleniumBaseError::invalid_config(message).with_source(Arc::clone(error))
        })
    }

    /// The plan of the test, after the settings are checked.
    fn plan(&self, driver: &'static str) -> Result<Plan> {
        let settings = self.settings()?;
        settings.validate()?;
        let mut plan = Plan::from_settings(settings, &self.test.id, driver)?;
        plan.display.clone_from(&self.test.display);
        if let Some(dir) = &self.logs_dir {
            plan.logs_dir.clone_from(dir);
        }
        Ok(plan)
    }

    async fn run<C, L, B>(&self, mut plan: Plan, launch: L, body: B) -> Result<()>
    where
        C: TestCase,
        L: AsyncFn(u32) -> Result<C>,
        B: AsyncFn(&mut C) -> Result<()>,
    {
        {
            let settings = self.settings()?;
            let run = report::run_for(&self.reporting, settings);
            if let (None, Some(run)) = (&self.logs_dir, &run) {
                plan.logs_dir = run.logs_dir();
            }
            let mut finalizers =
                report::finalizers(run.as_ref(), settings, &self.test, &plan.logs_dir);
            finalizers.extend(self.finalizers.iter().cloned());
            Lifecycle {
                plan: &plan,
                prompter: &TerminalPrompter,
                finalizers: &finalizers,
                say: &say_on_stderr,
                panic_hook: crate::common::color::install_panic_hook,
            }
            .run(launch, body)
            .await
        }
    }

    fn describe(&self, name: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct(name)
            .field("test_id", &self.test.id)
            .field("settings", &self.settings.as_ref().map(|_| "read"))
            .field("finalizers", &self.finalizers.len())
            .finish_non_exhaustive()
    }
}

/// The handle of a WebDriver test, which the `sb` fixture gives a test.
///
/// It holds the run configuration (the settings file and the `SB_*`
/// variables, as `sbrs test` sets them) and the id of the test;
/// [`run`](Self::run) launches the browser, runs the test on a [`BaseCase`]
/// and does everything the run configuration asks for: reruns, a time limit,
/// evidence of a failure, the debug prompts.
///
/// ```no_run
/// use seleniumbase_rs::testing::{rstest, sb, Sb};
/// use seleniumbase_rs::{tokio, Result};
///
/// #[rstest]
/// #[tokio::test]
/// async fn valid_login(sb: Sb) -> Result<()> {
///     sb.run(async |sb| {
///         sb.open("https://example.com").await?;
///         sb.assert_title("Example Domain").await
///     })
///     .await
/// }
/// ```
#[cfg(feature = "webdriver")]
pub struct Sb {
    config: Config,
}

#[cfg(feature = "webdriver")]
impl fmt::Debug for Sb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.config.describe("Sb", f)
    }
}

#[cfg(feature = "webdriver")]
impl Sb {
    /// The run configuration of the environment: [`Settings::load`] (the
    /// settings file, `SB_SETTINGS_FILE`, then the `SB_*` variables) and the
    /// id of the test running on the calling thread.
    ///
    /// Settings that cannot be read do not fail here; [`run`](Self::run)
    /// returns the error, so the test that has them fails with their message.
    #[must_use]
    pub fn from_env() -> Self {
        Self {
            config: Config::from_env(),
        }
    }

    /// A handle with these `settings` instead of the environment's.
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            config: Config::new(settings),
        }
    }

    /// Changes the settings for this test, the Rust form of Python's `SB(...)`
    /// arguments: `Sb::from_env().configure(|s| s.test.reruns = 2)`.
    #[must_use]
    pub fn configure(mut self, change: impl FnOnce(&mut Settings)) -> Self {
        self.config = self.config.configure(change);
        self
    }

    /// Records this test in `run` instead of the run of the process, whatever
    /// the run configuration asks for. Its evidence goes to the run's
    /// `latest_logs` unless [`logs_dir`](Self::logs_dir) says otherwise.
    ///
    /// Without this the test is recorded in the run of the process
    /// ([`TestRun::current`]) when the settings turn a report on
    /// (`--dashboard`, `--html`, `--junit-xml`, ...), and in none otherwise.
    #[must_use]
    pub fn report_to(mut self, run: TestRun) -> Self {
        self.config.reporting = Reporting::Run(run);
        self
    }

    /// Records this test in no run, whatever the run configuration asks for.
    #[must_use]
    pub fn without_report(mut self) -> Self {
        self.config.reporting = Reporting::Off;
        self
    }

    /// Writes the evidence of a failure under `dir` instead of `latest_logs`.
    #[must_use]
    pub fn logs_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.config.logs_dir = Some(dir.into());
        self
    }

    /// Has `finalizer` told how every attempt of the test ended, with the page
    /// still open.
    #[must_use]
    pub fn finalizer(mut self, finalizer: impl Finalizer + 'static) -> Self {
        self.config.finalizers.push(Arc::new(finalizer));
        self
    }

    /// The id of the test: its binary, module path and function joined with
    /// `.`, such as `login.valid_login`. It names the folder of evidence.
    #[must_use]
    pub fn test_id(&self) -> &str {
        &self.config.test.id
    }

    /// The settings of the run, or the reason they could not be read.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] when the settings file or
    /// an `SB_*` variable is wrong.
    pub fn settings(&self) -> Result<&Settings> {
        self.config.settings()
    }

    /// Launches a WebDriver browser, runs `test` on it with every behaviour
    /// of the run configuration, and closes it.
    ///
    /// The place of this call in your file is what the `sbdb` debug prompts
    /// (`debug_on_start`, `debug_on_fail`, and `debug_on_exit`) list: they show the body that starts
    /// here, and a post-mortem marks the lines that name the failing selector
    /// or address. This is a plain function that returns a future, so that
    /// `#[track_caller]` can record the place.
    ///
    /// The test is an async closure, `async |sb| { .. }`; it is called again
    /// when the test fails and `reruns` allow, so it must not consume what it
    /// captures. A test that panics fails like one that returns `Err`, and the
    /// panic of the last attempt is raised again after the browser is closed.
    ///
    /// # Errors
    ///
    /// Returns the settings' error, the browser's launch error, the test's
    /// error (of its last attempt), the time limit's error, or the cleanup's.
    #[track_caller]
    pub fn run<'a, F>(&'a self, test: F) -> impl Future<Output = Result<()>> + 'a
    where
        F: AsyncFn(&mut BaseCase) -> Result<()> + 'a,
    {
        // Not an `async fn`: the attribute above does not apply to one, and the
        // place of this call is what the debug prompts list.
        self.run_at(SourceSpot::caller(), test)
    }

    async fn run_at<F>(&self, spot: SourceSpot, test: F) -> Result<()>
    where
        F: AsyncFn(&mut BaseCase) -> Result<()>,
    {
        let mut plan = self.config.plan("WebDriver")?;
        plan.spot = Some(spot);
        let settings = self.config.settings()?;
        #[cfg_attr(
            not(feature = "plugins"),
            expect(
                unused_mut,
                reason = "only the plugins feature attaches plugin selection"
            )
        )]
        let mut browser = settings.to_browser_config();
        #[cfg(feature = "plugins")]
        if !settings.plugins.is_empty() {
            browser = browser
                .into_builder()
                .plugin_selection(&settings.plugins)
                .build()?;
        }
        let test_id = self.config.test.id.clone();

        self.config
            .run(
                plan,
                async |_attempt: u32| {
                    let mut case = Box::pin(BaseCase::new(browser.clone())).await?;
                    if case.recorder_mode() {
                        case.set_recording_output(RecordingTarget::from_test_id(&test_id));
                    }
                    Ok(case)
                },
                test,
            )
            .await
    }
}

/// The handle of a pure CDP test, which the `sb_cdp` fixture gives a test.
///
/// As `Sb`, with the browser driven over CDP and the test run on its first
/// [`Page`].
///
/// ```no_run
/// use seleniumbase_rs::testing::{rstest, sb_cdp, SbCdp};
/// use seleniumbase_rs::{tokio, Result};
///
/// #[rstest]
/// #[tokio::test]
/// async fn heading(sb_cdp: SbCdp) -> Result<()> {
///     sb_cdp
///         .run(async |page| {
///             page.goto("https://example.com").await?;
///             page.locator("h1").click().await
///         })
///         .await
/// }
/// ```
pub struct SbCdp {
    config: Config,
}

impl fmt::Debug for SbCdp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.config.describe("SbCdp", f)
    }
}

impl SbCdp {
    /// As `Sb::from_env`.
    #[must_use]
    pub fn from_env() -> Self {
        Self {
            config: Config::from_env(),
        }
    }

    /// A handle with these `settings` instead of the environment's.
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            config: Config::new(settings),
        }
    }

    /// As `Sb::configure`.
    #[must_use]
    pub fn configure(mut self, change: impl FnOnce(&mut Settings)) -> Self {
        self.config = self.config.configure(change);
        self
    }

    /// As `Sb::report_to`.
    #[must_use]
    pub fn report_to(mut self, run: TestRun) -> Self {
        self.config.reporting = Reporting::Run(run);
        self
    }

    /// As `Sb::without_report`.
    #[must_use]
    pub fn without_report(mut self) -> Self {
        self.config.reporting = Reporting::Off;
        self
    }

    /// As `Sb::logs_dir`.
    #[must_use]
    pub fn logs_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.config.logs_dir = Some(dir.into());
        self
    }

    /// As `Sb::finalizer`.
    #[must_use]
    pub fn finalizer(mut self, finalizer: impl Finalizer + 'static) -> Self {
        self.config.finalizers.push(Arc::new(finalizer));
        self
    }

    /// The id of the test; see `Sb::test_id`.
    #[must_use]
    pub fn test_id(&self) -> &str {
        &self.config.test.id
    }

    /// The test data of the run (`--env`, `--data`, `--var1`, ...). A [`Page`]
    /// has none of its own, so the test reads it here. It is empty when the
    /// settings could not be read.
    #[must_use]
    pub fn data(&self) -> &TestData {
        static NONE: OnceLock<TestData> = OnceLock::new();
        match &self.config.settings {
            Ok(settings) => &settings.test.data,
            Err(_) => NONE.get_or_init(TestData::default),
        }
    }

    /// The settings of the run, or the reason they could not be read.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] when the settings file or
    /// an `SB_*` variable is wrong.
    pub fn settings(&self) -> Result<&Settings> {
        self.config.settings()
    }

    /// Launches a Chrome over CDP, runs `test` on its first tab with every
    /// behaviour of the run configuration, and closes it. See `Sb::run`.
    ///
    /// # Errors
    ///
    /// As `Sb::run`.
    #[track_caller]
    pub fn run<'a, F>(&'a self, test: F) -> impl Future<Output = Result<()>> + 'a
    where
        F: AsyncFn(&Page) -> Result<()> + 'a,
    {
        // Not an `async fn`: the attribute above does not apply to one, and the
        // place of this call is what the debug prompts list.
        let spot = SourceSpot::caller();
        async move {
            let settings = self.config.settings()?;
            self.run_on(
                spot,
                async || Browser::launch(settings.to_launch_options()?).await,
                test,
            )
            .await
        }
    }

    /// [`run`](Self::run) on the browser `launch` makes (once per attempt),
    /// such as `Browser::new_mocked()`'s, instead of a Chrome started from the
    /// settings.
    ///
    /// # Errors
    ///
    /// As [`run`](Self::run).
    #[cfg(any(test, feature = "test-util"))]
    #[track_caller]
    pub fn run_with_browser<'a, L, F>(
        &'a self,
        launch: L,
        test: F,
    ) -> impl Future<Output = Result<()>> + 'a
    where
        L: AsyncFn() -> Result<Browser> + 'a,
        F: AsyncFn(&Page) -> Result<()> + 'a,
    {
        self.run_on(SourceSpot::caller(), launch, test)
    }

    async fn run_on<L, F>(&self, spot: SourceSpot, launch: L, test: F) -> Result<()>
    where
        L: AsyncFn() -> Result<Browser>,
        F: AsyncFn(&Page) -> Result<()>,
    {
        let mut plan = self.config.plan("CDP (no driver)")?;
        plan.spot = Some(spot);
        self.config
            .run(
                plan,
                async |_attempt: u32| CdpCase::open(launch().await?).await,
                async |case: &mut CdpCase| test(&case.page).await,
            )
            .await
    }
}

/// The fixture of a WebDriver test: `sb: Sb` in the signature of a test
/// function made with `#[rstest]`.
///
/// ```no_run
/// use seleniumbase_rs::testing::{rstest, sb, Sb};
/// use seleniumbase_rs::{tokio, Result};
///
/// #[rstest]
/// #[tokio::test]
/// async fn title(sb: Sb) -> Result<()> {
///     sb.run(async |sb| sb.assert_title("Example Domain").await).await
/// }
/// ```
#[cfg(feature = "webdriver")]
#[rstest::fixture]
#[must_use]
pub fn sb() -> Sb {
    Sb::from_env()
}

/// The fixture of a pure CDP test: `sb_cdp: SbCdp` in the signature of a test
/// function made with `#[rstest]`.
#[rstest::fixture]
#[must_use]
pub fn sb_cdp() -> SbCdp {
    SbCdp::from_env()
}

#[async_trait]
impl PromptPage for CdpCase {
    async fn url(&self) -> Result<String> {
        Page::url(&self.page).await
    }

    async fn title(&self) -> Result<String> {
        Page::title(&self.page).await
    }

    async fn screenshot_png(&self) -> Result<Vec<u8>> {
        Page::screenshot(&self.page).await
    }

    async fn page_source(&self) -> Result<String> {
        Page::content(&self.page).await
    }

    async fn evaluate(&self, expression: &str) -> Result<Value> {
        Page::evaluate(&self.page, expression).await
    }
}

impl TestCase for CdpCase {
    async fn close(&mut self) -> Result<()> {
        CdpCase::close_browser(self).await
    }

    #[cfg(feature = "plugins")]
    fn test_plugins(&self) -> Option<TestPlugins<'_>> {
        let set = self.browser.plugins();
        (!set.is_empty()).then_some(TestPlugins {
            set,
            page: Some(TestPluginPage::Borrowed(&self.page)),
        })
    }
}

#[cfg(feature = "webdriver")]
impl TestCase for BaseCase {
    async fn close(&mut self) -> Result<()> {
        self.quit().await
    }

    fn name_test(&mut self, test_id: &str) {
        self.set_test_name(test_id);
    }

    fn attach_deadline(&mut self, deadline: Arc<Deadline>) {
        self.set_deadline(deadline);
    }

    fn extend_clock(&mut self, paused: Duration) {
        self.extend_time_limit(paused);
    }

    #[cfg(feature = "plugins")]
    fn test_plugins(&self) -> Option<TestPlugins<'_>> {
        self.test_plugin_parts().map(|(set, page)| TestPlugins {
            set,
            page: page.map(TestPluginPage::Owned),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::test_settings::TestSettings;

    #[test]
    fn the_handle_knows_its_test() {
        let cdp = SbCdp::new(Settings::default());
        assert!(
            cdp.test_id().ends_with("the_handle_knows_its_test"),
            "{}",
            cdp.test_id()
        );
    }

    #[test]
    fn configure_changes_the_settings_of_this_test() {
        #[cfg(feature = "webdriver")]
        let sb = {
            let sb = Sb::new(Settings::default()).configure(|settings| settings.test.reruns = 2);
            assert_eq!(
                sb.settings().expect("settings should succeed").test.reruns,
                2
            );
            sb
        };
        #[cfg(feature = "webdriver")]
        let _ = sb;
        let cdp = SbCdp::new(Settings::default()).configure(|settings| {
            settings.test = TestSettings {
                data: TestData {
                    data: Some("abc".to_owned()),
                    ..TestData::default()
                },
                ..TestSettings::default()
            };
        });
        assert_eq!(cdp.data().data.as_deref(), Some("abc"));
    }

    #[cfg(feature = "webdriver")]
    #[tokio::test]
    async fn settings_that_cannot_be_read_fail_the_run_not_the_fixture() {
        let sb = Sb {
            config: Config::with(
                Err(Arc::new(SeleniumBaseError::invalid_config(
                    "SB_THREADS: not a number",
                ))),
                TestId::named("t"),
            ),
        };
        let error = sb
            .run(async |_: &mut BaseCase| Ok(()))
            .await
            .expect_err("run should fail");
        assert_eq!(
            error.to_string(),
            "invalid configuration: SB_THREADS: not a number"
        );
        assert!(sb.settings().is_err());
    }

    #[cfg(feature = "webdriver")]
    #[tokio::test]
    async fn checked_settings_fail_the_run_before_a_browser_starts() {
        let mut settings = Settings::default();
        // A window with one side only is refused when the settings are checked.
        settings.browser.window_size = Some(crate::base::options::WindowSize::new(1280, 0));
        let sb = Sb::new(settings);
        let error = sb
            .run(async |_: &mut BaseCase| Ok(()))
            .await
            .expect_err("run should fail");
        assert!(error.to_string().contains("window_width"), "{error}");
    }

    #[test]
    fn a_handle_without_readable_settings_has_no_test_data() {
        let cdp = SbCdp {
            config: Config::with(
                Err(Arc::new(SeleniumBaseError::invalid_config("bad"))),
                TestId::named("t"),
            ),
        };
        assert_eq!(cdp.data(), &TestData::default());
    }

    #[test]
    fn a_handle_is_debug_without_its_secrets() {
        let cdp = SbCdp::new(Settings::default());
        let shown = format!("{cdp:?}");
        assert!(shown.starts_with("SbCdp {"), "{shown}");
        assert!(shown.contains("test_id"), "{shown}");
    }

    #[cfg(all(feature = "webdriver", feature = "plugins"))]
    struct HookRecorder {
        verdict: seleniumbase_rs_plugin::TestVerdict,
        events: Arc<std::sync::Mutex<Vec<String>>>,
    }

    #[cfg(all(feature = "webdriver", feature = "plugins"))]
    #[seleniumbase_rs_plugin::async_trait]
    impl seleniumbase_rs_plugin::Plugin for HookRecorder {
        fn name(&self) -> &'static str {
            "hook-recorder"
        }

        fn metadata(&self) -> seleniumbase_rs_plugin::Metadata {
            seleniumbase_rs_plugin::Metadata::new(seleniumbase_rs_plugin::Category::Core)
                .capability(seleniumbase_rs_plugin::Capability::TestHooks)
        }

        async fn on_test_start(
            &self,
            test: &seleniumbase_rs_plugin::TestInfo,
        ) -> seleniumbase_rs_plugin::Result<()> {
            self.events
                .lock()
                .expect("acquire mutex lock")
                .push(format!("start:{}", test.name));
            Ok(())
        }

        async fn on_test_end(
            &self,
            _test: &seleniumbase_rs_plugin::TestInfo,
            outcome: &seleniumbase_rs_plugin::TestOutcome,
            page: Option<&dyn seleniumbase_rs_plugin::PageHandle>,
        ) -> seleniumbase_rs_plugin::Result<seleniumbase_rs_plugin::TestVerdict> {
            let page_url = match page {
                Some(p) => p.url().await.unwrap_or_else(|e| format!("err:{e}")),
                None => "none".to_owned(),
            };
            self.events
                .lock()
                .expect("acquire mutex lock")
                .push(format!("end:{outcome:?}:{page_url}"));
            Ok(self.verdict.clone())
        }
    }

    #[cfg(all(feature = "webdriver", feature = "plugins"))]
    #[tokio::test]
    async fn webdriver_sb_lifecycle_runs_plugin_test_hooks_and_passes_page_handle() {
        use seleniumbase_rs_plugin::{PluginSet, TestVerdict};
        use std::sync::Mutex;

        let driver = crate::api::base_case::webdriver_support::MockWebDriver::start(
            serde_json::json!({ "browserName": "chrome" }),
            |req| match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/url") | ("POST", "/execute/sync") => {
                    crate::api::base_case::webdriver_support::Reply::Value(serde_json::json!(
                        "https://example.test/after"
                    ))
                }
                ("GET", "/window") => {
                    crate::api::base_case::webdriver_support::Reply::Value(serde_json::json!("w1"))
                }
                _ => crate::api::base_case::webdriver_support::Reply::Value(Value::Null),
            },
        );

        let events = Arc::new(Mutex::new(Vec::new()));
        let set = PluginSet::new()
            .with(HookRecorder {
                verdict: TestVerdict::Keep,
                events: Arc::clone(&events),
            })
            .expect("register plugin in PluginSet");
        let mut config = crate::BrowserConfig::builder()
            .webdriver_url(driver.url())
            .plugins(set)
            .build()
            .expect("build instance");
        config.session.auto_start_driver = false;

        let plan = Plan::from_settings(&Settings::default(), "suite::wd_hooks", "WebDriver")
            .expect("Plan::from_settings should succeed");
        let result = Lifecycle {
            plan: &plan,
            prompter: &TerminalPrompter,
            finalizers: &[],
            say: &say_on_stderr,
            panic_hook: crate::common::color::install_panic_hook,
        }
        .run(
            async |_| Box::pin(BaseCase::new(config.clone())).await,
            async |_| Ok(()),
        )
        .await;
        result.expect("passing test keeps Ok(())");
        let log = events.lock().expect("acquire mutex lock").clone();
        assert_eq!(
            log,
            [
                "start:suite::wd_hooks",
                "end:Passed:https://example.test/after"
            ]
        );

        let fail_events = Arc::new(Mutex::new(Vec::new()));
        let fail_set = PluginSet::new()
            .with(HookRecorder {
                verdict: TestVerdict::Fail("policy violation".to_owned()),
                events: Arc::clone(&fail_events),
            })
            .expect("register plugin in PluginSet");
        let fail_config = crate::BrowserConfig::builder()
            .plugins(fail_set)
            .build()
            .expect("build instance");
        let err = Lifecycle {
            plan: &plan,
            prompter: &TerminalPrompter,
            finalizers: &[],
            say: &say_on_stderr,
            panic_hook: crate::common::color::install_panic_hook,
        }
        .run(
            async |_| Ok(BaseCase::without_session(fail_config.clone())),
            async |_| Ok(()),
        )
        .await
        .expect_err("run should fail");
        assert!(err.to_string().contains("policy violation"), "{err}");
        assert_eq!(
            fail_events.lock().expect("acquire mutex lock").as_slice(),
            ["start:suite::wd_hooks", "end:Passed:none"]
        );
    }
}
