//! Streamable HTTP listener, per-session registry, and graceful browser shutdown.

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::join_all;
use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, ErrorData, GetPromptRequestParams, GetPromptResponse,
    ListPromptsResult, ListResourceTemplatesResult, ListResourcesResult, ListToolsResult,
    PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse, ServerConfig,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tracing::{info, warn};

use super::HttpOptions;
use super::gate::{Gate, error_response, refuse, starts_session};
use crate::common::shutdown::{
    Shutdown, cleanup_within, drain_cleanups, spawn_cleanup, timeout_from_env,
};
use crate::error::SeleniumBaseError;
use crate::mcp::ctx::{Closeable, Profile, Settings};
use crate::mcp::host::Host;
use crate::mcp::{cdp, dev, driver, sb};

/// The sessions that are alive, each with its `Host`.
pub(super) struct Registry<S> {
    /// The most sessions at once.
    max: usize,
    /// How long a closing browser may take.
    grace: Duration,
    next: AtomicU64,
    live: Mutex<HashMap<u64, Host<S>>>,
}

impl<S: Closeable> Registry<S> {
    pub(super) fn new(max: usize, grace: Duration) -> Self {
        Self {
            max,
            grace,
            next: AtomicU64::new(1),
            live: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<u64, Host<S>>> {
        // A panic while the map is held cannot leave it in a bad state.
        crate::common::poison::locked(&self.live)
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
}

/// A live MCP session: its own [`Host`], and the registry slot that goes with it.
struct Session<S: Closeable> {
    host: Host<S>,
    id: u64,
    registry: Arc<Registry<S>>,
}

impl<S: Closeable> Drop for Session<S> {
    /// The session is over (`DELETE`, the idle timeout or shutdown): close its
    /// browser. A drop cannot await, so the close is spawned and the process
    /// waits for it before it exits ([`drain_cleanups`]).
    fn drop(&mut self) {
        let Some(host) = self.registry.release(self.id) else {
            // Shutdown took the session and closes it itself.
            return;
        };
        let grace = self.registry.grace;
        info!(
            server = host.name(),
            session = self.id,
            "an MCP session ended"
        );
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

type Closing = Pin<Box<dyn Future<Output = ()> + Send>>;

/// What the server needs once it is running to stop its sessions.
struct Control {
    cancel: Box<dyn Fn() + Send + Sync>,
    close: Box<dyn Fn(Duration) -> Closing + Send + Sync>,
}

/// A bound HTTP listener that has not started serving yet.
///
/// Binding first lets a caller learn the port (`--listen 127.0.0.1:0`) before
/// any request is handled.
pub struct HttpServer {
    listener: TcpListener,
    local: SocketAddr,
    name: &'static str,
    path: String,
    warning: Option<String>,
    router: Router,
    control: Control,
    grace: Duration,
}

impl fmt::Debug for HttpServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpServer")
            .field("server", &self.name)
            .field("local", &self.local)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl HttpServer {
    /// Binds the listener for `profile`, with `settings` for every session's host.
    ///
    /// # Errors
    ///
    /// As [`bind_with`](Self::bind_with).
    pub async fn bind(
        profile: Profile,
        settings: Settings,
        options: HttpOptions,
    ) -> Result<Self, SeleniumBaseError> {
        match profile {
            Profile::Cdp => {
                Self::bind_named(profile.name(), options, move || cdp::host(settings.clone())).await
            }
            Profile::Driver => {
                Self::bind_named(profile.name(), options, move || {
                    driver::host(settings.clone())
                })
                .await
            }
            Profile::Sb => {
                Self::bind_named(profile.name(), options, move || sb::host(settings.clone())).await
            }
            Profile::Dev => {
                Self::bind_named(profile.name(), options, move || dev::host(settings.clone())).await
            }
        }
    }

    /// Binds the listener for the hosts `make_host` builds, one per MCP session.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if the options fail
    /// [`HttpOptions::validate`], and [`ErrorKind::Mcp`](crate::ErrorKind::Mcp) if the address
    /// cannot be bound.
    pub async fn bind_with<S, F>(
        options: HttpOptions,
        make_host: F,
    ) -> Result<Self, SeleniumBaseError>
    where
        S: Closeable,
        F: Fn() -> Host<S> + Send + Sync + 'static,
    {
        let name = make_host().name();
        Self::bind_named(name, options, make_host).await
    }

    async fn bind_named<S, F>(
        name: &'static str,
        options: HttpOptions,
        make_host: F,
    ) -> Result<Self, SeleniumBaseError>
    where
        S: Closeable,
        F: Fn() -> Host<S> + Send + Sync + 'static,
    {
        options.validate()?;
        let listener = TcpListener::bind(options.listen).await.map_err(|e| {
            SeleniumBaseError::mcp(
                "http",
                format!("cannot listen on {}: {e:#}", options.listen),
            )
            .with_source(e)
        })?;
        let local = listener.local_addr().map_err(|e| {
            SeleniumBaseError::mcp("http", format!("cannot read the listen address: {e:#}"))
                .with_source(e)
        })?;

        let grace = timeout_from_env();
        let registry = Arc::new(Registry::<S>::new(options.max_sessions, grace));
        let mut sessions = LocalSessionManager::default();
        sessions.session_config.keep_alive = Some(options.idle);
        // The checks of `Gate` are the only ones: rmcp's own `Host` and
        // `Origin` lists would have to agree with them to the byte.
        let config = StreamableHttpServerConfig::default()
            .disable_allowed_hosts()
            .disable_allowed_origins();
        let cancellation = config.cancellation_token.clone();

        let for_sessions = Arc::clone(&registry);
        let service = StreamableHttpService::new(
            move || {
                // A new session gets a host of its own, so it has a browser of its own.
                let host = make_host();
                let id = for_sessions.admit(host.clone()).ok_or_else(|| {
                    io::Error::other(format!("too many sessions ({})", for_sessions.max))
                })?;
                Ok(Session {
                    host,
                    id,
                    registry: Arc::clone(&for_sessions),
                })
            },
            Arc::new(sessions),
            config,
        );
        let app = Arc::new(App {
            gate: Gate::new(&options, local),
            registry: Arc::clone(&registry),
            service,
        });
        let control = Control {
            cancel: Box::new(move || cancellation.cancel()),
            close: Box::new(move |grace| {
                let registry = Arc::clone(&registry);
                Box::pin(async move {
                    let hosts = registry.drain();
                    cleanup_within(grace, async {
                        join_all(hosts.iter().map(Host::shutdown)).await;
                    })
                    .await;
                })
            }),
        };
        Ok(Self {
            listener,
            local,
            name,
            path: options.path.clone(),
            warning: options.exposure_warning(),
            router: Router::new().fallback(handle::<S>).with_state(app),
            control,
            grace,
        })
    }

    /// The address the listener is bound to, with the port the system chose for
    /// port 0.
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }

    /// The URL of the endpoint, such as `http://127.0.0.1:8931/mcp`.
    #[must_use]
    pub fn url(&self) -> String {
        format!("http://{}{}", self.local, self.path)
    }

    /// The name of the server being served (`cdp`, `driver`, `sb`, `dev`).
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// What to tell the operator about how the server is exposed, if anything.
    #[must_use]
    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    /// Gives shutdown `grace` to close the sessions' browsers, instead of
    /// [`timeout_from_env`].
    #[must_use]
    pub fn grace(mut self, grace: Duration) -> Self {
        self.grace = grace;
        self
    }

    /// Serves requests until `shutdown` completes, then ends every session and
    /// closes their browsers, waiting at most the grace period.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Mcp`](crate::ErrorKind::Mcp) if the listener fails.
    pub async fn serve<F>(self, shutdown: F) -> Result<(), SeleniumBaseError>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let Self {
            listener,
            router,
            control,
            grace,
            name,
            ..
        } = self;
        let (stop, stopped) = oneshot::channel::<()>();
        let serving = axum::serve(listener, router).with_graceful_shutdown(async move {
            if stopped.await.is_err() {
                tracing::trace!("HTTP shutdown sender dropped");
            }
        });
        let mut serving = tokio::spawn(async move { serving.await });

        let ended_early = tokio::select! {
            ended = &mut serving => Some(ended),
            () = shutdown => None,
        };
        info!(server = name, "stopping the HTTP server");
        // Ends every session and the streams they hold open, which a graceful
        // stop of the listener would otherwise wait for.
        (control.cancel)();
        let outcome = if let Some(ended) = ended_early {
            listener_outcome(ended)
        } else {
            if stop.send(()).is_err() {
                tracing::trace!("HTTP server already stopped");
            }
            if let Ok(ended) = tokio::time::timeout(grace, &mut serving).await {
                listener_outcome(ended)
            } else {
                warn!(
                    server = name,
                    "connections did not close in time; dropping them"
                );
                serving.abort();
                Ok(())
            }
        };
        (control.close)(grace).await;
        drain_cleanups(grace).await;
        outcome
    }
}

/// Serves `profile` over streamable HTTP until SIGINT or SIGTERM.
///
/// Once the listener is bound, the one line `sbrs-mcp: listening on
/// http://ADDR/PATH (server NAME)` goes to standard error. A signal ends the
/// server cleanly, with `Ok(())`. Every session's browser is closed first, within
/// the grace period of [`timeout_from_env`].
///
/// Options that fail [`HttpOptions::validate`] are refused before anything is bound.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for options that fail
/// [`HttpOptions::validate`] (nothing is bound then), [`ErrorKind::Mcp`](crate::ErrorKind::Mcp)
/// if the address cannot be bound or the listener fails, and
/// [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) if the signal handlers cannot be
/// installed.
pub async fn serve_http(
    profile: Profile,
    settings: Settings,
    options: HttpOptions,
) -> Result<(), SeleniumBaseError> {
    options.validate()?;
    // Installed before anything listens: from here a SIGTERM no longer ends the
    // process by itself, so the wait below also listens for it.
    let mut signals = Shutdown::install()?;
    let server = HttpServer::bind(profile, settings, options).await?;
    if let Some(warning) = server.warning() {
        warn!("{warning}");
    }
    // Tests and scripts read the address from this line (`--listen 127.0.0.1:0`).
    eprintln!(
        "sbrs-mcp: listening on {} (server {})",
        server.url(),
        server.name()
    );
    server
        .serve(async move {
            let signal = signals.recv().await;
            info!(%signal, "received a signal");
        })
        .await
}

/// What every request needs: the checks, the live sessions and the MCP service.
struct App<S: Closeable> {
    gate: Gate,
    registry: Arc<Registry<S>>,
    service: StreamableHttpService<Session<S>, LocalSessionManager>,
}

/// Answers one request: turns it away, or hands it to the MCP service.
async fn handle<S: Closeable>(State(app): State<Arc<App<S>>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(refusal) = app.gate.check(parts.uri.path(), &parts.headers) {
        return refuse(refusal, &parts.method);
    }
    if starts_session(&parts.method, &parts.headers) && app.registry.is_full() {
        warn!(
            max = app.registry.max,
            "refused a new MCP session: too many sessions"
        );
        return error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            &format!("too many sessions ({})", app.registry.max),
        );
    }
    app.service
        .handle(Request::from_parts(parts, body))
        .await
        .map(Body::new)
}

/// How the task that ran the listener ended.
fn listener_outcome(
    ended: Result<io::Result<()>, tokio::task::JoinError>,
) -> Result<(), SeleniumBaseError> {
    match ended {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(SeleniumBaseError::mcp(
            "http",
            format!("the listener failed: {error}"),
        )),
        Err(error) => Err(SeleniumBaseError::mcp(
            "http",
            format!("the listener task failed: {error}"),
        )),
    }
}
