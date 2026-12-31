//! The Pure CDP API against a real Chrome.
//!
//! These tests need a Chrome or Chromium on the machine, so they are ignored
//! by default. Run them with:
//!
//! ```text
//! cargo test --test chrome sb_cdp_chrome -- --ignored
//! ```

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use seleniumbase_rs::sb_cdp::human::Behavior;
use seleniumbase_rs::sb_cdp::{
    Browser, BrowserPool, ContextOptions, Cookie, LaunchOptions, Outcome, Page, PoolOptions, Proxy,
    Response, Rule, SelectBy, State,
};
use seleniumbase_rs::{ErrorKind, SeleniumBaseError};
use serde_json::json;

const FIXTURE: &str = r##"<!doctype html>
<html><head><title>Fixture</title>
<style>.hidden{display:none} .zero{width:0;height:0}</style></head>
<body>
<h1 id="title">Welcome</h1>
<form id="login" onsubmit="document.title='submitted:'+document.getElementById('user').value;return false;">
  <input id="user" name="user"> <input id="pass" type="password">
  <button id="submit" type="submit">Go</button>
</form>
<a href="#one">Sign in</a> <a href="#two">Sign in help</a>
<select id="country">
  <option value="us">United States</option><option value="de">Germany</option><option value="fr">France</option>
</select>
<input type="checkbox" id="agree">
<ul id="items"><li>one</li><li class="hidden">two</li><li>three</li><li>four</li></ul>
<div id="hidden" class="hidden">secret</div><div id="zero" class="zero"></div>
<button id="counter" onclick="this.dataset.trusted=event.isTrusted;this.textContent=String(Number(this.textContent)+1)">0</button>
<input id="keys">
<div id="card"><span class="label">inside</span></div><span class="label">outside</span>
<script>
  window.keylog = [];
  document.getElementById('keys').addEventListener('keydown', e => window.keylog.push([e.key, e.isTrusted]));
  window.keytimes = []; window.moves = 0;
  document.getElementById('keys').addEventListener('keydown', () => window.keytimes.push(performance.now()));
  document.addEventListener('mousemove', e => { if (e.isTrusted) window.moves++; });
  setTimeout(() => {
    const late = document.createElement('div');
    late.id = 'late'; late.textContent = 'arrived';
    document.body.append(late);
  }, 600);
</script></body></html>"##;

/// A page of frames. `srcdoc` frames share the page's origin, so a script can read them;
/// the third frame is served from another port, so a script cannot, and the locator enters it through the protocol.
const FRAMES: &str = r##"<!doctype html>
<html><head><title>Frames</title></head>
<body>
<h1 id="top">Top</h1>
<iframe id="inner" style="margin:60px 0 0 40px;width:320px;height:120px"
  srcdoc="<button id='inside' onclick='parent.document.title=&quot;clicked-inside:&quot;+event.isTrusted'>In</button> <input id='name'> <iframe id='deep' style='width:200px;height:60px'></iframe>"></iframe>
<iframe id="foreign" src="OTHER_ORIGIN/" style="width:200px;height:60px"></iframe>
<script>
  // The innermost frame is filled in from script: three levels of attribute
  // quoting in one string would not survive.
  window.addEventListener('load', () => {
    const deep = document.getElementById('inner').contentDocument.getElementById('deep');
    deep.srcdoc = '<button id="bottom">Deep</button><script>' +
      'document.getElementById("bottom").onclick = () => { top.document.title = "clicked-deep"; };' +
      '<\/script>';
  });
</script>
</body></html>"##;

/// Serves the fixture, and a page that sets a cookie, on a loopback port.
/// A page that throws, rejects a promise, and fails to load an image. Only
/// the first two are script errors.
const ERRORS: &str = r##"<!doctype html><title>errors</title>
<img src="/missing.png">
<script>setTimeout(() => { throw new Error('kaboom'); }, 0);</script>
<script>Promise.reject(new Error('rejected'));</script>"##;

fn serve() -> String {
    let other = serve_other_origin();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let address = listener.local_addr().expect("bound address");
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buffer = [0_u8; 2048];
            let read = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]);
            let cookie = if request.starts_with("GET /cookie") {
                "Set-Cookie: sid=abc123; Path=/\r\n"
            } else {
                ""
            };
            let body = if request.starts_with("GET /frames") {
                FRAMES.replace("OTHER_ORIGIN", &other)
            } else if request.starts_with("GET /errors") {
                ERRORS.to_owned()
            } else {
                FIXTURE.to_owned()
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n{cookie}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            if let Err(err) = stream.write_all(response.as_bytes()) {
                eprintln!("test server write failed: {err}");
            }
        }
    });
    format!("http://{address}")
}

/// A second origin (another port) whose page has a button the first cannot reach.
fn serve_other_origin() -> String {
    const BODY: &str = "<!doctype html><button id='secret'>Foreign</button>";
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let address = listener.local_addr().expect("bound address");
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buffer = [0_u8; 1024];
            let _ = stream.read(&mut buffer);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{BODY}",
                BODY.len()
            );
            if let Err(err) = stream.write_all(response.as_bytes()) {
                eprintln!("test server write failed: {err}");
            }
        }
    });
    format!("http://{address}")
}

async fn open() -> (Browser, Page, String) {
    let base = serve();
    let options = LaunchOptions::builder()
        .headless(true)
        .no_sandbox(std::env::var_os("CI").is_some())
        .window_size(1000, 800)
        .build()
        .expect("build instance");
    let browser = Browser::launch(options).await.expect("Chrome starts");
    let page = browser
        .default_page()
        .await
        .expect("default page should succeed");
    page.goto(format!("{base}/"))
        .await
        .expect("goto should succeed");
    (browser, page.with_timeout(Duration::from_secs(3)), base)
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn finds_elements_by_css_xpath_and_link_text() {
    let (browser, page, _) = open().await;

    assert_eq!(
        page.locator("#title")
            .count()
            .await
            .expect("count should succeed"),
        1
    );
    assert_eq!(
        page.locator("//h1")
            .count()
            .await
            .expect("count should succeed"),
        1
    );
    assert_eq!(
        page.locator("link=Sign in")
            .count()
            .await
            .expect("count should succeed"),
        1,
        "exact link text"
    );
    assert_eq!(
        page.locator("partial_link=Sign in")
            .count()
            .await
            .expect("count should succeed"),
        2,
        "partial link text"
    );
    assert_eq!(
        page.locator("#items li")
            .count()
            .await
            .expect("count should succeed"),
        4
    );
    assert_eq!(
        page.locator("#items li")
            .visible()
            .count()
            .await
            .expect("count should succeed"),
        3
    );
    assert_eq!(
        page.locator("#items li")
            .visible()
            .nth(1)
            .text()
            .await
            .expect("read HTTP response text"),
        "three"
    );
    assert_eq!(
        page.locator("#items li")
            .last()
            .text()
            .await
            .expect("read HTTP response text"),
        "four"
    );

    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn a_strict_locator_refuses_several_matches_in_the_page_and_across_frames() {
    let (browser, page, base) = open().await;

    let items = page.locator("#items li").strict();
    let error = items.click().await.expect_err("click should fail");
    assert!(
        matches!(
            error.kind(),
            ErrorKind::StrictModeViolation { count: 4, .. }
        ),
        "unexpected error: {error}"
    );
    assert_eq!(
        items.first().text().await.expect("read HTTP response text"),
        "one"
    );
    assert_eq!(items.count().await.expect("count should succeed"), 4);
    let visible = items.visible();
    assert!(
        matches!(
            visible.text().await.map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::StrictModeViolation { count: 3, .. })
        ),
        "only the visible ones count"
    );
    assert_eq!(
        page.locator("#title")
            .strict()
            .text()
            .await
            .expect("read HTTP response text"),
        "Welcome"
    );

    // One frame of another origin holds the only match, and a second one makes two.
    page.goto(format!("{base}/frames"))
        .await
        .expect("goto should succeed");
    let secret = page.locator("iframe[src]").locator("#secret").strict();
    assert_eq!(
        secret.text().await.expect("read HTTP response text"),
        "Foreign"
    );
    page.evaluate(
        "const twin = document.createElement('iframe');\
         twin.id = 'twin'; twin.src = document.getElementById('foreign').src;\
         document.body.append(twin);",
    )
    .await
    .expect("evaluate script on page");
    page.locator("#twin")
        .locator("#secret")
        .wait_for(State::Present)
        .await
        .expect("wait for should succeed");
    let error = secret.text().await.expect_err("text should fail");
    assert!(
        matches!(
            error.kind(),
            ErrorKind::StrictModeViolation { count: 2, .. }
        ),
        "unexpected error: {error}"
    );

    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn an_xpath_inside_a_parent_only_matches_within_it() {
    let (browser, page, _) = open().await;

    // "//span" on its own matches both spans; scoped to #card it must not
    // reach the one outside.
    assert_eq!(
        page.locator("//span")
            .count()
            .await
            .expect("count should succeed"),
        2
    );
    assert_eq!(
        page.locator("#card")
            .locator("//span")
            .count()
            .await
            .expect("count should succeed"),
        1
    );
    assert_eq!(
        page.locator("#card")
            .locator(".label")
            .text()
            .await
            .expect("read HTTP response text"),
        "inside"
    );
    // Relative paths may lead out of the scope they start from.
    let card = page.locator("#card");
    assert_eq!(
        card.parent().count().await.expect("count should succeed"),
        1,
        "the parent of #card is <body>"
    );
    assert_eq!(
        card.locator("./..")
            .count()
            .await
            .expect("count should succeed"),
        1
    );
    assert_eq!(
        card.locator("parent::body")
            .count()
            .await
            .expect("count should succeed"),
        1
    );
    assert_eq!(
        page.locator(".label")
            .first()
            .parent()
            .attribute("id")
            .await
            .expect("attribute should succeed")
            .as_deref(),
        Some("card")
    );

    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn fills_a_form_and_submits_it() {
    let (browser, page, _) = open().await;

    page.locator("#user")
        .fill("demo_user")
        .await
        .expect("fill should succeed");
    page.locator("#submit")
        .click()
        .await
        .expect("click element");

    page.expect()
        .to_have_title("submitted:demo_user")
        .await
        .expect("to have title should succeed");
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn typing_produces_trusted_key_events_one_per_character() {
    let (browser, page, _) = open().await;

    page.locator("#keys")
        .type_text("ab")
        .await
        .expect("type text should succeed");

    let log = page
        .evaluate("window.keylog")
        .await
        .expect("evaluate script on page");
    assert_eq!(log, json!([["a", true], ["b", true]]));
    assert_eq!(
        page.locator("#keys")
            .attribute("value")
            .await
            .expect("attribute should succeed"),
        None,
        "value is a property, not an attribute"
    );
    assert_eq!(
        page.evaluate("document.getElementById('keys').value")
            .await
            .expect("evaluate script on page"),
        "ab"
    );
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn clicks_are_trusted_events() {
    let (browser, page, _) = open().await;
    let counter = page.locator("#counter");

    counter.click().await.expect("click element");
    counter.click().await.expect("click element");

    assert_eq!(counter.text().await.expect("read HTTP response text"), "2");
    assert_eq!(
        counter
            .attribute("data-trusted")
            .await
            .expect("attribute should succeed")
            .as_deref(),
        Some("true")
    );
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn waits_and_expectations_see_elements_that_arrive_later() {
    let (browser, page, _) = open().await;
    let late = page.locator("#late");

    assert!(
        !late.exists().await.expect("exists should succeed"),
        "the element is not there yet"
    );
    late.wait_for(State::Visible)
        .await
        .expect("wait for should succeed");
    late.expect()
        .to_have_text("arrived")
        .await
        .expect("to have text should succeed");

    page.locator("#nothing")
        .expect()
        .not()
        .to_exist()
        .await
        .expect("to exist should succeed");
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn hidden_elements_exist_but_refuse_to_be_clicked() {
    let (browser, page, _) = open().await;
    let page = page.with_timeout(Duration::from_millis(400));

    for selector in ["#hidden", "#zero"] {
        let locator = page.locator(selector);
        assert!(
            locator.exists().await.expect("exists should succeed"),
            "{selector} is in the DOM"
        );
        assert!(
            !locator
                .is_visible()
                .await
                .expect("is visible should succeed"),
            "{selector} is not visible"
        );
        let error = locator.click().await.expect_err("click should fail");
        assert!(
            matches!(error.kind(), ErrorKind::ElementNotInteractable { .. }),
            "{selector}: {error}"
        );
    }
    let error = page
        .locator("#absent")
        .click()
        .await
        .expect_err("click should fail");
    assert!(
        matches!(error.kind(), ErrorKind::ElementNotFound { .. }),
        "{error}"
    );
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn chooses_dropdown_options_and_toggles_checkboxes() {
    let (browser, page, _) = open().await;
    let country = page.locator("#country");
    let value = || page.evaluate("document.getElementById('country').value");

    country
        .select_option(SelectBy::Text("Germany"))
        .await
        .expect("select option should succeed");
    assert_eq!(value().await.expect("value should succeed"), "de");
    country
        .select_option(SelectBy::Value("fr"))
        .await
        .expect("select option should succeed");
    assert_eq!(value().await.expect("value should succeed"), "fr");
    country
        .select_option(SelectBy::Index(0))
        .await
        .expect("select option should succeed");
    assert_eq!(value().await.expect("value should succeed"), "us");
    let error = country
        .select_option(SelectBy::Text("Mars"))
        .await
        .expect_err("select option should fail");
    assert!(
        matches!(error.kind(), ErrorKind::InvalidSelector(_)),
        "{error}"
    );

    let agree = page.locator("#agree");
    agree
        .check()
        .await
        .expect("plugin compatibility check should succeed");
    assert!(agree.is_checked().await.expect("is checked should succeed"));
    agree
        .check()
        .await
        .expect("plugin compatibility check should succeed");
    assert!(
        agree.is_checked().await.expect("is checked should succeed"),
        "checking twice leaves it checked"
    );
    agree.uncheck().await.expect("uncheck should succeed");
    assert!(!agree.is_checked().await.expect("is checked should succeed"));
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn cookies_and_storage_round_trip() {
    let (browser, page, base) = open().await;
    page.goto(format!("{base}/cookie"))
        .await
        .expect("goto should succeed");

    let cookies = page.cookies().all().await.expect("all should succeed");
    assert!(
        cookies.iter().any(|c| c.name == "sid"),
        "the server's cookie arrived: {cookies:?}"
    );
    assert!(
        page.cookies()
            .header()
            .await
            .expect("response header should be present")
            .contains("sid=abc123")
    );

    let file = tempfile::NamedTempFile::new().expect("construct instance");
    assert_eq!(
        page.cookies()
            .save(file.path(), Some("sid"))
            .await
            .expect("save state or data"),
        1
    );
    page.cookies().clear().await.expect("clear state");
    assert!(
        page.cookies()
            .all()
            .await
            .expect("all should succeed")
            .is_empty()
    );
    assert_eq!(
        page.cookies()
            .load(file.path(), None)
            .await
            .expect("load state or data"),
        1
    );
    assert!(
        page.cookies()
            .header()
            .await
            .expect("response header should be present")
            .contains("sid=abc123")
    );

    let local = page.local_storage();
    local
        .set("theme", "dark")
        .await
        .expect("set should succeed");
    assert_eq!(
        local
            .get("theme")
            .await
            .expect("entry should be present")
            .as_deref(),
        Some("dark")
    );
    local
        .remove("theme")
        .await
        .expect("entry should exist to remove");
    assert_eq!(
        local.get("theme").await.expect("entry should be present"),
        None
    );
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn captures_png_and_pdf_and_an_element() {
    let (browser, page, _) = open().await;

    let png = page.screenshot().await.expect("capture screenshot");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let pdf = page.pdf().await.expect("pdf should succeed");
    assert_eq!(&pdf[..5], b"%PDF-");
    let element = page
        .locator("#title")
        .screenshot()
        .await
        .expect("capture screenshot");
    assert_eq!(&element[..4], b"\x89PNG");
    assert!(
        element.len() < png.len(),
        "an element is smaller than the page"
    );
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn manages_tabs_independently() {
    let (browser, first, base) = open().await;

    let second = browser
        .new_page_at(format!("{base}/"))
        .await
        .expect("new page at should succeed");
    assert_eq!(
        browser
            .list_pages()
            .await
            .expect("list pages should succeed")
            .len(),
        2
    );

    // Each handle talks to its own tab, concurrently.
    first
        .evaluate("document.title = 'first'")
        .await
        .expect("evaluate script on page");
    second
        .evaluate("document.title = 'second'")
        .await
        .expect("evaluate script on page");
    let (a, b) = tokio::join!(first.title(), second.title());
    assert_eq!(
        (a.expect("a should succeed"), b.expect("b should succeed")),
        ("first".to_owned(), "second".to_owned())
    );

    second.close().await.expect("close handle");
    assert_eq!(
        browser
            .list_pages()
            .await
            .expect("list pages should succeed")
            .len(),
        1
    );
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn reports_and_changes_the_window() {
    let (browser, page, _) = open().await;

    let before = page.window().bounds().await.expect("bounds should succeed");
    assert!(before.width > 0 && before.height > 0);
    page.window()
        .set_bounds(10, 10, 700, 500)
        .await
        .expect("set bounds should succeed");
    let after = page.window().bounds().await.expect("bounds should succeed");
    assert_eq!((after.width, after.height), (700, 500));
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn navigation_history_and_reload_work() {
    let (browser, page, base) = open().await;

    page.goto(format!("{base}/cookie"))
        .await
        .expect("goto should succeed");
    assert!(
        page.url()
            .await
            .expect("read page URL")
            .ends_with("/cookie")
    );
    page.back().await.expect("back should succeed");
    assert!(page.url().await.expect("read page URL").ends_with('/'));
    page.forward().await.expect("forward connection");
    assert!(
        page.url()
            .await
            .expect("read page URL")
            .ends_with("/cookie")
    );
    page.reload().await.expect("reload should succeed");
    assert!(
        page.content()
            .await
            .expect("content should succeed")
            .contains("Welcome")
    );
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn locators_reach_into_same_origin_frames_and_clicks_land_through_the_frame_offset() {
    let (browser, page, base) = open().await;
    page.goto(format!("{base}/frames"))
        .await
        .expect("goto should succeed");

    let inner = page.locator("#inner");
    let button = inner.locator("#inside");
    assert_eq!(button.text().await.expect("read HTTP response text"), "In");
    assert!(
        button
            .is_visible()
            .await
            .expect("is visible should succeed")
    );

    // A trusted click, delivered at the frame's offset, reaches the right button.
    button.click().await.expect("click element");
    assert_eq!(
        page.title().await.expect("read page title"),
        "clicked-inside:true"
    );

    // Typing goes to the field inside the frame.
    inner
        .locator("#name")
        .fill("framed")
        .await
        .expect("fill should succeed");
    let typed: String = page
        .evaluate_as(
            "document.getElementById('inner').contentDocument.getElementById('name').value",
        )
        .await
        .expect("evaluate as should succeed");
    assert_eq!(typed, "framed");

    // XPath works inside a frame too.
    assert_eq!(
        inner
            .locator("//button")
            .count()
            .await
            .expect("count should succeed"),
        1
    );

    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn frames_nest_and_a_cross_origin_frame_is_entered_through_the_protocol() {
    let (browser, page, base) = open().await;
    page.goto(format!("{base}/frames"))
        .await
        .expect("goto should succeed");

    // A frame inside a frame: both offsets are added.
    page.locator("#inner")
        .locator("#deep")
        .locator("#bottom")
        .click()
        .await
        .expect("click element");
    assert_eq!(page.title().await.expect("read page title"), "clicked-deep");

    // A script of the page cannot read the foreign frame, so the locator enters
    // it through the protocol (more in tests/sb_cdp_frames_chrome.rs).
    let foreign = page.locator("#foreign").locator("#secret");
    assert_eq!(foreign.count().await.expect("count should succeed"), 1);
    assert!(foreign.exists().await.expect("exists should succeed"));
    assert_eq!(
        foreign.text().await.expect("read HTTP response text"),
        "Foreign"
    );

    // The frame element itself is still an ordinary element.
    assert!(
        page.locator("#foreign")
            .is_visible()
            .await
            .expect("is visible should succeed")
    );

    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn human_input_is_trusted_moves_in_many_steps_and_types_with_varied_timing() {
    let (browser, page, _) = open().await;
    let person = page.human(
        Behavior::builder()
            .typing_wpm(120.0)
            .seed(11)
            .build()
            .expect("build instance"),
    );

    // A click: many trusted mousemove events, then one trusted click.
    person
        .click(&page.locator("#counter"))
        .await
        .expect("click element");
    let moves: u32 = page
        .evaluate_as("window.moves")
        .await
        .expect("evaluate as should succeed");
    assert!(
        moves > 10,
        "the page should see a path of moves, saw {moves}"
    );
    let trusted: String = page
        .evaluate_as("document.getElementById('counter').dataset.trusted")
        .await
        .expect("evaluate as should succeed");
    assert_eq!(trusted, "true");
    assert_eq!(
        page.locator("#counter")
            .text()
            .await
            .expect("read HTTP response text"),
        "1"
    );

    // Typing: the right text, every key trusted, and an uneven rhythm.
    let text = "hello human typing";
    person
        .type_text(&page.locator("#keys"), text)
        .await
        .expect("type text should succeed");
    let typed: String = page
        .evaluate_as("document.getElementById('keys').value")
        .await
        .expect("evaluate as should succeed");
    assert_eq!(typed, text);
    let untrusted: u32 = page
        .evaluate_as("window.keylog.filter(k => !k[1]).length")
        .await
        .expect("evaluate as should succeed");
    assert_eq!(untrusted, 0, "every key must be a trusted event");

    let times: Vec<f64> = page
        .evaluate_as("window.keytimes")
        .await
        .expect("evaluate as should succeed");
    let gaps: Vec<f64> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
    let spread = (gaps.iter().map(|g| (g - mean).powi(2)).sum::<f64>() / gaps.len() as f64).sqrt();
    assert!((50.0..300.0).contains(&mean), "mean gap {mean:.0} ms");
    assert!(
        spread > 10.0,
        "the rhythm should vary, spread {spread:.1} ms"
    );

    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn pooled_workers_are_isolated_and_can_share_a_session_in_memory() {
    let base = serve();
    let pool = BrowserPool::new(
        LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .build()
            .expect("build instance"),
        PoolOptions::builder()
            .max_browsers(2)
            .contexts_per_browser(2)
            .build()
            .expect("build instance"),
    );

    // Four workers at once, each setting a cookie that only it may see.
    let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(4));
    let mut workers = tokio::task::JoinSet::new();
    for n in 0..4 {
        let (pool, base, barrier) = (pool.clone(), base.clone(), barrier.clone());
        workers.spawn(async move {
            let lease = pool.acquire().await.expect("acquire should succeed");
            lease
                .page()
                .goto(format!("{base}/"))
                .await
                .expect("goto should succeed");
            let mine = Cookie::new("who", format!("worker-{n}")).domain("127.0.0.1");
            lease
                .page()
                .cookies()
                .set(&[mine])
                .await
                .expect("set should succeed");
            // Hold all four contexts open together before any worker reads back its cookie.
            barrier.wait().await;
            let seen: Vec<String> = lease
                .page()
                .cookies()
                .all()
                .await
                .expect("all should succeed")
                .into_iter()
                .filter(|cookie| cookie.name == "who")
                .map(|cookie| cookie.value)
                .collect();
            lease.release().await;
            (n, seen)
        });
    }
    while let Some(done) = workers.join_next().await {
        let (n, seen) = done.expect("done should succeed");
        assert_eq!(
            seen,
            [format!("worker-{n}")],
            "worker {n} must see only its own cookie"
        );
    }
    assert_eq!(
        pool.stats().await.launched,
        2,
        "four leases fit in two browsers"
    );

    // One worker signs in; another, in a fresh context, starts signed in.
    let alice = pool.acquire().await.expect("acquire should succeed");
    alice
        .page()
        .goto(format!("{base}/cookie"))
        .await
        .expect("goto should succeed");
    alice
        .save_session("alice")
        .await
        .expect("save session should succeed");
    alice.release().await;
    assert_eq!(pool.sessions().names(), ["alice"]);

    let bob = pool.acquire().await.expect("acquire should succeed");
    bob.page()
        .goto(format!("{base}/"))
        .await
        .expect("goto should succeed");
    let before = bob
        .page()
        .cookies()
        .all()
        .await
        .expect("all should succeed");
    assert!(
        before.iter().all(|cookie| cookie.name != "sid"),
        "a new context starts empty"
    );
    assert!(
        bob.load_session("alice")
            .await
            .expect("load session should succeed")
    );
    let after = bob
        .page()
        .cookies()
        .all()
        .await
        .expect("all should succeed");
    assert!(
        after
            .iter()
            .any(|cookie| cookie.name == "sid" && cookie.value == "abc123"),
        "the saved login arrives in the new context"
    );
    bob.release().await;

    pool.close().await;
}

/// A server with a page, an image, a JSON API and an endpoint that echoes the
/// request it receives.
fn serve_routes() -> String {
    // A 1x1 PNG.
    const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
    const PAGE: &str = "<!doctype html><title>start</title><img id=pic src=/logo.png>\
        <script>fetch('/api/data').then(r=>r.json()).then(j=>{document.title=JSON.stringify(j)});\
        fetch('/echo').then(r=>r.text()).then(t=>{window.echoed=t})</script>";
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let address = listener.local_addr().expect("bound address");
    thread::spawn(move || {
        use base64::Engine as _;
        let pixel = base64::engine::general_purpose::STANDARD
            .decode(PIXEL)
            .expect("decode payload");
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buffer = [0_u8; 4096];
            let read = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).to_lowercase();
            let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
            let (kind, body): (&str, Vec<u8>) = match path.as_str() {
                "/logo.png" => ("image/png", pixel.clone()),
                "/api/data" => ("application/json", br#"{"real":true}"#.to_vec()),
                "/echo" => ("text/plain", request.clone().into_bytes()),
                _ => ("text/html", PAGE.as_bytes().to_vec()),
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            if let Err(err) = stream.write_all(head.as_bytes()) {
                eprintln!("test server write failed: {err}");
            }
            if let Err(err) = stream.write_all(&body) {
                eprintln!("test server write failed: {err}");
            }
        }
    });
    format!("http://{address}")
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn interception_blocks_mocks_and_rewrites_real_requests_and_stops_cleanly() {
    let base = serve_routes();
    let browser = Browser::launch(
        LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .build()
            .expect("build instance"),
    )
    .await
    .expect("launch instance");
    let page = browser
        .default_page()
        .await
        .expect("default page should succeed")
        .with_timeout(Duration::from_secs(5));

    let interception = page
        .intercept(vec![
            Rule::block().url("*/logo.png"),
            Rule::fulfill(Response::json(200, &json!({ "mocked": true }))).url("*/api/data"),
            Rule::modify().set_header("X-Probe", "yes").url("*/echo"),
        ])
        .await
        .expect("intercept should succeed");
    page.goto(format!("{base}/"))
        .await
        .expect("goto should succeed");
    page.wait_for_function("document.title.startsWith('{')")
        .await
        .expect("wait for function should succeed");
    page.wait_for_function("window.echoed !== undefined")
        .await
        .expect("wait for function should succeed");

    // The API answer is the made-up one, the image never loaded, and the
    // server saw the header we added.
    assert_eq!(
        page.title().await.expect("read page title"),
        r#"{"mocked":true}"#
    );
    let blocked: bool = page
        .evaluate_as("document.getElementById('pic').complete && document.getElementById('pic').naturalWidth === 0")
        .await
        .expect("evaluate as should succeed");
    assert!(blocked, "the blocked image must not have loaded");
    let echoed: String = page
        .evaluate_as("window.echoed")
        .await
        .expect("evaluate as should succeed");
    assert!(echoed.contains("x-probe: yes"), "{echoed}");

    let outcomes: Vec<(String, Outcome)> = interception
        .log()
        .into_iter()
        .map(|seen| {
            (
                seen.request
                    .url
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                seen.outcome,
            )
        })
        .collect();
    assert!(
        outcomes.contains(&("logo.png".to_owned(), Outcome::Blocked)),
        "{outcomes:?}"
    );
    assert!(
        outcomes.contains(&("data".to_owned(), Outcome::Fulfilled)),
        "{outcomes:?}"
    );
    assert!(
        outcomes.contains(&("echo".to_owned(), Outcome::Modified)),
        "{outcomes:?}"
    );

    // Stopped: the real network answers again.
    interception.stop().await.expect("stop session or service");
    page.goto(format!("{base}/"))
        .await
        .expect("goto should succeed");
    page.wait_for_function("document.title.startsWith('{')")
        .await
        .expect("wait for function should succeed");
    assert_eq!(
        page.title().await.expect("read page title"),
        r#"{"real":true}"#
    );
    let loaded: bool = page
        .evaluate_as("document.getElementById('pic').naturalWidth === 1")
        .await
        .expect("evaluate as should succeed");
    assert!(loaded, "without interception the image loads");

    browser.close().await.expect("close handle");
}

/// An HTTP proxy that wants a password. It answers 407 until a request carries
/// valid `Proxy-Authorization`, then answers every request with a page naming
/// what it was asked for. Returns its address and the requests it served.
fn serve_password_proxy(
    user: &str,
    pass: &str,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use base64::Engine as _;
    let expected = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"))
    );
    let served = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let address = listener.local_addr().expect("bound address");
    let log = std::sync::Arc::clone(&served);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let (expected, log) = (expected.clone(), std::sync::Arc::clone(&log));
            thread::spawn(move || {
                let mut buffer = [0_u8; 8192];
                let read = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let first_line = request.lines().next().unwrap_or_default().to_owned();
                let authorised = request.lines().any(|line| {
                    line.split_once(':').is_some_and(|(name, value)| {
                        name.eq_ignore_ascii_case("proxy-authorization") && value.trim() == expected
                    })
                });
                let response = if authorised {
                    log.lock()
                        .expect("acquire mutex lock")
                        .push(first_line.clone());
                    let body = format!("<title>via-proxy</title><h1 id=who>{first_line}</h1>");
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                } else {
                    "HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"test\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
                };
                if let Err(err) = stream.write_all(response.as_bytes()) {
                    eprintln!("test server write failed: {err}");
                }
            });
        }
    });
    (address.to_string(), served)
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn a_context_can_have_its_own_password_protected_proxy_while_others_go_direct() {
    let (proxy, served) = serve_password_proxy("alice", "s3cret");
    let browser = Browser::launch(
        LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .build()
            .expect("build instance"),
    )
    .await
    .expect("launch instance");
    // `target.test` cannot be resolved by anyone but the proxy.
    let url = "http://target.test/hello";

    // A context behind the proxy: the password is supplied for it automatically.
    let behind = browser
        .new_context_with(
            ContextOptions::new()
                .proxy(Proxy::parse(&format!("alice:s3cret@{proxy}")).expect("parse value")),
        )
        .await
        .expect("new context with should succeed");
    let page = behind
        .new_page_at(url)
        .await
        .expect("new page at should succeed");
    assert_eq!(page.title().await.expect("read page title"), "via-proxy");
    let asked = page
        .locator("#who")
        .text()
        .await
        .expect("read HTTP response text");
    assert!(
        asked
            .to_lowercase()
            .contains("get http://target.test/hello"),
        "{asked}"
    );

    // A context beside it, with no proxy, cannot reach the host at all.
    let direct = browser.new_context().await.expect("create browser context");
    let error = direct
        .new_page_at(url)
        .await
        .expect_err("new page at should fail");
    assert!(
        matches!(error.kind(), seleniumbase_rs::ErrorKind::Navigation { .. }),
        "the direct context must not reach the host: {error}"
    );

    // The proxy only ever served requests that carried the password.
    assert!(!served.lock().expect("acquire mutex lock").is_empty());
    behind.dispose().await.expect("dispose should succeed");
    direct.dispose().await.expect("dispose should succeed");

    // The same through a pool lease.
    let pool = BrowserPool::new(
        LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .build()
            .expect("build instance"),
        PoolOptions::builder()
            .max_browsers(1)
            .contexts_per_browser(2)
            .build()
            .expect("build instance"),
    );
    let lease = pool
        .acquire_with(
            ContextOptions::new()
                .proxy(Proxy::parse(&format!("alice:s3cret@{proxy}")).expect("parse value")),
        )
        .await
        .expect("acquire with should succeed");
    lease.page().goto(url).await.expect("goto should succeed");
    assert_eq!(
        lease.page().title().await.expect("read page title"),
        "via-proxy"
    );
    lease.release().await;
    pool.close().await;
    browser.close().await.expect("close handle");
}

async fn webrtc_report_under(shield: bool) -> seleniumbase_rs::sb_cdp::WebRtcReport {
    let base = serve();
    let browser = Browser::launch(
        LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .shield_webrtc(shield)
            .build()
            .expect("build instance"),
    )
    .await
    .expect("launch instance");
    let page = browser
        .default_page()
        .await
        .expect("default page should succeed");
    page.goto(format!("{base}/"))
        .await
        .expect("goto should succeed");
    let report = page
        .webrtc_report()
        .await
        .expect("webrtc report should succeed");
    browser.close().await.expect("close handle");
    report
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn webrtc_gathers_candidates_by_default_and_the_shield_stops_it() {
    let open = webrtc_report_under(false).await;
    println!(
        "allow:        {:?}",
        open.candidates()
            .iter()
            .map(|c| (&c.kind, &c.address_kind))
            .collect::<Vec<_>>()
    );
    if open.candidates().is_empty() {
        println!(
            "this machine gathers no candidates at all, so the shield cannot be shown to help"
        );
        assert!(
            open.is_clean(),
            "no candidates means clean report: {open:?}"
        );
    } else {
        assert!(
            !open.is_clean(),
            "an unshielded page should reveal candidates"
        );

        let shielded = webrtc_report_under(true).await;
        assert!(
            shielded.candidates().is_empty(),
            "a shielded page gathers nothing: {shielded:?}"
        );
        assert!(shielded.is_clean());
    }
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn the_shield_works_together_with_chromes_ip_handling_flag() {
    use seleniumbase_rs::WebRtcPolicy;
    let base = serve();
    let browser = Browser::launch(
        LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .webrtc_policy(WebRtcPolicy::DisableNonProxiedUdp)
            .shield_webrtc(true)
            .build()
            .expect("build instance"),
    )
    .await
    .expect("launch instance");
    let page = browser
        .default_page()
        .await
        .expect("default page should succeed");
    page.goto(format!("{base}/"))
        .await
        .expect("goto should succeed");
    let report = page
        .webrtc_report()
        .await
        .expect("webrtc report should succeed");
    browser.close().await.expect("close handle");
    assert!(
        report.candidates().is_empty(),
        "flag and shield together: {report:?}"
    );
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn a_running_tab_can_be_shielded_after_the_fact() {
    let base = serve();
    let browser = Browser::launch(
        LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .build()
            .expect("build instance"),
    )
    .await
    .expect("launch instance");
    let page = browser
        .default_page()
        .await
        .expect("default page should succeed");
    page.goto(format!("{base}/"))
        .await
        .expect("goto should succeed");
    let before = page
        .webrtc_report()
        .await
        .expect("webrtc report should succeed");
    if before.candidates().is_empty() {
        println!("no candidates on this machine; nothing to shield");
        assert!(
            before.is_clean(),
            "no candidates means clean report: {before:?}"
        );
    } else {
        page.shield_webrtc()
            .await
            .expect("shield webrtc should succeed");
        assert!(
            page.webrtc_report()
                .await
                .expect("webrtc report should succeed")
                .is_clean(),
            "the current document is shielded"
        );
    }

    page.goto(format!("{base}/cookie"))
        .await
        .expect("goto should succeed");
    assert!(
        page.webrtc_report()
            .await
            .expect("webrtc report should succeed")
            .is_clean(),
        "and so is the next one"
    );

    browser.close().await.expect("close handle");
}

// ----------------------------------------------------------------------
// Script errors
// ----------------------------------------------------------------------

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn script_errors_are_collected_and_a_broken_image_is_not_one() {
    let (browser, page, base) = open().await;
    page.assert_no_js_errors()
        .await
        .expect("the fixture page is clean");

    page.goto(format!("{base}/errors"))
        .await
        .expect("goto should succeed");
    // Wait for the timer-thrown error and unhandled rejection to reach the collector.
    page.wait_for_function("typeof __sbcdp !== 'undefined' && __sbcdp.errors.length >= 2")
        .await
        .expect("wait for function should succeed");
    let errors = page.js_errors().await.expect("js errors should succeed");
    let failure = page
        .assert_no_js_errors()
        .await
        .expect_err("assert no js errors should fail");

    assert!(errors.iter().any(|e| e.contains("kaboom")), "{errors:?}");
    assert!(errors.iter().any(|e| e.contains("rejected")), "{errors:?}");
    assert_eq!(
        errors.len(),
        2,
        "the missing image is not a script error: {errors:?}"
    );
    assert!(
        failure.to_string().contains("JS error detected"),
        "{failure}"
    );

    page.goto(format!("{base}/"))
        .await
        .expect("goto should succeed");
    assert!(
        page.js_errors()
            .await
            .expect("js errors should succeed")
            .is_empty(),
        "cleared by navigation"
    );
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "needs Chrome"]
#[serial_test::serial(chrome)]
async fn every_tab_takes_input_not_only_the_frontmost() {
    let (browser, first, base) = open().await;
    let second = browser
        .new_page_at(format!("{base}/"))
        .await
        .expect("new page at should succeed")
        .with_timeout(Duration::from_secs(3));

    // Before every tab was told it has focus, a click on the tab that was not
    // frontmost waited for the 60 second command timeout.
    tokio::time::timeout(Duration::from_secs(10), async {
        for page in [&first, &second, &first, &second] {
            page.locator("#counter")
                .click()
                .await
                .expect("click element");
        }
    })
    .await
    .expect("clicks on non-frontmost tabs completed within 10s");
    browser.close().await.expect("close handle");
}

/// Runs a `build_shadow_*` script, which is a function body for WebDriver's
/// `Execute Script`, in the page.
async fn run_script_body<T: serde::de::DeserializeOwned>(page: &Page, script: &str) -> T {
    page.evaluate_as(format!("(function(){{ {script} }})()"))
        .await
        .expect("the script is valid JavaScript and returns a value")
}

#[tokio::test]
#[ignore = "needs Chrome"]
#[serial_test::serial(chrome)]
async fn shadow_dom_scripts_run_in_a_real_page() {
    use seleniumbase_rs::utils::shadow::{
        build_shadow_attribute, build_shadow_click, build_shadow_text, build_shadow_type,
        split_shadow_selector,
    };

    let (browser, page, _) = open().await;
    page.evaluate(
        r##"(() => {
            const host = document.createElement('my-app');
            document.body.append(host);
            const outer = host.attachShadow({ mode: 'open' });
            outer.innerHTML = '<div class="form"></div>';
            const inner = outer.querySelector('.form').attachShadow({ mode: 'open' });
            inner.innerHTML = '<input name="q"><button class="go">Go</button>';
            window.events = [];
            inner.querySelector('.go').addEventListener('click', () => window.events.push('click'));
            const input = inner.querySelector('input');
            for (const type of ['input', 'change']) {
                input.addEventListener(type, () => window.events.push(type));
            }
            return true;
        })()"##,
    )
    .await
    .expect("evaluate script on page");
    let pierce =
        |tail: &str| split_shadow_selector(&format!("my-app ::shadow .form ::shadow {tail}"));

    let clicked: bool = run_script_body(&page, &build_shadow_click(&pierce(".go"))).await;
    assert!(clicked);

    // Quotes and backslashes in the text must arrive as typed.
    let text = r#"say "hi" and 'bye' \ done"#;
    let typed: bool = run_script_body(&page, &build_shadow_type(&pierce("input"), text)).await;
    assert!(typed);
    let value: String = page
        .evaluate_as(
            "document.querySelector('my-app').shadowRoot.querySelector('.form')\
             .shadowRoot.querySelector('input').value",
        )
        .await
        .expect("evaluate as should succeed");
    assert_eq!(value, text);
    let events: Vec<String> = page
        .evaluate_as("window.events")
        .await
        .expect("evaluate as should succeed");
    assert_eq!(events, ["click", "input", "change"]);

    let label: String = run_script_body(&page, &build_shadow_text(&pierce(".go"))).await;
    assert_eq!(label, "Go");
    let name: String =
        run_script_body(&page, &build_shadow_attribute(&pierce("input"), "name")).await;
    assert_eq!(name, "q");
    let absent: String =
        run_script_body(&page, &build_shadow_attribute(&pierce("input"), "nope")).await;
    assert_eq!(absent, "");

    // Nothing found: the scripts say so instead of throwing.
    let missing = split_shadow_selector("my-app ::shadow .nope");
    assert!(!run_script_body::<bool>(&page, &build_shadow_click(&missing)).await);
    assert_eq!(
        run_script_body::<String>(&page, &build_shadow_text(&missing)).await,
        ""
    );

    // A selector that tries to break out of its string literal stays inside it.
    let hostile = vec![r#"my-app"); window.hacked = true; ("#.to_owned()];
    let result = page
        .evaluate_as::<bool>(format!(
            "(function(){{ {} }})()",
            build_shadow_click(&hostile)
        ))
        .await;
    let hacked: Option<bool> = page.evaluate_as("window.hacked").await.ok();
    browser.close().await.expect("close handle");
    assert!(!result.as_ref().is_ok_and(|clicked| *clicked), "{result:?}");
    assert_ne!(hacked, Some(true), "the selector ran as code");
}

#[tokio::test]
#[ignore = "needs Chrome"]
#[serial_test::serial(chrome)]
async fn the_cdc_cleanup_script_runs_twice_and_removes_the_property() {
    let (browser, page, _) = open().await;
    page.evaluate("window.cdc_adoQpoasnfa76pfcZLmcfl_Array = [1]; window.keep = 1; true")
        .await
        .expect("evaluate script on page");

    for round in 1..=2 {
        let response = page
            .execute(
                "Runtime.evaluate",
                json!({ "expression": seleniumbase_rs::undetected::uc::CLEAR_CDC_SCRIPT,
                        "returnByValue": true }),
            )
            .await
            .expect("execute command");
        assert!(
            response.get("exceptionDetails").is_none(),
            "round {round}: {response}"
        );
    }

    let left: bool = page
        .evaluate_as("'cdc_adoQpoasnfa76pfcZLmcfl_Array' in window")
        .await
        .expect("evaluate as should succeed");
    let kept: bool = page
        .evaluate_as("window.keep === 1")
        .await
        .expect("evaluate as should succeed");
    browser.close().await.expect("close handle");
    assert!(!left, "the cdc_ property is still there");
    assert!(kept, "an unrelated property was removed");
}

/// A trace of a real page: a navigation, a click and a fill are written to a
/// folder, the typed text is in no file, the page gets its console back, and
/// the viewer, opened in the same Chrome, draws the steps and runs nothing the
/// page logged.
#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial]
async fn a_trace_of_a_click_and_a_fill_is_written_and_its_viewer_renders_it() {
    const SECRET: &str = "hunter2-secret-value";
    let (browser, page, base) = open().await;
    let temp = tempfile::tempdir().expect("create temp directory");
    let dir = temp.path().join("trace");

    let recorder = page
        .start_trace(&dir)
        .await
        .expect("start trace should succeed");
    page.goto(format!("{base}/"))
        .await
        .expect("goto should succeed");
    page.evaluate(
        "console.log('hello from the page'); \
         console.error('</script><script>window.pwned = 1</script>'); 0",
    )
    .await
    .expect("evaluate script on page");
    page.locator("#counter")
        .click()
        .await
        .expect("click element");
    page.locator("#pass")
        .fill(SECRET)
        .await
        .expect("fill should succeed");
    let trace = recorder.stop().await.expect("stop session or service");

    // The page has its console back and no longer carries the trace script.
    let clean: bool = page
        .evaluate_as(
            "typeof window.__sbtrace === 'undefined' \
             && console.log.toString().includes('[native code]')",
        )
        .await
        .expect("evaluate as should succeed");
    assert!(clean, "the page still carries the trace script");

    for name in [
        "index.html",
        "trace.json",
        "network.har",
        "screenshots/0001.jpg",
        "snapshots/0001.html",
    ] {
        assert!(dir.join(name).is_file(), "{name} was not written");
    }
    assert_eq!(trace.actions, 3);
    let shot = std::fs::read(dir.join("screenshots/0002.jpg")).expect("read file bytes");
    assert_eq!(shot[..2], [0xff, 0xd8], "the screenshot is not a JPEG");

    let file: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("trace.json")).expect("read file to string"),
    )
    .expect("parse JSON string");
    let actions = file["actions"]
        .as_array()
        .expect("JSON value should be an array");
    let names: Vec<_> = actions
        .iter()
        .map(|action| {
            action["name"]
                .as_str()
                .expect("JSON value should be a string")
        })
        .collect();
    assert_eq!(names, ["goto", "click", "fill"]);
    assert!(actions.iter().all(|action| action["ok"] == true));
    assert_eq!(actions[1]["selector"], "#counter");
    assert_eq!(actions[2]["detail"], "[text not recorded]");
    let console = file["console"]
        .as_array()
        .expect("JSON value should be an array");
    assert!(
        console
            .iter()
            .any(|message| message["text"] == "hello from the page" && message["level"] == "log")
    );
    assert!(console.iter().any(|message| {
        message["level"] == "error"
            && message["text"]
                .as_str()
                .expect("JSON value should be a string")
                .contains("window.pwned")
    }));
    assert!(
        file["network"]
            .as_array()
            .expect("JSON value should be an array")
            .iter()
            .any(|request| {
                request["status"] == 200
                    && request["url"]
                        .as_str()
                        .expect("JSON value should be a string")
                        .starts_with(&base)
            })
    );
    // The snapshot after the click shows the counter at 1 and has no script.
    let snapshot =
        std::fs::read_to_string(dir.join("snapshots/0002.html")).expect("read file to string");
    assert!(snapshot.contains(">1</button>"), "{snapshot}");
    assert!(!snapshot.to_ascii_lowercase().contains("<script"));

    // The typed text is in no file, and the page's own words cannot open a script.
    for name in [
        "index.html",
        "trace.json",
        "network.har",
        "snapshots/0001.html",
        "snapshots/0002.html",
        "snapshots/0003.html",
    ] {
        let text = std::fs::read_to_string(dir.join(name)).expect("read file to string");
        assert!(!text.contains(SECRET), "the typed text is in {name}");
    }
    let html = std::fs::read_to_string(dir.join("index.html")).expect("read file to string");
    assert_eq!(html.to_ascii_lowercase().matches("<script").count(), 2);

    // Open the viewer in the same Chrome.
    page.goto(format!("file://{}", trace.viewer.display()))
        .await
        .expect("goto should succeed");
    let rows: i64 = page
        .evaluate_as("document.querySelectorAll('ol.actions li button').length")
        .await
        .expect("evaluate as should succeed");
    assert_eq!(rows, 3, "the viewer did not list the actions");
    let quiet: bool = page
        .evaluate_as("typeof window.pwned === 'undefined'")
        .await
        .expect("evaluate as should succeed");
    assert!(quiet, "text from the page ran as a script in the viewer");
    // The screenshot decodes.
    page.wait_for_function(
        "(() => { const i = document.querySelector('img.shot'); \
         return !!i && i.naturalWidth > 0; })()",
    )
    .await
    .expect("the screenshot did not draw");
    // The second action's details name its selector.
    page.locator("ol.actions li:nth-child(2) button")
        .click()
        .await
        .expect("click element");
    page.locator("button.tab")
        .nth(2)
        .click()
        .await
        .expect("click element");
    let details = page
        .locator("dl.details")
        .text()
        .await
        .expect("read HTTP response text");
    assert!(details.contains("#counter"), "{details}");
    // The snapshot tab shows a frame with an empty sandbox.
    page.locator("button.tab")
        .nth(1)
        .click()
        .await
        .expect("click element");
    let sandbox: String = page
        .evaluate_as("document.querySelector('iframe.snapframe').getAttribute('sandbox')")
        .await
        .expect("evaluate as should succeed");
    assert_eq!(sandbox, "", "the snapshot frame is not sandboxed");
    browser.close().await.expect("close handle");
}
