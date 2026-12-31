# Contributing to SeleniumBase-rs

Thank you for helping make `seleniumbase-rs` a powerful, idiomatic Rust
browser-automation framework. Whether you are fixing a bug, adding a new stealth
evasion, writing a tutorial, or improving the MCP server, this guide will get
you oriented quickly.

## Table of Contents

1. [Code of Conduct](#code-of-conduct)
2. [Quick Start](#quick-start)
3. [Development Environment](#development-environment)
4. [Project Layout](#project-layout)
5. [Architecture at a Glance](#architecture-at-a-glance)
6. [Code Style](#code-style)
7. [Error Handling](#error-handling)
8. [Tracing and Observability](#tracing-and-observability)
9. [Testing](#testing)
10. [Parity with Python SeleniumBase](#parity-with-python-seleniumbase)
11. [Adding a Stealth Evasion Provider](#adding-a-stealth-evasion-provider)
12. [Adding a Fingerprint Setting or Policy Field](#adding-a-fingerprint-setting-or-policy-field)
13. [Adding a Macro](#adding-a-macro)
14. [Adding an MCP Tool](#adding-an-mcp-tool)
15. [Adding an `sbrs` Subcommand](#adding-an-sbrs-subcommand)
16. [Adding a Profile Payload Field](#adding-a-profile-payload-field)
17. [Binary Patching](#binary-patching)
18. [Writing Documentation](#writing-documentation)
19. [Working with AI Assistants](#working-with-ai-assistants)
20. [Opening a Pull Request](#opening-a-pull-request)
21. [Publishing](#publishing)
22. [Licensing](#licensing)

## Code of Conduct

- Be respectful and constructive.
- Assume good intent.
- Focus feedback on code and design, not individuals.
- Do not include third-party anti-detect product names, trademarks, or proprietary
  payload examples in code, docs, or tests. Use generic terminology such as
  "external profile", "anti-detect payload", or "browser fingerprint".

## Quick Start

```bash
# Clone the crate
git clone https://github.com/MustCodeAl/seleniumbase-rs.git
cd seleniumbase-rs

# The checks every change must pass (the same ones CI runs)
cargo fmt --all -- --check
cargo clippy --all-targets --features "mcp-server test-util testing bdd" -- -D warnings
cargo test --features "mcp-server test-util testing bdd"
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --features "mcp-server test-util testing bdd"

# Build the mdBook
mdbook build
```

Features, binaries, the Dockerfile and build-time tips are in
[docs/guides/get-started/building.mdx](docs/guides/get-started/building.mdx).

Read `GEMINI.md` once even if you are not using an AI assistant: it is a short map
of the modules, the commands and the things that have bitten before.

Three environment flags keep builds cheap on a small machine, and they let
several checkouts share compiled dependencies:

```bash
export CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
```

Do not run two heavy cargo commands at once in the same target directory (cargo
serialises them with a lock), and do not share one `CARGO_TARGET_DIR` between
several checkouts of this repository: they overwrite each other's compiled
library and doctests then fail with "extern location does not exist".
[mr-boxington](https://mr-boxington.jdx.dev) (below) avoids both problems: each
checkout gets its own target and they share compiled work through its cache.

## Development Environment

With [mise](https://mise.jdx.dev), `mise install` sets up the tools below from
`mise.toml` (Rust 1.101 with clippy and rustfmt, Python 3.15.3 for the parity
scripts, Node for the Tauri example, mdBook and cargo-deny), and
`mise run gate` runs the checks a change has to pass; `mise tasks ls` lists the
rest (`chrome`, `docs`, `mdx`, `smoke`, `parity-docs`, `contracts`, ...). mise is
the repository's task runner; there is no `justfile`.

### Required

- [Rust](https://rustup.rs/) 1.101 or newer (stable channel); `rust-version` in
  `Cargo.toml` is the newest stable release and the `msrv` CI job enforces it.
- `cargo`, `rustfmt` and `clippy`.
- Python 3.10+ only for the scripts in `tools/` (the parity tables). The crate
  itself, every feature included, needs no Python.

### Optional but recommended

- [mdBook](https://rust-lang.github.io/mdBook/) for documentation:
  `cargo install mdbook`.
- [Warp](https://www.warp.dev), an optional terminal. Every command in this guide works in any terminal.
- [mr-boxington](https://mr-boxington.jdx.dev) (`mbx`), a shared cache for Cargo
  builds: `cargo install mbx --locked && mbx setup`, or with mise
  `mise use --global --tool-option mr_boxington=true rust mr-boxington`. Keep
  running `cargo` as usual: every checkout and worktree gets its own managed
  `target`, compiled work is reused between them (and in CI), and the cache
  prunes itself. It caches nothing while `RUSTC_WRAPPER` is set (remove
  sccache), and it leaves a `CARGO_TARGET_DIR` you set alone.
- [cargo-nextest](https://nexte.st/) for faster test runs
  (`cargo install cargo-nextest`; it does not run doctests, so also run
  `cargo test --doc`). `.config/nextest.toml` has a one-thread `chrome` group
  for the tests that need a real Chrome.
- `cargo-deny` and `cargo-audit` for the dependency checks.
- `uv` to regenerate the parity docs (`mise run parity-docs`).
- A Chrome (and, for the WebDriver engine, a matching chromedriver: `sbrs
  install`) for the tests marked `#[ignore]`.
- `libwebkit2gtk-4.1-dev` (Linux) or Xcode (macOS) if you build the Tauri
  example.

### Recommended for working with an AI assistant

- [TokenSave](https://github.com/aovestdipaperino/tokensave)
  (`brew install aovestdipaperino/tap/tokensave`, then `tokensave init` in the
  checkout; `.tokensave/` is ignored by git): a code graph of the repository
  that an assistant queries over MCP (`tokensave serve`): symbols by name,
  callers and callees, the impact of a change, and files read by symbol. The
  assistant reads far less of the code to answer a question or make a change.
- [RTK](https://www.rtk-ai.app/) (`brew install rtk`): a command proxy that
  condenses the output of `cargo`, `git`, test runners and similar tools before
  it reaches an assistant (`rtk cargo test`, `rtk git log`), so long build and
  test logs do not fill its context. Exit codes are unchanged.

Neither is needed to build, test or contribute.

## Project Layout

<!-- layout-tree:start -->

```text
seleniumbase-rs/               # the workspace root
├── Cargo.toml                 # the workspace and the library package: version, rust-version 1.101, features
├── Cargo.lock                 # the locked dependency versions
├── rust-toolchain.toml        # pins Rust 1.101 with clippy and rustfmt
├── src/                       # the library (no binary): both engines, the MCP tools, the library half of the command line
│   ├── lib.rs                 # the crate root and its public re-exports
│   ├── api/                   # BaseCase (base_case.rs, base_case_impls/, base_case_parts/), builders, engines, recording, scenario
│   ├── browser/               # the launcher, the WebDriver session, driver installers, and downloads
│   ├── sb_cdp/                # the pure CDP engine: Browser, Page, Locator, human input, pool, mock
│   ├── ext/                   # extension layers: undetected Chrome patching, reporting plugins, and plugin host (feature plugins live in seleniumbase-rs-plugins)
│   ├── firefox_bidi/          # driverless Firefox WebDriver BiDi client (no geckodriver)
│   ├── foundation/            # shared base types, error handling, core reports, common helpers, storage, and JS assets
│   ├── mcp/                   # the MCP servers cdp, sb and dev, and their tools
│   ├── cli/                   # the library half of sbrs, with no parser: commands.rs, scaffold.rs, scripts/
│   ├── testing/               # the rstest sb fixtures; bdd/: Gherkin through rstest-bdd
│   ├── config/                # settings, runtime config, browser/test options, proxy and ad-block lists
│   ├── utilities/             # RetryPolicy, the grid server, Selenium Grid and IDE, the Python importer
│   ├── utils/                 # color, select, and translation helpers
│   ├── drivers.rs             # the WebDriver types behind BaseCase, under this crate's name
│   └── prelude.rs             # curated prelude re-exporting core types, traits, and error helpers
├── crates/                    # the workspace members besides the library
│   ├── cdp/                   # the package seleniumbase-rs-cdp: lean pure-CDP facade with zero WebDriver or driver dependencies
│   │   ├── Cargo.toml         # depends on seleniumbase-rs with default-features = false
│   │   ├── LICENSE-APACHE     # Apache-2.0 license bundled for standalone packaging
│   │   ├── LICENSE-MIT        # MIT license bundled for standalone packaging
│   │   ├── README.md          # crate overview for crates.io and docs.rs
│   │   └── src/
│   │       └── lib.rs         # re-exports sb_cdp, prelude, undetected, tokio, and shared core types
│   ├── cli/                   # the package seleniumbase-rs-cli: the sbrs and sbrs-mcp binaries
│   │   ├── Cargo.toml         # default features: mcp-server, mcp-client (opt-in pdf, plugins-builtin)
│   │   ├── LICENSE-APACHE     # Apache-2.0 license bundled for standalone packaging
│   │   ├── LICENSE-MIT        # MIT license bundled for standalone packaging
│   │   ├── README.md          # CLI crate overview for crates.io
│   │   ├── src/
│   │   │   ├── sbrs.rs        # the sbrs command line
│   │   │   ├── mcp_server.rs  # the sbrs-mcp server
│   │   │   ├── sbrs_dev.rs    # the sbrs-dev plugin development CLI (`sbrs-dev plugin new|preview|check`)
│   │   │   ├── style.rs       # anstyle, anstream, and owo-colors CLI styling helpers
│   │   │   └── mcp_install/   # sbrs-mcp install, uninstall, clients, repair, upgrade and audit
│   │   └── tests/             # every test that runs the real sbrs or sbrs-mcp binary
│   ├── converter/             # the package seleniumbase-rs-converter: Python, Selenium IDE, Puppeteer and Playwright script conversion and Rust code generation shared with the companion
│   ├── converter-wasm/        # the standalone WebAssembly build of the converter for the browser extension
│   ├── own-imports/           # tests that import only seleniumbase_rs: the proof that its re-exports work
│   └── playwright/            # the package seleniumbase-rs-playwright: Stealthy Playwright Mode, rustwright attached to a stealthy sb_cdp browser
├── tests/                     # integration tests of the library
├── benches/                   # the benchmarks
├── examples/                  # runnable examples
├── docs/                      # the pages of this site
├── parity/                    # the Python parity manifests
├── completions/               # the usage spec of sbrs
├── man/                       # the man pages of sbrs and sbrs-mcp, generated from their usage specs
├── contrib/                   # files that are not part of the crate
├── apps/                      # desktop GUI applications
├── scripts/                   # helper scripts
├── tools/                     # scripts for the docs, the parity manifests, Mermaid diagrams, the Linux check and the release archives
├── docker/                    # the Linux verification image (Dockerfile.verify, verify-linux.sh) and firefox-check/
├── fuzz/                      # cargo-fuzz targets for the importers, Selenium IDE files and selectors
├── .config/                   # configuration of tools
├── plugins/                   # installable AI coding agent plugins and skill bundle (Antigravity, Claude Code, Codex, Agent Skills)
├── .agents/                   # assistant rules and Codex plugin marketplace catalog
├── .claude-plugin/            # Claude Code plugin marketplace catalog
├── .githooks/                 # version-controlled git hooks (enable via mise run install-hooks)
├── .github/                   # GitHub Actions
├── .gitlab-ci.yml             # GitLab CI: gate, test, supply-chain and docs jobs, the GitLab security scanners, and the manual msrv and chrome jobs
├── .warp/                     # the Warp terminal
├── Dockerfile                 # the sbrs image; its skeleton step lists every target
├── mise.toml                  # the tools and the tasks of the repository (mise tasks ls)
├── deny.toml                  # the cargo-deny policy
├── clippy.toml                # clippy settings
├── rust-analyzer.toml         # settings for rust-analyzer
├── book.toml                  # the mdBook configuration
├── README.md
├── SECURITY.md                # security policy, threat model, and vulnerability reporting
├── CHANGELOG.md               # what changed in each release
├── ROADMAP.md                 # what is done and what is missing
└── GEMINI.md                  # primary Antigravity instructions and module map
```

<!-- layout-tree:end -->

## Architecture at a Glance

`seleniumbase-rs` is organized in layers:

1. **Two engines**: the WebDriver engine (`BrowserConfig`, `BrowserSession`
   and the `BaseCase` state machine over `thirtyfour`) and the pure CDP engine
   (`sb_cdp`), which talks to Chrome directly with no driver. They share the
   capability traits where it makes sense, not a common base class.
2. **API layer**: Capability traits (`BrowserApi`, `ElementApi`,
   `AssertionApi`, `ScreenshotApi`) and the `base_case_impls` modules. New
   helpers should be added to the smallest applicable module and then exposed
   through the trait or `BaseCase` impl.
3. **Stealth layer**: `Fingerprint` (one `Spoof` per setting) + `StealthPolicy` describe what to spoof;
   `EvasionProvider`s generate the JavaScript bootstrap; `ChromedriverPatcher`
   mutates the local driver binary; `StealthReactor` intercepts network requests
   via CDP.
4. **Tooling layer**: `sbrs` CLI, the MCP server, the test fixtures and Gherkin scenarios, and the
   Python importer.

When adding a feature, try to keep each layer independent. For example, a new
fingerprint provider should not depend on `BaseCase`, and a new CLI command
should not contain browser logic directly.

## Code Style

- Follow the Rust style enforced by `cargo fmt`.
- Keep Clippy clean with `-D warnings` (command in [Quick Start](#quick-start)).
  `src/mcp` and `src/sb_cdp` are held to the stricter pedantic lint set. An
  `#[allow(...)]` needs a `reason = "..."`, and a function over 100 lines fails
  the lint, so split it.
- Prefer explicit types on public APIs; this helps Copilot and other agents infer intent.
- Use `tracing` for logs instead of `println!` in library code.
- Avoid `unsafe` unless absolutely necessary and clearly documented.
- Keep functions small and focused. If a `BaseCase` helper grows beyond ~50
  lines, add it to the appropriate `base_case_impls` module.
- Prefer `?` and `crate::Result<T>` over manual `match` propagation.
- Use `thiserror` for new error variants and keep variants structured (avoid
  generic string payloads).

## Error Handling

`seleniumbase-rs` uses a single `SeleniumBaseError` enum in `src/error.rs`.

- Add a new variant when a failure mode needs special handling, a unique hint,
  or stable down-stream matching.
- Use helper constructors such as `SeleniumBaseError::element_not_found` instead
  of formatting strings by hand.
- Mark transient failures (network, driver not ready) by returning `true` from
  `is_transient()`.
- Provide actionable hints via `hint()`.
- Instrument error paths with `tracing::error!` and include context with
  `ResultExt::sb_context()`:

```rust
use seleniumbase_rs::{ResultExt, SeleniumBaseError};

some_fallible_op()
    .sb_context("downloading chromedriver")?;

SeleniumBaseError::driver_not_ready("chromedriver").log();
```

See `docs/ABI_API.md` and `docs/help/common_problems.md` for the error design
philosophy.

## Tracing and Observability

The crate uses `tracing` throughout. Common patterns:

```rust
use tracing::{info, warn, error, instrument};

#[instrument(skip(self), fields(url = %url))]
pub async fn open(&mut self, url: &str) -> crate::Result<()> {
    info!("opening page");
    // ...
}
```

Feature flags control subscriber output (the command-line package forwards them):

| Feature | Effect |
|---|---|
| `full-tracing` | Enables detailed span lifecycle logging. |
| `error-backtrace` | Captures backtraces on `SeleniumBaseError`. |

Run the CLI with tracing enabled:

```bash
RUST_LOG=info cargo run --bin sbrs --features full-tracing -- open https://example.com
```

See `docs/tutorials/tracing.md` for subscriber configuration examples.

## Testing

- Write the test first when you can: the signature with a `todo!()` body, the
  tests, then the code. A bug fix gets a test that fails without the fix.
- Add unit tests for pure logic: selectors, fingerprint generation, macros,
  providers, JSON parsing.
- Use `#[tokio::test]` for async helpers that do not require a browser. The pure
  CDP engine has a mock browser (`Browser::new_mocked`, `MockCtrl`), so waits,
  retries and error paths can be tested without Chrome
  (`cargo test -p seleniumbase-rs --test offline sb_cdp_mock`).
- Real-Chrome tests are modules of `tests/chrome` (still `#[ignore]`d), plus the
  separate `browser_smoke`, `edge_msedgedriver` and `firefox_geckodriver` binaries.
  Run one module with
  `cargo test -p seleniumbase-rs --test chrome mcp_cdp_chrome -- --ignored`.
  The tests that run the `sbrs` binaries are in `crates/cli/tests`; name the package:
  `cargo test -p seleniumbase-rs-cli --test chrome cli_e2e_chrome -- --ignored`.
  Both packages have a binary named `offline` and one named `chrome`, so pass `-p`.
- A test that fakes `java` or another executable must run the script once
  (`--warm`) before timing it: macOS can take seconds to run a freshly written
  script the first time.
- Output that the crate does not compile, such as the tool lists of the MCP
  servers, is pinned with [`insta`](https://insta.rs) snapshots: a `.snap` file
  in a `snapshots/` folder beside the test, named after the module path
  (`tests/offline/snapshots/offline__mcp_tool_lists__cdp.snap`). A test that
  fails on a snapshot is reviewed with `cargo insta review` (`cargo install
  cargo-insta`); without it, rerun the test with `INSTA_UPDATE=always`, read
  `git diff` and commit the `.snap` file. Generated files the crate compiles,
  and the command-line spec, keep their own `UPDATE_*` checks.

- When writing doctests, mark browser-dependent snippets with `no_run` or
  `ignore`. Tutorials in `docs/tutorials/` are not compiled, so keep their code
  true by hand.

### Verification matrix (run before every PR)

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --features "mcp-server test-util testing bdd" -- -D warnings
cargo test --features "mcp-server test-util testing bdd"
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --features "mcp-server test-util testing bdd"   # no broken doc links
cargo check --features turso --all-targets            # code that only builds with turso
cargo deny --workspace check && cargo audit            # when Cargo.lock changed
mdbook build                                           # when docs changed
```

Count failures from the exit code and the `test result:` lines, not from a
filtered search of the output. The repository is a workspace of two packages, the
library `seleniumbase-rs` and the command line `seleniumbase-rs-cli`
(`crates/cli`), and the commands above cover both (`default-members`). Use
`-p seleniumbase-rs` for the library alone, with its own default features: the
command line turns `pdf` and `mcp-server` on, and a build of both unifies them.
A change that touches a `Cargo.toml` must keep the `Dockerfile` skeleton step in
step: a new `[[bin]]`, `[[bench]]`, `[[example]]` or `[[test]]`, in either
manifest, must be listed there, and `tests/offline/config_policy/dockerfile_skeleton.rs` fails if it
is not. `tests/offline/config_policy/library_manifest.rs` fails if a binary or a command-line crate
(`usage`, or the clap crates it replaced) comes back into the library package.

`cargo deny check` gates advisories, licenses, banned crates, and dependency
sources against `deny.toml`. Every advisory that is ignored there carries a
written rationale, so if a new one appears, either upgrade the dependency or
add an entry explaining why the risk is acceptable: do not widen the ignore
list silently.

The crate declares `rust-version = "1.101"`, the newest stable release when it was
last raised, which the `msrv` CI job enforces with that exact toolchain. The
floor is a choice to track current stable, not something the crate's own source
needs, so when it moves, bump `rust-version`, the `msrv` job, and the
`Dockerfile` base image together.

On macOS, if a test binary cannot load `libpython`, prefix the test commands with:

```bash
DYLD_LIBRARY_PATH="$HOME/.local/share/mise/installs/python/3.15.3/lib" cargo test --features "mcp-server test-util testing bdd"
```

### CI on GitLab

CI runs on GitLab.com, on its shared Linux runners. The repository is mirrored there after
each gated publish, and the definition is `.gitlab-ci.yml`. The workflows in
`.github/workflows` are still in the repository; the release and Docker ones run only on
GitHub.

GitLab creates a pipeline for a merge request, for `main`, and for a `lane/` or `batch/`
branch that has no merge request yet (a branch that has one is gated by its merge request
pipeline only, so a push does not run the test suite twice). A new push cancels a pipeline that
is still running. Four jobs gate a commit:

- `gate` runs `cargo fmt --all -- --check` and clippy with `-D warnings` and the features
  `mcp-server test-util testing bdd`.
- `test` runs `cargo test --no-fail-fast` and `cargo doc --no-deps` with
  `RUSTDOCFLAGS="-D warnings"`, with the same features: a second run, on Linux, of what every
  push passed on the lead's machine.
- `supply-chain` runs `cargo deny --all-features --workspace check` and `cargo audit`.
- `docs` runs `mise run mdx` and `mdbook build`, and only when `docs/`, `book.toml`,
  `CONTRIBUTING.md` or the tools that build the docs changed.

Every job takes its tools from mise: the Rust toolchain, cargo-deny, Python and mdBook are the
versions `mise.toml` pins, the ones `mise install` gives you locally. The Rust jobs install mise
on the `rust` image and run cargo through `mise exec`; `docs` runs on mise's own image.

GitLab's security scanners (an Ultimate feature, which the group has through the Open Source
plan) add four jobs that report and never stop the pipeline: `secret_detection`,
`dependency-scanning` (it reads `Cargo.lock`), `gitlab-advanced-sast-ext` (the Rust files:
GitLab Advanced SAST supports Rust in beta, and its Semgrep-based analyzer has no Rust rules)
and `gitlab-advanced-sast` (the JavaScript, Python, TypeScript and Ruby files). Read their
findings in the Security tab of the pipeline and in the security widget of the merge request;
`cargo deny` and `cargo audit` in `supply-chain` stay the gate for advisories.
[CI on GitLab](docs/contributing/releasing-and-ci.mdx#ci-on-gitlab) explains each scanner and its variables, and how a
future `fuzz/` crate plugs into GitLab's coverage-guided fuzzing.

Two more jobs are manual and never start by themselves. `msrv` runs `cargo check` with the
`gui` and `tui` features on the Rust version of `Cargo.toml`, and fails when that version
or the one of `mise.toml` and the one in `.gitlab-ci.yml` differ. `chrome` installs Chromium and runs the real-Chrome
tests (`tests/chrome`, `browser_smoke`, `crates/cli/tests/chrome` and the Playwright
bridge) headless, one binary at a time with `--ignored --test-threads=1`. It leaves out the
tests that open a real site (`captcha_live`, `examples_parity`, `leaked_password`,
`cli_fingerprint`) and `client_hints`, which needs a branded Google Chrome.

To start a manual job, open the pipeline of the merge request or of the commit and press
the play button beside the job. To run jobs on a branch that has no merge request, use
Build, then Pipelines, then New pipeline: every job of ours is a manual job there, and the
scanners run. No job needs a secret.

A lane or batch branch is gated on GitLab before `main` moves to it:

1. Push the branch to the `gitlab` remote: `git push gitlab lane/my-change`.
2. Open a merge request: `glab mr create --fill --target-branch main --no-editor`.
3. GitLab Duo Code Review reviews it. Automatic reviews are on for the project, so it starts
   when the merge request is created; `/assign_reviewer @GitLabDuo` in a comment asks for
   another. Read its comments, fix what is right and answer the rest.
4. The merge request pipeline must be green (`gate`, `test`, `supply-chain`, and `docs` when
   docs changed), and the scanners' findings in the security widget must be read.
5. The lead fast-forwards `main` to the gated commit on GitHub and on GitLab, and checks that
   local and remote agree. That fast-forward is the merge; the GitLab merge button is not used.

The `seleniumbaserust` group is on the
[GitLab for Open Source](https://docs.gitlab.com/subscriptions/community_programs/) plan, so
compute minutes are no constraint. One `test` run takes an hour or more (the doctests are the
largest part). Give a
commit that needs no pipeline `[ci skip]` in its message (or push it with
`git push -o ci.skip`). A project's job timeout is 60 minutes by default. The `test` and `chrome` jobs ask for three
hours with `timeout:`, which GitLab allows up to the runner's limit; if one is still cut off
at 60 minutes, raise the timeout under Settings, CI/CD, General pipelines.


## Parity with Python SeleniumBase

The project's goal is that every API of Python SeleniumBase 4.60.5 (and of its
MCP server) exists here or has a stated reason why not.

- `parity/api.toml` records one entry per upstream API with a `status`:
  `implemented` (Rust code and a test), `composed` (existing Rust calls already
  do it; name them in `rust`), `not-applicable` (with a `reason` specific to that
  API) or `planned`. Never mark something `implemented` without code and a test;
  `tests/offline/config_policy/parity.rs` checks that every Rust path in the manifest exists.
- After editing the manifest, regenerate `docs/why-rust/parity.mdx` with `mise run parity-docs`
  (or `python3 -I tools/parity/render_docs.py`) and commit both. `mise run parity-check`
  verifies them.
- `parity/upstream.toml` and `docs/UPSTREAM_SYNC.md` describe how to move to a
  newer upstream release.

## Adding a Stealth Evasion Provider

The stealth layer uses a provider registry in `seleniumbase-rs-stealth` (`client::providers`). `client::evasions::bootstrap_script(fp)` is
a thin wrapper over the registry.

1. Open `src/client/providers/builtin.rs` in `seleniumbase-rs-stealth` and implement `EvasionProvider`:

```rust
use seleniumbase_rs_stealth::client::providers::{EvasionContext, EvasionProvider};
use seleniumbase_rs_stealth::identity::fingerprint::{Dimension, Fingerprint};

pub struct MyEvasionProvider;

impl EvasionProvider for MyEvasionProvider {
    fn name(&self) -> &str {
        "my_evasion" // stable, unique, snake_case
    }

    fn priority(&self) -> i32 {
        // Lower runs earlier. native_toString is 5; navigator props ~30;
        // late/self-defense providers are 110+.
        100
    }

    fn applies(&self, fp: &Fingerprint) -> bool {
        // The one predicate: on when the fingerprint holds a value for the
        // dimension, or its flag says Mask; off when the flag says Natural.
        fp.is_masked(Dimension::Navigator)
    }

    fn script(&self, ctx: &EvasionContext) -> Option<String> {
        let value = EvasionContext::escape(
            ctx.fingerprint.vendor.as_deref().unwrap_or("Example"),
        );
        Some(format!("(function() {{ /* use '{value}' */ }})();"))
    }
}
```

2. Register it in `all()` at the bottom of `builtin.rs` (keep sorted by priority).
3. Wrap replaced natives so `Function.prototype.toString` still reports
   `[native code]`:

```js
obj.method = (window.__sbNative || function(f){return f;})(patched, 'method');
```

The `native_to_string` provider (priority 5) installs `window.__sbNative`
before any other provider runs.

4. Use `ctx.seed` for deterministic per-session noise (canvas, audio, WebGL).
5. Add a unit test asserting the snippet contains expected markers and that
   `applies` is gated correctly.
6. Update `docs/stealth/fingerprints.md`.

## Adding a Fingerprint Setting or Policy Field

A setting is what the browser claims (one `Spoof<T>` field of `Fingerprint`); a
policy field is how the claims are delivered (a field of `StealthPolicy` in
`seleniumbase-rs-stealth`'s `src/identity/fingerprint/policy.rs`).

For a setting:

1. Add the field to `Fields` in `seleniumbase-rs-stealth`'s
   `src/identity/fingerprint/mod.rs`, with its default in `impl Default for Fields`
   and `#[serde(skip_serializing_if = "Spoof::is_natural")]`,
   and a read accessor in the `accessors!` list of `Fingerprint`. If its value is
   not a plain type, add the value type to `src/identity/fingerprint/settings.rs` with a
   conversion from the obvious tuple.
2. Add its setter to the `setters!` list of `FingerprintBuilder`, and its name to
   `has_random` and `without_random`. Decide whether it has an off state: if not,
   add it to `refuse_useless_off`; and what `Random` draws: add the arm to
   `draw_random` (taking the value from the `Draw` in `randomize.rs`), or make it
   an error there.
3. Give the dimension it belongs to (or a new `Dimension` variant, which is
   `#[non_exhaustive]`) an arm in `Fingerprint::is_masked`. Providers, launch
   arguments and overrides ask `is_masked`, never a field by hand.
4. Add coherence validation in `Fingerprint::validate()` if the setting has
   required companions.
5. Wire the setting into the launcher (`browser/session/capabilities.rs` and `launch.rs`), provider scripts,
   or the reactor if applicable. A provider defines only a setting that is a
   `Value`, and handles `Off` where it has one.
6. Add the payload key to `ProfileParams::fingerprint_builder` if a payload can
   carry it, reading the common words of `Word`.
7. Document the setting in `docs/stealth/fingerprints.md`.

For a policy field, add the field, its default and its preset values to
`StealthPolicy`, a method of the same name, and a builder shortcut
(`change_policy`); a preset never changes a setting.

## Adding a Macro

Public macros live in `src/macros.rs` and are re-exported at the crate root.

```rust
#[macro_export]
macro_rules! sb_focus {
    ($sb:expr, $css:expr) => {{
        $sb.focus($css)
    }};
}
```

1. Add the macro with `#[macro_export]`.
2. Write a compile-time unit test under the definition.
3. Update `docs/tutorials/utilities.md` and the macro table in `README.md`.

## Adding an MCP Tool

The MCP server (`src/mcp/`, started by `crates/cli/src/mcp_server.rs`) uses the
`rmcp` crate.

A tool is a `ToolDef` in `src/mcp/`; read `src/mcp/devtools.rs` for working
examples (they are generic over the session type, so one definition serves both
engines) and `src/mcp/stealth.rs` for how an extra toolset is attached.

1. Declare it with `ToolDef::new(name, title, description, effect, schema,
   handler)`. The handler is an `async fn(Ctx<S>, Args) -> Result<Output,
   ToolError>`. Pick the `Effect` honestly: `Observe` reads the open web,
   `Inspect` looks at this machine, `Act` changes the page, `Set` changes the
   session idempotently, `Overwrite` writes local files.
2. Return `ToolError::Failed(SeleniumBaseError)` for failures: the server turns it
   into a failure report with the page's state, the hint and the next tools to
   try. Files a tool writes go through the output directory
   (`SB_MCP_OUTPUT_DIR`), never to an arbitrary path.
3. Register it in the group file of the server that offers it (`src/mcp/cdp/`,
   `src/mcp/sb/`: `navigation.rs`, `page.rs`, `input.rs`, ...),
   and review the insta snapshots of the tool lists (`tests/offline/snapshots/`):
   run `cargo test -p seleniumbase-rs --features mcp-server --test offline
   mcp_tool_lists`, read the diff with `cargo insta review`, accept it with
   `cargo insta accept` (both come with `cargo install cargo-insta`; without
   it rerun the test with `INSTA_UPDATE=always` and read `git diff`), and
   commit the `.snap` files.
4. Test it without Chrome first (`tests/offline/mcp_cdp.rs`, `tests/offline/mcp_devtools.rs`),
   then with a real Chrome in a `*_chrome.rs` test if it reads a page.
5. Document it in `docs/tutorials/mcp_server.md`, add it to `CHANGELOG.md`, and
   give it an entry in `parity/api.toml` if upstream has the same tool.

## Adding an `sbrs` Subcommand

1. Add the new variant to `Commands` in `crates/cli/src/sbrs.rs` with an
   idiomatic `///` description (its first paragraph is the short help).
2. Declare its arguments and flags with `#[usage(...)]` attributes on the fields,
   as the neighbouring variants do (`long`, `short`, `default`, `conflicts(...)`,
   `value_enum`; a switch takes `bool_value`).
3. Add a handler branch in `async fn run`.
4. If the command launches a browser, prefer creating a `BaseCase` through
   `run_browser_test()` so cleanup is deterministic.
5. Write `completions/sbrs.usage.kdl` and `docs/help/cli_reference.md` again with
   `SB_UPDATE_COMPLETIONS=1 cargo test -p seleniumbase-rs-cli --bin sbrs usage_spec`;
   the same test fails in CI when they are stale. It writes the man page `man/man1/sbrs.1`
   too; `man/man1/sbrs-mcp.1` comes from
   `SB_UPDATE_COMPLETIONS=1 cargo test -p seleniumbase-rs-cli --bin sbrs-mcp man_page`.
6. Update `docs/help/commander.md` and `README.md` if the command is user-facing.

## Adding a Profile Payload Field

External profile payloads are parsed in `src/profile_payloads/profile.rs`.

1. Add the field to `ProfileParams` (or the appropriate nested struct).
2. Map it to `BrowserConfig` or `Fingerprint` in `to_browser_config()` and
   `browser()`.
3. Add a unit test for parsing and round-tripping.
4. Update `docs/tutorials/browser_profiles.md`.

## Binary Patching

`ChromedriverPatcher` modifies a local chromedriver binary to help evade
binary-signature detection.

- Patches are defined as `EnginePatch` structs in `src/ext/undetected/patcher/`.
- Each patch has a human-readable `id`, byte sequence search/replace, and
  optional marker detection.
- Add new patches to `ChromedriverPatcher::default_patches()`.
- Always test patches against the driver versions listed in
  `docs/help/binary_patching.md`.
- Backups are stored next to the binary with `.sb-backup` extension.

## Writing Documentation

- All public items should have doc comments (`///`).
- Use examples in doc comments; they run as doctests.
- User-facing tutorials go in `docs/tutorials/`.
- Reference/help pages go in `docs/help/`.
- AI-agent guidance goes in `GEMINI.md`.
- After adding a page, add it to `docs/SUMMARY.md`.
- The user docs of the stealth crates live on this site, under `docs/stealth`
  (and the stealthy `docs/scraping` pages): the Docs7 site builds only this
  repository's `docs/` and `docs/docs.json`. The stealth repository's `docs/`
  holds design and contributor notes; a page there is not on the site.
- A user-visible change also gets an entry in `CHANGELOG.md`.
- Say what was verified and how. A claim like "works in Chrome" needs a real
  Chrome behind it; otherwise say it was checked against the mock or by reading.
- Keep auto-synced metadata blocks (`<!-- auto-sync:START ... -->` in root docs
  and `{/* auto-sync:START ... */}` in `docs/`), layout trees, and parity docs in
  sync with `mise run sync-docs` (or `mise run sync-docs --full` after public API
  or CLI changes), and verify with `mise run check-docs`.
- Enable the pre-commit hook once per clone with `mise run install-hooks`
  (`git config core.hooksPath .githooks`); it automatically syncs and stages
  metadata/layout docs when `src/**`, `crates/**`, `Cargo.toml`, or
  `parity/api.toml` changes are committed.
- Build the book locally before pushing: `mdbook build`.

## Working with AI Assistants

Assistants are welcome, and the repository is set up for them: `GEMINI.md` holds
the repository rules and module map for Antigravity, `llms.txt` indexes the docs,
`rust-analyzer.toml` makes analysis cover the
optional features, and `docs/tutorials/vibe_coding.md` shows how to use the MCP
servers to explore a page and export a test. Whoever opens the pull request owns
the result:

- Run the checks yourself and report their exit codes; do not paste "it should
  pass".
- Read the diff. Reject tests that cannot fail, assertions that were loosened to
  make a test pass, and `sleep` calls added instead of waits.
- Do not let an assistant mark a parity entry `implemented` without code and a
  test, or invent an API: check it against the code or the library's docs.
- Keep secrets out of prompts, logs and committed files.

## Opening a Pull Request

1. Branch from `main` unless told otherwise.
2. Keep commits focused and atomic, with conventional-commit subjects
   (`feat(scope): ...`, `fix(scope): ...`, `test: ...`, `docs: ...`, `refactor: ...`).
   Commits carry no co-author or tool trailers, and never contain secrets.
3. Update the tests, `CHANGELOG.md` and the docs in the same change.
4. Fill out the PR description with:
   - What changed and why.
   - Verification commands that passed.
   - Any breaking API changes and migration notes.
5. Ensure CI is green.

### PR review checklist

- [ ] `cargo fmt --all -- --check` is clean.
- [ ] `cargo clippy --all-targets --features "mcp-server test-util testing bdd" -- -D warnings` is clean.
- [ ] `cargo nextest run --features "mcp-server test-util testing bdd"` passes.
- [ ] `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --features "mcp-server test-util testing bdd"` is clean.
- [ ] `cargo deny check` and `mise run unsloppy-gate` are clean.
- [ ] A new `[[bin]]`, `[[bench]]`, `[[example]]` or `[[test]]` is in the
      `Dockerfile` skeleton.
- [ ] `parity/api.toml` and `docs/why-rust/parity.mdx` are updated for a new API.
- [ ] `mise run mdx` and `mise run check-docs` succeed if docs changed.
- [ ] New public items have doc comments.
- [ ] New features are covered by tests or examples.
- [ ] Documentation reflects the change.
- [ ] No third-party anti-detect product names or trademarks were added.

## Publishing

The crate is not published to crates.io; it is distributed from the repository.
To publish a change to `main`:

1. Run the full verification matrix on the exact commit you will push.
2. `git fetch`, and confirm `origin/main` has not moved since you started.
3. Push as a fast-forward only (for example
   `git push origin <commit>:refs/heads/main`), then check that your local
   branch and `origin/main` are the same commit.
4. Never force-push.

A docs-only commit on top of a commit that passed the checks may be pushed
after it, and its message should say so.

## Licensing

By contributing, you agree that your contributions will be licensed under the
same license as the project (MIT).
