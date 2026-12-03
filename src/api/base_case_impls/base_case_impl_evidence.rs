#[async_trait::async_trait]
impl crate::core::evidence::PageEvidence for BaseCase {
    async fn screenshot_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.screenshot_as_png().await
    }

    async fn page_source(&self) -> Result<String, SeleniumBaseError> {
        self.page_source().await
    }

    // `get_current_url` and `get_title` need `&mut self`; asking the page
    // needs only a look.
    async fn current_url(&self) -> Result<String, SeleniumBaseError> {
        script_text(self, "return location.href;").await
    }

    async fn page_title(&self) -> Result<String, SeleniumBaseError> {
        script_text(self, "return document.title;").await
    }

    async fn browser_label(&self) -> Option<String> {
        let agent = match script_text(self, "return navigator.userAgent;").await {
            Ok(agent) => agent,
            Err(error) => {
                tracing::debug!(%error, "failed to read WebDriver navigator.userAgent for plugin report");
                return None;
            }
        };
        crate::core::evidence::label_from_user_agent(&agent)
    }

    async fn driver_label(&self) -> Option<String> {
        Some("WebDriver".to_owned())
    }
}

/// The text a script returns, or an error if it returns something else.
async fn script_text(case: &BaseCase, script: &str) -> Result<String, SeleniumBaseError> {
    match case.execute_script(script).await? {
        serde_json::Value::String(text) => Ok(text),
        other => Err(SeleniumBaseError::parse(other.to_string(), "text")),
    }
}
