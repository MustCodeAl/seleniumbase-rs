# AGENTS.md

Instructions for AI coding agents working in this repository (any tool that reads
`AGENTS.md`). Humans want `CONTRIBUTING.md`. `CLAUDE.md` is the longer module map
and the rules for Claude Code; `COPILOT.md` is the short Copilot guide. If they
disagree, this file and `CLAUDE.md` win. If you write browser tests *with* this
crate rather than change it, go to "Writing browser tests with seleniumbase-rs"
below.

## What this is

`seleniumbase-rs` is a Rust port of Python SeleniumBase 4.58.3 and of its MCP
server (crate `seleniumbase-rs`, MIT, Rust 1.100, not on crates.io). Two engines:
WebDriver (`src/browser`, `src/api`, built on `thirtyfour`) and a pure CDP engine
(`src/sb_cdp`). MCP servers live in `src/mcp`. The
library has no binary: the CLI (`sbrs`, `sbrs-mcp`) is the workspace package
`seleniumbase-rs-cli` in `crates/cli` (helpers in the library's `src/cli`).
Optional features of the library are off by default. The experimental
stealth scraping layer (wire fingerprints, TLS and HTTP/2 impersonation) is not
here: since 0.3.0 it lives in
[seleniumbase-rs-stealth](https://github.com/MustCodeAl/seleniumbase-rs-stealth)
and depends on this crate's public API.

## Read first

1. `CLAUDE.md`: the module map, the commands, what has bitten before.
2. The file you are about to change, and the tests next to it.
3. `parity/api.toml` (and `docs/why-rust/parity.md` / https://mustcodeal-seleniumbase-rs.docs7.io/why-rust/parity) before adding or changing any public API. Python `get_*` methods are already mapped to idiomatic Rust methods without `get_`.
4. `docs/design/api_guidelines_audit.md`: the crate's strict Rust API rules (C-GETTER, C-CONV, C-CTOR, C-COMMON-TRAITS).

## Commands

```bash
export CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
cargo fmt --all -- --check
cargo clippy --all-targets --features "mcp-server test-util testing bdd" -- -D warnings
cargo test --features "mcp-server test-util testing bdd"
cargo clippy -p seleniumbase-rs --all-targets --features "mcp-server test-util testing bdd allure tui plugins turso" -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --features "mcp-server test-util testing bdd"
cargo deny check
```

These are the gate. A change is done, and a commit may be pushed, only when every one exits 0
on that exact commit. `cargo doc` with `-D warnings` is part of it: a broken intra-doc link fails
the release. In seleniumbase-rs-stealth the doc check runs with `--all-features` (its sessions
`HttpSession` and `HybridSession` sit behind the `network` feature), and a link may only name an
item that exists in the version of this crate the stealth crate depends on.

- Run the narrowest test while you work (`cargo test --lib <filter>`,
  `cargo test -p seleniumbase-rs --test offline <module>::`); run the whole set once, at the end.
- Tests that need a real Chrome are modules of `tests/chrome` and are `#[ignore]`d.
  Run one module: `cargo test -p seleniumbase-rs --test chrome mcp_cdp_chrome -- --ignored`.
  `browser_smoke`, `edge_msedgedriver` and `firefox_geckodriver` stay separate binaries.
  Tests that run the `sbrs` binaries are in `crates/cli/tests`
  (`-p seleniumbase-rs-cli --test offline` or `--test chrome`).
- Count failures from the exit code and the `test result:` lines, not from a
  filtered search of the output.
- Do not run two heavy cargo commands at once, and do not share one
  `CARGO_TARGET_DIR` between several checkouts or worktrees: they overwrite each
  other's compiled library and doctests fail. Never `cargo clean` a directory
  someone else is using. With [mr-boxington](https://mr-boxington.jdx.dev)
  (`mbx`) each checkout gets its own managed target and compiled work is shared
  through its cache; keep running plain `cargo` and set neither
  `CARGO_TARGET_DIR` nor `RUSTC_WRAPPER`. This repo uses mbx (mr-boxington) for
  Cargo build caching on a separate APFS volume. Always allow mbx to replace
  local target/ directories with managed symlinks rather than keeping local
  target/ folders.

## How to work

- **Test first.** Write the signature (`todo!()` body) and the tests, make the
  type checker happy, implement, run the narrow test, refactor. A bug fix gets a
  test that fails without the fix.
- **Prefer structural tools over text search** when you have them: a code index
  or a language server for symbols and callers, `ast-grep` for code shapes. Read a
  slice of a file, not all of it. Recommended: [TokenSave](https://github.com/aovestdipaperino/tokensave)
  (`tokensave init` here, then its MCP tools for symbols, callers, impact and
  file reads) and [RTK](https://www.rtk-ai.app/) (run `cargo`, `git` and test
  commands as `rtk cargo test` and so on, to get condensed output with the same
  exit codes). When `.tokensave/` exists, search and read code through TokenSave
  rather than `grep` or whole-file reads. For builds, mr-boxington (`mbx`)
  caches compiled work across checkouts and worktrees. [Warp](https://www.warp.dev) is an optional
  terminal; every command works in any terminal.
- **Check external APIs against their documentation**, not memory (crates,
  protocols, browser flags).
- **Follow strict Rust API Guidelines and parity mappings (R1 - R50 from `docs/design/api_guidelines_audit.md`):**
  - **No `get_` getters (R3 / C-GETTER / D2):** Never add a `get_` prefix to getters on `BaseCase`, `Element`, `Page`, or any other type. A getter is `foo()` or `foo_mut()`, never `get_foo()`. Python SeleniumBase getters (`get_text`, `get_title`, `get_current_url`, `get_cookies`, `get_attribute`, etc.) are mapped to Rust methods without `get_` (`text`, `title`, `current_url`, `cookies`, `attribute`, etc.). Check `parity/api.toml` and `docs/why-rust/parity.md` (or https://mustcodeal-seleniumbase-rs.docs7.io/why-rust/parity) first — Python methods are already tracked and mapped to their idiomatic Rust equivalents. Never add redundant `get_*` aliases that violate Rust API conventions.
  - **Standard conversions & traits (R2, R9, R10 / C-CONV, C-COMMON-TRAITS):** `as_` for cheap borrow, `to_` for costly conversion, `into_` for consuming (C-CONV). Value types must implement standard traits: `FromStr`, `Display`, `Debug`, `Clone`, `PartialEq`, `Eq`, `Hash`.
  - **Constructors & builders (R4, R5, R34 / C-CTOR, C-BUILDER):** Constructors are `new()`, `try_new()` for fallible. Builders are separate types whose setters match field names (no `with_`), and `.build()` validates and returns `Result`.
  - **Strong typing (R6, R7, R13 / C-NEWTYPE, C-CUSTOM-TYPE):** Use enums or newtypes rather than bare `bool` or string primitives. Add `#[non_exhaustive]` on public types that may grow.
  - **Trait design (R11, R12, R32, R39 / C-SEALED, C-DEREF):** Sealed traits when not intended for outside implementation; never use `Deref` for inheritance; native `async fn` in traits; use closed enums and pattern matching over open visitor traits.
  - **Errors & Panics (R14, R15, R16, R33 / C-GOOD-ERR):** Return typed `Result<T, SeleniumBaseError>` keeping sources (`#[source]`); never `Result<_, String>`; no `unwrap()` in production; no panic continuation (`catch_unwind`) or silent lock recovery; library code never calls `std::process::exit`.
  - **Memory, RAII & Signatures (R17, R27, R28, R35, R45-R47):** No `unsafe` in library code (`// SAFETY:` comment mandatory in tests); `Drop` must not block or fail silently; no `Arc`/`Rc`/`Box<dyn Trait>` in public signatures (services are cheap `Clone` handles); use `checked_`/`saturating_` arithmetic.
  - **Clean documentation & output (R18, R21, R24, R25):** Every public item has documentation (`# Errors`, `# Panics`, `# Examples`); one canonical path per item (no glob imports); no `println!`/`eprintln!` in library code (use `tracing`); all code must pass `cargo clippy` with zero warnings.
- **Match the neighbours:** `thiserror` errors in the library, a doc comment on every
  public item, `tracing` instead of `println!`. `src/lib.rs` turns on
  `clippy::unwrap_used` and `clippy::expect_used` for everything outside `cfg(test)`, and
  `clippy::allow_attributes_without_reason`: return an error or use an infallible form, and
  where a panic can only be a bug (a constant regex) say so with
  `#[expect(clippy::expect_used, reason = "...")]`. Prefer `#[expect(lint, reason)]` to
  `#[allow]`: it fails once the exception is no longer needed. `src/mcp` and `src/sb_cdp` also
  use the pedantic lint set, where a function over 100 lines fails.
- **Do not edit generated files by hand:** `docs/why-rust/parity.md` is generated from
  `parity/api.toml` (`mise run parity-docs`).
- **A new `[[bin]]`, `[[bench]]`, `[[example]]` or `[[test]]`**, in either
  manifest, must also be listed in the `Dockerfile` skeleton step
  (`tests/dockerfile_skeleton.rs` checks). Keep `usage` and other command-line
  dependencies in `crates/cli` (`tests/library_manifest.rs` checks).
- **After changing the command line** (`crates/cli/src/sbrs.rs`), write the
  generated `completions/sbrs.usage.kdl` and `docs/ecosystem/cli/reference.md` again with
  `SB_UPDATE_COMPLETIONS=1 cargo test -p seleniumbase-rs-cli --bin sbrs usage_spec`
  (that also writes `man/man1/sbrs.1`; the man page of `sbrs-mcp` is written by
  `SB_UPDATE_COMPLETIONS=1 cargo test -p seleniumbase-rs-cli --bin sbrs-mcp man_page`).
- **After changing a public method of `BaseCase` or the pure CDP engine**, write
  `src/mcp/dev/api_index.json` (what the `dev` MCP server's `find_api` searches)
  again with `SB_UPDATE_API_INDEX=1 cargo test -p seleniumbase-rs --features
  mcp-server api_index`; a test fails when it is stale.
- **Update the docs and `CHANGELOG.md`** with the change.

## Honesty rules

- Never claim a test, build or lint passed unless you ran it and saw it pass.
  Report the commands and their exit codes.
- Say what was verified on a real browser and what only against the mock or by
  reading the code.
- Never mark a `parity/api.toml` entry `implemented` without code and a test; use
  `composed` only when you named the Rust path and it exists, and give every
  `not-applicable` a reason specific to that API.
- Do not weaken or delete an assertion, or add a `sleep`, to make a test pass.
  Fix the cause.
- Before you write a status (the fix lanes of `docs/design/api_guidelines_audit.md`,
  `ROADMAP.md`, `CHANGELOG.md`, a hand-off note), check each claim in the code: a lane is
  "done" only when the code shows it. Say "not checked" rather than guess.

## Boundaries

- No secrets in code, tests, logs, prompts or commits.
- No force-push, no history rewrites on shared branches, no publishing to
  crates.io, and nothing that changes the repository's CI or release settings
  without being asked.
- Commit with conventional-commit subjects (`feat(scope): ...`, `fix: ...`,
  `test: ...`, `docs: ...`), small and one concern each. Commits carry no
  co-author or tool trailers.
- Push only when asked: gate the exact commit, `git fetch`, confirm the remote
  did not move, push as a fast-forward, and check that local and remote match.
- Keep third-party anti-detect product names and trademarks out of code, docs and
  tests (see `CONTRIBUTING.md`).
- The stealth work is written as our own code; do not add a dependency on the
  projects it takes ideas from, and do not copy their code or folder layout.

## Releases

Work reaches `main` only through a release branch and a pull request; never push `main`
directly. v0.12.0 is the model: branch `feat/v0.12.0-release`, PR #52, tag on its merge commit.

1. Each finished lane is gated on its own (the commands above), then merged into the release
   branch `feat/vX.Y.Z-release`, cut from `main` and named for the next version (breaking
   changes before 1.0 raise the minor number).
2. On the release branch, bump `version` in `[workspace.package]` of `Cargo.toml` (both packages
   share it), turn `[Unreleased]` into the `## [X.Y.Z] - date` section of `CHANGELOG.md`, and
   write the generated files again:
   `SB_UPDATE_COMPLETIONS=1 cargo test -p seleniumbase-rs-cli --bin sbrs --bin sbrs-mcp -- usage_spec man_page`.
3. Merge `origin/main` into the release branch and run the whole gate on that exact commit.
4. Push the release branch to GitHub and open a pull request into `main`. The owner merges it.
5. Tag `vX.Y.Z` (annotated) on the PR's merge commit and push the tag to both remotes. GitLab's
   `main` keeps its own `context7.json`: merge GitHub's `main` into it, keeping GitLab's side.
6. GitLab builds the binaries from the tag: `release:binaries` (Linux x86_64 and arm64),
   `release:macos` (arm64 and x86_64) and `release:windows` (x86_64). `release:github` then
   attaches them to the GitHub release of the tag through the protected CI variable `GH_PAT`.
   GitHub Actions has not run since the account was locked for billing (November 2026), so do
   not rely on `.github/workflows/release.yml`. Check the result:
   `gh release view vX.Y.Z -R MustCodeAl/seleniumbase-rs`.
7. seleniumbase-rs-stealth releases the same version the same way. Its gate is `cargo fmt --all
   -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`,
   `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features` and
   `cargo deny --all-features check`.

Only release branches (`feat/vX.Y.Z-release`, gated, for their pull request), the merges of those
pull requests and release tags go to GitHub. A lane branch stays local, or goes to GitLab to be
gated there.

## Machine limits

Builds are heavy. Keep `CARGO_BUILD_JOBS` low, work in your own worktree, commit
often, and save work as a commit before you stop. A slow first run of a freshly
written script on macOS is normal: warm it once in tests that fake executables.

## Using this crate from an agent

If you are driving a browser rather than editing the crate, use the MCP servers
(`sbrs-mcp --server cdp`): page inspection, selector diagnosis, console
and network views, an accessibility audit, a debug bundle, and an export of the
session as a Rust test. Load the browserless `dev` server next to it
(`sbrs-mcp --server dev`): it finds API methods, converts Python tests, explains
`sbrs` commands, errors and settings, and installs drivers. `sbrs-mcp install
claude-code` (or `codex`, `cursor`, ...) registers both servers with a client. The
workflow is in `docs/tutorials/vibe_coding.md`; `llms.txt` lists the docs worth
reading.

## Writing browser tests with seleniumbase-rs

For an assistant that writes tests *with* this crate, in a user's project or in
`examples/` and `docs/`; the rules above are for changing the crate. They follow
the checklist that thirtyfour publishes as
[Reliable AI-Generated Tests](https://github.com/stevepryde/thirtyfour/blob/main/docs/src/getting-started/reliable-tests.md),
written for this crate's API. `docs/best-practices.md` explains each rule
with a do and an avoid. If you are not sure a method exists, ask the `dev` MCP
server (`find_api`) before you write the call.

1. **The fixture owns the browser.** With the feature `testing`, a test asks for
   `sb: Sb` (WebDriver) or `sb_cdp: SbCdp` (pure CDP) and puts its steps in
   `sb.run(async |sb| { .. })` or `sb_cdp.run(async |page| { .. })`, which
   launches the browser, reruns when configured, keeps evidence and closes the
   browser on every path. Without the feature use `run_browser_test` or `run_cdp_test`. Never call
   `BaseCase::new` or `Browser::launch` in a test body without a close that
   cannot be skipped.

   ```rust
   use seleniumbase_rs::testing::{rstest, sb, Sb};
   use seleniumbase_rs::{tokio, Result};

   #[rstest]
   #[tokio::test]
   async fn cart_shows_the_total(sb: Sb) -> Result<()> {
       sb.run(async |sb| {
           sb.open("https://shop.example.com/cart").await?;
           sb.assert_text("$42.00", "#total").await
       })
       .await
   }
   ```

2. **Import from `seleniumbase_rs` only.** Start a file with
   `use seleniumbase_rs::tokio;` (or add `tokio` to the braces of the import
   you have) before `#[tokio::main]` or `#[tokio::test]`. The manifest of a test
   crate lists `seleniumbase-rs` (feature `testing`) and nothing else; see
   "Imports and dependencies" in `docs/tutorials/getting_started.md`.
3. **Use selectors the application owns:** `#id`, `[data-testid="total"]`,
   `link=Sign in`. Not `:nth-child`, generated class names or long paths.
4. **Never sleep to wait.** No `sb.sleep(..)`, no `tokio::time::sleep`, no poll
   loop. Actions and assertions already wait (10 seconds by default). For the
   rest: `sb.wait_for_element_visible("#toast", 10)`,
   `sb.wait_for_text("Saved", "#status", 10)`,
   `sb.wait_for_element_absent(".spinner", 10)`; pure CDP
   `page.locator(".spinner").wait_for(State::Absent)`.
5. **Assert with the retrying assertions:** `sb.assert_text(text, selector)` (text
   first), `assert_exact_text`, `assert_element`, `assert_title`; pure CDP
   `locator.expect().to_have_text(..)`. Not `text` plus `assert_eq!`: it reads
   once. End every call with `?`.
6. **Scope the query and know how many match.** A selector or a `Locator` acts on
   the first match. Put the container in the selector
   (`#cart [data-sku="B-7"] .remove`, not `.remove`); `switch_to_frame(..)` before
   an iframe and `switch_to_default_content()` after; pure CDP chains
   `page.locator("#cart").locator(".remove")`. When exactly one must match,
   `page.locator("#checkout").strict()` (pure CDP) fails on two and says how many,
   and `page.locator("#checkout").expect().to_have_count(1)` checks it on its own.
7. **Find again, do not hold elements.** Pass selector strings, which find the
   element again on each call, or keep a `Locator`. An `Element` from
   `find_element` goes stale when the page re-renders.
8. **Cleanup runs on every path.** Do not call `quit` inside `sb.run` or
   `run_browser_test`. A `Browser` you launch is closed before you return the
   outcome, so a failed step cannot skip it:

   ```rust
   let outcome = steps(&page).await;
   browser.close().await?; // whether the steps passed or failed
   outcome
   ```

   A pool lease is `release().await`d and the pool `close().await`d the same way.
9. **Keep the failure evidence bounded.** The fixture writes
   `latest_logs/<test id>/screenshot.png`, `page_source.html` and
   `basic_test_info.txt`. Add to it with `sb.save_screenshot_to_logs()` and
   `sb.save_page_source_to_logs()`. Never print page source or put it in a
   message. A HAR has no bodies unless you ask; cap them with
   `HarOptions::new().content(true).max_content_bytes(256 * 1024)`. Set
   `SB_TIME_LIMIT` so that a hung test ends.
10. **One browser, context or lease per concurrent flow.** Do not run two flows
    on one tab or one `Page`. Use `BrowserPool::acquire()` per flow (a `Lease` is an
    isolated context and a tab) or `browser.new_context()`.
11. **Headless in CI, set outside the code:** `SB_HEADLESS=true cargo test`. The
    fixtures read it. Do not write `BrowserConfigBuilder::headless(false)` or `LaunchOptionsBuilder::headless(false)`
    in a committed test.
12. **Write a body that is safe to run twice.** `SB_RERUNS` calls the closure
    again, so it must not move out of what it captures (`for p in &paths`, not
    `for p in paths`) and must not rely on what an earlier attempt left behind.
    Do not swallow an error (`let _ =`) or weaken an assertion to get a green run.
13. **Keep raw protocol calls in one helper.** `Page::execute`,
    `Browser::execute` and `BaseCase::execute_cdp_cmd` are Chromium only: put them
    in one module and gate the tests that need them behind a Cargo feature of the
    test crate or `#[ignore = "needs Chrome DevTools"]`. The crate has no WebDriver
    BiDi API.
14. **Test page-driving code without Chrome.** With the feature `test-util`,
    `Browser::new_mocked()` and `sb_cdp.run_with_browser(..)` run a test on a
    scripted browser. Launch a real browser only for what needs one.
15. **Credentials and data come from the run,** not from the file:
    `sb.account()`, `sb.data()`, `sb.variables()` (`SB_ACCOUNT`, `SB_DATA`,
    `SB_VARIABLES`). No literal password, token or account name in a test.

Where the crate cannot enforce a rule (no strict single match or scoped query on
`BaseCase`, no hard time limit outside the fixtures, nothing that refuses a
sleep), the page lists it under "What the crate cannot enforce yet".


## Done means

The change compiles, its tests pass, the gate commands above are clean, the docs
and changelog are updated, and your report says what ran, what did not, and what
you could not verify.
