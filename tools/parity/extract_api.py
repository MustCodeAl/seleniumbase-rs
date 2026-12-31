#!/usr/bin/env python3
# /// script
# requires-python = ">=3.12"
# dependencies = [
#   "boltons>=25.0.0",
#   "click>=8.1.0",
#   "plumbum>=1.9.0",
#   "typer>=0.15.0",
# ]
# ///
"""Extract the public API of upstream SeleniumBase into a stable JSON file.

Usage:
    uv run --script tools/parity/extract_api.py \
        --seleniumbase PATH/TO/SeleniumBase \
        --mcp PATH/TO/seleniumbase-mcp \
        --out parity/upstream-api.json

The output is sorted and byte-stable, so a diff of the file between two
upstream releases is the list of what changed.
"""

from __future__ import annotations

import ast
import json
import pathlib
import re
import sys
from typing import Annotated, Any

import click
import typer
from boltons.fileutils import atomic_save
from plumbum import ProcessExecutionError, local


def parse(path: pathlib.Path) -> ast.Module:
    return ast.parse(path.read_text(encoding="utf-8"), filename=str(path))


def params(func: ast.FunctionDef | ast.AsyncFunctionDef) -> list[str]:
    args = func.args
    names = [a.arg for a in args.posonlyargs + args.args + args.kwonlyargs]
    if args.vararg:
        names.append("*" + args.vararg.arg)
    if args.kwarg:
        names.append("**" + args.kwarg.arg)
    return [n for n in names if n not in ("self", "cls")]


def class_methods(path: pathlib.Path, class_name: str) -> list[dict[str, Any]]:
    """Public methods of one class, sorted by name."""
    for node in parse(path).body:
        if isinstance(node, ast.ClassDef) and node.name == class_name:
            found = {
                item.name: params(item)
                for item in node.body
                if isinstance(item, (ast.FunctionDef, ast.AsyncFunctionDef))
                and not item.name.startswith("_")
            }
            return [{"name": n, "params": found[n]} for n in sorted(found)]
    raise SystemExit(f"class {class_name} not found in {path}")


def function_params(path: pathlib.Path, function_name: str) -> list[str]:
    for node in parse(path).body:
        if isinstance(node, ast.FunctionDef) and node.name == function_name:
            return sorted(params(node))
    raise SystemExit(f"function {function_name} not found in {path}")


def cli_commands(path: pathlib.Path) -> list[str]:
    """Commands the `seleniumbase` / `sbase` console script dispatches on."""
    text = path.read_text(encoding="utf-8")
    names = set(re.findall(r'command\s*==\s*"([a-z][a-z0-9-]*)"', text))
    for group in re.findall(r"command\s+in\s+[\(\[]([^\)\]]*)[\)\]]", text):
        names.update(re.findall(r'"([a-z][a-z0-9-]*)"', group))
    return sorted(names)


def pytest_options(path: pathlib.Path) -> list[str]:
    """Option strings registered with `parser.addoption(...)` or a group."""
    options: set[str] = set()
    for node in ast.walk(parse(path)):
        if (
            isinstance(node, ast.Call)
            and isinstance(node.func, ast.Attribute)
            and node.func.attr == "addoption"
        ):
            for arg in node.args:
                if (
                    isinstance(arg, ast.Constant)
                    and isinstance(arg.value, str)
                    and arg.value.startswith("--")
                ):
                    options.add(arg.value)
    return sorted(options)


def mcp_tools(path: pathlib.Path) -> list[dict[str, Any]]:
    """Functions registered with `@mcp.tool(...)`, with their parameters."""
    tools: dict[str, list[str]] = {}
    for node in parse(path).body:
        if not isinstance(node, ast.FunctionDef):
            continue
        for decorator in node.decorator_list:
            target = decorator.func if isinstance(decorator, ast.Call) else decorator
            if (
                isinstance(target, ast.Attribute)
                and target.attr == "tool"
                and isinstance(target.value, ast.Name)
                and target.value.id == "mcp"
            ):
                tools[node.name] = params(node)
    return [{"name": n, "params": tools[n]} for n in sorted(tools)]


def git_head(path: pathlib.Path) -> str | None:
    try:
        out = local["git"]["-C", str(path), "rev-parse", "HEAD"]()
        return out.strip() or None
    except (OSError, ProcessExecutionError):
        return None


def version(path: pathlib.Path) -> str | None:
    text = (path / "seleniumbase" / "__version__.py").read_text(encoding="utf-8")
    match = re.search(r'__version__\s*=\s*"([^"]+)"', text)
    return match.group(1) if match else None


app = typer.Typer(
    add_completion=False,
    help="Extract the public API of upstream SeleniumBase into a stable JSON file.",
)


@app.command()
def cli(
    seleniumbase: Annotated[
        pathlib.Path,
        typer.Option("--seleniumbase", help="Path to the SeleniumBase checkout."),
    ],
    mcp: Annotated[
        pathlib.Path,
        typer.Option("--mcp", help="Path to the seleniumbase-mcp checkout."),
    ],
    out: Annotated[
        pathlib.Path,
        typer.Option("--out", help="Output JSON path."),
    ],
) -> int:
    api: dict[str, Any] = {
        "seleniumbase": {
            "version": version(seleniumbase),
            "commit": git_head(seleniumbase),
        },
        "seleniumbase_mcp": {"commit": git_head(mcp)},
        "basecase": class_methods(
            seleniumbase / "seleniumbase/fixtures/base_case.py", "BaseCase"
        ),
        "cdp": class_methods(
            seleniumbase / "seleniumbase/core/sb_cdp.py", "CDPMethods"
        ),
        "driver": class_methods(
            seleniumbase / "seleniumbase/core/sb_driver.py", "DriverMethods"
        ),
        "cli": cli_commands(seleniumbase / "seleniumbase/console_scripts/run.py"),
        "options": {
            "pytest": pytest_options(
                seleniumbase / "seleniumbase/plugins/pytest_plugin.py"
            ),
            "sb_kwargs": function_params(
                seleniumbase / "seleniumbase/plugins/sb_manager.py", "SB"
            ),
            "driver_kwargs": function_params(
                seleniumbase / "seleniumbase/plugins/driver_manager.py", "Driver"
            ),
        },
        "mcp": {
            "cdp": mcp_tools(mcp / "cdp_server.py"),
            "driver": mcp_tools(mcp / "driver_server.py"),
            "sb": mcp_tools(mcp / "sb_server.py"),
        },
    }
    out.parent.mkdir(parents=True, exist_ok=True)
    rendered = json.dumps(api, indent=2, sort_keys=True) + "\n"
    with atomic_save(str(out), text_mode=False, overwrite=True) as fh:
        fh.write(rendered.encode("utf-8"))
    counts = {
        "basecase": len(api["basecase"]),
        "cdp": len(api["cdp"]),
        "driver": len(api["driver"]),
        "cli": len(api["cli"]),
        "pytest options": len(api["options"]["pytest"]),
        "mcp tools": sum(len(v) for v in api["mcp"].values()),
    }
    print(", ".join(f"{k}={v}" for k, v in counts.items()), file=sys.stderr)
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
