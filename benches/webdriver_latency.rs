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

use std::thread;
use std::time::Duration;

use seleniumbase_rs::json::json;
use seleniumbase_rs::{BaseCase, BrowserConfig, DriverMode, tokio};
use tokio::time::Instant;

mod common;

use common::{
    Spread, parse_cli_args, round_tenth, rss_kib, serve, spread, spread_json, write_json_report,
};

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

fn sub_10ms_millis(d: Duration) -> String {
    format!("{:.2} ms", d.as_secs_f64() * 1e3)
}

fn row(label: &str, n: usize, s: &Spread) {
    common::row(label, n, s, sub_10ms_millis);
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
        sb.wait_for_element_visible("#late", std::time::Duration::from_secs(5))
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
