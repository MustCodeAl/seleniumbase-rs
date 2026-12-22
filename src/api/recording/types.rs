//! Core value types, secret handling, and identifier formatting shared across the recording pipeline.

use serde::{Deserialize, Serialize};

use super::command::RecordedCommand;
use crate::SeleniumBaseError;

/// A single recorded browser action.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(from = "WireAction", into = "WireAction")]
pub struct RecordedAction {
    /// What the action does.
    pub command: RecordedCommand,
    /// Unix timestamp in milliseconds when the action was recorded.
    pub timestamp_ms: u128,
}

/// The form of a [`RecordedAction`] in a saved recording and in the page
/// script's output: `name`, `target`, `value` and `timestamp_ms`. It is the
/// only form in which an action is told from its name
/// ([`RecordedCommand::from_parts`]), so a recording written before commands
/// were typed still loads and a saved one reads the same.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct WireAction {
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) target: Option<String>,
    #[serde(default)]
    pub(crate) value: Option<String>,
    #[serde(default)]
    pub(crate) timestamp_ms: u128,
}

impl From<WireAction> for RecordedAction {
    fn from(wire: WireAction) -> Self {
        Self {
            command: RecordedCommand::from_parts(
                &wire.name,
                wire.target.as_deref(),
                wire.value.as_deref(),
            ),
            timestamp_ms: wire.timestamp_ms,
        }
    }
}

impl From<RecordedAction> for WireAction {
    fn from(action: RecordedAction) -> Self {
        let (target, value) = action.command.parts();
        Self {
            name: action.command.name().to_owned(),
            target,
            value,
            timestamp_ms: action.timestamp_ms,
        }
    }
}

impl RecordedAction {
    /// Builds an action with the current wall-clock timestamp.
    #[must_use]
    pub fn new(command: RecordedCommand) -> Self {
        Self {
            command,
            timestamp_ms: now_ms(),
        }
    }
}

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Why `ActionRecorder::try_record` refused an action: it cannot be turned into a line of Rust.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{reason}")]
#[non_exhaustive]
pub struct UnsupportedAction {
    pub(crate) reason: String,
}

impl UnsupportedAction {
    /// What is wrong, as the person who typed the action should read it: an unknown name (with
    /// the closest known one when there is one), or a missing or malformed argument.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

/// Result of replaying one [`RecordedAction`].
#[derive(Clone, Debug, Serialize)]
pub struct ReplayStep {
    /// Action name that was replayed.
    pub name: String,
    /// Human-readable description of the replayed step.
    pub description: String,
    /// Error message when the step failed.
    pub error: Option<String>,
}

impl ReplayStep {
    /// Returns `true` when the step completed without an error.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.error.is_none()
    }
}

/// Summary returned by `RecorderSession::replay`.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ReplayReport {
    /// Per-action results in replay order.
    pub steps: Vec<ReplayStep>,
    /// Number of actions the replay has no call for: an unknown name, or an
    /// action the recording does not hold enough of to run.
    pub skipped: usize,
    /// The recorded names of the skipped actions, in replay order.
    pub skipped_names: Vec<String>,
}

impl ReplayReport {
    /// Returns the number of steps that failed.
    #[must_use]
    pub fn failed(&self) -> usize {
        self.steps.iter().filter(|step| !step.passed()).count()
    }

    /// Returns the number of steps that passed.
    #[must_use]
    pub fn passed(&self) -> usize {
        self.steps.iter().filter(|step| step.passed()).count()
    }

    /// Returns `true` when every replayed step succeeded.
    #[must_use]
    pub fn is_success(&self) -> bool {
        self.failed() == 0
    }
}

/// Rejects a file name that is empty or would leave the folder it is saved in.
pub(crate) fn check_file_name(name: &str) -> Result<(), SeleniumBaseError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\'])
        || name.contains('\0')
    {
        return Err(SeleniumBaseError::invalid_config(format!(
            "'{name}' is not a usable test file name: it must be non-empty and contain no path separator"
        )));
    }
    Ok(())
}

/// A string as a Rust literal.
pub(crate) fn literal(text: &str) -> String {
    format!("{text:?}")
}

pub(crate) fn line(out: &mut String, content: &str) {
    out.push_str("    ");
    out.push_str(content);
    out.push('\n');
}

/// Words that cannot name a function, in any edition (`gen` is reserved from
/// 2024, and the test may be compiled there).
const KEYWORDS: &[&str] = &[
    "Self", "abstract", "as", "async", "await", "become", "box", "break", "const", "continue",
    "crate", "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if",
    "impl", "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub",
    "ref", "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// A name made safe to use as a Rust function name.
pub(crate) fn rust_identifier(name: &str) -> String {
    let mut ident: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if ident.is_empty() || ident == "_" {
        return "recorded_test".to_owned();
    }
    if ident.starts_with(|c: char| c.is_ascii_digit()) {
        ident.insert(0, '_');
    }
    if KEYWORDS.contains(&ident.as_str()) {
        ident.push('_');
    }
    ident
}

/// What a recording holds in place of a password that was typed in the
/// browser. The password is not written to the file: a generated test reads it
/// from the `SB_RECORDED_SECRET` environment variable, and so does a replay.
/// Set `SB_REC_KEEP_SECRETS=true` before recording to keep the typed text.
pub(crate) const SECRET_PLACEHOLDER: &str = "{{SB_RECORDED_SECRET}}";

/// The environment variable that holds the password [`SECRET_PLACEHOLDER`]
/// stands for.
pub(crate) const SECRET_VARIABLE: &str = "SB_RECORDED_SECRET";

/// The lines every generated rstest test starts with: the `rstest` attribute
/// the `sb` fixture with its handle and the Tokio runtime behind `#[tokio::test]`,
/// all imported from `seleniumbase_rs` so a project needs no `rstest` or `tokio`
/// line in its manifest. They are in one place so that a
/// change of the fixture's path is a change here.
pub(crate) const RSTEST_PRELUDE: &str =
    "use seleniumbase_rs::testing::{rstest, sb, Sb};\nuse seleniumbase_rs::{tokio, Result};\n";

/// The password a recording stands for, read from `SB_RECORDED_SECRET`: what a
/// generated test types in place of a password that was typed into the browser
/// while recording.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) when the variable is not set.
pub fn recorded_secret() -> Result<String, SeleniumBaseError> {
    match std::env::var(SECRET_VARIABLE) {
        Ok(value) => Ok(value),
        Err(std::env::VarError::NotPresent) => Err(SeleniumBaseError::invalid_config(format!(
            "the recording holds a password; set {SECRET_VARIABLE} to type it"
        ))),
        Err(std::env::VarError::NotUnicode(_)) => Err(SeleniumBaseError::invalid_config(format!(
            "the recording holds a password, but {SECRET_VARIABLE} is not valid UTF-8"
        ))),
    }
}

/// Whether `SB_REC_KEEP_SECRETS` asks for typed passwords to be recorded as
/// typed.
pub(crate) fn keep_secrets() -> bool {
    keep_secrets_in(|name| std::env::var(name).ok())
}

/// [`keep_secrets`] for the variables `var` reports.
pub(crate) fn keep_secrets_in(var: impl Fn(&str) -> Option<String>) -> bool {
    var("SB_REC_KEEP_SECRETS")
        .map(|value| value.trim().to_owned())
        .is_some_and(|value| value.eq_ignore_ascii_case("true") || value == "1")
}

/// The Rust expression for a recorded text: a string literal, or, for the
/// placeholder of a typed password, the environment variable that holds it.
pub(crate) fn text_argument(text: &str) -> String {
    match text.strip_prefix(SECRET_PLACEHOLDER) {
        Some("") => format!("&std::env::var({})?", literal(SECRET_VARIABLE)),
        Some(rest) => format!(
            "&format!(\"{{}}{{}}\", std::env::var({})?, {})",
            literal(SECRET_VARIABLE),
            literal(rest)
        ),
        None => literal(text),
    }
}

/// The text to type for a recorded `text`: the password in `SB_RECORDED_SECRET`
/// for the placeholder of a typed password, `text` itself for anything else.
pub(crate) fn revealed(text: &str) -> Result<String, SeleniumBaseError> {
    let Some(rest) = text.strip_prefix(SECRET_PLACEHOLDER) else {
        return Ok(text.to_owned());
    };
    let secret = recorded_secret()?;
    Ok(format!("{secret}{rest}"))
}
