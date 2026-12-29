//! Offline unit tests for `sbrs session` registry, snapshotting, probing, and ops.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::PathBuf;

use serde_json::json;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::launch::{EndpointProbe, PROBE_TIMEOUT, probe_endpoint};
use super::ops::{close, evaluate_and_prune_list, format_list_text};
use super::registry::{
    DEFAULT_SESSION_NAME, RegistryError, SessionEntry, SessionRegistry, load_registry,
    registry_path_from, save_registry, validate_session_name,
};
use super::snapshot::{
    PageSnapshot, filter_elements, format_text, parse_raw_elements, ref_map, to_json,
};
use crate::args::session::SessionCloseArgs;

fn sample_entry(name: &str, port: u16, pid: Option<u32>) -> SessionEntry {
    SessionEntry {
        name: name.to_owned(),
        ws_url: format!("ws://127.0.0.1:{port}/devtools/browser/test-{name}"),
        host: "127.0.0.1".to_owned(),
        port,
        pid,
        active_url: format!("https://example.test/{name}"),
        created_at: "2026-12-29T08:00:00Z".to_owned(),
        profile_dir: None,
        managed: pid.is_some(),
        refs: BTreeMap::new(),
    }
}

/// Allocates and immediately drops a loopback listener to obtain a likely-unused port.
fn unused_loopback_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback port");
    listener.local_addr().expect("local addr").port()
}

#[test]
fn registry_path_honors_env_override_then_cache_then_home() {
    let overridden = registry_path_from(
        Some(OsStr::new("/tmp/custom-sessions")),
        Some(PathBuf::from("/tmp/cache")),
        Some(PathBuf::from("/tmp/home")),
    );
    assert_eq!(
        overridden,
        PathBuf::from("/tmp/custom-sessions/sessions.json")
    );

    let empty_env = registry_path_from(
        Some(OsStr::new("")),
        Some(PathBuf::from("/tmp/cache")),
        Some(PathBuf::from("/tmp/home")),
    );
    assert_eq!(empty_env, PathBuf::from("/tmp/cache/sbrs/sessions.json"));

    let home_fallback = registry_path_from(None, None, Some(PathBuf::from("/tmp/home")));
    assert_eq!(
        home_fallback,
        PathBuf::from("/tmp/home/.cache/sbrs/sessions.json")
    );
}

#[test]
fn session_name_validation_rejects_empty_traversal_and_bad_chars() {
    for good in ["default", "work", "qa-1", "stage_2.0", "A9"] {
        assert!(
            validate_session_name(good).is_ok(),
            "expected valid session name: {good}"
        );
    }
    let too_long = "a".repeat(65);
    for bad in [
        "",
        ".",
        "..",
        "../escape",
        "a/b",
        "has space",
        "bad:name",
        &too_long,
    ] {
        let err = validate_session_name(bad).expect_err("invalid session name must fail");
        assert!(
            matches!(err, RegistryError::InvalidName { .. }),
            "unexpected error for {bad:?}: {err}"
        );
    }
}

#[test]
fn missing_registry_loads_empty_and_atomic_save_round_trips_all_fields() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("nested").join("sessions.json");

    let empty = load_registry(&path).expect("missing file returns empty registry");
    assert!(empty.sessions.is_empty());
    assert!(empty.default_session.is_none());

    let mut entry = sample_entry("work", 9222, Some(42_420));
    entry.profile_dir = Some("/tmp/sbrs-profile".to_owned());
    entry.refs.insert("e1".to_owned(), "#submit".to_owned());
    entry
        .refs
        .insert("e2".to_owned(), "input[name=\"email\"]".to_owned());

    let mut reg = SessionRegistry::default();
    reg.upsert(entry.clone()).expect("upsert work");
    save_registry(&path, &reg).expect("atomic save succeeds");

    let reloaded = load_registry(&path).expect("reload saved registry");
    assert_eq!(reloaded.default_session.as_deref(), Some("work"));
    assert_eq!(reloaded.sessions.get("work"), Some(&entry));
}

#[test]
fn upsert_remove_and_clear_rebalance_default_session() {
    let mut reg = SessionRegistry::default();
    reg.upsert(sample_entry(DEFAULT_SESSION_NAME, 9222, Some(100)))
        .expect("upsert default");
    reg.upsert(sample_entry("work", 9223, Some(101)))
        .expect("upsert work");
    assert_eq!(reg.default_session.as_deref(), Some("work"));

    // Removing the default falls back to "default" when present.
    let removed = reg.remove("work").expect("work removed");
    assert_eq!(removed.port, 9223);
    assert_eq!(reg.default_session.as_deref(), Some(DEFAULT_SESSION_NAME));

    // With two non-default sessions, removing the current default clears default_session.
    reg.remove(DEFAULT_SESSION_NAME);
    reg.upsert(sample_entry("alpha", 9224, None))
        .expect("alpha");
    reg.upsert(sample_entry("beta", 9225, None)).expect("beta");
    reg.upsert(sample_entry("gamma", 9226, None))
        .expect("gamma");
    reg.remove("gamma");
    assert_eq!(reg.default_session, None);

    // Removing until one remains re-selects the lone session as default.
    reg.remove("alpha");
    reg.default_session = None;
    let resolved = reg.resolve(None).expect("lone session resolves");
    assert_eq!(resolved.name, "beta");

    let cleared = reg.clear();
    assert_eq!(cleared.len(), 1);
    assert!(reg.sessions.is_empty());
    assert!(reg.default_session.is_none());
}

#[test]
fn resolve_handles_explicit_name_default_single_empty_and_ambiguous_states() {
    let empty = SessionRegistry::default();
    assert!(matches!(
        empty.resolve(None),
        Err(RegistryError::NoSessions)
    ));
    assert!(matches!(
        empty.resolve(Some("missing")),
        Err(RegistryError::NotFound { .. })
    ));

    let mut reg = SessionRegistry::default();
    reg.upsert(sample_entry("alpha", 9222, Some(10)))
        .expect("alpha");
    reg.upsert(sample_entry("beta", 9223, Some(11)))
        .expect("beta");

    assert_eq!(reg.resolve(Some("alpha")).expect("alpha").port, 9222);
    assert_eq!(reg.resolve(None).expect("default beta").name, "beta");

    let not_found = reg.resolve(Some("ghost")).expect_err("ghost missing");
    assert!(not_found.to_string().contains("alpha, beta"), "{not_found}");

    // Clearing default_session with 2 non-"default" sessions yields AmbiguousDefault.
    reg.default_session = None;
    let ambiguous = reg.resolve(None).expect_err("ambiguous default");
    assert!(
        matches!(ambiguous, RegistryError::AmbiguousDefault { .. }),
        "{ambiguous}"
    );
    assert!(ambiguous.to_string().contains("--name"), "{ambiguous}");
}

#[test]
fn corrupt_or_incompatible_registry_returns_corrupt_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("sessions.json");

    for (label, contents) in [
        ("invalid syntax", "{ not json"),
        ("non-object root", "[]"),
        ("unsupported version", r#"{"version":99,"sessions":{}}"#),
        ("missing sessions", r#"{"version":1}"#),
        (
            "mismatched key",
            r#"{"version":1,"sessions":{"a":{"name":"b","ws_url":"ws://127.0.0.1:9222","host":"127.0.0.1","port":9222,"pid":null,"active_url":"https://a","created_at":"2026-01-01T00:00:00Z"}}}"#,
        ),
        (
            "zero port",
            r#"{"version":1,"sessions":{"a":{"name":"a","ws_url":"ws://127.0.0.1:0","host":"127.0.0.1","port":0,"pid":null,"active_url":"https://a","created_at":"2026-01-01T00:00:00Z"}}}"#,
        ),
    ] {
        std::fs::write(&path, contents).expect("write corrupt fixture");
        let err = load_registry(&path).expect_err("corrupt file must fail");
        assert!(
            matches!(
                err,
                RegistryError::Corrupt { .. } | RegistryError::Json { .. }
            ),
            "{label}: expected Corrupt or Json, got {err}"
        );
    }
}

#[test]
fn resolve_selector_maps_snapshot_refs_and_passes_normal_selectors() {
    let mut entry = sample_entry("work", 9222, Some(1));
    entry.refs.insert("e1".to_owned(), "#login-btn".to_owned());
    entry
        .refs
        .insert("e2".to_owned(), "input[name=\"user\"]".to_owned());

    assert_eq!(entry.resolve_selector("e1").expect("e1"), "#login-btn");
    assert_eq!(
        entry.resolve_selector("@e2").expect("@e2"),
        "input[name=\"user\"]"
    );
    assert_eq!(
        entry.resolve_selector("button.primary").expect("css"),
        "button.primary"
    );
    assert_eq!(
        entry.resolve_selector("//a[@href]").expect("xpath"),
        "//a[@href]"
    );
    // Unmapped bare `e99` passes through; explicit `@e99` errors with guidance.
    assert_eq!(entry.resolve_selector("e99").expect("bare"), "e99");
    let err = entry.resolve_selector("@e99").expect_err("unknown @ref");
    assert!(err.contains("unknown snapshot ref '@e99'"), "{err}");
}

#[test]
fn snapshot_parse_filter_and_rendering_cover_refs_find_and_json() {
    let raw = json!([
        {
            "role": "heading",
            "name": "Sign in",
            "tag": "h1",
            "selector": "h1",
            "interactive": false,
            "depth": 0
        },
        {
            "role": "textbox",
            "name": "Email",
            "tag": "input",
            "selector": "#email",
            "value": "alice@example.com",
            "interactive": true,
            "depth": 1
        },
        {
            "role": "button",
            "name": "Continue",
            "tag": "button",
            "selector": "#submit",
            "disabled": true,
            "interactive": true,
            "depth": 1
        },
        {
            "role": "link",
            "name": "Forgot password",
            "tag": "a",
            "selector": "a[href=\"/reset\"]",
            "href": "/reset",
            "interactive": true,
            "depth": 1
        }
    ]);

    let elements = parse_raw_elements(&raw);
    assert_eq!(elements.len(), 4);
    assert_eq!(elements[0].ref_id, "e1");
    assert_eq!(elements[3].ref_id, "e4");

    let refs = ref_map(&elements);
    assert_eq!(refs.get("e2").map(String::as_str), Some("#email"));
    assert_eq!(refs.get("e3").map(String::as_str), Some("#submit"));

    let filtered = filter_elements(elements.clone(), Some("EMAIL"));
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].ref_id, "e2");

    let snap = PageSnapshot {
        session: "work".to_owned(),
        url: "https://example.test/login".to_owned(),
        title: "Login".to_owned(),
        full: false,
        find: None,
        elements,
    };
    let text = format_text(&snap);
    assert!(
        text.contains("Page: Login (https://example.test/login)"),
        "{text}"
    );
    assert!(
        text.contains("[e2] textbox \"Email\" value=\"alice@example.com\""),
        "{text}"
    );
    assert!(
        text.contains("[e3] button \"Continue\" [disabled]"),
        "{text}"
    );
    assert!(
        text.contains("[e4] link \"Forgot password\" -> /reset"),
        "{text}"
    );

    let payload = to_json(&snap);
    assert_eq!(payload["session"], "work");
    assert_eq!(payload["count"], 4);
    assert_eq!(payload["elements"][2]["ref"], "e3");
    assert_eq!(payload["elements"][2]["disabled"], true);
}

#[tokio::test]
async fn probe_endpoint_and_list_distinguish_live_and_dead_sessions_and_prune() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind fake devtools listener");
    let live_port = listener.local_addr().expect("live local addr").port();
    let ws = format!("ws://127.0.0.1:{live_port}/devtools/browser/fake-id");
    let ws_clone = ws.clone();

    let server = tokio::spawn(async move {
        // Serve multiple HTTP requests for probe_endpoint (/json/version + /json/list).
        for _ in 0..8 {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 1024];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let body = if req.contains("GET /json/list") {
                r#"[{"type":"page","url":"https://live.example/dashboard"}]"#.to_owned()
            } else {
                format!(r#"{{"Browser":"Chrome/135.0","webSocketDebuggerUrl":"{ws_clone}"}}"#)
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            if stream.write_all(response.as_bytes()).await.is_err() {
                continue;
            }
            if stream.shutdown().await.is_err() {
                continue;
            }
        }
    });

    let dead_port = unused_loopback_port();
    match probe_endpoint("127.0.0.1", live_port, PROBE_TIMEOUT).await {
        EndpointProbe::Live {
            ws_url,
            browser,
            active_url,
        } => {
            assert_eq!(ws_url, ws);
            assert_eq!(browser.as_deref(), Some("Chrome/135.0"));
            assert_eq!(
                active_url.as_deref(),
                Some("https://live.example/dashboard")
            );
        }
        EndpointProbe::Dead { reason } => panic!("expected live endpoint, got dead: {reason}"),
    }
    assert!(matches!(
        probe_endpoint("127.0.0.1", dead_port, PROBE_TIMEOUT).await,
        EndpointProbe::Dead { .. }
    ));

    let mut reg = SessionRegistry::default();
    reg.upsert(sample_entry("live", live_port, Some(1001)))
        .expect("live");
    reg.upsert(sample_entry("stale", dead_port, Some(1002)))
        .expect("stale");

    // Non-pruning list flags dead session while keeping both.
    let (statuses, pruned) = evaluate_and_prune_list(&mut reg, false)
        .await
        .expect("list without prune");
    assert!(pruned.is_empty());
    assert_eq!(statuses.len(), 2);
    assert!(statuses.iter().any(|s| s.entry.name == "live" && s.alive));
    assert!(statuses.iter().any(|s| s.entry.name == "stale" && !s.alive));

    let rendered = format_list_text(&statuses, &pruned);
    assert!(rendered.contains("[alive]"), "{rendered}");
    assert!(rendered.contains("[dead ]"), "{rendered}");

    // Pruning removes stale session and promotes remaining live session to default.
    let (statuses, pruned) = evaluate_and_prune_list(&mut reg, true)
        .await
        .expect("list with prune");
    assert_eq!(pruned, vec!["stale".to_owned()]);
    assert_eq!(statuses.len(), 1);
    assert_eq!(statuses[0].entry.name, "live");
    assert!(statuses[0].is_default);
    assert_eq!(reg.default_session.as_deref(), Some("live"));

    server.abort();
}

#[tokio::test]
async fn close_detach_and_close_all_update_registry_atomically() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("sessions.json");

    let mut reg = SessionRegistry::default();
    reg.upsert(sample_entry("one", unused_loopback_port(), None))
        .expect("one");
    reg.upsert(sample_entry("two", unused_loopback_port(), None))
        .expect("two");
    save_registry(&path, &reg).expect("save seed");

    // Detach one named session.
    close(
        &SessionCloseArgs {
            name: Some("one".to_owned()),
            all: false,
            detach: true,
        },
        &path,
    )
    .await
    .expect("detach one");
    let after_one = load_registry(&path).expect("reload");
    assert_eq!(after_one.names(), vec!["two".to_owned()]);

    // Close all remaining sessions.
    close(
        &SessionCloseArgs {
            name: None,
            all: true,
            detach: true,
        },
        &path,
    )
    .await
    .expect("detach all");
    let after_all = load_registry(&path).expect("reload");
    assert!(after_all.sessions.is_empty());
    assert!(after_all.default_session.is_none());
}
