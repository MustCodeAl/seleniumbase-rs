//! Helpers shared by the tool handlers of every server.

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

#[cfg(test)]
use super::Settings;
use super::tool::{Args, Output, ToolError};
use crate::config::plugins::PluginSelection;
use crate::error::SeleniumBaseError;

/// A text argument that counts as unset when empty, as clients often send "".
pub(super) fn nonempty<'a>(args: &'a Args, name: &str) -> Result<Option<&'a str>, ToolError> {
    Ok(args.opt_str(name)?.filter(|text| !text.is_empty()))
}

/// Encodes `value` into a structured payload wrapped as `Output::Json`.
pub(super) fn json_output(value: impl serde::Serialize) -> Result<Output, ToolError> {
    Ok(Output::Json(
        serde_json::to_value(value).map_err(SeleniumBaseError::from)?,
    ))
}

/// Whether a lookup failed only because nothing matched in time.
pub(super) fn is_missing(error: &SeleniumBaseError) -> bool {
    error.is_element_not_found() || error.is_wait_timeout()
}

/// Parses an optional `plugins` string-array argument as a subset of the
/// operator's enabled [`PluginSelection`], preserving operator plugin options
/// and refusing any plugin not enabled by the operator.
pub(super) fn parse_plugins_subset(
    args: &Args,
    operator: &PluginSelection,
) -> Result<Option<PluginSelection>, ToolError> {
    let Some(raw) = args.value("plugins") else {
        return Ok(None);
    };
    let Some(items) = raw.as_array() else {
        return Err(ToolError::invalid(
            "plugins",
            "expected an array of plugin name strings",
        ));
    };
    let enabled_list = || {
        if operator.enabled().is_empty() {
            "none".to_owned()
        } else {
            operator.enabled().join(", ")
        }
    };
    let mut subset = PluginSelection::new();
    for item in items {
        let Some(name) = item.as_str().map(str::trim).filter(|name| !name.is_empty()) else {
            return Err(ToolError::invalid(
                "plugins",
                "each element of `plugins` must be a non-empty string",
            ));
        };
        if !operator.enabled().iter().any(|enabled| enabled == name) {
            return Err(ToolError::invalid(
                "plugins",
                format!(
                    "the plugin `{name}` is not enabled for this server: the operator turns \
                     plugins on with `sbrs-mcp --plugin NAME` and no tool argument adds one \
                     (enabled: {})",
                    enabled_list()
                ),
            ));
        }
        if !subset.enabled().iter().any(|chosen| chosen == name) {
            subset = subset.enable(name);
            if let Some(options) = operator.options_of(name) {
                subset = subset.options(name, options.clone());
            }
        }
    }
    Ok(Some(subset))
}

/// Where the cookie file called `requested` lives, and the name it is stored
/// under.
///
/// Only the last path part of `requested` is honoured, and `.txt` is added if
/// missing, so a client cannot name a file outside the cookie directory.
#[cfg(test)]
pub(super) fn cookie_file(
    settings: &Settings,
    requested: &str,
) -> Result<(PathBuf, String), ToolError> {
    settings.cookie_file(requested)
}

/// Splits `path` relative to `root` into `(file_name, parent_parts)`, refusing
/// paths that escape `root` or carry non-normal components.
fn normal_relative_parts<'a>(
    root: &Path,
    path: &'a Path,
) -> Result<(&'a OsStr, Vec<&'a OsStr>), ToolError> {
    let Ok(relative) = path.strip_prefix(root) else {
        return Err(ToolError::Refused(format!(
            "{} must stay inside the output directory {}",
            path.display(),
            root.display()
        )));
    };
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => parts.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(ToolError::Refused(format!(
                    "{} must stay inside the output directory",
                    path.display()
                )));
            }
        }
    }
    let Some((file_name, parent_parts)) = parts.split_last() else {
        return Err(ToolError::Refused(
            "the output file path has no file name".to_owned(),
        ));
    };
    Ok((*file_name, parent_parts.to_vec()))
}

/// Refuses writing to `target` when it already exists as a symlink or directory.
fn check_no_symlink_target_blocking(target: &Path) -> Result<(), ToolError> {
    match std::fs::symlink_metadata(target) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(ToolError::Refused(format!(
                    "refusing to write through symlink {} inside the output directory",
                    target.display()
                )));
            }
            if meta.is_dir() {
                return Err(ToolError::Refused(format!(
                    "{} is a directory, not a file",
                    target.display()
                )));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(SeleniumBaseError::from(error).into()),
    }
    Ok(())
}

/// Blocking implementation of [`ensure_confined_write_path`] executed in a single
/// `spawn_blocking` hop to avoid stalling async runtime workers or spawning one
/// blocking task per path component.
fn ensure_confined_write_path_blocking(root: &Path, path: &Path) -> Result<PathBuf, ToolError> {
    let (file_name, parent_parts) = normal_relative_parts(root, path)?;

    std::fs::create_dir_all(root).map_err(SeleniumBaseError::from)?;
    let canonical_root = std::fs::canonicalize(root).map_err(SeleniumBaseError::from)?;

    let mut current = root.to_path_buf();
    let mut nearest_existing = root.to_path_buf();
    let mut missing_seen = false;
    for part in parent_parts {
        current.push(part);
        if missing_seen {
            continue;
        }
        match std::fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(ToolError::Refused(format!(
                        "refusing to follow symlink {} inside the output directory",
                        current.display()
                    )));
                }
                if !meta.is_dir() {
                    return Err(ToolError::Refused(format!(
                        "{} is not a directory inside the output directory",
                        current.display()
                    )));
                }
                nearest_existing.clone_from(&current);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                missing_seen = true;
            }
            Err(error) => return Err(SeleniumBaseError::from(error).into()),
        }
    }

    let canonical_existing =
        std::fs::canonicalize(&nearest_existing).map_err(SeleniumBaseError::from)?;
    if !canonical_existing.starts_with(&canonical_root) {
        return Err(ToolError::Refused(format!(
            "{} leads out of the output directory",
            path.display()
        )));
    }

    if missing_seen {
        std::fs::create_dir_all(&current).map_err(SeleniumBaseError::from)?;
    }

    let canonical_parent = std::fs::canonicalize(&current).map_err(SeleniumBaseError::from)?;
    if !canonical_parent.starts_with(&canonical_root) {
        return Err(ToolError::Refused(format!(
            "{} leads out of the output directory",
            path.display()
        )));
    }

    let target = canonical_parent.join(file_name);
    check_no_symlink_target_blocking(&target)?;
    Ok(target)
}

/// Verifies that `path` stays confined inside `root` without following any symlink,
/// creating missing ancestor directories inside `root` and returning the canonical
/// parent joined with the final file name.
pub(super) async fn ensure_confined_write_path(
    root: &Path,
    path: &Path,
) -> Result<PathBuf, ToolError> {
    let root = root.to_path_buf();
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || ensure_confined_write_path_blocking(&root, &path))
        .await
        .map_err(|error| {
            ToolError::Failed(
                SeleniumBaseError::mcp(
                    "write_file",
                    format!("confined write path task failed: {error:#}"),
                )
                .with_source(error),
            )
        })?
}

/// Writes `bytes` to `path` confined inside `root`, refusing any symlink traversal.
pub(super) async fn write_file(root: &Path, path: &Path, bytes: &[u8]) -> Result<(), ToolError> {
    let safe_path = ensure_confined_write_path(root, path).await?;
    tokio::fs::write(&safe_path, bytes)
        .await
        .map_err(SeleniumBaseError::from)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn args(v: serde_json::Value) -> Args {
        let serde_json::Value::Object(map) = v else {
            panic!("tool arguments are an object")
        };
        Args::new(map)
    }

    #[test]
    fn an_empty_string_counts_as_unset() {
        let empty = "";
        let a = args(json!({ "url": empty, "name": "x" }));
        assert_eq!(nonempty(&a, "url").expect("nonempty should succeed"), None);
        assert_eq!(
            nonempty(&a, "name").expect("nonempty should succeed"),
            Some("x")
        );
        assert_eq!(
            nonempty(&a, "absent").expect("nonempty should succeed"),
            None
        );
    }

    #[test]
    fn cookie_files_keep_only_their_last_path_part_and_gain_a_txt_extension() {
        let settings = Settings::new("out");
        let (path, name) =
            cookie_file(&settings, "../../etc/passwd").expect("cookie file should succeed");
        assert_eq!(name, "passwd.txt");
        assert_eq!(
            path,
            Path::new("out").join("saved_cookies").join("passwd.txt")
        );

        let (_, kept) = cookie_file(&settings, "login.txt").expect("cookie file should succeed");
        assert_eq!(kept, "login.txt", "an existing .txt is not doubled");
    }

    #[test]
    fn a_name_with_no_file_part_is_rejected() {
        let settings = Settings::new("out");
        for bad in ["", "..", "/"] {
            assert!(
                matches!(
                    cookie_file(&settings, bad),
                    Err(ToolError::InvalidArgument { .. })
                ),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn only_missing_elements_and_timeouts_count_as_missing() {
        assert!(is_missing(&SeleniumBaseError::element_not_found("#x")));
        assert!(is_missing(&SeleniumBaseError::wait_timeout("x", None)));
        assert!(!is_missing(&SeleniumBaseError::cdp_driver("boom")));
    }

    #[tokio::test]
    async fn written_files_get_their_folders_created() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = dir.path().join("a").join("b").join("file.txt");

        write_file(dir.path(), &path, b"hello")
            .await
            .expect("write file should succeed");

        assert_eq!(std::fs::read(path).expect("read file bytes"), b"hello");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn write_file_refuses_symlinked_subdirectory_escape() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("create temp directory");
        let out = dir.path().join("out");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&out).expect("create directory");
        std::fs::create_dir_all(&outside).expect("create directory");
        symlink(&outside, out.join("escape")).expect("symlink should succeed");

        let target = out.join("escape").join("pwn.txt");
        let err = write_file(&out, &target, b"owned")
            .await
            .expect_err("write file should fail");
        assert!(matches!(err, ToolError::Refused(_)), "{err}");
        assert!(!outside.join("pwn.txt").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn write_file_refuses_symlinked_target_file_escape() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("create temp directory");
        let out = dir.path().join("out");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&out).expect("create directory");
        std::fs::create_dir_all(&outside).expect("create directory");
        let victim = outside.join("victim.txt");
        std::fs::write(&victim, b"keep").expect("write test file");
        let link = out.join("link.txt");
        symlink(&victim, &link).expect("symlink should succeed");

        let err = write_file(&out, &link, b"overwrite")
            .await
            .expect_err("write file should fail");
        assert!(matches!(err, ToolError::Refused(_)), "{err}");
        assert_eq!(std::fs::read(&victim).expect("read file bytes"), b"keep");
    }
}
