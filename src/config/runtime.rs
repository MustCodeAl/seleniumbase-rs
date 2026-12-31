//! Twelve-Factor runtime configuration.
//!
//! Runtime config is loaded from environment variables with an `SB_` prefix.
//! These values can change per deploy without code changes and are separate
//! from user-level `Settings` (which can also be loaded from files).

use crate::error::SeleniumBaseError;
use std::path::PathBuf;
use std::time::Duration;

/// Environment-derived runtime configuration.
///
/// All fields have sensible defaults so that local development works out of
/// the box while production deploys can override via the environment.
///
/// The variables that are settings of a browser (`SB_WEBDRIVER_URL`, `SB_CHROME_BIN`,
/// `SB_REMOTE_WEBDRIVER_TIMEOUT`) are not read here: they are rows of the option table, read by
/// the one reader of the table's variables (`Settings` and `BrowserConfig::from_env`).
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeConfig {
    /// Directory for cached patched binaries. Defaults to the platform cache
    /// directory (`dirs::cache_dir()`).
    pub patch_cache_dir: Option<PathBuf>,
    /// Tracing filter from `SB_LOG_LEVEL`, such as `debug` or
    /// `seleniumbase_rs=debug,info`. `None` (a blank variable counts as unset)
    /// leaves it to `RUST_LOG`, then to `info`; see
    /// [`init_tracing_from_runtime`](crate::init_tracing_from_runtime).
    pub log_level: Option<String>,
    /// Tracing output format. `pretty` (default) or `json`.
    pub log_format: LogFormat,
    /// Graceful shutdown timeout. Defaults to 30 seconds.
    pub shutdown_timeout: Duration,
    /// Chromedriver listener port when auto-starting. `0` means ephemeral.
    pub chromedriver_port: u16,
    /// Default implicit wait timeout for element queries. Defaults to 30 s.
    pub implicit_wait: Duration,
}

/// Supported log output formats.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum LogFormat {
    /// Human-readable colored output.
    #[default]
    Pretty,
    /// Structured JSON lines.
    Json,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            patch_cache_dir: None,
            log_level: None,
            log_format: LogFormat::default(),
            shutdown_timeout: Duration::from_secs(30),
            chromedriver_port: 0,
            implicit_wait: Duration::from_secs(30),
        }
    }
}

impl RuntimeConfig {
    /// Load runtime configuration from environment variables.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for the first variable
    /// that does not parse. A program that would rather keep the good
    /// variables and report the bad ones uses
    /// [`from_env_lenient`](Self::from_env_lenient).
    pub fn from_env() -> Result<Self, SeleniumBaseError> {
        Self::from_vars(env_var)
    }

    /// [`from_env`](Self::from_env) reading the variables from `var`, which
    /// looks one up by name, instead of the process environment.
    ///
    /// # Errors
    ///
    /// As [`from_env`](Self::from_env).
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Self, SeleniumBaseError> {
        let (config, problems) = Self::from_vars_lenient(var);
        problems.into_iter().next().map_or(Ok(config), Err)
    }

    /// Load runtime configuration from the environment, keeping every variable
    /// that parses. A variable that does not keeps its default and comes back
    /// in the list, so one typo does not throw away the rest (a bad
    /// `SB_SHUTDOWN_TIMEOUT_SECS` must not drop `SB_LOG_LEVEL=debug`).
    #[must_use]
    pub fn from_env_lenient() -> (Self, Vec<SeleniumBaseError>) {
        Self::from_vars_lenient(env_var)
    }

    /// [`from_env_lenient`](Self::from_env_lenient) reading the variables from
    /// `var`.
    #[must_use]
    pub fn from_vars_lenient(
        var: impl Fn(&str) -> Option<String>,
    ) -> (Self, Vec<SeleniumBaseError>) {
        // The one rule of every source: a value is trimmed, and a blank one is unset.
        let var = |name: &str| {
            var(name)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        let mut cfg = Self::default();
        let mut problems = Vec::new();
        let mut keep = |parsed: Result<(), SeleniumBaseError>| {
            if let Err(problem) = parsed {
                problems.push(problem);
            }
        };

        if let Some(v) = var("SB_PATCH_CACHE_DIR") {
            cfg.patch_cache_dir = Some(PathBuf::from(v));
        }
        if let Some(v) = var("SB_LOG_LEVEL") {
            cfg.log_level = Some(v);
        }
        if let Some(v) = var("SB_LOG_FORMAT") {
            keep(parse_log_format(&v).map(|format| cfg.log_format = format));
        }
        if let Some(v) = var("SB_SHUTDOWN_TIMEOUT_SECS") {
            keep(
                parse_u64(&v, "SB_SHUTDOWN_TIMEOUT_SECS")
                    .map(|secs| cfg.shutdown_timeout = Duration::from_secs(secs)),
            );
        }
        if let Some(v) = var("SB_CHROMEDRIVER_PORT") {
            keep(parse_u16(&v, "SB_CHROMEDRIVER_PORT").map(|port| cfg.chromedriver_port = port));
        }
        if let Some(v) = var("SB_IMPLICIT_WAIT_SECS") {
            keep(
                parse_u64(&v, "SB_IMPLICIT_WAIT_SECS")
                    .map(|secs| cfg.implicit_wait = Duration::from_secs(secs)),
            );
        }

        (cfg, problems)
    }

    /// Reads `SB_IMPLICIT_WAIT_SECS` from `var`, returning `Ok(None)` when the
    /// variable is unset or whitespace-only.
    ///
    /// WebDriver sessions leave the W3C default implicit wait (`0s`) in place
    /// unless the caller explicitly configures `SB_IMPLICIT_WAIT_SECS`, so fast
    /// presence checks (`is_element_present`) never block when the variable is
    /// absent.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if
    /// `SB_IMPLICIT_WAIT_SECS` is set to a non-empty value that does not parse
    /// as an unsigned 64-bit integer number of seconds.
    pub fn configured_implicit_wait_from_vars<F>(
        var: F,
    ) -> Result<Option<Duration>, SeleniumBaseError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let Some(raw) = var("SB_IMPLICIT_WAIT_SECS") else {
            return Ok(None);
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let secs = parse_u64(trimmed, "SB_IMPLICIT_WAIT_SECS")?;
        Ok(Some(Duration::from_secs(secs)))
    }

    /// Reads `SB_IMPLICIT_WAIT_SECS` from the process environment, returning
    /// `None` when unset, whitespace-only, or invalid (after logging a warning).
    #[must_use]
    pub fn configured_implicit_wait_from_env() -> Option<Duration> {
        match Self::configured_implicit_wait_from_vars(env_var) {
            Ok(wait) => wait,
            Err(error) => {
                tracing::warn!(
                    %error,
                    "ignoring invalid SB_IMPLICIT_WAIT_SECS; keeping WebDriver 0s implicit wait"
                );
                None
            }
        }
    }
}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn parse_log_format(value: &str) -> Result<LogFormat, SeleniumBaseError> {
    match value.to_lowercase().as_str() {
        "pretty" => Ok(LogFormat::Pretty),
        "json" => Ok(LogFormat::Json),
        _ => Err(SeleniumBaseError::invalid_config(format!(
            "SB_LOG_FORMAT must be 'pretty' or 'json', got: {value}"
        ))),
    }
}

fn parse_u64(value: &str, name: &str) -> Result<u64, SeleniumBaseError> {
    value
        .parse()
        .map_err(|e| SeleniumBaseError::invalid_config(format!("{name}: {e:#}")).with_source(e))
}

fn parse_u16(value: &str, name: &str) -> Result<u16, SeleniumBaseError> {
    value
        .parse()
        .map_err(|e| SeleniumBaseError::invalid_config(format!("{name}: {e:#}")).with_source(e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sensible() {
        let cfg = RuntimeConfig::default();
        assert_eq!(cfg.log_level, None);
        assert_eq!(cfg.log_format, LogFormat::Pretty);
        assert_eq!(cfg.shutdown_timeout, Duration::from_secs(30));
    }

    fn vars(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    #[test]
    fn one_bad_variable_does_not_drop_the_good_ones() {
        let pairs = &[
            ("SB_SHUTDOWN_TIMEOUT_SECS", "soon"),
            ("SB_LOG_LEVEL", "debug"),
        ];
        let (cfg, problems) = RuntimeConfig::from_vars_lenient(vars(pairs));
        assert_eq!(cfg.log_level.as_deref(), Some("debug"));
        assert_eq!(cfg.shutdown_timeout, Duration::from_secs(30));
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].to_string().contains("SB_SHUTDOWN_TIMEOUT_SECS"));
        // The strict form still refuses the same input.
        assert!(RuntimeConfig::from_vars(vars(pairs)).is_err());
    }

    #[test]
    fn a_blank_log_level_is_unset() {
        for text in ["", "   "] {
            let text: &'static str = text;
            let (cfg, problems) = RuntimeConfig::from_vars_lenient(move |name| {
                (name == "SB_LOG_LEVEL").then(|| text.to_owned())
            });
            assert_eq!(cfg.log_level, None, "{text:?}");
            assert!(problems.is_empty());
        }
    }

    #[test]
    fn a_padded_value_is_read_trimmed_and_a_blank_one_is_unset() {
        // The one rule of every source: `SB_CHROMEDRIVER_PORT=" 9515"` is a port, and
        // `SB_IMPLICIT_WAIT_SECS="  "` is not set, where each was refused.
        let (cfg, problems) = RuntimeConfig::from_vars_lenient(|name| match name {
            "SB_CHROMEDRIVER_PORT" => Some(" 9515 ".to_owned()),
            "SB_SHUTDOWN_TIMEOUT_SECS" => Some(" 5\t".to_owned()),
            "SB_IMPLICIT_WAIT_SECS" => Some("  ".to_owned()),
            "SB_LOG_FORMAT" => Some(" json ".to_owned()),
            "SB_LOG_LEVEL" => Some(" debug ".to_owned()),
            "SB_PATCH_CACHE_DIR" => Some("  ".to_owned()),
            _ => None,
        });
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(cfg.chromedriver_port, 9515);
        assert_eq!(cfg.shutdown_timeout, Duration::from_secs(5));
        assert_eq!(cfg.implicit_wait, RuntimeConfig::default().implicit_wait);
        assert_eq!(cfg.log_format, LogFormat::Json);
        assert_eq!(cfg.log_level.as_deref(), Some("debug"));
        assert_eq!(cfg.patch_cache_dir, None);
    }

    #[test]
    fn parses_json_format() {
        assert_eq!(
            parse_log_format("json").expect("parse log format should succeed"),
            LogFormat::Json
        );
        assert_eq!(
            parse_log_format("JSON").expect("parse log format should succeed"),
            LogFormat::Json
        );
        assert!(parse_log_format("xml").is_err());
    }

    #[test]
    fn configured_implicit_wait_distinguishes_unset_blank_zero_valid_and_invalid() {
        assert_eq!(
            RuntimeConfig::configured_implicit_wait_from_vars(|_| None)
                .expect("RuntimeConfig::configured_implicit_wait_from_vars should succeed"),
            None
        );
        assert_eq!(
            RuntimeConfig::configured_implicit_wait_from_vars(vars(&[(
                "SB_IMPLICIT_WAIT_SECS",
                ""
            )]))
            .expect("RuntimeConfig::configured_implicit_wait_from_vars should succeed"),
            None
        );
        assert_eq!(
            RuntimeConfig::configured_implicit_wait_from_vars(vars(&[(
                "SB_IMPLICIT_WAIT_SECS",
                "   \t "
            )]))
            .expect("RuntimeConfig::configured_implicit_wait_from_vars should succeed"),
            None
        );
        assert_eq!(
            RuntimeConfig::configured_implicit_wait_from_vars(vars(&[(
                "SB_IMPLICIT_WAIT_SECS",
                " 5 "
            )]))
            .expect("RuntimeConfig::configured_implicit_wait_from_vars should succeed"),
            Some(Duration::from_secs(5))
        );
        assert_eq!(
            RuntimeConfig::configured_implicit_wait_from_vars(vars(&[(
                "SB_IMPLICIT_WAIT_SECS",
                "0"
            )]))
            .expect("RuntimeConfig::configured_implicit_wait_from_vars should succeed"),
            Some(Duration::ZERO)
        );
        let err = RuntimeConfig::configured_implicit_wait_from_vars(vars(&[(
            "SB_IMPLICIT_WAIT_SECS",
            "abc",
        )]))
        .expect_err("RuntimeConfig::configured_implicit_wait_from_vars should fail");
        assert!(
            matches!(err.kind(), crate::ErrorKind::InvalidConfig(_)),
            "expected InvalidConfig, got {err:?}"
        );
        assert!(err.to_string().contains("SB_IMPLICIT_WAIT_SECS"), "{err}");
    }
}
