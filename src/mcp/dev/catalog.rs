//! Read-only resources and workflow prompts offered by `seleniumbase-dev`.

use rmcp::model::{ContentBlock, PromptMessage, Role};
use serde_json::{Map, Value};

use super::{NoBrowser, api, docs};
use crate::mcp::devtools;
use crate::mcp::prompts::{PromptArg, PromptDef};
use crate::mcp::resources::{ResourceBody, ResourceDef};

/// URI of the compiled Cargo feature flags resource.
pub(super) const DEV_FEATURES_URI: &str = "sbrs://dev/features";

/// URI of the Python SeleniumBase parity summary resource.
pub(super) const DEV_PARITY_URI: &str = "sbrs://dev/parity";

/// URI of the compiled built-in plugins resource.
pub(super) const DEV_PLUGINS_URI: &str = "sbrs://dev/plugins";

/// URI of the embedded `llms.txt` documentation resource.
pub(super) const DOCS_LLMS_URI: &str = "sbrs://docs/llms";

/// URI of the embedded `api_index.json` public API index resource.
pub(super) const DOCS_API_INDEX_URI: &str = "sbrs://docs/api-index";

/// Read-only resources offered by the `dev` server.
pub(super) fn resources() -> Vec<ResourceDef<NoBrowser>> {
    vec![
        ResourceDef::fixed(
            DEV_FEATURES_URI,
            "features",
            "Compiled Cargo features",
            "Library version and which optional Cargo features are enabled or disabled in this \
             build.",
            "application/json",
            |_ctx| std::future::ready(Ok(ResourceBody::json(&devtools::build_info()))),
        ),
        ResourceDef::fixed(
            DEV_PARITY_URI,
            "parity",
            "Python SeleniumBase parity summary",
            "Summary counts of upstream Python SeleniumBase parity entries by status and API \
             surface.",
            "application/json",
            |_ctx| std::future::ready(Ok(ResourceBody::json(&api::parity_summary()))),
        ),
        ResourceDef::fixed(
            DEV_PLUGINS_URI,
            "plugins",
            "Built-in plugins",
            "Built-in browser plugins compiled into this build, with their category, enabled \
             state, and summary.",
            "text/plain",
            |ctx| {
                let text = crate::cli::plugin_cmd::list(ctx.plugin_selection());
                std::future::ready(Ok(ResourceBody::text(text, "text/plain")))
            },
        ),
        ResourceDef::fixed(
            DOCS_LLMS_URI,
            "docs-llms",
            "LLM quick-reference (llms.txt)",
            "Embedded `llms.txt` project overview, critical API facts, and documentation links.",
            "text/markdown",
            |_ctx| std::future::ready(Ok(ResourceBody::text(docs::LLMS_TXT, "text/markdown"))),
        ),
        ResourceDef::fixed(
            DOCS_API_INDEX_URI,
            "docs-api-index",
            "Public API index (api_index.json)",
            "Embedded `api_index.json` catalog of public `BaseCase` and Pure CDP methods.",
            "application/json",
            |_ctx| std::future::ready(Ok(ResourceBody::text(api::INDEX_JSON, "application/json"))),
        ),
    ]
}

/// Workflow prompts offered by the `dev` server.
///
/// Every tool named in [`PromptDef::uses`] belongs to `seleniumbase-dev`.
pub(super) fn prompts() -> Vec<PromptDef> {
    vec![
        migrate_python_test_prompt(),
        write_cdp_test_prompt(),
        debug_selector_prompt(),
        scaffold_plugin_prompt(),
    ]
}

fn user_message(text: String) -> Vec<PromptMessage> {
    vec![PromptMessage::new(Role::User, ContentBlock::text(text))]
}

fn arg_or<'a>(arguments: &'a Map<String, Value>, name: &str, fallback: &'a str) -> &'a str {
    arguments
        .get(name)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(fallback)
}

fn migrate_python_test_prompt() -> PromptDef {
    PromptDef::new(
        "migrate-python-test",
        "Migrate a Python test",
        "Convert a Python SeleniumBase or Selenium test into idiomatic Rust and resolve any TODOs.",
        vec![
            PromptArg::required("code", "Python test source to convert"),
            PromptArg::optional("test_name", "Desired Rust test function name"),
        ],
        &[
            "python_to_rust",
            "parity_lookup",
            "find_api",
            "unsloppy_check",
        ],
        |arguments| {
            let code = arg_or(arguments, "code", "");
            let test_name = arg_or(arguments, "test_name", "imported_python_test");
            Ok(user_message(format!(
                "Migrate this Python test into idiomatic Rust as `{test_name}`:\n\n\
                 ```python\n{code}\n```\n\n\
                 1. Call python_to_rust with the Python source and `test_name`.\n\
                 2. For every `// TODO` or diagnostic line, call parity_lookup with the Python \
                 method name to inspect its Rust mapping and behavioral notes.\n\
                 3. Call find_api to verify the exact Rust signatures, asyncness, and feature \
                 requirements before finalizing the test.\n\
                 4. Run unsloppy_check on the changed files to confirm the migrated Rust code \
                 has zero static hygiene findings."
            )))
        },
    )
}

fn write_cdp_test_prompt() -> PromptDef {
    PromptDef::new(
        "write-cdp-test",
        "Write a Pure CDP Rust test",
        "Scaffold and author a Pure CDP (`sb_cdp`) Rust test using verified signatures.",
        vec![
            PromptArg::required("goal", "What the Pure CDP test should prove"),
            PromptArg::optional("url", "Starting URL for the test"),
        ],
        &["scaffold", "find_api", "check_config", "unsloppy_check"],
        |arguments| {
            let goal = arg_or(arguments, "goal", "");
            let url = arg_or(arguments, "url", "https://example.com");
            Ok(user_message(format!(
                "Write a Pure CDP (`sb_cdp`) Rust test for this goal: {goal}\n\
                 Starting URL: {url}\n\n\
                 1. Call scaffold to generate a clean starter test layout.\n\
                 2. Call find_api with `engine: \"cdp\"` to verify the exact `Browser`, `Page`, \
                 `Locator`, and `BrowserContext` method signatures (never guess APIs).\n\
                 3. Call check_config if the test relies on `sbase_config.toml` or `SB_*` \
                 environment settings.\n\
                 4. Run unsloppy_check on the resulting test files to catch static hygiene issues."
            )))
        },
    )
}

fn debug_selector_prompt() -> PromptDef {
    PromptDef::new(
        "debug-selector",
        "Debug a selector or failure",
        "Diagnose a failing selector or browser error offline using error explanation and API lookup.",
        vec![
            PromptArg::required(
                "error_or_selector",
                "The failing selector or error text to diagnose",
            ),
            PromptArg::optional("engine", "Engine in use (`basecase` or `cdp`)"),
        ],
        &[
            "explain_error",
            "find_api",
            "parity_lookup",
            "check_config",
            "diagnose_environment",
        ],
        |arguments| {
            let input = arg_or(arguments, "error_or_selector", "");
            let engine = arg_or(arguments, "engine", "any");
            Ok(user_message(format!(
                "Diagnose this selector or failure on engine `{engine}`:\n\n\
                 {input}\n\n\
                 1. Call explain_error with the failure message or selector symptom.\n\
                 2. Call find_api (and parity_lookup if porting from Python) to verify the right \
                 wait, locator, or shadow-DOM method for this engine.\n\
                 3. Call check_config to inspect timeout and selector-related `SB_*` settings.\n\
                 4. Call diagnose_environment if browser or driver mismatch could be involved, \
                 then report the root cause and recommended fix."
            )))
        },
    )
}

fn scaffold_plugin_prompt() -> PromptDef {
    PromptDef::new(
        "scaffold-plugin",
        "Scaffold a browser plugin",
        "Inspect built-in plugins and scaffold a new `seleniumbase-rs` plugin crate.",
        vec![
            PromptArg::required("name", "Kebab-case name for the new plugin"),
            PromptArg::optional("kind", "Plugin category or purpose"),
        ],
        &[
            "list_plugins",
            "plugin_info",
            "scaffold_plugin",
            "unsloppy_check",
        ],
        |arguments| {
            let name = arg_or(arguments, "name", "");
            let kind = arg_or(arguments, "kind", "general browser automation");
            Ok(user_message(format!(
                "Scaffold a new seleniumbase-rs plugin named `{name}` (purpose: {kind}).\n\n\
                 1. Call list_plugins to see existing built-in plugins and avoid duplicate \
                 capabilities or naming conflicts.\n\
                 2. Call plugin_info on the closest existing plugin to match capability, risk, \
                 and option conventions.\n\
                 3. Call scaffold_plugin to generate the starter crate files.\n\
                 4. After creating the files, run unsloppy_check to verify static code hygiene."
            )))
        },
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn rendered(prompt: &PromptDef, args: &Value) -> String {
        let map = args.as_object().cloned().expect("JSON object");
        let messages = prompt.render(&map).expect("render page");
        assert_eq!(messages.len(), 1);
        serde_json::to_value(&messages[0]).expect("serialize to JSON value")["content"]["text"]
            .as_str()
            .expect("serialize to JSON value")
            .to_owned()
    }

    #[test]
    fn every_dev_prompt_names_each_tool_it_declares_and_has_unique_name() {
        let sample = json!({
            "code": "self.open('https://example.com')",
            "goal": "sign in",
            "error_or_selector": "ElementNotFound: #submit",
            "name": "my-plugin",
        });
        let all = prompts();
        let mut seen = std::collections::BTreeSet::new();
        for prompt in &all {
            assert!(
                seen.insert(prompt.name()),
                "duplicate prompt {}",
                prompt.name()
            );
            let text = rendered(prompt, &sample);
            for tool in prompt.uses() {
                assert!(
                    text.contains(tool),
                    "{} does not mention {tool}",
                    prompt.name()
                );
            }
        }
    }

    #[tokio::test]
    async fn dev_resources_are_readable_without_a_browser() {
        let ctx = crate::mcp::ctx::Ctx::<NoBrowser>::new(crate::mcp::Settings::new("out"));
        let list = resources();
        let uris: Vec<&str> = list.iter().map(ResourceDef::uri).collect();
        assert_eq!(
            uris,
            [
                DEV_FEATURES_URI,
                DEV_PARITY_URI,
                DEV_PLUGINS_URI,
                DOCS_LLMS_URI,
                DOCS_API_INDEX_URI,
            ]
        );

        let features = list[0]
            .read(ctx.clone(), DEV_FEATURES_URI)
            .await
            .expect("read from stream");
        let ResourceBody::Text { text, mime_type } = features else {
            panic!("expected JSON text for features resource");
        };
        assert_eq!(mime_type, "application/json");
        let parsed: Value = serde_json::from_str(&text).expect("parse JSON string");
        assert!(parsed["features"].is_array());

        let parity = list[1]
            .read(ctx.clone(), DEV_PARITY_URI)
            .await
            .expect("read from stream");
        let ResourceBody::Text { text, mime_type } = parity else {
            panic!("expected JSON text for parity resource");
        };
        assert_eq!(mime_type, "application/json");
        let parsed: Value = serde_json::from_str(&text).expect("parse JSON string");
        assert!(parsed["total"].as_u64().expect("JSON value should be u64") > 100);

        let plugins = list[2]
            .read(ctx.clone(), DEV_PLUGINS_URI)
            .await
            .expect("plugins resource reads");
        let ResourceBody::Text { text, mime_type } = plugins else {
            panic!("expected text for plugins resource");
        };
        assert_eq!(mime_type, "text/plain");
        assert_ne!(text, "");

        let llms = list[3]
            .read(ctx.clone(), DOCS_LLMS_URI)
            .await
            .expect("llms resource reads");
        let ResourceBody::Text { text, mime_type } = llms else {
            panic!("expected markdown text for llms resource");
        };
        assert_eq!(mime_type, "text/markdown");
        assert_eq!(text, docs::LLMS_TXT);
        assert!(text.contains("# seleniumbase-rs"));

        let api_index = list[4]
            .read(ctx, DOCS_API_INDEX_URI)
            .await
            .expect("api-index resource reads");
        let ResourceBody::Text { text, mime_type } = api_index else {
            panic!("expected JSON text for api-index resource");
        };
        assert_eq!(mime_type, "application/json");
        assert_eq!(text, api::INDEX_JSON);
        let parsed: Value = serde_json::from_str(&text).expect("api-index parses as JSON");
        assert!(parsed.as_array().expect("api-index is a JSON array").len() > 500);
    }
}
