//! HDR latency-percentile profile of Pure CDP operations on the mocked browser.
//!
//! No Chrome binary and no network access required:
//!
//! ```text
//! cargo bench --bench cdp_profile --features "profiling test-util"
//! ```

use seleniumbase_rs::common::profiling::{BrowserOp, report, reset, scope};
use seleniumbase_rs::sb_cdp::{Browser, MockCtrl, Page};
use serde_json::{Value, json};

const ITERATIONS: usize = 100;

fn eval_result(value: Value) -> Value {
    json!({ "result": { "value": value } })
}

async fn mocked_page() -> (Page, MockCtrl) {
    let (browser, mock) = Browser::new_mocked();
    mock.on("Page.navigate", |_| Ok(json!({ "frameId": "frame-1" })));
    mock.on("Page.captureScreenshot", |_| {
        Ok(json!({ "data": "iVBORw0KGgo=" }))
    });
    mock.on("Runtime.evaluate", |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        Ok(if expression.contains("__sbcdp.center(") {
            eval_result(json!({ "x": 120.0, "y": 80.0, "covered": false }))
        } else if expression.contains(".some(__sbcdp.visible)") {
            eval_result(json!(true))
        } else if expression.contains("__sbcdp.search(") || expression.contains("resolve(") {
            eval_result(json!(1))
        } else {
            eval_result(json!(2))
        })
    });
    let page = browser.default_page().await.expect("mocked page");
    (page, mock)
}

fn main() {
    let runtime = seleniumbase_rs::tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    runtime.block_on(async {
        let (page, _mock) = mocked_page().await;

        // Warm up before collecting HDR histogram percentiles.
        for _ in 0..10 {
            let _ = page.evaluate("1 + 1").await.expect("warmup evaluate");
        }

        reset();

        for _ in 0..ITERATIONS {
            {
                let _s = scope(BrowserOp::Navigate);
                page.goto("https://example.com").await.expect("goto");
            }
            {
                let _s = scope(BrowserOp::Locate);
                let count = page.locator("#go").count().await.expect("count");
                assert_eq!(count, 1);
            }
            {
                let _s = scope(BrowserOp::Action);
                page.locator("#go").click().await.expect("click");
            }
            {
                let _s = scope(BrowserOp::Evaluate);
                let _ = page.evaluate("1 + 1").await.expect("evaluate");
            }
            {
                let _s = scope(BrowserOp::Screenshot);
                let _ = page.screenshot().await.expect("screenshot");
            }
        }

        println!("# Pure CDP Mocked Latency Profile ({ITERATIONS} iterations)\n");
        print!("{}", report());
    });
}
