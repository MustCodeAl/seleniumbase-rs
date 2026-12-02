---
title: "Retries, Importers, Grid & Scenarios (utilities, api::scenario)"
sidebarTitle: "Retries, Grid & Scenarios"
description: "API reference for seleniumbase_rs::utilities (retry, selenium_grid, grid_server, importer, python_importer, selenium_ide) and seleniumbase_rs::api::scenario."
---

## Retries & rate limiting (`utilities::retry`)

Also re-exported at the crate root as `seleniumbase_rs::RetryPolicy`.

| Item | Signature / Type | Role |
|---|---|---|
| `RetryPolicy` | Fields: `max_attempts`, `base_delay`, `backoff_factor`, `max_delay` | Exponential backoff retry settings (`default()`: 3 attempts, 200 ms, 2.0×, 5 s). Presets: `webdriver()`, `network()`, `seleniumbase()`, `every(Duration)`. Helpers: `attempts()`, `delay_for_attempt(attempt)`. |
| `RetryPolicy::retry` | Async retry helper | Retries an async operation while a predicate matches transient errors. |
| `RetryPolicy::retry_blocking` | Blocking retry helper | Synchronous equivalent for non-async callers. |
| `poll_until` | `pub async fn poll_until<T, F, Fut>(timeout: Duration, policy: RetryPolicy, op: F) -> Option<T>` | Polls `op()` until `Some(T)` or `timeout` elapses. |
| `RateLimiter` | `new(max_calls, window)`, `per_second(max_calls)`, `reserve() -> Duration`, `acquire().await`, `acquire_blocking()` | Thread-safe sliding-window rate limiter shareable across tasks via `Arc`. |

---

## Selenium Grid client & hub/node manager

### Remote Grid status (`utilities::selenium_grid`)

| Item | Signature / Type | Role |
|---|---|---|
| `DEFAULT_HUB_PORT` | `pub const DEFAULT_HUB_PORT: u16 = 4444` | Default Selenium Grid hub port. |
| `Scheme` / `GridUrl` | `Scheme::Http` \| `Https`; `GridUrl` (`FromStr`, `Display`) | Parses Grid host/URL strings (e.g., `"hub:4444"`, `"https://grid.example.com/wd/hub"`). |
| `GridStatus` | Parsed `/status` JSON (`ready`, `message`, node details) | Remote Grid readiness state. |
| `fetch_status(grid)` | `pub async fn fetch_status(grid: &GridUrl) -> Result<GridStatus>` | Queries the Grid `/status` endpoint once (5 s timeout). |
| `wait_until_ready(grid, timeout, interval)` | `pub async fn wait_until_ready(...) -> Result<GridStatus>` | Polls `fetch_status` until ready or returns `ErrorKind::WaitTimeout`. |
| `grid_url`, `local_grid_url`, `parse_grid_url` | Helpers | URL construction and parsing utilities. |

### Local Grid process lifecycle (`utilities::grid_server`)

| Item | Key fields / methods | Role |
|---|---|---|
| `GridRole` | `Hub` (port `4444`) \| `Node` (`DEFAULT_NODE_PORT = 5555`) | `as_str()`, `default_port()`. |
| `GridLaunch` | `hub(jar)`, `node(jar, hub_url)`, `java(path)`, `args()`, `command()` | Builds Selenium Server CLI invocations. |
| `GridProcess` | `new(state_dir, role)`, `record_path()`, `log_path()`, `state() -> Result<RunState>`, `start(&launch, settle) -> Result<GridRecord>`, `stop() -> Result<StopOutcome>` | Starts/stops detached Selenium Server JVMs and tracks PIDs in `default_state_dir()`. |
| `GridRecord`, `RunState`, `StopOutcome` | State types | `RunState`: `NotRunning`, `Running(GridRecord)`, `Stale(GridRecord)`. |

---

## Test & recording importers (`feature = "cli"`)

Enable `cli` (`crates/cli`, `mcp-server`, and `tui` enable it automatically). Core Python migration types are also re-exported at the crate root.

| Module | Public items | Role |
|---|---|---|
| `utilities::python_importer` | `import_python(source, &ImportOptions) -> ImportResult`, `ImportOptions { source: PythonSource, test_name }`, `PythonSource::Auto` \| `SeleniumBase` \| `Selenium`, `ImportSeverity::Warning` \| `Error`, `ImportDiagnostic` | Converts Python SeleniumBase or Selenium scripts into runnable Rust tests with structured diagnostics. |
| `utilities::importer` | `import_playwright(source, &ScriptImportOptions)`, `import_puppeteer(source, &ScriptImportOptions)`, `from_path(path)`, `detect(source)` | Converts Playwright (JS/TS) and Puppeteer / Chrome Recorder JSON into Rust `sb_cdp` / `BaseCase` tests. |
| `utilities::selenium_ide` | `parse_ide_file(path)`, `parse_ide_html(html)`, `.side` converters | Imports Selenium IDE projects and legacy HTML suites. |

---

## Declarative JSON scenarios (`api::scenario`)

Runs browser steps directly from JSON (`sbrs run-scenario`) with localized action-name translation (`utils::translate::scenario`).

| Item | Signature / Fields | Role |
|---|---|---|
| `Scenario` | `name: String`, `steps: Vec<ScenarioStep>`, `Scenario::from_json(json) -> Result<Self>` | Parses JSON scenario definitions. |
| `ScenarioStep` | Tagged (`#[serde(tag = "action", rename_all = "snake_case")]`) enum: `Open { url }`, `Click { css }`, `TypeText { css, text }`, `AssertText { css, contains }`, `AssertElement { css }`, `WaitForText { css, text, timeout }`, `Sleep`, etc. | Individual step variants. |
| `RunSummary` | `scenario_name`, `total_steps`, `passed_steps`, `failed_steps`, `errors: Vec<String>`, `duration_secs`, `is_success()`, `snapshot()` | Collects all step results and produces a `RunSnapshot`. |
| `run_scenario(sb, &scenario)` | `pub async fn run_scenario(sb: &mut BaseCase, scenario: &Scenario) -> Result<RunSummary>` | Executes every step sequentially against `sb`. |
| `write_dashboard(path, ...)` | Writes HTML dashboard for the scenario run. | Reuses `core::dashboard`. |
