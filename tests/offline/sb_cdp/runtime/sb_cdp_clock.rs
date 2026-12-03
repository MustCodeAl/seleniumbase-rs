//! Virtual clock control tests against a scripted browser.
//! Run with `cargo test --features test-util --test offline sb_cdp_clock`.

#![cfg(feature = "test-util")]

use std::time::Duration;

use seleniumbase_rs::sb_cdp::{Browser, MockCtrl, Page, VirtualTimePolicy};
use serde_json::json;

async fn page() -> (Page, MockCtrl) {
    let (browser, mock) = Browser::new_mocked();
    (browser.default_page().await.unwrap(), mock)
}

#[test_log::test(tokio::test)]
async fn install_pause_and_resume_send_expected_virtual_time_policies() {
    let (page, mock) = page().await;
    let clock = page.clock();

    clock.install(Some(1_700_000_000_000)).await.unwrap();
    clock.pause().await.unwrap();
    clock.resume().await.unwrap();

    let calls = mock.calls_to("Emulation.setVirtualTimePolicy");
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].params["policy"], "pause");
    assert_eq!(calls[0].params["initialVirtualTime"], 1_700_000_000.0);
    assert_eq!(calls[1].params["policy"], "pause");
    assert!(calls[1].params.get("initialVirtualTime").is_none());
    assert_eq!(calls[2].params["policy"], "advance");
}

#[test_log::test(tokio::test)]
async fn fast_forward_and_step_by_wait_for_budget_expired() {
    let (page, mock) = page().await;
    let clock = page.clock();

    let emit_mock = mock.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(15)).await;
        emit_mock.emit("Emulation.virtualTimeBudgetExpired", json!({}), Some("S1"));
        tokio::time::sleep(Duration::from_millis(15)).await;
        emit_mock.emit("Emulation.virtualTimeBudgetExpired", json!({}), Some("S1"));
    });

    clock.step_by(Duration::from_millis(250), 2).await.unwrap();

    let calls = mock.calls_to("Emulation.setVirtualTimePolicy");
    assert_eq!(calls.len(), 2);
    for call in calls {
        assert_eq!(call.params["policy"], "advance");
        assert_eq!(call.params["budget"], 250.0);
    }
}

#[test_log::test(tokio::test)]
async fn set_policy_returns_virtual_time_ticks_base_and_now_ms_reads_date() {
    let (page, mock) = page().await;
    mock.reply(
        "Emulation.setVirtualTimePolicy",
        json!({ "virtualTimeTicksBase": 1_700_000_000_500.0 }),
    );
    mock.reply(
        "Runtime.evaluate",
        json!({ "result": { "value": 1_700_000_001_234_i64 } }),
    );

    let clock = page.clock();
    let base = clock
        .set_policy(
            VirtualTimePolicy::PauseIfNetworkFetchesPending,
            Some(Duration::from_secs(1)),
            None,
        )
        .await
        .unwrap();
    assert_eq!(base, Some(1_700_000_000_500.0));
    assert_eq!(clock.now_ms().await.unwrap(), 1_700_000_001_234);
}
