//! Shared benchmark harness helpers for `cdp_latency` and `webdriver_latency`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use seleniumbase_rs::json::{Value, json, to_string_pretty};
use seleniumbase_rs::tokio;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::process::Command;

/// Local HTML fixture served by the loopback benchmark HTTP server.
pub const FIXTURE: &str = r##"<!doctype html><html><head><title>Bench</title></head><body>
<h1 id="title">Bench page</h1>
<p id="para">some text to read</p>
<button id="btn" onclick="window.__clicks=(window.__clicks||0)+1">Go</button>
<input id="field">
<div style="height:3000px"></div>
</body></html>"##;

/// Serves [`FIXTURE`] for every request on a loopback port.
pub async fn serve() -> String {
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

/// Median, 95th percentile and fastest of a set of timings.
pub struct Spread {
    pub median: Duration,
    pub p95: Duration,
    pub min: Duration,
}

/// Computes median, p95, and minimum from `samples`.
pub fn spread(mut samples: Vec<Duration>) -> Spread {
    samples.sort();
    let at = |q: f64| samples[((samples.len() - 1) as f64 * q).round() as usize];
    Spread {
        median: at(0.5),
        p95: at(0.95),
        min: samples[0],
    }
}

/// Formats `d` for a Markdown benchmark row, using `format_sub_10ms` for durations under 10 ms.
pub fn format_duration(d: Duration, format_sub_10ms: fn(Duration) -> String) -> String {
    if d >= Duration::from_millis(10) {
        format!("{:.1} ms", d.as_secs_f64() * 1e3)
    } else {
        format_sub_10ms(d)
    }
}

/// Duration in milliseconds rounded to three decimal places.
pub fn duration_ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 1_000.0 * 1_000.0).round() / 1_000.0
}

/// Rounds a floating-point metric (such as MiB) to one decimal place.
pub fn round_tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// Returns `true` if environment variable `name` is set to a truthy flag value.
pub fn env_flag_truthy(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

/// Parses `--json <path>` / `--json=<path>` / `SB_BENCH_JSON` and `--headed` / `SB_BENCH_HEADED`.
pub fn parse_cli_args() -> (Option<PathBuf>, bool) {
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

/// Renders a [`Spread`] as the JSON object written to benchmark reports.
pub fn spread_json(runs: usize, s: &Spread) -> Value {
    json!({
        "runs": runs,
        "median_ms": duration_ms(s.median),
        "p95_ms": duration_ms(s.p95),
        "min_ms": duration_ms(s.min),
    })
}

/// Writes `report` as pretty-printed JSON to `path`, creating parent folders as needed.
pub async fn write_json_report(path: &Path, report: &Value) {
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

/// Prints one Markdown table row for `label`, `n` runs, and `s`.
pub fn row(label: &str, n: usize, s: &Spread, format_sub_10ms: fn(Duration) -> String) {
    println!(
        "| {label} | {n} | {} | {} | {} |",
        format_duration(s.median, format_sub_10ms),
        format_duration(s.p95, format_sub_10ms),
        format_duration(s.min, format_sub_10ms)
    );
}

/// Resident memory of this process, in KiB.
pub async fn rss_kib() -> u64 {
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
