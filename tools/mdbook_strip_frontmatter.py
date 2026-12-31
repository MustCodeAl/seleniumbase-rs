#!/usr/bin/env python3
# /// script
# requires-python = ">=3.12"
# dependencies = []
# ///
"""mdBook preprocessor that drops the YAML front matter Docs7 needs.

Docs7 reads a page's title from front matter (`---` / `title: ...` / `---`);
mdBook would print it as a rule and a heading. book.toml runs this before the
HTML renderer (`python3 -I tools/mdbook_strip_frontmatter.py`), so it stays
stdlib-only.
"""

from __future__ import annotations

import json
import re
import sys
from typing import Any

FRONT_MATTER = re.compile(r"\A---\r?\n.*?\r?\n---\r?\n(?:\r?\n)?", re.DOTALL)


def strip(items: list[Any]) -> None:
    """Recursively remove leading YAML front matter from mdBook chapters."""
    for item in items:
        chapter = item.get("Chapter") if isinstance(item, dict) else None
        if isinstance(chapter, dict):
            content = chapter.get("content")
            if isinstance(content, str):
                chapter["content"] = FRONT_MATTER.sub("", content, count=1)
            sub_items = chapter.get("sub_items")
            if isinstance(sub_items, list):
                strip(sub_items)


def main(argv: list[str] | None = None) -> int:
    """Run the mdBook preprocessor protocol on stdin/stdout."""
    args = sys.argv[1:] if argv is None else argv
    if args and args[0] == "supports":
        return 0
    _context, book = json.load(sys.stdin)
    sections = book.get("items") or book.get("sections") or []
    if isinstance(sections, list):
        strip(sections)
    json.dump(book, sys.stdout)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
