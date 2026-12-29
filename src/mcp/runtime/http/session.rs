//! Per-session registry and `ServerHandler` wrapper for streamable HTTP sessions.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, ErrorData, GetPromptRequestParams, GetPromptResponse,
    ListPromptsResult, ListResourceTemplatesResult, ListResourcesResult, ListToolsResult,
    PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse, ServerConfig,
};
use rmcp::service::{RequestContext, RoleServer};
use tracing::info;

use crate::common::shutdown::{cleanup_within, spawn_cleanup};
use crate::mcp::ctx::Closeable;
use crate::mcp::host::Host;

/// The sessions that are alive, each with its `Host`.
pub(super) struct Registry<S> {
    /// The most sessions at once.
    max: usize,
    /// How long a closing browser may take.
    grace: Duration,
    next: AtomicU64,
    live: Mutex<HashMap<u64, Host<S>>>,
    /// Caller's Tokio runtime so `Session::drop` spawns browser cleanups where
    /// `drain_cleanups` awaits them, even if a session drops during teardown.
    runtime: Option<tokio::runtime::Handle>,
}

impl<S: Closeable> Registry<S> {
    pub(super) fn new(max: usize, grace: Duration) -> Self {
        Self {
            max,
            grace,
            next: AtomicU64::new(1),
            live: Mutex::new(HashMap::new()),
            runtime: tokio::runtime::Handle::try_current().ok(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<u64, Host<S>>> {
        // A panic while the map is held cannot leave it in a bad state.
        crate::common::poison::locked(&self.live)
    }

    /// The configured maximum number of concurrent sessions.
    pub(super) fn max(&self) -> usize {
        self.max
    }

    /// How many sessions are alive.
    pub(super) fn live(&self) -> usize {
        self.lock().len()
    }

    /// Whether another session would go over the cap.
    pub(super) fn is_full(&self) -> bool {
        self.live() >= self.max
    }

    /// Records a new session, or `None` when the cap is reached.
    pub(super) fn admit(&self, host: Host<S>) -> Option<u64> {
        let mut live = self.lock();
        if live.len() >= self.max {
            return None;
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        live.insert(id, host);
        Some(id)
    }

    /// Forgets a session that ended. `None` if shutdown already took it.
    pub(super) fn release(&self, id: u64) -> Option<Host<S>> {
        self.lock().remove(&id)
    }

    /// Takes every live session, for shutdown.
    pub(super) fn drain(&self) -> Vec<Host<S>> {
        self.lock().drain().map(|(_, host)| host).collect()
    }

    /// How long a closing browser may take.
    pub(super) fn grace(&self) -> Duration {
        self.grace
    }

    /// Enters the caller's Tokio runtime, if captured when the registry was built.
    pub(super) fn enter_runtime(&self) -> Option<tokio::runtime::EnterGuard<'_>> {
        self.runtime.as_ref().map(tokio::runtime::Handle::enter)
    }
}

/// A live MCP session: its own [`Host`], and the registry slot that goes with it.
pub(super) struct Session<S: Closeable> {
    host: Host<S>,
    id: u64,
    registry: Arc<Registry<S>>,
}

impl<S: Closeable> Session<S> {
    pub(super) fn new(host: Host<S>, id: u64, registry: Arc<Registry<S>>) -> Self {
        Self { host, id, registry }
    }
}

impl<S: Closeable> Drop for Session<S> {
    /// The session is over (`DELETE`, the idle timeout or shutdown): close its
    /// browser. A drop cannot await, so the close is spawned and the process
    /// waits for it before it exits (`drain_cleanups`).
    fn drop(&mut self) {
        let Some(host) = self.registry.release(self.id) else {
            // Shutdown took the session and closes it itself.
            return;
        };
        let grace = self.registry.grace();
        info!(
            server = host.name(),
            session = self.id,
            "an MCP session ended"
        );
        let _guard = self.registry.enter_runtime();
        spawn_cleanup(async move {
            cleanup_within(grace, host.shutdown()).await;
        });
    }
}

// The session is its host: every call goes to the host that is only this
// session's.
impl<S: Closeable> ServerHandler for Session<S> {
    fn get_info(&self) -> ServerConfig {
        self.host.get_info()
    }

    fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + '_ {
        self.host.list_tools(request, context)
    }

    fn list_resources(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListResourcesResult, ErrorData>> + '_ {
        self.host.list_resources(request, context)
    }

    fn list_resource_templates(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListResourceTemplatesResult, ErrorData>> + '_ {
        self.host.list_resource_templates(request, context)
    }

    fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ReadResourceResponse, ErrorData>> + '_ {
        self.host.read_resource(request, context)
    }

    fn list_prompts(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListPromptsResult, ErrorData>> + '_ {
        self.host.list_prompts(request, context)
    }

    fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<GetPromptResponse, ErrorData>> + '_ {
        self.host.get_prompt(request, context)
    }

    fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<CallToolResponse, ErrorData>> + '_ {
        self.host.call_tool(request, context)
    }
}
