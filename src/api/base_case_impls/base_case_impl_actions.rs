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

        if (self.session.pure_cdp_page().is_some() || self.session.has_devtools_channel())
            && let Some((left, top, width, height)) = rect
        {
            // Aim slightly off-center inside the element bounds to avoid robotic exact-center clicks.
            let pad_x = (width * HUMAN_CLICK_JITTER_RATIO).min(HUMAN_CLICK_MAX_JITTER_PX);
            let pad_y = (height * HUMAN_CLICK_JITTER_RATIO).min(HUMAN_CLICK_MAX_JITTER_PX);
            let target_x = left + width / 2.0 + rng.range(-pad_x, pad_x);
            let target_y = top + height / 2.0 + rng.range(-pad_y, pad_y);
            let target = Point::new(target_x, target_y);

            let start = Point::new(
                (target.x + rng.range(-HUMAN_CLICK_START_OFFSET_PX, HUMAN_CLICK_START_OFFSET_PX))
                    .max(0.0),
                (target.y + rng.range(-HUMAN_CLICK_START_OFFSET_PX, HUMAN_CLICK_START_OFFSET_PX))
                    .max(0.0),
            );

            let dist = ((target.x - start.x).powi(2) + (target.y - start.y).powi(2)).sqrt();
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a small positive number of milliseconds or steps, rounded")]
            let steps = ((dist / HUMAN_CLICK_PX_PER_STEP).round() as u32)
                .clamp(HUMAN_CLICK_MIN_STEPS, HUMAN_CLICK_MAX_STEPS);
            let seed = rng.next_u64();
            let path = bezier_mouse_path(start, target, steps, seed);

            for point in path {
                if let Err(error) = self.dispatch_mouse("mouseMoved", point.x, point.y, 0).await {
                    tracing::debug!(%error, "human_click mouseMoved event failed");
                }
                #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a small positive number of milliseconds or steps, rounded")]
                let step_ms = rng
                    .range(HUMAN_CLICK_STEP_MS_RANGE.0, HUMAN_CLICK_STEP_MS_RANGE.1)
                    .round() as u64;
                tokio::time::sleep(Duration::from_millis(step_ms)).await;
            }

            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a small positive number of milliseconds or steps, rounded")]
            let rest_ms = rng
                .range(HUMAN_CLICK_REST_MS_RANGE.0, HUMAN_CLICK_REST_MS_RANGE.1)
                .round() as u64;
            tokio::time::sleep(Duration::from_millis(rest_ms)).await;

            if let Err(error) = self.dispatch_mouse("mousePressed", target.x, target.y, 1).await {
                tracing::debug!(%error, "human_click mousePressed event failed");
            }

            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a small positive number of milliseconds or steps, rounded")]
            let dwell_ms = rng
                .range(HUMAN_CLICK_DWELL_MS_RANGE.0, HUMAN_CLICK_DWELL_MS_RANGE.1)
                .round() as u64;
            tokio::time::sleep(Duration::from_millis(dwell_ms)).await;

            if let Err(error) = self.dispatch_mouse("mouseReleased", target.x, target.y, 0).await {
                tracing::debug!(%error, "human_click mouseReleased event failed");
            }
        }

        // Complete click via session element to ensure click listeners fire on all engines
        self.session.click(selector).await?;
        Ok(())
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
