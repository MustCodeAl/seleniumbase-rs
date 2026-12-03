//! Tab navigation hooks, plugin adapters, and tab tests.

#[cfg(all(feature = "plugins", any(test, feature = "mcp-server")))]
use seleniumbase_rs_plugin::NavOrigin;
#[cfg(feature = "plugins")]
use seleniumbase_rs_plugin::{
    ContextId, Engine, PageHandle, PageId, Prompt, Result as PluginResult, Sink, async_trait,
};
#[cfg(feature = "plugins")]
use serde_json::Value;

#[cfg(feature = "plugins")]
use super::browser::Browser;
use super::page::Page;
#[cfg(feature = "plugins")]
use super::plugin_hooks::refused;
#[cfg(feature = "plugins")]
use super::tab_ops::PluginTab;
#[cfg(all(feature = "plugins", any(test, feature = "mcp-server")))]
use super::tab_ops::navigate_tab;
#[cfg(feature = "plugins")]
use super::tab_ops::run_task_core;
use super::tab_ops::{goto_tab, is_same_page};
use crate::base::urls::normalize_page_url;
use crate::error::SeleniumBaseError;

impl Page {
    /// Navigates to `url` and waits for the page to load.
    ///
    /// With plugins (feature `plugins`), each plugin's `before_navigate` runs
    /// first and may cancel the navigation (an `Err` of
    /// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin), with nothing sent to the browser) or send
    /// it to another address; `after_navigate` sees how it ended.
    ///
    /// A URL without a scheme is opened over HTTPS.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Navigation`](crate::ErrorKind::Navigation) if the browser cannot load
    /// the page, and [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if it takes too long.
    pub async fn goto(&self, url: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        goto_tab(self.core(), url.as_ref()).await
    }

    /// [`goto`](Self::goto) for a navigation that `origin` asked for, such as
    /// an MCP client: a plugin's `before_navigate` sees who it was.
    ///
    /// # Errors
    ///
    /// As [`goto`](Self::goto).
    #[cfg(all(feature = "plugins", any(test, feature = "mcp-server")))]
    pub(crate) async fn goto_from(
        &self,
        url: impl AsRef<str>,
        origin: NavOrigin,
    ) -> Result<(), SeleniumBaseError> {
        let url = normalize_page_url(url.as_ref())?;
        if self
            .core()
            .data()
            .browser
            .inner()
            .options
            .plugins
            .is_empty()
        {
            return self.core().load(url).await;
        }
        navigate_tab(self.core(), url, origin).await
    }

    /// Navigates to `url` unless the tab is already on it.
    ///
    /// Corresponds to Python's `goto_if_not_url`. Addresses are compared in the
    /// form the browser reports them, so `https://example.com` and
    /// `https://example.com/` are the same page. Parameters a search engine adds
    /// after the query (`...?q=term&source=hp`) are ignored, as in Python.
    ///
    /// # Errors
    ///
    /// As [`goto`](Self::goto).
    pub async fn goto_if_not_url(&self, url: impl AsRef<str>) -> Result<(), SeleniumBaseError> {
        let wanted = normalize_page_url(url.as_ref())?;
        if is_same_page(&Page::url(self).await?, &wanted) {
            return Ok(());
        }
        self.goto(wanted).await
    }

    /// Lists target handles for all open tabs in this page's browser.
    #[cfg(feature = "webdriver")]
    pub(crate) async fn tab_handles(&self) -> Result<Vec<String>, SeleniumBaseError> {
        let tabs = self.core().data().browser.list_pages().await?;
        Ok(tabs.into_iter().map(|tab| tab.id).collect())
    }
}

#[cfg(feature = "plugins")]
pub(crate) async fn run_task(
    browser: &Browser,
    name: &str,
    input: &Value,
    sink: &dyn Sink,
    prompt: &dyn Prompt,
) -> Result<Value, SeleniumBaseError> {
    run_task_core(browser.core(), name, input, sink, prompt).await
}

#[cfg(feature = "plugins")]
/// A tab, as the plugin API sees it: what `TabLink` does, on the tab's own
/// protocol session, and the typed methods of the handle.
#[async_trait]
impl PageHandle for Page {
    fn engine(&self) -> Engine {
        Engine::Cdp
    }

    async fn send(&self, method: &str, params: Value) -> PluginResult<Value> {
        PluginTab::new(self.core().clone())
            .send(method, params)
            .await
    }

    async fn add_init_script(&self, source: &str) -> PluginResult<()> {
        PluginTab::new(self.core().clone())
            .add_init_script(source)
            .await
    }

    async fn evaluate(&self, expression: &str) -> PluginResult<Value> {
        PluginTab::new(self.core().clone())
            .evaluate(expression)
            .await
    }

    fn id(&self) -> PageId {
        PageId::new(Page::id(self))
    }

    fn context(&self) -> Option<ContextId> {
        self.core()
            .data()
            .browser
            .tab_context(Page::id(self))
            .map(ContextId::new)
    }

    async fn url(&self) -> PluginResult<String> {
        Page::url(self).await.map_err(|error| refused(&error))
    }

    async fn navigate(&self, url: &str) -> PluginResult<()> {
        self.goto(url).await.map_err(|error| refused(&error))
    }

    async fn block_urls(&self, patterns: &[String]) -> PluginResult<()> {
        PluginTab::new(self.core().clone())
            .block_urls(patterns)
            .await
    }

    async fn close(&self) -> PluginResult<()> {
        Page::close(self).await.map_err(|error| refused(&error))
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod same_page_tests {
    use crate::sb_cdp::tab_ops::is_same_page;

    #[test]
    fn the_same_page_is_recognised_however_it_is_spelled() {
        assert!(is_same_page("https://example.com/", "https://example.com"));
        assert!(is_same_page(
            "https://example.com/?a=1",
            "https://example.com?a=1"
        ));
        assert!(is_same_page(
            "https://www.google.com/search?q=rust&source=hp",
            "https://www.google.com/search?q=rust"
        ));
        assert!(!is_same_page(
            "https://example.com/a",
            "https://example.com/b"
        ));
    }
}
