#!/usr/bin/env python3
# /// script
# requires-python = ">=3.12"
# dependencies = [
#   "boltons>=25.0.0",
#   "click>=8.1.0",
#   "typer>=0.15.0",
# ]
# ///
"""Write docs/changelog.mdx, a Docs7 changelog page, from CHANGELOG.md.

Each release section of CHANGELOG.md becomes one <Update> block whose tags come
from the headings inside it: Added and Changed give "New", Fixed gives "Fix",
and a Removed heading, or the word BREAKING anywhere in the section, gives
"Breaking".

Usage:
    uv run --script tools/docs7_changelog.py            # write docs/changelog.mdx
    uv run --script tools/docs7_changelog.py --check    # verify up to date
"""

from __future__ import annotations

import difflib
import json
import re
import sys
from pathlib import Path
from typing import Annotated

import click
import typer
from boltons.fileutils import atomic_save

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "CHANGELOG.md"
OUT = ROOT / "docs" / "changelog.mdx"
DOCS_JSON = ROOT / "docs" / "docs.json"
REPO = "https://github.com/MustCodeAl/seleniumbase-rs"

RELEASE = re.compile(
    r"^## \[?(?P<version>[^\]\s]+)\]?(?: - (?P<date>\d{4}-\d{2}-\d{2}))?\s*$"
)
LINK_DEFINITION = re.compile(r"^\[[^\]]+\]: \S+\s*$")
FENCE = re.compile(r"^\s*(```|~~~)")
INLINE = re.compile(r"(`[^`\n]*`)")
AUTOLINK = re.compile(r"<(https?://[^>\s]+)>")
LINK = re.compile(r"\]\(([^)\s]+)\)")


def sections(text):
    """(version, date, body lines) for each release, in file order."""
    found = []
    current = None
    for line in text.splitlines():
        match = RELEASE.match(line)
        if match:
            current = (match["version"], match["date"], [])
            found.append(current)
        elif current is not None and not LINK_DEFINITION.match(line):
            current[2].append(line)
    return found


def tags(body):
    """The Update tags for the headings (and BREAKING marks) in a section."""
    text = "\n".join(body)
    headings = set(re.findall(r"^### (\w+)", text, re.MULTILINE))
    found = []
    if headings & {"Added", "Changed"}:
        found.append("New")
    if "Fixed" in headings:
        found.append("Fix")
    if "Removed" in headings or "BREAKING" in text:
        found.append("Breaking")
    return found


def _load_redirects(docs_json: Path = DOCS_JSON):
    if not docs_json.exists():
        return {}
    data = json.loads(docs_json.read_text(encoding="utf-8"))
    return {r["source"]: r["destination"] for r in data.get("redirects", [])}


REDIRECTS = _load_redirects()
STATIC_DOC_ROUTES = {
    "": "/",
    "README": "/",
    "README.md": "/",
    "SUMMARY": "/SUMMARY",
    "SUMMARY.md": "/SUMMARY",
    "CONTRIBUTING": "/contributing/overview",
    "CONTRIBUTING.md": "/contributing/overview",
    "DEVELOPER_GUIDE": "/contributing/developer-guide",
    "DEVELOPER_GUIDE.md": "/contributing/developer-guide",
    "UPSTREAM_SYNC": "/contributing/releasing-and-ci#syncing-with-upstream-seleniumbase",
    "UPSTREAM_SYNC.md": "/contributing/releasing-and-ci#syncing-with-upstream-seleniumbase",
}


def fix_link(
    target, *, docs_root: Path | None = None, redirects: dict[str, str] | None = None
):
    """A link target that works from the changelog page, or None to drop the link.

    Every entry sits inside an <Update> component, where Docs7 does not rewrite
    `x.md` links (they would open the raw file), so a docs page becomes its site
    route via docs/docs.json redirects when moved.
    """
    if re.match(r"https?://", target) or target.startswith("#"):
        return target
    if target.startswith("docs/"):
        resolved_docs = docs_root if docs_root is not None else (ROOT / "docs")
        active_redirects = REDIRECTS if redirects is None else redirects
        raw_page, _, anchor = target[len("docs/") :].partition("#")
        redirect_anchor = ""
        if raw_page.rstrip("/") in STATIC_DOC_ROUTES:
            route = STATIC_DOC_ROUTES[raw_page.rstrip("/")]
        else:
            page = (
                raw_page[:-3]
                if raw_page.endswith(".md")
                else raw_page[:-4]
                if raw_page.endswith(".mdx")
                else raw_page
            )
            route = f"/{page.strip('/')}" if page.strip("/") else "/"
            for _ in range(4):
                route_base, _, route_frag = route.partition("#")
                if route_frag and not redirect_anchor:
                    redirect_anchor = route_frag
                if route_base in active_redirects:
                    route = active_redirects[route_base]
                else:
                    break
        route_path, _, final_frag = route.partition("#")
        if final_frag and not redirect_anchor:
            redirect_anchor = final_frag
        doc_rel = route_path.lstrip("/")
        if route_path != "/" and not (
            (resolved_docs / f"{doc_rel}.md").exists()
            or (resolved_docs / f"{doc_rel}.mdx").exists()
        ):
            return None
        chosen_anchor = anchor or redirect_anchor
        return route_path + (f"#{chosen_anchor}" if chosen_anchor else "")
    return None


def prose(
    segment, *, docs_root: Path | None = None, redirects: dict[str, str] | None = None
):
    """MDX-safe prose: no autolinks, no bare braces or angle brackets."""
    segment = AUTOLINK.sub(r"\1", segment)

    def relink(match):
        fixed = fix_link(match[1], docs_root=docs_root, redirects=redirects)
        return f"]({fixed})" if fixed else "]()"

    segment = LINK.sub(relink, segment)
    # A link whose target could not be kept becomes plain text.
    segment = re.sub(r"\[([^\]]+)\]\(\)", r"\1", segment)
    segment = segment.replace("{", "&#123;").replace("}", "&#125;")
    return segment.replace("<", "&lt;")


def clean(
    body, *, docs_root: Path | None = None, redirects: dict[str, str] | None = None
):
    """Escape prose outside code, indent nothing, and trim blank edges."""
    out = []
    fenced = False
    for line in body:
        if FENCE.match(line):
            fenced = not fenced
            out.append(line)
        elif fenced:
            out.append(line)
        else:
            parts = INLINE.split(line)
            out.append(
                "".join(
                    p
                    if p.startswith("`")
                    else prose(p, docs_root=docs_root, redirects=redirects)
                    for p in parts
                )
            )
    while out and not out[0].strip():
        out.pop(0)
    while out and not out[-1].strip():
        out.pop()
    return out


def tag_of(version):
    """The git tag of a released version: 0.5.1 and v0.5.1 both give v0.5.1."""
    return version if version.startswith("v") else f"v{version}"


def downloads(tag):
    """One line of links to a release: its page and the two source archives."""
    return (
        f"**Downloads:** [Release notes]({REPO}/releases/tag/{tag}) · "
        f"[Source (.zip)]({REPO}/archive/refs/tags/{tag}.zip) · "
        f"[Source (.tar.gz)]({REPO}/archive/refs/tags/{tag}.tar.gz)"
    )


def latest(tag):
    """Cards for the newest release and the command that installs it."""
    return [
        f"## Latest release: {tag}",
        "",
        "<Columns cols={3}>",
        "",
        f'<Card title="Release notes" icon="github" color="#1a85d4" href="{REPO}/releases/tag/{tag}">',
        f"  {tag} on GitHub.",
        "</Card>",
        "",
        f'<Card title="Source (.zip)" icon="file-zipper" color="#199f43" href="{REPO}/archive/refs/tags/{tag}.zip">',
        "  The source of this release as a zip archive.",
        "</Card>",
        "",
        f'<Card title="Source (.tar.gz)" icon="box-archive" color="#d47628" href="{REPO}/archive/refs/tags/{tag}.tar.gz">',
        "  The source of this release as a tarball.",
        "</Card>",
        "",
        "</Columns>",
        "",
        "Install the prebuilt binaries (`mise`, `cargo binstall`, or the release archives) or build the command line from the tag:",
        "",
        "```bash Terminal",
        f"cargo install --git {REPO} --tag {tag} seleniumbase-rs-cli",
        "```",
        "",
        "## All releases",
        "",
    ]


def render(
    releases, *, docs_root: Path | None = None, redirects: dict[str, str] | None = None
):
    released = [version for version, date, _ in releases if date]
    latest_label = tag_of(released[0]) if released else "Unreleased"
    lines = [
        "---",
        'title: "Changelog"',
        "---",
        "",
        '<Visibility for="agents">',
        "",
        (
            f"Summary for AI exports (Changelog): Release history for `seleniumbase-rs` "
            f"(latest release: `{latest_label}`), generated from `CHANGELOG.md` by "
            "`tools/docs7_changelog.py`. Versions follow Semantic Versioning and track "
            "upstream Python SeleniumBase 4.60.4 parity, Pure CDP (`sb_cdp`), WebDriver "
            "(`BaseCase`), CLI (`sbrs`), and MCP (`sbrs-mcp`) changes."
        ),
        "",
        "</Visibility>",
        "",
        "Generated from `CHANGELOG.md` by `tools/docs7_changelog.py`. The versions follow",
        "Semantic Versioning.",
        "",
    ]
    if released:
        lines += latest(tag_of(released[0]))
    for version, date, body in releases:
        label = date or "Unreleased"
        description = version if date else "Next release"
        if date and not version.startswith("v"):
            description = f"v{version}"
        tag_list = ", ".join(f'"{t}"' for t in tags(body))
        lines += [
            f'<Update label="{label}" description="{description}" tags={{[{tag_list}]}}>',
            "",
        ]
        if date:
            lines += [downloads(tag_of(version)), ""]
        lines += clean(body, docs_root=docs_root, redirects=redirects)
        lines += ["", "</Update>", ""]
    return "\n".join(lines)


def sync_changelog(
    source: Path = SOURCE,
    out: Path = OUT,
    *,
    check: bool = False,
    docs_json: Path | None = None,
) -> int:
    """Render `source` into `out`, or compare against `out` when `check=True`."""
    if not source.is_file():
        print(f"error: changelog source missing: {source}", file=sys.stderr)
        return 2
    docs_root = out.parent
    resolved_docs_json = (
        docs_json if docs_json is not None else (docs_root / "docs.json")
    )
    redirects = (
        _load_redirects(resolved_docs_json) if resolved_docs_json.exists() else {}
    )
    releases = sections(source.read_text(encoding="utf-8"))
    rendered = render(releases, docs_root=docs_root, redirects=redirects)
    if check:
        if not out.is_file():
            print(f"error: generated changelog missing: {out}", file=sys.stderr)
            return 1
        current = out.read_text(encoding="utf-8")
        if current != rendered:
            diff = difflib.unified_diff(
                current.splitlines(keepends=True),
                rendered.splitlines(keepends=True),
                fromfile=f"a/{out.name}",
                tofile=f"b/{out.name}",
            )
            sys.stdout.writelines(diff)
            print(
                f"error: {out} is out of date with {source}. "
                "Run `python3 -I tools/docs7_changelog.py`.",
                file=sys.stderr,
            )
            return 1
        print(f"{out.name} is up to date ({len(releases)} releases)")
        return 0
    out.parent.mkdir(parents=True, exist_ok=True)
    with atomic_save(str(out), text_mode=False, overwrite=True) as fh:
        fh.write(rendered.encode("utf-8"))
    print(f"wrote {out} ({len(releases)} releases)")
    return 0


app = typer.Typer(
    add_completion=False,
    help="Render or verify docs/changelog.mdx from CHANGELOG.md.",
)


@app.command()
def cli(
    write: Annotated[
        bool,
        typer.Option("--write", help="Write rendered changelog to --out (default)."),
    ] = False,
    check: Annotated[
        bool,
        typer.Option(
            "--check",
            help="Verify --out matches --source without writing; exit 1 on drift.",
        ),
    ] = False,
    source: Annotated[
        Path,
        typer.Option("--source", help="Input CHANGELOG.md path."),
    ] = SOURCE,
    out: Annotated[
        Path,
        typer.Option("--out", help="Output docs/changelog.mdx path."),
    ] = OUT,
) -> int:
    if write and check:
        print("error: --write and --check are mutually exclusive", file=sys.stderr)
        return 2
    return sync_changelog(source=source, out=out, check=check)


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
