//! Portable driver backup and import (`sbrs drivers backup|import|restore`) with
//! SHA-256 `manifest.json` verification and path-traversal/symlink protection.

use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use super::DriverPaths;
use crate::upgrade::sha256_hex;

#[derive(Debug)]
struct BackupEntry {
    path: String,
    sha256: String,
    executable: bool,
}

#[derive(Debug)]
struct BackupManifest {
    version: u32,
    files: Vec<BackupEntry>,
}

impl BackupManifest {
    fn to_json_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        let files: Vec<Value> = self
            .files
            .iter()
            .map(|f| {
                json!({
                    "path": f.path,
                    "sha256": f.sha256,
                    "executable": f.executable,
                })
            })
            .collect();
        serde_json::to_vec_pretty(&json!({
            "version": self.version,
            "files": files,
        }))
    }

    fn from_json_bytes(bytes: &[u8]) -> Result<Self, String> {
        let val: Value =
            serde_json::from_slice(bytes).map_err(|e| format!("invalid manifest.json: {e}"))?;
        let version = val
            .get("version")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(1);
        let arr = val
            .get("files")
            .and_then(Value::as_array)
            .ok_or("manifest.json missing `files` array")?;
        let mut files = Vec::with_capacity(arr.len());
        for item in arr {
            let path = item
                .get("path")
                .and_then(Value::as_str)
                .ok_or("manifest entry missing `path`")?
                .to_owned();
            let sha256 = item
                .get("sha256")
                .and_then(Value::as_str)
                .ok_or("manifest entry missing `sha256`")?
                .to_owned();
            let executable = item
                .get("executable")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            files.push(BackupEntry {
                path,
                sha256,
                executable,
            });
        }
        Ok(Self { version, files })
    }
}

fn is_safe_rel_path(rel: &str) -> bool {
    let p = Path::new(rel);
    if p.is_absolute() {
        return false;
    }
    !p.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    })
}

fn is_executable_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::metadata(path)
            .map(|m| (m.permissions().mode() & 0o111) != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    }
}

fn make_executable(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut perms = fs::metadata(path)
            .map_err(|e| format!("cannot stat {}: {e}", path.display()))?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms)
            .map_err(|e| format!("cannot chmod {}: {e}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn collect_tree(
    root: &Path,
    rel_prefix: &str,
    stage_root: &Path,
    manifest_entries: &mut Vec<BackupEntry>,
) -> Result<(), String> {
    if !root.exists() {
        return Ok(());
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries =
            fs::read_dir(&dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)
                .map_err(|e| format!("cannot stat {}: {e}", path.display()))?;
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .map_err(|e| format!("strip_prefix failed: {e}"))?;
            let rel_str = format!("{rel_prefix}/{}", rel.to_string_lossy().replace('\\', "/"));
            let bytes =
                fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            let sha256 = sha256_hex(&bytes);
            let dest = stage_root.join(&rel_str);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
            }
            fs::write(&dest, &bytes)
                .map_err(|e| format!("cannot write {}: {e}", dest.display()))?;
            manifest_entries.push(BackupEntry {
                path: rel_str,
                sha256,
                executable: is_executable_file(&path),
            });
        }
    }
    Ok(())
}

/// Runs `sbrs drivers backup <OUT>`.
pub(crate) fn run_backup(
    args: &crate::DriversBackupArgs,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let stage = temp.path().join("stage");
    fs::create_dir_all(&stage)?;

    let mut entries = Vec::new();
    let dl_dir = args
        .download_dir
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| paths.download_dir.clone());
    collect_tree(&dl_dir, "drivers", &stage, &mut entries)?;

    if args.include_aliases {
        let alias_file = paths.config_dir.join("driver_aliases.toml");
        if alias_file.is_file() {
            let bytes = fs::read(&alias_file)?;
            let sha256 = sha256_hex(&bytes);
            let dest = stage.join("config/driver_aliases.toml");
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&dest, &bytes)?;
            entries.push(BackupEntry {
                path: "config/driver_aliases.toml".to_owned(),
                sha256,
                executable: false,
            });
        }
    }
    if args.include_config {
        let cfg_file = paths.config_dir.join("drivers.toml");
        if cfg_file.is_file() {
            let bytes = fs::read(&cfg_file)?;
            let sha256 = sha256_hex(&bytes);
            let dest = stage.join("config/drivers.toml");
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&dest, &bytes)?;
            entries.push(BackupEntry {
                path: "config/drivers.toml".to_owned(),
                sha256,
                executable: false,
            });
        }
    }

    let manifest = BackupManifest {
        version: 1,
        files: entries,
    };
    let manifest_bytes = manifest.to_json_bytes()?;
    fs::write(stage.join("manifest.json"), manifest_bytes)?;

    let out_path = Path::new(&args.out);
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let abs_out = if out_path.is_absolute() {
        out_path.to_path_buf()
    } else {
        std::env::current_dir()?.join(out_path)
    };

    let status = if args.out.ends_with(".zip") {
        if cfg!(windows) {
            Command::new("tar")
                .args(["-a", "-cf"])
                .arg(&abs_out)
                .arg("-C")
                .arg(&stage)
                .arg(".")
                .status()?
        } else {
            Command::new("zip")
                .args(["-qr"])
                .arg(&abs_out)
                .arg(".")
                .current_dir(&stage)
                .status()?
        }
    } else {
        Command::new("tar")
            .args(["-czf"])
            .arg(&abs_out)
            .arg("-C")
            .arg(&stage)
            .arg(".")
            .status()?
    };
    if !status.success() {
        return Err(format!(
            "failed to create backup archive `{}` (exit {})",
            abs_out.display(),
            status.code().unwrap_or(1)
        )
        .into());
    }
    writeln!(
        out,
        "Backed up {} file(s) to {}",
        manifest.files.len(),
        abs_out.display()
    )?;
    Ok(())
}

/// Runs `sbrs drivers import <SOURCE>` (alias `restore`).
pub(crate) fn run_import(
    args: &crate::DriversImportArgs,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let source = Path::new(&args.source);
    if !source.is_file() {
        return Err(format!("backup archive `{}` does not exist", source.display()).into());
    }
    let temp = tempfile::tempdir()?;
    let extract = temp.path().join("extract");
    fs::create_dir_all(&extract)?;

    let status = if args.source.ends_with(".zip") {
        if cfg!(windows) {
            Command::new("tar")
                .args(["-xf"])
                .arg(source)
                .arg("-C")
                .arg(&extract)
                .status()?
        } else {
            Command::new("unzip")
                .arg("-q")
                .arg(source)
                .arg("-d")
                .arg(&extract)
                .status()?
        }
    } else {
        Command::new("tar")
            .args(["-xzf"])
            .arg(source)
            .arg("-C")
            .arg(&extract)
            .status()?
    };
    if !status.success() {
        return Err(format!(
            "failed to extract `{}` (exit {})",
            source.display(),
            status.code().unwrap_or(1)
        )
        .into());
    }

    verify_no_symlinks(&extract)?;

    let manifest_path = extract.join("manifest.json");
    if !manifest_path.is_file() {
        return Err("backup archive is missing manifest.json".into());
    }
    let manifest = BackupManifest::from_json_bytes(&fs::read(&manifest_path)?)?;

    for entry in &manifest.files {
        if !is_safe_rel_path(&entry.path) {
            return Err(format!("unsafe path in manifest: `{}`", entry.path).into());
        }
        let staged = extract.join(&entry.path);
        let meta = fs::symlink_metadata(&staged)
            .map_err(|_| format!("manifest entry `{}` is missing from archive", entry.path))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(format!("invalid file type for `{}`", entry.path).into());
        }
        let bytes = fs::read(&staged)?;
        let actual = sha256_hex(&bytes);
        if actual != entry.sha256 {
            return Err(format!(
                "SHA-256 mismatch for `{}` (expected {}, got {actual})",
                entry.path, entry.sha256
            )
            .into());
        }
    }

    let dl_dir = args
        .download_dir
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| paths.download_dir.clone());
    let mut restored = 0usize;
    for entry in &manifest.files {
        let staged = extract.join(&entry.path);
        let dest = if let Some(rel) = entry.path.strip_prefix("drivers/") {
            dl_dir.join(rel)
        } else if let Some(rel) = entry.path.strip_prefix("config/") {
            if (rel == "driver_aliases.toml" && !args.restore_aliases)
                || (rel == "drivers.toml" && !args.restore_config)
            {
                continue;
            }
            paths.config_dir.join(rel)
        } else {
            continue;
        };
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(&staged, &dest)?;
        if entry.executable {
            make_executable(&dest)?;
        }
        restored += 1;
    }

    writeln!(
        out,
        "Restored {restored} verified file(s) from {}",
        source.display()
    )?;
    Ok(())
}

fn verify_no_symlinks(dir: &Path) -> Result<(), String> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let entries = fs::read_dir(&cur).map_err(|e| format!("read_dir failed: {e}"))?;
        for entry in entries.flatten() {
            let p = entry.path();
            let meta = fs::symlink_metadata(&p).map_err(|e| format!("stat failed: {e}"))?;
            if meta.file_type().is_symlink() {
                return Err(format!("symlink blocked in archive: {}", p.display()));
            }
            if meta.is_dir() {
                stack.push(p);
            }
        }
    }
    Ok(())
}
