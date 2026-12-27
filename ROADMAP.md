# Roadmap

What is done, what is missing, and what to build next, in order. Update the
status lines as work lands. The goal is feature parity with the latest Python
[SeleniumBase](https://github.com/seleniumbase/SeleniumBase) (4.60.4) and
[seleniumbase-mcp](https://github.com/seleniumbase/seleniumbase-mcp), designed
the way a Rust library would be, not copied from Python's architecture.

Design rules that apply to everything below:

- One canonical name per capability. No aliases (`type_text`, not `type` and
  `type_text`).
- Strong types and enums over booleans and strings; builders for complex
  construction; errors as `SeleniumBaseError`.
- Every feature ships with tests. Browser-dependent tests are `#[ignore]` and
  named in the table below; everything else runs in plain `cargo test`.
- Quality gate: `cargo fmt --all -- --check`, `cargo clippy --all-targets
  --features "mcp-server test-util testing bdd" -- -D warnings`, `cargo nextest run --features
  "mcp-server test-util testing bdd"`, `cargo test --doc --features
  "mcp-server test-util testing bdd"`, `cargo clippy -p seleniumbase-rs --all-targets
  --features "mcp-server test-util testing bdd allure tui plugins turso" -- -D warnings`,
  `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --features "mcp-server test-util testing bdd"`,
  `mise run unsloppy-gate` and `cargo deny --workspace check`. The Playwright bridge is a workspace crate of its own and is
  gated apart: `cargo clippy -p seleniumbase-rs-playwright --all-targets -- -D warnings` and
  `cargo nextest run -p seleniumbase-rs-playwright`.

## Done

| Area | State |
| --- | --- |
| Dependencies | All direct crates at their latest releases, except the two plugin crates (`seleniumbase-rs-plugin`, `seleniumbase-rs-plugins-builtin`): they are git dependencies pinned by `rev` (`Cargo.toml`, with `allow-git` in `deny.toml`) until they are on crates.io. |
| Request interception and per-context proxies | `Page::intercept` with typed rules; `ContextOptions` and `BrowserPool::acquire_with` give a lease its own proxy, with the password answered per session. Verified on real Chrome. |
| Shared engine traits, `prelude`, and `ErrorRemediation` | `Page::js_errors`, `BaseCase::pure_cdp_page`, `seleniumbase_rs::prelude`, `ErrorRemediation` recovery taxonomy, and five sealed capability traits (`BrowserApi`, `ElementApi`, `AssertionApi`, `ScreenshotApi`, `CaptchaApi`) implemented for `sb_cdp::Page` and `BaseCase` (native `impl Future + Send`, `&self` read receivers). Fingerprint spoofing (`*FingerprintExt`) lives in `seleniumbase-rs-stealth`. |
| Accessibility audits (`axe-core`) | `assert_accessibility()`, `assert_accessibility_with()`, `accessibility_report()`, and `accessibility_report_with()` across `sb_cdp::Page`, `BaseCase` (CDP and WebDriver paths), and `AssertionApi`, with typed `WcagLevel`, `AccessibilityOptions` builder, `AccessibilityImpact`, `AccessibilitySource`, and `AccessibilityReport` backed by bundled `axe-core` `4.14.1` (`MPL-2.0` in `deny.toml` and `THIRD_PARTY_NOTICES.md`). |
| Optional `webdriver` feature and `seleniumbase-rs-cdp` crate | `default = ["webdriver"]` builds both `BaseCase` and `sb_cdp` out of the box; `default-features = false` and the lean `seleniumbase-rs-cdp` workspace crate (`crates/cdp`) compile Pure CDP and Layer 0 stealth with zero `thirtyfour` or driver-downloader dependencies. |
| Test plugins | `plugins::observer::{Plugins, TestPlugin, PageEvidence}`, with `ScreenshotOnFailurePlugin`, `PageSourceOnFailurePlugin`, and `plugins::reports::{ReportPlugin, RunReporterPlugin, ResultStorePlugin}`. Hooks run around a test and see the page on failure, with `BaseCase` and `sb_cdp::Page`. Tested without a browser and through the Pure CDP mock; the `BaseCase` runner is not yet run on a real driver. |
| Turso storage (`turso` feature) | `ResultStore` and `sbrs report` for test-run history and flaky tests; `ProfileVault` for encrypted profiles (`zeroize::Zeroizing` key/buffer handling added in `0.13.0`). |
| Browser pool | `BrowserPool`, `Lease`, `BrowserContext`, `SessionStore`: bounded, fair, isolated, recycled, with in-memory session sharing. Verified on real Chrome. |
| WebRTC leak shield | `Page::webrtc_report`, `Page::shield_webrtc`, `LaunchOptionsBuilder::{shield_webrtc, webrtc_policy}` (the existing `WebRtcPolicy`). Verified on real Chrome. |
| Behavioural stealth engine | `sb_cdp::human::{behavior, humanize}` (pure, seedable) and `Page::human` (click, type, scroll at a human pace). Verified on real Chrome. |
| Profile randomisation | Provided by [seleniumbase-rs-stealth](https://github.com/MustCodeAl/seleniumbase-rs-stealth) (`Fingerprint::randomized` and presets). |
| Pure CDP engine (`sb_cdp`) & Driverless Firefox BiDi (`firefox_bidi`) | `Browser`, `Page`, `Locator`, input (pipelined `Mouse::drag` + combined `poll_actionable_center`), worker scope (`WorkerOverrides`, `add_worker_init_script`, unified `Target.setAutoAttach` with `Runtime.runIfWaitingForDebugger`), cookies/storage/window/emulation, retrying assertions, mock browser, CAPTCHA solving, cross-origin/OOPIF frames (`page.locator("#frame").locator("button")`). Driverless Firefox WebDriver BiDi (`firefox_bidi::{FirefoxBidiBrowser, FirefoxBidiOptions, BidiAuthAction, BidiEvent}`) connects directly over `--remote-debugging-port` WebSocket without `geckodriver` (tested via `MockBidiServer` + `#[ignore]` `tests/standalone/firefox_bidi_live.rs`). |
| MCP `cdp` server | `40` pinned tools in `tests/offline/snapshots/offline__mcp_tool_lists__cdp.snap` (plus optional `wait_for_email` when `plugin-imap` is enabled), mock-tested (`tests/offline/mcp_cdp.rs`, `tests/offline/mcp_tool_lists.rs`) and verified on real Chrome (`tests/chrome/mcp_cdp_chrome.rs`). |
| MCP `driver` / `sb` servers | `driver`: `39` pinned tools; `sb`: `103` pinned tools (with 1 core stealth tool `patch_chromedriver` plus developer tools); tool snapshots pinned in `tests/offline/mcp_tool_lists.rs`. |
| MCP `dev` server | A fourth server with no browser (`mcp::Profile::Dev`, `mcp::dev::host`): `find_api`, `parity_lookup`, `python_to_rust`, `scaffold`, `scaffold_plugin`, `cli_help`, `list_plugins`, `plugin_info`, `install_driver`, `explain_error`, `check_config`, `diagnose_environment`, `unsloppy_check` (13 tools, plus optional read-only `tokensave_query` when `mcp-tokensave` is enabled). The `find_api` index is generated by a test (`src/mcp/dev/api_index.json`). |
| `sbrs-mcp` and `sbrs-dev` binaries | `--server cdp\|driver\|sb\|dev`, default `sb`, over stdio or streamable HTTP (`--listen`). `sbrs-mcp install\|uninstall\|clients\|repair\|upgrade\|audit` manage the browser server (`seleniumbase`) and the `dev` server (`seleniumbase-dev`) across 46 AI clients via `mcp-dock-lib-rs` (`crates/cli/src/mcp_install/`, tested against a temporary config folder, never a real client). With the `mcp-client` feature, which is on by default, `tools`, `call`, `batch`, `resources`, `read`, `prompts` and `prompt` call the tools of a server from the command line. `sbrs-dev` handles plugin authoring (`plugin new\|preview\|check`). |
| `sbrs` CLI | `encrypt` and `decrypt` (Argon2id + AES-256-GCM `sbenc2:` tokens, reading `sbenc1:` legacy tokens, passphrase as `SecretString` from `SB_ENCRYPTION_KEY` or prompt). Every command starts a fresh browser (`--url`, `--start-page`, `SB_START_PAGE`, `--user-data-dir`, global options, `--fingerprint FILE` / `SB_FINGERPRINT`). |
| Debug prompt | `BaseCase::breakpoint`, `sb_cdp::Page::breakpoint` and `common::debug_prompt` pause a test with the browser open and read commands at the `(sbdb) ` prompt; skipped when standard input is not a terminal. The `sb` and `sb_cdp` fixtures of the `testing` feature run the prompts of `--debug-on-start`, `--sbdb` (`--debug-on-fail`, `--debug`), and `--debug-on-exit` (`testing::lifecycle`); `run_browser_test` does not. |
| Test runner | `sbrs test` runs `cargo test` or `cargo nextest` and takes the options of `config::test_options`, with `-k`, `-m`, `-n`, `-s`, `--list`, `--runner`, `--reruns`, `--time-limit`, the `sbdb` debug modes, the evidence and report options and `--all-scripts`; it empties or archives `latest_logs/` and `downloaded_files/` first. The `sb` and `sb_cdp` fixtures (feature `testing`) rerun, enforce the time limit and leave the evidence of a failure; Gherkin scenarios run through rstest-bdd (feature `bdd`) with the 98 built-in steps. `sbrs bdd-options` maps behave's `-D` options. Pages: `docs/guides/write-tests/rust-test-tooling.md`, `docs/guides/configure-runs/tracing.md`. |
| BaseCase | Actions wait for their element; `nested_click`, `solve_captcha`, `fast_type`, `js_click_if_visible`, `gui_element_rect`/`gui_element_center`, `jq_format`, `post_message`, `save_as_html_to_logs`, `save_teardown_screenshot`, `switch_to_default_driver`, `wait_for_angularjs`, `saved_cookies` (`get_` prefixes removed for Rust idioms). |
| Toolchain and dependencies | Rust 1.100 (`rust-version`, `rust-toolchain.toml`, `Dockerfile`, `mise.toml`), `zip` 9.0, pure-Rust PDF 1.4 test writer (removed `printpdf` / `bincode`), lightweight `SpanTimingLayer` (removed `tracing-timing`), and a current lockfile. `cargo audit` reports no vulnerabilities (`docs/design/security_triage.md`); `cargo deny --workspace check` passes (`RUSTSEC-2025-0141` and `RUSTSEC-2025-0057` eliminated). |
| Chromedriver that matches Chrome | `browser::driver_version` compares major versions. The launcher downloads the driver of Chrome's milestone when the cached one differs, and `sbrs install` and `sbrs doctor` make the same check. A replaced driver is written as a new file, because macOS kills a signed binary that is overwritten in place. Driver 155.0.8059.40 is installed here; the real-driver suites in section 1 are still to be run. |
| Parity honesty audit | 26 manifest entries that did less than their Python method were fixed (with tests; the page scripts are in `src/api/page_scripts.rs`) or re-marked in `parity/api.toml`; the composed CDP entries carry a real note each. Unit tests run without a browser; the real-browser checks are `#[ignore]`d in `src/api/page_scripts.rs` (pure CDP) and `tests/chrome/parity_honesty_chrome.rs` (chromedriver). |
| Per-file review pass | Bugs found by reading were fixed, each with a test, across the book (`docs/`), `src/api` (the top-level modules and `base_case_impls`), `cli`, `common`, `plugins`, the stealth page scripts, `utils/extensions` and the Playwright path. The CLI generators and recorders are run as the real binary in `crates/cli/tests/offline/cli_generators.rs` and `crates/cli/tests/offline/cli_objects.rs`. |
| Recorder | Every action `BaseCase` records or the live recorder captures becomes a call in the generated Rust. What cannot be generated becomes a `// skipped:` comment that says why, and `ActionRecorder::try_record` refuses such an action (`UnsupportedAction`) and names the closest known one. |
| Knowledge map and plans | `CLAUDE.md` (module map, checks, gotchas) and `docs/design/stealth_parity_plan.md` (20 work packages for the stealthscraper-rs feature set, JA3/JA4 and Akamai impersonation). |
| Stealth scraping layer | Layered stealth and wire impersonation (`identity`, `client`, `network`, `session`, and `h3d`) live in [seleniumbase-rs-stealth](https://github.com/MustCodeAl/seleniumbase-rs-stealth), built strictly on this crate's public API. |

## 1. Finish the parity upgrade

Version 0.18.1 is the current release (see `CHANGELOG.md`); what follows is what is still open.

1. **Verify the WebDriver MCP servers on a real driver.**
   `tests/chrome/mcp_webdriver_chrome.rs` is written but unrun. The chromedriver now
   matches Chrome (155; `sbrs install` fetches the right one), so run it,
   `tests/browser_smoke.rs` and `tests/chrome/mcp_cdp_chrome.rs`, one binary at a
   time, and fix whatever they find.
2. **BaseCase actions wait & per-call timeouts (done; verify on a real driver).**
   `click`, `type_text`, `text`, `hover`, `submit`, `click_link_text`, ... now
   poll for their element up to `set_timeout` (10 s default) and fail with
   `WaitTimeout` naming the selector. The three `tests/browser_smoke.rs` tests
   that prove it (`an_action_waits_for_an_element_that_appears_late` and two
   more) are written but unrun (see item 1). Per-call `*_with_timeout` variants
   (including `click_link_text_with_timeout`, `hover_and_click_with_timeout`,
   `drag_and_drop_with_timeout`, `assert_element_with_timeout`,
   `assert_element_absent_with_timeout`, and `assert_url_contains_with_timeout`)
   are implemented and unit-tested; the MCP layer also passes its own timeout
   by waiting first.
3. **BaseCase semantic differences (documented; decide which to remove).**
   The rest are recorded as `divergence` notes in `parity/api.toml` and shown
   in `docs/why-rust/parity.md`. `click_nth_visible_element` (now 1-based), `scroll_up`
   and `scroll_down` (an amount), `open_new_tab` (`switch_to`) and the arrow keys
   take Python's keywords, and `download_file` fetches over HTTP. The argument order of
   `assert_text`, `assert_exact_text` and `wait_for_text`, the cookie helpers
   (`saved_cookies/<name>.txt`), `find_text`, the deferred and delayed checks,
   the multi-driver methods and the title and URL macros no longer differ from
   Python (see `CHANGELOG.md`). Changing any of the
   rest shifts existing callers, so do it as a deliberate breaking release, not
   quietly.
4. **Python names with no Rust counterpart (done).** Every one is classified
   in `parity/api.toml`: the unittest harness (`setUp`, `tearDown`,
   `setUpClass`, `tearDownClass`, `main`, `run`, `skip`, `has_exception`) is not
   applicable; `google_auth_password` and `type` are composed. The
   jquery-confirm dialogs `jqc_button_input`, `jqc_form_inputs` and
   `jqc_text_input` are implemented as page dialogs (`api::jqc`).
5. **`sbrs` CLI gaps (done).** `caseplans` (alias `case-plans`) and `bdd` (renamed
   from `behave-gui`) are terminal apps behind the `tui` feature instead of
   Tkinter windows; the file-writing modes are `caseplans --starter` and
   `bdd --new`. The BDD Commander runs the marked scenarios with
   `cargo test`, so the steps written in Rust run, and the built-in ones too.
   `objectify`, `extract-objects`, `inject-objects` and `revert-objects` move the selectors of a Rust test into `page_objects.rs` and back, and `mkrec` is
   `sbrs mkrec`, with `codegen` and `record` as aliases. `sbrs` now exits with status 6 and prints the cause when
   one of the file-writing commands fails.
6. **pytest-style options and settings.** Compare the Python `--option` list
   and `SB()`/`Driver()` kwargs with `BrowserConfig`/`RuntimeConfig`; add the
   missing ones. 0.6.0 added the typed Chromium switches (now field-named
   `BrowserConfig::builder()` setters: `dark_mode`, `guest_mode`,
   `incognito`, `devtools`, `headless1`, `chromium_arg`, ...), mobile mode as a whole phone and `--start-page`;
   `parity/api.toml` records the status of the rest. Every option of the pytest
   plugin is now a flag of `sbrs test`, a row of `config::test_options` with its
   `SB_*` variable and settings key, and an `implemented` entry in
   `parity/api.toml`; only the options that do nothing here stay `not-applicable`
   (`docs/guides/write-tests/rust-test-tooling.md` / `docs/why-rust/parity.md`).
7. **Pure CDP: verify the compositions.** Every `sb.cdp.*` method now has a
   mapping in `parity/api.toml`, checked to exist. Check that each composition
   behaves like the Python method (waits, visibility rules), with real-Chrome
   tests for the ones that matter.

## 2. Make future upstream updates cheap (done; keep the manifest current)

Built: `parity/upstream.toml`, `tools/parity/extract_api.py`,
`tools/parity/seed_manifest.py`, `tools/parity/render_docs.py`,
`parity/api.toml`, `tests/offline/parity.rs`, `docs/contributing/upstream-sync.md`, the generated
`docs/why-rust/parity.md`, `mise run parity-*` tasks and a weekly `upstream-watch`
workflow (untested: Actions are billing-locked).

Current state against 4.60.4 (`mise run parity-docs` has the full table): 1114 entries are implemented, 208 composed from existing Rust APIs, 55 not applicable with a stated reason and none `planned` (1377 total; since the test options landed: of the 268 pytest options 244 are implemented and 24 are accepted and ignored). An audit of the entries marked done (three reviewers, two skeptics per finding) found 26 whose Rust did less than, or something other than, the Python method. The methods were fixed where the change was modest (`press_keys`, `select_all`, `set_text`, the deferred asserts, `switch_to_frame_of_element`, `select_option_by_index`, `bring_to_front`, `find_text`, `highlight`, `ad_block`, `check_window` (now the tag-structure levels, as Python 4.55.2 does), and others), and the entries were re-marked where it was not. A second audit of the composed and not-applicable entries found 34 that said more than the Rust does. Fixed in the code: text selectors (`Selector::containing_text`, and `:contains()` in any selector), `Page::evaluate` dropping a final `return`, `goto_if_not_url`, `active_element`, `Locator::{all_waiting, viewport_rect, click_and_hold, flash_with}`, `Browser::{debugging_host, grant_all_permissions, grant_permissions_for}` with all 23 permissions, `Emulation::locale` setting the language, a real test time limit and `set_default_timeout`, the start page opening with `BaseCase::new`, skipped tests, `sbrs version`, `obfuscate` and `unobfuscate`. Re-marked: the ad-block options (the WebDriver engine then only turned images off; they are `composed` now, see below), `--esc-end`, `--rec-sb-cdp` and `gui_click_captcha` became `planned`; the settings file, the failure-artifact options, `skip` and `--rec-sb-mgr` became `composed`; `enable_ws` and `sbrs download` became not applicable; and many notes now say what differs. No entry is `planned` now (the `--reuse-session` options, `caseplans`, `case-plans`, `behave-gui`, `gui-behave` and `gui_click_captcha` were the last, and are done, see below; `--esc-end` and its aliases are done since: `BrowserConfigBuilder::esc_end`, checked against a mock WebDriver and in Chrome 155 by `tests/chrome/esc_end_chrome.rs`; so are `--rec-sb-cdp` and `rec_sb_cdp`: `ActionRecorder::to_cdp_script` writes a recording as pure CDP code for 51 recorded actions, and `tests/offline/recorder_cdp_compiles.rs` compiles the program written for all of them):

- `BaseCase` (0). `install_addon` is done, with `uninstall_addon`: they send geckodriver's `moz/addon` commands to a Firefox session, tested against a mock WebDriver and against a real geckodriver 0.37.1 and Firefox 153 ESR in Docker (`docker/firefox-check`: the request bodies sent by `curl`, and `tests/offline/install_addon_firefox.rs`). `generate_referral`, `generate_referral_chain`, `generate_traffic` and `generate_traffic_chain` are done: real click-throughs that send a `Referer`, checked in Chrome 155 (`tests/chrome/generate_referral_chrome.rs`). So is `set_content_to_frame`, which swaps the page for an iframe's content (`tests/chrome/set_content_to_frame_chrome.rs`).
- pytest options (0). `--reuse-session`, `--reuse_session`, `--rs` and `--rcs` (with `--reuse-class-session` and `--reuse_class_session`, until then marked not applicable) are done: `BrowserConfigBuilder::reuse_session` and `reuse_module_session` share browsers through a process-wide registry of WebDriver sessions that each test attaches to from its own Tokio runtime, cleaned between tests and closed by an idle reaper (`browser::reuse`). A test binary has no end-of-run hook; on macOS and Linux the browser of its last tests still ends with it, because every driver and browser the crate starts is in a process group that a watcher ends when the starting program exits (also when it is killed). On Windows it outlives the binary unless `shutdown_reused_sessions()` is called.
- `SB()` arguments (0).
- `sbrs` (0). `caseplans`, `case-plans` and `bdd` are done as terminal apps (feature `tui`), tested as state machines and as exact `TestBackend` screens; they have not been run in a real terminal by an automated test, since a `tui` build takes over the terminal.
- CDP engine (0). `gui_click_captcha` is done: `Page::gui_click_captcha` moves the operating system's pointer to the checkbox along a human path (feature `gui`); the screen arithmetic, the vendor offsets and the DevTools calls are tested against a mock, and **it has never moved the real pointer or been tried on a live CAPTCHA**. `download_file`, `assert_downloaded_file` and `save_file_as` are done: `Page::download_file`, `download_by_click`, `save_file_as` and `assert_downloaded_file` follow the browser's own download events (`tests/offline/sb_cdp_download.rs` against a mock, `tests/chrome/sb_cdp_download_chrome.rs` in Chrome 155).

The nine ad-block options are `composed`, not finished: a Chromium WebDriver session refuses the page's own requests to the listed hosts (checked in Chrome 155, `tests/chrome/ad_block_chrome.rs`), but a frame of another site still loads and makes its own requests, a URL that names a port is not matched, and Firefox and Safari block nothing. Covering frames needs another mechanism, such as intercepting requests with the Fetch domain (chromedriver gives no event stream for it) or a browser-wide host-resolver rule; neither has been tried.

What is left beyond those is depth: the run-wide knobs (`RunSettings`) cover demo, slow and fast pauses on `open`, `click`, `type_text`, `update_text` and `press_keys` only; and the compositions still want the real-Chrome checks of item 7 above (each composed CDP entry now says how to write it in Rust, but its waits and visibility rules have not been compared with Python's one by one).

## 3. Documentation

`sb_cdp` and MCP chapters in the book; a `.mcp.json` example for each
`--server`; keep `docs/contributing/developer-guide.md`'s module map and
`docs/why-rust/parity.md` current (`sb_cdp`, MCP, CLI, and stealth API reference
pages now live under `docs/`).

## 4. Quality and CI

- Extend the Microsoft Pragmatic Rust Guidelines lint set (enabled in `src/lib.rs` on `cookie`, `mcp`, `sb_cdp`, and `visual`, alongside `[workspace.lints]` in `Cargo.toml` and crate-wide `missing_debug_implementations`/`unwrap_used`/`expect_used`/`allow_attributes_without_reason`) to the rest of the crate, module by module.
- **v0.18.0 test error handling**: remove `allow-unwrap-in-tests = true` / `allow-expect-in-tests = true` from `clippy.toml`, enable `clippy::unwrap_used` and `clippy::expect_used` in tests/benches too, and migrate tests/benches to return `Result<..., ...>` with `?` propagation instead of panicking on unexpected errors.
- GitHub Actions on the account are billing-locked, so no workflow has run
  since the layout change. Re-run them once billing is fixed, starting with the
  `ubuntu-latest` image change on 2026-10-19.
- `cargo deny --workspace check` and `cargo audit` are clean (`docs/design/security_triage.md`).
- Opt-in HDR latency-percentile profiling (`profiling` feature via `quantum-pulse`, `benches/cdp_profile.rs`), standalone native Rust Mermaid validation/rendering (`tools/diagrams` via `sebastian`), and GitLab CI `bench` and `diagrams` jobs are wired in `.gitlab-ci.yml`.

## 5. After the parity upgrade

### Turso (optional `turso` feature, off by default)

- Done: `storage::ResultStore` (runs, results, flaky-test detection), the
  `sbrs report` command, and `storage::ProfileVault` (profiles sealed with
  AES-256-GCM, bound to their id, passphrase changeable in one transaction, with
  `zeroize::Zeroizing` keys and buffers). Covered by unit tests,
  `crates/cli/tests/offline/cli_report.rs` and doctests. See
  `docs/guides/results-and-reports/results-and-profiles.md`.
- Done: the Tauri example (`examples/tauri-profile-manager`, since moved to
  tauri-plugin-sbrs-automation) keeps profiles,
  tags and folders in a `ProfileVault` instead of clear-text JSON, migrating the
  old files only after reading every document back and comparing it. The vault
  passphrase comes from `SB_PROFILE_PASSPHRASE` or the OS keychain. It also has a
  Pure CDP engine (isolated context, per-profile proxy, WebRTC shield). Verified:
  the example's tests and one real-Chrome launch. Not verified: the real keychain,
  the Tauri window, and the WebDriver/Docker path.
- Done: `with_db_reporting` and `database_env` (`SB_WITH_DB_REPORTING`,
  `SB_DATABASE_ENV`) on `ReportSettings` (`src/foundation/core/test_run/types.rs`)
  automatically attach `ResultStorePlugin` (`attach_result_store`,
  `result_store_plugin_in`, `run_browser_test_with_report`,
  `run_cdp_test_with_report`, and `ResultStoreFinalizer`).
- Known: the feature needs Rust 1.90 (`roaring`, via `turso_core`), which the
  crate's `rust-version` (1.100) covers. `cfg_block`, also via `turso_core`,
  declares no licence in its manifest; `cargo deny --workspace check` passes
  (`[[licenses.clarify]]` in `deny.toml`).

### Five architecture improvements

1. **Behavioural stealth engine (done).** `sb_cdp::human::behavior` plans curved
   pointer paths (Fitts's law, minimum-jerk speed, tremor, overshoot) and
   Gaussian typing with optional typos; `Page::human` plays them on a page,
   `Page::human_click` / `Page::human_type` delegate to `Page::human(Behavior::default())`,
   and `BaseCase::human_click` / `human_type` delegate humanized interaction.
   Fingerprint spoofing lives in `seleniumbase-rs-stealth`.
2. **Async browser pool (done).** `BrowserPool`/`Lease` over isolated
   `BrowserContext`s, with an in-memory `SessionStore` for cookie and local-
   storage sharing. Verified on real Chrome. Per-lease proxy routing works via
   `ContextOptions` (`acquire_with`); per-lease fingerprint injection lives in
   `seleniumbase-rs-stealth` and browser plugins.
3. **CDP request interception (done).**
   - Done: `Page::intercept` with typed `Rule`s (block, fulfil, modify) and a
     request log, verified on real Chrome. The existing `CdpReactor` was checked
     and does work (it adds headers to every tab's requests); it is global and
     header-only, so `Page::intercept` is the per-page replacement.
   - Done: per-context proxy routing with per-session password handling
     (`ContextOptions`, `acquire_with`), verified on real Chrome against a
     password-protected proxy.
   - Done: WebRTC leak shielding. A probe (`Page::webrtc_report`) that
     classifies the candidates a page can gather, and a relay-only shield
     (`Page::shield_webrtc`, `LaunchOptionsBuilder::shield_webrtc`). Verified on
     real Chrome 155: the default gathers two `.local` host candidates, and so
     does every value of Chrome's own `--force-webrtc-ip-handling-policy`; the
     shield gathers none. `sb_cdp` reuses the existing `WebRtcPolicy` for the
     flag rather than defining its own.
4. **Hardware and profile randomisation (in `seleniumbase-rs-stealth`).**
   `Fingerprint::randomized(os, seed)` and the hardware/locale generators live
   in [seleniumbase-rs-stealth](https://github.com/MustCodeAl/seleniumbase-rs-stealth)
   (core retains `sb_cdp::human::humanize::Rng`).
5. **Integration (done in core).**
   - `BrowserApi`, `ElementApi`, `AssertionApi`, `ScreenshotApi`, and
     `CaptchaApi` are implemented for `sb_cdp::Page` and `BaseCase` (sealed,
     native `impl Future + Send`, `&self` read receivers), and `Page::js_errors`
     and `assert_no_js_errors` back `AssertionApi::assert_no_js_errors`.
   - Core ergonomics and crate split: `0.15.0` ships `seleniumbase_rs::prelude`,
     `ErrorRemediation`, `BaseCase::pure_cdp_page()`, `BrowserConfig`
     `#[non_exhaustive]` + unconditional `plugins`, `Session<S>` without
     `Deref`, `try_new` fallible constructors, `default = ["webdriver"]` so
     `default-features = false` builds Pure CDP without `thirtyfour`, and the
     lean `seleniumbase-rs-cdp` crate (`crates/cdp`). Remaining crate-split
     notes live in `docs/design/core_split.md`.

### Utility modules

`src/ext/plugins/driver_manager.rs` (`DriverStack`) stays as a lightweight public window-handle stack matching Python `seleniumbase/plugins/driver_manager.py`; legacy `src/utils/extensions/*` stubs have been retired into `foundation::base::options::engines::extensions` (`ExtensionArchive`) and `seleniumbase-rs-plugins`.

### Audit of older files

Two read-only audits covered `src/api/**`, `tracing_util.rs`, `src/utilities`,
and (before the `0.10.0` core split) `src/evasion/*` and `src/profile_payloads`.
**Every item below was originally found by reading the code; none was run or
confirmed against Chrome**, so check each with a test before fixing it.

Fixed and tested (these were confirmed by reading and are covered by unit
tests): `folder_id` can no longer leave `./profile-data`; start pages are
limited to five web pages; mobile defaults no longer override a caller's user
agent and window size; `--no-sandbox` is Linux-only and `--disable-gpu`
headless-only (WebDriver path, not run against a real driver). Also fixed: file
names a caller supplies (`save_page_source`, the cookie files, `save_data_as`,
`append_data_to_file`, the downloads helpers) can no longer climb out of their
folder, through `artifacts::confined_path`, with a test that fails if a bare
`filename` is joined onto a directory again; the shadow DOM script builders now
close their function (checked by running them in a real Chrome); the HTML report
escapes what tests print (now via `common::html_escape`) and is written
atomically.

Fixed since, with tests: `master_qa.rs` no longer treats closed input as "yes"
(and escapes `|` and newlines in its Markdown table); the Python importer writes
`1.0` for a one-second sleep, rejects a sleep that would panic, ignores a
comment's apostrophes, and no longer mistakes a Selenium script that mentions
`seleniumbase.io` for a SeleniumBase one; the Selenium IDE reader handles
multi-line rows and entities; `tracing_util` builds its filter instead of
changing `RUST_LOG`; the tour export writes valid CSS and escapes the tour's
name; the chromedriver patcher keeps its first `.orig` backup, replaces the
binary with a rename instead of writing into it, and keeps its permissions; the
`cdc_` cleanup script in `uc.rs` can run twice (checked in a real Chrome).

Also added, on request: if macOS will not start chromedriver, the launcher now
fixes the file and starts it again (`browser::driver_access`). A missing
execute permission is added; the `com.apple.quarantine` flag is removed; and a
driver killed as it starts, which is what Apple Silicon does to a binary whose
signature no longer matches (what patching does to it), is signed again ad hoc.
Patching a chromedriver on macOS signs it again straight away. Checked on this
machine by altering a copy of the installed chromedriver 152, which macOS
killed, and starting it through `launch_chromedriver()`.

Fixed since, with tests (the four `src/api` fixes were also run in a real
Chrome by the agent that made them): `dialog.rs` `prompt()` asks for text
(`37981ef`); `CdpDriver` sends its commands to the tab, not the browser socket
(`21fdbea`); the HTML inspector gives each issue a selector that matches its
element (`ab4eda5`); deferred assertions check the page they were made for
(`5c34b88`); chart series line up by label (`7069d42`); the presentation
escapes its title (`01e5787`); `origin()` keeps the port (`741f7b3`);
`display_chart` and `begin_presentation` keep the file whose path they return
(`a505a0f`).

Open / remaining code-health items:

- `patcher.rs` (`undetected::patcher`, `ChromeBinaryPatcher`): launching a cached
  patched Chrome executable copy from the cache directory without the surrounding
  app bundle or resource files on macOS or Linux remains unverified in a real
  browser (SHA-256 cache key, atomic staging, companion patching, and macOS
  ad-hoc signing are fixed and unit-tested).
- Open API guidelines items tracked in `docs/design/api_guidelines_audit.md`
  (`clippy::pedantic` / `missing_docs` workspace expansion and further crate-split
  ideas in `docs/design/core_split.md`; `BrowserConfig` `#[non_exhaustive]` +
  unconditional `plugins`, `Session<S>` `Deref` removal, `traits.rs` `&self`
  reads, remaining `# Errors` sections, `#[must_use]`, `unreachable_pub`,
  optional `webdriver` feature, and `seleniumbase-rs-cdp` landed in `0.15.0`).

Performance harnesses are in `benches/` (`cargo bench --bench cpu`, `--bench
cdp_latency`); results and what they led to are in `docs/why-rust/benchmarks.md`.
Two changes came from them and are covered by tests against a real Chrome: every
tab is told it has focus (a click on a tab that was not frontmost used to wait
for the 30 s command timeout), and a click sends its move, press and release
together (33.4 ms to 0.48 ms; eight tabs from 239 to 3,223 clicks a second).
`Mouse::drag` now pipelines all move/press/step/release events via `dispatch_ordered`,
and `Locator::poll_actionable_center` combines visibility and center evaluation in
one probe. Remaining benchmark ideas: comparing against Python SeleniumBase directly
and benchmarking the WebDriver path.

## 6. Stealth scraping (companion repository)

TLS/HTTP2/HTTP3 wire impersonation, `Fingerprint` profiles, JS evasion providers,
and `CdpSession`/`HttpSession`/`HybridSession` live in
[seleniumbase-rs-stealth](https://github.com/MustCodeAl/seleniumbase-rs-stealth)
(`identity`, `client`, `network`, `session`, and `h3d`). The design history is
`docs/design/stealth_parity_plan.mdx`. Core keeps the public Layer 0 surface
(`sb_cdp`, `undetected`, `browser::devtools`) stable for downstream crates.

## 7. Plugin framework (in progress)

A `Plugin` trait and `PluginSet`, in their own repository (`seleniumbase-rs-plugins`), so community crates
(`seleniumbase-rs-plugin-<name>`) can change how a browser starts and what every
page gets (puppeteer-extra and Zorilla are examples of the ecosystem). Design and phases:
[ADR 004](docs/adr/004-plugin-framework.mdx).

- **Done:** phase 1, the plugins repository; phase 2, the hook points of the
  Pure CDP engine behind the `plugins` feature (`LaunchOptionsBuilder::plugins`,
  hooks at launch, `connect_with_plugins`, every tab and close,
  `ErrorKind::Plugin`), with `LaunchOptionsBuilder::extension` and
  `preference` so every launch setting a plugin changes reaches the browser.
  Guide: `docs/plugins/writing-your-own.mdx`. Tested against the mocked browser only.
- **Done:** phase 3, the WebDriver engine (`BrowserConfigBuilder::plugins`): the
  set is checked and `before_launch` runs in `BrowserSession::connect` (and so
  `BaseCase::new`), the settings going back into the configuration (Chromium
  arguments, capability prefs, extension folders, proxy, headless; Firefox
  arguments and preferences); `on_browser`, the packages and
  `on_page_created` for the first window and each window opened with
  `switch_to_new_window` or `BaseCase::open_new_window`, and
  `apply_plugins_to_window` for a pop-up; `on_close` at quit and drop; the
  hooks again on `reconnect`. Chromium browsers use chromedriver's DevTools
  channel; Firefox and Safari refuse `send`, and their page scripts run again
  after each `open`. Also `sb_cdp::Page::add_script_tag`, `add_style_tag`,
  `add_init_script` and `remove_init_script`, and `PageHandle` for
  `sb_cdp::Page`. Tested against the mock WebDriver and the mocked browser,
  and once each in Chrome 155 headless on macOS
  (`tests/chrome/webdriver_plugins_chrome.rs`, `tests/chrome/sb_cdp_page_inject_chrome.rs`).
- **Done:** the built-in plugins by name (ADR 005, phase 1): one cargo feature
  each, the `[plugins]` table and `SB_PLUGINS` (`docs/plugins/selecting.md`), and
  on the command line `--plugin` and `--plugin-opt`, `sbrs plugin list|info`,
  and `sbrs-mcp --plugin`, with the plugins compiled into the prebuilt `sbrs`
  and `sbrs-mcp`. Tested as the real binaries against a fake WebDriver server
  and a script that records its arguments, not against a real Chrome.
  A plugin with `launch.proxy`, `host.*` or `artifacts.write` named only by the
  project's `sbase_config.toml` is refused, and each active plugin is logged
  with where it was enabled. Implemented capabilities:
  - user-config layer (`Settings::user_config_file` / `~/.config/seleniumbase/config.toml`),
  - `sbrs plugin add|remove|enable|disable|verify|sync|audit` (alongside `install|uninstall|upgrade|search|ls|info|run|directory`),
  - `--no-plugins` and `--plugins-dir` CLI flags,
  - `plugins` argument on MCP `start_browser`, plus `list_plugins` and `plugin_info` (with typed `OptionSpec`s in `sbrs plugin info` and MCP),
  - `plugins` together with `reuse_session`,
  - `Capability::TestHooks` (`test_hooks::test_start` / `test_end`) wired across both `SbCdp` and WebDriver `Sb` lifecycles,
  - Bootstrap Tour and Hopscotch theme rendering (`src/api/helpers/tour/`).
  **Missing** there: the plugins in the Docker image and a binary-size
  measurement of the default build with them.
- **Missing:** a real-Chrome test of the pure CDP engine's hooks, extensions,
  preferences, and `ad_block_list` bridging (`src/sb_cdp/launch/bridge.rs`);
  Firefox and Safari live runs of the WebDriver hooks and Firefox BiDi
  `BrowserConfig` wiring (Firefox/Safari script replay on `refresh`, `go_back`,
  and `go_forward` is unit-tested via `run_after_navigation_hooks`, and
  Firefox BiDi installs `script.addPreloadScript`).

## 8. Desktop, Launcher, Proxy & IDE Integrations

- **Done:**
  - **Desktop GUI (Tauri):** `apps/sbrs-desktop` (Tauri 3 Commander, Behave runner, Case Plans editor with `case_summary.md` regeneration, and Recorder/`latest_logs/` viewer).
  - **Binary & Developer CLI split:** `sbrs-dev` (`plugin new` interactive Ratatui wizard, `preview`, `check`), `sbrs plugin install|search|upgrade|uninstall|ls|enable|disable|directory|verify|sync|audit`, and interactive breakpoint/TUI debug and recorder modes (`debug_prompt` `tui` command, `recorder_tui`).
  - **Security Proxy Presets:** `ProxyPreset` + `TlsSettings` integration for Burp Suite and OWASP ZAP (`sbrs_proxy_preset`, `accept_insecure_certs`) in Pure CDP, WebDriver, and Firefox BiDi.
  - **IDE, Launcher & Shell Starters:** editor configurations, Neovim Lua helper, and the 5-command Raycast extension live in `seleniumbase-rs-companion` (`integrations/{vscode,zed,jetbrains,neovim,antigravity,raycast}/`), while `contrib/{mise,tldr}/` remain in core for `sbrs` installation and tldr pages.
- **Planned:**
  - **Desktop Application Launchers for `sbrs` / `sbrs-mcp`:**
    - Microsoft PowerToys Run / Command Palette extension (`https://learn.microsoft.com/en-us/windows/powertoys/`)
    - KDE Plasma KRunner / Desktop Launcher integration (`https://kde.org/plasma-desktop/`)
  - **Security Proxies & Container Workflows:**
    - Burp Suite / OWASP ZAP extension & sitemap export automation beyond proxy/TLS routing
    - Docker images & Compose recipes for headless browser grids, CI runners, and isolated test execution
  - **Additional IDE Support:** Helix integration and deeper IDE debug-adapter/plugin-scaffold extensions.

## 9. Planned Feature Backlog (post-0.15.0; do not start until requested)

1. ~~**`assert_accessibility()` on `BaseCase` and `sb_cdp::Page`**: run axe-core through CDP for WCAG compliance checks alongside the existing static `api::html_inspector` and MCP accessibility tree (allow MPL-2.0 in `deny.toml`).~~ **Done** (see `Done` table above).
2. **In-test API checks with browser cookies** *(done, mock-tested)*: REST and GraphQL request/JSON-assertion helpers on `BaseCase` and `sb_cdp::Page` (`ApiClient`, `ApiResponse`, `page.api()`, `sb.api()`) using the active browser session's cookies (core counterpart alongside `HybridSession` in `seleniumbase-rs-stealth`).
3. **CI run video capture** *(done in `sb_cdp` + `BaseCase` facade, mock-tested)*: `Page::start_video` / `Page::start_video_with` and `BaseCase::start_video` / `BaseCase::start_video_with` (`VideoRecorder`, `VideoOptions`, `VideoCapture`, `VideoFormat`, `ScreencastFormat`) record frames via CDP `Page.startScreencast` / `Page.stopScreencast` + `Page.screencastFrameAck`, write frames with `VideoCapture::write_frames`, and encode MP4/WebM artifacts with `ffmpeg` when installed (`VideoCapture::encode`, returning `ErrorKind::Unsupported` when `ffmpeg` is missing; `tests/offline/sb_cdp/runtime/sb_cdp_video.rs`).
4. **Visual cloud upload plugin (lowest priority)** *(done, mock-tested)*: Percy / Applitools snapshot upload plugin (`plugins/community/visual-cloud`) in `seleniumbase-rs-plugins`.
5. **Offline HAR replay & network policy** *(done in `sb_cdp` + `BaseCase` facade, mock-tested)*: `Har::from_json`, `Har::load`, `Page::replay_har` / `Page::replay_har_with` / `Page::replay_har_file`, `BaseCase::replay_har` / `BaseCase::replay_har_with` / `BaseCase::replay_har_file` (`HarReplayer`, `HarReplayOptions`, `HarUnmatchedPolicy`), and `BaseCase::apply_policy` (CDP + WebDriver BiDi via `PolicyHandle`) serve recorded HAR fixtures and network policies (`tests/offline/sb_cdp/runtime/sb_cdp_har_replay.rs`), while Pure CDP launch options also bridge `BrowserConfig::ad_block_list`.
6. **CDP virtual clock control** *(done in `sb_cdp` + `BaseCase` facade, mock-tested)*: `Page::clock()` and `BaseCase::clock()` (`VirtualClock`, `VirtualTimePolicy`) freeze, set, resume, step, and fast-forward browser time via CDP `Emulation.setVirtualTimePolicy` and `Date.now()` (`tests/offline/sb_cdp/runtime/sb_cdp_clock.rs`).
7. **Web Vitals budgets (`assert_web_vitals`)** *(done, mock-tested)*: capture LCP, CLS, and INP inside the page via a buffered `PerformanceObserver` async probe (`WebVitals`, `WebVitalsBudget`, `WebVitalsReport`) and fail on budget regressions.
8. **Frontend JavaScript code coverage** *(done in `sb_cdp` + `BaseCase` facade, mock-tested)*: `Page::start_js_coverage` / `Page::start_js_coverage_with` and `BaseCase::start_js_coverage` / `BaseCase::start_js_coverage_with` (`JsCoverageRecorder`, `CoverageOptions`, `JsCoverageReport`) collect CDP `Profiler` precise JS coverage and export LCOV reports via `JsCoverageReport::to_lcov()` / `save_lcov()` (`tests/offline/sb_cdp/runtime/sb_cdp_coverage.rs`).
9. **Passkeys (`WebAuthn` virtual authenticator)** *(done in `sb_cdp` + `BaseCase` facade, mock-tested)*: `Page::add_virtual_authenticator` and `BaseCase::add_virtual_authenticator` (`VirtualAuthenticator`, `VirtualAuthenticatorOptions`, `AuthenticatorProtocol`, `Ctap2Version`, `AuthenticatorTransport`, `WebAuthnCredential`) manages CDP virtual authenticators, credentials, user verification, and presence simulation (`tests/offline/sb_cdp/runtime/sb_cdp_webauthn.rs`).
10. **Security header and cookie assertions** *(done, mock-tested)*: assert on response security headers (CSP, HSTS, X-Frame-Options, X-Content-Type-Options, Referrer-Policy, Permissions-Policy) and cookie attributes (`Secure`, `HttpOnly`, `SameSite`, `Path`, `Domain`).
11. **`sbrs test --watch` mode** *(done)*: poll source/test files and re-run affected tests on file save.
12. **Driverless Firefox via WebDriver BiDi** *(done, mock-tested + `#[ignore]` live test)*: `firefox_bidi::{FirefoxBidiBrowser, FirefoxBidiOptions, BidiAuthAction, BidiEvent}` launches Firefox directly via `--remote-debugging-port` WebSocket BiDi without `geckodriver` (`src/firefox_bidi/`, `tests/firefox_bidi_live.rs`), wiring `BrowserConfig` launch/context settings (`accept_insecure_certs`, `timezone`, `geolocation`, `ad_block`, `ad_block_list`, `url`, `window_position`, `mobile`, `device_metrics`, `proxy.preset`, `extensions`).

## Publishing

Work happens on a feature branch. To publish: run the quality gate on a clean
checkout of the exact commits, check that `origin/main` has not moved, fast-
forward `main`, push without force, and verify that local and remote hashes
match.

## Decisions to remember

- The `SeleniumBasePlugin` trait, `PluginManager` and `DbReportingPlugin` were
  removed: nothing ever called the manager, so none of their hooks ran, and the
  screenshot plugin wrote a text note into a `.png`. `TestPlugin` and `Plugins`
  replace them with hooks that fire and do real work. There is no per-command
  hook any more.
- The old `seleniumbase-mcp` tool names (`quit`, `screenshot`, the one-argument
  `assert_text`, `list_macros`) were replaced by the upstream names.
- `Cookies::save` writes JSON, not Python pickles.
- A failed browser action is returned to the model as an error result, never as
  a protocol error.
- Files written by MCP tools stay inside `SB_MCP_OUTPUT_DIR` (default
  `./mcp_output`); waits are capped at one hour.
