use std::fmt;
use std::time::Duration;

use serde_json::Value;

use crate::sb_cdp::human::Behavior;
use crate::sb_cdp::types::{Point, Rect};
use crate::utilities::retry::RetryPolicy;

///
/// Every supported widget draws its checkbox against the left edge.
pub(super) const CHECKBOX_INSET: f64 = 28.0;

/// How far from each end of a slider widget the handle starts and the drag
/// stops, in CSS pixels.
pub(super) const SLIDER_INSET: f64 = 30.0;

/// How long a widget must stand still before it is pressed.
pub(super) const SETTLE: Duration = Duration::from_millis(240);

/// A CAPTCHA widget that `Page::solve_captcha` knows how to attempt.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::sb_cdp::Captcha;
///
/// assert_eq!(Captcha::Turnstile.to_string(), "Cloudflare Turnstile");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Captcha {
    /// Cloudflare Turnstile.
    Turnstile,
    /// Google reCAPTCHA.
    Recaptcha,
    /// hCaptcha.
    Hcaptcha,
    /// Proof-of-work widget matched by `.frc-captcha` and `friendlycaptcha` frames.
    FriendlyCaptcha,
    /// The `DataDome` slider.
    DataDome,
}

impl Captcha {
    /// Every supported widget, in the order they are looked for.
    pub const ALL: [Self; 5] = [
        Self::Turnstile,
        Self::Recaptcha,
        Self::Hcaptcha,
        Self::FriendlyCaptcha,
        Self::DataDome,
    ];

    /// The position of the widget in [`ALL`](Self::ALL), which is how the page
    /// scripts name it.
    pub(crate) fn index(self) -> usize {
        match self {
            Self::Turnstile => 0,
            Self::Recaptcha => 1,
            Self::Hcaptcha => 2,
            Self::FriendlyCaptcha => 3,
            Self::DataDome => 4,
        }
    }

    /// The selectors that find the widget, in tiers: the frames of the vendor
    /// first, then the containers the page draws around them. A tier is tried
    /// across the whole page (its shadow roots and readable frames) before the
    /// next one is.
    ///
    /// The frames are named by what the vendor's own script gives them (the
    /// address, an id, a title), so a page that serves the frame from another
    /// address is still found.
    pub(super) fn tiers(self) -> &'static [&'static [&'static str]] {
        match self {
            Self::Turnstile => &[
                &[
                    r#"iframe[src*="challenges.cloudflare.com"]"#,
                    r#"iframe[id^="cf-chl-widget"]"#,
                    r#"iframe[title*="Cloudflare security challenge"]"#,
                ],
                &[
                    ".cf-turnstile",
                    ".cf-turnstile-wrapper",
                    "ngx-turnstile",
                    "#turnstile-widget",
                    ".spacer div:not([class])",
                    r#"[data-testid*="challenge-"] div:not([class])"#,
                ],
            ],
            Self::Recaptcha => &[&[
                r#"iframe[src*="recaptcha/api2/anchor"]"#,
                r#"iframe[src*="recaptcha/enterprise/anchor"]"#,
            ]],
            Self::Hcaptcha => &[&[
                r#"iframe[src*="hcaptcha.com"][src*="checkbox"]"#,
                "iframe[data-hcaptcha-widget-id]",
            ]],
            Self::FriendlyCaptcha => &[
                &[
                    r#"iframe[src*="friendlycaptcha"]"#,
                    "iframe[data--frc-frame-id]",
                ],
                &[".frc-captcha"],
            ],
            Self::DataDome => &[&[r#"iframe[src*="captcha-delivery.com"]"#]],
        }
    }

    /// The names of the hidden fields in which the page receives the answer.
    pub(super) fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Turnstile => &["cf-turnstile-response"],
            Self::Recaptcha => &["g-recaptcha-response"],
            Self::Hcaptcha => &["h-captcha-response", "g-recaptcha-response"],
            Self::FriendlyCaptcha => &["frc-captcha-solution", "frc-captcha-response"],
            Self::DataDome => &[],
        }
    }

    /// Selectors of a success state the widget shows, for a widget whose
    /// inside the page may read (not a frame from another origin).
    pub(super) fn success_selectors(self) -> &'static [&'static str] {
        match self {
            Self::Turnstile => &["#success-icon"],
            Self::Recaptcha => &[".recaptcha-checkbox-checked"],
            Self::Hcaptcha | Self::FriendlyCaptcha | Self::DataDome => &[],
        }
    }

    /// The cookie the vendor sets once the visitor is let through.
    pub(crate) fn clearance_cookie(self) -> Option<&'static str> {
        match self {
            Self::Turnstile => Some("cf_clearance"),
            Self::DataDome => Some("datadome"),
            Self::Recaptcha | Self::Hcaptcha | Self::FriendlyCaptcha => None,
        }
    }

    /// How to operate a widget occupying `area` (in viewport coordinates).
    pub(crate) fn plan(self, area: Rect) -> Plan {
        let inset = match self {
            Self::DataDome => SLIDER_INSET,
            _ => CHECKBOX_INSET,
        };
        let y = area.y + area.height / 2.0;
        let press = Point {
            x: area.x + inset.min(area.width / 2.0),
            y,
        };
        let release = (self == Self::DataDome).then(|| Point {
            x: area.x + area.width - SLIDER_INSET.min(area.width / 2.0),
            y,
        });
        Plan { press, release }
    }

    /// Reads the answer of the widget location script.
    pub(crate) fn parse_located(found: &Value) -> Option<(Self, Rect)> {
        let kind = Self::ALL.get(usize::try_from(found.get("kind")?.as_u64()?).ok()?)?;
        let number = |key: &str| found.get(key).and_then(Value::as_f64);
        Some((
            *kind,
            Rect {
                x: number("x")?,
                y: number("y")?,
                width: number("width")?,
                height: number("height")?,
            },
        ))
    }
}

/// Where to press a widget and, for a slider, where to let go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Plan {
    pub(crate) press: Point,
    pub(crate) release: Option<Point>,
}

/// What showed that a CAPTCHA was cleared.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::sb_cdp::Evidence;
///
/// assert_eq!(Evidence::Token.to_string(), "the response field holds a token");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Evidence {
    /// The widget's response field (such as `cf-turnstile-response`) now holds
    /// a token.
    Token,
    /// The expression given to [`SolveOptions::success_marker`] became true.
    Marker,
    /// The vendor's clearance cookie (`cf_clearance` for Cloudflare) arrived.
    Cookie,
    /// The page was replaced by one that shows no widget.
    Navigated,
    /// The widget shows a success state that the page may read.
    WidgetState,
    /// The widget went away and stayed away.
    WidgetGone,
}

impl fmt::Display for Evidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Token => "the response field holds a token",
            Self::Marker => "the success marker became true",
            Self::Cookie => "the clearance cookie arrived",
            Self::Navigated => "the page was replaced by one with no widget",
            Self::WidgetState => "the widget shows a success state",
            Self::WidgetGone => "the widget went away",
        })
    }
}

/// How `Page::solve_captcha_with` finds, presses and checks a widget.
///
/// Every setting has a default that suits a real page, so
/// `SolveOptions::default()` is what `Page::solve_captcha` uses.
///
/// # Examples
///
/// ```
/// use std::time::Duration;
/// use seleniumbase_rs::sb_cdp::SolveOptions;
///
/// let options = SolveOptions::new()
///     .locate_timeout(Duration::from_secs(10))
///     .attempts(2)
///     .success_marker("document.querySelector('#welcome')");
/// assert_eq!(options.attempts_allowed(), 2);
/// ```
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct SolveOptions {
    locate_timeout: Duration,
    interstitial_timeout: Duration,

    settle: Duration,
    verify_timeout: Duration,
    attempts: u32,
    backoff: Duration,
    retry_policy: Option<RetryPolicy>,
    rounds: u32,
    cooldown: Duration,
    rotate_proxy_after: Option<u32>,
    rotate_fingerprint_after: Option<u32>,
    clearance_cookie: Option<String>,
    marker: Option<String>,
    behavior: Behavior,
}

impl fmt::Debug for SolveOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SolveOptions")
            .field("locate_timeout", &self.locate_timeout)
            .field("interstitial_timeout", &self.interstitial_timeout)
            .field("settle", &self.settle)
            .field("verify_timeout", &self.verify_timeout)
            .field("attempts", &self.attempts)
            .field("backoff", &self.backoff)
            .field("retry_policy", &self.retry_policy)
            .field("rounds", &self.rounds)
            .field("cooldown", &self.cooldown)
            .field("rotate_proxy_after", &self.rotate_proxy_after)
            .field("rotate_fingerprint_after", &self.rotate_fingerprint_after)
            .field(
                "clearance_cookie",
                &self.clearance_cookie.as_ref().map(|_| "<redacted>"),
            )
            .field("marker", &self.marker)
            .field("behavior", &self.behavior)
            .finish()
    }
}

impl Default for SolveOptions {
    fn default() -> Self {
        Self {
            locate_timeout: Duration::from_secs(6),
            interstitial_timeout: Duration::from_secs(20),

            settle: SETTLE,
            verify_timeout: Duration::from_secs(5),
            attempts: 3,
            backoff: Duration::from_millis(600),
            retry_policy: None,
            rounds: 1,
            cooldown: Duration::ZERO,
            rotate_proxy_after: None,
            rotate_fingerprint_after: None,
            clearance_cookie: None,
            marker: None,
            behavior: Behavior::default(),
        }
    }
}

impl SolveOptions {
    /// The default settings: wait up to 6 s for a widget that is on its way,
    /// require it to stand still for 240 ms, wait up to 5 s after each press
    /// for the page to show the result, and press up to 3 times.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How long to wait for a widget that is on its way: the page carries the
    /// signs of a challenge, or a widget element exists but has no size yet.
    /// A page with no such sign returns `None` at once, whatever this is. Use
    /// [`Duration::ZERO`] to never wait.
    ///
    /// A challenge page that shows no widget at all is waited out for
    /// [`interstitial_timeout`](Self::interstitial_timeout) instead.
    #[must_use]
    pub fn locate_timeout(mut self, timeout: Duration) -> Self {
        self.locate_timeout = timeout;
        self
    }

    /// How long to wait for a challenge page that shows no widget (an interstitial, such as
    /// Cloudflare's "Just a moment...") to run its checks and go: it navigates away or replaces
    /// itself, and then `Page::solve_captcha` looks for a widget on what is left. While it
    /// waits, a reading that fails because the page is being replaced is read again; any other
    /// failed reading (a closed tab, a lost connection) is an error at once. The wait ends when
    /// the page is no longer an interstitial; a widget that is on its way after that gets
    /// [`locate_timeout`](Self::locate_timeout) in turn. The whole search never takes longer
    /// than the two timeouts together, however often the page changes between the two states.
    ///
    /// When the time is up and the page is still a challenge page, the solver fails with
    /// [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) rather than
    /// answering `None`, which would say that the page shows no captcha.
    ///
    /// 20 s by default. A page that is not an interstitial is never waited for this long. With
    /// [`Duration::ZERO`] an interstitial is not waited out: a challenge page whose widget is on
    /// its way gets the locate timeout, as any page with a widget on its way does.
    #[must_use]
    pub fn interstitial_timeout(mut self, timeout: Duration) -> Self {
        self.interstitial_timeout = timeout;
        self
    }

    /// How long the widget must stand still (the same place and size, on
    /// consecutive readings) before it is pressed. An animated or scrolling
    /// page moves a widget that was measured too early.
    #[must_use]
    pub fn settle(mut self, still_for: Duration) -> Self {
        self.settle = still_for;
        self
    }

    /// How long to wait after a press for the page to show the result.
    #[must_use]
    pub fn verify_timeout(mut self, timeout: Duration) -> Self {
        self.verify_timeout = timeout;
        self
    }

    /// How many times to press the widget at most. A widget is pressed again
    /// only when the page can show whether it cleared (it has a response field,
    /// or a [success marker](Self::success_marker) was given) and did not.
    /// Zero counts as one.
    #[must_use]
    pub fn attempts(mut self, attempts: u32) -> Self {
        self.attempts = attempts;
        self
    }

    /// The wait before the second press. It doubles for each further press,
    /// up to 8 s, and is spread by 25 percent either way so that a second try
    /// is not on a clock.
    #[must_use]
    pub fn backoff(mut self, base: Duration) -> Self {
        self.backoff = base;
        self
    }

    /// Another schedule for the waits between presses: the policy's own, its
    /// [`base_delay`](RetryPolicy::base_delay) times its
    /// [`backoff_factor`](RetryPolicy::backoff_factor) for each press, up to its
    /// [`max_delay`](RetryPolicy::max_delay), with no spread. It replaces
    /// [`backoff`](Self::backoff)'s doubling; the number of presses is still
    /// [`attempts`](Self::attempts).
    #[must_use]
    pub fn retry_policy(mut self, policy: RetryPolicy) -> Self {
        self.retry_policy = Some(policy);
        self
    }

    /// How many rounds to make at most. A round is one whole pass of the solver: find the
    /// widget, wait for it to stand still, press it up to [`attempts`](Self::attempts) times
    /// and read the page. When every press of a round was spent and the page, which could show
    /// a result, never did, the [`cooldown`](Self::cooldown) passes and the next round begins
    /// by finding the widget again: a widget that failed is often drawn anew, and another
    /// challenge may follow. The presses of all rounds are counted in [`Solved::attempts`]
    /// and in the error.
    ///
    /// One by default, a single pass. Zero counts as one. The solver runs the rounds itself;
    /// they are what [`rotate_proxy_after`](Self::rotate_proxy_after) and
    /// [`rotate_fingerprint_after`](Self::rotate_fingerprint_after) count.
    #[must_use]
    pub fn rounds(mut self, rounds: u32) -> Self {
        self.rounds = rounds;
        self
    }

    /// How long to wait between two rounds: after a round that ended without a result, and
    /// before the next one begins. Zero by default, so the next round begins at once. The
    /// solver applies it itself, and only when another round is to come.
    #[must_use]
    pub fn cooldown(mut self, wait: Duration) -> Self {
        self.cooldown = wait;
        self
    }

    /// After how many rounds in a row that ended without a result the proxy is to change.
    /// Counted from one, so zero counts as one. Never, by default.
    ///
    /// This only carries the setting. A [`Page`](crate::sb_cdp::Page) holds no proxy list and cannot change its
    /// own proxy, so the solver never rotates: the layer that owns the proxies (the stealth
    /// scraper) asks [`proxy_rotation_due`](Self::proxy_rotation_due) between rounds and
    /// rotates itself. To act between rounds, make one round for each call
    /// (`rounds(1)`) and count the rounds that failed.
    #[must_use]
    pub fn rotate_proxy_after(mut self, rounds: u32) -> Self {
        self.rotate_proxy_after = Some(rounds);
        self
    }

    /// After how many rounds in a row that ended without a result the fingerprint is to
    /// change. Counted from one, so zero counts as one. Never, by default.
    ///
    /// Like [`rotate_proxy_after`](Self::rotate_proxy_after), this only carries the setting: a
    /// [`Page`](crate::sb_cdp::Page) cannot be given another fingerprint by the solver, so the layer that does it
    /// reads [`fingerprint_rotation_due`](Self::fingerprint_rotation_due) between rounds. When
    /// both rotations are due, the stealth scraper changes the fingerprint first, as a new
    /// fingerprint is the stronger step.
    #[must_use]
    pub fn rotate_fingerprint_after(mut self, rounds: u32) -> Self {
        self.rotate_fingerprint_after = Some(rounds);
        self
    }

    /// The name of a cookie whose arrival shows that the visitor was let through, another
    /// check beside the response field, the [success marker](Self::success_marker) and the
    /// cookie the vendor sets itself (`cf_clearance` for Cloudflare). The cookie counts when it
    /// is in the browser after a press and was not before it, so a cookie left over from an
    /// earlier visit shows nothing.
    ///
    /// Naming a cookie lets the solver tell a failed press from one it cannot judge, as a
    /// success marker does: a press after which the cookie did not arrive is pressed again,
    /// and fails the call when the attempts are spent. The solver applies it itself.
    #[must_use]
    pub fn clearance_cookie(mut self, name: impl Into<String>) -> Self {
        self.clearance_cookie = Some(name.into());
        self
    }

    /// A script expression that is true once the site shows its own page or
    /// the result of the widget, such as `document.querySelector('#welcome')`.
    /// It is checked after each press, and it makes a missing response field
    /// count as a failure to retry instead of a result that cannot be seen.
    #[must_use]
    pub fn success_marker(mut self, expression: impl Into<String>) -> Self {
        self.marker = Some(expression.into());
        self
    }

    /// The pace of the pointer: how fast it travels, whether it overshoots.
    /// Seed it to make the paths reproducible.
    #[must_use]
    pub fn behavior(mut self, behavior: Behavior) -> Self {
        self.behavior = behavior;
        self
    }

    /// How many presses are allowed at most; at least one.
    #[must_use]
    pub fn attempts_allowed(&self) -> u32 {
        self.attempts.max(1)
    }

    /// How many rounds are allowed at most; at least one.
    #[must_use]
    pub fn rounds_allowed(&self) -> u32 {
        self.rounds.max(1)
    }

    /// Pointer pace configured for the solver.
    pub(super) fn pointer_behavior(&self) -> Behavior {
        self.behavior
    }

    /// How long the widget must stand still before being pressed.
    pub(super) fn settle_duration(&self) -> Duration {
        self.settle
    }

    #[cfg(test)]
    pub(super) fn locate_timeout_value(&self) -> Duration {
        self.locate_timeout
    }

    #[cfg(test)]
    pub(super) fn interstitial_timeout_value(&self) -> Duration {
        self.interstitial_timeout
    }

    #[cfg(test)]
    pub(super) fn backoff_value(&self) -> Duration {
        self.backoff
    }

    #[cfg(test)]
    pub(super) fn clearance_cookie_value(&self) -> Option<&str> {
        self.clearance_cookie.as_deref()
    }

    #[cfg(test)]
    pub(super) fn marker_value(&self) -> Option<&str> {
        self.marker.as_deref()
    }

    /// The wait between two rounds, [`Duration::ZERO`] when none was set.
    #[must_use]
    pub fn cooldown_between_rounds(&self) -> Duration {
        self.cooldown
    }

    /// How long the page is allowed to show the result of a press, as
    /// [`verify_timeout`](Self::verify_timeout) set it: 5 s by default, [`Duration::ZERO`] to
    /// not wait. The layer that waits for a solve's result itself (the stealth scraper waits for
    /// the clearance cookie) reads it here, so that one setting bounds the wait for both.
    #[must_use]
    pub fn verify_timeout_allowed(&self) -> Duration {
        self.verify_timeout
    }

    /// Whether the proxy is to change after `failed_rounds` rounds in a row that ended
    /// without a result: [`rotate_proxy_after`](Self::rotate_proxy_after) was set and the
    /// count has reached it. Always `false` when it was not set.
    #[must_use]
    pub fn proxy_rotation_due(&self, failed_rounds: u32) -> bool {
        self.rotate_proxy_after
            .is_some_and(|after| failed_rounds >= after.max(1))
    }

    /// Whether the fingerprint is to change after `failed_rounds` rounds in a row that ended
    /// without a result: [`rotate_fingerprint_after`](Self::rotate_fingerprint_after) was set
    /// and the count has reached it. Always `false` when it was not set.
    #[must_use]
    pub fn fingerprint_rotation_due(&self, failed_rounds: u32) -> bool {
        self.rotate_fingerprint_after
            .is_some_and(|after| failed_rounds >= after.max(1))
    }

    pub(super) fn poll_interval(&self, max_poll: Duration) -> Duration {
        (self.verify_timeout / 20).clamp(Duration::from_millis(5), max_poll)
    }

    pub(super) fn wait_before(
        &self,
        attempt: u32,
        fallback: impl FnOnce(Duration) -> Duration,
    ) -> Duration {
        match &self.retry_policy {
            Some(policy) => policy.delay_for_attempt(attempt as usize + 1),
            None => fallback(self.backoff),
        }
    }

    pub(super) fn locate_wait(&self, interstitial: bool, pending: bool) -> Duration {
        match (interstitial, pending) {
            (true, true) => self.interstitial_timeout.max(self.locate_timeout),
            (true, false) => self.interstitial_timeout,
            (false, _) => self.locate_timeout,
        }
    }

    pub(super) fn interstitial_elapsed(&self, elapsed: Duration) -> bool {
        elapsed >= self.interstitial_timeout
    }

    pub(super) fn locate_ceiling(&self, waited_out: bool) -> Duration {
        if waited_out {
            self.locate_timeout
                .saturating_add(self.interstitial_timeout)
        } else {
            self.locate_timeout
        }
    }

    pub(super) fn clearance_cookies(&self, kind: Captcha) -> Vec<&str> {
        kind.clearance_cookie()
            .into_iter()
            .chain(self.clearance_cookie.as_deref())
            .collect()
    }

    pub(super) fn marker_probe(&self) -> Option<String> {
        self.marker
            .as_deref()
            .map(|expression| format!("!!({expression})"))
    }

    pub(super) fn verify_window(&self, fields: u32, unverified_cap: Duration) -> (bool, Duration) {
        let verifiable = fields > 0 || self.marker.is_some() || self.clearance_cookie.is_some();
        let wait = if verifiable {
            self.verify_timeout
        } else {
            self.verify_timeout.min(unverified_cap)
        };
        (verifiable, wait)
    }

    pub(super) fn verify_failure_reason(
        &self,
        fields: u32,
        wait: Duration,
        widget_shown: bool,
    ) -> String {
        let mut reason = if fields > 0 {
            format!("the response field stayed empty for {wait:.1?} after the press")
        } else if self.marker.is_some() {
            format!("the success marker stayed false for {wait:.1?} after the press")
        } else {
            let name = self.clearance_cookie.as_deref().unwrap_or_default();
            format!("the clearance cookie {name} did not arrive within {wait:.1?} after the press")
        };
        if widget_shown {
            reason.push_str("; the widget is still shown");
        }
        reason
    }
}

/// What `Page::solve_captcha_with` did to a widget.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Solved {
    /// The widget that was pressed.
    pub captcha: Captcha,
    /// How many times it was pressed, in all rounds; zero when it was already clear.
    pub attempts: u32,
    /// How many rounds the call made: one, unless a round ended without a result and
    /// [`SolveOptions::rounds`] allowed another.
    pub rounds: u32,
    /// What showed it cleared, or `None` when nothing the solver can read did:
    /// the widget was pressed once and the result cannot be seen from outside
    /// (a frame from another origin, with no response field on the page).
    pub evidence: Option<Evidence>,
    /// How long the call took, from the first reading to the verdict.
    pub elapsed: Duration,
}

/// A sentence about what was done and what showed it worked, such as
/// `cleared after 1 press: the response field holds a token`.
impl fmt::Display for Solved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let presses = if self.attempts == 1 {
            "1 press".to_owned()
        } else {
            format!("{} presses", self.attempts)
        };
        match self.evidence {
            Some(evidence) if self.attempts == 0 => write!(f, "already clear: {evidence}"),
            Some(evidence) => write!(f, "cleared after {presses}: {evidence}"),
            None => write!(
                f,
                "pressed ({presses}); nothing on the page shows whether it cleared"
            ),
        }
    }
}

impl fmt::Display for Captcha {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Turnstile => "Cloudflare Turnstile",
            Self::Recaptcha => "reCAPTCHA",
            Self::Hcaptcha => "hCaptcha",
            Self::FriendlyCaptcha => "Friendly Captcha",
            Self::DataDome => "DataDome",
        })
    }
}
