//! Low-level environment variable readers and process-wide reuse crumbs flag.

use std::fmt::Display;
use std::str::FromStr;
#[cfg(any(feature = "webdriver", test))]
use std::sync::{Mutex, OnceLock};

#[cfg(any(feature = "webdriver", test))]
use tracing::warn;

#[cfg(any(feature = "webdriver", test))]
use crate::common::poison::locked;
use crate::error::SeleniumBaseError;

/// Parses a config boolean (`true`/`1`/`yes`/`on` vs `false`/`0`/`no`/`off`, case-insensitive).
pub(crate) fn parse_bool(value: &str) -> Result<bool, SeleniumBaseError> {
    match value.to_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(SeleniumBaseError::invalid_config(format!(
            "cannot parse bool: {value}"
        ))),
    }
}

/// Reads environment variable `name` via `var`, trims whitespace, and maps blank to `None`.
pub(crate) fn read_trimmed_with(
    var: impl Fn(&str) -> Option<String>,
    name: &str,
) -> Option<String> {
    var(name)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// Reads process environment variable `name`, trimmed, or `None` when blank/unset.
#[must_use]
pub(crate) fn read_trimmed(name: &str) -> Option<String> {
    read_trimmed_with(|key| std::env::var(key).ok(), name)
}

/// Parses environment variable `name` via `var` as `T`, formatting refusals uniformly.
pub(crate) fn parse_with<T>(
    var: impl Fn(&str) -> Option<String>,
    name: &str,
) -> Result<Option<T>, SeleniumBaseError>
where
    T: FromStr,
    T::Err: Display,
{
    read_trimmed_with(var, name)
        .map(|value| {
            value.parse::<T>().map_err(|why| {
                SeleniumBaseError::invalid_config(format!("{name}: cannot use '{value}': {why:#}"))
            })
        })
        .transpose()
}

/// Reads process switch variable `name`: `true/1/yes/on` vs `false/0/no/off`.
pub(crate) fn switch(name: &str) -> Result<Option<bool>, SeleniumBaseError> {
    read_trimmed(name)
        .map(|value| {
            parse_bool(&value).map_err(|_| {
                SeleniumBaseError::invalid_config(format!(
                    "{name}: cannot use '{value}': expected true, 1, yes, on, false, 0, no or off"
                ))
            })
        })
        .transpose()
}

/// The environment variable that turns [`crumbs`] on: `1`, `true`, `yes` or
/// `on` (`sbrs test --crumbs` sets it).
#[cfg(any(feature = "webdriver", test))]
pub const CRUMBS_VAR: &str = "SB_CRUMBS";

/// What [`set_crumbs`] last set, if it was called.
#[cfg(any(feature = "webdriver", test))]
static CRUMBS: Mutex<Option<bool>> = Mutex::new(None);

/// Sets whether a browser that is reused has its cookies deleted between
/// tests, which is Python's `--crumbs`. It is a setting of the process, like
/// `set_idle_timeout`, and takes precedence over [`CRUMBS_VAR`].
#[cfg(any(feature = "webdriver", test))]
pub fn set_crumbs(on: bool) {
    *locked(&CRUMBS) = Some(on);
}

/// Whether a browser that is reused has its cookies deleted between tests
/// (Python's `--crumbs`): what [`set_crumbs`] set, else [`CRUMBS_VAR`], else
/// off, so the cookies stay, as they do in Python. The other windows are closed
/// and the page and its storage are reset either way.
#[cfg(any(feature = "webdriver", test))]
#[must_use]
pub fn crumbs() -> bool {
    let set = *locked(&CRUMBS);
    set.unwrap_or_else(|| {
        static FROM_ENV: OnceLock<bool> = OnceLock::new();
        *FROM_ENV.get_or_init(|| {
            let value = read_trimmed(CRUMBS_VAR);
            parse_crumbs(value.as_deref()).unwrap_or_else(|error| {
                warn!(%error, "ignoring {CRUMBS_VAR}; cookies are kept between tests");
                false
            })
        })
    })
}

/// Reads the value of [`CRUMBS_VAR`] as a flag: unset or blank is off.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for a value that is not one of
/// `1`, `true`, `yes`, `on`, `0`, `false`, `no` or `off` (in any case).
#[cfg(any(feature = "webdriver", test))]
pub fn parse_crumbs(value: Option<&str>) -> Result<bool, SeleniumBaseError> {
    let Some(text) = value.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(false);
    };
    match text.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(SeleniumBaseError::invalid_config(format!(
            "{CRUMBS_VAR} must be true or false, got {text:?}"
        ))),
    }
}
