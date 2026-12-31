//! The Pure CDP behaviour the parity audit of `parity/api.toml` fixed, against a
//! real Chrome.
//!
//! These tests need a Chrome or Chromium on the machine, so they are ignored by
//! default. Run them one test binary at a time with:
//!
//! ```text
//! cargo test --test chrome sb_cdp_parity_chrome -- --ignored
//! ```

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions, Page, Permission};
use seleniumbase_rs::utils::selectors::{Selector, TextMatching};
use serde_json::json;

const FIXTURE: &str = r##"<!doctype html>
<html><head><title>Parity</title></head>
<body style="height:3000px">
<h1 id="title">Welcome back</h1>
<a href="#one">Sign in</a> <a href="#two">Sign in help</a>
<button id="go" type="button">Go on</button>
<span class="note">Plain   note
  text</span>
<input id="user" name="user">
<button id="hold" type="button"
  onmousedown="window.downAt=performance.now()"
  onmouseup="window.holdMs=performance.now()-window.downAt">hold</button>
<div id="lower" style="margin-top:1200px">lower</div>
<script>
  window.marker = 1;
  setTimeout(() => {
    const late = document.createElement('div');
    late.className = 'late'; late.textContent = 'arrived';
    document.body.insertBefore(late, document.getElementById('lower'));
  }, 600);
</script></body></html>"##;

/// Serves the fixture on a loopback port and remembers the `Accept-Language`
/// the browser sent with its last request.
fn serve() -> (String, Arc<Mutex<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let address = listener.local_addr().expect("bound address");
    let language = Arc::new(Mutex::new(String::new()));
    let seen = Arc::clone(&language);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buffer = [0_u8; 4096];
            let read = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            if let Some(line) = request
                .lines()
                .find(|line| line.to_ascii_lowercase().starts_with("accept-language:"))
            {
                *seen.lock().expect("acquire mutex lock") =
                    line["accept-language:".len()..].trim().to_owned();
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{FIXTURE}",
                FIXTURE.len()
            );
            if let Err(err) = stream.write_all(response.as_bytes()) {
                eprintln!("test server write failed: {err}");
            }
        }
    });
    (format!("http://{address}"), language)
}

async fn open() -> (Browser, Page, String, Arc<Mutex<String>>) {
    let (base, language) = serve();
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
    (
        browser,
        page.with_timeout(Duration::from_secs(3)),
        base,
        language,
    )
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn text_selectors_find_any_element_and_contains_works_as_css() {
    let (browser, page, ..) = open().await;

    assert_eq!(
        page.locator("button:contains(\"Go on\")")
            .count()
            .await
            .expect("count should succeed"),
        1
    );
    assert_eq!(
        page.locator("a:contains(\"Sign in\")")
            .count()
            .await
            .expect("count should succeed"),
        2
    );
    let links = Selector::containing_text("Sign in", Some("a"));
    assert_eq!(
        page.locator(links)
            .count()
            .await
            .expect("count should succeed"),
        2
    );
    let help = Selector::containing_text("Sign in help", Some("a"));
    assert_eq!(
        page.locator(help)
            .count()
            .await
            .expect("count should succeed"),
        1
    );

    // Without a tag only the innermost element that holds the text matches, so
    // <html> and <body> do not.
    let heading = page.locator(Selector::containing_text("Welcome", None));
    assert_eq!(heading.count().await.expect("count should succeed"), 1);
    assert_eq!(heading.info().await.expect("info should succeed").tag, "h1");

    // White space in the page and in the text counts as one space.
    let note = Selector::containing_text("Plain note text", Some("span"));
    assert_eq!(
        page.locator(note)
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
async fn evaluate_drops_the_return_of_the_last_line_like_python() {
    let (browser, page, ..) = open().await;

    assert_eq!(
        page.evaluate("return document.title")
            .await
            .expect("evaluate script on page"),
        "Parity"
    );
    assert_eq!(
        page.evaluate("const a = 2;\n  return a * 3;\n")
            .await
            .expect("evaluate script on page"),
        6
    );

    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn a_step_below_a_locator_finds_only_what_is_inside_it() {
    let (browser, page, ..) = open().await;
    // A container with a field and a button, the label of the field and another
    // button outside it, beside the two buttons of the page.
    page.evaluate(
        r#"document.body.insertAdjacentHTML('beforeend',
            '<label for="nick">Nick</label>' +
            '<div id="panel"><p>Panel</p><input id="nick">' +
            '<button id="inside" type="button">Save</button></div>' +
            '<button id="outside" type="button">Save</button>')"#,
    )
    .await
    .expect("evaluate script on page");
    let panel = page.locator("#panel");

    // The selectors that name a role, a text or a label start at the context node:
    // from the page that is the whole document, from the container only itself.
    let role = Selector::role("button", Some("Save"), TextMatching::Contains);
    assert_eq!(
        page.locator(role.clone())
            .count()
            .await
            .expect("count should succeed"),
        2
    );
    assert_eq!(
        panel
            .locator(role)
            .count()
            .await
            .expect("count should succeed"),
        1
    );
    for selector in [
        Selector::containing_text("Save", Some("button")),
        Selector::text("Save", TextMatching::Contains),
    ] {
        let name = selector.to_string();
        assert_eq!(
            page.locator(selector.clone())
                .count()
                .await
                .expect("count should succeed"),
            2,
            "{name}"
        );
        assert_eq!(
            panel
                .locator(selector)
                .count()
                .await
                .expect("count should succeed"),
            1,
            "{name}"
        );
    }
    // The label names its field from anywhere in the document.
    let nick = Selector::label("Nick", TextMatching::Contains);
    assert_eq!(
        panel
            .locator(nick)
            .count()
            .await
            .expect("count should succeed"),
        1
    );
    // Nothing in the <head> shows text: the <title> says "Parity".
    let title = Selector::text("Parity", TextMatching::Contains);
    assert_eq!(
        page.locator(title)
            .count()
            .await
            .expect("count should succeed"),
        0
    );
    let heading = Selector::text("Welcome", TextMatching::Contains);
    assert_eq!(
        page.locator(heading)
            .count()
            .await
            .expect("count should succeed"),
        1
    );

    // An XPath evaluated from the root of the document, whatever the container
    // is, a union with such a branch and a call of `id()` keep what is inside it.
    // `(.//p | //button)[1]` is the first button of the page, outside the container.
    for (xpath, expected) in [
        ("//button", 1),
        (".//p | //button", 2),
        ("(.//p | //button)[1]", 0),
        ("id('outside')", 0),
        ("id('inside')", 1),
        (".//p | .//button", 2),
    ] {
        let found = panel
            .locator(Selector::xpath(xpath))
            .count()
            .await
            .expect("count should succeed");
        assert_eq!(found, expected, "{xpath}");
    }
    // A path that starts at the context node may lead out of it.
    assert_eq!(
        panel.parent().count().await.expect("count should succeed"),
        1
    );

    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn goto_if_not_url_only_navigates_to_another_page() {
    let (browser, page, base, _) = open().await;
    // A reload would put the fixture's own value (1) back.
    page.evaluate("window.marker = 2")
        .await
        .expect("evaluate script on page");

    page.goto_if_not_url(format!("{base}/"))
        .await
        .expect("goto if not url should succeed");
    assert_eq!(
        page.evaluate("window.marker")
            .await
            .expect("evaluate script on page"),
        2,
        "the page was reloaded although it was already there"
    );

    page.goto_if_not_url(format!("{base}/elsewhere"))
        .await
        .expect("goto if not url should succeed");
    assert_eq!(
        page.evaluate("window.marker")
            .await
            .expect("evaluate script on page"),
        1,
        "the other address is a new page"
    );
    assert!(
        page.url()
            .await
            .expect("read page URL")
            .ends_with("/elsewhere")
    );

    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn the_active_element_is_named_and_found_again() {
    let (browser, page, ..) = open().await;

    page.locator("#user")
        .focus()
        .await
        .expect("focus should succeed");

    assert_eq!(
        page.active_element_css()
            .await
            .expect("active element css should succeed"),
        "input#user"
    );
    let active = page
        .active_element()
        .await
        .expect("active element should succeed");
    assert_eq!(
        active
            .attribute("name")
            .await
            .expect("attribute should succeed")
            .as_deref(),
        Some("user")
    );

    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn the_viewport_rect_ignores_how_far_the_page_is_scrolled() {
    let (browser, page, ..) = open().await;
    let button = page.locator("#go");
    let at_top = button
        .viewport_rect()
        .await
        .expect("viewport rect should succeed");

    page.evaluate("window.scrollTo(0, 400)")
        .await
        .expect("evaluate script on page");
    let scrolled = button
        .viewport_rect()
        .await
        .expect("viewport rect should succeed");
    let document = button
        .bounding_box()
        .await
        .expect("bounding box should succeed");

    assert!(
        (at_top.y - scrolled.y - 400.0).abs() < 1.0,
        "{at_top:?} -> {scrolled:?}"
    );
    assert!(
        (document.y - at_top.y).abs() < 1.0,
        "the document rect does not move with the scroll: {document:?}"
    );
    assert!((scrolled.width - at_top.width).abs() < 0.01);

    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn click_and_hold_keeps_the_button_down_for_the_time_asked() {
    let (browser, page, ..) = open().await;

    page.locator("#hold")
        .click_and_hold(Duration::from_millis(400))
        .await
        .expect("click and hold should succeed");

    let held = page
        .evaluate("window.holdMs")
        .await
        .expect("evaluate script on page");
    assert!(
        held.as_f64().expect("JSON value should be f64") >= 350.0,
        "the page saw the button held for {held} ms"
    );
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn all_waiting_waits_for_a_list_that_renders_after_the_page_loads() {
    let (browser, page, ..) = open().await;

    let found = page
        .locator(".late")
        .all_waiting()
        .await
        .expect("all waiting should succeed");

    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].text().await.expect("read HTTP response text"),
        "arrived"
    );
    let none = page
        .with_timeout(Duration::from_millis(300))
        .locator(".nothing")
        .all_waiting()
        .await
        .expect("operation should complete before timeout");
    assert!(none.is_empty());

    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn flash_with_outlines_the_element_in_the_colour_asked() {
    let (browser, page, ..) = open().await;

    page.locator("#title")
        .flash_with("#44CC88", Duration::from_secs(5))
        .await
        .expect("flash with should succeed");

    let outline = page
        .evaluate("document.getElementById('title').style.outline")
        .await
        .expect("evaluate script on page");
    assert!(
        outline
            .as_str()
            .expect("JSON value should be a string")
            .contains("rgb(68, 204, 136)"),
        "{outline}"
    );
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn chrome_grants_every_permission_python_grants_and_one_for_an_origin() {
    let (browser, page, base, _) = open().await;

    browser
        .grant_all_permissions()
        .await
        .expect("grant all permissions should succeed");
    browser
        .reset_permissions()
        .await
        .expect("reset permissions should succeed");
    browser
        .grant_permissions_for(&base, &[Permission::Geolocation])
        .await
        .expect("grant permissions for should succeed");

    let state = page
        .evaluate("navigator.permissions.query({ name: 'geolocation' }).then(s => s.state)")
        .await
        .expect("evaluate script on page");
    assert_eq!(state, "granted");
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn setting_the_locale_changes_the_language_the_page_and_the_server_see() {
    let (browser, page, base, language) = open().await;

    page.emulation()
        .locale("de-DE")
        .await
        .expect("locale should succeed");
    page.goto(format!("{base}/"))
        .await
        .expect("goto should succeed");

    assert_eq!(
        page.evaluate("navigator.language")
            .await
            .expect("evaluate script on page"),
        "de-DE"
    );
    assert_eq!(
        page.evaluate("new Intl.DateTimeFormat().resolvedOptions().locale")
            .await
            .expect("evaluate script on page"),
        "de-DE"
    );
    assert!(
        language
            .lock()
            .expect("acquire mutex lock")
            .starts_with("de-DE"),
        "Accept-Language was {:?}",
        language.lock().expect("acquire mutex lock")
    );
    // The client hints the page had are still there.
    let brands = page
        .evaluate("navigator.userAgentData ? navigator.userAgentData.brands.length : -1")
        .await
        .expect("evaluate script on page");
    assert!(
        brands.as_i64().expect("JSON value should be i64") > 0,
        "brands: {brands}"
    );
    assert_eq!(
        page.evaluate("navigator.userAgent.includes('Chrome')")
            .await
            .expect("evaluate script on page"),
        json!(true)
    );
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn a_browser_attached_by_name_reports_the_host_it_was_reached_on() {
    let (browser, _page, ..) = open().await;
    let port = browser.debugging_port();

    assert_eq!(browser.debugging_host(), "127.0.0.1");
    let attached = Browser::connect("localhost", port)
        .await
        .expect("connect to endpoint");

    assert_eq!(attached.debugging_host(), "localhost");
    assert_eq!(attached.http_url(), format!("http://localhost:{port}"));
    assert_eq!(attached.debugging_port(), port);
    let pages = tokio::time::timeout(Duration::from_secs(5), attached.list_pages())
        .await
        .expect("list_pages answered within 5 s")
        .expect("operation should complete before timeout");
    assert!(!pages.is_empty());

    attached.close().await.expect("close handle");
    browser.close().await.expect("close handle");
}

#[tokio::test]
#[ignore = "launches a real Chrome"]
#[serial_test::serial(chrome)]
async fn origin_locale_screen_and_the_active_element_click() {
    let (browser, page, base, _) = open().await;

    assert_eq!(page.origin().await.expect("origin should succeed"), base);
    assert!(
        !page
            .locale_code()
            .await
            .expect("locale code should succeed")
            .is_empty()
    );
    let screen = page
        .screen_rect()
        .await
        .expect("screen rect should succeed");
    assert!(screen.width > 0.0 && screen.height > 0.0, "{screen:?}");
    assert!(screen.avail_width <= screen.width, "{screen:?}");

    page.evaluate(
        "window.clicked = 0; \
         const go = document.getElementById('go'); \
         go.onclick = () => { window.clicked += 1; }; \
         go.focus();",
    )
    .await
    .expect("evaluate script on page");
    page.click_active_element()
        .await
        .expect("click active element should succeed");
    assert_eq!(
        page.evaluate("window.clicked")
            .await
            .expect("evaluate script on page"),
        1
    );

    browser.close().await.expect("close handle");
}
