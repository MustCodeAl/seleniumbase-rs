//! The [`Browser`]: a Chrome process, its tabs, and browser-wide settings.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::super::client::Events;
use super::super::context_options::ContextRoute;
use super::super::endpoint::DevToolsEndpoint;
pub use super::super::handles::Browser;
use super::super::launch::WorkerOverrides;
use super::super::types::{PageInfo, Permission};
use crate::error::SeleniumBaseError;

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
        self.core().add_worker_init_script(source.as_ref()).await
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
        self.core().set_worker_overrides(overrides).await
    }
}
