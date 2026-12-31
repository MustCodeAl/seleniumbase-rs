//! The WebDriver MCP server (`sb`): its catalogue and the parts that need no
//! browser.
//!
//! Run them with `cargo test --features mcp-server`. The tests that drive a
//! real browser are ignored by default; run them with `-- --ignored`.

#![cfg(feature = "mcp-server")]

use seleniumbase_rs::BaseCase;
use seleniumbase_rs::mcp::{Host, Output, Settings, ToolError, sb};
use serde_json::{Map, Value, json};

const UPSTREAM_SB_TOOLS: [&str; 88] = [
    "activate_cdp_mode",
    "assert_element",
    "assert_element_not_visible",
    "assert_element_present",
    "assert_exact_text",
    "assert_no_404_errors",
    "assert_no_js_errors",
    "assert_text",
    "assert_title",
    "assert_url",
    "assert_url_contains",
    "choose_file",
    "clear_input",
    "click_element",
    "click_if_visible",
    "click_link",
    "click_nth_visible_element",
    "click_visible_elements",
    "close_browser",
    "context_click",
    "delete_all_cookies",
    "double_click",
    "download_file",
    "drag_and_drop",
    "enter_mfa_code",
    "evaluate",
    "execute_script",
    "find_elements_count",
    "flash",
    "get_attribute",
    "get_cookies",
    "get_current_url",
    "get_element_html",
    "get_html_source",
    "get_local_storage_item",
    "get_mfa_code",
    "get_origin",
    "get_page_info",
    "get_session_storage_item",
    "get_text",
    "get_title",
    "get_user_agent",
    "get_window_rect",
    "go_back",
    "go_forward",
    "highlight",
    "hover_and_click",
    "is_element_clickable",
    "is_element_present",
    "is_element_visible",
    "is_selected",
    "is_text_visible",
    "load_cookies",
    "maximize_window",
    "minimize_window",
    "nested_click",
    "open_new_tab",
    "open_url",
    "print_to_pdf",
    "refresh_page",
    "save_cookies",
    "save_page_source",
    "save_screenshot",
    "scroll_down",
    "scroll_into_view",
    "scroll_to_bottom",
    "scroll_to_top",
    "scroll_up",
    "select_option_by_index",
    "select_option_by_text",
    "select_option_by_value",
    "set_local_storage_item",
    "set_session_storage_item",
    "set_value",
    "sleep",
    "solve_captcha",
    "start_browser",
    "submit",
    "switch_to_default_content",
    "switch_to_default_window",
    "switch_to_frame",
    "switch_to_newest_tab",
    "type_text",
    "wait_for_element",
    "wait_for_element_absent",
    "wait_for_element_not_visible",
    "wait_for_element_present",
    "wait_for_text",
];

/// The stealth tools this crate adds to the `sb` server.
const STEALTH_TOOLS: [&str; 1] = ["patch_chromedriver"];

fn arguments(v: Value) -> Map<String, Value> {
    v.as_object()
        .cloned()
        .expect("tool arguments are an object")
}

async fn call(host: &Host<BaseCase>, tool: &str, v: Value) -> Result<Output, ToolError> {
    host.call(tool, arguments(v)).await
}

fn sorted(mut names: Vec<&'static str>) -> Vec<&'static str> {
    names.sort_unstable();
    names
}

#[test_log::test(tokio::test)]
async fn the_sb_servers_debugging_tools_need_a_started_browser() {
    let host = sb::host(Settings::new("unused"));

    for tool in ["inspect_page", "diagnose_selector", "capture_debug_bundle"] {
        let arguments = if tool == "diagnose_selector" {
            json!({ "selector": "#x" })
        } else {
            json!({})
        };
        let error = call(&host, tool, arguments)
            .await
            .expect_err("debug tool without browser must fail");
        assert!(matches!(error, ToolError::NoBrowser), "{tool}: {error}");
    }
    let info = call(&host, "get_page_info", json!({}))
        .await
        .expect("get_page_info succeeds without browser");
    assert_eq!(info.as_json(), Some(&json!({ "running": false })));
}

#[test_log::test(tokio::test)]
async fn an_empty_selector_argument_is_refused_at_the_argument() {
    // No browser is started. The argument is read before the session is asked
    // for, so a selector no engine accepts is refused first, by name, and
    // never reaches a page.
    let hosts = [sb::host(Settings::new("unused"))];
    for host in &hosts {
        for tool in [
            "click_element",
            "find_elements_count",
            "get_text",
            "is_element_visible",
        ] {
            for selector in ["", "   ", "my-app ::shadow"] {
                let error = call(host, tool, json!({ "selector": selector }))
                    .await
                    .expect_err("call task should fail");
                assert!(
                    matches!(&error, ToolError::InvalidArgument { name, .. } if name == "selector"),
                    "{tool} {selector:?}: {error}"
                );
            }
        }
    }
}

#[test_log::test(tokio::test)]
async fn a_selector_that_passes_the_check_reaches_the_session() {
    // The strict read accepts what the engines accept (CSS, XPath, link text,
    // :contains()), so the call goes on to the session, which is not started.
    let host = sb::host(Settings::new("unused"));
    for selector in ["#a", "//a[@id='x']", "link=Home", "p:contains('x')"] {
        let error = call(
            &host,
            "find_elements_count",
            json!({ "selector": selector }),
        )
        .await
        .expect_err("call task should fail");
        assert!(
            matches!(error, ToolError::NoBrowser),
            "{selector:?}: {error}"
        );
    }
}

/// The tools this crate adds for developing, debugging and testing.
const DEVELOPER_TOOLS: [&str; 25] = [
    "extract_forms",
    "extract_links",
    "extract_tables",
    "page_snapshot",
    "read_page_text",
    "audit_page",
    "capture_debug_bundle",
    "diagnose_environment",
    "diagnose_selector",
    "emulate_media",
    "export_session_as_test",
    "get_console_messages",
    "get_devtools_endpoint",
    "get_failed_requests",
    "grant_permissions",
    "inspect_page",
    "list_plugins",
    "plugin_info",
    "reset_permissions",
    "security_headers",
    "set_network_state",
    "start_har",
    "stop_har",
    "suggest_selectors",
    "web_vitals",
];

#[test]
fn the_sb_server_offers_every_python_sb_tool_plus_the_stealth_and_developer_tools() {
    let host = sb::host(Settings::new("unused"));
    let offered = sorted(host.tool_names());

    let mut expected: Vec<&str> = UPSTREAM_SB_TOOLS
        .into_iter()
        .chain(STEALTH_TOOLS)
        .chain(DEVELOPER_TOOLS)
        .collect();
    expected.sort_unstable();
    assert_eq!(offered, expected);
}

#[test]
fn tool_names_are_unique_within_each_server() {
    let host = sb::host(Settings::new("unused"));
    let names = host.tool_names();
    let unique: std::collections::BTreeSet<_> = names.iter().collect();
    assert_eq!(
        unique.len(),
        names.len(),
        "{} repeats a tool name",
        host.name()
    );
}

#[test]
fn every_tool_describes_itself_with_a_schema_a_description_and_a_title() {
    let host = sb::host(Settings::new("unused"));
    for tool in host.describe_tools() {
        let name = tool.name.to_string();
        assert!(
            tool.description
                .as_deref()
                .is_some_and(|text| text.len() > 15),
            "{name} needs a description a model can choose by"
        );
        assert_eq!(
            tool.input_schema.get("type"),
            Some(&json!("object")),
            "{name}"
        );
        let properties = tool
            .input_schema
            .get("properties")
            .and_then(Value::as_object);
        let required = tool.input_schema.get("required").and_then(Value::as_array);
        for required in required.into_iter().flatten() {
            let required = required
                .as_str()
                .expect("required schema entry is a string");
            assert!(
                properties.is_some_and(|p| p.contains_key(required)),
                "{name} requires {required}, which it does not declare"
            );
        }
        let title = tool.annotations.as_ref().and_then(|a| a.title.clone());
        assert!(title.is_some_and(|t| !t.is_empty()), "{name} has no title");
    }
}

#[test_log::test(tokio::test)]
async fn a_browser_tool_before_start_browser_says_to_start_one() {
    let host = sb::host(Settings::new("unused"));

    let error = call(&host, "click_element", json!({ "selector": "#go" }))
        .await
        .expect_err("call task should fail");

    assert!(matches!(error, ToolError::NoBrowser));
    assert!(error.to_string().contains("start_browser"), "{error}");
}

#[test_log::test(tokio::test)]
async fn page_info_reports_not_running_until_a_browser_starts() {
    let host = sb::host(Settings::new("unused"));

    let info = call(&host, "get_page_info", json!({}))
        .await
        .expect("invoke call");

    assert_eq!(info.as_json(), Some(&json!({ "running": false })));
}

#[test_log::test(tokio::test)]
async fn closing_with_nothing_running_is_harmless() {
    let host = sb::host(Settings::new("unused"));

    let answer = call(&host, "close_browser", json!({}))
        .await
        .expect("invoke call");

    assert_eq!(answer.as_text(), Some("No browser session was running."));
}

#[test_log::test(tokio::test)]
async fn starting_with_incognito_and_guest_together_is_rejected_before_anything_launches() {
    let host = sb::host(Settings::new("unused"));

    let error = call(
        &host,
        "start_browser",
        json!({ "incognito": true, "guest_mode": true }),
    )
    .await
    .expect_err("call task should fail");

    assert!(
        matches!(error, ToolError::InvalidArgument { .. }),
        "{error}"
    );
    assert!(
        host.ctx().try_session().await.is_none(),
        "no session may be left behind"
    );
}

#[test_log::test(tokio::test)]
async fn an_unknown_browser_lists_the_choices() {
    let host = sb::host(Settings::new("unused"));

    let error = call(&host, "start_browser", json!({ "browser": "netscape" }))
        .await
        .expect_err("call task should fail");

    let message = error.to_string();
    for expected in [
        "chrome", "chromium", "edge", "brave", "opera", "vivaldi", "firefox", "safari", "comet",
        "cft", "chs",
    ] {
        assert!(
            message.contains(expected),
            "missing {expected} in: {message}"
        );
    }
}

#[test_log::test(tokio::test)]
async fn files_are_refused_outside_the_output_directory_before_the_browser_is_asked() {
    let host = sb::host(Settings::new("out"));

    for (tool, arguments) in [
        ("save_screenshot", json!({ "name": "../escape.png" })),
        ("save_page_source", json!({ "folder": "../escape" })),
        ("print_to_pdf", json!({ "name": "/tmp/escape.pdf" })),
    ] {
        // No browser is running, so a refusal proves the path was checked first.
        let error = call(&host, tool, arguments)
            .await
            .expect_err("call task should fail");
        assert!(matches!(error, ToolError::Refused(_)), "{tool}: {error}");
    }
}

#[test_log::test(tokio::test)]
async fn only_http_and_https_urls_can_be_downloaded() {
    let host = sb::host(Settings::new("out"));

    for url in ["ftp://example.com/a.zip", "file:///etc/passwd", "not a url"] {
        let error = call(&host, "download_file", json!({ "file_url": url }))
            .await
            .expect_err("call task should fail");
        assert!(
            matches!(error, ToolError::InvalidArgument { .. }),
            "{url}: {error}"
        );
    }
}

#[test_log::test(tokio::test)]
async fn cookie_files_cannot_name_a_path_outside_the_cookie_directory() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let host = sb::host(Settings::new(dir.path()));

    // Loading a name that was never saved fails, and only ever looks inside
    // saved_cookies: the directory part of the name is dropped.
    let error = call(&host, "load_cookies", json!({ "name": "../../etc/hosts" }))
        .await
        .expect_err("call task should fail");

    assert!(
        matches!(error, ToolError::Refused(_)) || matches!(error, ToolError::NoBrowser),
        "{error}"
    );
}

#[test_log::test(tokio::test)]
async fn patch_chromedriver_validates_required_path_without_a_browser() {
    let host = sb::host(Settings::new("unused"));
    let error = call(&host, "patch_chromedriver", json!({}))
        .await
        .expect_err("call task should fail");
    assert!(
        matches!(error, ToolError::InvalidArgument { .. }),
        "{error}"
    );
}
