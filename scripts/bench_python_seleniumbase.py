#!/usr/bin/env python3
"""Benchmark Python SeleniumBase against the same local fixture as benches/cdp_latency.rs.

Intended to run in GitLab CI (`bench` job) alongside the Rust benchmarks so both
languages are measured on identical hardware against the same local loopback page.
"""

from __future__ import annotations

import os
import platform
import resource
import shutil
import statistics
import sys
import tempfile
import threading
import time
from collections.abc import Callable
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

FIXTURE = (
    '<!doctype html><html><head><title>Bench</title></head><body>\n'
    '<h1 id="title">Bench page</h1>\n'
    '<p id="para">some text to read</p>\n'
    '<button id="btn" onclick="window.__clicks=(window.__clicks||0)+1">Go</button>\n'
    '<input id="field">\n'
    '<div style="height:3000px"></div>\n'
    "</body></html>"
)
FIXTURE_BYTES = FIXTURE.encode("utf-8")


class _FixtureHandler(BaseHTTPRequestHandler):
    def do_GET(self) -> None:  # noqa: N802
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(FIXTURE_BYTES)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(FIXTURE_BYTES)

    def log_message(self, format: str, *args: object) -> None:  # noqa: A002
        return


def serve_fixture() -> tuple[ThreadingHTTPServer, str]:
    server = ThreadingHTTPServer(("127.0.0.1", 0), _FixtureHandler)
    server.daemon_threads = True
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    host, port = server.server_address
    return server, f"http://{host}:{port}/"


def format_ms(seconds: float) -> str:
    ms = seconds * 1000.0
    if ms >= 10.0:
        return f"{ms:.1f} ms"
    return f"{ms:.2f} ms"


def percentile(sorted_samples: list[float], fraction: float) -> float:
    index = round((len(sorted_samples) - 1) * fraction)
    return sorted_samples[index]


def print_row(label: str, samples: list[float]) -> None:
    ordered = sorted(samples)
    median = statistics.median(ordered)
    p95 = percentile(ordered, 0.95)
    fastest = ordered[0]
    print(
        f"| {label} | {len(samples)} | {format_ms(median)} | "
        f"{format_ms(p95)} | {format_ms(fastest)} |"
    )


def bench(label: str, runs: int, fn: Callable[[], object], warmup: int = 10) -> None:
    for _ in range(warmup):
        fn()
    samples: list[float] = []
    for _ in range(runs):
        started = time.perf_counter()
        fn()
        samples.append(time.perf_counter() - started)
    print_row(label, samples)


def current_rss_mib() -> float:
    status_path = Path("/proc/self/status")
    if status_path.exists():
        for line in status_path.read_text(encoding="utf-8").splitlines():
            if line.startswith("VmRSS:"):
                parts = line.split()
                if len(parts) >= 2 and parts[1].isdigit():
                    return int(parts[1]) / 1024.0
    usage = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    if sys.platform == "darwin":
        return usage / (1024.0 * 1024.0)
    return usage / 1024.0


def find_chrome_binary() -> str | None:
    for candidate in ("chromium", "chromium-browser", "google-chrome", "google-chrome-stable"):
        path = shutil.which(candidate)
        if path:
            return path
    return None


def bench_pure_cdp(url: str, binary: str | None) -> None:
    from seleniumbase import sb_cdp  # type: ignore[import-not-found]

    print("## Python SeleniumBase — Pure CDP (`sb_cdp.Chrome`)\n")
    print("| Operation | Runs | Median | p95 | Fastest |")
    print("| --- | ---: | ---: | ---: | ---: |")

    kwargs: dict[str, object] = {"headless": True}
    if binary:
        kwargs["binary_location"] = binary

    startups: list[float] = []
    for _ in range(5):
        started = time.perf_counter()
        driver = sb_cdp.Chrome(url, **kwargs)
        startups.append(time.perf_counter() - started)
        driver.driver.stop()
    print_row("Launch + first page loaded", startups)

    rss_before = current_rss_mib()
    driver = sb_cdp.Chrome(url, **kwargs)
    try:
        rss_after = current_rss_mib()
        bench("Evaluate `1 + 1`", 500, lambda: driver.evaluate("1 + 1"))
        bench("Locator count (`#btn`)", 500, lambda: len(driver.find_elements("#btn")))
        bench("Read element text (`#para`)", 300, lambda: driver.get_text("#para"))
        bench("Click a button (`#btn`)", 300, lambda: driver.click("#btn"))
        bench("Fill a field (`#field`, 11 chars)", 300, lambda: driver.type("#field", "hello world"))
        with tempfile.TemporaryDirectory() as tmp_dir:
            shot_path = str(Path(tmp_dir) / "shot.png")
            bench("Viewport screenshot (PNG)", 30, lambda: driver.save_screenshot(shot_path))
        bench("`goto` a local page", 50, lambda: driver.open(url))
        rss_end = current_rss_mib()
    finally:
        driver.driver.stop()

    print()
    print(
        f"Python driving-process RSS (`sb_cdp`): "
        f"{rss_before:.1f} MiB (before) -> {rss_after:.1f} MiB (1 browser) -> "
        f"{rss_end:.1f} MiB (after ops)\n"
    )


def bench_webdriver(url: str, binary: str | None) -> None:
    chromedriver = shutil.which("chromedriver") or shutil.which("chromium-driver")
    if not chromedriver:
        print("## Python SeleniumBase — WebDriver (`SB`)\n")
        print("Skipped: `chromedriver` / `chromium-driver` not found on `PATH`.\n")
        return

    from seleniumbase import SB  # type: ignore[import-not-found]

    print("## Python SeleniumBase — WebDriver (`SB(headless=True)`)\n")
    print("| Operation | Runs | Median | p95 | Fastest |")
    print("| --- | ---: | ---: | ---: | ---: |")

    kwargs: dict[str, object] = {"headless": True}
    if binary:
        kwargs["binary_location"] = binary

    startups: list[float] = []
    for _ in range(5):
        started = time.perf_counter()
        with SB(**kwargs) as sb:
            sb.open(url)
            startups.append(time.perf_counter() - started)
    print_row("Launch + first page loaded", startups)

    rss_before = current_rss_mib()
    with SB(**kwargs) as sb:
        sb.open(url)
        rss_after = current_rss_mib()
        bench("Evaluate `1 + 1`", 500, lambda: sb.execute_script("return 1 + 1"))
        bench("Locator count (`#btn`)", 500, lambda: len(sb.find_elements("#btn")))
        bench("Read element text (`#para`)", 300, lambda: sb.get_text("#para"))
        bench("Click a button (`#btn`)", 300, lambda: sb.click("#btn"))
        bench("Fill a field (`#field`, 11 chars)", 300, lambda: sb.type("#field", "hello world"))
        bench("Viewport screenshot (PNG)", 30, lambda: sb.driver.get_screenshot_as_png())
        bench("`goto` a local page", 50, lambda: sb.open(url))
        rss_end = current_rss_mib()

    print()
    print(
        f"Python driving-process RSS (`SB` WebDriver): "
        f"{rss_before:.1f} MiB (before) -> {rss_after:.1f} MiB (1 browser) -> "
        f"{rss_end:.1f} MiB (after ops)\n"
    )


def main() -> int:
    import seleniumbase  # type: ignore[import-not-found]

    binary = find_chrome_binary()
    print("# Python SeleniumBase benchmark\n")
    print(
        f"Python {platform.python_version()}, "
        f"seleniumbase {getattr(seleniumbase, '__version__', 'unknown')}, "
        f"{os.cpu_count() or 0} cores, binary={binary or 'auto'}.\n"
    )

    server, url = serve_fixture()
    try:
        try:
            bench_pure_cdp(url, binary)
        except Exception as exc:  # noqa: BLE001
            print(f"Pure CDP (`sb_cdp`) benchmark failed: {exc}\n", file=sys.stderr)

        try:
            bench_webdriver(url, binary)
        except Exception as exc:  # noqa: BLE001
            print(f"WebDriver (`SB`) benchmark failed: {exc}\n", file=sys.stderr)
    finally:
        server.shutdown()
        server.server_close()

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
