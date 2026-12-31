//! The `dev` server: tools for developing with this library, using the `sbrs`
//! command line and finding out what is wrong. It starts no browser.
//!
//! Every tool of the browser servers costs context in every session that loads
//! them, so these live in a server of their own: load `dev` next to one of
//! `cdp`, `driver` or `sb`.
//!
//! | Job | Tools |
//! |---|---|
//! | Find the right method | `find_api`, `parity_lookup`, `query_docs` |
//! | Write Rust tests | `python_to_rust`, `scaffold`, `scaffold_plugin` |
//! | Use the command line | `cli_help`, `list_plugins`, `plugin_info`, `install_driver` |
//! | Diagnose | `explain_error`, `check_config`, `diagnose_environment`, `unsloppy_check` |
//!
//! Only `install_driver` changes anything (it downloads a driver); the rest read
//! embedded data or look at the machine. The design is in
//! `docs/design/mcp-dev-tools.md`.
//!
//! ```no_run
//! # async fn run() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! use seleniumbase_rs::mcp;
//!
//! mcp::serve(mcp::Profile::Dev).await?;
//! # Ok(())
//! # }
//! ```

mod api;
mod author;
mod catalog;
mod cli;
mod diagnose;
mod docs;
mod help;
mod no_browser;
mod spec;
mod unsloppy;

pub use cli::{InstallFuture, Installer};
pub use no_browser::NoBrowser;

use super::devtools;
use super::host::Host;
use super::{Settings, ToolDef};

const SERVER_NAME: &str = "seleniumbase-dev";

const INSTRUCTIONS: &str = "\
Helps develop with the seleniumbase-rs library, use the sbrs command line and find out what \
is wrong. It starts no browser; load it next to the cdp, driver or sb server. find_api, \
parity_lookup and query_docs find the right Rust method, Python parity entry or embedded \
documentation excerpt. python_to_rust and \
scaffold produce Rust tests, and scaffold_plugin scaffolds a new plugin crate. cli_help \
explains sbrs; list_plugins and plugin_info describe the built-in plugins. For a problem: \
explain_error reads an error text, check_config checks the settings and SB_* variables, \
diagnose_environment checks Chrome, the driver and the machine, and unsloppy_check runs \
static code hygiene checks on the workspace. install_driver downloads a driver, the only \
tool here that changes anything.";

/// Builds the `dev` server. `install_driver` downloads through the code of
/// `sbrs install`.
#[must_use]
pub fn host(settings: Settings) -> Host<NoBrowser> {
    host_with_installer(settings, cli::sbrs_installer())
}

/// [`host`] with `installer` in place of the downloader of `sbrs install`, so
/// that a test installs without the network.
#[must_use]
pub fn host_with_installer(settings: Settings, installer: Installer) -> Host<NoBrowser> {
    Host::new(SERVER_NAME, INSTRUCTIONS, tools(installer), settings)
        .resources(catalog::resources())
        .prompts(catalog::prompts())
}

fn tools(installer: Installer) -> Vec<ToolDef<NoBrowser>> {
    let mut tools = api::tools();
    tools.extend(docs::tools());
    tools.extend(author::tools());
    tools.extend(help::tools());
    tools.extend(cli::tools(installer));
    tools.extend(diagnose::tools());
    tools.extend(devtools::environment_tools());
    tools.extend(unsloppy::tools());
    tools
}

/// Decodes at most `max_bytes` from `bytes` without splitting UTF-8 sequences.
pub(super) fn bounded_utf8(bytes: &[u8], max_bytes: usize) -> String {
    let slice = if bytes.len() > max_bytes {
        let mut end = max_bytes;
        while end > 0 && (bytes[end] & 0xc0) == 0x80 {
            end -= 1;
        }
        &bytes[..end]
    } else {
        bytes
    };
    String::from_utf8_lossy(slice).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tools of the server, in the order they are listed.
    const DEV_TOOLS: [&str; 14] = [
        "find_api",
        "parity_lookup",
        "query_docs",
        "python_to_rust",
        "scaffold",
        "scaffold_plugin",
        "cli_help",
        "list_plugins",
        "plugin_info",
        "install_driver",
        "explain_error",
        "check_config",
        "diagnose_environment",
        "unsloppy_check",
    ];

    #[test]
    fn the_server_lists_exactly_the_dev_tools() {
        let host = host(Settings::new("out"));

        assert_eq!(host.tool_names(), DEV_TOOLS);
        assert_eq!(host.name(), "seleniumbase-dev");
        assert!(INSTRUCTIONS.contains("unsloppy_check"));
        assert!(INSTRUCTIONS.contains("scaffold_plugin"));
        assert!(INSTRUCTIONS.contains("query_docs"));
        assert!(
            host.missing_prompt_tools().is_empty(),
            "dev prompts name missing tools: {:?}",
            host.missing_prompt_tools()
        );
        assert_eq!(
            host.prompt_names(),
            [
                "migrate-python-test",
                "write-cdp-test",
                "debug-selector",
                "scaffold-plugin",
            ]
        );
        for prompt in catalog::prompts() {
            for tool in prompt.uses() {
                assert!(
                    DEV_TOOLS.contains(tool),
                    "prompt {} references non-dev tool {tool}",
                    prompt.name()
                );
            }
        }
    }

    #[test]
    fn every_tool_has_a_description_a_title_a_schema_and_honest_hints() {
        let host = host(Settings::new("out"));

        for tool in host.describe_tools() {
            let name = tool.name.to_string();
            assert!(
                tool.description
                    .as_deref()
                    .is_some_and(|text| text.len() > 40),
                "{name} needs a description a model can choose by"
            );
            assert_eq!(
                tool.input_schema.get("type"),
                Some(&serde_json::json!("object")),
                "{name}"
            );
            assert_eq!(
                tool.input_schema.get("additionalProperties"),
                Some(&serde_json::json!(false)),
                "{name}"
            );
            let hints = tool
                .annotations
                .unwrap_or_else(|| panic!("{name} has no annotations"));
            assert!(
                hints
                    .title
                    .as_deref()
                    .is_some_and(|title| !title.is_empty()),
                "{name} has no title"
            );
            // Nothing here reads or changes a web page.
            if name == "install_driver" {
                assert_eq!(hints.read_only_hint, Some(false), "{name}");
                assert_eq!(hints.open_world_hint, Some(true), "{name}");
            } else {
                assert_eq!(hints.read_only_hint, Some(true), "{name}");
                assert_eq!(hints.destructive_hint, Some(false), "{name}");
                assert_eq!(hints.open_world_hint, Some(false), "{name}");
            }
        }
    }

    #[test]
    fn the_required_arguments_are_declared() {
        let host = host(Settings::new("out"));

        for tool in host.describe_tools() {
            let properties = tool
                .input_schema
                .get("properties")
                .and_then(serde_json::Value::as_object);
            let required = tool
                .input_schema
                .get("required")
                .and_then(serde_json::Value::as_array);
            for name in required.into_iter().flatten() {
                let name = name.as_str().expect("JSON value should be a string");
                assert!(
                    properties.is_some_and(|p| p.contains_key(name)),
                    "{} requires {name}, which it does not declare",
                    tool.name
                );
            }
        }
    }

    #[tokio::test]
    async fn no_tool_needs_a_browser() {
        let host = host(Settings::new("out"));

        let environment = host
            .call("diagnose_environment", serde_json::Map::new())
            .await
            .expect("invoke call");

        let report = environment.as_json().expect("as json should succeed");
        assert_eq!(report["browser_session"], "none");
        // What it covers: the browser, the driver and their fit, the driver cache, the
        // output folder, and the features of this build.
        for key in [
            "chrome",
            "chromedriver",
            "versions",
            "driver_cache",
            "output_dir",
            "build",
        ] {
            assert!(!report[key].is_null(), "{key}: {report}");
        }
        assert!(report["driver_cache"]["path"].is_string());
        assert!(report["driver_cache"]["exists"].is_boolean());
        assert!(
            report["build"]["features"]
                .as_array()
                .expect("JSON value should be an array")
                .contains(&serde_json::json!("mcp-server"))
        );
        assert!(host.ctx().try_session().await.is_none());
    }

    #[test]
    fn the_profile_is_known_by_name() {
        assert_eq!(
            "dev".parse::<crate::mcp::Profile>().expect("parse value"),
            crate::mcp::Profile::Dev
        );
        assert_eq!(crate::mcp::Profile::Dev.name(), "dev");
        let error = "browser"
            .parse::<crate::mcp::Profile>()
            .expect_err("parse should fail");
        assert!(error.to_string().contains("dev"), "{error}");
        assert!(crate::mcp::Profile::ALL.contains(&crate::mcp::Profile::Dev));
    }
}
