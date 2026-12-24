// Behavioral human-like interactions for `BaseCase`.
// Included in `base_case.rs`.

use crate::sb_cdp::human::humanize::{bezier_mouse_path, keystroke_delays, Point, Rng};

const HUMAN_CLICK_JITTER_RATIO: f64 = 0.15;
const HUMAN_CLICK_MAX_JITTER_PX: f64 = 5.0;
const HUMAN_CLICK_START_OFFSET_PX: f64 = 150.0;
const HUMAN_CLICK_PX_PER_STEP: f64 = 12.0;
const HUMAN_CLICK_MIN_STEPS: u32 = 12;
const HUMAN_CLICK_MAX_STEPS: u32 = 30;
const HUMAN_CLICK_STEP_MS_RANGE: (f64, f64) = (8.0, 16.0);
const HUMAN_CLICK_REST_MS_RANGE: (f64, f64) = (40.0, 90.0);
const HUMAN_CLICK_DWELL_MS_RANGE: (f64, f64) = (50.0, 110.0);
const HUMAN_TYPE_MIN_DELAY_MS: u64 = 50;
const HUMAN_TYPE_MAX_DELAY_MS: u64 = 120;

impl BaseCase {
    /// Clicks the element selected by `selector` using randomized curved
    /// Bézier pointer movement and human-like click timing.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`] if no element matches `selector`,
    /// or a CDP protocol error if the interaction commands fail.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::BaseCase;
    ///
    /// # async fn demo(mut sb: BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// sb.human_click("#submit-btn").await?;
    /// # Ok(())
    /// # }
    /// ```
    #[instrument(skip(self, selector))]
    pub async fn human_click(
        &mut self,
        selector: impl Into<Selector>,
    ) -> Result<(), SeleniumBaseError> {
        self.human_click_inner(&selector.into()).await
    }

    /// Inner implementation of `human_click`.
    async fn human_click_inner(&mut self, css: &Selector) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.record_selector("human_click", css, None);
        self.await_ready(css, Ready::Clickable).await?;
        self.demo_highlight(css).await?;

        // Query element position on page for realistic pointer targeting
        let script = format!(
            r#"(function() {{
                var el = document.querySelector({0});
                if (!el) return null;
                if (el.scrollIntoViewIfNeeded) el.scrollIntoViewIfNeeded(true);
                else el.scrollIntoView({{ block: 'center', inline: 'center' }});
                var r = el.getBoundingClientRect();
                return [r.left, r.top, r.width, r.height];
            }})()"#,
            quote(css.as_str())
        );

        let rect = match self.execute_script(&script).await {
            Ok(val) => {
                let arr = val.as_array();
                arr.and_then(|arr| {
                    if arr.len() == 4 {
                        Some((arr[0].as_f64()?, arr[1].as_f64()?, arr[2].as_f64()?, arr[3].as_f64()?))
                    } else {
                        None
                    }
                })
            }
            Err(error) => {
                tracing::debug!(%error, "human_click rect script failed; falling back to WebDriver click");
                None
            }
        };

        let mut rng = Rng::from_entropy();

        if let Some(rect_bounds) = rect {
            let (target, path) = build_human_click_path(rect_bounds, &mut rng);
            if self.session.pure_cdp_page().is_some() || self.session.has_devtools_channel() {
                self.dispatch_human_click_cdp(target, &path, &mut rng).await;
            } else {
                self.dispatch_human_move_webdriver(&path, &mut rng).await;
            }
        }

        // Complete click via session element to ensure click listeners fire on all engines
        self.session.click(selector).await?;
        Ok(())
    }

    /// Dispatches Bézier pointer moves and press/release events via CDP.
    async fn dispatch_human_click_cdp(&self, target: Point, path: &[Point], rng: &mut Rng) {
        for point in path {
            if let Err(error) = self.dispatch_mouse("mouseMoved", point.x, point.y, 0).await {
                tracing::debug!(%error, "human_click mouseMoved event failed");
            }
            let step_ms = rng_u64(rng, HUMAN_CLICK_STEP_MS_RANGE);
            tokio::time::sleep(Duration::from_millis(step_ms)).await;
        }

        let rest_ms = rng_u64(rng, HUMAN_CLICK_REST_MS_RANGE);
        tokio::time::sleep(Duration::from_millis(rest_ms)).await;

        if let Err(error) = self
            .dispatch_mouse("mousePressed", target.x, target.y, 1)
            .await
        {
            tracing::debug!(%error, "human_click mousePressed event failed");
        }

        let dwell_ms = rng_u64(rng, HUMAN_CLICK_DWELL_MS_RANGE);
        tokio::time::sleep(Duration::from_millis(dwell_ms)).await;

        if let Err(error) = self
            .dispatch_mouse("mouseReleased", target.x, target.y, 0)
            .await
        {
            tracing::debug!(%error, "human_click mouseReleased event failed");
        }
    }

    /// Dispatches Bézier pointer moves via W3C WebDriver `ActionChain` for
    /// non-CDP engines (Firefox, Safari, or WebDriver without DevTools),
    /// logging driver refusals at `debug!` without blocking the final click.
    async fn dispatch_human_move_webdriver(&self, path: &[Point], rng: &mut Rng) {
        let driver = match self.session.webdriver() {
            Ok(driver) => driver,
            Err(error) => {
                tracing::debug!(
                    %error,
                    "human_click WebDriver session unavailable; skipping ActionChain move"
                );
                return;
            }
        };
        let step_ms = rng_u64(rng, HUMAN_CLICK_STEP_MS_RANGE);
        let rest_ms = rng_u64(rng, HUMAN_CLICK_REST_MS_RANGE);
        let mut chain = driver.action_chain_with_delay(None, Some(Duration::from_millis(step_ms)));
        for point in path {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "viewport coordinates are finite screen positions that fit in i64"
            )]
            let (x, y) = (point.x.round() as i64, point.y.round() as i64);
            chain = chain.move_to(x, y);
        }
        if let Err(error) = chain.perform().await {
            tracing::debug!(%error, "human_click WebDriver ActionChain move failed");
            return;
        }
        tokio::time::sleep(Duration::from_millis(rest_ms)).await;
    }

    /// Types `text` character by character with human-like inter-keystroke intervals
    /// (e.g. 50-120ms with natural jitter).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::ElementNotFound`] if no element matches `selector`,
    /// or a WebDriver / CDP error if typing fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use seleniumbase_rs::BaseCase;
    ///
    /// # async fn demo(mut sb: BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    /// sb.human_type("#username", "admin").await?;
    /// # Ok(())
    /// # }
    /// ```
    #[instrument(skip(self, selector, text))]
    pub async fn human_type(
        &mut self,
        selector: impl Into<Selector>,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        self.human_type_inner(&selector.into(), text).await
    }

    /// Inner implementation of `human_type`.
    async fn human_type_inner(
        &mut self,
        css: &Selector,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        let selector = shadow_find::checked(css)?;
        self.record_selector("human_type", css, Some(text));
        let elem = self.session.find(selector).await?;
        elem.click().await?;

        let mut rng = Rng::from_entropy();
        let seed = rng.next_u64();
        let delays = keystroke_delays(text, HUMAN_TYPE_MIN_DELAY_MS, HUMAN_TYPE_MAX_DELAY_MS, seed);

        for (ch, delay_ms) in text.chars().zip(delays) {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            elem.send_keys(&ch.to_string()).await?;
        }

        Ok(())
    }
}

fn rng_u64(rng: &mut Rng, range: (f64, f64)) -> u64 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small positive number of milliseconds, rounded"
    )]
    {
        rng.range(range.0, range.1).round() as u64
    }
}

fn build_human_click_path(rect: (f64, f64, f64, f64), rng: &mut Rng) -> (Point, Vec<Point>) {
    let (left, top, width, height) = rect;
    // Aim slightly off-center inside the element bounds to avoid robotic exact-center clicks.
    let pad_x = (width * HUMAN_CLICK_JITTER_RATIO).min(HUMAN_CLICK_MAX_JITTER_PX);
    let pad_y = (height * HUMAN_CLICK_JITTER_RATIO).min(HUMAN_CLICK_MAX_JITTER_PX);
    let target = Point::new(
        left + width / 2.0 + rng.range(-pad_x, pad_x),
        top + height / 2.0 + rng.range(-pad_y, pad_y),
    );
    let start = Point::new(
        (target.x + rng.range(-HUMAN_CLICK_START_OFFSET_PX, HUMAN_CLICK_START_OFFSET_PX)).max(0.0),
        (target.y + rng.range(-HUMAN_CLICK_START_OFFSET_PX, HUMAN_CLICK_START_OFFSET_PX)).max(0.0),
    );
    let dist = ((target.x - start.x).powi(2) + (target.y - start.y).powi(2)).sqrt();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small positive number of steps, rounded"
    )]
    let steps = ((dist / HUMAN_CLICK_PX_PER_STEP).round() as u32)
        .clamp(HUMAN_CLICK_MIN_STEPS, HUMAN_CLICK_MAX_STEPS);
    let seed = rng.next_u64();
    let path = bezier_mouse_path(start, target, steps, seed);
    (target, path)
}

#[cfg(test)]
mod tests_actions {
    use super::*;
    use crate::base::config::Browser;
    use crate::common::webdriver_mock::{MockWebDriver, Reply, element};
    use serde_json::json;

    #[tokio::test]
    async fn human_click_uses_webdriver_action_chain_on_non_cdp_browsers() {
        let mock = MockWebDriver::start(json!({ "browserName": "firefox" }), |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/element") => Reply::Value(element("btn-1")),
                ("POST", "/elements") => Reply::Value(json!([element("btn-1")])),
                ("GET", "/element/btn-1/displayed") => Reply::Value(json!(true)),
                ("GET", "/element/btn-1/enabled") => Reply::Value(json!(true)),
                ("POST", "/execute/sync") => {
                    let is_rect = req.body["script"]
                        .as_str()
                        .is_some_and(|s| s.contains("getBoundingClientRect"));
                    if is_rect {
                        Reply::Value(json!([100.0, 200.0, 80.0, 30.0]))
                    } else {
                        Reply::Value(json!({ "__sbrs": "ok", "el": element("btn-1") }))
                    }
                }
                _ => Reply::Value(Value::Null),
            }
        });
        let mut config = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .webdriver_url(mock.url())
            .build()
            .expect("valid config");
        config.session.auto_start_driver = false;
        let mut sb = BaseCase::new(config).await.expect("connect");

        sb.human_click("#btn").await.expect("human_click succeeds");
        let actions = mock.requests("/actions");
        assert_eq!(actions.len(), 1);
        let pointer_actions = actions[0].body["actions"]
            .as_array()
            .and_then(|arr| arr.iter().find(|src| src["type"] == "pointer"))
            .and_then(|src| src["actions"].as_array())
            .expect("pointer action source");
        assert!(pointer_actions.len() >= HUMAN_CLICK_MIN_STEPS as usize);
        assert!(
            pointer_actions
                .iter()
                .all(|act| act["type"] == "pointerMove")
        );
        assert_eq!(mock.requests("/element/btn-1/click").len(), 1);
    }

    #[tokio::test]
    async fn human_click_still_clicks_if_webdriver_action_chain_is_refused() {
        let mock = MockWebDriver::start(json!({ "browserName": "Safari" }), |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/element") => Reply::Value(element("btn-2")),
                ("POST", "/elements") => Reply::Value(json!([element("btn-2")])),
                ("GET", "/element/btn-2/displayed") => Reply::Value(json!(true)),
                ("GET", "/element/btn-2/enabled") => Reply::Value(json!(true)),
                ("POST", "/execute/sync") => {
                    let is_rect = req.body["script"]
                        .as_str()
                        .is_some_and(|s| s.contains("getBoundingClientRect"));
                    if is_rect {
                        Reply::Value(json!([10.0, 20.0, 40.0, 20.0]))
                    } else {
                        Reply::Value(json!({ "__sbrs": "ok", "el": element("btn-2") }))
                    }
                }
                ("POST", "/actions") => Reply::Error(500, "unsupported operation"),
                _ => Reply::Value(Value::Null),
            }
        });
        let mut config = BrowserConfig::builder()
            .browser(Browser::Safari)
            .webdriver_url(mock.url())
            .build()
            .expect("valid config");
        config.session.auto_start_driver = false;
        let mut sb = BaseCase::new(config).await.expect("connect");

        sb.human_click("#btn")
            .await
            .expect("final click still succeeds");
        assert_eq!(mock.requests("/actions").len(), 1);
        assert_eq!(mock.requests("/element/btn-2/click").len(), 1);
    }
}
