//! Real-Chrome tests for `assert_accessibility()` and `accessibility_report()`
//! on both `sb_cdp::Page` and `BaseCase` (`axe-core` `4.14.1`).
//!
//! Run with:
//! ```text
//! cargo test --test chrome accessibility_chrome -- --ignored --test-threads=1
//! ```

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

use seleniumbase_rs::ErrorKind;
use seleniumbase_rs::sb_cdp::{
    AccessibilityImpact, AccessibilityOptions, Browser, LaunchOptions, WcagLevel,
};

const CLEAN_HTML: &str = r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Accessible Page</title></head>
<body>
  <main>
    <h1>Welcome</h1>
    <form>
      <label for="email">Email</label>
      <input id="email" type="email">
      <button type="submit">Continue</button>
    </form>
  </main>
</body>
</html>"#;

const VIOLATIONS_HTML: &str = r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Violations Page</title></head>
<body>
  <main>
    <div id="good">
      <h1>Good Section</h1>
      <button type="button" style="min-width: 28px; min-height: 28px;">Close</button>
    </div>
    <div id="bad">
      <img id="missing-alt" src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==">
      <input id="unlabeled" type="text">
    </div>
  </main>
</body>
</html>"#;

const SHADOW_HTML: &str = r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Shadow DOM A11y</title></head>
<body>
  <main>
    <h1>Shadow Component</h1>
    <div id="widget-host"></div>
  </main>
  <script>
    const host = document.getElementById('widget-host');
    const root = host.attachShadow({ mode: 'open' });
    root.innerHTML = '<button class="icon-only"></button>';
  </script>
</body>
</html>"#;

fn answer(mut stream: TcpStream) {
    let mut buffer = [0_u8; 8192];
    let read = stream.read(&mut buffer).unwrap_or(0);
    let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
    let path = request
        .lines()
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .unwrap_or("/");
    let (status, extra_headers, body) = match path {
        "/clean" => ("200 OK", "", CLEAN_HTML),
        "/violations" => ("200 OK", "", VIOLATIONS_HTML),
        "/shadow" => ("200 OK", "", SHADOW_HTML),
        "/csp" => (
            "200 OK",
            "Content-Security-Policy: script-src 'self'\r\n",
            CLEAN_HTML,
        ),
        _ => ("404 Not Found", "", "not found"),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n{extra_headers}\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    if let Err(err) = stream.write_all(response.as_bytes()) {
        eprintln!("test server write failed: {err}");
    }
}

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback port");
    let base = format!("http://{}", listener.local_addr().expect("bound address"));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            std::thread::spawn(move || answer(stream));
        }
    });
    base
}

fn launch_options() -> LaunchOptions {
    LaunchOptions::builder()
        .headless(true)
        .no_sandbox(std::env::var_os("CI").is_some())
        .build()
        .expect("build instance")
}

#[tokio::test]
#[ignore = "requires a local Chrome"]
#[serial_test::serial(chrome)]
async fn cdp_page_checks_clean_violations_scoping_shadow_and_csp() {
    let base = serve();
    let browser = Browser::launch(launch_options())
        .await
        .expect("Chrome starts");
    let page = browser.default_page().await.expect("default page");

    page.goto(&format!("{base}/clean"))
        .await
        .expect("goto should succeed");
    page.assert_accessibility()
        .await
        .expect("clean page passes");

    page.goto(&format!("{base}/csp"))
        .await
        .expect("goto should succeed");
    page.assert_accessibility()
        .await
        .expect("bundled axe works under strict script-src 'self' CSP");

    page.goto(&format!("{base}/violations"))
        .await
        .expect("goto should succeed");
    let err = page
        .assert_accessibility()
        .await
        .expect_err("assert accessibility should fail");
    assert!(matches!(err.kind(), ErrorKind::AssertionFailed(_)));
    let report = page
        .accessibility_report()
        .await
        .expect("accessibility report should succeed");
    assert!(report.violations.iter().any(|v| v.id == "image-alt"));
    assert!(report.violations.iter().any(|v| v.id == "label"));

    let scoped_good = AccessibilityOptions::builder()
        .wcag_level(WcagLevel::Wcag22Aa)
        .include("#good")
        .build()
        .expect("build instance");
    page.assert_accessibility_with(&scoped_good)
        .await
        .expect("#good section passes when scoped");

    let exclude_bad = AccessibilityOptions::builder()
        .exclude("#bad")
        .build()
        .expect("build instance");
    page.assert_accessibility_with(&exclude_bad)
        .await
        .expect("excluding #bad passes");

    page.goto(&format!("{base}/shadow"))
        .await
        .expect("goto should succeed");
    let shadow_report = page
        .accessibility_report()
        .await
        .expect("accessibility report should succeed");
    let btn_violation = shadow_report
        .violations
        .iter()
        .find(|v| v.id == "button-name")
        .expect("button-name detected inside open Shadow DOM");
    assert!(
        btn_violation.nodes[0]
            .target
            .iter()
            .any(|t| t == "#widget-host >>> button" || t == "#widget-host >>> button.icon-only"),
        "unexpected shadow target: {:?}",
        btn_violation.nodes[0].target
    );
    assert!(btn_violation.nodes[0].html.contains("icon-only"));
    assert!(shadow_report.has_violations_at_least(AccessibilityImpact::Critical));

    browser.close().await.expect("close handle");
}

#[cfg(feature = "webdriver")]
#[tokio::test]
#[ignore = "requires a local Chrome and chromedriver"]
#[serial_test::serial(chrome)]
async fn basecase_assert_accessibility_matches_cdp_engine() {
    use seleniumbase_rs::{BaseCase, BrowserConfig};

    let base = serve();
    let mut sb = BaseCase::new(
        BrowserConfig::builder()
            .headless(true)
            .build()
            .expect("build instance"),
    )
    .await
    .expect("BaseCase starts");

    sb.open(&format!("{base}/clean"))
        .await
        .expect("open file or resource");
    sb.assert_accessibility()
        .await
        .expect("BaseCase clean page passes");

    sb.open(&format!("{base}/violations"))
        .await
        .expect("open file or resource");
    let err = sb
        .assert_accessibility()
        .await
        .expect_err("assert accessibility should fail");
    assert!(matches!(err.kind(), ErrorKind::AssertionFailed(_)));

    sb.quit().await.expect("quit session");
}
