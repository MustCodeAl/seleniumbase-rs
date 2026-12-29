//! Wire-compatible browser step kind enumeration.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

/// Action discriminator identifying what a [`crate::steps::Step`] performs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepType {
    /// Load a URL in the active tab.
    Navigate,
    /// Dispatch a primary mouse click on the target element.
    Click,
    /// Dispatch a double-click event on the target element.
    DoubleClick,
    /// Dispatch a context / secondary mouse click on the target element.
    RightClick,
    /// Move the pointer over the target element.
    Hover,
    /// Clear and type text into an editable field.
    Change,
    /// Assign a form field value directly (DevTools Recorder `change`).
    SetValue,
    /// Choose an option in a `<select>` dropdown.
    Select,
    /// Ensure a checkbox or radio input is checked.
    Check,
    /// Ensure a checkbox input is unchecked.
    Uncheck,
    /// Send a named or single-character key press.
    KeyPress,
    /// Attach one or more files to an `<input type="file">`.
    SetFiles,
    /// Scroll the browser window to an `(x, y)` offset.
    Scroll,
    /// Scroll the target element into the viewport.
    ScrollIntoView,
    /// Resize the browser window or viewport dimensions.
    Viewport,
    /// Wait until the target element becomes visible or attached in the DOM.
    WaitFor,
    /// Verify the target element contains an expected text substring.
    AssertText,
    /// Verify the target element matches an exact normalized text string.
    AssertExactText,
    /// Verify the target element is present and visible.
    AssertElement,
    /// Verify the document title matches an expected string.
    AssertTitle,
    /// Verify the current page URL matches an expected string.
    AssertUrl,
    /// Wait for the document ready state / load lifecycle to finish.
    WaitForLoad,
    /// Pause execution for a fixed number of milliseconds.
    Sleep,
    /// Capture a page screenshot (optionally writing to disk).
    Screenshot,
    /// Evaluate a JavaScript expression in the page context.
    Evaluate,
    /// Preserve an unconverted source command as a diagnostic comment.
    Unsupported,
    /// Preserve an unrecognized wire `type` string from untrusted JSON.
    Unknown(String),
}

impl StepType {
    /// Canonical JSON wire name of this step kind.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Navigate => "navigate",
            Self::Click => "click",
            Self::DoubleClick => "doubleClick",
            Self::RightClick => "rightClick",
            Self::Hover => "hover",
            Self::Change => "change",
            Self::SetValue => "setValue",
            Self::Select => "select",
            Self::Check => "check",
            Self::Uncheck => "uncheck",
            Self::KeyPress => "keyPress",
            Self::SetFiles => "setFiles",
            Self::Scroll => "scroll",
            Self::ScrollIntoView => "scrollIntoView",
            Self::Viewport => "viewport",
            Self::WaitFor => "waitFor",
            Self::AssertText => "assertText",
            Self::AssertExactText => "assertExactText",
            Self::AssertElement => "assertElement",
            Self::AssertTitle => "assertTitle",
            Self::AssertUrl => "assertUrl",
            Self::WaitForLoad => "waitForLoad",
            Self::Sleep => "sleep",
            Self::Screenshot => "screenshot",
            Self::Evaluate => "evaluate",
            Self::Unsupported => "unsupported",
            Self::Unknown(raw) => raw.as_str(),
        }
    }

    fn from_wire(raw: &str) -> Self {
        match raw {
            "navigate" => Self::Navigate,
            "click" => Self::Click,
            "doubleClick" => Self::DoubleClick,
            "rightClick" => Self::RightClick,
            "hover" => Self::Hover,
            "change" => Self::Change,
            "setValue" => Self::SetValue,
            "select" => Self::Select,
            "check" => Self::Check,
            "uncheck" => Self::Uncheck,
            "keyPress" => Self::KeyPress,
            "setFiles" => Self::SetFiles,
            "scroll" => Self::Scroll,
            "scrollIntoView" => Self::ScrollIntoView,
            "viewport" => Self::Viewport,
            "waitFor" => Self::WaitFor,
            "assertText" => Self::AssertText,
            "assertExactText" => Self::AssertExactText,
            "assertElement" => Self::AssertElement,
            "assertTitle" => Self::AssertTitle,
            "assertUrl" => Self::AssertUrl,
            "waitForLoad" => Self::WaitForLoad,
            "sleep" => Self::Sleep,
            "screenshot" => Self::Screenshot,
            "evaluate" => Self::Evaluate,
            "unsupported" => Self::Unsupported,
            other => Self::Unknown(other.to_owned()),
        }
    }
}

impl Serialize for StepType {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for StepType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(match value {
            Value::String(s) => Self::from_wire(&s),
            other => Self::Unknown(other.to_string()),
        })
    }
}
