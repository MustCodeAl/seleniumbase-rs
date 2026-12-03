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

use seleniumbase_rs::evasion::behavior::Behavior;
use seleniumbase_rs::sb_cdp::{
    Browser, BrowserPool, ContextOptions, Cookie, LaunchOptions, Outcome, Page, PoolOptions, Proxy,
    Response, Rule, SelectBy, State,
};
use seleniumbase_rs::SeleniumBaseError;
use seleniumbase_rs::{Fingerprint, OsType};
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
        .unwrap();
    let browser = Browser::launch(options).await.expect("Chrome starts");
    let page = browser.default_page().await.unwrap();
    page.goto(format!("{base}/")).await.unwrap();
    (browser, page.with_timeout(Duration::from_secs(3)), base)
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn finds_elements_by_css_xpath_and_link_text() {
    let (browser, page, _) = open().await;

    assert_eq!(page.locator("#title").count().await.unwrap(), 1);
    assert_eq!(page.locator("//h1").count().await.unwrap(), 1);
    assert_eq!(
        page.locator("link=Sign in").count().await.unwrap(),
        1,
        "exact link text"
    );
    assert_eq!(
        page.locator("partial_link=Sign in").count().await.unwrap(),
        2,
        "partial link text"
    );
    assert_eq!(page.locator("#items li").count().await.unwrap(), 4);
    assert_eq!(
        page.locator("#items li").visible().count().await.unwrap(),
        3
    );
    assert_eq!(
        page.locator("#items li")
            .visible()
            .nth(1)
            .text()
            .await
            .unwrap(),
        "three"
    );
    assert_eq!(
        page.locator("#items li").last().text().await.unwrap(),
        "four"
    );

    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn a_strict_locator_refuses_several_matches_in_the_page_and_across_frames() {
    let (browser, page, base) = open().await;

    let items = page.locator("#items li").strict();
    let error = items.click().await.unwrap_err();
    assert!(matches!(error.kind(), ErrorKind::StrictModeViolation{ count: 4, .. }),
    "unexpected error: {error}");
    assert_eq!(items.first().text().await.unwrap(), "one");
    assert_eq!(items.count().await.unwrap(), 4);
    let visible = items.visible();
    assert!(matches!(visible.text().await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::StrictModeViolation{ count: 3, .. }) ),
    "only the visible ones count");
    assert_eq!(
        page.locator("#title").strict().text().await.unwrap(),
        "Welcome"
    );

    // One frame of another origin holds the only match, and a second one makes two.
    page.goto(format!("{base}/frames")).await.unwrap();
    let secret = page.locator("iframe[src]").locator("#secret").strict();
    assert_eq!(secret.text().await.unwrap(), "Foreign");
    page.evaluate(
        "const twin = document.createElement('iframe');\
         twin.id = 'twin'; twin.src = document.getElementById('foreign').src;\
         document.body.append(twin);",
    )
    .await
    .unwrap();
    page.locator("#twin")
        .locator("#secret")
        .wait_for(State::Present)
        .await
        .unwrap();
    let error = secret.text().await.unwrap_err();
    assert!(matches!(error.kind(), ErrorKind::StrictModeViolation{ count: 2, .. }),
    "unexpected error: {error}");

    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn an_xpath_inside_a_parent_only_matches_within_it() {
    let (browser, page, _) = open().await;

    // "//span" on its own matches both spans; scoped to #card it must not
    // reach the one outside.
    assert_eq!(page.locator("//span").count().await.unwrap(), 2);
    assert_eq!(
        page.locator("#card")
            .locator("//span")
            .count()
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        page.locator("#card")
            .locator(".label")
            .text()
            .await
            .unwrap(),
        "inside"
    );
    // Relative paths may lead out of the scope they start from.
    let card = page.locator("#card");
    assert_eq!(
        card.parent().count().await.unwrap(),
        1,
        "the parent of #card is <body>"
    );
    assert_eq!(card.locator("./..").count().await.unwrap(), 1);
    assert_eq!(card.locator("parent::body").count().await.unwrap(), 1);
    assert_eq!(
        page.locator(".label")
            .first()
            .parent()
            .attribute("id")
            .await
            .unwrap()
            .as_deref(),
        Some("card")
    );

    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn fills_a_form_and_submits_it() {
    let (browser, page, _) = open().await;

    page.locator("#user").fill("demo_user").await.unwrap();
    page.locator("#submit").click().await.unwrap();

    page.expect()
        .to_have_title("submitted:demo_user")
        .await
        .unwrap();
    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn typing_produces_trusted_key_events_one_per_character() {
    let (browser, page, _) = open().await;

    page.locator("#keys").type_text("ab").await.unwrap();

    let log = page.evaluate("window.keylog").await.unwrap();
    assert_eq!(log, json!([["a", true], ["b", true]]));
    assert_eq!(
        page.locator("#keys").attribute("value").await.unwrap(),
        None,
        "value is a property, not an attribute"
    );
    assert_eq!(
        page.evaluate("document.getElementById('keys').value")
            .await
            .unwrap(),
        "ab"
    );
    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn clicks_are_trusted_events() {
    let (browser, page, _) = open().await;
    let counter = page.locator("#counter");

    counter.click().await.unwrap();
    counter.click().await.unwrap();

    assert_eq!(counter.text().await.unwrap(), "2");
    assert_eq!(
        counter.attribute("data-trusted").await.unwrap().as_deref(),
        Some("true")
    );
    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn waits_and_expectations_see_elements_that_arrive_later() {
    let (browser, page, _) = open().await;
    let late = page.locator("#late");

    assert!(
        !late.exists().await.unwrap(),
        "the element is not there yet"
    );
    late.wait_for(State::Visible).await.unwrap();
    late.expect().to_have_text("arrived").await.unwrap();

    page.locator("#nothing")
        .expect()
        .not()
        .to_exist()
        .await
        .unwrap();
    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn hidden_elements_exist_but_refuse_to_be_clicked() {
    let (browser, page, _) = open().await;
    let page = page.with_timeout(Duration::from_millis(400));

    for selector in ["#hidden", "#zero"] {
        let locator = page.locator(selector);
        assert!(locator.exists().await.unwrap(), "{selector} is in the DOM");
        assert!(
            !locator.is_visible().await.unwrap(),
            "{selector} is not visible"
        );
        let error = locator.click().await.unwrap_err();
        assert!(matches!(error.kind(), ErrorKind::ElementNotInteractable{ .. }),
        "{selector}: {error}");
    }
    let error = page.locator("#absent").click().await.unwrap_err();
    assert!(matches!(error.kind(), ErrorKind::ElementNotFound{ .. }),
    "{error}");
    browser.close().await.unwrap();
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
        .unwrap();
    assert_eq!(value().await.unwrap(), "de");
    country.select_option(SelectBy::Value("fr")).await.unwrap();
    assert_eq!(value().await.unwrap(), "fr");
    country.select_option(SelectBy::Index(0)).await.unwrap();
    assert_eq!(value().await.unwrap(), "us");
    let error = country
        .select_option(SelectBy::Text("Mars"))
        .await
        .unwrap_err();
    assert!(matches!(error.kind(), ErrorKind::InvalidSelector(_)),
    "{error}");

    let agree = page.locator("#agree");
    agree.check().await.unwrap();
    assert!(agree.is_checked().await.unwrap());
    agree.check().await.unwrap();
    assert!(
        agree.is_checked().await.unwrap(),
        "checking twice leaves it checked"
    );
    agree.uncheck().await.unwrap();
    assert!(!agree.is_checked().await.unwrap());
    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn cookies_and_storage_round_trip() {
    let (browser, page, base) = open().await;
    page.goto(format!("{base}/cookie")).await.unwrap();

    let cookies = page.cookies().all().await.unwrap();
    assert!(
        cookies.iter().any(|c| c.name == "sid"),
        "the server's cookie arrived: {cookies:?}"
    );
    assert!(page
        .cookies()
        .header()
        .await
        .unwrap()
        .contains("sid=abc123"));

    let file = tempfile::NamedTempFile::new().unwrap();
    assert_eq!(
        page.cookies().save(file.path(), Some("sid")).await.unwrap(),
        1
    );
    page.cookies().clear().await.unwrap();
    assert!(page.cookies().all().await.unwrap().is_empty());
    assert_eq!(page.cookies().load(file.path(), None).await.unwrap(), 1);
    assert!(page
        .cookies()
        .header()
        .await
        .unwrap()
        .contains("sid=abc123"));

    let local = page.local_storage();
    local.set("theme", "dark").await.unwrap();
    assert_eq!(local.get("theme").await.unwrap().as_deref(), Some("dark"));
    local.remove("theme").await.unwrap();
    assert_eq!(local.get("theme").await.unwrap(), None);
    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn captures_png_and_pdf_and_an_element() {
    let (browser, page, _) = open().await;

    let png = page.screenshot().await.unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let pdf = page.pdf().await.unwrap();
    assert_eq!(&pdf[..5], b"%PDF-");
    let element = page.locator("#title").screenshot().await.unwrap();
    assert_eq!(&element[..4], b"\x89PNG");
    assert!(
        element.len() < png.len(),
        "an element is smaller than the page"
    );
    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn manages_tabs_independently() {
    let (browser, first, base) = open().await;

    let second = browser.new_page_at(format!("{base}/")).await.unwrap();
    assert_eq!(browser.list_pages().await.unwrap().len(), 2);

    // Each handle talks to its own tab, concurrently.
    first.evaluate("document.title = 'first'").await.unwrap();
    second.evaluate("document.title = 'second'").await.unwrap();
    let (a, b) = tokio::join!(first.title(), second.title());
    assert_eq!(
        (a.unwrap(), b.unwrap()),
        ("first".to_owned(), "second".to_owned())
    );

    second.close().await.unwrap();
    assert_eq!(browser.list_pages().await.unwrap().len(), 1);
    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn reports_and_changes_the_window() {
    let (browser, page, _) = open().await;

    let before = page.window().bounds().await.unwrap();
    assert!(before.width > 0 && before.height > 0);
    page.window().set_bounds(10, 10, 700, 500).await.unwrap();
    let after = page.window().bounds().await.unwrap();
    assert_eq!((after.width, after.height), (700, 500));
    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn navigation_history_and_reload_work() {
    let (browser, page, base) = open().await;

    page.goto(format!("{base}/cookie")).await.unwrap();
    assert!(page.url().await.unwrap().ends_with("/cookie"));
    page.back().await.unwrap();
    assert!(page.url().await.unwrap().ends_with('/'));
    page.forward().await.unwrap();
    assert!(page.url().await.unwrap().ends_with("/cookie"));
    page.reload().await.unwrap();
    assert!(page.content().await.unwrap().contains("Welcome"));
    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn locators_reach_into_same_origin_frames_and_clicks_land_through_the_frame_offset() {
    let (browser, page, base) = open().await;
    page.goto(format!("{base}/frames")).await.unwrap();

    let inner = page.locator("#inner");
    let button = inner.locator("#inside");
    assert_eq!(button.text().await.unwrap(), "In");
    assert!(button.is_visible().await.unwrap());

    // A trusted click, delivered at the frame's offset, reaches the right button.
    button.click().await.unwrap();
    assert_eq!(page.title().await.unwrap(), "clicked-inside:true");

    // Typing goes to the field inside the frame.
    inner.locator("#name").fill("framed").await.unwrap();
    let typed: String = page
        .evaluate_as(
            "document.getElementById('inner').contentDocument.getElementById('name').value",
        )
        .await
        .unwrap();
    assert_eq!(typed, "framed");

    // XPath works inside a frame too.
    assert_eq!(inner.locator("//button").count().await.unwrap(), 1);

    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn frames_nest_and_a_cross_origin_frame_is_entered_through_the_protocol() {
    let (browser, page, base) = open().await;
    page.goto(format!("{base}/frames")).await.unwrap();

    // A frame inside a frame: both offsets are added.
    page.locator("#inner")
        .locator("#deep")
        .locator("#bottom")
        .click()
        .await
        .unwrap();
    assert_eq!(page.title().await.unwrap(), "clicked-deep");

    // A script of the page cannot read the foreign frame, so the locator enters
    // it through the protocol (more in tests/sb_cdp_frames_chrome.rs).
    let foreign = page.locator("#foreign").locator("#secret");
    assert_eq!(foreign.count().await.unwrap(), 1);
    assert!(foreign.exists().await.unwrap());
    assert_eq!(foreign.text().await.unwrap(), "Foreign");

    // The frame element itself is still an ordinary element.
    assert!(page.locator("#foreign").is_visible().await.unwrap());

    browser.close().await.unwrap();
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
            .unwrap(),
    );

    // A click: many trusted mousemove events, then one trusted click.
    person.click(&page.locator("#counter")).await.unwrap();
    let moves: u32 = page.evaluate_as("window.moves").await.unwrap();
    assert!(
        moves > 10,
        "the page should see a path of moves, saw {moves}"
    );
    let trusted: String = page
        .evaluate_as("document.getElementById('counter').dataset.trusted")
        .await
        .unwrap();
    assert_eq!(trusted, "true");
    assert_eq!(page.locator("#counter").text().await.unwrap(), "1");

    // Typing: the right text, every key trusted, and an uneven rhythm.
    let text = "hello human typing";
    person
        .type_text(&page.locator("#keys"), text)
        .await
        .unwrap();
    let typed: String = page
        .evaluate_as("document.getElementById('keys').value")
        .await
        .unwrap();
    assert_eq!(typed, text);
    let untrusted: u32 = page
        .evaluate_as("window.keylog.filter(k => !k[1]).length")
        .await
        .unwrap();
    assert_eq!(untrusted, 0, "every key must be a trusted event");

    let times: Vec<f64> = page.evaluate_as("window.keytimes").await.unwrap();
    let gaps: Vec<f64> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
    let spread = (gaps.iter().map(|g| (g - mean).powi(2)).sum::<f64>() / gaps.len() as f64).sqrt();
    assert!((50.0..300.0).contains(&mean), "mean gap {mean:.0} ms");
    assert!(
        spread > 10.0,
        "the rhythm should vary, spread {spread:.1} ms"
    );

    browser.close().await.unwrap();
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
            .unwrap(),
        PoolOptions::builder()
            .max_browsers(2)
            .contexts_per_browser(2)
            .build()
            .unwrap(),
    );

    // Four workers at once, each setting a cookie that only it may see.
    let mut workers = tokio::task::JoinSet::new();
    for n in 0..4 {
        let (pool, base) = (pool.clone(), base.clone());
        workers.spawn(async move {
            let lease = pool.acquire().await.unwrap();
            lease.page().goto(format!("{base}/")).await.unwrap();
            let mine = Cookie::new("who", format!("worker-{n}")).domain("127.0.0.1");
            lease.page().cookies().set(&[mine]).await.unwrap();
            // Stay long enough for the others to be running too.
            tokio::time::sleep(Duration::from_millis(400)).await;
            let seen: Vec<String> = lease
                .page()
                .cookies()
                .all()
                .await
                .unwrap()
                .into_iter()
                .filter(|cookie| cookie.name == "who")
                .map(|cookie| cookie.value)
                .collect();
            lease.release().await;
            (n, seen)
        });
    }
    while let Some(done) = workers.join_next().await {
        let (n, seen) = done.unwrap();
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
    let alice = pool.acquire().await.unwrap();
    alice.page().goto(format!("{base}/cookie")).await.unwrap();
    alice.save_session("alice").await.unwrap();
    alice.release().await;
    assert_eq!(pool.sessions().names(), ["alice"]);

    let bob = pool.acquire().await.unwrap();
    bob.page().goto(format!("{base}/")).await.unwrap();
    let before = bob.page().cookies().all().await.unwrap();
    assert!(
        before.iter().all(|cookie| cookie.name != "sid"),
        "a new context starts empty"
    );
    assert!(bob.load_session("alice").await.unwrap());
    let after = bob.page().cookies().all().await.unwrap();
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
            .unwrap();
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
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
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
            .unwrap(),
    )
    .await
    .unwrap();
    let page = browser
        .default_page()
        .await
        .unwrap()
        .with_timeout(Duration::from_secs(5));

    let interception = page
        .intercept(vec![
            Rule::block().url("*/logo.png"),
            Rule::fulfill(Response::json(200, &json!({ "mocked": true }))).url("*/api/data"),
            Rule::modify().set_header("X-Probe", "yes").url("*/echo"),
        ])
        .await
        .unwrap();
    page.goto(format!("{base}/")).await.unwrap();
    page.wait_for_function("document.title.startsWith('{')")
        .await
        .unwrap();
    page.wait_for_function("window.echoed !== undefined")
        .await
        .unwrap();

    // The API answer is the made-up one, the image never loaded, and the
    // server saw the header we added.
    assert_eq!(page.title().await.unwrap(), r#"{"mocked":true}"#);
    let blocked: bool = page
        .evaluate_as("document.getElementById('pic').complete && document.getElementById('pic').naturalWidth === 0")
        .await
        .unwrap();
    assert!(blocked, "the blocked image must not have loaded");
    let echoed: String = page.evaluate_as("window.echoed").await.unwrap();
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
    interception.stop().await.unwrap();
    page.goto(format!("{base}/")).await.unwrap();
    page.wait_for_function("document.title.startsWith('{')")
        .await
        .unwrap();
    assert_eq!(page.title().await.unwrap(), r#"{"real":true}"#);
    let loaded: bool = page
        .evaluate_as("document.getElementById('pic').naturalWidth === 1")
        .await
        .unwrap();
    assert!(loaded, "without interception the image loads");

    browser.close().await.unwrap();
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
                    log.lock().unwrap().push(first_line.clone());
                    let body = format!("<title>via-proxy</title><h1 id=who>{first_line}</h1>");
                    format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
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
            .unwrap(),
    )
    .await
    .unwrap();
    // `target.test` cannot be resolved by anyone but the proxy.
    let url = "http://target.test/hello";

    // A context behind the proxy: the password is supplied for it automatically.
    let behind = browser
        .new_context_with(
            ContextOptions::new().proxy(Proxy::parse(&format!("alice:s3cret@{proxy}")).unwrap()),
        )
        .await
        .unwrap();
    let page = behind.new_page_at(url).await.unwrap();
    assert_eq!(page.title().await.unwrap(), "via-proxy");
    let asked = page.locator("#who").text().await.unwrap();
    assert!(
        asked
            .to_lowercase()
            .contains("get http://target.test/hello"),
        "{asked}"
    );

    // A context beside it, with no proxy, cannot reach the host at all.
    let direct = browser.new_context().await.unwrap();
    let error = direct.new_page_at(url).await.unwrap_err();
    assert!(matches!(error.kind(), seleniumbase_rs::ErrorKind::Navigation{ .. }),
    "the direct context must not reach the host: {error}");

    // The proxy only ever served requests that carried the password.
    assert!(!served.lock().unwrap().is_empty());
    behind.dispose().await.unwrap();
    direct.dispose().await.unwrap();

    // The same through a pool lease.
    let pool = BrowserPool::new(
        LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .build()
            .unwrap(),
        PoolOptions::builder()
            .max_browsers(1)
            .contexts_per_browser(2)
            .build()
            .unwrap(),
    );
    let lease = pool
        .acquire_with(
            ContextOptions::new().proxy(Proxy::parse(&format!("alice:s3cret@{proxy}")).unwrap()),
        )
        .await
        .unwrap();
    lease.page().goto(url).await.unwrap();
    assert_eq!(lease.page().title().await.unwrap(), "via-proxy");
    lease.release().await;
    pool.close().await;
    browser.close().await.unwrap();
}

async fn webrtc_report_under(shield: bool) -> seleniumbase_rs::sb_cdp::WebRtcReport {
    let base = serve();
    let browser = Browser::launch(
        LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .shield_webrtc(shield)
            .build()
            .unwrap(),
    )
    .await
    .unwrap();
    let page = browser.default_page().await.unwrap();
    page.goto(format!("{base}/")).await.unwrap();
    let report = page.webrtc_report().await.unwrap();
    browser.close().await.unwrap();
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
        assert!(open.is_clean(), "no candidates means clean report: {open:?}");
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
            .unwrap(),
    )
    .await
    .unwrap();
    let page = browser.default_page().await.unwrap();
    page.goto(format!("{base}/")).await.unwrap();
    let report = page.webrtc_report().await.unwrap();
    browser.close().await.unwrap();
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
            .unwrap(),
    )
    .await
    .unwrap();
    let page = browser.default_page().await.unwrap();
    page.goto(format!("{base}/")).await.unwrap();
    let before = page.webrtc_report().await.unwrap();
    if before.candidates().is_empty() {
        println!("no candidates on this machine; nothing to shield");
        assert!(before.is_clean(), "no candidates means clean report: {before:?}");
    } else {
        page.shield_webrtc().await.unwrap();
        assert!(
            page.webrtc_report().await.unwrap().is_clean(),
            "the current document is shielded"
        );
    }

    page.goto(format!("{base}/cookie")).await.unwrap();
    assert!(
        page.webrtc_report().await.unwrap().is_clean(),
        "and so is the next one"
    );

    browser.close().await.unwrap();
}

// ----------------------------------------------------------------------
// Identity from a fingerprint, and script errors
// ----------------------------------------------------------------------

/// What a page can read about the browser it runs in.
const WHAT_A_PAGE_SEES: &str = r#"(() => {
  let renderer = null;
  try {
    const gl = document.createElement('canvas').getContext('webgl');
    const info = gl && gl.getExtension('WEBGL_debug_renderer_info');
    renderer = info ? gl.getParameter(info.UNMASKED_RENDERER_WEBGL) : null;
  } catch (e) {}
  return {
    userAgent: navigator.userAgent,
    platform: navigator.platform,
    language: navigator.language,
    timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    cores: navigator.hardwareConcurrency,
    screenWidth: screen.width,
    webdriver: navigator.webdriver,
    renderer,
  };
})()"#;

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn a_browser_launched_with_a_fingerprint_shows_its_identity_to_pages() {
    let fingerprint = Fingerprint::randomized(OsType::Windows, 42);
    let base = serve();
    let browser = Browser::launch(
        LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .fingerprint(&fingerprint)
            .build()
            .unwrap(),
    )
    .await
    .unwrap();
    let page = browser.default_page().await.unwrap();
    page.goto(format!("{base}/")).await.unwrap();

    let seen = page.evaluate(WHAT_A_PAGE_SEES).await.unwrap();
    println!("page sees: {seen}");
    browser.close().await.unwrap();

    assert_eq!(
        seen["userAgent"].as_str(),
        fingerprint.user_agent().as_str()
    );
    assert_eq!(seen["timeZone"].as_str(), fingerprint.timezone().as_str());
    assert_eq!(
        seen["cores"].as_u64(),
        fingerprint
            .hardware_concurrency()
            .value()
            .map(|n| u64::from(*n))
    );
    assert_eq!(seen["platform"].as_str(), fingerprint.platform().as_str());
    assert_eq!(
        seen["screenWidth"].as_u64(),
        fingerprint.screen().value().map(|s| u64::from(s.width))
    );
    assert_ne!(seen["webdriver"], true, "automation is not announced");
    let wanted = fingerprint
        .webgl()
        .value()
        .and_then(|gl| gl.renderer.as_deref());
    if let (Some(wanted), Some(got)) = (wanted, seen["renderer"].as_str()) {
        assert_eq!(got, wanted, "the graphics card a page can read");
    }
}

/// Asks the page for its position and reports the answer, or the error code.
const ASK_FOR_THE_POSITION: &str = r#"new Promise((resolve) => {
  navigator.geolocation.getCurrentPosition(
    (p) => resolve({ lat: p.coords.latitude, lon: p.coords.longitude }),
    (e) => resolve({ error: e.code }),
    { timeout: 3000 }
  );
})"#;

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn a_fingerprint_with_a_position_answers_a_geolocation_request_without_a_prompt() {
    // A position is all it takes: the permission is granted for the tab's
    // context, and the override delivers the position.
    let fingerprint = Fingerprint::randomized(OsType::Windows, 42);
    let place = fingerprint.geolocation().value().expect("a position");
    let (latitude, longitude) = (place.latitude, place.longitude);
    let base = serve();
    let browser = Browser::launch(
        LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .fingerprint(&fingerprint)
            .build()
            .unwrap(),
    )
    .await
    .unwrap();
    let page = browser
        .default_page()
        .await
        .unwrap()
        .with_timeout(Duration::from_secs(10));
    page.goto(format!("{base}/")).await.unwrap();

    let answer = page.evaluate(ASK_FOR_THE_POSITION).await.unwrap();
    println!("the page was told: {answer}");
    browser.close().await.unwrap();

    assert_eq!(answer["error"], serde_json::Value::Null, "{answer}");
    assert_eq!(answer["lat"].as_f64(), Some(latitude));
    assert_eq!(answer["lon"].as_f64(), Some(longitude));
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn under_native_spoofing_the_browser_itself_delivers_the_position_it_was_granted() {
    // `native_spoofing` leaves the page script's geolocation answer out, so the
    // position reaches the page only if the protocol override is in place and
    // the permission was granted: nobody presses "Allow" in a headless browser.
    let fingerprint = Fingerprint::randomized(OsType::Windows, 42)
        .to_builder()
        .native_spoofing(true)
        .build()
        .unwrap();
    let place = fingerprint.geolocation().value().expect("a position");
    let (latitude, longitude) = (place.latitude, place.longitude);
    let base = serve();
    let browser = Browser::launch(
        LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .fingerprint(&fingerprint)
            .build()
            .unwrap(),
    )
    .await
    .unwrap();
    let page = browser
        .default_page()
        .await
        .unwrap()
        .with_timeout(Duration::from_secs(10));
    page.goto(format!("{base}/")).await.unwrap();

    let answer = page.evaluate(ASK_FOR_THE_POSITION).await.unwrap();
    println!("the browser told the page: {answer}");
    browser.close().await.unwrap();

    assert_eq!(answer["error"], serde_json::Value::Null, "{answer}");
    assert_eq!(answer["lat"].as_f64(), Some(latitude));
    assert_eq!(answer["lon"].as_f64(), Some(longitude));
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn a_denied_geolocation_answers_permission_denied() {
    let fingerprint = Fingerprint::randomized(OsType::Windows, 42)
        .to_builder()
        .geolocation(seleniumbase_rs::Spoof::Off)
        .build()
        .unwrap();
    let base = serve();
    let browser = Browser::launch(
        LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .fingerprint(&fingerprint)
            .build()
            .unwrap(),
    )
    .await
    .unwrap();
    let page = browser
        .default_page()
        .await
        .unwrap()
        .with_timeout(Duration::from_secs(10));
    page.goto(format!("{base}/")).await.unwrap();

    let answer = page.evaluate(ASK_FOR_THE_POSITION).await.unwrap();
    browser.close().await.unwrap();

    // PERMISSION_DENIED is code 1.
    assert_eq!(answer["error"], 1, "{answer}");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn a_running_tab_takes_on_a_fingerprint_from_its_next_page() {
    let fingerprint = Fingerprint::randomized(OsType::Macos, 5);
    let (browser, page, base) = open().await;
    let before = page.evaluate("navigator.userAgent").await.unwrap();

    page.apply_fingerprint(&fingerprint).await.unwrap();
    page.goto(format!("{base}/")).await.unwrap();
    let after = page.evaluate("navigator.userAgent").await.unwrap();
    browser.close().await.unwrap();

    assert_ne!(before, after);
    assert_eq!(after.as_str(), fingerprint.user_agent().as_str());
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn script_errors_are_collected_and_a_broken_image_is_not_one() {
    let (browser, page, base) = open().await;
    page.assert_no_js_errors()
        .await
        .expect("the fixture page is clean");

    page.goto(format!("{base}/errors")).await.unwrap();
    // The thrown error is raised from a timer, so give it a moment.
    let errors = loop {
        let errors = page.js_errors().await.unwrap();
        if errors.len() >= 2 {
            break errors;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let failure = page.assert_no_js_errors().await.unwrap_err();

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

    page.goto(format!("{base}/")).await.unwrap();
    assert!(
        page.js_errors().await.unwrap().is_empty(),
        "cleared by navigation"
    );
    browser.close().await.unwrap();
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn a_fingerprint_that_grants_permissions_is_accepted_by_chrome() {
    let fingerprint = Fingerprint::randomized(OsType::Windows, 1)
        .to_builder()
        .grant_permissions(true)
        .build()
        .unwrap();

    // At launch (every tab) ...
    let browser = Browser::launch(
        LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .fingerprint(&fingerprint)
            .build()
            .unwrap(),
    )
    .await
    .unwrap();
    let launched = browser.default_page().await;
    let second = browser.new_window().await;
    browser.close().await.unwrap();
    launched.expect("the default tab takes the identity and its permissions");
    second.expect("so does a second window");

    // ... and on a tab that is already open.
    let (browser, page, _) = open().await;
    let applied = page.apply_fingerprint(&fingerprint).await;
    browser.close().await.unwrap();
    applied.expect("Chrome knows every permission name the fingerprint grants");
}

#[tokio::test]
#[ignore = "needs Chrome"]
#[serial_test::serial(chrome)]
async fn every_tab_takes_input_not_only_the_frontmost() {
    let (browser, first, base) = open().await;
    let second = browser
        .new_page_at(format!("{base}/"))
        .await
        .unwrap()
        .with_timeout(Duration::from_secs(3));

    // Before every tab was told it has focus, a click on the tab that was not
    // frontmost waited for the 60 second command timeout.
    let started = std::time::Instant::now();
    for page in [&first, &second, &first, &second] {
        page.locator("#counter").click().await.unwrap();
    }
    let elapsed = started.elapsed();
    browser.close().await.unwrap();
    assert!(elapsed < Duration::from_secs(10), "took {elapsed:?}");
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
    .unwrap();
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
        .unwrap();
    assert_eq!(value, text);
    let events: Vec<String> = page.evaluate_as("window.events").await.unwrap();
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
    browser.close().await.unwrap();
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
        .unwrap();

    for round in 1..=2 {
        let response = page
            .execute(
                "Runtime.evaluate",
                json!({ "expression": seleniumbase_rs::evasion::uc::CLEAR_CDC_SCRIPT,
                        "returnByValue": true }),
            )
            .await
            .unwrap();
        assert!(
            response.get("exceptionDetails").is_none(),
            "round {round}: {response}"
        );
    }

    let left: bool = page
        .evaluate_as("'cdc_adoQpoasnfa76pfcZLmcfl_Array' in window")
        .await
        .unwrap();
    let kept: bool = page.evaluate_as("window.keep === 1").await.unwrap();
    browser.close().await.unwrap();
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
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("trace");

    let recorder = page.start_trace(&dir).await.unwrap();
    page.goto(format!("{base}/")).await.unwrap();
    page.evaluate(
        "console.log('hello from the page'); \
         console.error('</script><script>window.pwned = 1</script>'); 0",
    )
    .await
    .unwrap();
    page.locator("#counter").click().await.unwrap();
    page.locator("#pass").fill(SECRET).await.unwrap();
    let trace = recorder.stop().await.unwrap();

    // The page has its console back and no longer carries the trace script.
    let clean: bool = page
        .evaluate_as(
            "typeof window.__sbtrace === 'undefined' \
             && console.log.toString().includes('[native code]')",
        )
        .await
        .unwrap();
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
    let shot = std::fs::read(dir.join("screenshots/0002.jpg")).unwrap();
    assert_eq!(shot[..2], [0xff, 0xd8], "the screenshot is not a JPEG");

    let file: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("trace.json")).unwrap()).unwrap();
    let actions = file["actions"].as_array().unwrap();
    let names: Vec<_> = actions
        .iter()
        .map(|action| action["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["goto", "click", "fill"]);
    assert!(actions.iter().all(|action| action["ok"] == true));
    assert_eq!(actions[1]["selector"], "#counter");
    assert_eq!(actions[2]["detail"], "[text not recorded]");
    let console = file["console"].as_array().unwrap();
    assert!(console
        .iter()
        .any(|message| message["text"] == "hello from the page" && message["level"] == "log"));
    assert!(console.iter().any(|message| message["level"] == "error"
        && message["text"].as_str().unwrap().contains("window.pwned")));
    assert!(file["network"].as_array().unwrap().iter().any(|request| {
        request["status"] == 200 && request["url"].as_str().unwrap().starts_with(&base)
    }));
    // The snapshot after the click shows the counter at 1 and has no script.
    let snapshot = std::fs::read_to_string(dir.join("snapshots/0002.html")).unwrap();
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
        let text = std::fs::read_to_string(dir.join(name)).unwrap();
        assert!(!text.contains(SECRET), "the typed text is in {name}");
    }
    let html = std::fs::read_to_string(dir.join("index.html")).unwrap();
    assert_eq!(html.to_ascii_lowercase().matches("<script").count(), 2);

    // Open the viewer in the same Chrome.
    page.goto(format!("file://{}", trace.viewer.display()))
        .await
        .unwrap();
    let rows: i64 = page
        .evaluate_as("document.querySelectorAll('ol.actions li button').length")
        .await
        .unwrap();
    assert_eq!(rows, 3, "the viewer did not list the actions");
    let quiet: bool = page
        .evaluate_as("typeof window.pwned === 'undefined'")
        .await
        .unwrap();
    assert!(quiet, "text from the page ran as a script in the viewer");
    // The screenshot decodes.
    let mut decoded = false;
    for _ in 0..40 {
        decoded = page
            .evaluate_as(
                "(() => { const i = document.querySelector('img.shot'); \
                 return !!i && i.naturalWidth > 0; })()",
            )
            .await
            .unwrap();
        if decoded {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(decoded, "the screenshot did not draw");
    // The second action's details name its selector.
    page.locator("ol.actions li:nth-child(2) button")
        .click()
        .await
        .unwrap();
    page.locator("button.tab").nth(2).click().await.unwrap();
    let details = page.locator("dl.details").text().await.unwrap();
    assert!(details.contains("#counter"), "{details}");
    // The snapshot tab shows a frame with an empty sandbox.
    page.locator("button.tab").nth(1).click().await.unwrap();
    let sandbox: String = page
        .evaluate_as("document.querySelector('iframe.snapframe').getAttribute('sandbox')")
        .await
        .unwrap();
    assert_eq!(sandbox, "", "the snapshot frame is not sandboxed");
    browser.close().await.unwrap();
}
