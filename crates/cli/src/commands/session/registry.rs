//! Atomic persistence and JSON codec for `sbrs session` (`sessions.json`).
//!
//! Reads and writes the session registry atomically via temp-file + rename so
//! separate CLI invocations share long-lived browser processes cleanly and
//! offline tests can inject a `TempDir` via `SBRS_SESSION_DIR`.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

pub(crate) use super::model::{
    DEFAULT_SESSION_NAME, RegistryError, SessionEntry, SessionRegistry, validate_session_name,
};

/// Environment variable overriding the directory containing `sessions.json`.
pub(crate) const SESSION_DIR_ENV: &str = "SBRS_SESSION_DIR";
/// Registry file name inside the session directory.
pub(crate) const SESSIONS_FILE_NAME: &str = "sessions.json";
/// On-disk schema version for `sessions.json`.
const REGISTRY_VERSION: u64 = 1;

/// Loads the registry at `path`, returning an empty registry when the file does not exist.
pub(crate) fn load_registry(path: &Path) -> Result<SessionRegistry, RegistryError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(SessionRegistry::default());
        }
        Err(source) => {
            return Err(RegistryError::Io {
                action: "read",
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let value: Value = serde_json::from_str(&text).map_err(|source| RegistryError::Json {
        path: path.to_path_buf(),
        source,
    })?;
    registry_from_json(path, &value)
}

/// Persists `registry` to `path` atomically (temp file in the same folder + rename).
pub(crate) fn save_registry(path: &Path, registry: &SessionRegistry) -> Result<(), RegistryError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    if !parent.as_os_str().is_empty() {
        fs::create_dir_all(parent).map_err(|source| RegistryError::Io {
            action: "create directory",
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let mut bytes = serde_json::to_vec_pretty(&registry_to_json(registry)).map_err(|source| {
        RegistryError::Json {
            path: path.to_path_buf(),
            source,
        }
    })?;
    bytes.push(b'\n');

    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|source| RegistryError::Io {
        action: "create temp file in",
        path: parent.to_path_buf(),
        source,
    })?;
    tmp.write_all(&bytes).map_err(|source| RegistryError::Io {
        action: "write temp file for",
        path: path.to_path_buf(),
        source,
    })?;
    tmp.flush().map_err(|source| RegistryError::Io {
        action: "flush temp file for",
        path: path.to_path_buf(),
        source,
    })?;
    tmp.as_file()
        .sync_all()
        .map_err(|source| RegistryError::Io {
            action: "sync temp file for",
            path: path.to_path_buf(),
            source,
        })?;
    restrict_file_permissions(tmp.path());
    tmp.persist(path).map_err(|err| RegistryError::Io {
        action: "replace",
        path: path.to_path_buf(),
        source: err.error,
    })?;
    Ok(())
}

/// Serializes one session entry to a JSON object.
#[must_use]
pub(crate) fn entry_to_json(entry: &SessionEntry) -> Value {
    let mut obj = Map::new();
    obj.insert("name".to_owned(), json!(entry.name));
    obj.insert("ws_url".to_owned(), json!(entry.ws_url));
    obj.insert("host".to_owned(), json!(entry.host));
    obj.insert("port".to_owned(), json!(entry.port));
    obj.insert("pid".to_owned(), json!(entry.pid));
    obj.insert("active_url".to_owned(), json!(entry.active_url));
    obj.insert("created_at".to_owned(), json!(entry.created_at));
    if let Some(profile_dir) = &entry.profile_dir {
        obj.insert("profile_dir".to_owned(), json!(profile_dir));
    }
    obj.insert("managed".to_owned(), json!(entry.managed));
    if !entry.refs.is_empty() {
        let refs_obj: Map<String, Value> = entry
            .refs
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect();
        obj.insert("refs".to_owned(), Value::Object(refs_obj));
    }
    Value::Object(obj)
}

/// Resolves the `sessions.json` path from injected environment and system directories.
#[must_use]
pub(crate) fn registry_path_from(
    env_dir: Option<&OsStr>,
    cache_dir: Option<PathBuf>,
    home_dir: Option<PathBuf>,
) -> PathBuf {
    if let Some(dir) = env_dir.filter(|value| !value.is_empty()) {
        return PathBuf::from(dir).join(SESSIONS_FILE_NAME);
    }
    let base = cache_dir
        .or_else(|| home_dir.map(|home| home.join(".cache")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("sbrs").join(SESSIONS_FILE_NAME)
}

/// Resolves the active `sessions.json` path for this process (`$SBRS_SESSION_DIR/sessions.json`
/// or `<cache_dir>/sbrs/sessions.json`).
#[must_use]
pub(crate) fn default_registry_path() -> PathBuf {
    let env_dir = std::env::var_os(SESSION_DIR_ENV);
    registry_path_from(env_dir.as_deref(), dirs::cache_dir(), dirs::home_dir())
}

/// Directory storing ephemeral browser profiles alongside `registry_path`.
#[must_use]
pub(crate) fn session_profiles_dir(registry_path: &Path) -> PathBuf {
    registry_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("profiles")
}

/// Returns the current UTC timestamp formatted as RFC 3339.
#[must_use]
pub(crate) fn now_rfc3339() -> String {
    jiff::Timestamp::now().to_string()
}

fn registry_to_json(registry: &SessionRegistry) -> Value {
    let sessions_obj: Map<String, Value> = registry
        .sessions
        .iter()
        .map(|(name, entry)| (name.clone(), entry_to_json(entry)))
        .collect();
    json!({
        "version": REGISTRY_VERSION,
        "default_session": registry.default_session,
        "sessions": Value::Object(sessions_obj),
    })
}

fn registry_from_json(path: &Path, value: &Value) -> Result<SessionRegistry, RegistryError> {
    let corrupt = |reason: String| RegistryError::Corrupt {
        path: path.to_path_buf(),
        reason,
    };
    let obj = value
        .as_object()
        .ok_or_else(|| corrupt("registry root must be a JSON object".to_owned()))?;
    if let Some(version) = obj.get("version") {
        let num = version
            .as_u64()
            .ok_or_else(|| corrupt("field 'version' must be a positive integer".to_owned()))?;
        if num != REGISTRY_VERSION {
            return Err(corrupt(format!("unsupported registry version {num}")));
        }
    }
    let default_session = optional_string(path, obj, "default_session")?;
    let sessions_val = obj
        .get("sessions")
        .ok_or_else(|| corrupt("missing required field 'sessions'".to_owned()))?;
    let sessions_map = sessions_val
        .as_object()
        .ok_or_else(|| corrupt("field 'sessions' must be a JSON object".to_owned()))?;
    let mut sessions = BTreeMap::new();
    for (key, raw_entry) in sessions_map {
        let entry = entry_from_json(path, key, raw_entry)?;
        if entry.name != *key {
            return Err(corrupt(format!(
                "session key '{key}' does not match entry name '{}'",
                entry.name
            )));
        }
        sessions.insert(key.clone(), entry);
    }
    Ok(SessionRegistry {
        default_session,
        sessions,
    })
}

fn entry_from_json(path: &Path, key: &str, value: &Value) -> Result<SessionEntry, RegistryError> {
    let corrupt = |reason: &str| RegistryError::Corrupt {
        path: path.to_path_buf(),
        reason: format!("session '{key}': {reason}"),
    };
    let obj = value
        .as_object()
        .ok_or_else(|| corrupt("session entry must be a JSON object"))?;
    let name = required_string(path, key, obj, "name")?;
    validate_session_name(&name)?;
    let ws_url = required_string(path, key, obj, "ws_url")?;
    let host = required_string(path, key, obj, "host")?;
    let port = required_port(path, key, obj, "port")?;
    let pid = optional_pid(path, key, obj, "pid")?;
    let active_url = required_string(path, key, obj, "active_url")?;
    let created_at = required_string(path, key, obj, "created_at")?;
    let profile_dir = optional_string(path, obj, "profile_dir")?;
    let managed = match obj.get("managed") {
        None | Some(Value::Null) => pid.is_some(),
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return Err(corrupt("field 'managed' must be a boolean")),
    };
    let refs = parse_refs(path, key, obj.get("refs"))?;
    Ok(SessionEntry {
        name,
        ws_url,
        host,
        port,
        pid,
        active_url,
        created_at,
        profile_dir,
        managed,
        refs,
    })
}

fn required_string(
    path: &Path,
    session_key: &str,
    obj: &Map<String, Value>,
    field: &str,
) -> Result<String, RegistryError> {
    obj.get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| RegistryError::Corrupt {
            path: path.to_path_buf(),
            reason: format!("session '{session_key}': missing or non-string field '{field}'"),
        })
}

fn optional_string(
    path: &Path,
    obj: &Map<String, Value>,
    field: &str,
) -> Result<Option<String>, RegistryError> {
    match obj.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(RegistryError::Corrupt {
            path: path.to_path_buf(),
            reason: format!("field '{field}' must be a string or null"),
        }),
    }
}

fn required_port(
    path: &Path,
    session_key: &str,
    obj: &Map<String, Value>,
    field: &str,
) -> Result<u16, RegistryError> {
    let raw = obj
        .get(field)
        .and_then(Value::as_u64)
        .ok_or_else(|| RegistryError::Corrupt {
            path: path.to_path_buf(),
            reason: format!("session '{session_key}': missing or invalid integer field '{field}'"),
        })?;
    let port = u16::try_from(raw).map_err(|_| RegistryError::Corrupt {
        path: path.to_path_buf(),
        reason: format!("session '{session_key}': port {raw} out of range"),
    })?;
    if port == 0 {
        return Err(RegistryError::Corrupt {
            path: path.to_path_buf(),
            reason: format!("session '{session_key}': field 'port' must be greater than 0"),
        });
    }
    Ok(port)
}

fn optional_pid(
    path: &Path,
    session_key: &str,
    obj: &Map<String, Value>,
    field: &str,
) -> Result<Option<u32>, RegistryError> {
    match obj.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(num)) => {
            let raw = num.as_u64().ok_or_else(|| RegistryError::Corrupt {
                path: path.to_path_buf(),
                reason: format!(
                    "session '{session_key}': field '{field}' must be a non-negative integer"
                ),
            })?;
            let pid = u32::try_from(raw).map_err(|_| RegistryError::Corrupt {
                path: path.to_path_buf(),
                reason: format!("session '{session_key}': pid {raw} out of range"),
            })?;
            Ok(Some(pid))
        }
        Some(_) => Err(RegistryError::Corrupt {
            path: path.to_path_buf(),
            reason: format!("session '{session_key}': field '{field}' must be an integer or null"),
        }),
    }
}

fn parse_refs(
    path: &Path,
    session_key: &str,
    value: Option<&Value>,
) -> Result<BTreeMap<String, String>, RegistryError> {
    let Some(value) = value else {
        return Ok(BTreeMap::new());
    };
    if value.is_null() {
        return Ok(BTreeMap::new());
    }
    let map = value.as_object().ok_or_else(|| RegistryError::Corrupt {
        path: path.to_path_buf(),
        reason: format!("session '{session_key}': field 'refs' must be a JSON object"),
    })?;
    let mut refs = BTreeMap::new();
    for (k, v) in map {
        let selector = v.as_str().ok_or_else(|| RegistryError::Corrupt {
            path: path.to_path_buf(),
            reason: format!("session '{session_key}': ref '{k}' must map to a string selector"),
        })?;
        refs.insert(k.clone(), selector.to_owned());
    }
    Ok(refs)
}

#[cfg(unix)]
fn restrict_file_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let perms = fs::Permissions::from_mode(0o600);
    if let Err(error) = fs::set_permissions(path, perms) {
        tracing::debug!(path = %path.display(), %error, "could not restrict session registry mode");
    }
}

#[cfg(not(unix))]
fn restrict_file_permissions(_path: &Path) {}
