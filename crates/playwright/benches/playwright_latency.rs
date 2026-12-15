//! How fast the Rust Playwright bridge (`seleniumbase-rs-playwright` / `rustwright`)
//! drives a real Chromium browser against the shared local fixture.
//!
//! Run in release mode on a quiet machine with Chrome/Chromium installed:
//!
//! ```text
//! cargo bench -p seleniumbase-rs-playwright --bench playwright_latency
//! ```
//!
//! Pass `--json <path>` (or set `SB_BENCH_JSON=<path>`) to write a structured JSON
//! summary alongside the Markdown tables, and `--headed` (or `SB_BENCH_HEADED=1`)
//! to run headed instead of headless.

use std::future::Future;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use seleniumbase_rs::json::{Value, json, to_string_pretty};
use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions};
use seleniumbase_rs::tokio;
use seleniumbase_rs_playwright::PlaywrightSidecar;
use seleniumbase_rs_playwright::rustwright::{ActionOptions, GotoOptions, ScreenshotOptions};
use tokio::process::Command;

const FIXTURE: &str = r##"<!doctype html><html><head><title>Bench</title></head><body>
<h1 id="title">Bench page</h1>
<p id="para">some text to read</p>
<button id="btn" onclick="window.__clicks=(window.__clicks||0)+1">Go</button>
<input id="field">
<div style="height:3000px"></div>
</body></html>"##;

/// Serves [`FIXTURE`] for every request on a loopback port.
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let address = listener.local_addr().expect("bound address");
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(stream) => stream,
                Err(error) => {
                    eprintln!("bench server accept error: {error}");
                    continue;
                }
            };
            thread::spawn(move || {
                if let Err(error) = stream.set_read_timeout(Some(Duration::from_secs(2))) {
                    eprintln!("bench server read timeout error: {error}");
                }
                let mut buffer = [0_u8; 1024];
                if stream.read(&mut buffer).unwrap_or(0) == 0 {
                    return;
                }
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{FIXTURE}",
                    FIXTURE.len()
                );
                if let Err(error) = stream.write_all(response.as_bytes()) {
                    eprintln!("bench server write error: {error}");
                }
            });
        }
    });
    format!("http://{address}")
}

fn launch_options(headed: bool) -> LaunchOptions {
    LaunchOptions::builder()
        .headless(!headed)
        .no_sandbox(std::env::var_os("CI").is_some())
        .build()
        .expect("valid launch options")
}

/// Median, 95th percentile and fastest of a set of timings.
struct Spread {
    median: Duration,
    p95: Duration,
    min: Duration,
}

fn spread(mut samples: Vec<Duration>) -> Spread {
    samples.sort();
    let at = |q: f64| samples[((samples.len() - 1) as f64 * q).round() as usize];
    Spread {
        median: at(0.5),
        p95: at(0.95),
        min: samples[0],
    }
}

fn format_duration(d: Duration) -> String {
    if d >= Duration::from_millis(10) {
        format!("{:.1} ms", d.as_secs_f64() * 1e3)
    } else {
        format!("{:.2} ms", d.as_secs_f64() * 1e3)
    }
}

fn duration_ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 1_000.0 * 1_000.0).round() / 1_000.0
}

fn round_tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn spread_json(runs: usize, s: &Spread) -> Value {
    json!({
        "runs": runs,
        "median_ms": duration_ms(s.median),
        "p95_ms": duration_ms(s.p95),
        "min_ms": duration_ms(s.min),
    })
}

fn env_flag_truthy(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

fn parse_cli_args() -> (Option<PathBuf>, bool) {
    let mut json_path = None;
    let mut headed = env_flag_truthy("SB_BENCH_HEADED");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if let Some(value) = arg.strip_prefix("--json=") {
            if !value.is_empty() {
                json_path = Some(PathBuf::from(value));
            }
        } else if arg == "--json" {
            if let Some(value) = args.next()
                && !value.is_empty()
            {
                json_path = Some(PathBuf::from(value));
            }
        } else if arg == "--headed" {
            headed = true;
        } else if arg == "--headless" {
            headed = false;
        }
    }
    if json_path.is_none() {
        json_path = std::env::var_os("SB_BENCH_JSON")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
    }
    (json_path, headed)
}

async fn write_json_report(path: &Path, report: &Value) {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent)
            .await
            .expect("create benchmark JSON parent directory");
    }
    let body = to_string_pretty(report).expect("serialize benchmark JSON");
    tokio::fs::write(path, format!("{body}\n"))
        .await
        .expect("write benchmark JSON report");
}

fn row(label: &str, n: usize, s: &Spread) {
    println!(
        "| {label} | {n} | {} | {} | {} |",
        format_duration(s.median),
        format_duration(s.p95),
        format_duration(s.min)
    );
}

/// Times `op` `n` times, after 10 warm-up iterations.
async fn bench<F, Fut>(label: &str, n: usize, mut op: F) -> Spread
where
    F: FnMut() -> Fut,
    Fut: Future<Output = ()>,
{
    for _ in 0..10 {
        op().await;
    }
    let mut samples = Vec::with_capacity(n);
    for _ in 0..n {
        let started = Instant::now();
        op().await;
        samples.push(started.elapsed());
    }
    let stats = spread(samples);
    row(label, n, &stats);
    stats
}

/// Resident memory of this process, in KiB.
async fn rss_kib() -> u64 {
    match tokio::fs::read_to_string("/proc/self/status").await {
        Ok(status) => {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmRSS:")
                    && let Some(kib) = rest.split_whitespace().next()
                    && let Ok(value) = kib.parse::<u64>()
                {
                    return value;
                }
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            eprintln!("failed to read /proc/self/status for rss_kib: {error}");
        }
    }
    let pid = std::process::id().to_string();
    let out = match Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .await
    {
        Ok(out) => out,
        Err(error) => {
            eprintln!("failed to run ps for rss_kib: {error}");
            return 0;
        }
    };
    String::from_utf8(out.stdout)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0)
}

#[tokio::main]
async fn main() {
    let (json_path, headed) = parse_cli_args();
    let mode = if headed { "headed" } else { "headless" };
    let url = format!("{}/", serve());
    let cores = thread::available_parallelism().map_or(0, usize::from);
    let rustc_version = option_env!("RUSTC_VERSION").unwrap_or("stable");

    println!(
        "# Rust Playwright bridge benchmark (`seleniumbase-rs-playwright` / `rustwright`, {mode})\n"
    );
    println!("Rust {rustc_version}, {cores} cores, release build, mode={mode}.\n");

    println!("## Start-up\n");
    println!("| step | runs | median | p95 | fastest |");
    println!("|---|---|---|---|---|");
    let mut launch_attaches = Vec::new();
    let mut first_pages = Vec::new();
    let mut launch_first_pages = Vec::new();
    for _ in 0..5 {
        let total_started = Instant::now();
        let browser = Browser::launch(launch_options(headed))
            .await
            .expect("Chrome starts");
        let page = browser.default_page().await.expect("default page");
        let sidecar = PlaywrightSidecar::attach(&page)
            .await
            .expect("rustwright attaches to CDP browser");
        launch_attaches.push(total_started.elapsed());

        let nav_started = Instant::now();
        let target = url.clone();
        sidecar
            .run(move |pw| pw.goto(&target, GotoOptions::default()).map(drop))
            .await
            .expect("goto local fixture");
        first_pages.push(nav_started.elapsed());
        launch_first_pages.push(total_started.elapsed());

        sidecar.close().await.expect("detach sidecar");
        browser.close().await.expect("close browser");
    }
    let launch_attach_spread = spread(launch_attaches);
    let first_page_spread = spread(first_pages);
    let launch_first_page_spread = spread(launch_first_pages);
    row("launch + first page loaded", 5, &launch_first_page_spread);
    row(
        "launch Chrome + attach rustwright",
        5,
        &launch_attach_spread,
    );
    row("first page loaded", 5, &first_page_spread);
    println!();

    let rss_before = rss_kib().await as f64 / 1024.0;
    let browser = Browser::launch(launch_options(headed))
        .await
        .expect("Chrome starts");
    let page = browser.default_page().await.expect("default page");
    let sidecar = PlaywrightSidecar::attach(&page)
        .await
        .expect("rustwright attaches to CDP browser");
    let target = url.clone();
    sidecar
        .run(move |pw| pw.goto(&target, GotoOptions::default()).map(drop))
        .await
        .expect("goto local fixture");
    let rss_one = rss_kib().await as f64 / 1024.0;
    let s = &sidecar;

    println!("## One tab, one command at a time\n");
    println!("| operation | runs | median | p95 | fastest |");
    println!("|---|---|---|---|---|");
    let eval_spread = bench("evaluate `1 + 1`", 500, || async move {
        let _ = s
            .run(|pw| pw.evaluate("1 + 1", None, ActionOptions::default()))
            .await
            .expect("evaluate");
    })
    .await;
    let count_spread = bench("locator count (`#btn`)", 500, || async move {
        let count = s
            .run(|pw| {
                pw.evaluate(
                    "document.querySelectorAll('#btn').length",
                    None,
                    ActionOptions::default(),
                )
            })
            .await
            .expect("locator count");
        assert_eq!(count.as_u64(), Some(1));
    })
    .await;
    let text_spread = bench("read text (`#para`)", 300, || async move {
        let _ = s
            .run(|pw| pw.inner_text("#para"))
            .await
            .expect("inner_text");
    })
    .await;
    let click_spread = bench("click a button (`#btn`)", 300, || async move {
        s.run(|pw| pw.click("#btn", ActionOptions::default()))
            .await
            .expect("click");
    })
    .await;
    let fill_spread = bench("fill a field (11 chars)", 300, || async move {
        s.run(|pw| pw.fill("#field", "hello world", ActionOptions::default()))
            .await
            .expect("fill");
    })
    .await;
    let shot_spread = bench("screenshot (viewport PNG)", 30, || async move {
        let _ = s
            .run(|pw| pw.screenshot(ScreenshotOptions::default()))
            .await
            .expect("screenshot");
    })
    .await;
    let nav = &url;
    let goto_spread = bench("goto a local page", 50, || async move {
        let target = nav.clone();
        s.run(move |pw| pw.goto(&target, GotoOptions::default()).map(drop))
            .await
            .expect("goto");
    })
    .await;
    let rss_after = rss_kib().await as f64 / 1024.0;
    println!();

    sidecar.close().await.expect("detach sidecar");
    browser.close().await.expect("close browser");

    println!(
        "Rust driving-process RSS (`seleniumbase-rs-playwright`): {:.1} MiB (before) -> {:.1} MiB (1 browser) -> {:.1} MiB (after ops)\n",
        rss_before, rss_one, rss_after
    );

    if let Some(path) = json_path {
        let report = json!({
            "schema_version": 1,
            "environment": {
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "cpu_cores": cores,
                "rust_version": rustc_version,
                "version": env!("CARGO_PKG_VERSION"),
                "mode": mode,
            },
            "engines": [
                {
                    "id": "rust_playwright",
                    "label": "Rust Playwright (`rustwright`)",
                    "language": "rust",
                    "framework": "seleniumbase-rs-playwright",
                    "framework_version": env!("CARGO_PKG_VERSION"),
                    "runtime_version": rustc_version,
                    "protocol": "cdp",
                    "mode": mode,
                    "status": "ok",
                    "notes": [
                        "rustwright 0.3 has no Locator::count method; locator_count queries document.querySelectorAll('#btn').length via evaluate."
                    ],
                    "operations": {
                        "launch_first_page": spread_json(5, &launch_first_page_spread),
                        "launch_browser": spread_json(5, &launch_attach_spread),
                        "first_page": spread_json(5, &first_page_spread),
                        "evaluate": spread_json(500, &eval_spread),
                        "locator_count": spread_json(500, &count_spread),
                        "read_text": spread_json(300, &text_spread),
                        "click": spread_json(300, &click_spread),
                        "fill": spread_json(300, &fill_spread),
                        "screenshot": spread_json(30, &shot_spread),
                        "goto": spread_json(50, &goto_spread),
                    },
                    "rss_mib": {
                        "before": round_tenth(rss_before),
                        "one_browser": round_tenth(rss_one),
                        "after_ops": round_tenth(rss_after),
                    },
                }
            ],
        });
        write_json_report(&path, &report).await;
    }
}
