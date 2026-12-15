//! Shared install-method detection for `sbrs upgrade` and `sbrs-mcp upgrade`.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

/// How `sbrs` was installed on this machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallMethod {
    /// Installed via Homebrew (`brew upgrade mustcodeal/tap/sbrs`).
    Homebrew,
    /// Installed via mise (`mise upgrade sbrs`).
    Mise,
    /// Installed via `cargo-binstall` (`cargo binstall --no-confirm seleniumbase-rs-cli`).
    Binstall,
    /// Installed via `cargo install --git ...`.
    Cargo,
    /// Standalone release archive from GitHub Releases.
    Archive,
}

/// Returns the Homebrew prefix if `path` lives inside a Homebrew Cellar.
pub fn homebrew_prefix(path: &Path) -> Option<PathBuf> {
    let mut prefix = PathBuf::new();
    for part in path.components() {
        if part.as_os_str() == OsStr::new("Cellar") {
            return (!prefix.as_os_str().is_empty()).then_some(prefix);
        }
        prefix.push(part);
    }
    None
}

fn is_mise_path(path: &Path) -> bool {
    let parts: Vec<&OsStr> = path.components().map(|c| c.as_os_str()).collect();
    parts.windows(2).any(|w| {
        (w[0] == OsStr::new("mise") || w[0] == OsStr::new(".mise"))
            && w[1] == OsStr::new("installs")
    })
}

fn canonicalize_or_fallback(path: &Path) -> PathBuf {
    match fs::canonicalize(path) {
        Ok(resolved) => resolved,
        Err(error) => {
            tracing::debug!(
                path = %path.display(),
                %error,
                "failed to canonicalize path; using original"
            );
            path.to_path_buf()
        }
    }
}

/// Detects how `exe` was installed.
pub fn detect_method(
    exe: &Path,
    cargo_home: &Path,
    path_env: Option<&OsStr>,
    probe_cmd: &dyn Fn(&str, &[&str]) -> Option<String>,
) -> InstallMethod {
    let resolved = canonicalize_or_fallback(exe);
    if homebrew_prefix(&resolved).is_some() {
        return InstallMethod::Homebrew;
    }
    if is_mise_path(&resolved) {
        return InstallMethod::Mise;
    }
    let cargo_bin = canonicalize_or_fallback(&cargo_home.join("bin"));
    if resolved.starts_with(&cargo_bin) {
        if let Some(paths) = path_env
            && which::which_in("cargo-binstall", Some(paths), ".").is_ok()
        {
            return InstallMethod::Binstall;
        }
        return InstallMethod::Cargo;
    }
    if probe_cmd("brew", &["list", "sbrs"]).is_some() {
        return InstallMethod::Homebrew;
    }
    if probe_cmd("mise", &["ls", "--current"])
        .is_some_and(|out| out.contains("sbrs") || out.contains("seleniumbase"))
    {
        return InstallMethod::Mise;
    }
    InstallMethod::Archive
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_method_recognizes_mise_homebrew_cargo_and_archive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cargo_home = dir.path().join("cargo");
        let cargo_bin = cargo_home.join("bin");
        fs::create_dir_all(&cargo_bin).expect("mkdir");
        let cargo_exe = cargo_bin.join("sbrs");
        fs::write(&cargo_exe, "").expect("write");

        let no_probe = |_: &str, _: &[&str]| None;
        assert_eq!(
            detect_method(&cargo_exe, &cargo_home, None, &no_probe),
            InstallMethod::Cargo
        );

        let mise_exe = dir
            .path()
            .join("mise")
            .join("installs")
            .join("sbrs")
            .join("0.9.0")
            .join("sbrs");
        assert_eq!(
            detect_method(&mise_exe, &cargo_home, None, &no_probe),
            InstallMethod::Mise
        );

        let brew_exe = dir
            .path()
            .join("homebrew")
            .join("Cellar")
            .join("sbrs")
            .join("0.9.0")
            .join("bin")
            .join("sbrs");
        assert_eq!(
            detect_method(&brew_exe, &cargo_home, None, &no_probe),
            InstallMethod::Homebrew
        );

        let archive_exe = dir
            .path()
            .join("usr")
            .join("local")
            .join("bin")
            .join("sbrs");
        assert_eq!(
            detect_method(&archive_exe, &cargo_home, None, &no_probe),
            InstallMethod::Archive
        );
    }
}
