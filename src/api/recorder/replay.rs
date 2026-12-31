//! Replaying recorded actions against [`BaseCase`].
//!
//! `call` and its helpers match on every variant of [`RecordedCommand`], so a
//! variant added to `RecordedCommand` stops the build until it has its replay,
//! matching the code generators in [`crate::api::recording`].

use crate::SeleniumBaseError;
#[cfg(doc)]
use crate::api::base_case::BaseCase;
#[cfg(doc)]
use crate::api::recording::ActionRecorder;
use crate::api::recording::{
    RecordedAction, RecordedCommand, RecorderSession, ReplayReport, ReplayStep, SECRET_PLACEHOLDER,
    recorded_secret,
};

pub(crate) mod sealed {
    pub trait Sealed {}
}

/// Sealed host trait capable of running individual [`RecordedCommand`]s during
/// replay. Implemented only by [`BaseCase`].
pub trait ReplayHost: sealed::Sealed + Send {
    /// Executes one recorded command against the host session.
    #[doc(hidden)]
    fn replay_command<'a>(
        &'a mut self,
        command: &'a RecordedCommand,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<bool, String>> + Send + 'a>>;
}

/// Replaying a recording.
impl RecorderSession {
    /// Replays `actions` against `sb`, one step each, and reports how each went.
    ///
    /// Every action the recorder can generate a call for is replayed with the
    /// same `BaseCase` method and arguments (the table behind
    /// [`ActionRecorder::to_rust_script`] holds both), so a recording of Recorder
    /// Mode, or of a test's own `BaseCase` calls, replays as it is generated.
    /// The names `navigate`, `type` and `cdp_click_element` mean what they mean
    /// in generated code.
    ///
    /// An action whose name is not in the table, or has no call to replay
    /// (`drag_and_drop_with_offset`: the recording does not keep its offset), is
    /// counted in [`ReplayReport::skipped`] and named in
    /// [`ReplayReport::skipped_names`]. An action that lacks an argument it needs
    /// is a failed step that says which. The steps after a failed one still run.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig), before anything runs, when
    /// the recording types a password and `SB_RECORDED_SECRET` is not set.
    pub async fn replay<C: ReplayHost>(
        sb: &mut C,
        actions: &[RecordedAction],
    ) -> Result<ReplayReport, SeleniumBaseError> {
        replay(sb, actions).await
    }
}

/// Replays `actions` on `sb`, one step each: see
/// [`RecorderSession::replay`].
async fn replay<C: ReplayHost>(
    sb: &mut C,
    actions: &[RecordedAction],
) -> Result<ReplayReport, SeleniumBaseError> {
    // A recording that types a password needs it before the browser moves.
    if actions.iter().any(|action| {
        action
            .command
            .value()
            .is_some_and(|value| value.starts_with(SECRET_PLACEHOLDER))
    }) {
        recorded_secret()?;
    }

    let mut report = ReplayReport::default();
    for action in actions {
        let outcome = sb.replay_command(&action.command).await;
        if outcome == Ok(false) {
            report.skipped += 1;
            report.skipped_names.push(action.command.name().to_owned());
            continue;
        }
        report.steps.push(ReplayStep {
            name: action.command.name().to_owned(),
            description: action.command.to_string(),
            error: outcome.err(),
        });
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::api::base_case::BaseCase;
    use crate::api::recorder::replay::*;
    use crate::api::recording::command::CALLABLE_NAMES;
    use crate::api::recording::{
        RecordedAction, RecordedCommand, RecorderSession, ReplayReport, SECRET_VARIABLE,
    };
    use crate::base::config::BrowserConfig;
    use crate::common::webdriver_mock::{MockWebDriver, Reply, element};

    /// The command a recorded name, target and value stand for.
    fn command(name: &str, target: Option<&str>, value: Option<&str>) -> RecordedCommand {
        RecordedCommand::from_parts(name, target, value)
    }

    fn action(name: &str, target: Option<&str>, value: Option<&str>) -> RecordedAction {
        RecordedAction::new(command(name, target, value))
    }

    /// A WebDriver that finds every element and answers a few reads.
    fn driver() -> MockWebDriver {
        MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => Reply::Value(element("e1")),
                ("POST", "/elements") => Reply::Value(json!([element("e1")])),
                ("GET", "/url") => Reply::Value(json!("http://x.test/")),
                ("GET", "/title") => Reply::Value(json!("Title")),
                ("GET", "/window/handles") => Reply::Value(json!(["h1", "h2"])),
                ("POST", "/window/new") => Reply::Value(json!({ "handle": "h2", "type": "tab" })),

                ("GET", "/element/e1/rect") => {
                    Reply::Value(json!({ "x": 10.0, "y": 20.0, "width": 100.0, "height": 50.0 }))
                }

                // Selenium's `getAttribute` page script, which `get_attribute`
                // runs in place of the driver's attribute command.
                ("POST", "/execute/sync")
                    if request.body["script"]
                        .as_str()
                        .is_some_and(|script| script.contains("/* getAttribute */")) =>
                {
                    Reply::Value(json!("/x"))
                }

                ("GET", path) if path.contains("/attribute/") || path.contains("/property/") => {
                    Reply::Value(json!("/x"))
                }

                ("GET", "/element/e1/text") => Reply::Value(json!("Hello")),
                ("GET", path) if path.ends_with("/displayed") || path.ends_with("/enabled") => {
                    Reply::Value(json!(true))
                }

                _ => Reply::Value(Value::Null),
            }
        })
    }

    fn session_less() -> BaseCase {
        BaseCase::without_session(BrowserConfig::default())
    }

    async fn replay_one(
        sb: &mut BaseCase,
        name: &str,
        target: Option<&str>,
        value: Option<&str>,
    ) -> ReplayReport {
        let action = action(name, target, value);
        replay(sb, &[action]).await.expect("no password in this")
    }

    /// The commands sent to the driver since `before` requests, as
    /// `(method, path)`.
    fn sent_since(driver: &MockWebDriver, before: usize) -> Vec<(String, String)> {
        driver.all_requests()[before..]
            .iter()
            .map(|request| (request.method.clone(), request.path.clone()))
            .collect()
    }

    #[tokio::test]
    async fn every_name_that_needs_an_argument_is_a_step_and_none_is_skipped() {
        let mut sb = session_less();
        for name in CALLABLE_NAMES {
            // The others take no argument and act on the browser at once;
            // `each_kind_of_action_...` replays a number of them against a driver.
            if !matches!(command(name, None, None), RecordedCommand::Malformed { .. }) {
                continue;
            }
            let report = replay_one(&mut sb, name, None, None).await;
            assert_eq!(
                (report.steps.len(), report.skipped),
                (1, 0),
                "{name} is known, so it is a step"
            );
        }
    }

    #[tokio::test]
    async fn an_action_that_lacks_an_argument_is_a_failed_step_that_names_it() {
        let mut sb = session_less();
        for (name, target, value, reason) in [
            ("click", None, None, "click has no target"),
            ("type_text", Some("#a"), None, "type_text has no value"),
            ("type_text", None, Some("x"), "type_text has no target"),
            ("type", None, Some("x"), "type_text has no target"),
            ("assert_text", Some("#a"), None, "assert_text has no value"),
            ("assert_text", None, Some("Hi"), "assert_text has no target"),
            (
                "wait_for_element_visible",
                None,
                None,
                "wait_for_element_visible has no target",
            ),
            ("sleep", None, None, "sleep has no value"),
            (
                "assert_attribute",
                Some("#a"),
                Some("no equals sign"),
                // The Gherkin step takes an attribute alone; a call needs a content.
                "assert_attribute: value \"no equals sign\" is not name=content",
            ),
            (
                "set_window_size",
                Some("wide,tall"),
                None,
                "set_window_size: width \"wide\" is not a whole number in range",
            ),
            (
                "click_with_offset",
                Some("#a"),
                Some("1"),
                "click_with_offset: value \"1\" is not x, y",
            ),
            (
                "select_option_by_index",
                Some("#a"),
                Some("two"),
                "select_option_by_index: index \"two\" is not a whole number in range",
            ),
            (
                "sleep",
                None,
                Some("soon"),
                "sleep: \"soon\" is not a number of seconds",
            ),
        ] {
            let report = replay_one(&mut sb, name, target, value).await;
            let step = &report.steps[0];
            assert_eq!(step.error.as_deref(), Some(reason), "{name}");
            assert_eq!(step.name, name, "the step keeps the recorded name");
            assert!(!report.is_success());
        }
    }

    #[tokio::test]
    async fn a_name_the_table_does_not_know_is_skipped_and_named() {
        let mut sb = session_less();
        let actions = [
            action("levitate", Some("#a"), None),
            // The recording does not keep what this one needs.
            action("drag_and_drop_with_offset", Some("#a"), Some("#b")),
            action("download_file", Some("http://x.test/f"), None),
            action("click", None, None),
        ];
        let report = replay(&mut sb, &actions).await.expect("replay entry");
        assert_eq!(report.skipped, 3);
        assert_eq!(
            report.skipped_names,
            ["levitate", "drag_and_drop_with_offset", "download_file"]
        );
        assert_eq!(report.steps.len(), 1);
        assert!(report.skipped_names.iter().all(|name| name != "click"));
    }

    #[tokio::test]
    async fn each_kind_of_action_sends_the_command_that_does_it() {
        let driver = driver();
        let mut sb = driver.base_case().await;
        let cases = [
            ("open", Some("http://x.test/a"), None, "POST", "/url"),
            ("navigate", Some("http://x.test/a"), None, "POST", "/url"),
            ("goto", Some("http://x.test/a"), None, "POST", "/url"),
            (
                "goto_if_not_url",
                Some("http://x.test/b"),
                None,
                "POST",
                "/url",
            ),
            ("click", Some("#a"), None, "POST", "/element/e1/click"),
            (
                "type_text",
                Some("#a"),
                Some("hi"),
                "POST",
                "/element/e1/value",
            ),
            ("type", Some("#a"), Some("hi"), "POST", "/element/e1/value"),
            ("clear", Some("#a"), None, "POST", "/element/e1/clear"),
            ("go_back", None, None, "POST", "/back"),
            ("go_forward", None, None, "POST", "/forward"),
            ("refresh", None, None, "POST", "/refresh"),
            ("maximize_window", None, None, "POST", "/window/maximize"),
            (
                "set_window_size",
                Some("800,600"),
                None,
                "POST",
                "/window/rect",
            ),
            ("delete_all_cookies", None, None, "DELETE", "/cookie"),
            ("accept_alert", None, None, "POST", "/alert/accept"),
            ("dismiss_alert", None, None, "POST", "/alert/dismiss"),
            ("switch_to_default_content", None, None, "POST", "/frame"),
            (
                "switch_to_parent_frame",
                None,
                None,
                "POST",
                "/frame/parent",
            ),
            ("assert_title", Some("Title"), None, "GET", "/title"),
            (
                "assert_text",
                Some("#a"),
                Some("Hello"),
                "GET",
                "/element/e1/text",
            ),
            ("js_click", Some("#a"), None, "POST", "/execute/sync"),
            ("scroll_to_top", None, None, "POST", "/execute/sync"),
            ("hover", Some("#a"), None, "POST", "/actions"),
            ("find_element", Some("#a"), None, "POST", "/element"),
            (
                "wait_for_element_present",
                Some("#a"),
                None,
                "POST",
                "/element",
            ),
            (
                "wait_for_element_visible",
                Some("#a"),
                None,
                "GET",
                "/element/e1/displayed",
            ),
            (
                "click_with_offset",
                Some("#a"),
                Some("5, -7"),
                "POST",
                "/actions",
            ),
            (
                "assert_attribute",
                Some("#a"),
                Some("href=/x"),
                "POST",
                "/execute/sync",
            ),
            ("open_new_tab", None, None, "POST", "/execute/sync"),
            (
                "open_new_tab",
                Some("http://x.test/n"),
                None,
                "POST",
                "/url",
            ),
            ("sleep", None, Some("0"), "", ""),
        ];
        for (name, target, value, method, path) in cases {
            let before = driver.all_requests().len();
            let report = replay_one(&mut sb, name, target, value).await;
            let step = &report.steps[0];
            assert!(step.passed(), "{name}: {:?}", step.error);
            let sent = sent_since(&driver, before);
            if path.is_empty() {
                assert!(sent.is_empty(), "{name} sent {sent:?}");
            } else {
                assert!(
                    sent.contains(&(method.to_owned(), path.to_owned())),
                    "{name} should send {method} {path}, sent {sent:?}"
                );
            }
        }
    }

    #[tokio::test]
    async fn the_arguments_reach_the_command_in_the_order_the_method_takes_them() {
        let driver = driver();
        let mut sb = driver.base_case().await;
        replay_one(&mut sb, "assert_text", Some("#msg"), Some("Hello")).await;
        replay_one(&mut sb, "set_window_size", Some("800,600"), None).await;
        replay_one(&mut sb, "type_text", Some("#a"), Some("typed")).await;
        replay_one(&mut sb, "open", Some("http://x.test/a"), None).await;

        let found: Vec<_> = driver
            .all_requests()
            .into_iter()
            .filter(|request| request.body["value"] == "#msg")
            .collect();
        assert!(
            !found.is_empty(),
            "assert_text(text, css): css is the target"
        );
        assert_eq!(driver.requests("/window/rect")[0].body["width"], 800);
        assert_eq!(driver.requests("/window/rect")[0].body["height"], 600);
        assert_eq!(
            driver.requests("/element/e1/value")[0].body["text"],
            "typed"
        );
        assert_eq!(driver.requests("/url")[0].body["url"], "http://x.test/a");
    }

    #[tokio::test]
    async fn goto_if_not_url_stays_on_the_page_it_is_on() {
        let driver = driver();
        let mut sb = driver.base_case().await;
        // The driver says the browser is at http://x.test/.
        let before = driver.all_requests().len();
        replay_one(&mut sb, "goto_if_not_url", Some("http://x.test/"), None).await;
        let sent = sent_since(&driver, before);
        assert!(
            !sent.contains(&("POST".to_owned(), "/url".to_owned())),
            "{sent:?}"
        );
    }

    #[tokio::test]
    async fn a_saved_recording_replays_from_json_and_from_yaml() {
        let driver = driver();
        let mut sb = driver.base_case().await;
        let mut session = RecorderSession::new();
        session.push(command("goto", Some("http://x.test/a"), None));
        session.push(command("type", Some("#q"), Some("rust \"lang\"\n")));
        session.push(command("click", Some("#go"), None));
        let folder = tempfile::tempdir().expect("create temp directory");

        for file in ["rec.json", "rec.yaml"] {
            let path = session
                .save(&folder.path().join(file))
                .expect("save state or data");
            let actions = RecorderSession::load(&path).expect("load state or data");
            let before = driver.all_requests().len();

            let report = replay(&mut sb, &actions).await.expect("replay entry");

            assert!(report.is_success(), "{file}: {report:?}");
            assert_eq!((report.steps.len(), report.skipped), (3, 0), "{file}");
            let sent = sent_since(&driver, before);
            for expected in [
                ("POST", "/url"),
                ("POST", "/element/e1/value"),
                ("POST", "/element/e1/click"),
            ] {
                assert!(
                    sent.contains(&(expected.0.to_owned(), expected.1.to_owned())),
                    "{file}: {expected:?} not in {sent:?}"
                );
            }
        }
        let typed = driver.requests("/element/e1/value");
        assert_eq!(typed[0].body["text"], "rust \"lang\"\n");
    }

    #[tokio::test]
    async fn a_recording_with_a_password_needs_it_before_the_browser_moves() {
        if std::env::var(SECRET_VARIABLE).is_ok() {
            return;
        }
        let driver = driver();
        let mut sb = driver.base_case().await;
        let before = driver.all_requests().len();
        let actions = [
            action("goto", Some("http://x.test/a"), None),
            action("type", Some("#pw"), Some("{{SB_RECORDED_SECRET}}\n")),
        ];

        let error = replay(&mut sb, &actions)
            .await
            .expect_err("replay should fail")
            .to_string();

        assert!(error.contains("SB_RECORDED_SECRET"), "{error}");
        assert!(sent_since(&driver, before).is_empty(), "nothing ran");
    }

    #[tokio::test]
    async fn what_basecase_records_replays_without_a_skip_and_sends_the_same_commands() {
        let first = driver();
        let mut sb = first.base_case().await;
        let setup = first.all_requests().len();
        sb.start_recording();
        sb.open("http://x.test/a")
            .await
            .expect("open file or resource");
        sb.type_text("#q", "rust")
            .await
            .expect("type text should succeed");
        sb.click("#go").await.expect("click element");
        sb.assert_text("Hello", "#msg")
            .await
            .expect("assert text should succeed");
        let session = sb
            .recorder_session()
            .expect("recorder session should succeed");
        let names: Vec<_> = session.actions().iter().map(|a| a.command.name()).collect();
        assert_eq!(names, ["open", "type_text", "click", "assert_text"]);

        let second = driver();
        let mut again = second.base_case().await;
        let setup_again = second.all_requests().len();
        let report = RecorderSession::replay(&mut again, session.actions())
            .await
            .expect("replay entry");

        assert!(report.is_success(), "{report:?}");
        assert_eq!((report.steps.len(), report.skipped), (4, 0));
        assert_eq!(
            sent_since(&first, setup),
            sent_since(&second, setup_again),
            "the replay sends what the recorded calls sent"
        );
    }
}
