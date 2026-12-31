//! A bounded log of the tool calls a server has run.
//!
//! The log is what `export_session_as_test` turns into a test and what
//! `capture_debug_bundle` puts in a bug report. It keeps the last
//! [`CAPACITY`] calls, each with its arguments (long text shortened) and a
//! short note of how it ended. A bug report gets each call without the typed
//! text and scripts, and without what a successful call returned.

use std::collections::VecDeque;
use std::fmt::Write as _;

use jiff::ZonedDateTime;

use serde_json::{Map, Value};

use super::failure::shorten;
use super::tool::{Effect, Output, ToolError};

/// How many calls the log keeps; older ones are dropped first.
pub(crate) const CAPACITY: usize = 200;

/// How much of a text argument the log keeps. Long enough for any selector,
/// URL or text a test types.
const ARGUMENT_LIMIT: usize = 2000;

/// How much of a call's result or error the log keeps.
const OUTCOME_LIMIT: usize = 300;

/// Argument names whose values a bug report must not repeat: what a model
/// types into a page can be a password, and a script can carry a token.
const SENSITIVE_ARGUMENTS: [&str; 9] = [
    "text",
    "value",
    "password",
    "secret",
    "token",
    "totp_key",
    "expression",
    "script",
    "proxy",
];

/// `time` as RFC 3339 with its numeric offset and as many fractional digits as it needs, in
/// groups of three: `2026-10-22T15:24:01+02:00`, `2026-10-22T15:24:01.123456+02:00`.
pub(super) fn rfc3339_auto(time: &ZonedDateTime) -> String {
    const NANOS_PER_MS: i32 = 1_000_000;
    const NANOS_PER_US: i32 = 1_000;
    const MS_DIGITS: usize = 3;
    const US_DIGITS: usize = 6;
    const NS_DIGITS: usize = 9;
    let nanos = time.subsec_nanosecond();
    let (digits, divisor) = match nanos {
        0 => (0, 1),
        subsec if subsec % NANOS_PER_MS == 0 => (MS_DIGITS, NANOS_PER_MS),
        subsec if subsec % NANOS_PER_US == 0 => (US_DIGITS, NANOS_PER_US),
        _ => (NS_DIGITS, 1),
    };
    let fraction = if digits == 0 {
        String::new()
    } else {
        format!(".{:0digits$}", nanos / divisor)
    };
    format!(
        "{}{fraction}{}",
        time.strftime("%Y-%m-%dT%H:%M:%S"),
        time.strftime("%:z")
    )
}

/// One tool call and how it ended.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CallRecord {
    /// The tool's name.
    pub(crate) tool: String,
    /// What the tool does to the world.
    pub(crate) effect: Effect,
    /// The arguments, with long text shortened.
    arguments: Map<String, Value>,
    /// Whether the call succeeded.
    pub(crate) ok: bool,
    /// The start of the result, or of the error.
    pub(crate) outcome: String,
    /// How many characters the whole result, or error, had before `outcome` cut it.
    outcome_chars: usize,
    /// When the call ended, as RFC 3339 local time.
    pub(crate) at: String,
    /// How long the call took, in milliseconds; 0 when it was not timed.
    pub(crate) ms: u64,
}

impl CallRecord {
    /// Looks up one recorded argument by `name`.
    pub(crate) fn arg(&self, name: &str) -> Option<&Value> {
        self.arguments.get(name)
    }

    /// A string or numeric argument of this call, if present and non-empty.
    pub(crate) fn arg_text(&self, name: &str) -> Option<String> {
        match self.arguments.get(name) {
            Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
            Some(Value::Number(number)) => Some(number.to_string()),
            _ => None,
        }
    }

    /// Whether boolean argument `name` was passed as `true`.
    pub(crate) fn arg_flag(&self, name: &str) -> bool {
        self.arguments
            .get(name)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Shortens `arguments` for storage in the call journal without cloning
    /// the full map first.
    pub(crate) fn shorten_arguments(arguments: &Map<String, Value>) -> Map<String, Value> {
        if arguments.is_empty() {
            return Map::new();
        }
        arguments
            .iter()
            .map(|(name, value)| (name.clone(), shorten(value, ARGUMENT_LIMIT)))
            .collect()
    }

    /// A record of `tool` called with pre-shortened `arguments`, ending in `result`.
    pub(crate) fn from_result(
        tool: &str,
        effect: Effect,
        arguments: Map<String, Value>,
        result: Result<&Output, &ToolError>,
    ) -> Self {
        let mut writer = BoundedOutcomeWriter::new();
        let ok = result.is_ok();
        match result {
            Ok(
                Output::Text(text)
                | Output::Structured { text, .. }
                | Output::Json(Value::String(text)),
            ) => {
                writer.push_str(text);
            }
            Ok(Output::Json(value)) => {
                if serde_json::to_writer_pretty(&mut writer, value).is_err() {
                    writer = BoundedOutcomeWriter::new();
                    let _ = write!(writer, "{value}");
                }
            }
            Err(error) => {
                let _ = write!(writer, "{error}");
            }
        }
        let (outcome, outcome_chars) = writer.finish();
        Self {
            tool: tool.to_owned(),
            effect,
            arguments,
            ok,
            outcome,
            outcome_chars,
            at: rfc3339_auto(&ZonedDateTime::now()),
            ms: 0,
        }
    }

    /// A record of `tool` called with `arguments`, ending in `outcome`.
    #[cfg(test)]
    pub(crate) fn new(
        tool: &str,
        effect: Effect,
        arguments: &Map<String, Value>,
        ok: bool,
        outcome: &str,
    ) -> Self {
        let arguments = Self::shorten_arguments(arguments);
        let mut kept: String = outcome.chars().take(OUTCOME_LIMIT).collect();
        if kept.len() < outcome.len() {
            kept.push_str("...");
        }
        Self {
            tool: tool.to_owned(),
            effect,
            arguments,
            ok,
            outcome: kept,
            outcome_chars: outcome.chars().count(),
            at: rfc3339_auto(&ZonedDateTime::now()),
            ms: 0,
        }
    }

    /// The record with the time the call took.
    pub(crate) fn with_elapsed(mut self, elapsed: std::time::Duration) -> Self {
        self.ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
        self
    }

    /// The record as JSON for a bug report: the values of arguments that may
    /// hold secrets are replaced by their length, and so is the result of a call
    /// that succeeded, which can be a cookie, a stored token or a page's text.
    /// The error of a call that failed is kept, since it says what went wrong.
    pub(crate) fn redacted(&self) -> Value {
        let arguments: Map<String, Value> = self
            .arguments
            .iter()
            .map(|(name, value)| {
                let value = match value {
                    Value::String(text) if SENSITIVE_ARGUMENTS.contains(&name.as_str()) => {
                        Value::String(format!("[redacted, {} characters]", text.chars().count()))
                    }
                    other => other.clone(),
                };
                (name.clone(), value)
            })
            .collect();
        serde_json::json!({
            "tool": self.tool,
            "arguments": arguments,
            "ok": self.ok,
            "outcome": if self.ok {
                Value::String(format!("[redacted, {} characters]", self.outcome_chars))
            } else {
                Value::Null
            },
            "error": if self.ok { Value::Null } else { Value::String(self.outcome.clone()) },
            "at": self.at,
            "ms": self.ms,
        })
    }
}

/// Bounded writer that keeps up to [`OUTCOME_LIMIT`] Unicode scalar values
/// for journal previews while counting total rendered characters without
/// allocating the full output string.
struct BoundedOutcomeWriter {
    preview: String,
    chars: usize,
    truncated: bool,
    pending: [u8; 4],
    pending_len: usize,
}

impl BoundedOutcomeWriter {
    fn new() -> Self {
        Self {
            preview: String::with_capacity(OUTCOME_LIMIT + 3),
            chars: 0,
            truncated: false,
            pending: [0; 4],
            pending_len: 0,
        }
    }

    fn push_char(&mut self, ch: char) {
        if self.chars < OUTCOME_LIMIT {
            self.preview.push(ch);
        } else {
            self.truncated = true;
        }
        self.chars += 1;
    }

    fn push_str(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        if self.chars >= OUTCOME_LIMIT {
            self.truncated = true;
            self.chars += s.chars().count();
            return;
        }
        for ch in s.chars() {
            self.push_char(ch);
        }
    }

    fn finish(mut self) -> (String, usize) {
        if self.pending_len > 0 {
            self.push_char('\u{FFFD}');
        }
        if self.truncated {
            self.preview.push_str("...");
        }
        (self.preview, self.chars)
    }
}

impl std::fmt::Write for BoundedOutcomeWriter {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.push_str(s);
        Ok(())
    }
}

impl std::io::Write for BoundedOutcomeWriter {
    fn write(&mut self, mut buf: &[u8]) -> std::io::Result<usize> {
        let total = buf.len();
        if self.pending_len == 0 && buf.is_ascii() {
            if self.chars >= OUTCOME_LIMIT {
                if !buf.is_empty() {
                    self.truncated = true;
                    self.chars += buf.len();
                }
                return Ok(total);
            }
            let take = (OUTCOME_LIMIT - self.chars).min(buf.len());
            if let Ok(prefix) = std::str::from_utf8(&buf[..take]) {
                self.preview.push_str(prefix);
            }
            if take < buf.len() {
                self.truncated = true;
            }
            self.chars += buf.len();
            return Ok(total);
        }
        if self.pending_len > 0 {
            while self.pending_len < 4 && !buf.is_empty() {
                self.pending[self.pending_len] = buf[0];
                self.pending_len += 1;
                buf = &buf[1..];
                let pending = self.pending;
                let len = self.pending_len;
                if let Ok(s) = std::str::from_utf8(&pending[..len]) {
                    self.push_str(s);
                    self.pending_len = 0;
                    break;
                }
            }
            if self.pending_len == 4 {
                self.push_char('\u{FFFD}');
                self.pending_len = 0;
            }
        }
        while !buf.is_empty() {
            match std::str::from_utf8(buf) {
                Ok(s) => {
                    self.push_str(s);
                    break;
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    if valid > 0
                        && let Ok(s) = std::str::from_utf8(&buf[..valid])
                    {
                        self.push_str(s);
                    }
                    let rest = &buf[valid..];
                    if err.error_len().is_none() {
                        let n = rest.len().min(4);
                        self.pending[..n].copy_from_slice(&rest[..n]);
                        self.pending_len = n;
                        break;
                    }
                    self.push_char('\u{FFFD}');
                    buf = &rest[1..];
                }
            }
        }
        Ok(total)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The last [`CAPACITY`] calls, oldest first.
#[derive(Debug, Default)]
pub(crate) struct Journal {
    calls: VecDeque<CallRecord>,
    dropped: usize,
}

impl Journal {
    /// Adds a call, dropping the oldest when the log is full.
    pub(crate) fn push(&mut self, record: CallRecord) {
        if self.calls.len() == CAPACITY {
            self.calls.pop_front();
            self.dropped += 1;
        }
        self.calls.push_back(record);
    }

    /// The calls kept, oldest first.
    pub(crate) fn calls(&self) -> Vec<CallRecord> {
        self.calls.iter().cloned().collect()
    }

    /// How many calls were dropped to stay within [`CAPACITY`].
    pub(crate) fn dropped(&self) -> usize {
        self.dropped
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// 2026-10-22 15:24:01 and `nanos` nanoseconds at +02:00.
    fn at_plus_two(nanos: i32) -> ZonedDateTime {
        jiff::civil::date(2026, 10, 22)
            .at(15, 24, 1, nanos)
            .to_zoned_datetime(jiff::tz::TimeZone::fixed(jiff::tz::offset(2)))
            .expect("a valid time in a fixed zone")
    }

    #[test]
    fn a_time_gets_the_fractional_digits_it_needs_in_groups_of_three() {
        assert_eq!(rfc3339_auto(&at_plus_two(0)), "2026-10-22T15:24:01+02:00");
        assert_eq!(
            rfc3339_auto(&at_plus_two(120_000_000)),
            "2026-10-22T15:24:01.120+02:00"
        );
        assert_eq!(
            rfc3339_auto(&at_plus_two(123_456_000)),
            "2026-10-22T15:24:01.123456+02:00"
        );
        assert_eq!(
            rfc3339_auto(&at_plus_two(7)),
            "2026-10-22T15:24:01.000000007+02:00"
        );
        let utc = jiff::civil::date(2026, 10, 22)
            .at(15, 24, 1, 5_000_000)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .expect("a valid time in UTC");
        assert_eq!(rfc3339_auto(&utc), "2026-10-22T15:24:01.005+00:00");
    }

    #[test]
    fn a_record_is_stamped_with_the_local_time_and_its_offset() {
        let stamp = record("open_url", json!({})).at;
        let shape = regex::Regex::new(
            r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{3}|\.\d{6}|\.\d{9})?[+-]\d{2}:\d{2}$",
        )
        .expect("compile regex");
        assert!(shape.is_match(&stamp), "{stamp}");
    }

    fn record(tool: &str, arguments: Value) -> CallRecord {
        let Value::Object(arguments) = arguments else {
            panic!("tool arguments are an object")
        };
        CallRecord::new(tool, Effect::Act, &arguments, true, "done")
    }

    #[test]
    fn the_log_keeps_the_newest_calls_and_counts_what_it_dropped() {
        let mut journal = Journal::default();
        for idx in 0..CAPACITY + 5 {
            journal.push(record(
                "open_url",
                json!({ "url": format!("https://a.test/{idx}") }),
            ));
        }

        let calls = journal.calls();
        assert_eq!(calls.len(), CAPACITY);
        assert_eq!(journal.dropped(), 5);
        assert_eq!(calls[0].arguments["url"], "https://a.test/5");
    }

    #[test]
    fn a_bug_report_never_repeats_typed_text_or_scripts() {
        let typed = record(
            "type_text",
            json!({ "selector": "#password", "text": "hunter2" }),
        );
        let script = record("run_javascript", json!({ "expression": "token()" }));

        let typed = typed.redacted();
        assert_eq!(typed["arguments"]["selector"], "#password");
        assert_eq!(typed["arguments"]["text"], "[redacted, 7 characters]");
        assert!(!typed.to_string().contains("hunter2"));
        assert!(!script.redacted().to_string().contains("token()"));
    }

    #[test]
    fn a_bug_report_never_repeats_what_a_tool_returned() {
        // A cookie, a storage value or a page's text can be a session token.
        let cookies = r#"[{"name":"sid","value":"s3cret-session"}]"#;
        let call = CallRecord::new("get_cookies", Effect::Observe, &Map::new(), true, cookies);
        let report = call.redacted();
        assert!(!report.to_string().contains("s3cret"), "{report}");
        assert_eq!(report["ok"], true);
        assert_eq!(report["tool"], "get_cookies");
        assert_eq!(
            report["outcome"],
            format!("[redacted, {} characters]", cookies.chars().count())
        );
        assert_eq!(report["error"], Value::Null);

        // The size is that of the whole result, not of the part the log kept.
        let long = format!("{}s3cret-late", "z".repeat(5000));
        let call = CallRecord::new("get_content", Effect::Observe, &Map::new(), true, &long);
        assert_eq!(call.redacted()["outcome"], "[redacted, 5011 characters]");
        assert_eq!(long.chars().count(), 5011);
    }

    #[test]
    fn a_failed_call_keeps_its_error_in_a_bug_report() {
        let call = CallRecord::new(
            "click_element",
            Effect::Act,
            &Map::new(),
            false,
            "element not found: #buy",
        );
        let report = call.redacted();
        assert_eq!(report["error"], "element not found: #buy");
        assert_eq!(report["outcome"], Value::Null);
    }

    #[test]
    fn outcomes_and_arguments_are_bounded() {
        let long = "y".repeat(5000);
        let call = CallRecord::new(
            "get_content",
            Effect::Observe,
            json!({ "selector": long })
                .as_object()
                .expect("JSON value should be an object"),
            false,
            &"z".repeat(1000),
        );

        assert!(call.outcome.len() <= OUTCOME_LIMIT + 3);
        assert!(
            call.arguments["selector"]
                .as_str()
                .expect("JSON value should be a string")
                .len()
                < 2100
        );
        assert_eq!(call.redacted()["outcome"], Value::Null);
        assert!(
            call.redacted()["error"]
                .as_str()
                .expect("JSON value should be a string")
                .ends_with("...")
        );
    }

    #[test]
    fn from_result_matches_rendered_outcome_preview_and_char_count() {
        let payload = json!({
            "items": (0..40).map(|i| format!("entry-{i}-über-αβγ")).collect::<Vec<_>>(),
        });
        let output = Output::Json(payload);
        let rendered = output.render();
        let expected = CallRecord::new("find_api", Effect::Inspect, &Map::new(), true, &rendered);
        let actual = CallRecord::from_result("find_api", Effect::Inspect, Map::new(), Ok(&output));
        assert_eq!(actual.outcome, expected.outcome);
        assert_eq!(actual.outcome_chars, expected.outcome_chars);
        assert_eq!(actual.redacted()["outcome"], expected.redacted()["outcome"]);
    }
}
