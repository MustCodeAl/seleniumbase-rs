// Download helpers.

/// Checks that the file `filename` in `folder` holds `data`, ignoring the
/// whitespace at the ends of `data`, as Python's `assert_data_in_downloaded_file`
/// does.
///
/// # Errors
///
/// Returns [`ErrorKind::AssertionFailed`] naming both when the data is
/// not in the file, and the error of reading it otherwise.
fn check_downloaded_data(
    folder: &Path,
    data: &str,
    filename: impl AsRef<Path>,
) -> Result<(), SeleniumBaseError> {
    let filename = filename.as_ref();

    let shown = filename.display();

    let path = crate::artifacts::confined_path(folder, filename)?;
    let actual = fs::read_to_string(&path)?;
    if actual.contains(data.trim()) {
        Ok(())
    } else {
        Err(SeleniumBaseError::assertion_failed(format!(
            "Expected data [{}] is not in downloaded file [{shown}]!",
            data.trim()
        )))
    }
}

/// Whether a file in `folder` has a name that `re` matches. A folder that is
/// not there yet holds no file.
fn folder_has_match(folder: &Path, re: &Regex) -> Result<bool, SeleniumBaseError> {
    if !folder.exists() {
        return Ok(false);
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|name| re.is_match(name))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Non-blocking check for whether `folder` holds a file matching `re`.
async fn folder_has_match_async(folder: &Path, re: &Regex) -> Result<bool, SeleniumBaseError> {
    let mut entries = match tokio::fs::read_dir(folder).await {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err.into()),
    };
    while let Some(entry) = entries.next_entry().await? {
        if entry.file_type().await?.is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|name| re.is_match(name))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Waits up to `timeout` for a file in `folder` whose name `regex`
/// matches, for a download that is still being written.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`] for a regex that does not
/// compile and [`ErrorKind::AssertionFailed`] if no file matches when
/// the timeout ends.
async fn wait_for_downloaded_name(
    folder: &Path,
    regex: &str,
    timeout: Duration,
) -> Result<(), SeleniumBaseError> {
    let re = regex_or_err(regex)?;
    poll_until_true(timeout, String::new(), || async {
        folder_has_match_async(folder, &re).await
    })
    .await
    .map_err(|error| {
        if error.is_wait_timeout() {
            let shown = format_timeout_short(timeout);
            SeleniumBaseError::assertion_failed(format!(
                "No downloaded file matched regex '{regex}' after {shown}"
            ))
        } else {
            error
        }
    })
}

impl BaseCase {
    /// Returns the path to the browser downloads folder.
    pub fn downloads_folder(&self) -> PathBuf {
        default_download_dir()
    }

    /// Returns the full path of `filename` inside the downloads folder.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `filename` is not a plain
    /// file name (no directory part, no `..`), so it cannot reach a file
    /// outside the downloads folder.
    pub fn path_of_downloaded_file(&self, filename: impl AsRef<Path>) -> Result<PathBuf, SeleniumBaseError> {
        crate::artifacts::confined_path(&default_download_dir(), filename)
    }

    /// Returns true if `filename` exists in the downloads folder.
    pub fn is_downloaded_file_present(&self, filename: impl AsRef<Path>) -> bool {
        self.path_of_downloaded_file(filename)
            .is_ok_and(|path| path.exists())
    }

    /// Returns true if any downloaded file matches `regex`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `regex` does not
    /// compile, or [`ErrorKind::Io`] if reading the downloads directory
    /// fails.
    pub fn is_downloaded_file_regex_present(&self, regex: &str) -> Result<bool, SeleniumBaseError> {
        folder_has_match(&default_download_dir(), &regex_or_err(regex)?)
    }

    /// Reads the contents of `filename` from the downloads folder.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `filename` is not
    /// a plain file name, or [`ErrorKind::Io`] if reading the file fails.
    pub fn data_from_downloaded_file(&self, filename: impl AsRef<Path>) -> Result<String, SeleniumBaseError> {
        let path = self.path_of_downloaded_file(filename)?;
        Ok(fs::read_to_string(&path)?)
    }

    /// Asserts that the name of a downloaded file matches `regex`, waiting up
    /// to the default timeout ([`set_timeout`](Self::set_timeout)) for a
    /// download that is still being written, as Python's
    /// `assert_downloaded_file_regex` does.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] for a regex that does not
    /// compile and [`ErrorKind::AssertionFailed`] if no file matches
    /// when the timeout ends.
    pub async fn assert_downloaded_file_regex(&self, regex: &str) -> Result<(), SeleniumBaseError> {
        wait_for_downloaded_name(&default_download_dir(), regex, self.default_wait()).await?;
        let message = demo::bracketed_message("ASSERT DOWNLOADED FILE REGEX", regex);
        self.demo_assert_success(&message, None).await;
        Ok(())
    }

    /// Asserts that the downloaded file `filename` contains `data` (ignoring
    /// whitespace at its ends), waiting up to the default timeout for the file
    /// to arrive. The data comes first and the file second, as in Python's
    /// `assert_data_in_downloaded_file(data, file)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the file does not
    /// arrive or does not hold the data.
    pub async fn assert_data_in_downloaded_file(
        &self,
        data: &str,
        filename: impl AsRef<Path>,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_downloaded_file(filename.as_ref()).await?;
        check_downloaded_data(&default_download_dir(), data, filename.as_ref())
    }

    /// Deletes `filename` from the downloads folder if it exists.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `filename` is not
    /// a plain file name, or [`ErrorKind::Io`] if deleting the file fails.
    pub fn delete_downloaded_file_if_present(&self, filename: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        let path = self.path_of_downloaded_file(filename)?;
        if path.exists() {
            fs::remove_file(&path)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests_downloads {
    use super::*;

    #[test]
    fn the_data_comes_first_and_the_file_second() {
        // The arguments used to be (file, data), the reverse of Python's, so a
        // call written like Python's looked for a file named after the data.
        let folder = tempfile::tempdir().expect("create temp directory");
        fs::write(folder.path().join("report.csv"), "id,name\n1,Ada\n").expect("write test file");

        check_downloaded_data(folder.path(), "1,Ada", "report.csv").expect("check downloaded data should succeed");
        let error = check_downloaded_data(folder.path(), "2,Grace", "report.csv").expect_err("check downloaded data should fail");
        assert!(matches!(error.kind(), ErrorKind::AssertionFailed(m)
            if m.contains("2,Grace") && m.contains("report.csv")),
                    "{error:?}");
    }

    #[test]
    fn a_file_name_may_be_a_str_a_string_or_a_path() {
        let folder = tempfile::tempdir().expect("create temp directory");
        fs::write(folder.path().join("report.csv"), "id,name\n1,Ada\n").expect("write test file");

        check_downloaded_data(folder.path(), "1,Ada", "report.csv").expect("check downloaded data should succeed");
        check_downloaded_data(folder.path(), "1,Ada", String::from("report.csv")).expect("check downloaded data should succeed");
        check_downloaded_data(folder.path(), "1,Ada", Path::new("report.csv")).expect("check downloaded data should succeed");
        check_downloaded_data(folder.path(), "1,Ada", PathBuf::from("report.csv")).expect("check downloaded data should succeed");
        // A path with a directory part is refused, as a string with one always was.
        let error = check_downloaded_data(folder.path(), "1,Ada", Path::new("../report.csv"));
        assert!(matches!(error.as_ref().map_err(SeleniumBaseError::kind), Err(ErrorKind::InvalidConfig (_)) ) , "{error:?}");
    }

    #[test]

    fn whitespace_at_the_ends_of_the_data_is_ignored() {
        let folder = tempfile::tempdir().expect("create temp directory");
        fs::write(folder.path().join("a.txt"), "hello world").expect("write test file");
        check_downloaded_data(folder.path(), "  hello\n", "a.txt").expect("check downloaded data should succeed");
        // What is inside the data still counts.
        check_downloaded_data(folder.path(), "hello  world", "a.txt").expect_err("check downloaded data should fail");
    }

    #[tokio::test]
    async fn the_regex_wait_sees_a_file_that_arrives_late() {
        let folder = tempfile::tempdir().expect("create temp directory");
        let arriving = folder.path().join("report-7.csv");
        let writer = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(600)).await;
            fs::write(arriving, "id\n").expect("write test file");
        });

        wait_for_downloaded_name(
            folder.path(),
            r"^report-\d+\.csv$",
            std::time::Duration::from_secs(5),
        )
            .await
            .expect("the file showed up within the timeout");
        writer.await.expect("writer should succeed");
    }

    #[tokio::test]
    async fn the_regex_wait_fails_after_the_timeout_and_for_a_bad_regex() {
        let folder = tempfile::tempdir().expect("create temp directory");
        fs::write(folder.path().join("other.txt"), "x").expect("write test file");

        let error =
            wait_for_downloaded_name(folder.path(), r"^report", std::time::Duration::ZERO)
            .await
            .expect_err("wait for downloaded name should fail");
        assert!(matches!(error.kind(), ErrorKind::AssertionFailed(m) if m.contains("report")),
        "{error:?}");
        let error = wait_for_downloaded_name(folder.path(), "(", std::time::Duration::ZERO)
            .await
            .expect_err("operation should fail");
        assert!(matches!(error.kind(), ErrorKind::InvalidConfig(_)), "{error:?}");
    }

    #[test]
    fn a_folder_that_is_not_there_holds_no_match() {
        let folder = tempfile::tempdir().expect("create temp directory");
        let re = Regex::new(".").expect("compile regex");
        assert!(!folder_has_match(&folder.path().join("nope"), &re).expect("folder has match should succeed"));
    }

    #[test]
    fn a_missing_file_or_a_path_instead_of_a_name_is_an_error() {
        let folder = tempfile::tempdir().expect("create temp directory");
        assert!(matches!(check_downloaded_data(folder.path(), "x", "missing.txt").map_err(SeleniumBaseError::into_kind), Err(ErrorKind::Io(_)) ));
        assert!(matches!(check_downloaded_data(folder.path(), "x", "../a.txt").map_err(SeleniumBaseError::into_kind), Err(ErrorKind::InvalidConfig(_)) ));
    }
}
