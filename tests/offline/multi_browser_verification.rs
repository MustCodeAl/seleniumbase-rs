//! Offline multi-browser, BiDi, worker-scope, accessibility, and common helper verification.

#[cfg(feature = "test-util")]
use std::path::Path;

use seleniumbase_rs::browser::binaries;
use seleniumbase_rs::common::color::{TerminalCaps, use_color};
use seleniumbase_rs::common::encryption::{xor_deobfuscate, xor_obfuscate};
use seleniumbase_rs::common::profiling::{BrowserOp, record, scope};
#[cfg(feature = "test-util")]
use seleniumbase_rs::firefox_bidi::{BidiAuthAction, FirefoxBidiBrowser, FirefoxBidiOptions};
use seleniumbase_rs::{Browser, BrowserConfig};

#[test]
fn all_supported_browsers_configure_and_resolve_platform_metadata() {
    let all = [
        Browser::Chrome,
        Browser::Chromium,
        Browser::Edge,
        Browser::Firefox,
        Browser::Brave,
        Browser::Opera,
        Browser::Vivaldi,
        Browser::Safari,
        Browser::ChromeForTesting,
        Browser::ChromeHeadlessShell,
    ];

    for kind in all {
        let cfg = BrowserConfig::builder()
            .browser(kind)
            .headless(true)
            .build()
            .expect("BrowserConfig should build for every browser variant");
        assert_eq!(cfg.browser.kind, kind);
        assert!(cfg.browser.headless);

        if let Some(platform) = binaries::Platform::current() {
            let _locations = binaries::install_locations(kind, platform, &|_| None);
        }
        let _names = binaries::path_names(kind);
    }
}

#[test]
fn common_encryption_profiling_and_color_work_offline() {
    let scrambled = xor_obfuscate("seleniumbase-secret", "key123");
    let plain = xor_deobfuscate(&scrambled, "key123").expect("xor roundtrip");
    assert_eq!(plain, "seleniumbase-secret");

    {
        let _guard = scope(BrowserOp::Navigate);
        record(BrowserOp::Action, std::time::Duration::from_millis(5));
    }

    let _ = use_color(&std::io::stderr());
    let _caps = TerminalCaps::detect(&std::io::stderr());
}

#[cfg(feature = "test-util")]
#[tokio::test]
async fn driverless_firefox_bidi_preload_emulation_and_auth_mock() {
    use seleniumbase_rs::common::webdriver_mock::MockBidiServer;
    use serde_json::json;

    let server = MockBidiServer::start(|cmd| match cmd.method.as_str() {
        "session.new" => Ok(json!({ "sessionId": "s-1", "capabilities": {} })),
        "browsingContext.getTree" => Ok(json!({ "contexts": [{ "context": "ctx-1" }] })),
        "script.addPreloadScript" => Ok(json!({ "script": "p-1" })),
        "script.removePreloadScript" => Ok(json!({})),
        "network.addIntercept" => Ok(json!({ "intercept": "i-1" })),
        "network.continueWithAuth" => Ok(json!({})),
        "network.removeIntercept" => Ok(json!({})),
        "session.end" => Ok(json!({})),
        _ => Ok(json!({})),
    })
    .await;

    let browser = FirefoxBidiBrowser::launch(
        FirefoxBidiOptions::builder()
            .ws_url(server.url())
            .headless(true)
            .build(),
    )
    .await
    .expect("launch instance");
    let preload = browser
        .add_preload_script("() => { window.__verified = true; }")
        .await
        .expect("add preload script should succeed");
    let intercept = browser
        .add_intercept(&["authRequired"], &[])
        .await
        .expect("add intercept should succeed");
    browser
        .continue_with_auth(
            "req-1",
            BidiAuthAction::ProvideCredentials {
                username: "u".to_owned(),
                password: "p".to_owned(),
            },
        )
        .await
        .expect("continue with auth should succeed");
    browser
        .remove_intercept(&intercept)
        .await
        .expect("remove intercept should succeed");
    browser
        .remove_preload_script(&preload)
        .await
        .expect("remove preload script should succeed");
    browser.close().await.expect("close handle");

    let methods: Vec<String> = server.commands().into_iter().map(|c| c.method).collect();
    assert!(methods.contains(&"script.addPreloadScript".to_owned()));
    assert!(methods.contains(&"network.continueWithAuth".to_owned()));
}

#[cfg(feature = "test-util")]
#[tokio::test(start_paused = true)]
async fn worker_scope_and_accessibility_options_integrate_offline() {
    use seleniumbase_rs::sb_cdp::{
        AccessibilityOptions, Browser as CdpBrowser, LaunchOptions, WcagLevel, WorkerOverrides,
    };
    use serde_json::json;

    let launch = LaunchOptions::builder()
        .headless(true)
        .worker_overrides(
            WorkerOverrides::new()
                .user_agent("MultiBrowserWorker/1.0")
                .hardware_concurrency(4)
                .locale("en-US")
                .timezone_id("UTC"),
        )
        .worker_init_script("self.__workerOk = true;")
        .build()
        .expect("build instance");
    assert_eq!(launch.worker_init_scripts().len(), 1);
    assert_eq!(
        launch
            .worker_overrides()
            .and_then(|o| o.hardware_concurrency_value()),
        Some(4)
    );
    assert!(
        !launch
            .browser_args(Path::new("/tmp/sbrs-mb-profile"))
            .is_empty()
    );

    let (browser, mock) = CdpBrowser::new_mocked();
    browser
        .add_worker_init_script("self.__lateWorker = true;")
        .await
        .expect("add worker init script should succeed");
    mock.emit(
        "Target.attachedToTarget",
        json!({
            "sessionId": "SW-1",
            "targetInfo": { "targetId": "W-1", "type": "worker" },
            "waitingForDebugger": true
        }),
        None,
    );
    tokio::task::yield_now().await;
    tokio::time::advance(std::time::Duration::from_millis(50)).await;
    tokio::task::yield_now().await;

    let resumed = mock.calls_to("Runtime.runIfWaitingForDebugger");
    assert_eq!(resumed.len(), 1);

    let axe_opts = AccessibilityOptions::builder()
        .wcag_level(WcagLevel::Wcag22Aa)
        .build()
        .expect("build instance");
    let _ = axe_opts;
}
