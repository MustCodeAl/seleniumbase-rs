//! Unit tests for the `query_docs` tool and its ranking/excerpt helpers.

use serde_json::{Map, Value, json};

use super::search::{excerpt, parse_query, score_candidate};
use crate::mcp::Settings;
use crate::mcp::dev::host;
use crate::mcp::tool::ToolError;

fn json_args(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        other => panic!("test arguments must be a JSON object, got {other}"),
    }
}

#[tokio::test]
async fn query_docs_rejects_empty_and_punctuation_queries() {
    let server = host(Settings::new("out"));
    for bad in ["", "   ", "!!!"] {
        let err = server
            .call("query_docs", json_args(json!({ "query": bad })))
            .await
            .expect_err("empty or punctuation-only query must fail");
        assert!(
            matches!(err, ToolError::InvalidArgument { ref name, .. } if name == "query"),
            "unexpected error for {bad:?}: {err}"
        );
    }
}

#[tokio::test]
async fn query_docs_finds_llms_matches() {
    let server = host(Settings::new("out"));
    let out = server
        .call(
            "query_docs",
            json_args(json!({ "query": "ErrorRemediation", "scope": "llms" })),
        )
        .await
        .expect("llms query succeeds");
    let body = out.as_json().expect("query_docs returns JSON");
    assert_eq!(body["query"], "ErrorRemediation");
    assert_eq!(body["scope"], "llms");
    let total = body["total_matches"]
        .as_u64()
        .expect("total_matches is an integer");
    let matches = body["matches"].as_array().expect("matches is an array");
    assert!(total >= 1 && !matches.is_empty(), "{body}");
    assert!(matches.iter().all(|m| m["source"] == "llms"), "{body}");
    assert!(
        matches.iter().any(|m| {
            m["snippet"]
                .as_str()
                .is_some_and(|text| text.contains("ErrorRemediation"))
        }),
        "{body}"
    );
}

#[tokio::test]
async fn query_docs_finds_api_matches_and_ranks_exact_first() {
    let server = host(Settings::new("out"));
    let out = server
        .call(
            "query_docs",
            json_args(json!({ "query": "save_screenshot", "scope": "api" })),
        )
        .await
        .expect("api query succeeds");
    let body = out.as_json().expect("query_docs returns JSON");
    assert_eq!(body["scope"], "api");
    let matches = body["matches"].as_array().expect("matches is an array");
    assert!(!matches.is_empty(), "{body}");
    assert!(matches.iter().all(|m| m["source"] == "api"), "{body}");
    let top_heading = matches[0]["heading"]
        .as_str()
        .expect("top match has heading");
    assert!(
        top_heading.ends_with("::save_screenshot"),
        "expected exact method first, got {top_heading}"
    );
}

#[tokio::test]
async fn query_docs_finds_parity_and_combined_all_scope_matches() {
    let server = host(Settings::new("out"));
    let parity_out = server
        .call(
            "query_docs",
            json_args(json!({ "query": "click", "scope": "parity", "limit": 5 })),
        )
        .await
        .expect("parity query succeeds");
    let parity_body = parity_out.as_json().expect("query_docs returns JSON");
    let parity_matches = parity_body["matches"]
        .as_array()
        .expect("matches is an array");
    assert!(!parity_matches.is_empty(), "{parity_body}");
    assert!(
        parity_matches.iter().all(|m| m["source"] == "parity"),
        "{parity_body}"
    );

    let all_out = server
        .call("query_docs", json_args(json!({ "query": "Pure CDP" })))
        .await
        .expect("default all-scope query succeeds");
    let all_body = all_out.as_json().expect("query_docs returns JSON");
    assert_eq!(all_body["scope"], "all");
    assert!(
        !all_body["matches"]
            .as_array()
            .expect("matches is an array")
            .is_empty(),
        "{all_body}"
    );
}

#[tokio::test]
async fn query_docs_enforces_limit_cap_and_bounds() {
    let server = host(Settings::new("out"));
    let out = server
        .call(
            "query_docs",
            json_args(json!({ "query": "click", "scope": "api", "limit": 2 })),
        )
        .await
        .expect("bounded query succeeds");
    let body = out.as_json().expect("query_docs returns JSON");
    let matches = body["matches"].as_array().expect("matches is an array");
    let total = body["total_matches"]
        .as_u64()
        .expect("total_matches is an integer");
    assert_eq!(matches.len(), 2, "{body}");
    assert!(total > 2, "{body}");

    for bad_limit in [0, 51] {
        let err = server
            .call(
                "query_docs",
                json_args(json!({ "query": "click", "limit": bad_limit })),
            )
            .await
            .expect_err("out-of-range limit must fail");
        assert!(
            matches!(err, ToolError::InvalidArgument { ref name, .. } if name == "limit"),
            "unexpected error for limit={bad_limit}: {err}"
        );
    }
}

#[test]
fn multi_term_and_exact_matches_outrank_partial_matches() {
    let query = parse_query("wait for text").expect("valid query");
    let exact = score_candidate(&query, Some("wait_for_text"), "basecase::wait_for_text", "")
        .expect("exact matches");
    let multi = score_candidate(&query, None, "guide", "wait for visible text on page")
        .expect("multi-term matches");
    let partial =
        score_candidate(&query, None, "guide", "plain text helper").expect("single-term matches");
    assert!(
        exact > multi,
        "exact ({exact}) should exceed multi ({multi})"
    );
    assert!(
        multi > partial,
        "multi ({multi}) should exceed partial ({partial})"
    );
}

#[test]
fn excerpt_handles_multibyte_utf8_boundaries_safely() {
    let text = "Alpha — Beta · Gamma — ErrorRemediation · Delta — Epsilon";
    let lower = text.to_lowercase();
    let terms = vec![String::from("errorremediation")];
    let clipped = excerpt(text, &lower, &terms, 30);
    assert!(clipped.contains("ErrorRemediation"), "{clipped}");
    assert!(clipped.starts_with("..."), "{clipped}");
    assert!(clipped.ends_with("..."), "{clipped}");
}
