//! The Pure CDP MCP server against a scripted browser, with no Chrome.
//!
//! Each test calls a tool the way a client would and checks the protocol
//! commands it produced, or the answer the model would read.
//! Run them with `cargo test --features "mcp-server test-util"`.

#![cfg(all(feature = "mcp-server", feature = "test-util"))]

use std::path::Path;

use seleniumbase_rs::mcp::cdp::{self, Cdp};
use seleniumbase_rs::mcp::{Host, Output, Settings, ToolError};
use seleniumbase_rs::sb_cdp::{Browser, MockCtrl};
use serde_json::{Map, Value, json};

/// Wraps a script result the way `Runtime.evaluate` returns it.
fn value(v: Value) -> Value {
    json!({ "result": { "value": v } })
}

/// A server whose browser session is already running on a mocked browser.
async fn running(output_dir: &Path) -> (Host<Cdp>, MockCtrl) {
    let host = cdp::host(Settings::new(output_dir));
    let (browser, mock) = Browser::new_mocked();
    host.ctx()
        .start(async { Ok::<_, ToolError>(Cdp::attach(browser).await?) })
        .await
        .expect("the mocked session starts");
    (host, mock)
}

fn arguments(v: Value) -> Map<String, Value> {
    v.as_object()
        .cloned()
        .expect("tool arguments are an object")
}

async fn call(host: &Host<Cdp>, tool: &str, v: Value) -> Result<Output, ToolError> {
    host.call(tool, arguments(v)).await
}

async fn text_of(host: &Host<Cdp>, tool: &str, v: Value) -> String {
    match call(host, tool, v).await {
        Ok(Output::Text(text)) => text,
        other => panic!("{tool} should answer with text, got {other:?}"),
    }
}

async fn json_of(host: &Host<Cdp>, tool: &str, v: Value) -> Value {
    match call(host, tool, v).await {
        Ok(Output::Json(value)) => value,
        other => panic!("{tool} should answer with JSON, got {other:?}"),
    }
}

/// Answers the helper calls a locator makes: a count, a centre point, and
/// visibility, from the given state.
fn script_locator(mock: &MockCtrl, present: usize, visible: bool) {
    mock.on("Runtime.evaluate", move |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains("__sbcdp.center(") {
            if present == 0 {
                value(json!({ "state": "absent" }))
            } else if !visible {
                value(json!({ "state": "hidden" }))
            } else {
                value(json!({ "x": 120.0, "y": 80.0, "covered": false }))
            }
        } else if expression.contains(".some(__sbcdp.visible)") {
            value(json!(visible && present > 0))
        } else if expression.contains("resolve(") && expression.contains(".length === 0") {
            value(json!(present == 0))
        } else if expression.contains("resolve(") && expression.contains(".length > 0") {
            value(json!(present > 0))
        } else if expression.contains("resolve(") && expression.contains(".length") {
            value(json!(present))
        } else {
            value(Value::Null)
        })
    });
}

const UPSTREAM_CDP_TOOLS: [&str; 24] = [
    "assert_condition",
    "check_if_condition",
    "click_element",
    "close_browser",
    "find_elements",
    "focus_element",
    "get_attributes",
    "get_content",
    "get_page_info",
    "hover_action",
    "manage_cookies",
    "manage_history",
    "manage_storage",
    "manage_tabs",
    "manage_window",
    "open_url",
    "run_javascript",
    "save_page",
    "scroll_page",
    "select_option",
    "solve_captcha",
    "start_browser",
    "type_text",
    "wait_for_condition",
];

/// The tools this crate adds for developing, debugging and testing.
const DEVELOPER_TOOLS: [&str; 14] = [
    "extract_forms",
    "extract_links",
    "extract_tables",
    "page_snapshot",
    "read_page_text",
    "audit_page",
    "capture_debug_bundle",
    "diagnose_environment",
    "diagnose_selector",
    "export_session_as_test",
    "get_console_messages",
    "get_failed_requests",
    "inspect_page",
    "suggest_selectors",
];

/// The tools only this server has, because only this engine exposes a
/// DevTools endpoint (and `run_plugin_task`, which runs the tasks of plugins on a browser of their own).
const CDP_ONLY_TOOLS: [&str; 4] = [
    "get_devtools_endpoint",
    "run_plugin_task",
    "start_har",
    "stop_har",
];

/// v0.18.0+ diagnostic, emulation, permission, header, load-state, semantic locator, batch, and plugin tools.
const MODERN_CDP_TOOLS: [&str; 13] = [
    "emulate_media",
    "enable_tools",
    "grant_permissions",
    "list_plugins",
    "locate_element",
    "perform_actions",
    "plugin_info",
    "reset_permissions",
    "security_headers",
    "set_extra_http_headers",
    "set_network_state",
    "wait_for_load_state",
    "web_vitals",
];

// ----------------------------------------------------------------------
// Catalogue
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn the_server_offers_every_tool_of_the_python_cdp_server_and_the_developer_tools() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let host = cdp::host(Settings::new(dir.path()));

    let mut offered = host.tool_names();
    offered.sort_unstable();

    let mut expected: Vec<&str> = UPSTREAM_CDP_TOOLS
        .into_iter()
        .chain(DEVELOPER_TOOLS)
        .chain(CDP_ONLY_TOOLS)
        .chain(MODERN_CDP_TOOLS)
        .collect();
    expected.sort_unstable();
    assert_eq!(offered, expected);
}

#[test_log::test(tokio::test)]
async fn every_tool_describes_itself_with_an_object_schema_and_a_title() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let host = cdp::host(Settings::new(dir.path()));

    for tool in host.describe_tools() {
        let name = tool.name.to_string();
        assert!(
            tool.description
                .as_deref()
                .is_some_and(|text| text.len() > 20),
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
            let required = required.as_str().expect("JSON value should be a string");
            assert!(
                properties.is_some_and(|p| p.contains_key(required)),
                "{name} requires {required}, which it does not declare"
            );
        }
        let annotations = tool
            .annotations
            .as_ref()
            .unwrap_or_else(|| panic!("{name} has no annotations"));
        assert!(annotations.title.is_some(), "{name} has no title");
    }
}

#[test_log::test(tokio::test)]
async fn annotations_are_honest_about_what_each_tool_does() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let host = cdp::host(Settings::new(dir.path()));
    let tools = host.describe_tools();
    let annotations = |name: &str| {
        tools
            .iter()
            .find(|tool| tool.name == name)
            .and_then(|tool| tool.annotations.clone())
            .expect("and then should succeed")
    };

    // Reading never changes anything.
    assert_eq!(annotations("get_content").read_only_hint, Some(true));
    // Clicking changes the page but is not destructive in itself.
    let click = annotations("click_element");
    assert_eq!(
        (click.read_only_hint, click.idempotent_hint),
        (Some(false), Some(false))
    );
    // Writing a file may replace one.
    assert_eq!(annotations("save_page").destructive_hint, Some(true));
    // One tool, actions of different kinds: no single answer is true.
    let history = annotations("manage_history");
    assert_eq!(history.read_only_hint, None);
    assert_eq!(history.destructive_hint, None);
}

// ----------------------------------------------------------------------
// Session
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn a_browser_tool_before_start_browser_says_to_start_one() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let host = cdp::host(Settings::new(dir.path()));

    let error = call(&host, "open_url", json!({ "url": "example.com" }))
        .await
        .expect_err("call task should fail");

    assert!(matches!(error, ToolError::NoBrowser));
    assert!(error.to_string().contains("start_browser"), "{error}");
}

#[test_log::test(tokio::test)]
async fn an_unknown_tool_is_reported_by_name() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    let error = call(&host, "make_coffee", json!({}))
        .await
        .expect_err("call task should fail");

    assert!(matches!(&error, ToolError::UnknownTool(name) if name == "make_coffee"));
}

#[test_log::test(tokio::test)]
async fn page_info_reports_not_running_until_a_browser_starts() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let host = cdp::host(Settings::new(dir.path()));

    assert_eq!(
        json_of(&host, "get_page_info", json!({})).await,
        json!({ "running": false })
    );
}

#[test_log::test(tokio::test)]
async fn the_devtools_endpoint_needs_a_running_browser() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let host = cdp::host(Settings::new(dir.path()));

    let answer = json_of(&host, "get_devtools_endpoint", json!({})).await;

    assert_eq!(answer["running"], false);
    assert!(
        answer["hint"]
            .as_str()
            .unwrap_or_default()
            .contains("start_browser")
    );
}

#[test_log::test(tokio::test)]
async fn the_devtools_endpoint_names_the_browser_and_the_configs_that_attach_to_it() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    let answer = json_of(&host, "get_devtools_endpoint", json!({})).await;

    assert_eq!(answer["running"], true);
    let http = answer["http_url"].as_str().expect("an HTTP address");
    assert!(http.starts_with("http://127.0.0.1:"), "{http}");
    assert!(
        answer["websocket_url"]
            .as_str()
            .is_some_and(|ws| ws.starts_with("ws://"))
    );
    let chrome_args =
        &answer["mcp_configs"]["chrome_devtools_mcp"]["mcpServers"]["chrome-devtools"]["args"];
    assert!(
        chrome_args
            .as_array()
            .expect("arguments")
            .contains(&json!(format!("--browserUrl={http}"))),
        "{chrome_args}"
    );
    let playwright_args =
        &answer["mcp_configs"]["playwright_mcp"]["mcpServers"]["playwright"]["args"];
    assert!(
        playwright_args
            .as_array()
            .expect("arguments")
            .contains(&json!(format!("--cdp-endpoint={http}"))),
        "{playwright_args}"
    );
}

#[test_log::test(tokio::test)]
async fn page_info_gathers_url_title_origin_and_user_agent() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(value(if expression.contains("location.origin") {
            json!("https://example.com")
        } else if expression.contains("userAgent") {
            json!("TestAgent/1.0")
        } else if expression.contains("document.title") {
            json!("Example Domain")
        } else {
            json!("https://example.com/page?q=1")
        }))
    });

    let info = json_of(&host, "get_page_info", json!({})).await;

    assert_eq!(info["running"], true);
    assert_eq!(info["origin"], "https://example.com");
    assert_eq!(info["title"], "Example Domain");
    assert_eq!(info["user_agent"], "TestAgent/1.0");
}

#[test_log::test(tokio::test)]
async fn starting_with_incognito_and_guest_together_is_an_error_before_anything_launches() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let host = cdp::host(Settings::new(dir.path()));

    let error = call(
        &host,
        "start_browser",
        json!({ "incognito": true, "guest": true }),
    )
    .await
    .expect_err("call task should fail");

    assert!(matches!(error, ToolError::Failed(_)), "{error}");
    assert!(
        host.ctx().try_session().await.is_none(),
        "no session may be left behind"
    );
}

#[test_log::test(tokio::test)]
async fn the_browser_binary_is_the_operators_choice_not_a_tool_argument() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let host = cdp::host(Settings::new(dir.path()));

    let start = host
        .describe_tools()
        .into_iter()
        .find(|tool| tool.name == "start_browser")
        .expect("start_browser is offered");
    let properties = start
        .input_schema
        .get("properties")
        .and_then(Value::as_object)
        .expect("an object schema");
    assert!(
        !properties.contains_key("browser_executable_path"),
        "a client must not choose the executable the server spawns"
    );

    let error = call(
        &host,
        "start_browser",
        json!({ "browser_executable_path": "/tmp/not-a-browser", "headless": true }),
    )
    .await
    .expect_err("call task should fail");
    assert!(
        matches!(error, ToolError::InvalidArgument { .. }),
        "{error}"
    );
    assert!(error.to_string().contains("SB_CHROME_BIN"), "{error}");
    assert!(
        host.ctx().try_session().await.is_none(),
        "the refusal comes before any launch"
    );
}

#[test_log::test(tokio::test)]
async fn the_operators_binary_and_use_chromium_do_not_mix() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let settings = Settings::builder()
        .output_dir(dir.path())
        .browser_binary("/opt/browsers/chrome")
        .build();
    assert_eq!(
        settings.browser_binary().map(Path::to_path_buf),
        Some(Path::new("/opt/browsers/chrome").to_path_buf())
    );
    let host = cdp::host(settings);

    let error = call(
        &host,
        "start_browser",
        json!({ "use_chromium": true, "headless": true }),
    )
    .await
    .expect_err("call task should fail");
    assert!(
        matches!(error, ToolError::InvalidArgument { .. }),
        "{error}"
    );
    assert!(error.to_string().contains("SB_CHROME_BIN"), "{error}");
    assert!(host.ctx().try_session().await.is_none());
}

#[test_log::test(tokio::test)]
async fn starting_twice_keeps_the_first_session() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    let answer = text_of(&host, "start_browser", json!({})).await;

    assert_eq!(answer, "A browser session is already running.");
}

#[test_log::test(tokio::test)]
async fn closing_ends_the_session_and_closing_again_is_harmless() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    assert_eq!(
        text_of(&host, "close_browser", json!({})).await,
        "The browser session was closed."
    );
    assert_eq!(
        text_of(&host, "close_browser", json!({})).await,
        "No browser session is currently running."
    );
    assert!(matches!(
        call(&host, "get_content", json!({}))
            .await
            .expect_err("call task should fail"),
        ToolError::NoBrowser
    ));
}

// ----------------------------------------------------------------------
// Navigation
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn open_url_adds_https_to_a_bare_host_and_waits_for_the_load() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;

    let answer = text_of(&host, "open_url", json!({ "url": "seleniumbase.io" })).await;

    assert_eq!(answer, "Navigated to seleniumbase.io");
    assert_eq!(
        mock.calls_to("Page.navigate")[0].params["url"],
        "https://seleniumbase.io"
    );
}

#[test_log::test(tokio::test)]
async fn a_missing_required_argument_names_the_argument() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    let error = call(&host, "open_url", json!({}))
        .await
        .expect_err("call task should fail");

    assert!(
        matches!(&error, ToolError::InvalidArgument { name, .. } if name == "url"),
        "{error}"
    );
}

#[test_log::test(tokio::test)]
async fn an_argument_of_the_wrong_type_is_rejected_not_coerced() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    let error = call(&host, "click_element", json!({ "selector": 7 }))
        .await
        .expect_err("call task should fail");

    assert!(
        matches!(error, ToolError::InvalidArgument { .. }),
        "{error}"
    );
}

#[test_log::test(tokio::test)]
async fn an_empty_selector_argument_is_refused_at_the_argument() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    let asked = mock.calls_to("Runtime.evaluate").len();

    for selector in ["", "   ", "my-app ::shadow"] {
        let error = call(&host, "click_element", json!({ "selector": selector }))
            .await
            .expect_err("call task should fail");

        assert!(
            matches!(&error, ToolError::InvalidArgument { name, .. } if name == "selector"),
            "{selector:?}: {error}"
        );
    }
    // The page was not asked anything: the argument was refused first.
    assert_eq!(mock.calls_to("Runtime.evaluate").len(), asked);
}

#[test_log::test(tokio::test)]
async fn reload_bypasses_the_cache() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;

    text_of(&host, "manage_history", json!({ "action": "reload" })).await;

    assert_eq!(mock.calls_to("Page.reload")[0].params["ignoreCache"], true);
}

#[test_log::test(tokio::test)]
async fn listing_history_reports_the_position_and_each_entry() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    mock.reply(
        "Page.getNavigationHistory",
        json!({ "currentIndex": 1, "entries": [
            { "id": 7, "url": "https://a.test/", "userTypedURL": "a.test", "title": "A", "transitionType": "typed" },
            { "id": 8, "url": "https://b.test/", "userTypedURL": "https://b.test/", "title": "B", "transitionType": "link" },
        ]}),
    );

    let history = json_of(&host, "manage_history", json!({})).await;

    assert_eq!(history["position"], 1);
    assert_eq!(history["entries"][0]["user_typed_url"], "a.test");
    assert_eq!(history["entries"][1]["transition_type"], "link");
    assert_eq!(
        history["entries"]
            .as_array()
            .expect("JSON value should be an array")
            .len(),
        2
    );
}

// ----------------------------------------------------------------------
// Reading
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn finding_nothing_is_an_empty_answer_not_an_error() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    script_locator(&mock, 0, false);

    let found = json_of(
        &host,
        "find_elements",
        json!({ "selector": ".none", "timeout": 0.1 }),
    )
    .await;

    assert_eq!(found, json!({ "count": 0, "matches": [] }));
}

#[test_log::test(tokio::test)]
async fn get_content_reads_text_by_default_from_the_body() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(value(if expression.contains(".length > 0") {
            json!(true)
        } else {
            json!("Hello page")
        }))
    });

    let text = text_of(&host, "get_content", json!({ "timeout": 0.1 })).await;

    assert_eq!(text, "Hello page");
    let sent = mock
        .calls_to("Runtime.evaluate")
        .pop()
        .expect("collection should be non-empty")
        .params["expression"]
        .as_str()
        .expect("JSON value should be a string")
        .to_owned();
    assert!(
        sent.contains("body"),
        "the default selector is the body: {sent}"
    );
}

#[test_log::test(tokio::test)]
async fn an_unknown_output_format_lists_the_choices() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    let error = call(&host, "get_content", json!({ "output_format": "markdown" }))
        .await
        .expect_err("call task should fail");

    let message = error.to_string();
    assert!(
        message.contains("text") && message.contains("html") && message.contains("urls"),
        "{message}"
    );
}

#[tokio::test(start_paused = true)]
async fn checking_a_missing_element_answers_false_without_waiting() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    script_locator(&mock, 0, false);

    let started = tokio::time::Instant::now();
    let present = json_of(
        &host,
        "check_if_condition",
        json!({ "check": "present", "selector": "#x" }),
    )
    .await;
    let visible = json_of(&host, "check_if_condition", json!({ "selector": "#x" })).await;
    let text = json_of(
        &host,
        "check_if_condition",
        json!({ "selector": "#x", "text": "hi" }),
    )
    .await;

    assert_eq!(
        (present, visible, text),
        (json!(false), json!(false), json!(false))
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "a check must not wait"
    );
}

// ----------------------------------------------------------------------
// Interacting
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn click_element_presses_at_the_elements_centre() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    script_locator(&mock, 1, true);

    let answer = text_of(&host, "click_element", json!({ "selector": "#go" })).await;

    assert_eq!(answer, "Clicked #go");
    let kinds: Vec<_> = mock
        .calls_to("Input.dispatchMouseEvent")
        .iter()
        .map(|call| {
            call.params["type"]
                .as_str()
                .expect("JSON value should be a string")
                .to_owned()
        })
        .collect();
    assert_eq!(kinds, ["mouseMoved", "mousePressed", "mouseReleased"]);
}

#[test_log::test(tokio::test)]
async fn nth_counts_from_one_and_zero_is_rejected() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    script_locator(&mock, 3, true);

    let answer = text_of(
        &host,
        "click_element",
        json!({ "selector": "li", "nth": 2 }),
    )
    .await;
    assert_eq!(answer, "Clicked match #2 of li");
    let chains: Vec<_> = mock
        .calls_to("Runtime.evaluate")
        .into_iter()
        .filter_map(|call| call.params["expression"].as_str().map(str::to_owned))
        .filter(|expression| expression.contains(r#""nth":"#))
        .collect();
    assert!(
        chains.iter().any(|chain| chain.contains(r#""nth":1"#)),
        "the second match is index 1: {chains:?}"
    );

    let error = call(
        &host,
        "click_element",
        json!({ "selector": "li", "nth": 0 }),
    )
    .await
    .expect_err("call task should fail");
    assert!(
        matches!(error, ToolError::InvalidArgument { .. }),
        "{error}"
    );
}

#[test_log::test(tokio::test)]
async fn clicking_only_if_visible_leaves_a_hidden_element_alone() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    script_locator(&mock, 0, false);

    let answer = text_of(
        &host,
        "click_element",
        json!({ "selector": "#popup", "only_if_visible": true }),
    )
    .await;

    assert!(answer.contains("nothing was clicked"), "{answer}");
    assert!(mock.calls_to("Input.dispatchMouseEvent").is_empty());
}

#[test_log::test(tokio::test)]
async fn click_all_matches_clicks_each_visible_one() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    script_locator(&mock, 3, true);

    let answer = text_of(
        &host,
        "click_element",
        json!({ "selector": "input", "all_matches": true }),
    )
    .await;

    assert_eq!(answer, "Clicked 3 visible matches of input");
    let presses = mock
        .calls_to("Input.dispatchMouseEvent")
        .iter()
        .filter(|call| call.params["type"] == "mousePressed")
        .count();
    assert_eq!(presses, 3);
}

#[test_log::test(tokio::test)]
async fn hover_and_click_needs_a_second_selector() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    script_locator(&mock, 1, true);

    let error = call(
        &host,
        "hover_action",
        json!({ "selector": "#menu", "action": "hover_and_click" }),
    )
    .await
    .expect_err("call task should fail");

    assert!(
        matches!(&error, ToolError::InvalidArgument { name, .. } if name == "secondary_selector"),
        "{error}"
    );
}

#[test_log::test(tokio::test)]
async fn typing_modes_differ_in_how_the_text_reaches_the_page() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    script_locator(&mock, 1, true);

    // append: key by key, and a newline presses Enter.
    text_of(
        &host,
        "type_text",
        json!({ "selector": "#q", "text": "ab\n", "mode": "append" }),
    )
    .await;
    let keys: Vec<_> = mock
        .calls_to("Input.dispatchKeyEvent")
        .iter()
        .filter(|call| call.params["type"] == "keyDown")
        .map(|call| {
            call.params["key"]
                .as_str()
                .expect("JSON value should be a string")
                .to_owned()
        })
        .collect();
    assert_eq!(keys, ["a", "b", "Enter"]);
    assert!(mock.calls_to("Input.insertText").is_empty());

    // fast_type: inserted whole, with Enter between lines.
    text_of(
        &host,
        "type_text",
        json!({ "selector": "#q", "text": "one\ntwo", "mode": "fast_type" }),
    )
    .await;
    let inserted: Vec<_> = mock
        .calls_to("Input.insertText")
        .iter()
        .map(|call| {
            call.params["text"]
                .as_str()
                .expect("JSON value should be a string")
                .to_owned()
        })
        .collect();
    assert_eq!(inserted, ["one", "two"]);

    // set_value: no key events at all.
    let before = mock.calls_to("Input.dispatchKeyEvent").len();
    text_of(
        &host,
        "type_text",
        json!({ "selector": "#q", "text": "42", "mode": "set_value" }),
    )
    .await;
    assert_eq!(mock.calls_to("Input.dispatchKeyEvent").len(), before);
    let last = mock
        .calls_to("Runtime.evaluate")
        .pop()
        .expect("collection should be non-empty")
        .params["expression"]
        .as_str()
        .expect("JSON value should be a string")
        .to_owned();
    assert!(last.contains("setValue"), "{last}");
}

#[test_log::test(tokio::test)]
async fn select_option_accepts_an_index_as_a_number_or_a_string() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    script_locator(&mock, 1, true);

    text_of(
        &host,
        "select_option",
        json!({ "dropdown_selector": "select", "value": 2, "by": "index" }),
    )
    .await;
    text_of(
        &host,
        "select_option",
        json!({ "dropdown_selector": "select", "value": "2", "by": "index" }),
    )
    .await;

    let selects: Vec<_> = mock
        .calls_to("Runtime.evaluate")
        .into_iter()
        .filter_map(|call| call.params["expression"].as_str().map(str::to_owned))
        .filter(|expression| expression.contains("__sbcdp.selectOption("))
        .collect();
    assert_eq!(selects.len(), 2);
    assert_eq!(
        selects[0], selects[1],
        "a number and its string must select the same option"
    );
    assert!(selects[0].contains(r#"'index', "2""#), "{selects:?}");

    let error = call(
        &host,
        "select_option",
        json!({ "dropdown_selector": "select", "value": "two", "by": "index" }),
    )
    .await
    .expect_err("call task should fail");
    assert!(
        matches!(error, ToolError::InvalidArgument { .. }),
        "{error}"
    );
}

// ----------------------------------------------------------------------
// Waiting and asserting
// ----------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn waiting_for_seconds_passed_sleeps_for_the_timeout() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    let started = tokio::time::Instant::now();
    let answer = text_of(
        &host,
        "wait_for_condition",
        json!({ "state": "seconds_passed", "timeout": 0.2 }),
    )
    .await;

    assert!(started.elapsed() >= std::time::Duration::from_millis(200));
    assert_eq!(answer, "Waited for 0.2s");
}

#[test_log::test(tokio::test)]
async fn waiting_without_a_selector_or_text_is_an_argument_error() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    let error = call(&host, "wait_for_condition", json!({ "state": "visible" }))
        .await
        .expect_err("call task should fail");

    assert!(
        matches!(error, ToolError::InvalidArgument { .. }),
        "{error}"
    );
}

#[test_log::test(tokio::test)]
async fn a_wait_that_times_out_is_an_error_naming_the_element_and_state() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    script_locator(&mock, 0, false);

    let error = call(
        &host,
        "wait_for_condition",
        json!({ "state": "visible", "selector": ".spinner", "timeout": 0.2 }),
    )
    .await
    .expect_err("call task should fail");

    let message = error.to_string();
    assert!(
        message.contains(".spinner") && message.contains("visible"),
        "{message}"
    );
}

#[tokio::test(start_paused = true)]
async fn title_and_url_assertions_are_immediate() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(value(if expression.contains("document.title") {
            json!("Example Domain")
        } else {
            json!("https://example.com/path")
        }))
    });

    let started = tokio::time::Instant::now();
    text_of(
        &host,
        "assert_condition",
        json!({ "check": "title", "expected": "Example Domain" }),
    )
    .await;
    text_of(
        &host,
        "assert_condition",
        json!({ "check": "url_contains", "expected": "/path" }),
    )
    .await;
    let wrong = call(
        &host,
        "assert_condition",
        json!({ "check": "title", "expected": "Other" }),
    )
    .await
    .expect_err("call task should fail");

    assert!(wrong.to_string().contains("Other"), "{wrong}");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "title and URL checks must not wait"
    );
}

#[test_log::test(tokio::test)]
async fn an_assertion_that_needs_an_expected_value_says_so() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    let error = call(&host, "assert_condition", json!({ "check": "url" }))
        .await
        .expect_err("call task should fail");

    assert!(
        matches!(&error, ToolError::InvalidArgument { name, .. } if name == "expected"),
        "{error}"
    );
}

// ----------------------------------------------------------------------
// Browser state
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn cookies_are_saved_inside_the_cookie_directory_whatever_the_filename() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    mock.reply(
        "Network.getAllCookies",
        json!({ "cookies": [{ "name": "sid", "value": "abc", "domain": "a.test", "path": "/",
                              "expires": -1, "httpOnly": true, "secure": true }] }),
    );

    let answer = text_of(
        &host,
        "manage_cookies",
        json!({ "action": "save", "filename": "../../etc/passwd" }),
    )
    .await;

    assert!(answer.contains("passwd.txt"), "{answer}");
    let saved = dir.path().join("saved_cookies").join("passwd.txt");
    assert!(
        saved.is_file(),
        "the file must land in the cookie directory"
    );
    assert!(
        !dir.path()
            .join("..")
            .join("..")
            .join("etc")
            .join("passwd.txt")
            .exists()
    );
}

#[test_log::test(tokio::test)]
async fn cookies_saved_by_one_call_can_be_loaded_by_another() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    mock.reply(
        "Network.getAllCookies",
        json!({ "cookies": [{ "name": "sid", "value": "abc", "domain": "a.test", "path": "/",
                              "expires": -1, "httpOnly": false, "secure": false }] }),
    );

    text_of(
        &host,
        "manage_cookies",
        json!({ "action": "save", "filename": "login" }),
    )
    .await;
    text_of(
        &host,
        "manage_cookies",
        json!({ "action": "load", "filename": "login.txt" }),
    )
    .await;

    let sent = &mock.calls_to("Network.setCookies")[0].params["cookies"];
    assert_eq!(sent[0]["name"], "sid");
    assert_eq!(sent[0]["value"], "abc");
}

#[test_log::test(tokio::test)]
async fn loading_cookies_that_were_never_saved_is_refused() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    let error = call(
        &host,
        "manage_cookies",
        json!({ "action": "load", "filename": "ghost" }),
    )
    .await
    .expect_err("call task should fail");

    assert!(matches!(error, ToolError::Refused(_)), "{error}");
}

#[test_log::test(tokio::test)]
async fn setting_storage_requires_a_value() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    let error = call(
        &host,
        "manage_storage",
        json!({ "key": "theme", "action": "set" }),
    )
    .await
    .expect_err("call task should fail");

    assert!(
        matches!(&error, ToolError::InvalidArgument { name, .. } if name == "value"),
        "{error}"
    );
}

#[test_log::test(tokio::test)]
async fn scrolling_by_a_negative_amount_is_rejected() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    let error = call(
        &host,
        "scroll_page",
        json!({ "direction": "down", "amount": -5 }),
    )
    .await
    .expect_err("call task should fail");

    assert!(
        matches!(error, ToolError::InvalidArgument { .. }),
        "{error}"
    );
    assert_eq!(
        text_of(&host, "scroll_page", json!({ "direction": "top" })).await,
        "Scrolled to the top."
    );
}

#[test_log::test(tokio::test)]
async fn set_rect_needs_all_four_numbers() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    let error = call(
        &host,
        "manage_window",
        json!({ "action": "set_rect", "x": 0, "y": 0, "width": 800 }),
    )
    .await
    .expect_err("call task should fail");

    assert!(
        matches!(error, ToolError::InvalidArgument { .. }),
        "{error}"
    );
}

#[test_log::test(tokio::test)]
async fn opening_a_tab_switches_to_it_and_later_commands_go_there() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;

    let answer = text_of(
        &host,
        "manage_tabs",
        json!({ "action": "open_new_tab", "url": "https://b.test" }),
    )
    .await;

    assert!(answer.contains("switch_to=true"), "{answer}");
    assert_eq!(mock.calls_to("Target.createTarget").len(), 1);
    assert!(!mock.calls_to("Page.bringToFront").is_empty());
}

#[test_log::test(tokio::test)]
async fn switching_to_a_tab_out_of_range_lists_how_many_there_are() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, _mock) = running(dir.path()).await;

    let error = call(
        &host,
        "manage_tabs",
        json!({ "action": "switch_to_tab", "tab_index": 5 }),
    )
    .await
    .expect_err("call task should fail");

    let message = error.to_string();
    assert!(
        message.contains("out of range") && message.contains('1'),
        "{message}"
    );
}

#[test_log::test(tokio::test)]
async fn listing_tabs_numbers_them() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    mock.reply(
        "Target.getTargets",
        json!({ "targetInfos": [
            { "targetId": "T1", "type": "page", "url": "https://a.test/", "title": "A" },
            { "targetId": "T2", "type": "page", "url": "https://b.test/", "title": "B" },
        ]}),
    );

    let tabs = json_of(&host, "manage_tabs", json!({})).await;

    assert_eq!(
        tabs[0],
        json!({ "index": 0, "url": "https://a.test/", "title": "A" })
    );
    assert_eq!(tabs[1]["index"], 1);
}

#[test_log::test(tokio::test)]
async fn solving_a_captcha_on_a_page_without_one_does_nothing() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    script_locator(&mock, 0, false);

    let answer = text_of(&host, "solve_captcha", json!({})).await;

    assert_eq!(answer, "No supported CAPTCHA was found on the page.");
    assert!(mock.calls_to("Input.dispatchMouseEvent").is_empty());
}

// ----------------------------------------------------------------------
// Output and scripting
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn a_screenshot_is_written_into_the_output_directory() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    // "PNG!" in base64.
    mock.reply("Page.captureScreenshot", json!({ "data": "UE5HIQ==" }));

    let answer = text_of(&host, "save_page", json!({ "folder": "shots" })).await;

    let path = dir.path().join("shots").join("screenshot.png");
    assert!(answer.contains("screenshot.png"), "{answer}");
    assert_eq!(std::fs::read(path).expect("read file bytes"), b"PNG!");
}

#[test_log::test(tokio::test)]
async fn saving_outside_the_output_directory_is_refused() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    mock.reply("Page.captureScreenshot", json!({ "data": "UE5HIQ==" }));

    for arguments in [
        json!({ "filename": "../escape.png" }),
        json!({ "folder": "../escape" }),
        json!({ "filename": "/tmp/escape.png" }),
    ] {
        let error = call(&host, "save_page", arguments.clone())
            .await
            .expect_err("call task should fail");
        assert!(
            matches!(error, ToolError::Refused(_)),
            "{arguments}: {error}"
        );
    }
    assert!(
        mock.calls_to("Page.captureScreenshot").is_empty(),
        "nothing is captured for a refused path"
    );
}

#[test_log::test(tokio::test)]
async fn javascript_results_come_back_as_json() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    mock.reply(
        "Runtime.evaluate",
        value(json!({ "n": 3, "tags": ["a", "b"] })),
    );

    let result = json_of(&host, "run_javascript", json!({ "expression": "({n: 3})" })).await;

    assert_eq!(result, json!({ "n": 3, "tags": ["a", "b"] }));
}

#[test_log::test(tokio::test)]
async fn a_script_error_reaches_the_model_as_a_readable_error() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    mock.reply(
        "Runtime.evaluate",
        json!({ "exceptionDetails": { "exception": { "description": "ReferenceError: nope is not defined" } } }),
    );

    let error = call(&host, "run_javascript", json!({ "expression": "nope" }))
        .await
        .expect_err("call task should fail");

    assert!(error.to_string().contains("nope is not defined"), "{error}");
}

// ----------------------------------------------------------------------
// v0.18.0 Parity & Modern Tools
// ----------------------------------------------------------------------

#[test_log::test(tokio::test)]
async fn save_page_supports_full_page_screenshots_and_pdf_options() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    mock.reply("Page.captureScreenshot", json!({ "data": "UE5HIQ==" }));
    mock.reply("Page.printToPDF", json!({ "data": "JVBERg==" }));

    text_of(
        &host,
        "save_page",
        json!({ "format": "screenshot", "full_page": true, "filename": "full.png" }),
    )
    .await;
    let shot_calls = mock.calls_to("Page.captureScreenshot");
    assert_eq!(shot_calls[0].params["captureBeyondViewport"], true);
    assert_eq!(
        std::fs::read(dir.path().join("full.png")).expect("read file bytes"),
        b"PNG!"
    );

    text_of(
        &host,
        "save_page",
        json!({
            "format": "pdf",
            "filename": "report.pdf",
            "landscape": true,
            "print_background": false,
            "scale": 1.25,
            "paper_width": 8.5,
            "paper_height": 11.0,
            "margin_top": 0.5,
            "page_ranges": "1-2"
        }),
    )
    .await;
    let pdf_calls = mock.calls_to("Page.printToPDF");
    assert_eq!(pdf_calls[0].params["landscape"], true);
    assert_eq!(pdf_calls[0].params["printBackground"], false);
    assert_eq!(pdf_calls[0].params["scale"], 1.25);
    assert_eq!(pdf_calls[0].params["paperWidth"], 8.5);
    assert_eq!(pdf_calls[0].params["marginTop"], 0.5);
    assert_eq!(pdf_calls[0].params["pageRanges"], "1-2");
    assert_eq!(
        std::fs::read(dir.path().join("report.pdf")).expect("read file bytes"),
        b"%PDF"
    );
}

#[test_log::test(tokio::test)]
async fn list_plugins_and_plugin_info_work_without_a_browser() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let host = cdp::host(Settings::new(dir.path()));

    let listed = text_of(&host, "list_plugins", json!({})).await;
    assert!(!listed.is_empty());

    let missing = call(&host, "plugin_info", json!({ "name": "no-such-plugin" }))
        .await
        .expect_err("call task should fail");
    assert!(
        matches!(missing, ToolError::InvalidArgument { ref name, .. } if name == "name"),
        "{missing}"
    );
}

#[test_log::test(tokio::test)]
async fn modern_diagnostics_emulation_headers_and_permissions_dispatch_to_cdp() {
    use httpmock::prelude::*;

    let server = MockServer::start_async().await;
    let _mock_ep = server
        .mock_async(|when, then| {
            when.method(GET).path("/headers");
            then.status(200)
                .header("Content-Security-Policy", "default-src 'self'")
                .body("ok");
        })
        .await;
    let target_url = format!("{}/headers", server.base_url());

    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;

    mock.on("Runtime.evaluate", move |params| {
        let expr = params["expression"].as_str().unwrap_or_default();
        if expr.contains("location.href") {
            Ok(value(json!(target_url)))
        } else if expr.contains("readyState") {
            Ok(value(json!("complete")))
        } else {
            Ok(value(json!({
                "lcp_ms": 1150.0,
                "cls": 0.01,
                "inp_ms": 35.0,
                "fcp_ms": 620.0,
                "ttfb_ms": 95.0
            })))
        }
    });

    let vitals = json_of(&host, "web_vitals", json!({})).await;
    assert_eq!(vitals["lcp_ms"], 1150.0);
    assert_eq!(vitals["ttfb_ms"], 95.0);

    let sec = json_of(&host, "security_headers", json!({ "policy": "baseline" })).await;
    assert_eq!(sec["passed"], false);
    assert!(
        sec["findings"]
            .to_string()
            .contains("x-content-type-options"),
        "{sec}"
    );

    json_of(
        &host,
        "emulate_media",
        json!({
            "media": "print",
            "color_scheme": "dark",
            "reduced_motion": "reduce"
        }),
    )
    .await;
    let media_calls = mock.calls_to("Emulation.setEmulatedMedia");
    assert_eq!(media_calls[0].params["media"], "print");

    let net = json_of(&host, "set_network_state", json!({ "state": "offline" })).await;
    assert_eq!(net["state"], "offline");
    let offline_calls = mock.calls_to("Network.emulateNetworkConditions");
    assert_eq!(offline_calls[0].params["offline"], true);

    json_of(
        &host,
        "set_extra_http_headers",
        json!({ "headers": { "X-Api-Key": "demo" } }),
    )
    .await;
    assert_eq!(
        mock.calls_to("Network.setExtraHTTPHeaders")[0].params["headers"]["X-Api-Key"],
        "demo"
    );

    json_of(
        &host,
        "grant_permissions",
        json!({ "permissions": ["geolocation", "notifications"] }),
    )
    .await;
    assert_eq!(
        mock.calls_to("Browser.grantPermissions")[0].params["permissions"],
        json!(["geolocation", "notifications"])
    );
    text_of(&host, "reset_permissions", json!({})).await;
    assert_eq!(mock.calls_to("Browser.resetPermissions").len(), 1);

    let loaded = json_of(
        &host,
        "wait_for_load_state",
        json!({ "state": "domcontentloaded", "timeout": 1.0 }),
    )
    .await;
    assert_eq!(loaded["state"], "domcontentloaded");
}

#[test_log::test(tokio::test)]
async fn locate_element_supports_semantic_locators_and_actions() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = running(dir.path()).await;
    mock.on("Runtime.evaluate", move |params| {
        let expr = params["expression"].as_str().unwrap_or_default();
        Ok(value(if expr.contains("__sbcdp.center(") {
            json!({ "x": 40.0, "y": 20.0, "covered": false })
        } else if expr.contains("__sbcdp.info") {
            json!([{ "tag": "button", "text": "Save", "html": "<button>Save</button>", "attributes": {}, "rect": { "x": 0.0, "y": 0.0, "width": 50.0, "height": 20.0 }, "visible": true }])
        } else if expr.contains(".length > 0") {
            json!(true)
        } else if expr.contains(".length") {
            json!(1)
        } else {
            Value::Null
        }))
    });

    let found = json_of(
        &host,
        "locate_element",
        json!({ "by": "role", "value": "button", "name": "Save", "action": "inspect" }),
    )
    .await;
    assert_eq!(found["count"], 1);
    assert_eq!(found["matches"][0]["tag_name"], "button");

    let clicked = text_of(
        &host,
        "locate_element",
        json!({ "by": "test_id", "value": "submit-btn", "action": "click" }),
    )
    .await;
    assert_eq!(clicked, "Clicked element located by test_id.");
}
