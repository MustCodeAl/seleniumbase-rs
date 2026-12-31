//! Real-browser checks of the presentation and chart helpers
//! (`create_presentation`, `add_slide`, `save_presentation`, `create_*_chart`,
//! `add_data_point`, `display_chart`, `extract_chart`). The same helpers are
//! checked without a browser in `src/api/base_case_impls/base_case_impl_charts.rs`
//! and `base_case_impl_presentations.rs`.
//!
//! These tests are ignored by default. They need Chrome and the network, because
//! the saved pages load reveal.js and Chart.js from a CDN. Run them locally:
//!
//! ```bash
//! cargo test --test chrome presentation_chart_chrome -- --ignored --test-threads=1
//! ```
//!
//! The browser is headless, where nobody watches. So `begin_presentation` shows
//! nothing and returns `None` (checked below), and the presentation that is played
//! by itself is saved, opened and watched by the test instead of `begin_presentation`.
//!
//! Each test works in a folder of its own, because the helpers save into
//! `saved_presentations/` and `saved_charts/` of the working directory.
//!
//! Set `SB_WEBDRIVER_URL` to use a remote grid instead of the chromedriver that
//! `BaseCase` starts on port 9515.

use std::time::Duration;

use seleniumbase_rs::api::presentation::{PresentationTheme, Transition};
use seleniumbase_rs::{BaseCase, BrowserConfig};

/// Serializes browser sessions, and the changes of the working directory, so
/// parallel tests do not race.
static BROWSER_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn test_config() -> BrowserConfig {
    let mut config = BrowserConfig::default();
    if let Ok(url) = std::env::var("SB_WEBDRIVER_URL") {
        config.session.webdriver_url = Some(url);
        config.session.auto_start_driver = false;
    }
    config
}

/// A temporary working folder that moves the process back where it was when it drops.
/// The chrome binary runs every test file in one process, so a test that left the
/// process in a deleted folder broke every test after it.
struct WorkDir {
    dir: tempfile::TempDir,
    previous: std::path::PathBuf,
}

impl WorkDir {
    fn path(&self) -> &std::path::Path {
        self.dir.path()
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.previous);
    }
}

/// Moves the process into a new folder, so that the saved files do not land in
/// the crate. The caller keeps the folder alive for the whole test.
fn work_in_a_temporary_folder() -> WorkDir {
    let previous = std::env::current_dir().expect("a working directory");
    let dir = tempfile::tempdir().expect("a temporary folder");
    std::env::set_current_dir(dir.path()).expect("move into it");
    WorkDir { dir, previous }
}

/// Waits until `css` is visible, or `limit` has passed.
async fn becomes_visible(sb: &BaseCase, css: &str, limit: Duration) -> bool {
    tokio::time::timeout(limit, async {
        loop {
            if sb.is_element_visible(css).await.unwrap_or(false) {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .is_ok()
}

#[tokio::test]
#[ignore = "requires a local Chrome/chromedriver and the network"]
#[serial_test::serial(chrome)]
async fn a_displayed_chart_is_drawn_and_a_headless_browser_waits_one_second() {
    let _guard = BROWSER_LOCK.lock().await;
    let _dir = work_in_a_temporary_folder();
    let mut sb = BaseCase::new(test_config())
        .await
        .expect("connect to browser");

    sb.create_pie_chart()
        .title("Browsers")
        .unit("%")
        .await
        .expect("unit should succeed");
    sb.add_data_point("Chrome", 60.0)
        .await
        .expect("add data point should succeed");
    sb.add_data_point("Firefox", 25.5)
        .color("orange")
        .await
        .expect("color should succeed");
    let started = jiff::Timestamp::now();
    let path = tokio::time::timeout(Duration::from_secs(30), async { sb.display_chart().await })
        .await
        .expect("display_chart did not finish within 30 s")
        .expect("the chart is displayed");
    let waited = Duration::try_from(jiff::Timestamp::now().duration_since(started))
        .unwrap_or(Duration::ZERO);

    assert!(
        path.ends_with("saved_charts/my_chart.html"),
        "{}",
        path.display()
    );
    assert!(path.is_file());
    assert!(waited >= Duration::from_secs(1), "waited {waited:?}");
    assert!(becomes_visible(&sb, "canvas#sb-chart-default", Duration::from_secs(10)).await);
    let drawn = sb
        .execute_script(
            "return typeof Chart !== 'undefined' && !!Chart.getChart('sb-chart-default');",
        )
        .await
        .expect("execute script");
    assert_eq!(drawn, serde_json::json!(true), "Chart.js drew the canvas");
    sb.quit().await.expect("quit");
}

#[tokio::test]
#[ignore = "requires a local Chrome/chromedriver and the network"]
#[serial_test::serial(chrome)]
async fn two_named_charts_are_extracted_into_one_page_and_both_are_drawn() {
    let _guard = BROWSER_LOCK.lock().await;
    let dir = work_in_a_temporary_folder();
    let mut sb = BaseCase::new(test_config())
        .await
        .expect("connect to browser");

    sb.create_column_chart()
        .chart_name("sales")
        .title("Sales")
        .await
        .expect("read page title");
    sb.add_data_point("Q1", 100.0)
        .chart_name("sales")
        .await
        .expect("chart name should succeed");
    sb.create_line_chart()
        .chart_name("trend")
        .libs(false)
        .zero(true)
        .await
        .expect("zero should succeed");
    sb.add_data_point("Q1", 1.5)
        .chart_name("trend")
        .await
        .expect("chart name should succeed");
    let sales = sb
        .extract_chart()
        .chart_name("sales")
        .await
        .expect("chart name should succeed");
    let trend = sb
        .extract_chart()
        .chart_name("trend")
        .await
        .expect("chart name should succeed");

    // Chart.js once, from the first chart, then both charts.
    let page = dir.path().join("two.html");
    std::fs::write(&page, format!("<html><body>{sales}{trend}</body></html>"))
        .expect("write test file");
    sb.open_html_file(page.to_str().expect("convert to UTF-8 string"))
        .await
        .expect("open html file should succeed");
    assert!(becomes_visible(&sb, "canvas#sb-chart-sales", Duration::from_secs(10)).await);
    let both = sb
        .execute_script(
            "return !!Chart.getChart('sb-chart-sales') && !!Chart.getChart('sb-chart-trend');",
        )
        .await
        .expect("execute script");
    assert_eq!(both, serde_json::json!(true));
    sb.quit().await.expect("quit");
}

#[tokio::test]
#[ignore = "requires a local Chrome/chromedriver and the network"]
#[serial_test::serial(chrome)]
async fn a_presentation_with_an_interval_plays_by_itself_and_a_chart_on_a_slide_is_drawn() {
    let _guard = BROWSER_LOCK.lock().await;
    let _dir = work_in_a_temporary_folder();
    let mut sb = BaseCase::new(test_config())
        .await
        .expect("connect to browser");

    sb.create_pie_chart()
        .chart_name("slide")
        .title("On a slide")
        .await
        .expect("read page title");
    sb.add_data_point("A", 1.0)
        .chart_name("slide")
        .await
        .expect("chart name should succeed");
    let chart = sb
        .extract_chart()
        .chart_name("slide")
        .await
        .expect("chart name should succeed");
    sb.create_presentation()
        .theme(PresentationTheme::Night)
        .transition(Transition::Fade)
        .await
        .expect("transition should succeed");
    sb.add_slide(&format!("<h1 id=\"one\">One</h1>{chart}"))
        .notes("first")
        .await
        .expect("notes should succeed");
    sb.add_slide("<h1 id=\"two\">Two</h1>")
        .code("let x = 1 < 2;")
        .await
        .expect("generate code");
    let path = sb
        .save_presentation()
        .interval(Duration::from_millis(700))
        .await
        .expect("the presentation is saved");
    assert!(
        path.ends_with("saved_presentations/my_presentation.html"),
        "{}",
        path.display()
    );

    sb.open_html_file(path.to_str().expect("convert to UTF-8 string"))
        .await
        .expect("open html file should succeed");
    assert!(becomes_visible(&sb, "section.present #one", Duration::from_secs(15)).await);
    let drawn = sb
        .execute_script("return !!Chart.getChart('sb-chart-slide');")
        .await
        .expect("execute script");
    assert_eq!(
        drawn,
        serde_json::json!(true),
        "the chart on the first slide is drawn"
    );
    // The deck moves on to the second slide without any key being pressed.
    assert!(
        becomes_visible(&sb, "section.present #two", Duration::from_secs(20)).await,
        "the interval plays the deck by itself"
    );
    sb.quit().await.expect("quit");
}

#[tokio::test]
#[ignore = "requires a local Chrome/chromedriver"]
#[serial_test::serial(chrome)]
async fn begin_presentation_shows_nothing_in_a_headless_browser() {
    let _guard = BROWSER_LOCK.lock().await;
    let dir = work_in_a_temporary_folder();
    let mut sb = BaseCase::new(test_config())
        .await
        .expect("connect to browser");

    sb.add_slide("<h1>Hi</h1>")
        .await
        .expect("add slide should succeed");
    let shown = tokio::time::timeout(Duration::from_secs(5), async {
        sb.begin_presentation().await
    })
    .await
    .expect("begin_presentation did not wait")
    .expect("nothing to fail");
    assert_eq!(shown, None);
    assert!(
        !dir.path().join("saved_presentations").exists(),
        "no file was written either"
    );
    sb.quit().await.expect("quit");
}
