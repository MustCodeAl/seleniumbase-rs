//! Canonical JSON-compatible recording and conversion step model.
//!
//! Matches the wire format shared with `seleniumbase-rs-companion` (`src/shared/steps.ts`).

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

pub use crate::step_type::StepType;

/// How a selector string is interpreted by `seleniumbase-rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum SelectorSyntax {
    /// CSS selector.
    Css,
    /// XPath expression.
    Xpath,
    /// Link text selector (`link=...`, `partial_link=...`, etc.).
    Link,
    /// Display-only ARIA description (not passed to engines).
    Aria,
}

/// One candidate selector for a DOM element.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    /// Strategy name (`testid`, `id`, `name`, `css`, `xpath`, `custom`, etc.).
    #[serde(default = "default_kind")]
    pub kind: String,
    /// Selector language.
    pub syntax: SelectorSyntax,
    /// Selector string.
    pub value: String,
    /// Number of matching elements when captured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i64>,
    /// Whether the selector uniquely identified the element.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unique: Option<bool>,
    /// Optional ARIA label/role string for DevTools Replay export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aria: Option<String>,
}

fn default_kind() -> String {
    String::from("custom")
}

/// Target element metadata and ranked selector candidates.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// Element tag name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Explicit or implicit ARIA role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Accessible name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Visible text snippet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Ranked selector candidates.
    #[serde(default)]
    pub selectors: Vec<Candidate>,
}

fn deserialize_opt_string<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::String(s)) => Some(s),
        _ => None,
    })
}

fn deserialize_opt_finite_f64<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<f64>, D::Error> {
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::Number(num)) => num.as_f64().filter(|n| n.is_finite()),
        _ => None,
    })
}

fn deserialize_opt_bool<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<bool>, D::Error> {
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::Bool(b)) => Some(b),
        _ => None,
    })
}

fn deserialize_opt_string_vec<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<String>>, D::Error> {
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::Array(items)) => Some(
            items
                .into_iter()
                .filter_map(|item| match item {
                    Value::String(s) => Some(s),
                    _ => None,
                })
                .collect(),
        ),
        _ => None,
    })
}

/// One recorded or converted browser step.
///
/// Numeric and string fields deserialize leniently from untrusted JSON so malformed values
/// degrade safely to `None` (emitting `// skipped:` comments) instead of injecting code.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// Discriminator identifying which action this step performs.
    #[serde(rename = "type")]
    pub step_type: StepType,
    /// Optional recorder step identifier.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string"
    )]
    pub id: Option<String>,
    /// Optional timestamp in epoch milliseconds.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_finite_f64"
    )]
    pub t: Option<f64>,
    /// Optional target element with ranked selectors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// Optional user-edited selector override.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string"
    )]
    pub selector: Option<String>,
    /// URL for navigation or URL assertion steps.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string"
    )]
    pub url: Option<String>,
    /// Input value, option value, script body, or screenshot path.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string"
    )]
    pub value: Option<String>,
    /// Option label, asserted text, or page title.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string"
    )]
    pub text: Option<String>,
    /// Key name for `keyPress`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string"
    )]
    pub key: Option<String>,
    /// Explanation for `unsupported` steps.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string"
    )]
    pub description: Option<String>,
    /// Sensitive field category label (`password`, `card_number`, ...) used for env-var naming.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string"
    )]
    pub secret: Option<String>,
    /// Whether the field value was withheld as sensitive.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_bool"
    )]
    pub sensitive: Option<bool>,
    /// File names selected for `setFiles`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string_vec"
    )]
    pub names: Option<Vec<String>>,
    /// Horizontal scroll coordinate.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_finite_f64"
    )]
    pub x: Option<f64>,
    /// Vertical scroll coordinate.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_finite_f64"
    )]
    pub y: Option<f64>,
    /// Click horizontal offset.
    #[serde(
        default,
        rename = "offsetX",
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_finite_f64"
    )]
    pub offset_x: Option<f64>,
    /// Click vertical offset.
    #[serde(
        default,
        rename = "offsetY",
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_finite_f64"
    )]
    pub offset_y: Option<f64>,
    /// Zero-based option index for `select`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_finite_f64"
    )]
    pub index: Option<f64>,
    /// Viewport width in CSS pixels.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_finite_f64"
    )]
    pub width: Option<f64>,
    /// Viewport height in CSS pixels.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_finite_f64"
    )]
    pub height: Option<f64>,
    /// Sleep duration in milliseconds.
    #[serde(
        default,
        rename = "durationMs",
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_finite_f64"
    )]
    pub duration_ms: Option<f64>,
    /// Whether `waitFor` waits for visibility (`true`) or presence (`false`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_bool"
    )]
    pub visible: Option<bool>,
    /// Whether executing this step caused a page navigation.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_bool"
    )]
    pub navigates: Option<bool>,
}

impl fmt::Debug for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Step")
            .field("step_type", &self.step_type)
            .field("id", &self.id)
            .field("target", &self.target)
            .field("selector", &self.selector)
            .field("url", &self.url)
            .field(
                "value",
                &if self.sensitive == Some(true) {
                    Some("[REDACTED]")
                } else {
                    self.value.as_deref()
                },
            )
            .field("text", &self.text)
            .field("key", &self.key)
            .field("description", &self.description)
            .field("secret", &self.secret.as_ref().map(|_| "[REDACTED]"))
            .field("sensitive", &self.sensitive)
            .field("names", &self.names)
            .field("navigates", &self.navigates)
            .finish_non_exhaustive()
    }
}

impl Step {
    /// Creates an empty step of `step_type`.
    #[must_use]
    pub fn new(step_type: StepType) -> Self {
        Self {
            step_type,
            id: None,
            t: None,
            target: None,
            selector: None,
            url: None,
            value: None,
            text: None,
            key: None,
            description: None,
            secret: None,
            sensitive: None,
            names: None,
            x: None,
            y: None,
            offset_x: None,
            offset_y: None,
            index: None,
            width: None,
            height: None,
            duration_ms: None,
            visible: None,
            navigates: None,
        }
    }
}

/// Classifies how `seleniumbase-rs` reads `selector`: `Link`, `Xpath`, or `Css`.
#[must_use]
pub fn selector_syntax(selector: &str) -> SelectorSyntax {
    const LINK_PREFIXES: &[&str] = &[
        "link=",
        "link_text=",
        "text=",
        "partial_link=",
        "partial_link_text=",
        "partial_text=",
        "p_link=",
        "p_link_text=",
        "p_text=",
    ];
    if LINK_PREFIXES.iter().any(|p| selector.starts_with(p)) {
        return SelectorSyntax::Link;
    }
    if selector.starts_with('/')
        || selector.starts_with("./")
        || selector.starts_with("../")
        || selector.starts_with('(')
    {
        return SelectorSyntax::Xpath;
    }
    SelectorSyntax::Css
}

/// Builds a [`Target`] containing one hand-written selector.
#[must_use]
pub fn target_of(selector: &str) -> Target {
    Target {
        selectors: vec![Candidate {
            kind: String::from("custom"),
            syntax: selector_syntax(selector),
            value: selector.to_owned(),
            count: Some(1),
            unique: Some(true),
            aria: None,
        }],
        ..Target::default()
    }
}

/// Returns the selector a code generator should use for `step`, or `None`.
#[must_use]
pub fn pick_selector(step: &Step) -> Option<&str> {
    if let Some(sel) = step.selector.as_deref()
        && !sel.trim().is_empty()
    {
        return Some(sel);
    }
    step.target
        .as_ref()?
        .selectors
        .iter()
        .find(|c| c.syntax != SelectorSyntax::Aria && c.unique != Some(false))
        .map(|c| c.value.as_str())
}
