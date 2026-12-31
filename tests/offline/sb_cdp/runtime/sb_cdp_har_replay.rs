//! Offline HAR replay tests against a scripted browser.
//! Run with `cargo test --features test-util --test offline sb_cdp_har_replay`.

#![cfg(feature = "test-util")]

use base64::Engine as _;
use seleniumbase_rs::ErrorKind;
use seleniumbase_rs::sb_cdp::{
    Browser, Har, HarReplayOptions, HarUnmatchedPolicy, MockCtrl, Outcome, Page,
};
use serde_json::{Value, json};

async fn page() -> (Page, MockCtrl) {
    let (browser, mock) = Browser::new_mocked();
    (
        browser
            .default_page()
            .await
            .expect("default page should succeed"),
        mock,
    )
}

fn pause(mock: &MockCtrl, id: &str, url: &str, method: &str, kind: &str) {
    mock.emit(
        "Fetch.requestPaused",
        json!({
            "requestId": id,
            "resourceType": kind,
            "request": { "url": url, "method": method, "headers": { "Accept": "*/*" } },
        }),
        Some("S1"),
    );
}

async fn settle() {
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
}

fn only(mock: &MockCtrl, method: &str) -> Value {
    let calls = mock.calls_to(method);
    assert_eq!(calls.len(), 1, "expected one {method}, got {calls:?}");
    calls[0].params.clone()
}

fn sample_har_json() -> String {
    let png_b64 = base64::engine::general_purpose::STANDARD.encode(b"\x89PNG\r\n\x1a\n");
    json!({
        "log": {
            "version": "1.2",
            "creator": { "name": "test", "version": "1.0" },
            "entries": [
                {
                    "startedDateTime": "2026-01-01T00:00:00.000Z",
                    "time": 10.0,
                    "request": {
                        "method": "GET",
                        "url": "https://app.test/api/user?id=1",
                        "httpVersion": "HTTP/2",
                        "cookies": [],
                        "headers": [],
                        "queryString": [],
                        "headersSize": -1,
                        "bodySize": 0
                    },
                    "response": {
                        "status": 200,
                        "statusText": "OK",
                        "httpVersion": "HTTP/2",
                        "cookies": [],
                        "headers": [
                            { "name": ":status", "value": "200" },
                            { "name": "Content-Type", "value": "application/json" },
                            { "name": "Content-Encoding", "value": "gzip" }
                        ],
                        "content": {
                            "size": 15,
                            "mimeType": "application/json",
                            "text": "{\"name\":\"ada\"}"
                        },
                        "redirectURL": "",
                        "headersSize": -1,
                        "bodySize": 15
                    },
                    "cache": {},
                    "timings": { "blocked": -1, "dns": -1, "connect": -1, "ssl": -1, "send": 1, "wait": 8, "receive": 1 }
                },
                {
                    "startedDateTime": "2026-01-01T00:00:00.010Z",
                    "time": 5.0,
                    "request": {
                        "method": "GET",
                        "url": "https://app.test/logo.png",
                        "httpVersion": "HTTP/1.1",
                        "cookies": [],
                        "headers": [],
                        "queryString": [],
                        "headersSize": -1,
                        "bodySize": 0
                    },
                    "response": {
                        "status": 200,
                        "statusText": "OK",
                        "httpVersion": "HTTP/1.1",
                        "cookies": [],
                        "headers": [
                            { "name": "Content-Type", "value": "image/png" }
                        ],
                        "content": {
                            "size": 8,
                            "mimeType": "image/png",
                            "text": png_b64,
                            "encoding": "base64"
                        },
                        "redirectURL": "",
                        "headersSize": -1,
                        "bodySize": 8
                    },
                    "cache": {},
                    "timings": { "blocked": -1, "dns": -1, "connect": -1, "ssl": -1, "send": 1, "wait": 3, "receive": 1 }
                },
                {
                    "startedDateTime": "2026-01-01T00:00:00.020Z",
                    "time": 1.0,
                    "request": {
                        "method": "GET",
                        "url": "https://app.test/failed",
                        "httpVersion": "",
                        "cookies": [],
                        "headers": [],
                        "queryString": [],
                        "headersSize": -1,
                        "bodySize": 0
                    },
                    "response": {
                        "status": 0,
                        "statusText": "",
                        "httpVersion": "",
                        "cookies": [],
                        "headers": [],
                        "content": { "size": 0, "mimeType": "" },
                        "redirectURL": "",
                        "headersSize": -1,
                        "bodySize": 0
                    },
                    "cache": {},
                    "timings": { "blocked": -1, "dns": -1, "connect": -1, "ssl": -1, "send": 0, "wait": 0, "receive": 0 }
                }
            ]
        }
    })
    .to_string()
}

#[test_log::test(tokio::test)]
async fn replay_har_serves_text_and_base64_entries_and_skips_status_zero() {
    let (page, mock) = page().await;
    let har = Har::from_json(&sample_har_json()).expect("parse from JSON");

    let replayer = page
        .replay_har(&har)
        .await
        .expect("replay har should succeed");
    assert_eq!(replayer.entry_count(), 2);

    pause(
        &mock,
        "R1",
        "https://app.test/api/user?id=1",
        "GET",
        "Fetch",
    );
    settle().await;
    let fulfilled = only(&mock, "Fetch.fulfillRequest");
    assert_eq!(fulfilled["requestId"], "R1");
    assert_eq!(fulfilled["responseCode"], 200);
    let headers = fulfilled["responseHeaders"]
        .as_array()
        .expect("JSON value should be an array");
    let names: Vec<_> = headers
        .iter()
        .map(|h| h["name"].as_str().expect("JSON value should be a string"))
        .collect();
    assert!(names.contains(&"Content-Type"));
    assert!(!names.contains(&":status"));
    assert!(!names.contains(&"Content-Encoding"));

    let decoded = base64::engine::general_purpose::STANDARD
        .decode(
            fulfilled["body"]
                .as_str()
                .expect("JSON value should be a string"),
        )
        .expect("decode payload");
    assert_eq!(decoded, br#"{"name":"ada"}"#);

    replayer.stop().await.expect("stop session or service");
}

#[test_log::test(tokio::test)]
async fn replay_har_unmatched_policies_abort_not_found_and_fallback() {
    let har = Har::from_json(&sample_har_json()).expect("parse from JSON");

    // Abort policy
    let (page_abort, mock_abort) = page().await;
    let _r1 = page_abort
        .replay_har_with(
            &har,
            HarReplayOptions::new().unmatched(HarUnmatchedPolicy::Abort),
        )
        .await
        .expect("replay har with should succeed");
    pause(
        &mock_abort,
        "R_MISS",
        "https://app.test/other",
        "GET",
        "Fetch",
    );
    settle().await;
    let failed = only(&mock_abort, "Fetch.failRequest");
    assert_eq!(failed["errorReason"], "BlockedByClient");

    // NotFound policy
    let (page_404, mock_404) = page().await;
    let _r2 = page_404
        .replay_har_with(
            &har,
            HarReplayOptions::new().unmatched(HarUnmatchedPolicy::NotFound),
        )
        .await
        .expect("replay har with should succeed");
    pause(&mock_404, "R_404", "https://app.test/other", "GET", "Fetch");
    settle().await;
    let fulfilled = only(&mock_404, "Fetch.fulfillRequest");
    assert_eq!(fulfilled["responseCode"], 404);

    // Fallback policy
    let (page_fb, mock_fb) = page().await;
    let r3 = page_fb
        .replay_har(&har)
        .await
        .expect("replay har should succeed");
    pause(&mock_fb, "R_FB", "https://app.test/other", "GET", "Fetch");
    settle().await;
    let continued = only(&mock_fb, "Fetch.continueRequest");
    assert_eq!(continued["requestId"], "R_FB");
    assert_eq!(
        r3.log().last().expect("slice should be non-empty").outcome,
        Outcome::Continued
    );
}

#[test_log::test(tokio::test)]
async fn replay_har_ignore_query_and_file_loading() {
    let (page, mock) = page().await;
    let dir = tempfile::tempdir().expect("create temp directory");
    let har_path = dir.path().join("fixture.har");
    std::fs::write(&har_path, sample_har_json()).expect("write test file");

    let replayer = page
        .replay_har_file(
            &har_path,
            HarReplayOptions::new()
                .ignore_query(true)
                .url_filter("/api/"),
        )
        .await
        .expect("replay har file should succeed");
    assert_eq!(replayer.entry_count(), 1);

    pause(
        &mock,
        "R_Q",
        "https://app.test/api/user?id=999",
        "GET",
        "Fetch",
    );
    settle().await;
    let fulfilled = only(&mock, "Fetch.fulfillRequest");
    assert_eq!(fulfilled["requestId"], "R_Q");
    assert_eq!(fulfilled["responseCode"], 200);
}

#[test_log::test(tokio::test)]
async fn replay_har_rejects_invalid_base64_body() {
    let (page, _mock) = page().await;
    let bad_har = json!({
        "log": {
            "version": "1.2",
            "creator": { "name": "test", "version": "1.0" },
            "entries": [{
                "startedDateTime": "2026-01-01T00:00:00.000Z",
                "time": 1.0,
                "request": {
                    "method": "GET", "url": "https://app.test/bad", "httpVersion": "HTTP/1.1",
                    "cookies": [], "headers": [], "queryString": [], "headersSize": -1, "bodySize": 0
                },
                "response": {
                    "status": 200, "statusText": "OK", "httpVersion": "HTTP/1.1",
                    "cookies": [], "headers": [],
                    "content": { "size": 4, "mimeType": "text/plain", "text": "!!!not-base64!!!", "encoding": "base64" },
                    "redirectURL": "", "headersSize": -1, "bodySize": 4
                },
                "cache": {},
                "timings": { "blocked": -1, "dns": -1, "connect": -1, "ssl": -1, "send": 0, "wait": 0, "receive": 0 }
            }]
        }
    })
    .to_string();
    let har = Har::from_json(&bad_har).expect("parse from JSON");
    let err = page
        .replay_har(&har)
        .await
        .expect_err("replay har should fail");
    assert!(matches!(err.kind(), ErrorKind::Parse { .. }));
}
