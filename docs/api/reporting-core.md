---
title: "Reporting, Observers, GUI, PDF & Helpers (core, plugins, api)"
sidebarTitle: "Reporting, GUI & PDF"
description: "API reference for seleniumbase_rs::core (TestRun, dashboard, junit, allure), seleniumbase_rs::plugins (test observers and S3), and specialized api modules (Gui, PdfReader, Chart, TourTheme, HtmlInspector, recorder)."
---

## Test runs & reporting (`core`)

| Submodule | Public items | Role |
|---|---|---|
| `core::test_run` | `TestRun` (`current`, `open`, `open_with_console`, `resume`, `start`, `snapshot`, `finish`, `finalize`, `record_to_database`), `TestRecorder`, `ReportSettings`, `RunKey`, `RunSink`, `FinishedTest`, `RunFinalizer` | Coordinates per-process/per-folder artifacts (`.sbrs_run/`), console progress, failure evidence, and report generation. |
| `core::dashboard` | `render_dashboard`, `render_html_report`, `write_dashboard`, `write_html_report`, `write_html_report_async`, `pie_chart_svg`, `PageOptions`, `REFRESH_SECONDS`, `LAST_REPORT_FILE` | Generates static HTML test reports and auto-refreshing `dashboard.html` with SVG charts. |
| `core::junit` | `render_junit_xml`, `render_junit_xml_for_host`, `write_junit_xml` | Writes standard JUnit XML suites from `RunSnapshot`. |
| `core::allure` | `AllureSink`, `AllureStatus`, `attach(&TestRun)`, `FRAMEWORK`, `ENVIRONMENT_FILE` *(feature `allure`)* | Pure-Rust Allure JSON result & attachment writer (`SB_ALLURE_DIR`). |
| `core::{log_helper, report_helper}` | Internal log/report formatters and failure archive builders | Writes `latest_logs/<test_id>/basic_test_info.txt` and artifacts. |

---

## Test-reporting plugins & cloud logs (`plugins`)

Not to be confused with **`plugin_api`** (`seleniumbase-rs-plugin`, browser lifecycle hooks; documented in [Plugin API](/plugins/api/overview)). `seleniumbase_rs::plugins` implements test-runner observers (`TestPlugin`):

| Item | Role |
|---|---|
| `observer::{Plugins, TestPlugin, PageEvidence}` | Attaches `TestPlugin` observers to `run_browser_test` / `run_cdp_test` (`Plugins::new().with(plugin).run_browser_test(..)`). `PageEvidence` abstracts screenshot/page-source capture across `BaseCase` and `sb_cdp::Page`. |
| `screen_shots::ScreenshotOnFailurePlugin` | Captures PNG screenshots on test failures. |
| `page_source::PageSourceOnFailurePlugin` | Captures DOM HTML on test failures. |
| `reports::{ReportPlugin, RunReporterPlugin, ResultStorePlugin}` | Records outcomes into HTML/JUnit/dashboard reports or Turso `ResultStore`. |
| `driver_manager::DriverStack` | Tracks active drivers during test cleanup. |
| `object_log::put_bytes` | Writes byte artifacts to any `object_store::ObjectStore` (in-memory, local FS, cloud). |
| `s3_logging_plugin::{S3LoggingPlugin, S3UploadError}` *(feature `s3`)* | `S3LoggingPlugin::from_env()` / `from_lookup(...)` & `upload(...)` using `SB_S3_BUCKET`, `SB_S3_REGION` / `AWS_REGION`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, and optional `AWS_ENDPOINT_URL`. |

---

## Specialized `api` modules (`Gui`, `PdfReader`, `Chart`, `Tour`, `HtmlInspector`, `Recorder`)

| Module / Type | Feature | Key items & role |
|---|---|---|
| `api::gui::Gui` *(crate root)* | `gui` | Native OS input (`enigo`/`rfd`, `!Send`/`!Sync` so create locally): `new()`, `move_mouse(x, y)`, `click()`, `right_click()`, `double_click()`, `scroll(x, y)`, `press_key(key)`, `press_keys(keys)`, `write(text)`, `drag(from, to)`, `screen_size()`, `mouse_down()`, `mouse_up()`, `key_from_str(name)`. |
| `api::pdf::PdfReader` | `pdf` | `open(path, password)`, `from_bytes(bytes, password)`, `page_count()`, `text()`, `page_text(page)`, `pages()`, `extract_text_from_file`, `extract_text_from_bytes`, `extract_text_from_url` (`MAX_DOWNLOAD_BYTES = 100 MiB`), `save_pdf_bytes`. |
| `api::chart::{Chart, ChartType}` *(crate root)* | — | HTML Chart.js generator (`Pie`, `Bar`, `Line`, `Area`, `Column`) with `extra_series` support. |
| `api::tour::TourTheme` *(crate root)* | — | Walkthrough library selector (`SeleniumBase`, `Shepherd`, `IntroJs`, `DriverJs`, `Bootstrap`, `Hopscotch`). |
| `api::html_inspector` | — | `HtmlInspector`, `InspectionResult` (`HtmlInspection`), `InspectionIssue`, `InspectionSeverity` (deterministic `BTreeMap` IDs & accessibility/DOM checks). |
| `api::recorder` | — | `CommandError`, `RecordedCommand`, JS recorder injection, and Rust/Python/CDP replay emitters (`sbrs mkrec`). |
| `api::{runner, dialog, deferred, demo, master_qa, presentation, switching, cdp_driver, cdp_page, jqc, membership, messages, misc_calls}` | — | `run_browser_test`, `run_cdp_test`, `Alert` dialog wrapper, deferred assertion collectors, demo/highlight settings, MasterQA verification, HTML slide presentations, and `BaseCase` submodules. |
