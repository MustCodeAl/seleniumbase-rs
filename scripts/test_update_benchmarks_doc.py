#!/usr/bin/env python3
"""Unit tests for scripts/update_benchmarks_doc.py."""

from __future__ import annotations

import json
import pathlib
import sys
import tempfile
import unittest
from collections.abc import Mapping

SCRIPTS_DIR = pathlib.Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import update_benchmarks_doc as ubd  # noqa: E402


def _write_json(
    directory: pathlib.Path, name: str, payload: Mapping[str, object]
) -> None:
    directory.mkdir(parents=True, exist_ok=True)
    (directory / name).write_text(json.dumps(payload, indent=2), encoding="utf-8")


def _engine(
    engine_id: str,
    label: str,
    language: str,
    framework: str,
    framework_version: str,
    protocol: str,
    scale: float,
    rss_mib: float,
    *,
    mode: str = "headless",
    include_cdp_extras: bool = False,
    notes: list[str] | None = None,
) -> dict[str, object]:
    ops: dict[str, object] = {
        "launch_first_page": {
            "runs": 5,
            "median_ms": 400.0 * scale,
            "p95_ms": 500.0 * scale,
            "min_ms": 380.0 * scale,
        },
        "evaluate": {
            "runs": 500,
            "median_ms": 0.5 * scale,
            "p95_ms": 1.2 * scale,
            "min_ms": 0.3 * scale,
        },
        "locator_count": {
            "runs": 500,
            "median_ms": 0.4 * scale,
            "p95_ms": 0.9 * scale,
            "min_ms": 0.25 * scale,
        },
        "read_text": {
            "runs": 300,
            "median_ms": 0.6 * scale,
            "p95_ms": 0.9 * scale,
            "min_ms": 0.45 * scale,
        },
        "click": {
            "runs": 300,
            "median_ms": 2.0 * scale,
            "p95_ms": 3.0 * scale,
            "min_ms": 1.8 * scale,
        },
        "fill": {
            "runs": 300,
            "median_ms": 2.2 * scale,
            "p95_ms": 3.1 * scale,
            "min_ms": 1.9 * scale,
        },
        "screenshot": {
            "runs": 30,
            "median_ms": 34.0 * scale,
            "p95_ms": 48.0 * scale,
            "min_ms": 31.0 * scale,
        },
        "goto": {
            "runs": 50,
            "median_ms": 28.0 * scale,
            "p95_ms": 33.0 * scale,
            "min_ms": 25.0 * scale,
        },
    }
    if include_cdp_extras:
        ops["launch_browser"] = {
            "runs": 5,
            "median_ms": 340.0,
            "p95_ms": 420.0,
            "min_ms": 320.0,
        }
        ops["first_page"] = {
            "runs": 5,
            "median_ms": 60.0,
            "p95_ms": 80.0,
            "min_ms": 50.0,
        }
        ops["type_keys"] = {
            "runs": 100,
            "median_ms": 120.0,
            "p95_ms": 125.0,
            "min_ms": 118.0,
        }
        ops["wait_visible_delay"] = {
            "runs": 40,
            "median_ms": 4.8,
            "p95_ms": 5.6,
            "min_ms": 3.8,
        }

    entry: dict[str, object] = {
        "id": engine_id,
        "label": label,
        "language": language,
        "framework": framework,
        "framework_version": framework_version,
        "runtime_version": "1.100.1",
        "protocol": protocol,
        "mode": mode,
        "status": "ok",
        "notes": notes or [],
        "operations": ops,
        "rss_mib": {
            "before": round(rss_mib - 0.5, 1),
            "one_browser": rss_mib,
            "after_ops": round(rss_mib + 0.5, 1),
        },
    }
    if include_cdp_extras:
        entry["rss_mib"] = {
            "before": 7.5,
            "one_browser": rss_mib,
            "after_ops": 8.2,
            "by_browsers": {"0": 7.5, "1": rss_mib, "4": 8.7, "8": 9.8},
        }
        entry["concurrent_tabs"] = [
            {"tabs": 1, "clicks": 150, "wall_ms": 740.0, "clicks_per_sec": 203.0},
            {"tabs": 4, "clicks": 600, "wall_ms": 1140.0, "clicks_per_sec": 526.0},
        ]
    return entry


class UpdateBenchmarksDocTests(unittest.TestCase):
    def _build_sample_dir(self, tmp: pathlib.Path) -> pathlib.Path:
        bench_dir = tmp / "bench_output"
        _write_json(
            bench_dir,
            "rust_cdp.json",
            {
                "schema_version": 1,
                "environment": {"os": "linux", "arch": "x86_64", "cpu_cores": 2},
                "engines": [
                    _engine(
                        "rust_sb_cdp",
                        "Rust `sb_cdp`",
                        "rust",
                        "seleniumbase-rs",
                        "0.17.0",
                        "cdp",
                        1.0,
                        7.9,
                        include_cdp_extras=True,
                    )
                ],
            },
        )
        _write_json(
            bench_dir,
            "rust_webdriver.json",
            {
                "schema_version": 1,
                "environment": {"os": "linux", "arch": "x86_64", "cpu_cores": 2},
                "engines": [
                    _engine(
                        "rust_webdriver",
                        "Rust `BaseCase` (WebDriver)",
                        "rust",
                        "seleniumbase-rs",
                        "0.17.0",
                        "webdriver",
                        10.0,
                        14.2,
                    )
                ],
            },
        )
        _write_json(
            bench_dir,
            "rust_playwright.json",
            {
                "schema_version": 1,
                "environment": {"os": "linux", "arch": "x86_64", "cpu_cores": 2},
                "engines": [
                    _engine(
                        "rust_playwright",
                        "Rust Playwright (`rustwright`)",
                        "rust",
                        "seleniumbase-rs-playwright",
                        "0.17.0",
                        "cdp",
                        2.5,
                        16.4,
                        notes=["Playwright bridge via CDP."],
                    )
                ],
            },
        )
        _write_json(
            bench_dir,
            "python_frameworks.json",
            {
                "schema_version": 1,
                "environment": {"python_version": "3.14.0", "cpu_cores": 2},
                "engines": [
                    _engine(
                        "python_sb_cdp",
                        "Python `sb_cdp`",
                        "python",
                        "seleniumbase",
                        "4.60.2",
                        "cdp",
                        15.0,
                        58.2,
                    ),
                    _engine(
                        "python_sb_webdriver",
                        "Python `SB` (WebDriver)",
                        "python",
                        "seleniumbase",
                        "4.60.2",
                        "webdriver",
                        30.0,
                        62.5,
                    ),
                    {
                        "id": "python_selenium",
                        "label": "Python Selenium",
                        "language": "python",
                        "framework": "selenium",
                        "framework_version": "unavailable",
                        "runtime_version": "3.14.0",
                        "protocol": "webdriver",
                        "status": "skipped",
                        "skip_reason": "chromedriver missing",
                        "notes": [],
                        "operations": {},
                        "rss_mib": {},
                    },
                ],
            },
        )
        _write_json(
            bench_dir,
            "js_frameworks.json",
            {
                "schema_version": 1,
                "environment": {"node_version": "24.0.0", "cpu_cores": 2},
                "engines": [
                    _engine(
                        "js_playwright",
                        "JS Playwright",
                        "javascript",
                        "playwright-core",
                        "1.51.0",
                        "playwright",
                        3.5,
                        88.4,
                    )
                ],
            },
        )
        return bench_dir

    def test_renders_all_marker_sections_and_supports_check_mode(self) -> None:
        with tempfile.TemporaryDirectory() as raw_tmp:
            tmp = pathlib.Path(raw_tmp)
            bench_dir = self._build_sample_dir(tmp)
            benchmarks_mdx = tmp / "benchmarks.mdx"
            readme_mdx = tmp / "README.mdx"

            benchmarks_mdx.write_text(
                "# Benchmarks\n\n"
                "{/* bench:START:rust-vs-python */}\nold table\n{/* bench:END:rust-vs-python */}\n\n"
                "{/* bench:START:multi-engine-matrix */}\nplaceholder\n{/* bench:END:multi-engine-matrix */}\n\n"
                "{/* bench:START:rust-cdp-linux */}\nold cdp\n{/* bench:END:rust-cdp-linux */}\n",
                encoding="utf-8",
            )
            readme_mdx.write_text(
                "# Intro\n\n"
                "{/* bench:START:readme-summary */}\nold summary\n{/* bench:END:readme-summary */}\n",
                encoding="utf-8",
            )

            drift_code, diffs = ubd.sync_files(
                bench_dir, [benchmarks_mdx, readme_mdx], write=False
            )
            self.assertEqual(drift_code, 1)
            self.assertEqual(len(diffs), 2)

            write_code, _ = ubd.sync_files(
                bench_dir, [benchmarks_mdx, readme_mdx], write=True
            )
            self.assertEqual(write_code, 0)

            clean_code, clean_diffs = ubd.sync_files(
                bench_dir, [benchmarks_mdx, readme_mdx], write=False
            )
            self.assertEqual(clean_code, 0)
            self.assertEqual(clean_diffs, [])

            rendered_bench = benchmarks_mdx.read_text(encoding="utf-8")
            self.assertIn("<Tabs>", rendered_bench)
            self.assertIn('<Tab title="SeleniumBase vs. Others">', rendered_bench)
            self.assertIn('<Tab title="Playwright">', rendered_bench)
            self.assertIn('<Tab title="Selenium & WebDriver">', rendered_bench)
            self.assertIn('<Tab title="Direct CDP">', rendered_bench)
            self.assertIn('<Tab title="SeleniumBase">', rendered_bench)
            self.assertIn("Rust `BaseCase`", rendered_bench)
            self.assertIn("Rust Playwright", rendered_bench)
            self.assertIn("JS Playwright", rendered_bench)
            self.assertIn("Playwright bridge via CDP.", rendered_bench)
            self.assertIn(
                "Python Selenium:** skipped (chromedriver missing)", rendered_bench
            )
            self.assertNotIn("—", rendered_bench)
            self.assertIn(
                "Resident memory (RSS) of the Rust driving process alone",
                rendered_bench,
            )
            self.assertIn("Concurrent tabs in one Chromium", rendered_bench)

            rendered_readme = readme_mdx.read_text(encoding="utf-8")
            self.assertIn("Python `SB` (4.60.2)", rendered_readme)
            self.assertIn("**0.40 ms**", rendered_readme)
            self.assertIn("**7.9 MiB**", rendered_readme)

    def test_preserves_surrounding_prose_and_rejects_unclosed_marker(self) -> None:
        with tempfile.TemporaryDirectory() as raw_tmp:
            tmp = pathlib.Path(raw_tmp)
            bench_dir = self._build_sample_dir(tmp)
            dataset = ubd.load_bench_dataset(bench_dir)

            source = (
                "Before prose.\n\n"
                "{/* bench:START:readme-summary */}\n"
                "stale\n"
                "{/* bench:END:readme-summary */}\n\n"
                "After prose.\n"
            )
            updated, ids = ubd.update_mdx_markers(source, dataset)
            self.assertEqual(ids, ["readme-summary"])
            self.assertTrue(updated.startswith("Before prose.\n\n"))
            self.assertTrue(updated.endswith("After prose.\n"))
            self.assertNotIn("stale", updated)

            with self.assertRaises(ValueError):
                ubd.update_mdx_markers(
                    "{/* bench:START:readme-summary */}\nmissing end\n", dataset
                )

    def test_rejects_unknown_schema_version_or_duplicate_engine(self) -> None:
        with tempfile.TemporaryDirectory() as raw_tmp:
            tmp = pathlib.Path(raw_tmp)
            bad_schema = tmp / "bad"
            _write_json(bad_schema, "a.json", {"schema_version": 99, "engines": []})
            with self.assertRaises(ValueError):
                ubd.load_bench_dataset(bad_schema)

            dup_dir = tmp / "dup"
            payload = {
                "schema_version": 1,
                "engines": [
                    _engine(
                        "rust_sb_cdp",
                        "Rust `sb_cdp`",
                        "rust",
                        "seleniumbase-rs",
                        "0.17.0",
                        "cdp",
                        1.0,
                        7.9,
                    )
                ],
            }
            _write_json(dup_dir, "a.json", payload)
            _write_json(dup_dir, "b.json", payload)
            with self.assertRaises(ValueError):
                ubd.load_bench_dataset(dup_dir)

            bad_mode_dir = tmp / "bad_mode"
            _write_json(
                bad_mode_dir,
                "bad.json",
                {
                    "schema_version": 1,
                    "engines": [
                        _engine(
                            "rust_sb_cdp",
                            "Rust `sb_cdp`",
                            "rust",
                            "seleniumbase-rs",
                            "0.17.0",
                            "cdp",
                            1.0,
                            7.9,
                            mode="invalid-mode",
                        )
                    ],
                },
            )
            with self.assertRaises(ValueError):
                ubd.load_bench_dataset(bad_mode_dir)

    def test_separates_headless_and_headed_modes_without_mixing(self) -> None:
        with tempfile.TemporaryDirectory() as raw_tmp:
            tmp = pathlib.Path(raw_tmp)
            bench_dir = self._build_sample_dir(tmp)
            _write_json(
                bench_dir,
                "rust_cdp_headed.json",
                {
                    "schema_version": 1,
                    "environment": {"os": "linux", "mode": "headed"},
                    "engines": [
                        _engine(
                            "rust_sb_cdp",
                            "Rust `sb_cdp`",
                            "rust",
                            "seleniumbase-rs",
                            "0.17.0",
                            "cdp",
                            2.0,
                            9.1,
                            mode="headed",
                            include_cdp_extras=True,
                        )
                    ],
                },
            )
            _write_json(
                bench_dir,
                "python_frameworks_headed.json",
                {
                    "schema_version": 1,
                    "environment": {"python_version": "3.14.0", "mode": "headed"},
                    "engines": [
                        _engine(
                            "python_sb_cdp",
                            "Python `sb_cdp`",
                            "python",
                            "seleniumbase",
                            "4.60.2",
                            "cdp",
                            20.0,
                            64.0,
                            mode="headed",
                        ),
                        _engine(
                            "python_sb_webdriver",
                            "Python `SB` (WebDriver)",
                            "python",
                            "seleniumbase",
                            "4.60.2",
                            "webdriver",
                            35.0,
                            71.5,
                            mode="headed",
                        ),
                    ],
                },
            )
            _write_json(
                bench_dir,
                "js_frameworks_both.json",
                {
                    "schema_version": 1,
                    "environment": {"node_version": "24.0.0", "mode": "both"},
                    "engines": [
                        _engine(
                            "js_puppeteer",
                            "JS Puppeteer",
                            "javascript",
                            "puppeteer-core",
                            "24.0.0",
                            "cdp",
                            4.0,
                            92.0,
                            mode="headless",
                        ),
                        _engine(
                            "js_puppeteer",
                            "JS Puppeteer",
                            "javascript",
                            "puppeteer-core",
                            "24.0.0",
                            "cdp",
                            6.0,
                            104.5,
                            mode="headed",
                        ),
                    ],
                },
            )

            benchmarks_mdx = tmp / "benchmarks.mdx"
            benchmarks_mdx.write_text(
                "# Benchmarks\n\n"
                "{/* bench:START:multi-engine-matrix */}\nold headless\n{/* bench:END:multi-engine-matrix */}\n\n"
                "{/* bench:START:headed_comparison */}\nold headed\n{/* bench:END:headed_comparison */}\n",
                encoding="utf-8",
            )

            code, _ = ubd.sync_files(bench_dir, [benchmarks_mdx], write=True)
            self.assertEqual(code, 0)
            rendered = benchmarks_mdx.read_text(encoding="utf-8")

            headless_block = rendered.split("{/* bench:START:multi-engine-matrix */}")[
                1
            ].split("{/* bench:END:multi-engine-matrix */}")[0]
            headed_block = rendered.split("{/* bench:START:headed_comparison */}")[
                1
            ].split("{/* bench:END:headed_comparison */}")[0]

            # Headless block uses scale=1.0 (0.40 ms locator_count, 7.9 MiB RSS) and includes JS Playwright.
            self.assertIn("**0.40 ms**", headless_block)
            self.assertIn("**7.9 MiB**", headless_block)
            self.assertIn("JS Playwright", headless_block)
            self.assertIn("92.0 MiB", headless_block)
            self.assertNotIn("9.1 MiB", headless_block)
            self.assertNotIn("104.5 MiB", headless_block)

            # Headed block uses scale=2.0 (0.80 ms locator_count, 9.1 MiB RSS) and excludes headless-only JS Playwright.
            self.assertIn("**0.80 ms**", headed_block)
            self.assertIn("**9.1 MiB**", headed_block)
            self.assertIn("104.5 MiB", headed_block)
            self.assertNotIn("JS Playwright", headed_block)
            self.assertNotIn("7.9 MiB", headed_block)

    def test_headless_only_dataset_preserves_headed_placeholder(self) -> None:
        with tempfile.TemporaryDirectory() as raw_tmp:
            tmp = pathlib.Path(raw_tmp)
            bench_dir = self._build_sample_dir(tmp)
            benchmarks_mdx = tmp / "benchmarks.mdx"
            benchmarks_mdx.write_text(
                "{/* bench:START:multi-engine-matrix */}\nold\n{/* bench:END:multi-engine-matrix */}\n\n"
                "{/* bench:START:headed_comparison */}\nPending headed run.\n{/* bench:END:headed_comparison */}\n",
                encoding="utf-8",
            )

            code, _ = ubd.sync_files(bench_dir, [benchmarks_mdx], write=True)
            self.assertEqual(code, 0)
            rendered = benchmarks_mdx.read_text(encoding="utf-8")
            self.assertIn("Rust `BaseCase`", rendered)
            self.assertIn("Pending headed run.", rendered)

    def test_marker_only_check_mode_validates_repo_docs_and_rejects_malformed(
        self,
    ) -> None:
        self.assertEqual(ubd.main(["--check"]), 0)

        with self.assertRaises(ValueError):
            ubd.validate_mdx_markers("{/* bench:END:readme-summary */}\n")

        with self.assertRaises(ValueError):
            ubd.validate_mdx_markers(
                "{/* bench:START:multi-engine-matrix */}\n"
                "{/* bench:START:headed_comparison */}\n"
                "{/* bench:END:headed_comparison */}\n"
                "{/* bench:END:multi-engine-matrix */}\n"
            )

        with self.assertRaises(ValueError):
            ubd.validate_mdx_markers(
                "{/* bench:START:readme-summary */}\n{/* bench:END:readme-summary */}\n"
                "{/* bench:START:readme-summary */}\n{/* bench:END:readme-summary */}\n"
            )

    def test_section_filter_updates_only_requested_desktop_section(self) -> None:
        with tempfile.TemporaryDirectory() as raw_tmp:
            tmp = pathlib.Path(raw_tmp)
            bench_dir = self._build_sample_dir(tmp)
            benchmarks_mdx = tmp / "benchmarks.mdx"
            benchmarks_mdx.write_text(
                "{/* bench:START:rust-cdp-desktop */}\nold desktop\n{/* bench:END:rust-cdp-desktop */}\n\n"
                "{/* bench:START:rust-cdp-linux */}\nkeep linux untouched\n{/* bench:END:rust-cdp-linux */}\n",
                encoding="utf-8",
            )

            rc = ubd.main(
                [
                    "--input-dir",
                    str(bench_dir),
                    "--target",
                    str(benchmarks_mdx),
                    "--section",
                    "rust-cdp-desktop",
                    "--write",
                ]
            )
            self.assertEqual(rc, 0)
            rendered = benchmarks_mdx.read_text(encoding="utf-8")
            self.assertIn("Launch Chrome to a DevTools connection", rendered)
            self.assertIn("Concurrent tabs in one Chrome", rendered)
            self.assertIn("keep linux untouched", rendered)
            self.assertNotIn("old desktop", rendered)


if __name__ == "__main__":
    unittest.main()
