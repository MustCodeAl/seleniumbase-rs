use super::*;
use crate::error::ErrorKind;
use serde_json::json;
use thirtyfour::bidi::modules::log::LogLevel;

#[test]
fn bidi_log_entry_deserialization() {
    let raw = json!({
        "type": "console",
        "level": "info",
        "source": { "realm": "r-1" },
        "text": "BiDi log message",
        "timestamp": 1_700_000_000_123_u64,
    });

    let entry: LogEntryAdded = serde_json::from_value(raw).expect("deserializes log entry");
    assert_eq!(entry.entry_type, "console");
    assert!(matches!(entry.level, LogLevel::Info));
    assert_eq!(entry.text.as_deref(), Some("BiDi log message"));
    assert_eq!(entry.timestamp, 1_700_000_000_123);
}

#[test]
fn bidi_network_event_accessors_and_conversions() {
    let raw_req = json!({
        "context": "ctx-1",
        "request": {
            "request": "req-101",
            "url": "https://example.com/api/data",
            "method": "POST",
            "headers": [],
            "cookies": [],
        },
        "timestamp": 1_700_000_000_500_u64,
        "isBlocked": true,
        "intercepts": ["int-1"],
    });
    let req: BeforeRequestSent =
        serde_json::from_value(raw_req).expect("deserializes BeforeRequestSent");
    let ev: BidiNetworkEvent = req.into();
    assert_eq!(ev.url(), "https://example.com/api/data");
    assert_eq!(ev.method(), Some("POST"));
    assert!(ev.is_blocked());
    assert_eq!(ev.status(), None);
    assert_eq!(&ev.request_id().0, "req-101");
    assert_eq!(ev.timestamp(), 1_700_000_000_500);

    let raw_resp = json!({
        "context": "ctx-1",
        "request": {
            "request": "req-102",
            "url": "https://example.com/home",
            "method": "GET",
            "headers": [],
            "cookies": [],
        },
        "response": {
            "url": "https://example.com/home",
            "status": 200,
            "statusText": "OK",
            "headers": [],
        },
        "timestamp": 1_700_000_000_600_u64,
    });
    let resp: ResponseCompleted =
        serde_json::from_value(raw_resp).expect("deserializes ResponseCompleted");
    let ev: BidiNetworkEvent = resp.into();
    assert_eq!(ev.url(), "https://example.com/home");
    assert_eq!(ev.method(), Some("GET"));
    assert!(!ev.is_blocked());
    assert_eq!(ev.status(), Some(200));
    assert_eq!(&ev.request_id().0, "req-102");
    assert_eq!(ev.timestamp(), 1_700_000_000_600);

    let raw_err = json!({
        "context": "ctx-1",
        "request": {
            "request": "req-103",
            "url": "https://example.com/fail",
            "method": "GET",
            "headers": [],
            "cookies": [],
        },
        "timestamp": 1_700_000_000_700_u64,
        "errorText": "net::ERR_CONNECTION_REFUSED",
    });
    let err: FetchError = serde_json::from_value(raw_err).expect("deserializes FetchError");
    let ev: BidiNetworkEvent = err.into();
    assert_eq!(ev.url(), "https://example.com/fail");
    assert_eq!(ev.method(), Some("GET"));
    assert!(!ev.is_blocked());
    assert_eq!(ev.status(), None);
    assert_eq!(&ev.request_id().0, "req-103");
    assert_eq!(ev.timestamp(), 1_700_000_000_700);
}

#[tokio::test]
async fn channel_dispatch_and_receiver_lifecycle() {
    let (tx, mut rx) = channel::<BidiNetworkEvent>(DEFAULT_BIDI_BUFFER_SIZE);

    let raw_resp = json!({
        "context": "ctx-1",
        "request": {
            "request": "req-1",
            "url": "https://example.com/test",
            "method": "GET",
            "headers": [],
            "cookies": [],
        },
        "response": {
            "url": "https://example.com/test",
            "status": 204,
            "statusText": "No Content",
            "headers": [],
        },
        "timestamp": 1_700_000_000_800_u64,
    });
    let resp: ResponseCompleted = serde_json::from_value(raw_resp).expect("deserialize JSON value");
    tx.send(resp.into()).await.expect("channel send succeeds");

    let received = rx.recv().await.expect("receives event");
    assert_eq!(received.url(), "https://example.com/test");
    assert_eq!(received.status(), Some(204));

    // Dropping receiver signals closed to sender
    drop(rx);
    tx.closed().await;
    assert!(tx.is_closed());
}

#[tokio::test]
async fn disconnected_session_returns_session_not_started() {
    let session = BrowserSession::disconnected();

    assert!(matches!(
        session
            .bidi_listen_logs()
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
    assert!(matches!(
        session
            .bidi_listen_network()
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
    assert!(matches!(
        session
            .bidi_listen_requests()
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
    assert!(matches!(
        session
            .bidi_listen_responses()
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
    assert!(matches!(
        session
            .bidi_add_intercept(vec![], None)
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
    assert!(matches!(
        session
            .bidi_continue_request(RequestId::from("r1".to_string()))
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
    assert!(matches!(
        session
            .bidi_continue_response(RequestId::from("r1".to_string()))
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
    assert!(matches!(
        session
            .bidi_fail_request(RequestId::from("r1".to_string()))
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
    assert!(matches!(
        session
            .bidi_add_preload_script("() => {}")
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
    assert!(matches!(
        session
            .bidi_remove_preload_script(PreloadScriptId::from("preload-1".to_string()))
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
    assert!(matches!(
        session
            .bidi_set_geolocation_override(None)
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
    assert!(matches!(
        session
            .bidi_set_locale_override(Some("en-US"))
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
    assert!(matches!(
        session
            .bidi_set_forced_colors_mode_theme_override(Some(ForcedColorsModeTheme::Dark))
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
    assert!(matches!(
        session
            .bidi_continue_with_auth(RequestId::from("r1".to_string()), AuthAction::Cancel,)
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
    assert!(matches!(
        session
            .bidi_apply_policy(&BrowserPolicy::new())
            .await
            .map_err(SeleniumBaseError::into_kind),
        Err(ErrorKind::SessionNotStarted)
    ));
}

#[tokio::test]
async fn bidi_preload_emulation_and_auth_commands_send_expected_wire_frames() {
    use crate::base::config::{Browser, BrowserConfig};
    use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};

    let bidi_server = MockBidiServer::start(|command| match command.method.as_str() {
        "script.addPreloadScript" => Ok(json!({ "script": "preload-42" })),
        _ => Ok(json!({})),
    })
    .await;
    let driver = MockWebDriver::start(
        json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
        |_| Reply::Value(Value::Null),
    );
    let mut config = BrowserConfig::builder()
        .browser(Browser::Firefox)
        .webdriver_url(driver.url())
        .bidi(true)
        .build()
        .expect("valid firefox config");
    config.session.auto_start_driver = false;

    let mut session = BrowserSession::connect(config)
        .await
        .expect("connects to mock WebDriver");

    let script_id = session
        .bidi_add_preload_script("() => { window.__sbrs = 1; }")
        .await
        .expect("add preload script");
    assert_eq!(script_id.as_str(), "preload-42");

    session
        .bidi_remove_preload_script(script_id)
        .await
        .expect("remove preload script");

    session
        .bidi_set_geolocation_override(Some(GeolocationCoordinates {
            latitude: 35.68,
            longitude: 139.76,
            accuracy: Some(25.0),
            altitude: None,
            altitude_accuracy: None,
            heading: None,
            speed: None,
        }))
        .await
        .expect("set geolocation override");
    session
        .bidi_set_geolocation_override(None)
        .await
        .expect("clear geolocation override");

    session
        .bidi_set_locale_override(Some("ja-JP"))
        .await
        .expect("set locale override");
    session
        .bidi_set_locale_override(None)
        .await
        .expect("clear locale override");

    session
        .bidi_set_forced_colors_mode_theme_override(Some(ForcedColorsModeTheme::Dark))
        .await
        .expect("set forced colors override");
    session
        .bidi_set_forced_colors_mode_theme_override(None)
        .await
        .expect("clear forced colors override");

    session
        .bidi_continue_with_auth(
            RequestId::from("req-407".to_string()),
            AuthAction::ProvideCredentials {
                credentials: AuthCredentials::basic("proxy-user", "proxy-token"),
            },
        )
        .await
        .expect("continue with auth credentials");
    session
        .bidi_continue_with_auth(RequestId::from("req-408".to_string()), AuthAction::Cancel)
        .await
        .expect("continue with auth cancel");

    let commands = bidi_server.commands();
    assert!(commands[0].id >= 1 && commands[1].id > commands[0].id);
    let methods: Vec<&str> = commands.iter().map(|cmd| cmd.method.as_str()).collect();
    assert_eq!(
        methods,
        [
            "script.addPreloadScript",
            "script.removePreloadScript",
            "emulation.setGeolocationOverride",
            "emulation.setGeolocationOverride",
            "emulation.setLocaleOverride",
            "emulation.setLocaleOverride",
            "emulation.setForcedColorsModeThemeOverride",
            "emulation.setForcedColorsModeThemeOverride",
            "network.continueWithAuth",
            "network.continueWithAuth",
        ]
    );
    assert_eq!(
        commands[0].params,
        json!({ "functionDeclaration": "() => { window.__sbrs = 1; }" })
    );
    assert_eq!(commands[1].params, json!({ "script": "preload-42" }));
    assert_eq!(
        commands[2].params,
        json!({ "coordinates": { "latitude": 35.68, "longitude": 139.76, "accuracy": 25.0 } })
    );
    assert_eq!(commands[3].params, json!({}));
    assert_eq!(commands[4].params, json!({ "locale": "ja-JP" }));
    assert_eq!(commands[5].params, json!({ "locale": null }));
    assert_eq!(commands[6].params, json!({ "theme": "dark" }));
    assert_eq!(commands[7].params, json!({ "theme": null }));
    assert_eq!(
        commands[8].params,
        json!({
            "request": "req-407",
            "action": "provideCredentials",
            "credentials": {
                "type": "password",
                "username": "proxy-user",
                "password": "proxy-token",
            }
        })
    );
    assert_eq!(
        commands[9].params,
        json!({ "request": "req-408", "action": "cancel" })
    );

    session.quit().await.expect("quits mock session");
}

#[tokio::test]
async fn bidi_command_error_surfaces_as_typed_webdriver_error() {
    use crate::base::config::{Browser, BrowserConfig};
    use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};

    let bidi_server = MockBidiServer::start(|_| {
        Err((
            "unsupported operation",
            "forced colors override unsupported",
        ))
    })
    .await;
    let driver = MockWebDriver::start(
        json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
        |_| Reply::Value(Value::Null),
    );
    let mut config = BrowserConfig::builder()
        .browser(Browser::Firefox)
        .webdriver_url(driver.url())
        .bidi(true)
        .build()
        .expect("valid firefox config");
    config.session.auto_start_driver = false;

    let mut session = BrowserSession::connect(config)
        .await
        .expect("connects to mock WebDriver");

    let error = session
        .bidi_set_forced_colors_mode_theme_override(Some(ForcedColorsModeTheme::Light))
        .await
        .expect_err("server error must propagate");
    assert!(
        matches!(error.kind(), ErrorKind::WebDriver(_)),
        "expected typed WebDriver error, got {error:?}"
    );

    session.quit().await.expect("quits mock session");
}

#[tokio::test]
async fn bidi_apply_policy_installs_scripts_answers_intercepts_and_cleans_up() {
    use crate::base::config::{Browser, BrowserConfig};
    use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};
    use crate::sb_cdp::{Response, Rule};

    let (answered_tx, mut answered_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let next_script = Arc::new(std::sync::atomic::AtomicUsize::new(1));
    let bidi_server = MockBidiServer::start(move |command| match command.method.as_str() {
        "script.addPreloadScript" => {
            let n = next_script.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(json!({ "script": format!("preload-{n}") }))
        }
        "network.addIntercept" => Ok(json!({ "intercept": "int-policy-1" })),
        "network.failRequest" | "network.provideResponse" | "network.continueRequest" => {
            let _ = answered_tx.send(command.method.clone());
            Ok(json!({}))
        }
        _ => Ok(json!({})),
    })
    .await;
    let driver = MockWebDriver::start(
        json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
        |_| Reply::Value(Value::Null),
    );
    let mut config = BrowserConfig::builder()
        .browser(Browser::Firefox)
        .webdriver_url(driver.url())
        .bidi(true)
        .build()
        .expect("valid firefox config");
    config.session.auto_start_driver = false;

    let mut session = BrowserSession::connect(config)
        .await
        .expect("connects to mock WebDriver");

    let policy = BrowserPolicy::new()
        .init_script("window.__wd = true;")
        .shield_webrtc(true)
        .color_scheme(ColorScheme::Dark)
        .intercept_rule(Rule::block().url("https://blocked.example/*"))
        .intercept_rule(
            Rule::fulfill(Response::new(200, b"mock-ok".to_vec())).url("https://stub.example/*"),
        )
        .intercept_rule(
            Rule::modify()
                .site("example.com")
                .remove_header_prefix("sec-ch-"),
        );

    let handle = session
        .bidi_apply_policy(&policy)
        .await
        .expect("applies policy");
    assert_eq!(handle.preload_script_count(), 3);
    assert!(handle.has_intercept());

    for (id, url, headers) in [
        ("req-block", "https://blocked.example/ad.js", json!([])),
        ("req-stub", "https://stub.example/data", json!([])),
        (
            "req-mod",
            "https://example.com/page",
            json!([
                { "name": "sec-ch-ua", "value": { "type": "string", "value": "x" } },
                { "name": "accept", "value": { "type": "string", "value": "*/*" } }
            ]),
        ),
    ] {
        bidi_server.send_event(
            "network.beforeRequestSent",
            json!({
                "context": "ctx-1",
                "request": {
                    "request": id,
                    "url": url,
                    "method": "GET",
                    "headers": headers,
                    "cookies": [],
                },
                "timestamp": 1_700_000_000_000_u64,
                "isBlocked": true,
                "intercepts": ["int-policy-1"],
            }),
        );
    }

    let mut answered = Vec::new();
    for _ in 0..3 {
        answered.push(answered_rx.recv().await.expect("responder answered"));
    }
    assert_eq!(
        answered,
        [
            "network.failRequest",
            "network.provideResponse",
            "network.continueRequest",
        ]
    );

    handle.stop().await.expect("stops policy handle");

    let commands = bidi_server.commands();
    let continue_cmd = commands
        .iter()
        .find(|cmd| cmd.method == "network.continueRequest")
        .expect("continueRequest sent");
    assert_eq!(continue_cmd.params["request"], "req-mod");
    let sent_headers = continue_cmd.params["headers"]
        .as_array()
        .expect("modified headers sent");
    assert_eq!(sent_headers.len(), 1);
    assert_eq!(sent_headers[0]["name"], "accept");

    let fail_cmd = commands
        .iter()
        .find(|cmd| cmd.method == "network.failRequest")
        .expect("failRequest sent");
    assert_eq!(fail_cmd.params["request"], "req-block");

    let fulfill_cmd = commands
        .iter()
        .find(|cmd| cmd.method == "network.provideResponse")
        .expect("provideResponse sent");
    assert_eq!(fulfill_cmd.params["request"], "req-stub");
    assert_eq!(fulfill_cmd.params["statusCode"], 200);

    let methods: Vec<&str> = commands.iter().map(|cmd| cmd.method.as_str()).collect();
    assert!(methods.contains(&"network.addIntercept"));
    assert!(methods.contains(&"network.removeIntercept"));
    assert_eq!(
        methods
            .iter()
            .filter(|m| **m == "script.removePreloadScript")
            .count(),
        3
    );
    session.quit().await.expect("quits mock session");
}

#[test]
fn bidi_url_pattern_serializes_string_and_pattern_variants() {
    let exact: BidiUrlPattern = "https://example.com/api".into();
    assert_eq!(
        exact.to_bidi_value(),
        json!({ "type": "string", "pattern": "https://example.com/api" })
    );

    let structured = BidiUrlPattern::pattern()
        .with_protocol("https")
        .with_hostname("api.example.com")
        .with_port("443")
        .with_pathname("/v1/*")
        .with_search("token=1");
    assert_eq!(
        structured.to_bidi_value(),
        json!({
            "type": "pattern",
            "protocol": "https",
            "hostname": "api.example.com",
            "port": "443",
            "pathname": "/v1/*",
            "search": "token=1"
        })
    );
}

#[test]
fn request_from_bidi_maps_destination_and_initiator_to_resource_type() {
    use crate::sb_cdp::intercept_types::ResourceType;

    for (destination, initiator, url, expected) in [
        (
            Some("document"),
            None,
            "https://example.com/",
            ResourceType::Document,
        ),
        (
            Some("style"),
            None,
            "https://example.com/a.css",
            ResourceType::Stylesheet,
        ),
        (
            Some("stylesheet"),
            None,
            "https://example.com/b.css",
            ResourceType::Stylesheet,
        ),
        (
            Some("image"),
            None,
            "https://example.com/a.png",
            ResourceType::Image,
        ),
        (
            Some("font"),
            None,
            "https://example.com/a.woff2",
            ResourceType::Font,
        ),
        (
            Some("script"),
            None,
            "https://example.com/a.js",
            ResourceType::Script,
        ),
        (
            Some("fetch"),
            None,
            "https://example.com/api",
            ResourceType::Fetch,
        ),
        (
            Some(""),
            Some("xmlhttprequest"),
            "https://example.com/xhr",
            ResourceType::Xhr,
        ),
        (
            Some(""),
            None,
            "wss://example.com/socket",
            ResourceType::WebSocket,
        ),
        (None, None, "https://example.com/other", ResourceType::Other),
    ] {
        let mut raw = json!({
            "request": "req-rt",
            "url": url,
            "method": "GET",
            "headers": [],
            "cookies": [],
        });
        if let Some(dest) = destination {
            raw["destination"] = json!(dest);
        }
        if let Some(init) = initiator {
            raw["initiatorType"] = json!(init);
        }
        let data: RequestData = serde_json::from_value(raw).expect("valid RequestData");
        assert_eq!(
            request_from_bidi(&data).resource_type,
            expected,
            "dest={destination:?} init={initiator:?} url={url}"
        );
    }
}

#[tokio::test]
async fn bidi_new_helpers_send_expected_wire_frames() {
    use crate::base::config::{Browser, BrowserConfig};
    use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};

    let bidi_server = MockBidiServer::start(|command| match command.method.as_str() {
        "browsingContext.getTree" => Ok(json!({
            "contexts": [{ "context": "ctx-tab-1", "url": "https://example.com", "children": [] }]
        })),
        "browsingContext.print" => Ok(json!({ "data": "JVBERi0xLjQ=" })),
        "browsingContext.captureScreenshot" => Ok(json!({ "data": "iVBORw==" })),
        "browser.createUserContext" => Ok(json!({ "userContext": "user-ctx-7" })),
        _ => Ok(json!({})),
    })
    .await;
    let driver = MockWebDriver::start(
        json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
        |req| match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/window") => Reply::Value(json!("ctx-tab-1")),
            _ => Reply::Value(Value::Null),
        },
    );
    let mut config = BrowserConfig::builder()
        .browser(Browser::Firefox)
        .webdriver_url(driver.url())
        .bidi(true)
        .build()
        .expect("valid firefox config");
    config.session.auto_start_driver = false;
    let mut session = BrowserSession::connect(config).await.expect("connects");

    session
        .bidi_set_timezone_override(Some("America/New_York"))
        .await
        .expect("set timezone");
    session
        .bidi_set_timezone_override(None)
        .await
        .expect("clear timezone");
    session
        .bidi_set_viewport(1440, 900, Some(2.0))
        .await
        .expect("set viewport");
    let pdf = session.bidi_print().await.expect("print pdf");
    assert_eq!(pdf, b"%PDF-1.4");
    let png = session
        .bidi_capture_full_screenshot()
        .await
        .expect("capture full screenshot");
    assert_eq!(png, b"\x89PNG");
    session
        .bidi_set_permission(
            "notifications",
            BidiPermissionState::Denied,
            "https://example.com",
        )
        .await
        .expect("set permission");
    let user_ctx = session
        .bidi_create_user_context()
        .await
        .expect("create user context");
    assert_eq!(user_ctx, "user-ctx-7");
    session
        .bidi_provide_response(
            RequestId::from("req-55".to_owned()),
            201,
            &[("content-type".to_owned(), "text/plain".to_owned())],
            b"created",
        )
        .await
        .expect("provide response");

    let commands = bidi_server.commands();
    let find = |method: &str| {
        commands
            .iter()
            .find(|cmd| cmd.method == method)
            .unwrap_or_else(|| panic!("missing BiDi command {method}"))
    };
    assert_eq!(
        find("emulation.setTimezoneOverride").params,
        json!({ "timezone": "America/New_York" })
    );
    assert_eq!(
        find("browsingContext.setViewport").params,
        json!({
            "context": "ctx-tab-1",
            "viewport": { "width": 1440, "height": 900 },
            "devicePixelRatio": 2.0,
        })
    );
    assert_eq!(
        find("browsingContext.captureScreenshot").params,
        json!({ "context": "ctx-tab-1", "origin": "document" })
    );
    assert_eq!(
        find("permissions.setPermission").params,
        json!({
            "descriptor": { "name": "notifications" },
            "state": "denied",
            "origin": "https://example.com",
        })
    );
    let provide = find("network.provideResponse");
    assert_eq!(provide.params["request"], "req-55");
    assert_eq!(provide.params["statusCode"], 201);
    assert_eq!(provide.params["body"]["type"], "base64");

    session.quit().await.expect("quits");
}

#[tokio::test]
async fn bidi_apply_policy_enforces_ad_block_and_resource_type_rules() {
    use crate::base::config::{Browser, BrowserConfig};
    use crate::common::webdriver_mock::{MockBidiServer, MockWebDriver, Reply};
    use crate::sb_cdp::Rule;
    use crate::sb_cdp::intercept_types::ResourceType;

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(String, String)>();
    let bidi_server = MockBidiServer::start(move |command| {
        if matches!(
            command.method.as_str(),
            "network.failRequest" | "network.continueRequest"
        ) {
            let req_id = command.params["request"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let _ = tx.send((command.method.clone(), req_id));
        }
        match command.method.as_str() {
            "network.addIntercept" => Ok(json!({ "intercept": "int-ad" })),
            _ => Ok(json!({})),
        }
    })
    .await;
    let driver = MockWebDriver::start(
        json!({ "browserName": "firefox", "webSocketUrl": bidi_server.url() }),
        |_| Reply::Value(Value::Null),
    );
    let mut config = BrowserConfig::builder()
        .browser(Browser::Firefox)
        .webdriver_url(driver.url())
        .bidi(true)
        .build()
        .expect("valid firefox config");
    config.session.auto_start_driver = false;
    let mut session = BrowserSession::connect(config).await.expect("connects");

    let policy = BrowserPolicy::new()
        .ad_block(true)
        .intercept_rule(Rule::block().resource_type(ResourceType::Font));
    let handle = session.bidi_apply_policy(&policy).await.expect("applies");
    assert!(handle.has_intercept());

    for (id, url, dest) in [
        ("r-ad", "https://doubleclick.net/pixel.js", "script"),
        ("r-font", "https://example.com/a.woff2", "font"),
        ("r-ok", "https://example.com/app.js", "script"),
    ] {
        bidi_server.send_event(
            "network.beforeRequestSent",
            json!({
                "context": "ctx-1",
                "request": {
                    "request": id,
                    "url": url,
                    "method": "GET",
                    "destination": dest,
                    "headers": [],
                    "cookies": [],
                },
                "timestamp": 1_700_000_000_000_u64,
                "isBlocked": true,
                "intercepts": ["int-ad"],
            }),
        );
    }

    let mut seen = Vec::new();
    for _ in 0..3 {
        seen.push(rx.recv().await.expect("responder answered"));
    }
    assert_eq!(
        seen,
        [
            ("network.failRequest".to_owned(), "r-ad".to_owned()),
            ("network.failRequest".to_owned(), "r-font".to_owned()),
            ("network.continueRequest".to_owned(), "r-ok".to_owned()),
        ]
    );

    handle.stop().await.expect("stops");
    session.quit().await.expect("quits");
}
