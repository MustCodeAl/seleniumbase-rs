// Screenshot, PDF, and file helpers.

impl BaseCase {
    /// Saves a full-page screenshot to the logs directory.
    ///
    /// `filename` must be a plain file name; one with a directory part or a
    /// `..` is refused, so the file cannot land outside the logs directory.
    /// A file of the same name is replaced.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `filename` is not
    /// a plain file name, [`ErrorKind::Io`] if creating the logs directory
    /// or writing the file fails, or
    /// [`ErrorKind::SessionNotStarted`] /
    /// [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if capturing the screenshot fails.
    pub async fn save_screenshot(
        &self,
        filename: impl AsRef<Path>,
    ) -> Result<PathBuf, SeleniumBaseError> {
        let dir = ensure_latest_logs_dir_async().await?;
        let path = crate::artifacts::confined_path(&dir, filename)?;
        self.session.full_page_screenshot(&path).await?;
        Ok(path)
    }

    /// Captures a full-page screenshot and returns its PNG bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or
    /// [`ErrorKind::WebDriver`] / [`ErrorKind::CdpDriver`] if capturing fails.
    pub async fn full_page_screenshot_as_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.session.full_page_screenshot_as_png().await
    }

    /// Saves the current page as a PDF into the log folder of the running test.
    /// The folder is the one [`save_screenshot_to_logs`](Self::save_screenshot_to_logs)
    /// writes to. A file of the same name is replaced.
    ///
    /// `filename` must be a plain file name, as for [`Self::save_screenshot`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `filename` is not
    /// a plain file name, [`ErrorKind::Io`] if creating the log folder or
    /// writing the PDF fails, or the errors of [`print_to_pdf`](Self::print_to_pdf).
    pub async fn save_as_pdf_to_logs(
        &self,
        filename: impl AsRef<Path>,
    ) -> Result<PathBuf, SeleniumBaseError> {
        let dir = self.test_logs_dir_async().await?;
        let path = crate::artifacts::confined_path(&dir, filename)?;
        self.print_to_pdf(&path).await?;
        Ok(path)
    }

    /// Saves a screenshot of `css` to the logs directory.
    ///
    /// `filename` must be a plain file name, as for [`Self::save_screenshot`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `filename` is not
    /// a plain file name, [`ErrorKind::InvalidSelector`] or
    /// [`ErrorKind::ElementNotFound`] if the element cannot be
    /// found, [`ErrorKind::Io`] if writing the file fails, or
    /// [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if capturing the screenshot fails.
    pub async fn save_element_as_image_file(
        &mut self,
        selector: impl Into<Selector>,
        filename: impl AsRef<Path>,
    ) -> Result<PathBuf, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        let dir = ensure_latest_logs_dir_async().await?;
        let path = crate::artifacts::confined_path(&dir, filename)?;
        let selector = shadow_find::checked(css)?;
        let element = self.session.find(selector).await?;
        tokio::fs::write(&path, element.screenshot_png().await?).await?;
        Ok(path)
    }

    /// Reads the contents of a file from the logs directory.
    ///
    /// `filename` must be a plain file name, as for [`Self::save_screenshot`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `filename` is not
    /// a plain file name, or [`ErrorKind::Io`] if reading the file fails.
    pub fn file_data(&self, filename: impl AsRef<Path>) -> Result<String, SeleniumBaseError> {
        let dir = ensure_latest_logs_dir()?;
        let path = crate::artifacts::confined_path(&dir, filename)?;
        Ok(fs::read_to_string(&path)?)
    }

    /// Creates a folder in the logs directory.
    ///
    /// `name` must be a plain name, so the folder is created directly inside
    /// the logs directory and nowhere else.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`] if `name` is not a
    /// plain directory name, or [`ErrorKind::Io`] if creating the directory
    /// fails.
    pub fn create_folder(&self, name: &str) -> Result<PathBuf, SeleniumBaseError> {
        let dir = ensure_latest_logs_dir()?;
        let path = crate::artifacts::confined_path(&dir, name)?;
        fs::create_dir_all(&path)?;
        Ok(path)
    }
}
