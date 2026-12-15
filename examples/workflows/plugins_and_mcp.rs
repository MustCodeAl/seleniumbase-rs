//! Custom `Plugin` / `PluginSet` and `McpClient` / `Host` wiring example.

use seleniumbase_rs::mcp::cdp::Cdp;
use seleniumbase_rs::mcp::{Host, Settings};
use seleniumbase_rs::plugin_api::{Category, Metadata, Plugin, PluginSet};

#[derive(Debug)]
struct ExamplePlugin;

impl Plugin for ExamplePlugin {
    fn name(&self) -> &str {
        "example-plugin"
    }

    fn metadata(&self) -> Metadata {
        Metadata::new(Category::Testing).summary("Minimal example browser plugin")
    }
}

#[seleniumbase_rs::tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    let set = PluginSet::new().with(ExamplePlugin)?;
    let _host: Host<Cdp> = seleniumbase_rs::mcp::cdp::host(Settings::new(std::env::temp_dir()));
    println!(
        "Registered example plugin (empty={}) and built MCP CDP host.",
        set.is_empty()
    );
    Ok(())
}
