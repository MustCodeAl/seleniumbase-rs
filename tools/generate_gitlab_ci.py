#!/usr/bin/env python3
# /// script
# requires-python = ">=3.12"
# dependencies = [
#   "boltons>=25.0.0",
#   "click>=8.1.0",
#   "plumbum>=1.9.0",
#   "tomlkit>=0.13.0",
#   "typer>=0.15.0",
# ]
# ///
"""Generate GitLab CI pipelines that run a mise task or `mise upgrade --pr`.

GitLab CI port of `jdx/mise`'s `src/cli/generate/github_action.rs` (`mise generate
github-action`). Supports both:

  1. Standard CI mode (default): prints or writes a `.gitlab-ci.yml` job using the
     official `ghcr.io/jdx/mise` image, project-local `.mise/` caching, and
     `mise run <task>`.
  2. Upgrade MR mode (`--upgrade-pr`): prints or writes the `mise-upgrade` (and
     optional `mise-rebase` webhook trigger) GitLab CI jobs that run
     `mise upgrade --pr` on schedule, manual web runs, conflict-rebuilding pushes
     to the default branch, and ticked rebase boxes.
"""

from __future__ import annotations

import dataclasses
import pathlib
import re
import sys
from typing import Annotated

import click
import tomlkit
import typer
from boltons.fileutils import atomic_save
from plumbum import ProcessExecutionError, local

DEFAULT_IMAGE = "ghcr.io/jdx/mise:2026.12.21-debian"
WEEKLY_CRON = "0 6 * * 1"
DAILY_CRON = "0 6 * * *"
DEFAULT_BRANCH_PREFIX = "mise/upgrade-"
DEFAULT_BRANCH = "mise/upgrade"
REBASE_MARKER = "<!-- mise rebase -->"
DEFAULT_TOKEN_VAR = "MISE_GITLAB_TOKEN"
VALID_VAR_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")
VALID_BRANCH_RE = re.compile(r"^[A-Za-z0-9._/-]+$")


@dataclasses.dataclass(frozen=True)
class UpgradeGroupsConfig:
    has_groups: bool = False
    branch_prefix: str | None = None
    dashboard: bool = False


def _atomic_write(path: pathlib.Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with atomic_save(str(path), text_mode=False, overwrite=True) as fh:
        fh.write(content.encode("utf-8"))


def _git_root(cwd: pathlib.Path | None = None) -> pathlib.Path:
    root_dir = cwd or pathlib.Path.cwd()
    try:
        git = local["git"]
        out = git["-C", str(root_dir), "rev-parse", "--show-toplevel"]()
        resolved = out.strip()
        if resolved:
            return pathlib.Path(resolved)
    except (OSError, ProcessExecutionError):
        pass
    return root_dir.resolve()


def _current_branch(root: pathlib.Path) -> str:
    try:
        git = local["git"]
        out = git["-C", str(root), "rev-parse", "--abbrev-ref", "HEAD"]().strip()
        if out and out != "HEAD":
            return out
    except (OSError, ProcessExecutionError):
        pass
    return "main"


def _load_upgrade_groups(root: pathlib.Path) -> UpgradeGroupsConfig:
    mise_toml = root / "mise.toml"
    if not mise_toml.is_file():
        return UpgradeGroupsConfig()
    parsed = tomlkit.parse(mise_toml.read_text(encoding="utf-8"))
    upgrade_prs = parsed.get("upgrade_prs")
    if not isinstance(upgrade_prs, dict):
        return UpgradeGroupsConfig()
    raw_prefix = upgrade_prs.get("branch_prefix")
    branch_prefix = str(raw_prefix) if isinstance(raw_prefix, str) else None
    dashboard = bool(upgrade_prs.get("dashboard", False))
    groups = upgrade_prs.get("groups")
    has_groups = isinstance(groups, dict) and len(groups) > 0
    return UpgradeGroupsConfig(
        has_groups=has_groups,
        branch_prefix=branch_prefix,
        dashboard=dashboard,
    )


def _split_globs(raw: str) -> list[str]:
    return [part.strip() for part in raw.split(",") if part.strip()]


def _validate_branch_prefix(prefix: str) -> None:
    if (
        "${" in prefix
        or "$(" in prefix
        or ".." in prefix
        or prefix.startswith("/")
        or not VALID_BRANCH_RE.match(f"{prefix}group")
    ):
        raise ValueError(
            f"upgrade_prs.branch_prefix {prefix!r} does not start a valid Git branch"
        )


def _yaml_quote(text: str) -> str:
    escaped = text.replace("'", "''")
    return f"'{escaped}'"


def generate_ci_yaml(
    *,
    name: str,
    task: str,
    branch: str,
    image: str = DEFAULT_IMAGE,
    has_lockfile: bool = False,
    enable_tools: str | None = None,
    stage: str = "test",
) -> str:
    """Render a standalone `.gitlab-ci.yml` that runs `mise run <task>`."""
    cache_files = "[mise.toml, mise.lock]" if has_lockfile else "[mise.toml]"
    install_cmd = "mise install --locked" if has_lockfile else "mise install"
    enable_line = (
        f"    MISE_ENABLE_TOOLS: {_yaml_quote(enable_tools)}\n" if enable_tools else ""
    )
    return (
        "workflow:\n"
        "  auto_cancel:\n"
        "    on_new_commit: interruptible\n"
        "  rules:\n"
        "    - if: $CI_COMMIT_BRANCH && $CI_OPEN_MERGE_REQUESTS"
        ' && $CI_PIPELINE_SOURCE == "push"\n'
        "      when: never\n"
        '    - if: $CI_PIPELINE_SOURCE == "merge_request_event"\n'
        f'    - if: $CI_COMMIT_BRANCH == "{branch}"\n'
        "    - if: $CI_COMMIT_TAG\n"
        '    - if: $CI_PIPELINE_SOURCE == "web"\n'
        "\n"
        f"{name}:\n"
        f"  stage: {stage}\n"
        f"  image: {image}\n"
        "  interruptible: true\n"
        "  timeout: 10 minutes\n"
        "  variables:\n"
        f"{enable_line}"
        "    MISE_DATA_DIR: $CI_PROJECT_DIR/.mise\n"
        "    MISE_CACHE_DIR: $CI_PROJECT_DIR/.mise/cache\n"
        "  cache:\n"
        "    key:\n"
        f"      prefix: mise-{name}-amd64\n"
        f"      files: {cache_files}\n"
        "    paths:\n"
        "      - .mise/installs/\n"
        "      - .mise/cache/\n"
        "    when: always\n"
        "  before_script:\n"
        "    - mise --version\n"
        f"    - {install_cmd}\n"
        "  script:\n"
        f"    - mise run {task}\n"
    )


def generate_upgrade_mr_yaml(
    *,
    name: str,
    task: str | None,
    deps: bool,
    token_var: str,
    daily_groups: list[str],
    branch_prefix: str | None,
    declared: UpgradeGroupsConfig,
    image: str = DEFAULT_IMAGE,
    rebase_webhook: bool = True,
    stage: str | None = None,
) -> str:
    """Render GitLab CI `mise-upgrade` (+ optional `mise-rebase`) jobs."""
    if declared.has_groups and (deps or task is not None):
        raise ValueError(
            "mise.toml has [upgrade_prs] groups, which set their own dependencies "
            "and verify task; drop --deps and --task"
        )
    if not VALID_VAR_RE.match(token_var):
        raise ValueError(
            f"--token-var {token_var!r}: must contain only letters, digits, and _ "
            "and not start with a digit"
        )
    if task is not None and (
        any(ch.isspace() for ch in task) or "${" in task or "$(" in task
    ):
        raise ValueError(
            f"--task {task!r}: whitespace or variable expansion is not allowed in CI"
        )

    effective_prefix = (
        None
        if task is not None
        else (branch_prefix or declared.branch_prefix or DEFAULT_BRANCH_PREFIX)
    )
    if effective_prefix is None and daily_groups:
        raise ValueError(
            "--daily-group runs groups, and --task asks for one merge request; drop one"
        )
    if effective_prefix is not None:
        _validate_branch_prefix(effective_prefix)

    globs: list[str] = []
    for raw_list in daily_groups:
        if "\n" in raw_list or "\r" in raw_list:
            raise ValueError(f"--daily-group {raw_list!r} contains a newline")
        parts = _split_globs(raw_list)
        if not parts:
            raise ValueError(f"--daily-group {raw_list!r} names no group")
        globs.extend(parts)

    scheduled_extra = ""
    if task is not None:
        deps_flag = " --deps" if deps else ""
        scheduled_extra = f" --bump{deps_flag} --pr-verify {task}"
    if effective_prefix and not effective_prefix.startswith(DEFAULT_BRANCH):
        scheduled_extra += f" --pr-branch-prefix {effective_prefix}"

    stage_line = f"  stage: {stage}\n" if stage else ""
    token_export_line = (
        f'    - export MISE_GITLAB_TOKEN="${{{token_var}:-}}"\n'
        if token_var != DEFAULT_TOKEN_VAR
        else ""
    )

    if globs:
        daily_csv = ",".join(globs)
        upgrade_cmd = (
            "    - |\n"
            "      extra_args=()\n"
            '      if [ "$CI_PIPELINE_SOURCE" = "schedule" ]'
            ' && [ "$(date -u +%u)" != "1" ]; then\n'
            f'        extra_args+=(--pr-groups "{daily_csv}")\n'
            "      fi\n"
            '      mise upgrade --pr $MISE_UPGRADE_ARGS "${extra_args[@]}"\n'
        )
    else:
        upgrade_cmd = "    - mise upgrade --pr $MISE_UPGRADE_ARGS\n"

    lines = [
        f"{name}:",
        f"{stage_line}"[:-1] if stage_line else None,
        f"  image: {image}",
        "  # Runs that update merge requests wait for each other.",
        f"  resource_group: {name}",
        "  interruptible: false",
        "  timeout: 30 minutes",
        "  rules:",
        "    - if: $CI_COMMIT_BRANCH != $CI_DEFAULT_BRANCH",
        "      when: never",
        "    # Run pipeline manually with MISE_REBASE=<mr-iid> after ticking rebase.",
        '    - if: $CI_PIPELINE_SOURCE == "web" && $MISE_REBASE',
        "      variables:",
        "        MISE_UPGRADE_ARGS: --pr-rebase $MISE_REBASE",
        '    - if: $CI_PIPELINE_SOURCE == "schedule" || $CI_PIPELINE_SOURCE == "web"',
        "      variables:",
        f"        MISE_UPGRADE_ARGS: --pr-base $CI_DEFAULT_BRANCH{scheduled_extra}",
        "    # Merging one upgrade MR can leave others with conflicts.",
        '    - if: $CI_PIPELINE_SOURCE == "push"',
        "      variables:",
        "        MISE_UPGRADE_ARGS: --pr-conflicts --pr-base $CI_DEFAULT_BRANCH",
        "  variables:",
        '    MISE_EXPERIMENTAL: "1"',
        "  script:",
        "    # The runner checkout authenticates as CI_JOB_TOKEN, which cannot push.",
        '    - git remote set-url origin "$CI_PROJECT_URL.git"',
        token_export_line[:-1] if token_export_line else None,
        upgrade_cmd[:-1],
    ]
    yaml_body = "\n".join(line for line in lines if line is not None) + "\n"

    if rebase_webhook:
        rebase_name = "mise-rebase" if name == "mise-upgrade" else f"{name}-rebase"
        rebase_block = (
            "\n"
            f"{rebase_name}:\n"
            f"  extends: {name}\n"
            "  rules:\n"
            '    - if: $CI_PIPELINE_SOURCE == "trigger" && $TRIGGER_PAYLOAD\n'
            "  script:\n"
            "    # Every project comment triggers this; act only on a ticked box.\n"
            "    - |\n"
            "      number=$(mise exec jq -- jq -r '\n"
            '        select(.object_attributes.noteable_type == "MergeRequest")\n'
            "        | select(.object_attributes.note | "
            f'test("- \\\\[[xX]\\\\] {REBASE_MARKER}"))\n'
            '        | .merge_request.iid\' "$TRIGGER_PAYLOAD")\n'
            '      [ -n "$number" ] || exit 0\n'
            '      git remote set-url origin "$CI_PROJECT_URL.git"\n'
            + (
                f'      export MISE_GITLAB_TOKEN="${{{token_var}:-}}"\n'
                if token_var != DEFAULT_TOKEN_VAR
                else ""
            )
            + '      mise upgrade --pr --pr-rebase "$number"\n'
        )
        yaml_body += rebase_block

    return yaml_body


def explain_gitlab_setup(
    *,
    token_var: str,
    daily_groups: list[str],
    dashboard: bool,
    rebase_webhook: bool,
) -> str:
    cron = DAILY_CRON if daily_groups else WEEKLY_CRON
    schedule_desc = "daily (all groups Monday)" if daily_groups else "every Monday"
    notes = [
        (f"1. Create a GitLab project/personal access token with `api` scope "
        f"(Developer role, or Maintainer for auto-merge) and store it as a masked, "
        f"protected CI/CD variable named `{token_var}`."),
        (f"2. Under Build > Pipeline schedules, add `{cron}` ({schedule_desc}) on "
        "the default branch."),
        ("3. Optionally set a masked `GITHUB_TOKEN` (no scopes required) so mise "
        "can fetch GitHub release notes comments."),
    ]
    if dashboard:
        notes.append(
            "4. `[upgrade_prs].dashboard = true` is enabled: `api` scope already "
            "covers the dependency dashboard issue."
        )
    if rebase_webhook:
        notes.append(
            "Note: For automatic `mise-rebase` on ticked comment boxes, create a "
            "Pipeline Trigger Token and add a Comments webhook pointing to "
            "`/api/v4/projects/<id>/ref/<default-branch>/trigger/pipeline?token=<tok>`."
        )
    return "\n".join(notes)


app = typer.Typer(
    add_completion=False,
    help="Generate GitLab CI YAML for mise tasks or `mise upgrade --pr`.",
)


@app.command()
def cli(
    task: Annotated[
        str | None,
        typer.Option(
            "--task",
            "-t",
            help="Mise task to run (default: ci; with --upgrade-pr, verifies one MR).",
        ),
    ] = None,
    write: Annotated[
        bool,
        typer.Option("--write", "-w", help="Write YAML to --out instead of stdout."),
    ] = False,
    name: Annotated[
        str | None,
        typer.Option(
            "--name",
            help="Job name (default: ci, or mise-upgrade with --upgrade-pr).",
        ),
    ] = None,
    upgrade_pr: Annotated[
        bool,
        typer.Option(
            "--upgrade-pr",
            help="Generate scheduled `mise upgrade --pr` GitLab CI jobs.",
        ),
    ] = False,
    deps: Annotated[
        bool,
        typer.Option(
            "--deps",
            help="With --upgrade-pr --task, include project dependency updates.",
        ),
    ] = False,
    token_var: Annotated[
        str,
        typer.Option(
            "--token-var",
            help=(
                "GitLab CI variable holding the API token (default: MISE_GITLAB_TOKEN)."
            ),
        ),
    ] = DEFAULT_TOKEN_VAR,
    daily_group: Annotated[
        list[str] | None,
        typer.Option(
            "--daily-group",
            help="Glob(s) of [upgrade_prs] groups to run daily (repeatable).",
        ),
    ] = None,
    branch_prefix: Annotated[
        str | None,
        typer.Option(
            "--branch-prefix",
            help="Override upgrade branch prefix (default: mise/upgrade-).",
        ),
    ] = None,
    image: Annotated[
        str,
        typer.Option(
            "--image",
            help="Official mise container image tag.",
        ),
    ] = DEFAULT_IMAGE,
    enable_tools: Annotated[
        str | None,
        typer.Option(
            "--enable-tools",
            help="Optional MISE_ENABLE_TOOLS value for standard CI mode.",
        ),
    ] = None,
    stage: Annotated[
        str | None,
        typer.Option("--stage", help="Optional GitLab CI stage name."),
    ] = None,
    rebase_webhook: Annotated[
        bool,
        typer.Option(
            "--rebase-webhook/--no-rebase-webhook",
            help="Include the `mise-rebase` webhook trigger job with --upgrade-pr.",
        ),
    ] = True,
    root: Annotated[
        pathlib.Path | None,
        typer.Option("--root", help="Repository root (defaults to git root)."),
    ] = None,
    out: Annotated[
        pathlib.Path | None,
        typer.Option(
            "--out",
            help=(
                "Output YAML path when --write is set (default: <root>/.gitlab-ci.yml)."
            ),
        ),
    ] = None,
) -> int:
    if not upgrade_pr and (deps or daily_group or branch_prefix is not None):
        typer.echo(
            "error: --deps, --daily-group, and --branch-prefix require --upgrade-pr",
            err=True,
        )
        raise typer.Exit(code=2)

    repo_root = root.resolve() if root is not None else _git_root()
    job_name = name or ("mise-upgrade" if upgrade_pr else "ci")
    daily_list = list(daily_group or [])

    try:
        if upgrade_pr:
            declared = _load_upgrade_groups(repo_root)
            output = generate_upgrade_mr_yaml(
                name=job_name,
                task=task,
                deps=deps,
                token_var=token_var,
                daily_groups=daily_list,
                branch_prefix=branch_prefix,
                declared=declared,
                image=image,
                rebase_webhook=rebase_webhook,
                stage=stage,
            )
            setup_hint = explain_gitlab_setup(
                token_var=token_var,
                daily_groups=daily_list,
                dashboard=task is None and declared.dashboard,
                rebase_webhook=rebase_webhook,
            )
        else:
            output = generate_ci_yaml(
                name=job_name,
                task=task or "ci",
                branch=_current_branch(repo_root),
                image=image,
                has_lockfile=(repo_root / "mise.lock").is_file(),
                enable_tools=enable_tools,
                stage=stage or "test",
            )
            setup_hint = None
    except ValueError as err:
        typer.echo(f"error: {err}", err=True)
        raise typer.Exit(code=2) from err

    if write:
        target = out if out is not None else (repo_root / ".gitlab-ci.yml")
        _atomic_write(target, output)
        typer.echo(f"Wrote {target}")
    else:
        sys.stdout.write(output)

    if setup_hint:
        typer.echo(setup_hint, err=True)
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
