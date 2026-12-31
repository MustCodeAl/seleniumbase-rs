//! The contract with `tauri-plugin-sbrs-automation`, the Tauri plugin whose feature `stealth`
//! gives an app's own webviews this crate's stealth (`src/stealth.rs` in that repository).
//!
//! `Fingerprint`, `OsType`, and `StealthPlan` moved to `seleniumbase-rs-stealth` in v0.10.0; this
//! file pins the core crate's half of the contract: the in-process DevTools channel (`Browser`,
//! `CdpInbox`, `CdpRequest`, `CdpTransport`, `TransportError`), `Page`, request interception
//! (`Interception`, `Rule`), `ErrorKind`, and `SeleniumBaseError`.
//!
//! The plugin depends on this crate by git and pins a commit, so a change here reaches it only
//! when it moves the pin. This file is what keeps that move a small one: it is the plugin's
//! import list, verbatim, and the calls the plugin makes, written as it makes them. If a change
//! to this crate stops this file compiling, the plugin stops compiling against it too: fix the
//! contract in the same commit, and tell the plugin's owner what to change before the pin moves.
//!
//! `scripts/check-consumers.sh tauri` (`mise run contracts`) reads the plugin's checkout and fails
//! when it imports a path this file does not list. No feature is needed: the plugin takes this
//! crate with `default-features = false`.

use std::fmt::Debug;
use std::time::Duration;

use serde_json::{Value, json};

// The plugin's core imports (src/stealth.rs, lines 43-46), verbatim.
pub use seleniumbase_rs::sb_cdp::{
    Browser, CdpInbox, CdpRequest, CdpTransport, Interception, Page, Rule, TransportError,
};
pub use seleniumbase_rs::{ErrorKind, SeleniumBaseError};

fn is_debug_and_clone<T: Debug + Clone>() {}

fn is_send_and_sync<T: Send + Sync + 'static>() {}

const _: fn() = || {
    is_debug_and_clone::<Browser>();
    is_debug_and_clone::<CdpInbox>();
    is_debug_and_clone::<CdpRequest>();
    is_send_and_sync::<Browser>();
    is_send_and_sync::<CdpInbox>();
    is_send_and_sync::<Page>();
};

/// `DevToolsChannel` derives `Debug` and `Clone` over a `Browser` and a `CdpInbox`, and hands
/// them and `Page` to callbacks on other threads.
#[test]
fn the_types_the_plugin_derives_and_shares_over() {
    let request = CdpRequest {
        id: 1,
        method: "Runtime.evaluate".to_owned(),
        params: json!({ "expression": "1 + 1" }),
        session_id: Some("tab-1".to_owned()),
    };
    let debug = format!("{request:?}");
    let cloned = request.clone();
    let returned = std::thread::spawn(move || cloned)
        .join()
        .expect("worker thread returns cloned request");
    assert_eq!(returned.id, 1);
    assert_eq!(returned.method, "Runtime.evaluate");
    assert_eq!(returned.session_id.as_deref(), Some("tab-1"));
    assert!(debug.contains("Runtime.evaluate"), "{debug}");
}

/// `DevToolsChannel::new(transport: impl CdpTransport)` is called with a closure over a
/// `CdpRequest`, and `cef::channel` and `webview2::channel` read every field of the request.
#[test]
fn a_closure_over_a_request_is_a_transport() {
    fn run_transport(
        transport: impl CdpTransport,
        request: CdpRequest,
    ) -> Result<(), TransportError> {
        transport.send(request)
    }

    let sample = || CdpRequest {
        id: 42,
        method: "Page.enable".to_owned(),
        params: json!({}),
        session_id: Some("s1".to_owned()),
    };

    let cef_result = run_transport(
        move |request: CdpRequest| -> Result<(), TransportError> {
            // `cef::channel`.
            let native: i32 = i32::try_from(request.id)?;
            let mut message = json!({
                "id": native,
                "method": request.method,
                "params": request.params,
            });
            if let Some(session) = request.session_id {
                message["sessionId"] = Value::String(session);
            }
            assert_eq!(message["id"], 42);
            Ok(())
        },
        sample(),
    );
    assert!(cef_result.is_ok(), "{cef_result:?}");

    let webview_err = run_transport(
        move |request: CdpRequest| -> Result<(), TransportError> {
            // `webview2::channel`.
            let inbox: Option<CdpInbox> = None;
            let _inbox = inbox.as_ref().ok_or("the channel is not ready")?;
            let _method: String = request.method;
            let _params_json: String = request.params.to_string();
            let _session_id: Option<String> = request.session_id;
            let _id: u64 = request.id;
            Err("the browser is gone".into())
        },
        sample(),
    )
    .expect_err("run transport should fail");
    assert!(
        webview_err.to_string().contains("the channel is not ready"),
        "{webview_err}"
    );

    // A `TransportError` is made from what the plugin's callbacks fail with.
    let ok = run_transport(
        |_: CdpRequest| -> Result<(), TransportError> {
            let _parsed: Value = serde_json::from_slice(b"{}")?;
            let _narrowed = i32::try_from(7_usize)?;
            Ok(())
        },
        sample(),
    );
    assert!(ok.is_ok(), "{ok:?}");
}

/// The calls of `DevToolsChannel` and the two bridges, in the types the plugin passes.
#[expect(
    dead_code,
    reason = "compile-time API surface verification for Tauri plugin"
)]
async fn the_calls_the_plugin_makes(
    browser: &Browser,
    inbox: &CdpInbox,
    overrides: &[(&str, Value)],
) -> Result<(), SeleniumBaseError> {
    // `DevToolsChannel::new`.
    let (_browser, _inbox): (Browser, CdpInbox) =
        Browser::over_channel(|_: CdpRequest| -> Result<(), TransportError> { Ok(()) });

    // `DevToolsChannel::apply`: the overrides, in order, each after the answer to the one before.
    for (method, params) in overrides {
        let _: Value = browser.execute(method, params.clone()).await?;
    }
    // `DevToolsChannel::page`, `intercept`, `apply_referrer_rules`, and the tests that drive it.
    let page: Page = browser.default_page().await?;
    page.goto("https://example.com/").await?;
    let rules = vec![
        Rule::modify()
            .set_header("Referer", "https://shop.example/")
            .set_header("Referrer-Policy", "strict-origin-when-cross-origin")
            .url("https://shop.example/*"),
        Rule::modify()
            .remove_header("Referer")
            .url("https://analytics.example/*"),
    ];
    let interception: Interception = page.intercept(rules).await?;
    drop(interception);
    let _raw = browser
        .execute(
            "Emulation.setTimezoneOverride",
            json!({ "timezoneId": "Asia/Tokyo" }),
        )
        .await?;

    // `cef::Observer` and `webview2::{Reply, event}`.
    inbox.respond(1_u64, Ok(json!({})));
    inbox.respond(2_u64, Err("Invalid timezone ID".to_owned()));
    inbox.event("Page.loadEventFired", json!({ "timestamp": 1 }), None);
    inbox.event("Network.loadingFinished", json!({}), Some("FRAME"));
    inbox.close();

    // The tests of the plugin.
    let _connected: bool = browser.is_connected();
    let mut events = browser.events();
    let first = events.next().await.expect("an event");
    let _: &str = first.method.as_str();
    let _: &Value = &first.params;
    let _: Option<&str> = first.session_id.as_deref();
    Ok(())
}

/// What the plugin's fake CEF and WebView2 tests rely on: a command leaves through the transport
/// with the library's id, and the answer put into the inbox completes it.
#[tokio::test]
async fn a_command_leaves_through_the_transport_and_is_answered_through_the_inbox() {
    let (sent_tx, mut sent_rx) = tokio::sync::mpsc::unbounded_channel::<CdpRequest>();
    let (browser, inbox) =
        Browser::over_channel(move |request: CdpRequest| -> Result<(), TransportError> {
            let _ = sent_tx.send(request);
            Ok(())
        });
    let call = {
        let browser = browser.clone();
        tokio::spawn(async move {
            browser
                .execute(
                    "Emulation.setTimezoneOverride",
                    json!({ "timezoneId": "Asia/Tokyo" }),
                )
                .await
        })
    };
    let request = sent_rx
        .recv()
        .await
        .expect("command left through transport");
    assert_eq!(request.method, "Emulation.setTimezoneOverride");
    assert_eq!(request.params, json!({ "timezoneId": "Asia/Tokyo" }));
    assert_eq!(
        request.session_id, None,
        "no sessionId: the channel reaches the webview's page"
    );

    inbox.respond(request.id, Ok(json!({})));
    assert_eq!(
        call.await
            .expect("invoke call")
            .expect("spawned task should return Ok"),
        json!({})
    );
}

/// The plugin's tests expect an error that names the command and carries the browser's message.
#[tokio::test]
async fn a_refused_command_carries_its_name_and_the_browsers_message() {
    let (sent_tx, mut sent_rx) = tokio::sync::mpsc::unbounded_channel::<CdpRequest>();
    let (browser, inbox) =
        Browser::over_channel(move |request: CdpRequest| -> Result<(), TransportError> {
            let _ = sent_tx.send(request);
            Ok(())
        });
    let call = {
        let browser = browser.clone();
        tokio::spawn(async move {
            browser
                .execute(
                    "Emulation.setTimezoneOverride",
                    json!({ "timezoneId": "Mars/Base" }),
                )
                .await
        })
    };
    let request = sent_rx
        .recv()
        .await
        .expect("command left through transport");

    inbox.respond(request.id, Err("Invalid timezone ID".to_owned()));

    let error = call
        .await
        .expect("invoke call")
        .expect_err("spawned task should return error")
        .to_string();
    assert!(error.contains("Emulation.setTimezoneOverride"), "{error}");
    assert!(error.contains("Invalid timezone ID"), "{error}");
}

/// Closing the inbox fails what waits, at once, with `ErrorKind::BrowserDisconnected`, and the
/// browser knows.
#[tokio::test]
async fn a_closed_inbox_fails_what_waits_and_disconnects_the_browser() {
    let (sent_tx, mut sent_rx) = tokio::sync::mpsc::unbounded_channel::<CdpRequest>();
    let (browser, inbox) =
        Browser::over_channel(move |request: CdpRequest| -> Result<(), TransportError> {
            let _ = sent_tx.send(request);
            Ok(())
        });
    let call = {
        let browser = browser.clone();
        tokio::spawn(async move { browser.execute("Page.enable", json!({})).await })
    };
    let _request = sent_rx
        .recv()
        .await
        .expect("command left through transport");

    inbox.close();

    let outcome = tokio::time::timeout(Duration::from_secs(2), call)
        .await
        .expect("closing does not wait for the timeout")
        .expect("operation should complete before timeout");
    assert!(matches!(
        outcome,
        Err(ref e) if matches!(e.kind(), ErrorKind::BrowserDisconnected { .. })
    ));
    assert!(!browser.is_connected());
}

/// The events the plugin passes to the inbox reach the browser's listeners as the page's, and an
/// event for an attached target keeps its session.
#[tokio::test]
async fn an_event_put_into_the_inbox_reaches_the_listeners() {
    let (browser, inbox) =
        Browser::over_channel(|_: CdpRequest| -> Result<(), TransportError> { Ok(()) });
    let mut events = browser.events();

    inbox.event("Page.loadEventFired", json!({ "timestamp": 2 }), None);
    inbox.event("Network.loadingFinished", json!({}), Some("FRAME"));

    let first = events.next().await.expect("iterator should yield item");
    assert_eq!(first.method, "Page.loadEventFired");
    assert_eq!(first.params["timestamp"], 2);
    let second = events.next().await.expect("iterator should yield item");
    assert_eq!(second.session_id.as_deref(), Some("FRAME"));
}
