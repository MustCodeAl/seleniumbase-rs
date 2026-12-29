//! Indexing, tokenization, scoring, and snippet extraction for `query_docs`.

use std::cmp::Ordering;
use std::sync::OnceLock;

use super::{DocMatch, LLMS_TXT};
use crate::mcp::dev::api;

/// Maximum characters included in one returned snippet.
const MAX_SNIPPET_CHARS: usize = 320;

/// One searchable entry parsed from `llms.txt`.
#[derive(Debug)]
struct LlmsItem {
    heading: String,
    snippet: String,
    heading_lower: String,
    text_lower: String,
}

/// One searchable entry parsed from `parity/api.toml`.
#[derive(Debug)]
struct ParityItem {
    heading: String,
    snippet: String,
    name_lower: String,
    heading_lower: String,
    text_lower: String,
}

/// Tokenized, lowercased query prepared once per `query_docs` call.
#[derive(Debug)]
pub(super) struct ParsedQuery {
    phrase_lower: String,
    joined_underscore: String,
    terms: Vec<String>,
}

/// Internal candidate paired with its ranking score.
#[derive(Debug)]
pub(super) struct ScoredMatch {
    pub(super) score: u32,
    pub(super) entry: DocMatch,
}

fn llms_items() -> &'static [LlmsItem] {
    static ITEMS: OnceLock<Vec<LlmsItem>> = OnceLock::new();
    ITEMS.get_or_init(|| parse_llms(LLMS_TXT))
}

#[must_use]
fn parse_llms(source: &str) -> Vec<LlmsItem> {
    let mut items = Vec::new();
    let mut heading = String::from("seleniumbase-rs");
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("<!--") {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('#') {
            let title = rest.trim_start_matches('#').trim();
            if !title.is_empty() {
                title.clone_into(&mut heading);
            }
            continue;
        }
        let body = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("> "))
            .unwrap_or(trimmed)
            .trim();
        if body.is_empty() {
            continue;
        }
        let heading_lower = heading.to_lowercase();
        let text_lower = body.to_lowercase();
        items.push(LlmsItem {
            heading: heading.clone(),
            snippet: body.to_owned(),
            heading_lower,
            text_lower,
        });
    }
    items
}

fn parity_items() -> &'static [ParityItem] {
    static ITEMS: OnceLock<Vec<ParityItem>> = OnceLock::new();
    ITEMS.get_or_init(|| {
        api::parity_entries()
            .map(|(surface, name, entry)| {
                let heading = format!("{surface}.{name}");
                let snippet = format_parity_snippet(entry);
                let name_lower = name.to_lowercase();
                let heading_lower = heading.to_lowercase();
                let text_lower = snippet.to_lowercase();
                ParityItem {
                    heading,
                    snippet,
                    name_lower,
                    heading_lower,
                    text_lower,
                }
            })
            .collect()
    })
}

#[must_use]
fn format_parity_snippet(entry: &toml::Table) -> String {
    let mut prefix = String::new();
    if let Some(status) = entry.get("status").and_then(toml::Value::as_str)
        && !status.is_empty()
    {
        prefix.push('[');
        prefix.push_str(status);
        prefix.push(']');
    }
    if let Some(rust_path) = entry.get("rust").and_then(toml::Value::as_str) {
        if !prefix.is_empty() {
            prefix.push(' ');
        }
        prefix.push_str(rust_path);
    }
    let mut details = Vec::new();
    for key in ["note", "reason", "divergence"] {
        if let Some(value) = entry.get(key).and_then(toml::Value::as_str) {
            details.push(value);
        }
    }
    if details.is_empty() {
        prefix
    } else if prefix.is_empty() {
        details.join(" ")
    } else {
        format!("{prefix} — {}", details.join(" "))
    }
}

pub(super) fn parse_query(raw: &str) -> Option<ParsedQuery> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let phrase_lower = trimmed
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut terms: Vec<String> = Vec::new();
    for token in phrase_lower.split(|ch: char| !ch.is_alphanumeric()) {
        if !token.is_empty() && !terms.iter().any(|existing| existing == token) {
            terms.push(token.to_owned());
        }
    }
    if terms.is_empty() {
        return None;
    }
    let joined_underscore = terms.join("_");
    Some(ParsedQuery {
        phrase_lower,
        joined_underscore,
        terms,
    })
}

pub(super) fn score_candidate(
    query: &ParsedQuery,
    exact_name_lower: Option<&str>,
    heading_lower: &str,
    text_lower: &str,
) -> Option<u32> {
    let mut heading_hits = 0u32;
    let mut total_hits = 0u32;
    for term in &query.terms {
        let in_heading = heading_lower.contains(term.as_str());
        let in_text = in_heading || text_lower.contains(term.as_str());
        if in_heading {
            heading_hits = heading_hits.saturating_add(1);
        }
        if in_text {
            total_hits = total_hits.saturating_add(1);
        }
    }
    if total_hits == 0 {
        return None;
    }

    let mut score = total_hits
        .saturating_mul(20)
        .saturating_add(heading_hits.saturating_mul(15));

    if u32::try_from(query.terms.len()).is_ok_and(|len| total_hits == len) {
        score = score.saturating_add(60);
    }

    let is_exact_name = exact_name_lower
        .is_some_and(|name| name == query.phrase_lower || name == query.joined_underscore);
    if is_exact_name || heading_lower == query.phrase_lower {
        score = score.saturating_add(200);
    } else if heading_lower.contains(query.phrase_lower.as_str()) {
        score = score.saturating_add(120);
    } else if text_lower.contains(query.phrase_lower.as_str()) {
        score = score.saturating_add(80);
    } else if query.terms.len() > 1
        && (heading_lower.contains(query.joined_underscore.as_str())
            || text_lower.contains(query.joined_underscore.as_str()))
    {
        score = score.saturating_add(90);
    }

    Some(score)
}

#[must_use]
fn first_match_char_index(text_lower: &str, terms: &[String]) -> usize {
    let first_byte = terms
        .iter()
        .filter_map(|term| text_lower.find(term.as_str()))
        .min();
    match first_byte {
        Some(byte_idx) => text_lower
            .get(..byte_idx)
            .map_or(0, |prefix| prefix.chars().count()),
        None => 0,
    }
}

#[must_use]
pub(super) fn excerpt(text: &str, text_lower: &str, terms: &[String], max_chars: usize) -> String {
    let char_offsets: Vec<usize> = text.char_indices().map(|(idx, _)| idx).collect();
    if char_offsets.len() <= max_chars {
        return text.to_owned();
    }
    let anchor_char = first_match_char_index(text_lower, terms);
    let lead = max_chars / 3;
    let start_char = anchor_char
        .saturating_sub(lead)
        .min(char_offsets.len().saturating_sub(max_chars));
    let end_char = (start_char + max_chars).min(char_offsets.len());

    let start_byte = char_offsets.get(start_char).copied().unwrap_or(0);
    let end_byte = char_offsets.get(end_char).copied().unwrap_or(text.len());
    let slice = text.get(start_byte..end_byte).unwrap_or(text).trim();

    let mut out = String::with_capacity(slice.len() + 6);
    if start_char > 0 {
        out.push_str("...");
    }
    out.push_str(slice);
    if end_char < char_offsets.len() {
        out.push_str("...");
    }
    out
}

pub(super) fn collect_llms_matches(query: &ParsedQuery, out: &mut Vec<ScoredMatch>) {
    for item in llms_items() {
        if let Some(score) = score_candidate(query, None, &item.heading_lower, &item.text_lower) {
            out.push(ScoredMatch {
                score,
                entry: DocMatch {
                    source: "llms",
                    heading: item.heading.clone(),
                    snippet: excerpt(
                        &item.snippet,
                        &item.text_lower,
                        &query.terms,
                        MAX_SNIPPET_CHARS,
                    ),
                },
            });
        }
    }
}

pub(super) fn collect_api_matches(query: &ParsedQuery, out: &mut Vec<ScoredMatch>) {
    for item in api::indexed_entries() {
        let any_hit = query.terms.iter().any(|term| {
            let term = term.as_str();
            item.name_lower.contains(term)
                || item.owner_lower.contains(term)
                || item.doc_lower.contains(term)
                || item.entry.engine.contains(term)
        });
        if !any_hit {
            continue;
        }
        let heading_lower = format!("{}::{}", item.owner_lower, item.name_lower);
        let raw_snippet = format!(
            "[{}] {} — {}",
            item.entry.engine, item.entry.signature, item.entry.doc
        );
        let text_lower = raw_snippet.to_lowercase();
        if let Some(score) = score_candidate(
            query,
            Some(item.name_lower.as_str()),
            &heading_lower,
            &text_lower,
        ) {
            out.push(ScoredMatch {
                score,
                entry: DocMatch {
                    source: "api",
                    heading: format!("{}::{}", item.entry.owner, item.entry.name),
                    snippet: excerpt(&raw_snippet, &text_lower, &query.terms, MAX_SNIPPET_CHARS),
                },
            });
        }
    }
}

pub(super) fn collect_parity_matches(query: &ParsedQuery, out: &mut Vec<ScoredMatch>) {
    for item in parity_items() {
        if let Some(score) = score_candidate(
            query,
            Some(item.name_lower.as_str()),
            &item.heading_lower,
            &item.text_lower,
        ) {
            out.push(ScoredMatch {
                score,
                entry: DocMatch {
                    source: "parity",
                    heading: item.heading.clone(),
                    snippet: excerpt(
                        &item.snippet,
                        &item.text_lower,
                        &query.terms,
                        MAX_SNIPPET_CHARS,
                    ),
                },
            });
        }
    }
}

#[must_use]
fn source_rank(source: &str) -> u8 {
    match source {
        "llms" => 0,
        "api" => 1,
        "parity" => 2,
        _ => 3,
    }
}

pub(super) fn cmp_scored(a: &ScoredMatch, b: &ScoredMatch) -> Ordering {
    b.score
        .cmp(&a.score)
        .then_with(|| source_rank(a.entry.source).cmp(&source_rank(b.entry.source)))
        .then_with(|| a.entry.heading.cmp(&b.entry.heading))
        .then_with(|| a.entry.snippet.cmp(&b.entry.snippet))
}
