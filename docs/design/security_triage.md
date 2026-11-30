---
title: "Design: triage of the GitLab Advanced SAST findings"
sidebarTitle: "SAST triage"
---

Status: triage note written on `2026-11-30` against the GitLab Advanced SAST report of pipeline
`3039131874` (scanned commit `266bd5f5`; jobs `gitlab-advanced-sast` with 2 findings and
`gitlab-advanced-sast-ext` with 79 findings).

The scan reported **81 findings** (`1` Critical, `74` High, `6` Medium). Every sink and source was
checked against the code: **none is a vulnerability**. Read the next scan against this table — a
finding whose sink, source, and flow match a row below has already been decided.

## Findings (81 rows: 1 C, 74 H, 6 M)

Verdicts:

- **owner input**: a path or value from the owner's command line, settings file, environment, or a
  library method's argument written by the test author (trusted input);
- **fixed name**: a constant file name joined under a folder the owner chose;
- **test code**: inside a `#[cfg(test)]` module, joining constant names under a temporary folder;
- **not this weakness**: the scanner's model does not fit the code.

| # | Sev | CWE | Sink (`266bd5f5`) | Source (`266bd5f5`) | Verdict | Reason | Head note |
|---|---|---|---|---|---|---|---|
| 1 | H | 22 | `crates/cli/src/mcp_client/mod.rs:200` | same line | owner input | Reading `FILE` named on `sbrs-mcp batch` (`--file` / positional) or standard input | `mod.rs:196-200` |
| 2 | H | 22 | `crates/cli/src/mcp_client/mod.rs:203` | same line | owner input | Parses the text read in row 1 via `args::batch_calls` | same |
| 3 | H | 22 | `crates/cli/src/mcp_install/tomlfile.rs:24` | `:23` | fixed name | Reads a client's config file at the fixed path computed by `mcp_install` | |
| 4 | H | 22 | `crates/cli/src/mcp_server.rs:391` | `:390` | owner input | `http_token` reads `--token-file` or `SB_MCP_TOKEN_FILE` | |
| 5 | H | 22 | `crates/cli/src/sbrs.rs:2501` | line or prior | owner input | Reads standard input for text/token argument (`text_or_stdin`) | `:2657` |
| 6 | H | 22 | `crates/cli/src/sbrs.rs:3259` | line or prior | owner input | Reads the Rust/Python file named on the `sbrs` command line | `:3515` |
| 7 | H | 22 | `crates/cli/src/sbrs.rs:3493` | line or prior | owner input | Reads the Python file named on `sbrs convert FILE` | `:3845` |
| 8 | H | 22 | `crates/cli/src/sbrs.rs:4446` | line or prior | owner input | Reads the scenario JSON file named on `sbrs run-scenario` | `:4298` |
| 9 | H | 22 | `crates/cli/src/sbrs.rs:4595` | line or prior | owner input | Reads the deferred-spec JSON file named on `sbrs` (`--spec`) | `:4393` |
| 10 | H | 22 | `src/api/base_case_impls/base_case_impl_parity.rs:51` | `:50` | owner input | `read_saved_cookies(path)`: path passed by the test author | |
| 11 | H | 22 | `src/api/base_case_impls/base_case_impl_parity.rs:609` | `:606` | test code | `saved_cookies_are_loaded_the_way_python_loads_them` | |
| 12 | H | 22 | `src/api/base_case_impls/base_case_impl_recorder.rs:750` | same line | test code | Recorder unit test reading from a temporary folder | |
| 13 | H | 22 | `src/api/base_case_impls/base_case_impl_recorder.rs:794` | same line | test code | Recorder unit test reading from a temporary folder | |
| 14 | H | 22 | `src/api/pdf.rs:67` | `src/cli/scripts/sb_convert.rs:72` | owner input | `PdfDocument::open(path, password)`: caller's path argument | |
| 15 | H | 78 | `src/api/recorder/js/recorder.js:650` | `:619` | not this weakness | `/\r|\n/.exec(text)` is `RegExp.prototype.exec` on a constant regex, not a shell or process call | |
| 16 | M | 1333 | `src/api/recorder/js/recorder.js:650` | `:619` | not this weakness | `/\r|\n/` has no nested quantifier and runs in linear time | |
| 17 | H | 22 | `src/api/recorder/output.rs:308` | `:307` | fixed name | `print_numbered(path)` reads the recording file just written | |
| 18 | H | 22 | `src/api/recorder/output.rs:333` | `:326` | fixed name | `write_test`: checks folder and `<stem>_rec.rs`, stem verified by `check_file_name` | |
| 19 | H | 22 | `src/api/recorder/output.rs:341` | `:326` | fixed name | `write_test`: writes `<folder>/<stem>_rec.rs` (checked stem) | |
| 20 | H | 22 | `src/api/recorder/output.rs:343` | `:326` | fixed name | `write_test`: prints the written `<folder>/<stem>_rec.rs` | |
| 21 | H | 22 | `src/api/recorder/output.rs:391` | `:377` | fixed name | `write_feature`: checks `<folder>/<stem>.feature` (checked stem) | |
| 22 | H | 22 | `src/api/recorder/output.rs:397` | `:377` | fixed name | `write_feature`: writes `<folder>/<stem>.feature` | |
| 23 | H | 22 | `src/api/recorder/output.rs:400` | `:377` | fixed name | `write_feature`: prints `<folder>/<stem>.feature` | |
| 24 | H | 22 | `src/api/recorder/output.rs:442` | same line | test code | Test of `write_recording` in a temporary folder | |
| 25 | H | 22 | `src/api/recorder/output.rs:472` | same line | test code | Test of `write_recording` in a temporary folder | |
| 26 | H | 22 | `src/api/recorder/output.rs:482` | same line | test code | Test of `write_recording` in a temporary folder | |
| 27 | H | 22 | `src/api/recorder/output.rs:507` | `:505` | test code | Test of `write_recording` in a temporary folder | |
| 28 | H | 22 | `src/api/recorder/output.rs:537` | same line | test code | Test of `write_recording` in a temporary folder | |
| 29 | H | 22 | `src/api/scenario.rs:725` | `:723` | test code | Dashboard unit test reading `dir.path().join("dashboard.html")` | |
| 30 | H | 22 | `src/api/traits.rs:110` | `src/cli/scripts/sb_convert.rs:72` | not this weakness | `BaseCase::open(self, url).await` navigates a browser URL, not a filesystem sink | |
| 31 | H | 22 | `src/browser/chromium_snapshots.rs:210` | same line | fixed name | `installed_revision`: reads `<root>/chromium/<REVISION_FILE>` | |
| 32 | H | 22 | `src/cli/plugin_cmd.rs:864` | `:852` | owner input | Reads the plugin task input JSON file named on `sbrs plugin run` | |
| 33 | H | 22 | `src/cli/plugin_cmd.rs:917` | `src/cli/scripts/sb_convert.rs:72` | owner input | Opens output/target file named on the CLI | |
| 34 | H | 22 | `src/cli/prompt.rs:322` | `src/cli/scripts/sb_convert.rs:72` | owner input | `PromptCache::open(path)`: path chosen by CLI/cache dir helper | |
| 35 | H | 22 | `src/cli/scripts/case_plans.rs:211` | same line | owner input | `read_plan(base, id)`: reads plan file under `base` configured by the owner | |
| 36 | H | 22 | `src/cli/scripts/recorder_tui.rs:1057` | same line | owner input | Reads generated recording file names under the owner's `dir` | |
| 37 | H | 22 | `src/cli/scripts/sb_behave_gui.rs:159` | `:157` | test code | Unit test reading `features.join("login.feature")` | |
| 38 | H | 22 | `src/cli/scripts/sb_behave_gui.rs:204` | `:201` | test code | Unit test reading feature file generated in `tempfile::tempdir()` | |
| 39 | H | 22 | `src/cli/scripts/sb_convert.rs:86` | `:72` | owner input | Checks/formats extension of `sbrs convert FILE` input path | |
| 40 | H | 22 | `src/cli/scripts/sb_convert.rs:167` | same line | test code | `sb_convert` unit test region | |
| 41 | H | 22 | `src/cli/scripts/sb_convert.rs:223` | same line | test code | `what_cannot_be_converted_stays_a_todo_and_is_reported` in `tempdir()` | |
| 42 | H | 22 | `src/cli/scripts/sb_grid.rs:1023` | `:1019` | test code | Grid test reading fixed `GridProcess::log_path()` in temporary state dir | |
| 43 | H | 22 | `src/cli/scripts/sb_grid.rs:1088` | `:1089` | test code | Grid test reading fixed `GridProcess::log_path()` in temporary state dir | |
| 44 | H | 22 | `src/cli/scripts/sb_objectify/api.rs:460` | `:459` | owner input | `read(path)` of `sbrs extract-objects FILE` | |
| 45 | H | 22 | `src/cli/scripts/sb_objectify/api.rs:466` | `:465` | fixed name | Writes/reads `page_objects.rs` next to the owner's file | |
| 46 | H | 22 | `src/cli/scripts/sb_objectify/api.rs:493` | `:492` | fixed name | Writes/reads `page_objects.rs` next to the owner's file | |
| 47 | H | 22 | `src/cli/scripts/sb_objectify/api.rs:500` | `:492` | fixed name | Writes/reads `page_objects.rs` next to the owner's file | |
| 48 | H | 22 | `src/cli/scripts/sb_recorder.rs:377` | `:376` | owner input | Reads recorded file path chosen by the CLI user before copying (`copy_recording`) | moved after banner helper |
| 49 | H | 22 | `src/cli/scripts/sb_translate.rs:78` | same line | owner input | `fs::read_to_string(&command.file)`: file named on `sbrs translate FILE` | |
| 50 | M | 330 | `src/config/proxy_list.rs:458` | none | not this weakness | `StdRng::seed_from_u64` runs only when the owner sets a seed to repeat an order; otherwise `rand::rng()`; choosing a proxy is not secret generation | |
| 51 | H | 22 | `src/config/settings.rs:247` | `:246` | owner input | `parse_fingerprint_table`: reads the owner's settings file | |
| 52 | H | 22 | `src/config/settings.rs:264` | `:263` | owner input | `parse_plugins_table`: reads the owner's settings file | |
| 53 | H | 22 | `src/config/settings_file.rs:62` | `src/cli/scripts/sb_convert.rs:72` | owner input | `SettingsFile::read(path)`: reads the settings file named by `SB_SETTINGS_FILE` or caller | `:66` |
| 54 | H | 22 | `src/core/allure.rs:998` | same line | test code | `the_environment_is_written_once_and_a_persons_own_file_is_kept` reads `ENVIRONMENT_FILE` in `tempdir()` | |
| 55 | H | 22 | `src/core/dashboard.rs:1421` | same line | test code | Unit test reading `LAST_REPORT_FILE` under `tempdir()` | |
| 56 | H | 22 | `src/core/junit.rs:676` | `:675` | test code | `the_written_file_replaces_the_old_one_and_leaves_nothing_behind` writing `report.xml` in `tempdir()` | |
| 57 | H | 22 | `src/core/junit.rs:680` | `:675` | test code | Reads `report.xml` in the same test | |
| 58 | H | 22 | `src/core/log_helper.rs:829` | `:823` | test code | `the_log_writers_make_the_folder_and_the_files` in `tempdir()` | |
| 59 | H | 22 | `src/core/report_helper.rs:556` | `:555` | test code | `written_reports_replace_the_old_file_and_leave_nothing_behind` writing `report.json` in `tempdir()` | |
| 60 | H | 22 | `src/core/report_helper.rs:562` | `:555` | test code | Reads `report.json` in the same test | |
| 61 | H | 22 | `src/core/test_run.rs:392` | `:391` | fixed name | `read_run_file`: reads `RUN_FILE` under the owner's run folder | `:393` |
| 62 | H | 22 | `src/core/test_run.rs:422` | `:421` | fixed name | `read_events`: reads `RESULTS_FILE` under the owner's run folder | `:423` |
| 63 | M | 117 | `src/core/test_run.rs:441` | `:421` | not this weakness | `tracing::warn!` of a `serde_json` error about a line of the results file this program writes in the owner's folder | `:442` |
| 64 | H | 22 | `src/evasion/fingerprint/file.rs:84` | `:66` | owner input | `Fingerprint::load(path)`: caller's fingerprint config file | |
| 65 | H | 22 | `src/evasion/fingerprint/file.rs:240` | `:237` | test code | `a_drawn_identity_survives_a_save_and_a_load...` | |
| 66 | M | 319 | `src/evasion/reactor.rs:145` | none | not this weakness | `http://{host}:{port}/json/version`: Chrome's DevTools endpoint has no TLS, and the owner names the host | |
| 67 | H | 22 | `src/sb_cdp/launch.rs:671` | `:669` | fixed name | Reads `DevToolsActivePort` in the Chrome profile folder | |
| 68 | C | 78 | `src/sb_cdp/launch.rs:703` | `src/config/runtime.rs:109`, `src/evasion/fingerprint/file.rs:66` | not this weakness | `Command::new(&binary).args(...)`: no shell; binary comes from owner's settings; fingerprint values only fill single `--user-agent=`, `--lang=`, or `--window-size=` arguments; `extra_args` come from owner's settings | |
| 69 | H | 22 | `src/sb_cdp/launch.rs:723` | `:669` | fixed name | Reads `DevToolsActivePort` in the Chrome profile folder | |
| 70 | H | 22 | `src/sb_cdp/launch.rs:770` | `:769` | fixed name | `write_preferences`: reads profile's fixed `Default/Preferences` file | shifted |
| 71 | H | 22 | `src/sb_cdp/launch.rs:787` | `:769` | fixed name | `write_preferences`: writes profile's fixed `Default/Preferences` file | shifted |
| 72 | M | 319 | `src/sb_cdp/launch.rs:855` | none | not this weakness | `http://127.0.0.1:{port}/json/version`, loopback | |
| 73 | H | 22 | `src/sb_cdp/launch.rs:1197` | same line | test code | Unit test checking written Chrome preference keys | |
| 74 | H | 22 | `src/sb_cdp/trace.rs:1174` | same line | test code | Trace test reading files from a temporary folder | |
| 75 | H | 22 | `src/sb_cdp/trace.rs:1437` | same line | test code | Trace test reading files from a temporary folder | |
| 76 | H | 22 | `src/sb_cdp/trace.rs:1603` | same line | test code | Trace test reading files from a temporary folder | |
| 77 | H | 22 | `src/sb_cdp/trace.rs:1625` | same line | test code | Trace test reading files from a temporary folder | |
| 78 | H | 22 | `src/testing/evidence.rs:245` | `:244` | test code | Helper `read(path)` inside `#[cfg(test)] mod tests` (`evidence.rs:178`) | `:244` |
| 79 | H | 22 | `src/testing/lifecycle.rs:933` | same line | test code | Lifecycle unit test | |
| 80 | H | 22 | `src/utilities/grid_server.rs:318` | `:317` | fixed name | `state()`: reads fixed `self.record_path()` under configured state dir | |
| 81 | H | 22 | `src/utilities/grid_server.rs:922` | `:919` | test code | `log_with`, a test helper | |

## Untrusted paths that are already confined

- **MCP output files**: MCP tools write only through `mcp::Settings::output_path`
  (`src/mcp/host.rs`), whose `confined` helper refuses absolute paths and `..`; file names come
  from `artifacts::safe_stem` or `is_test_name` (`src/mcp/devtools/exports.rs`).
- **Downloads**: downloaded files are named through `artifacts::bare_file_name` and
  `artifacts::confined_path` (`src/artifacts.rs`; tests `a_name_that_could_leave_the_folder_is_refused`
  and `a_confined_path_stays_in_its_folder`).
- **Archives**: `zip` `ZipArchive::extract` refuses entries that climb out of the destination
  (`src/browser/chrome_for_testing.rs`), `enclosed_name()` validates entries in
  `src/browser/downloader.rs` and `src/utils/extensions/mod.rs`, and `tar` `unpack` skips `..` under
  `MAX_UNPACKED_TAR_BYTES`.
- **Recorder output**: writes `<folder>/<stem>_rec.rs` with the stem checked by `check_file_name`
  and the scenario passed through `rust_identifier` (`src/api/recorder/output.rs`).

## Not found by the scan

- **XPath group-nesting recursion (`src/utils/selectors.rs`)**: `xpath_root_branch` /
  `branch_starts_at_the_root` can be called with MCP tool selectors; bounded to `MAX_GROUP_DEPTH` (64)
  groups in the security hardening work on this branch.
- **Fingerprint files as configuration**: `Fingerprint::load` can read a proxy URL and proxy login
  from a fingerprint file, so fingerprint files are configuration rather than untrusted data.

## Dependencies

Checked after adding `argon2`, `zeroize`, `subtle`, and `secrecy`:

- `cargo deny check` — exited `0` (`advisories ok, bans ok, licenses ok, sources ok`).
- `cargo audit` — exited `0` (`1591` advisories loaded, `875` crate dependencies scanned, no vulnerabilities found).

Crates added or promoted to direct dependencies:

- `argon2` `0.6.0` (`MIT OR Apache-2.0`, pulling `blake2` `0.11.0`, `base64ct` `1.8.3`, `cpufeatures` `0.3.1`, `digest` `0.11.3`)
- `secrecy` `0.10.3` (`MIT OR Apache-2.0`)
- `subtle` `2.6.1` (`BSD-3-Clause`, already in `Cargo.lock`)
- `zeroize` `1.9.1` (`MIT OR Apache-2.0`, already in `Cargo.lock`)

`cargo deny check` reports `duplicate` version warnings on `cpufeatures` (`0.2.17` and `0.3.1`) and `digest` (`0.10.7` and `0.11.3`) from mixing RustCrypto pre-releases (`argon2` `0.6` vs older transitive crypto crates), alongside existing workspace duplicates (`allocator-api2`, `rand`, `windows-*`, etc.).

## Owner actions

- Dismiss the 81 findings of pipeline `3039131874` in GitLab's vulnerability report as false
  positives with a link to this document.
