// Tests of the clicks that depend on where or whether the element is (at an
// offset, only if visible), and of `get_locale_code`, against the scripted test
// WebDriver in `webdriver_support` (no browser needed). Included (for tests
// only) at the end of `base_case.rs` like the files beside it.

mod tests_conditional_click {
    use super::webdriver_support::{element, MockWebDriver, Reply};
    use super::*;
    use serde_json::json;
    use std::time::Instant;

    /// A page with one element, `#a`, that is displayed once `shown_after` has
    /// passed since the page was made.
    fn page(shown_after: Duration) -> MockWebDriver {
        let born = Instant::now();
        MockWebDriver::start(json!({}), move |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => Reply::Value(element("a")),
                ("GET", "/element/a/displayed") => {
                    Reply::Value(json!(born.elapsed() >= shown_after))
                }
                ("GET", "/element/a/enabled") => Reply::Value(json!(true)),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    #[tokio::test]
    async fn click_if_visible_looks_once_like_pythons_default() {
        let driver = page(Duration::from_millis(300));
        let mut sb = driver.base_case().await;
        sb.click_if_visible("#a").await.expect("click if visible should succeed");
        assert!(driver.requests("/element/a/click").is_empty());

        // Later, when it is displayed, the same call clicks.
        tokio::time::sleep(Duration::from_millis(350)).await;
        sb.click_if_visible("#a").await.expect("click if visible should succeed");
        assert_eq!(driver.requests("/element/a/click").len(), 1);
    }

    #[tokio::test]
    async fn click_if_visible_with_a_timeout_waits_for_the_element() {
        let driver = page(Duration::from_millis(150));
        let mut sb = driver.base_case().await;

        sb.click_if_visible_with_timeout("#a", Duration::from_secs(3))
            .await
            .expect("operation should complete before timeout");

        assert_eq!(driver.requests("/element/a/click").len(), 1);
    }

    #[tokio::test]
    async fn click_if_visible_with_a_timeout_gives_up_without_an_error() {
        let driver = page(Duration::from_secs(3600));
        let mut sb = driver.base_case().await;

        let started = Instant::now();
        sb.click_if_visible_with_timeout("#a", Duration::from_millis(120))
            .await
            .expect("operation should complete before timeout");

        assert!(started.elapsed() >= Duration::from_millis(120));
        assert!(driver.requests("/element/a/click").is_empty());
    }

    #[tokio::test]
    async fn the_locale_is_what_the_browser_reports_and_nothing_made_up() {
        // A browser with no locale at all answers `undefined`, which is `null`.
        let driver = MockWebDriver::start(json!({}), |_| Reply::Value(Value::Null));
        let sb = driver.base_case().await;
        assert_eq!(sb.locale_code().await.expect("locale code should succeed"), "");
        let script = driver.requests("/execute/sync").last().expect("slice should be non-empty").body["script"]
            .as_str()
            .expect("JSON value should be a string")
            .to_owned();
        assert!(
            script.contains("navigator.languages[0]") && !script.contains("en-US"),
            "{script}"
        );

        let driver = MockWebDriver::start(json!({}), |_| Reply::Value(json!("de-DE")));
        let sb = driver.base_case().await;
        assert_eq!(sb.locale_code().await.expect("locale code should succeed"), "de-DE");
    }
}

mod tests_messenger_theme {
    use super::webdriver_support::{MockWebDriver, Reply};
    use super::*;
    use crate::sb_cdp::{MessengerLocation, MessengerSettings, MessengerTheme};
    use serde_json::json;

    /// A page whose scripts all succeed, whether Messenger is loaded or not,
    /// and that says whether it has Messenger when asked to apply a theme.
    fn page(has_messenger: bool) -> MockWebDriver {
        MockWebDriver::start(json!({}), move |request| match request.path.as_str() {
            "/execute/async" => Reply::Value(json!(true)),
            "/execute/sync" => Reply::Value(json!(has_messenger)),
            _ => Reply::Value(Value::Null),
        })
    }

    fn last_script(driver: &MockWebDriver) -> String {
        driver.requests("/execute/sync").last().expect("slice should be non-empty").body["script"]
            .as_str()
            .expect("JSON value should be a string")
            .to_owned()
    }

    #[tokio::test]
    async fn the_theme_the_location_and_the_limit_reach_messenger() {
        let driver = page(true);
        let sb = driver.base_case().await;

        sb.set_messenger_theme(MessengerSettings {
            theme: MessengerTheme::Ice,
            location: MessengerLocation::TopLeft,
            max_messages: 3,
        })
        .await
        .expect("set messenger theme should succeed");

        let script = last_script(&driver);
        assert!(script.starts_with("return "), "{script}");
        assert!(script.contains("\"theme\":\"ice\""), "{script}");
        assert!(script.contains("messenger-on-top"), "{script}");
        assert!(script.contains("messenger-on-left"), "{script}");
        assert!(script.contains("\"maxMessages\":3"), "{script}");
        // Messenger is loaded first, by one script that waits for every file.
        assert!(
            driver
                .requests("/execute/sync")
                .iter()
                .any(|request| request.body["script"]
                    .as_str()
                    .is_some_and(|script| script.contains("(async () =>"))),
            "no script loaded Messenger"
        );
    }

    #[tokio::test]
    async fn a_theme_or_a_location_alone_keeps_pythons_defaults_for_the_rest() {
        let driver = page(true);
        let sb = driver.base_case().await;

        sb.set_messenger_theme(MessengerTheme::Air).await.expect("set messenger theme should succeed");
        let script = last_script(&driver);
        assert!(script.contains("\"theme\":\"air\""), "{script}");
        assert!(script.contains("messenger-on-bottom"), "{script}");
        assert!(script.contains("\"maxMessages\":8"), "{script}");

        sb.set_messenger_theme(MessengerLocation::TopCenter)
            .await
            .expect("set messenger theme should succeed");
        let script = last_script(&driver);
        assert!(script.contains("\"theme\":\"future\""), "{script}");
        assert!(script.contains("messenger-on-top"), "{script}");
    }

    #[tokio::test]
    async fn a_page_that_still_lacks_messenger_is_an_error() {
        let driver = page(false);
        let sb = driver.base_case().await;
        let error = sb
            .set_messenger_theme(MessengerSettings::default())
            .await
            .expect_err("set messenger theme should fail");
        assert!(matches!(error.kind(), ErrorKind::InvalidConfig(_)), "{error:?}");
    }

    #[tokio::test]
    async fn the_colour_setter_is_what_set_messenger_theme_used_to_be() {
        let driver = page(true);
        let sb = driver.base_case().await;

        sb.set_messenger_color("#336699").await.expect("set messenger color should succeed");
        assert!(
            last_script(&driver).contains(".messenger-message { background: #336699 !important; }"),
            "{}",
            last_script(&driver)
        );
        assert!(matches!(sb.set_messenger_color("red; } body { display: none").await.map_err(SeleniumBaseError::into_kind), Err(ErrorKind::InvalidConfig(_)) ));
    }
}

mod tests_offset_clicks {
    use super::webdriver_support::{element, MockWebDriver, Reply};
    use super::*;
    use serde_json::json;

    /// A page with one element, `#a`, `width` pixels wide and 40 high.
    fn page(width: f64) -> MockWebDriver {
        MockWebDriver::start(json!({}), move |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => Reply::Value(element("a")),
                ("GET", "/element/a/displayed" | "/element/a/enabled") => {
                    Reply::Value(json!(true))
                }
                ("GET", "/element/a/rect") => Reply::Value(
                    json!({ "x": 0.0, "y": 0.0, "width": width, "height": 40.0 }),
                ),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    /// Each pointer action of `kind` in the actions sent, anywhere in them.
    fn pointer_actions(driver: &MockWebDriver, kind: &str) -> Vec<Value> {
        fn collect(value: &Value, kind: &str, found: &mut Vec<Value>) {
            match value {
                Value::Object(map) => {
                    if map.get("type").and_then(Value::as_str) == Some(kind) {
                        found.push(value.clone());
                    }
                    map.values().for_each(|inner| collect(inner, kind, found));
                }
                Value::Array(items) => items.iter().for_each(|inner| collect(inner, kind, found)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for request in driver.requests("/actions") {
            collect(&request.body, kind, &mut found);
        }
        found
    }

    /// Where the pointer was moved to, relative to the element.
    fn moved_to(driver: &MockWebDriver) -> Vec<(i64, i64)> {
        pointer_actions(driver, "pointerMove")
            .iter()
            .map(|action| {
                (
                    action["x"].as_f64().expect("JSON value should be f64") as i64,
                    action["y"].as_f64().expect("JSON value should be f64") as i64,
                )
            })
            .collect()
    }

    #[test]
    fn an_offset_from_the_top_left_corner_becomes_one_from_the_centre() {
        // 100 x 40: the top-left corner is (-50, -20) from the centre.
        assert_eq!(offset_from_center((0, 0), (100.0, 40.0), false), (-50, -20));
        assert_eq!(offset_from_center((10, 5), (100.0, 40.0), false), (-40, -15));
        // The driver truncates, so half a pixel goes toward zero, as Python's does.
        assert_eq!(offset_from_center((10, 5), (101.0, 41.0), false), (-40, -15));
        assert_eq!(offset_from_center((0, 0), (101.0, 41.0), false), (-50, -20));
        // From the centre, nothing changes.
        assert_eq!(offset_from_center((10, -5), (100.0, 40.0), true), (10, -5));
    }

    #[tokio::test]
    async fn a_click_counts_from_the_top_left_corner_unless_it_says_centre() {
        let driver = page(100.0);
        let mut sb = driver.base_case().await;

        sb.click_with_offset("#a", 10, 5).await.expect("click with offset should succeed");
        sb.click_with_offset("#a", 10, 5).center(true).await.expect("center should succeed");

        assert_eq!(moved_to(&driver), [(-40, -15), (10, 5)]);
        assert_eq!(pointer_actions(&driver, "pointerDown").len(), 2);
    }

    #[tokio::test]
    async fn a_double_click_counts_the_same_way_and_presses_twice() {
        let driver = page(100.0);
        let mut sb = driver.base_case().await;

        sb.double_click_with_offset("#a", 10, 5)
            .await
            .expect("double click with offset should succeed");

        assert_eq!(moved_to(&driver), [(-40, -15)]);
        assert!(pointer_actions(&driver, "pointerDown").len() >= 2);
    }

    #[tokio::test]
    async fn the_recording_says_where_the_offset_counts_from() {
        let driver = page(100.0);
        let mut sb = driver.base_case().await;
        sb.click_with_offset("#a", 10, -5).await.expect("click with offset should succeed");
        sb.double_click_with_offset("#a", 1, 2).center(true).await.expect("center should succeed");

        let recorded = sb.recorded_actions().expect("recorded actions should succeed");
        let offsets: Vec<_> = recorded
            .iter()
            .filter(|action| action.command.name().ends_with("click_with_offset"))
            .map(|action| (action.command.name().to_owned(), action.command.value()))
            .collect();
        assert_eq!(
            offsets,
            [
                ("click_with_offset".to_owned(), Some("10, -5".to_owned())),
                ("double_click_with_offset".to_owned(), Some("1, 2, center".to_owned())),
            ]
        );
        // ... and the generated program passes it on.
        let mut recorder = ActionRecorder::default();
        for action in &recorded {
            recorder.record(action.command.clone());
        }
        let script = recorder.to_rust_script();
        assert!(
            script.contains("sb.click_with_offset(\"#a\", 10, -5).await?;"),
            "{script}"
        );
        assert!(
            script.contains("sb.double_click_with_offset(\"#a\", 1, 2).center(true).await?;"),
            "{script}"
        );
    }
}
