//! The [`Browser`]: a Chrome process, its tabs, and browser-wide settings.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::super::client::Events;
use super::super::context_options::ContextRoute;
use super::super::endpoint::DevToolsEndpoint;
pub use super::super::handles::Browser;
use super::super::intercept::{BrowserInterception, Rule};
use super::super::launch::WorkerOverrides;
use super::super::policy::BrowserPolicy;
use super::super::types::{ColorScheme, PageInfo, Permission};
use crate::error::SeleniumBaseError;

/// Whether browser-wide request interception rules automatically attach to
/// newly opened / `target="_blank"` popup tabs before their first navigation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NewTabInterception {
    /// Automatically intercept newly opened tabs and popups (default).
    #[default]
    Enabled,
    /// Only intercept explicitly opened or attached tabs.
    Disabled,
}

impl NewTabInterception {
    /// Converts a boolean flag into a [`NewTabInterception`] mode.
    #[must_use]
    pub const fn from_enabled(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }

    /// Returns `true` when new-tab interception is enabled.
    #[must_use]
    pub const fn is_enabled(self) -> bool {
        matches!(self, Self::Enabled)
    }
}

impl Browser {
    /// The port the browser's DevTools endpoint listens on.
    #[must_use]
    pub fn debugging_port(&self) -> u16 {
        self.core().debugging_port()
    }

    /// Alias for [`debugging_port`](Self::debugging_port): the DevTools HTTP/WebSocket port.
    #[must_use]
    pub fn devtools_port(&self) -> u16 {
        self.debugging_port()
    }

    /// The machine the DevTools endpoint is on: `127.0.0.1` for a browser this
    /// handle launched, and the host given to [`connect`](Self::connect) for one
    /// that was attached.
    #[must_use]
    pub fn debugging_host(&self) -> &str {
        self.core().debugging_host()
    }

    /// The HTTP address of the DevTools endpoint, such as `http://127.0.0.1:9222`.
    ///
    /// For a browser attached with [`connect`](Self::connect) the host is the
    /// one that was given, not `127.0.0.1`.
    #[must_use]
    pub fn http_url(&self) -> String {
        self.core().http_url()
    }

    /// The browser-level DevTools WebSocket address.
    #[must_use]
    pub fn websocket_url(&self) -> &str {
        self.core().websocket_url()
    }

    /// The ids Chrome gave the unpacked extensions this launch loaded
    /// (`LaunchOptionsBuilder::extension`,
    /// or a plugin's `LaunchSettings::extensions`), in the order they were
    /// loaded.
    ///
    /// Empty for a browser attached with [`connect`](Self::connect), which
    /// loads none, and for an extension Chrome loaded without naming it.
    #[must_use]
    pub fn extension_ids(&self) -> Vec<String> {
        self.core().extension_ids()
    }

    /// Installs an unpacked browser extension from `path` at runtime (`Extensions.loadUnpacked`),
    /// returning the extension id Chrome assigned and recording it in
    /// [`extension_ids`](Self::extension_ids).
    ///
    /// Requires Chrome launched with `--enable-unsafe-extension-debugging` (enabled automatically
    /// when extensions are configured via `LaunchOptionsBuilder`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if `path` is empty
    /// or not valid UTF-8, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the
    /// browser rejects the command or returns no id.
    pub async fn install_extension(
        &self,
        path: impl AsRef<Path>,
    ) -> Result<String, SeleniumBaseError> {
        self.core().install_extension(path.as_ref()).await
    }

    /// Uninstalls a loaded browser extension by `extension_id` (`Extensions.uninstall`) and
    /// removes it from [`extension_ids`](Self::extension_ids).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if `extension_id`
    /// is empty, or [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser
    /// rejects the command.
    pub async fn uninstall_extension(&self, extension_id: &str) -> Result<(), SeleniumBaseError> {
        self.core().uninstall_extension(extension_id).await
    }

    /// The DevTools endpoint, with the configs other clients (Google's
    /// `chrome-devtools-mcp`, Microsoft's Playwright MCP) need to attach to
    /// this browser while this handle drives it.
    #[must_use]
    pub fn devtools_endpoint(&self) -> DevToolsEndpoint {
        self.core().devtools_endpoint()
    }

    /// Whether the connection to the browser is still open.
    ///
    /// Turns `false` once the browser exits or the connection drops.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.core().is_connected()
    }

    /// Subscribes to protocol events from every tab.
    #[must_use]
    pub fn events(&self) -> Events {
        self.core().events()
    }

    /// Sends a raw protocol command to the browser itself.
    ///
    /// An escape hatch for commands this API does not wrap. Use
    /// [`Page::execute`](crate::sb_cdp::Page::execute) to address a tab.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn execute(&self, method: &str, params: Value) -> Result<Value, SeleniumBaseError> {
        self.core().execute(method, params).await
    }

    /// Lists the open tabs without attaching to them.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser cannot be queried.
    pub async fn list_pages(&self) -> Result<Vec<PageInfo>, SeleniumBaseError> {
        self.core().list_pages().await
    }

    /// Grants permissions without a prompt.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects them.
    pub async fn grant_permissions(
        &self,
        permissions: &[Permission],
    ) -> Result<(), SeleniumBaseError> {
        self.core().grant_permissions(permissions).await
    }

    /// Grants permissions without a prompt, to one origin only.
    ///
    /// Python's `grant_permissions(permissions, origin)`; without an origin the
    /// grant applies to all of them, as [`grant_permissions`](Self::grant_permissions)
    /// does.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects them.
    pub async fn grant_permissions_for(
        &self,
        origin: &str,
        permissions: &[Permission],
    ) -> Result<(), SeleniumBaseError> {
        self.core().grant_permissions_for(origin, permissions).await
    }

    /// Grants every permission in [`Permission::ALL`] for all origins, which is
    /// the list Python's `grant_all_permissions` grants.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects them.
    pub async fn grant_all_permissions(&self) -> Result<(), SeleniumBaseError> {
        self.core().grant_all_permissions().await
    }

    /// Restores every permission to its default, prompting again.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) on a protocol error.
    pub async fn reset_permissions(&self) -> Result<(), SeleniumBaseError> {
        self.core().reset_permissions().await
    }

    /// Saves downloads into `dir` instead of asking.
    ///
    /// The browser also reports each download as it begins and ends, which
    /// `Page::download_file` and its relatives
    /// wait for. [`download_dir`](Self::download_dir) says where downloads go
    /// from now on.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) if `dir` cannot be created, or
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn set_download_dir(&self, dir: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        self.core().set_download_dir(dir.as_ref()).await
    }

    /// The folder downloads are saved in: the last one given to
    /// [`set_download_dir`](Self::set_download_dir) or to one of the `Page`
    /// download methods, as an absolute path.
    ///
    /// Until one is given this is `downloaded_files`, relative to the working
    /// directory, the folder SeleniumBase's CDP Mode uses. That is only where
    /// `Page::assert_downloaded_file`
    /// looks: the browser saves wherever it would by default until it is told
    /// otherwise.
    #[must_use]
    pub fn download_dir(&self) -> PathBuf {
        self.core().download_dir()
    }

    /// The own proxy of the context with this id, if it was created with one.
    #[must_use]
    pub fn context_route(&self, id: &str) -> Option<ContextRoute> {
        self.core().context_route(id)
    }

    /// Registers a JavaScript bootstrap script evaluated inside every newly
    /// attached `worker`, `shared_worker`, and `service_worker` target before
    /// it resumes from `waitForDebuggerOnStart`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling
    /// `Target.setAutoAttach` fails.
    pub async fn add_worker_init_script(
        &self,
        source: impl AsRef<str>,
    ) -> Result<(), SeleniumBaseError> {
        super::super::tab_ops::add_worker_init_script(self.core(), source.as_ref()).await
    }

    /// Configures emulation overrides applied to newly attached worker targets
    /// before they resume.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling
    /// `Target.setAutoAttach` fails.
    pub async fn set_worker_overrides(
        &self,
        overrides: WorkerOverrides,
    ) -> Result<(), SeleniumBaseError> {
        super::super::tab_ops::set_worker_overrides(self.core(), overrides).await
    }

    /// Starts browser-wide request interception across all currently attached
    /// tabs and (while [`new_tab_interception`](Self::new_tab_interception) is
    /// [`NewTabInterception::Enabled`]) newly opened / `target="_blank"` popup tabs.
    ///
    /// Per-tab [`Page::intercept`](crate::sb_cdp::Page::intercept) rules layer on top of
    /// these rules, and `LaunchOptionsBuilder::fallback_intercept_rule` rules
    /// sit underneath them. Stopping or dropping the returned handle removes
    /// only this runtime rule set.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling
    /// `Target.setAutoAttach` or `Fetch.enable` fails.
    pub async fn intercept(
        &self,
        rules: impl IntoIterator<Item = Rule>,
    ) -> Result<BrowserInterception, SeleniumBaseError> {
        let (log, generation) = super::super::browser_controls::install_browser_intercept(
            self.core(),
            rules.into_iter().collect(),
        )
        .await?;
        Ok(BrowserInterception::new(
            self.core().clone(),
            generation,
            log,
        ))
    }

    /// Whether browser-wide interception rules automatically apply to newly
    /// opened / `target="_blank"` popup tabs before their first navigation.
    #[must_use]
    pub fn new_tab_interception(&self) -> NewTabInterception {
        NewTabInterception::from_enabled(super::super::browser_controls::intercept_new_tabs(
            self.core(),
        ))
    }

    /// Enables or disables automatic browser-wide interception on newly opened
    /// / `target="_blank"` popup tabs.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling
    /// `Target.setAutoAttach` fails when turning this on with active rules.
    pub async fn set_new_tab_interception(
        &self,
        mode: NewTabInterception,
    ) -> Result<(), SeleniumBaseError> {
        super::super::browser_controls::set_intercept_new_tabs(self.core(), mode.is_enabled()).await
    }

    /// Installs a JavaScript init script evaluated before page scripts across
    /// all currently open tabs and every future tab or popup.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling
    /// auto-attach or registering the script fails.
    pub async fn add_init_script(&self, source: impl AsRef<str>) -> Result<u64, SeleniumBaseError> {
        super::super::browser_controls::add_init_script(self.core(), source.as_ref()).await
    }

    /// Installs a browser-wide init script guarded to run only on documents
    /// whose hostname equals `host` or is a subdomain of `host`.
    ///
    /// # Errors
    ///
    /// Same as [`add_init_script`](Self::add_init_script).
    pub async fn add_init_script_for_site(
        &self,
        host: impl AsRef<str>,
        source: impl AsRef<str>,
    ) -> Result<u64, SeleniumBaseError> {
        let wrapped =
            super::super::intercept_types::wrap_site_init_script(host.as_ref(), source.as_ref());
        super::super::browser_controls::add_init_script(self.core(), &wrapped).await
    }

    /// Installs a browser-wide init script guarded to run only on documents
    /// matching `origin` exactly (scheme, host, and effective port).
    ///
    /// # Errors
    ///
    /// Same as [`add_init_script`](Self::add_init_script).
    pub async fn add_init_script_for_origin(
        &self,
        origin: impl AsRef<str>,
        source: impl AsRef<str>,
    ) -> Result<u64, SeleniumBaseError> {
        let wrapped = super::super::intercept_types::wrap_origin_init_script(
            origin.as_ref(),
            source.as_ref(),
        );
        super::super::browser_controls::add_init_script(self.core(), &wrapped).await
    }

    /// Removes a browser-wide init script returned by
    /// [`add_init_script`](Self::add_init_script) (or its `_for_site` /
    /// `_for_origin` siblings) from open tabs and future tabs/popups.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if removing the script fails.
    pub async fn remove_init_script(&self, id: u64) -> Result<(), SeleniumBaseError> {
        super::super::browser_controls::remove_init_script(self.core(), id).await
    }

    /// Applies `prefers-color-scheme` emulation across all open tabs and
    /// future tabs/popups (`Emulation.setEmulatedMedia`).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn set_color_scheme(&self, scheme: ColorScheme) -> Result<(), SeleniumBaseError> {
        super::super::browser_controls::set_color_scheme(self.core(), scheme).await
    }

    /// Makes WebRTC relay-only across all open tabs and future tabs/popups.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects it.
    pub async fn shield_webrtc(&self) -> Result<(), SeleniumBaseError> {
        super::super::browser_controls::shield_webrtc(self.core()).await
    }

    /// Exports the browser's current reusable [`BrowserPolicy`] (launch plus
    /// active runtime interception rules, fallback rules, `intercept_new_tabs`,
    /// init scripts, `color_scheme`, `shield_webrtc`, and `ad_block`).
    #[must_use]
    pub fn export_policy(&self) -> BrowserPolicy {
        super::super::browser_controls::export_policy(self.core())
    }

    /// Applies a [`BrowserPolicy`] to all open tabs and future tabs/popups.
    ///
    /// Returns `Some(BrowserInterception)` when `policy.intercept_rules` is
    /// non-empty; dropping or stopping that handle removes only the runtime
    /// interception rules.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if enabling
    /// auto-attach, scripts, emulation, or interception fails.
    pub async fn apply_policy(
        &self,
        policy: &BrowserPolicy,
    ) -> Result<Option<BrowserInterception>, SeleniumBaseError> {
        let installed = super::super::browser_controls::apply_policy(self.core(), policy).await?;
        Ok(installed.map(|(log, generation)| {
            BrowserInterception::new(self.core().clone(), generation, log)
        }))
    }
}
