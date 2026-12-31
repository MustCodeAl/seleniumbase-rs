//! Model Context Protocol servers for browser automation and for developing
//! with this library.
//!
//! Two browser servers expose SeleniumBase to an MCP client, each over one shared
//! browser session:
//!
//! - [`cdp`]: the Pure CDP engine ([`sb_cdp`](crate::sb_cdp)), which drives
//!   Chrome directly without a WebDriver.
//! - [`sb`]: the full WebDriver `SB()` toolset (a strict superset of upstream's
//!   `Driver()` toolset), with the stealth tools.
//!
//! A third server, [`dev`], starts no browser. It helps with the library, the
//! `sbrs` command line, and diagnosing problems; load it next to either
//! browser server.
//!
//! A server is a [`Host`]: a list of [`ToolDef`]s plus the session they share.
//! Tool failures are returned to the model as error results it can act on,
//! not as protocol errors: a [`FailureReport`] says what failed, what was
//! tried, what the page looked like, and which tools to try next.
//!
//! ```no_run
//! # async fn run() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! use seleniumbase_rs::mcp;
//!
//! mcp::serve(mcp::Profile::Cdp).await?;
//! # Ok(())
//! # }
//! ```

#[path = "runtime/ctx.rs"]
mod ctx;
mod devtools;
#[cfg(feature = "plugin-imap")]
#[path = "tools/email.rs"]
mod email;
#[path = "tools/export.rs"]
mod export;
#[path = "state/failure.rs"]
mod failure;

#[path = "runtime/host/mod.rs"]
mod host;
#[path = "runtime/http/mod.rs"]
mod http;
#[path = "state/journal.rs"]
mod journal;
#[path = "tools/modern.rs"]
mod modern;
#[path = "tools/network_watch.rs"]
mod network_watch;
#[path = "state/pagetools.rs"]
mod pagetools;
#[path = "tools/sb_modern.rs"]
mod sb_modern;

#[path = "runtime/progress.rs"]
mod progress;
#[path = "state/prompts.rs"]
mod prompts;
#[path = "state/refs.rs"]
mod refs;
#[path = "state/resources/mod.rs"]
mod resources;
#[path = "runtime/schema.rs"]
mod schema;
#[path = "runtime/settings.rs"]
mod settings;
#[path = "runtime/support.rs"]
mod support;
#[path = "runtime/tool.rs"]
mod tool;
#[path = "runtime/tool_def.rs"]
mod tool_def;

pub mod cdp;
#[cfg(feature = "mcp-client")]
pub mod client;

pub mod dev;
#[path = "runtime/router.rs"]
pub mod router;
pub mod sb;
#[path = "tools/stealth.rs"]
mod stealth;

pub use ctx::{Ctx, Session, Started};
pub use failure::FailureReport;
pub use host::{Host, UNTRUSTED_META_KEY, UNTRUSTED_NOTICE};
pub use http::{
    DEFAULT_IDLE, DEFAULT_LISTEN, DEFAULT_MAX_SESSIONS, DEFAULT_PATH, HttpOptions,
    HttpOptionsBuilder, HttpServer, TOKEN_VAR, generate_token, serve_http,
};
pub use progress::{Progress, ProgressSink, ProgressUpdate};
pub use prompts::{PromptArg, PromptDef, Render};
pub use resources::{
    JOURNAL_URI, MAX_OUTPUT_BYTES, OUTPUT_TEMPLATE, PAGE_SNAPSHOT_URI, PAGE_TEXT_URI, ResourceBody,
    ResourceDef, ResourceError, ResourceFuture, SESSION_URI,
};
pub use router::{ComposedHost, RouterExt, compose_routers, router_for_host};
pub use schema::{Prop, Schema};
/// The type of the bearer token (`HttpOptions::token`, `generate_token`,
/// `client::Target::Http`) and the trait whose `expose_secret` reads it.
pub use secrecy::{ExposeSecret, SecretString};
pub use settings::{Closeable, OUTPUT_DIR_VAR, Profile, Settings, SettingsBuilder};
pub use tool::{Args, Effect, Output, ToolError};
pub use tool_def::{ToolDef, ToolFuture};

use std::time::Duration;

use rmcp::serve_server;
use rmcp::service::{QuitReason, RoleServer};
use rmcp::transport::IntoTransport;
use rmcp::transport::io::stdio;
use tracing::{info, warn};

use crate::common::shutdown::{
    Outcome, Shutdown, cleanup_within, drain_cleanups, timeout_from_env,
};
use crate::error::SeleniumBaseError;

/// Runs the chosen server over stdio until the client disconnects or the
/// process is sent SIGINT or SIGTERM, then closes the browser.
///
/// A signal ends the server cleanly, with `Ok(())`: the client's session is
/// closed, the browser is closed within the grace period (see
/// [`timeout_from_env`]), and the caller can exit.
///
/// # Errors
///
/// Returns [`ErrorKind::Mcp`](crate::ErrorKind::Mcp) if the transport fails to start or
/// breaks, and [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) if the signal handlers
/// cannot be installed.
pub async fn serve(profile: Profile) -> Result<(), SeleniumBaseError> {
    serve_with(profile, Settings::from_env()).await
}

/// [`serve`] with `settings` instead of the ones the environment gives, such
/// as the plugins the operator chose
/// ([`SettingsBuilder::plugin_selection`]).
///
/// # Errors
///
/// As [`serve`].
pub async fn serve_with(profile: Profile, settings: Settings) -> Result<(), SeleniumBaseError> {
    let result = match profile {
        Profile::Cdp => run(cdp::host(settings)).await,
        Profile::Sb => run(sb::host(settings)).await,
        Profile::Dev => run(dev::host(settings)).await,
    };
    // A `Drop` somewhere may have started its own cleanup; let it finish.
    drain_cleanups(timeout_from_env()).await;
    result
}

async fn run<S>(host: Host<S>) -> Result<(), SeleniumBaseError>
where
    S: Closeable,
{
    // Installed before anything starts: from here a SIGTERM no longer ends the
    // process by itself, so every wait below also listens for it.
    let shutdown = Shutdown::install()?;
    // The server's state machine is large; keep it off the caller's stack.
    Box::pin(run_on(host, stdio(), shutdown, timeout_from_env())).await
}

/// Serves `host` over `transport` until the client disconnects or `shutdown`
/// fires, then closes the browser, giving it `grace` to do so.
async fn run_on<S, T, E, A>(
    host: Host<S>,
    transport: T,
    mut shutdown: Shutdown,
    grace: Duration,
) -> Result<(), SeleniumBaseError>
where
    S: Closeable,
    T: IntoTransport<RoleServer, E, A>,
    E: std::error::Error + Send + Sync + 'static,
{
    let failed =
        |error: &dyn std::fmt::Display| SeleniumBaseError::mcp(host.name(), error.to_string());

    let running = match shutdown.race(serve_server(host.clone(), transport)).await {
        Outcome::Completed(started) => started.map_err(|e| failed(&e))?,
        Outcome::Interrupted(signal) => {
            info!(%signal, server = host.name(), "stopping before a client connected");
            close_browser(&host, grace).await;
            return Ok(());
        }
    };

    let cancel = running.cancellation_token();
    let waiting = running.waiting();
    tokio::pin!(waiting);
    let outcome = match shutdown.race(&mut waiting).await {
        Outcome::Completed(outcome) => outcome,
        Outcome::Interrupted(signal) => {
            info!(%signal, server = host.name(), "stopping the server");
            cancel.cancel();
            // Cancelling ends the service loop; the bound is for a loop that
            // is stuck behind a tool call.
            if let Ok(outcome) = tokio::time::timeout(grace, &mut waiting).await {
                outcome
            } else {
                warn!(server = host.name(), "the server did not stop in time");
                Ok(QuitReason::Cancelled)
            }
        }
    };
    close_browser(&host, grace).await;
    outcome.map(drop).map_err(|e| failed(&e))
}

/// Closes the shared browser, if there is one, but never takes longer than
/// `grace`: a tool call that holds the session must not keep the process up.
async fn close_browser<S: Closeable>(host: &Host<S>, grace: Duration) {
    cleanup_within(grace, host.shutdown()).await;
}

#[cfg(test)]
mod tests {
    use std::future::pending;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

    use super::*;
    use crate::common::shutdown::Signal;

    /// A browser stand-in that notes when it was closed.
    #[derive(Debug)]
    struct Browser {
        closed: Arc<AtomicBool>,
    }

    impl Closeable for Browser {
        async fn close(self) {
            self.closed.store(true, Ordering::SeqCst);
        }
    }

    /// A browser that never finishes closing.
    #[derive(Debug)]
    struct StuckBrowser;

    impl Closeable for StuckBrowser {
        async fn close(self) {
            pending::<()>().await;
        }
    }

    async fn host_with<S: Closeable>(session: S) -> Host<S> {
        let host = Host::new(
            "test",
            "a server for tests",
            Vec::new(),
            Settings::new("out"),
        );
        host.ctx()
            .start(async { Ok(session) })
            .await
            .expect("seed the session");
        host
    }

    async fn send(client: &mut DuplexStream, line: &str) {
        client
            .write_all(line.as_bytes())
            .await
            .expect("write bytes to stream");
        client
            .write_all(b"\n")
            .await
            .expect("write bytes to stream");
    }

    /// Reads from the server until it has sent a full line.
    async fn read_line(client: &mut DuplexStream) -> String {
        let mut line = Vec::new();
        let mut byte = [0_u8; 1];
        loop {
            client
                .read_exact(&mut byte)
                .await
                .expect("read exact bytes");
            if byte[0] == b'\n' {
                return String::from_utf8(line).expect("decode UTF-8");
            }
            line.push(byte[0]);
        }
    }

    /// Performs the MCP `initialize` handshake as a client.
    async fn handshake(client: &mut DuplexStream) {
        send(
            client,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#,
        )
        .await;
        let reply = read_line(client).await;
        assert!(reply.contains("\"result\""), "unexpected reply: {reply}");
        send(
            client,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        )
        .await;
    }

    #[tokio::test]
    async fn a_signal_while_a_client_is_connected_closes_the_browser() {
        let closed = Arc::new(AtomicBool::new(false));
        let host = host_with(Browser {
            closed: Arc::clone(&closed),
        })
        .await;
        let (server_end, mut client) = tokio::io::duplex(8192);
        let (shutdown, trigger) = Shutdown::manual();

        let (result, ()) = tokio::join!(
            run_on(host, server_end, shutdown, Duration::from_secs(10)),
            async {
                handshake(&mut client).await;
                trigger.fire(Signal::Terminate);
            }
        );

        assert!(result.is_ok(), "{result:?}");
        assert!(closed.load(Ordering::SeqCst), "the browser was left open");
    }

    #[tokio::test]
    async fn a_signal_before_any_client_connects_still_closes_the_browser() {
        let closed = Arc::new(AtomicBool::new(false));
        let host = host_with(Browser {
            closed: Arc::clone(&closed),
        })
        .await;
        let (server_end, _client) = tokio::io::duplex(8192);
        let (shutdown, trigger) = Shutdown::manual();
        trigger.fire(Signal::Interrupt);

        let result = Box::pin(run_on(host, server_end, shutdown, Duration::from_secs(10))).await;

        assert!(result.is_ok(), "{result:?}");
        assert!(closed.load(Ordering::SeqCst), "the browser was left open");
    }

    #[tokio::test]
    async fn a_client_that_disconnects_still_closes_the_browser() {
        let closed = Arc::new(AtomicBool::new(false));
        let host = host_with(Browser {
            closed: Arc::clone(&closed),
        })
        .await;
        let (server_end, mut client) = tokio::io::duplex(8192);
        // Keep the trigger alive so only the disconnect can end the server.
        let (shutdown, _trigger) = Shutdown::manual();

        let (result, ()) = tokio::join!(
            run_on(host, server_end, shutdown, Duration::from_secs(10)),
            async {
                handshake(&mut client).await;
                drop(client);
            }
        );

        assert!(result.is_ok(), "{result:?}");
        assert!(closed.load(Ordering::SeqCst), "the browser was left open");
    }

    #[tokio::test(start_paused = true)]
    async fn a_browser_that_will_not_close_does_not_hold_up_shutdown() {
        let host = host_with(StuckBrowser).await;
        let (server_end, _client) = tokio::io::duplex(8192);
        let (shutdown, trigger) = Shutdown::manual();
        trigger.fire(Signal::Terminate);
        let started = tokio::time::Instant::now();

        let result = Box::pin(run_on(host, server_end, shutdown, Duration::from_secs(7))).await;

        assert!(result.is_ok(), "{result:?}");
        assert_eq!(started.elapsed(), Duration::from_secs(7));
    }

    /// The `dev` server over the protocol, as `serve` runs it, with nothing to
    /// close: a client lists its tools, calls one and goes away.
    #[tokio::test]
    async fn the_dev_server_lists_its_tools_and_answers_a_call_over_the_protocol() {
        let host = dev::host(Settings::new("out"));
        let expected: Vec<&str> = host.tool_names();
        let (server_end, mut client) = tokio::io::duplex(1 << 20);
        let (shutdown, _trigger) = Shutdown::manual();

        let (result, ()) = tokio::join!(
            run_on(host, server_end, shutdown, Duration::from_secs(10)),
            async {
                handshake(&mut client).await;
                send(
                    &mut client,
                    r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
                )
                .await;
                let listed: serde_json::Value =
                    serde_json::from_str(&read_line(&mut client).await).expect("parse JSON string");
                let names: Vec<&str> = listed["result"]["tools"]
                    .as_array()
                    .expect("JSON value should be an array")
                    .iter()
                    .map(|tool| {
                        tool["name"]
                            .as_str()
                            .expect("JSON value should be a string")
                    })
                    .collect();
                assert_eq!(names, expected);
                assert_eq!(names.len(), 14);

                send(
                    &mut client,
                    r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"find_api","arguments":{"query":"save_screenshot","limit":2}}}"#,
                )
                .await;
                let called: serde_json::Value =
                    serde_json::from_str(&read_line(&mut client).await).expect("parse JSON string");
                assert_ne!(
                    called["result"]["isError"],
                    serde_json::json!(true),
                    "{called}"
                );
                let text = called["result"]["content"][0]["text"]
                    .as_str()
                    .expect("JSON value should be a string");
                assert!(text.contains("\"name\": \"save_screenshot\""), "{text}");

                send(
                    &mut client,
                    r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"click_element","arguments":{}}}"#,
                )
                .await;
                let missing: serde_json::Value =
                    serde_json::from_str(&read_line(&mut client).await).expect("parse JSON string");
                assert!(
                    missing["error"]["message"]
                        .as_str()
                        .is_some_and(|message| message.starts_with("unknown tool: click_element"))
                );
                drop(client);
            }
        );

        assert!(result.is_ok(), "{result:?}");
    }
}
