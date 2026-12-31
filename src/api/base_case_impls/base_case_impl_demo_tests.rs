// Tests of the pauses demo mode and slow mode make after an action, and of how
// long a posted message stays. They run against the scripted test WebDriver in
// `webdriver_support` (no browser needed). Included (for tests only) at the end
// of `base_case.rs` like the files beside it.

mod tests_demo_pauses {
    use super::webdriver_support::{element, MockWebDriver, Reply};
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// A pause short enough for a test: a full pause is 34 ms, a short one
    /// 10 ms.
    const PAUSE: Duration = Duration::from_millis(34);

    const BEFORE: &str = "http://example.test/before";
    const AFTER: &str = "http://example.test/after";

    /// A page with one element, `#a`. A click on it, and keys sent to it, take
    /// the browser to another URL when `navigates` is set.
    fn page(navigates: bool) -> MockWebDriver {
        let moved = Arc::new(AtomicBool::new(false));
        MockWebDriver::start(json!({}), move |request| {
            let script = request.body["script"].as_str().unwrap_or_default();
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => Reply::Value(element("a")),
                ("POST", "/elements") => Reply::Value(json!([element("a")])),
                ("GET", "/element/a/displayed" | "/element/a/enabled") => {
                    Reply::Value(json!(true))
                }
                ("POST", "/element/a/click" | "/element/a/value") => {
                    moved.store(navigates, Ordering::SeqCst);
                    Reply::Value(Value::Null)
                }
                ("GET", "/url") => Reply::Value(json!(if moved.load(Ordering::SeqCst) {
                    AFTER
                } else {
                    BEFORE
                })),
                ("GET" | "POST", "/window/rect") => {
                    Reply::Value(json!({ "x": 0, "y": 0, "width": 800, "height": 600 }))
                }
                ("POST", "/execute/sync") if script.contains("readyState") => {
                    Reply::Value(json!("complete"))
                }
                // The answer a script that looks for an element gives.
                ("POST", "/execute/sync") => Reply::Value(json!(true)),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    fn url_reads(driver: &MockWebDriver) -> usize {
        driver
            .requests("/url")
            .iter()
            .filter(|request| request.method == "GET")
            .count()
    }

    async fn demo_case(driver: &MockWebDriver) -> BaseCase {
        let mut sb = driver.base_case().await;
        sb.set_run_settings(
            RunSettings::builder().demo_mode(true).demo_sleep(PAUSE).build(),
        );
        sb
    }

    async fn slow_case(driver: &MockWebDriver) -> BaseCase {
        let mut sb = driver.base_case().await;
        sb.set_run_settings(
            RunSettings::builder().slow_mode(true).demo_sleep(PAUSE).build(),
        );
        sb
    }

    #[tokio::test]
    async fn opening_a_page_pauses_in_full_without_reading_the_url() {
        let driver = page(false);
        let mut sb = demo_case(&driver).await;
        sb.open("https://example.test/").await.expect("open file or resource");
        assert_eq!(sb.demo_pauses(), [PauseKind::Full]);
        assert_eq!(url_reads(&driver), 0);
    }

    #[tokio::test]
    async fn a_click_that_stays_on_the_page_pauses_short_in_demo_mode() {
        let driver = page(false);
        let mut sb = demo_case(&driver).await;
        sb.click("#a").await.expect("click element");
        assert_eq!(sb.demo_pauses(), [PauseKind::Short]);
        // One read before the click and one after.
        assert_eq!(url_reads(&driver), 2);
    }

    #[tokio::test]
    async fn a_click_that_changes_the_url_pauses_in_full() {
        let driver = page(true);
        let mut sb = demo_case(&driver).await;
        sb.click("#a").await.expect("click element");
        assert_eq!(sb.demo_pauses(), [PauseKind::Full]);
    }

    #[tokio::test]
    async fn slow_mode_pauses_in_full_and_never_reads_the_url() {
        for navigates in [false, true] {
            let driver = page(navigates);
            let mut sb = slow_case(&driver).await;
            sb.click("#a").await.expect("click element");
            assert_eq!(sb.demo_pauses(), [PauseKind::Full], "navigates: {navigates}");
            assert_eq!(url_reads(&driver), 0, "slow mode does not need the URL");
        }
    }

    #[tokio::test]
    async fn neither_mode_pauses_or_reads_the_url() {
        let driver = page(true);
        let mut sb = driver.base_case().await;
        sb.open("https://example.test/").await.expect("open file or resource");
        sb.click("#a").await.expect("click element");
        sb.type_text("#a", "x").await.expect("type text should succeed");
        sb.go_back().await.expect("go back should succeed");
        assert!(sb.demo_pauses().is_empty());
        assert_eq!(url_reads(&driver), 0);
    }

    #[tokio::test]
    async fn typing_follows_the_same_rule_as_a_click() {
        for (navigates, expected) in [(false, PauseKind::Short), (true, PauseKind::Full)] {
            for action in 0..3 {
                let driver = page(navigates);
                let mut sb = demo_case(&driver).await;
                match action {
                    0 => sb.type_text("#a", "x").await,
                    1 => sb.update_text("#a", "x").await,
                    _ => sb.add_text("#a", "x").await,
                }
                .expect("expected value to be present");
                assert_eq!(
                    sb.demo_pauses(),
                    [expected],
                    "action {action}, navigates: {navigates}"
                );
            }
        }
    }

    #[tokio::test]
    async fn pressing_keys_pauses_in_full_only_for_a_typed_enter() {
        let driver = page(false);
        let sb = demo_case(&driver).await;
        sb.press_keys("#a", "abc").await.expect("press keys should succeed");
        sb.press_keys("#a", "abc\n").await.expect("press keys should succeed");
        assert_eq!(sb.demo_pauses(), [PauseKind::Short, PauseKind::Full]);
    }

    #[tokio::test]
    async fn the_other_clicks_follow_the_url_rule() {
        let driver = page(false);
        let mut sb = demo_case(&driver).await;
        sb.double_click("#a").await.expect("double click should succeed");
        sb.context_click("#a").await.expect("context click should succeed");
        sb.click_active_element().await.expect("click active element should succeed");
        sb.click_link("Home").await.expect("click link should succeed");
        sb.click_partial_link_text("Ho").await.expect("click partial link text should succeed");
        assert_eq!(sb.demo_pauses(), [PauseKind::Short; 5]);
    }

    #[tokio::test]
    async fn the_actions_that_always_pause_in_full_do() {
        let driver = page(false);
        let mut sb = demo_case(&driver).await;
        sb.go_back().await.expect("go back should succeed");
        sb.go_forward().await.expect("go forward should succeed");
        sb.js_click("#a").await.expect("js click should succeed");
        sb.jquery_click("#a").await.expect("jquery click should succeed");
        sb.jquery_click_all("#a").await.expect("jquery click all should succeed");
        sb.set_value("#a", "v").await.expect("set value should succeed");
        sb.set_text("#a", "t").await.expect("set text should succeed");
        sb.focus("#a").await.expect("focus should succeed");
        sb.jquery_update_text("#a", "t").await.expect("jquery update text should succeed");
        sb.submit("#a").await.expect("submit request");
        assert_eq!(sb.demo_pauses(), [PauseKind::Full; 10]);
    }

    #[tokio::test]
    async fn resizing_the_window_pauses_short_in_demo_mode_and_in_full_in_slow_mode() {
        let driver = page(false);
        let demo = demo_case(&driver).await;
        demo.set_window_size(500, 400).await.expect("set window size should succeed");
        demo.maximize_window().await.expect("maximize window should succeed");
        demo.minimize_window().await.expect("minimize window should succeed");
        demo.set_window_rect(1, 2, 300, 200).await.expect("set window rect should succeed");
        demo.set_window_position(3, 4).await.expect("set window position should succeed");
        assert_eq!(demo.demo_pauses(), [PauseKind::Short; 5]);

        // Python's slow mode pauses for the whole time whatever the action.
        let slow = slow_case(&driver).await;
        slow.set_window_size(500, 400).await.expect("set window size should succeed");
        assert_eq!(slow.demo_pauses(), [PauseKind::Short]);
        assert_eq!(slow.run_settings().pause_for(PauseKind::Short), PAUSE);
    }

    #[tokio::test]
    async fn a_drag_outlines_both_the_source_and_the_target_in_demo_mode() {
        // Python highlights the drag selector and the drop selector.
        let driver = page(false);
        let mut sb = demo_case(&driver).await;
        sb.drag_and_drop("#src", "#dst").await.expect("drag and drop should succeed");
        let scripts: Vec<String> = driver
            .requests("/execute/sync")
            .iter()
            .filter_map(|request| request.body["script"].as_str().map(str::to_owned))
            .filter(|script| script.contains("rgba(255, 0, 0, 1)"))
            .collect();
        // One animation for each of the two elements; the scripts take the
        // element as an argument, so the selectors are not in them.
        assert_eq!(scripts.len(), 2, "{scripts:?}");
    }

    #[tokio::test]
    async fn the_pause_lasts_what_the_run_settings_say() {
        let driver = page(false);
        let mut sb = driver.base_case().await;
        sb.set_run_settings(
            RunSettings::builder().demo_mode(true).demo_sleep(Duration::from_millis(340)).build(),
        );
        let started = std::time::Instant::now();
        sb.click("#a").await.expect("click element");
        // A click that stays on the page pauses for 1/3.4 of 340 ms.
        assert!(
            started.elapsed() >= Duration::from_millis(100),
            "{:?}",
            started.elapsed()
        );
        let started = std::time::Instant::now();
        sb.open("https://example.test/").await.expect("open file or resource");
        assert!(
            started.elapsed() >= Duration::from_millis(340),
            "{:?}",
            started.elapsed()
        );
    }
}

mod tests_messages {
    use super::webdriver_support::{MockWebDriver, Reply};
    use super::*;
    use serde_json::json;

    fn headed() -> BrowserConfig {
        BrowserConfig::builder().headless(false).build().expect("a valid config")
    }

    fn last_script(driver: &MockWebDriver) -> String {
        driver.requests("/execute/sync").last().expect("slice should be non-empty").body["script"]
            .as_str()
            .expect("JSON value should be a string")
            .to_owned()
    }

    #[test]
    fn a_message_stays_for_the_run_settings_duration() {
        let sb = BaseCase::without_session(headed());
        assert_eq!(sb.message_time(None), Duration::from_millis(2550));
        assert_eq!(
            sb.message_time(Some(Duration::from_secs(5))),
            Duration::from_secs(5)
        );

        let sb = BaseCase::without_session(headed().into_builder().run_settings(RunSettings::builder().message_duration(Duration::from_millis(1500)).build(),).build().expect("a valid config"));
        assert_eq!(sb.message_time(None), Duration::from_millis(1500));
    }

    #[test]
    fn a_message_in_a_headless_browser_stays_at_most_three_quarters_of_a_second() {
        let sb = BaseCase::without_session(headed().into_builder().headless(true).build().expect("a valid config"));
        assert_eq!(sb.message_time(None), Duration::from_millis(750));
        assert_eq!(
            sb.message_time(Some(Duration::from_secs(5))),
            Duration::from_millis(750)
        );
        // A shorter time is kept.
        assert_eq!(
            sb.message_time(Some(Duration::from_millis(100))),
            Duration::from_millis(100)
        );
    }

    #[test]
    fn nobody_watches_a_headless_browser_or_one_on_a_virtual_display() {
        let sb = BaseCase::without_session(headed().into_builder().headless(true).build().expect("a valid config"));
        assert!(sb.nobody_watches());

        let sb = BaseCase::without_session(headed().into_builder().xvfb(true).build().expect("a valid config"));
        assert!(sb.nobody_watches());

        // Headed, with no virtual display, somebody watches.
        let sb = BaseCase::without_session(headed());
        assert!(!sb.nobody_watches());
        let sb = BaseCase::without_session(headed().into_builder().xvfb(true).xvfb(false).build().expect("a valid config"));
        assert!(!sb.nobody_watches());
    }

    #[test]
    fn a_message_on_a_virtual_display_stays_at_most_three_quarters_of_a_second() {
        let sb = BaseCase::without_session(headed().into_builder().xvfb(true).build().expect("a valid config"));
        assert_eq!(sb.message_time(None), Duration::from_millis(750));
        assert_eq!(
            sb.message_time(Some(Duration::from_secs(5))),
            Duration::from_millis(750)
        );
        assert_eq!(
            sb.message_time(Some(Duration::from_millis(100))),
            Duration::from_millis(100)
        );
    }


    /// A case on a scripted test where Messenger takes every message at once: each
    /// script answers true.
    async fn messenger_case(config: BrowserConfig) -> (MockWebDriver, BaseCase) {
        let driver = MockWebDriver::start(json!({}), |request| match request.path.as_str() {
            "/execute/sync" => Reply::Value(json!(true)),
            _ => Reply::Value(Value::Null),
        });
        let mut config = config.into_builder().webdriver_url(driver.url().to_owned()).build().expect("a valid config");
        config.session.auto_start_driver = false;
        let sb = BaseCase::new(config).await.expect("construct instance");
        (driver, sb)
    }

    /// The scripts that touched Messenger, oldest first.
    fn messenger_scripts(driver: &MockWebDriver) -> Vec<String> {
        driver
            .requests("/execute/sync")
            .iter()
            .filter_map(|request| request.body["script"].as_str().map(str::to_owned))
            .filter(|script| script.contains("Messenger"))
            .collect()
    }

    #[tokio::test]
    async fn post_message_posts_with_messenger_for_the_duration_and_waits_for_it() {
        let (driver, sb) = messenger_case(headed().into_builder().run_settings(RunSettings::builder().message_duration(Duration::from_millis(120)).build(),).build().expect("a valid config"))
        .await;

        let started = std::time::Instant::now();
        sb.post_message("Hello").await.expect("post message should succeed");
        // The duration and 0.15 s more, as Python's `pause=True` waits.
        assert!(
            started.elapsed() >= Duration::from_millis(270),
            "{:?}",
            started.elapsed()
        );
        let script = last_script(&driver);
        assert!(script.contains("window.Messenger().post("), "{script}");
        assert!(script.contains("message: \"Hello\","), "{script}");
        assert!(script.contains("type: \"info\","), "{script}");
        assert!(script.contains("hideAfter: 0.12,"), "{script}");
    }

    #[tokio::test]
    async fn the_keywords_reach_the_message_and_the_wait() {
        let (driver, sb) = messenger_case(headed()).await;

        let started = std::time::Instant::now();
        sb.post_message("x")
            .style(MessageStyle::Error)
            .duration(Duration::from_millis(40))
            .await
            .expect("duration should succeed");
        assert!(
            started.elapsed() >= Duration::from_millis(190),
            "{:?}",
            started.elapsed()
        );
        let script = last_script(&driver);
        assert!(script.contains("type: \"error\","), "{script}");
        assert!(script.contains("hideAfter: 0.04,"), "{script}");
    }

    #[tokio::test]
    async fn without_a_pause_the_call_returns_at_once() {
        let (_driver, sb) = messenger_case(headed().into_builder().run_settings(RunSettings::builder().message_duration(Duration::from_secs(30)).build(),).build().expect("a valid config"))
        .await;
        let started = std::time::Instant::now();
        sb.post_message("x").pause(false).await.expect("pause should succeed");
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    }

    #[tokio::test]
    async fn a_message_where_nobody_watches_is_cut_to_three_quarters_of_a_second() {
        let (driver, sb) = messenger_case(headed().into_builder().headless(true).build().expect("a valid config")).await;
        sb.post_message("x")
            .duration(Duration::from_secs(5))
            .pause(false)
            .await
            .expect("pause should succeed");
        assert!(last_script(&driver).contains("hideAfter: 0.75,"));

        // A shorter time is kept.
        sb.post_message("x")
            .duration(Duration::from_millis(100))
            .pause(false)
            .await
            .expect("pause should succeed");
        assert!(last_script(&driver).contains("hideAfter: 0.1,"));
    }

    #[tokio::test]
    async fn the_success_and_error_messages_fix_the_style() {
        let (driver, sb) = messenger_case(headed()).await;
        let quick = Duration::from_millis(1);

        sb.post_success_message("ok")
            .duration(quick)
            .pause(false)
            .await
            .expect("pause should succeed");
        assert!(last_script(&driver).contains("type: \"success\","));

        sb.post_error_message("bad")
            .duration(quick)
            .pause(false)
            .await
            .expect("pause should succeed");
        assert!(last_script(&driver).contains("type: \"error\","));

        sb.post_success_message("odd")
            .style(MessageStyle::Info)
            .duration(quick)
            .pause(false)
            .await
            .expect("pause should succeed");
        assert!(last_script(&driver).contains("type: \"info\","));
    }

    #[tokio::test]
    async fn the_message_is_html_as_in_python() {
        let (driver, sb) = messenger_case(headed()).await;
        sb.post_message("<b>Saved</b> & \"more\"")
            .pause(false)
            .await
            .expect("pause should succeed");
        let script = last_script(&driver);
        assert!(
            script.contains(r#"message: "<b>Saved</b> & \"more\"","#),
            "{script}"
        );
    }

    /// A page that has no Messenger until a script that loads it has run.
    fn page_that_loads_messenger_on_request() -> MockWebDriver {
        let loaded = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        MockWebDriver::start(json!({}), move |request| {
            if request.path != "/execute/sync" {
                return Reply::Value(Value::Null);
            }
            let script = request.body["script"].as_str().unwrap_or_default();
            if script.contains("(async () =>") {
                loaded.store(true, std::sync::atomic::Ordering::SeqCst);
                return Reply::Value(json!(true));
            }
            if script.contains("hideOnNavigate") {
                return Reply::Value(json!(loaded.load(std::sync::atomic::Ordering::SeqCst)));
            }
            Reply::Value(json!(true))
        })
    }

    async fn case_on(driver: &MockWebDriver, config: BrowserConfig) -> BaseCase {
        let mut config = config.into_builder().webdriver_url(driver.url().to_owned()).build().expect("a valid config");
        config.session.auto_start_driver = false;
        BaseCase::new(config).await.expect("construct instance")
    }

    #[tokio::test]
    async fn a_page_without_messenger_gets_it_loaded_themed_and_the_message_posted_again() {
        let driver = page_that_loads_messenger_on_request();
        let sb = case_on(&driver, headed()).await;

        sb.post_message("Hello").pause(false).await.expect("pause should succeed");

        let scripts = messenger_scripts(&driver);
        assert_eq!(scripts.len(), 4, "{scripts:?}");
        assert!(scripts[0].contains("hideOnNavigate"), "first it posts: {}", scripts[0]);
        assert!(
            scripts[1].contains("(async () =>") && scripts[1].contains("messenger-theme-air.min.css"),
            "then it loads Messenger and its themes: {}",
            scripts[1]
        );
        assert!(
            scripts[2].contains("\"theme\":\"future\"")
                && scripts[2].contains("messenger-on-bottom messenger-on-right"),
            "then it themes it as Python does: {}",
            scripts[2]
        );
        assert!(scripts[3].contains("hideOnNavigate"), "and posts again: {}", scripts[3]);
    }

    #[tokio::test]
    async fn a_mobile_emulator_gets_messenger_at_the_top_centre() {
        let driver = page_that_loads_messenger_on_request();
        let sb = case_on(&driver, headed().into_builder().mobile(true).build().expect("a valid config")).await;

        sb.post_message("Hello").pause(false).await.expect("pause should succeed");

        let scripts = messenger_scripts(&driver);
        assert_eq!(scripts.len(), 4, "{scripts:?}");
        assert!(
            scripts[2].contains("\"extraClasses\":\"messenger-fixed messenger-on-top\""),
            "{}",
            scripts[2]
        );
    }

    #[tokio::test]
    async fn a_page_that_cannot_load_messenger_still_pauses_and_the_call_succeeds() {
        // Every script fails, as on a page whose policy blocks the files.
        let driver = MockWebDriver::start(json!({}), |request| match request.path.as_str() {
            "/execute/sync" => Reply::Error(500, "javascript error"),
            _ => Reply::Value(Value::Null),
        });
        let sb = case_on(
            &driver,
            headed().into_builder().run_settings(RunSettings::builder().message_duration(Duration::from_millis(120)).build(),).build().expect("a valid config"),
        )
        .await;

        let started = std::time::Instant::now();
        sb.post_message("Hello").await.expect("post message should succeed");
        assert!(
            started.elapsed() >= Duration::from_millis(270),
            "{:?}",
            started.elapsed()
        );
        // It tried to post, then to load Messenger, and went no further.
        let scripts = messenger_scripts(&driver);
        assert_eq!(scripts.len(), 2, "{scripts:?}");
    }

}
