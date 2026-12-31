#!/usr/bin/env python3
# /// script
# requires-python = ">=3.12"
# dependencies = [
#   "boltons>=25.0.0",
#   "click>=8.1.0",
#   "tomlkit>=0.13.0",
#   "typer>=0.15.0",
# ]
# ///
"""Synchronize crate versions inside `<Visibility for="agents">` blocks."""

from __future__ import annotations

import json
import pathlib
import re
import sys
from typing import Annotated

import tomlkit
import typer
from boltons.fileutils import atomic_save

ROOT = pathlib.Path(__file__).resolve().parent.parent
DOCS_DIR = ROOT / "docs"
SKIP_REL_PREFIXES = ("adr/", "design/")
SKIP_REL_FILES = {"changelog.mdx", "why-rust/benchmarks.mdx"}
AGENT_BLOCK_RE = re.compile(
    r"(<Visibility\s+for=\"agents\">)(.*?)(</Visibility>)",
    re.DOTALL,
)

app = typer.Typer(add_completion=False)


def _read_workspace_versions(root: pathlib.Path) -> dict[str, str]:
    """Read ground-truth crate versions from Cargo.toml and sibling repos."""
    cargo = tomlkit.parse((root / "Cargo.toml").read_text(encoding="utf-8")).unwrap()
    core_version = str(cargo["workspace"]["package"]["version"])
    plugin_dep = cargo["dependencies"].get("seleniumbase-rs-plugin", {})
    plugins_version = (
        str(plugin_dep["version"])
        if isinstance(plugin_dep, dict) and "version" in plugin_dep
        else core_version
    )
    versions: dict[str, str] = {
        "seleniumbase-rs": core_version,
        "seleniumbase-rs-plugins": plugins_version,
        "seleniumbase-rs-stealth": core_version,
        "seleniumbase-rs-web": core_version,
        "tauri-plugin-sbrs-automation": "0.5.0",
        "seleniumbase-rs-companion": "0.2.1",
    }
    siblings = root.parent
    for repo_name, manifest, key_path in (
        ("seleniumbase-rs-stealth", "Cargo.toml", ("package", "version")),
        ("seleniumbase-rs-web", "Cargo.toml", ("package", "version")),
        ("tauri-plugin-sbrs-automation", "Cargo.toml", ("package", "version")),
    ):
        path = siblings / repo_name / manifest
        if path.is_file():
            data = tomlkit.parse(path.read_text(encoding="utf-8")).unwrap()
            versions[repo_name] = str(data[key_path[0]][key_path[1]])
    companion_pkg = siblings / "seleniumbase-rs-companion" / "package.json"
    if companion_pkg.is_file():
        pkg = json.loads(companion_pkg.read_text(encoding="utf-8"))
        if isinstance(pkg, dict) and "version" in pkg:
            versions["seleniumbase-rs-companion"] = str(pkg["version"])
    return versions


def _update_agent_block(block: str, versions: dict[str, str]) -> str:
    """Update ecosystem version mentions and Duration sleep phrasing."""
    updated = block.replace("`sb.sleep(secs).await`", "`sb.sleep(duration).await`")
    for crate, ver in versions.items():
        escaped = re.escape(crate)
        updated = re.sub(
            rf"(`(?:MustCodeAl/)?{escaped}`\s+\(?`?v)\d+\.\d+\.\d+",
            rf"\g<1>{ver}",
            updated,
        )
    return updated


@app.command()
def main(
    check: Annotated[
        bool,
        typer.Option("--check", help="Exit non-zero on drift without writing."),
    ] = False,
) -> None:
    """Sync `<Visibility for="agents">` version headers across `docs/`."""
    versions = _read_workspace_versions(ROOT)
    changed: list[pathlib.Path] = []
    for path in sorted(DOCS_DIR.rglob("*.mdx")):
        rel = path.relative_to(DOCS_DIR).as_posix()
        if rel in SKIP_REL_FILES or rel.startswith(SKIP_REL_PREFIXES):
            continue
        original = path.read_text(encoding="utf-8")
        rewritten = AGENT_BLOCK_RE.sub(
            lambda m: (
                m.group(1) + _update_agent_block(m.group(2), versions) + m.group(3)
            ),
            original,
        )
        if rewritten != original:
            changed.append(path)
            if not check:
                with atomic_save(str(path), text_mode=True) as fh:
                    fh.write(rewritten)
    if check:
        if changed:
            for path in changed:
                typer.echo(f"drift: {path.relative_to(ROOT)}", err=True)
            sys.exit(1)
        typer.echo("agent visibility versions are up to date")
    else:
        typer.echo(f"synced {len(changed)} docs files")


if __name__ == "__main__":
    app()
