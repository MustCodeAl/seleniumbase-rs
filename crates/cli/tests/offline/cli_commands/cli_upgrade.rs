//! Offline CLI tests for `sbrs upgrade` (alias `sbrs update`).

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use crate::sbrs::{SBRS, command_in, run, stderr, stdout};

#[test]
fn upgrade_and_update_alias_help_work() {
    let dir = tempfile::tempdir().expect("create temp directory");
    for cmd in ["upgrade", "update"] {
        let out = run(dir.path(), &[], &[cmd, "--help"]);
        assert!(out.status.success(), "{}", stderr(&out));
        let text = stdout(&out);
        for flag in [
            "--check",
            "--dry-run",
            "--version",
            "--method",
            "--force",
            "--json",
        ] {
            assert!(text.contains(flag), "missing {flag} in {text}");
        }
    }
}

#[test]
fn package_manager_methods_check_dry_run_and_execute_mock_tools() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).expect("create directory");
    let log = dir.path().join("calls.log");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        for tool in ["brew", "mise", "cargo"] {
            let script = bin.join(tool);
            fs::write(
                &script,
                format!(
                    "#!/bin/sh\necho \"{tool} $*\" >> \"{}\"\nexit 0\n",
                    log.display()
                ),
            )
            .expect("write test file");
            let mut perms = fs::metadata(&script)
                .expect("read file metadata")
                .permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&script, perms).expect("set file permissions");
        }
    }

    let path_val = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );

    for (method, expected_cmd) in [
        ("homebrew", "brew upgrade mustcodeal/tap/sbrs"),
        ("mise", "mise upgrade sbrs"),
        (
            "binstall",
            "cargo binstall --no-confirm seleniumbase-rs-cli",
        ),
        (
            "cargo",
            "cargo install --git https://github.com/MustCodeAl/seleniumbase-rs seleniumbase-rs-cli --locked",
        ),
    ] {
        let check = run(
            dir.path(),
            &[("PATH", &path_val)],
            &["upgrade", "--method", method, "--check", "--json"],
        );
        assert!(check.status.success(), "{}", stderr(&check));
        let json: serde_json::Value =
            serde_json::from_str(&stdout(&check)).expect("parse JSON string");
        assert_eq!(json["method"], method);
        assert_eq!(json["status"], "check-only");
        assert_eq!(json["command"], expected_cmd);

        #[cfg(unix)]
        {
            let exec = run(
                dir.path(),
                &[("PATH", &path_val)],
                &["upgrade", "--method", method],
            );
            assert!(exec.status.success(), "{method}: {}", stderr(&exec));
        }
    }

    #[cfg(unix)]
    {
        let recorded = fs::read_to_string(&log).expect("read file to string");
        assert!(
            recorded.contains("brew upgrade mustcodeal/tap/sbrs"),
            "{recorded}"
        );
        assert!(recorded.contains("mise upgrade sbrs"), "{recorded}");
        assert!(
            recorded.contains("cargo binstall --no-confirm seleniumbase-rs-cli"),
            "{recorded}"
        );
        assert!(recorded.contains("cargo install --git https://github.com/MustCodeAl/seleniumbase-rs seleniumbase-rs-cli --locked"), "{recorded}");
    }
}

fn target_triple() -> &'static str {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "aarch64-apple-darwin"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "x86_64-apple-darwin"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "x86_64-unknown-linux-gnu"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "aarch64-unknown-linux-gnu"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "x86_64-pc-windows-msvc"
    }
}

struct MockReleaseServer {
    base_url: String,
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockReleaseServer {
    fn base_url(&self) -> &str {
        &self.base_url
    }
}

impl Drop for MockReleaseServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn spawn_mock_release_server(
    archive_name: String,
    archive_bytes: Vec<u8>,
    sums_text: String,
) -> MockReleaseServer {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind test TCP listener");
    let addr = listener.local_addr().expect("read local socket address");
    let base_url = format!("http://{addr}");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    let server_base = base_url.clone();
    let handle = thread::spawn(move || {
        while !stop_flag.load(Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            if stop_flag.load(Ordering::SeqCst) {
                break;
            }
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/");

            let (status, ctype, body): (&str, &str, Vec<u8>) = if path == "/releases/latest"
                || path.starts_with("/releases/tags/")
            {
                let json = serde_json::json!({
                    "tag_name": "v99.0.0",
                    "assets": [
                        {
                            "name": archive_name,
                            "browser_download_url": format!("{server_base}/download/{archive_name}")
                        },
                        {
                            "name": "SHA256SUMS.txt",
                            "browser_download_url": format!("{server_base}/download/SHA256SUMS.txt")
                        }
                    ]
                });
                (
                    "200 OK",
                    "application/json",
                    serde_json::to_vec(&json).expect("serialize JSON to bytes"),
                )
            } else if path == "/download/SHA256SUMS.txt" {
                ("200 OK", "text/plain", sums_text.as_bytes().to_vec())
            } else if path == format!("/download/{archive_name}") {
                ("200 OK", "application/octet-stream", archive_bytes.clone())
            } else {
                ("404 Not Found", "text/plain", b"not found".to_vec())
            };
            let header = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream
                .write_all(header.as_bytes())
                .expect("write HTTP response headers");
            stream.write_all(&body).expect("write HTTP response body");
        }
    });
    MockReleaseServer {
        base_url,
        addr,
        stop,
        handle: Some(handle),
    }
}

#[cfg(unix)]
#[test]
fn archive_upgrade_verifies_sha256_rejects_mismatch_and_replaces_siblings() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let bin_dir = dir.path().join("install");
    let stage_dir = dir.path().join("stage");
    fs::create_dir_all(&bin_dir).expect("create directory");
    fs::create_dir_all(&stage_dir).expect("create directory");

    // Copy real sbrs binary into isolated dir + create sibling sbrs-mcp and sbrs-dev
    let local_sbrs = bin_dir.join("sbrs");
    let local_mcp = bin_dir.join("sbrs-mcp");
    let local_dev = bin_dir.join("sbrs-dev");
    fs::copy(Path::new(SBRS), &local_sbrs).expect("copy file");
    fs::write(&local_mcp, b"old-mcp").expect("write test file");
    fs::write(&local_dev, b"old-dev").expect("write test file");

    // Create staged new binaries inside .tar.gz
    fs::write(stage_dir.join("sbrs"), b"#!/bin/sh\necho new-sbrs\n").expect("write test file");
    fs::write(stage_dir.join("sbrs-mcp"), b"new-mcp").expect("write test file");
    fs::write(stage_dir.join("sbrs-dev"), b"new-dev").expect("write test file");

    let archive_name = format!("seleniumbase-rs-v99.0.0-{}.tar.gz", target_triple());
    let archive_path = dir.path().join(&archive_name);
    let tar_status = Command::new("tar")
        .args(["-czf"])
        .arg(&archive_path)
        .arg("-C")
        .arg(&stage_dir)
        .arg(".")
        .status()
        .expect("wait for child process");
    assert!(tar_status.success());
    let archive_bytes = fs::read(&archive_path).expect("read file bytes");

    // Checksum mismatch must fail and leave binaries untouched
    let bad_sums = format!(
        "0000000000000000000000000000000000000000000000000000000000000000  {archive_name}\n"
    );
    let server_bad =
        spawn_mock_release_server(archive_name.clone(), archive_bytes.clone(), bad_sums);
    let fail = command_in(
        local_sbrs.to_str().expect("convert to UTF-8 string"),
        dir.path(),
        &[(
            "SB_UPGRADE_API_BASE",
            &format!("{}/releases", server_bad.base_url()),
        )],
    )
    .args(["upgrade", "--method", "archive", "--force"])
    .output()
    .expect("run child process");
    drop(server_bad);
    assert!(!fail.status.success(), "checksum mismatch must fail");
    assert!(
        stderr(&fail).contains("checksum mismatch"),
        "{}",
        stderr(&fail)
    );
    assert_eq!(fs::read(&local_mcp).expect("read file bytes"), b"old-mcp");

    // Valid SHA256SUMS replaces sbrs and both sibling binaries
    let sha_out = Command::new("shasum")
        .args(["-a", "256"])
        .arg(&archive_path)
        .output()
        .expect("run child process");
    let real_hash = String::from_utf8_lossy(&sha_out.stdout)
        .split_whitespace()
        .next()
        .expect("iterator should yield item")
        .to_owned();
    let good_sums = format!("{real_hash}  {archive_name}\n");
    let server_ok = spawn_mock_release_server(archive_name, archive_bytes, good_sums);

    let check = command_in(
        local_sbrs.to_str().expect("convert to UTF-8 string"),
        dir.path(),
        &[(
            "SB_UPGRADE_API_BASE",
            &format!("{}/releases", server_ok.base_url()),
        )],
    )
    .args(["upgrade", "--method", "archive", "--check", "--json"])
    .output()
    .expect("run child process");
    assert!(check.status.success(), "{}", stderr(&check));
    let check_json: serde_json::Value =
        serde_json::from_str(&stdout(&check)).expect("parse JSON string");
    assert_eq!(check_json["status"], "update-available");
    assert_eq!(check_json["target_version"], "v99.0.0");

    let ok = command_in(
        local_sbrs.to_str().expect("convert to UTF-8 string"),
        dir.path(),
        &[(
            "SB_UPGRADE_API_BASE",
            &format!("{}/releases", server_ok.base_url()),
        )],
    )
    .args(["upgrade", "--method", "archive", "--force", "--json"])
    .output()
    .expect("run child process");
    drop(server_ok);
    assert!(ok.status.success(), "{}", stderr(&ok));
    let ok_json: serde_json::Value = serde_json::from_str(&stdout(&ok)).expect("parse JSON string");
    assert_eq!(ok_json["status"], "upgraded");
    assert_eq!(fs::read(&local_mcp).expect("read file bytes"), b"new-mcp");
    assert_eq!(fs::read(&local_dev).expect("read file bytes"), b"new-dev");
}
