//! Offline CLI integration tests for `sbrs session` using `$SBRS_SESSION_DIR`.

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::sbrs as support;
use support::{run, stderr, stdout};

fn unused_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().expect("local addr").port()
}

#[test]
fn session_help_lists_all_seven_subcommands() {
    let dir = tempfile::tempdir().expect("temp dir");
    let help = run(dir.path(), &[], &["session", "--help"]);
    assert!(help.status.success(), "{}", stderr(&help));
    let text = stdout(&help);
    for sub in ["open", "list", "snapshot", "click", "fill", "eval", "close"] {
        assert!(text.contains(sub), "missing `{sub}` in:\n{text}");
        let sub_help = run(dir.path(), &[], &["session", sub, "--help"]);
        assert!(
            sub_help.status.success(),
            "session {sub} --help failed: {}",
            stderr(&sub_help)
        );
    }
}

#[test]
fn session_list_empty_in_text_and_json_modes() {
    let dir = tempfile::tempdir().expect("temp dir");
    let session_dir = dir.path().join("sessions");
    let env = [("SBRS_SESSION_DIR", session_dir.to_str().expect("utf8 path"))];

    let text_out = run(dir.path(), &env, &["session", "list"]);
    assert!(text_out.status.success(), "{}", stderr(&text_out));
    assert!(
        stdout(&text_out).contains("No active browser sessions"),
        "{}",
        stdout(&text_out)
    );

    let json_out = run(dir.path(), &env, &["session", "list", "--json"]);
    assert!(json_out.status.success(), "{}", stderr(&json_out));
    let parsed: Value = serde_json::from_str(&stdout(&json_out)).expect("valid JSON");
    assert_eq!(parsed["sessions"], json!([]));
    assert_eq!(parsed["pruned"], json!([]));
    assert!(parsed["default_session"].is_null());
}

#[test]
fn session_list_flags_dead_sessions_and_prunes_when_requested() {
    let dir = tempfile::tempdir().expect("temp dir");
    let session_dir = dir.path().join("sessions");
    std::fs::create_dir_all(&session_dir).expect("create session dir");
    let dead_port = unused_port();
    let dead_unmanaged_port = unused_port();
    let managed_profile = session_dir.join("profiles").join("stale-1");
    let unmanaged_profile = dir.path().join("user-profile");
    std::fs::create_dir_all(&managed_profile).expect("create managed profile dir");
    std::fs::create_dir_all(&unmanaged_profile).expect("create unmanaged profile dir");
    let seed = json!({
        "version": 1,
        "default_session": "stale",
        "sessions": {
            "stale": {
                "name": "stale",
                "ws_url": format!("ws://127.0.0.1:{dead_port}/devtools/browser/dead"),
                "host": "127.0.0.1",
                "port": dead_port,
                "pid": 999999,
                "active_url": "https://example.test",
                "created_at": "2026-12-29T08:00:00Z",
                "profile_dir": managed_profile.display().to_string(),
                "managed": true
            },
            "external": {
                "name": "external",
                "ws_url": format!("ws://127.0.0.1:{dead_unmanaged_port}/devtools/browser/ext"),
                "host": "127.0.0.1",
                "port": dead_unmanaged_port,
                "pid": null,
                "active_url": "https://external.test",
                "created_at": "2026-12-29T08:01:00Z",
                "profile_dir": unmanaged_profile.display().to_string(),
                "managed": false
            }
        }
    });
    let registry_file = session_dir.join("sessions.json");
    std::fs::write(
        &registry_file,
        serde_json::to_vec_pretty(&seed).expect("serialize seed"),
    )
    .expect("write seed");

    let env = [("SBRS_SESSION_DIR", session_dir.to_str().expect("utf8 path"))];

    let listed = run(dir.path(), &env, &["session", "list", "--json"]);
    assert!(listed.status.success(), "{}", stderr(&listed));
    let parsed: Value = serde_json::from_str(&stdout(&listed)).expect("valid JSON");
    assert_eq!(
        parsed["sessions"].as_array().expect("sessions array").len(),
        2
    );
    assert_eq!(parsed["sessions"][0]["alive"], false);

    let pruned = run(dir.path(), &env, &["session", "list", "--prune", "--json"]);
    assert!(pruned.status.success(), "{}", stderr(&pruned));
    let parsed_pruned: Value = serde_json::from_str(&stdout(&pruned)).expect("valid JSON");
    assert_eq!(parsed_pruned["sessions"], json!([]));
    assert_eq!(parsed_pruned["pruned"], json!(["external", "stale"]));
    assert!(
        !managed_profile.exists(),
        "list --prune must remove dead managed profile_dir"
    );
    assert!(
        unmanaged_profile.exists(),
        "list --prune must preserve unmanaged profile_dir"
    );

    let on_disk: Value = serde_json::from_str(
        &std::fs::read_to_string(&registry_file).expect("read pruned registry"),
    )
    .expect("valid pruned JSON");
    assert_eq!(on_disk["sessions"], json!({}));
}

#[test]
fn session_close_detach_and_all_remove_entries_without_touching_home() {
    let dir = tempfile::tempdir().expect("temp dir");
    let session_dir = dir.path().join("sessions");
    std::fs::create_dir_all(&session_dir).expect("create session dir");
    let p1 = unused_port();
    let p2 = unused_port();
    let seed = json!({
        "version": 1,
        "default_session": "two",
        "sessions": {
            "one": {
                "name": "one",
                "ws_url": format!("ws://127.0.0.1:{p1}/devtools/browser/1"),
                "host": "127.0.0.1",
                "port": p1,
                "pid": null,
                "active_url": "https://one.test",
                "created_at": "2026-12-29T08:00:00Z",
                "managed": false
            },
            "two": {
                "name": "two",
                "ws_url": format!("ws://127.0.0.1:{p2}/devtools/browser/2"),
                "host": "127.0.0.1",
                "port": p2,
                "pid": null,
                "active_url": "https://two.test",
                "created_at": "2026-12-29T08:01:00Z",
                "managed": false
            }
        }
    });
    let registry_file = session_dir.join("sessions.json");
    std::fs::write(
        &registry_file,
        serde_json::to_vec_pretty(&seed).expect("serialize seed"),
    )
    .expect("write seed");

    let env = [("SBRS_SESSION_DIR", session_dir.to_str().expect("utf8 path"))];

    let detach_one = run(
        dir.path(),
        &env,
        &["session", "close", "--name", "one", "--detach"],
    );
    assert!(detach_one.status.success(), "{}", stderr(&detach_one));
    assert!(
        stdout(&detach_one).contains("Detached session 'one'"),
        "{}",
        stdout(&detach_one)
    );

    let close_all = run(dir.path(), &env, &["session", "close", "--all", "--detach"]);
    assert!(close_all.status.success(), "{}", stderr(&close_all));
    let on_disk: Value = serde_json::from_str(
        &std::fs::read_to_string(&registry_file).expect("read emptied registry"),
    )
    .expect("valid JSON");
    assert_eq!(on_disk["sessions"], json!({}));
}

#[test]
fn session_commands_report_missing_or_corrupt_registry_cleanly() {
    let dir = tempfile::tempdir().expect("temp dir");
    let session_dir = dir.path().join("sessions");
    let env = [("SBRS_SESSION_DIR", session_dir.to_str().expect("utf8 path"))];

    for argv in [
        &["session", "snapshot"][..],
        &["session", "click", "#btn"],
        &["session", "fill", "#q", "hello"],
        &["session", "eval", "document.title"],
    ] {
        let out = run(dir.path(), &env, argv);
        assert!(
            !out.status.success(),
            "{argv:?} should fail without sessions"
        );
        let err = stderr(&out);
        assert!(
            err.contains("no active browser sessions"),
            "{argv:?}: unexpected stderr:\n{err}"
        );
    }

    std::fs::create_dir_all(&session_dir).expect("create session dir");
    std::fs::write(session_dir.join("sessions.json"), "{corrupt").expect("write corrupt file");
    let corrupt_out = run(dir.path(), &env, &["session", "list"]);
    assert!(!corrupt_out.status.success());
    assert!(
        stderr(&corrupt_out).contains("corrupt session registry"),
        "{}",
        stderr(&corrupt_out)
    );
}

#[test]
fn session_open_rejects_live_duplicate_named_session_without_orphaning() {
    let dir = tempfile::tempdir().expect("temp dir");
    let session_dir = dir.path().join("sessions");
    let managed_profile = session_dir.join("profiles").join("active-1");
    std::fs::create_dir_all(&managed_profile).expect("create managed profile dir");

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock devtools listener");
    let port = listener.local_addr().expect("local addr").port();
    let stop = Arc::new(AtomicBool::new(false));
    let server_stop = Arc::clone(&stop);
    let server = std::thread::spawn(move || {
        while !server_stop.load(Ordering::Relaxed) {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            if server_stop.load(Ordering::Relaxed) {
                break;
            }
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .expect("set read timeout");
            let mut buf = [0_u8; 1024];
            let read = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..read]);
            let body = if req.starts_with("GET /json/list") {
                "[]".to_owned()
            } else {
                json!({
                    "Browser": "Chrome/134.0.0.0",
                    "webSocketDebuggerUrl": format!("ws://127.0.0.1:{port}/devtools/browser/live")
                })
                .to_string()
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            if stream.write_all(response.as_bytes()).is_err() {
                break;
            }
        }
    });

    let seed = json!({
        "version": 1,
        "default_session": "active",
        "sessions": {
            "active": {
                "name": "active",
                "ws_url": format!("ws://127.0.0.1:{port}/devtools/browser/live"),
                "host": "127.0.0.1",
                "port": port,
                "pid": 12345,
                "active_url": "https://existing.test",
                "created_at": "2026-12-29T08:00:00Z",
                "profile_dir": managed_profile.display().to_string(),
                "managed": true
            }
        }
    });
    let registry_file = session_dir.join("sessions.json");
    std::fs::write(
        &registry_file,
        serde_json::to_vec_pretty(&seed).expect("serialize seed"),
    )
    .expect("write seed");

    let env = [("SBRS_SESSION_DIR", session_dir.to_str().expect("utf8 path"))];
    let dup = run(
        dir.path(),
        &env,
        &["session", "open", "https://new.test", "--name", "active"],
    );

    stop.store(true, Ordering::Relaxed);
    drop(TcpStream::connect(("127.0.0.1", port)));
    server.join().expect("mock devtools server thread");

    assert!(
        !dup.status.success(),
        "opening a live duplicate session must fail"
    );
    let err = stderr(&dup);
    assert!(
        err.contains("session 'active' is already running"),
        "expected actionable duplicate error, got:\n{err}"
    );
    assert!(
        managed_profile.exists(),
        "live session profile directory must remain untouched"
    );
}
