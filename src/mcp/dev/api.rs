//! `find_api` and `parity_lookup`: where the library's methods are, and how
//! the methods of Python SeleniumBase map onto them.
//!
//! `find_api` searches an index of the public methods of `BaseCase` and of the
//! pure CDP engine (`Browser`, `Page`, `Locator`, `BrowserContext`). The index
//! is generated from the source by a test (`index_gen`), committed as
//! `api_index.json` and embedded, so the answer is the API of this build.
//! `parity_lookup` reads `parity/api.toml`, embedded the same way.

#[cfg(test)]
mod index_gen;
mod parity;

use std::borrow::Cow;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::NoBrowser;
use crate::mcp::ToolDef;
use crate::mcp::schema::{Prop, Schema};
use crate::mcp::tool::{Args, Effect, Output, ToolError};

/// The index of public methods, written by `index_gen`.
pub(super) const INDEX_JSON: &str = include_str!("api_index.json");

/// Compact summary of `parity/api.toml` for the `sbrs://dev/parity` resource.
pub(super) fn parity_summary() -> Value {
    parity::summary()
}

/// Iterates over every `(surface, name, entry)` in the embedded `parity/api.toml` manifest.
pub(super) fn parity_entries()
-> impl Iterator<Item = (&'static str, &'static str, &'static toml::Table)> {
    parity::all_entries()
}

/// Most entries one call returns.
pub(super) const MAX_LIMIT: usize = 50;

/// One public method in the index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ApiEntry {
    /// The method's name, such as `click`.
    pub name: String,
    /// The type it belongs to, such as `BaseCase` or `Page`.
    pub owner: String,
    /// `basecase` (WebDriver) or `cdp` (the pure CDP engine).
    pub engine: String,
    /// The signature as written in the source.
    pub signature: String,
    /// The first paragraph of the doc comment, on one line.
    pub doc: String,
    /// Whether the method is `async`.
    pub is_async: bool,
    /// The source file, relative to the repository.
    pub file: String,
    /// The cargo feature the method needs, if it needs one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
}

/// Pre-lowercased view of an [`ApiEntry`] built once at first search so
/// `find_api` never re-lowercases non-ASCII doc strings on every call.
#[derive(Debug)]
pub(super) struct IndexedEntry {
    pub(super) entry: ApiEntry,
    pub(super) name_lower: String,
    pub(super) owner_lower: String,
    pub(super) doc_lower: String,
}

/// Returns the cached embedded API index entries with pre-lowercased search fields.
#[must_use]
pub(super) fn indexed_entries() -> &'static [IndexedEntry] {
    indexed()
}

/// The embedded index with pre-lowercased search fields.
fn indexed() -> &'static [IndexedEntry] {
    static INDEX: OnceLock<Vec<IndexedEntry>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let entries: Vec<ApiEntry> = serde_json::from_str(INDEX_JSON).unwrap_or_else(|error| {
            tracing::error!(%error, "embedded API index JSON failed to parse");
            Vec::new()
        });
        entries
            .into_iter()
            .map(|entry| {
                let name_lower = entry.name.to_lowercase();
                let owner_lower = entry.owner.to_lowercase();
                let doc_lower = entry.doc.to_lowercase();
                IndexedEntry {
                    entry,
                    name_lower,
                    owner_lower,
                    doc_lower,
                }
            })
            .collect()
    })
}

/// The tools of this file.
pub(super) fn tools() -> Vec<ToolDef<NoBrowser>> {
    vec![
        ToolDef::new(
            "find_api",
            "Find API",
            "Search the public API of this library for a method: BaseCase (the WebDriver engine) \
             and the pure CDP engine (Browser, Page, Locator, BrowserContext). Ranks an exact \
             name first, then names that contain the query, then methods whose name, type or \
             documentation mention every word. Each match has its type, full signature, the \
             first paragraph of its documentation, and whether it is async. The index is \
             the one of this build.",
            Effect::Inspect,
            Schema::new()
                .required(
                    "query",
                    Prop::string(
                        "A method name or words describing it, such as `screenshot`, \
                         `wait for text` or `Page::click`",
                    ),
                )
                .optional(
                    "engine",
                    Prop::choice(
                        &["basecase", "cdp", "any"],
                        "Which engine to search: BaseCase, the pure CDP engine, or both",
                    )
                    .default("any"),
                )
                .optional(
                    "limit",
                    Prop::integer("Most matches to return, 1 to 50")
                        .min(1.0)
                        .default(10),
                ),
            |_, args| std::future::ready(find_api(&args)),
        ),
        parity::tool(),
    ]
}

/// Lowercases `text` without heap allocation when it is already ASCII lowercase/digits.
fn lowercase_cow(text: &str) -> Cow<'_, str> {
    if text
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(text.to_lowercase())
    }
}

/// Joins `words` with `_`, borrowing directly when there is only a single word.
fn join_words<'a>(words: &[Cow<'a, str>]) -> Cow<'a, str> {
    if let [single] = words {
        match single {
            Cow::Borrowed(text) => Cow::Borrowed(*text),
            Cow::Owned(text) => Cow::Owned(text.clone()),
        }
    } else {
        let total = words.iter().map(|w| w.len()).sum::<usize>() + words.len().saturating_sub(1);
        let mut out = String::with_capacity(total);
        for (i, word) in words.iter().enumerate() {
            if i > 0 {
                out.push('_');
            }
            out.push_str(word);
        }
        Cow::Owned(out)
    }
}

/// The lowercase words of `text`, split at anything that is not a letter or
/// a digit.
fn words(text: &str) -> Vec<Cow<'_, str>> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(lowercase_cow)
        .collect()
}

/// Pre-lowercased scoring counterpart to [`score`] that avoids per-call
/// lowercasing and redundant scans across the embedded index.
fn score_indexed(item: &IndexedEntry, words: &[Cow<'_, str>], joined: &str) -> Option<u32> {
    if item.name_lower == joined {
        return Some(100);
    }
    if item.name_lower.contains(joined) {
        return Some(80);
    }
    if words.len() == 1 {
        return (item.owner_lower.contains(joined) || item.doc_lower.contains(joined))
            .then_some(40);
    }
    if words
        .iter()
        .all(|word| item.name_lower.contains(word.as_ref()))
    {
        return Some(60);
    }
    words
        .iter()
        .all(|word| {
            let word = word.as_ref();
            item.name_lower.contains(word)
                || item.owner_lower.contains(word)
                || item.doc_lower.contains(word)
        })
        .then_some(40)
}

/// How well `entry` answers a query of `words`, or `None` when it does not. `joined` is the
/// words joined with `_`, built once per search.
///
/// An exact name scores 100, a name that contains the words joined with `_`
/// 80, a name that contains every word 60, and a method whose name, type and
/// documentation together mention every word 40.
#[cfg(test)]
fn score(entry: &ApiEntry, words: &[Cow<'_, str>], joined: &str) -> Option<u32> {
    if folded_eq(&entry.name, joined) {
        return Some(100);
    }
    if folded_contains(&entry.name, joined) {
        return Some(80);
    }
    if words
        .iter()
        .all(|word| folded_contains(&entry.name, word.as_ref()))
    {
        return Some(60);
    }
    words
        .iter()
        .all(|word| {
            let word = word.as_ref();
            folded_contains(&entry.name, word)
                || folded_contains(&entry.owner, word)
                || folded_contains(&entry.doc, word)
        })
        .then_some(40)
}

/// Whether the lowercase form of `text` is `lowered`, a string that is lowercase already.
///
/// ASCII text is folded in place; only text with other characters is lowercased into a new
/// string, because Unicode lowercasing can change its length.
fn folded_eq(text: &str, lowered: &str) -> bool {
    if text.is_ascii() {
        text.eq_ignore_ascii_case(lowered)
    } else {
        text.to_lowercase() == lowered
    }
}

/// Whether the lowercase form of `text` contains `lowered`, a string that is lowercase already.
/// ASCII text is folded in place, like in [`folded_eq`].
#[cfg(test)]
fn folded_contains(text: &str, lowered: &str) -> bool {
    if text.is_ascii() {
        lowered.is_empty()
            || text
                .as_bytes()
                .windows(lowered.len())
                .any(|window| window.eq_ignore_ascii_case(lowered.as_bytes()))
    } else {
        text.to_lowercase().contains(lowered)
    }
}

/// What a search found: every match, best first.
#[cfg(test)]
#[derive(Debug)]
pub(super) struct Found<'a> {
    /// Each match with its score, the best score first.
    pub matches: Vec<(u32, &'a ApiEntry)>,
}

fn cmp_matches(
    (a_score, a): &(u32, &ApiEntry),
    (b_score, b): &(u32, &ApiEntry),
) -> std::cmp::Ordering {
    b_score
        .cmp(a_score)
        .then_with(|| a.engine.cmp(&b.engine))
        .then_with(|| a.owner.cmp(&b.owner))
        .then_with(|| a.name.cmp(&b.name))
}

struct TopSearch<'a> {
    total: usize,
    shown: Vec<(u32, &'a ApiEntry)>,
}

fn search_top_k<'a>(
    index: &'a [IndexedEntry],
    query: &str,
    engine: &str,
    limit: usize,
) -> Option<TopSearch<'a>> {
    let (owner, name_query) = match query.rsplit_once("::") {
        Some((owner, name)) => (Some(lowercase_cow(owner.trim())), name),
        None => (None, query),
    };
    let words = words(name_query);
    if words.is_empty() {
        return None;
    }
    let joined = join_words(&words);

    let mut total = 0_usize;
    let mut shown: Vec<(u32, &'a ApiEntry)> = Vec::with_capacity(limit);
    let any_engine = engine == "any";

    for item in index {
        if !any_engine && item.entry.engine != engine {
            continue;
        }
        if let Some(owner_filter) = owner.as_deref()
            && item.owner_lower != owner_filter
        {
            continue;
        }
        let Some(score) = score_indexed(item, &words, &joined) else {
            continue;
        };
        total += 1;
        if limit == 0 {
            continue;
        }
        let candidate = (score, &item.entry);
        if shown.len() == limit
            && shown
                .last()
                .is_some_and(|worst| cmp_matches(&candidate, worst).is_ge())
        {
            continue;
        }
        let pos = shown.partition_point(|existing| cmp_matches(existing, &candidate).is_lt());
        if shown.len() == limit {
            shown.pop();
        }
        shown.insert(pos, candidate);
    }

    Some(TopSearch { total, shown })
}

/// Searches `index` for `query` in the methods of `engine` (`basecase`, `cdp`
/// or `any`), partially sorting only the top `limit` entries when requested.
#[cfg(test)]
fn search_indexed_with_limit<'a>(
    index: &'a [IndexedEntry],
    query: &str,
    engine: &str,
    limit: Option<usize>,
) -> Option<Found<'a>> {
    let (owner, name_query) = match query.rsplit_once("::") {
        Some((owner, name)) => (Some(lowercase_cow(owner.trim())), name),
        None => (None, query),
    };
    let words = words(name_query);
    if words.is_empty() {
        return None;
    }
    let joined = join_words(&words);

    let mut matches: Vec<(u32, &ApiEntry)> = index
        .iter()
        .filter(|item| engine == "any" || item.entry.engine == engine)
        .filter(|item| {
            owner
                .as_deref()
                .is_none_or(|owner| item.owner_lower == owner)
        })
        .filter_map(|item| score_indexed(item, &words, &joined).map(|score| (score, &item.entry)))
        .collect();
    match limit {
        Some(limit) if matches.len() > limit && limit > 0 => {
            matches.select_nth_unstable_by(limit - 1, cmp_matches);
            matches[..limit].sort_unstable_by(cmp_matches);
        }
        _ => matches.sort_unstable_by(cmp_matches),
    }
    Some(Found { matches })
}

/// Searches `index` for `query` in the methods of `engine` (`basecase`, `cdp`
/// or `any`). `Type::name` restricts the search to one type.
#[cfg(test)]
fn search_indexed<'a>(index: &'a [IndexedEntry], query: &str, engine: &str) -> Option<Found<'a>> {
    search_indexed_with_limit(index, query, engine, None)
}

/// Searches `index` for `query` in the methods of `engine` (`basecase`, `cdp`
/// or `any`). `Type::name` restricts the search to one type.
#[cfg(test)]
pub(super) fn search<'a>(index: &'a [ApiEntry], query: &str, engine: &str) -> Option<Found<'a>> {
    let (owner, name_query) = match query.rsplit_once("::") {
        Some((owner, name)) => (Some(lowercase_cow(owner.trim())), name),
        None => (None, query),
    };
    let words = words(name_query);
    if words.is_empty() {
        return None;
    }
    let joined = join_words(&words);

    let mut matches: Vec<(u32, &ApiEntry)> = index
        .iter()
        .filter(|entry| engine == "any" || entry.engine == engine)
        .filter(|entry| {
            owner
                .as_deref()
                .is_none_or(|owner| folded_eq(&entry.owner, owner))
        })
        .filter_map(|entry| score(entry, &words, &joined).map(|score| (score, entry)))
        .collect();
    matches.sort_unstable_by(cmp_matches);
    Some(Found { matches })
}

fn find_api(args: &Args) -> Result<Output, ToolError> {
    let query = args.str("query")?;
    let engine = args.choice("engine", &["basecase", "cdp", "any"], "any")?;
    let limit = match args.opt_usize("limit")? {
        None => 10,
        Some(n) if (1..=MAX_LIMIT).contains(&n) => n,
        Some(_) => {
            return Err(ToolError::invalid(
                "limit",
                format!("must be between 1 and {MAX_LIMIT}"),
            ));
        }
    };
    let index = indexed();
    let Some(found) = search_top_k(index, query, engine, limit) else {
        return Err(ToolError::invalid(
            "query",
            "give a method name or some words, such as `screenshot` or `wait for text`",
        ));
    };
    let total = found.total;
    let shown: Vec<&ApiEntry> = found.shown.into_iter().map(|(_, entry)| entry).collect();
    let mut result = json!({
        "query": query,
        "engine": engine,
        "index": {
            "entries": index.len(),
            "library_version": env!("CARGO_PKG_VERSION"),
            "covers": "BaseCase (WebDriver) and the pure CDP engine: Browser, Page, Locator, BrowserContext",
        },
        "found": total,
        "returned": shown.len(),
        "matches": shown,
    });
    if total == 0 {
        result["note"] = Value::from(
            "No public method of this version matches. Use fewer or different words, search \
             engine `any`, or try parity_lookup with the Python name.",
        );
    } else if total > shown.len() {
        result["note"] = Value::from(format!(
            "{} more matches were cut by limit; narrow the query or raise the limit.",
            total - shown.len()
        ));
    }
    Ok(Output::Json(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, owner: &str, engine: &str, doc: &str) -> ApiEntry {
        ApiEntry {
            name: name.into(),
            owner: owner.into(),
            engine: engine.into(),
            signature: format!("pub async fn {name}(&self)"),
            doc: doc.into(),
            is_async: true,
            file: "src/x.rs".into(),
            feature: None,
        }
    }

    fn sample() -> Vec<ApiEntry> {
        vec![
            entry("click", "BaseCase", "basecase", "Clicks an element."),
            entry("click", "Page", "cdp", "Clicks the first match."),
            entry("double_click", "BaseCase", "basecase", "Clicks twice."),
            entry("save_screenshot", "BaseCase", "basecase", "Saves a PNG."),
            entry(
                "wait_for_text",
                "BaseCase",
                "basecase",
                "Waits until text shows.",
            ),
            entry(
                "assert_text",
                "BaseCase",
                "basecase",
                "Fails unless text is visible.",
            ),
        ]
    }

    fn names(found: &Found<'_>) -> Vec<String> {
        found
            .matches
            .iter()
            .map(|(_, entry)| format!("{}::{}", entry.owner, entry.name))
            .collect()
    }

    #[test]
    fn folding_ascii_in_place_agrees_with_lowercasing_a_copy() {
        let words = ["element", "ünd", "straße", "click", "ist", "for text", ""];
        let texts = [
            "Clicks the ELEMENT",
            "Waits for TEXT",
            "Klickt İSTANBUL Ünd Fenster",
            "Straße",
        ];
        for text in texts {
            let lowered = text.to_lowercase();
            assert!(
                folded_eq(text, &lowered),
                "{text:?} is its own lowercase form"
            );
            assert!(!folded_eq(text, "x"), "{text:?} is not x");
            for word in words {
                assert_eq!(
                    folded_contains(text, word),
                    lowered.contains(word),
                    "{text:?} contains {word:?}"
                );
            }
        }
    }

    #[test]
    fn the_doc_of_a_method_with_other_characters_is_searched() {
        let index = vec![entry("open", "Page", "cdp", "Opens the page — ÜBER fast.")];
        let found = search(&index, "über fast", "any").expect("search entries");
        assert_eq!(names(&found), ["Page::open"]);
        assert_eq!(found.matches[0].0, 40);
    }

    #[test]
    fn an_exact_name_ranks_before_a_name_that_contains_it() {
        let index = sample();
        let found = search(&index, "click", "any").expect("search entries");
        assert_eq!(
            names(&found),
            ["BaseCase::click", "Page::click", "BaseCase::double_click"]
        );
        assert_eq!(found.matches[0].0, 100);
        assert_eq!(found.matches[2].0, 80);
    }

    #[test]
    fn every_word_of_the_query_counts_and_the_doc_is_searched_last() {
        let index = sample();
        let found = search(&index, "text wait", "any").expect("search entries");
        assert_eq!(names(&found)[0], "BaseCase::wait_for_text");
        assert_eq!(found.matches[0].0, 60);

        // Only the documentation mentions "png"; the name does not.
        let found = search(&index, "png", "any").expect("search entries");
        assert_eq!(names(&found), ["BaseCase::save_screenshot"]);
        assert_eq!(found.matches[0].0, 40);

        // A word that is nowhere finds nothing, even if another word matches.
        let found = search(&index, "click banana", "any").expect("search entries");
        assert_eq!(names(&found), Vec::<String>::new());
    }

    #[test]
    fn the_engine_and_the_owner_narrow_the_search() {
        let index = sample();
        let cdp = search(&index, "click", "cdp").expect("search entries");
        assert_eq!(names(&cdp), ["Page::click"]);
        let basecase = search(&index, "click", "basecase").expect("search entries");
        assert!(names(&basecase).iter().all(|n| n.starts_with("BaseCase")));
        let page = search(&index, "Page::click", "any").expect("search entries");
        assert_eq!(names(&page), ["Page::click"]);
    }

    #[test]
    fn a_query_without_words_is_not_a_search() {
        assert!(search(&sample(), "  ::  ", "any").is_none());
        assert!(search(&sample(), "", "any").is_none());
    }

    #[test]
    fn indexed_search_matches_plain_search_across_queries() {
        let embedded = indexed();
        let plain: Vec<ApiEntry> = embedded.iter().map(|item| item.entry.clone()).collect();
        for (query, engine) in [
            ("click", "any"),
            ("Page::click", "any"),
            ("wait text", "basecase"),
            ("screenshot", "cdp"),
        ] {
            let a = search_indexed(embedded, query, engine).expect("indexed search");
            let b = search(&plain, query, engine).expect("plain search");
            assert_eq!(names(&a), names(&b), "query={query:?} engine={engine:?}");
            let a_scores: Vec<u32> = a.matches.iter().map(|(s, _)| *s).collect();
            let b_scores: Vec<u32> = b.matches.iter().map(|(s, _)| *s).collect();
            assert_eq!(a_scores, b_scores, "scores for query={query:?}");

            let top = search_indexed_with_limit(embedded, query, engine, Some(5))
                .expect("limited indexed search");
            assert_eq!(top.matches.len(), a.matches.len());
            let top_names: Vec<String> = top
                .matches
                .iter()
                .take(5)
                .map(|(_, e)| format!("{}::{}", e.owner, e.name))
                .collect();
            assert_eq!(
                top_names,
                names(&a).into_iter().take(5).collect::<Vec<_>>(),
                "top-5 limited search for query={query:?}"
            );
        }
    }

    #[test]
    fn the_embedded_index_is_valid_and_not_empty() {
        let embedded: Result<Vec<ApiEntry>, _> = serde_json::from_str(INDEX_JSON);
        let embedded = embedded.expect("api_index.json parses");
        assert!(
            embedded.len() > 500,
            "the index has only {} entries; run SB_UPDATE_API_INDEX=1 cargo test api_index",
            embedded.len()
        );
        assert!(
            embedded
                .iter()
                .any(|e| e.owner == "BaseCase" && e.name == "click")
        );
        assert!(
            embedded
                .iter()
                .any(|e| e.owner == "Page" && e.engine == "cdp")
        );
    }

    #[tokio::test]
    async fn the_tools_reject_empty_and_out_of_range_arguments() {
        let host = super::super::host(crate::mcp::Settings::new("out"));
        let args = |value: Value| {
            value
                .as_object()
                .cloned()
                .expect("expected cloned option value")
        };

        let error = host
            .call("find_api", args(json!({ "query": "click", "limit": 0 })))
            .await
            .expect_err("call task should fail");
        assert!(
            matches!(error, ToolError::InvalidArgument { .. }),
            "{error}"
        );
        let error = host
            .call("find_api", args(json!({ "query": "!!!" })))
            .await
            .expect_err("call task should fail");
        assert!(
            matches!(error, ToolError::InvalidArgument { .. }),
            "{error}"
        );
        let error = host
            .call("parity_lookup", args(json!({ "python_name": "  " })))
            .await
            .expect_err("call task should fail");
        assert!(
            matches!(error, ToolError::InvalidArgument { .. }),
            "{error}"
        );
    }
}
