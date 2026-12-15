//! Browser plugins in a session (feature `plugins`): the hooks that run when
//! a session starts, reconnects and opens windows.

use serde_json::Value;
use tracing::{debug, warn};

use crate::base::config::BrowserConfig;
use crate::browser::plugin_hooks::{self, SessionPlugins};
use crate::browser::reuse::{self, ReuseKey};
use crate::error::SeleniumBaseError;

use super::browser_session::BrowserSession;
use super::emulation::fingerprint_blocklist;

/// Browser plugins (feature `plugins`, ADR 004); see
/// [`BrowserConfigBuilder::plugins`](crate::BrowserConfigBuilder::plugins).
impl BrowserSession {
    /// [`connect`](Self::connect) for a configuration with plugins.
    ///
    /// When `config.session.reuse` is enabled, sessions whose post-launch
    /// configuration and active plugin fingerprint match reuse an idle pooled
    /// browser without re-running `on_browser`; otherwise a new browser is
    /// launched, started with its plugins, and registered in the reuse pool.
    pub(super) async fn connect_with_plugins(
        config: BrowserConfig,
    ) -> Result<Self, SeleniumBaseError> {
        let config = plugin_hooks::before_launch(config).await?;
        let family = plugin_hooks::family_of(config.browser.kind)?;
        let plugins = config.plugins().clone();
        if config.session.reuse {
            let key = ReuseKey::of(&config);
            while let Some((lease, address)) = reuse::lease_idle(&key) {
                match reuse::attach(&config, &address).await {
                    Ok(driver) => {
                        debug!(
                            session = %address.session_id,
                            "reusing a browser with matching plugin configuration"
                        );
                        let mut session = Self::attached_with_login(
                            &config,
                            driver,
                            lease,
                            &address.capabilities,
                        )
                        .await?;
                        let blocked = session.plugin_blocklist();
                        session.plugins = Some(
                            SessionPlugins::new(plugins, family)
                                .with_bidi(config.session.bidi)
                                .with_blocked(blocked),
                        );
                        return Ok(session);
                    }
                    Err(error) => {
                        warn!(
                            %error,
                            session = %address.session_id,
                            "a reused plugin browser cannot be used again; closing it"
                        );
                        lease.discard();
                    }
                }
            }
            let mut session = Self::launch_with_plugins(&config, &plugins, family).await?;
            session.share(key);
            return Ok(session);
        }
        Self::launch_with_plugins(&config, &plugins, family).await
    }

    async fn launch_with_plugins(
        config: &BrowserConfig,
        plugins: &seleniumbase_rs_plugin::PluginSet,
        family: seleniumbase_rs_plugin::BrowserFamily,
    ) -> Result<Self, SeleniumBaseError> {
        let mut session = match Self::connect_new(config.clone()).await {
            Ok(session) => session,
            Err(error) => {
                // `before_launch` ran for a launch that ends here.
                plugin_hooks::close(plugins).await;
                return Err(error);
            }
        };
        session.check_server_for(plugins, family).await?;
        session
            .start_plugins(
                SessionPlugins::new(plugins.clone(), family).with_bidi(config.session.bidi),
            )
            .await?;
        Ok(session)
    }

    fn plugin_blocklist(&self) -> Vec<String> {
        let mut blocked = plugin_hooks::blocked_urls_of(&self.ad_block);
        for url in fingerprint_blocklist() {
            if !blocked.contains(&url) {
                blocked.push(url);
            }
        }
        blocked
    }

    /// Checks `plugins` again against what the server says it is, now that
    /// it has answered: a Tauri window is an embedded webview, whatever
    /// browser the configuration named. A refusal ends the session and tells
    /// the plugins the launch ended, since `before_launch` already ran.
    async fn check_server_for(
        &mut self,
        plugins: &seleniumbase_rs_plugin::PluginSet,
        family: seleniumbase_rs_plugin::BrowserFamily,
    ) -> Result<(), SeleniumBaseError> {
        let capabilities =
            serde_json::to_value(self.webdriver()?.handle().capabilities()).unwrap_or(Value::Null);
        if let Err(error) = plugin_hooks::check_server(plugins, family, &capabilities) {
            if let Err(quit) = self.quit().await {
                tracing::warn!(
                    error = %quit,
                    "the browser of a session its plugins refused did not close"
                );
            }
            plugin_hooks::close(plugins).await;
            return Err(error);
        }
        Ok(())
    }

    /// Calls `on_browser` and prepares the first window, and keeps `plugins`
    /// for the rest of the session.
    ///
    /// # Errors
    ///
    /// The first hook that fails. The browser is closed then: one without
    /// what its plugins add is not handed out.
    async fn start_plugins(&mut self, plugins: SessionPlugins) -> Result<(), SeleniumBaseError> {
        let mut blocked = plugin_hooks::blocked_urls_of(&self.ad_block);
        for url in fingerprint_blocklist() {
            if !blocked.contains(&url) {
                blocked.push(url);
            }
        }
        let plugins = plugins.with_blocked(blocked);
        let started = plugins.start(self.webdriver()?).await;
        self.plugins = Some(plugins);
        if let Err(error) = started {
            if let Err(quit) = self.quit().await {
                tracing::warn!(
                    error = %quit,
                    "the browser of a session its plugins stopped did not close"
                );
            }
            return Err(error);
        }
        Ok(())
    }

    /// [`reconnect`](Self::reconnect) for a session or configuration with
    /// plugins.
    pub(super) async fn reconnect_with_plugins(
        &mut self,
        config: &BrowserConfig,
    ) -> Result<(), SeleniumBaseError> {
        // Checked first, so a refusal leaves the session as it was.
        let prepared = plugin_hooks::before_launch(config.clone()).await?;
        if let Some(old) = self.plugins.take() {
            old.close().await;
        }
        if let Err(error) = self.reconnect_plain(&prepared).await {
            plugin_hooks::close(prepared.plugins()).await;
            return Err(error);
        }
        if prepared.plugins().is_empty() {
            return Ok(());
        }
        let family = plugin_hooks::family_of(prepared.browser.kind)?;
        self.check_server_for(prepared.plugins(), family).await?;
        self.start_plugins(
            SessionPlugins::new(prepared.plugins().clone(), family)
                .with_bidi(prepared.session.bidi),
        )
        .await
    }
}
