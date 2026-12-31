//! jquery-confirm dialog boxes: the page dialogs of Python's `get_jqc_*`
//! methods, with their themes.
//!
//! [`BaseCase::jqc_button_input`], [`BaseCase::jqc_text_input`] and
//! [`BaseCase::jqc_form_inputs`] open a [jquery-confirm] box in the page,
//! wait for the person to answer it and return what was clicked or typed:
//!
//! ```no_run
//! # use seleniumbase_rs::{BaseCase, SeleniumBaseError};
//! # async fn demo(sb: &BaseCase) -> Result<(), SeleniumBaseError> {
//! let answer = sb
//!     .jqc_button_input("Continue?", [("Yes", "green"), ("No", "red")])
//!     .await?;
//! let name = sb
//!     .jqc_text_input("Your name?")
//!     .button(("Send", "orange"))
//!     .options([("theme", "material"), ("width", "52%")])
//!     .await?;
//! let (text, button) = sb.jqc_form_inputs("Reason?", ["OK", "Cancel"]).await?;
//! # Ok(()) }
//! ```
//!
//! Python's keyword arguments are builder methods (see [`call`](crate::api::call)):
//! `.options(...)` takes Python's list of `(name, value)` pairs, and `.theme`,
//! `.color` and `.width` take the typed [`JqcTheme`], [`JqcColor`] and
//! [`JqcWidth`]. Buttons are a text, or a text with a colour: `"OK"`,
//! `("OK", "green")` or `("OK", JqcColor::Green)`, or a [`JqcButton`].
//!
//! # Where nobody watches
//!
//! In a headless browser or on a virtual display (`nobody_watches`, Python's
//! `headless or headless2 or xvfb`) no dialog opens and no script runs: the
//! calls return at once with the value Python returns there. That is the text
//! of the last button for [`BaseCase::jqc_button_input`], `""` for
//! [`BaseCase::jqc_text_input`] and `("", last button)` for
//! [`BaseCase::jqc_form_inputs`]. The arguments are checked first, so a
//! bad colour or option fails in a headless run too.
//!
//! # Themes
//!
//! [`BaseCase::set_jqc_theme`] stores the theme, border colour and width the
//! next dialogs use, and [`BaseCase::reset_jqc_theme`] brings the factory
//! defaults ([`JqcDefaults::default`]) back. They are kept per [`BaseCase`], not
//! process-wide as in Python, and a reset really resets (upstream's is a no-op).
//!
//! [jquery-confirm]: https://craftpip.github.io/jquery-confirm/

pub use crate::api::jqc_model::{JqcButton, JqcColor, JqcDefaults, JqcTheme, JqcWidth};

#[cfg(doc)]
use crate::api::base_case::BaseCase;
use crate::api::call::CallFuture;
use crate::api::jqc_model::{Answer, JqcOption, Kind, Request};
use crate::error::SeleniumBaseError;

pub(crate) trait JqcHost: Send + Sync + std::fmt::Debug {
    fn nobody_watches(&self) -> bool;
    fn run_jqc_dialog<'a>(&'a self, script: String, focus: &'a str) -> CallFuture<'a, Answer>;
}

/// Runs a request: checks it, and either answers it at once where nobody
/// watches or opens the dialog and waits for the person.
async fn ask(sb: &dyn JqcHost, request: Request<'_>) -> Result<Answer, SeleniumBaseError> {
    let prepared = request.prepare()?;
    if sb.nobody_watches() {
        return Ok(prepared.headless);
    }
    sb.run_jqc_dialog(prepared.script, prepared.focus).await
}

/// The builder methods every dialog call has for Python's `options`.
macro_rules! option_methods {
    () => {
        /// Python's `options`: `(name, value)` pairs, where the name is
        /// `theme`, `color` (the border) or `width`, such as
        /// `[("theme", "material"), ("width", "52%")]`. They apply to this
        /// dialog only, over the defaults [`BaseCase::set_jqc_theme`] stored.
        ///
        /// A name that is none of the three, and a value that is not valid for
        /// its name, fail the call when it runs.
        pub fn options<K, V>(mut self, options: impl IntoIterator<Item = (K, V)>) -> Self
        where
            K: Into<String>,
            V: Into<String>,
        {
            self.request.options.extend(
                options
                    .into_iter()
                    .map(|(name, value)| JqcOption::Named(name.into(), value.into())),
            );
            self
        }

        /// Sets the theme of this dialog, like `.options([("theme", ...)])`.
        pub fn theme(mut self, theme: JqcTheme) -> Self {
            self.request.options.push(JqcOption::Theme(theme));
            self
        }

        /// Sets the border colour of this dialog, like
        /// `.options([("color", ...)])`.
        pub fn color(mut self, color: JqcColor) -> Self {
            self.request.options.push(JqcOption::Color(color));
            self
        }

        /// Sets the width of this dialog, like `.options([("width", ...)])`.
        pub fn width(mut self, width: JqcWidth) -> Self {
            self.request.options.push(JqcOption::Width(width));
            self
        }
    };
}

/// The call of [`BaseCase::jqc_button_input`]: await it to get the text of
/// the button that was clicked.
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct JqcButtonInput<'a> {
    sb: &'a dyn JqcHost,
    request: Request<'a>,
}

impl<'a> JqcButtonInput<'a> {
    pub(crate) fn new(
        sb: &'a dyn JqcHost,
        message: &'a str,
        buttons: Vec<JqcButton>,
        defaults: JqcDefaults,
    ) -> Self {
        Self {
            sb,
            request: Request {
                kind: Kind::Button,
                message,
                buttons,
                options: Vec::new(),
                defaults,
            },
        }
    }

    option_methods!();
}

impl<'a> IntoFuture for JqcButtonInput<'a> {
    type Output = Result<String, SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, String>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move { Ok(ask(self.sb, self.request).await?.button) })
    }
}

/// The call of [`BaseCase::jqc_text_input`]: await it to get the text typed
/// into the dialog's input.
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct JqcTextInput<'a> {
    sb: &'a dyn JqcHost,
    request: Request<'a>,
}

impl<'a> JqcTextInput<'a> {
    pub(crate) fn new(sb: &'a dyn JqcHost, message: &'a str, defaults: JqcDefaults) -> Self {
        Self {
            sb,
            request: Request {
                kind: Kind::Text,
                message,
                buttons: Vec::new(),
                options: Vec::new(),
                defaults,
            },
        }
    }

    /// Python's `button`: the one button that submits the input, a text or a
    /// text with a colour. The default is a blue `Submit`.
    pub fn button(mut self, button: impl Into<JqcButton>) -> Self {
        self.request.buttons = vec![button.into()];
        self
    }

    option_methods!();
}

impl<'a> IntoFuture for JqcTextInput<'a> {
    type Output = Result<String, SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, String>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move { Ok(ask(self.sb, self.request).await?.input) })
    }
}

/// The call of [`BaseCase::jqc_form_inputs`]: await it to get the text of
/// the input and the text of the button that was clicked.
#[must_use = "nothing happens until the call is awaited"]
#[derive(Debug)]
pub struct JqcFormInputs<'a> {
    sb: &'a dyn JqcHost,
    request: Request<'a>,
}

impl<'a> JqcFormInputs<'a> {
    pub(crate) fn new(
        sb: &'a dyn JqcHost,
        message: &'a str,
        buttons: Vec<JqcButton>,
        defaults: JqcDefaults,
    ) -> Self {
        Self {
            sb,
            request: Request {
                kind: Kind::Form,
                message,
                buttons,
                options: Vec::new(),
                defaults,
            },
        }
    }

    option_methods!();
}

impl<'a> IntoFuture for JqcFormInputs<'a> {
    type Output = Result<(String, String), SeleniumBaseError>;
    type IntoFuture = CallFuture<'a, (String, String)>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let answer = ask(self.sb, self.request).await?;
            Ok((answer.input, answer.button))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde_json::{Value, json};

    use crate::api::base_case::BaseCase;
    use crate::api::jqc::*;
    use crate::api::jqc_model::{ANSWER_SCRIPT, FOCUS_INPUT, OPEN_COUNT_SCRIPT};
    use crate::base::config::BrowserConfig;
    use crate::common::webdriver_mock::{MockWebDriver, Reply};

    fn message_of<T: std::fmt::Debug>(result: Result<T, SeleniumBaseError>) -> String {
        match result.map_err(SeleniumBaseError::into_kind) {
            Err(crate::error::ErrorKind::InvalidConfig(message)) => message,
            other => panic!("expected an InvalidConfig, got {other:?}"),
        }
    }

    fn case_without_session(headless: bool) -> BaseCase {
        BaseCase::without_session(
            BrowserConfig::builder()
                .headless(headless)
                .build()
                .expect("a valid config"),
        )
    }

    #[tokio::test]
    async fn where_nobody_watches_the_calls_return_pythons_values_and_send_nothing() {
        let driver = MockWebDriver::start(json!({}), |_| Reply::Value(Value::Null));
        let mut config = BrowserConfig::builder()
            .headless(true)
            .webdriver_url(driver.url().to_owned())
            .build()
            .expect("a valid config");
        config.session.auto_start_driver = false;
        let sb = Box::pin(BaseCase::new(config))
            .await
            .expect("Box::pin should succeed");

        let button = sb
            .jqc_button_input("Sure?", [("A", "red"), ("B", "green")])
            .await
            .expect("jqc button input should succeed");
        assert_eq!(button, "B");
        let text = sb
            .jqc_text_input("Name?")
            .await
            .expect("jqc text input should succeed");
        assert_eq!(text, "");
        let form = sb
            .jqc_form_inputs("Why?", ["First", "Last"])
            .await
            .expect("jqc form inputs should succeed");
        assert_eq!(form, (String::new(), "Last".to_owned()));

        let scripted: Vec<_> = driver
            .all_requests()
            .into_iter()
            .filter(|request| request.path.starts_with("/execute"))
            .collect();
        assert!(scripted.is_empty(), "{scripted:?}");
    }

    #[tokio::test]
    async fn the_arguments_are_checked_even_where_nobody_watches() {
        let sb = case_without_session(true);
        let none: [&str; 0] = [];
        let empty = sb.jqc_button_input("?", none).await;
        assert_eq!(
            message_of(empty),
            "List \"buttons\" requires at least one button!"
        );
        let empty = sb.jqc_form_inputs("?", none).await;
        assert!(message_of(empty).contains("requires at least one button"));

        let colour = sb.jqc_button_input("?", [("A", "pink")]).await;
        assert!(message_of(colour).contains("pink is an invalid jquery-confirm button color!"));
        let colour = sb.jqc_text_input("?").button(("Go", "pink")).await;
        assert!(message_of(colour).contains("invalid jquery-confirm button color"));
        let option = sb.jqc_text_input("?").options([("shape", "round")]).await;
        assert_eq!(message_of(option), "Unknown option: \"shape\"");
    }

    #[test]
    fn the_futures_of_the_calls_are_send() {
        fn assert_send<T: Send>(_: &T) {}
        let sb = case_without_session(true);
        assert_send(&sb.jqc_button_input("m", ["a"]).into_future());
        assert_send(&sb.jqc_text_input("m").into_future());
        assert_send(&sb.jqc_form_inputs("m", ["a"]).into_future());
    }

    /// A browser that shows a dialog: it answers the library loads, reports the
    /// `counts` of open dialogs one poll at a time (the last one stays) and
    /// returns `answer` when asked for it. The scripts it was sent are
    /// recorded by the driver.
    fn dialog_driver(counts: Vec<i64>, answer: Value) -> MockWebDriver {
        let polls = AtomicUsize::new(0);
        MockWebDriver::start(json!({}), move |request| {
            let script = request.body["script"].as_str().unwrap_or_default();
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/execute/async") => Reply::Value(json!(true)),
                ("POST", "/execute/sync") if script == OPEN_COUNT_SCRIPT => {
                    let poll = polls.fetch_add(1, Ordering::SeqCst);
                    Reply::Value(json!(counts[poll.min(counts.len() - 1)]))
                }
                ("POST", "/execute/sync") if script == ANSWER_SCRIPT => {
                    Reply::Value(answer.clone())
                }
                _ => Reply::Value(Value::Null),
            }
        })
    }

    async fn watched_case(driver: &MockWebDriver) -> BaseCase {
        let mut config = BrowserConfig::builder()
            .headless(false)
            .webdriver_url(driver.url().to_owned())
            .build()
            .expect("a valid config");
        config.session.auto_start_driver = false;
        Box::pin(BaseCase::new(config))
            .await
            .expect("Box::pin should succeed")
    }

    fn scripts(driver: &MockWebDriver) -> Vec<String> {
        driver
            .requests("/execute/sync")
            .iter()
            .filter_map(|request| request.body["script"].as_str().map(str::to_owned))
            .collect()
    }

    #[tokio::test]
    async fn a_watched_dialog_is_opened_polled_until_closed_and_answered() {
        let driver = dialog_driver(vec![1, 1, 0], json!({ "button": "B", "input": "typed" }));
        let sb = watched_case(&driver).await;

        let (text, button) = sb
            .jqc_form_inputs("Why?", [("A", "green"), ("B", "red")])
            .theme(JqcTheme::Seamless)
            .await
            .expect("theme should succeed");
        assert_eq!((text.as_str(), button.as_str()), ("typed", "B"));

        let sent = scripts(&driver);
        let opened = sent
            .iter()
            .position(|script| script.contains("jconfirm({"))
            .expect("the dialog was opened");
        assert!(
            sent[opened].contains(r#"theme: "seamless""#),
            "{}",
            sent[opened]
        );
        // It focused the input, polled three times, then read the answer.
        assert_eq!(sent[opened + 1], FOCUS_INPUT);
        let polls = sent
            .iter()
            .filter(|script| *script == OPEN_COUNT_SCRIPT)
            .count();
        assert_eq!(polls, 3);
        assert_eq!(sent.last().map(String::as_str), Some(ANSWER_SCRIPT));
        // The libraries were loaded first.
        assert!(!driver.requests("/execute/async").is_empty());
    }

    #[tokio::test]
    async fn the_stored_defaults_are_what_a_dialog_is_built_from() {
        let driver = dialog_driver(vec![0], json!({ "button": "OK", "input": "" }));
        let mut sb = watched_case(&driver).await;
        sb.set_jqc_theme("Material", Some("red"), Some("52"))
            .expect("set jqc theme should succeed");

        sb.jqc_button_input("Hi", ["OK"])
            .await
            .expect("jqc button input should succeed");
        let script = scripts(&driver)
            .into_iter()
            .find(|script| script.contains("jconfirm({"))
            .expect("contains should succeed");
        assert!(script.contains(r#"theme: "material""#), "{script}");
        assert!(script.contains(r#"type: "red""#), "{script}");
        assert!(script.contains(r#"boxWidth: "52%""#), "{script}");

        // A call's own option wins for that call only.
        sb.jqc_button_input("Hi", ["OK"])
            .options([("theme", "dark")])
            .await
            .expect("parse plugin options");
        sb.reset_jqc_theme();
        assert_eq!(*sb.jqc_defaults(), JqcDefaults::default());
        sb.jqc_button_input("Hi", ["OK"])
            .await
            .expect("jqc button input should succeed");
        let opened: Vec<_> = scripts(&driver)
            .into_iter()
            .filter(|script| script.contains("jconfirm({"))
            .collect();
        assert!(opened[1].contains(r#"theme: "dark""#));
        assert!(opened[2].contains(r#"theme: "bootstrap""#));
    }

    #[tokio::test]
    async fn a_dialog_that_goes_away_without_an_answer_is_an_error() {
        // The page navigated: jconfirm is gone.
        let driver = dialog_driver(vec![1, -1], Value::Null);
        let sb = watched_case(&driver).await;
        let error = sb.jqc_text_input("Name?").await;
        assert!(message_of(error).contains("closed without an answer"));

        // It closed, but stored nothing.
        let driver = dialog_driver(vec![0], Value::Null);
        let sb = watched_case(&driver).await;
        let error = sb.jqc_button_input("Sure?", ["OK"]).await;
        assert!(message_of(error).contains("closed without an answer"));
    }
}
