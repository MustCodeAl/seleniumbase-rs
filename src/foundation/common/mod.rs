//! Helpers shared by both engines that are not themselves a browser: arenas,
//! colour, the debug prompt, encryption and obfuscation, shutdown, and the test id.

/// Safe scratch and bump arenas built on `std::alloc::Allocator`.
pub mod arena;
#[doc(inline)]
pub use crate::error::color;
pub mod debug_prompt;
/// Authenticated encryption helpers for secret values and credentials.
pub mod encryption;
#[cfg(feature = "gui")]
pub mod gui;
pub mod obfuscate;
pub(crate) mod orphan_guard;
pub(crate) mod poison;
pub mod profiling;
pub mod shutdown;
pub mod test_id;
pub(crate) mod tls;
#[cfg(feature = "tui")]
pub(crate) mod tui_kit;
#[cfg(any(test, feature = "test-util"))]
pub mod webdriver_mock;

#[cfg(any(feature = "pdf", feature = "cli", feature = "mcp-server"))]
/// Connect timeout shared by HTTP file downloaders (PDF, Selenium Server jar, MCP download).
pub(crate) const DOWNLOAD_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

#[cfg(any(feature = "pdf", feature = "cli", feature = "mcp-server"))]
/// Read timeout shared by HTTP file downloaders (PDF, Selenium Server jar, MCP download).
pub(crate) const DOWNLOAD_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// The message of a panic payload, when it is text.
pub(crate) fn panic_message(payload: &(dyn std::any::Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("(not text)")
}

/// Escapes `&`, `<`, `>`, `"`, and `'` for HTML text nodes and quoted attribute values.
pub(crate) fn html_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}
