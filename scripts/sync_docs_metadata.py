#!/usr/bin/env python3
"""Synchronize bounded metadata blocks across README.md, llms.txt, and docs/.

Extracts ground-truth metadata directly from:
  - Cargo.toml and crates/*/Cargo.toml (version, MSRV, crates, binaries, features)
  - parity/api.toml and parity/upstream.toml (upstream version, sync date, parity counts)
  - completions/sbrs.usage.kdl (CLI command inventory and help headings)
  - src/mcp/ and tests/offline/snapshots/offline__mcp_tool_lists__*.snap (MCP servers)
  - src/mcp/dev/api_index.json (indexed BaseCase & Pure CDP public API counts)

Updates bounded blocks without clobbering surrounding human prose:
  - Plain Markdown (README.md, llms.txt):
      <!-- auto-sync:START <section> -->
      ...
      <!-- auto-sync:END <section> -->
  - Docs7 MDX pages under docs/ (MDX rejects HTML comments):
      {/* auto-sync:START <section> */}
      ...
      {/* auto-sync:END <section> */}

Usage:
  python3 -I scripts/sync_docs_metadata.py          # write updates (default)
  python3 -I scripts/sync_docs_metadata.py --write  # write updates explicitly
  python3 -I scripts/sync_docs_metadata.py --check  # exit non-zero with diff on drift

Uses only the Python 3 standard library.
"""

from __future__ import annotations

import argparse
import collections
import dataclasses
import difflib
import json
import pathlib
import re
import sys
import tomllib
from typing import Callable

ROOT = pathlib.Path(__file__).resolve().parent.parent

PARITY_SURFACES: list[tuple[str, str]] = [
    ("basecase", "BaseCase methods"),
    ("driver", "Driver methods"),
    ("cdp", "CDP Mode methods"),
    ("cli", "Command-line commands"),
    ("options_pytest", "pytest options"),
    ("options_sb", "`SB()` arguments"),
    ("options_driver", "`Driver()` arguments"),
    ("mcp_cdp", "MCP: CDP server"),
    ("mcp_driver", "MCP: Driver server"),
    ("mcp_sb", "MCP: SB server"),
]

PARITY_ORDER = ("implemented", "composed", "not-applicable", "planned")

CLI_HEADING_ORDER = [
    "Page commands",
    "Files and generators",
    "Record and replay",
    "Tests",
    "Drivers, grid and servers",
    "Security",
    "Info and setup",
]

HTML_START_RE = re.compile(r"<!--\s*auto-sync:START\s+([A-Za-z0-9_-]+)\s*-->")
HTML_END_TEMPLATE = "<!-- auto-sync:END {name} -->"
MDX_START_RE = re.compile(r"\{/\*\s*auto-sync:START\s+([A-Za-z0-9_-]+)\s*\*/\}")
MDX_END_TEMPLATE = "{{/* auto-sync:END {name} */}}"


@dataclasses.dataclass(frozen=True)
class FeatureInfo:
    name: str
    enables: tuple[str, ...]
    description: str


@dataclasses.dataclass(frozen=True)
class BinaryInfo:
    name: str
    path: str
    required_features: tuple[str, ...]


@dataclasses.dataclass(frozen=True)
class CrateInfo:
    name: str
    rel_path: str
    version: str
    description: str
    publish: bool
    default_features: tuple[str, ...]
    binaries: tuple[BinaryInfo, ...]


@dataclasses.dataclass(frozen=True)
class ParityCounts:
    implemented: int
    composed: int
    not_applicable: int
    planned: int

    @property
    def total(self) -> int:
        return self.implemented + self.composed + self.not_applicable + self.planned


@dataclasses.dataclass(frozen=True)
class CliCommand:
    name: str
    heading: str
    help_text: str
    hidden: bool
    subcommands: tuple[str, ...]


@dataclasses.dataclass(frozen=True)
class McpServerInfo:
    profile: str
    server_name: str
    tool_count: int
    tool_names: tuple[str, ...]
    optional_notes: tuple[str, ...]


@dataclasses.dataclass(frozen=True)
class ApiIndexSummary:
    total: int
    basecase_count: int
    cdp_count: int
    owners: dict[str, int]


@dataclasses.dataclass(frozen=True)
class RepoMetadata:
    version: str
    edition: str
    msrv: str
    license_name: str
    repository: str
    homepage: str
    documentation: str
    default_features: tuple[str, ...]
    features: tuple[FeatureInfo, ...]
    crates: tuple[CrateInfo, ...]
    upstream_version: str
    upstream_sync_date: str
    parity_totals: ParityCounts
    parity_surfaces: dict[str, ParityCounts]
    cli_commands: tuple[CliCommand, ...]
    mcp_servers: tuple[McpServerInfo, ...]
    api_index: ApiIndexSummary
    plugins_rev: str
    plugins_version: str
    plugin_features: tuple[str, ...]
    cli_modules: tuple[str, ...]
    cli_script_tui_count: int
    cli_script_cli_count: int


def _extract_feature_comments(cargo_text: str) -> dict[str, str]:
    """Read `#` doc comments directly preceding each feature key in `[features]`."""
    comments: dict[str, str] = {}
    in_features = False
    pending: list[str] = []
    for raw_line in cargo_text.splitlines():
        stripped = raw_line.strip()
        if stripped.startswith("[") and stripped.endswith("]"):
            in_features = stripped == "[features]"
            pending.clear()
            continue
        if not in_features:
            continue
        if not stripped:
            pending.clear()
            continue
        if stripped.startswith("#"):
            text = stripped[1:].strip()
            if text:
                pending.append(text)
            continue
        match = re.match(r"^([A-Za-z0-9_-]+)\s*=", stripped)
        if match:
            key = match.group(1)
            if pending:
                comments[key] = " ".join(pending)
            pending.clear()
        else:
            pending.clear()
    return comments


def _fallback_feature_description(name: str, enables: tuple[str, ...]) -> str:
    if name == "s3":
        return "Uploads screenshots and artifacts to Amazon S3 (`object_store`)."
    if not enables:
        return f"Optional `{name}` feature."
    deps = [item.removeprefix("dep:") for item in enables]
    return "Enables " + ", ".join(f"`{dep}`" for dep in deps) + "."


def _load_crate(root: pathlib.Path, rel_path: str, workspace_pkg: dict) -> CrateInfo:
    manifest_path = root / rel_path / "Cargo.toml" if rel_path != "." else root / "Cargo.toml"
    data = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
    pkg = data["package"]

    raw_version = pkg.get("version")
    if isinstance(raw_version, dict) and raw_version.get("workspace"):
        version = str(workspace_pkg["version"])
    else:
        version = str(raw_version)

    binaries = []
    for item in data.get("bin", []):
        binaries.append(
            BinaryInfo(
                name=str(item["name"]),
                path=str(item["path"]),
                required_features=tuple(str(f) for f in item.get("required-features", [])),
            )
        )

    default_features = tuple(str(f) for f in data.get("features", {}).get("default", []))
    return CrateInfo(
        name=str(pkg["name"]),
        rel_path=rel_path,
        version=version,
        description=str(pkg.get("description", "")).strip(),
        publish=bool(pkg.get("publish", True)),
        default_features=default_features,
        binaries=tuple(binaries),
    )


def parse_cargo_metadata(root: pathlib.Path) -> tuple[dict, tuple[FeatureInfo, ...], tuple[CrateInfo, ...]]:
    cargo_path = root / "Cargo.toml"
    cargo_text = cargo_path.read_text(encoding="utf-8")
    data = tomllib.loads(cargo_text)
    ws = data["workspace"]
    ws_pkg = ws["package"]

    comments = _extract_feature_comments(cargo_text)
    features_table: dict[str, list[str]] = data.get("features", {})
    features = []
    for name, enables in features_table.items():
        enables_tuple = tuple(str(x) for x in enables)
        desc = comments.get(name) or _fallback_feature_description(name, enables_tuple)
        features.append(FeatureInfo(name=name, enables=enables_tuple, description=desc))

    member_paths = ["."] + [str(m) for m in ws.get("members", [])]
    crates = tuple(_load_crate(root, rel, ws_pkg) for rel in member_paths)

    pkg = data["package"]
    summary = {
        "version": str(ws_pkg["version"]),
        "edition": str(ws_pkg["edition"]),
        "msrv": str(ws_pkg["rust-version"]),
        "license": str(ws_pkg["license"]),
        "repository": str(ws_pkg["repository"]),
        "homepage": str(pkg.get("homepage", "")),
        "documentation": str(pkg.get("documentation", "")),
        "default_features": tuple(str(f) for f in features_table.get("default", [])),
    }
    return summary, tuple(features), crates


def parse_parity_metadata(
    root: pathlib.Path,
) -> tuple[str, str, ParityCounts, dict[str, ParityCounts]]:
    upstream = tomllib.loads((root / "parity" / "upstream.toml").read_text(encoding="utf-8"))
    manifest = tomllib.loads((root / "parity" / "api.toml").read_text(encoding="utf-8"))

    surfaces: dict[str, ParityCounts] = {}
    totals = collections.Counter()
    for key, _title in PARITY_SURFACES:
        entries = manifest.get(key, {})
        counts = collections.Counter(entry["status"] for entry in entries.values())
        surfaces[key] = ParityCounts(
            implemented=counts.get("implemented", 0),
            composed=counts.get("composed", 0),
            not_applicable=counts.get("not-applicable", 0),
            planned=counts.get("planned", 0),
        )
        totals.update(counts)

    total_counts = ParityCounts(
        implemented=totals.get("implemented", 0),
        composed=totals.get("composed", 0),
        not_applicable=totals.get("not-applicable", 0),
        planned=totals.get("planned", 0),
    )
    upstream_version = str(upstream["seleniumbase"]["version"])
    lib_rs = root / "src" / "lib.rs"
    if lib_rs.exists():
        m = re.search(
            r'pub\s+const\s+UPSTREAM_SELENIUMBASE_VERSION\s*:\s*&str\s*=\s*"([^"]+)"',
            lib_rs.read_text(encoding="utf-8"),
        )
        if m and m.group(1) != upstream_version:
            raise ValueError(
                f"src/lib.rs UPSTREAM_SELENIUMBASE_VERSION ({m.group(1)}) != parity/upstream.toml ({upstream_version})"
            )
    return (
        upstream_version,
        str(upstream["sync"]["date"]),
        total_counts,
        surfaces,
    )


def _read_kdl_attr(line: str, key: str) -> str:
    """Extract a quoted or bare KDL property `key=value` from one node header line."""
    quoted = re.search(rf'(?:^|\s){re.escape(key)}="((?:[^"\\]|\\.)*)"', line)
    if quoted:
        return quoted.group(1).replace('\\"', '"')
    bare = re.search(rf"(?:^|\s){re.escape(key)}=([^\s{{}}]+)", line)
    if bare:
        return bare.group(1)
    return ""


def parse_cli_commands(root: pathlib.Path) -> tuple[CliCommand, ...]:
    kdl_path = root / "completions" / "sbrs.usage.kdl"
    lines = kdl_path.read_text(encoding="utf-8").splitlines()

    commands: list[CliCommand] = []
    i = 0
    while i < len(lines):
        line = lines[i]
        top_match = re.match(r'^cmd\s+([^\s{]+)(.*)$', line)
        if not top_match:
            i += 1
            continue
        name = top_match.group(1).strip('"')
        header = top_match.group(2)
        heading = _read_kdl_attr(header, "help_heading") or "Other"
        help_text = _read_kdl_attr(header, "help")
        hidden = _read_kdl_attr(header, "hide") == "#true"

        subcommands: list[str] = []
        depth = line.count("{") - line.count("}")
        j = i + 1
        while j < len(lines) and depth > 0:
            sub_line = lines[j]
            if depth == 1:
                sub_match = re.match(r'^\s{4}cmd\s+([^\s{]+)(.*)$', sub_line)
                if sub_match:
                    sub_name = sub_match.group(1).strip('"')
                    if _read_kdl_attr(sub_match.group(2), "hide") != "#true":
                        subcommands.append(sub_name)
            # Ignore multi-line `#"""` raw string interiors for brace depth
            if '#"""' in sub_line:
                if sub_line.count('#"""') == 1:
                    j += 1
                    while j < len(lines) and '"""#' not in lines[j]:
                        j += 1
                    j += 1
                    continue
            depth += sub_line.count("{") - sub_line.count("}")
            j += 1

        commands.append(
            CliCommand(
                name=name,
                heading=heading,
                help_text=help_text,
                hidden=hidden,
                subcommands=tuple(subcommands),
            )
        )
        i = j
    return tuple(commands)


def _read_snapshot_json(path: pathlib.Path) -> dict:
    text = path.read_text(encoding="utf-8")
    parts = text.split("---\n", 2)
    if len(parts) < 3:
        raise ValueError(f"Unexpected snapshot header format in {path}")
    return json.loads(parts[2])


def parse_mcp_servers(root: pathlib.Path) -> tuple[McpServerInfo, ...]:
    profiles = [
        ("cdp", "Pure CDP (no WebDriver)"),
        ("driver", "WebDriver (`Driver()` toolset)"),
        ("sb", "WebDriver (`SB()` toolset + stealth & developer tools)"),
        ("dev", "No browser (library, CLI, and environment diagnostics)"),
    ]
    servers: list[McpServerInfo] = []
    for profile, _desc in profiles:
        mod_path = root / "src" / "mcp" / profile / "mod.rs"
        mod_text = mod_path.read_text(encoding="utf-8")
        server_match = re.search(r'const\s+SERVER_NAME:\s*&str\s*=\s*"([^"]+)"', mod_text)
        server_name = server_match.group(1) if server_match else f"seleniumbase-{profile}"

        snap_path = root / "tests" / "offline" / "snapshots" / f"offline__mcp_tool_lists__{profile}.snap"
        snap_data = _read_snapshot_json(snap_path)
        tool_names = tuple(str(tool["name"]) for tool in snap_data.get("tools", []))
        tool_count = int(snap_data.get("tool_count", len(tool_names)))

        notes: list[str] = []
        if profile == "cdp" and 'feature = "plugin-imap"' in mod_text:
            notes.append("+`wait_for_email` when `plugin-imap` is enabled with options")
        if profile == "dev" and 'feature = "mcp-tokensave"' in mod_text:
            notes.append("+`tokensave_query` when `mcp-tokensave` is enabled (13 total)")

        servers.append(
            McpServerInfo(
                profile=profile,
                server_name=server_name,
                tool_count=tool_count,
                tool_names=tool_names,
                optional_notes=tuple(notes),
            )
        )
    return tuple(servers)


def parse_api_index(root: pathlib.Path) -> ApiIndexSummary:
    index_path = root / "src" / "mcp" / "dev" / "api_index.json"
    entries = json.loads(index_path.read_text(encoding="utf-8"))
    by_engine = collections.Counter(entry["engine"] for entry in entries)
    by_owner = collections.Counter(entry["owner"] for entry in entries)
    return ApiIndexSummary(
        total=len(entries),
        basecase_count=by_engine.get("basecase", 0),
        cdp_count=by_engine.get("cdp", 0),
        owners=dict(sorted(by_owner.items())),
    )


def parse_plugin_inventory(root: pathlib.Path) -> tuple[str, str, tuple[str, ...]]:
    cargo_data = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    deps = cargo_data.get("dependencies", {})
    plugin_dep = deps.get("seleniumbase-rs-plugin", {})
    rev = str(plugin_dep.get("rev", "")) if isinstance(plugin_dep, dict) else ""
    version = str(plugin_dep.get("version", "")) if isinstance(plugin_dep, dict) else ""
    features = tuple(
        sorted(k for k in cargo_data.get("features", {}) if k.startswith("plugin-"))
    )
    return rev, version, features


def parse_cli_api_inventory(root: pathlib.Path) -> tuple[tuple[str, ...], int, int]:
    cli_mod = root / "src" / "cli" / "mod.rs"
    if not cli_mod.exists():
        return (), 0, 0
    cli_modules = tuple(
        re.findall(r"(?m)^\s*pub\s+mod\s+([A-Za-z0-9_]+)\s*;", cli_mod.read_text(encoding="utf-8"))
    )
    scripts_mod = root / "src" / "cli" / "scripts" / "mod.rs"
    if not scripts_mod.exists():
        return cli_modules, 0, 0
    scripts_text = scripts_mod.read_text(encoding="utf-8")
    tui_count = 0
    cli_count = 0
    pending_attrs: list[str] = []
    for line in scripts_text.splitlines():
        stripped = line.strip()
        if stripped.startswith("#["):
            pending_attrs.append(stripped)
            continue
        if re.match(r"pub\s+(?:mod|use)\b", stripped):
            joined = " ".join(pending_attrs)
            if "feature = \"tui\"" in joined:
                tui_count += 1
            else:
                cli_count += 1
            pending_attrs.clear()
        elif stripped and not stripped.startswith("//"):
            pending_attrs.clear()
    return cli_modules, tui_count, cli_count


def extract_metadata(root: pathlib.Path = ROOT) -> RepoMetadata:
    cargo_summary, features, crates = parse_cargo_metadata(root)
    upstream_version, sync_date, parity_totals, parity_surfaces = parse_parity_metadata(root)
    cli_commands = parse_cli_commands(root)
    mcp_servers = parse_mcp_servers(root)
    api_index = parse_api_index(root)
    plugins_rev, plugins_version, plugin_features = parse_plugin_inventory(root)
    cli_modules, cli_script_tui_count, cli_script_cli_count = parse_cli_api_inventory(root)
    return RepoMetadata(
        version=cargo_summary["version"],
        edition=cargo_summary["edition"],
        msrv=cargo_summary["msrv"],
        license_name=cargo_summary["license"],
        repository=cargo_summary["repository"],
        homepage=cargo_summary["homepage"],
        documentation=cargo_summary["documentation"],
        default_features=cargo_summary["default_features"],
        features=features,
        crates=crates,
        upstream_version=upstream_version,
        upstream_sync_date=sync_date,
        parity_totals=parity_totals,
        parity_surfaces=parity_surfaces,
        cli_commands=cli_commands,
        mcp_servers=mcp_servers,
        api_index=api_index,
        plugins_rev=plugins_rev,
        plugins_version=plugins_version,
        plugin_features=plugin_features,
        cli_modules=cli_modules,
        cli_script_tui_count=cli_script_tui_count,
        cli_script_cli_count=cli_script_cli_count,
    )


def _mdx_safe_prose(text: str) -> str:
    """Escape characters outside inline backticks that MDX evaluates as JSX/expressions."""
    parts = text.split("`")
    for idx in range(0, len(parts), 2):
        segment = parts[idx]
        segment = segment.replace("{", "&#123;").replace("}", "&#125;")
        segment = segment.replace("<", "&lt;").replace(">", "&gt;")
        parts[idx] = segment
    return "`".join(parts).replace("|", "\\|")


def _md_cell(text: str) -> str:
    return text.replace("|", "\\|").replace("\n", " ").strip()


def _shorten_feature_desc(feature: FeatureInfo) -> str:
    """Produce a concise, single-sentence feature summary from Cargo.toml comments."""
    desc = " ".join(feature.description.split())
    # Keep concise while preserving backticked identifiers and links cleanly.
    return desc


def _group_features(meta: RepoMetadata) -> list[tuple[str, str, str]]:
    """Group features consistently for documentation tables: (Feature, Enables, Purpose)."""
    by_name = {f.name: f for f in meta.features}
    plugin_subfeatures = [f.name for f in meta.features if f.name.startswith("plugin-")]
    rows: list[tuple[str, str, str]] = []

    for feat in meta.features:
        if feat.name == "default" or feat.name.startswith("plugin-") or feat.name == "plugins-builtin":
            continue
        if feat.name == "plugins":
            enables = "`dep:seleniumbase-rs-plugin`"
            if plugin_subfeatures or "plugins-builtin" in by_name:
                sub_names = ", ".join(f"`{p}`" for p in plugin_subfeatures)
                purpose = (
                    f"{_shorten_feature_desc(feat)} Individual built-ins: {sub_names}; "
                    "`plugins-builtin` enables all of them."
                )
                rows.append(("`plugins`, `plugin-*`, `plugins-builtin`", enables, purpose))
            else:
                rows.append((f"`{feat.name}`", enables, _shorten_feature_desc(feat)))
            continue

        is_default = feat.name in meta.default_features
        label = f"`{feat.name}` *(default)*" if is_default else f"`{feat.name}`"
        enables = ", ".join(f"`{e}`" for e in feat.enables) if feat.enables else "*(no extra dependencies)*"
        rows.append((label, enables, _shorten_feature_desc(feat)))

    return rows


def _visible_cli_commands(meta: RepoMetadata) -> list[CliCommand]:
    return [cmd for cmd in meta.cli_commands if not cmd.hidden]


def _total_mcp_tools(meta: RepoMetadata) -> int:
    return sum(s.tool_count for s in meta.mcp_servers)


def render_readme_version_summary(meta: RepoMetadata) -> str:
    cli_count = len(_visible_cli_commands(meta))
    mcp_total = _total_mcp_tools(meta)
    crate_count = len(meta.crates)
    bin_count = sum(len(c.binaries) for c in meta.crates)
    return "\n".join(
        [
            "> [!NOTE]",
            f"> Version **`{meta.version}`** · MSRV **Rust `{meta.msrv}`** · Upstream SeleniumBase **`{meta.upstream_version}`** · **{crate_count}** workspace crates (**{bin_count}** binaries) · **{meta.api_index.total}** indexed API methods · **{cli_count}** CLI commands · **{mcp_total}** default MCP tools across **{len(meta.mcp_servers)}** servers. Installed from GitHub (not on crates.io). See [Project status](#project-status) for what is verified and what is not.",
        ]
    )


def render_mcp_servers_table(meta: RepoMetadata, mdx: bool) -> str:
    engines = {
        "cdp": "Pure CDP (no WebDriver)",
        "driver": "WebDriver, `Driver()` toolset + debugging tools",
        "sb": "WebDriver, `SB()` toolset + stealth & debugging tools",
        "dev": "No browser: library, `sbrs` CLI, and environment diagnostics",
    }
    lines = [
        "| `--server` | Server ID | Engine | Tools | Notes |",
        "| --- | --- | --- | ---: | --- |",
    ]
    for srv in meta.mcp_servers:
        default_tag = " *(default)*" if srv.profile == "sb" else ""
        notes = "; ".join(srv.optional_notes) if srv.optional_notes else "—"
        if mdx:
            notes = _mdx_safe_prose(notes)
            engine = _mdx_safe_prose(engines.get(srv.profile, srv.profile))
        else:
            notes = _md_cell(notes)
            engine = _md_cell(engines.get(srv.profile, srv.profile))
        lines.append(
            f"| `{srv.profile}`{default_tag} | `{srv.server_name}` | {engine} | {srv.tool_count} | {notes} |"
        )
    dev_srv = next((s for s in meta.mcp_servers if s.profile == "dev"), None)
    if dev_srv:
        tools_list = ", ".join(f"`{t}`" for t in dev_srv.tool_names)
        lines.append("")
        lines.append(
            f"Default `dev` tools ({dev_srv.tool_count}; plus `tokensave_query` with feature `mcp-tokensave`): {tools_list}."
        )
    return "\n".join(lines)


def render_feature_flags_table(meta: RepoMetadata, mdx: bool) -> str:
    lines = [
        "| Feature | Enables / dependencies | Description |",
        "| --- | --- | --- |",
    ]
    for label, enables, desc in _group_features(meta):
        if mdx:
            cell_enables = _mdx_safe_prose(enables)
            cell_desc = _mdx_safe_prose(desc)
        else:
            cell_enables = _md_cell(enables)
            cell_desc = _md_cell(desc)
        lines.append(f"| {label} | {cell_enables} | {cell_desc} |")
    return "\n".join(lines)


def render_readme_parity_summary(meta: RepoMetadata) -> str:
    t = meta.parity_totals
    return "\n".join(
        [
            f"Tracked upstream release: SeleniumBase **`{meta.upstream_version}`** (synced `{meta.upstream_sync_date}`, `{t.total}` total upstream entries).",
            "",
            "| Implemented | Composed from other calls | Not applicable (with the reason) | Still planned | Total |",
            "| ---: | ---: | ---: | ---: | ---: |",
            f"| {t.implemented} | {t.composed} | {t.not_applicable} | {t.planned} | {t.total} |",
        ]
    )


def render_llms_metadata(meta: RepoMetadata) -> str:
    cli_count = len(_visible_cli_commands(meta))
    crate_list = ", ".join(
        f"`{c.name}` (`{c.rel_path}`)" + (f" [bins: {', '.join(b.name for b in c.binaries)}]" if c.binaries else "")
        for c in meta.crates
    )
    mcp_summary = ", ".join(f"`{s.profile}` ({s.tool_count})" for s in meta.mcp_servers)
    feature_names = ", ".join(f"`{f.name}`" for f in meta.features if f.name != "default")
    t = meta.parity_totals
    return "\n".join(
        [
            "## Synced project metadata",
            "",
            f"- **Version & toolchain:** `v{meta.version}` · Rust edition `{meta.edition}` · MSRV `Rust {meta.msrv}` · License `{meta.license_name}`.",
            f"- **Workspace crates ({len(meta.crates)}):** {crate_list}.",
            f"- **Cargo features ({len(meta.features) - 1} named, `default = {list(meta.default_features)}`):** {feature_names}.",
            f"- **Public API index (`api_index.json`):** `{meta.api_index.total}` methods (`BaseCase`: `{meta.api_index.basecase_count}`, Pure CDP: `{meta.api_index.cdp_count}` across `Page` `{meta.api_index.owners.get('Page', 0)}`, `Locator` `{meta.api_index.owners.get('Locator', 0)}`, `Browser` `{meta.api_index.owners.get('Browser', 0)}`, `BrowserContext` `{meta.api_index.owners.get('BrowserContext', 0)}`).",
            f"- **Upstream parity (`SeleniumBase {meta.upstream_version}`, synced `{meta.upstream_sync_date}`):** `{t.implemented}` implemented, `{t.composed}` composed, `{t.not_applicable}` not-applicable, `{t.planned}` planned (`{t.total}` total).",
            f"- **CLI (`sbrs`):** `{cli_count}` top-level commands in `completions/sbrs.usage.kdl`.",
            f"- **MCP servers (`sbrs-mcp`):** {mcp_summary} (`{_total_mcp_tools(meta)}` total default tools; `dev` adds `tokensave_query` under `mcp-tokensave`, `cdp` adds `wait_for_email` when `plugin-imap` is configured).",
        ]
    )


def render_workspace_crates_mdx(meta: RepoMetadata) -> str:
    lines = [
        "| Crate | Path | Version | Binaries | Role |",
        "| --- | --- | --- | --- | --- |",
    ]
    for crate in meta.crates:
        bins = ", ".join(f"`{b.name}`" for b in crate.binaries) if crate.binaries else "*(library)*"
        pub_note = "" if crate.publish else " *(workspace-only)*"
        lines.append(
            f"| `{crate.name}`{pub_note} | `{crate.rel_path}` | `{crate.version}` | {bins} | {_mdx_safe_prose(crate.description)} |"
        )
    return "\n".join(lines)


def render_build_metadata_mdx(meta: RepoMetadata) -> str:
    cli_crate = next((c for c in meta.crates if c.name == "seleniumbase-rs-cli"), None)
    cli_defaults = ", ".join(f"`{f}`" for f in cli_crate.default_features) if cli_crate else "—"
    default_feats = ", ".join(f"`{f}`" for f in meta.default_features) or "*(none)*"
    crates_summary = ", ".join(f"`{c.name}` (`{c.rel_path}`)" for c in meta.crates)
    return "\n".join(
        [
            "| Property | Current value |",
            "| --- | --- |",
            f"| Workspace version | `{meta.version}` |",
            f"| Rust edition / MSRV | Edition `{meta.edition}`, Rust `{meta.msrv}` |",
            f"| Library default features | {default_feats} |",
            f"| CLI default features (`seleniumbase-rs-cli`) | {cli_defaults} |",
            f"| Workspace crates ({len(meta.crates)}) | {crates_summary} |",
            f"| Upstream SeleniumBase parity target | `{meta.upstream_version}` (synced `{meta.upstream_sync_date}`) |",
        ]
    )


def render_cli_commands_mdx(meta: RepoMetadata) -> str:
    visible = _visible_cli_commands(meta)
    grouped: dict[str, list[CliCommand]] = collections.defaultdict(list)
    for cmd in visible:
        grouped[cmd.heading].append(cmd)

    ordered_headings = [h for h in CLI_HEADING_ORDER if h in grouped] + sorted(
        h for h in grouped if h not in CLI_HEADING_ORDER
    )

    lines = [
        f"`completions/sbrs.usage.kdl` currently declares **{len(visible)}** top-level `sbrs` commands across **{len(ordered_headings)}** groups (see the [CLI reference](/ecosystem/cli/reference) for every flag and argument).",
        "",
        "| Group | Count | Commands |",
        "| --- | ---: | --- |",
    ]
    for heading in ordered_headings:
        cmds = sorted(grouped[heading], key=lambda c: c.name)
        cmd_list = ", ".join(
            f"`{c.name}`" + (f" ({', '.join(c.subcommands)})" if c.subcommands else "")
            for c in cmds
        )
        lines.append(f"| {_mdx_safe_prose(heading)} | {len(cmds)} | {cmd_list} |")
    return "\n".join(lines)


def render_api_index_summary_mdx(meta: RepoMetadata) -> str:
    idx = meta.api_index
    t = meta.parity_totals
    lines = [
        f"Current build index (`src/mcp/dev/api_index.json`): **{idx.total}** public methods indexed for `find_api`, alongside **{t.total}** tracked upstream SeleniumBase `{meta.upstream_version}` entries ({t.implemented} implemented, {t.composed} composed, {t.not_applicable} not-applicable, {t.planned} planned).",
        "",
        "| Type | Engine | Indexed public methods |",
        "| --- | --- | ---: |",
    ]
    owner_order = [
        ("BaseCase", "WebDriver (`BaseCase`)"),
        ("Page", "Pure CDP (`sb_cdp::Page`)"),
        ("Locator", "Pure CDP (`sb_cdp::Locator`)"),
        ("Browser", "Pure CDP (`sb_cdp::Browser`)"),
        ("BrowserContext", "Pure CDP (`sb_cdp::BrowserContext`)"),
    ]
    seen = set()
    for owner, engine in owner_order:
        if owner in idx.owners:
            lines.append(f"| `{owner}` | {engine} | {idx.owners[owner]} |")
            seen.add(owner)
    for owner in sorted(idx.owners):
        if owner not in seen:
            lines.append(f"| `{owner}` | — | {idx.owners[owner]} |")
    return "\n".join(lines)


def render_plugin_inventory_mdx(meta: RepoMetadata) -> str:
    rev = meta.plugins_rev or "unpinned"
    feats = ", ".join(f"`{name}`" for name in meta.plugin_features) or "none"
    return "\n".join([
        f"- **Pinned `seleniumbase-rs-plugins` revision**: `{rev}`",
        f"- **Built-in plugin features (`Cargo.toml`)**: {feats}",
    ])


def render_cli_api_inventory_mdx(meta: RepoMetadata) -> str:
    mods = ", ".join(f"`{name}`" for name in meta.cli_modules) or "none"
    total_scripts = meta.cli_script_tui_count + meta.cli_script_cli_count
    visible_cmds = sum(1 for cmd in meta.cli_commands if not cmd.hidden)
    headings = len({cmd.heading for cmd in meta.cli_commands if not cmd.hidden})
    return "\n".join([
        f"- **Top-level `src/cli/` modules**: {mods} ({len(meta.cli_modules)} modules)",
        f"- **`src/cli/scripts/` submodules**: {total_scripts} public submodules ({meta.cli_script_tui_count} `tui`-gated, {meta.cli_script_cli_count} `cli`-gated)",
        f"- **Top-level `sbrs` commands (`completions/sbrs.usage.kdl`)**: {visible_cmds} commands across {headings} help headings",
    ])


TargetSpec = tuple[str, bool, dict[str, Callable[[RepoMetadata], str]]]

TARGETS: list[TargetSpec] = [
    (
        "README.md",
        False,
        {
            "version-summary": render_readme_version_summary,
            "mcp-servers": lambda m: render_mcp_servers_table(m, mdx=False),
            "feature-flags": lambda m: render_feature_flags_table(m, mdx=False),
            "parity-summary": render_readme_parity_summary,
        },
    ),
    (
        "llms.txt",
        False,
        {
            "llms-metadata": render_llms_metadata,
        },
    ),
    (
        "docs/concepts/architecture.mdx",
        True,
        {
            "workspace-crates": render_workspace_crates_mdx,
            "feature-matrix": lambda m: render_feature_flags_table(m, mdx=True),
        },
    ),
    (
        "docs/ecosystem/mcp/server.mdx",
        True,
        {
            "mcp-servers": lambda m: render_mcp_servers_table(m, mdx=True),
        },
    ),
    (
        "docs/guides/get-started/building.mdx",
        True,
        {
            "build-metadata": render_build_metadata_mdx,
            "feature-flags": lambda m: render_feature_flags_table(m, mdx=True),
        },
    ),
    (
        "docs/ecosystem/cli/usage.mdx",
        True,
        {
            "cli-commands": render_cli_commands_mdx,
        },
    ),
    (
        "docs/api/api_reference.mdx",
        True,
        {
            "api-index-summary": render_api_index_summary_mdx,
        },
    ),
    (
        "docs/api/cli.mdx",
        True,
        {
            "cli-api-inventory": render_cli_api_inventory_mdx,
        },
    ),
    (
        "docs/plugins/overview.mdx",
        True,
        {
            "plugin-inventory": render_plugin_inventory_mdx,
        },
    ),
]


def sync_text(
    rel_path: str,
    text: str,
    is_mdx: bool,
    sections: dict[str, Callable[[RepoMetadata], str]],
    meta: RepoMetadata,
) -> str:
    """Replace every declared bounded auto-sync block in `text` deterministically."""
    if is_mdx and ("<!-- auto-sync:" in text):
        raise ValueError(f"{rel_path}: MDX docs must use '{{/* auto-sync:... */}}' markers, not HTML comments")

    start_re = MDX_START_RE if is_mdx else HTML_START_RE
    end_template = MDX_END_TEMPLATE if is_mdx else HTML_END_TEMPLATE

    found_names: set[str] = set()
    replacements: list[tuple[int, int, str]] = []

    for match in start_re.finditer(text):
        name = match.group(1)
        if name not in sections:
            raise ValueError(f"{rel_path}: unknown auto-sync section '{name}'")
        if name in found_names:
            raise ValueError(f"{rel_path}: duplicate auto-sync section '{name}'")
        found_names.add(name)

        end_marker = end_template.format(name=name)
        end_idx = text.find(end_marker, match.end())
        if end_idx < 0:
            raise ValueError(f"{rel_path}: missing end marker '{end_marker}'")

        body = sections[name](meta).strip("\n")
        block = f"{match.group(0)}\n{body}\n{end_marker}"
        replacements.append((match.start(), end_idx + len(end_marker), block))

    missing = sorted(set(sections) - found_names)
    if missing:
        raise ValueError(f"{rel_path}: missing required auto-sync section(s): {', '.join(missing)}")

    updated = text
    for start, end, block in reversed(replacements):
        updated = updated[:start] + block + updated[end:]
    return updated


STALE_DOC_PATTERNS: tuple[str, ...] = (
    "seleniumbase-rs-plugin-tor",
    "seleniumbase-rs-plugin-wasm",
    "06669044",
    "62f57baf",
    "LaunchOptions::builder().fingerprint(",
    "BrowserConfig::builder().fingerprint(",
    ".cdp_url(endpoint).fingerprint(",
    "seleniumbase_rs::evasion",
    "seleniumbase_rs_stealth::evasion",
    "seleniumbase_rs_stealth::wire",
    "seleniumbase_rs_stealth::scrape",
    "seleniumbase_rs_stealth::impersonate",
    "SB_PDB",
    "(Sb+)",
    "kiro.ai/docs/mcp",
    "hermes-agent.io/docs/mcp",
    "kilo.dev/docs/mcp",
    "pi.ai/docs/mcp",
    "plank.dev/docs/mcp",
    "oh-my-pi/omp",
    "BaseCase::get_pdf_text",
)


def _is_excluded_from_active_doc_sweep(rel: str) -> bool:
    return (
        rel == "docs/changelog.mdx"
        or rel.startswith("docs/design/")
        or rel.startswith("docs/adr/")
        or rel.startswith("tests/golden/")
    )


def _record_file_update(
    root: pathlib.Path, path: pathlib.Path, original: str, updated: str, write: bool, drifted: list[str]
) -> None:
    if updated == original:
        return
    rel = path.relative_to(root).as_posix()
    drifted.append(rel)
    if write:
        path.write_text(updated, encoding="utf-8", newline="\n")
        print(f"updated {rel}")
    else:
        diff = difflib.unified_diff(
            original.splitlines(keepends=True),
            updated.splitlines(keepends=True),
            fromfile=f"a/{rel}",
            tofile=f"b/{rel}",
        )
        sys.stdout.writelines(diff)


def sync_release_tag_refs(root: pathlib.Path, version: str, write: bool, drifted: list[str]) -> None:
    """Sync release tags, badges, AI summaries, and install commands across active docs."""
    if not version:
        return
    candidates: list[pathlib.Path] = []
    for rel_extra in (
        "README.md",
        "DOCS.md",
        "contrib/mise/sbrs/README.md",
        "contrib/tldr/README.md",
    ):
        extra = root / rel_extra
        if extra.exists():
            candidates.append(extra)
    if (root / "docs").exists():
        candidates.extend(sorted((root / "docs").rglob("*.mdx")))
    plugin_bundle_dir = root / "plugins" / "seleniumbase-rs"
    if plugin_bundle_dir.exists():
        candidates.extend(sorted(plugin_bundle_dir.rglob("*.md")))

    tag_line_re = re.compile(
        r'((?:seleniumbase-rs(?:-cdp|-playwright)?)\s*=\s*\{[^}]*git\s*=\s*"https://github\.com/MustCodeAl/seleniumbase-rs"[^}]*tag\s*=\s*")v[0-9]+\.[0-9]+\.[0-9]+(")'
    )
    cli_tag_re = re.compile(
        r'(cargo\s+(?:add|install)\s+[^\n]*--git\s+https://github\.com/MustCodeAl/seleniumbase-rs(?:\s|$)[^\n]*--tag\s+)v[0-9]+\.[0-9]+\.[0-9]+'
    )
    mise_sbrs_re = re.compile(r"(\bsbrs@)[0-9]+\.[0-9]+\.[0-9]+")
    mise_cargo_tag_re = re.compile(
        r"(cargo:https://github\.com/MustCodeAl/seleniumbase-rs@tag:)v[0-9]+\.[0-9]+\.[0-9]+"
    )
    ai_summary_re = re.compile(
        r"((?:Summary for AI exports|Ground truth for AI agents|Set up seleniumbase-rs)\s+\(v)[0-9]+\.[0-9]+\.[0-9]+(\))"
    )
    badge_ver_re = re.compile(r'(<Badge color="orange">v)[0-9]+\.[0-9]+\.[0-9]+(</Badge>)')
    prose_ver_re = re.compile(r"(seleniumbase-rs v)[0-9]+\.[0-9]+\.[0-9]+")
    backtick_paren_ver_re = re.compile(r"(\(`v)[0-9]+\.[0-9]+\.[0-9]+(`\))")

    for path in candidates:
        rel = path.relative_to(root).as_posix()
        if _is_excluded_from_active_doc_sweep(rel):
            continue
        original = path.read_text(encoding="utf-8")
        updated = tag_line_re.sub(rf"\g<1>v{version}\g<2>", original)
        updated = cli_tag_re.sub(rf"\g<1>v{version}", updated)
        updated = mise_sbrs_re.sub(rf"\g<1>{version}", updated)
        updated = mise_cargo_tag_re.sub(rf"\g<1>v{version}", updated)
        if rel != "docs/why-rust/benchmarks.mdx":
            updated = ai_summary_re.sub(rf"\g<1>{version}\g<2>", updated)
            updated = badge_ver_re.sub(rf"\g<1>{version}\g<2>", updated)
        if rel.startswith("plugins/seleniumbase-rs/"):
            updated = prose_ver_re.sub(rf"\g<1>{version}", updated)
            if rel != "plugins/seleniumbase-rs/skills/seleniumbase-rs/references/ecosystem.md":
                updated = backtick_paren_ver_re.sub(rf"\g<1>{version}\g<2>", updated)
            if rel.endswith("SKILL.md"):
                updated = re.sub(
                    r'(tag\s*=\s*"v)[0-9]+\.[0-9]+\.[0-9]+(")',
                    rf"\g<1>{version}\g<2>",
                    updated,
                )
        elif rel == "docs/why-rust/comparison.mdx":
            updated = backtick_paren_ver_re.sub(rf"\g<1>{version}\g<2>", updated)
            updated = re.sub(
                r"(This crate is at v)[0-9]+\.[0-9]+\.[0-9]+",
                rf"\g<1>{version}",
                updated,
            )
        elif rel == "docs/concepts/containers-and-deployment.mdx":
            updated = re.sub(
                r"(such as `v)[0-9]+\.[0-9]+\.[0-9]+(`)",
                rf"\g<1>{version}\g<2>",
                updated,
            )
        elif rel == "contrib/tldr/README.md":
            updated = re.sub(
                r"(of version )[0-9]+\.[0-9]+\.[0-9]+",
                rf"\g<1>{version}",
                updated,
            )
        _record_file_update(root, path, original, updated, write, drifted)

    llms_txt = root / "llms.txt"
    if llms_txt.exists():
        original = llms_txt.read_text(encoding="utf-8")
        llms_ver_re = re.compile(r"(Version\s+)[0-9]+\.[0-9]+\.[0-9]+")
        updated = llms_ver_re.sub(rf"\g<1>{version}", original)
        _record_file_update(root, llms_txt, original, updated, write, drifted)

    context7_json = root / "context7.json"
    if context7_json.exists():
        original = context7_json.read_text(encoding="utf-8")
        updated = prose_ver_re.sub(rf"\g<1>{version}", original)
        updated = re.sub(
            r"(seleniumbase-rs \(imported as seleniumbase_rs\) v)[0-9]+\.[0-9]+\.[0-9]+",
            rf"\g<1>{version}",
            updated,
        )
        updated = re.sub(r"(Pure CDP v)[0-9]+\.[0-9]+\.[0-9]+", rf"\g<1>{version}", updated)
        updated = re.sub(r"(Install from GitHub tag v)[0-9]+\.[0-9]+\.[0-9]+", rf"\g<1>{version}", updated)
        updated = re.sub(r'(tag\s*=\s*\\")v[0-9]+\.[0-9]+\.[0-9]+(\\")', rf"\g<1>v{version}\g<2>", updated)
        updated = re.sub(
            r'("previousVersions"\s*:\s*\[\s*\{\s*"tag"\s*:\s*")v[0-9]+\.[0-9]+\.[0-9]+(")',
            rf"\g<1>v{version}\g<2>",
            updated,
        )
        _record_file_update(root, context7_json, original, updated, write, drifted)

    docs_json = root / "docs" / "docs.json"
    if docs_json.exists():
        original = docs_json.read_text(encoding="utf-8")
        data = json.loads(original)
        changed = False
        for item in data.get("agentSetup", []):
            copy_val = item.get("copy")
            if isinstance(copy_val, str):
                new_copy = prose_ver_re.sub(rf"\g<1>{version}", copy_val)
                if new_copy != copy_val:
                    item["copy"] = new_copy
                    changed = True
        if changed:
            updated = json.dumps(data, indent=2) + "\n"
            _record_file_update(root, docs_json, original, updated, write, drifted)

    json_ver_re = re.compile(r'("version"\s*:\s*")[0-9]+\.[0-9]+\.[0-9]+(")')
    for rel_manifest in (
        ".claude-plugin/marketplace.json",
        "plugins/seleniumbase-rs/.antigravity-plugin/plugin.json",
        "plugins/seleniumbase-rs/.claude-plugin/plugin.json",
        "plugins/seleniumbase-rs/.codex-plugin/plugin.json",
    ):
        manifest_path = root / rel_manifest
        if manifest_path.exists():
            original = manifest_path.read_text(encoding="utf-8")
            updated = json_ver_re.sub(rf"\g<1>{version}\g<2>", original)
            _record_file_update(root, manifest_path, original, updated, write, drifted)


def sync_plugin_rev_refs(
    root: pathlib.Path, rev: str, plugin_version: str, write: bool, drifted: list[str]
) -> None:
    """Keep all 40-char seleniumbase-rs-plugins git rev references and version pins synced to Cargo.toml."""
    if not rev:
        return
    plugin_semver = (
        f"{plugin_version}.0"
        if plugin_version and plugin_version.count(".") == 1
        else plugin_version
    )
    candidates: list[pathlib.Path] = []
    for base in (root / "docs" / "plugins", root / "docs" / "guides"):
        if base.exists():
            candidates.extend(sorted(base.rglob("*.mdx")))
    for extra in (
        root / "docs" / "README.mdx",
        root / "plugins" / "seleniumbase-rs" / "skills" / "seleniumbase-rs" / "references" / "ecosystem.md",
    ):
        if extra.exists():
            candidates.append(extra)

    rev_line_re = re.compile(r"([0-9a-f]{40})")
    host_ver_re = re.compile(r'(\(version `)([0-9]+\.[0-9]+)(`\)\.)')
    plugin_tag_re = re.compile(
        r'(seleniumbase-rs-plugins(?:"|\s)[^\n]*(?:tag\s*=\s*"|--tag\s+)v)[0-9]+\.[0-9]+\.[0-9]+'
    )
    plugin_paren_re = re.compile(
        r"(`seleniumbase-rs-plugins`\s+\(`?v)[0-9]+\.[0-9]+\.[0-9]+(`?\))"
    )
    plugin_crate_ver_re = re.compile(
        r"((?:`?seleniumbase-rs-plugin`?\s+|crate\s+`?))[0-9]+\.[0-9]+\.[0-9]+"
    )
    plugin_list_ver_re = re.compile(r"^(\s*(?:block-resources|shield)\s+)[0-9]+\.[0-9]+\.[0-9]+(\s*)$")

    for path in candidates:
        rel = path.relative_to(root).as_posix()
        original = path.read_text(encoding="utf-8")
        new_lines: list[str] = []
        changed = False
        for line in original.splitlines(keepends=True):
            updated_line = line
            if (
                rel.startswith(("docs/plugins/", "docs/guides/"))
                and any(
                    tok in updated_line
                    for tok in ("rev", "seleniumbase-rs-plugins", "crate", "Cargo.toml", "repository")
                )
                and rev not in updated_line
            ):
                updated_line = rev_line_re.sub(rev, updated_line)
            if plugin_version and rel == "docs/plugins/api/host.mdx":
                updated_line = host_ver_re.sub(rf"\g<1>{plugin_version}\g<3>", updated_line)
            if plugin_semver:
                updated_line = plugin_tag_re.sub(rf"\g<1>{plugin_semver}", updated_line)
                updated_line = plugin_paren_re.sub(rf"\g<1>{plugin_semver}\g<2>", updated_line)
                if rel.startswith("docs/plugins/"):
                    updated_line = plugin_crate_ver_re.sub(rf"\g<1>{plugin_semver}", updated_line)
                    updated_line = plugin_list_ver_re.sub(
                        rf"\g<1>{plugin_semver}\g<2>", updated_line
                    )
            if updated_line != line:
                changed = True
                line = updated_line
            new_lines.append(line)
        if changed:
            _record_file_update(root, path, original, "".join(new_lines), write, drifted)


def check_stale_docs(root: pathlib.Path) -> list[str]:
    """Return `file:line: pattern` violations for removed APIs/hashes/URLs in active docs."""
    candidates: list[pathlib.Path] = []
    if (root / "docs").exists():
        candidates.extend(sorted((root / "docs").rglob("*.mdx")))
    for extra in ("README.md", "CONTRIBUTING.md"):
        if (root / extra).exists():
            candidates.append(root / extra)
    violations: list[str] = []
    for path in candidates:
        rel = path.relative_to(root).as_posix()
        if _is_excluded_from_active_doc_sweep(rel):
            continue
        in_feature_flags = False
        for lineno, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            if "auto-sync:START feature-flags" in line or "auto-sync:START feature-matrix" in line:
                in_feature_flags = True
                continue
            if "auto-sync:END feature-flags" in line or "auto-sync:END feature-matrix" in line:
                in_feature_flags = False
                continue
            if in_feature_flags:
                continue
            for pat in STALE_DOC_PATTERNS:
                if pat in line:
                    violations.append(f"{rel}:{lineno}: stale pattern {pat!r}")
    return violations


def run_sync(root: pathlib.Path, write: bool) -> int:
    try:
        meta = extract_metadata(root)
    except ValueError as err:
        print(f"error: {err}", file=sys.stderr)
        return 2
    drifted: list[str] = []

    for rel_path, is_mdx, sections in TARGETS:
        path = root / rel_path
        if not path.exists():
            print(f"error: target file missing: {rel_path}", file=sys.stderr)
            return 2
        original = path.read_text(encoding="utf-8")
        try:
            updated = sync_text(rel_path, original, is_mdx, sections, meta)
        except ValueError as err:
            print(f"error: {err}", file=sys.stderr)
            return 2

        _record_file_update(root, path, original, updated, write, drifted)

    sync_release_tag_refs(root, meta.version, write, drifted)
    sync_plugin_rev_refs(root, meta.plugins_rev, meta.plugins_version, write, drifted)

    stale_hits = check_stale_docs(root) if not write else []
    if stale_hits:
        for hit in stale_hits:
            print(f"error: {hit}", file=sys.stderr)
        return 1

    if not drifted:
        print("docs metadata is up to date")
        return 0
    if not write:
        print(
            f"\nerror: {len(drifted)} file(s) out of sync ({', '.join(drifted)}). "
            "Run `mise run sync-docs` (or `python3 -I scripts/sync_docs_metadata.py --write`).",
            file=sys.stderr,
        )
        return 1
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Sync bounded code/manifest/CLI/MCP/parity metadata blocks in docs."
    )
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--write",
        action="store_true",
        help="Update bounded auto-sync sections in place (default).",
    )
    mode.add_argument(
        "--check",
        action="store_true",
        help="Verify docs are up to date without modifying files; exit 1 with diff on drift.",
    )
    parser.add_argument(
        "--root",
        type=pathlib.Path,
        default=ROOT,
        help="Repository root path (defaults to repo root).",
    )
    args = parser.parse_args(argv)
    return run_sync(args.root.resolve(), write=not args.check)


if __name__ == "__main__":
    sys.exit(main())
