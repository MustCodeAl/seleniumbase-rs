# AGENTS.md

Instructions for AI coding agents working in `seleniumbase-rs` (Rust `1.100`, MIT, not on crates.io). Humans want `CONTRIBUTING.md`; `CLAUDE.md` holds the longer module map.

## What this is

Rust port of Python SeleniumBase 4.60.4 and its MCP server. Engines: WebDriver (`src/browser`, `src/api`, `thirtyfour`, default feature `webdriver`) and Pure CDP (`src/sb_cdp`, standalone `crates/cdp`). MCP servers live in `src/mcp` (`rmcp`, `rmcp-actix-web`, `rmcp-router`); Playwright bridge in `crates/playwright`; CLI (`sbrs`, `sbrs-mcp`, `sbrs-dev`) in workspace crate `seleniumbase-rs-cli` (`crates/cli` with `mcp-dock-lib-rs` client installation and auditing, helpers `src/cli`). Optional features are off by default. Stealth lives in sibling `seleniumbase-rs-stealth`.

## Read first

1. `CLAUDE.md`, the target file, and its adjacent tests.
2. `parity/api.toml` (`docs/why-rust/parity.mdx` / https://mustcodeal-seleniumbase-rs.docs7.io/why-rust/parity) before adding/changing public APIs (`get_*` Python methods map to idiomatic Rust methods without `get_`).
3. `docs/design/api_guidelines_audit.mdx` and `.agents/rules/api-guidelines.md` (R1–R50).

## Commands

```bash
export CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
cargo fmt --all -- --check
cargo clippy --all-targets --features "mcp-server test-util testing bdd" -- -D warnings
cargo nextest run --features "mcp-server test-util testing bdd"
cargo test --doc --features "mcp-server test-util testing bdd"
cargo clippy -p seleniumbase-rs --all-targets --features "mcp-server test-util testing bdd allure tui plugins turso" -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --features "mcp-server test-util testing bdd"
cargo deny check
cargo audit
cargo shear
cargo machete
cargo outdated --workspace   # report-only; run `cargo update` before tagging
mise run unsloppy            # static checks across the workspace via unsloppy
mise run unsloppy-changed    # strict static checks on uncommitted git changes
mise run unsloppy-gate       # full gate verification + .unsloppy/receipt.json
```

Every gate command (including `mise run unsloppy-gate` and `mise run gate-release`) must exit `0` on the exact commit before pushing. In `seleniumbase-rs-stealth`, `cargo doc` runs with `--all-features` and intra-doc links may target only exported core items. Situational tools (not blocking every release gate): `cargo hack` (feature powersets), `cargo semver-checks` (API compatibility vs baseline tag), `cargo msrv`, `cargo geiger` (unsafe audit), `cargo careful`, `kani`, `cargo mutants`, `cargo fuzz`, `cargo llvm-cov`, `cargo bloat` / `twiggy`, and `cargo rdme`.

- Run narrow tests while iterating (`--lib <filter>`, `--test offline <mod>::`, `crates/cli/tests` `-p seleniumbase-rs-cli --test offline|--test chrome`); run full gate once at the end.
- Real-Chrome tests in `tests/chrome` are `#[ignore]`d (`-- --ignored`); `browser_smoke`, `edge_msedgedriver`, `firefox_geckodriver` stay separate binaries. Count failures from exit code and `test result:` lines, not filtered output.
- Never run two heavy `cargo` commands concurrently or share one `CARGO_TARGET_DIR` across checkouts; never `cargo clean` another checkout's directory.
- This repo uses `mbx` (mr-boxington) for Cargo build caching on `/Users/notlaggy/Library/Caches/mbx`. Always allow `mbx` to replace local `target/` directories with managed symlinks rather than keeping local `target/` folders; keep running plain `cargo` and set neither `CARGO_TARGET_DIR` nor `RUSTC_WRAPPER`.

## How to work

- **Test first:** stub signatures (`todo!()`), write failing tests (mandatory for bug fixes), implement, verify, refactor.
- **Structural tools first:** use `tokensave_*` MCP tools (passing explicit `graph_root`) when `.tokensave/` exists instead of `grep` or whole-file reads; prefix commands with `rtk`; check external APIs against docs/Context7.
- **Rust conventions:** Follow `.agents/rules/api-guidelines.md` (R1–R50: no `get_` getters, typed `Result<T, SeleniumBaseError>` via `thiserror`, no `unwrap()`/`unsafe` in library code, `#[non_exhaustive]` where extensible, `tracing` over `println!`, `#[expect(lint, reason)]` over `#[allow]`; `src/mcp` & `src/sb_cdp` enable clippy pedantic, rejecting `>100`-line functions).
- **Generated & structural checks:**
  - Regenerate `docs/why-rust/parity.mdx` with `mise run parity-docs` (never hand-edit).
  - Register any new `[[bin]]`/`[[bench]]`/`[[example]]`/`[[test]]` in `Dockerfile` (`tests/offline/config_policy/dockerfile_skeleton.rs`); keep CLI dependencies in `crates/cli` (`tests/offline/config_policy/library_manifest.rs`).
  - After CLI changes (`crates/cli/src/sbrs.rs`): `SB_UPDATE_COMPLETIONS=1 cargo test -p seleniumbase-rs-cli --bin sbrs usage_spec` and `... --bin sbrs-mcp man_page`.
  - After `BaseCase`/CDP public API changes: `SB_UPDATE_API_INDEX=1 cargo test -p seleniumbase-rs --features mcp-server api_index`.
  - Update docs and `CHANGELOG.md`.

## Honesty & Boundaries

- Report only commands actually run and their exit codes; distinguish real Chrome checks from mocks/code inspection.
- Mark `parity/api.toml` `implemented` only with code + test, `composed` with an existing Rust path, `not-applicable` with a specific reason. Never weaken assertions or add `sleep` to pass tests. Verify every status claim in code.
- No secrets, no force-push or history rewrites on shared branches, no crates.io publishing, no unrequested CI/release edits, no third-party anti-detect trademarks or copying external projects.
- Small single-concern conventional commits (`feat(scope): ...`, `fix: ...`, `test: ...`, `docs: ...`), no `Co-Authored-By` or AI trailers. Push only when asked: gate exact commit, `git fetch`, fast-forward only, verify local == remote.

## Releases

Work reaches `main` only via `feat/vX.Y.Z-release` branch + GitHub PR -> merge -> annotated tag `vX.Y.Z` on merge commit (never push `main` directly).

1. Gate each lane, merge into `feat/vX.Y.Z-release`, bump `[workspace.package].version` in `Cargo.toml`, convert `[Unreleased]` to `## [X.Y.Z] - YYYY-MM-DD` in `CHANGELOG.md`, and run `SB_UPDATE_COMPLETIONS=1 cargo test -p seleniumbase-rs-cli --bin sbrs --bin sbrs-mcp -- usage_spec man_page`.
2. Merge `origin/main` into `feat/vX.Y.Z-release`, run full gate on that commit, push branch to GitHub, open PR, merge (`gh pr merge --merge`), then create annotated `vX.Y.Z` tag on merge commit and push tag to `origin` + `gitlab`.
3. Merge GitHub `main` into GitLab `main`, keeping GitLab's `context7.json`. GitLab CI builds/attaches binaries via `release:github` (`gh release view vX.Y.Z -R MustCodeAl/seleniumbase-rs`); `.github/workflows/release.yml` is inactive. Only release branches, their `main` merges, and release tags go to GitHub.
4. `seleniumbase-rs-stealth` releases via the same PR + tag flow; gate: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features`, `cargo deny --all-features check`.

## Machine Limits & Using / Testing With This Crate

- Keep `CARGO_BUILD_JOBS` low, use isolated worktrees, commit often; warm newly written fake-executable test scripts on macOS.
- Driving a browser from an agent: use `sbrs-mcp --server cdp` + `dev` (`docs/tutorials/vibe_coding.mdx`, `llms.txt`).
- Writing browser tests *with* this crate (not changing it): follow `docs/guides/write-tests/best-practices.mdx` and `docs/tutorials/getting_started.mdx` (`sb: Sb` / `sb_cdp: SbCdp` fixtures, `seleniumbase_rs::tokio` only, app-owned selectors, retrying assertions instead of sleeps, `test-util` mocks, `SB_*` env credentials).
- **Done means:** builds, tests, and full gate exit `0`; docs/`CHANGELOG.md` updated; report states exact checks run and anything unverified.
