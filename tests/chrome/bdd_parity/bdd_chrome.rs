//! Gherkin scenarios on a real headless Chrome, pure CDP. `#[ignore]`d: run them
//! with `cargo test --features "testing bdd" --test chrome bdd_chrome -- --ignored`, one
//! binary at a time. `tests/bdd_scenarios.rs` runs the same machinery on a mock.
#![cfg(feature = "bdd")]

use rstest::fixture;
use rstest_bdd_macros::{given, scenario, then};
use seleniumbase_rs::Settings;
use seleniumbase_rs::testing::bdd::SbCdpCase;

#[fixture]
async fn page() -> SbCdpCase {
    let settings = Settings {
        browser: seleniumbase_rs::browser::options::BrowserSettings {
            headless: true,
            ..Default::default()
        },
        ..Settings::default()
    };
    SbCdpCase::launch_with(settings)
        .await
        .expect("a headless Chrome starts")
}

#[given("I open a page titled {title:string}")]
async fn open_a_page(page: &SbCdpCase, title: String) -> seleniumbase_rs::Result<()> {
    page.page()
        .goto(&format!(
            "data:text/html,<title>{title}</title><h1>{title}</h1>"
        ))
        .await
}

#[then("the title is {title:string}")]
async fn the_title_is(page: &SbCdpCase, title: String) -> seleniumbase_rs::Result<()> {
    assert_eq!(page.page().title().await?, title);
    Ok(())
}

#[scenario(
    path = "tests/features/bdd_chrome.feature",
    name = "The title of a page"
)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "starts a real Chrome"]
#[serial_test::serial(chrome)]
async fn the_title_of_a_page(#[future(awt)] page: SbCdpCase) {
    assert_eq!(
        page.page().title().await.expect("read page title"),
        "Hello BDD"
    );
}

#[scenario(path = "tests/features/bdd_chrome.feature", name = "The wrong title")]
#[tokio::test]
#[should_panic(expected = "Step failed")]
#[ignore = "starts a real Chrome"]
#[serial_test::serial(chrome)]
async fn the_wrong_title(#[future(awt)] page: SbCdpCase) {
    let _ = page;
}

#[test]
#[ignore = "starts a real Chrome"]
#[serial_test::serial(chrome)]
fn a_failed_scenario_leaves_the_three_files_of_its_page() {
    let id = format!(
        "chrome.{}",
        std::thread::current()
            .name()
            .unwrap_or("?")
            .replace("::", ".")
    );
    let folder = std::path::Path::new("latest_logs").join(&id);
    if let Err(err) = std::fs::remove_dir_all(&folder)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("cleanup remove_dir_all failed: {err}");
    }

    // The test runs a scenario that panics and checks the evidence folder.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test checks the evidence a panicking scenario leaves"
    )]
    let failed = std::panic::catch_unwind(the_wrong_title);

    assert!(failed.is_err(), "the scenario fails");
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .expect("the evidence folder")
        .map(|entry| {
            entry
                .expect("entry should succeed")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["basic_test_info.txt", "page_source.html", "screenshot.png"]
    );
    let png = std::fs::read(folder.join("screenshot.png")).expect("read file bytes");
    assert!(png.starts_with(b"\x89PNG"), "a real screenshot");
    let source =
        std::fs::read_to_string(folder.join("page_source.html")).expect("read file to string");
    assert!(source.contains("<h1>Hello BDD</h1>"), "{source}");
    if let Err(err) = std::fs::remove_dir_all(&folder)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("cleanup remove_dir_all failed: {err}");
    }
}
