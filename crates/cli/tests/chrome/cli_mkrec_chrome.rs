//! `sbrs mkrec` in a real headless Chrome: the page drives itself (a script clicks a button,
//! then presses SHIFT+ESC again and again), so `--ee` ends the recording with nobody at the
//! keyboard, and the test file it writes holds the click.
//!
//! This starts Chrome, so it is ignored by default. Run it by itself:
//!
//! ```text
//! cargo test -p seleniumbase-rs-cli --test chrome cli_mkrec_chrome -- --ignored --test-threads=1
//! ```

use super::sbrs as support;

use std::process::{Output, Stdio};
use std::time::Duration;

use support::{SBRS, command_in, stderr, stdout};
use tokio::io::AsyncReadExt;

/// A page that clicks `#go` after a second, and from two seconds on presses SHIFT+ESC every
/// half second (the Recorder arms its listener on each look, so one press could come too soon).
const PAGE: &str = r##"<!doctype html><title>Self-driving</title>
<h1 id="title">Recorder fixture</h1>
<button id="go" type="button" onclick="document.title='clicked'">Go</button>
<script>
// The Recorder keeps a click as a mouse down and a mouse up on the same element.
setTimeout(() => {
  const go = document.getElementById('go');
  for (const type of ['mousedown', 'mouseup', 'click']) {
    go.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, view: window }));
  }
}, 1000);
setTimeout(() => setInterval(() => {
  // The Recorder's listener wants a Shift key down, then Escape.
  for (const key of ['Shift', 'Escape']) {
    document.dispatchEvent(new KeyboardEvent('keydown', { key, code: key, bubbles: true }));
  }
}, 500), 2000);
</script>
"##;

/// Waits for `child`, which must end within `limit`; asks it to stop and then kills it otherwise.
async fn finish_within(mut child: tokio::process::Child, limit: Duration) -> Output {
    let mut stdout_pipe = child.stdout.take().expect("piped stdout");
    let mut stderr_pipe = child.stderr.take().expect("piped stderr");
    let stdout_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf).await;
        buf
    });
    let stderr_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf).await;
        buf
    });
    match tokio::time::timeout(limit, child.wait()).await {
        Ok(status) => Output {
            status: status.expect("wait on sbrs"),
            stdout: stdout_task.await.expect("collect stdout"),
            stderr: stderr_task.await.expect("collect stderr"),
        },
        Err(_) => {
            // Ask it to stop (it closes its browser), so a failed run leaves nothing behind.
            if let Some(pid) = child.id() {
                let _ = tokio::process::Command::new("kill")
                    .args(["-TERM", &pid.to_string()])
                    .status()
                    .await;
            }
            let _ = tokio::time::timeout(Duration::from_secs(10), child.wait()).await;
            let _ = child.kill().await;
            let _ = child.wait().await;
            panic!("sbrs mkrec did not end in {limit:?}");
        }
    }
}

#[tokio::test]
#[ignore = "launches a real Chrome through chromedriver"]
#[serial_test::serial(chrome)]
async fn a_self_driving_page_is_recorded_until_shift_esc() {
    let dir = tempfile::tempdir().expect("temp dir");
    let page = dir.path().join("page.html");
    std::fs::write(&page, PAGE).expect("write the page");
    let url = format!("file://{}", page.display());

    let mut command = tokio::process::Command::from(command_in(SBRS, dir.path(), &[]));
    let child = command
        .args(["--headless", "mkrec", "login.rs", "--ee", "--url", &url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("sbrs runs");
    let output = finish_within(child, Duration::from_secs(240)).await;

    let out = stdout(&output);
    assert!(output.status.success(), "{out}\n{}", stderr(&output));
    assert!(
        out.contains(">>> Use [SHIFT + ESC] in the browser to end recording!"),
        "{out}"
    );
    assert!(out.contains("*** RECORDING COPIED to: login.rs"), "{out}");
    let test = std::fs::read_to_string(dir.path().join("login.rs")).expect("the test file");
    assert!(test.contains("page.html"), "the page was opened: {test}");
    assert!(test.contains("sb.click("), "the click was recorded: {test}");
    assert_eq!(
        test,
        std::fs::read_to_string(dir.path().join("recordings/login_rec.rs"))
            .expect("read file to string")
    );
    assert!(dir.path().join("recordings/login_rec.json").is_file());
}
