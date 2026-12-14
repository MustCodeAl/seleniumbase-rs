//! Helpers for `#[ignore]`d library tests that need a real headless Chrome.
//!
//! They launch headless Chrome through the Pure CDP engine and serve pages from
//! a loopback port, so they need no WebDriver and no network.

use std::io::{Read, Write};
use std::net::TcpListener;

use crate::sb_cdp::{Browser, LaunchOptions, Page};

/// Serves `(path, status, extra headers, body)` routes on a loopback port and
/// returns its `http://host:port` base. An unknown path answers 404.
pub(crate) fn serve(routes: Vec<(&'static str, u16, String, String)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let address = listener.local_addr().expect("bound address");
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(stream) => stream,
                Err(error) => {
                    tracing::debug!(%error, "mock server accept failed");
                    continue;
                }
            };
            let mut buffer = [0_u8; 4096];
            let read = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            let path = request
                .lines()
                .next()
                .and_then(|line| line.split(' ').nth(1))
                .unwrap_or("/");
            let (status, headers, body) = routes
                .iter()
                .find(|route| route.0 == path)
                .map_or((404, String::new(), String::new()), |route| {
                    (route.1, route.2.clone(), route.3.clone())
                });
            let response = format!(
                "HTTP/1.1 {status} X\r\n{headers}Content-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            if let Err(error) = stream.write_all(response.as_bytes()) {
                tracing::debug!(%error, "mock server write failed");
            }
        }
    });
    format!("http://{address}")
}

/// Launches a headless Chrome and opens `url` in its first tab.
pub(crate) async fn open(url: &str) -> (Browser, Page) {
    let options = LaunchOptions::builder()
        .headless(true)
        .no_sandbox(std::env::var_os("CI").is_some())
        .window_size(1000, 800)
        .build()
        .expect("launch options");
    let browser = Browser::launch(options).await.expect("Chrome starts");
    let page = browser.default_page().await.expect("a first tab");
    page.goto(url).await.expect("the page loads");
    (browser, page)
}

/// Serves `html` at `/` and opens it.
pub(crate) async fn open_html(html: &str) -> (Browser, Page) {
    let base = serve(vec![("/", 200, String::new(), html.to_owned())]);
    open(&format!("{base}/")).await
}
