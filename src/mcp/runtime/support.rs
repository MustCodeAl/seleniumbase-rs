//! Helpers shared by the tool handlers of every server.

use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;

#[cfg(test)]
use super::ctx::Settings;
use super::tool::{Args, Output, ToolError};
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

/// Writes `bytes` to `path`, creating its folder first.
pub(super) async fn write_file(path: &Path, bytes: &[u8]) -> Result<(), ToolError> {
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(SeleniumBaseError::from)?;
    }
    tokio::fs::write(path, bytes)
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
        let a = args(json!({ "url": "", "name": "x" }));
        assert_eq!(nonempty(&a, "url").unwrap(), None);
        assert_eq!(nonempty(&a, "name").unwrap(), Some("x"));
        assert_eq!(nonempty(&a, "absent").unwrap(), None);
    }

    #[test]
    fn cookie_files_keep_only_their_last_path_part_and_gain_a_txt_extension() {
        let settings = Settings::new("out");
        let (path, name) = cookie_file(&settings, "../../etc/passwd").unwrap();
        assert_eq!(name, "passwd.txt");
        assert_eq!(
            path,
            Path::new("out").join("saved_cookies").join("passwd.txt")
        );

        let (_, kept) = cookie_file(&settings, "login.txt").unwrap();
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
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("b").join("file.txt");

        write_file(&path, b"hello").await.unwrap();

        assert_eq!(std::fs::read(path).unwrap(), b"hello");
    }
}
