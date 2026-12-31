use super::super::client::CdpEvent;
use super::Recording;
use super::model::{
    Har, HarCache, HarContent, HarEntry, HarOptions, HarRequest, HarResponse, HarTimings,
    MAX_ENTRIES, iso_time,
};
use super::stream::{
    HarStreamFormat, HarStreamStats, HarStreamWriter, SharedBuffer, StreamRecordingState,
};
use serde_json::{Value, json};
#[test]
fn a_wall_clock_time_is_utc_with_three_digits_of_milliseconds() {
    assert_eq!(iso_time(1_700_000_000.123), "2023-11-14T22:13:20.123Z");
    assert_eq!(iso_time(1_700_000_000.0), "2023-11-14T22:13:20.000Z");
    assert_eq!(iso_time(1_700_000_000.1), "2023-11-14T22:13:20.100Z");
    assert_eq!(iso_time(-1.5), "1969-12-31T23:59:58.500Z");
    assert_eq!(
        iso_time(f64::MAX),
        "",
        "a time no calendar holds is left blank"
    );
}

fn event(method: &str, params: Value) -> CdpEvent {
    CdpEvent {
        method: method.to_owned(),
        params,
        session_id: Some("S1".to_owned()),
    }
}

#[test]
fn past_the_entry_cap_nothing_more_is_kept() {
    let mut recording = Recording::new("T1".to_owned(), "S1".to_owned(), HarOptions::new());
    for n in 0..MAX_ENTRIES {
        let params = json!({
            "requestId": format!("R{n}"), "timestamp": 1.0,
            "request": { "url": "https://a.test/" },
        });
        recording.note(&event("Network.requestWillBeSent", params));
    }

    // Navigations whose wire headers come first, as they may.
    for n in 0..100 {
        let id = format!("X{n}");
        let headers = json!({ "requestId": id, "statusCode": 200, "headers": {} });
        recording.note(&event(
            "Network.requestWillBeSentExtraInfo",
            headers.clone(),
        ));
        recording.note(&event("Network.responseReceivedExtraInfo", headers));
        let request = json!({
            "requestId": id, "loaderId": id, "frameId": "T1", "type": "Document",
            "timestamp": 2.0, "request": { "url": "https://b.test/" },
        });
        recording.note(&event("Network.requestWillBeSent", request));
    }

    assert_eq!(recording.entries.len(), MAX_ENTRIES);
    assert_eq!(recording.dropped, 100);
    assert!(recording.early_request_extra.is_empty());
    assert!(recording.pending_response_extra.is_empty());
    assert!(
        recording.pages.is_empty(),
        "no page for a dropped navigation"
    );
}

fn sample_har_entry(url: &str) -> HarEntry {
    HarEntry {
        pageref: Some("page_1".to_owned()),
        started_date_time: "2026-11-23T12:00:00.000Z".to_owned(),
        time: 42.0,
        request: HarRequest {
            method: "GET".to_owned(),
            url: url.to_owned(),
            http_version: "HTTP/1.1".to_owned(),
            cookies: Vec::new(),
            headers: Vec::new(),
            query_string: Vec::new(),
            post_data: None,
            headers_size: -1,
            body_size: 0,
            comment: None,
        },
        response: HarResponse {
            status: 200,
            status_text: "OK".to_owned(),
            http_version: "HTTP/1.1".to_owned(),
            cookies: Vec::new(),
            headers: Vec::new(),
            content: HarContent {
                size: 13,
                compression: None,
                mime_type: "text/plain".to_owned(),
                text: Some("Hello, world!".to_owned()),
                encoding: None,
                comment: None,
            },
            redirect_url: String::new(),
            headers_size: -1,
            body_size: -1,
            comment: None,
            transfer_size: Some(13),
            error: None,
        },
        cache: HarCache::default(),
        timings: HarTimings {
            blocked: 0.0,
            dns: -1.0,
            connect: -1.0,
            send: 1.0,
            wait: 20.0,
            receive: 21.0,
            ssl: -1.0,
            comment: None,
        },
        server_ip_address: Some("127.0.0.1".to_owned()),
        connection: Some("1".to_owned()),
        comment: None,
        resource_type: Some("document".to_owned()),
    }
}

#[tokio::test]
async fn streaming_writer_jsonl_outputs_valid_lines() {
    let buffer = SharedBuffer::new();
    let mut writer = HarStreamWriter::from_writer(buffer.clone()).jsonl();
    assert_eq!(writer.stream_format(), HarStreamFormat::JsonLines);

    let entry1 = sample_har_entry("https://example.com/api/1");
    let entry2 = sample_har_entry("https://example.com/api/2");
    writer.write_entry(&entry1).await.expect("write entry 1");
    writer.write_entry(&entry2).await.expect("write entry 2");
    let stats = writer.finish().await.expect("finish writer");

    assert_eq!(stats.entries_count, 2);
    assert!(stats.bytes_written > 0);

    let output = buffer.to_string_lossy();
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(lines.len(), 2);

    let parsed1: HarEntry = serde_json::from_str(lines[0]).expect("parse line 1");
    let parsed2: HarEntry = serde_json::from_str(lines[1]).expect("parse line 2");
    assert_eq!(parsed1.request.url, "https://example.com/api/1");
    assert_eq!(parsed2.request.url, "https://example.com/api/2");
}

#[tokio::test]
async fn streaming_writer_har_chunks_outputs_valid_har() {
    let buffer = SharedBuffer::new();
    let mut writer = HarStreamWriter::from_writer(buffer.clone()).har_chunks();
    assert_eq!(writer.stream_format(), HarStreamFormat::HarChunks);

    let entry1 = sample_har_entry("https://example.com/item/a");
    let entry2 = sample_har_entry("https://example.com/item/b");
    writer.write_entry(&entry1).await.expect("write entry 1");
    writer.write_entry(&entry2).await.expect("write entry 2");
    let stats = writer.finish().await.expect("finish writer");

    assert_eq!(stats.entries_count, 2);

    let output = buffer.to_string_lossy();
    let har: Har = serde_json::from_str(&output).expect("parse complete HAR");
    assert_eq!(har.log.version, "1.2");
    assert_eq!(har.log.creator.name, "seleniumbase-rs");
    assert_eq!(har.log.entries.len(), 2);
    assert_eq!(har.log.entries[0].request.url, "https://example.com/item/a");
    assert_eq!(har.log.entries[1].request.url, "https://example.com/item/b");
}

#[tokio::test]
async fn streaming_writer_from_path_writes_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file_path = dir.path().join("stream.jsonl");

    let mut writer = HarStreamWriter::from_path(&file_path)
        .await
        .expect("from_path");
    let entry = sample_har_entry("https://example.com/file");
    writer.write_entry(&entry).await.expect("write_entry");
    let stats = writer.finish().await.expect("finish");

    assert_eq!(stats.entries_count, 1);
    let content = std::fs::read_to_string(&file_path).expect("read file");
    assert!(content.contains("https://example.com/file"));
}

#[test]
fn stream_recording_state_emits_without_buffering() {
    let mut state = StreamRecordingState::new("T1".into(), "S1".into(), HarOptions::new());

    for i in 0u32..50 {
        let id = format!("REQ_{i}");
        let req_params = json!({
            "requestId": id,
            "timestamp": 10.0 + f64::from(i),
            "wallTime": 1_700_000_000.0 + f64::from(i),
            "type": "XHR",
            "request": {
                "url": format!("https://example.com/data/{i}"),
                "method": "GET",
                "headers": {}
            }
        });
        let (hop, _) = state.request_will_be_sent(&req_params);
        assert!(hop.is_none());
        // Exactly 1 entry in flight
        assert_eq!(state.in_flight_count(), 1);

        let resp_params = json!({
            "requestId": id,
            "timestamp": 10.5 + f64::from(i),
            "type": "XHR",
            "hasExtraInfo": false,
            "response": {
                "status": 200,
                "statusText": "OK",
                "headers": {},
                "mimeType": "application/json"
            }
        });
        state.response_received(&resp_params);

        let finish_params = json!({
            "requestId": id,
            "timestamp": 11.0 + f64::from(i),
            "encodedDataLength": 100.0
        });
        let finished_entry = state
            .loading_finished(&finish_params)
            .expect("loading_finished should succeed");
        let entry = finished_entry.expect("entry must be completed");
        assert_eq!(entry.request.url, format!("https://example.com/data/{i}"));

        // Zero entries remaining in flight!
        assert_eq!(
            state.in_flight_count(),
            0,
            "in_flight must be empty after request finishes, preventing memory bloat"
        );
    }
}

#[test]
fn stream_recording_state_handles_redirects() {
    let mut state = StreamRecordingState::new("T1".into(), "S1".into(), HarOptions::new());
    let id = "REDIR_1";

    // Hop 1
    let req1 = json!({
        "requestId": id,
        "timestamp": 1.0,
        "wallTime": 1_700_000_000.0,
        "type": "Document",
        "request": { "url": "https://example.com/old", "method": "GET", "headers": {} }
    });
    let (completed, _) = state.request_will_be_sent(&req1);
    assert!(completed.is_none());

    // Hop 2 with redirectResponse
    let req2 = json!({
        "requestId": id,
        "timestamp": 1.5,
        "redirectHasExtraInfo": false,
        "redirectResponse": {
            "status": 302,
            "statusText": "Found",
            "headers": { "Location": "https://example.com/new" },
            "mimeType": "text/html"
        },
        "type": "Document",
        "request": { "url": "https://example.com/new", "method": "GET", "headers": {} }
    });
    let (hop1, _) = state.request_will_be_sent(&req2);
    let hop1 = hop1.expect("hop 1 must be emitted on redirect");
    assert_eq!(hop1.request.url, "https://example.com/old");
    assert_eq!(hop1.response.status, 302);

    // Hop 2 finishes
    let finish_params = json!({
        "requestId": id,
        "timestamp": 2.0,
        "encodedDataLength": 500.0
    });
    let resp2 = json!({
        "requestId": id,
        "timestamp": 1.8,
        "hasExtraInfo": false,
        "response": { "status": 200, "statusText": "OK", "headers": {}, "mimeType": "text/html" }
    });
    state.response_received(&resp2);
    let hop2 = state
        .loading_finished(&finish_params)
        .expect("loading_finished")
        .expect("hop 2");
    assert_eq!(hop2.request.url, "https://example.com/new");
    assert_eq!(hop2.response.status, 200);

    assert_eq!(state.in_flight_count(), 0);
}

#[test]
fn format_display_and_from_str() {
    use std::str::FromStr;
    assert_eq!(HarStreamFormat::JsonLines.to_string(), "jsonl");
    assert_eq!(HarStreamFormat::HarChunks.to_string(), "har-chunks");
    assert_eq!(HarStreamFormat::RawEvents.to_string(), "raw-events");

    assert_eq!(
        HarStreamFormat::from_str("jsonl").expect("parse serialized payload"),
        HarStreamFormat::JsonLines
    );
    assert_eq!(
        HarStreamFormat::from_str("har").expect("parse serialized payload"),
        HarStreamFormat::HarChunks
    );
    assert_eq!(
        HarStreamFormat::from_str("raw").expect("parse serialized payload"),
        HarStreamFormat::RawEvents
    );
    assert!(HarStreamFormat::from_str("invalid").is_err());

    let stats = HarStreamStats {
        entries_count: 5,
        bytes_written: 1024,
    };
    assert_eq!(stats.to_string(), "5 entries, 1024 bytes written");
}
