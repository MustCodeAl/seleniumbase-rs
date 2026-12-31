//! Unit tests for the shared WebDriver MCP tool handlers.

use serde_json::json;

use super::session::build_start_browser_plan;
use super::*;
use crate::browser::config::{Browser, BrowserConfig, DriverMode};
use crate::common::webdriver_mock::{MockWebDriver, Reply};
use crate::config::plugins::PluginSelection;
use crate::mcp::support::parse_plugins_subset;

/// A page with two cookies, one of them `HttpOnly`, which scripts cannot read.
fn page_with_cookies() -> MockWebDriver {
    MockWebDriver::start(json!({}), |request| {
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/cookie") => Reply::Value(json!([
                {
                    "name": "sid", "value": "s3cret", "path": "/",
                    "httpOnly": true, "secure": true
                },
                { "name": "theme", "value": "dark", "path": "/" }
            ])),
            _ => Reply::Value(Value::Null),
        }
    })
}

#[tokio::test]
async fn a_debug_bundle_lists_the_names_of_the_cookies_http_only_ones_too_and_no_values() {
    let driver = page_with_cookies();
    let mut sb = Box::pin(driver.base_case()).await;

    let names = DevSession::cookie_names(&mut sb)
        .await
        .expect("DevSession::cookie_names should succeed");

    assert_eq!(names, ["sid", "theme"]);
}

#[test]
fn start_schema_includes_optional_plugins_string_array() {
    let schema = start_schema().to_json();
    assert_eq!(schema["properties"]["plugins"]["type"], "array");
    assert_eq!(schema["properties"]["plugins"]["items"]["type"], "string");
}

#[test]
fn parse_plugins_subset_selects_operator_subset_and_refuses_unenabled() {
    let operator = PluginSelection::new()
        .enable("shield")
        .enable("block-resources")
        .options("shield", json!({ "level": "strict" }));

    let omitted = Args::new(serde_json::Map::new());
    assert_eq!(
        parse_plugins_subset(&omitted, &operator).expect("parse plugins subset should succeed"),
        None
    );

    let mut map = serde_json::Map::new();
    map.insert("plugins".to_owned(), json!(["shield", "shield"]));
    let subset = parse_plugins_subset(&Args::new(map), &operator)
        .expect("parse plugins subset should succeed")
        .expect("subset selected");
    assert_eq!(subset.enabled(), ["shield"]);
    assert_eq!(
        subset.options_of("shield"),
        Some(&json!({ "level": "strict" }))
    );

    let mut empty_map = serde_json::Map::new();
    empty_map.insert("plugins".to_owned(), json!([]));
    let none = parse_plugins_subset(&Args::new(empty_map), &operator)
        .expect("parse plugins subset should succeed")
        .expect("empty subset");
    assert!(none.is_empty());

    let mut bad_map = serde_json::Map::new();
    bad_map.insert("plugins".to_owned(), json!(["tor"]));
    let err = parse_plugins_subset(&Args::new(bad_map), &operator)
        .expect_err("parse plugins subset should fail");
    assert!(
        matches!(&err, ToolError::InvalidArgument { name, .. } if name == "plugins"),
        "{err:?}"
    );
    assert!(err.to_string().contains("`tor` is not enabled"), "{err}");

    let mut bad_elem = serde_json::Map::new();
    bad_elem.insert("plugins".to_owned(), json!([123]));
    assert!(parse_plugins_subset(&Args::new(bad_elem), &operator).is_err());
}

#[test]
fn start_schema_lists_all_supported_browsers_and_chromium_uc_description() {
    let schema = start_schema().to_json();
    let choices: Vec<&str> = schema["properties"]["browser"]["enum"]
        .as_array()
        .expect("browser enum")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for expected in [
        "chrome", "chromium", "edge", "brave", "opera", "vivaldi", "firefox", "safari", "comet",
        "cft", "chs",
    ] {
        assert!(
            choices.contains(&expected),
            "missing {expected} in {choices:?}"
        );
    }
}

#[test]
fn start_browser_config_supports_all_browsers_chromium_uc_and_firefox_incognito() {
    use crate::base::options::LaunchSwitch;

    for (name, expected_browser, expected_uc) in [
        ("chrome", Browser::Chrome, true),
        ("chromium", Browser::Chromium, true),
        ("edge", Browser::Edge, true),
        ("brave", Browser::Brave, true),
        ("opera", Browser::Opera, true),
        ("vivaldi", Browser::Vivaldi, true),
        ("comet", Browser::Comet, true),
        ("cft", Browser::ChromeForTesting, true),
        ("chs", Browser::ChromeHeadlessShell, false),
        ("firefox", Browser::Firefox, false),
        ("safari", Browser::Safari, false),
    ] {
        let mut map = serde_json::Map::new();
        map.insert("browser".to_owned(), json!(name));
        map.insert("uc".to_owned(), json!(true));
        map.insert("headless".to_owned(), json!(true));
        let parsed = build_start_browser_plan(&Args::new(map))
            .unwrap_or_else(|err| panic!("{name} should be accepted: {err}"));
        assert_eq!(parsed.choice, name, "{name}");
        assert_eq!(parsed.uc, expected_uc, "uc parity for {name}");
        let cfg = parsed.builder.build().expect("valid browser config");
        assert_eq!(cfg.browser.kind, expected_browser, "{name}");
        if expected_uc {
            assert_eq!(cfg.session.driver_mode(), DriverMode::Uc, "{name}");
        } else {
            assert_ne!(cfg.session.driver_mode(), DriverMode::Uc, "{name}");
        }
    }

    // Firefox incognito must set LaunchSwitch::Incognito (so capabilities emits `-private`).
    let mut ff = serde_json::Map::new();
    ff.insert("browser".to_owned(), json!("firefox"));
    ff.insert("incognito".to_owned(), json!(true));
    let ff_plan = build_start_browser_plan(&Args::new(ff)).expect("firefox incognito");
    let ff_cfg = ff_plan.builder.build().expect("valid firefox config");
    assert!(
        ff_cfg.browser.has(LaunchSwitch::Incognito),
        "Firefox incognito must set LaunchSwitch::Incognito"
    );

    // Edge guest_mode sets LaunchSwitch::Guest; Safari/Firefox do not fail.
    let mut edge_guest = serde_json::Map::new();
    edge_guest.insert("browser".to_owned(), json!("edge"));
    edge_guest.insert("guest_mode".to_owned(), json!(true));
    let edge_cfg = build_start_browser_plan(&Args::new(edge_guest))
        .expect("edge guest")
        .builder
        .build()
        .expect("valid edge config");
    assert!(edge_cfg.browser.has(LaunchSwitch::Guest));
}

async fn sb_with_pure_cdp(
    output_dir: &std::path::Path,
) -> (crate::mcp::Host<BaseCase>, crate::sb_cdp::MockCtrl) {
    let (browser, mock) = crate::sb_cdp::Browser::new_mocked();
    let page = browser.default_page().await.expect("mocked page");
    let session = crate::browser::session::BrowserSession::attach_page(page);
    let case = BaseCase::with_session(BrowserConfig::default(), session);
    let host = crate::mcp::sb::host(crate::mcp::Settings::new(output_dir));
    host.ctx()
        .start(async move { Ok::<_, ToolError>(case) })
        .await
        .expect("attach pure cdp BaseCase");
    (host, mock)
}

#[tokio::test]
async fn sb_get_failed_requests_records_real_cdp_and_bidi_failures_and_errors_on_safari() {
    // 1. Pure CDP attached BaseCase records Network.* failures.
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = sb_with_pure_cdp(dir.path()).await;
    mock.on("Runtime.evaluate", |_| {
        Ok(json!({ "result": { "value": { "supported": true, "checked": 0, "status_unknown": 0, "failed": [] } } }))
    });
    let first = host
        .call(
            "get_failed_requests",
            serde_json::from_value(json!({ "watch": true })).expect("deserialize JSON value"),
        )
        .await
        .expect("watch succeeds on pure cdp BaseCase")
        .as_json()
        .cloned()
        .expect("deserialize JSON value");
    assert_eq!(first["watching"], true);
    mock.emit(
        "Network.loadingFailed",
        json!({ "requestId": "r1", "type": "XHR", "errorText": "net::ERR_FAILED" }),
        Some("S1"),
    );
    let recorded = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let res = host
                .call("get_failed_requests", serde_json::Map::new())
                .await
                .expect("invoke call")
                .as_json()
                .cloned()
                .expect("expected cloned option value");
            if res["recorded"]["total"] == 1 {
                break res;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("CDP failure recorded on sb");
    assert_eq!(
        recorded["recorded"]["failures"][0]["error"],
        "net::ERR_FAILED"
    );
}

#[tokio::test]
async fn sb_get_failed_requests_records_bidi_failures() {
    use crate::common::webdriver_mock::MockBidiServer;

    let dir = tempfile::tempdir().expect("create temp directory");
    // WebDriver BiDi BaseCase records network.responseCompleted >= 400 and network.fetchError.
    let bidi_server = MockBidiServer::start(|_| Ok(json!({}))).await;
    let bidi_driver = MockWebDriver::start(
        json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
        |request| match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/execute/sync") => Reply::Value(json!({
                "supported": true, "checked": 0, "status_unknown": 0, "failed": []
            })),
            _ => Reply::Value(Value::Null),
        },
    );
    let mut cfg = BrowserConfig::builder()
        .browser(Browser::Firefox)
        .webdriver_url(bidi_driver.url())
        .bidi(true)
        .build()
        .expect("valid bidi config");
    cfg.session.auto_start_driver = false;
    let bidi_case = Box::pin(BaseCase::new(cfg))
        .await
        .expect("connect bidi BaseCase");
    let bidi_host = crate::mcp::sb::host(crate::mcp::Settings::new(dir.path()));
    bidi_host
        .ctx()
        .start(async move { Ok::<_, ToolError>(bidi_case) })
        .await
        .expect("start bidi host");
    let bidi_watch = bidi_host
        .call(
            "get_failed_requests",
            serde_json::from_value(json!({ "watch": true })).expect("deserialize JSON value"),
        )
        .await
        .expect("watch succeeds on BiDi BaseCase")
        .as_json()
        .cloned()
        .expect("deserialize JSON value");
    assert_eq!(bidi_watch["watching"], true);
    bidi_server.send_event(
        "network.responseCompleted",
        json!({
            "context": "ctx-1",
            "request": { "request": "req-1", "url": "https://api.test/fail", "method": "GET", "headers": [], "cookies": [] },
            "response": { "url": "https://api.test/fail", "status": 502, "statusText": "Bad Gateway", "headers": [] },
            "timestamp": 1_700_000_000_100_u64
        }),
    );
    let bidi_recorded = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let res = bidi_host
                .call("get_failed_requests", serde_json::Map::new())
                .await
                .expect("invoke call")
                .as_json()
                .cloned()
                .expect("expected cloned option value");
            if res["recorded"]["total"] == 1 {
                break res;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("BiDi failure recorded on sb");
    assert_eq!(bidi_recorded["recorded"]["failures"][0]["status"], 502);
}

#[tokio::test]
async fn sb_get_failed_requests_errors_on_plain_safari_webdriver() {
    let dir = tempfile::tempdir().expect("create temp directory");
    // Plain Safari WebDriver without CDP or BiDi returns a clear error on watch: true.
    let safari = MockWebDriver::start(json!({ "browserName": "safari" }), |request| {
        match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/execute/sync") => Reply::Value(json!({
                "supported": true, "checked": 0, "status_unknown": 0, "failed": []
            })),
            _ => Reply::Value(Value::Null),
        }
    });
    let safari_case = Box::pin(safari.base_case()).await;
    let safari_host = crate::mcp::sb::host(crate::mcp::Settings::new(dir.path()));
    safari_host
        .ctx()
        .start(async move { Ok::<_, ToolError>(safari_case) })
        .await
        .expect("start safari host");
    let err = safari_host
        .call(
            "get_failed_requests",
            serde_json::from_value(json!({ "watch": true })).expect("deserialize JSON value"),
        )
        .await
        .expect_err("invalid JSON value should fail");
    assert!(
        err.to_string()
            .contains("Pure CDP, Chromium DevTools, or WebDriver BiDi"),
        "{err}"
    );
}

#[tokio::test]
async fn sb_and_driver_parity_tools_work_on_mocked_sessions() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = sb_with_pure_cdp(dir.path()).await;
    mock.reply("Page.captureScreenshot", json!({ "data": "UE5HIQ==" }));
    mock.reply("Page.printToPDF", json!({ "data": "JVBERg==" }));
    mock.on("Runtime.evaluate", |_| {
        Ok(json!({ "result": { "value": {
            "lcp_ms": 900.0, "cls": 0.0, "inp_ms": 20.0, "fcp_ms": 400.0, "ttfb_ms": 50.0
        } } }))
    });

    let endpoint = host
        .call("get_devtools_endpoint", serde_json::Map::new())
        .await
        .expect("get_devtools_endpoint")
        .as_json()
        .cloned()
        .expect("expected cloned option value");
    assert_eq!(endpoint["running"], true);

    host.call(
        "save_screenshot",
        serde_json::from_value(json!({ "name": "full.png", "full_page": true }))
            .expect("deserialize JSON value"),
    )
    .await
    .expect("full_page screenshot");
    assert_eq!(
        mock.calls_to("Page.captureScreenshot")[0].params["captureBeyondViewport"],
        true
    );

    host.call(
        "print_to_pdf",
        serde_json::from_value(json!({ "name": "out.pdf", "landscape": true, "scale": 1.5 }))
            .expect("deserialize JSON value"),
    )
    .await
    .expect("pdf with options");
    let pdf = &mock.calls_to("Page.printToPDF")[0].params;
    assert_eq!(pdf["landscape"], true);
    assert_eq!(pdf["scale"], 1.5);

    let vitals = host
        .call("web_vitals", serde_json::Map::new())
        .await
        .expect("web_vitals")
        .as_json()
        .cloned()
        .expect("expected cloned option value");
    assert_eq!(vitals["lcp_ms"], 900.0);
}

#[tokio::test]
async fn sb_emulation_permissions_and_har_tools_work_on_mocked_cdp() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (host, mock) = sb_with_pure_cdp(dir.path()).await;

    host.call(
        "emulate_media",
        serde_json::from_value(json!({ "media": "print", "color_scheme": "dark" }))
            .expect("deserialize JSON value"),
    )
    .await
    .expect("emulate_media");
    assert_eq!(
        mock.calls_to("Emulation.setEmulatedMedia")[0].params["media"],
        "print"
    );

    host.call(
        "set_network_state",
        serde_json::from_value(json!({ "state": "offline" })).expect("deserialize JSON value"),
    )
    .await
    .expect("set_network_state");
    assert_eq!(
        mock.calls_to("Network.emulateNetworkConditions")[0].params["offline"],
        true
    );

    host.call(
        "grant_permissions",
        serde_json::from_value(json!({ "permissions": ["geolocation"] }))
            .expect("deserialize JSON value"),
    )
    .await
    .expect("grant_permissions");
    assert_eq!(
        mock.calls_to("Browser.grantPermissions")[0].params["permissions"],
        json!(["geolocation"])
    );
    host.call("reset_permissions", serde_json::Map::new())
        .await
        .expect("reset_permissions");
    assert_eq!(mock.calls_to("Browser.resetPermissions").len(), 1);

    host.call(
        "start_har",
        serde_json::from_value(json!({ "include_content": false }))
            .expect("deserialize JSON value"),
    )
    .await
    .expect("start_har");
    let stopped = host
        .call(
            "stop_har",
            serde_json::from_value(json!({ "format": "har", "filename": "sb.har" }))
                .expect("deserialize JSON value"),
        )
        .await
        .expect("stop_har")
        .as_json()
        .cloned()
        .expect("deserialize JSON value");
    assert_eq!(stopped["format"], "har");
}

#[tokio::test]
async fn sb_server_tools_expose_plugins_and_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    // WebDriver server tools: list_plugins, save_page_source, print_to_pdf, get_devtools_endpoint.
    let sb_host = crate::mcp::sb::host(crate::mcp::Settings::new(dir.path()));
    let plugins = sb_host
        .call("list_plugins", serde_json::Map::new())
        .await
        .expect("sb list_plugins");
    assert!(plugins.as_text().is_some_and(|s| !s.is_empty()));
    let not_running = sb_host
        .call("get_devtools_endpoint", serde_json::Map::new())
        .await
        .expect("sb get_devtools_endpoint")
        .as_json()
        .cloned()
        .expect("json payload");
    assert_eq!(not_running["running"], false);
    assert!(sb_host.tool_names().contains(&"save_page_source"));
    assert!(sb_host.tool_names().contains(&"print_to_pdf"));
}
