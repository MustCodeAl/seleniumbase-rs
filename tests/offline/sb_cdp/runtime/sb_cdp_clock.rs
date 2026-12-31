//! Virtual clock control tests against a scripted browser.
//! Run with `cargo test --features test-util --test offline sb_cdp_clock`.

#![cfg(feature = "test-util")]

use std::time::Duration;

use seleniumbase_rs::sb_cdp::{Browser, MockCtrl, Page, VirtualTimePolicy};
use serde_json::json;

async fn page() -> (Page, MockCtrl) {
    let (browser, mock) = Browser::new_mocked();
    (
        browser
            .default_page()
            .await
            .expect("default page should succeed"),
        mock,
    )
}

#[test_log::test(tokio::test)]
async fn install_pause_and_resume_send_expected_virtual_time_policies() {
    let (page, mock) = page().await;
    let clock = page.clock();

    clock
        .install(Some(1_700_000_000_000))
        .await
        .expect("install item");
    clock.pause().await.expect("pause should succeed");
    clock.resume().await.expect("resume from checkpoint");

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
    mock.on("Emulation.setVirtualTimePolicy", move |_| {
        emit_mock.emit("Emulation.virtualTimeBudgetExpired", json!({}), Some("S1"));
        Ok(json!({}))
    });

    clock
        .step_by(Duration::from_millis(250), 2)
        .await
        .expect("step by should succeed");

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
        .expect("set policy should succeed");
    assert_eq!(base, Some(1_700_000_000_500.0));
    assert_eq!(
        clock.now_ms().await.expect("now ms should succeed"),
        1_700_000_001_234
    );
}
