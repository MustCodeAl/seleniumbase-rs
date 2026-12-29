#!/usr/bin/env python3
# /// script
# requires-python = ">=3.12"
# dependencies = [
#   "boltons>=25.0.0",
#   "click>=8.1.0",
#   "typer>=0.15.0",
# ]
# ///
"""Benchmark Python browser automation frameworks on the shared local fixture.

Covers:
  - Python SeleniumBase Pure CDP (``sb_cdp.Chrome``)
  - Python SeleniumBase WebDriver (``SB(headless=True)``)
  - Python Playwright (``playwright.sync_api``)
  - Python Selenium (raw WebDriver baseline)

Intended to run on Python 3.15 (pinned in ``mise.toml``) in GitLab CI (``bench`` job)
and locally so every engine and language is measured on identical hardware against the
exact same local loopback HTML page as ``benches/cdp_latency.rs``,
``benches/webdriver_latency.rs``, and ``crates/playwright/benches/playwright_latency.rs``.
"""

from __future__ import annotations

import importlib.metadata
import json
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
from typing import Annotated, Any

import click
import typer
from boltons.fileutils import atomic_save

FIXTURE = (
    "<!doctype html><html><head><title>Bench</title></head><body>\n"
    '<h1 id="title">Bench page</h1>\n'
    '<p id="para">some text to read</p>\n'
    '<button id="btn" onclick="window.__clicks=(window.__clicks||0)+1">Go</button>\n'
    '<input id="field">\n'
    '<div style="height:3000px"></div>\n'
    "</body></html>"
)
FIXTURE_BYTES = FIXTURE.encode("utf-8")

RUN_COUNTS = {
    "launch_first_page": 5,
    "evaluate": 500,
    "locator_count": 500,
    "read_text": 300,
    "click": 300,
    "fill": 300,
    "screenshot": 30,
    "goto": 50,
}

ENGINE_IDS = ("sb_cdp", "sb_webdriver", "playwright", "selenium")
MODE_CHOICES = ("headless", "headed", "both")


def _env_flag_truthy(name: str) -> bool:
    return os.environ.get(name, "").strip().lower() in {"1", "true", "yes", "on"}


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
    host, port = server.server_address[:2]
    return server, f"http://{host}:{port}/"


def format_ms(seconds: float) -> str:
    ms = seconds * 1000.0
    if ms >= 10.0:
        return f"{ms:.1f} ms"
    return f"{ms:.2f} ms"


def percentile(sorted_samples: list[float], fraction: float) -> float:
    index = round((len(sorted_samples) - 1) * fraction)
    return sorted_samples[index]


def summarize_samples(samples: list[float]) -> dict[str, float | int]:
    ordered = sorted(samples)
    median_s = statistics.median(ordered)
    p95_s = percentile(ordered, 0.95)
    min_s = ordered[0]
    return {
        "runs": len(ordered),
        "median_ms": round(median_s * 1000.0, 3),
        "p95_ms": round(p95_s * 1000.0, 3),
        "min_ms": round(min_s * 1000.0, 3),
    }


def print_row(label: str, samples: list[float]) -> dict[str, float | int]:
    ordered = sorted(samples)
    median_s = statistics.median(ordered)
    p95_s = percentile(ordered, 0.95)
    fastest_s = ordered[0]
    print(
        f"| {label} | {len(samples)} | {format_ms(median_s)} | "
        f"{format_ms(p95_s)} | {format_ms(fastest_s)} |"
    )
    return summarize_samples(ordered)


def bench(
    label: str,
    runs: int,
    fn: Callable[[], object],
    warmup: int = 10,
) -> dict[str, float | int]:
    for _ in range(warmup):
        fn()
    samples: list[float] = []
    for _ in range(runs):
        started = time.perf_counter()
        fn()
        samples.append(time.perf_counter() - started)
    return print_row(label, samples)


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
    env_bin = os.environ.get("CHROME_BIN") or os.environ.get("CHROMIUM_BIN")
    if env_bin and Path(env_bin).exists():
        return env_bin
    for candidate in (
        "chromium",
        "chromium-browser",
        "google-chrome",
        "google-chrome-stable",
    ):
        path = shutil.which(candidate)
        if path:
            return path
    return None


def find_chromedriver_binary() -> str | None:
    env_driver = os.environ.get("CHROMEDRIVER_BIN")
    if env_driver and Path(env_driver).exists():
        return env_driver
    return shutil.which("chromedriver") or shutil.which("chromium-driver")


def package_version(dist_name: str, module: Any | None = None) -> str:
    if module is not None:
        mod_ver = getattr(module, "__version__", None)
        if isinstance(mod_ver, str) and mod_ver:
            return mod_ver
    try:
        return importlib.metadata.version(dist_name)
    except importlib.metadata.PackageNotFoundError:
        return "unknown"


def _skipped_entry(
    engine_id: str,
    label: str,
    framework: str,
    protocol: str,
    reason: str,
    mode: str = "headless",
) -> dict[str, Any]:
    return {
        "id": engine_id,
        "label": label,
        "language": "python",
        "framework": framework,
        "framework_version": "unavailable",
        "runtime_version": platform.python_version(),
        "protocol": protocol,
        "mode": mode,
        "status": "skipped",
        "skip_reason": reason,
        "notes": [],
        "operations": {},
        "rss_mib": {},
    }


def _failed_entry(
    engine_id: str,
    label: str,
    framework: str,
    protocol: str,
    error: Exception,
    mode: str = "headless",
) -> dict[str, Any]:
    return {
        "id": engine_id,
        "label": label,
        "language": "python",
        "framework": framework,
        "framework_version": "unknown",
        "runtime_version": platform.python_version(),
        "protocol": protocol,
        "mode": mode,
        "status": "error",
        "skip_reason": str(error),
        "notes": [],
        "operations": {},
        "rss_mib": {},
    }


def bench_pure_cdp(
    url: str, binary: str | None, headed: bool = False
) -> dict[str, Any]:
    mode = "headed" if headed else "headless"
    try:
        import seleniumbase  # type: ignore[import-not-found]
        from seleniumbase import sb_cdp  # type: ignore[import-not-found]
    except ImportError as exc:
        print(f"## Python SeleniumBase - Pure CDP (`sb_cdp.Chrome`, {mode})\n")
        print(f"Skipped: `seleniumbase` is not installed ({exc}).\n")
        return _skipped_entry(
            "python_sb_cdp",
            "Python `sb_cdp`",
            "seleniumbase",
            "cdp",
            str(exc),
            mode=mode,
        )

    version = package_version("seleniumbase", seleniumbase)
    print(f"## Python SeleniumBase - Pure CDP (`sb_cdp.Chrome`, {mode})\n")
    print("| Operation | Runs | Median | p95 | Fastest |")
    print("| --- | ---: | ---: | ---: | ---: |")

    kwargs: dict[str, object] = {"headless": not headed}
    if binary:
        kwargs["binary_location"] = binary

    ops: dict[str, dict[str, float | int]] = {}
    startups: list[float] = []
    for _ in range(RUN_COUNTS["launch_first_page"]):
        started = time.perf_counter()
        driver = sb_cdp.Chrome(url, **kwargs)
        startups.append(time.perf_counter() - started)
        driver.driver.stop()
    ops["launch_first_page"] = print_row("Launch + first page loaded", startups)

    rss_before = current_rss_mib()
    driver = sb_cdp.Chrome(url, **kwargs)
    try:
        rss_after = current_rss_mib()
        ops["evaluate"] = bench(
            "Evaluate `1 + 1`",
            RUN_COUNTS["evaluate"],
            lambda: driver.evaluate("1 + 1"),
        )
        ops["locator_count"] = bench(
            "Locator count (`#btn`)",
            RUN_COUNTS["locator_count"],
            lambda: len(driver.find_elements("#btn")),
        )
        ops["read_text"] = bench(
            "Read element text (`#para`)",
            RUN_COUNTS["read_text"],
            lambda: driver.get_text("#para"),
        )
        ops["click"] = bench(
            "Click a button (`#btn`)",
            RUN_COUNTS["click"],
            lambda: driver.click("#btn"),
        )
        ops["fill"] = bench(
            "Fill a field (`#field`, 11 chars)",
            RUN_COUNTS["fill"],
            lambda: driver.type("#field", "hello world"),
        )
        with tempfile.TemporaryDirectory() as tmp_dir:
            shot_path = str(Path(tmp_dir) / "shot.png")
            ops["screenshot"] = bench(
                "Viewport screenshot (PNG)",
                RUN_COUNTS["screenshot"],
                lambda: driver.save_screenshot(shot_path),
            )
        ops["goto"] = bench(
            "`goto` a local page",
            RUN_COUNTS["goto"],
            lambda: driver.open(url),
        )
        rss_end = current_rss_mib()
    finally:
        driver.driver.stop()

    print()
    print(
        f"Python driving-process RSS (`sb_cdp`): "
        f"{rss_before:.1f} MiB (before) -> {rss_after:.1f} MiB (1 browser) -> "
        f"{rss_end:.1f} MiB (after ops)\n"
    )
    return {
        "id": "python_sb_cdp",
        "label": "Python `sb_cdp`",
        "language": "python",
        "framework": "seleniumbase",
        "framework_version": version,
        "runtime_version": platform.python_version(),
        "protocol": "cdp",
        "mode": mode,
        "status": "ok",
        "notes": [
            "Default Python sb_cdp click() and open() helpers include built-in settling sleeps."
        ],
        "operations": ops,
        "rss_mib": {
            "before": round(rss_before, 1),
            "one_browser": round(rss_after, 1),
            "after_ops": round(rss_end, 1),
        },
    }


def bench_sb_webdriver(
    url: str, binary: str | None, headed: bool = False
) -> dict[str, Any]:
    mode = "headed" if headed else "headless"
    chromedriver = find_chromedriver_binary()
    if not chromedriver:
        print(f"## Python SeleniumBase - WebDriver (`SB`, {mode})\n")
        print("Skipped: `chromedriver` / `chromium-driver` not found on `PATH`.\n")
        return _skipped_entry(
            "python_sb_webdriver",
            "Python `SB` (WebDriver)",
            "seleniumbase",
            "webdriver",
            "chromedriver not found on PATH",
            mode=mode,
        )

    try:
        import seleniumbase  # type: ignore[import-not-found]
        from seleniumbase import SB  # type: ignore[import-not-found]
    except ImportError as exc:
        print(f"## Python SeleniumBase - WebDriver (`SB`, {mode})\n")
        print(f"Skipped: `seleniumbase` is not installed ({exc}).\n")
        return _skipped_entry(
            "python_sb_webdriver",
            "Python `SB` (WebDriver)",
            "seleniumbase",
            "webdriver",
            str(exc),
            mode=mode,
        )

    version = package_version("seleniumbase", seleniumbase)
    print(f"## Python SeleniumBase - WebDriver (`SB(headless={not headed})`, {mode})\n")
    print("| Operation | Runs | Median | p95 | Fastest |")
    print("| --- | ---: | ---: | ---: | ---: |")

    kwargs: dict[str, object] = {"headless": not headed}
    if binary:
        kwargs["binary_location"] = binary

    ops: dict[str, dict[str, float | int]] = {}
    startups: list[float] = []
    for _ in range(RUN_COUNTS["launch_first_page"]):
        started = time.perf_counter()
        with SB(**kwargs) as sb:
            sb.open(url)
            startups.append(time.perf_counter() - started)
    ops["launch_first_page"] = print_row("Launch + first page loaded", startups)

    rss_before = current_rss_mib()
    with SB(**kwargs) as sb:
        sb.open(url)
        rss_after = current_rss_mib()
        ops["evaluate"] = bench(
            "Evaluate `1 + 1`",
            RUN_COUNTS["evaluate"],
            lambda: sb.execute_script("return 1 + 1"),
        )
        ops["locator_count"] = bench(
            "Locator count (`#btn`)",
            RUN_COUNTS["locator_count"],
            lambda: len(sb.find_elements("#btn")),
        )
        ops["read_text"] = bench(
            "Read element text (`#para`)",
            RUN_COUNTS["read_text"],
            lambda: sb.get_text("#para"),
        )
        ops["click"] = bench(
            "Click a button (`#btn`)",
            RUN_COUNTS["click"],
            lambda: sb.click("#btn"),
        )
        ops["fill"] = bench(
            "Fill a field (`#field`, 11 chars)",
            RUN_COUNTS["fill"],
            lambda: sb.type("#field", "hello world"),
        )
        ops["screenshot"] = bench(
            "Viewport screenshot (PNG)",
            RUN_COUNTS["screenshot"],
            lambda: sb.driver.get_screenshot_as_png(),
        )
        ops["goto"] = bench(
            "`goto` a local page",
            RUN_COUNTS["goto"],
            lambda: sb.open(url),
        )
        rss_end = current_rss_mib()

    print()
    print(
        f"Python driving-process RSS (`SB` WebDriver): "
        f"{rss_before:.1f} MiB (before) -> {rss_after:.1f} MiB (1 browser) -> "
        f"{rss_end:.1f} MiB (after ops)\n"
    )
    return {
        "id": "python_sb_webdriver",
        "label": "Python `SB` (WebDriver)",
        "language": "python",
        "framework": "seleniumbase",
        "framework_version": version,
        "runtime_version": platform.python_version(),
        "protocol": "webdriver",
        "mode": mode,
        "status": "ok",
        "notes": [],
        "operations": ops,
        "rss_mib": {
            "before": round(rss_before, 1),
            "one_browser": round(rss_after, 1),
            "after_ops": round(rss_end, 1),
        },
    }


def bench_playwright_python(
    url: str, binary: str | None, headed: bool = False
) -> dict[str, Any]:
    mode = "headed" if headed else "headless"
    try:
        from playwright.sync_api import sync_playwright  # type: ignore[import-not-found]
    except ImportError as exc:
        print(f"## Python Playwright (`playwright.sync_api`, {mode})\n")
        print(f"Skipped: `playwright` is not installed ({exc}).\n")
        return _skipped_entry(
            "python_playwright",
            "Python Playwright",
            "playwright",
            "playwright",
            str(exc),
            mode=mode,
        )

    version = package_version("playwright")
    print(f"## Python Playwright (`playwright.sync_api`, {mode})\n")
    print("| Operation | Runs | Median | p95 | Fastest |")
    print("| --- | ---: | ---: | ---: | ---: |")

    launch_args: list[str] = []
    if os.environ.get("CI"):
        launch_args.extend(["--no-sandbox", "--disable-dev-shm-usage"])

    launch_kwargs: dict[str, Any] = {"headless": not headed}
    if launch_args:
        launch_kwargs["args"] = launch_args
    if binary:
        launch_kwargs["executable_path"] = binary

    ops: dict[str, dict[str, float | int]] = {}
    with sync_playwright() as p:
        startups: list[float] = []
        for _ in range(RUN_COUNTS["launch_first_page"]):
            started = time.perf_counter()
            browser = p.chromium.launch(**launch_kwargs)
            page = browser.new_page()
            page.goto(url)
            startups.append(time.perf_counter() - started)
            browser.close()
        ops["launch_first_page"] = print_row("Launch + first page loaded", startups)

        rss_before = current_rss_mib()
        browser = p.chromium.launch(**launch_kwargs)
        try:
            page = browser.new_page()
            page.goto(url)
            rss_after = current_rss_mib()

            ops["evaluate"] = bench(
                "Evaluate `1 + 1`",
                RUN_COUNTS["evaluate"],
                lambda: page.evaluate("1 + 1"),
            )
            ops["locator_count"] = bench(
                "Locator count (`#btn`)",
                RUN_COUNTS["locator_count"],
                lambda: page.locator("#btn").count(),
            )
            ops["read_text"] = bench(
                "Read element text (`#para`)",
                RUN_COUNTS["read_text"],
                lambda: page.locator("#para").inner_text(),
            )
            ops["click"] = bench(
                "Click a button (`#btn`)",
                RUN_COUNTS["click"],
                lambda: page.locator("#btn").click(),
            )
            ops["fill"] = bench(
                "Fill a field (`#field`, 11 chars)",
                RUN_COUNTS["fill"],
                lambda: page.locator("#field").fill("hello world"),
            )
            ops["screenshot"] = bench(
                "Viewport screenshot (PNG)",
                RUN_COUNTS["screenshot"],
                lambda: page.screenshot(),
            )
            ops["goto"] = bench(
                "`goto` a local page",
                RUN_COUNTS["goto"],
                lambda: page.goto(url),
            )
            rss_end = current_rss_mib()
        finally:
            browser.close()

    print()
    print(
        f"Python driving-process RSS (`playwright`): "
        f"{rss_before:.1f} MiB (before) -> {rss_after:.1f} MiB (1 browser) -> "
        f"{rss_end:.1f} MiB (after ops)\n"
    )
    return {
        "id": "python_playwright",
        "label": "Python Playwright",
        "language": "python",
        "framework": "playwright",
        "framework_version": version,
        "runtime_version": platform.python_version(),
        "protocol": "playwright",
        "mode": mode,
        "status": "ok",
        "notes": [],
        "operations": ops,
        "rss_mib": {
            "before": round(rss_before, 1),
            "one_browser": round(rss_after, 1),
            "after_ops": round(rss_end, 1),
        },
    }


def _make_raw_selenium_driver(
    binary: str | None,
    chromedriver: str | None,
    headed: bool = False,
) -> Any:
    from selenium import webdriver  # type: ignore[import-not-found]
    from selenium.webdriver.chrome.options import Options  # type: ignore[import-not-found]
    from selenium.webdriver.chrome.service import Service  # type: ignore[import-not-found]

    opts = Options()
    if not headed:
        opts.add_argument("--headless=new")
    if os.environ.get("CI"):
        opts.add_argument("--no-sandbox")
        opts.add_argument("--disable-dev-shm-usage")
    if binary:
        opts.binary_location = binary

    if chromedriver:
        service = Service(executable_path=chromedriver)
        return webdriver.Chrome(service=service, options=opts)
    return webdriver.Chrome(options=opts)


def bench_raw_selenium(
    url: str, binary: str | None, headed: bool = False
) -> dict[str, Any]:
    mode = "headed" if headed else "headless"
    chromedriver = find_chromedriver_binary()
    if not chromedriver:
        print(f"## Python Selenium (raw WebDriver, {mode})\n")
        print("Skipped: `chromedriver` / `chromium-driver` not found on `PATH`.\n")
        return _skipped_entry(
            "python_selenium",
            "Python Selenium",
            "selenium",
            "webdriver",
            "chromedriver not found on PATH",
            mode=mode,
        )

    try:
        import selenium  # type: ignore[import-not-found]
        from selenium.webdriver.common.by import By  # type: ignore[import-not-found]
    except ImportError as exc:
        print(f"## Python Selenium (raw WebDriver, {mode})\n")
        print(f"Skipped: `selenium` is not installed ({exc}).\n")
        return _skipped_entry(
            "python_selenium",
            "Python Selenium",
            "selenium",
            "webdriver",
            str(exc),
            mode=mode,
        )

    version = package_version("selenium", selenium)
    print(f"## Python Selenium (raw WebDriver, {mode})\n")
    print("| Operation | Runs | Median | p95 | Fastest |")
    print("| --- | ---: | ---: | ---: | ---: |")

    ops: dict[str, dict[str, float | int]] = {}
    startups: list[float] = []
    for _ in range(RUN_COUNTS["launch_first_page"]):
        started = time.perf_counter()
        driver = _make_raw_selenium_driver(binary, chromedriver, headed=headed)
        try:
            driver.get(url)
            startups.append(time.perf_counter() - started)
        finally:
            driver.quit()
    ops["launch_first_page"] = print_row("Launch + first page loaded", startups)

    rss_before = current_rss_mib()
    driver = _make_raw_selenium_driver(binary, chromedriver, headed=headed)
    try:
        driver.get(url)
        rss_after = current_rss_mib()

        def fill_field() -> None:
            el = driver.find_element(By.CSS_SELECTOR, "#field")
            el.clear()
            el.send_keys("hello world")

        ops["evaluate"] = bench(
            "Evaluate `1 + 1`",
            RUN_COUNTS["evaluate"],
            lambda: driver.execute_script("return 1 + 1"),
        )
        ops["locator_count"] = bench(
            "Locator count (`#btn`)",
            RUN_COUNTS["locator_count"],
            lambda: len(driver.find_elements(By.CSS_SELECTOR, "#btn")),
        )
        ops["read_text"] = bench(
            "Read element text (`#para`)",
            RUN_COUNTS["read_text"],
            lambda: driver.find_element(By.CSS_SELECTOR, "#para").text,
        )
        ops["click"] = bench(
            "Click a button (`#btn`)",
            RUN_COUNTS["click"],
            lambda: driver.find_element(By.CSS_SELECTOR, "#btn").click(),
        )
        ops["fill"] = bench(
            "Fill a field (`#field`, 11 chars)",
            RUN_COUNTS["fill"],
            fill_field,
        )
        ops["screenshot"] = bench(
            "Viewport screenshot (PNG)",
            RUN_COUNTS["screenshot"],
            lambda: driver.get_screenshot_as_png(),
        )
        ops["goto"] = bench(
            "`goto` a local page",
            RUN_COUNTS["goto"],
            lambda: driver.get(url),
        )
        rss_end = current_rss_mib()
    finally:
        driver.quit()

    print()
    print(
        f"Python driving-process RSS (`selenium`): "
        f"{rss_before:.1f} MiB (before) -> {rss_after:.1f} MiB (1 browser) -> "
        f"{rss_end:.1f} MiB (after ops)\n"
    )
    return {
        "id": "python_selenium",
        "label": "Python Selenium",
        "language": "python",
        "framework": "selenium",
        "framework_version": version,
        "runtime_version": platform.python_version(),
        "protocol": "webdriver",
        "mode": mode,
        "status": "ok",
        "notes": [],
        "operations": ops,
        "rss_mib": {
            "before": round(rss_before, 1),
            "one_browser": round(rss_after, 1),
            "after_ops": round(rss_end, 1),
        },
    }


def _resolve_modes(mode: str | None, headed: bool) -> list[str]:
    if mode is not None:
        return ["headless", "headed"] if mode == "both" else [mode]
    if headed or _env_flag_truthy("SB_BENCH_HEADED"):
        return ["headed"]
    return ["headless"]


app = typer.Typer(
    add_completion=False,
    help="Benchmark Python browser automation frameworks against the shared fixture.",
)


@app.command()
def cli(
    json_out: Annotated[
        Path | None,
        typer.Option(
            "--json-out",
            help="Optional path to write structured JSON benchmark results.",
        ),
    ] = None,
    engines_selected: Annotated[
        list[str] | None,
        typer.Option(
            "--engines",
            help="Subset of Python engines to run (repeatable; default: all four).",
        ),
    ] = None,
    mode: Annotated[
        str | None,
        typer.Option(
            "--mode",
            help="Browser display mode: headless, headed, or both.",
        ),
    ] = None,
    headed: Annotated[
        bool,
        typer.Option(
            "--headed",
            help="Run in headed browser mode (shorthand for --mode headed).",
        ),
    ] = False,
) -> int:
    if mode is not None and headed:
        print("error: --mode and --headed are mutually exclusive", file=sys.stderr)
        return 2
    if mode is not None and mode not in MODE_CHOICES:
        print(
            f"error: invalid --mode {mode!r} (expected {', '.join(MODE_CHOICES)})",
            file=sys.stderr,
        )
        return 2
    selected = list(engines_selected) if engines_selected else list(ENGINE_IDS)
    invalid_engines = [item for item in selected if item not in ENGINE_IDS]
    if invalid_engines:
        print(
            f"error: invalid --engines {', '.join(invalid_engines)} "
            f"(expected {', '.join(ENGINE_IDS)})",
            file=sys.stderr,
        )
        return 2

    modes = _resolve_modes(mode, headed)
    env_mode = modes[0] if len(modes) == 1 else "both"
    binary = find_chrome_binary()

    print("# Python Browser Automation Benchmark\n")
    print(
        f"Python {platform.python_version()}, "
        f"{os.cpu_count() or 0} cores, mode={env_mode}, binary={binary or 'auto'}.\n"
    )

    runners: dict[
        str, tuple[str, str, str, Callable[[str, str | None, bool], dict[str, Any]]]
    ] = {
        "sb_cdp": ("python_sb_cdp", "Python `sb_cdp`", "cdp", bench_pure_cdp),
        "sb_webdriver": (
            "python_sb_webdriver",
            "Python `SB` (WebDriver)",
            "webdriver",
            bench_sb_webdriver,
        ),
        "playwright": (
            "python_playwright",
            "Python Playwright",
            "playwright",
            bench_playwright_python,
        ),
        "selenium": (
            "python_selenium",
            "Python Selenium",
            "webdriver",
            bench_raw_selenium,
        ),
    }

    engines: list[dict[str, Any]] = []
    server, url = serve_fixture()
    try:
        for run_mode in modes:
            run_headed = run_mode == "headed"
            for key in selected:
                engine_id, label, protocol, fn = runners[key]
                framework = "seleniumbase" if key.startswith("sb_") else key
                try:
                    engines.append(fn(url, binary, run_headed))
                except Exception as exc:  # noqa: BLE001
                    print(
                        f"{label} ({run_mode}) benchmark failed: {exc}\n",
                        file=sys.stderr,
                    )
                    engines.append(
                        _failed_entry(
                            engine_id, label, framework, protocol, exc, mode=run_mode
                        )
                    )
    finally:
        server.shutdown()
        server.server_close()

    if json_out is not None:
        json_out.parent.mkdir(parents=True, exist_ok=True)
        payload = {
            "schema_version": 1,
            "environment": {
                "os": sys.platform,
                "arch": platform.machine(),
                "cpu_cores": os.cpu_count() or 0,
                "python_version": platform.python_version(),
                "chrome_binary": binary or "auto",
                "mode": env_mode,
            },
            "engines": engines,
        }
        rendered = json.dumps(payload, indent=2) + "\n"
        with atomic_save(str(json_out), text_mode=False, overwrite=True) as fh:
            fh.write(rendered.encode("utf-8"))

    return 0


def main(argv: list[str] | None = None) -> int:
    cmd = typer.main.get_command(app)
    try:
        result = cmd.main(args=argv, standalone_mode=False)
    except click.exceptions.Exit as exc:
        return int(exc.exit_code)
    except click.ClickException as exc:
        exc.show(file=sys.stderr)
        return int(exc.exit_code)
    except SystemExit as exc:
        return int(exc.code) if isinstance(exc.code, int) else 1
    return int(result) if isinstance(result, int) else 0


if __name__ == "__main__":
    raise SystemExit(main())
