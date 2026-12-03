---
title: "Errors, Config, Browser, Drivers & Utils"
sidebarTitle: "Errors, config & utils"
description: "API reference for seleniumbase_rs::error, seleniumbase_rs::config, seleniumbase_rs::browser, seleniumbase_rs::drivers, seleniumbase_rs::utils, seleniumbase_rs::common, and seleniumbase_rs::tracing_util."
---

## Errors (`error`)

Re-exported at the crate root: `Result<T>`, `SeleniumBaseError`, `ErrorKind`, `ErrorRemediation`, `DriverError`, `DriverErrorKind`, and `ResultExt`.

- `SeleniumBaseError` holds a boxed `ErrorKind` and an optional boxed `source` (`Send + Sync + 'static`).
- Key methods: `kind(&self) -> &ErrorKind`, `into_kind(self) -> ErrorKind`, `remediation(&self) -> ErrorRemediation`, `is_transient(&self) -> bool` (`BrowserDisconnected`, `Network`, `Download`, `WaitTimeout`), `is_element_error(&self) -> bool`, `category(&self) -> &'static str`, `hint(&self) -> Option<String>`, `exit_code(&self) -> u8`, `format_pretty(&self, color: bool) -> String`, `pretty(&self) -> String`, `log(&self)`, `log_in_context(&self, op)`, `new(kind, source)`, plus constructors (`element_not_found`, `invalid_config`, `wait_timeout`, `assertion_failed`, etc.).
- `ErrorRemediation` (`#[non_exhaustive]`): `Retry`, `RestartSession`, `SolveChallenge`, `FixInput`, `Terminal`: shared recovery taxonomy returned by `SeleniumBaseError::remediation()` and `ErrorKind::remediation()` (with `is_retryable()`, `as_str()`, and `Display`; `Context` chains unwrap to the innermost error).
- `ResultExt<T, E>`: `sb_context(ctx)` wraps errors as `ErrorKind::Context` preserving the original cause as `source()`; `log_err()` logs via `tracing::error!` without altering the result.

### `ErrorKind` variants (`#[non_exhaustive]`)

- **Elements & selectors:** `ElementNotFound { selector, strategy }`, `ElementNotInteractable { selector, reason }`, `StaleElement { selector }`, `StrictModeViolation { selector, count }`, `InvalidSelector(String)`
- **Waits & lifecycle:** `WaitTimeout(String)`, `BrowserLaunch { binary, reason }`, `BrowserDisconnected { reason }`, `SessionNotStarted`, `Navigation { url, reason }`, `TestLifecycle(String)`
- **Engines & stealth:** `WebDriver(DriverError)`, `CdpDriver(String)`, `Playwright(String)`, `Patcher { path, reason }`, `Stealth { reason }`
- **Network & parsing:** `Network { url, status, reason }`, `Download { url, reason }`, `Io(std::io::Error)`, `Json(serde_json::Error)`, `Parse { input, expected }`
- **Config, assertions & subsystems:** `InvalidConfig(String)`, `AssertionFailed(String)`, `Unsupported(String)`, `Gui(String)`, `Captcha { captcha, attempts, reason }`, `Screenshot(String)`, `Pdf(String)`, `Authentication(String)`, `Mcp { tool, reason }`, `PythonMigration(String)`, `Database(String)`, `Plugin { plugin, reason }`, `Context { context }`

### `DriverError` & `DriverErrorKind` (`#[non_exhaustive]`)

Structured cause inside `ErrorKind::WebDriver`: `DriverErrorKind` maps WebDriver protocol responses into `ElementNotFound`, `StaleElement`, `ElementNotInteractable`, `FrameNotFound`, `WindowNotFound`, `AlertNotFound`, `CookieNotFound`, `ScriptFailed`, `TimedOut`, `BrowserLaunch`, `InvalidArgument`, `Unreachable`, and `Other`.

---

## Configuration & settings (`config`, `api::run_settings`)

| Item | Role |
|---|---|
| `Settings` | Layered TOML/JSON + `SB_*` configuration (`load()`, `load_from(path)`, `from_file(path)`, `from_env()`, `check()`, `validate()`, `to_browser_config()`, `to_launch_options()`). Groups: `browser`, `session`, `run`, `test`, `report`, `fingerprint`, `plugins`. See [Settings overview](/settings/overview). |
| `SettingsOverrides` | Ordered `(SB_* key, value)` overrides (`try_apply(&mut settings)`, `Settings::apply_options(&pairs)`, `env()`). |
| `RuntimeConfig`, `LogFormat` | Logging level and format (`Pretty` \| `Json`), shutdown grace timeout, driver environment config. |
| `RunSettings`, `RunSettingsBuilder`, `PauseKind` | Demo/slow/highlight execution timing (`PauseKind::Full` \| `Short`). |

Submodules: `config::{ad_block_list, browser_options, env_vars, plugins, proxy_list, runtime, settings, test_options, test_settings}`.

---

## Browser, session, elements & escape hatches (`browser`, `drivers`)

| Module / Type | Role |
|---|---|
| `browser::config` | `BrowserConfig` (`#[non_exhaustive]`, `builder()`, `from_env()`, `into_builder()`, `no_tt(bool)` / `SB_NO_TT`, unconditional `plugins: BrowserPlugins`), `Browser` enum, `DriverMode` (`WebDriver`, `Cdp`, `Uc`), `LaunchSwitch` (including `NoTestType`). |
| `browser::session` | `BrowserSession`, `connect(config)`, `pure_cdp_page()`, `webdriver()`, `devtools()`, `bidi_listen_network()`, `BidiNetworkEvent`, `DEFAULT_BIDI_BUFFER_SIZE`. |
| `browser::element` | `Element` wrapper for WebDriver nodes or attached CDP `Locator` (`as_webdriver_element()`, `as_locator()`). |
| `browser::options` | `StealthOptions`, `CapabilityOverrides`, `NetworkThrottle`, `WebRtcPolicy`, `DeviceMetrics`, `plugins::BrowserPlugins`. |
| `browser::devtools` & `driver_access` | `CdpClient`, `DETECTABLE_DOMAINS`, `is_detectable_enable`, `make_runnable`, `CodeSignature`, `Repairs`, `spawn_repairing`. See [Stealth API: core](/stealth/api/core/overview). |
| `browser::{binaries, chrome_for_testing, chromium_snapshots, downloader, downloads, driver_install, driver_version, launcher, reuse, virtual_display}` | Automatic driver/browser resolution, downloaders, process launching, `shutdown_reused_sessions()`, and `Xvfb` support. |
| `drivers` | Raw `thirtyfour` escape hatches only: `drivers::{WebDriver, WebElement, WebDriverError}`. |

---

## Selectors, cookies, colors, keys & translation (`utils`, `cookie`, `js_code`, `json`)

| Item | Role |
|---|---|
| `utils::selectors` (`Selector`, `SelectorRef`, `By`) | Typed and auto-inferred selectors (`Selector::id`, `css`, `xpath`, `link_text`, `FromStr`, `selector!` macro, `::shadow` support). |
| `utils::select::Select` | `<select>` dropdown helper (`select_by_visible_text`, `select_by_value`, `select_by_index`, `options`, `all_selected_options`, deselectors). |
| `utils::color::Color` | CSS color parser (`#rgb`, `#rrggbb`, `rgb(...)`, `rgba(...)`, named colors -> `.hex()`, `.rgb()`, `.rgba()`). |
| `utils::keys::Keys` & `sb_cdp::Key` | Special key constants (`Keys::ENTER`, `Keys::TAB`, etc., `Keys::to_key`). See [Keys](/api/keys). |
| `utils::{extensions, shadow, translate, urls}` | Shadow-DOM helpers, multi-language scenario translation dictionaries, Chrome extension unpacking helpers, URL utilities. |
| `Cookie`, `SameSite` | Unified cookie type across WebDriver and Pure CDP (`Cookie::new(name, value)`, builders, masked `Debug`). |
| `json`, `js_code`, `macros`, `tokio` | Re-exported `serde_json` (`json!`, `Value`), embedded browser JS snippets, `selector!` & `sb_test!`, and re-exported `tokio` runtime. |

---

## Common utilities & tracing (`common`, `tracing_util`, `artifacts`, `resources`)

| Module | Key items | Role |
|---|---|---|
| `common::encryption` | `encrypt_with_passphrase`, `decrypt_with_passphrase`, `aes_encrypt`, `aes_decrypt`, `xor_obfuscate`, `xor_deobfuscate` | Argon2id (`sbenc2:`) & legacy PBKDF2 (`sbenc1:`) AES-256-GCM token encryption (`Zeroizing` keys). |
| `common::obfuscate` | `rot13`, `base64_encode`, `base64_decode`, `obfuscate`, `unobfuscate` | Text encoding/obfuscation helpers. |
| `common::tls` | `install_tls_provider()` | Installs `ring` crypto provider for `rustls` once per process. |
| `common::shutdown` | `Shutdown`, `ShutdownTrigger`, `Outcome`, `Signal`, `run_until_shutdown`, `cleanup_within`, `drain_cleanups`, `timeout_from_env` | Graceful Ctrl+C / SIGTERM cleanup coordination (`SB_SHUTDOWN_TIMEOUT_SECS`). |
| `common::test_id` | `current_test_id()`, `test_id(thread, binary)` | Sanitized log-folder naming from Rust thread/binary names. |
| `tracing_util` | `init_tracing`, `init_tracing_json`, `init_tracing_with_filter`, `init_tracing_json_with_filter`, `init_tracing_from_runtime` | Idempotent `tracing` + `log`-bridge subscriber initialization. |
| `artifacts`, `resources` | `safe_stem`, `bare_file_name`, artifact directory helpers | Safe filename sanitization and embedded crate assets. |
