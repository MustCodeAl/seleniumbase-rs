mod host_tests {
    use std::sync::Arc;

    use crate::sb_cdp::browser::Browser;
    use crate::sb_cdp::client::Client;
    use crate::sb_cdp::core::{LOCAL_HOST, devtools_authority};
    use crate::sb_cdp::launch::LaunchOptions;
    use crate::sb_cdp::mock::MockCtrl;

    fn attached_to(host: &str, port: u16) -> Browser {
        Browser::from_parts(
            Arc::new(Client::mocked(MockCtrl::new())),
            None,
            None,
            None,
            (host.to_owned(), port),
            format!("ws://{host}:{port}/devtools/browser/x"),
            LaunchOptions::default(),
        )
    }

    #[test]
    fn a_browser_attached_on_another_machine_reports_that_machine() {
        let browser = attached_to("10.0.0.5", 9222);

        assert_eq!(browser.debugging_host(), "10.0.0.5");
        assert_eq!(browser.debugging_port(), 9222);
        assert_eq!(browser.devtools_port(), 9222);
        assert_eq!(browser.http_url(), "http://10.0.0.5:9222");
    }

    #[test]
    fn an_ipv6_host_is_bracketed_in_the_url() {
        assert_eq!(devtools_authority("::1", 9222), "[::1]:9222");
        assert_eq!(devtools_authority("[::1]", 9222), "[::1]:9222");
        assert_eq!(devtools_authority("localhost", 9222), "localhost:9222");
        assert_eq!(attached_to("::1", 9222).http_url(), "http://[::1]:9222");
    }

    #[test]
    fn the_devtools_endpoint_names_the_browsers_own_addresses() {
        let endpoint = attached_to("127.0.0.1", 9333).devtools_endpoint();

        assert_eq!(endpoint.http_url(), "http://127.0.0.1:9333");
        assert_eq!(
            endpoint.websocket_url(),
            "ws://127.0.0.1:9333/devtools/browser/x"
        );
        assert_eq!(
            endpoint.chrome_devtools_mcp_args()[2],
            "--browserUrl=http://127.0.0.1:9333"
        );
    }

    #[test]
    fn a_mocked_browser_is_local() {
        let (browser, _mock) = Browser::new_mocked();

        assert_eq!(browser.debugging_host(), LOCAL_HOST);
    }
}

mod blocked_tests {
    use serde_json::json;

    use crate::sb_cdp::core::add_blocked;

    #[test]
    fn blocklists_add_up_without_repeats() {
        let mut blocked = Vec::new();
        add_blocked(&mut blocked, &json!({ "urls": ["a", "b"] }));
        let mixed_urls: serde_json::Value =
            serde_json::from_str(r#"{"urls":["b","c",3]}"#).expect("valid JSON fixture");
        add_blocked(&mut blocked, &mixed_urls);
        add_blocked(&mut blocked, &json!({}));
        assert_eq!(blocked, ["a", "b", "c"]);
    }
}

#[cfg(unix)]
mod detach_tests {
    use std::process::{Command, Stdio};
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};

    use crate::common::orphan_guard::OrphanGuard;
    use crate::sb_cdp::browser::Browser;
    use crate::sb_cdp::client::Client;
    use crate::sb_cdp::core::LOCAL_HOST;
    use crate::sb_cdp::launch::LaunchOptions;
    use crate::sb_cdp::mock::MockCtrl;

    fn running(pid: u32) -> bool {
        Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .is_ok_and(|out| {
                let stat = String::from_utf8_lossy(&out.stdout);
                !stat.trim().is_empty() && !stat.trim_start().starts_with('Z')
            })
    }

    async fn spawn_guarded_sleep(
        guard: &OrphanGuard,
    ) -> (
        tokio::process::Child,
        u32,
        BufReader<tokio::process::ChildStdout>,
    ) {
        let mut command = tokio::process::Command::new("/bin/sh");
        command
            .args(["-c", "echo ready; exec sleep 30"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        guard.enroll_tokio(&mut command);
        let mut child = command.spawn().expect("spawn test child");
        let pid = child.id().expect("spawned child has pid");
        let stdout = child.stdout.take().expect("piped stdout");
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        tokio::time::timeout(Duration::from_secs(10), reader.read_line(&mut line))
            .await
            .expect("child printed ready in time")
            .expect("read readiness line");
        assert_eq!(line.trim(), "ready");
        (child, pid, reader)
    }

    #[tokio::test]
    async fn detach_leaves_launched_child_and_profile_alive() {
        let ctrl = MockCtrl::new();
        let guard = OrphanGuard::start();
        let (child, pid, _reader) = spawn_guarded_sleep(&guard).await;
        let profile = tempfile::tempdir().expect("tempdir");
        let profile_path = profile.path().to_path_buf();

        let browser = Browser::from_parts(
            Arc::new(Client::mocked(ctrl.clone())),
            Some(child),
            Some(profile),
            Some(guard),
            (LOCAL_HOST.to_owned(), 9222),
            "ws://127.0.0.1:9222/devtools/browser/detach-test".to_owned(),
            LaunchOptions::default(),
        );

        browser.detach().await.expect("detach launched browser");
        drop(browser);
        tokio::task::yield_now().await;

        let still_running = running(pid);
        let profile_exists = profile_path.exists();

        if still_running {
            let status = Command::new("kill")
                .args(["-9", &pid.to_string()])
                .status()
                .expect("send SIGKILL to detached test process");
            assert!(status.success(), "kill exited with {status}");
        }
        if profile_exists {
            std::fs::remove_dir_all(&profile_path).expect("remove preserved profile");
        }

        assert!(
            ctrl.calls_to("Browser.close").is_empty(),
            "detach must not send Browser.close"
        );
        assert!(still_running, "detach must leave launched process running");
        assert!(
            profile_exists,
            "detach must preserve throwaway profile directory"
        );
    }

    #[tokio::test]
    async fn drop_without_detach_kills_launched_child_and_removes_profile() {
        let ctrl = MockCtrl::new();
        let guard = OrphanGuard::start();
        let (child, pid, mut reader) = spawn_guarded_sleep(&guard).await;
        let profile = tempfile::tempdir().expect("tempdir");
        let profile_path = profile.path().to_path_buf();

        let browser = Browser::from_parts(
            Arc::new(Client::mocked(ctrl)),
            Some(child),
            Some(profile),
            Some(guard),
            (LOCAL_HOST.to_owned(), 9223),
            "ws://127.0.0.1:9223/devtools/browser/drop-test".to_owned(),
            LaunchOptions::default(),
        );

        drop(browser);
        let mut remaining = Vec::new();
        let eof =
            tokio::time::timeout(Duration::from_secs(5), reader.read_to_end(&mut remaining)).await;
        assert!(
            eof.is_ok(),
            "dropping Browser without detach must close child stdout by killing its launched process"
        );
        assert!(
            !running(pid),
            "dropping Browser without detach must kill its launched process"
        );
        assert!(
            !profile_path.exists(),
            "dropping Browser without detach must remove its throwaway profile"
        );
    }
}
