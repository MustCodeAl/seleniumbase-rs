//! Moving around: pages and history, frames, and windows and tabs.

use crate::base::selectors::Selector;

use crate::error::SeleniumBaseError;

use super::browser_session::BrowserSession;

impl BrowserSession {
    async fn run_after_navigation_hooks(&self) -> Result<(), SeleniumBaseError> {
        #[cfg(feature = "plugins")]
        if let Some(plugins) = &self.plugins {
            plugins.after_navigation(self.webdriver()?).await?;
        }
        Ok(())
    }

    /// Navigates to `url`.
    ///
    /// On non-BiDi Firefox and Safari, the scripts browser plugins added for every
    /// document run again in the new one (feature `plugins`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, [`ErrorKind::Navigation`](crate::ErrorKind::Navigation),
    /// [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver), or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if navigation fails, and
    /// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) if a plugin hook (feature `plugins`) fails.
    pub async fn goto(&mut self, url: &str) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            self.leave_frames();

            return page.goto(url).await;
        }
        self.webdriver()?.goto(url).await?;
        self.run_after_navigation_hooks().await
    }

    /// Navigates back in browser history.
    ///
    /// On non-BiDi Firefox and Safari, the scripts browser plugins added for every
    /// document run again in the new one (feature `plugins`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the navigation fails, and
    /// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) if a plugin hook (feature `plugins`) fails.
    pub async fn back(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            self.leave_frames();
            return page.back().await;
        }
        self.webdriver()?.back().await?;
        self.run_after_navigation_hooks().await
    }

    /// Navigates forward in browser history.
    ///
    /// On non-BiDi Firefox and Safari, the scripts browser plugins added for every
    /// document run again in the new one (feature `plugins`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the navigation fails, and
    /// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) if a plugin hook (feature `plugins`) fails.
    pub async fn forward(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            self.leave_frames();
            return page.forward().await;
        }
        self.webdriver()?.forward().await?;
        self.run_after_navigation_hooks().await
    }

    /// Reloads the current page.
    ///
    /// On non-BiDi Firefox and Safari, the scripts browser plugins added for every
    /// document run again in the new one (feature `plugins`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if reloading fails, and
    /// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) if a plugin hook (feature `plugins`) fails.
    pub async fn refresh(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            self.leave_frames();
            return page.reload().await;
        }
        self.webdriver()?.refresh().await?;
        self.run_after_navigation_hooks().await
    }

    /// Returns the current page title.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if reading the title fails.
    pub async fn current_title(&self) -> Result<String, SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.title().await;
        }
        let title = self.webdriver()?.title().await?;
        Ok(title)
    }

    /// Returns the current page URL as a string.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if reading the URL fails.
    pub async fn current_url(&self) -> Result<String, SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.url().await;
        }
        let url = self.webdriver()?.current_url().await?;
        Ok(url.as_str().to_owned())
    }

    /// Returns the full HTML source of the current page.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if fetching the page source fails.
    pub async fn page_source(&self) -> Result<String, SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.content().await;
        }
        Ok(self.webdriver()?.source().await?)
    }

    /// Switches context into the frame `selector` finds.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector) or
    /// [`ErrorKind::ElementNotFound`](crate::ErrorKind::ElementNotFound) if the frame cannot be
    /// located, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if switching frames fails.
    pub async fn switch_to_frame(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        let element = self.find(selector).await?;
        self.enter_frame_element(&element).await
    }

    /// Switches context back to the top-level document.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) if the driver command
    /// fails.
    pub async fn switch_to_default_content(&mut self) -> Result<(), SeleniumBaseError> {
        if self.external_page.is_some() {
            self.leave_frames();
            return Ok(());
        }
        self.webdriver()?.enter_default_frame().await?;
        Ok(())
    }

    /// WebDriver interaction: `maximize_window`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if maximizing the window fails.
    pub async fn maximize_window(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            return page.window().maximize().await;
        }
        self.webdriver()?
            .maximize_window()
            .await
            .map_err(SeleniumBaseError::from)
    }

    /// WebDriver interaction: `set_window_size`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if resizing the window fails.
    pub async fn set_window_size(&self, width: u32, height: u32) -> Result<(), SeleniumBaseError> {
        self.set_window_rect(0, 0, width, height).await
    }

    /// Returns the current window size as `(width, height)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if reading the window geometry fails.
    pub async fn window_size(&self) -> Result<(u32, u32), SeleniumBaseError> {
        let (_, _, width, height) = self.window_rect().await?;
        Ok((width as u32, height as u32))
    }

    /// Switches to the window/tab identified by `handle`.
    ///
    /// A session that blocks ads makes the window refuse the ad hosts too; see
    /// [`apply_ad_block`](Self::apply_ad_block).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, or [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if switching windows or re-applying
    /// session emulation fails.
    pub async fn switch_to_window(&self, handle: &str) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            let tab = page.tab_for_handle(handle).await?;
            return self.switch_to_tab(tab).await;
        }
        let h = thirtyfour::common::types::WindowHandle::from(handle.to_string());
        self.invalidate_direct_ws();
        self.webdriver()?.switch_to_window(h).await?;
        self.apply_mobile_emulation().await?;
        self.apply_launch_emulation().await?;
        self.apply_ad_block().await
    }

    /// Opens and switches to a new browser window/tab.
    ///
    /// A session that blocks ads makes the new window refuse the ad hosts too;
    /// see [`apply_ad_block`](Self::apply_ad_block). Browser plugins (feature
    /// `plugins`) give it their packages and `on_page_created`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`](crate::ErrorKind::SessionNotStarted) if no session
    /// is active, [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if opening or switching to the new
    /// window fails, and [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) if a plugin hook (feature
    /// `plugins`) fails.
    pub async fn switch_to_new_window(&self) -> Result<(), SeleniumBaseError> {
        if let Some(page) = self.external_page.get() {
            let tab = page.new_tab().await?;
            return self.switch_to_tab(tab).await;
        }

        let handle = self
            .webdriver()?
            .new_window()
            .await
            .map_err(SeleniumBaseError::from)?;
        self.invalidate_direct_ws();
        self.webdriver()?
            .switch_to_window(handle)
            .await
            .map_err(SeleniumBaseError::from)?;
        self.apply_ad_block().await?;
        self.apply_mobile_emulation().await?;
        self.apply_launch_emulation().await?;
        #[cfg(feature = "plugins")]
        self.apply_plugins_to_window().await?;
        Ok(())
    }
}
