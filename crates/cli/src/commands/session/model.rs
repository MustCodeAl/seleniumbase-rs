//! Domain model and resolution logic for `sbrs session` registries.
//!
//! Pure leaf module with no dependency on filesystem I/O or JSON persistence.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

/// Session name used when `sbrs session open` is called without `--name`.
pub(crate) const DEFAULT_SESSION_NAME: &str = "default";
/// Maximum accepted length for a session name.
const MAX_SESSION_NAME_LEN: usize = 64;

/// Failure validating, resolving, reading, or writing the session registry.
#[derive(Debug)]
pub(crate) enum RegistryError {
    /// Session name is empty, too long, or contains disallowed characters.
    InvalidName { name: String, reason: &'static str },
    /// Named session does not exist in the registry.
    NotFound {
        name: String,
        available: Vec<String>,
    },
    /// Registry has no registered sessions.
    NoSessions,
    /// Multiple sessions exist and no default is selected.
    AmbiguousDefault { available: Vec<String> },
    /// Existing registry file could not be parsed as valid JSON.
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    /// Parsed JSON did not match the expected `sessions.json` schema.
    Corrupt { path: PathBuf, reason: String },
    /// Filesystem failure while reading or atomically persisting the registry.
    Io {
        action: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName { name, reason } => {
                write!(f, "invalid session name '{name}': {reason}")
            }
            Self::NotFound { name, available } => {
                if available.is_empty() {
                    write!(
                        f,
                        "session '{name}' not found (no active sessions; run `sbrs session open <url>` first)"
                    )
                } else {
                    write!(
                        f,
                        "session '{name}' not found; active sessions: {}",
                        available.join(", ")
                    )
                }
            }
            Self::NoSessions => write!(
                f,
                "no active browser sessions; run `sbrs session open <url>` first"
            ),
            Self::AmbiguousDefault { available } => write!(
                f,
                "multiple sessions exist ({}) and no default is set; pass `--name <name>`",
                available.join(", ")
            ),
            Self::Json { path, source } => write!(
                f,
                "corrupt session registry at {}: {source}",
                path.display()
            ),
            Self::Corrupt { path, reason } => write!(
                f,
                "corrupt session registry at {}: {reason}",
                path.display()
            ),
            Self::Io {
                action,
                path,
                source,
            } => write!(f, "could not {action} {}: {source}", path.display()),
        }
    }
}

impl std::error::Error for RegistryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Json { source, .. } => Some(source),
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Metadata for one registered browser session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionEntry {
    pub(crate) name: String,
    pub(crate) ws_url: String,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) pid: Option<u32>,
    pub(crate) active_url: String,
    pub(crate) created_at: String,
    pub(crate) profile_dir: Option<String>,
    pub(crate) managed: bool,
    pub(crate) refs: BTreeMap<String, String>,
}

/// Formats a DevTools HTTP endpoint URL, bracketing unbracketed IPv6 hosts.
#[must_use]
pub(crate) fn format_http_endpoint(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("http://[{host}]:{port}")
    } else {
        format!("http://{host}:{port}")
    }
}

impl SessionEntry {
    /// Base HTTP endpoint (`http://<host>:<port>`) of this session's DevTools server.
    #[must_use]
    pub(crate) fn http_url(&self) -> String {
        format_http_endpoint(&self.host, self.port)
    }

    /// Resolves a CLI selector or snapshot ref (`e1` / `@e1`) against this session's
    /// latest captured ref map.
    pub(crate) fn resolve_selector(&self, raw: &str) -> Result<String, String> {
        let trimmed = raw.trim();
        if let Some(explicit_ref) = trimmed.strip_prefix('@') {
            if let Some(mapped) = self.refs.get(explicit_ref) {
                return Ok(mapped.clone());
            }
            return Err(format!(
                "unknown snapshot ref '{trimmed}' in session '{}'; run `sbrs session snapshot` first",
                self.name
            ));
        }
        if is_snapshot_ref_id(trimmed)
            && let Some(mapped) = self.refs.get(trimmed)
        {
            return Ok(mapped.clone());
        }
        Ok(raw.to_owned())
    }
}

/// Collection of named browser sessions persisted in `sessions.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SessionRegistry {
    pub(crate) default_session: Option<String>,
    pub(crate) sessions: BTreeMap<String, SessionEntry>,
}

impl SessionRegistry {
    /// Inserts or replaces a session entry and marks it as the active default session.
    pub(crate) fn upsert(&mut self, entry: SessionEntry) -> Result<(), RegistryError> {
        validate_session_name(&entry.name)?;
        let name = entry.name.clone();
        self.sessions.insert(name.clone(), entry);
        self.default_session = Some(name);
        Ok(())
    }

    /// Removes `name` from the registry and rebalances `default_session` if needed.
    pub(crate) fn remove(&mut self, name: &str) -> Option<SessionEntry> {
        let removed = self.sessions.remove(name)?;
        if self.default_session.as_deref() == Some(name) {
            self.default_session = self.fallback_default_name();
        }
        Some(removed)
    }

    /// Removes and returns all registered sessions in sorted name order.
    pub(crate) fn clear(&mut self) -> Vec<SessionEntry> {
        self.default_session = None;
        let drained = std::mem::take(&mut self.sessions);
        drained.into_values().collect()
    }

    /// Resolves `requested` if given, otherwise selects the default session.
    pub(crate) fn resolve(&self, requested: Option<&str>) -> Result<&SessionEntry, RegistryError> {
        if let Some(name) = requested {
            return self
                .sessions
                .get(name)
                .ok_or_else(|| RegistryError::NotFound {
                    name: name.to_owned(),
                    available: self.names(),
                });
        }
        if let Some(default_name) = self.default_session.as_deref()
            && let Some(entry) = self.sessions.get(default_name)
        {
            return Ok(entry);
        }
        if let Some(entry) = self.sessions.get(DEFAULT_SESSION_NAME) {
            return Ok(entry);
        }
        if self.sessions.len() == 1
            && let Some(entry) = self.sessions.values().next()
        {
            return Ok(entry);
        }
        if self.sessions.is_empty() {
            return Err(RegistryError::NoSessions);
        }
        Err(RegistryError::AmbiguousDefault {
            available: self.names(),
        })
    }

    /// Updates the stored `active_url` of an existing session.
    pub(crate) fn update_active_url(&mut self, name: &str, active_url: String) {
        if let Some(entry) = self.sessions.get_mut(name) {
            entry.active_url = active_url;
        }
    }

    /// Updates the stored snapshot ref map and `active_url` of an existing session.
    pub(crate) fn update_snapshot_state(
        &mut self,
        name: &str,
        active_url: String,
        refs: BTreeMap<String, String>,
    ) {
        if let Some(entry) = self.sessions.get_mut(name) {
            entry.active_url = active_url;
            entry.refs = refs;
        }
    }

    /// Sorted list of registered session names.
    #[must_use]
    pub(crate) fn names(&self) -> Vec<String> {
        self.sessions.keys().cloned().collect()
    }

    fn fallback_default_name(&self) -> Option<String> {
        if self.sessions.contains_key(DEFAULT_SESSION_NAME) {
            Some(DEFAULT_SESSION_NAME.to_owned())
        } else if self.sessions.len() == 1 {
            self.sessions.keys().next().cloned()
        } else {
            None
        }
    }
}

/// Validates a session name before persisting or building profile paths.
pub(crate) fn validate_session_name(name: &str) -> Result<(), RegistryError> {
    let invalid = |reason: &'static str| RegistryError::InvalidName {
        name: name.to_owned(),
        reason,
    };
    if name.is_empty() {
        return Err(invalid("name must not be empty"));
    }
    if name.len() > MAX_SESSION_NAME_LEN {
        return Err(invalid("name must be at most 64 characters"));
    }
    if name == "." || name == ".." {
        return Err(invalid("name must not be '.' or '..'"));
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(invalid(
            "only ASCII letters, digits, '-', '_', and '.' are allowed",
        ));
    }
    Ok(())
}

fn is_snapshot_ref_id(token: &str) -> bool {
    let Some(digits) = token.strip_prefix('e') else {
        return false;
    };
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_url_brackets_ipv6_hosts_without_double_bracketing() {
        let make = |host: &str| SessionEntry {
            name: "s".to_owned(),
            ws_url: "ws://[::1]:9222/devtools/browser/1".to_owned(),
            host: host.to_owned(),
            port: 9222,
            pid: None,
            active_url: "about:blank".to_owned(),
            created_at: "2026-12-29T00:00:00Z".to_owned(),
            profile_dir: None,
            managed: false,
            refs: BTreeMap::new(),
        };

        assert_eq!(make("127.0.0.1").http_url(), "http://127.0.0.1:9222");
        assert_eq!(make("::1").http_url(), "http://[::1]:9222");
        assert_eq!(make("[::1]").http_url(), "http://[::1]:9222");
    }
}
