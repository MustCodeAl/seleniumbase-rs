//! How fast the Rust WebDriver engine (`BaseCase` / `thirtyfour`) drives a real Chrome.
//!
//! Run in release mode on a quiet machine with Chrome and `chromedriver` installed:
//!
//! ```text
//! cargo bench --bench webdriver_latency
//! ```
//!
//! Pass `--json <path>` (or set `SB_BENCH_JSON=<path>`) to write a structured JSON
//! summary alongside the Markdown tables, and `--headed` (or `SB_BENCH_HEADED=1`)
//! to run headed instead of headless.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use seleniumbase_rs::json::{Value, json, to_string_pretty};
use seleniumbase_rs::{BaseCase, BrowserConfig, DriverMode, tokio};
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

fn config(headed: bool) -> BrowserConfig {
    let mut cfg = BrowserConfig::builder()
        .headless(!headed)
        .mode(DriverMode::WebDriver)
        .no_sandbox(std::env::var_os("CI").is_some())
        .build()
        .expect("valid browser config");
    if let Ok(url) = std::env::var("SB_WEBDRIVER_URL")
        && !url.is_empty()
    {
        cfg.session.webdriver_url = Some(url);
        cfg.session.auto_start_driver = false;
    }
    cfg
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

/// Times `op` `n` times against `sb`, after 10 warm-up iterations.
async fn bench_case<F>(label: &str, n: usize, sb: &mut BaseCase, mut op: F) -> Spread
where
    F: AsyncFnMut(&mut BaseCase),
{
    for _ in 0..10 {
        op(sb).await;
    }
    let mut samples = Vec::with_capacity(n);
    for _ in 0..n {
        let started = Instant::now();
        op(sb).await;
        samples.push(started.elapsed());
    }
    let stats = spread(samples);
    row(label, n, &stats);
    stats
}

async fn wait_delay(sb: &mut BaseCase, n: usize) -> Spread {
    let mut samples = Vec::with_capacity(n);
    for _ in 0..n {
        sb.execute_script(
            "const el = document.getElementById('late'); if (el) el.remove(); return null;",
        )
        .await
        .expect("remove late element");
        sb.execute_script(
            "setTimeout(() => { const i = document.createElement('i'); \
             i.id = 'late'; i.textContent = 'x'; document.body.append(i); \
             window.__shown = performance.now(); }, 100); return null;",
        )
        .await
        .expect("schedule late element");
        sb.wait_for_element_visible("#late", 5)
            .await
            .expect("late element becomes visible");
        let seen = sb
            .execute_script("return performance.now();")
            .await
            .expect("read seen clock")
            .as_f64()
            .unwrap_or(0.0);
        let shown = sb
            .execute_script("return window.__shown;")
            .await
            .expect("read shown clock")
            .as_f64()
            .unwrap_or(0.0);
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

#[tokio::main]
async fn main() {
    let (json_path, headed) = parse_cli_args();
    let mode = if headed { "headed" } else { "headless" };
    let url = format!("{}/", serve().await);
    let cores = thread::available_parallelism().map_or(0, usize::from);
    let rustc_version = option_env!("RUSTC_VERSION").unwrap_or("stable");

    println!("# Rust WebDriver benchmark (`BaseCase` / `thirtyfour`, {mode})\n");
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
        let mut sb = BaseCase::new(config(headed))
            .await
            .expect("WebDriver session starts");
        launches.push(started.elapsed());
        let started = Instant::now();
        sb.open(&url).await.expect("open local fixture");
        first_pages.push(started.elapsed());
        launch_first_pages.push(total_started.elapsed());
        sb.quit().await.expect("quit WebDriver session");
    }
    let launch_spread = spread(launches);
    let first_page_spread = spread(first_pages);
    let launch_first_page_spread = spread(launch_first_pages);
    row("launch + first page loaded", 5, &launch_first_page_spread);
    row("launch chromedriver + Chrome session", 5, &launch_spread);
    row("first page loaded", 5, &first_page_spread);
    println!();

    let rss_before = rss_kib().await as f64 / 1024.0;
    let mut sb = BaseCase::new(config(headed))
        .await
        .expect("WebDriver session starts");
    sb.open(&url).await.expect("open local fixture");
    let rss_one = rss_kib().await as f64 / 1024.0;

    println!("## One tab, one command at a time\n");
    println!("| operation | runs | median | p95 | fastest |");
    println!("|---|---|---|---|---|");
    let eval_spread = bench_case("evaluate `1 + 1`", 500, &mut sb, async |sb| {
        let _ = sb
            .execute_script("return 1 + 1;")
            .await
            .expect("execute_script");
    })
    .await;
    let count_spread = bench_case("locator count (`#btn`)", 500, &mut sb, async |sb| {
        let found = sb.find_elements("#btn").await.expect("find_elements");
        assert_eq!(found.len(), 1);
    })
    .await;
    let text_spread = bench_case("read text (`#para`)", 300, &mut sb, async |sb| {
        let _ = sb.text("#para").await.expect("read text");
    })
    .await;
    let click_spread = bench_case("click a button (`#btn`)", 300, &mut sb, async |sb| {
        sb.click("#btn").await.expect("click button");
    })
    .await;
    let fill_spread = bench_case("fill a field (11 chars)", 300, &mut sb, async |sb| {
        sb.update_text("#field", "hello world")
            .await
            .expect("update_text");
    })
    .await;
    let shot_spread = bench_case("screenshot (viewport PNG)", 30, &mut sb, async |sb| {
        let _ = sb.screenshot_as_png().await.expect("screenshot_as_png");
    })
    .await;
    let nav = url.clone();
    let goto_spread = bench_case("goto a local page", 50, &mut sb, async |sb| {
        sb.open(&nav).await.expect("open local page");
    })
    .await;
    let rss_after = rss_kib().await as f64 / 1024.0;
    println!();

    println!("## How long a wait takes to notice an element\n");
    println!("The element appears 100 ms after the script runs; this is the extra delay.\n");
    println!("| operation | runs | median | p95 | fastest |");
    println!("|---|---|---|---|---|");
    let wait_spread = wait_delay(&mut sb, 40).await;
    row("wait for an element to become visible", 40, &wait_spread);
    println!();

    sb.quit().await.expect("quit WebDriver session");

    println!(
        "Rust driving-process RSS (`BaseCase` WebDriver): {:.1} MiB (before) -> {:.1} MiB (1 browser) -> {:.1} MiB (after ops)\n",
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
                    "id": "rust_webdriver",
                    "label": "Rust `BaseCase` (WebDriver)",
                    "language": "rust",
                    "framework": "seleniumbase-rs",
                    "framework_version": env!("CARGO_PKG_VERSION"),
                    "runtime_version": rustc_version,
                    "protocol": "webdriver",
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
                        "screenshot": spread_json(30, &shot_spread),
                        "goto": spread_json(50, &goto_spread),
                        "wait_visible_delay": spread_json(40, &wait_spread),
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
