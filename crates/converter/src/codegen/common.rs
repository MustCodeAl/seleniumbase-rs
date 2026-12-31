//! Shared helpers for the `BaseCase` and `sb_cdp` Rust code generators.

use serde::{Deserialize, Serialize};

use crate::rust_fmt::{comment_text, env_name, rust_str};
use crate::steps::Step;

/// Entry-point attribute for generated Rust programs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Entry {
    /// `#[tokio::test]` async test function.
    #[default]
    Test,
    /// `#[tokio::main]` async `main` function.
    Main,
}

/// Options accepted by [`crate::codegen::basecase_program`] and [`crate::codegen::cdp_program`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramOptions {
    /// Entry-point kind (`test` or `main`).
    #[serde(default)]
    pub entry: Option<Entry>,
    /// Test function name (ignored when `entry` is `Main`).
    #[serde(default)]
    pub name: Option<String>,
}

/// Maps a standard DOM/CDP key name to its WebDriver Private Use Area code point.
#[must_use]
pub fn selenium_key(name: &str) -> Option<&'static str> {
    match name {
        "Enter" => Some("\u{e007}"),
        "Tab" => Some("\u{e004}"),
        "Escape" => Some("\u{e00c}"),
        "Backspace" => Some("\u{e003}"),
        "Delete" => Some("\u{e017}"),
        "ArrowUp" => Some("\u{e013}"),
        "ArrowDown" => Some("\u{e015}"),
        "ArrowLeft" => Some("\u{e012}"),
        "ArrowRight" => Some("\u{e014}"),
        "Home" => Some("\u{e011}"),
        "End" => Some("\u{e010}"),
        "PageUp" => Some("\u{e00e}"),
        "PageDown" => Some("\u{e00f}"),
        _ => None,
    }
}

/// Whether `name` corresponds to a valid `sb_cdp::Key` variant.
#[must_use]
pub fn is_cdp_key(name: &str) -> bool {
    selenium_key(name).is_some()
}

/// Converts a finite numeric step parameter within `[-1e9, 1e9]` into a truncated `i64`.
#[must_use]
pub fn int_literal(value: Option<f64>) -> Option<i64> {
    let n = value?;
    if !n.is_finite() || n.abs() > 1e9 {
        return None;
    }
    let truncated = n.trunc();
    if truncated == 0.0 {
        return Some(0);
    }
    format!("{truncated:.0}").parse::<i64>().ok()
}

/// Formats a single-line `// skipped: ...` comment with sanitized text.
#[must_use]
pub fn skipped(reason: &str) -> String {
    format!("// skipped: {}", comment_text(reason))
}

/// Environment variable placeholder and explanatory comment for a withheld secret field.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretNote {
    /// Environment variable name callers should populate at runtime.
    pub env_var: String,
    /// Single-line Rust comment explaining why the value was not recorded.
    pub comment: String,
}

/// Returns the environment variable and comment for a sensitive input step whose value was withheld.
#[must_use]
pub fn secret_note(step: &Step) -> SecretNote {
    let env_var = env_name(step.secret.as_deref().unwrap_or(""));
    let comment = format!("// the value of this field was not recorded: set {env_var}");
    SecretNote { env_var, comment }
}

/// Formats recorded upload file names as safe Rust string literals, defaulting to `"path/to/file"`.
#[must_use]
pub fn file_path_literals(names: Option<&[String]>) -> Vec<String> {
    let cleaned: Vec<String> = names
        .unwrap_or(&[])
        .iter()
        .filter(|name| !name.is_empty())
        .map(|name| rust_str(name))
        .collect();
    if cleaned.is_empty() {
        vec![rust_str("path/to/file")]
    } else {
        cleaned
    }
}

/// Formats the `#[tokio::main]` or `#[tokio::test]` header signature.
#[must_use]
pub fn entry_attribute(entry: Entry, ident: &str) -> String {
    match entry {
        Entry::Main => String::from("#[tokio::main]\nasync fn main()"),
        Entry::Test => format!("#[tokio::test]\nasync fn {ident}()"),
    }
}
