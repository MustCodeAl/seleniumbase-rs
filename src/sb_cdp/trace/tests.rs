use crate::sb_cdp::browser::Browser;
use crate::sb_cdp::core::MASKED_TEXT;
use crate::sb_cdp::mock::MockCtrl;
use crate::sb_cdp::trace::*;
use crate::sb_cdp::types::redact_credentials;

const SECRET: &str = "hunter2-secret-value";

/// A symlink in `parent` to an empty folder, which a trace path may not be.
#[cfg(unix)]
fn symlinked_empty_folder(parent: &std::path::Path) -> std::path::PathBuf {
    let empty = parent.join("empty");
    std::fs::create_dir(&empty).expect("create directory");
    let link = parent.join("link");
    std::os::unix::fs::symlink(&empty, &link).expect("fs::symlink should succeed");
    link
}

/// A `Runtime.evaluate` answer holding `val`.
fn value(val: Value) -> Value {
    let mut answer = json!({ "result": {} });
    answer["result"]["value"] = val;
    answer
}

/// The `Runtime.evaluate` answer for `expression` on a page with one visible
/// element, as the locator's page helper gives it.
fn one_visible_element(expression: &str) -> Value {
    if expression.contains("__sbcdp.center(") {
        value(json!({ "x": 120.0, "y": 80.0, "covered": false }))
    } else if expression.contains("window.innerWidth") {
        value(json!([1000.0, 800.0]))
    } else if expression.contains("__sbcdp.rectOf(") {
        value(json!({ "x": 70.0, "y": 60.0, "width": 100.0, "height": 40.0 }))
    } else if expression.contains("__sbcdp.info(") {
        value(json!({
            "tag": "button", "text": "", "html": "", "attributes": {}, "visible": true,
            "rect": { "x": 70.0, "y": 60.0, "width": 100.0, "height": 40.0 },
        }))
    } else if expression.contains(".some(") || expression.contains(".length > 0") {
        value(json!(true))
    } else if expression.contains("resolve(") && expression.contains(".length") {
        value(json!(1))
    } else {
        value(Value::Null)
    }
}

/// Scripts a page whose script hands over `console` and `title` once, whose
/// screenshot is a few bytes, and, when `element`, which has a visible
/// element every selector finds.
fn script(mock: &MockCtrl, console: Value, title: &str, element: bool) {
    let title = title.to_owned();
    let mut console = Some(console);
    mock.on("Runtime.evaluate", move |params| {
        let expression = params["expression"].as_str().unwrap_or_default();
        if expression.starts_with(TAKE_PREFIX) {
            return Ok(value(json!({
                "url": "https://user:pw@shop.test/cart?token=abc",
                "title": title,
                "html": "<!doctype html><html><body><p>Hello</p></body></html>",
                "console": console.take().unwrap_or_else(|| json!([])),
                "dropped": 0,
            })));
        }
        if expression == RELEASE_EXPRESSION {
            return Ok(value(json!({ "console": [], "dropped": 0 })));
        }
        Ok(if element {
            one_visible_element(expression)
        } else {
            value(Value::Null)
        })
    });
    mock.reply(
        "Page.captureScreenshot",
        json!({ "data": base64::engine::general_purpose::STANDARD.encode(b"\xff\xd8jpeg\xff\xd9") }),
    );
    mock.reply(
        "Page.addScriptToEvaluateOnNewDocument",
        json!({ "identifier": "42" }),
    );
}

/// A tab of a mocked browser that waits only briefly for elements.
fn tab() -> (Page, MockCtrl) {
    let (browser, mock) = Browser::new_mocked();
    let page = Page::new(
        browser,
        Arc::from("T1"),
        Arc::from("S1"),
        Duration::from_millis(150),
    );
    (page, mock)
}

/// A page ready to be traced, and the folder (absent) to trace into.
fn traced_tab(console: Value) -> (Page, MockCtrl, tempfile::TempDir, PathBuf) {
    let (page, mock) = tab();
    script(&mock, console, "Cart", true);
    let temp = tempfile::tempdir().expect("create temp directory");
    let dir = temp.path().join("trace");
    (page, mock, temp, dir)
}

fn json_file(dir: &Path, name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(dir.join(name)).expect("read file to string"))
        .expect("parse JSON string")
}

/// Every file under `dir`, read as lossy text.
fn all_text(dir: &Path) -> String {
    let mut text = String::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        for entry in std::fs::read_dir(path).expect("read directory") {
            let path = entry.expect("entry should succeed").path();
            if path.is_dir() {
                stack.push(path);
            } else {
                text.push_str(&String::from_utf8_lossy(
                    &std::fs::read(&path).expect("read file bytes"),
                ));
            }
        }
    }
    text
}

fn count(text: &str, needle: &str) -> usize {
    text.to_ascii_lowercase().matches(needle).count()
}

#[tokio::test]
async fn a_click_and_a_fill_are_noted_in_order_with_their_pictures() {
    let (page, mock, _temp, dir) = traced_tab(json!([]));
    let recorder = page
        .start_trace(&dir)
        .await
        .expect("start trace should succeed");

    page.locator("#go").click().await.expect("click element");
    page.locator("#name")
        .fill(SECRET)
        .await
        .expect("fill should succeed");
    let trace = recorder.stop().await.expect("stop session or service");

    let file = json_file(&dir, "trace.json");
    assert_eq!(file["version"], 1);
    let actions = file["actions"]
        .as_array()
        .expect("JSON value should be an array");
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[0]["name"], "click");
    assert_eq!(actions[0]["selector"], "#go");
    assert_eq!(actions[0]["ok"], true);
    assert_eq!(actions[1]["name"], "fill");
    assert_eq!(actions[1]["detail"], MASKED_TEXT);
    assert_eq!(actions[0]["screenshot"], "screenshots/0001.jpg");
    assert_eq!(actions[1]["snapshot"], "snapshots/0002.html");
    assert_eq!(actions[1]["title"], "Cart");
    // The credentials of the page's own address are not in the note.
    assert_eq!(actions[0]["url"], "https://shop.test/cart?token=abc");
    assert!(dir.join("screenshots/0002.jpg").is_file());
    assert!(dir.join("index.html").is_file());
    assert!(dir.join("network.har").is_file());
    assert_eq!(trace.actions, 2);
    assert_eq!(trace.viewer, dir.join("index.html"));
    assert_eq!(mock.calls_to("Page.captureScreenshot").len(), 2);
}

#[tokio::test]
async fn a_failing_action_is_noted_with_its_error_and_still_fails() {
    let (page, mock) = tab();
    script(&mock, json!([]), "Cart", false);
    let temp = tempfile::tempdir().expect("create temp directory");
    let dir = temp.path().join("trace");
    let recorder = page
        .start_trace(&dir)
        .await
        .expect("start trace should succeed");

    let result = page.locator("#missing").click().await;
    recorder.stop().await.expect("stop session or service");

    assert!(result.is_err());
    let file = json_file(&dir, "trace.json");
    let action = &file["actions"][0];
    assert_eq!(action["ok"], false);
    assert_ne!(
        action["error"]
            .as_str()
            .expect("JSON value should be a string"),
        ""
    );
    assert_eq!(action["selector"], "#missing");
}

#[tokio::test]
async fn with_no_trace_an_action_sends_nothing_for_it() {
    let (page, mock, _temp, _dir) = traced_tab(json!([]));
    let before = mock.calls().len();

    page.locator("#go").click().await.expect("click element");
    page.locator("#name")
        .fill(SECRET)
        .await
        .expect("fill should succeed");

    let calls = mock.calls();
    assert!(calls.len() > before, "the actions sent nothing at all");
    for call in &calls[before..] {
        assert_ne!(call.method, "Page.captureScreenshot");
        assert_ne!(call.method, "Page.addScriptToEvaluateOnNewDocument");
        let expression = call.params["expression"].as_str().unwrap_or_default();
        assert!(!expression.contains("__sbtrace"), "{expression}");
    }
}

#[tokio::test]
async fn a_stopped_trace_leaves_nothing_behind() {
    let (page, mock, _temp, dir) = traced_tab(json!([]));
    let recorder = page
        .start_trace(&dir)
        .await
        .expect("start trace should succeed");
    recorder.stop().await.expect("stop session or service");

    let removed = mock.calls_to("Page.removeScriptToEvaluateOnNewDocument");
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].params["identifier"], "42");
    assert!(
        mock.calls_to("Runtime.evaluate")
            .iter()
            .any(|call| call.params["expression"] == RELEASE_EXPRESSION)
    );
    let shots = mock.calls_to("Page.captureScreenshot").len();
    page.locator("#go").click().await.expect("click element");
    assert_eq!(mock.calls_to("Page.captureScreenshot").len(), shots);
    assert!(page.core().running_trace().is_none());
}

#[tokio::test]
async fn dropping_the_recorder_ends_the_trace() {
    let (page, mock, _temp, dir) = traced_tab(json!([]));
    let start_and_drop = async {
        let recorder = page
            .start_trace(&dir)
            .await
            .expect("start trace should succeed");
        assert!(std::mem::size_of_val(&recorder) > 0);
        assert!(page.core().running_trace().is_some());
    };
    start_and_drop.await;

    page.locator("#go").click().await.expect("click element");

    assert_eq!(mock.calls_to("Page.captureScreenshot").len(), 0);
    assert!(page.core().running_trace().is_none());
}

#[tokio::test]
async fn a_second_trace_on_the_tab_is_refused() {
    let (page, _mock, temp, dir) = traced_tab(json!([]));
    let first = page
        .start_trace(&dir)
        .await
        .expect("start trace should succeed");

    let second = page.start_trace(temp.path().join("other")).await;

    assert!(matches!(
        second.as_ref().map_err(SeleniumBaseError::kind),
        Err(ErrorKind::InvalidConfig(_))
    ));
    assert!(!temp.path().join("other").exists());
    assert!(std::mem::size_of_val(&first) > 0);
}

#[tokio::test]
async fn typed_text_is_in_no_file_though_the_page_received_it() {
    let (page, mock, _temp, dir) = traced_tab(json!([]));
    let recorder = page
        .start_trace(&dir)
        .await
        .expect("start trace should succeed");
    let field = page.locator("#pw");

    field.fill(SECRET).await.expect("fill should succeed");
    field
        .type_text(SECRET)
        .await
        .expect("type text should succeed");
    field.send_keys(SECRET).await.expect("send keys");
    field
        .set_value(SECRET)
        .await
        .expect("set value should succeed");
    recorder.stop().await.expect("stop session or service");

    let typed = format!("{:?}", mock.calls());
    assert!(typed.contains(SECRET), "the text never reached the page");
    assert!(!all_text(&dir).contains(SECRET));
    let file = json_file(&dir, "trace.json");
    let details: Vec<_> = file["actions"]
        .as_array()
        .expect("JSON value should be an array")
        .iter()
        .map(|action| {
            action["detail"]
                .as_str()
                .expect("JSON value should be a string")
                .to_owned()
        })
        .collect();
    assert_eq!(details, vec![MASKED_TEXT; 4]);
}

#[tokio::test]
async fn request_bodies_and_credentials_are_not_in_the_har() {
    let (page, mock, _temp, dir) = traced_tab(json!([]));
    let recorder = page
        .start_trace(&dir)
        .await
        .expect("start trace should succeed");
    mock.emit(
        "Network.requestWillBeSent",
        json!({
            "requestId": "R1", "loaderId": "L1", "frameId": "T1", "type": "XHR",
            "timestamp": 1.0, "wallTime": 1_700_000_000.5,
            "request": {
                "url": "https://shop.test/login", "method": "POST",
                "headers": {
                    "Authorization": "Bearer top-secret-token",
                    "Proxy-Authorization": "Basic cHJveHk6c2VjcmV0",
                    "Accept": "*/*",
                },
                "postData": format!("password={SECRET}"),
            },
        }),
        Some("S1"),
    );
    mock.emit(
        "Network.responseReceived",
        json!({
            "requestId": "R1", "timestamp": 1.1,
            "response": { "url": "x", "status": 401, "statusText": "no",
                          "headers": {}, "mimeType": "text/plain", "protocol": "http/1.1" },
        }),
        Some("S1"),
    );
    mock.emit(
        "Network.loadingFinished",
        json!({ "requestId": "R1", "timestamp": 1.2, "encodedDataLength": 10 }),
        Some("S1"),
    );

    let trace = recorder.stop().await.expect("stop session or service");

    let text = all_text(&dir);
    assert!(!text.contains(SECRET), "a request body is in the trace");
    assert!(!text.contains("top-secret-token"));
    assert!(!text.contains("cHJveHk6c2VjcmV0"));
    let har = std::fs::read_to_string(dir.join("network.har")).expect("read file to string");
    assert!(har.contains(MASKED_BODY));
    assert!(har.contains(REMOVED));
    assert!(har.contains("Accept"));
    assert_eq!(trace.requests, 1);
    let file = json_file(&dir, "trace.json");
    assert_eq!(file["network"][0]["method"], "POST");
    assert_eq!(file["network"][0]["status"], 401);
    assert_eq!(file["network"][0]["type"], "xhr");
}

#[tokio::test]
async fn a_very_long_request_address_is_cut_in_the_har() {
    let (page, mock, _temp, dir) = traced_tab(json!([]));
    let recorder = page
        .start_trace(&dir)
        .await
        .expect("start trace should succeed");
    let long = "A".repeat(100_000);
    mock.emit(
        "Network.requestWillBeSent",
        json!({
            "requestId": "R1", "loaderId": "L1", "frameId": "T1", "type": "Fetch",
            "timestamp": 1.0, "wallTime": 1_700_000_000.5,
            "request": {
                "url": format!("https://shop.test/search?q={long}"), "method": "GET",
                "headers": { "Accept": "*/*" },
            },
        }),
        Some("S1"),
    );
    mock.emit(
        "Network.responseReceived",
        json!({
            "requestId": "R1", "timestamp": 1.1,
            "response": { "url": "x", "status": 200, "statusText": "ok",
                          "headers": {}, "mimeType": "text/plain", "protocol": "http/1.1" },
        }),
        Some("S1"),
    );
    mock.emit(
        "Network.loadingFinished",
        json!({ "requestId": "R1", "timestamp": 1.2, "encodedDataLength": 10 }),
        Some("S1"),
    );

    let trace = recorder.stop().await.expect("stop session or service");

    assert_eq!(trace.requests, 1);
    let har = json_file(&dir, "network.har");
    let request = &har["log"]["entries"][0]["request"];
    let url = request["url"]
        .as_str()
        .expect("JSON value should be a string");
    assert!(url.starts_with("https://shop.test/search?q=AAAA"));
    assert!(url.chars().count() <= MAX_URL_CHARS + 3, "{}", url.len());
    // The decoded query would repeat the whole address.
    assert_eq!(request["queryString"], json!([]));
    let size = std::fs::metadata(dir.join("network.har"))
        .expect("read file metadata")
        .len();
    assert!(size < 50_000, "network.har is {size} bytes");
}

#[tokio::test]
async fn the_action_limit_notes_the_first_actions_and_runs_the_rest() {
    let (page, _mock, _temp, dir) = traced_tab(json!([]));
    let recorder = page
        .start_trace_with(&dir, TraceOptions::new().max_actions(1))
        .await
        .expect("start trace with should succeed");

    page.locator("#a").click().await.expect("click element");
    page.locator("#b").click().await.expect("click element");
    recorder.stop().await.expect("stop session or service");

    let file = json_file(&dir, "trace.json");
    assert_eq!(
        file["actions"]
            .as_array()
            .expect("JSON value should be an array")
            .len(),
        1
    );
    assert_eq!(file["limits"]["actions_skipped"], 1);
}

#[tokio::test]
async fn the_byte_limit_keeps_the_actions_and_drops_their_pictures() {
    let (page, mock, _temp, dir) = traced_tab(json!([]));
    let recorder = page
        .start_trace_with(&dir, TraceOptions::new().max_bytes(0))
        .await
        .expect("start trace with should succeed");

    page.locator("#a").click().await.expect("click element");
    let trace = recorder.stop().await.expect("stop session or service");

    let file = json_file(&dir, "trace.json");
    let action = &file["actions"][0];
    assert_eq!(action["screenshot"], Value::Null);
    assert_eq!(action["snapshot"], Value::Null);
    assert_eq!(file["limits"]["pictures_skipped"], 1);
    assert_eq!(trace.picture_bytes, 0);
    assert_eq!(mock.calls_to("Page.captureScreenshot").len(), 0);
}

#[tokio::test]
async fn the_byte_limit_also_bounds_the_pictures_of_one_action() {
    let (page, _mock, _temp, dir) = traced_tab(json!([]));
    // The screenshot (8 bytes) and the snapshot together do not fit, and
    // the pictures of one action are kept whole or not at all.
    let recorder = page
        .start_trace_with(&dir, TraceOptions::new().max_bytes(20))
        .await
        .expect("start trace with should succeed");

    page.locator("#a").click().await.expect("click element");
    let trace = recorder.stop().await.expect("stop session or service");

    assert!(trace.picture_bytes <= 20, "{}", trace.picture_bytes);
    assert_eq!(
        json_file(&dir, "trace.json")["limits"]["pictures_skipped"],
        1
    );
}

#[tokio::test]
async fn console_messages_are_kept_up_to_the_limit_and_the_rest_counted() {
    let at = jiff::Timestamp::now().as_millisecond() + 5;
    let console = json!([
        { "at": at, "level": "warn", "text": "one" },
        { "at": at, "level": "bogus", "text": "two" },
        { "at": at, "level": "error", "text": "three" },
    ]);
    let (page, _mock, _temp, dir) = traced_tab(console);
    let recorder = page
        .start_trace_with(&dir, TraceOptions::new().max_console_messages(2))
        .await
        .expect("start trace with should succeed");

    page.locator("#a").click().await.expect("click element");
    recorder.stop().await.expect("stop session or service");

    let file = json_file(&dir, "trace.json");
    let messages = file["console"]
        .as_array()
        .expect("JSON value should be an array");
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["level"], "warn");
    assert_eq!(
        messages[1]["level"], "log",
        "a made-up level is a plain log"
    );
    assert_eq!(messages[0]["action"], 1);
    assert_eq!(file["limits"]["console_dropped"], 1);
}

#[tokio::test]
async fn a_hostile_page_and_selector_cannot_open_a_script_in_the_viewer() {
    let hostile = "</script><script>alert('console')</script>\u{2028}<!--";
    let console = json!([{
        "at": jiff::Timestamp::now().as_millisecond(), "level": "error", "text": hostile,
    }]);
    let (page, mock) = tab();
    script(
        &mock,
        console,
        "</title><script>alert('title')</script>",
        true,
    );
    let temp = tempfile::tempdir().expect("create temp directory");
    let dir = temp.path().join("trace");
    let recorder = page
        .start_trace(&dir)
        .await
        .expect("start trace should succeed");

    page.locator("#a\"></script><script>alert('selector')</script>")
        .click()
        .await
        .expect("click element");
    recorder.stop().await.expect("stop session or service");

    let html = std::fs::read_to_string(dir.join("index.html")).expect("read file to string");
    // The data element and the viewer script, and no other.
    assert_eq!(count(&html, "<script"), 2, "{html}");
    assert_eq!(count(&html, "</script"), 2);
    assert_eq!(count(&html, "<!--"), 0);
    assert!(!html.contains("</script><script>"), "page text is markup");
    // The hostile text is still there, as data.
    let file = json_file(&dir, "trace.json");
    assert_eq!(file["console"][0]["text"], hostile);
    assert!(
        file["actions"][0]["selector"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("alert('selector')")
    );
}

#[tokio::test]
async fn the_viewer_carries_the_pictures_and_the_folder_has_them_too() {
    let (page, _mock, _temp, dir) = traced_tab(json!([]));
    let recorder = page
        .start_trace(&dir)
        .await
        .expect("start trace should succeed");
    page.locator("#a").click().await.expect("click element");
    recorder.stop().await.expect("stop session or service");

    let html = std::fs::read_to_string(dir.join("index.html")).expect("read file to string");
    let jpeg = base64::engine::general_purpose::STANDARD.encode(b"\xff\xd8jpeg\xff\xd9");
    assert!(html.contains(&jpeg), "the screenshot is not in the viewer");
    assert!(html.contains("Hello"), "the snapshot is not in the viewer");
    assert_eq!(
        std::fs::read(dir.join("screenshots/0001.jpg")).expect("read file bytes"),
        b"\xff\xd8jpeg\xff\xd9"
    );
}

#[tokio::test]
async fn a_trace_enables_none_of_the_domains_a_page_can_feel() {
    let (page, mock, _temp, dir) = traced_tab(json!([]));
    let recorder = page
        .start_trace(&dir)
        .await
        .expect("start trace should succeed");
    page.locator("#a").click().await.expect("click element");
    recorder.stop().await.expect("stop session or service");

    for domain in ["Runtime", "DOM", "Log", "Debugger", "Profiler"] {
        let method = format!("{domain}.enable");
        assert!(mock.calls_to(&method).is_empty(), "{method} was sent");
    }
    assert!(
        mock.calls()
            .iter()
            .all(|call| !call.method.starts_with("DOM."))
    );
}

#[tokio::test]
async fn a_trace_path_that_is_not_a_fresh_folder_is_refused_and_sends_nothing() {
    let (page, mock) = tab();
    script(&mock, json!([]), "Cart", true);
    let temp = tempfile::tempdir().expect("create temp directory");
    let file = temp.path().join("file");
    std::fs::write(&file, "x").expect("write test file");
    let full = temp.path().join("full");
    std::fs::create_dir(&full).expect("create directory");
    std::fs::write(full.join("keep.txt"), "x").expect("write test file");
    let mut refused = vec![
        PathBuf::new(),
        file,
        full.clone(),
        temp.path().join("no_parent").join("trace"),
    ];
    #[cfg(unix)]
    refused.push(symlinked_empty_folder(temp.path()));
    let before = mock.calls().len();

    for path in refused {
        let result = page.start_trace(&path).await;
        assert!(
            matches!(
                result.as_ref().map_err(SeleniumBaseError::kind),
                Err(ErrorKind::InvalidConfig(_))
            ),
            "{} was not refused",
            path.display()
        );
    }

    assert_eq!(mock.calls().len(), before, "a refusal sent commands");
    assert!(full.join("keep.txt").is_file());
    assert!(!temp.path().join("no_parent").exists());
}

#[tokio::test]
async fn an_existing_empty_folder_is_accepted() {
    let (page, _mock, temp, _dir) = traced_tab(json!([]));
    let empty = temp.path().join("empty");
    std::fs::create_dir(&empty).expect("create directory");

    let recorder = page
        .start_trace(&empty)
        .await
        .expect("start trace should succeed");
    recorder.stop().await.expect("stop session or service");

    assert!(empty.join("index.html").is_file());
}

#[test]
fn cutting_text_keeps_whole_characters_and_marks_the_cut() {
    assert_eq!(cut("abc", 3), "abc");
    assert_eq!(cut("abcd", 3), "abc...");
    assert_eq!(cut("ééééé", 2), "éé...");
    let (kept, cut_off) = cut_bytes("éé".to_owned(), 3);
    assert_eq!((kept.as_str(), cut_off), ("é", true));
    assert_eq!(cut_bytes("abc".to_owned(), 3), ("abc".to_owned(), false));
}

#[test]
fn an_address_loses_its_credentials_and_an_unparsable_one_is_not_recorded() {
    assert_eq!(
        plain_url("https://user:pw@example.com/a?b=c"),
        "https://example.com/a?b=c"
    );
    assert_eq!(plain_url("example.com/x"), "https://example.com/x");
    assert_eq!(plain_url("http://[bad"), "[address not recorded]");
    // Without a scheme, `user:password@` reads as a scheme and a path: no
    // setter can remove it, so the text is cleaned instead.
    assert_eq!(
        plain_url("admin:s3cret@staging.internal"),
        "staging.internal"
    );
}

#[test]
fn credentials_are_removed_from_the_text_of_an_error() {
    for (text, clean) in [
        (
            "navigation to 'https://admin:s3cret@staging.internal/' failed: net::ERR_X",
            "navigation to 'https://staging.internal/' failed: net::ERR_X",
        ),
        (
            "https://admin@host/x and ftp://u:p@h:21",
            "https://host/x and ftp://h:21",
        ),
        (
            "opening 'https://u:p@[::1]:8080'",
            "opening 'https://[::1]:8080'",
        ),
        // A raw `@` in the password.
        ("https://a:p@ss@host/", "https://host/"),
        // No scheme: the text of the refusal of an address.
        (
            "Invalid URL: \"admin:s3cret@host\" uses the scheme \"admin\"",
            "Invalid URL: \"host\" uses the scheme \"admin\"",
        ),
        ("proxy=user:pw@proxy.test:3128", "proxy=proxy.test:3128"),
        // Not credentials.
        ("mail ada@example.com", "mail ada@example.com"),
        (
            "https://example.com/@ada and https://example.com/?e=a@b.c",
            "https://example.com/@ada and https://example.com/?e=a@b.c",
        ),
        ("@media screen and a@", "@media screen and a@"),
    ] {
        assert_eq!(redact_credentials(text), clean, "{text}");
    }
}

#[test]
fn credentials_are_removed_before_an_error_is_cut() {
    // The password starts inside the cut and its `@` lies beyond it, so a
    // cut made first would leave a piece of the password.
    let padding = "x".repeat(MAX_TEXT_CHARS - 60);
    let error = SeleniumBaseError::invalid_config(format!(
        "{padding} https://admin:{}@host/",
        "p".repeat(200)
    ));

    let text = error_text(&error);

    assert!(!text.contains("ppp"), "{text}");
    assert!(text.ends_with(" https://host/"), "{text}");
}

#[tokio::test]
async fn the_viewers_budget_keeps_the_pictures_of_an_action_whole_or_not_at_all() {
    let (page, mock, _temp, dir) = traced_tab(json!([]));
    // What the pictures of one action take in the viewer: the screenshot
    // of 8 bytes and the snapshot the mocked page gives.
    let html = "<!doctype html><html><body><p>Hello</p></body></html>";
    let one_action = viewer::screenshot_len(8) + viewer::text_len(html);
    let recorder = page
        .start_trace_with(&dir, TraceOptions::new().with_viewer_bytes(one_action))
        .await
        .expect("start trace with should succeed");

    page.locator("#a").click().await.expect("click element");
    page.locator("#b").click().await.expect("click element");
    let trace = recorder.stop().await.expect("stop session or service");

    let file = json_file(&dir, "trace.json");
    assert_eq!(file["actions"][0]["screenshot"], "screenshots/0001.jpg");
    assert_eq!(file["actions"][0]["snapshot"], "snapshots/0001.html");
    assert_eq!(file["actions"][1]["screenshot"], Value::Null);
    assert_eq!(file["actions"][1]["snapshot"], Value::Null);
    assert_eq!(file["limits"]["pictures_skipped"], 1);
    assert!(!dir.join("screenshots/0002.jpg").exists());
    assert!(!dir.join("snapshots/0002.html").exists());
    // The budget was spent, so the second action was not photographed.
    assert_eq!(mock.calls_to("Page.captureScreenshot").len(), 1);
    assert!(trace.picture_bytes > 0);
}

#[tokio::test]
async fn pictures_that_do_not_fit_the_viewers_budget_are_not_kept() {
    let (page, _mock, _temp, dir) = traced_tab(json!([]));
    let recorder = page
        .start_trace_with(&dir, TraceOptions::new().with_viewer_bytes(10))
        .await
        .expect("start trace with should succeed");

    page.locator("#a").click().await.expect("click element");
    let trace = recorder.stop().await.expect("stop session or service");

    let file = json_file(&dir, "trace.json");
    assert_eq!(file["actions"][0]["screenshot"], Value::Null);
    assert_eq!(file["actions"][0]["snapshot"], Value::Null);
    assert_eq!(file["limits"]["pictures_skipped"], 1);
    assert_eq!(trace.picture_bytes, 0);
}

#[test]
fn the_limits_are_clamped_to_their_hard_maximums() {
    let options = TraceOptions::new()
        .max_actions(usize::MAX)
        .max_bytes(usize::MAX)
        .max_console_messages(usize::MAX)
        .max_requests(usize::MAX);

    assert_eq!(options.max_actions, HARD_MAX_ACTIONS);
    assert_eq!(options.max_bytes, HARD_MAX_BYTES);
    assert_eq!(options.max_console_messages, HARD_MAX_CONSOLE);
    assert_eq!(options.max_requests, HARD_MAX_REQUESTS);
}

#[test]
fn the_page_script_is_safe_to_run_twice_and_undoes_itself() {
    // The properties the Rust side relies on; they are exercised in a real
    // browser by the Chrome test.
    for needle in [
        "window.__sbtrace",
        "release",
        "configurable: true",
        "window.top !== window",
    ] {
        assert!(CAPTURE_JS.contains(needle), "{needle} is missing");
    }
    assert!(!CAPTURE_JS.contains("innerHTML"));
}
