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
use std::thread;
use std::time::Duration;

use seleniumbase_rs::json::{Value, json};
use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions, Page, State};
use seleniumbase_rs::tokio;
use tokio::time::Instant;

mod common;

use common::{
    Spread, duration_ms, parse_cli_args, round_tenth, rss_kib, serve, spread, spread_json,
    write_json_report,
};

fn options(headed: bool) -> LaunchOptions {
    LaunchOptions::builder()
        .headless(!headed)
        .no_sandbox(std::env::var_os("CI").is_some())
        .build()
        .expect("valid launch options")
}

fn sub_10ms_micros(d: Duration) -> String {
    format!("{:.0} µs", d.as_secs_f64() * 1e6)
}

fn micros(d: Duration) -> String {
    common::format_duration(d, sub_10ms_micros)
}

fn row(label: &str, n: usize, s: &Spread) {
    common::row(label, n, s, sub_10ms_micros);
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
        .expect("evaluate script on page");
        page.evaluate(
            "(() => { setTimeout(() => { const i = document.createElement('i'); \
             i.id = 'late'; i.textContent = 'x'; document.body.append(i); \
             window.__shown = performance.now(); }, 100); })()",
        )
        .await
        .expect("evaluate script on page");
        page.locator("#late")
            .wait_for(State::Visible)
            .await
            .expect("wait for should succeed");
        let seen: f64 = page
            .evaluate_as("performance.now()")
            .await
            .expect("evaluate as should succeed");
        let shown: f64 = page
            .evaluate_as("window.__shown")
            .await
            .expect("evaluate as should succeed");
        samples.push(Duration::from_secs_f64(((seen - shown) / 1000.0).max(0.0)));
    }
    spread(samples)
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
        let page = browser
            .default_page()
            .await
            .expect("default page should succeed");
        page.goto(format!("{url}/"))
            .await
            .expect("goto should succeed");
        first_pages.push(started.elapsed());
        launch_first_pages.push(total_started.elapsed());
        browser.close().await.expect("close handle");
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
    let page = browser
        .default_page()
        .await
        .expect("default page should succeed");
    page.goto(format!("{url}/"))
        .await
        .expect("goto should succeed");
    let rss_one_session = rss_kib().await as f64 / 1024.0;
    let p = &page;

    println!("## One tab, one command at a time\n");
    println!("| operation | runs | median | p95 | fastest |");
    println!("|---|---|---|---|---|");
    let eval_spread = bench("evaluate `1 + 1`", 500, || async move {
        p.evaluate("1 + 1").await.expect("evaluate script on page");
    })
    .await;
    let count_spread = bench("locator count", 500, || async move {
        p.locator("#btn")
            .count()
            .await
            .expect("count should succeed");
    })
    .await;
    let text_spread = bench("read text", 300, || async move {
        p.locator("#para")
            .text()
            .await
            .expect("read HTTP response text");
    })
    .await;
    let click_spread = bench("click a button", 300, || async move {
        p.locator("#btn").click().await.expect("click element");
    })
    .await;
    let fill_spread = bench("fill a field (11 chars)", 300, || async move {
        p.locator("#field")
            .fill("hello world")
            .await
            .expect("fill should succeed");
    })
    .await;
    let type_spread = bench("type a field key by key (11 chars)", 100, || async move {
        let field = p.locator("#field");
        field.clear().await.expect("clear state");
        field
            .type_text("hello world")
            .await
            .expect("type text should succeed");
    })
    .await;
    let shot_spread = bench("screenshot (viewport PNG)", 30, || async move {
        p.screenshot().await.expect("capture screenshot");
    })
    .await;
    let navigate = format!("{url}/");
    let nav = &navigate;
    let goto_spread = bench("goto a local page", 50, || async move {
        p.goto(nav).await.expect("goto should succeed");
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
    browser.close().await.expect("close handle");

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
            pages.push(
                browser
                    .new_page_at(format!("{url}/"))
                    .await
                    .expect("new page at should succeed"),
            );
        }
        let started = Instant::now();
        let mut tasks = Vec::new();
        for page in pages.clone() {
            tasks.push(tokio::spawn(async move {
                for _ in 0..150 {
                    page.locator("#btn").click().await.expect("click element");
                }
            }));
        }
        for task in tasks {
            task.await.expect("run plugin task");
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
            page.close().await.expect("close handle");
        }
    }
    browser.close().await.expect("close handle");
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
        let page = browser
            .default_page()
            .await
            .expect("default page should succeed");
        page.goto(format!("{url}/"))
            .await
            .expect("goto should succeed");
        page.locator("#btn").click().await.expect("click element");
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
        browser.close().await.expect("close handle");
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
