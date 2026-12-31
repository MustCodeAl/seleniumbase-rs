//! Frontend JS code coverage and LCOV export tests against a scripted browser.
//! Run with `cargo test --features test-util --test offline sb_cdp_coverage`.

#![cfg(feature = "test-util")]

use seleniumbase_rs::sb_cdp::{Browser, CoverageOptions, MockCtrl, Page};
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
async fn collects_precise_coverage_and_exports_lcov() {
    let (page, mock) = page().await;
    let source = "function add(a, b) {\n  return a + b;\n}\nfunction unused() {\n  return 0;\n}\n";
    let add_end = source
        .find("function unused")
        .expect("matching item should exist") as u64;
    let total_len = source.len() as u64;

    mock.reply(
        "Debugger.getScriptSource",
        json!({ "scriptSource": source }),
    );
    mock.reply(
        "Profiler.takePreciseCoverage",
        json!({
            "timestamp": 1234.5,
            "result": [
                {
                    "scriptId": "42",
                    "url": "https://app.test/assets/app.js",
                    "functions": [
                        {
                            "functionName": "add",
                            "isBlockCoverage": true,
                            "ranges": [
                                { "startOffset": 0, "endOffset": add_end, "count": 3 }
                            ]
                        },
                        {
                            "functionName": "unused",
                            "isBlockCoverage": true,
                            "ranges": [
                                { "startOffset": add_end, "endOffset": total_len, "count": 0 }
                            ]
                        }
                    ]
                },
                {
                    "scriptId": "99",
                    "url": "",
                    "functions": []
                }
            ]
        }),
    );

    let recorder = page
        .start_js_coverage_with(CoverageOptions::new().call_count(true).detailed(true))
        .await
        .expect("start js coverage with should succeed");

    assert_eq!(mock.calls_to("Profiler.enable").len(), 1);
    assert_eq!(mock.calls_to("Debugger.enable").len(), 1);
    let start = &mock.calls_to("Profiler.startPreciseCoverage")[0].params;
    assert_eq!(start["callCount"], true);
    assert_eq!(start["detailed"], true);

    let report = recorder.stop().await.expect("stop session or service");
    assert_eq!(mock.calls_to("Profiler.stopPreciseCoverage").len(), 1);
    assert_eq!(report.script_count(), 2);
    assert!(!report.is_empty());

    let lcov = report.to_lcov();
    assert!(lcov.contains("SF:https://app.test/assets/app.js\n"));
    assert!(lcov.contains("FN:1,add\n"));
    assert!(lcov.contains("FNDA:3,add\n"));
    assert!(lcov.contains("FN:4,unused\n"));
    assert!(lcov.contains("FNDA:0,unused\n"));
    assert!(lcov.contains("FNF:2\nFNH:1\n"));
    assert!(lcov.contains("DA:1,3\nDA:2,3\nDA:3,3\nDA:4,0\nDA:5,0\nDA:6,0\n"));
    assert!(lcov.contains("LF:6\nLH:3\nend_of_record\n"));

    let dir = tempfile::tempdir().expect("create temp directory");
    let lcov_path = dir.path().join("coverage.info");
    report
        .save_lcov(&lcov_path)
        .expect("save lcov should succeed");
    assert_eq!(
        std::fs::read_to_string(&lcov_path).expect("read file to string"),
        lcov
    );
}
