//! Persistent driver configuration (`<config_dir>/drivers.toml`) and `sbrs drivers config|env`.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use seleniumbase_rs::SeleniumBaseError;
use serde_json::json;

use super::DriverPaths;

pub(super) fn load_text_store<T: Default>(
    path: &Path,
    parse: impl FnOnce(&str) -> Result<T, SeleniumBaseError>,
) -> Result<T, SeleniumBaseError> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => {
            return Err(SeleniumBaseError::invalid_config(format!(
                "cannot read {}",
                path.display()
            ))
            .with_source(e));
        }
    };
    parse(&text).map_err(|e| {
        SeleniumBaseError::invalid_config(format!("invalid {}", path.display())).with_source(e)
    })
}

pub(super) fn save_text_store(path: &Path, rendered: &str) -> Result<(), SeleniumBaseError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            SeleniumBaseError::invalid_config(format!("cannot create {}", parent.display()))
                .with_source(e)
        })?;
    }
    fs::write(path, rendered).map_err(|e| {
        SeleniumBaseError::invalid_config(format!("cannot write {}", path.display())).with_source(e)
    })
}

/// Persistent settings stored in `drivers.toml`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct DriversConfig {
    pub(crate) download_dir: Option<String>,
    pub(crate) install_dir: Option<String>,
    pub(crate) log_dir: Option<String>,
    pub(crate) default_channel: Option<String>,
    pub(crate) default_browser: Option<String>,
    pub(crate) env: BTreeMap<String, String>,
}

impl DriversConfig {
    /// Loads `drivers.toml` from `path`, returning defaults when absent.
    pub(crate) fn load(path: &Path) -> Result<Self, SeleniumBaseError> {
        load_text_store(path, Self::parse)
    }

    /// Saves `drivers.toml` to `path`, creating parent directories as needed.
    pub(crate) fn save(&self, path: &Path) -> Result<(), SeleniumBaseError> {
        save_text_store(path, &self.render())
    }

    pub(crate) fn parse(text: &str) -> Result<Self, SeleniumBaseError> {
        let mut cfg = Self::default();
        let mut in_env = false;
        for (idx, raw) in text.lines().enumerate() {
            let line = strip_toml_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            if let Some(section) = line
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .map(str::trim)
            {
                in_env = section == "env";
                continue;
            }
            let Some((key, val)) = line.split_once('=') else {
                return Err(SeleniumBaseError::parse(
                    "drivers.toml",
                    format!("line {}: expected `key = \"value\"`", idx + 1),
                ));
            };
            let key = key.trim();
            let parsed = unquote_toml(val.trim()).ok_or_else(|| {
                SeleniumBaseError::parse(
                    "drivers.toml",
                    format!("line {}: invalid string value", idx + 1),
                )
            })?;
            if in_env {
                cfg.env.insert(key.to_owned(), parsed);
            } else {
                cfg.set_key(key, &parsed)?;
            }
        }
        Ok(cfg)
    }

    pub(crate) fn render(&self) -> String {
        let mut lines = Vec::new();
        if let Some(v) = &self.download_dir {
            lines.push(format!("download_dir = {}", quote_toml(v)));
        }
        if let Some(v) = &self.install_dir {
            lines.push(format!("install_dir = {}", quote_toml(v)));
        }
        if let Some(v) = &self.log_dir {
            lines.push(format!("log_dir = {}", quote_toml(v)));
        }
        if let Some(v) = &self.default_channel {
            lines.push(format!("default_channel = {}", quote_toml(v)));
        }
        if let Some(v) = &self.default_browser {
            lines.push(format!("default_browser = {}", quote_toml(v)));
        }
        if !self.env.is_empty() {
            if !lines.is_empty() {
                lines.push(String::new());
            }
            lines.push("[env]".to_owned());
            for (k, v) in &self.env {
                lines.push(format!("{k} = {}", quote_toml(v)));
            }
        }
        if lines.is_empty() {
            String::new()
        } else {
            let mut out = lines.join("\n");
            out.push('\n');
            out
        }
    }

    pub(crate) fn set_key(&mut self, key: &str, value: &str) -> Result<(), SeleniumBaseError> {
        if let Some(env_key) = key.strip_prefix("env.") {
            if env_key.is_empty() {
                return Err(SeleniumBaseError::invalid_config("env key cannot be empty"));
            }
            self.env.insert(env_key.to_owned(), value.to_owned());
            return Ok(());
        }
        match key {
            "download_dir" => self.download_dir = Some(value.to_owned()),
            "install_dir" => self.install_dir = Some(value.to_owned()),
            "log_dir" => self.log_dir = Some(value.to_owned()),
            "default_channel" => self.default_channel = Some(value.to_owned()),
            "default_browser" => self.default_browser = Some(value.to_owned()),
            other => {
                return Err(SeleniumBaseError::invalid_config(format!(
                    "unknown config key `{other}`; valid keys: download_dir, install_dir, log_dir, default_channel, default_browser, env.<KEY>"
                )));
            }
        }
        Ok(())
    }

    pub(crate) fn unset_key(&mut self, key: &str) -> Result<bool, SeleniumBaseError> {
        if let Some(env_key) = key.strip_prefix("env.") {
            return Ok(self.env.remove(env_key).is_some());
        }
        let had = match key {
            "download_dir" => self.download_dir.take().is_some(),
            "install_dir" => self.install_dir.take().is_some(),
            "log_dir" => self.log_dir.take().is_some(),
            "default_channel" => self.default_channel.take().is_some(),
            "default_browser" => self.default_browser.take().is_some(),
            other => {
                return Err(SeleniumBaseError::invalid_config(format!(
                    "unknown config key `{other}`"
                )));
            }
        };
        Ok(had)
    }
}

pub(crate) fn strip_toml_comment(line: &str) -> &str {
    let mut in_quote = false;
    let mut escaped = false;
    for (i, b) in line.bytes().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_quote && b == b'\\' {
            escaped = true;
            continue;
        }
        if b == b'"' {
            in_quote = !in_quote;
            continue;
        }
        if b == b'#' && !in_quote {
            return &line[..i];
        }
    }
    line
}

pub(crate) fn quote_toml(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

pub(crate) fn unquote_toml(raw: &str) -> Option<String> {
    let s = raw.trim();
    if let Some(inner) = s.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        return Some(inner.to_owned());
    }
    let inner = s.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next()? {
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            other => out.push(other),
        }
    }
    Some(out)
}

pub(crate) fn default_config_dir() -> PathBuf {
    if let Some(explicit) = std::env::var_os("SB_DRIVER_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(explicit);
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg).join("seleniumbase-rs");
    }
    dirs::config_dir()
        .unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".config")
        })
        .join("seleniumbase-rs")
}

/// Runs `sbrs drivers config {dir, path, show, set, unset}`.
pub(crate) fn run_config(
    sub: &crate::DriversConfigCommand,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let config_path = paths.config_dir.join("drivers.toml");
    match sub {
        crate::DriversConfigCommand::Dir => {
            writeln!(out, "{}", paths.config_dir.display())?;
        }
        crate::DriversConfigCommand::Path => {
            writeln!(out, "{}", config_path.display())?;
        }
        crate::DriversConfigCommand::Show { json } => {
            let cfg = DriversConfig::load(&config_path)?;
            if *json {
                let val = json!({
                    "download_dir": cfg.download_dir,
                    "install_dir": cfg.install_dir,
                    "log_dir": cfg.log_dir,
                    "default_channel": cfg.default_channel,
                    "default_browser": cfg.default_browser,
                    "env": cfg.env,
                });
                writeln!(out, "{}", serde_json::to_string_pretty(&val)?)?;
            } else {
                let rendered = cfg.render();
                if rendered.is_empty() {
                    writeln!(
                        out,
                        "(no driver config overrides in {})",
                        config_path.display()
                    )?;
                } else {
                    write!(out, "{rendered}")?;
                }
            }
        }
        crate::DriversConfigCommand::Set { key, value } => {
            let mut cfg = DriversConfig::load(&config_path)?;
            cfg.set_key(key, value)?;
            cfg.save(&config_path)?;
            writeln!(out, "Set {key} = {value} in {}", config_path.display())?;
        }
        crate::DriversConfigCommand::Unset { key } => {
            let mut cfg = DriversConfig::load(&config_path)?;
            let removed = cfg.unset_key(key)?;
            if removed {
                cfg.save(&config_path)?;
                writeln!(out, "Unset {key} in {}", config_path.display())?;
            } else {
                writeln!(out, "{key} was not set in {}", config_path.display())?;
            }
        }
    }
    Ok(())
}

/// Output format for `sbrs drivers env`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EnvOutputFormat {
    Shell,
    Json,
}

/// Runs `sbrs drivers env [--shell ...] [--json]`.
pub(crate) fn run_env(
    shell: &str,
    format: EnvOutputFormat,
    paths: &DriverPaths,
    cfg: &DriversConfig,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut vars: BTreeMap<String, String> = BTreeMap::new();
    vars.insert(
        "SB_DRIVERS_DIR".to_owned(),
        paths.download_dir.display().to_string(),
    );
    vars.insert(
        "SB_DRIVER_PATH_DIR".to_owned(),
        paths.install_dir.display().to_string(),
    );
    vars.insert(
        "SB_DRIVER_LOG_DIR".to_owned(),
        paths.log_dir.display().to_string(),
    );
    vars.insert(
        "SB_DRIVER_CONFIG_DIR".to_owned(),
        paths.config_dir.display().to_string(),
    );
    if let Some(cache_dir) = &paths.global_cache_dir {
        vars.insert(
            "SB_DRIVERS_CACHE_DIR".to_owned(),
            cache_dir.display().to_string(),
        );
    }
    if let Some(browser) = std::env::var("SB_BROWSER")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| cfg.default_browser.clone())
    {
        vars.insert("SB_BROWSER".to_owned(), browser);
    }
    for (k, v) in &cfg.env {
        vars.insert(k.clone(), v.clone());
    }

    if format == EnvOutputFormat::Json {
        writeln!(out, "{}", serde_json::to_string_pretty(&vars)?)?;
        return Ok(());
    }

    let shell_norm = shell.trim().to_ascii_lowercase();
    for (k, v) in &vars {
        match shell_norm.as_str() {
            "fish" => writeln!(out, "set -gx {k} {};", quote_toml(v))?,
            "powershell" | "pwsh" => {
                writeln!(out, "$env:{k} = '{}'", v.replace('\'', "''"))?;
            }
            _ => writeln!(out, "export {k}={}", quote_toml(v))?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_paths(dir: &Path) -> DriverPaths {
        DriverPaths {
            download_dir: dir.join("dl"),
            install_dir: dir.join("bin"),
            log_dir: dir.join("logs"),
            config_dir: dir.join("cfg"),
            global_cache_dir: Some(dir.join("cache")),
        }
    }

    #[test]
    fn strip_comment_and_toml_quoting_round_trip() {
        assert_eq!(strip_toml_comment("\"a#b\" # trailing"), "\"a#b\" ");
        assert_eq!(strip_toml_comment("\"a\\\"#b\" # trailing"), "\"a\\\"#b\" ");
        assert_eq!(strip_toml_comment("value # comment"), "value ");
        assert_eq!(strip_toml_comment("plain = \"x\""), "plain = \"x\"");

        for raw in [
            "plain",
            "with space",
            "a\"b\\c",
            "line1\nline2\t\r",
            "/opt/drivers/bin",
        ] {
            let quoted = quote_toml(raw);
            assert_eq!(
                unquote_toml(&quoted).as_deref(),
                Some(raw),
                "round trip for {raw}"
            );
        }
        assert_eq!(
            unquote_toml("'raw literal'").as_deref(),
            Some("raw literal")
        );
        assert_eq!(unquote_toml("unquoted"), None);
    }

    #[test]
    fn drivers_config_parse_render_set_and_unset() {
        let mut cfg = DriversConfig::default();
        cfg.set_key("default_browser", "firefox")
            .expect("set browser");
        cfg.set_key("default_channel", "beta").expect("set channel");
        cfg.set_key("download_dir", "/tmp/dl dir").expect("set dl");
        cfg.set_key("env.SB_FOO", "bar#baz").expect("set env");
        assert!(cfg.set_key("unknown_key", "x").is_err());

        let rendered = cfg.render();
        let parsed = DriversConfig::parse(&rendered).expect("parse rendered config");
        assert_eq!(parsed.default_browser.as_deref(), Some("firefox"));
        assert_eq!(parsed.default_channel.as_deref(), Some("beta"));
        assert_eq!(parsed.download_dir.as_deref(), Some("/tmp/dl dir"));
        assert_eq!(
            parsed.env.get("SB_FOO").map(String::as_str),
            Some("bar#baz")
        );
        assert!(DriversConfig::parse("missing_equals").is_err());
        assert!(DriversConfig::parse("default_browser = unquoted").is_err());

        let mut cfg = parsed;
        assert!(cfg.unset_key("default_channel").expect("unset channel"));
        assert!(!cfg.unset_key("default_channel").expect("unset missing"));
        assert!(cfg.unset_key("env.SB_FOO").expect("unset env"));
        assert!(cfg.unset_key("unknown_key").is_err());
    }

    #[test]
    fn run_config_and_run_env_emit_expected_formats() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let paths = sample_paths(tmp.path());

        let mut out = Vec::new();
        run_config(
            &crate::DriversConfigCommand::Set {
                key: "default_browser".to_owned(),
                value: "edge".to_owned(),
            },
            &paths,
            &mut out,
        )
        .expect("set config");
        run_config(
            &crate::DriversConfigCommand::Show { json: true },
            &paths,
            &mut out,
        )
        .expect("show json");
        let text = String::from_utf8(out).expect("utf8");
        assert!(text.contains("Set default_browser = edge"), "{text}");
        assert!(text.contains("\"default_browser\": \"edge\""), "{text}");

        let cfg = DriversConfig::load(&paths.config_dir.join("drivers.toml")).expect("load");
        for (shell, expected) in [
            ("sh", "export SB_DRIVERS_DIR="),
            ("fish", "set -gx SB_DRIVERS_DIR "),
            ("powershell", "$env:SB_DRIVERS_DIR = '"),
        ] {
            let mut buf = Vec::new();
            run_env(shell, EnvOutputFormat::Shell, &paths, &cfg, &mut buf).expect("run_env");
            let rendered = String::from_utf8(buf).expect("utf8");
            assert!(rendered.contains(expected), "{shell}: {rendered}");
        }
        let mut json_buf = Vec::new();
        run_env("sh", EnvOutputFormat::Json, &paths, &cfg, &mut json_buf).expect("run_env json");
        let parsed: serde_json::Value = serde_json::from_slice(&json_buf).expect("valid json");
        assert!(parsed.get("SB_DRIVERS_DIR").is_some());
    }
}
