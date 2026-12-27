//! `ActionRecorder` and `RecorderSession`: collecting, emitting, saving, and loading recordings.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::cdp;
use super::command::RecordedCommand;
use super::generate::{self, to_actions};
use super::process::process;
use super::raw::RawAction;
use super::rust_code::rust_call;
use super::types::{
    RSTEST_PRELUDE, RecordedAction, SECRET_PLACEHOLDER, SECRET_VARIABLE, UnsupportedAction,
    WireAction, check_file_name, line, literal, rust_identifier,
};
use crate::js_code::recorder_js::RECORDER_JS;
use crate::{DriverMode, SeleniumBaseError};

/// [`RECORDER_JS`] wrapped for `Page.addScriptToEvaluateOnNewDocument`: it
/// runs when each page has loaded, once per document.
///
/// Python wraps the script in `window.onload = function() { ... }`; this adds
/// a `load` listener instead, so a page that sets its own `onload` neither
/// loses it nor removes the recorder.
///
/// The browser runs the script in every frame of a page, but the script
/// records the top frame only, as Python's Recorder does (its extension has no
/// `all_frames`): the load of a frame is not a page to open, and what a person
/// does in a frame is seen from the top frame, where the focus leaves the page.
/// A CAPTCHA widget (reCAPTCHA, hCaptcha, Turnstile) in a frame is one
/// `captcha` action instead, which the generators write as a comment.
#[must_use]
pub fn recorder_injection() -> String {
    format!(
        "if (!document.__sbRecorderHooked) {{\n\
         document.__sbRecorderHooked = true;\n\
         var __sbInitRecorder = function () {{\n{RECORDER_JS}\n}};\n\
         if (document.readyState === 'complete' || document.readyState === 'interactive') {{\n\
             __sbInitRecorder();\n\
         }} else {{\n\
             window.addEventListener('load', __sbInitRecorder);\n\
             document.addEventListener('DOMContentLoaded', __sbInitRecorder);\n\
         }}\n\
         }}"
    )
}

/// Collector and code generator for recorded actions.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ActionRecorder {
    /// Ordered list of recorded actions.
    pub actions: Vec<RecordedAction>,
}

impl ActionRecorder {
    /// Records a new action with the current timestamp.
    pub fn record(&mut self, command: RecordedCommand) {
        self.actions.push(RecordedAction::new(command));
    }

    /// Records an action only if [`to_rust_script`](Self::to_rust_script) can
    /// turn it into a call.
    ///
    /// For a person typing actions in, this is the difference between "recorded"
    /// and a `// skipped:` comment found in the saved file later.
    ///
    /// # Errors
    ///
    /// Returns why the action cannot be generated: an unknown name (with the
    /// closest known one when there is one), or a missing or malformed argument.
    /// The recording is left unchanged.
    pub fn try_record(&mut self, command: RecordedCommand) -> Result<(), UnsupportedAction> {
        rust_call(&command).map_err(|reason| UnsupportedAction { reason })?;
        self.actions.push(RecordedAction::new(command));
        Ok(())
    }

    /// Generates a standalone `#[tokio::main]` Rust program from the recording.
    ///
    /// An action the generator cannot turn into a call (an unknown name, or one
    /// missing an argument) becomes a `// skipped: ...` comment, so a gap in
    /// the program is never silent.
    #[must_use]
    pub fn to_rust_script(&self) -> String {
        let mut out = String::from(
            "use seleniumbase_rs::{tokio, BaseCase, BrowserConfig};\n\n#[tokio::main]\nasync fn main() -> Result<(), Box<dyn std::error::Error>> {\n    let mut sb = BaseCase::new(BrowserConfig::default()).await?;\n",
        );
        self.write_actions(&mut out);
        out.push_str("    sb.quit().await?;\n    Ok(())\n}\n");
        out
    }

    /// Generates a `#[tokio::test]` async function from the recording.
    ///
    /// See [`to_rust_script`](Self::to_rust_script) for actions that cannot be
    /// generated.
    #[must_use]
    pub fn to_rust_test(&self, test_name: &str) -> String {
        let fn_name = rust_identifier(test_name);
        let mut out = String::from(
            "use seleniumbase_rs::{tokio, BaseCase, BrowserConfig};\n\n#[tokio::test]\n",
        );
        out.push_str(&format!(
            "async fn {}() -> Result<(), Box<dyn std::error::Error>> {{\n    let mut sb = BaseCase::new(BrowserConfig::default()).await?;\n",
            fn_name
        ));
        self.write_actions(&mut out);
        out.push_str("    sb.quit().await?;\n    Ok(())\n}\n");
        out
    }

    /// Writes the recording as a Rust test file into `dir/{name}.rs`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if `name` is empty or
    /// contains a path separator (the file always goes directly into `dir`),
    /// and [`ErrorKind::Io`](crate::ErrorKind::Io) if the file cannot be written.
    pub fn save_recording_as_test(
        &self,
        dir: &Path,
        name: &str,
    ) -> Result<PathBuf, SeleniumBaseError> {
        check_file_name(name)?;
        std::fs::create_dir_all(dir)?;
        let path = dir.join(format!("{name}.rs"));
        std::fs::write(&path, self.to_rust_test(name))?;
        Ok(path)
    }

    /// Generates a Gherkin feature from the recording, for the `behave` runner
    /// with the steps `AsyncStepRegistry::register_common_browser_steps` adds.
    ///
    /// Opening a page, clicking, typing, and going back or forward become
    /// steps, in the wording Python SeleniumBase's `--rec-behave` writes
    /// (`Open "url"`, `Click "selector"`, `Type "text" into "selector"`,
    /// `Go back`), so a feature runs in either implementation. An argument
    /// that holds a double quote is written in single quotes, as Python does.
    /// An action with no such step (or text that has a line break or both
    /// kinds of quote, or typing no text, which the step cannot match) becomes
    /// a `# skipped:` comment, so a gap is never silent.
    #[must_use]
    pub fn to_gherkin(&self, feature_name: &str) -> String {
        let title: String = feature_name
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let mut out = format!("Feature: {title}\n\n  Scenario: {title}\n");
        let mut keyword = "Given";
        for action in &self.actions {
            match gherkin_step(action) {
                Ok(step) => {
                    out.push_str(&format!("    {keyword} {step}\n"));
                    keyword = "And";
                }
                Err(reason) => out.push_str(&format!("    # skipped: {reason}\n")),
            }
        }
        out
    }

    /// The actions of a Recorder Mode recording: the raw actions the page
    /// script stored, `process`ed as Python processes them and written as
    /// calls by `to_actions`.
    ///
    /// `start_ms` is the browser's `Date.now()` when recording began (older
    /// actions are dropped), `origins_to_save` the origins of the tabs that
    /// were harvested, and `mode` is the driver mode of the session:
    /// [`DriverMode::Uc`] writes Python's `--uc` output, any other mode the
    /// plain one.
    #[must_use]
    pub fn from_raw_actions(
        raw: Vec<RawAction>,
        start_ms: i64,
        origins_to_save: &[String],
        mode: DriverMode,
    ) -> Self {
        Self {
            actions: to_actions(&process(raw, start_ms, origins_to_save), mode),
        }
    }

    /// The default Recorder Mode output: one rstest test that asks for the
    /// `sb` fixture (`RSTEST_PRELUDE`) and runs the recorded calls in
    /// `sb.run(...)`, which owns the browser, the reruns and the evidence.
    ///
    /// `test_name` becomes the function name. With [`DriverMode::Uc`] the test starts with
    /// `activate_cdp_mode`, as Python's `--uc` output does (the caller turns
    /// `type_text` into `press_keys` when it builds the actions).
    ///
    /// A password typed into the browser is read from the environment
    /// variable `SB_RECORDED_SECRET` when the test runs. An action the
    /// generator cannot turn into a call becomes a `// skipped:` comment.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::{api::recorder::{ActionRecorder, RecordedCommand}, DriverMode};
    ///
    /// let mut recorder = ActionRecorder::default();
    /// recorder.record(RecordedCommand::Goto { url: "https://example.com".to_owned() });
    /// recorder.record(RecordedCommand::from_parts("assert_text", Some("h1"), Some("Example Domain")));
    ///
    /// let test = recorder.to_rstest_test("test_recording", DriverMode::WebDriver);
    /// assert!(test.contains("async fn test_recording(sb: Sb) -> Result<()> {"));
    /// assert!(test.contains("        sb.goto(\"https://example.com\").await?;"));
    /// ```
    #[must_use]
    pub fn to_rstest_test(&self, test_name: &str, mode: DriverMode) -> String {
        let secret = format!("std::env::var({})?", literal(SECRET_VARIABLE));
        let mut body = String::new();
        let mut needs_secret = false;
        if mode == DriverMode::Uc && !self.actions.is_empty() {
            body.push_str("        sb.activate_cdp_mode().await?;\n");
        }
        for action in &self.actions {
            let statement = match rust_call(&action.command) {
                Ok(call) => {
                    needs_secret |= call.contains(&secret);
                    call.replace(&secret, "recorded_secret()?")
                }
                // `{:?}` in the reason keeps a hostile name from ending the comment.
                Err(reason) => format!("// skipped: {reason}"),
            };
            body.push_str("        ");
            body.push_str(&statement);
            body.push('\n');
        }
        let mut out = String::from(RSTEST_PRELUDE);
        if needs_secret {
            out.push_str("use seleniumbase_rs::api::recorder::recorded_secret;\n");
        }
        out.push_str(&format!(
            "\n#[rstest]\n#[tokio::test]\nasync fn {}(sb: Sb) -> Result<()> {{\n    sb.run(async |sb| {{\n{body}        Ok(())\n    }})\n    .await\n}}\n",
            rust_identifier(test_name)
        ));
        out
    }

    /// Gherkin in the wording of Python's `--rec-behave`
    /// (`behave/behave_helper.py`): `Feature:` and `Scenario:` named as given,
    /// then `Given Open "url"` and `And Click "selector"`, one step per
    /// action. With [`DriverMode::Uc`] the first step is `Activate CDP Mode`.
    ///
    /// A password typed into the browser is `<SB_RECORDED_SECRET>`. An
    /// action with no step becomes a `# skipped:` comment.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::{api::recorder::{ActionRecorder, RecordedCommand}, DriverMode};
    ///
    /// let mut recorder = ActionRecorder::default();
    /// recorder.record(RecordedCommand::Goto { url: "https://example.com".to_owned() });
    /// recorder.record(RecordedCommand::Click { selector: "a".to_owned() });
    ///
    /// let feature = recorder.to_gherkin_scenario("RecorderTest", "test_recording", DriverMode::WebDriver);
    /// assert!(feature.starts_with("Feature: RecorderTest\n\n  Scenario: test_recording\n"));
    /// assert!(feature.contains("    Given Open \"https://example.com\"\n    And Click \"a\"\n"));
    /// ```
    #[must_use]
    pub fn to_gherkin_scenario(&self, feature: &str, scenario: &str, mode: DriverMode) -> String {
        generate::gherkin_scenario(&self.actions, feature, scenario, mode)
    }

    /// Writes the recording as a Gherkin feature file into `dir/{name}.feature`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if `name` is empty or
    /// contains a path separator, and [`ErrorKind::Io`](crate::ErrorKind::Io) if the file
    /// cannot be written.
    pub fn save_recording_as_feature(
        &self,
        dir: &Path,
        name: &str,
    ) -> Result<PathBuf, SeleniumBaseError> {
        check_file_name(name)?;
        std::fs::create_dir_all(dir)?;
        let path = dir.join(format!("{name}.feature"));
        std::fs::write(&path, self.to_gherkin(name))?;
        Ok(path)
    }

    /// Generates a standalone `#[tokio::main]` program for the pure CDP engine
    /// ([`sb_cdp`](crate::sb_cdp)) from the recording: it launches a
    /// [`Browser`](crate::sb_cdp::Browser), takes its first
    /// [`Page`](crate::sb_cdp::Page), and replays the actions as `Page` and
    /// `Locator` calls. This is what Python's `--rec-sb-cdp` writes with
    /// `sb_cdp` calls.
    ///
    /// Every selector and value is written as a Rust string literal. An action
    /// with no pure CDP call (a frame switch, a JavaScript click, an alert, ...),
    /// an unknown action, or one missing an argument becomes a `// skipped: ...`
    /// comment, so a gap in the program is never silent.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::api::recorder::{ActionRecorder, RecordedCommand};
    ///
    /// let mut recorder = ActionRecorder::default();
    /// recorder.record(RecordedCommand::Open { url: "https://example.com".to_owned() });
    /// recorder.record(RecordedCommand::Click { selector: "#go".to_owned() });
    ///
    /// let program = recorder.to_cdp_script();
    /// assert!(program.contains("page.goto(\"https://example.com\").await?;"));
    /// assert!(program.contains("page.locator(\"#go\").click().await?;"));
    /// ```
    #[must_use]
    pub fn to_cdp_script(&self) -> String {
        cdp::program(&self.actions, "#[tokio::main]\nasync fn main()")
    }

    /// Generates a `#[tokio::test]` async function for the pure CDP engine from
    /// the recording. See [`to_cdp_script`](Self::to_cdp_script) for the calls
    /// and for actions that cannot be generated.
    #[must_use]
    pub fn to_cdp_test(&self, test_name: &str) -> String {
        let entry = format!("#[tokio::test]\nasync fn {}()", rust_identifier(test_name));
        cdp::program(&self.actions, &entry)
    }

    /// Writes the recording as a pure CDP test file into `dir/{name}.rs`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if `name` is empty or
    /// contains a path separator, and [`ErrorKind::Io`](crate::ErrorKind::Io) if the file
    /// cannot be written.
    pub fn save_recording_as_cdp_test(
        &self,
        dir: &Path,
        name: &str,
    ) -> Result<PathBuf, SeleniumBaseError> {
        check_file_name(name)?;
        std::fs::create_dir_all(dir)?;
        let path = dir.join(format!("{name}.rs"));
        std::fs::write(&path, self.to_cdp_test(name))?;
        Ok(path)
    }

    fn write_actions(&self, out: &mut String) {
        for action in &self.actions {
            match rust_call(&action.command) {
                Ok(call) => line(out, &call),
                // `{:?}` keeps a hostile name from ending the comment.
                Err(reason) => line(out, &format!("// skipped: {reason}")),
            }
        }
    }
}

/// The Gherkin step (without its keyword) that replays `action`, or why there
/// is none.
fn gherkin_step(action: &RecordedAction) -> Result<String, String> {
    use RecordedCommand as C;
    let command = &action.command;
    let name = command.name();
    // Python quotes an argument with " and, for one that has a ", with '. An
    // argument with both, or a line break, would end the step early.
    let plain = |text: &str, what: &str| -> Result<String, String> {
        if text.contains(['\n', '\r']) || (text.contains('"') && text.contains('\'')) {
            Err(format!(
                "{name}: the {what} {text:?} has both kinds of quote or a line break"
            ))
        } else if text.contains('"') {
            Ok(format!("'{text}'"))
        } else {
            Ok(format!("\"{text}\""))
        }
    };
    match command {
        C::Open { url } | C::Goto { url } | C::GotoIfNotUrl { url } => {
            Ok(format!("Open {}", plain(url, "URL")?))
        }
        C::Click { selector } => Ok(format!("Click {}", plain(selector, "selector")?)),
        C::TypeText { selector, text } => {
            // The step's pattern is `Type "(.+?)" into "(.+?)"`: no text, no match.
            if text.contains(SECRET_PLACEHOLDER) {
                return Err(format!(
                    "{name}: the text is a password, which a feature file does not keep"
                ));
            }
            if text.is_empty() {
                return Err(format!(
                    "{name}: the text is empty, and the Type step needs at least one character"
                ));
            }
            Ok(format!(
                "Type {} into {}",
                plain(text, "text")?,
                plain(selector, "selector")?
            ))
        }
        C::GoBack => Ok("Go back".to_owned()),
        C::GoForward => Ok("Go forward".to_owned()),
        C::Malformed { error, .. } => Err(error.to_string()),
        // The name is whatever was recorded. Written plainly, a line break in it would end the
        // `# skipped:` comment and start a Scenario or a step, so it is escaped.
        _ => Err(format!(
            "{}: no Gherkin step for this action",
            name.escape_debug()
        )),
    }
}

/// A list of recorded actions that can be saved, loaded and replayed.
///
/// The actions come from a recording (`BaseCase::recorder_session` turns the
/// `BaseCase` calls of a test into one, and [`ActionRecorder::from_raw_actions`]
/// the actions of a person in Recorder Mode), from a file
/// ([`load`](RecorderSession::load)), or from [`push`](RecorderSession::push).
/// A session is written as JSON or YAML ([`save`](RecorderSession::save)), as a
/// Rust test ([`to_action_recorder`](RecorderSession::to_action_recorder)), and
/// run again with `replay`.
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use seleniumbase_rs::api::recorder::{RecordedCommand, RecorderSession};
///
/// let mut session = RecorderSession::new();
/// session.push(RecordedCommand::Open { url: "https://example.com".to_owned() });
/// session.push(RecordedCommand::Click { selector: "#submit".to_owned() });
/// assert_eq!(session.actions().len(), 2);
/// assert!(session.to_json()?.contains("https://example.com"));
/// assert!(session.to_yaml().contains("click"));
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, Default, Serialize)]
pub struct RecorderSession {
    actions: Vec<RecordedAction>,
}

impl RecorderSession {
    /// Creates an empty recording session.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a session pre-populated with previously recorded actions.
    #[must_use]
    pub fn from_actions(actions: Vec<RecordedAction>) -> Self {
        Self { actions }
    }

    /// Returns the recorded actions in capture order.
    #[must_use]
    pub fn actions(&self) -> &[RecordedAction] {
        &self.actions
    }

    /// Consumes the session and returns the recorded actions.
    #[must_use]
    pub fn into_actions(self) -> Vec<RecordedAction> {
        self.actions
    }

    /// Returns `true` when nothing has been recorded yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    /// Returns the number of recorded actions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.actions.len()
    }

    /// Appends an action to the recording without touching the browser.
    pub fn push(&mut self, command: RecordedCommand) {
        self.actions.push(RecordedAction::new(command));
    }

    /// Converts the recording into an [`ActionRecorder`] so it can be exported
    /// as Rust source.
    #[must_use]
    pub fn to_action_recorder(&self) -> ActionRecorder {
        ActionRecorder {
            actions: self.actions.clone(),
        }
    }

    /// Serializes the recording as pretty-printed JSON.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if
    /// serialization fails.
    pub fn to_json(&self) -> Result<String, SeleniumBaseError> {
        serde_json::to_string_pretty(&self.actions).map_err(|e| {
            SeleniumBaseError::invalid_config(format!("failed to serialize recording: {e:#}"))
                .with_source(e)
        })
    }

    /// Serializes the recording as a YAML action list.
    #[must_use]
    pub fn to_yaml(&self) -> String {
        if self.actions.is_empty() {
            return "[]\n".to_owned();
        }
        let mut out = String::new();
        for action in &self.actions {
            let (target, value) = action.command.parts();
            out.push_str(&format!("- name: {}\n", yaml_scalar(action.command.name())));
            if let Some(target) = target {
                out.push_str(&format!("  target: {}\n", yaml_scalar(&target)));
            }
            if let Some(value) = value {
                out.push_str(&format!("  value: {}\n", yaml_scalar(&value)));
            }
            out.push_str(&format!("  timestamp_ms: {}\n", action.timestamp_ms));
        }
        out
    }

    /// Writes the recording to `path`. A `.rs` extension writes a Rust test named after the file, a `.yaml`/`.yml` extension selects YAML,
    /// anything else writes JSON.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if creating directories
    /// or writing `path` fails, or [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig)
    /// if JSON serialization fails.
    pub fn save(&self, path: &Path) -> Result<PathBuf, SeleniumBaseError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let data = if is_yaml_path(path) {
            self.to_yaml()
        } else if is_rust_path(path) {
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("recorded_test");
            self.to_action_recorder().to_rust_test(stem)
        } else {
            self.to_json()?
        };
        std::fs::write(path, data)?;
        Ok(path.to_path_buf())
    }

    /// Loads a recorded action list from a file written by [`Self::save`].
    ///
    /// A `.yaml`/`.yml` extension selects YAML, anything else JSON, the same
    /// choice [`save`](Self::save) makes.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if the file cannot be read, and
    /// [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if it is not a recording.
    pub fn load(path: &Path) -> Result<Vec<RecordedAction>, SeleniumBaseError> {
        let raw = std::fs::read_to_string(path)?;
        if is_yaml_path(path) {
            Self::parse_yaml(&raw)
        } else {
            Self::parse_json(&raw)
        }
    }

    /// Loads a recorded action list from a file written by [`Self::save`].
    ///
    /// The name is from when only JSON was written. It now does what
    /// [`load`](Self::load) does, so a `.yaml` recording replays too.
    ///
    /// # Errors
    ///
    /// See [`load`](Self::load).
    pub fn load_json(path: &Path) -> Result<Vec<RecordedAction>, SeleniumBaseError> {
        Self::load(path)
    }

    /// Parses the YAML that [`to_yaml`](Self::to_yaml) writes.
    ///
    /// Only that format is understood: a list of items with `name`, `target`,
    /// `value` and `timestamp_ms` keys, whose strings are double-quoted. It is
    /// not a general YAML parser.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) naming the line that is
    /// not understood.
    pub fn parse_yaml(raw: &str) -> Result<Vec<RecordedAction>, SeleniumBaseError> {
        let bad = |number: usize, why: &str| {
            SeleniumBaseError::invalid_config(format!("recording line {number}: {why}"))
        };
        let mut items: Vec<WireAction> = Vec::new();
        for (index, text) in raw.lines().enumerate() {
            let number = index + 1;
            let trimmed = text.trim_end();
            if trimmed.is_empty() || trimmed.trim_start().starts_with('#') || trimmed == "[]" {
                continue;
            }
            let entry = if let Some(rest) = trimmed.strip_prefix("- ") {
                items.push(WireAction {
                    name: String::new(),
                    target: None,
                    value: None,
                    timestamp_ms: 0,
                });
                rest
            } else if trimmed.starts_with("  ") {
                trimmed.trim_start()
            } else {
                return Err(bad(number, "expected `- name: ...` or an indented key"));
            };
            let Some(item) = items.last_mut() else {
                return Err(bad(number, "a key before the first `- ` item"));
            };
            let (key, scalar) = entry
                .split_once(": ")
                .ok_or_else(|| bad(number, "expected `key: value`"))?;
            let string = || {
                serde_json::from_str::<Option<String>>(scalar).map_err(|error| {
                    bad(number, "expected a double-quoted string").with_source(error)
                })
            };
            match key {
                "name" => item.name = string()?.unwrap_or_default(),
                "target" => item.target = string()?,
                "value" => item.value = string()?,
                "timestamp_ms" => {
                    item.timestamp_ms = scalar.parse().map_err(|error| {
                        bad(number, "expected a whole number").with_source(error)
                    })?;
                }
                other => return Err(bad(number, &format!("unknown key `{other}`"))),
            }
        }
        if let Some(position) = items.iter().position(|item| item.name.is_empty()) {
            return Err(SeleniumBaseError::invalid_config(format!(
                "recording item {} has no name",
                position + 1
            )));
        }
        Ok(items.into_iter().map(RecordedAction::from).collect())
    }

    /// Parses a recorded action list from JSON text.
    ///
    /// Both a bare array and an object with an `actions` key are accepted.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if
    /// `raw` is not valid recorded-actions JSON.
    pub fn parse_json(raw: &str) -> Result<Vec<RecordedAction>, SeleniumBaseError> {
        if let Ok(actions) = serde_json::from_str::<Vec<RecordedAction>>(raw) {
            return Ok(actions);
        }
        let recorder: ActionRecorder = serde_json::from_str(raw).map_err(|e| {
            SeleniumBaseError::invalid_config(format!("failed to parse recorded actions: {e:#}"))
                .with_source(e)
        })?;
        Ok(recorder.actions)
    }
}

fn yaml_scalar(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| format!("{value:?}"))
}

/// Whether `path` names a Rust source file, by its extension.
fn is_rust_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
}

/// Whether `path` names a YAML file, by its extension.
fn is_yaml_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml"))
}
