//! Hierarchical MCP router composition built on `rmcp-router`.
//!
//! Callers embedding a `seleniumbase-rs` [`Host`] alongside their own tools can
//! adapt the host into an [`McpRouter`] via [`router_for_host`], compose
//! multiple routers under namespaces with [`compose_routers`] or [`RouterExt`],
//! and wrap the compiled [`McpServer`] with [`ComposedHost`] to retain the
//! host's resources, prompts, and browser shutdown lifecycle.

use std::fmt;
use std::sync::Arc;

use rmcp::handler::server::ServerHandler;
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, ErrorData, GetPromptRequestParams, GetPromptResponse,
    ListPromptsResult, ListResourceTemplatesResult, ListResourcesResult, ListToolsResult,
    PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse, ServerConfig,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp_router::RouterRoute;
pub use rmcp_router::{
    ConflictPolicy, McpRouter, McpServer, RouterError, RouterManifest, Separator,
};

use super::Closeable;
use super::host::Host;
use crate::error::SeleniumBaseError;

/// Adapts every tool registered on `host` into a composable [`McpRouter`].
///
/// Each generated route dispatches back to [`Host`] using the tool's original
/// name, so nesting the returned router under a namespace prefix or changing
/// its [`Separator`] preserves ref resolution, progress notifications, journal
/// recording, failure probes, and untrusted-output wrapping.
///
/// # Errors
///
/// Returns [`ErrorKind::Mcp`](crate::ErrorKind::Mcp) if any tool name on `host`
/// fails `rmcp-router` segment validation or collides under the router's
/// conflict policy.
pub fn router_for_host<S: Send + 'static>(
    host: &Host<S>,
) -> Result<McpRouter<()>, SeleniumBaseError> {
    let info = host.get_info();
    let mut router = McpRouter::<()>::new().server_info(info.server_info);
    if let Some(instructions) = info.instructions {
        router = router.instructions(instructions);
    }

    for tool in host.describe_tools() {
        let tool_name: Arc<str> = Arc::from(tool.name.as_ref());
        let route_name = Arc::clone(&tool_name);
        let host_for_tool = Host::clone(host);
        let route = ToolRoute::<()>::new_dyn(tool, move |ctx: ToolCallContext<'_, ()>| {
            let host = host_for_tool.clone();
            let mut params = CallToolRequestParams::new(tool_name.as_ref().to_owned());
            params.arguments = ctx.arguments;
            params.input_responses = ctx.input_responses;
            params.request_state = ctx.request_state;
            let request_context = ctx.request_context;
            Box::pin(async move { host.call_tool(params, request_context).await })
        });
        router = router
            .try_route(
                route_name.as_ref(),
                RouterRoute {
                    route,
                    exposure: None,
                    search_keywords: Vec::new(),
                },
            )
            .map_err(|error| map_router_error(host.name(), error))?;
    }

    Ok(router)
}

/// Composes `namespaces` into `base`, nesting non-empty prefixes and merging empty ones.
///
/// Each `(namespace, sub_router)` pair is mounted in iteration order. An empty
/// namespace string merges `sub_router` at the root via [`McpRouter::try_merge`];
/// any non-empty dot-separated namespace mounts it via [`McpRouter::try_nest`].
///
/// # Errors
///
/// Returns [`ErrorKind::Mcp`](crate::ErrorKind::Mcp) if a namespace segment is
/// invalid or two routes collide under `base`'s [`ConflictPolicy`].
pub fn compose_routers<N, I>(
    base: McpRouter<()>,
    namespaces: I,
) -> Result<McpRouter<()>, SeleniumBaseError>
where
    N: AsRef<str>,
    I: IntoIterator<Item = (N, McpRouter<()>)>,
{
    let mut router = base;
    for (namespace, sub) in namespaces {
        let prefix = namespace.as_ref();
        router = if prefix.is_empty() {
            router
                .try_merge(sub)
                .map_err(|error| map_router_error("router", error))?
        } else {
            router
                .try_nest(prefix, sub)
                .map_err(|error| map_router_error("router", error))?
        };
    }
    Ok(router)
}

/// Extension methods for mounting a `seleniumbase-rs` [`Host`] onto an [`McpRouter`].
pub trait RouterExt: Sized {
    /// Merges all tools from `host` at the root of this router.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Mcp`](crate::ErrorKind::Mcp) if any tool name on
    /// `host` is invalid or collides with an existing route.
    fn try_merge_host<S: Send + 'static>(self, host: Host<S>) -> Result<Self, SeleniumBaseError>;

    /// Nests all tools from `host` under the dot-separated `namespace` prefix.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Mcp`](crate::ErrorKind::Mcp) if `namespace` or any
    /// tool name on `host` is invalid, or if a flattened route collides with an
    /// existing route.
    fn try_nest_host<S: Send + 'static>(
        self,
        namespace: impl AsRef<str>,
        host: Host<S>,
    ) -> Result<Self, SeleniumBaseError>;
}

impl RouterExt for McpRouter<()> {
    fn try_merge_host<S: Send + 'static>(self, host: Host<S>) -> Result<Self, SeleniumBaseError> {
        let name = host.name();
        let host_router = router_for_host(&host)?;
        self.try_merge(host_router)
            .map_err(|error| map_router_error(name, error))
    }

    fn try_nest_host<S: Send + 'static>(
        self,
        namespace: impl AsRef<str>,
        host: Host<S>,
    ) -> Result<Self, SeleniumBaseError> {
        let name = host.name();
        let host_router = router_for_host(&host)?;
        self.try_nest(namespace, host_router)
            .map_err(|error| map_router_error(name, error))
    }
}

struct ComposedInner<S> {
    host: Host<S>,
    server: McpServer<()>,
    config: ServerConfig,
}

/// An `rmcp` [`ServerHandler`] pairing a composed [`McpServer`] with a [`Host`].
///
/// Tool discovery and execution go through the compiled [`McpServer`] (including
/// any nested namespaces, custom routes, middleware, and fallbacks), while
/// resources, prompts, and browser shutdown delegate to `Host<S>`.
pub struct ComposedHost<S> {
    inner: Arc<ComposedInner<S>>,
}

const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<ComposedHost<()>>();
};

impl<S> Clone for ComposedHost<S> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<S> fmt::Debug for ComposedHost<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComposedHost")
            .field("host", &self.inner.host)
            .field("routes", &self.inner.server.manifest().routes.len())
            .finish_non_exhaustive()
    }
}

impl<S: Send + 'static> ComposedHost<S> {
    /// Compiles `router` and pairs its tool server with `host`'s resources and prompts.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Mcp`](crate::ErrorKind::Mcp) if compiling `router`
    /// fails validation (for example, an invalid separator, ambiguous fallback,
    /// or flattened tool name longer than 128 bytes).
    pub fn try_new(host: Host<S>, router: McpRouter<()>) -> Result<Self, SeleniumBaseError> {
        let server = router
            .try_into_server()
            .map_err(|error| map_router_error(host.name(), error))?;
        let host_info = host.get_info();
        let mut config = server.server_config().clone();
        config.capabilities.resources = host_info.capabilities.resources;
        config.capabilities.prompts = host_info.capabilities.prompts;
        Ok(Self {
            inner: Arc::new(ComposedInner {
                host,
                server,
                config,
            }),
        })
    }

    /// The underlying [`Host`] whose resources, prompts, and session this server shares.
    #[must_use]
    pub fn host(&self) -> &Host<S> {
        &self.inner.host
    }

    /// The compiled [`McpServer`] serving composed tools.
    #[must_use]
    pub fn server(&self) -> &McpServer<()> {
        &self.inner.server
    }

    /// The read-only [`RouterManifest`] describing every composed group and tool route.
    #[must_use]
    pub fn manifest(&self) -> &RouterManifest {
        self.inner.server.manifest()
    }
}

impl<S: Closeable> ComposedHost<S> {
    /// Releases the underlying [`Host`]'s browser session, if one is running.
    pub async fn shutdown(&self) {
        self.inner.host.shutdown().await;
    }
}

impl<S: Send + 'static> ServerHandler for ComposedHost<S> {
    fn get_info(&self) -> ServerConfig {
        self.inner.config.clone()
    }

    fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + '_ {
        self.inner.server.list_tools(request, context)
    }

    fn list_resources(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListResourcesResult, ErrorData>> + '_ {
        self.inner.host.list_resources(request, context)
    }

    fn list_resource_templates(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListResourceTemplatesResult, ErrorData>> + '_ {
        self.inner.host.list_resource_templates(request, context)
    }

    fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ReadResourceResponse, ErrorData>> + '_ {
        self.inner.host.read_resource(request, context)
    }

    fn list_prompts(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListPromptsResult, ErrorData>> + '_ {
        self.inner.host.list_prompts(request, context)
    }

    fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<GetPromptResponse, ErrorData>> + '_ {
        self.inner.host.get_prompt(request, context)
    }

    fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<CallToolResponse, ErrorData>> + '_ {
        self.inner.server.call_tool(request, context)
    }
}

fn map_router_error(server: &'static str, error: RouterError) -> SeleniumBaseError {
    SeleniumBaseError::mcp(server, format!("MCP router error: {error}")).with_source(error)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use rmcp::model::{JsonObject, Tool};
    use rmcp::serve_server;
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

    use super::*;
    use crate::error::ErrorKind;
    use crate::mcp::resources::{ResourceBody, ResourceDef};
    use crate::mcp::schema::{Prop, Schema};
    use crate::mcp::tool::{Args, Effect, Output};
    use crate::mcp::{Ctx, Settings, ToolDef};

    #[derive(Debug)]
    struct StandIn {
        closed: Arc<AtomicBool>,
    }

    impl Closeable for StandIn {
        async fn close(self) {
            self.closed.store(true, Ordering::SeqCst);
        }
    }

    fn sample_host() -> Host<StandIn> {
        let echo = ToolDef::new(
            "echo",
            "Echo",
            "Echoes a message.",
            Effect::Inspect,
            Schema::new().required("msg", Prop::string("Message to echo")),
            |_ctx: Ctx<StandIn>, args: Args| async move {
                let msg = args.str("msg")?.to_owned();
                Ok(Output::Json(json!({ "echoed": msg })))
            },
        );
        let note = ResourceDef::fixed(
            "sbrs://test/note",
            "note",
            "Test note",
            "A fixed test resource.",
            "text/plain",
            |_ctx: Ctx<StandIn>| async { Ok(ResourceBody::text("hello resource", "text/plain")) },
        );
        Host::new(
            "sample-host",
            "Sample host instructions.",
            vec![echo],
            Settings::new("out"),
        )
        .resources(vec![note])
    }

    fn ping_router() -> McpRouter<()> {
        let ping = Tool::new("ping", "Health check", Arc::new(JsonObject::new()));
        McpRouter::new().route("ping", (ping, || async { "pong".to_owned() }))
    }

    async fn send_line(client: &mut DuplexStream, line: &str) {
        client
            .write_all(line.as_bytes())
            .await
            .expect("write bytes to stream");
        client
            .write_all(b"\n")
            .await
            .expect("write bytes to stream");
    }

    async fn read_json(client: &mut DuplexStream) -> Value {
        let mut line = Vec::new();
        let mut byte = [0_u8; 1];
        loop {
            client
                .read_exact(&mut byte)
                .await
                .expect("read exact bytes");
            if byte[0] == b'\n' {
                let text = String::from_utf8(line).expect("decode UTF-8");
                return serde_json::from_str(&text).expect("parse JSON string");
            }
            line.push(byte[0]);
        }
    }

    #[test]
    fn router_for_host_exposes_host_tools_and_metadata() {
        let host = sample_host();
        let router = router_for_host(&host).expect("host router builds");
        let manifest = router.manifest();
        assert_eq!(manifest.routes.len(), 1);
        assert_eq!(manifest.routes[0].path, "echo");

        let server = router.try_into_server().expect("server builds");
        let info = server.get_info();
        assert_eq!(info.server_info.name, "sample-host");
        assert_eq!(
            info.instructions.as_deref(),
            Some("Sample host instructions.")
        );
    }

    #[test]
    fn compose_routers_and_router_ext_nest_merge_and_reject_conflicts() {
        let host = sample_host();
        let combined = McpRouter::new()
            .try_nest_host("browser", host.clone())
            .expect("nest host");
        let combined = compose_routers(combined, [("custom", ping_router())])
            .expect("compose custom namespace")
            .separator(Separator::Underscore);

        let manifest = combined.manifest();
        let paths: Vec<&str> = manifest
            .routes
            .iter()
            .map(|route| route.path.as_str())
            .collect();
        assert_eq!(paths, vec!["browser_echo", "custom_ping"]);

        let duplicate = McpRouter::new()
            .try_merge_host(host.clone())
            .expect("first merge")
            .try_merge_host(host)
            .err()
            .expect("duplicate host tools fail under ConflictPolicy::Fail");
        assert!(matches!(duplicate.kind(), ErrorKind::Mcp { .. }));

        let bad_ns = compose_routers(McpRouter::new(), [("bad space", ping_router())])
            .err()
            .expect("invalid namespace segment fails");
        assert!(matches!(bad_ns.kind(), ErrorKind::Mcp { .. }));
    }

    #[tokio::test]
    async fn composed_host_dispatches_nested_host_tools_custom_tools_and_resources() {
        let closed = Arc::new(AtomicBool::new(false));
        let host = sample_host();
        host.ctx()
            .start({
                let closed = Arc::clone(&closed);
                async move { Ok(StandIn { closed }) }
            })
            .await
            .expect("seed stand-in session");

        let router = McpRouter::new()
            .try_nest_host("browser", host.clone())
            .expect("nest host");
        let router = compose_routers(router, [("custom", ping_router())]).expect("compose custom");
        let composed = ComposedHost::try_new(host, router).expect("composed host builds");
        assert_eq!(composed.manifest().routes.len(), 2);

        let (server_io, mut client_io) = tokio::io::duplex(65536);
        let server_task = tokio::spawn({
            let composed = composed.clone();
            async move {
                let running = serve_server(composed, server_io).await.expect("serve");
                let _ = running.waiting().await;
            }
        });

        send_line(
            &mut client_io,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"router-test","version":"0"}}}"#,
        )
        .await;
        let init = read_json(&mut client_io).await;
        assert!(
            init["result"]["capabilities"].get("tools").is_some(),
            "{init}"
        );
        assert!(
            init["result"]["capabilities"].get("resources").is_some(),
            "{init}"
        );

        send_line(
            &mut client_io,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        )
        .await;

        send_line(
            &mut client_io,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
        )
        .await;
        let listed = read_json(&mut client_io).await;
        let names: Vec<_> = listed["result"]["tools"]
            .as_array()
            .expect("tools array")
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        assert_eq!(names, vec!["browser.echo", "custom.ping"]);

        send_line(
            &mut client_io,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"browser.echo","arguments":{"msg":"hello"}}}"#,
        )
        .await;
        let echoed = read_json(&mut client_io).await;
        assert_eq!(
            echoed["result"]["structuredContent"]["echoed"],
            json!("hello"),
            "{echoed}"
        );

        send_line(
            &mut client_io,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"custom.ping","arguments":{}}}"#,
        )
        .await;
        let pong = read_json(&mut client_io).await;
        assert_eq!(
            pong["result"]["content"][0]["text"],
            json!("pong"),
            "{pong}"
        );

        send_line(
            &mut client_io,
            r#"{"jsonrpc":"2.0","id":5,"method":"resources/list","params":{}}"#,
        )
        .await;
        let resources = read_json(&mut client_io).await;
        assert_eq!(
            resources["result"]["resources"][0]["uri"],
            json!("sbrs://test/note"),
            "{resources}"
        );

        drop(client_io);
        let _ = server_task.await;
        composed.shutdown().await;
        assert!(closed.load(Ordering::SeqCst), "host session was closed");
    }
}
