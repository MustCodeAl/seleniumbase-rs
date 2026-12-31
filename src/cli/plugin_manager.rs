//! User plugin lifecycle management for `sbrs plugin`: `install`, `uninstall`,
//! `enable`, `disable`, `upgrade`, `search`, `list`, and `directory`.
//!
//! Stores user-installed plugin metadata and enabled/disabled overrides inside a
//! per-user plugin directory (`SB_PLUGINS_DIR`, or the platform configuration
//! directory `sbrs/plugins`). All operations are pure Rust and tested against
//! temporary directories without touching `$HOME` or requiring network access
//! when using local plugin paths.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::common::color::{Style, TerminalCaps, palette};

/// Environment variable overriding the user plugin store directory.
pub const PLUGINS_DIR_ENV: &str = "SB_PLUGINS_DIR";

/// File name of the plugin store registry inside the plugin directory.
const REGISTRY_FILE: &str = "registry.json";

/// Subfolder inside the plugin directory holding installed plugin checkouts/copies.
const INSTALLED_SUBDIR: &str = "installed";

/// Default official community/companion plugin repository.
const OFFICIAL_PLUGINS_REPO: &str = "https://github.com/MustCodeAl/seleniumbase-rs-plugins.git";

/// Errors returned by [`crate::cli::plugin_manager`] operations.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum PluginManagerError {
    /// Invalid plugin name or path traversal attempt.
    #[error("invalid plugin name {name:?}: {reason}")]
    InvalidName {
        /// Supplied name.
        name: String,
        /// Explanation.
        reason: String,
    },
    /// Plugin source cannot be resolved or installed.
    #[error("invalid plugin source {source_str:?}: {reason}")]
    InvalidSource {
        /// Supplied source string.
        source_str: String,
        /// Explanation.
        reason: String,
    },
    /// Plugin is already installed and `--force` was not passed.
    #[error(
        "plugin `{0}` is already installed; pass --force to reinstall or use `sbrs plugin upgrade`"
    )]
    AlreadyInstalled(String),
    /// Named plugin is not installed in the user plugin directory.
    #[error("plugin `{0}` is not installed")]
    NotInstalled(String),
    /// External `git` command failed during remote install or upgrade.
    #[error("git {operation} failed: {details}")]
    GitFailed {
        /// Git subcommand/operation.
        operation: String,
        /// Combined output/message.
        details: String,
    },
    /// Registry JSON is unreadable or malformed.
    #[error("invalid plugin registry at {}: {source}", .path.display())]
    InvalidRegistry {
        /// Registry path.
        path: PathBuf,
        /// Underlying JSON error.
        #[source]
        source: serde_json::Error,
    },
    /// Filesystem I/O failure.
    #[error("I/O error at {}: {source}", .path.display())]
    Io {
        /// Failing path.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
}

/// Origin from which a user plugin was installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum PluginInstallOrigin {
    /// Installed from a local directory path.
    Local {
        /// Canonical or supplied source directory path.
        path: PathBuf,
    },
    /// Installed from a remote git URL or official catalog entry.
    Remote {
        /// Remote repository URL.
        url: String,
        /// Optional subdirectory inside a monorepo (such as `plugins/community/owasp`).
        subpath: Option<String>,
    },
}

/// Record stored in `registry.json` for a user-installed plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledPlugin {
    /// Normalized plugin name.
    pub name: String,
    /// Optional version parsed from `Cargo.toml` or `sbrs-plugin.toml`.
    pub version: String,
    /// Short summary parsed from the plugin manifest or catalog.
    pub summary: String,
    /// Whether the plugin is currently enabled for user runs.
    pub enabled: bool,
    /// Where it was installed from.
    pub origin: PluginInstallOrigin,
    /// Location of the installed files inside `<plugins_dir>/installed/<name>`.
    pub installed_path: PathBuf,
}

/// Persisted plugin store registry (`registry.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRegistry {
    /// Installed plugins keyed by normalized plugin name.
    pub plugins: BTreeMap<String, InstalledPlugin>,
    /// Explicit enabled/disabled overrides for built-in plugins (`name -> enabled`).
    #[serde(default)]
    pub builtin_overrides: BTreeMap<String, bool>,
}

/// Built-in or curated remote plugin catalog entry returned by [`search_plugins`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogPlugin {
    /// Plugin identifier.
    pub name: &'static str,
    /// Category tag.
    pub category: &'static str,
    /// Short summary.
    pub summary: &'static str,
    /// Source kind (`built-in` or `community`).
    pub kind: &'static str,
    /// Subpath inside the official plugins repository if remote.
    pub repo_subpath: Option<&'static str>,
}

const CATALOG: &[CatalogPlugin] = &[
    CatalogPlugin {
        name: "shield",
        category: "privacy",
        summary: "Strip tracking parameters, block privacy-invasive hosts, and apply Tor routing.",
        kind: "built-in",
        repo_subpath: None,
    },
    CatalogPlugin {
        name: "block-resources",
        category: "core",
        summary: "Block matching URLs or resource types before the browser fetches them.",
        kind: "built-in",
        repo_subpath: None,
    },
    CatalogPlugin {
        name: "crx",
        category: "extension",
        summary: "Load unpacked or packed browser extensions via LaunchSettings.",
        kind: "built-in",
        repo_subpath: None,
    },
    CatalogPlugin {
        name: "fetcher",
        category: "core",
        summary: "Fetch rules, response capture, and scripted HTTP tasks.",
        kind: "built-in",
        repo_subpath: None,
    },
    CatalogPlugin {
        name: "extractor",
        category: "core",
        summary: "Find and extract structured page data as JSON lines.",
        kind: "built-in",
        repo_subpath: None,
    },
    CatalogPlugin {
        name: "batcher",
        category: "environment",
        summary: "Run concurrent batches with retries and resume state.",
        kind: "built-in",
        repo_subpath: None,
    },
    CatalogPlugin {
        name: "crawler",
        category: "testing",
        summary: "Follow site links and report broken pages and console errors.",
        kind: "built-in",
        repo_subpath: None,
    },
    CatalogPlugin {
        name: "browser",
        category: "extension",
        summary: "Extension loader and persistent containerized browser profiles.",
        kind: "built-in",
        repo_subpath: None,
    },
    CatalogPlugin {
        name: "imap",
        category: "testing",
        summary: "Read verification codes or links from an IMAP mailbox.",
        kind: "built-in",
        repo_subpath: None,
    },
    CatalogPlugin {
        name: "tor",
        category: "privacy",
        summary: "Per-context Tor SOCKS routing.",
        kind: "built-in",
        repo_subpath: None,
    },
    CatalogPlugin {
        name: "antibot-detector",
        category: "community",
        summary: "Detect challenge pages and protection vendor signatures.",
        kind: "community",
        repo_subpath: Some("plugins/antibot-detector"),
    },
    CatalogPlugin {
        name: "behavior-dataset",
        category: "community",
        summary: "Record and replay interaction telemetry datasets.",
        kind: "community",
        repo_subpath: Some("plugins/behavior-dataset"),
    },
    CatalogPlugin {
        name: "cloud-logging",
        category: "community",
        summary: "Forward run logs and artifacts to cloud storage buckets.",
        kind: "community",
        repo_subpath: Some("plugins/cloud-logging"),
    },
    CatalogPlugin {
        name: "langchain",
        category: "community",
        summary: "Bridge browser extraction tasks into LangChain workflows.",
        kind: "community",
        repo_subpath: Some("plugins/langchain"),
    },
    CatalogPlugin {
        name: "ocr",
        category: "community",
        summary: "On-device OCR text recognition for page regions and captchas.",
        kind: "community",
        repo_subpath: Some("plugins/ocr"),
    },
    CatalogPlugin {
        name: "owasp",
        category: "community",
        summary: "Passive OWASP security header, cookie, TLS, and PTK audit bridge.",
        kind: "community",
        repo_subpath: Some("plugins/community/owasp"),
    },
    CatalogPlugin {
        name: "zap",
        category: "community",
        summary: "OWASP ZAP active/passive proxy and REST API integration.",
        kind: "community",
        repo_subpath: Some("plugins/community/zap"),
    },
    CatalogPlugin {
        name: "burp",
        category: "community",
        summary: "Burp Suite proxy, CA SPKI trust, and XML/HAR bridge.",
        kind: "community",
        repo_subpath: Some("plugins/community/burp"),
    },
];

/// Summary returned after installing a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOutcome {
    /// Installed plugin record.
    pub plugin: InstalledPlugin,
    /// Human-readable status text.
    pub message: String,
}

/// Summary returned after upgrading a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpgradeOutcome {
    /// Plugin name.
    pub name: String,
    /// New or refreshed version.
    pub version: String,
    /// Human-readable status detail.
    pub detail: String,
}

/// Search hit returned by [`search_plugins`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    /// Plugin name.
    pub name: String,
    /// Category or origin (`built-in`, `community`, `installed`).
    pub source_label: String,
    /// Short summary.
    pub summary: String,
    /// Whether it is currently installed locally in the plugin store.
    pub installed: bool,
}

/// Inspection of the active user plugin store directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryInfo {
    /// Root plugin directory (`<plugins_dir>`).
    pub root: PathBuf,
    /// Subdirectory storing installed plugins (`<plugins_dir>/installed`).
    pub installed_dir: PathBuf,
    /// Path to `registry.json`.
    pub registry_path: PathBuf,
    /// Whether `root` already exists on disk.
    pub exists: bool,
    /// Number of installed plugins recorded in `registry.json`.
    pub installed_count: usize,
}

/// Verification result for one installed user plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct VerifyOutcome {
    /// Plugin name.
    pub name: String,
    /// Recorded version in `registry.json`.
    pub version: String,
    /// Whether all integrity checks succeeded.
    pub ok: bool,
    /// Problems detected for this plugin (empty when `ok` is `true`).
    pub issues: Vec<String>,
}

/// Verification summary for a user plugin store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct VerifyReport {
    /// Per-plugin verification outcomes.
    pub plugins: Vec<VerifyOutcome>,
    /// Subdirectories inside `<plugins_dir>/installed/` not recorded in `registry.json`.
    pub untracked_dirs: Vec<String>,
}

impl VerifyReport {
    /// Returns `true` when every checked plugin passed and no untracked directories exist.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.plugins.iter().all(|item| item.ok) && self.untracked_dirs.is_empty()
    }
}

/// One action performed while synchronizing a user plugin store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SyncEntry {
    /// Plugin or directory name.
    pub name: String,
    /// Action label (`synced`, `reinstalled`, `registered`, `pruned`, `missing`).
    pub action: String,
    /// Human-readable description of what happened.
    pub detail: String,
}

/// Summary returned by [`sync_plugins`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SyncReport {
    /// Entries describing each synchronized plugin or store directory.
    pub entries: Vec<SyncEntry>,
}

/// Resolves the user plugin store directory using [`PLUGINS_DIR_ENV`], a caller
/// override, or the platform user config path (`~/.config/sbrs/plugins` /
/// `%APPDATA%\sbrs\plugins`).
#[must_use]
pub fn resolve_plugins_dir(custom: Option<&Path>) -> PathBuf {
    if let Some(dir) = custom {
        return dir.to_path_buf();
    }
    if let Some(env_dir) = std::env::var_os(PLUGINS_DIR_ENV).filter(|v| !v.is_empty()) {
        return PathBuf::from(env_dir);
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg).join("sbrs").join("plugins");
    }
    if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
        return PathBuf::from(appdata).join("sbrs").join("plugins");
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        #[cfg(target_os = "macos")]
        {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("sbrs")
                .join("plugins");
        }
        #[cfg(not(target_os = "macos"))]
        {
            return PathBuf::from(home)
                .join(".config")
                .join("sbrs")
                .join("plugins");
        }
    }
    PathBuf::from(".sbrs").join("plugins")
}

/// Validates and normalizes a plugin name.
///
/// # Errors
///
/// Returns [`PluginManagerError::InvalidName`] when empty or unsafe.
pub fn validate_name(raw: &str) -> Result<String, PluginManagerError> {
    let clean = raw.trim().to_ascii_lowercase().replace(' ', "-");
    if clean.is_empty() {
        return Err(PluginManagerError::InvalidName {
            name: raw.to_owned(),
            reason: "plugin name cannot be empty".to_owned(),
        });
    }
    if clean.contains("..")
        || clean.contains('/')
        || clean.contains('\\')
        || clean.starts_with('.')
        || clean.starts_with('-')
    {
        return Err(PluginManagerError::InvalidName {
            name: raw.to_owned(),
            reason: "must not contain path separators, '..', or start with '.' or '-'".to_owned(),
        });
    }
    Ok(clean)
}

/// Loads `registry.json` from `store_dir`, returning an empty registry if none exists yet.
///
/// # Errors
///
/// Returns [`PluginManagerError::InvalidRegistry`] if the file is corrupted or
/// [`PluginManagerError::Io`] on read failure.
pub fn load_registry(store_dir: &Path) -> Result<PluginRegistry, PluginManagerError> {
    let path = store_dir.join(REGISTRY_FILE);
    if !path.is_file() {
        return Ok(PluginRegistry::default());
    }
    let text = fs::read_to_string(&path).map_err(|source| PluginManagerError::Io {
        path: path.clone(),
        source,
    })?;
    serde_json::from_str(&text)
        .map_err(|source| PluginManagerError::InvalidRegistry { path, source })
}

fn save_registry(store_dir: &Path, registry: &PluginRegistry) -> Result<(), PluginManagerError> {
    fs::create_dir_all(store_dir).map_err(|source| PluginManagerError::Io {
        path: store_dir.to_path_buf(),
        source,
    })?;
    let path = store_dir.join(REGISTRY_FILE);
    let json = serde_json::to_string_pretty(registry).map_err(|source| {
        PluginManagerError::InvalidRegistry {
            path: path.clone(),
            source,
        }
    })?;
    fs::write(&path, format!("{json}\n")).map_err(|source| PluginManagerError::Io { path, source })
}

/// Whether [`directory_info`] creates missing plugin store directories and registry files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DirectoryPolicy {
    /// Inspect only without modifying the filesystem.
    #[default]
    InspectOnly,
    /// Create `installed/` and `registry.json` if missing.
    CreateIfMissing,
}

impl DirectoryPolicy {
    /// Converts a boolean `--ensure` flag into a [`DirectoryPolicy`].
    #[must_use]
    pub const fn from_ensure(ensure: bool) -> Self {
        if ensure {
            Self::CreateIfMissing
        } else {
            Self::InspectOnly
        }
    }

    /// Returns `true` when missing directories should be created.
    #[must_use]
    pub const fn should_create(self) -> bool {
        matches!(self, Self::CreateIfMissing)
    }
}

/// Overwrite behavior when installing a plugin that already exists in the store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InstallPolicy {
    /// Fail with [`PluginManagerError::AlreadyInstalled`] if the name already exists.
    #[default]
    FailIfExists,
    /// Replace any previously installed plugin with the same name.
    Overwrite,
}

impl InstallPolicy {
    /// Converts a boolean `--force` flag into an [`InstallPolicy`].
    #[must_use]
    pub const fn from_force(force: bool) -> Self {
        if force {
            Self::Overwrite
        } else {
            Self::FailIfExists
        }
    }

    /// Returns `true` when overwriting an existing installation is permitted.
    #[must_use]
    pub const fn allows_overwrite(self) -> bool {
        matches!(self, Self::Overwrite)
    }
}

/// Activation state for a managed or built-in catalog plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PluginState {
    /// Plugin is enabled.
    Enabled,
    /// Plugin is disabled.
    Disabled,
}

impl PluginState {
    /// Converts a boolean enabled flag into a [`PluginState`].
    #[must_use]
    pub const fn from_enabled(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }

    /// Returns `true` when enabled.
    #[must_use]
    pub const fn is_enabled(self) -> bool {
        matches!(self, Self::Enabled)
    }
}

/// Inspects `store_dir` and optionally initializes `installed/` and `registry.json`.
///
/// # Errors
///
/// Returns [`PluginManagerError::Io`] or [`PluginManagerError::InvalidRegistry`].
pub fn directory_info(
    store_dir: &Path,
    policy: DirectoryPolicy,
) -> Result<DirectoryInfo, PluginManagerError> {
    let installed_dir = store_dir.join(INSTALLED_SUBDIR);
    let registry_path = store_dir.join(REGISTRY_FILE);
    if policy.should_create() {
        fs::create_dir_all(&installed_dir).map_err(|source| PluginManagerError::Io {
            path: installed_dir.clone(),
            source,
        })?;
        if !registry_path.is_file() {
            save_registry(store_dir, &PluginRegistry::default())?;
        }
    }
    let registry = load_registry(store_dir)?;
    Ok(DirectoryInfo {
        root: store_dir.to_path_buf(),
        installed_dir,
        registry_path,
        exists: store_dir.is_dir(),
        installed_count: registry.plugins.len(),
    })
}

/// Installs a plugin from a local directory, git/HTTPS URL, `owner/repo` shorthand,
/// or official community catalog name into `store_dir`.
///
/// # Errors
///
/// Returns [`PluginManagerError`] if the source is missing, the name is invalid,
/// the plugin is already installed under [`InstallPolicy::FailIfExists`], or `git` fails.
pub fn install_plugin(
    store_dir: &Path,
    source: &str,
    name_override: Option<&str>,
    policy: InstallPolicy,
) -> Result<InstallOutcome, PluginManagerError> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err(PluginManagerError::InvalidSource {
            source_str: source.to_owned(),
            reason: "source cannot be empty".to_owned(),
        });
    }

    let mut registry = load_registry(store_dir)?;

    if let Some(local_path) = resolve_local_source(trimmed) {
        if !local_path.is_dir() {
            return Err(PluginManagerError::InvalidSource {
                source_str: source.to_owned(),
                reason: format!("local path `{}` is not a directory", local_path.display()),
            });
        }
        let manifest = read_plugin_manifest(&local_path);
        let raw_name = name_override
            .map(str::to_owned)
            .or(manifest.name)
            .or_else(|| {
                local_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(str::to_owned)
            })
            .ok_or_else(|| PluginManagerError::InvalidSource {
                source_str: source.to_owned(),
                reason: "could not determine plugin name from local path".to_owned(),
            })?;
        let name = validate_name(&raw_name)?;
        if registry.plugins.contains_key(&name) && !policy.allows_overwrite() {
            return Err(PluginManagerError::AlreadyInstalled(name));
        }

        let dest = store_dir.join(INSTALLED_SUBDIR).join(&name);
        if dest.exists() {
            fs::remove_dir_all(&dest).map_err(|e| PluginManagerError::Io {
                path: dest.clone(),
                source: e,
            })?;
        }
        copy_plugin_dir(&local_path, &dest)?;

        let canonical_src = local_path.canonicalize().unwrap_or(local_path);
        let version = manifest.version.unwrap_or_else(|| "0.1.0".to_owned());
        let summary = manifest
            .summary
            .unwrap_or_else(|| format!("Local plugin installed from {}", canonical_src.display()));
        let message = format!(
            "Installed local plugin `{name}` ({version}) from {} into {}",
            canonical_src.display(),
            dest.display()
        );
        let record = InstalledPlugin {
            name: name.clone(),
            version,
            summary,
            enabled: true,
            origin: PluginInstallOrigin::Local {
                path: canonical_src,
            },
            installed_path: dest,
        };
        registry.plugins.insert(name, record.clone());
        save_registry(store_dir, &registry)?;
        return Ok(InstallOutcome {
            message,
            plugin: record,
        });
    }

    let (remote_url, subpath, default_name) = resolve_remote_source(trimmed)?;
    let raw_name = name_override.unwrap_or(&default_name);
    let name = validate_name(raw_name)?;
    if registry.plugins.contains_key(&name) && !policy.allows_overwrite() {
        return Err(PluginManagerError::AlreadyInstalled(name));
    }

    let dest = store_dir.join(INSTALLED_SUBDIR).join(&name);
    if dest.exists() {
        fs::remove_dir_all(&dest).map_err(|e| PluginManagerError::Io {
            path: dest.clone(),
            source: e,
        })?;
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| PluginManagerError::Io {
            path: parent.to_path_buf(),
            source: e,
        })?;
    }

    git_clone(&remote_url, &dest)?;
    let manifest_dir = match &subpath {
        Some(sub) if dest.join(sub).is_dir() => std::borrow::Cow::Owned(dest.join(sub)),
        _ => std::borrow::Cow::Borrowed(dest.as_path()),
    };
    let manifest = read_plugin_manifest(&manifest_dir);
    let catalog_summary = CATALOG
        .iter()
        .find(|entry| entry.name == name)
        .map(|entry| entry.summary.to_owned());

    let version = manifest.version.unwrap_or_else(|| "git".to_owned());
    let summary = manifest
        .summary
        .or(catalog_summary)
        .unwrap_or_else(|| format!("Remote plugin from {remote_url}"));
    let message = format!(
        "Installed remote plugin `{name}` ({version}) from {remote_url} into {}",
        dest.display()
    );
    let record = InstalledPlugin {
        name: name.clone(),
        version,
        summary,
        enabled: true,
        origin: PluginInstallOrigin::Remote {
            url: remote_url,
            subpath,
        },
        installed_path: dest,
    };
    registry.plugins.insert(name, record.clone());
    save_registry(store_dir, &registry)?;

    Ok(InstallOutcome {
        message,
        plugin: record,
    })
}

/// Uninstalls an installed user plugin from `store_dir`.
///
/// # Errors
///
/// Returns [`PluginManagerError::NotInstalled`] when absent or [`PluginManagerError::Io`] on removal failure.
pub fn uninstall_plugin(store_dir: &Path, raw_name: &str) -> Result<PathBuf, PluginManagerError> {
    let name = validate_name(raw_name)?;
    let mut registry = load_registry(store_dir)?;
    let Some(removed) = registry.plugins.remove(&name) else {
        return Err(PluginManagerError::NotInstalled(name));
    };
    if removed.installed_path.exists() {
        fs::remove_dir_all(&removed.installed_path).map_err(|source| PluginManagerError::Io {
            path: removed.installed_path.clone(),
            source,
        })?;
    }
    save_registry(store_dir, &registry)?;
    Ok(removed.installed_path)
}

/// Enables or disables a user-installed plugin (or sets an override for a built-in catalog plugin).
///
/// # Errors
///
/// Returns [`PluginManagerError::NotInstalled`] if the name is neither installed nor in `CATALOG`.
pub fn set_plugin_enabled(
    store_dir: &Path,
    raw_name: &str,
    state: PluginState,
) -> Result<String, PluginManagerError> {
    let enabled = state.is_enabled();
    let name = validate_name(raw_name)?;
    let mut registry = load_registry(store_dir)?;
    if let Some(entry) = registry.plugins.get_mut(&name) {
        entry.enabled = enabled;
        save_registry(store_dir, &registry)?;
        return Ok(format!(
            "Plugin `{name}` {}.",
            if enabled { "enabled" } else { "disabled" }
        ));
    }
    if CATALOG.iter().any(|item| item.name == name) {
        registry.builtin_overrides.insert(name.clone(), enabled);
        save_registry(store_dir, &registry)?;
        return Ok(format!(
            "Recorded default override for built-in plugin `{name}`: {}.",
            if enabled { "enabled" } else { "disabled" }
        ));
    }
    Err(PluginManagerError::NotInstalled(name))
}

/// Upgrades one named installed plugin or all installed plugins.
///
/// # Errors
///
/// Returns [`PluginManagerError`] if the named plugin is missing or upgrade fails.
pub fn upgrade_plugins(
    store_dir: &Path,
    target_name: Option<&str>,
) -> Result<Vec<UpgradeOutcome>, PluginManagerError> {
    let mut registry = load_registry(store_dir)?;
    let names: Vec<String> = match target_name {
        Some(raw) => {
            let name = validate_name(raw)?;
            if !registry.plugins.contains_key(&name) {
                return Err(PluginManagerError::NotInstalled(name));
            }
            vec![name]
        }
        None => registry.plugins.keys().cloned().collect(),
    };

    let mut outcomes = Vec::new();
    for name in names {
        let Some(entry) = registry.plugins.get_mut(&name) else {
            continue;
        };
        match &entry.origin {
            PluginInstallOrigin::Local { path } => {
                if !path.is_dir() {
                    return Err(PluginManagerError::InvalidSource {
                        source_str: path.display().to_string(),
                        reason: "original local source directory no longer exists".to_owned(),
                    });
                }
                if entry.installed_path.exists() {
                    fs::remove_dir_all(&entry.installed_path).map_err(|source| {
                        PluginManagerError::Io {
                            path: entry.installed_path.clone(),
                            source,
                        }
                    })?;
                }
                copy_plugin_dir(path, &entry.installed_path)?;
                let manifest = read_plugin_manifest(path);
                if let Some(new_version) = manifest.version {
                    entry.version = new_version;
                }
                let version = entry.version.clone();
                if let Some(summary) = manifest.summary {
                    entry.summary = summary;
                }
                let detail = format!("re-synced from local source {}", path.display());
                outcomes.push(UpgradeOutcome {
                    name,
                    version,
                    detail,
                });
            }
            PluginInstallOrigin::Remote { url, subpath } => {
                if entry.installed_path.join(".git").exists() {
                    git_pull(&entry.installed_path)?;
                } else {
                    if entry.installed_path.exists() {
                        fs::remove_dir_all(&entry.installed_path).map_err(|source| {
                            PluginManagerError::Io {
                                path: entry.installed_path.clone(),
                                source,
                            }
                        })?;
                    }
                    git_clone(url, &entry.installed_path)?;
                }
                let manifest_dir = match subpath {
                    Some(sub) if entry.installed_path.join(sub).is_dir() => {
                        std::borrow::Cow::Owned(entry.installed_path.join(sub))
                    }
                    _ => std::borrow::Cow::Borrowed(entry.installed_path.as_path()),
                };
                let manifest = read_plugin_manifest(&manifest_dir);
                if let Some(new_version) = manifest.version {
                    entry.version = new_version;
                }
                let version = entry.version.clone();
                let detail = format!("updated from {url}");
                outcomes.push(UpgradeOutcome {
                    name,
                    version,
                    detail,
                });
            }
        }
    }
    save_registry(store_dir, &registry)?;
    Ok(outcomes)
}

/// Searches built-in plugins, community catalog entries, and installed user plugins.
///
/// # Errors
///
/// Returns [`PluginManagerError`] if reading the local registry fails.
pub fn search_plugins(
    store_dir: &Path,
    query: Option<&str>,
) -> Result<Vec<SearchHit>, PluginManagerError> {
    let registry = load_registry(store_dir)?;
    let needle = query.unwrap_or("").trim().to_ascii_lowercase();
    let mut hits = Vec::new();

    for entry in CATALOG {
        let installed = registry.plugins.contains_key(entry.name);
        let matches = needle.is_empty()
            || entry.name.to_ascii_lowercase().contains(&needle)
            || entry.category.to_ascii_lowercase().contains(&needle)
            || entry.summary.to_ascii_lowercase().contains(&needle);
        if matches {
            hits.push(SearchHit {
                name: entry.name.to_owned(),
                source_label: format!("{} ({})", entry.kind, entry.category),
                summary: entry.summary.to_owned(),
                installed,
            });
        }
    }

    for (name, installed) in &registry.plugins {
        if CATALOG.iter().any(|c| c.name == name) {
            continue;
        }
        let matches = needle.is_empty()
            || name.to_ascii_lowercase().contains(&needle)
            || installed.summary.to_ascii_lowercase().contains(&needle);
        if matches {
            hits.push(SearchHit {
                name: name.clone(),
                source_label: "installed".to_owned(),
                summary: installed.summary.clone(),
                installed: true,
            });
        }
    }

    Ok(hits)
}

/// Formats installed user plugins for appending to `sbrs plugin list` output.
///
/// Returns `Ok(None)` when no user plugins are installed so the default output of
/// `sbrs plugin list` remains clean when the user store is empty.
///
/// # Errors
///
/// Returns [`PluginManagerError`] if the registry cannot be loaded.
pub fn format_installed_section(store_dir: &Path) -> Result<Option<String>, PluginManagerError> {
    format_installed_section_for(store_dir, TerminalCaps::PLAIN)
}

/// Formats installed user plugins adapted to `caps`.
///
/// # Errors
///
/// Returns [`PluginManagerError`] if the registry cannot be loaded.
pub fn format_installed_section_for(
    store_dir: &Path,
    caps: TerminalCaps,
) -> Result<Option<String>, PluginManagerError> {
    let registry = load_registry(store_dir)?;
    if registry.plugins.is_empty() {
        return Ok(None);
    }
    let header = Style::keyword().paint_for(
        format!("\nInstalled plugins ({}):", store_dir.display()),
        caps,
    );
    let mut out = format!("{header}\n");
    let name_width = registry
        .plugins
        .keys()
        .map(String::len)
        .max()
        .unwrap_or(4)
        .max(4);
    for plugin in registry.plugins.values() {
        let state = if plugin.enabled { "yes" } else { "no" };
        let origin_label = match &plugin.origin {
            PluginInstallOrigin::Local { .. } => "local",
            PluginInstallOrigin::Remote { .. } => "remote",
        };
        let name_cell = Style::singleton().paint_for(format!("{:<name_width$}", plugin.name), caps);
        let ver_cell = palette::DIM.paint_for(format!("{:<8}", plugin.version), caps);
        let state_cell = if plugin.enabled {
            palette::SUCCESS.paint_for(format!("{state:<7}"), caps)
        } else {
            palette::DIM.paint_for(format!("{state:<7}"), caps)
        };
        let origin_styled = Style::inferred().paint_for(origin_label, caps);
        out.push_str(&format!(
            "  {name_cell}  {ver_cell}  {state_cell}  {} ({origin_styled})\n",
            plugin.summary
        ));
    }
    Ok(Some(out))
}

/// Validates a local plugin crate or directory for `sbrs-dev plugin check`.
///
/// # Errors
///
/// Returns [`PluginManagerError::InvalidSource`] when required files are missing.
pub fn check_plugin_project(dir: &Path) -> Result<String, PluginManagerError> {
    if !dir.is_dir() {
        return Err(PluginManagerError::InvalidSource {
            source_str: dir.display().to_string(),
            reason: "directory does not exist".to_owned(),
        });
    }
    let cargo_toml = dir.join("Cargo.toml");
    let lib_rs = dir.join("src").join("lib.rs");
    if !cargo_toml.is_file() {
        return Err(PluginManagerError::InvalidSource {
            source_str: dir.display().to_string(),
            reason: "missing Cargo.toml".to_owned(),
        });
    }
    if !lib_rs.is_file() {
        return Err(PluginManagerError::InvalidSource {
            source_str: dir.display().to_string(),
            reason: "missing src/lib.rs".to_owned(),
        });
    }
    let manifest = read_plugin_manifest(dir);
    let name = manifest.name.unwrap_or_else(|| {
        dir.file_name()
            .and_then(OsStr::to_str)
            .unwrap_or("plugin")
            .to_owned()
    });
    let version = manifest.version.unwrap_or_else(|| "0.1.0".to_owned());
    Ok(format!(
        "ok: plugin crate `{name}` v{version} at {} (Cargo.toml and src/lib.rs present)",
        dir.display()
    ))
}

/// Verifies integrity of one named installed plugin or the full user plugin store.
///
/// Checks that each installed plugin directory, `Cargo.toml`, and `src/lib.rs` exist,
/// reports manifest version drift, verifies local source availability, and lists any
/// untracked folders inside `<store_dir>/installed/` when `target_name` is `None`.
///
/// # Errors
///
/// Returns [`PluginManagerError::NotInstalled`] when `target_name` is given and absent
/// from `registry.json`, or [`PluginManagerError::Io`] / [`PluginManagerError::InvalidRegistry`].
pub fn verify_plugins(
    store_dir: &Path,
    target_name: Option<&str>,
) -> Result<VerifyReport, PluginManagerError> {
    let registry = load_registry(store_dir)?;
    let names: Vec<String> = match target_name {
        Some(raw) => {
            let name = validate_name(raw)?;
            if !registry.plugins.contains_key(&name) {
                return Err(PluginManagerError::NotInstalled(name));
            }
            vec![name]
        }
        None => registry.plugins.keys().cloned().collect(),
    };

    let mut plugins = Vec::with_capacity(names.len());
    for name in names {
        let Some(record) = registry.plugins.get(&name) else {
            continue;
        };
        let mut issues = Vec::new();
        let manifest_root = manifest_root_for(record);
        if !record.installed_path.is_dir() {
            issues.push(format!(
                "installed directory missing at {}",
                record.installed_path.display()
            ));
        } else {
            if !manifest_root.join("Cargo.toml").is_file() {
                issues.push(format!(
                    "missing Cargo.toml under {}",
                    manifest_root.display()
                ));
            } else {
                let manifest = read_plugin_manifest(&manifest_root);
                if let Some(found_ver) = manifest.version
                    && found_ver != record.version
                {
                    issues.push(format!(
                        "manifest version `{found_ver}` differs from registry version `{}`",
                        record.version
                    ));
                }
            }
            if !manifest_root.join("src").join("lib.rs").is_file() {
                issues.push(format!(
                    "missing src/lib.rs under {}",
                    manifest_root.display()
                ));
            }
        }
        match &record.origin {
            PluginInstallOrigin::Local { path } if !path.is_dir() => {
                issues.push(format!(
                    "local origin directory no longer exists: {}",
                    path.display()
                ));
            }
            PluginInstallOrigin::Remote { url, .. } if url.trim().is_empty() => {
                issues.push("remote origin URL is empty".to_owned());
            }
            _ => {}
        }
        plugins.push(VerifyOutcome {
            name: record.name.clone(),
            version: record.version.clone(),
            ok: issues.is_empty(),
            issues,
        });
    }

    let mut untracked_dirs = Vec::new();
    if target_name.is_none() {
        let installed_root = store_dir.join(INSTALLED_SUBDIR);
        if installed_root.is_dir() {
            let entries =
                fs::read_dir(&installed_root).map_err(|source| PluginManagerError::Io {
                    path: installed_root.clone(),
                    source,
                })?;
            for entry in entries {
                let entry = entry.map_err(|source| PluginManagerError::Io {
                    path: installed_root.clone(),
                    source,
                })?;
                if entry.path().is_dir()
                    && let Some(dir_name) = entry.file_name().to_str()
                    && !registry.plugins.contains_key(dir_name)
                {
                    untracked_dirs.push(dir_name.to_owned());
                }
            }
            untracked_dirs.sort();
        }
    }

    Ok(VerifyReport {
        plugins,
        untracked_dirs,
    })
}

/// Reconciles `registry.json` with `<store_dir>/installed/` and refreshes installed plugins
/// from their local or remote origins.
///
/// When `prune` is `true`, entries whose installed copy and origin are both missing are removed
/// from `registry.json`, and untracked directories under `<store_dir>/installed/` are deleted.
/// When `prune` is `false`, untracked directories containing `Cargo.toml` and `src/lib.rs` are
/// registered in `registry.json`.
///
/// # Errors
///
/// Returns [`PluginManagerError`] if `target_name` is unknown, registry I/O fails, or git
/// synchronization fails.
pub fn sync_plugins(
    store_dir: &Path,
    target_name: Option<&str>,
    prune: bool,
) -> Result<SyncReport, PluginManagerError> {
    let mut registry = load_registry(store_dir)?;
    let names: Vec<String> = match target_name {
        Some(raw) => {
            let name = validate_name(raw)?;
            if !registry.plugins.contains_key(&name) {
                return Err(PluginManagerError::NotInstalled(name));
            }
            vec![name]
        }
        None => registry.plugins.keys().cloned().collect(),
    };

    let mut entries = Vec::new();
    let mut changed = false;

    for name in names {
        let Some(existing) = registry.plugins.get(&name).cloned() else {
            continue;
        };
        let action_entry = sync_single_plugin(&mut registry, &existing, prune)?;
        if action_entry.action != "missing" {
            changed = true;
        }
        entries.push(action_entry);
    }

    if target_name.is_none() {
        let installed_root = store_dir.join(INSTALLED_SUBDIR);
        if installed_root.is_dir() {
            let mut dir_entries: Vec<(String, PathBuf)> = Vec::new();
            for entry in fs::read_dir(&installed_root).map_err(|source| PluginManagerError::Io {
                path: installed_root.clone(),
                source,
            })? {
                let entry = entry.map_err(|source| PluginManagerError::Io {
                    path: installed_root.clone(),
                    source,
                })?;
                let path = entry.path();
                if path.is_dir()
                    && let Some(dir_name) = entry.file_name().to_str()
                    && !registry.plugins.contains_key(dir_name)
                {
                    dir_entries.push((dir_name.to_owned(), path));
                }
            }
            dir_entries.sort_by(|a, b| a.0.cmp(&b.0));

            for (dir_name, path) in dir_entries {
                if prune {
                    fs::remove_dir_all(&path).map_err(|source| PluginManagerError::Io {
                        path: path.clone(),
                        source,
                    })?;
                    entries.push(SyncEntry {
                        name: dir_name,
                        action: "pruned".to_owned(),
                        detail: format!("removed untracked directory {}", path.display()),
                    });
                } else if path.join("Cargo.toml").is_file()
                    && path.join("src").join("lib.rs").is_file()
                {
                    let name = validate_name(&dir_name)?;
                    let manifest = read_plugin_manifest(&path);
                    let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
                    let record = InstalledPlugin {
                        name: name.clone(),
                        version: manifest.version.unwrap_or_else(|| "0.1.0".to_owned()),
                        summary: manifest.summary.unwrap_or_else(|| {
                            format!("Discovered plugin in {}", canonical.display())
                        }),
                        enabled: true,
                        origin: PluginInstallOrigin::Local { path: canonical },
                        installed_path: path.clone(),
                    };
                    registry.plugins.insert(name.clone(), record);
                    changed = true;
                    entries.push(SyncEntry {
                        name,
                        action: "registered".to_owned(),
                        detail: format!("added untracked plugin at {} to registry", path.display()),
                    });
                }
            }
        }
    }

    if changed {
        save_registry(store_dir, &registry)?;
    }

    Ok(SyncReport { entries })
}

fn manifest_root_for(record: &InstalledPlugin) -> PathBuf {
    match &record.origin {
        PluginInstallOrigin::Remote {
            subpath: Some(sub), ..
        } if record.installed_path.join(sub).is_dir() => record.installed_path.join(sub),
        _ => record.installed_path.clone(),
    }
}

fn sync_single_plugin(
    registry: &mut PluginRegistry,
    existing: &InstalledPlugin,
    prune: bool,
) -> Result<SyncEntry, PluginManagerError> {
    let was_missing = !existing.installed_path.is_dir();
    match &existing.origin {
        PluginInstallOrigin::Local { path } => {
            if path.is_dir() {
                if existing.installed_path.exists() {
                    fs::remove_dir_all(&existing.installed_path).map_err(|source| {
                        PluginManagerError::Io {
                            path: existing.installed_path.clone(),
                            source,
                        }
                    })?;
                }
                copy_plugin_dir(path, &existing.installed_path)?;
                let manifest = read_plugin_manifest(path);
                let version = manifest.version.unwrap_or_else(|| existing.version.clone());
                if let Some(entry) = registry.plugins.get_mut(&existing.name) {
                    entry.version = version.clone();
                    if let Some(summary) = manifest.summary {
                        entry.summary = summary;
                    }
                }
                let action = if was_missing { "reinstalled" } else { "synced" };
                Ok(SyncEntry {
                    name: existing.name.clone(),
                    action: action.to_owned(),
                    detail: format!("v{version} from local source {}", path.display()),
                })
            } else if was_missing && prune {
                registry.plugins.remove(&existing.name);
                Ok(SyncEntry {
                    name: existing.name.clone(),
                    action: "pruned".to_owned(),
                    detail: "removed registry entry whose copy and local origin are missing"
                        .to_owned(),
                })
            } else {
                Ok(SyncEntry {
                    name: existing.name.clone(),
                    action: "missing".to_owned(),
                    detail: format!(
                        "local origin {} does not exist (pass --prune to remove broken entries)",
                        path.display()
                    ),
                })
            }
        }
        PluginInstallOrigin::Remote { url, subpath } => {
            if existing.installed_path.join(".git").exists() {
                git_pull(&existing.installed_path)?;
            } else {
                if existing.installed_path.exists() {
                    fs::remove_dir_all(&existing.installed_path).map_err(|source| {
                        PluginManagerError::Io {
                            path: existing.installed_path.clone(),
                            source,
                        }
                    })?;
                }
                if let Some(parent) = existing.installed_path.parent() {
                    fs::create_dir_all(parent).map_err(|source| PluginManagerError::Io {
                        path: parent.to_path_buf(),
                        source,
                    })?;
                }
                git_clone(url, &existing.installed_path)?;
            }
            let manifest_dir = match subpath {
                Some(sub) if existing.installed_path.join(sub).is_dir() => {
                    existing.installed_path.join(sub)
                }
                _ => existing.installed_path.clone(),
            };
            let manifest = read_plugin_manifest(&manifest_dir);
            let version = manifest.version.unwrap_or_else(|| existing.version.clone());
            if let Some(entry) = registry.plugins.get_mut(&existing.name) {
                entry.version = version.clone();
                if let Some(summary) = manifest.summary {
                    entry.summary = summary;
                }
            }
            let action = if was_missing { "reinstalled" } else { "synced" };
            Ok(SyncEntry {
                name: existing.name.clone(),
                action: action.to_owned(),
                detail: format!("v{version} from {url}"),
            })
        }
    }
}

fn resolve_local_source(raw: &str) -> Option<PathBuf> {
    if let Some(stripped) = raw.strip_prefix("file://") {
        return Some(PathBuf::from(stripped));
    }
    let candidate = Path::new(raw);
    if raw.starts_with('.') || raw.starts_with('/') || raw.contains('\\') || candidate.exists() {
        return Some(candidate.to_path_buf());
    }
    None
}

fn resolve_remote_source(
    raw: &str,
) -> Result<(String, Option<String>, String), PluginManagerError> {
    if let Some(entry) = CATALOG.iter().find(|item| item.name == raw) {
        if let Some(sub) = entry.repo_subpath {
            return Ok((
                OFFICIAL_PLUGINS_REPO.to_owned(),
                Some(sub.to_owned()),
                entry.name.to_owned(),
            ));
        }
        return Err(PluginManagerError::InvalidSource {
            source_str: raw.to_owned(),
            reason: format!(
                "`{raw}` is already a built-in plugin; turn it on with `--plugin {raw}`"
            ),
        });
    }
    if raw.starts_with("https://")
        || raw.starts_with("http://")
        || raw.starts_with("ssh://")
        || raw.starts_with("git@")
    {
        let last = raw
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("plugin")
            .trim_end_matches(".git");
        return Ok((raw.to_owned(), None, last.to_owned()));
    }
    if let Some((owner, repo)) = raw.split_once('/')
        && !owner.is_empty()
        && !repo.is_empty()
        && !repo.contains('/')
    {
        let clean_repo = repo.trim_end_matches(".git");
        return Ok((
            format!("https://github.com/{owner}/{clean_repo}.git"),
            None,
            clean_repo.to_owned(),
        ));
    }
    Err(PluginManagerError::InvalidSource {
        source_str: raw.to_owned(),
        reason:
            "expected an existing local folder, a git URL, owner/repo, or community plugin name"
                .to_owned(),
    })
}

#[derive(Default)]
struct ManifestInfo {
    name: Option<String>,
    version: Option<String>,
    summary: Option<String>,
}

fn read_plugin_manifest(dir: &Path) -> ManifestInfo {
    let cargo_path = dir.join("Cargo.toml");
    let Ok(text) = fs::read_to_string(cargo_path) else {
        return ManifestInfo::default();
    };
    let mut in_package = false;
    let mut info = ManifestInfo::default();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("name")
            && let Some(v) = quoted_value(rest)
        {
            info.name = Some(v);
        } else if let Some(rest) = trimmed.strip_prefix("version")
            && let Some(v) = quoted_value(rest)
        {
            info.version = Some(v);
        } else if let Some(rest) = trimmed.strip_prefix("description")
            && let Some(v) = quoted_value(rest)
        {
            info.summary = Some(v);
        }
    }
    info
}

fn quoted_value(after_key: &str) -> Option<String> {
    let rest = after_key.trim_start().strip_prefix('=')?.trim();
    let val = rest.strip_prefix('"')?.split('"').next()?;
    if val.is_empty() {
        None
    } else {
        Some(val.to_owned())
    }
}

fn copy_plugin_dir(src: &Path, dst: &Path) -> Result<(), PluginManagerError> {
    fs::create_dir_all(dst).map_err(|source| PluginManagerError::Io {
        path: dst.to_path_buf(),
        source,
    })?;
    let entries = fs::read_dir(src).map_err(|source| PluginManagerError::Io {
        path: src.to_path_buf(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| PluginManagerError::Io {
            path: src.to_path_buf(),
            source,
        })?;
        let name = entry.file_name();
        if name == "target" || name == ".git" {
            continue;
        }
        let from = entry.path();
        let to = dst.join(name);
        if from.is_dir() {
            copy_plugin_dir(&from, &to)?;
        } else {
            fs::copy(&from, &to).map_err(|source| PluginManagerError::Io { path: to, source })?;
        }
    }
    Ok(())
}

fn git_clone(url: &str, dest: &Path) -> Result<(), PluginManagerError> {
    let output = Command::new("git")
        .arg("clone")
        .arg("--depth")
        .arg("1")
        .arg(url)
        .arg(dest)
        .output()
        .map_err(|source| PluginManagerError::Io {
            path: dest.to_path_buf(),
            source,
        })?;
    if !output.status.success() {
        return Err(PluginManagerError::GitFailed {
            operation: "clone".to_owned(),
            details: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    Ok(())
}

fn git_pull(dest: &Path) -> Result<(), PluginManagerError> {
    let output = Command::new("git")
        .current_dir(dest)
        .args(["pull", "--ff-only"])
        .output()
        .map_err(|source| PluginManagerError::Io {
            path: dest.to_path_buf(),
            source,
        })?;
    if !output.status.success() {
        return Err(PluginManagerError::GitFailed {
            operation: "pull".to_owned(),
            details: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_sample_local_plugin(dir: &Path, name: &str, version: &str) {
        fs::create_dir_all(dir.join("src")).expect("create directory");
        fs::write(
            dir.join("Cargo.toml"),
            format!(
                "[package]\nname = \"{name}\"\nversion = \"{version}\"\ndescription = \"Sample local plugin\"\n"
            ),
        )
        .expect("write test file");
        fs::write(
            dir.join("src/lib.rs"),
            "pub fn ping() -> &'static str { \"ok\" }\n",
        )
        .expect("write test file");
    }

    #[test]
    fn install_disable_enable_upgrade_and_uninstall_local_plugin() {
        let store = tempfile::tempdir().expect("create temp directory");
        let src_dir = tempfile::tempdir().expect("create temp directory");
        let plugin_src = src_dir.path().join("demo-plug");
        create_sample_local_plugin(&plugin_src, "demo-plug", "0.1.0");

        let info_before = directory_info(store.path(), DirectoryPolicy::CreateIfMissing)
            .expect("directory info should succeed");
        assert!(info_before.exists);
        assert_eq!(info_before.installed_count, 0);

        let installed = install_plugin(
            store.path(),
            &plugin_src.display().to_string(),
            None,
            InstallPolicy::FailIfExists,
        )
        .expect("install plugin should succeed");
        assert_eq!(installed.plugin.name, "demo-plug");
        assert!(installed.plugin.enabled);
        assert!(installed.plugin.installed_path.join("src/lib.rs").is_file());

        set_plugin_enabled(store.path(), "demo-plug", PluginState::Disabled)
            .expect("set plugin enabled should succeed");
        let reg = load_registry(store.path()).expect("load registry should succeed");
        assert!(!reg.plugins["demo-plug"].enabled);

        set_plugin_enabled(store.path(), "demo-plug", PluginState::Enabled)
            .expect("set plugin enabled should succeed");
        let reg = load_registry(store.path()).expect("load registry should succeed");
        assert!(reg.plugins["demo-plug"].enabled);

        create_sample_local_plugin(&plugin_src, "demo-plug", "0.2.0");
        let upgraded = upgrade_plugins(store.path(), Some("demo-plug"))
            .expect("upgrade plugins should succeed");
        assert_eq!(upgraded.len(), 1);
        assert_eq!(upgraded[0].version, "0.2.0");

        let section = format_installed_section(store.path())
            .expect("format installed section should succeed")
            .expect("inner value should be present");
        assert!(section.contains("demo-plug"));
        assert!(section.contains("0.2.0"));

        let removed_path =
            uninstall_plugin(store.path(), "demo-plug").expect("uninstall plugin should succeed");
        assert!(!removed_path.exists());
        assert!(
            load_registry(store.path())
                .expect("load registry should succeed")
                .plugins
                .is_empty()
        );
    }

    #[test]
    fn search_finds_catalog_and_installed_plugins() {
        let store = tempfile::tempdir().expect("create temp directory");
        let hits =
            search_plugins(store.path(), Some("owasp")).expect("search plugins should succeed");
        assert!(
            hits.iter().any(|hit| hit.name == "owasp" && !hit.installed),
            "{hits:?}"
        );
        let zap_hits =
            search_plugins(store.path(), Some("zap")).expect("search plugins should succeed");
        assert!(
            zap_hits
                .iter()
                .any(|hit| hit.name == "zap" && !hit.installed),
            "{zap_hits:?}"
        );
        let burp_hits =
            search_plugins(store.path(), Some("burp")).expect("search plugins should succeed");
        assert!(
            burp_hits
                .iter()
                .any(|hit| hit.name == "burp" && !hit.installed),
            "{burp_hits:?}"
        );
    }

    #[test]
    fn security_catalog_entries_have_accurate_subpaths_and_descriptions() {
        let owasp = CATALOG
            .iter()
            .find(|entry| entry.name == "owasp")
            .expect("owasp catalog entry");
        assert_eq!(owasp.repo_subpath, Some("plugins/community/owasp"));
        assert!(
            owasp.summary.to_ascii_lowercase().contains("passive")
                && !owasp.summary.to_ascii_lowercase().contains("zap"),
            "owasp summary should describe passive OWASP/PTK bridge, not ZAP: {:?}",
            owasp.summary
        );

        let zap = CATALOG
            .iter()
            .find(|entry| entry.name == "zap")
            .expect("zap catalog entry");
        assert_eq!(zap.repo_subpath, Some("plugins/community/zap"));
        assert!(zap.summary.contains("ZAP"), "{:?}", zap.summary);

        let burp = CATALOG
            .iter()
            .find(|entry| entry.name == "burp")
            .expect("burp catalog entry");
        assert_eq!(burp.repo_subpath, Some("plugins/community/burp"));
        assert!(burp.summary.contains("Burp"), "{:?}", burp.summary);

        assert_eq!(
            resolve_remote_source("owasp").expect("resolve remote source should succeed"),
            (
                OFFICIAL_PLUGINS_REPO.to_owned(),
                Some("plugins/community/owasp".to_owned()),
                "owasp".to_owned(),
            )
        );
        assert_eq!(
            resolve_remote_source("zap").expect("resolve remote source should succeed"),
            (
                OFFICIAL_PLUGINS_REPO.to_owned(),
                Some("plugins/community/zap".to_owned()),
                "zap".to_owned(),
            )
        );
        assert_eq!(
            resolve_remote_source("burp").expect("resolve remote source should succeed"),
            (
                OFFICIAL_PLUGINS_REPO.to_owned(),
                Some("plugins/community/burp".to_owned()),
                "burp".to_owned(),
            )
        );
    }

    #[test]
    fn validate_name_rejects_traversal() {
        assert!(validate_name("../bad").is_err());
        assert!(validate_name("-bad").is_err());
        assert!(validate_name("good-plugin").is_ok());
    }

    #[test]
    fn verify_and_sync_detect_drift_missing_files_and_untracked_dirs() {
        let store = tempfile::tempdir().expect("create temp directory");
        let src_dir = tempfile::tempdir().expect("create temp directory");
        let plugin_src = src_dir.path().join("alpha");
        create_sample_local_plugin(&plugin_src, "alpha", "0.1.0");

        install_plugin(
            store.path(),
            &plugin_src.display().to_string(),
            None,
            InstallPolicy::FailIfExists,
        )
        .expect("install plugin should succeed");

        let clean = verify_plugins(store.path(), None).expect("verify plugins should succeed");
        assert!(clean.is_clean(), "{clean:?}");
        assert_eq!(clean.plugins.len(), 1);
        assert!(clean.plugins[0].ok);

        // Drop an untracked plugin folder inside installed/ and delete alpha's copy.
        let orphan = store.path().join("installed").join("beta");
        create_sample_local_plugin(&orphan, "beta", "0.3.0");
        fs::remove_dir_all(store.path().join("installed").join("alpha")).expect("remove directory");

        let broken = verify_plugins(store.path(), None).expect("verify plugins should succeed");
        assert!(!broken.is_clean());
        assert!(!broken.plugins[0].ok);
        assert_eq!(broken.untracked_dirs, ["beta"]);

        // Sync without prune restores alpha from its local source and registers beta.
        let synced = sync_plugins(store.path(), None, false).expect("sync plugins should succeed");
        assert!(
            synced
                .entries
                .iter()
                .any(|entry| entry.name == "alpha" && entry.action == "reinstalled"),
            "{synced:?}"
        );
        assert!(
            synced
                .entries
                .iter()
                .any(|entry| entry.name == "beta" && entry.action == "registered"),
            "{synced:?}"
        );
        assert!(
            verify_plugins(store.path(), None)
                .expect("verify plugins should succeed")
                .is_clean()
        );

        // Sync with prune removes untracked directories.
        let stray = store.path().join("installed").join("stray");
        fs::create_dir_all(&stray).expect("create directory");
        let pruned = sync_plugins(store.path(), None, true).expect("sync plugins should succeed");
        assert!(
            pruned
                .entries
                .iter()
                .any(|entry| entry.name == "stray" && entry.action == "pruned"),
            "{pruned:?}"
        );
        assert!(!stray.exists());
    }
}
