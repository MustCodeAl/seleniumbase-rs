//! IDE-style completion specs for `sbrs completions`, backed by `usage-ide-completions`.
//!
//! Replaces the legacy inline TypeScript emitter with the shared `usage-ide-completions`
//! crate, supporting Warp Terminal, Microsoft Inshellisense (TS and JSON), Carapace YAML,
//! Nushell `export extern`, Warp Workflows YAML, and the open-source `withfig/autocomplete`
//! (`Fig.Spec`) format.

use usage::spec::Spec;
use usage_ide_completions::{FigDialect, FigOptions, HeaderComment, IdeTarget};
use usage_mcp_bridge::{
    BridgeError, CodegenOptions, McpOptions, ToolNaming, generate_rmcp_module,
    generate_rust_mcp_sdk_module, tool_descriptors_from_spec,
};

/// Renders the `withfig/autocomplete` (`Fig.Spec`) TypeScript module for `spec`
/// without a leading banner comment (for `docs/completions/fig-sbrs.ts` and `sbrs completions fig`).
#[must_use]
pub fn spec(spec: &Spec<'_>) -> String {
    usage_ide_completions::render_fig_spec(
        spec,
        FigOptions::for_dialect(FigDialect::Fig).with_header(HeaderComment::Omit),
    )
}

/// Renders an IDE-style terminal completion artifact for `target`.
#[must_use]
pub fn render_target(spec: &Spec<'_>, target: IdeTarget) -> String {
    usage_ide_completions::render(spec, target)
}

/// Error returned by [`render_mcp_schema`] when generating or serializing the MCP tool catalog.
#[derive(Debug)]
pub enum McpSchemaError {
    /// Generating tool descriptors from the CLI spec failed.
    Bridge(BridgeError),
    /// Serializing the tool descriptor catalog as JSON failed.
    Json(serde_json::Error),
}

impl std::fmt::Display for McpSchemaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bridge(err) => err.fmt(f),
            Self::Json(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for McpSchemaError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Bridge(err) => Some(err),
            Self::Json(err) => Some(err),
        }
    }
}

impl From<BridgeError> for McpSchemaError {
    fn from(err: BridgeError) -> Self {
        Self::Bridge(err)
    }
}

impl From<serde_json::Error> for McpSchemaError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

/// Renders a JSON MCP tool descriptor catalog from `spec` via `usage-mcp-bridge`.
///
/// # Errors
/// Returns [`McpSchemaError`] if duplicate MCP tool names are detected or JSON serialization fails.
pub fn render_mcp_schema(spec: &Spec<'_>) -> Result<String, McpSchemaError> {
    let options = McpOptions::new().with_naming(ToolNaming::BinPrefixed);
    let tools = tool_descriptors_from_spec(spec, &options)?;
    Ok(serde_json::to_string_pretty(&tools)?)
}

/// Generates an `rmcp` MCP server Rust module from `spec` via `usage-mcp-bridge`.
///
/// # Errors
/// Returns [`BridgeError`] if duplicate MCP tool names are detected.
pub fn render_mcp_rmcp(spec: &Spec<'_>) -> Result<String, BridgeError> {
    let options = CodegenOptions::new()
        .with_mcp_options(McpOptions::new().with_naming(ToolNaming::BinPrefixed));
    generate_rmcp_module(spec, &options)
}

/// Generates a `rust-mcp-sdk` MCP server Rust module from `spec` via `usage-mcp-bridge`.
///
/// # Errors
/// Returns [`BridgeError`] if duplicate MCP tool names are detected.
pub fn render_mcp_rust_sdk(spec: &Spec<'_>) -> Result<String, BridgeError> {
    let options = CodegenOptions::new()
        .with_mcp_options(McpOptions::new().with_naming(ToolNaming::BinPrefixed));
    generate_rust_mcp_sdk_module(spec, &options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cli;

    #[test]
    fn mcp_bridge_outputs_schema_and_sdk_modules() {
        let spec = Cli::spec();
        let schema = render_mcp_schema(spec).expect("mcp schema renders");
        let parsed: serde_json::Value = serde_json::from_str(&schema).expect("valid JSON");
        assert!(parsed.as_array().is_some_and(|tools| !tools.is_empty()));
        assert!(schema.contains("sbrs_"), "expected bin-prefixed tool names");

        let rmcp_src = render_mcp_rmcp(spec).expect("rmcp codegen renders");
        assert!(rmcp_src.contains("#[tool_router]"));

        let sdk_src = render_mcp_rust_sdk(spec).expect("rust-mcp-sdk codegen renders");
        assert!(sdk_src.contains("tool_box!"));
    }
}
