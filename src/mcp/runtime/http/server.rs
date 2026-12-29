//! Streamable HTTP listener and graceful browser shutdown over `axum`.

use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::join_all;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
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

/// What the server needs once it is running to stop its sessions.
struct Control {
    cancel: Box<dyn Fn() + Send + Sync>,
    close: Box<dyn Fn(Duration) -> Closing + Send + Sync>,
}

/// What every request needs: the checks, the live sessions, and the MCP service.
struct App<S: Closeable> {
    gate: Gate,
    registry: Arc<Registry<S>>,
    service: StreamableHttpService<Session<S>, LocalSessionManager>,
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
                    io::Error::other(format!("too many sessions ({})", for_sessions.max()))
                })?;
                Ok(Session::new(host, id, Arc::clone(&for_sessions)))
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
async fn bind_listener(listen: SocketAddr) -> Result<(TcpListener, SocketAddr), SeleniumBaseError> {
    let listener = TcpListener::bind(listen).await.map_err(|error| {
        SeleniumBaseError::mcp("http", format!("cannot listen on {listen}: {error:#}"))
            .with_source(error)
    })?;
    let local = listener.local_addr().map_err(|error| {
        SeleniumBaseError::mcp("http", format!("cannot read the listen address: {error:#}"))
            .with_source(error)
    })?;
    Ok((listener, local))
}

/// Answers one request: turns it away at the gate or hands it to `rmcp`'s HTTP service.
async fn handle<S: Closeable>(State(app): State<Arc<App<S>>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(refusal) = app.gate.check(parts.uri.path(), &parts.headers) {
        return refuse(refusal, &parts.method);
    }
    if starts_session(&parts.method, &parts.headers) && app.registry.is_full() {
        warn!(
            max = app.registry.max(),
            "refused a new MCP session: too many sessions"
        );
        return error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            &format!("too many sessions ({})", app.registry.max()),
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
