//! `query_docs`: case-insensitive ranked search across embedded `llms.txt`,
//! `api_index.json`, and `parity/api.toml`.

mod search;
#[cfg(test)]
mod tests;

use serde::Serialize;

use super::NoBrowser;
use super::api::MAX_LIMIT;
use crate::mcp::ToolDef;
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::support::json_output;
use crate::mcp::tool::{Args, Effect, Output, ToolError};
use search::{
    cmp_scored, collect_api_matches, collect_llms_matches, collect_parity_matches, parse_query,
};

/// The embedded `llms.txt` repository overview and API quick-reference.
pub(super) const LLMS_TXT: &str = include_str!("../../../../llms.txt");

/// Default number of matches returned by `query_docs`.
const DEFAULT_LIMIT: usize = 10;

/// Accepted `scope` values for `query_docs`.
const SCOPES: [&str; 4] = ["all", "llms", "api", "parity"];

/// Which embedded documentation sources `query_docs` searches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DocScope {
    All,
    Llms,
    Api,
    Parity,
}

impl DocScope {
    fn from_choice(choice: &str) -> Self {
        match choice {
            "llms" => Self::Llms,
            "api" => Self::Api,
            "parity" => Self::Parity,
            _ => Self::All,
        }
    }

    #[must_use]
    const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Llms => "llms",
            Self::Api => "api",
            Self::Parity => "parity",
        }
    }

    #[must_use]
    const fn includes_llms(self) -> bool {
        matches!(self, Self::All | Self::Llms)
    }

    #[must_use]
    const fn includes_api(self) -> bool {
        matches!(self, Self::All | Self::Api)
    }

    #[must_use]
    const fn includes_parity(self) -> bool {
        matches!(self, Self::All | Self::Parity)
    }
}

/// One ranked documentation match returned by `query_docs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct DocMatch {
    pub(super) source: &'static str,
    pub(super) heading: String,
    pub(super) snippet: String,
}

/// Structured JSON payload returned by `query_docs`.
#[derive(Debug, Serialize)]
struct QueryDocsResponse<'a> {
    query: &'a str,
    scope: &'static str,
    total_matches: usize,
    matches: Vec<DocMatch>,
}

/// Returns the `query_docs` tool definition for `seleniumbase-dev`.
#[must_use]
pub(super) fn tools() -> Vec<ToolDef<NoBrowser>> {
    vec![ToolDef::new(
        "query_docs",
        "Query Docs",
        "Search embedded seleniumbase-rs documentation (`llms.txt`), the public Rust API index \
         (`api_index.json`), and Python SeleniumBase parity entries (`parity/api.toml`) \
         case-insensitively across tokenized terms, ranking exact and multi-term matches first.",
        Effect::Inspect,
        Schema::new()
            .required(
                "query",
                Prop::string(
                    "Non-empty search query, such as `ErrorRemediation`, `save_screenshot`, or \
                     `wait for text`",
                ),
            )
            .optional(
                "scope",
                Prop::choice(
                    &SCOPES,
                    "Which embedded documentation source to search: `all`, `llms`, `api`, or \
                     `parity`",
                )
                .default("all"),
            )
            .optional(
                "limit",
                Prop::integer("Most matches to return, 1 to 50")
                    .min(1.0)
                    .default(10),
            ),
        |_, args| std::future::ready(query_docs(&args)),
    )]
}

fn query_docs(args: &Args) -> Result<Output, ToolError> {
    let raw_query = args.str("query")?;
    let scope = DocScope::from_choice(args.choice("scope", &SCOPES, "all")?);
    let limit = match args.opt_usize("limit")? {
        None => DEFAULT_LIMIT,
        Some(n) if (1..=MAX_LIMIT).contains(&n) => n,
        Some(_) => {
            return Err(ToolError::invalid(
                "limit",
                format!("must be between 1 and {MAX_LIMIT}"),
            ));
        }
    };
    let Some(parsed) = parse_query(raw_query) else {
        return Err(ToolError::invalid(
            "query",
            "give a non-empty search query containing at least one letter or digit",
        ));
    };

    let mut ranked = Vec::new();
    if scope.includes_llms() {
        collect_llms_matches(&parsed, &mut ranked);
    }
    if scope.includes_api() {
        collect_api_matches(&parsed, &mut ranked);
    }
    if scope.includes_parity() {
        collect_parity_matches(&parsed, &mut ranked);
    }

    let total_matches = ranked.len();
    if ranked.len() > limit {
        ranked.select_nth_unstable_by(limit - 1, cmp_scored);
        ranked.truncate(limit);
    }
    ranked.sort_unstable_by(cmp_scored);

    let matches = ranked.into_iter().map(|item| item.entry).collect();
    json_output(QueryDocsResponse {
        query: raw_query,
        scope: scope.as_str(),
        total_matches,
        matches,
    })
}
