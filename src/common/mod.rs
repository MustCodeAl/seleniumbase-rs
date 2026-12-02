//! Helpers shared by both engines that are not themselves a browser: colour,
//! the debug prompt, encryption and obfuscation, shutdown, and the test id.

pub mod color;
pub mod debug_prompt;
pub mod encryption;
pub mod obfuscate;
pub(crate) mod orphan_guard;
pub(crate) mod poison;
pub mod profiling;
pub mod shutdown;
pub mod test_id;
pub(crate) mod tls;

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
