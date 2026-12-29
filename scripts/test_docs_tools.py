#!/usr/bin/env python3
"""Unit tests for tools/docs7_changelog.py and tools/parity/render_docs.py."""

from __future__ import annotations

import contextlib
import io
import pathlib
import sys
import tempfile
import unittest

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
TOOLS_DIR = REPO_ROOT / "tools"
PARITY_DIR = TOOLS_DIR / "parity"
for extra in (str(TOOLS_DIR), str(PARITY_DIR)):
    if extra not in sys.path:
        sys.path.insert(0, extra)

import docs7_changelog  # noqa: E402
import generate_gitlab_ci  # noqa: E402
import render_docs  # noqa: E402


def _write(path: pathlib.Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8", newline="\n")


class Docs7ChangelogTests(unittest.TestCase):
    def test_write_and_check_roundtrip_and_drift(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            source = root / "CHANGELOG.md"
            out = root / "docs" / "changelog.mdx"
            _write(
                source,
                "# Changelog\n\n"
                "## [Unreleased]\n\n"
                "### Added\n\n"
                "- Pending item.\n\n"
                "## [0.18.0] - 2026-12-24\n\n"
                "### Fixed\n\n"
                "- Fixed edge case with `{code}`, {braces}, and <angle>.\n",
            )

            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                rc = docs7_changelog.main(["--source", str(source), "--out", str(out)])
            self.assertEqual(rc, 0)
            rendered = out.read_text(encoding="utf-8")
            self.assertIn("Latest release: v0.18.0", rendered)
            self.assertIn("`{code}`", rendered)
            self.assertIn("&#123;braces&#125;", rendered)
            self.assertIn("&lt;angle>", rendered)

            with contextlib.redirect_stdout(io.StringIO()):
                rc_ok = docs7_changelog.main(
                    ["--check", "--source", str(source), "--out", str(out)]
                )
            self.assertEqual(rc_ok, 0)

            out.write_text(rendered + "\nSTALE\n", encoding="utf-8")
            diff_out = io.StringIO()
            err_out = io.StringIO()
            with (
                contextlib.redirect_stdout(diff_out),
                contextlib.redirect_stderr(err_out),
            ):
                rc_drift = docs7_changelog.main(
                    ["--check", "--source", str(source), "--out", str(out)]
                )
            self.assertEqual(rc_drift, 1)
            self.assertIn("STALE", diff_out.getvalue())
            self.assertIn("out of date", err_out.getvalue())

    def test_missing_source_returns_exit_2(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            err_out = io.StringIO()
            with contextlib.redirect_stderr(err_out):
                rc = docs7_changelog.main(
                    [
                        "--check",
                        "--source",
                        str(root / "MISSING.md"),
                        "--out",
                        str(root / "out.mdx"),
                    ]
                )
            self.assertEqual(rc, 2)

    def test_redirect_with_anchor_is_preserved(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            docs = root / "docs"
            _write(
                docs / "contributing" / "releasing-and-ci.mdx",
                '---\ntitle: "CI"\n---\n',
            )
            _write(
                docs / "docs.json",
                '{"redirects": [{"source": "/contributing/ci", "destination": "/contributing/releasing-and-ci#ci-on-gitlab"}]}\n',
            )
            source = root / "CHANGELOG.md"
            out = docs / "changelog.mdx"
            _write(
                source,
                "# Changelog\n\n## [0.18.1] - 2026-12-26\n\n### Fixed\n\n"
                "- See [CI guide](docs/contributing/ci.md) and [custom](docs/contributing/ci.md#custom).\n",
            )
            with contextlib.redirect_stdout(io.StringIO()):
                rc = docs7_changelog.main(["--source", str(source), "--out", str(out)])
            self.assertEqual(rc, 0)
            rendered = out.read_text(encoding="utf-8")
            self.assertIn(
                "[CI guide](/contributing/releasing-and-ci#ci-on-gitlab)", rendered
            )
            self.assertIn("[custom](/contributing/releasing-and-ci#custom)", rendered)


class ParityRenderDocsTests(unittest.TestCase):
    def _fixture(self, root: pathlib.Path) -> None:
        _write(
            root / "Cargo.toml",
            '[workspace.package]\nversion = "0.18.0"\n',
        )
        _write(
            root / "parity" / "upstream.toml",
            '[seleniumbase]\nversion = "4.60.4"\ncommit = "1111111111222222"\n\n'
            '[seleniumbase_mcp]\ncommit = "aaaaaaaaaabbbbbb"\n\n'
            '[sync]\ndate = "2026-12-21"\n',
        )
        _write(
            root / "parity" / "api.toml",
            '[basecase."open"]\nstatus = "implemented"\nrust = "BaseCase::open"\n'
            'note = "Handles <url> inputs."\n\n'
            '[cdp."click"]\nstatus = "composed"\nrust = "Locator::click"\n',
        )

    def test_write_check_and_summary(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            self._fixture(root)
            out_path = root / "docs" / "why-rust" / "parity.mdx"

            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                rc = render_docs.main(["--root", str(root), "--summary"])
            self.assertEqual(rc, 0)
            self.assertIn("implemented=1, composed=1", buf.getvalue())
            rendered = out_path.read_text(encoding="utf-8")
            self.assertIn("&lt;url&gt;", rendered)

            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                rc_ok = render_docs.main(["--root", str(root), "--check", "--summary"])
            self.assertEqual(rc_ok, 0)
            self.assertIn("up to date", buf.getvalue())

            out_path.write_text(rendered + "\nDRIFT\n", encoding="utf-8")
            diff_out = io.StringIO()
            err_out = io.StringIO()
            with (
                contextlib.redirect_stdout(diff_out),
                contextlib.redirect_stderr(err_out),
            ):
                rc_drift = render_docs.main(["--root", str(root), "--check"])
            self.assertEqual(rc_drift, 1)
            self.assertIn("DRIFT", diff_out.getvalue())
            self.assertIn("out of date", err_out.getvalue())


class GenerateGitlabCiTests(unittest.TestCase):
    def test_standard_ci_generation_and_write(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _write(root / "mise.toml", '[tools]\nrust = "1.101"\n')
            _write(root / "mise.lock", "")
            out_path = root / "generated.gitlab-ci.yml"

            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                rc = generate_gitlab_ci.main(
                    [
                        "--root",
                        str(root),
                        "--task",
                        "gate",
                        "--name",
                        "gate",
                        "--enable-tools",
                        "rust,cargo-nextest",
                        "--write",
                        "--out",
                        str(out_path),
                    ]
                )
            self.assertEqual(rc, 0)
            rendered = out_path.read_text(encoding="utf-8")
            self.assertIn("ghcr.io/jdx/mise:2026.12.21-debian", rendered)
            self.assertIn("mise install --locked", rendered)
            self.assertIn("mise run gate", rendered)
            self.assertIn("MISE_ENABLE_TOOLS: 'rust,cargo-nextest'", rendered)

    def test_upgrade_pr_generation_with_rebase_and_daily_groups(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _write(root / "mise.toml", '[tools]\npython = "3.15.3"\n')
            out_buf = io.StringIO()
            err_buf = io.StringIO()
            with (
                contextlib.redirect_stdout(out_buf),
                contextlib.redirect_stderr(err_buf),
            ):
                rc = generate_gitlab_ci.main(
                    [
                        "--root",
                        str(root),
                        "--upgrade-pr",
                        "--daily-group",
                        "cargo,tools",
                    ]
                )
            self.assertEqual(rc, 0)
            yaml_text = out_buf.getvalue()
            self.assertIn("mise-upgrade:", yaml_text)
            self.assertIn("mise-rebase:", yaml_text)
            self.assertIn("resource_group: mise-upgrade", yaml_text)
            self.assertIn("--pr-conflicts --pr-base $CI_DEFAULT_BRANCH", yaml_text)
            self.assertIn('--pr-groups "cargo,tools"', yaml_text)
            self.assertIn("MISE_GITLAB_TOKEN", err_buf.getvalue())

    def test_upgrade_pr_rejects_task_when_groups_exist(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _write(
                root / "mise.toml",
                '[upgrade_prs.groups.cargo]\npackage_managers = ["cargo"]\n',
            )
            err_buf = io.StringIO()
            with contextlib.redirect_stderr(err_buf):
                rc = generate_gitlab_ci.main(
                    ["--root", str(root), "--upgrade-pr", "--task", "ci"]
                )
            self.assertEqual(rc, 2)
            self.assertIn("[upgrade_prs] groups", err_buf.getvalue())


if __name__ == "__main__":
    unittest.main()
