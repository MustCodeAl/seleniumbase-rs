//! Run-wide settings (re-exported from `base::run_settings`) and `BaseCase` integration tests.

#[cfg(all(feature = "visual", feature = "webdriver"))]
pub(crate) use crate::base::run_settings::visual_match_folder;
#[cfg(feature = "webdriver")]
pub(crate) use crate::base::run_settings::{
    BaselineAction, HEADLESS_MESSAGE_CAP, apply_check_level, baseline_dir, check_level,
    check_page_structure,
};
pub use crate::base::run_settings::{
    DEFAULT_DEMO_PAUSE, DEFAULT_HIGHLIGHT_LOOPS, DEFAULT_MESSAGE_DURATION, DEFAULT_VERIFY_DELAY,
    MIN_TIMEOUT_MULTIPLIER, PauseKind, RunSettings, RunSettingsBuilder,
};

#[cfg(all(test, feature = "webdriver"))]
mod base_case_tests {
    use super::*;
    use crate::base::run_settings::tag_levels;
    use crate::error::{ErrorKind, SeleniumBaseError};
    use serde_json::{Value, json};
    use std::path::Path;
    use std::time::Duration;
    #[cfg(feature = "webdriver")]
    fn case(settings: RunSettings) -> crate::BaseCase {
        let mut case = crate::BaseCase::without_session(crate::BrowserConfig::default());
        case.set_run_settings(settings);
        case
    }

    #[cfg(feature = "webdriver")]
    #[tokio::test]
    async fn sleep_is_recorded_only_when_asked() {
        let quiet = case(RunSettings::default());
        quiet.sleep(std::time::Duration::ZERO).await;
        assert!(
            quiet
                .recorded_actions()
                .expect("recorded actions should succeed")
                .is_empty()
        );

        let recording = case(RunSettings::builder().record_sleep(true).build());
        recording.sleep(std::time::Duration::ZERO).await;
        let actions = recording
            .recorded_actions()
            .expect("recorded actions should succeed");
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].command.name(), "sleep");
        assert_eq!(actions[0].command.value().as_deref(), Some("0"));
    }

    #[cfg(feature = "webdriver")]
    #[tokio::test]
    async fn skipping_the_js_waits_returns_before_asking_the_page() {
        // Without a browser the page cannot be asked, so a wait that did ask
        // would run to its timeout and fail.
        tokio::time::timeout(
            Duration::from_secs(1),
            case(RunSettings::builder().skip_js_waits(true).build())
                .wait_for_ready_state_complete(),
        )
        .await
        .expect("returned without waiting")
        .expect("skipped");
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn a_case_keeps_the_settings_it_is_given() {
        let settings = RunSettings::builder().demo_mode(true).build();
        let case = case(settings.clone());
        assert_eq!(case.run_settings(), &settings);
    }

    /// A page with a `head`, which no level looks at, and two tags in `body`.
    const PAGE: &str = r#"<!doctype html><html><head><title>t</title><meta charset="utf-8"></head><body><div id="a" class="x y"><p data-k="v">Hi</p></div></body></html>"#;
    const URL: &str = "https://example.com/start";

    /// A folder holding the baseline of `PAGE`, saved by a first check.
    fn baseline() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a temporary folder");
        check(&dir, URL, PAGE, 3).expect("the first check saves the baseline");
        dir
    }

    fn check(
        dir: &tempfile::TempDir,
        url: &str,
        html: &str,
        level: u8,
    ) -> Result<(), SeleniumBaseError> {
        check_page_structure(
            dir.path(),
            url,
            html,
            b"png",
            BaselineAction::Compare,
            level,
        )
    }

    /// Whether the check at `level` fails with a difference.
    fn differs(html: &str, level: u8) -> bool {
        match check(&baseline(), URL, html, level).map_err(SeleniumBaseError::into_kind) {
            Ok(()) => false,
            Err(ErrorKind::AssertionFailed(_)) => true,
            Err(other) => panic!("not a difference: {other:?}"),
        }
    }

    #[test]
    fn the_three_levels_list_the_tags_below_body_in_document_order() {
        let levels = tag_levels(PAGE).expect("tag levels should succeed");

        assert_eq!(levels[0], [json!(["div"]), json!(["p"])]);
        assert_eq!(
            levels[1],
            [json!(["div", ["class", "id"]]), json!(["p", ["data-k"]])]
        );
        assert_eq!(
            levels[2],
            [
                json!(["div", [["class", ["x", "y"]], ["id", "a"]]]),
                json!(["p", [["data-k", "v"]]])
            ]
        );
    }

    #[test]
    fn the_first_check_saves_the_baseline_whatever_the_level() {
        for level in 0..=3 {
            let dir = tempfile::tempdir().expect("create temp directory");
            let nested = dir.path().join("test").join("home");

            check_page_structure(&nested, URL, PAGE, b"png", BaselineAction::Compare, level)
                .expect("check page structure should succeed");

            assert_eq!(
                std::fs::read(nested.join("baseline.png")).expect("read file bytes"),
                b"png"
            );
            assert_eq!(
                std::fs::read_to_string(nested.join("page_url.txt")).expect("read file to string"),
                URL
            );
            let levels = tag_levels(PAGE).expect("tag levels should succeed");
            for (index, saved) in levels.iter().enumerate() {
                let file = nested.join(format!("tags_level_{}.txt", index + 1));
                let text = std::fs::read_to_string(file).expect("read file to string");
                assert_eq!(
                    &serde_json::from_str::<Vec<Value>>(&text).expect("parse JSON string"),
                    saved
                );
            }
        }
    }

    #[test]
    fn a_repainted_page_with_the_same_structure_is_not_a_difference() {
        let dir = baseline();

        check_page_structure(
            dir.path(),
            URL,
            PAGE,
            b"another picture",
            BaselineAction::Compare,
            3,
        )
        .expect("check page structure should succeed");

        assert_eq!(
            std::fs::read(dir.path().join("baseline.png")).expect("read file bytes"),
            b"png"
        );
        assert_eq!(
            std::fs::read(dir.path().join("latest.png")).expect("read file bytes"),
            b"another picture"
        );
    }

    #[test]
    fn a_change_of_text_is_not_a_difference_at_any_level() {
        // Python's level 3 compares attribute values, not the text.
        let changed = PAGE.replace("Hi", "Goodbye");
        for level in 0..=3 {
            assert!(!differs(&changed, level), "level {level}");
        }
    }

    #[test]
    fn each_level_sees_what_it_compares_and_the_lower_ones_do_not() {
        let new_value = PAGE.replace("id=\"a\"", "id=\"b\"");
        let new_attribute = PAGE.replace("<p data-k", "<p title=\"t\" data-k");
        let new_tag = PAGE.replace("</p>", "</p><span></span>");

        assert!(!differs(&new_value, 1));
        assert!(!differs(&new_value, 2));
        assert!(differs(&new_value, 3));

        assert!(!differs(&new_attribute, 1));
        assert!(differs(&new_attribute, 2));
        assert!(differs(&new_attribute, 3));

        assert!(differs(&new_tag, 1));
        assert!(differs(&new_tag, 2));
        assert!(differs(&new_tag, 3));
    }

    #[test]
    fn the_message_names_the_level_and_the_first_element_that_differs() {
        let swapped = PAGE.replace("<p ", "<span ").replace("</p>", "</span>");

        let error = check(&baseline(), URL, &swapped, 1)
            .expect_err("check should fail")
            .to_string();

        assert!(error.contains("<Level 1>"), "{error}");
        assert!(error.contains("element 2"), "{error}");
        assert!(error.contains("span"), "{error}");
    }

    #[test]
    fn level_zero_reports_every_level_and_the_dry_run_then_lets_it_pass() {
        let changed = PAGE.replace("</p>", "</p><span></span>");

        let error = check(&baseline(), URL, &changed, 0).expect_err("check should fail");

        let text = error.to_string();
        for level in ["<Level 1>", "<Level 2>", "<Level 3>"] {
            assert!(text.contains(level), "{text}");
        }
        assert!(apply_check_level(Err(error), 0.0).is_ok());
    }

    #[test]
    fn the_domain_must_match_the_baseline() {
        let dir = baseline();

        check(&dir, "https://example.com/elsewhere?q=1", PAGE, 1).expect("same domain");
        for level in [0, 1, 3] {
            let error = check(&dir, "https://other.example/start", PAGE, level)
                .expect_err("check should fail")
                .to_string();
            assert!(
                error.contains("Page Domain Mismatch"),
                "level {level}: {error}"
            );
        }
    }

    #[test]
    fn a_reset_or_a_missing_file_sets_the_baseline_again() {
        let changed = PAGE.replace("</p>", "</p><span></span>");
        let dir = baseline();
        assert!(check(&dir, URL, &changed, 1).is_err());

        check_page_structure(dir.path(), URL, &changed, b"new", BaselineAction::Reset, 1)
            .expect("reset");
        check(&dir, URL, &changed, 3).expect("the changed page is the baseline now");
        assert_eq!(
            std::fs::read(dir.path().join("baseline.png")).expect("read file bytes"),
            b"new"
        );

        std::fs::remove_file(dir.path().join("tags_level_2.txt")).expect("remove file");
        check(&dir, URL, PAGE, 3).expect("an incomplete baseline is set again");
        assert!(dir.path().join("tags_level_2.txt").is_file());
        check(&dir, URL, PAGE, 3).expect("and then it is compared");
    }

    #[test]
    fn an_unreadable_baseline_is_an_error_even_at_level_zero() {
        let dir = baseline();
        std::fs::write(dir.path().join("tags_level_1.txt"), "not json").expect("write test file");

        let error = check(&dir, URL, PAGE, 0).expect_err("check should fail");

        assert!(
            !matches!(error.kind(), ErrorKind::AssertionFailed(_)),
            "{error:?}"
        );
        assert!(apply_check_level(Err(error), 0.0).is_err());
    }

    #[test]
    fn the_level_is_0_1_2_or_3() {
        for (level, expected) in [(0.0, 0), (1.0, 1), (2.0, 2), (3.0, 3)] {
            assert_eq!(
                check_level(level).expect("check level should succeed"),
                expected
            );
        }
        for level in [-1.0, 0.5, 4.0, f64::NAN, f64::INFINITY] {
            assert!(
                matches!(
                    check_level(level).map_err(SeleniumBaseError::into_kind),
                    Err(ErrorKind::InvalidConfig(_))
                ),
                "{level}"
            );
        }
    }

    #[test]
    fn the_baseline_folder_is_per_test_and_per_name() {
        // The test harness names each test's thread after the test.
        let expected =
            Path::new("visual_baseline").join("the_baseline_folder_is_per_test_and_per_name");

        assert_eq!(
            baseline_dir("home").expect("baseline dir should succeed"),
            expected.join("home")
        );
        assert_eq!(
            baseline_dir("").expect("baseline dir should succeed"),
            expected.join("default")
        );
        for name in ["../home", "a/b", ".."] {
            assert!(baseline_dir(name).is_err(), "{name}");
        }
    }

    #[cfg(feature = "visual")]
    #[test]
    fn the_pixel_baseline_folder_names_the_test_by_its_whole_path() {
        use crate::base::run_settings::visual_match_folder;
        // Two tests called `renders` in two modules, or in two test files,
        // must not compare against each other's screenshots.
        let expected = Path::new("visual_baseline").join(
            "seleniumbase_rs.api.run_settings.tests.\
             the_pixel_baseline_folder_names_the_test_by_its_whole_path",
        );

        assert_eq!(visual_match_folder(), expected);
    }
}
