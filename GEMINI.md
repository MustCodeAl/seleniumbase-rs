# GEMINI.md

Primary repository instructions and module map for Antigravity working in `seleniumbase-rs` (Rust `1.101`, `edition = "2024"`, `MIT OR Apache-2.0`, not on crates.io). Human contributor docs live in `CONTRIBUTING.md`.

## What this is

Rust port of Python SeleniumBase 4.60.5 and its MCP servers. Two browser engines share five sealed capability traits (`BrowserApi`, `ElementApi`, `AssertionApi`, `ScreenshotApi`, `CaptchaApi`):

- **WebDriver (`BaseCase`, `src/browser`, `src/api`, `thirtyfour`, default feature `webdriver`)**: Classic SeleniumBase API across Chrome, Edge, Firefox, Safari, Brave, and Grid, plus Undetected-Chrome (`DriverMode::Uc`) and driverless Firefox BiDi.
- **Pure CDP (`src/sb_cdp`, standalone `crates/cdp`)**: Driverless Chromium automation over a single WebSocket with offline mock browser support.
- **MCP servers (`src/mcp`)**: `cdp`, `sb`, and `dev` servers built on `rmcp`, `axum`, and `rmcp-router`.
- **Playwright bridge (`crates/playwright`)**: Stealthy Playwright Mode attaching `rustwright` beside `sb_cdp::Page` or `BaseCase`.
- **CLI (`crates/cli`, `src/cli`)**: `sbrs`, `sbrs-mcp`, and `sbrs-dev` binaries using `usage-rs` and `mcp-dock-lib-rs`.
- **Stealth**: Layer 0 lives here (`undetected`, `sb_cdp::human`, WebRTC shield); Layers 1-4 live in sibling `seleniumbase-rs-stealth`.

## Read first

1. This file, the target source file, and its adjacent tests.
2. `parity/api.toml` (`docs/why-rust/parity.mdx`) before adding or changing public APIs (`get_*` Python methods map to idiomatic Rust methods without `get_`).

## Module map (`src/`)

| Path | Role |
|---|---|
| `api/` | `BaseCase` (`base_case.rs`), capability traits (`traits.rs`), themed `base_case_impls/` (`_dom`, `_nav`, `_mouse`, `_storage`, `_tours`, ...), `recorder`, `scenario`, `presentation`, `master_qa`, `chart`, `tour`, `pdf`, `html`, `html_inspector`, `dialog`, `gui`, `cdp_driver`/`cdp_page`, `runner`. |
| `browser/` | `BrowserConfig`/`Browser`/`DriverMode`, `BrowserSession` (`session/`), `Element`, `shadow_find`, `launcher`, `devtools` (`CdpClient`), `driver_access`, `driver_install`, `driver_version`, `downloader`, `downloads`, `reuse`, `options/`. |
| `sb_cdp/` | Pure CDP engine (`browser`, `page`, `locator`, `context`, `client`, `launch`, `pool`, `session_store`, `state`, `identity`, `intercept`, `input`, `human`, `captcha`, `download`, `breakpoint`, `capture`, `proxy_auth`, `webrtc`, `har`, `accessibility`, `expect`, `mock`, `helper.js`). Pedantic clippy enforced. |
| `undetected/` | `patcher` (Chrome/chromedriver binary patching), `dprocess`, `uc` (`UC_STEALTH_SCRIPT`). |
| `mcp/` | MCP servers `cdp`, `sb`, `driver`, and `dev` (`find_api` backed by `api_index.json`, `parity_lookup`, `python_to_rust`, `scaffold`, `cli_help` backed by `completions/sbrs.usage.kdl`, `explain_error`, `check_config`, `diagnose_environment`, `unsloppy_check`). Pedantic clippy enforced. |
| `cli/` | Library CLI helpers without parser (`commands`, `devtools`, `plugin_cmd`, `prompt`, `scaffold`, `scripts/`). |
| `crates/cli/` | `seleniumbase-rs-cli`: `sbrs`, `sbrs-mcp`, `sbrs-dev` (`usage-rs` derives, `strict.rs`, `fig.rs`, `man.rs`, `reference.rs`, `mcp_install/`, and CLI tests). |
| `testing/` | Feature `testing` (`Sb`, `SbCdp` fixtures, `lifecycle`, `evidence`, `deadline`, `report`) and feature `bdd` (`testing/bdd/` Gherkin via `rstest-bdd`). |
| `plugins/`, `plugin_host/` | Reporting plugins and `PluginSet` loader (`plugins` feature). |
| `config/`, `utilities/`, `utils/`, `common/` | Settings, `proxy_list`, `ad_block_list`, `RetryPolicy`, `RateLimiter`, `grid_server`, `python_importer`, selectors/shadow/urls/translate, shutdown, `orphan_guard`, `debug_prompt`, `tls` (`ring`). |
| `storage/`, `visual.rs` | `turso` feature (`ResultStore`, `ProfileVault`) and `visual` feature (`VisualBaseline` SSIM). |
| `drivers.rs`, `json.rs`, `tokio`, `prelude.rs` | Re-exports so downstream tests import only `seleniumbase_rs::...` (verified by `crates/own-imports`). |
| `crates/cdp/`, `crates/converter/`, `crates/converter-wasm/`, `crates/playwright/`, `crates/own-imports/` | Standalone Pure CDP facade, Python/Playwright/Puppeteer/IDE converter (+ WASM build), Stealthy Playwright sidecar, and re-export proof crate. |
| Other root modules | `error.rs` (`SeleniumBaseError`, `ErrorRemediation`, `format_pretty`), `cookie.rs`, `macros.rs`, `artifacts.rs`, `core/`, `js_code/`, `resources/`, `ocr.rs`, `tracing_util.rs`. |

## Mise tasks & verification commands

Always prefer `rtk mise run <task>` (`mise tasks ls`) over raw script or build invocations. Always use `rtk cargo nextest run` instead of `cargo test` (reserve `cargo test --doc` strictly for doctests).

```bash
export CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 RUST_BACKTRACE=1
rtk mise run fmt
rtk mise run lint-matrix
rtk mise run nextest-gate
rtk mise run nextest-cli
rtk mise run test-playwright
rtk mise run doc-check
rtk mise run deny
rtk mise run sync-docs
rtk mise run check-docs
rtk mise run unsloppy-changed
rtk mise run unsloppy-gate
```

- Run narrow tests while iterating (`rtk cargo nextest run --lib <filter>`, `--test offline <mod>::`, `-p seleniumbase-rs-cli --test offline`). Run full gates once before committing/pushing.
- Real-Chrome tests in `tests/chrome` and `crates/cli/tests/chrome` are `#[ignore]`d (`-- --ignored`). Count failures from exit codes and `test result:` lines, never filtered grep output.
- Never run two heavy `cargo` commands concurrently. Let `mbx` manage `target/` symlinks on `~/Library/Caches/mbx`; never set `CARGO_TARGET_DIR` or `RUSTC_WRAPPER`.
- Register any new reusable project script under `scripts/` or `tools/` as a `[tasks.<name>]` in `mise.toml` and invoke it via `rtk mise run <name>`.

## How to work

- **Tool priority**: Use TokenSave MCP (`tokensave_read`, `tokensave_search_batch`, `tokensave_multi_str_replace`, `tokensave_ast_grep_rewrite`, `tokensave_diagnose`) over whole-file reads or shell search. Prefix shell commands with `rtk`.
- **Test first**: Stub signatures, write a failing test for every bug fix, implement, verify, refactor.
- **Rust standards**: BeautifulRust lints + `unsloppy` are the sole standard (zero bare `.unwrap()`, even in tests: use `.expect("clear reason")` or `?`; no `unsafe` in library code; zero `#[allow]` or shortcut `#[expect]`; never run `cargo clippy --fix`). Repo-specific additions:
  - **Python parity & getters**: Check `parity/api.toml` when adding or renaming `BaseCase` or `sb_cdp` methods; never prefix Rust getters with `get_` (`text()`, `title()`, `current_url()`, `cookies()`, `attribute()`, `value()`).
  - **Core types**: Public APIs return `Result<T, SeleniumBaseError>` with `Send + Sync` handles; wrappers (`Session<S>`, `MasterQA`, `SbCase`, `SbCdpCase`) never implement `Deref` to emulate inheritance.
- **Generated & structural checks**:
  - Regenerate parity docs with `rtk mise run parity-docs` (never hand-edit `docs/why-rust/parity.mdx`).
  - Register any new `[[bin]]`/`[[bench]]`/`[[example]]`/`[[test]]` in `Dockerfile` (`tests/offline/config_policy/dockerfile_skeleton.rs`); keep CLI dependencies in `crates/cli` (`tests/offline/config_policy/library_manifest.rs`).
  - After CLI changes (`crates/cli/src/sbrs.rs`): regenerate completions & man pages via `SB_UPDATE_COMPLETIONS=1 rtk cargo nextest run -p seleniumbase-rs-cli --bin sbrs -E 'test(usage_spec)'` and `--bin sbrs-mcp -E 'test(man_page)'`.
  - After `BaseCase`/CDP public API changes: regenerate API index via `SB_UPDATE_API_INDEX=1 rtk cargo nextest run -p seleniumbase-rs --features mcp-server -E 'test(api_index)'`.
  - User-facing stealth docs live here under `docs/stealth/` (Docs7 builds this repo's `docs/`).
  - Keep `docs/` and `CHANGELOG.md` updated; follow `antislop-copywriting` + `antislop` for prose and `antislop-code` + `antislop` for code comments.

## Gotchas

- macOS delays the first run of a freshly written script; fake-executable tests warm with `--warm` before timing.
- `crates/cli/src/strict.rs` enforces CLI parser strictness rules not yet closed in `usage-rs`; both binary roots (`sbrs.rs`, `mcp_server.rs`) keep `extern crate usage_rs as usage;`.
- `sbrs commander` exits 2 with a hint when built without `tui`.
- Real-Chrome behavior differs between headless and headed runs; distinguish real Chrome verification from mock/code inspection.

## Honesty, Git & Releases

- Report only commands actually run and their exit codes. Never weaken assertions or add `sleep` to pass tests.
- Small single-concern conventional commits (`feat(scope): ...`, `fix: ...`, `test: ...`, `docs: ...`), zero `Co-Authored-By` or AI trailers. Never stage `.unsloppy/` or `book/`. Never force-push.
- Work reaches `main` only via `feat/vX.Y.Z-release` branch + GitHub PR -> merge -> annotated tag `vX.Y.Z` on the merge commit (never push `main` directly). GitLab CI builds/attaches release binaries (`release:github`); keep GitLab's `context7.json` when syncing.
- Driving a browser from Antigravity: use `sbrs-mcp --server cdp` + `dev` (`docs/tutorials/vibe_coding.mdx`, `llms.txt`). Writing browser tests with this crate: follow `docs/guides/write-tests/best-practices.mdx`.
