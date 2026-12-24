//! Streamable HTTP listener and graceful browser shutdown over `actix-web`.

use std::fmt;
use std::io;
use std::net::{SocketAddr, TcpListener as StdTcpListener};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use actix_web::body::BoxBody;
use actix_web::dev::{Server, ServiceRequest, ServiceResponse};
use actix_web::http::StatusCode;
use actix_web::middleware::{Next, from_fn};
use futures_util::future::join_all;
use rmcp_actix_web::transport::{CancellationToken, LocalSessionManager, StreamableHttpService};
use tokio::net::TcpListener;
use tracing::{info, warn};

use super::HttpOptions;
use super::gate::{Gate, error_response, refuse, starts_session};
use super::session::{Registry, Session};
use crate::common::shutdown::{Shutdown, cleanup_within, drain_cleanups, timeout_from_env};
use crate::error::SeleniumBaseError;
use crate::mcp::ctx::{Closeable, Profile, Settings};
use crate::mcp::host::Host;
use crate::mcp::{cdp, dev, driver, sb};

type Closing = Pin<Box<dyn Future<Output = ()> + Send>>;
type StartServer = Box<dyn FnOnce(StdTcpListener, Duration) -> io::Result<Server> + Send>;

/// What the server needs once it is running to stop its sessions.
struct Control {
    cancel: Box<dyn Fn() + Send + Sync>,
    close: Box<dyn Fn(Duration) -> Closing + Send + Sync>,
}

/// Shared state mounted into every Actix worker's `App`.
struct AppParts<S: Closeable> {
    mount_path: String,
    gate: Arc<Gate>,
    registry: Arc<Registry<S>>,
    http_service: StreamableHttpService<Session<S>, LocalSessionManager>,
}

/// A bound HTTP listener that has not started serving yet.
///
/// Binding first lets a caller learn the port (`--listen 127.0.0.1:0`) before
/// any request is handled.
pub struct HttpServer {
    listener: StdTcpListener,
    local: SocketAddr,
    name: &'static str,
    path: String,
    warning: Option<String>,
    start: StartServer,
    control: Control,
    grace: Duration,
}

const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<HttpServer>();
};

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
        let (listener, local) = bind_listener(options.listen).await?;

        let grace = timeout_from_env();
        let registry = Arc::new(Registry::<S>::new(options.max_sessions, grace));
        let mut sessions = LocalSessionManager::default();
        sessions.session_config.keep_alive = Some(options.idle);
        let cancellation = CancellationToken::new();

        let for_sessions = Arc::clone(&registry);
        let http_service = StreamableHttpService::builder()
            .service_factory(Arc::new(move || {
                // A new session gets a host of its own, so it has a browser of its own.
                let host = make_host();
                let id = for_sessions.admit(host.clone()).ok_or_else(|| {
                    io::Error::other(format!("too many sessions ({})", for_sessions.max()))
                })?;
                Ok(Session::new(host, id, Arc::clone(&for_sessions)))
            }))
            .session_manager(Arc::new(sessions))
            .stateful_mode(true)
            // The checks of `Gate` are the only ones: rmcp's own `Host` and
            // `Origin` lists would have to agree with them to the byte.
            .allowed_hosts(Vec::new())
            .allowed_origins(Vec::new())
            .cancellation_token(cancellation.clone())
            .build();

        let workers = options.max_sessions.clamp(1, 2);
        let parts = AppParts {
            mount_path: options.path.clone(),
            gate: Arc::new(Gate::new(&options, local)),
            registry: Arc::clone(&registry),
            http_service,
        };
        let start: StartServer = Box::new(move |std_listener, shutdown_grace| {
            build_actix_server(std_listener, shutdown_grace, workers, parts)
        });
        let control = Control {
            cancel: Box::new(move || cancellation.cancel()),
            close: Box::new(move |shutdown_grace| {
                let registry = Arc::clone(&registry);
                Box::pin(async move {
                    let hosts = registry.drain();
                    cleanup_within(shutdown_grace, async {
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
            start,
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
            start,
            control,
            grace,
            name,
            ..
        } = self;
        let server = (start)(listener, grace).map_err(|error| {
            SeleniumBaseError::mcp("http", format!("cannot start the HTTP server: {error:#}"))
                .with_source(error)
        })?;
        let handle = server.handle();
        let mut serving = tokio::spawn(server);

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
            let stop = handle.stop(true);
            if let Ok(ended) = tokio::time::timeout(grace, async {
                stop.await;
                (&mut serving).await
            })
            .await
            {
                listener_outcome(ended)
            } else {
                warn!(
                    server = name,
                    "connections did not close in time; dropping them"
                );
                if tokio::time::timeout(Duration::from_millis(100), handle.stop(false))
                    .await
                    .is_err()
                {
                    tracing::trace!(server = name, "forced HTTP server stop timed out");
                }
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
/// Logs the bound endpoint via `tracing` and closes every session's browser on
/// shutdown within the grace period of [`timeout_from_env`]. CLI entrypoints
/// that print a ready line on standard error use [`HttpServer::bind`] directly.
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
    info!(url = %server.url(), server = server.name(), "MCP HTTP server listening");
    server
        .serve(async move {
            let signal = signals.recv().await;
            info!(%signal, "received a signal");
        })
        .await
}

/// Binds the TCP socket ahead of serving so port `0` resolves before any request arrives.
async fn bind_listener(
    listen: SocketAddr,
) -> Result<(StdTcpListener, SocketAddr), SeleniumBaseError> {
    let listener = TcpListener::bind(listen).await.map_err(|error| {
        SeleniumBaseError::mcp("http", format!("cannot listen on {listen}: {error:#}"))
            .with_source(error)
    })?;
    let local = listener.local_addr().map_err(|error| {
        SeleniumBaseError::mcp("http", format!("cannot read the listen address: {error:#}"))
            .with_source(error)
    })?;
    let std_listener = listener.into_std().map_err(|error| {
        SeleniumBaseError::mcp(
            "http",
            format!("cannot prepare the listen socket: {error:#}"),
        )
        .with_source(error)
    })?;
    Ok((std_listener, local))
}

/// Maps the validated endpoint path to the prefix `rmcp-actix-web`'s scope expects.
fn mount_scope_path(path: &str) -> &str {
    if path == "/" { "" } else { path }
}

/// Starts the Actix Web HTTP server over an already-bound TCP listener.
fn build_actix_server<S: Closeable>(
    listener: StdTcpListener,
    grace: Duration,
    workers: usize,
    parts: AppParts<S>,
) -> io::Result<Server> {
    let AppParts {
        mount_path,
        gate,
        registry,
        http_service,
    } = parts;
    let shutdown_secs = grace.as_secs().max(1);
    actix_web::HttpServer::new(move || {
        let gate = Arc::clone(&gate);
        let registry = Arc::clone(&registry);
        let scope_path = mount_scope_path(&mount_path);
        actix_web::App::new()
            .wrap(from_fn(move |req: ServiceRequest, next: Next<BoxBody>| {
                let gate = Arc::clone(&gate);
                let registry = Arc::clone(&registry);
                async move { guard_request(req, next, &gate, &registry).await }
            }))
            .service(actix_web::web::scope(scope_path).service(http_service.clone().scope()))
    })
    .workers(workers)
    .disable_signals()
    .shutdown_timeout(shutdown_secs)
    .listen(listener)
    .map(actix_web::HttpServer::run)
}

/// Enforces the HTTP request gate and session cap before forwarding to the MCP service.
async fn guard_request<S: Closeable>(
    req: ServiceRequest,
    next: Next<BoxBody>,
    gate: &Gate,
    registry: &Registry<S>,
) -> Result<ServiceResponse<BoxBody>, actix_web::Error> {
    if let Err(refusal) = gate.check(req.path(), req.headers()) {
        let response = refuse(refusal, req.method());
        return Ok(req.into_response(response));
    }
    if starts_session(req.method(), req.headers()) && registry.is_full() {
        warn!(
            max = registry.max(),
            "refused a new MCP session: too many sessions"
        );
        let response = error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            &format!("too many sessions ({})", registry.max()),
        );
        return Ok(req.into_response(response));
    }
    next.call(req).await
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
