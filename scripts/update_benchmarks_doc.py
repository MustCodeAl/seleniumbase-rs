#!/usr/bin/env python3
# /// script
# requires-python = ">=3.12"
# dependencies = [
#   "boltons>=25.0.0",
#   "click>=8.1.0",
#   "typer>=0.15.0",
# ]
# ///
"""Synchronize bounded benchmark tables across docs/why-rust/benchmarks.mdx and docs/README.mdx.

Reads structured JSON output emitted by the Rust, Python, and JavaScript benchmark
harnesses (typically from ``bench_output/*.json``) and updates bounded MDX comment
blocks:

    {/* bench:START:<id> */}
    ...
    {/* bench:END:<id> */}

without disturbing surrounding human prose or hand-curated hardware notes.

Uses only the Python 3 standard library and works cleanly under ``python3 -I -B``.
"""

from __future__ import annotations

import dataclasses
import difflib
import json
import pathlib
import re
import sys
from typing import Annotated, Any

import click
import typer
from boltons.fileutils import atomic_save

ROOT = pathlib.Path(__file__).resolve().parent.parent
DEFAULT_BENCHMARKS_MDX = ROOT / "docs" / "why-rust" / "benchmarks.mdx"
DEFAULT_README_MDX = ROOT / "docs" / "README.mdx"

MARKER_START_RE = re.compile(r"\{/\*\s*bench:START:([A-Za-z0-9_-]+)\s*\*/\}")
MARKER_END_RE = re.compile(r"\{/\*\s*bench:END:([A-Za-z0-9_-]+)\s*\*/\}")
MARKER_END_TEMPLATE = "{{/* bench:END:{section_id} */}}"
VALID_MODES: tuple[str, ...] = ("headless", "headed")

ENGINE_ORDER: tuple[str, ...] = (
    "rust_sb_cdp",
    "rust_webdriver",
    "rust_playwright",
    "python_sb_cdp",
    "python_sb_webdriver",
    "python_playwright",
    "python_selenium",
    "js_playwright",
    "js_puppeteer",
    "js_selenium",
)

SHORT_COLUMN_LABELS: dict[str, str] = {
    "rust_sb_cdp": "Rust `sb_cdp`",
    "rust_webdriver": "Rust `BaseCase`",
    "rust_playwright": "Rust Playwright",
    "python_sb_cdp": "Python `sb_cdp`",
    "python_sb_webdriver": "Python `SB`",
    "python_playwright": "Python Playwright",
    "python_selenium": "Python Selenium",
    "js_playwright": "JS Playwright",
    "js_puppeteer": "JS Puppeteer",
    "js_selenium": "JS Selenium",
}

COMPARISON_TABS: tuple[tuple[str, str, tuple[str, ...]], ...] = (
    (
        "SeleniumBase vs. Others",
        "Rust `seleniumbase-rs` (`sb_cdp` and `BaseCase`) compared against Puppeteer, Playwright, and Selenium.",
        (
            "rust_sb_cdp",
            "rust_webdriver",
            "js_puppeteer",
            "js_playwright",
            "python_playwright",
            "python_selenium",
        ),
    ),
    (
        "Playwright",
        "Playwright across Rust (`rustwright`), Python, and Node.js (`playwright-core`).",
        (
            "rust_playwright",
            "python_playwright",
            "js_playwright",
        ),
    ),
    (
        "Selenium & WebDriver",
        "W3C WebDriver engines across Rust (`BaseCase`), Python (`SB` and `selenium`), and Node.js (`selenium-webdriver`).",
        (
            "rust_webdriver",
            "python_sb_webdriver",
            "python_selenium",
            "js_selenium",
        ),
    ),
    (
        "Direct CDP",
        "Direct Chrome DevTools Protocol engines across Rust (`sb_cdp`), Python (`sb_cdp`), and Node.js (`puppeteer-core`).",
        (
            "rust_sb_cdp",
            "python_sb_cdp",
            "js_puppeteer",
        ),
    ),
    (
        "SeleniumBase",
        "All four SeleniumBase implementations across Rust and Python (Pure CDP and WebDriver).",
        (
            "rust_sb_cdp",
            "rust_webdriver",
            "python_sb_cdp",
            "python_sb_webdriver",
        ),
    ),
)

CORE_OPERATIONS: tuple[tuple[str, str, int], ...] = (
    ("launch_first_page", "Launch + first page loaded", 5),
    ("evaluate", "Evaluate `1 + 1`", 500),
    ("locator_count", "Locator count (`#btn`)", 500),
    ("read_text", "Read element text (`#para`)", 300),
    ("click", "Click a button (`#btn`)", 300),
    ("fill", "Fill a field (`#field`, 11 chars)", 300),
    ("screenshot", "Viewport screenshot (PNG)", 30),
    ("goto", "`goto` a local page", 50),
)

CDP_DETAIL_OPERATIONS: tuple[tuple[str, str, int], ...] = (
    ("evaluate", "Evaluate `1 + 1`", 500),
    ("locator_count", "Locator count", 500),
    ("read_text", "Read element text", 300),
    ("click", "Click a button", 300),
    ("fill", "Fill a field (11 chars)", 300),
    ("type_keys", "Type key by key (11 chars)", 100),
    ("screenshot", "Viewport screenshot (PNG)", 30),
    ("goto", "`goto` a local page", 50),
    ("wait_visible_delay", "Wait notices newly visible element (extra delay)", 40),
)

README_OPERATIONS: tuple[tuple[str, str], ...] = (
    ("locator_count", "Locator count"),
    ("read_text", "Read element text"),
    ("fill", "Fill a field (11 chars)"),
    ("click", "Click a button"),
)


@dataclasses.dataclass(frozen=True)
class BenchDataset:
    engines: dict[tuple[str, str], dict[str, Any]]
    environments: dict[str, dict[str, Any]]
    source_files: tuple[str, ...]

    def engine(self, engine_id: str, mode: str = "headless") -> dict[str, Any] | None:
        return self.engines.get((engine_id, mode))

    def has_mode(self, mode: str) -> bool:
        return any(entry_mode == mode for _, entry_mode in self.engines)


def format_latency_ms(ms: float, bold: bool = False) -> str:
    text = f"{ms:,.1f} ms" if ms >= 10.0 else f"{ms:.2f} ms"
    return f"**{text}**" if bold else text


def format_rss_mib(mib: float, bold: bool = False) -> str:
    text = f"{mib:.1f} MiB"
    return f"**{text}**" if bold else text


def format_ratio(
    baseline_ms: float | None, candidate_ms: float | None, suffix: str
) -> str:
    if (
        baseline_ms is None
        or candidate_ms is None
        or baseline_ms <= 0
        or candidate_ms <= 0
    ):
        return "n/a"
    ratio = candidate_ms / baseline_ms
    if ratio >= 10.0:
        return f"**{ratio:.0f}x {suffix}**"
    if ratio >= 1.05:
        return f"**{ratio:.1f}x {suffix}**"
    if ratio >= 0.95:
        return "~1.0x"
    inv = 1.0 / ratio
    if inv >= 10.0:
        return f"{inv:.0f}x slower"
    return f"{inv:.1f}x slower"


def _entry_mode(entry: dict[str, Any], path: pathlib.Path) -> str:
    raw_mode = entry.get("mode", "headless")
    if not isinstance(raw_mode, str) or raw_mode not in VALID_MODES:
        raise ValueError(
            f"{path}: invalid engine mode {raw_mode!r} for {entry.get('id')!r} "
            f"(expected one of {', '.join(VALID_MODES)})"
        )
    return raw_mode


def _validate_report_payload(payload: dict[str, Any], path: pathlib.Path) -> None:
    schema_version = payload.get("schema_version")
    if schema_version != 1:
        raise ValueError(
            f"{path}: unsupported schema_version {schema_version!r} (expected 1)"
        )
    engines = payload.get("engines")
    if not isinstance(engines, list):
        raise ValueError(f"{path}: `engines` must be a list")
    for entry in engines:
        if not isinstance(entry, dict) or not isinstance(entry.get("id"), str):
            raise ValueError(
                f"{path}: each engine entry must be a dict with string `id`"
            )
        _entry_mode(entry, path)


def load_bench_dataset(input_dir: pathlib.Path) -> BenchDataset:
    if not input_dir.is_dir():
        raise FileNotFoundError(
            f"Benchmark input directory does not exist: {input_dir}"
        )

    engines: dict[tuple[str, str], dict[str, Any]] = {}
    environments: dict[str, dict[str, Any]] = {}
    source_files: list[str] = []

    for json_path in sorted(input_dir.glob("*.json")):
        raw = json.loads(json_path.read_text(encoding="utf-8"))
        if not isinstance(raw, dict):
            raise ValueError(f"{json_path}: top-level JSON value must be an object")
        _validate_report_payload(raw, json_path)
        source_files.append(json_path.name)
        env = raw.get("environment")
        if isinstance(env, dict):
            environments[json_path.stem] = env
        for entry in raw["engines"]:
            engine_id = entry["id"]
            mode = _entry_mode(entry, json_path)
            key = (engine_id, mode)
            if key in engines:
                raise ValueError(
                    f"Duplicate engine id {engine_id!r} (mode={mode!r}) found in {json_path.name}"
                )
            engines[key] = entry

    return BenchDataset(
        engines=engines,
        environments=environments,
        source_files=tuple(source_files),
    )


def _engine_metric(
    engine: dict[str, Any] | None, op_key: str, field: str = "median_ms"
) -> float | None:
    if not engine or engine.get("status") != "ok":
        return None
    ops = engine.get("operations")
    if not isinstance(ops, dict):
        return None
    op = ops.get(op_key)
    if not isinstance(op, dict):
        return None
    value = op.get(field)
    if isinstance(value, (int, float)):
        return float(value)
    return None


def _engine_rss(
    engine: dict[str, Any] | None, key: str = "one_browser"
) -> float | None:
    if not engine or engine.get("status") != "ok":
        return None
    rss = engine.get("rss_mib")
    if not isinstance(rss, dict):
        return None
    value = rss.get(key)
    if isinstance(value, (int, float)):
        return float(value)
    return None


def _ordered_engines(
    dataset: BenchDataset,
    candidate_ids: tuple[str, ...],
    mode: str = "headless",
) -> list[dict[str, Any]]:
    ordered: list[dict[str, Any]] = []
    for engine_id in candidate_ids:
        entry = dataset.engine(engine_id, mode)
        if entry is not None and entry.get("status") == "ok":
            ordered.append(entry)
    return ordered


def _escape_cell(text: str) -> str:
    return text.replace("|", "\\|").strip()


def _column_label(engine: dict[str, Any]) -> str:
    label = str(engine.get("label") or engine["id"])
    return _escape_cell(label)


def _best_row_value(values: list[float | None]) -> float | None:
    present = [v for v in values if v is not None]
    if not present:
        return None
    return min(present)


def render_rust_vs_python_section(dataset: BenchDataset, mode: str = "headless") -> str:
    rust_cdp = dataset.engine("rust_sb_cdp", mode)
    py_cdp = dataset.engine("python_sb_cdp", mode)
    py_wd = dataset.engine("python_sb_webdriver", mode)
    if not (rust_cdp and rust_cdp.get("status") == "ok"):
        raise ValueError(
            f"Missing ok `rust_sb_cdp` ({mode}) benchmark result for rust-vs-python section"
        )

    lines = [
        "| Operation | Runs | Rust `sb_cdp` | Python `sb_cdp` | Python `SB` (WebDriver) | vs. Python `sb_cdp` | vs. Python `SB` |",
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]

    for op_key, label, default_runs in CORE_OPERATIONS:
        runs = int(
            rust_cdp.get("operations", {}).get(op_key, {}).get("runs", default_runs)
        )
        rust_ms = _engine_metric(rust_cdp, op_key)
        py_cdp_ms = _engine_metric(py_cdp, op_key)
        py_wd_ms = _engine_metric(py_wd, op_key)
        rust_cell = (
            format_latency_ms(rust_ms, bold=True) if rust_ms is not None else "n/a"
        )
        py_cdp_cell = format_latency_ms(py_cdp_ms) if py_cdp_ms is not None else "n/a"
        py_wd_cell = format_latency_ms(py_wd_ms) if py_wd_ms is not None else "n/a"
        vs_cdp = format_ratio(rust_ms, py_cdp_ms, "faster")
        vs_wd = format_ratio(rust_ms, py_wd_ms, "faster")
        lines.append(
            f"| {label} | {runs} | {rust_cell} | {py_cdp_cell} | {py_wd_cell} | {vs_cdp} | {vs_wd} |"
        )

    rust_rss = _engine_rss(rust_cdp)
    py_cdp_rss = _engine_rss(py_cdp)
    py_wd_rss = _engine_rss(py_wd)
    lines.append(
        "| Driving-process RSS (1 browser) | 1 | "
        f"{format_rss_mib(rust_rss, bold=True) if rust_rss is not None else 'n/a'} | "
        f"{format_rss_mib(py_cdp_rss) if py_cdp_rss is not None else 'n/a'} | "
        f"{format_rss_mib(py_wd_rss) if py_wd_rss is not None else 'n/a'} | "
        f"{format_ratio(rust_rss, py_cdp_rss, 'less RAM')} | "
        f"{format_ratio(rust_rss, py_wd_rss, 'less RAM')} |"
    )
    return "\n".join(lines)


def _short_column_label(engine: dict[str, Any]) -> str:
    engine_id = str(engine["id"])
    if engine_id in SHORT_COLUMN_LABELS:
        return SHORT_COLUMN_LABELS[engine_id]
    return _column_label(engine)


def _format_engine_versions(engines: list[dict[str, Any]]) -> str:
    seen: list[str] = []
    for engine in engines:
        framework = str(engine.get("framework") or "").strip()
        version = str(engine.get("framework_version") or "").strip()
        if not framework:
            continue
        token = (
            f"`{framework} {version}`"
            if version and version not in {"unknown", "unavailable"}
            else f"`{framework}`"
        )
        if token not in seen:
            seen.append(token)
    return ", ".join(seen)


def _render_comparison_tab(
    title: str,
    summary: str,
    engines: list[dict[str, Any]],
    tab_notes: list[str],
) -> list[str]:
    include_runs = len(engines) <= 4
    version_list = _format_engine_versions(engines)
    caption = summary
    if version_list:
        caption = f"{summary} Versions: {version_list}. Fastest per row is bold."
    else:
        caption = f"{summary} Fastest per row is bold."

    if include_runs:
        headers = ["Operation", "Runs", *(_short_column_label(e) for e in engines)]
        aligns = ["---", "---:", *("---:" for _ in engines)]
    else:
        headers = ["Operation", *(_short_column_label(e) for e in engines)]
        aligns = ["---", *("---:" for _ in engines)]

    lines = [
        f'<Tab title="{title}">',
        "",
        caption,
        "",
        "| " + " | ".join(headers) + " |",
        "| " + " | ".join(aligns) + " |",
    ]

    for op_key, label, default_runs in CORE_OPERATIONS:
        values = [_engine_metric(e, op_key) for e in engines]
        best = _best_row_value(values)
        runs = default_runs
        for e in engines:
            op = e.get("operations", {}).get(op_key)
            if isinstance(op, dict) and "runs" in op:
                runs = int(op["runs"])
                break
        cells = [label, str(runs)] if include_runs else [label]
        for value in values:
            if value is None:
                cells.append("n/a")
            else:
                is_best = best is not None and abs(value - best) < 1e-9
                cells.append(format_latency_ms(value, bold=is_best))
        lines.append("| " + " | ".join(cells) + " |")

    rss_values = [_engine_rss(e) for e in engines]
    best_rss = _best_row_value(rss_values)
    rss_cells = (
        ["Driving-process RSS (1 browser)", "1"]
        if include_runs
        else ["Driving-process RSS (1 browser)"]
    )
    for value in rss_values:
        if value is None:
            rss_cells.append("n/a")
        else:
            is_best = best_rss is not None and abs(value - best_rss) < 1e-9
            rss_cells.append(format_rss_mib(value, bold=is_best))
    lines.append("| " + " | ".join(rss_cells) + " |")

    if tab_notes:
        lines.append("")
        lines.extend(tab_notes)

    lines.extend(["", "</Tab>"])
    return lines


def _notes_for_engine_ids(
    dataset: BenchDataset,
    engine_ids: tuple[str, ...],
    mode: str,
) -> list[str]:
    notes: list[str] = []
    for engine_id in engine_ids:
        entry = dataset.engine(engine_id, mode)
        if entry is None:
            continue
        if entry.get("status") == "ok":
            for note in entry.get("notes", []):
                if isinstance(note, str) and note.strip():
                    notes.append(f"- **{_column_label(entry)}:** {note.strip()}")
        else:
            reason = str(
                entry.get("skip_reason") or entry.get("status") or "unavailable"
            )
            notes.append(
                f"- **{_column_label(entry)}:** {entry.get('status')} ({reason})"
            )
    return notes


def render_multi_engine_matrix_section(
    dataset: BenchDataset, mode: str = "headless"
) -> str:
    all_engines = _ordered_engines(dataset, ENGINE_ORDER, mode=mode)
    if not all_engines:
        raise ValueError(
            f"No successful {mode} engine results found to render multi-engine-matrix"
        )

    tabs_to_render: list[tuple[str, str, list[dict[str, Any]], list[str]]] = []
    covered_ids: set[str] = set()
    for title, summary, candidate_ids in COMPARISON_TABS:
        tab_engines = _ordered_engines(dataset, candidate_ids, mode=mode)
        if len(tab_engines) < 2:
            continue
        tab_notes = _notes_for_engine_ids(dataset, candidate_ids, mode)
        tabs_to_render.append((title, summary, tab_engines, tab_notes))
        covered_ids.update(candidate_ids)

    if not tabs_to_render:
        fallback_notes = _notes_for_engine_ids(dataset, ENGINE_ORDER, mode)
        tabs_to_render.append(
            (
                "All engines",
                "Measured median latency across all engines in this run.",
                all_engines,
                fallback_notes,
            )
        )
    else:
        uncovered = tuple(eid for eid in ENGINE_ORDER if eid not in covered_ids)
        extra_notes = _notes_for_engine_ids(dataset, uncovered, mode)
        if extra_notes:
            tabs_to_render[0][3].extend(extra_notes)

    lines = ["<Tabs>", ""]
    for idx, (title, summary, tab_engines, tab_notes) in enumerate(tabs_to_render):
        if idx > 0:
            lines.append("")
        lines.extend(_render_comparison_tab(title, summary, tab_engines, tab_notes))
    lines.extend(["", "</Tabs>"])
    return "\n".join(lines)


def render_rust_cdp_linux_section(
    dataset: BenchDataset,
    mode: str = "headless",
    *,
    browser_label: str = "Chromium",
) -> str:
    rust_cdp = dataset.engine("rust_sb_cdp", mode)
    if not (rust_cdp and rust_cdp.get("status") == "ok"):
        raise ValueError(
            f"Missing ok `rust_sb_cdp` ({mode}) entry for rust-cdp section"
        )

    lines = [
        "### One tab, one command at a time",
        "",
        "Median is the 50th percentile, p95 is the 95th percentile, and Fastest is the minimum across runs.",
        "",
        "| Operation | Runs | Median | p95 | Fastest |",
        "| --- | ---: | ---: | ---: | ---: |",
    ]
    ops = rust_cdp.get("operations", {})
    for op_key, label, default_runs in CDP_DETAIL_OPERATIONS:
        op = ops.get(op_key)
        if not isinstance(op, dict):
            continue
        runs = int(op.get("runs", default_runs))
        med = format_latency_ms(float(op["median_ms"]))
        p95 = format_latency_ms(float(op["p95_ms"]))
        fastest = format_latency_ms(float(op["min_ms"]))
        lines.append(f"| {label} | {runs} | {med} | {p95} | {fastest} |")

    lines.extend(
        [
            "",
            "### Start-up and driving-process memory",
            "",
            "| Step | Runs | Median | p95 | Fastest |",
            "| --- | ---: | ---: | ---: | ---: |",
        ]
    )
    for op_key, label in (
        ("launch_browser", f"Launch {browser_label} to a DevTools connection"),
        ("first_page", "First page attached and loaded"),
    ):
        op = ops.get(op_key)
        if isinstance(op, dict):
            lines.append(
                f"| {label} | {int(op.get('runs', 5))} | "
                f"{format_latency_ms(float(op['median_ms']))} | "
                f"{format_latency_ms(float(op['p95_ms']))} | "
                f"{format_latency_ms(float(op['min_ms']))} |"
            )

    by_browsers = rust_cdp.get("rss_mib", {}).get("by_browsers", {})
    if isinstance(by_browsers, dict) and by_browsers:
        lines.extend(
            [
                "",
                f"Resident memory (RSS) of the Rust driving process alone (excluding {browser_label} processes):",
                "",
                f"| {browser_label} processes driven | Resident memory (RSS) |",
                "| ---: | ---: |",
            ]
        )
        for count in sorted(by_browsers, key=lambda key: int(key)):
            lines.append(f"| {count} | {float(by_browsers[count]):.1f} MiB |")

    concurrent = rust_cdp.get("concurrent_tabs", [])
    if isinstance(concurrent, list) and concurrent:
        lines.extend(
            [
                "",
                f"### Concurrent tabs in one {browser_label}",
                "",
                f"Each tab clicks a button 150 times concurrently inside one {browser_label} instance:",
                "",
                "| Tabs | Total clicks | Wall time | Clicks / second |",
                "| ---: | ---: | ---: | ---: |",
            ]
        )
        for row in concurrent:
            tabs = int(row["tabs"])
            clicks = int(row["clicks"])
            wall_ms = float(row["wall_ms"])
            cps = float(row["clicks_per_sec"])
            lines.append(
                f"| {tabs} | {clicks:,} | {format_latency_ms(wall_ms)} | {cps:,.0f} |"
            )

    return "\n".join(lines)


def render_rust_cdp_desktop_section(
    dataset: BenchDataset, mode: str = "headless"
) -> str:
    return render_rust_cdp_linux_section(dataset, mode=mode, browser_label="Chrome")


def render_readme_summary_section(dataset: BenchDataset, mode: str = "headless") -> str:
    rust_cdp = dataset.engine("rust_sb_cdp", mode)
    py_wd = dataset.engine("python_sb_webdriver", mode)
    if not (rust_cdp and rust_cdp.get("status") == "ok"):
        raise ValueError(
            f"Missing ok `rust_sb_cdp` ({mode}) entry for readme-summary section"
        )

    py_ver = str(py_wd.get("framework_version", "latest")) if py_wd else "latest"
    lines = [
        f"| Operation | Rust `sb_cdp` | Python `SB` ({py_ver}) | Comparison |",
        "| --- | ---: | ---: | ---: |",
    ]
    for op_key, label in README_OPERATIONS:
        rust_ms = _engine_metric(rust_cdp, op_key)
        py_ms = _engine_metric(py_wd, op_key)
        rust_cell = (
            format_latency_ms(rust_ms, bold=True) if rust_ms is not None else "n/a"
        )
        py_cell = format_latency_ms(py_ms) if py_ms is not None else "n/a"
        ratio_cell = format_ratio(rust_ms, py_ms, "faster")
        lines.append(f"| {label} | {rust_cell} | {py_cell} | {ratio_cell} |")

    rust_rss = _engine_rss(rust_cdp)
    py_rss = _engine_rss(py_wd)
    lines.append(
        "| Driving-process RAM (1 browser) | "
        f"{format_rss_mib(rust_rss, bold=True) if rust_rss is not None else 'n/a'} | "
        f"{format_rss_mib(py_rss) if py_rss is not None else 'n/a'} | "
        f"{format_ratio(rust_rss, py_rss, 'less RAM')} |"
    )
    return "\n".join(lines)


def render_headed_comparison_section(dataset: BenchDataset) -> str:
    return render_multi_engine_matrix_section(dataset, mode="headed")


def render_headed_rust_vs_python_section(dataset: BenchDataset) -> str:
    return render_rust_vs_python_section(dataset, mode="headed")


def render_headed_rust_cdp_linux_section(dataset: BenchDataset) -> str:
    return render_rust_cdp_linux_section(dataset, mode="headed")


SECTION_SPECS = {
    "rust-vs-python": ("headless", render_rust_vs_python_section),
    "multi-engine-matrix": ("headless", render_multi_engine_matrix_section),
    "rust-cdp-linux": ("headless", render_rust_cdp_linux_section),
    "rust-cdp-desktop": ("headless", render_rust_cdp_desktop_section),
    "readme-summary": ("headless", render_readme_summary_section),
    "headed_comparison": ("headed", render_headed_comparison_section),
    "headed_rust_vs_python": ("headed", render_headed_rust_vs_python_section),
    "headed_rust_cdp_linux": ("headed", render_headed_rust_cdp_linux_section),
}

SECTION_RENDERERS = {
    section_id: renderer for section_id, (_, renderer) in SECTION_SPECS.items()
}


def validate_mdx_markers(text: str, file_label: str = "document.mdx") -> list[str]:
    """Validate balanced `{/* bench:START:<id> */}` ... `{/* bench:END:<id> */}` markers."""
    lines = text.splitlines()
    found_ids: list[str] = []
    seen_ids: set[str] = set()
    open_section: tuple[str, int] | None = None

    for line_no, line in enumerate(lines, start=1):
        start_match = MARKER_START_RE.search(line)
        end_match = MARKER_END_RE.search(line)
        if start_match and end_match:
            raise ValueError(
                f"{file_label}:{line_no}: bench START and END markers must be on separate lines"
            )
        if start_match:
            section_id = start_match.group(1)
            if open_section is not None:
                prev_id, prev_line = open_section
                raise ValueError(
                    f"{file_label}:{line_no}: nested bench marker `{section_id}` "
                    f"inside unclosed `{prev_id}` (opened at line {prev_line})"
                )
            if section_id not in SECTION_SPECS:
                raise ValueError(
                    f"{file_label}:{line_no}: unknown bench section `{section_id}`"
                )
            if section_id in seen_ids:
                raise ValueError(
                    f"{file_label}:{line_no}: duplicate bench section `{section_id}`"
                )
            seen_ids.add(section_id)
            open_section = (section_id, line_no)
        elif end_match:
            section_id = end_match.group(1)
            if open_section is None:
                raise ValueError(
                    f"{file_label}:{line_no}: stray bench END marker `{section_id}` "
                    "without matching START"
                )
            prev_id, prev_line = open_section
            if section_id != prev_id:
                raise ValueError(
                    f"{file_label}:{line_no}: mismatched bench END marker `{section_id}` "
                    f"(expected `{prev_id}` opened at line {prev_line})"
                )
            found_ids.append(section_id)
            open_section = None

    if open_section is not None:
        prev_id, prev_line = open_section
        end_marker = MARKER_END_TEMPLATE.format(section_id=prev_id)
        raise ValueError(
            f"{file_label}:{prev_line}: unclosed bench marker `{prev_id}` "
            f"(expected `{end_marker}`)"
        )

    return found_ids


def validate_files(targets: list[pathlib.Path]) -> tuple[int, list[str]]:
    errors: list[str] = []
    for path in targets:
        if not path.is_file():
            errors.append(f"{path}: target file does not exist")
            continue
        text = path.read_text(encoding="utf-8")
        try:
            section_ids = validate_mdx_markers(text, file_label=str(path))
        except ValueError as exc:
            errors.append(str(exc))
            continue
        if not section_ids:
            errors.append(f"{path}: no bounded bench:START/bench:END markers found")
    return (1 if errors else 0), errors


def update_mdx_markers(
    text: str,
    dataset: BenchDataset,
    file_label: str = "document.mdx",
    *,
    only_sections: set[str] | None = None,
) -> tuple[str, list[str]]:
    """Replace content inside `{/* bench:START:<id> */}` ... `{/* bench:END:<id> */}` blocks."""
    validate_mdx_markers(text, file_label=file_label)
    lines = text.splitlines(keepends=True)
    out: list[str] = []
    updated_ids: list[str] = []
    index = 0

    while index < len(lines):
        line = lines[index]
        match = MARKER_START_RE.search(line)
        if not match:
            out.append(line)
            index += 1
            continue

        section_id = match.group(1)
        end_marker = MARKER_END_TEMPLATE.format(section_id=section_id)
        end_index = None
        for probe in range(index + 1, len(lines)):
            if end_marker in lines[probe]:
                end_index = probe
                break
        if end_index is None:
            raise ValueError(
                f"{file_label}:{index + 1}: unclosed bench marker `{section_id}` "
                f"(expected `{end_marker}`)"
            )

        if only_sections is not None and section_id not in only_sections:
            out.extend(lines[index : end_index + 1])
            index = end_index + 1
            continue

        section_mode, renderer = SECTION_SPECS[section_id]
        if not dataset.has_mode(section_mode):
            out.extend(lines[index : end_index + 1])
            index = end_index + 1
            continue

        rendered = renderer(dataset).strip()
        out.append(line)
        out.append("\n")
        if rendered:
            out.append(rendered + "\n")
        out.append("\n")
        out.append(lines[end_index])
        updated_ids.append(section_id)
        index = end_index + 1

    return "".join(out), updated_ids


def sync_files(
    input_dir: pathlib.Path,
    targets: list[pathlib.Path],
    write: bool,
    *,
    only_sections: set[str] | None = None,
) -> tuple[int, list[str]]:
    dataset = load_bench_dataset(input_dir)
    diffs: list[str] = []

    for path in targets:
        original = path.read_text(encoding="utf-8")
        updated, section_ids = update_mdx_markers(
            original,
            dataset,
            file_label=str(path),
            only_sections=only_sections,
        )
        if not section_ids:
            continue
        if original != updated:
            diff = "".join(
                difflib.unified_diff(
                    original.splitlines(keepends=True),
                    updated.splitlines(keepends=True),
                    fromfile=f"a/{path}",
                    tofile=f"b/{path}",
                )
            )
            diffs.append(diff)
            if write:
                path.parent.mkdir(parents=True, exist_ok=True)
                with atomic_save(str(path), text_mode=False, overwrite=True) as fh:
                    fh.write(updated.encode("utf-8"))

    if not write and diffs:
        return 1, diffs
    return 0, diffs


app = typer.Typer(
    add_completion=False,
    help="Update Markdown benchmark tables from JSON harness outputs.",
)


@app.command()
def cli(
    input_dir: Annotated[
        pathlib.Path | None,
        typer.Option(
            "--input-dir",
            help=(
                "Directory containing *.json files emitted by the benchmark harnesses. "
                "Required for --write; omit with --check to validate MDX markers only."
            ),
        ),
    ] = None,
    targets: Annotated[
        list[pathlib.Path] | None,
        typer.Option(
            "--target",
            help=(
                "MDX file(s) to update "
                "(default: docs/why-rust/benchmarks.mdx and docs/README.mdx)."
            ),
        ),
    ] = None,
    sections: Annotated[
        list[str] | None,
        typer.Option(
            "--section",
            help="Limit updates to specific bounded bench section IDs (repeatable).",
        ),
    ] = None,
    write: Annotated[
        bool,
        typer.Option(
            "--write", help="Write updated tables into target files (default)."
        ),
    ] = False,
    check: Annotated[
        bool,
        typer.Option(
            "--check",
            help=(
                "Exit non-zero if any target would change (with --input-dir) or if any "
                "bounded bench:START/bench:END markers are malformed."
            ),
        ),
    ] = False,
) -> int:
    if write and check:
        print("error: --write and --check are mutually exclusive", file=sys.stderr)
        return 2
    if input_dir is None and not check:
        print(
            "error: --input-dir is required unless running marker-only --check",
            file=sys.stderr,
        )
        return 2
    if sections:
        invalid = [s for s in sections if s not in SECTION_SPECS]
        if invalid:
            valid = ", ".join(sorted(SECTION_SPECS))
            print(
                f"error: invalid --section value(s) {', '.join(invalid)} (valid: {valid})",
                file=sys.stderr,
            )
            return 2

    resolved_targets = targets or [DEFAULT_BENCHMARKS_MDX, DEFAULT_README_MDX]
    if input_dir is None:
        exit_code, errors = validate_files(resolved_targets)
        for error in errors:
            sys.stderr.write(f"error: {error}\n")
        return exit_code
    only_sections = set(sections) if sections else None
    exit_code, diffs = sync_files(
        input_dir=input_dir,
        targets=resolved_targets,
        write=not check,
        only_sections=only_sections,
    )
    for diff in diffs:
        sys.stdout.write(diff)
    return exit_code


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
