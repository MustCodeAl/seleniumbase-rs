//! `check_config` implementation: path confinement, redacted settings summary, and validation report.

use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};

use super::super::NoBrowser;
use super::{MAX_ECHO, cut};
use crate::browser::options::LaunchSwitch;
use crate::cli::plugin_cmd;
use crate::config::RuntimeConfig;
use crate::config::plugins::PluginSelection;
use crate::config::settings::Settings;
use crate::error::SeleniumBaseError;
use crate::mcp::ctx::Ctx;
use crate::mcp::devtools::redact_setting;
use crate::mcp::support::{json_output, nonempty};
use crate::mcp::tool::{Args, Output, ToolError};

/// `path` if it is a file name inside the folder the server runs in.
pub(super) fn confine(path: &str) -> Result<PathBuf, ToolError> {
    let candidate = Path::new(path);
    let stays_inside = !candidate.is_absolute()
        && candidate
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    let refused = || {
        ToolError::Refused(format!(
            "the settings path {path:?} must be a file name inside the folder the server runs \
             in, without `..` and without a link out of it"
        ))
    };
    if !stays_inside {
        return Err(refused());
    }
    // A link that leads out of the folder is no better than `..`.
    if let (Ok(real), Ok(here)) = (
        candidate.canonicalize(),
        std::env::current_dir().and_then(|dir| dir.canonicalize()),
    ) && !real.starts_with(&here)
    {
        return Err(refused());
    }
    Ok(candidate.to_path_buf())
}

/// `message` with every `string "..."` of a type error cut to `string "…"`: the
/// parser repeats the value it refused, which may be a secret.
fn hide_string_values(message: &str) -> String {
    let mut shown = String::new();
    let mut rest = message;
    while let Some(at) = rest.find("string \"") {
        let start = at + "string \"".len();
        shown.push_str(&rest[..start]);
        match rest[start..].find('"') {
            Some(length) => {
                shown.push('…');
                rest = &rest[start + length..];
            }
            None => return shown + "…",
        }
    }
    shown + rest
}

/// An error message without the lines that quote the file, and without the
/// value a type error repeats: the TOML parser shows the offending line, and
/// the file is not the caller's to read.
fn without_quoted_source(message: &str) -> String {
    let lines: Vec<&str> = message
        .lines()
        .filter(|line| {
            let after_number = line
                .trim_start()
                .trim_start_matches(|c: char| c.is_ascii_digit());
            !after_number.trim_start().starts_with('|')
        })
        .collect();
    cut(&hide_string_values(&lines.join("; ")), MAX_ECHO)
}

fn problem_json(source: &str, error: &SeleniumBaseError) -> Value {
    json!({
        "source": source,
        "category": error.category(),
        "message": without_quoted_source(&error.to_string()),
        "hint": error.hint(),
    })
}

/// The browser-level settings entries that matter for a launch, with secrets redacted.
fn browser_settings_entries(
    browser: &crate::browser::options::BrowserSettings,
) -> Vec<(&'static str, Value)> {
    let shown = |name: &str, value: &Option<String>| {
        value.as_deref().map(|value| redact_setting(name, value))
    };
    let path_text = |path: &Path| path.display().to_string();
    let extensions: Vec<String> = browser
        .extensions
        .iter()
        .map(|dir| path_text(dir))
        .collect();
    let window_size = browser
        .window_size
        .map(|size| format!("{}x{}", size.width, size.height));
    vec![
        ("browser.kind", json!(browser.kind.to_string())),
        ("browser.headless", json!(browser.headless)),
        (
            "browser.executable_path",
            json!(browser.executable_path.as_deref().map(path_text)),
        ),
        (
            "browser.proxy.server",
            json!(shown("SB_PROXY", &browser.proxy.server)),
        ),
        (
            "browser.proxy.pac_url",
            json!(shown("SB_PROXY_PAC_URL", &browser.proxy.pac_url)),
        ),
        (
            "browser.user_data_dir",
            json!(browser.user_data_dir.as_deref().map(path_text)),
        ),
        ("browser.extensions", json!(extensions)),
        ("browser.lang", json!(browser.lang)),
        ("browser.user_agent", json!(browser.user_agent)),
        ("browser.window_size", json!(window_size)),
        ("browser.ad_block", json!(browser.ad_block)),
        ("browser.mobile", json!(browser.mobile)),
        (
            "browser.switches.esc-end",
            json!(browser.has(LaunchSwitch::EscEnd)),
        ),
        (
            "browser.switches.rec-sb-cdp",
            json!(browser.has(LaunchSwitch::RecSbCdp)),
        ),
    ]
}

/// The settings that matter for a launch, with secrets redacted.
fn settings_summary(settings: &Settings) -> Value {
    let session = &settings.session;
    let config = settings.to_browser_config();
    let webdriver_url = session
        .webdriver_url
        .as_deref()
        .map(|url| redact_setting("SB_WEBDRIVER_URL", url));
    let default_timeout = settings
        .run
        .default_timeout
        .map(|timeout| timeout.as_secs());
    let mut entries = browser_settings_entries(&settings.browser);
    entries.extend([
        (
            "session.mode",
            json!(format!("{:?}", session.driver_mode()).to_lowercase()),
        ),
        ("session.webdriver_url", json!(webdriver_url)),
        (
            "session.remote_webdriver_timeout_seconds",
            json!(session.remote_webdriver_timeout_seconds),
        ),
        ("session.reuse", json!(session.reuse)),
        ("session.reuse_class", json!(session.reuse_class.is_some())),
        ("run.default_timeout", json!(default_timeout)),
        ("test.threads", json!(settings.test.threads)),
    ]);
    let mut summary: serde_json::Map<String, Value> = entries
        .into_iter()
        .map(|(path, value)| {
            (
                path.to_owned(),
                json!({ "value": value, "variable": variables_of(path) }),
            )
        })
        .collect();
    summary.insert(
        "would_launch".to_owned(),
        json!({
            "browser": format!("{:?}", config.browser.kind).to_lowercase(),
            "mode": format!("{:?}", config.session.driver_mode()).to_lowercase(),
            "auto_start_driver": config.session.auto_start_driver,
            "reuse_session": config.session.reuse,
        }),
    );
    Value::Object(summary)
}

/// The `SB_*` variables that write the setting at `path` of [`Settings`], as the option table
/// names them, separated by commas.
fn variables_of(path: &str) -> String {
    crate::config::test_options::TEST_OPTIONS
        .iter()
        .filter(|row| row.field == path && row.kind.reads_env() && !row.env.is_empty())
        .map(|row| row.env)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The runtime variables (`SB_LOG_LEVEL` and the rest) as they were read.
fn runtime_summary(runtime: &RuntimeConfig) -> Value {
    json!({
        "patch_cache_dir": runtime
            .patch_cache_dir
            .as_ref()
            .map(|path| path.display().to_string()),
        "log_level": runtime.log_level,
        "log_format": format!("{:?}", runtime.log_format).to_lowercase(),
        "shutdown_timeout_seconds": runtime.shutdown_timeout.as_secs(),
        "chromedriver_port": runtime.chromedriver_port,
        "implicit_wait_seconds": runtime.implicit_wait.as_secs(),
    })
}

/// The report of `check_config` for the settings file `path` (the file of the
/// current folder when `None`) and the variables `var` gives.
pub(in crate::mcp::dev) fn config_report(
    path: Option<&Path>,
    var: &dyn Fn(&str) -> Option<String>,
    server_plugins: &PluginSelection,
) -> Value {
    let check = Settings::check_with(path, var);
    let (runtime, runtime_problems) = RuntimeConfig::from_vars_lenient(var);
    let plugin_check = plugin_cmd::check_selection(&check.settings.plugins);

    // The plugin problem is reported once, with the plugin selection.
    let problems: Vec<Value> = check
        .problems
        .iter()
        .filter(|problem| problem.source != "plugins")
        .map(|problem| problem_json(&problem.source, &problem.error))
        .collect();
    let warnings: Vec<Value> = runtime_problems
        .iter()
        .map(|error| {
            json!({
                "message": without_quoted_source(&error.to_string()),
                "effect": "the variable is ignored and its default is used",
            })
        })
        .collect();
    let ok = problems.is_empty() && plugin_check.is_ok();
    json!({
        "ok": ok,
        "starts_nothing": true,
        "settings_file": check.file.as_ref().map(|file| file.display().to_string()),
        "problems": problems,
        "warnings": warnings,
        "settings": settings_summary(&check.settings),
        "runtime": runtime_summary(&runtime),
        "plugins": {
            "enabled": check.settings.plugins.enabled(),
            "check": match &plugin_check {
                Ok(()) => Value::from("ok"),
                Err(error) => Value::from(without_quoted_source(&error.to_string())),
            },
            "chosen_by_the_server_operator": server_plugins.enabled(),
        },
    })
}

pub(super) async fn check_config(ctx: Ctx<NoBrowser>, args: Args) -> Result<Output, ToolError> {
    let path = nonempty(&args, "path")?.map(confine).transpose()?;
    let plugins = ctx.with_plugins(PluginSelection::clone);
    let value = tokio::task::spawn_blocking(move || {
        config_report(path.as_deref(), &|name| std::env::var(name).ok(), &plugins)
    })
    .await
    .map_err(|error| {
        SeleniumBaseError::mcp("check_config", format!("config check panicked: {error:#}"))
            .with_source(error)
    })?;
    json_output(value)
}
