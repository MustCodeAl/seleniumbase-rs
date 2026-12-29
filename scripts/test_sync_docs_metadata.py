#!/usr/bin/env python3
"""Unit tests for scripts/sync_docs_metadata.py."""

from __future__ import annotations

import contextlib
import io
import json
import pathlib
import re
import sys
import tempfile
import unittest

SCRIPTS_DIR = pathlib.Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import sync_docs_metadata as sdm  # noqa: E402

REPO_ROOT = SCRIPTS_DIR.parent


def _write(path: pathlib.Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8", newline="\n")


def _build_fixture_repo(root: pathlib.Path) -> None:
    _write(
        root / "Cargo.toml",
        """[workspace]
members = ["crates/cdp", "crates/cli"]
default-members = [".", "crates/cli"]

[workspace.package]
version = "0.17.0"
edition = "2024"
rust-version = "1.100"
license = "MIT"
repository = "https://github.com/example/seleniumbase-rs"

[package]
name = "seleniumbase-rs"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
homepage = "https://example.docs7.io"
documentation = "https://docs.rs/seleniumbase-rs"
description = "Core browser automation library."

[features]
default = ["webdriver"]
# WebDriver engine support.
webdriver = ["dep:thirtyfour"]
# Optional PDF extraction.
pdf = ["dep:pdf-extract"]
""",
    )
    _write(
        root / "crates" / "cdp" / "Cargo.toml",
        """[package]
name = "seleniumbase-rs-cdp"
version.workspace = true
description = "Lean pure-CDP facade."
""",
    )
    _write(
        root / "crates" / "cli" / "Cargo.toml",
        """[package]
name = "seleniumbase-rs-cli"
version.workspace = true
publish = false
description = "CLI and MCP server binaries."

[[bin]]
name = "sbrs"
path = "src/sbrs.rs"

[[bin]]
name = "sbrs-mcp"
path = "src/mcp_server.rs"
required-features = ["mcp-server"]

[[bin]]
name = "sbrs-dev"
path = "src/sbrs_dev.rs"

[features]
default = ["pdf", "mcp-server"]
""",
    )
    _write(
        root / "parity" / "upstream.toml",
        """[seleniumbase]
version = "4.60.2"
commit = "abcdef123456"

[seleniumbase_mcp]
commit = "123456abcdef"

[sync]
date = "2026-11-24"
""",
    )
    _write(
        root / "parity" / "api.toml",
        """[basecase."open"]
status = "implemented"
rust = "BaseCase::open"

[basecase."legacy_hook"]
status = "planned"

[cdp."click"]
status = "composed"
rust = "Locator::click"
""",
    )
    _write(
        root / "completions" / "sbrs.usage.kdl",
        """cmd open help_heading="Page commands" help="Open a URL." {
}
cmd version help_heading="Info and setup" help="Print version." {
}
cmd encrypt help_heading=Security help="Encrypt text." {
}
cmd plugin help_heading="Info and setup" help="Manage plugins." {
    cmd list help="List plugins." {
    }
}
""",
    )
    for profile, count in [("cdp", 2), ("driver", 3), ("sb", 4), ("dev", 1)]:
        _write(
            root / "src" / "mcp" / profile / "mod.rs",
            f'const SERVER_NAME: &str = "seleniumbase-{profile}";\n',
        )
        tools = [{"name": f"tool_{profile}_{i}"} for i in range(count)]
        if profile == "dev":
            tools = [{"name": "find_api"}]
        snap_body = json.dumps(
            {
                "server": f"seleniumbase-{profile}",
                "tool_count": len(tools),
                "tools": tools,
            },
            indent=2,
        )
        _write(
            root
            / "tests"
            / "offline"
            / "snapshots"
            / f"offline__mcp_tool_lists__{profile}.snap",
            f"---\nsource: tests/offline/mcp_tool_lists.rs\nexpression: text\n---\n{snap_body}\n",
        )
    _write(
        root / "src" / "mcp" / "dev" / "api_index.json",
        json.dumps(
            [
                {"name": "open", "owner": "BaseCase", "engine": "basecase"},
                {"name": "click", "owner": "BaseCase", "engine": "basecase"},
                {"name": "goto", "owner": "Page", "engine": "cdp"},
            ]
        ),
    )

    _write(
        root / "README.md",
        """# Title

Human intro stays untouched.

<!-- auto-sync:START version-summary -->
STALE
<!-- auto-sync:END version-summary -->

<!-- auto-sync:START mcp-servers -->
STALE
<!-- auto-sync:END mcp-servers -->

<!-- auto-sync:START feature-flags -->
STALE
<!-- auto-sync:END feature-flags -->

<!-- auto-sync:START parity-summary -->
STALE
<!-- auto-sync:END parity-summary -->

Human footer stays untouched.
""",
    )
    _write(
        root / "llms.txt",
        """# seleniumbase-rs

<!-- auto-sync:START llms-metadata -->
STALE
<!-- auto-sync:END llms-metadata -->

## Keep me
""",
    )
    _write(
        root / "docs" / "concepts" / "architecture.mdx",
        """---
title: "Architecture"
---

{/* auto-sync:START workspace-crates */}
STALE
{/* auto-sync:END workspace-crates */}

{/* auto-sync:START feature-matrix */}
STALE
{/* auto-sync:END feature-matrix */}
""",
    )
    _write(
        root / "docs" / "ecosystem" / "mcp" / "server.mdx",
        """---
title: "MCP servers"
---

{/* auto-sync:START mcp-servers */}
STALE
{/* auto-sync:END mcp-servers */}
""",
    )
    _write(
        root / "docs" / "guides" / "get-started" / "building.mdx",
        """---
title: "Building"
---

{/* auto-sync:START build-metadata */}
STALE
{/* auto-sync:END build-metadata */}

{/* auto-sync:START feature-flags */}
STALE
{/* auto-sync:END feature-flags */}
""",
    )
    _write(
        root / "docs" / "ecosystem" / "cli" / "usage.mdx",
        """---
title: "CLI usage"
---

{/* auto-sync:START cli-commands */}
STALE
{/* auto-sync:END cli-commands */}
""",
    )
    _write(
        root / "docs" / "api" / "api_reference.mdx",
        """---
title: "API reference"
---

{/* auto-sync:START api-index-summary */}
STALE
{/* auto-sync:END api-index-summary */}
""",
    )
    _write(
        root / "docs" / "api" / "cli.mdx",
        """---
title: "CLI Library Surface"
---

{/* auto-sync:START cli-api-inventory */}
STALE
{/* auto-sync:END cli-api-inventory */}
""",
    )
    _write(
        root / "docs" / "plugins" / "overview.mdx",
        """---
title: "Plugins"
---

{/* auto-sync:START plugin-inventory */}
STALE
{/* auto-sync:END plugin-inventory */}
""",
    )
    _write(
        root / "docs" / "guides" / "help" / "faq.mdx",
        """---
title: "FAQ"
---

{/* auto-sync:START faq-parity */}
STALE
{/* auto-sync:END faq-parity */}
""",
    )
    _write(
        root / "src" / "cli" / "mod.rs",
        "pub mod commands;\npub mod scripts;\n",
    )
    _write(
        root / "src" / "cli" / "scripts" / "mod.rs",
        'pub mod run;\n#[cfg(feature = "tui")]\npub mod sb_commander;\n',
    )


class SyncDocsMetadataTests(unittest.TestCase):
    def test_live_repo_metadata_extraction(self) -> None:
        meta = sdm.extract_metadata(REPO_ROOT)
        self.assertTrue(meta.version)
        self.assertTrue(meta.msrv)
        crate_names = [c.name for c in meta.crates]
        self.assertIn("seleniumbase-rs", crate_names)
        self.assertIn("seleniumbase-rs-cdp", crate_names)
        self.assertIn("seleniumbase-rs-cli", crate_names)
        self.assertGreater(len(meta.cli_commands), 50)
        self.assertEqual(
            [s.profile for s in meta.mcp_servers], ["cdp", "driver", "sb", "dev"]
        )
        self.assertGreater(meta.api_index.total, 500)
        self.assertGreater(meta.parity_totals.total, 1000)
        self.assertTrue(meta.plugins_rev)
        self.assertGreater(len(meta.plugin_features), 5)
        self.assertIn("commands", meta.cli_modules)
        self.assertIn("scripts", meta.cli_modules)
        drifted: list[str] = []
        sdm.sync_plugin_rev_refs(
            REPO_ROOT,
            meta.plugins_rev,
            meta.plugins_version,
            write=False,
            drifted=drifted,
        )
        self.assertEqual(
            drifted, [], msg=f"Stale plugin rev in docs/plugins: {drifted}"
        )

    def test_live_repo_check_is_clean(self) -> None:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = sdm.run_sync(REPO_ROOT, write=False)
        self.assertEqual(rc, 0, msg=out.getvalue())

    def test_live_mdx_blocks_are_mdx_safe(self) -> None:
        for rel_path, is_mdx, _sections in sdm.TARGETS:
            if not is_mdx:
                continue
            text = (REPO_ROOT / rel_path).read_text(encoding="utf-8")
            self.assertNotIn(
                "<!--", text, msg=f"HTML comment found in MDX doc {rel_path}"
            )
            for match in re.finditer(
                r"\{/\*\s*auto-sync:START\s+[^*]+\*/\}(.*?)\{/\*\s*auto-sync:END\s+[^*]+\*/\}",
                text,
                re.DOTALL,
            ):
                block = match.group(1)
                parts = block.split("`")
                for idx in range(0, len(parts), 2):
                    segment = parts[idx]
                    for ch in "{}<>":
                        self.assertNotIn(
                            ch,
                            segment,
                            msg=f"Unescaped {ch!r} in MDX auto-sync block of {rel_path}: {segment!r}",
                        )

    def test_write_preserves_prose_and_is_idempotent(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _build_fixture_repo(root)

            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                self.assertEqual(sdm.run_sync(root, write=True), 0)

            readme = (root / "README.md").read_text(encoding="utf-8")
            self.assertIn("Human intro stays untouched.", readme)
            self.assertIn("Human footer stays untouched.", readme)
            self.assertIn("0.17.0", readme)
            self.assertIn("4.60.2", readme)
            self.assertIn("1.100", readme)

            # Check mode must pass immediately after write.
            check_out = io.StringIO()
            with contextlib.redirect_stdout(check_out):
                self.assertEqual(sdm.run_sync(root, write=False), 0)

            # Second write must be byte-for-byte identical.
            before = {
                rel: (root / rel).read_text(encoding="utf-8")
                for rel, _, _ in sdm.TARGETS
            }
            second_out = io.StringIO()
            with contextlib.redirect_stdout(second_out):
                self.assertEqual(sdm.run_sync(root, write=True), 0)
            after = {
                rel: (root / rel).read_text(encoding="utf-8")
                for rel, _, _ in sdm.TARGETS
            }
            self.assertEqual(before, after)
            self.assertIn("docs metadata is up to date", second_out.getvalue())

    def test_check_detects_drift_without_mutating_files(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _build_fixture_repo(root)
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(sdm.run_sync(root, write=True), 0)

            # Mutate Cargo.toml version/MSRV/features, KDL commands, MCP snapshot, and parity.
            cargo_path = root / "Cargo.toml"
            cargo_text = cargo_path.read_text(encoding="utf-8")
            cargo_text = cargo_text.replace('version = "0.17.0"', 'version = "0.18.0"')
            cargo_text = cargo_text.replace(
                'rust-version = "1.100"', 'rust-version = "1.101"'
            )
            cargo_text += "# Experimental async hooks.\nasync-hooks = []\n"
            _write(cargo_path, cargo_text)

            kdl_path = root / "completions" / "sbrs.usage.kdl"
            _write(
                kdl_path,
                kdl_path.read_text(encoding="utf-8")
                + 'cmd new-cmd help_heading="Tests" help="Run new command." {\n}\n',
            )

            snap_path = (
                root
                / "tests"
                / "offline"
                / "snapshots"
                / "offline__mcp_tool_lists__dev.snap"
            )
            snap_body = json.dumps(
                {
                    "server": "seleniumbase-dev",
                    "tool_count": 2,
                    "tools": [{"name": "find_api"}, {"name": "check_config"}],
                },
                indent=2,
            )
            _write(
                snap_path,
                f"---\nsource: tests/offline/mcp_tool_lists.rs\nexpression: text\n---\n{snap_body}\n",
            )

            parity_path = root / "parity" / "api.toml"
            _write(
                parity_path,
                parity_path.read_text(encoding="utf-8").replace(
                    'status = "planned"', 'status = "implemented"'
                ),
            )

            before_readme = (root / "README.md").read_text(encoding="utf-8")
            diff_out = io.StringIO()
            err_out = io.StringIO()
            with (
                contextlib.redirect_stdout(diff_out),
                contextlib.redirect_stderr(err_out),
            ):
                rc = sdm.run_sync(root, write=False)
            self.assertEqual(rc, 1)
            self.assertIn("0.17.0", diff_out.getvalue())
            self.assertIn("+Release `0.18.0`", diff_out.getvalue())
            self.assertIn("out of sync", err_out.getvalue())
            # --check must never mutate files on disk.
            self.assertEqual(
                (root / "README.md").read_text(encoding="utf-8"), before_readme
            )

            # Running --write reconciles all updated metadata.
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(sdm.run_sync(root, write=True), 0)
            updated_readme = (root / "README.md").read_text(encoding="utf-8")
            self.assertIn("0.18.0", updated_readme)
            self.assertIn("1.101", updated_readme)
            self.assertIn("`async-hooks`", updated_readme)
            self.assertIn("`check_config`", updated_readme)
            self.assertIn("| 2 | 1 | 0 | 0 | 3 |", updated_readme)
            updated_cli_doc = (
                root / "docs" / "ecosystem" / "cli" / "usage.mdx"
            ).read_text(encoding="utf-8")
            self.assertIn("`new-cmd`", updated_cli_doc)

    def test_malformed_and_invalid_markers_exit_2(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _build_fixture_repo(root)

            # 1. Missing END marker.
            _write(
                root / "llms.txt",
                "# seleniumbase-rs\n\n<!-- auto-sync:START llms-metadata -->\n",
            )
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(sdm.run_sync(root, write=False), 2)

            # 2. HTML comment inside an MDX file under docs/.
            _write(
                root / "llms.txt",
                "# seleniumbase-rs\n\n<!-- auto-sync:START llms-metadata -->\n<!-- auto-sync:END llms-metadata -->\n",
            )
            _write(
                root / "docs" / "api" / "api_reference.mdx",
                "<!-- auto-sync:START api-index-summary -->\n<!-- auto-sync:END api-index-summary -->\n",
            )
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(sdm.run_sync(root, write=False), 2)

            # 3. Missing required section marker.
            _write(
                root / "docs" / "api" / "api_reference.mdx", '---\ntitle: "API"\n---\n'
            )
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(sdm.run_sync(root, write=False), 2)

    def test_release_tag_and_plugin_rev_sync(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _build_fixture_repo(root)
            _write(
                root / "docs" / "guides" / "intro.mdx",
                '<Badge color="orange">v0.14.0</Badge>\n'
                "Summary for AI exports (v0.14.0): intro.\n"
                "mise use -g sbrs@0.14.0\n"
                'seleniumbase-rs = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.14.0" }\n',
            )
            _write(
                root / "docs" / "changelog.mdx",
                'seleniumbase-rs = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.10.0" }\n',
            )
            _write(
                root / "docs" / "docs.json",
                json.dumps(
                    {"agentSetup": [{"copy": "Set up seleniumbase-rs v0.14.0 here."}]}
                )
                + "\n",
            )
            _write(
                root
                / "plugins"
                / "seleniumbase-rs"
                / "skills"
                / "seleniumbase-rs"
                / "SKILL.md",
                "# SeleniumBaseRust (`v0.14.0`)\n"
                'Use seleniumbase-rs v0.14.0:\nseleniumbase-rs-cdp = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.14.0" }\n',
            )
            old_sha = "a" * 40
            new_sha = "b" * 40
            _write(
                root / "docs" / "plugins" / "api" / "host.mdx",
                f'rev = "{old_sha}" (version `0.1`).\n',
            )
            _write(
                root / "docs" / "plugins" / "community" / "ocr.mdx",
                "cargo add seleniumbase-rs-plugin-ocr --git https://github.com/MustCodeAl/seleniumbase-rs-plugins --tag v0.13.0\n",
            )

            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(sdm.run_sync(root, write=True), 0)

            intro = (root / "docs" / "guides" / "intro.mdx").read_text()
            self.assertIn('<Badge color="orange">v0.17.0</Badge>', intro)
            self.assertIn("Summary for AI exports (v0.17.0):", intro)
            self.assertIn("mise use -g sbrs@0.17.0", intro)
            self.assertIn('tag = "v0.17.0"', intro)
            self.assertIn(
                'tag = "v0.10.0"', (root / "docs" / "changelog.mdx").read_text()
            )
            self.assertIn(
                "seleniumbase-rs v0.17.0", (root / "docs" / "docs.json").read_text()
            )
            skill = (
                root
                / "plugins"
                / "seleniumbase-rs"
                / "skills"
                / "seleniumbase-rs"
                / "SKILL.md"
            ).read_text()
            self.assertIn("(`v0.17.0`)", skill)
            self.assertIn("seleniumbase-rs v0.17.0", skill)
            self.assertIn('tag = "v0.17.0"', skill)

            drifted: list[str] = []
            sdm.sync_plugin_rev_refs(root, new_sha, "0.14", write=True, drifted=drifted)
            host_txt = (root / "docs" / "plugins" / "api" / "host.mdx").read_text()
            self.assertIn(new_sha, host_txt)
            self.assertIn("(version `0.14`).", host_txt)
            self.assertIn(
                "--tag v0.14.0",
                (root / "docs" / "plugins" / "community" / "ocr.mdx").read_text(),
            )

    def test_stale_docs_lint_and_upstream_mismatch(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _build_fixture_repo(root)
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(sdm.run_sync(root, write=True), 0)

            # Historical docs are excluded from stale-docs lint.
            _write(
                root / "docs" / "design" / "old.mdx",
                "seleniumbase-rs-plugin-tor 06669044\n",
            )
            _write(root / "docs" / "changelog.mdx", "seleniumbase_rs::evasion SB_PDB\n")
            self.assertEqual(sdm.check_stale_docs(root), [])

            # Active docs fail loudly with file:line.
            _write(
                root / "docs" / "guides" / "bad.mdx",
                "LaunchOptions::builder().fingerprint(&fp)\nhttps://kiro.ai/docs/mcp\n",
            )
            hits = sdm.check_stale_docs(root)
            self.assertEqual(len(hits), 2)
            self.assertIn("docs/guides/bad.mdx:1:", hits[0])
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(sdm.run_sync(root, write=False), 1)

            # UPSTREAM_SELENIUMBASE_VERSION mismatch exits 2.
            (root / "docs" / "guides" / "bad.mdx").unlink()
            _write(
                root / "src" / "lib.rs",
                'pub const UPSTREAM_SELENIUMBASE_VERSION: &str = "4.0.0";\n',
            )
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(sdm.run_sync(root, write=False), 2)

    def test_summary_flag_registry_plugin_fallback_and_home_path_leak_check(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _build_fixture_repo(root)
            cargo_path = root / "Cargo.toml"
            cargo_path.write_text(
                cargo_path.read_text(encoding="utf-8")
                + '\n[dependencies]\nseleniumbase-rs-plugin = { version = "0.16.0", optional = true }\n',
                encoding="utf-8",
            )
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                rc = sdm.main(["--root", str(root), "--write", "--summary"])
            self.assertEqual(rc, 0)
            self.assertIn("summary: v0.17.0 | MSRV 1.100", out.getvalue())

            plugins_doc = (root / "docs" / "plugins" / "overview.mdx").read_text(
                encoding="utf-8"
            )
            self.assertIn(
                "Pinned `seleniumbase-rs-plugins` version**: `v0.16.0`", plugins_doc
            )

            _write(root / "docs" / "guides" / "leak.mdx", "See /Users/jdoe/secret\n")
            hits = sdm.check_stale_docs(root)
            self.assertEqual(len(hits), 1)
            self.assertIn("/Users/jdoe/", hits[0])

    def test_doc_health_validators_and_audit_mode(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _build_fixture_repo(root)
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(sdm.run_sync(root, write=True), 0)

            # Populate docs/docs.json, docs/SUMMARY.md, and context7.json cleanly.
            _write(
                root / "docs" / "ecosystem" / "cli" / "reference.mdx",
                '---\ntitle: "CLI ref"\n---\n',
            )
            _write(
                root / "docs" / "why-rust" / "parity.mdx", '---\ntitle: "Parity"\n---\n'
            )
            pages = sorted(sdm._docs_on_disk(root))
            for rel in pages:
                p = root / "docs" / f"{rel}.mdx"
                p.write_text(
                    p.read_text(encoding="utf-8")
                    + '\n<Visibility for="agents">\nGround truth summary.\n</Visibility>\n',
                    encoding="utf-8",
                )
            _write(
                root / "docs" / "docs.json",
                json.dumps(
                    {
                        "navigation": {"tabs": [{"tab": "Docs", "pages": pages}]},
                        "redirects": [
                            {"source": "/old-faq", "destination": "/guides/help/faq"}
                        ],
                    }
                )
                + "\n",
            )
            _write(root / "docs" / "SUMMARY.md", "- [FAQ](guides/help/faq.mdx)\n")
            _write(
                root / "context7.json",
                json.dumps({"folders": ["docs"], "rules": ["Short valid rule."]})
                + "\n",
            )

            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                self.assertEqual(sdm.main(["--root", str(root), "--audit"]), 0)
            self.assertIn("violations:              0", out.getvalue())

            # Inject every violation class and confirm each validator catches it.
            _write(
                root / "docs" / "guides" / "help" / "broken.mdx",
                '---\ntitle: "Broken"\n---\n\nSee [bad](/does/not/exist).\nuse tokio::time;\n',
            )
            _write(
                root / "docs" / "docs.json",
                json.dumps(
                    {
                        "navigation": {
                            "tabs": [{"tab": "Docs", "pages": pages + ["ghost/page"]}]
                        },
                        "redirects": [
                            {"source": "/dead", "destination": "/missing/target"}
                        ],
                    }
                )
                + "\n",
            )
            _write(root / "docs" / "SUMMARY.md", "- [Missing](guides/missing.mdx)\n")
            _write(
                root / "llms.txt",
                "# Test\n- [Missing](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/nope.md)\n",
            )
            _write(
                root / "context7.json",
                json.dumps({"folders": ["missing_dir"], "rules": ["x" * 260]}) + "\n",
            )

            self.assertTrue(
                any("broken" in h for h in sdm.check_docs_json_health(root))
            )
            self.assertTrue(
                any("ghost/page" in h for h in sdm.check_docs_json_health(root))
            )
            self.assertTrue(
                any("/missing/target" in h for h in sdm.check_docs_json_health(root))
            )
            self.assertTrue(
                any("guides/missing.mdx" in h for h in sdm.check_summary_links(root))
            )
            self.assertTrue(any("nope.md" in h for h in sdm.check_llms_txt_links(root)))
            self.assertTrue(
                any("/does/not/exist" in h for h in sdm.check_internal_doc_links(root))
            )
            self.assertTrue(
                any("missing_dir" in h for h in sdm.check_context7_json(root))
            )
            self.assertTrue(
                any("260 chars" in h for h in sdm.check_context7_json(root))
            )
            self.assertTrue(
                any("use tokio" in h for h in sdm.check_forbidden_direct_imports(root))
            )
            self.assertTrue(
                any(
                    "Visibility" in h for h in sdm.check_agent_visibility_coverage(root)
                )
            )

            err = io.StringIO()
            with (
                contextlib.redirect_stdout(io.StringIO()),
                contextlib.redirect_stderr(err),
            ):
                self.assertEqual(sdm.main(["--root", str(root), "--audit"]), 1)
            self.assertIn("broken internal link", err.getvalue())


if __name__ == "__main__":
    unittest.main()
