//! Chrome profile preference merging and DevTools endpoint parsing helpers.

use std::path::Path;
use std::sync::OnceLock;

use serde_json::{Map, Value};

use crate::error::SeleniumBaseError;

/// Whether a launch profile directory is a throwaway temp profile created by
/// this launch or a persistent directory supplied by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProfileOwnership {
    /// A throwaway temporary profile created for this launch; receives library
    /// defaults (such as disabling password prompts) before caller preferences.
    ManagedTemp,
    /// A caller-supplied profile directory; receives only explicit caller
    /// preferences and is untouched when none were configured.
    CallerOwned,
}

/// Pre-serialized `Default/Preferences` JSON for fresh temporary profiles with
/// no caller-supplied preferences.
pub(super) fn default_profile_preferences_bytes() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES
        .get_or_init(|| {
            let defaults = crate::base::password_prompts::preferences();
            let mut merged = Map::new();
            for (name, value) in &defaults {
                let path: Vec<&str> = name.split('.').collect();
                merge_at(&mut merged, &path, value);
            }
            serde_json::to_vec(&Value::Object(merged)).unwrap_or_else(|_| b"{}".to_vec())
        })
        .as_slice()
}

/// Merges `prefs` into the profile's `Default/Preferences`, which Chrome reads
/// when it starts.
///
/// A dotted top-level name is a path into the file; objects are merged key by
/// key, so what the profile already holds stays unless a preference replaces
/// it. A file that is not a JSON object is left alone and reported.
#[cfg(test)]
pub(crate) fn write_preferences(
    profile_dir: &Path,
    prefs: &Map<String, Value>,
) -> Result<(), SeleniumBaseError> {
    write_preference_layers(profile_dir, &[prefs])
}

fn write_preference_layers(
    profile_dir: &Path,
    layers: &[&Map<String, Value>],
) -> Result<(), SeleniumBaseError> {
    let dir = profile_dir.join("Default");
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("Preferences");
    let mut current = match std::fs::read_to_string(&file) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(map)) => map,
            _ => {
                return Err(SeleniumBaseError::invalid_config(format!(
                    "{} is not a JSON object, so the preferences were not written into it",
                    file.display()
                )));
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Map::new(),
        Err(error) => return Err(error.into()),
    };
    for prefs in layers {
        for (name, value) in *prefs {
            let path: Vec<&str> = name.split('.').collect();
            merge_at(&mut current, &path, value);
        }
    }
    std::fs::write(&file, serde_json::to_vec(&Value::Object(current))?)?;
    Ok(())
}

/// Writes the preferences a browser starts with into `profile_dir`.
///
/// [`ProfileOwnership::ManagedTemp`] means the profile is a throwaway one this
/// launch made: it first gets the library's defaults, which keep Chrome's
/// password prompts from taking the keyboard from the page (see
/// [`password_prompts`](crate::base::password_prompts)), then `prefs`, which
/// win. [`ProfileOwnership::CallerOwned`] means the caller named the profile:
/// only `prefs` go into it, and nothing is written when there are none.
pub(crate) fn write_profile_preferences(
    profile_dir: &Path,
    ownership: ProfileOwnership,
    prefs: &Map<String, Value>,
) -> Result<(), SeleniumBaseError> {
    match ownership {
        ProfileOwnership::ManagedTemp => {
            let defaults = crate::base::password_prompts::preferences();
            if prefs.is_empty() {
                write_preference_layers(profile_dir, &[&defaults])?;
            } else {
                write_preference_layers(profile_dir, &[&defaults, prefs])?;
            }
        }
        ProfileOwnership::CallerOwned => {
            if !prefs.is_empty() {
                write_preference_layers(profile_dir, &[prefs])?;
            }
        }
    }

    Ok(())
}

/// Sets the preference at `path` in `target` to `value`, making the objects on
/// the way where they are missing.
fn merge_at(target: &mut Map<String, Value>, path: &[&str], value: &Value) {
    match path {
        [] => {}
        [last] => merge_value(target, last, value),
        [first, rest @ ..] => {
            let entry = target
                .entry((*first).to_owned())
                .or_insert_with(|| Value::Object(Map::new()));
            if !entry.is_object() {
                *entry = Value::Object(Map::new());
            }
            if let Value::Object(next) = entry {
                merge_at(next, rest, value);
            }
        }
    }
}

/// Sets `key` in `target` to `value`, merging two objects key by key.
fn merge_value(target: &mut Map<String, Value>, key: &str, value: &Value) {
    match (target.get_mut(key), value) {
        (Some(Value::Object(existing)), Value::Object(incoming)) => {
            for (inner, inner_value) in incoming {
                merge_value(existing, inner, inner_value);
            }
        }
        _ => {
            target.insert(key.to_owned(), value.clone());
        }
    }
}

/// The browser endpoint Chrome advertises on a fixed `port`: the port and the
/// WebSocket path of its `/json/version`, once it answers there.
pub(super) async fn advertised_endpoint(
    probe: &reqwest::Client,
    port: u16,
) -> Option<(u16, String)> {
    let response = match probe
        .get(format!("http://127.0.0.1:{port}/json/version"))
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) => {
            tracing::trace!(port, %error, "DevTools /json/version probe failed");
            return None;
        }
    };
    let version: Value = match response.json().await {
        Ok(version) => version,
        Err(error) => {
            tracing::trace!(port, %error, "DevTools /json/version response was not valid JSON");
            return None;
        }
    };
    parse_version(port, &version)
}

/// The path of the `webSocketDebuggerUrl` in a `/json/version` document, when
/// that address is on `port`.
pub(super) fn parse_version(port: u16, version: &Value) -> Option<(u16, String)> {
    let url = version["webSocketDebuggerUrl"].as_str()?;
    let (authority, path) = url.strip_prefix("ws://")?.split_once('/')?;
    let advertised: u16 = authority.rsplit_once(':')?.1.parse().ok()?;
    (advertised == port).then(|| (port, format!("/{path}")))
}

/// Parses Chrome's `DevTools listening on ws://127.0.0.1:<port><path>` stderr line.
pub(super) fn parse_devtools_stderr_line(line: &str) -> Option<(u16, String)> {
    const PREFIX: &str = "DevTools listening on ws://";
    let start = line.find(PREFIX)? + PREFIX.len();
    let rest = line[start..].trim();
    let (authority, path_rest) = rest.split_once('/')?;
    let port: u16 = authority.rsplit_once(':')?.1.parse().ok()?;
    let path = path_rest.split_whitespace().next()?;
    (!path.is_empty()).then(|| (port, format!("/{path}")))
}

/// Parses `DevToolsActivePort`: the port on the first line, the browser
/// WebSocket path on the second.
pub(super) fn parse_endpoint(content: &str) -> Option<(u16, String)> {
    let mut lines = content.lines();
    let port = lines.next()?.trim().parse().ok()?;
    let path = lines.next()?.trim();
    path.starts_with('/').then(|| (port, path.to_owned()))
}
