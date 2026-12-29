//! Tool definitions, handler futures, and probe/ref callback types.

use std::fmt;
use std::pin::Pin;
use std::sync::Arc;

use rmcp::model::Tool;
use serde_json::{Map, Value};

use super::ctx::Ctx;
use crate::mcp::refs::{RefEntry, RefFuture};
use crate::mcp::schema::Schema;
use crate::mcp::tool::{Args, Effect, Output, ToolError};

/// The future a [`Probe`] returns: what the page looks like, or `None` when
/// there is no page to look at.
pub(crate) type ProbeFuture = Pin<Box<dyn Future<Output = Option<Value>> + Send>>;

/// Reads the page after a failed call, for the failure report. It is given
/// the selector the call was about, if any.
pub(crate) type Probe<S> = fn(Ctx<S>, Option<String>) -> ProbeFuture;

/// Looks in the page for the element of a ref. Set on a host with
/// `Host::with_refs`.
pub(crate) type RefVerify<S> = fn(Ctx<S>, RefEntry) -> RefFuture;

/// The future a tool handler returns. A boxed future, because handlers are stored as trait objects.
pub type ToolFuture = Pin<Box<dyn Future<Output = Result<Output, ToolError>> + Send>>;

type Handler<S> = Box<dyn Fn(Ctx<S>, Args) -> ToolFuture + Send + Sync>;

/// A tool: its description to clients, and what it does when called.
pub struct ToolDef<S> {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    effect: Effect,
    schema: Arc<Map<String, Value>>,
    handler: Handler<S>,
    output_schema: Option<Arc<Map<String, Value>>>,
    untrusted: bool,
    group: Option<&'static str>,
}

impl<S> fmt::Debug for ToolDef<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToolDef")
            .field("name", &self.name)
            .field("effect", &self.effect)
            .finish_non_exhaustive()
    }
}

impl<S> ToolDef<S> {
    /// Defines a tool whose handler is an `async fn(Ctx<S>, Args)`.
    #[must_use]
    pub fn new<F, Fut>(
        name: &'static str,
        title: &'static str,
        description: &'static str,
        effect: Effect,
        schema: Schema,
        handler: F,
    ) -> Self
    where
        F: Fn(Ctx<S>, Args) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Output, ToolError>> + Send + 'static,
    {
        Self {
            name,
            title,
            description,
            effect,
            schema: schema.build(),
            handler: Box::new(move |ctx, args| Box::pin(handler(ctx, args))),
            output_schema: None,
            untrusted: false,
            group: None,
        }
    }

    /// The tool's name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// What the tool does to the world.
    #[must_use]
    pub fn effect(&self) -> Effect {
        self.effect
    }

    /// Declares the JSON Schema of the tool's structured result, which
    /// clients read as `outputSchema` in `tools/list`.
    ///
    /// A tool that declares a schema returns [`Output::Json`] with an object:
    /// that object is sent as the result's `structuredContent`. The root of
    /// a schema must be an object schema; one that is not a JSON object is
    /// ignored and logged. [`Schema`] stays the type of the input.
    #[must_use]
    pub fn declare_output_schema(mut self, schema: Value) -> Self {
        if let Value::Object(schema) = schema {
            self.output_schema = Some(Arc::new(schema));
        } else {
            tracing::error!(
                tool = self.name,
                "an output schema must be a JSON object; the tool declares none"
            );
        }
        self
    }

    /// Marks the tool's output as text taken from a page.
    ///
    /// What a page says can address the model as if it were an instruction.
    /// The result of an untrusted tool starts with a line that says the text
    /// below is data, and carries `_meta: {"sbrs/untrusted_content": true}`
    /// for clients that wrap or filter such content.
    #[must_use]
    pub fn untrusted(mut self) -> Self {
        self.untrusted = true;
        self
    }

    /// Whether the output is page text a client should not trust, see
    /// [`untrusted`](Self::untrusted).
    #[must_use]
    pub fn is_untrusted(&self) -> bool {
        self.untrusted
    }

    /// Assigns this tool to a lazy tool `group` hidden from `tools/list` until enabled via
    /// `enable_tools` (or `SBRS_MCP_TOOLS=all`).
    #[must_use]
    pub fn in_group(mut self, group: &'static str) -> Self {
        self.group = Some(group);
        self
    }

    /// The lazy tool group this tool belongs to, or `None` if always visible.
    #[must_use]
    pub fn group(&self) -> Option<&'static str> {
        self.group
    }

    /// The JSON Schema of the structured result, if the tool declares one.
    #[must_use]
    pub fn output_schema(&self) -> Option<&Map<String, Value>> {
        self.output_schema.as_deref()
    }

    pub(crate) fn describe(&self) -> Tool {
        let mut tool = Tool::new(self.name, self.description, Arc::clone(&self.schema))
            .with_annotations(self.effect.annotations(self.title));
        tool.output_schema.clone_from(&self.output_schema);
        tool
    }

    pub(crate) fn call(&self, ctx: Ctx<S>, args: Args) -> ToolFuture {
        (self.handler)(ctx, args)
    }
}

/// `tools` with the ones called `names` marked [`untrusted`](ToolDef::untrusted):
/// the tools that return text a page wrote.
pub(crate) fn mark_untrusted<S>(tools: Vec<ToolDef<S>>, names: &[&str]) -> Vec<ToolDef<S>> {
    tools
        .into_iter()
        .map(|tool| {
            if names.contains(&tool.name()) {
                tool.untrusted()
            } else {
                tool
            }
        })
        .collect()
}
