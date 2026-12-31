// Window / screen helpers.

impl BaseCase {
    /// Maximizes the browser window.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if maximizing the window fails.
    pub async fn maximize(&self) -> Result<(), SeleniumBaseError> {
            self.session.maximize_window().await?;
            self.demo_pause(PauseKind::Short).await;
            Ok(())
        }

    /// Minimizes the browser window.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if minimizing the window fails.
    pub async fn minimize(&self) -> Result<(), SeleniumBaseError> {
            self.session.minimize_window().await?;
            self.demo_pause(PauseKind::Short).await;
            Ok(())
        }

    /// Returns the browser window rectangle.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if reading the window rectangle fails.
    pub async fn window_rect(&self) -> Result<crate::base::options::WindowRect, SeleniumBaseError> {
        self.session.window_rect().await
    }

    /// Returns the display's full `window.screen` metrics (`width`, `height`,
    /// `avail_width`, `avail_height`, `avail_left`, `avail_top`, `color_depth`,
    /// `pixel_depth`), matching Python's `get_screen_rect()` and
    /// [`sb_cdp::Page::screen_rect`](crate::sb_cdp::Page::screen_rect).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::Json`] if the screen object fails to deserialize, or the
    /// driver/CDP error when querying `window.screen`.
    pub async fn screen_rect(&self) -> Result<crate::sb_cdp::ScreenRect, SeleniumBaseError> {
        self.execute_script_as(
            "return { width: screen.width, height: screen.height, \
             availWidth: screen.availWidth, availHeight: screen.availHeight, \
             availLeft: screen.availLeft || 0, availTop: screen.availTop || 0, \
             colorDepth: screen.colorDepth, pixelDepth: screen.pixelDepth };",
        )
        .await
    }

    /// Brings the active browser window to the front. To raise one element
    /// above the others, see [`bring_to_front`](Self::bring_to_front).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active, or
    /// [`ErrorKind::WebDriver`] / [`ErrorKind::CdpDriver`] if focusing the window fails.
    pub async fn bring_active_window_to_front(&self) -> Result<(), SeleniumBaseError> {
        self.focus_window().await
    }
}
