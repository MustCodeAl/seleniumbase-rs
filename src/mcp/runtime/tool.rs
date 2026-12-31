//! Tool definitions: arguments, results and errors.

use std::fmt::{self, Write as _};
use std::time::Duration;

use rmcp::model::ToolAnnotations;
use serde_json::{Map, Value};

use crate::error::{SeleniumBaseError, closest_match};
use crate::utils::selectors::Selector;

/// The longest wait or pause a single call may ask for, in seconds.
///
/// A model chooses these numbers, and one call holds the browser for its
/// whole duration, so they are bounded.
pub(crate) const MAX_SECONDS: f64 = 3600.0;

/// The result of a tool call.
#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    /// Plain text, such as a confirmation.
    Text(String),
    /// Structured data, rendered as indented JSON.
    Json(Value),
    /// Text written for the model to read, and the same facts as an object.
    ///
    /// The text is what the client shows; `data` is sent as `structuredContent`
    /// so a program can read it without parsing the text. Page tools use it
    /// when their text is a compact outline, not indented JSON.
    Structured {
        /// What the model reads.
        text: String,
        /// The same result as a JSON object.
        data: Value,
    },
}

impl Output {
    #[cfg(test)]
    pub(crate) fn render(&self) -> String {
        match self {
            Self::Text(text) | Self::Structured { text, .. } | Self::Json(Value::String(text)) => {
                text.clone()
            }
            Self::Json(value) => {
                serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
            }
        }
    }

    /// Consumes this output into its rendered text and optional structured JSON
    /// object without cloning the underlying `Value` tree.
    pub(crate) fn into_rendered_and_structured(self) -> (String, Option<Value>) {
        match self {
            Self::Text(text) | Self::Json(Value::String(text)) => (text, None),
            Self::Json(value) => {
                let text =
                    serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string());
                let structured = value.is_object().then_some(value);
                (text, structured)
            }
            Self::Structured { text, data } => {
                let structured = data.is_object().then_some(data);
                (text, structured)
            }
        }
    }

    /// The text of a [`Text`](Self::Text) output, for assertions in tests.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) | Self::Structured { text, .. } => Some(text),
            Self::Json(_) => None,
        }
    }

    /// The value of a [`Json`](Self::Json) output, for assertions in tests.
    #[must_use]
    pub fn as_json(&self) -> Option<&Value> {
        match self {
            Self::Json(value) | Self::Structured { data: value, .. } => Some(value),
            Self::Text(_) => None,
        }
    }
}

impl From<String> for Output {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<&str> for Output {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<Value> for Output {
    fn from(value: Value) -> Self {
        Self::Json(value)
    }
}

/// Why a tool call did not succeed.
///
/// These become error results the model can read and react to, not protocol
/// failures: a mistyped selector should be fixable by the next call.
#[derive(Debug)]
#[non_exhaustive]
pub enum ToolError {
    /// No tool has that name.
    UnknownTool(String),
    /// An argument is missing or has the wrong type.
    InvalidArgument {
        /// The argument name.
        name: String,
        /// What was wrong with it.
        reason: String,
    },
    /// A browser tool was called before `start_browser`.
    NoBrowser,
    /// The server's configuration forbids the request.
    Refused(String),
    /// The browser operation itself failed.
    Failed(SeleniumBaseError),
}

impl ToolError {
    /// An argument error naming the offending argument.
    #[must_use]
    pub fn invalid(name: &str, reason: impl Into<String>) -> Self {
        Self::InvalidArgument {
            name: name.to_owned(),
            reason: reason.into(),
        }
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownTool(name) => write!(f, "unknown tool: {name}"),
            Self::InvalidArgument { name, reason } => {
                write!(f, "invalid argument '{name}': {reason}")
            }
            Self::NoBrowser => {
                f.write_str("no browser session is running; call start_browser first")
            }
            Self::Refused(why) => write!(f, "refused: {why}"),
            Self::Failed(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ToolError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Failed(error) => Some(error),
            _ => None,
        }
    }
}

impl From<SeleniumBaseError> for ToolError {
    fn from(error: SeleniumBaseError) -> Self {
        Self::Failed(error)
    }
}

/// The arguments of one call, with typed accessors that name the argument in
/// every error.
#[derive(Debug, Clone, Default)]
pub struct Args(Map<String, Value>);

/// `text` if it is a selector no engine refuses (see [`Selector::check`]),
/// else an argument error naming `name`.
fn checked_selector<'a>(name: &str, text: &'a str) -> Result<&'a str, ToolError> {
    text.parse::<Selector>()
        .map_err(|error| ToolError::invalid(name, format!("{error:#}")))?;
    Ok(text)
}

impl Args {
    /// Wraps a JSON object of arguments.
    #[must_use]
    pub fn new(map: Map<String, Value>) -> Self {
        Self(map)
    }

    /// Moves the value of argument `from` to `to`, if `from` was given.
    pub(crate) fn rename(&mut self, from: &str, to: &str) {
        if let Some(value) = self.0.remove(from) {
            self.0.insert(to.to_owned(), value);
        }
    }

    fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name).filter(|value| !value.is_null())
    }

    /// The raw JSON value of an argument, for the ones that are objects or lists.
    /// A `null` counts as absent.
    pub(crate) fn value(&self, name: &str) -> Option<&Value> {
        self.get(name)
    }

    /// A required string.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::InvalidArgument`] if it is missing or not a string.
    pub fn str(&self, name: &str) -> Result<&str, ToolError> {
        self.opt_str(name)?
            .ok_or_else(|| ToolError::invalid(name, "this argument is required"))
    }

    /// A required selector, read the strict way (`Selector`'s `FromStr`), so
    /// an empty selector, or CSS that ends on `::shadow`, is refused at the
    /// argument and not at first use. The wire stays a string.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::InvalidArgument`] if it is missing, not a string,
    /// or refused by [`Selector::check`].
    pub fn selector(&self, name: &str) -> Result<Selector, ToolError> {
        self.str(name)?
            .parse::<Selector>()
            .map_err(|error| ToolError::invalid(name, format!("{error:#}")))
    }

    /// A selector, or `default` when omitted, read as [`selector`](Self::selector)
    /// reads one.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::InvalidArgument`] if it is present but not a string,
    /// or refused by [`Selector::check`].
    pub fn selector_or(&self, name: &str, default: &str) -> Result<Selector, ToolError> {
        self.str_or(name, default)?
            .parse::<Selector>()
            .map_err(|error| ToolError::invalid(name, format!("{error:#}")))
    }

    /// A required selector, as written, after the strict check of
    /// [`selector`](Self::selector): for a tool that hands the text on to a
    /// method that reads it as a selector, so an empty selector is refused at
    /// the argument all the same.
    ///
    /// # Errors
    ///
    /// As [`selector`](Self::selector).
    pub(crate) fn selector_text(&self, name: &str) -> Result<&str, ToolError> {
        checked_selector(name, self.str(name)?)
    }

    /// [`selector_text`](Self::selector_text), or `default` when omitted.
    ///
    /// # Errors
    ///
    /// As [`selector`](Self::selector).
    pub(crate) fn selector_text_or<'a>(
        &'a self,
        name: &str,
        default: &'a str,
    ) -> Result<&'a str, ToolError> {
        checked_selector(name, self.str_or(name, default)?)
    }

    /// An optional string.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::InvalidArgument`] if it is present but not a string.
    pub fn opt_str(&self, name: &str) -> Result<Option<&str>, ToolError> {
        match self.get(name) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text)),
            Some(_) => Err(ToolError::invalid(name, "expected a string")),
        }
    }

    /// A string, or `default` when omitted.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::InvalidArgument`] if it is present but not a string.
    pub fn str_or<'a>(&'a self, name: &str, default: &'a str) -> Result<&'a str, ToolError> {
        Ok(self.opt_str(name)?.unwrap_or(default))
    }

    /// A string, number or boolean, as text. For arguments such as a select
    /// option that clients send as either `"2"` or `2`.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::InvalidArgument`] if it is missing or not a scalar.
    pub fn scalar(&self, name: &str) -> Result<String, ToolError> {
        match self.get(name) {
            Some(Value::String(text)) => Ok(text.clone()),
            Some(Value::Number(number)) => Ok(number.to_string()),
            Some(Value::Bool(flag)) => Ok(flag.to_string()),
            Some(_) => Err(ToolError::invalid(name, "expected a string or a number")),
            None => Err(ToolError::invalid(name, "this argument is required")),
        }
    }

    /// A number of seconds, or `default` when omitted.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::InvalidArgument`] if it is not a number, or is negative.
    pub fn seconds_or(&self, name: &str, default: f64) -> Result<Duration, ToolError> {
        let seconds = match self.get(name) {
            None => default,
            Some(value) => value
                .as_f64()
                .ok_or_else(|| ToolError::invalid(name, "expected a number of seconds"))?,
        };
        if !seconds.is_finite() || !(0.0..=MAX_SECONDS).contains(&seconds) {
            return Err(ToolError::invalid(
                name,
                format!("must be between 0 and {MAX_SECONDS} seconds"),
            ));
        }
        Ok(Duration::from_secs_f64(seconds))
    }

    /// An optional whole number.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::InvalidArgument`] if it is present but not a whole number.
    pub fn opt_i64(&self, name: &str) -> Result<Option<i64>, ToolError> {
        match self.get(name) {
            None => Ok(None),
            Some(value) => value
                .as_i64()
                .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
                .map(Some)
                .ok_or_else(|| ToolError::invalid(name, "expected a whole number")),
        }
    }

    /// An optional non-negative whole number.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::InvalidArgument`] if it is present but not one.
    pub fn opt_usize(&self, name: &str) -> Result<Option<usize>, ToolError> {
        match self.opt_i64(name)? {
            None => Ok(None),
            Some(n) => usize::try_from(n)
                .ok()
                .map(Some)
                .ok_or_else(|| ToolError::invalid(name, "expected a non-negative whole number")),
        }
    }

    /// A whole number, or `default` when omitted.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::InvalidArgument`] if it is not a whole number.
    pub fn i64_or(&self, name: &str, default: i64) -> Result<i64, ToolError> {
        Ok(self.opt_i64(name)?.unwrap_or(default))
    }

    /// An optional finite floating-point number.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::InvalidArgument`] if it is present but not a finite number.
    pub fn opt_f64(&self, name: &str) -> Result<Option<f64>, ToolError> {
        match self.get(name) {
            None => Ok(None),
            Some(value) => value
                .as_f64()
                .filter(|number| number.is_finite())
                .map(Some)
                .ok_or_else(|| ToolError::invalid(name, "expected a finite number")),
        }
    }

    /// An optional boolean, so that "unset" stays distinct from `false`.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::InvalidArgument`] if it is present but not a boolean.
    pub fn opt_bool(&self, name: &str) -> Result<Option<bool>, ToolError> {
        match self.get(name) {
            None => Ok(None),
            Some(Value::Bool(flag)) => Ok(Some(*flag)),
            Some(_) => Err(ToolError::invalid(name, "expected true or false")),
        }
    }

    /// A boolean, or `default` when omitted.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::InvalidArgument`] if it is not a boolean.
    pub fn bool_or(&self, name: &str, default: bool) -> Result<bool, ToolError> {
        Ok(self.opt_bool(name)?.unwrap_or(default))
    }

    /// A string that must be one of `allowed`, or `default` when omitted.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::InvalidArgument`] listing the allowed values, and
    /// the closest one when the given value looks like a typo of it.
    pub fn choice<'a>(
        &self,
        name: &str,
        allowed: &[&'a str],
        default: &'a str,
    ) -> Result<&'a str, ToolError> {
        match self.opt_str(name)? {
            None => Ok(default),
            Some(given) => allowed
                .iter()
                .copied()
                .find(|option| *option == given)
                .ok_or_else(|| {
                    let mut reason =
                        format!("expected one of {}, got {given:?}", allowed.join(", "));
                    if let Some(near) = closest_match(given, allowed.iter().copied()) {
                        let _ = write!(reason, "; did you mean {near:?}?");
                    }
                    ToolError::invalid(name, reason)
                }),
        }
    }
}

/// What a tool does to the world, as MCP annotation hints.
///
/// Clients use these to decide what to confirm with the user. They describe
/// the tool and are not enforced. A tool whose actions differ in kind, such as
/// one that can both read and navigate, uses [`Mixed`](Self::Mixed): no single
/// answer would be honest, so only its title is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Effect {
    /// Reads from the open web without changing anything.
    Observe,
    /// Looks at this machine or the server itself without changing anything.
    Inspect,
    /// Changes the page or the session. Repeating it may repeat the change.
    Act,
    /// Changes the session in a way that repeating it does not compound.
    Set,
    /// Writes local files, possibly replacing existing ones.
    Overwrite,
    /// Downloads files from the network into a local cache, replacing what is
    /// there. Repeating it leaves the same result.
    Fetch,
    /// Actions of different kinds behind one tool.
    Mixed,
}

impl Effect {
    pub(crate) fn annotations(self, title: &str) -> ToolAnnotations {
        let base = ToolAnnotations::with_title(title);
        match self {
            Self::Observe => base
                .read_only(true)
                .destructive(false)
                .idempotent(true)
                .open_world(true),
            Self::Inspect => base
                .read_only(true)
                .destructive(false)
                .idempotent(true)
                .open_world(false),
            Self::Act => base
                .read_only(false)
                .destructive(false)
                .idempotent(false)
                .open_world(true),
            Self::Set => base
                .read_only(false)
                .destructive(false)
                .idempotent(true)
                .open_world(true),
            Self::Overwrite => base
                .read_only(false)
                .destructive(true)
                .idempotent(false)
                .open_world(false),
            Self::Fetch => base
                .read_only(false)
                .destructive(true)
                .idempotent(true)
                .open_world(true),
            Self::Mixed => base,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn args(v: Value) -> Args {
        let Value::Object(map) = v else {
            panic!("tool arguments are an object")
        };
        Args::new(map)
    }

    #[test]
    fn a_required_string_names_the_argument_when_it_is_missing_or_mistyped() {
        let a = args(json!({ "n": 3 }));
        assert!(matches!(
            a.str("missing"),
            Err(ToolError::InvalidArgument { name, .. }) if name == "missing"
        ));
        assert!(matches!(
            a.str("n"),
            Err(ToolError::InvalidArgument { name, .. }) if name == "n"
        ));
        assert_eq!(
            args(json!({ "s": "x" }))
                .str("s")
                .expect("str should succeed"),
            "x"
        );
    }

    #[test]
    fn null_counts_as_absent_so_clients_may_send_it_for_unset_options() {
        let a = args(json!({ "s": null, "b": null }));
        assert_eq!(a.opt_str("s").expect("opt str should succeed"), None);
        assert_eq!(a.opt_bool("b").expect("opt bool should succeed"), None);
        assert_eq!(
            a.str_or("s", "fallback").expect("str or should succeed"),
            "fallback"
        );
    }

    #[test]
    fn seconds_accept_fractions_and_reject_negative_huge_and_non_numbers() {
        assert_eq!(
            args(json!({ "t": 0.5 }))
                .seconds_or("t", 9.0)
                .expect("seconds or should succeed"),
            Duration::from_millis(500)
        );
        assert_eq!(
            args(json!({}))
                .seconds_or("t", 2.0)
                .expect("seconds or should succeed"),
            Duration::from_secs(2)
        );
        for bad in [
            json!({ "t": -1 }),
            json!({ "t": 1.0e9 }),
            json!({ "t": "soon" }),
        ] {
            assert!(
                matches!(
                    args(bad.clone()).seconds_or("t", 1.0),
                    Err(ToolError::InvalidArgument { .. })
                ),
                "{bad} should be rejected"
            );
        }
        assert!(
            args(json!({ "t": MAX_SECONDS }))
                .seconds_or("t", 1.0)
                .is_ok(),
            "the limit itself is allowed"
        );
    }

    #[test]
    fn whole_numbers_come_from_numbers_or_numeric_strings() {
        assert_eq!(
            args(json!({ "n": 4 }))
                .opt_i64("n")
                .expect("opt i64 should succeed"),
            Some(4)
        );
        assert_eq!(
            args(json!({ "n": " 7 " }))
                .opt_i64("n")
                .expect("opt i64 should succeed"),
            Some(7)
        );
        assert!(args(json!({ "n": "seven" })).opt_i64("n").is_err());
        assert!(args(json!({ "n": 1.5 })).opt_i64("n").is_err());
        assert!(
            args(json!({ "n": -1 })).opt_usize("n").is_err(),
            "a count cannot be negative"
        );
    }

    #[test]
    fn a_scalar_accepts_strings_and_numbers_but_not_structures() {
        assert_eq!(
            args(json!({ "v": "2" }))
                .scalar("v")
                .expect("scalar should succeed"),
            "2"
        );
        assert_eq!(
            args(json!({ "v": 2 }))
                .scalar("v")
                .expect("scalar should succeed"),
            "2"
        );
        assert!(args(json!({ "v": [1] })).scalar("v").is_err());
        assert!(args(json!({})).scalar("v").is_err());
    }

    #[test]
    fn a_choice_falls_back_to_its_default_and_lists_the_options_on_error() {
        let a = args(json!({ "mode": "b" }));
        assert_eq!(
            a.choice("mode", &["a", "b"], "a")
                .expect("choice should succeed"),
            "b"
        );
        assert_eq!(
            a.choice("other", &["a", "b"], "a")
                .expect("choice should succeed"),
            "a"
        );
        let error = args(json!({ "mode": "z" }))
            .choice("mode", &["a", "b"], "a")
            .expect_err("choice should fail");
        let message = error.to_string();
        assert!(
            message.contains("mode") && message.contains("a, b") && message.contains('z'),
            "{message}"
        );
    }

    #[test]
    fn a_mistyped_choice_is_answered_with_the_nearest_option() {
        let error = args(json!({ "action": "hovr" }))
            .choice(
                "action",
                &["hover", "hover_and_click", "drag_and_drop"],
                "hover",
            )
            .expect_err("choice should fail")
            .to_string();
        assert!(error.ends_with("did you mean \"hover\"?"), "{error}");

        let far = args(json!({ "action": "explode" }))
            .choice("action", &["hover", "drag_and_drop"], "hover")
            .expect_err("choice should fail")
            .to_string();
        assert!(!far.contains("did you mean"), "{far}");
    }

    #[test]
    fn renaming_moves_a_value_and_leaves_other_arguments_alone() {
        let selector = "#c";
        let mut a = args(json!({ "dropdown_selector": selector, "option": "x" }));
        a.rename("dropdown_selector", "selector");
        assert_eq!(a.str("selector").expect("str should succeed"), "#c");
        assert!(
            a.opt_str("dropdown_selector")
                .expect("opt str should succeed")
                .is_none()
        );
        assert_eq!(a.str("option").expect("str should succeed"), "x");
        a.rename("absent", "anything");
        assert!(
            a.opt_str("anything")
                .expect("opt str should succeed")
                .is_none()
        );
    }

    #[test]
    fn json_text_renders_bare_and_structures_render_indented() {
        assert_eq!(Output::Json(json!("plain")).render(), "plain");
        assert_eq!(Output::Text("t".into()).render(), "t");
        assert_eq!(Output::Json(json!(true)).render(), "true");
        assert!(
            Output::Json(json!({ "a": 1 }))
                .render()
                .contains("\n  \"a\": 1")
        );
    }

    #[test]
    fn effects_map_to_honest_annotations() {
        let observe = Effect::Observe.annotations("T");
        assert_eq!(observe.read_only_hint, Some(true));
        assert_eq!(observe.title.as_deref(), Some("T"));
        let overwrite = Effect::Overwrite.annotations("T");
        assert_eq!(
            (overwrite.read_only_hint, overwrite.destructive_hint),
            (Some(false), Some(true))
        );
        let fetch = Effect::Fetch.annotations("T");
        assert_eq!(
            (
                fetch.read_only_hint,
                fetch.destructive_hint,
                fetch.idempotent_hint,
                fetch.open_world_hint
            ),
            (Some(false), Some(true), Some(true), Some(true))
        );
        let mixed = Effect::Mixed.annotations("T");
        assert_eq!(
            (
                mixed.read_only_hint,
                mixed.destructive_hint,
                mixed.idempotent_hint
            ),
            (None, None, None)
        );
    }
}
