//! `explain_error` and `check_config`: finding out what is wrong without
//! starting a browser.
//!
//! `explain_error` turns the text of an error into the library's own advice:
//! it rebuilds a [`SeleniumBaseError`] of the right category and returns its
//! `category()`, `hint()` and `exit_code()`, with the sections of the
//! common-problems page (`docs/help/common_problems.md`, embedded) that apply.
//! `check_config` loads the settings the way `sbrs` does and reports every
//! problem, not only the first.

mod config_check;
mod error_explain;
#[cfg(test)]
mod tests;

use super::NoBrowser;
#[cfg(doc)]
use crate::error::SeleniumBaseError;
use crate::mcp::ctx::ToolDef;
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::tool::Effect;

/// The longest a quoted piece of an error message is repeated, in characters.
pub(super) const MAX_ECHO: usize = 300;

/// `text` cut to `limit` characters.
pub(super) fn cut(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        text.to_owned()
    } else {
        text.chars().take(limit).collect::<String>() + "…"
    }
}

/// Registers the offline `explain_error` and `check_config` diagnostics for the dev MCP server.
pub(super) fn tools() -> Vec<ToolDef<NoBrowser>> {
    vec![
        ToolDef::new(
            "explain_error",
            "Explain Error",
            "Explain an error of this library or of an MCP server: from its text (or just its \
             category tag) give the category, the library's hint with the likely cause and the \
             fix, the exit status `sbrs` ends with, what to try next, and the sections of the \
             common-problems page that apply. An error it does not recognize is said to be \
             unrecognized, not guessed at.",
            Effect::Inspect,
            Schema::new()
                .optional(
                    "message",
                    Prop::string(
                        "The error text, as printed (`element not found: #buy (strategy: css \
                         selector)`, `wait timeout: ...`, or a whole failure report)",
                    ),
                )
                .optional(
                    "category",
                    Prop::choice(
                        &error_explain::ALL_CATEGORIES,
                        "The category tag (the `kind` of a failure report), when there is no \
                         text; the advice is then the general one for the category",
                    ),
                ),
            |_, args| std::future::ready(error_explain::explain_error(&args)),
        ),
        ToolDef::new(
            "check_config",
            "Check Config",
            "Check the configuration without starting anything: read the settings the way \
             `sbrs` does (the settings file, then the SB_* environment variables) and report \
             every problem, not only the first: an unreadable file, each variable that does not \
             parse, an unknown browser or mode, a window size with one side, plugins this build \
             cannot run. Also the runtime variables (SB_LOG_LEVEL and the rest, whose mistakes \
             are ignored with a warning) and a summary of what would be launched. Secrets in \
             the summary are redacted.",
            Effect::Inspect,
            Schema::new().optional(
                "path",
                Prop::string(
                    "A settings file (TOML, or JSON for another extension), relative to the \
                     folder the server runs in; default: sbase_config.toml there, if any",
                ),
            ),
            config_check::check_config,
        ),
    ]
}
