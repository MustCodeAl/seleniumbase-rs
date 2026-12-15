//! The solve loop that `Page::solve_captcha_with`
//! and `BaseCase::solve_captcha_with` share.
//!
//! The loop is written against [`Surface`], the little the solver needs from a
//! browser tab, so the Pure CDP engine and the WebDriver one run the same
//! steps and a test can run them against a scripted tab:
//!
//! 1. **Locate.** One script finds the widget in the page, its open shadow
//!    roots and the frames it may read. A page with no widget and no sign of
//!    a challenge answers `None` at once; a page that carries the signs of a
//!    challenge is waited for, and an interstitial (a challenge page with no
//!    widget, which runs its checks and then goes) is waited out first.
//! 2. **Settle.** The widget is read again and again until it has stood still
//!    for [`SolveOptions::settle`], scrolled into view. An entrance animation
//!    or a late layout moves a widget that was read once.
//! 3. **Press.** The pointer travels from where it was along a curved path,
//!    rests on the box, and the button is held for a moment.
//! 4. **Verify.** The page is read until it shows a result: a token in the
//!    response field, the clearance cookie, a page with no widget, a success
//!    marker. The widget is not pressed again while it is verifying.
//! 5. **Retry.** Only when the page can show a result and did not: after a
//!    growing, spread-out wait, up to the attempts allowed, then a typed error.
//! 6. **Rounds.** Steps 1 to 5 are one round. When [`SolveOptions::rounds`] allows
//!    more, a round that spent its presses without a result is followed by the
//!    cooldown and a new round, which finds the widget again; the typed error
//!    comes after the last round. The rotations of the options are not acted on
//!    here: a [`Surface`] has no proxy and no fingerprint to change.

use std::time::Duration;

use serde_json::Value;
use tokio::time::{Instant, sleep};

use super::script;
use super::types::{Captcha, Evidence, SolveOptions, Solved};
use crate::error::SeleniumBaseError;
use crate::sb_cdp::human::{Humanizer, Rng};
use crate::sb_cdp::human::{PointerSink, plan_click, plan_drag, play_click, play_drag};
use crate::sb_cdp::types::{Point, Rect};

/// The longest gap between two readings of the page while verifying.
const POLL: Duration = Duration::from_millis(150);

/// The longest gap between two readings of a widget that is settling.
const SAMPLE: Duration = Duration::from_millis(80);

/// How long a widget is given to stand still before it is pressed anyway.
const SETTLE_LIMIT: Duration = Duration::from_secs(4);

/// How long a page that cannot show a result is watched after a press.
const UNVERIFIED_WAIT: Duration = Duration::from_millis(1500);

/// How big the box inside a widget is, in pixels: about a checkbox.
const PRESS_TOLERANCE: f64 = 12.0;

/// The longest wait before a repeated press.
const BACKOFF_CAP: Duration = Duration::from_secs(8);

/// How many readings in a row must find the widget gone before it counts.
/// A widget that failed is drawn again, and that may leave a moment with none.
const GONE_READINGS: u32 = 2;

/// What the solver needs from a browser tab.
///
/// A seam for the Pure CDP `Page` and `BaseCase`: both
/// read the page with a script, move a trusted pointer, and list the cookies.
pub(crate) trait Surface: PointerSink {
    /// Evaluates a script expression in the page and returns its value.
    fn eval(&self, script: &str) -> impl Future<Output = Result<Value, SeleniumBaseError>> + Send;

    /// The names of the browser's cookies.
    fn cookie_names(&self) -> impl Future<Output = Result<Vec<String>, SeleniumBaseError>> + Send;
}

/// A widget as the page script saw it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    captcha: Captcha,
    area: Rect,
    /// Whether the whole widget is inside the viewport.
    in_view: bool,
}

/// The answer of the locate script.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Probe {
    widget: Option<Seen>,
    /// The page is itself a challenge page, the interstitial that runs its checks and then
    /// goes. It is waited out only while `widget` is `None`.
    interstitial: bool,
    /// A challenge is on its way: the page is marked, or a widget element
    /// has no size yet.
    pending: bool,
}

fn parse_probe(value: &Value) -> Probe {
    let found = value.get("widget").filter(|widget| !widget.is_null());
    let flag = |key: &str| value.get(key).and_then(Value::as_bool).unwrap_or(false);
    Probe {
        widget: found.and_then(|widget| {
            let (captcha, area) = Captcha::parse_located(widget)?;
            Some(Seen {
                captcha,
                area,
                in_view: widget
                    .get("inView")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            })
        }),
        interstitial: flag("interstitial"),
        pending: flag("pending"),
    }
}

/// The signs of a result that the check script read.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "an image of the answer of the check script, which is a set of independent yes/no readings"
)]
struct Check {
    /// How many response fields of the widget the page has.
    fields: u32,
    /// Whether one of them holds a token.
    filled: bool,
    /// Whether the widget shows a success state the page can read.
    success: bool,
    /// Whether the widget is still shown.
    widget: bool,
    /// Whether a challenge is still on its way.
    pending: bool,
    /// The mark this document carries, if it is the one that was marked.
    epoch: Option<String>,
}

impl Check {
    /// `None` when the answer is not an object, so a garbled answer is not
    /// taken for "the widget is gone".
    fn parse(value: &Value) -> Option<Self> {
        value.as_object()?;
        let flag = |key: &str| value.get(key).and_then(Value::as_bool).unwrap_or(false);
        Some(Self {
            fields: value
                .get("fields")
                .and_then(Value::as_u64)
                .and_then(|count| u32::try_from(count).ok())
                .unwrap_or(0),
            filled: flag("filled"),
            success: flag("success"),
            widget: flag("widget"),
            pending: flag("pending"),
            epoch: value
                .get("epoch")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    }
}

/// What the page looked like when the widget was pressed.
#[derive(Clone, Default)]
struct Baseline {
    epoch: Option<String>,
    cookies: Vec<String>,
}

impl std::fmt::Debug for Baseline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Baseline")
            .field("epoch", &self.epoch)
            .field(
                "cookies",
                &format_args!("[{} cookie name(s)]", self.cookies.len()),
            )
            .finish()
    }
}

/// How a press ended.
#[derive(Debug, Clone, PartialEq)]
enum Verdict {
    Cleared(Evidence),
    /// The page cannot show a result, so none was seen.
    Unverified,
    /// The page could show a result and did not.
    Failed(String),
}

#[derive(Clone, Copy)]
enum ProbeScroll {
    InPlace,
    IntoView,
}

async fn probe<S: Surface>(surface: &S, scroll: ProbeScroll) -> Result<Probe, SeleniumBaseError> {
    let should_scroll = matches!(scroll, ProbeScroll::IntoView);
    Ok(parse_probe(
        &surface.eval(&script::probe(should_scroll)).await?,
    ))
}

async fn check<S: Surface>(surface: &S, kind: Captcha) -> Result<Option<Check>, SeleniumBaseError> {
    let value = surface.eval(&script::check(kind.index())).await?;
    Ok(Check::parse(&value))
}

/// The wait between two readings of the page while verifying.
fn poll_interval(options: &SolveOptions) -> Duration {
    options.poll_interval(POLL)
}

/// The wait between two readings of a widget that is settling.
fn sample_interval(options: &SolveOptions) -> Duration {
    const SETTLE_SAMPLE_DIVISOR: u32 = 3;
    const MIN_SETTLE_SAMPLE: Duration = Duration::from_millis(5);
    (options.settle_duration() / SETTLE_SAMPLE_DIVISOR).clamp(MIN_SETTLE_SAMPLE, SAMPLE)
}

/// Whether two readings of a widget are the same place and size, to within
/// half a pixel.
fn same_place(first: Rect, second: Rect) -> bool {
    const EPSILON: f64 = 0.5;
    (first.x - second.x).abs() < EPSILON
        && (first.y - second.y).abs() < EPSILON
        && (first.width - second.width).abs() < EPSILON
        && (first.height - second.height).abs() < EPSILON
}

/// The wait before press number `attempt + 1`: `base` doubled for each press
/// so far, capped, and spread by a quarter either way. A base below a second
/// stays below a second; nothing rounds it to zero.
fn backoff(base: Duration, attempt: u32, rng: &mut Rng) -> Duration {
    const MAX_BACKOFF_DOUBLINGS: u32 = 8;
    const BACKOFF_JITTER_MIN: f64 = 0.75;
    const BACKOFF_JITTER_MAX: f64 = 1.25;
    let doublings = attempt.saturating_sub(1).min(MAX_BACKOFF_DOUBLINGS);
    let grown = base.saturating_mul(1_u32 << doublings).min(BACKOFF_CAP);
    grown.mul_f64(rng.range(BACKOFF_JITTER_MIN, BACKOFF_JITTER_MAX))
}

/// The wait before press number `attempt + 1`: the options' retry policy when
/// they have one, otherwise [`backoff`].
fn wait_before(options: &SolveOptions, attempt: u32, rng: &mut Rng) -> Duration {
    options.wait_before(attempt, |base| backoff(base, attempt, rng))
}

/// Finds the widget, waiting for one that is on its way, and first waiting out an interstitial:
/// a challenge page that shows no widget yet, which runs its checks and then goes.
async fn locate<S: Surface>(
    surface: &S,
    options: &SolveOptions,
) -> Result<Option<Captcha>, SeleniumBaseError> {
    let started = Instant::now();
    // When the current wait began. It starts again when an interstitial ends, so that a widget
    // the page draws after it has the whole locate timeout.
    let mut since = started;
    // Whether the last reading was an interstitial that is being waited out.
    let mut interstitial = false;
    // Whether any reading was one: only then is the interstitial timeout part of the whole wait,
    // and only then is a page still marked as a challenge at the end an error, not `None`.
    let mut waited_out = false;
    loop {
        match probe(surface, ProbeScroll::InPlace).await {
            Ok(found) => {
                if let Some(seen) = found.widget {
                    return Ok(Some(seen.captcha));
                }
                if interstitial && !found.interstitial {
                    since = Instant::now();
                }
                interstitial = found.interstitial;
                waited_out |= interstitial;
                if !(found.pending || interstitial) {
                    return Ok(None);
                }
                if since.elapsed() >= wait_limit(options, interstitial, found.pending)
                    || started.elapsed() >= locate_ceiling(options, waited_out)
                {
                    return if waited_out {
                        Err(still_a_challenge(started.elapsed()))
                    } else {
                        Ok(None)
                    };
                }
            }
            // An interstitial that replaces itself answers with an error while it does: read it
            // again. Any other failed reading is an error at once.
            Err(error) => {
                if !interstitial
                    || !page_is_being_replaced(&error)
                    || options.interstitial_elapsed(since.elapsed())
                    || started.elapsed() >= locate_ceiling(options, waited_out)
                {
                    return Err(error);
                }
            }
        }
        sleep(POLL).await;
    }
}

/// How long the current wait may last: the interstitial timeout for a challenge page, but never
/// less than the locate timeout for one that is also drawing its widget, and the locate timeout
/// for any other page with a widget on its way.
fn wait_limit(options: &SolveOptions, interstitial: bool, pending: bool) -> Duration {
    options.locate_wait(interstitial, pending)
}

/// The error for a page that is still a challenge page when the search for a widget ends. Not
/// `None`: that would tell the caller the page shows no captcha, while the browser has not got
/// past it.
fn still_a_challenge(waited: Duration) -> SeleniumBaseError {
    SeleniumBaseError::wait_timeout(
        "waiting out the challenge page: it is still there and shows no widget to press",
        Some(waited),
    )
}

/// Whether a failed reading only means that the page is being replaced, as an interstitial that
/// navigates or reloads itself is. Unlike the navigation race of `Page`, a closed target is not
/// one here: a tab or connection that is gone fails every reading until the timeout.
fn page_is_being_replaced(error: &SeleniumBaseError) -> bool {
    let message = error.to_string();
    [
        "Execution context was destroyed",
        "Cannot find context",
        "Inspected target navigated",
    ]
    .iter()
    .any(|sign| message.contains(sign))
}

/// The most a call to [`locate`] waits in all: the locate timeout, and the interstitial timeout
/// too once a reading has been an interstitial. A page that goes back and forth between a
/// challenge page and one with a widget on its way does not start the clock again each time.
fn locate_ceiling(options: &SolveOptions, waited_out: bool) -> Duration {
    options.locate_ceiling(waited_out)
}

/// Reads the widget until it has stood still, in view, for the settle time.
///
/// Returns the last reading if it never does within the limit, and `None` if
/// the widget is not there to be read.
async fn settle<S: Surface>(
    surface: &S,
    kind: Captcha,
    options: &SolveOptions,
) -> Result<Option<Rect>, SeleniumBaseError> {
    let sample = sample_interval(options);
    let started = Instant::now();
    let mut scroll = ProbeScroll::IntoView;
    let mut still: Option<(Rect, Instant)> = None;

    loop {
        let seen = probe(surface, scroll)
            .await?
            .widget
            .filter(|seen| seen.captcha == kind);
        let reading = seen.map(|seen| seen.area);
        match seen {
            Some(seen) if seen.in_view => {
                scroll = ProbeScroll::InPlace;

                match still {
                    Some((area, since)) if same_place(area, seen.area) => {
                        if since.elapsed() >= options.settle_duration() {
                            return Ok(Some(seen.area));
                        }
                    }
                    _ => still = Some((seen.area, Instant::now())),
                }
            }
            // Not wholly in the viewport, or not there: scroll to it again.
            _ => {
                scroll = ProbeScroll::IntoView;
                still = None;
            }
        }
        if started.elapsed() >= SETTLE_LIMIT {
            return Ok(reading);
        }
        sleep(sample).await;
    }
}

/// Moves the pointer to the widget and presses it, or drags the slider.
async fn press<S: Surface>(
    surface: &S,
    person: &mut Humanizer,
    pointer: &mut Option<Point>,
    kind: Captcha,
    area: Rect,
) -> Result<(), SeleniumBaseError> {
    let plan = kind.plan(area);
    let from = if let Some(at) = *pointer {
        at
    } else {
        // The first move of a tab: the pointer is somewhere in the middle of
        // the viewport, not in a corner and not on the widget.
        const FALLBACK_VIEWPORT_WIDTH: f64 = 1024.0;
        const FALLBACK_VIEWPORT_HEIGHT: f64 = 768.0;
        let size = surface.eval(script::VIEWPORT).await?;
        let axis = |index: usize, fallback: f64| {
            size.get(index).and_then(Value::as_f64).unwrap_or(fallback)
        };
        let start = person.resting_point(
            axis(0, FALLBACK_VIEWPORT_WIDTH),
            axis(1, FALLBACK_VIEWPORT_HEIGHT),
        );
        surface.pointer_move(start, /* held = */ false).await?;
        start
    };
    match plan.release {
        None => {
            let click = plan_click(person, from, plan.press, PRESS_TOLERANCE);
            play_click(surface, &click).await?;
            *pointer = Some(click.landing);
        }
        Some(release) => {
            let drag = plan_drag(person, from, plan.press, release, PRESS_TOLERANCE);
            play_drag(surface, &drag).await?;
            *pointer = Some(drag.release);
        }
    }
    Ok(())
}

/// What a reading shows of a result, if anything.
fn evidence_of(check: &Check, epoch: Option<&str>, gone_readings: u32) -> Option<Evidence> {
    if check.filled {
        return Some(Evidence::Token);
    }
    if check.success {
        return Some(Evidence::WidgetState);
    }
    if !check.widget && !check.pending {
        // The document is a different one from the one that was marked.
        let replaced = epoch.is_some() && check.epoch.as_deref() != epoch;
        if replaced {
            return Some(Evidence::Navigated);
        }
        if gone_readings >= GONE_READINGS {
            return Some(Evidence::WidgetGone);
        }
    }
    None
}

/// Reads the page after a press until it shows a result or the time is up.
async fn verify<S: Surface>(
    surface: &S,
    kind: Captcha,
    options: &SolveOptions,
    baseline: &Baseline,
) -> Result<Verdict, SeleniumBaseError> {
    let started = Instant::now();
    let poll = poll_interval(options);
    let clearance = clearance_cookies(kind, options);
    let mut fields = 0_u32;
    let mut gone = 0_u32;
    let mut last: Option<Check> = None;
    loop {
        // A page that is navigating answers with an error: read it again.
        match check(surface, kind).await {
            Ok(Some(now)) => {
                fields = fields.max(now.fields);
                gone = if now.widget || now.pending {
                    0
                } else {
                    gone + 1
                };
                if let Some(evidence) = evidence_of(&now, baseline.epoch.as_deref(), gone) {
                    return Ok(Verdict::Cleared(evidence));
                }
                last = Some(now);
            }
            Ok(None) => {}
            Err(error) => {
                tracing::debug!(%error, "retrying captcha verification probe during navigation");
            }
        }
        if let Some(probe) = options.marker_probe() {
            let marker = surface.eval(&probe).await;
            if matches!(marker, Ok(Value::Bool(true))) {
                return Ok(Verdict::Cleared(Evidence::Marker));
            }
        }
        if !clearance.is_empty()
            && let Ok(cookies) = surface.cookie_names().await
        {
            let arrived = clearance.iter().any(|name| {
                cookies.iter().any(|cookie| cookie == name)
                    && !baseline.cookies.iter().any(|cookie| cookie == name)
            });
            if arrived {
                return Ok(Verdict::Cleared(Evidence::Cookie));
            }
        }

        let (verifiable, wait) = options.verify_window(fields, UNVERIFIED_WAIT);
        if started.elapsed() >= wait {
            if !verifiable {
                return Ok(Verdict::Unverified);
            }
            let widget_shown = last.as_ref().is_some_and(|check| check.widget);
            return Ok(Verdict::Failed(options.verify_failure_reason(
                fields,
                wait,
                widget_shown,
            )));
        }
        sleep(poll).await;
    }
}

/// The cookies whose arrival shows that the visitor was let through: the one the vendor sets
/// and the one the options name.
fn clearance_cookies(kind: Captcha, options: &SolveOptions) -> Vec<&str> {
    options.clearance_cookies(kind)
}

/// What a round came to.
enum Round {
    /// The call is over, with this answer: `None` for a page that shows no widget.
    Over(Option<Solved>),
    /// Every press of the round was spent and the page, which could show a result, never did.
    Spent { captcha: Captcha, reason: String },
}

/// What a call keeps from one round to the next.
struct Hand {
    person: Humanizer,
    spread: Rng,
    pointer: Option<Point>,
    /// The presses of all the rounds so far.
    presses: u32,
    /// The widget the last round found.
    widget: Option<Captcha>,
}

/// The answer of a call that cleared (or pressed, or lost) the widget of kind `captcha`.
fn report(
    captcha: Captcha,
    presses: u32,
    round: u32,
    evidence: Option<Evidence>,
    started: Instant,
) -> Solved {
    Solved {
        captcha,
        attempts: presses,
        rounds: round,
        evidence,
        elapsed: started.elapsed(),
    }
}

/// The answer when the widget cannot be read any more: `None` when it was never pressed (the
/// page shows no widget), otherwise the widget went away after a press, which is a result.
fn vanished(hand: &Hand, round: u32, started: Instant) -> Option<Solved> {
    let captcha = hand.widget?;
    (hand.presses > 0).then(|| {
        report(
            captcha,
            hand.presses,
            round,
            Some(Evidence::WidgetGone),
            started,
        )
    })
}

/// Finds a widget, presses it until the page shows it cleared, and says how.
///
/// See the [module documentation](self) for the steps. `None` means the page
/// shows no widget.
///
/// # Errors
///
/// Returns [`ErrorKind::Captcha`](crate::ErrorKind::Captcha) when the widget was pressed the
/// allowed number of times and the page, which could show a result, never
/// did. Errors of the browser (a script that fails to run, input it refuses)
/// are returned as they are.
pub(crate) async fn solve<S: Surface>(
    surface: &S,
    options: &SolveOptions,
) -> Result<Option<Solved>, SeleniumBaseError> {
    let started = Instant::now();
    let rounds = options.rounds_allowed();
    let mut hand = Hand {
        person: Humanizer::new(options.pointer_behavior()),
        spread: Rng::from_entropy(),
        pointer: None,
        presses: 0,
        widget: None,
    };
    let mut round = 1_u32;
    loop {
        match run_round(surface, options, &mut hand, round, started).await? {
            Round::Over(answer) => return Ok(answer),
            Round::Spent { captcha, reason } if round >= rounds => {
                return Err(SeleniumBaseError::captcha(
                    captcha.to_string(),
                    hand.presses,
                    reason,
                ));
            }
            Round::Spent { captcha, reason } => {
                tracing::debug!(
                    widget = %captcha,
                    round,
                    %reason,
                    "the round ended without a result; cooling down before the next one"
                );
                sleep(options.cooldown_between_rounds()).await;
                round += 1;
            }
        }
    }
}

/// One pass of the solver: finds the widget, then settles, presses and verifies up to the
/// attempts allowed. Ends the call with a verdict, or reports that the presses were spent.
async fn run_round<S: Surface>(
    surface: &S,
    options: &SolveOptions,
    hand: &mut Hand,
    round: u32,
    started: Instant,
) -> Result<Round, SeleniumBaseError> {
    let Some(kind) = locate(surface, options).await? else {
        // No widget at all, or, in a later round, one that went away.
        return Ok(Round::Over(vanished(hand, round, started)));
    };
    hand.widget = Some(kind);
    let allowed = options.attempts_allowed();
    let mut pressed = 0_u32;
    let mut reason = String::new();

    while pressed < allowed {
        // The mark of this document and the cookies before the press, to tell
        // afterwards what the press changed.
        let epoch = surface.eval(&script::epoch()).await?;
        let cookies = match surface.cookie_names().await {
            Ok(names) => names,
            Err(error) => {
                tracing::debug!(%error, "could not read baseline cookies before captcha press");
                Vec::new()
            }
        };
        let baseline = Baseline {
            epoch: epoch.as_str().map(str::to_owned),
            cookies,
        };

        // The widget may already be clear: it solved itself, or an earlier
        // press landed late. Pressing a cleared widget can reset it.
        if let Ok(Some(now)) = check(surface, kind).await
            && now.filled
        {
            let cleared = report(kind, hand.presses, round, Some(Evidence::Token), started);
            return Ok(Round::Over(Some(cleared)));
        }

        let Some(area) = settle(surface, kind, options).await? else {
            // It went away while it was being read.
            return Ok(Round::Over(vanished(hand, round, started)));
        };

        pressed += 1;
        hand.presses += 1;
        tracing::debug!(widget = %kind, attempt = hand.presses, round, "pressing the CAPTCHA widget");
        press(surface, &mut hand.person, &mut hand.pointer, kind, area).await?;
        match verify(surface, kind, options, &baseline).await? {
            Verdict::Cleared(evidence) => {
                let cleared = report(kind, hand.presses, round, Some(evidence), started);
                return Ok(Round::Over(Some(cleared)));
            }
            Verdict::Unverified => {
                let pressed_once = report(kind, hand.presses, round, None, started);
                return Ok(Round::Over(Some(pressed_once)));
            }
            Verdict::Failed(why) => reason = why,
        }
        if pressed < allowed {
            sleep(wait_before(options, pressed, &mut hand.spread)).await;
        }
    }
    Ok(Round::Spent {
        captcha: kind,
        reason,
    })
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
