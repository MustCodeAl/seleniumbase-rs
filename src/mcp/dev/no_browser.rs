//! The session of the `dev` server: there is none.

use crate::mcp::Closeable;

/// The session of the `dev` server: there is none, because the server has no
/// browser. A tool that asked for one would get
/// [`ToolError::NoBrowser`](crate::mcp::ToolError::NoBrowser).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoBrowser;

impl Closeable for NoBrowser {
    async fn close(self) {}
}
