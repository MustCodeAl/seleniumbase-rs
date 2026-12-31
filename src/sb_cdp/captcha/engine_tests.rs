use crate::error::ErrorKind;
use std::sync::Mutex;

use serde_json::json;

use crate::sb_cdp::captcha::engine::*;
use crate::sb_cdp::human::Behavior;

/// One thing the solver did to the scripted tab.
#[derive(Debug, Clone, PartialEq)]
enum Event {
    Move { at: Point, held: bool },
    Down(Point),
    Up(Point),
}

/// What the solver asked the page.
#[derive(Debug)]
enum Ask {
    Probe,
    Check,
    Epoch,
    Viewport,
    Marker,
}

type Answer = Box<dyn FnMut(&Ask, &[Event]) -> Value + Send>;

/// A tab that answers from a closure and records the pointer.
struct Scripted {
    answer: Mutex<Answer>,
    events: Mutex<Vec<Event>>,
    cookies: Mutex<Vec<String>>,
}

impl Scripted {
    fn new(answer: impl FnMut(&Ask, &[Event]) -> Value + Send + 'static) -> Self {
        Self {
            answer: Mutex::new(Box::new(answer)),
            events: Mutex::default(),
            cookies: Mutex::default(),
        }
    }

    fn events(&self) -> Vec<Event> {
        self.events.lock().expect("acquire mutex lock").clone()
    }

    fn presses(&self) -> usize {
        self.events()
            .iter()
            .filter(|event| matches!(event, Event::Down(_)))
            .count()
    }

    fn push(&self, event: Event) {
        self.events.lock().expect("acquire mutex lock").push(event);
    }
}

#[expect(
    clippy::unused_async_trait_impl,
    reason = "the scripted tab answers at once; the trait is what the solver awaits"
)]
impl PointerSink for Scripted {
    async fn pointer_move(&self, at: Point, held: bool) -> Result<(), SeleniumBaseError> {
        self.push(Event::Move { at, held });
        Ok(())
    }

    async fn pointer_down(&self, at: Point) -> Result<(), SeleniumBaseError> {
        self.push(Event::Down(at));
        Ok(())
    }

    async fn pointer_up(&self, at: Point) -> Result<(), SeleniumBaseError> {
        self.push(Event::Up(at));
        Ok(())
    }
}

#[expect(
    clippy::unused_async_trait_impl,
    reason = "the scripted tab answers at once; the trait is what the solver awaits"
)]
impl Surface for Scripted {
    async fn eval(&self, script: &str) -> Result<Value, SeleniumBaseError> {
        let ask = if script.contains("pending: pending() }") {
            Ask::Probe
        } else if script.contains("const k = DATA.kinds") {
            Ask::Check
        } else if script.contains("__sbCaptcha = Math.random") {
            Ask::Epoch
        } else if script.contains("window.innerWidth") {
            Ask::Viewport
        } else {
            Ask::Marker
        };
        let events = self.events();
        let answer = (self.answer.lock().expect("acquire mutex lock"))(&ask, &events);
        match answer.get("__error").and_then(Value::as_str) {
            Some(message) => Err(SeleniumBaseError::cdp_driver(message.to_owned())),
            None => Ok(answer),
        }
    }

    async fn cookie_names(&self) -> Result<Vec<String>, SeleniumBaseError> {
        Ok(self.cookies.lock().expect("acquire mutex lock").clone())
    }
}

/// How many times the widget has been pressed according to `events`.
fn presses_in(events: &[Event]) -> usize {
    events
        .iter()
        .filter(|event| matches!(event, Event::Down(_)))
        .count()
}

/// Short waits and a fast, seeded pointer, so a scenario runs in a blink
/// of paused time.
fn quick() -> SolveOptions {
    SolveOptions::new()
        .settle(Duration::from_millis(30))
        .verify_timeout(Duration::from_millis(400))
        .backoff(Duration::from_millis(20))
        .locate_timeout(Duration::from_millis(500))
        .behavior(
            Behavior::builder()
                .pointer_speed(5.0)
                .overshoot(0.0)
                .seed(11)
                .build()
                .expect("build instance"),
        )
}

/// A Turnstile box of 300x65 at (100, 200), in view.
fn widget() -> Value {
    json!({ "kind": 0, "x": 100.0, "y": 200.0, "width": 300.0, "height": 65.0,
            "inView": true })
}

fn probe_of(widget: impl Into<Value>, pending: bool) -> Value {
    json!({ "widget": widget.into(), "pending": pending })
}

/// A challenge page with no widget: it runs its checks and will go.
fn interstitial() -> Value {
    json!({ "widget": null, "interstitial": true, "pending": true })
}

/// What a page that is being replaced answers: the reading fails.
fn navigating() -> Value {
    json!({ "__error": "Execution context was destroyed" })
}

fn reading(filled: bool, widget: bool, fields: u32) -> Value {
    json!({ "fields": fields, "filled": filled, "success": false, "widget": widget,
            "pending": false, "epoch": "doc-1" })
}

/// The answer for everything but the probe and the check.
fn plain(ask: &Ask) -> Option<Value> {
    match ask {
        Ask::Epoch => Some(json!("doc-1")),
        Ask::Viewport => Some(json!([1000.0, 800.0])),
        Ask::Marker => Some(json!(false)),
        Ask::Probe | Ask::Check => None,
    }
}

#[tokio::test(start_paused = true)]
async fn a_page_with_no_widget_and_no_challenge_is_left_alone() {
    let tab = Scripted::new(|ask, _| plain(ask).unwrap_or_else(|| probe_of(Value::Null, false)));
    let result = solve(&tab, &quick()).await.expect("solve should succeed");
    assert_eq!(result, None);
    assert!(tab.events().is_empty(), "nothing is pressed or moved");
}

#[tokio::test(start_paused = true)]
async fn a_challenge_that_is_on_its_way_is_waited_for() {
    let mut probes = 0;
    let tab = Scripted::new(move |ask, events| match ask {
        Ask::Probe => {
            probes += 1;
            // Pending for the first few readings, then the widget is drawn.
            if probes < 4 {
                probe_of(Value::Null, true)
            } else {
                probe_of(widget(), true)
            }
        }
        Ask::Check => reading(!events.is_empty() && events.len() > 3, true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    let solved = solve(&tab, &quick())
        .await
        .expect("solve should succeed")
        .expect("a widget");
    assert_eq!(solved.captcha, Captcha::Turnstile);
    assert_eq!(solved.evidence, Some(Evidence::Token));
    assert_eq!(solved.attempts, 1);
}

#[tokio::test(start_paused = true)]
async fn a_challenge_that_never_draws_is_given_up_after_the_locate_timeout() {
    let tab = Scripted::new(|ask, _| plain(ask).unwrap_or_else(|| probe_of(Value::Null, true)));
    let result = solve(&tab, &quick()).await.expect("solve should succeed");
    assert_eq!(result, None);
}

#[tokio::test(start_paused = true)]
async fn a_challenge_page_with_no_widget_is_waited_out_beyond_the_locate_timeout() {
    let mut probes = 0;
    let tab = Scripted::new(move |ask, _| match ask {
        Ask::Probe => {
            probes += 1;
            // Thirty readings, over four seconds, far past the locate timeout of half one.
            if probes <= 30 {
                interstitial()
            } else {
                probe_of(Value::Null, false)
            }
        }
        other => plain(other).expect("plain should succeed"),
    });
    let started = Instant::now();
    let result = solve(&tab, &quick()).await.expect("solve should succeed");
    assert_eq!(result, None, "what is left of the page shows no widget");
    assert!(
        started.elapsed() >= Duration::from_secs(4),
        "waited {:?}",
        started.elapsed()
    );
    assert!(tab.events().is_empty(), "nothing is pressed");
}

#[tokio::test(start_paused = true)]
async fn an_interstitial_that_replaces_itself_with_a_widget_page_is_read_through_the_error() {
    let mut probes = 0;
    let tab = Scripted::new(move |ask, events| match ask {
        Ask::Probe => {
            probes += 1;
            match probes {
                1..=3 => interstitial(),
                // The page is replaced: a reading made at that moment fails.
                4 => navigating(),
                _ => probe_of(widget(), false),
            }
        }
        Ask::Check => reading(presses_in(events) >= 1, true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    let solved = solve(&tab, &quick())
        .await
        .expect("solve should succeed")
        .expect("a widget");
    assert_eq!(solved.captcha, Captcha::Turnstile);
    assert_eq!(solved.evidence, Some(Evidence::Token));
}

#[tokio::test(start_paused = true)]
async fn an_interstitial_that_replaces_itself_with_the_real_page_is_not_an_error() {
    let mut probes = 0;
    let tab = Scripted::new(move |ask, _| match ask {
        Ask::Probe => {
            probes += 1;
            match probes {
                1..=3 => interstitial(),
                4..=5 => navigating(),
                _ => probe_of(Value::Null, false),
            }
        }
        other => plain(other).expect("plain should succeed"),
    });
    let result = solve(&tab, &quick()).await.expect("solve should succeed");
    assert_eq!(result, None, "the real page shows no widget");
}

#[tokio::test(start_paused = true)]
async fn an_interstitial_that_never_ends_is_an_error_after_the_interstitial_timeout() {
    let tab = Scripted::new(|ask, _| plain(ask).unwrap_or_else(interstitial));
    let options = quick().interstitial_timeout(Duration::from_secs(3));
    let started = Instant::now();
    // Not `Ok(None)`, which would tell the caller that the page shows no captcha while the
    // browser is still on the challenge page.
    let error = solve(&tab, &options).await.expect_err("solve should fail");
    assert!(
        matches!(error.kind(), ErrorKind::WaitTimeout(_)),
        "{error:?}"
    );
    assert!(
        started.elapsed() >= Duration::from_secs(3) && started.elapsed() < Duration::from_secs(10),
        "waited {:?}",
        started.elapsed()
    );
}

#[tokio::test(start_paused = true)]
async fn a_zero_interstitial_timeout_gives_a_challenge_page_only_the_locate_timeout() {
    // The challenge page is marked as one whose widget is on its way, so it still gets the
    // locate timeout that any such page gets, and no more.
    let tab = Scripted::new(|ask, _| plain(ask).unwrap_or_else(interstitial));
    let options = quick().interstitial_timeout(Duration::ZERO);
    let started = Instant::now();
    let error = solve(&tab, &options).await.expect_err("solve should fail");
    assert!(
        matches!(error.kind(), ErrorKind::WaitTimeout(_)),
        "{error:?}"
    );
    assert!(
        started.elapsed() >= Duration::from_millis(500)
            && started.elapsed() < Duration::from_secs(1),
        "waited {:?}",
        started.elapsed()
    );
}

#[tokio::test(start_paused = true)]
async fn a_widget_on_its_way_after_the_interstitial_gets_the_locate_timeout_again() {
    let mut probes = 0;
    let tab = Scripted::new(move |ask, events| match ask {
        Ask::Probe => {
            probes += 1;
            match probes {
                // Over three seconds of interstitial, then a widget element with no size
                // yet for a third of the locate timeout, then the widget.
                1..=20 => interstitial(),
                21..=23 => probe_of(Value::Null, true),
                _ => probe_of(widget(), false),
            }
        }
        Ask::Check => reading(presses_in(events) >= 1, true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    let solved = solve(&tab, &quick())
        .await
        .expect("solve should succeed")
        .expect("a widget");
    assert_eq!(solved.evidence, Some(Evidence::Token));
}

#[tokio::test(start_paused = true)]
async fn a_failing_reading_of_a_page_that_is_no_interstitial_is_an_error_at_once() {
    let tab = Scripted::new(|ask, _| plain(ask).unwrap_or_else(navigating));
    let started = Instant::now();
    let error = solve(&tab, &quick()).await.expect_err("solve should fail");
    assert!(matches!(error.kind(), ErrorKind::CdpDriver(_)), "{error:?}");
    assert!(started.elapsed() < Duration::from_millis(100));
}

#[tokio::test(start_paused = true)]
async fn a_page_that_keeps_failing_after_an_interstitial_is_an_error_at_the_timeout() {
    let mut probes = 0;
    let tab = Scripted::new(move |ask, _| match ask {
        Ask::Probe => {
            probes += 1;
            if probes <= 2 {
                interstitial()
            } else {
                navigating()
            }
        }
        other => plain(other).expect("plain should succeed"),
    });
    let options = quick().interstitial_timeout(Duration::from_secs(3));
    let started = Instant::now();
    let error = solve(&tab, &options).await.expect_err("solve should fail");
    assert!(matches!(error.kind(), ErrorKind::CdpDriver(_)), "{error:?}");
    assert!(started.elapsed() >= Duration::from_secs(3));
}

#[tokio::test(start_paused = true)]
async fn a_tab_that_dies_during_an_interstitial_is_an_error_at_once() {
    let mut probes = 0;
    let tab = Scripted::new(move |ask, _| match ask {
        Ask::Probe => {
            probes += 1;
            if probes <= 2 {
                interstitial()
            } else {
                // Not a page that is being replaced: the connection is gone.
                json!({ "__error": "WebSocket connection closed" })
            }
        }
        other => plain(other).expect("plain should succeed"),
    });
    let options = quick().interstitial_timeout(Duration::from_secs(3));
    let started = Instant::now();
    let error = solve(&tab, &options).await.expect_err("solve should fail");
    assert!(matches!(error.kind(), ErrorKind::CdpDriver(_)), "{error:?}");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "waited {:?}",
        started.elapsed()
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_that_goes_back_and_forth_between_a_challenge_and_a_pending_page_is_given_up() {
    let mut probes = 0_u32;
    let tab = Scripted::new(move |ask, _| match ask {
        Ask::Probe => {
            probes += 1;
            match probes {
                // A clearance loop: the challenge page, then a page marked as a challenge
                // that has drawn no widget, again and again, for thirty seconds. Each change
                // from the challenge page starts a new wait, but none may outlast the
                // interstitial timeout and the locate timeout together.
                1..=200 if !probes.is_multiple_of(2) => interstitial(),
                1..=200 => probe_of(Value::Null, true),
                _ => probe_of(Value::Null, false),
            }
        }
        other => plain(other).expect("plain should succeed"),
    });
    let options = quick().interstitial_timeout(Duration::from_secs(3));
    let started = Instant::now();
    let error = solve(&tab, &options).await.expect_err("solve should fail");
    assert!(
        matches!(error.kind(), ErrorKind::WaitTimeout(_)),
        "the page is still a challenge page: {error:?}"
    );
    assert!(
        started.elapsed() <= Duration::from_secs(4),
        "waited {:?}",
        started.elapsed()
    );
}

#[tokio::test(start_paused = true)]
async fn a_widget_that_is_already_clear_is_not_pressed() {
    let tab = Scripted::new(|ask, _| match ask {
        Ask::Probe => probe_of(widget(), false),
        Ask::Check => reading(true, true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    let solved = solve(&tab, &quick())
        .await
        .expect("solve should succeed")
        .expect("a widget");
    assert_eq!(solved.attempts, 0);
    assert_eq!(solved.evidence, Some(Evidence::Token));
    assert!(
        tab.events().is_empty(),
        "a cleared widget can be reset by a press"
    );
}

#[tokio::test(start_paused = true)]
async fn the_widget_is_pressed_on_its_checkbox_after_a_curved_path() {
    let tab = Scripted::new(|ask, events| match ask {
        Ask::Probe => probe_of(widget(), false),
        Ask::Check => reading(events.iter().any(|e| matches!(e, Event::Up(_))), true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    solve(&tab, &quick())
        .await
        .expect("solve should succeed")
        .expect("a widget");

    let events = tab.events();
    let down = events
        .iter()
        .find_map(|event| match event {
            Event::Down(at) => Some(*at),
            _ => None,
        })
        .expect("a press");
    // The checkbox is at the left edge of the box: 100 + 28, mid-height.
    assert!((down.x - 128.0).abs() <= 6.0, "pressed at x = {}", down.x);
    assert!((down.y - 232.5).abs() <= 6.0, "pressed at y = {}", down.y);

    let moves = events
        .iter()
        .filter(|event| matches!(event, Event::Move { .. }))
        .count();
    assert!(moves > 8, "the pointer travelled, in {moves} moves");
    assert!(
        events
            .windows(2)
            .all(|pair| !matches!(pair, [Event::Up(_), Event::Down(_)])),
        "one press"
    );
    // Down comes after the moves and up after down.
    let order: Vec<_> = events
        .iter()
        .map(|event| matches!(event, Event::Move { .. }))
        .collect();
    assert!(order[..order.len() - 2].iter().all(|is_move| *is_move));
}

#[tokio::test(start_paused = true)]
async fn a_widget_that_is_still_moving_is_read_again_until_it_stands_still() {
    let mut probes = 0;
    let tab = Scripted::new(move |ask, events| match ask {
        Ask::Probe => {
            probes += 1;
            // It slides in from the left over the first readings.
            let x = if probes < 6 {
                10.0 * f64::from(probes)
            } else {
                300.0
            };
            probe_of(
                json!({ "kind": 0, "x": x, "y": 200.0, "width": 300.0, "height": 65.0,
                        "inView": true }),
                false,
            )
        }
        Ask::Check => reading(events.iter().any(|e| matches!(e, Event::Up(_))), true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    solve(&tab, &quick())
        .await
        .expect("solve should succeed")
        .expect("a widget");
    let down = tab
        .events()
        .iter()
        .find_map(|event| match event {
            Event::Down(at) => Some(*at),
            _ => None,
        })
        .expect("a press");
    assert!(
        (down.x - 328.0).abs() <= 6.0,
        "pressed at x = {}, where the widget was before it settled",
        down.x
    );
}

#[tokio::test(start_paused = true)]
async fn a_widget_that_needs_a_second_check_is_pressed_again_after_a_wait() {
    let tab = Scripted::new(|ask, events| match ask {
        Ask::Probe => probe_of(widget(), false),
        Ask::Check => {
            let presses = events
                .iter()
                .filter(|e| matches!(e, Event::Down(_)))
                .count();
            reading(
                presses >= 2 && events.iter().any(|e| matches!(e, Event::Up(_))),
                true,
                1,
            )
        }
        other => plain(other).expect("plain should succeed"),
    });
    let solved = solve(&tab, &quick())
        .await
        .expect("solve should succeed")
        .expect("a widget");
    assert_eq!(solved.attempts, 2);
    assert_eq!(solved.evidence, Some(Evidence::Token));
    assert_eq!(tab.presses(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_widget_that_never_clears_ends_in_a_typed_error_after_the_attempts() {
    let tab = Scripted::new(|ask, _| match ask {
        Ask::Probe => probe_of(widget(), false),
        Ask::Check => reading(false, true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    let error = solve(&tab, &quick()).await.expect_err("solve should fail");
    match error.kind() {
        ErrorKind::Captcha {
            captcha,
            attempts,
            reason,
        } => {
            assert_eq!(captcha, "Cloudflare Turnstile");
            assert_eq!(*attempts, 3);
            assert!(reason.contains("response field stayed empty"), "{reason}");
            assert!(reason.contains("still shown"), "{reason}");
        }
        other => panic!("expected a CAPTCHA error, got {other:?}"),
    }
    assert_eq!(tab.presses(), 3);
    assert_eq!(error.category(), "captcha");
}

#[tokio::test(start_paused = true)]
async fn the_attempts_allowed_bound_the_presses() {
    let tab = Scripted::new(|ask, _| match ask {
        Ask::Probe => probe_of(widget(), false),
        Ask::Check => reading(false, true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    let error = solve(&tab, &quick().attempts(1))
        .await
        .expect_err("solve should fail");
    assert!(matches!(
        error.kind(),
        ErrorKind::Captcha { attempts: 1, .. }
    ));
    assert_eq!(tab.presses(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_page_that_cannot_show_a_result_is_pressed_once_and_reported_unverified() {
    let tab = Scripted::new(|ask, _| match ask {
        Ask::Probe => probe_of(widget(), false),
        // No response field on the page, and the widget stays: nothing to read.
        Ask::Check => reading(false, true, 0),
        other => plain(other).expect("plain should succeed"),
    });
    let solved = solve(&tab, &quick())
        .await
        .expect("solve should succeed")
        .expect("a widget");
    assert_eq!(solved.attempts, 1);
    assert_eq!(solved.evidence, None);
    assert_eq!(
        tab.presses(),
        1,
        "a re-press can reset a widget that worked"
    );
}

#[tokio::test(start_paused = true)]
async fn a_success_marker_makes_a_page_with_no_field_verifiable() {
    let tab = Scripted::new(|ask, events| match ask {
        Ask::Probe => probe_of(widget(), false),
        Ask::Check => reading(false, true, 0),
        Ask::Marker => json!(events.iter().any(|e| matches!(e, Event::Up(_)))),
        other => plain(other).expect("plain should succeed"),
    });
    let solved = solve(&tab, &quick().success_marker("window.done"))
        .await
        .expect("solve should succeed")
        .expect("a widget");
    assert_eq!(solved.evidence, Some(Evidence::Marker));
}

#[tokio::test(start_paused = true)]
async fn a_clearance_cookie_that_arrives_is_a_result() {
    let tab = std::sync::Arc::new(Scripted::new(|ask, _| match ask {
        Ask::Probe => probe_of(widget(), false),
        Ask::Check => reading(false, true, 0),
        other => plain(other).expect("plain should succeed"),
    }));
    let setter = std::sync::Arc::clone(&tab);
    let watcher = tokio::spawn(async move {
        // The cookie arrives while the solver is verifying the press.
        loop {
            if setter.presses() > 0 {
                setter
                    .cookies
                    .lock()
                    .expect("acquire mutex lock")
                    .push("cf_clearance".to_owned());
                return;
            }
            sleep(Duration::from_millis(5)).await;
        }
    });
    let solved = solve(&*tab, &quick())
        .await
        .expect("solve should succeed")
        .expect("a widget");
    watcher.await.expect("watcher should succeed");
    assert_eq!(solved.evidence, Some(Evidence::Cookie));
}

#[tokio::test(start_paused = true)]
async fn a_round_that_ends_without_a_result_is_followed_by_another_after_the_cooldown() {
    // Two presses to a round; the third press, in the second round, clears it.
    let tab = Scripted::new(|ask, events| match ask {
        Ask::Probe => probe_of(widget(), false),
        Ask::Check => reading(presses_in(events) >= 3, true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    let options = quick()
        .attempts(2)
        .rounds(2)
        .cooldown(Duration::from_secs(30));
    let started = Instant::now();
    let solved = solve(&tab, &options)
        .await
        .expect("solve should succeed")
        .expect("a widget");
    assert_eq!(solved.rounds, 2);
    assert_eq!(solved.attempts, 3, "the presses of all rounds are counted");
    assert_eq!(solved.evidence, Some(Evidence::Token));
    assert_eq!(tab.presses(), 3);
    assert!(
        started.elapsed() >= Duration::from_secs(30),
        "the cooldown passed between the rounds: {:?}",
        started.elapsed()
    );
}

#[tokio::test(start_paused = true)]
async fn one_round_is_the_default_and_a_cooldown_is_not_waited_for_after_the_last() {
    let tab = Scripted::new(|ask, _| match ask {
        Ask::Probe => probe_of(widget(), false),
        Ask::Check => reading(false, true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    let started = Instant::now();
    let error = solve(
        &tab,
        &quick().attempts(1).cooldown(Duration::from_secs(600)),
    )
    .await
    .expect_err("solve should fail");
    assert!(matches!(
        error.kind(),
        ErrorKind::Captcha { attempts: 1, .. }
    ));
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "no round is to come, so nothing cools down: {:?}",
        started.elapsed()
    );
}

#[tokio::test(start_paused = true)]
async fn the_rounds_allowed_bound_the_presses_and_the_error_counts_them_all() {
    let tab = Scripted::new(|ask, _| match ask {
        Ask::Probe => probe_of(widget(), false),
        Ask::Check => reading(false, true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    let options = quick()
        .attempts(2)
        .rounds(3)
        .cooldown(Duration::from_secs(10));
    let started = Instant::now();
    let error = solve(&tab, &options).await.expect_err("solve should fail");
    match error.kind() {
        ErrorKind::Captcha { attempts, .. } => assert_eq!(*attempts, 6),
        other => panic!("expected a CAPTCHA error, got {other:?}"),
    }
    assert_eq!(tab.presses(), 6);
    assert!(
        started.elapsed() >= Duration::from_secs(20),
        "two cooldowns between three rounds: {:?}",
        started.elapsed()
    );
}

#[tokio::test(start_paused = true)]
async fn a_widget_gone_when_the_next_round_begins_is_a_result() {
    // The widget is there until it is pressed, then it is gone for good.
    let tab = Scripted::new(|ask, events| match ask {
        Ask::Probe if events.is_empty() => probe_of(widget(), false),
        Ask::Probe => probe_of(Value::Null, false),
        Ask::Check => reading(false, true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    let options = quick().attempts(1).rounds(2);
    let solved = solve(&tab, &options)
        .await
        .expect("solve should succeed")
        .expect("a widget");
    assert_eq!(solved.evidence, Some(Evidence::WidgetGone));
    assert_eq!(solved.attempts, 1);
    assert_eq!(solved.rounds, 2);
    assert_eq!(solved.captcha, Captcha::Turnstile);
}

/// Sets the cookie `name` in `tab` once the widget has been pressed.
fn set_cookie_after_the_press(
    tab: &std::sync::Arc<Scripted>,
    name: &'static str,
) -> tokio::task::JoinHandle<()> {
    let setter = std::sync::Arc::clone(tab);
    tokio::spawn(async move {
        loop {
            if setter.presses() > 0 {
                setter
                    .cookies
                    .lock()
                    .expect("acquire mutex lock")
                    .push(name.to_owned());
                return;
            }
            sleep(Duration::from_millis(5)).await;
        }
    })
}

/// A tab whose page has no response field, so only a cookie can show a result.
fn tab_with_no_field() -> Scripted {
    Scripted::new(|ask, _| match ask {
        Ask::Probe => json!({ "widget": widget(), "pending": false }),
        Ask::Check => json!({
            "fields": 0,
            "filled": false,
            "success": false,
            "widget": true,
            "pending": false,
            "epoch": "doc-1"
        }),
        other => plain(other).expect("plain should succeed"),
    })
}

#[tokio::test(start_paused = true)]
async fn a_named_clearance_cookie_that_arrives_is_a_result() {
    let tab = std::sync::Arc::new(tab_with_no_field());
    let watcher = set_cookie_after_the_press(&tab, "site_ok");
    let options = quick().clearance_cookie("site_ok");
    let solved = solve(&*tab, &options)
        .await
        .expect("solve should succeed")
        .expect("a widget");
    watcher.await.expect("watcher should succeed");
    assert_eq!(solved.evidence, Some(Evidence::Cookie));
    assert_eq!(solved.attempts, 1);
}

#[tokio::test(start_paused = true)]
async fn the_vendors_clearance_cookie_still_counts_beside_a_named_one() {
    let tab = std::sync::Arc::new(tab_with_no_field());
    let watcher = set_cookie_after_the_press(&tab, "cf_clearance");
    let options = quick().clearance_cookie("site_ok");
    let solved = solve(&*tab, &options)
        .await
        .expect("solve should succeed")
        .expect("a widget");
    watcher.await.expect("watcher should succeed");
    assert_eq!(solved.evidence, Some(Evidence::Cookie));
}

#[tokio::test(start_paused = true)]
async fn a_named_clearance_cookie_lets_a_press_without_it_be_pressed_again_and_then_fail() {
    // Without the name this page cannot show a result: one press, "unverified".
    let tab = tab_with_no_field();
    let solved = solve(&tab, &quick())
        .await
        .expect("solve should succeed")
        .expect("a widget");
    assert_eq!(solved.evidence, None);
    assert_eq!(tab.presses(), 1);

    let tab = tab_with_no_field();
    let options = quick().attempts(2).clearance_cookie("site_ok");
    let error = solve(&tab, &options).await.expect_err("solve should fail");
    match error.kind() {
        ErrorKind::Captcha {
            attempts, reason, ..
        } => {
            assert_eq!(*attempts, 2);
            assert!(reason.contains("site_ok"), "{reason}");
        }
        other => panic!("expected a CAPTCHA error, got {other:?}"),
    }
    assert_eq!(tab.presses(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_named_clearance_cookie_that_was_there_before_the_press_is_not_a_result() {
    let tab = tab_with_no_field();
    tab.cookies
        .lock()
        .expect("acquire mutex lock")
        .push("site_ok".to_owned());
    let options = quick().attempts(1).clearance_cookie("site_ok");
    let error = solve(&tab, &options).await.expect_err("solve should fail");
    assert!(matches!(error.kind(), ErrorKind::Captcha { .. }));
}

#[tokio::test(start_paused = true)]

async fn a_page_replaced_by_one_with_no_widget_is_a_result() {
    let tab = Scripted::new(|ask, events| match ask {
        Ask::Probe => probe_of(widget(), false),
        Ask::Check if events.iter().any(|e| matches!(e, Event::Up(_))) => json!({
            "fields": 0, "filled": false, "success": false, "widget": false,
            "pending": false, "epoch": null,
        }),
        Ask::Check => reading(false, true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    let solved = solve(&tab, &quick())
        .await
        .expect("solve should succeed")
        .expect("a widget");
    assert_eq!(solved.evidence, Some(Evidence::Navigated));
}

#[tokio::test(start_paused = true)]
async fn a_widget_gone_for_one_reading_only_is_not_yet_a_result() {
    let mut readings_after_press = 0;
    let tab = Scripted::new(move |ask, events| match ask {
        Ask::Probe => probe_of(widget(), false),
        Ask::Check if events.iter().any(|e| matches!(e, Event::Up(_))) => {
            readings_after_press += 1;
            // Gone once (it is being drawn again), then back for good.
            if readings_after_press == 1 {
                reading(false, false, 1)
            } else {
                reading(false, true, 1)
            }
        }
        Ask::Check => reading(false, true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    let error = solve(&tab, &quick().attempts(1))
        .await
        .expect_err("solve should fail");
    assert!(
        matches!(error.kind(), ErrorKind::Captcha { .. }),
        "{error:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_widget_gone_for_two_readings_is_a_result() {
    let tab = Scripted::new(|ask, events| match ask {
        Ask::Probe => probe_of(widget(), false),
        Ask::Check if events.iter().any(|e| matches!(e, Event::Up(_))) => reading(false, false, 1),
        Ask::Check => reading(false, true, 1),
        other => plain(other).expect("plain should succeed"),
    });
    let solved = solve(&tab, &quick())
        .await
        .expect("solve should succeed")
        .expect("a widget");
    assert_eq!(solved.evidence, Some(Evidence::WidgetGone));
}

#[tokio::test(start_paused = true)]
async fn the_slider_is_dragged_with_the_button_held() {
    let tab = Scripted::new(|ask, events| match ask {
        Ask::Probe => probe_of(
            json!({ "kind": 4, "x": 100.0, "y": 200.0, "width": 300.0, "height": 65.0,
                    "inView": true }),
            false,
        ),
        Ask::Check => reading(false, true, 0),
        Ask::Marker => json!(events.iter().any(|e| matches!(e, Event::Up(_)))),
        other => plain(other).expect("plain should succeed"),
    });
    solve(&tab, &quick().success_marker("window.done"))
        .await
        .expect("solve should succeed")
        .expect("a widget");
    let events = tab.events();
    let held = events
        .iter()
        .filter(|event| matches!(event, Event::Move { held: true, .. }))
        .count();
    assert!(held > 5, "the handle was dragged in {held} moves");
    let Some(Event::Up(release)) = events.last() else {
        panic!("the drag ends with a release: {events:?}");
    };
    assert!(
        (release.x - 370.0).abs() < 1.0,
        "released at x = {}",
        release.x
    );
}

#[test]
fn the_backoff_grows_is_capped_and_never_rounds_to_nothing() {
    let mut rng = Rng::new(5);
    let base = Duration::from_millis(100);
    let first = backoff(base, 1, &mut rng);
    assert!(first >= Duration::from_millis(75) && first <= Duration::from_millis(125));
    let third = backoff(base, 3, &mut rng);
    assert!(third >= Duration::from_millis(300) && third <= Duration::from_millis(500));
    let huge = backoff(base, 30, &mut rng);
    assert!(huge <= BACKOFF_CAP.mul_f64(1.25));
    assert!(backoff(Duration::from_millis(1), 1, &mut rng) > Duration::ZERO);
}

#[test]
fn a_retry_policy_sets_the_waits_with_no_spread() {
    let policy = crate::utilities::retry::RetryPolicy {
        max_attempts: 5,
        base_delay: Duration::from_millis(100),
        backoff_factor: 3.0,
        max_delay: Duration::from_millis(500),
    };
    let options = SolveOptions::new().retry_policy(policy);
    let mut rng = Rng::new(3);
    let waits: Vec<Duration> = (1..=4)
        .map(|attempt| wait_before(&options, attempt, &mut rng))
        .collect();
    assert_eq!(
        waits,
        [100, 300, 500, 500].map(Duration::from_millis),
        "the policy's own schedule, capped, the same on every run"
    );
    let without = SolveOptions::new().backoff(Duration::from_millis(100));
    let doubled = wait_before(&without, 3, &mut rng);
    assert!(doubled >= Duration::from_millis(300) && doubled <= Duration::from_millis(500));
}

#[test]

fn the_backoff_is_spread_so_it_is_not_on_a_clock() {
    let mut rng = Rng::new(9);
    let waits: std::collections::HashSet<_> = (0..20)
        .map(|_| backoff(Duration::from_secs(1), 2, &mut rng))
        .collect();
    assert!(waits.len() > 10, "{waits:?}");
}

#[test]
fn readings_are_the_same_place_to_half_a_pixel() {
    let base = Rect {
        x: 10.0,
        y: 10.0,
        width: 300.0,
        height: 65.0,
    };
    assert!(same_place(base, Rect { x: 10.3, ..base }));
    assert!(!same_place(base, Rect { x: 11.0, ..base }));
    assert!(!same_place(
        base,
        Rect {
            height: 66.0,
            ..base
        }
    ));
}

#[test]
fn a_garbled_check_is_not_taken_for_a_missing_widget() {
    assert_eq!(Check::parse(&json!(null)), None);
    assert_eq!(Check::parse(&json!("no")), None);
    let check = Check::parse(&json!({})).expect("an object");
    assert!(!check.widget && !check.filled);
}

#[test]
fn a_probe_reads_the_widget_whether_or_not_it_is_in_view() {
    let probe = parse_probe(&json!({ "widget": widget(), "pending": true }));
    assert!(probe.pending);
    assert_eq!(
        probe.widget.map(|seen| seen.captcha),
        Some(Captcha::Turnstile)
    );
    let out = parse_probe(&json!({
        "widget": { "kind": 1, "x": 0, "y": 0, "width": 1, "height": 1, "inView": false },
        "pending": false,
    }));
    assert_eq!(out.widget.map(|seen| seen.in_view), Some(false));
    assert_eq!(parse_probe(&json!({ "widget": null })).widget, None);
}

#[test]
fn evidence_is_read_from_a_check_in_order_of_strength() {
    let mut check = Check::parse(&reading(true, true, 1)).expect("parse value");
    assert_eq!(evidence_of(&check, Some("doc-1"), 0), Some(Evidence::Token));
    check.filled = false;
    check.success = true;
    assert_eq!(
        evidence_of(&check, Some("doc-1"), 0),
        Some(Evidence::WidgetState)
    );
    check.success = false;
    assert_eq!(evidence_of(&check, Some("doc-1"), 0), None);
    check.widget = false;
    assert_eq!(evidence_of(&check, Some("doc-1"), 1), None);
    assert_eq!(
        evidence_of(&check, Some("doc-1"), 2),
        Some(Evidence::WidgetGone)
    );
    check.epoch = None;
    assert_eq!(
        evidence_of(&check, Some("doc-1"), 0),
        Some(Evidence::Navigated)
    );
    // Without a mark to compare, a replaced document cannot be told.
    assert_eq!(evidence_of(&check, None, 0), None);
}
