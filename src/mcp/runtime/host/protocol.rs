//! MCP protocol handler (`ServerHandler`) and wire serialization helpers for [`Host`].

use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    GetPromptRequestParams, GetPromptResponse, GetPromptResult, Implementation, ListPromptsResult,
    ListResourceTemplatesResult, ListResourcesResult, ListToolsResult, MetaObject,
    PaginatedRequestParams, Prompt, PromptsCapability, ReadResourceRequestParams,
    ReadResourceResponse, ReadResourceResult, Resource, ResourceContents, ResourceTemplate,
    ResourcesCapability, ServerCapabilities, ServerConfig,
};
use rmcp::service::{RequestContext, RoleServer};
use serde_json::{Map, Value};

use super::{ENABLE_TOOLS_NAME, Host, UNTRUSTED_META_KEY, UNTRUSTED_NOTICE};
use crate::error::closest_match;
use crate::mcp::ToolDef;
use crate::mcp::failure::FailureReport;
use crate::mcp::progress::ProgressSink;
use crate::mcp::prompts::PromptDef;
use crate::mcp::resources::{ResourceBody, ResourceError};
use crate::mcp::tool::{Output, ToolError};

impl<S: Send + 'static> Host<S> {
    /// The prompts, as `prompts/list` shows them.
    fn describe_prompts(&self) -> Vec<Prompt> {
        self.shared
            .prompts
            .iter()
            .map(PromptDef::to_prompt)
            .collect()
    }

    /// The messages of the prompt `request` asks for.
    fn render_prompt(
        &self,
        request: &GetPromptRequestParams,
    ) -> Result<GetPromptResult, ErrorData> {
        let def = self
            .shared
            .prompts
            .iter()
            .find(|def| def.name() == request.name)
            .ok_or_else(|| {
                let known: Vec<_> = self.shared.prompts.iter().map(PromptDef::name).collect();
                ErrorData::invalid_params(
                    format!(
                        "unknown prompt: {}; known: {}",
                        request.name,
                        known.join(", ")
                    ),
                    None,
                )
            })?;
        let arguments = request.arguments.clone().unwrap_or_default();
        let messages = def
            .render(&arguments)
            .map_err(|error| ErrorData::invalid_params(format!("{error:#}"), None))?;
        Ok(GetPromptResult::new(messages).with_description(def.description()))
    }

    /// What the server announces at the start: tools always, and resources
    /// only when it has some.
    fn capabilities(&self) -> ServerCapabilities {
        let mut builder = ServerCapabilities::builder().enable_tools();
        if !self.shared.all_tools_visible && !self.shared.available_groups.is_empty() {
            builder = builder.enable_tool_list_changed();
        }
        let mut capabilities = builder.build();
        if !self.shared.prompts.is_empty() {
            capabilities.prompts = Some(PromptsCapability::default());
        }

        if !self.shared.resources.is_empty() {
            capabilities.resources = Some(ResourcesCapability::default());
        }
        capabilities
    }

    /// The single resources, as `resources/list` shows them.
    fn describe_resources(&self) -> Vec<Resource> {
        let mut listed = Vec::new();
        for def in self
            .shared
            .resources
            .iter()
            .filter(|def| !def.is_template())
        {
            listed.push(
                Resource::new(def.uri(), def.name())
                    .with_title(def.title())
                    .with_description(def.description())
                    .with_mime_type(def.mime_type()),
            );
        }
        listed
    }

    /// The URI templates, as `resources/templates/list` shows them.
    fn describe_resource_templates(&self) -> Vec<ResourceTemplate> {
        let mut listed = Vec::new();
        for def in self.shared.resources.iter().filter(|def| def.is_template()) {
            listed.push(
                ResourceTemplate::new(def.uri(), def.name())
                    .with_title(def.title())
                    .with_description(def.description()),
            );
        }
        listed
    }

    /// Reads the resource at `uri`: a single resource first, then the
    /// template whose prefix the URI starts with.
    async fn read_resource_at(&self, uri: &str) -> Result<ReadResourceResult, ErrorData> {
        let resources = &self.shared.resources;
        let def = resources
            .iter()
            .find(|def| !def.is_template() && def.serves(uri))
            .or_else(|| {
                resources
                    .iter()
                    .find(|def| def.is_template() && def.serves(uri))
            })
            .ok_or_else(|| {
                ErrorData::resource_not_found(
                    format!("no resource at {uri}"),
                    Some(serde_json::json!({ "uri": uri })),
                )
            })?;
        let body = def
            .read(self.shared.ctx.clone(), uri)
            .await
            .map_err(|error| resource_error(error, uri))?;
        let contents = match body {
            ResourceBody::Text { text, mime_type } => {
                ResourceContents::text(text, uri).with_mime_type(mime_type)
            }
            ResourceBody::Blob { bytes, mime_type } => {
                ResourceContents::blob(ResourceBody::encoded(&bytes), uri).with_mime_type(mime_type)
            }
        };
        Ok(ReadResourceResult::new(vec![contents]))
    }

    /// A call that succeeded, as the client sees it.
    ///
    /// The text block is what [`Output::render`] gives. An object result is
    /// also sent as `structuredContent`, so a client can read it without
    /// parsing text. The output of an untrusted tool (page text) is led by a
    /// notice and marked in `_meta`.
    fn success_result(&self, tool: &str, output: Output) -> CallToolResponse {
        let untrusted = self.find_tool(tool).is_some_and(ToolDef::is_untrusted);
        let (mut text, structured) = output.into_rendered_and_structured();
        if untrusted {
            text.insert(0, '\n');
            text.insert_str(0, UNTRUSTED_NOTICE);
        }
        let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
        result.structured_content = structured;
        if untrusted {
            result.meta = Some(untrusted_meta());
        }
        CallToolResponse::Complete(result)
    }

    /// The protocol message for a call to a tool that does not exist, with
    /// the nearest real name when the given one looks like a typo of it.
    pub(super) fn unknown_tool(&self, name: &str) -> String {
        let near = closest_match(name, self.shared.tools.iter().map(ToolDef::name));
        match near {
            Some(near) => format!("unknown tool: {name}; did you mean {near}?"),
            None => format!("unknown tool: {name}"),
        }
    }
}

/// The `_meta` of a result that holds untrusted page text.
fn untrusted_meta() -> MetaObject {
    let mut meta = Map::new();
    meta.insert(UNTRUSTED_META_KEY.to_owned(), Value::Bool(true));
    MetaObject::from(meta)
}

/// A resource that could not be read, as a protocol error.
fn resource_error(error: ResourceError, uri: &str) -> ErrorData {
    match error {
        ResourceError::NotFound(message) => {
            ErrorData::resource_not_found(message, Some(serde_json::json!({ "uri": uri })))
        }
        ResourceError::Invalid(message) => ErrorData::invalid_params(message, None),
        ResourceError::Failed(message) => ErrorData::internal_error(message, None),
    }
}

/// Whether the failing tool itself returns untrusted page content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ToolTrust {
    /// Tool output does not carry untrusted page text.
    Trusted,
    /// Tool output carries untrusted page text.
    Untrusted,
}

/// A failed call as the client sees it: the report as text, and the same
/// fields as structured content. A report that read the page (its title, its
/// script errors) and the failure of a tool whose output is page text (a script's
/// exception, a task's error) are led by the untrusted notice and marked in `_meta`,
/// as that output is.
pub(super) fn error_result(report: &FailureReport, trust: ToolTrust) -> CallToolResult {
    let untrusted = trust == ToolTrust::Untrusted || report.page.is_some();
    let mut text = report.render();
    if untrusted {
        text.insert(0, '\n');
        text.insert_str(0, UNTRUSTED_NOTICE);
    }
    let mut result = CallToolResult::error(vec![ContentBlock::text(text)]);
    result.structured_content = Some(report.to_json());
    if untrusted {
        result.meta = Some(untrusted_meta());
    }
    result
}

impl<S: Send + 'static> ServerHandler for Host<S> {
    fn get_info(&self) -> ServerConfig {
        // A client names the server by this: without it, every server of this
        // crate introduces itself as the MCP library.
        ServerConfig::new(self.capabilities())
            .with_server_info(Implementation::new(
                self.shared.name,
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(self.shared.instructions)
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + '_ {
        std::future::ready(Ok(ListToolsResult {
            tools: self.describe_tools(),
            ..Default::default()
        }))
    }

    fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListResourcesResult, ErrorData>> + '_ {
        std::future::ready(Ok(ListResourcesResult::with_all_items(
            self.describe_resources(),
        )))
    }

    fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListResourceTemplatesResult, ErrorData>> + '_ {
        std::future::ready(Ok(ListResourceTemplatesResult::with_all_items(
            self.describe_resource_templates(),
        )))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        self.read_resource_at(&request.uri)
            .await
            .map(ReadResourceResponse::Complete)
    }

    fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListPromptsResult, ErrorData>> + '_ {
        std::future::ready(Ok(ListPromptsResult::with_all_items(
            self.describe_prompts(),
        )))
    }

    fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<GetPromptResponse, ErrorData>> + '_ {
        std::future::ready(
            self.render_prompt(&request)
                .map(GetPromptResponse::Complete),
        )
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let arguments = self
            .resolved_or_original(request.arguments.unwrap_or_default())
            .await;
        // A client that wants progress puts a token in the request's `_meta`.
        let progress = context
            .meta
            .get_progress_token()
            .map(|token| ProgressSink::to_peer(context.peer.clone(), token));
        match self
            .call_with(&request.name, arguments.clone(), progress)
            .await
        {
            Ok(output) => {
                if request.name == ENABLE_TOOLS_NAME
                    && let Err(error) = context.peer.notify_tool_list_changed().await
                {
                    tracing::debug!(%error, "could not notify peer of tool list change");
                }
                Ok(self.success_result(&request.name, output))
            }
            Err(ToolError::UnknownTool(name)) => {
                Err(ErrorData::invalid_params(self.unknown_tool(&name), None))
            }
            Err(error) => {
                let trust = if self
                    .find_tool(&request.name)
                    .is_some_and(ToolDef::is_untrusted)
                {
                    ToolTrust::Untrusted
                } else {
                    ToolTrust::Trusted
                };
                Ok(CallToolResponse::Complete(error_result(
                    &self.explain(&request.name, &arguments, &error).await,
                    trust,
                )))
            }
        }
    }
}
