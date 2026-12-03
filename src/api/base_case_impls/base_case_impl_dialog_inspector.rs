// Dialog builder and HTML Inspector wrappers for BaseCase.

#[cfg(feature = "gui")]
use crate::api::dialog::{
    DialogResult, choose_file, save_file, show_confirm, show_message, show_prompt,
};
use crate::api::html_inspector::{HtmlInspection, HtmlInspector};
use crate::sb_cdp::{
    AccessibilityOptions, AccessibilityReport, AccessibilitySurface, accessibility_report,
    axe_inject_expression, axe_loaded_expression, ensure_accessibility_passes,
};

impl AccessibilitySurface for BaseCase {
    async fn is_axe_loaded(&self) -> Result<bool, SeleniumBaseError> {
        Ok(self
            .execute_script(&format!("return {};", axe_loaded_expression()))
            .await?
            .as_bool()
            == Some(true))
    }

    async fn inject_axe_script(&self, script: &str) -> Result<(), SeleniumBaseError> {
        let expr = axe_inject_expression(script);
        if self
            .execute_script(&format!("return {expr};"))
            .await?
            .as_bool()
            == Some(true)
        {
            return Ok(());
        }
        Err(SeleniumBaseError::cdp_driver(
            "axe-core script ran but did not expose window.axe.run",
        ))
    }

    async fn inject_axe_url(&self, url: &str) -> Result<(), SeleniumBaseError> {
        self.load_page_resource(PageResource::Script, url, Some(axe_loaded_expression()))
            .await
    }

    async fn run_axe(&self, promise_expression: &str) -> Result<Value, SeleniumBaseError> {
        let script = format!(
            "var done = arguments[arguments.length - 1];\n\
             Promise.resolve({promise_expression}).then(done, function(err) {{\n\
               done({{ ok: false, error: (err && err.message) ? String(err.message) : String(err) }});\n\
             }});"
        );
        self.execute_async_script(&script).await
    }
}

impl BaseCase {
    /// Displays a native message dialog.
    #[cfg(feature = "gui")]
    pub fn show_message(&self, title: &str, message: &str) {
        show_message(title, message);
    }

    /// Displays a native yes/no confirmation dialog and returns the choice.
    #[cfg(feature = "gui")]
    pub fn show_confirm(&self, title: &str, message: &str) -> bool {
        show_confirm(title, message)
    }

    /// Displays a native prompt dialog and returns the user's input.
    #[cfg(feature = "gui")]
    pub fn show_prompt(&self, title: &str, message: &str, default: Option<&str>) -> DialogResult {
        let text = show_prompt(title, message, default);
        DialogResult {
            confirmed: text.is_some(),
            text,
        }
    }

    /// Opens a native file chooser dialog.
    #[cfg(feature = "gui")]
    pub fn choose_file_dialog(&self, title: &str) -> Option<String> {
        choose_file(title)
    }

    /// Opens a native save-file dialog.
    #[cfg(feature = "gui")]
    pub fn save_file_dialog(&self, title: &str, default_name: &str) -> Option<String> {
        save_file(title, default_name)
    }

    /// Inspects the current page source for common HTML issues.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if fetching the page source fails.
    pub async fn inspect_html(&self) -> Result<HtmlInspection, SeleniumBaseError> {
        let source = self.page_source().await?;
        HtmlInspector::inspect(&source)
    }

    /// Asserts that the current page source has no HTML inspector issues.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if any HTML
    /// issues are found, or the errors of [`inspect_html`](Self::inspect_html) if fetching or
    /// inspecting the page source fails.
    pub async fn assert_no_html_issues(&self) -> Result<(), SeleniumBaseError> {
        let inspection = self.inspect_html().await?;
        if !inspection.is_clean() {
            let messages: Vec<String> = inspection
                .issues
                .iter()
                .map(|i| format!("[{}] {}", i.rule, i.message))
                .collect();
            return Err(SeleniumBaseError::assertion_failed(format!(
                "HTML inspector found {} issue(s): {}",
                messages.len(),
                messages.join("; ")
            )));
        }
        Ok(())
    }

    /// Audits the current page with `axe-core` using default options
    /// ([`WcagLevel::Wcag22Aa`](crate::sb_cdp::WcagLevel::Wcag22Aa)).
    ///
    /// Delegates to [`Page::accessibility_report`](crate::sb_cdp::Page::accessibility_report)
    /// when attached directly over CDP, or runs through WebDriver `execute_async_script`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::WebDriver`] / [`ErrorKind::CdpDriver`] if script execution
    /// fails, or [`ErrorKind::Json`] if the report cannot be parsed.
    pub async fn accessibility_report(&self) -> Result<AccessibilityReport, SeleniumBaseError> {
        self.accessibility_report_with(&AccessibilityOptions::default())
            .await
    }

    /// Audits the current page with `axe-core` using custom `options`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session is active,
    /// [`ErrorKind::WebDriver`] / [`ErrorKind::CdpDriver`] if script execution
    /// fails, [`ErrorKind::Download`] if a URL script fails to load, or
    /// [`ErrorKind::Json`] if the report cannot be parsed.
    pub async fn accessibility_report_with(
        &self,
        options: &AccessibilityOptions,
    ) -> Result<AccessibilityReport, SeleniumBaseError> {
        if let Some(page) = self.session.pure_cdp_page() {
            return page.accessibility_report_with(options).await;
        }
        accessibility_report(self, options).await
    }

    /// Asserts that the current page passes `axe-core` WCAG 2.2 Level AA
    /// checks ([`AccessibilityOptions::default`]).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] detailing any violating rules and
    /// elements, or the errors of
    /// [`accessibility_report`](Self::accessibility_report).
    pub async fn assert_accessibility(&self) -> Result<(), SeleniumBaseError> {
        self.assert_accessibility_with(&AccessibilityOptions::default())
            .await
    }

    /// Asserts that the current page passes `axe-core` checks configured by
    /// `options`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when violations meet
    /// `options.minimum_impact()` (or any violation when unset), or the errors
    /// of [`accessibility_report_with`](Self::accessibility_report_with).
    pub async fn assert_accessibility_with(
        &self,
        options: &AccessibilityOptions,
    ) -> Result<(), SeleniumBaseError> {
        let report = self.accessibility_report_with(options).await?;
        ensure_accessibility_passes(&report, options)?;
        let message = demo::label_message("ASSERT ACCESSIBILITY");
        self.demo_assert_success(&message, Some(&Selector::css("html")))
            .await;
        Ok(())
    }
}
