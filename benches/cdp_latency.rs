//! How fast the Pure CDP engine drives a real Chrome.
//!
//! Run it in release mode, on a quiet machine, with Chrome installed:
//!
//! ```text
//! cargo bench --bench cdp_latency
//! ```
//!
//! It prints Markdown tables. Every figure is measured here, against a local
//! page, so network time is not in it; what it shows is the cost the library
//! itself adds to a browser that is already running. Timings from a loaded
//! machine mean little: close other work first.
//!
//! Pass `--json <path>` (or `SB_BENCH_JSON=<path>`) to write structured JSON
//! output, and `--headed` (or `SB_BENCH_HEADED=1`) to run headed instead of
//! headless.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use seleniumbase_rs::json::{Value, json, to_string_pretty};
use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions, Page, State};
use seleniumbase_rs::tokio;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio::time::Instant;

const FIXTURE: &str = r##"<!doctype html><html><head><title>Bench</title></head><body>
<h1 id="title">Bench page</h1>
<p id="para">some text to read</p>
<button id="btn" onclick="window.__clicks=(window.__clicks||0)+1">Go</button>
<input id="field">
<div style="height:3000px"></div>
</body></html>"##;

/// Serves [`FIXTURE`] for every request on a loopback port.
async fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind a loopback port");
    let address = listener.local_addr().expect("bound address");
    let response: Arc<[u8]> = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{FIXTURE}",
        FIXTURE.len()
    )
    .into_bytes()
    .into();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = match listener.accept().await {
                Ok(pair) => pair,
                Err(error) => {
                    eprintln!("bench server accept error: {error}");
                    continue;
                }
            };
            let payload = Arc::clone(&response);
            tokio::spawn(async move {
                let _ = stream.set_nodelay(true);
                let mut buffer = [0_u8; 2048];
                if !matches!(
                    tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buffer)).await,
                    Ok(Ok(n)) if n > 0
                ) {
                    return;
                }
                if let Err(error) = stream.write_all(&payload).await
                    && error.kind() != std::io::ErrorKind::BrokenPipe
                    && error.kind() != std::io::ErrorKind::ConnectionReset
                {
                    eprintln!("bench server write error: {error}");
                }
                if let Err(error) = stream.shutdown().await
                    && error.kind() != std::io::ErrorKind::NotConnected
                {
                    eprintln!("bench server shutdown error: {error}");
                }
            });
        }
    });
    format!("http://{address}")
}

fn options(headed: bool) -> LaunchOptions {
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

fn micros(d: Duration) -> String {
    if d >= Duration::from_millis(10) {
        format!("{:.1} ms", d.as_secs_f64() * 1e3)
    } else {
        format!("{:.0} µs", d.as_secs_f64() * 1e6)
    }
}

fn env_flag_truthy(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

/// Parses `--json <path>` / `--json=<path>` / `SB_BENCH_JSON` and `--headed` / `SB_BENCH_HEADED`.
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

fn duration_ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 1_000.0 * 1_000.0).round() / 1_000.0
}

fn spread_json(runs: usize, s: &Spread) -> Value {
    json!({
        "runs": runs,
        "median_ms": duration_ms(s.median),
        "p95_ms": duration_ms(s.p95),
        "min_ms": duration_ms(s.min),
    })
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
        micros(s.median),
        micros(s.p95),
        micros(s.min)
    );
}

/// Times `op` `n` times, after a short warm-up.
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

/// How long after an element appears does a wait notice it?
///
/// The page inserts an element 100 ms after a script runs and records its own
/// clock when it does. The wait returns, and the page's clock is read again, so
/// the difference is the detection delay, measured on one clock. It includes
/// one protocol round trip for the final read.
async fn wait_delay(page: &Page, n: usize) -> Spread {
    let mut samples = Vec::with_capacity(n);
    for _ in 0..n {
        page.evaluate(
            "document.getElementById('late') && document.getElementById('late').remove()",
        )
        .await
        .unwrap();
        page.evaluate(
            "(() => { setTimeout(() => { const i = document.createElement('i'); \
             i.id = 'late'; i.textContent = 'x'; document.body.append(i); \
             window.__shown = performance.now(); }, 100); })()",
        )
        .await
        .unwrap();
        page.locator("#late")
            .wait_for(State::Visible)
            .await
            .unwrap();
        let seen: f64 = page.evaluate_as("performance.now()").await.unwrap();
        let shown: f64 = page.evaluate_as("window.__shown").await.unwrap();
        samples.push(Duration::from_secs_f64(((seen - shown) / 1000.0).max(0.0)));
    }
    spread(samples)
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

fn round_tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

#[tokio::main]
async fn main() {
    let (json_path, headed) = parse_cli_args();
    let mode = if headed { "headed" } else { "headless" };
    let url = serve().await;
    let cores = thread::available_parallelism().map_or(0, usize::from);
    let rustc_version = option_env!("RUSTC_VERSION").unwrap_or("stable");

    println!("# Pure CDP benchmark ({mode})\n");
    println!("Rust {rustc_version}, {cores} cores, release build, mode={mode}.\n");

    println!("## Start-up\n");
    println!("| step | runs | median | p95 | fastest |");
    println!("|---|---|---|---|---|");
    let mut launches = Vec::new();
    let mut first_pages = Vec::new();
    let mut launch_first_pages = Vec::new();
    for _ in 0..5 {
        let total_started = Instant::now();
        let started = Instant::now();
        let browser = Browser::launch(options(headed))
            .await
            .expect("Chrome starts");
        launches.push(started.elapsed());
        let started = Instant::now();
        let page = browser.default_page().await.unwrap();
        page.goto(format!("{url}/")).await.unwrap();
        first_pages.push(started.elapsed());
        launch_first_pages.push(total_started.elapsed());
        browser.close().await.unwrap();
    }
    let launch_spread = spread(launches);
    let first_page_spread = spread(first_pages);
    let launch_first_page_spread = spread(launch_first_pages);
    row("launch Chrome to a DevTools connection", 5, &launch_spread);
    row("first page attached and loaded", 5, &first_page_spread);
    println!();

    // ----- single-command latency --------------------------------------
    let rss_before_ops = rss_kib().await as f64 / 1024.0;
    let browser = Browser::launch(options(headed))
        .await
        .expect("Chrome starts");
    let page = browser.default_page().await.unwrap();
    page.goto(format!("{url}/")).await.unwrap();
    let rss_one_session = rss_kib().await as f64 / 1024.0;
    let p = &page;

    println!("## One tab, one command at a time\n");
    println!("| operation | runs | median | p95 | fastest |");
    println!("|---|---|---|---|---|");
    let eval_spread = bench("evaluate `1 + 1`", 500, || async move {
        p.evaluate("1 + 1").await.unwrap();
    })
    .await;
    let count_spread = bench("locator count", 500, || async move {
        p.locator("#btn").count().await.unwrap();
    })
    .await;
    let text_spread = bench("read text", 300, || async move {
        p.locator("#para").text().await.unwrap();
    })
    .await;
    let click_spread = bench("click a button", 300, || async move {
        p.locator("#btn").click().await.unwrap();
    })
    .await;
    let fill_spread = bench("fill a field (11 chars)", 300, || async move {
        p.locator("#field").fill("hello world").await.unwrap();
    })
    .await;
    let type_spread = bench("type a field key by key (11 chars)", 100, || async move {
        let field = p.locator("#field");
        field.clear().await.unwrap();
        field.type_text("hello world").await.unwrap();
    })
    .await;
    let shot_spread = bench("screenshot (viewport PNG)", 30, || async move {
        p.screenshot().await.unwrap();
    })
    .await;
    let navigate = format!("{url}/");
    let nav = &navigate;
    let goto_spread = bench("goto a local page", 50, || async move {
        p.goto(nav).await.unwrap();
    })
    .await;
    let rss_after_ops = rss_kib().await as f64 / 1024.0;
    println!();

    println!("## How long a wait takes to notice an element\n");
    println!("The element appears 100 ms after the script runs; this is the extra delay.\n");
    println!("| operation | runs | median | p95 | fastest |");
    println!("|---|---|---|---|---|");
    let wait_spread = wait_delay(&page, 40).await;
    row("wait for an element to become visible", 40, &wait_spread);
    println!();
    browser.close().await.unwrap();

    // ----- concurrency ----------------------------------------------------
    println!("## Many tabs at once (one Chrome)\n");
    println!("Each tab clicks a button 150 times; tabs run concurrently.\n");
    println!("| tabs | clicks | wall time | clicks / second |");
    println!("|---|---|---|---|");
    let browser = Browser::launch(options(headed))
        .await
        .expect("Chrome starts");
    let mut concurrent_rows = Vec::new();
    for tabs in [1_usize, 2, 4, 8] {
        let mut pages = Vec::new();
        for _ in 0..tabs {
            pages.push(browser.new_page_at(format!("{url}/")).await.unwrap());
        }
        let started = Instant::now();
        let mut tasks = Vec::new();
        for page in pages.clone() {
            tasks.push(tokio::spawn(async move {
                for _ in 0..150 {
                    page.locator("#btn").click().await.unwrap();
                }
            }));
        }
        for task in tasks {
            task.await.unwrap();
        }
        let wall = started.elapsed();
        let clicks = tabs * 150;
        let cps = clicks as f64 / wall.as_secs_f64();
        println!("| {tabs} | {clicks} | {} | {:.0} |", micros(wall), cps);
        concurrent_rows.push(json!({
            "tabs": tabs,
            "clicks": clicks,
            "wall_ms": duration_ms(wall),
            "clicks_per_sec": round_tenth(cps),
        }));
        for page in pages {
            page.close().await.unwrap();
        }
    }
    browser.close().await.unwrap();
    println!();

    println!("## Memory of the driving process\n");
    println!("Resident memory of this process (not Chrome's) as browsers are added.\n");
    println!("| Chrome processes driven | resident memory |");
    println!("|---|---|");
    let baseline = rss_kib().await;
    let baseline_mib = baseline as f64 / 1024.0;
    println!("| 0 | {:.1} MiB |", baseline_mib);
    let mut rss_by_browsers = seleniumbase_rs::json::Map::new();
    rss_by_browsers.insert("0".to_owned(), json!(round_tenth(baseline_mib)));
    let mut rss_one_mib = rss_one_session;
    let mut browsers = Vec::new();
    for count in 1..=8_usize {
        let browser = Browser::launch(options(headed))
            .await
            .expect("Chrome starts");
        let page = browser.default_page().await.unwrap();
        page.goto(format!("{url}/")).await.unwrap();
        page.locator("#btn").click().await.unwrap();
        browsers.push(browser);
        if count == 1 || count == 4 || count == 8 {
            let mib = rss_kib().await as f64 / 1024.0;
            println!("| {count} | {:.1} MiB |", mib);
            rss_by_browsers.insert(count.to_string(), json!(round_tenth(mib)));
            if count == 1 {
                rss_one_mib = mib;
            }
        }
    }
    for browser in browsers {
        browser.close().await.unwrap();
    }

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
                    "id": "rust_sb_cdp",
                    "label": "Rust `sb_cdp`",
                    "language": "rust",
                    "framework": "seleniumbase-rs",
                    "framework_version": env!("CARGO_PKG_VERSION"),
                    "runtime_version": rustc_version,
                    "protocol": "cdp",
                    "mode": mode,
                    "status": "ok",
                    "notes": [],
                    "operations": {
                        "launch_first_page": spread_json(5, &launch_first_page_spread),
                        "launch_browser": spread_json(5, &launch_spread),
                        "first_page": spread_json(5, &first_page_spread),
                        "evaluate": spread_json(500, &eval_spread),
                        "locator_count": spread_json(500, &count_spread),
                        "read_text": spread_json(300, &text_spread),
                        "click": spread_json(300, &click_spread),
                        "fill": spread_json(300, &fill_spread),
                        "type_keys": spread_json(100, &type_spread),
                        "screenshot": spread_json(30, &shot_spread),
                        "goto": spread_json(50, &goto_spread),
                        "wait_visible_delay": spread_json(40, &wait_spread),
                    },
                    "rss_mib": {
                        "before": round_tenth(rss_before_ops),
                        "one_browser": round_tenth(rss_one_mib),
                        "after_ops": round_tenth(rss_after_ops),
                        "by_browsers": Value::Object(rss_by_browsers),
                    },
                    "concurrent_tabs": concurrent_rows,
                }
            ],
        });
        write_json_report(&path, &report).await;
    }
}
