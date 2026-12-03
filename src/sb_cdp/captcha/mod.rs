//! Passing CAPTCHA widgets that ask for a click or a drag.
//!
//! `Page::solve_captcha` finds a widget in the page, its open shadow roots and
//! the frames it may read, waits for it to stand still, presses it along a human
//! pointer path and reads the page for a result (see [`SolveOptions`] and
//! [`Evidence`]). The steps are in the `engine` module and run against any
//! `Surface`, which is how `BaseCase::solve_captcha` shares them; the scripts
//! the steps send to the page are in the `script` module.
//!
//! A call is one or more rounds of those steps ([`SolveOptions::rounds`]), with a
//! cooldown between them, and a challenge page that shows no widget (an
//! interstitial) is waited out before the first. The proxy and the fingerprint
//! cannot be changed from a `Page`, so the options that name when to change them
//! ([`SolveOptions::rotate_proxy_after`], [`SolveOptions::rotate_fingerprint_after`])
//! are only carried for the layer that can.

use serde_json::Value;

use super::page::Page;
use crate::error::SeleniumBaseError;

mod engine;
mod script;

mod types;

pub(crate) use engine::{Surface, solve};
#[cfg(any(feature = "gui", test))]
pub(crate) use script::locate as locate_script;
pub use types::{Captcha, Evidence, SolveOptions, Solved};
impl Page {
    /// Attempts the first supported CAPTCHA widget found on the page, and
    /// checks that it cleared.
    ///
    /// The widget is looked for in the page, in its open shadow roots and in
    /// the frames it may read, by the names the vendors give their frames and
    /// containers; a form checkbox that is not part of a challenge is never
    /// touched. A page that carries the signs of a challenge but has not drawn
    /// the widget yet is waited for. The widget is pressed once it stands
    /// still, with trusted pointer events that travel along a curved path from
    /// where the pointer was, rest on the box and hold the button for a moment;
    /// checkbox widgets are pressed at the left edge where they draw their box
    /// and the `DataDome` slider is dragged.
    ///
    /// A challenge page that shows no widget at all (an interstitial, such as
    /// "Just a moment...") is waited out first, until it navigates away or
    /// replaces itself (see [`SolveOptions::interstitial_timeout`]); what is left
    /// of the page is then looked at for a widget.
    ///
    /// The result is then looked for, because the widgets live in frames whose
    /// insides cannot be read: the response field of the widget holds a token,
    /// the clearance cookie arrived, or the page was replaced by one with no
    /// widget. If the page can show a result (it has a response field) and it
    /// does not within the time allowed, the widget is pressed again after a
    /// growing wait, up to three presses. See [`SolveOptions`] to change any of
    /// this, and [`solve_captcha_with`](Self::solve_captcha_with) for what was
    /// seen.
    ///
    /// A round that spends its presses without a result can be followed by more
    /// rounds, after a cooldown (see [`SolveOptions::rounds`]).
    ///
    /// Returns the widget that was attempted, or `None` if the page shows no
    /// supported widget.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Captcha`](crate::ErrorKind::Captcha) if the widget was pressed the
    /// allowed number of times and the page never showed it cleared, and
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects the input.
    pub async fn solve_captcha(&self) -> Result<Option<Captcha>, SeleniumBaseError> {
        Ok(self
            .solve_captcha_with(&SolveOptions::default())
            .await?
            .map(|solved| solved.captcha))
    }

    /// Like [`solve_captcha`](Self::solve_captcha), with the settings of
    /// `options`, and says what was done and what showed it worked.
    ///
    /// # Errors
    ///
    /// See [`solve_captcha`](Self::solve_captcha).
    pub async fn solve_captcha_with(
        &self,
        options: &SolveOptions,
    ) -> Result<Option<Solved>, SeleniumBaseError> {
        solve(self, options).await
    }
}

impl Surface for Page {
    async fn eval(&self, script: &str) -> Result<Value, SeleniumBaseError> {
        self.evaluate(script).await
    }

    async fn cookie_names(&self) -> Result<Vec<String>, SeleniumBaseError> {
        Ok(super::state::Cookies::new(self.core().clone())
            .all()
            .await?
            .into_iter()
            .map(|cookie| cookie.name)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;

    use super::super::types::{Point, Rect};
    use crate::sb_cdp::captcha::*;

    const AREA: Rect = Rect {
        x: 100.0,
        y: 200.0,
        width: 300.0,
        height: 65.0,
    };

    #[test]
    fn checkboxes_are_pressed_near_the_left_edge_at_mid_height() {
        let plan = Captcha::Turnstile.plan(AREA);
        assert_eq!(plan.press, Point { x: 128.0, y: 232.5 });
        assert_eq!(plan.release, None);
    }

    #[test]
    fn a_narrow_widget_is_pressed_no_further_than_its_middle() {
        let narrow = Rect {
            width: 20.0,
            ..AREA
        };
        assert_eq!(Captcha::Recaptcha.plan(narrow).press.x, 110.0);
    }

    #[test]
    fn the_slider_is_dragged_across_its_width() {
        let plan = Captcha::DataDome.plan(AREA);
        let release = plan.release.expect("a slider is dragged");
        assert_eq!(plan.press.x, 130.0);
        assert_eq!(release.x, 370.0);
        assert_eq!(plan.press.y, release.y);
    }

    #[test]
    fn every_widget_has_a_distinct_name_and_its_own_frame_selectors() {
        let names: std::collections::HashSet<_> =
            Captcha::ALL.iter().map(ToString::to_string).collect();
        assert_eq!(names.len(), Captcha::ALL.len());

        let mut selectors = std::collections::HashSet::new();
        for kind in Captcha::ALL {
            assert!(!kind.tiers().is_empty(), "{kind} has no selector");
            for tier in kind.tiers() {
                assert!(!tier.is_empty(), "{kind} has an empty tier");
                for selector in *tier {
                    assert!(selectors.insert(*selector), "{selector} is used twice");
                }
            }
        }
    }

    #[test]
    fn a_widget_is_named_by_its_position_in_all() {
        for (position, kind) in Captcha::ALL.iter().enumerate() {
            assert_eq!(kind.index(), position, "{kind}");
        }
    }

    #[test]
    fn only_the_vendors_that_set_a_clearance_cookie_name_one() {
        assert_eq!(Captcha::Turnstile.clearance_cookie(), Some("cf_clearance"));
        assert_eq!(Captcha::DataDome.clearance_cookie(), Some("datadome"));
        assert_eq!(Captcha::Recaptcha.clearance_cookie(), None);
    }

    #[test]
    fn a_located_widget_is_read_back_with_its_kind_and_box() {
        let found = json!({ "kind": 2, "x": 1.0, "y": 2.0, "width": 3.0, "height": 4.0 });
        let (kind, area) = Captcha::parse_located(&found).expect("a well-formed answer");
        assert_eq!(kind, Captcha::Hcaptcha);
        assert_eq!(
            area,
            Rect {
                x: 1.0,
                y: 2.0,
                width: 3.0,
                height: 4.0
            }
        );
    }

    #[test]
    fn no_widget_and_nonsense_answers_read_as_none() {
        assert!(Captcha::parse_located(&json!(null)).is_none());
        assert!(
            Captcha::parse_located(&json!({ "kind": 99, "x": 0, "y": 0, "width": 1, "height": 1 }))
                .is_none()
        );
        assert!(Captcha::parse_located(&json!({ "kind": 0 })).is_none());
    }

    #[test]
    fn the_defaults_wait_a_little_and_press_at_most_three_times() {
        let options = SolveOptions::default();
        assert_eq!(options, SolveOptions::new());
        assert_eq!(options.attempts_allowed(), 3);
        assert!(options.locate_timeout_value() > Duration::ZERO);
        assert!(
            options.backoff_value() > Duration::ZERO,
            "a zero wait is a busy loop"
        );
        assert!(options.marker_value().is_none());
    }

    #[test]
    fn the_defaults_make_one_round_and_never_rotate() {
        let options = SolveOptions::default();
        assert_eq!(options.rounds_allowed(), 1);
        assert_eq!(options.cooldown_between_rounds(), Duration::ZERO);
        assert!(!options.proxy_rotation_due(u32::MAX));
        assert!(!options.fingerprint_rotation_due(u32::MAX));
        assert!(options.clearance_cookie_value().is_none());
    }

    #[test]
    fn the_time_allowed_for_a_result_is_read_back_as_it_was_set() {
        assert_eq!(
            SolveOptions::default().verify_timeout_allowed(),
            Duration::from_secs(5)
        );
        let options = SolveOptions::new().verify_timeout(Duration::from_secs(30));
        assert_eq!(options.verify_timeout_allowed(), Duration::from_secs(30));
        let none = SolveOptions::new().verify_timeout(Duration::ZERO);
        assert_eq!(none.verify_timeout_allowed(), Duration::ZERO);
    }

    #[test]
    fn rounds_and_a_cooldown_are_set_and_zero_rounds_count_as_one() {
        let options = SolveOptions::new()
            .rounds(0)
            .cooldown(Duration::from_secs(30));
        assert_eq!(options.rounds_allowed(), 1);
        assert_eq!(options.cooldown_between_rounds(), Duration::from_secs(30));
        assert_eq!(SolveOptions::new().rounds(4).rounds_allowed(), 4);
    }

    #[test]
    fn a_rotation_is_due_once_its_round_count_is_reached() {
        let options = SolveOptions::new()
            .rotate_proxy_after(2)
            .rotate_fingerprint_after(3);
        assert!(!options.proxy_rotation_due(0));
        assert!(!options.proxy_rotation_due(1));
        assert!(options.proxy_rotation_due(2));
        assert!(options.proxy_rotation_due(9));
        assert!(!options.fingerprint_rotation_due(2));
        assert!(options.fingerprint_rotation_due(3));

        let at_once = SolveOptions::new().rotate_proxy_after(0);
        assert!(!at_once.proxy_rotation_due(0), "no failed round yet");
        assert!(at_once.proxy_rotation_due(1), "zero counts as one");
    }

    #[test]
    fn an_interstitial_is_waited_out_longer_than_a_widget_on_its_way() {
        let options = SolveOptions::default();
        assert!(options.interstitial_timeout_value() > options.locate_timeout_value());
        let none = SolveOptions::new().interstitial_timeout(Duration::ZERO);
        assert_eq!(none.interstitial_timeout_value(), Duration::ZERO);
        assert_ne!(none, options);
    }

    #[test]

    fn a_clearance_cookie_is_kept_by_name() {
        let options = SolveOptions::new().clearance_cookie("site_ok");
        assert_eq!(options.clearance_cookie_value(), Some("site_ok"));
        assert_ne!(options, SolveOptions::new());
    }

    #[test]

    fn the_locate_script_asks_the_page_for_the_first_widget_and_scrolls_to_it() {
        let script = locate_script();
        assert!(script.contains("return find(true, -1);"), "{script}");
    }

    #[test]

    fn the_settings_chain_and_zero_attempts_count_as_one() {
        let options = SolveOptions::new()
            .attempts(0)
            .locate_timeout(Duration::ZERO)
            .verify_timeout(Duration::from_secs(1))
            .settle(Duration::from_millis(10))
            .backoff(Duration::from_millis(5))
            .success_marker("window.done");
        assert_eq!(options.attempts_allowed(), 1);
        assert_eq!(options.locate_timeout_value(), Duration::ZERO);
        assert_eq!(options.marker_value(), Some("window.done"));
    }

    #[test]
    fn every_kind_of_evidence_has_its_own_words() {
        let all = [
            Evidence::Token,
            Evidence::Marker,
            Evidence::Cookie,
            Evidence::Navigated,
            Evidence::WidgetState,
            Evidence::WidgetGone,
        ];
        let words: std::collections::HashSet<_> = all.iter().map(ToString::to_string).collect();
        assert_eq!(words.len(), all.len());
    }
}
