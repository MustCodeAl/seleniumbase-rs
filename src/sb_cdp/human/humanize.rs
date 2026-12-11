//! Humanization helpers for input timing and pointer movement.
//!
//! These utilities produce human-like mouse paths and keystroke delays so
//! automated interactions do not exhibit the perfectly-linear, zero-latency
//! signatures that bot detectors look for. They are deterministic when seeded,
//! which keeps tests reproducible.
//!
//! # Example
//!
//! ```rust
//! use seleniumbase_rs::sb_cdp::human::humanize::{bezier_mouse_path, Point};
//!
//! let path = bezier_mouse_path(Point::new(0.0, 0.0), Point::new(100.0, 40.0), 16, 7);
//! assert_eq!(path.len(), 16);
//! assert_eq!(path[0], Point::new(0.0, 0.0));
//! ```

pub use super::super::types::Point;

/// `SplitMix64` Weyl sequence increment and avalanche multipliers/shifts.
const SPLITMIX64_INCREMENT: u64 = 0x9E37_79B9_7F4A_7C15;
const SPLITMIX64_MIX1: u64 = 0xBF58_476D_1CE4_E5B9;
const SPLITMIX64_MIX2: u64 = 0x94D0_49BB_1331_11EB;
const SPLITMIX64_SHIFT1: u32 = 30;
const SPLITMIX64_SHIFT2: u32 = 27;
const SPLITMIX64_SHIFT3: u32 = 31;
/// Upper 53 bits of a `u64` map uniformly onto IEEE-754 `f64` in `[0.0, 1.0)`.
const F64_SIGNIFICAND_SHIFT: u32 = 11;
const F64_SIGNIFICAND_SCALE: f64 = 9_007_199_254_740_992.0_f64;
const BEZIER_JITTER_LIMIT: f64 = 0.25;
const BEZIER_FIRST_CONTROL: f64 = 0.3;
const BEZIER_SECOND_CONTROL: f64 = 0.7;

/// A small deterministic PRNG (`SplitMix64`) used for jitter.
#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
}

impl Rng {
    /// Creates a deterministic PRNG seeded with `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed ^ SPLITMIX64_INCREMENT,
        }
    }

    /// Returns the next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(SPLITMIX64_INCREMENT);
        let mut mixed = self.state;
        mixed = (mixed ^ (mixed >> SPLITMIX64_SHIFT1)).wrapping_mul(SPLITMIX64_MIX1);
        mixed = (mixed ^ (mixed >> SPLITMIX64_SHIFT2)).wrapping_mul(SPLITMIX64_MIX2);
        mixed ^ (mixed >> SPLITMIX64_SHIFT3)
    }

    /// Returns an index in `0..len`, or `0` when `len` is `0`.
    ///
    /// The 64 random bits are reduced with a modulo, whose bias is far below
    /// anything observable for the small tables this is meant for.
    fn index(&mut self, len: usize) -> usize {
        let Some(bound) = u64::try_from(len).ok().filter(|bound| *bound > 0) else {
            return 0;
        };
        usize::try_from(self.next_u64() % bound).unwrap_or(0)
    }

    /// Picks one element of `items`, uniformly.
    ///
    /// Repeat an element to weight it. An empty array is rejected when the
    /// code is compiled, so this cannot panic at run time.
    ///
    /// ```
    /// use seleniumbase_rs::sb_cdp::human::humanize::Rng;
    ///
    /// let mut rng = Rng::new(7);
    /// let colour = rng.pick(&["red", "green", "blue"]);
    /// assert!(["red", "green", "blue"].contains(colour));
    /// ```
    pub fn pick<'a, T, const N: usize>(&mut self, items: &'a [T; N]) -> &'a T {
        const { assert!(N > 0, "cannot pick from an empty array") };
        &items[self.index(N)]
    }

    /// Returns a float in `[0.0, 1.0)`.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "upper 53 bits fit exactly in an IEEE-754 f64 significand"
    )]
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> F64_SIGNIFICAND_SHIFT) as f64 / F64_SIGNIFICAND_SCALE
    }

    /// Returns a float in `[min, max)`.
    pub fn range(&mut self, min: f64, max: f64) -> f64 {
        min + (max - min) * self.next_f64()
    }

    /// Returns `true` with probability `probability` (clamped to `0.0..=1.0`).
    pub fn chance(&mut self, probability: f64) -> bool {
        self.next_f64() < probability.clamp(0.0, 1.0)
    }

    /// Returns a normally distributed float with mean `mean` and standard
    /// deviation `sigma`, drawn with `rand_distr`'s [`StandardNormal`]
    /// (ziggurat) from this generator's stream.
    ///
    /// [`StandardNormal`]: rand_distr::StandardNormal
    pub fn gaussian(&mut self, mean: f64, sigma: f64) -> f64 {
        let standard: f64 = rand_distr::Distribution::sample(&rand_distr::StandardNormal, self);
        mean + sigma * standard
    }

    /// A generator seeded from the operating system's randomness.
    ///
    /// This is for variety, not secrecy: the stream is not suitable for keys.
    #[must_use]
    pub fn from_entropy() -> Self {
        use ring::rand::SecureRandom as _;
        let mut bytes = [0_u8; 8];
        // If the system source fails, fall back to the clock rather than panic.
        if ring::rand::SystemRandom::new().fill(&mut bytes).is_err() {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos());
            #[expect(
                clippy::cast_possible_truncation,
                reason = "fallback seed only needs low 64 bits of current timestamp"
            )]
            return Self::new(nanos as u64);
        }
        Self::new(u64::from_le_bytes(bytes))
    }
}

/// The generator as a `rand` source, so `rand` and `rand_distr` can draw from
/// its stream; it cannot fail.
impl rand::TryRng for Rng {
    type Error = std::convert::Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        // Use the upper half because SplitMix64 high bits avoid low-bit linear artifacts.
        Ok((self.next_u64() >> u32::BITS) as u32)
    }

    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        Ok(self.next_u64())
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        for chunk in dst.chunks_mut(size_of::<u64>()) {
            let bytes = self.next_u64().to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
        Ok(())
    }
}

/// Generates a cubic Bézier mouse path from `start` to `end`.
///
/// Two control points are derived from the endpoints with seeded jitter so the
/// arc looks natural. Returns exactly `steps` points (>= 2) including both
/// endpoints.
#[must_use]
pub fn bezier_mouse_path(start: Point, end: Point, steps: u32, seed: u64) -> Vec<Point> {
    let steps = steps.max(2);
    let mut rng = Rng::new(seed);

    let dx = end.x - start.x;
    let dy = end.y - start.y;
    // Offset control points perpendicular-ish to the travel direction.
    let jitter = |rng: &mut Rng| rng.range(-BEZIER_JITTER_LIMIT, BEZIER_JITTER_LIMIT);
    let control1 = Point::new(
        start.x + dx * BEZIER_FIRST_CONTROL + dy * jitter(&mut rng),
        start.y + dy * BEZIER_FIRST_CONTROL - dx * jitter(&mut rng),
    );
    let control2 = Point::new(
        start.x + dx * BEZIER_SECOND_CONTROL + dy * jitter(&mut rng),
        start.y + dy * BEZIER_SECOND_CONTROL - dx * jitter(&mut rng),
    );

    let mut path = Vec::with_capacity(usize::try_from(steps).unwrap_or(2));
    for step in 0..steps {
        let param = f64::from(step) / f64::from(steps - 1);
        let inv = 1.0 - param;
        // Cubic Bézier.
        let px = inv * inv * inv * start.x
            + 3.0 * inv * inv * param * control1.x
            + 3.0 * inv * param * param * control2.x
            + param * param * param * end.x;
        let py = inv * inv * inv * start.y
            + 3.0 * inv * inv * param * control1.y
            + 3.0 * inv * param * param * control2.y
            + param * param * param * end.y;
        if step == 0 {
            path.push(start);
        } else if step == steps - 1 {
            path.push(end);
        } else {
            path.push(Point::new(px, py));
        }
    }
    path
}

/// Produces a per-character keystroke delay (milliseconds) for `text`.
///
/// Delays vary between `min_ms` and `max_ms`, with a small extra pause after
/// whitespace to mimic natural typing cadence.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "human keystroke intervals in milliseconds are small non-negative integers"
)]
pub fn keystroke_delays(text: &str, min_ms: u64, max_ms: u64, seed: u64) -> Vec<u64> {
    let (min_ms, max_ms) = if min_ms <= max_ms {
        (min_ms, max_ms)
    } else {
        (max_ms, min_ms)
    };
    let mut rng = Rng::new(seed);
    text.chars()
        .map(|ch| {
            let base = rng.range(min_ms as f64, max_ms as f64);
            let extra = if ch.is_whitespace() {
                rng.range(0.0, (max_ms - min_ms) as f64)
            } else {
                0.0
            };
            (base + extra).round() as u64
        })
        .collect()
}

/// Returns a single humanized delay in `[min_ms, max_ms]`.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "human keystroke intervals in milliseconds are small non-negative integers"
)]
pub fn keystroke_delay(min_ms: u64, max_ms: u64, seed: u64) -> u64 {
    let (min_ms, max_ms) = if min_ms <= max_ms {
        (min_ms, max_ms)
    } else {
        (max_ms, min_ms)
    };
    let mut rng = Rng::new(seed);
    rng.range(min_ms as f64, max_ms as f64).round() as u64
}

#[cfg(test)]
mod tests {
    use crate::sb_cdp::human::humanize::*;

    #[test]
    fn path_keeps_endpoints_and_count() {
        let start = Point::new(10.0, 20.0);
        let end = Point::new(200.0, 90.0);
        let path = bezier_mouse_path(start, end, 20, 42);
        assert_eq!(path.len(), 20);
        assert_eq!(path[0], start);
        assert_eq!(path[19], end);
    }

    #[test]
    fn path_is_deterministic_for_seed() {
        let first = bezier_mouse_path(Point::new(0.0, 0.0), Point::new(50.0, 50.0), 10, 7);
        let second = bezier_mouse_path(Point::new(0.0, 0.0), Point::new(50.0, 50.0), 10, 7);
        assert_eq!(first, second);
    }

    #[test]
    fn keystroke_delays_within_bounds() {
        let delays = keystroke_delays("hello world", 40, 180, 99);
        assert_eq!(delays.len(), "hello world".chars().count());
        for delay in &delays {
            assert!(*delay >= 40 && *delay <= 180 + (180 - 40));
        }
    }

    #[test]
    fn keystroke_delay_handles_swapped_bounds() {
        let delay = keystroke_delay(180, 40, 1);
        assert!((40..=180).contains(&delay));
    }

    #[test]
    fn next_u64_is_deterministic_for_seed() {
        let mut rng_a = Rng::new(5);
        let mut rng_b = Rng::new(5);
        let first: Vec<u64> = (0..8).map(|_| rng_a.next_u64()).collect();
        let second: Vec<u64> = (0..8).map(|_| rng_b.next_u64()).collect();
        assert_eq!(first, second);
        assert_ne!(first[0], first[1], "the stream must advance");
    }

    #[test]
    fn pick_reaches_every_element_and_nothing_else() {
        let items = ["a", "b", "c", "d"];
        let mut rng = Rng::new(11);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..200 {
            seen.insert(*rng.pick(&items));
        }
        assert_eq!(seen.len(), items.len());
    }

    #[test]
    fn pick_is_deterministic_for_seed() {
        let items = [1, 2, 3, 4, 5, 6, 7, 8];
        let draw = |seed| -> Vec<i32> {
            let mut rng = Rng::new(seed);
            (0..16).map(|_| *rng.pick(&items)).collect()
        };
        assert_eq!(draw(3), draw(3));
        assert_ne!(draw(3), draw(4));
    }

    #[test]
    fn pick_handles_edge_seeds_and_a_single_element() {
        for seed in [0, 1, u64::MAX] {
            let mut rng = Rng::new(seed);
            assert_eq!(*rng.pick(&[42]), 42);
            assert!([1, 2, 3].contains(rng.pick(&[1, 2, 3])));
        }
    }

    #[test]
    fn gaussian_has_the_requested_mean_and_spread_and_is_seeded() {
        let draw = |seed| -> Vec<f64> {
            let mut rng = Rng::new(seed);
            (0..20_000).map(|_| rng.gaussian(50.0, 8.0)).collect()
        };
        let values = draw(21);
        #[expect(
            clippy::cast_precision_loss,
            reason = "test draws 20_000 samples, exact in f64"
        )]
        let count = values.len() as f64;
        let mean = values.iter().sum::<f64>() / count;
        let deviation = (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / count).sqrt();
        assert!((mean - 50.0).abs() < 0.3, "mean {mean}");
        assert!((deviation - 8.0).abs() < 0.3, "deviation {deviation}");
        // About 68% within one sigma, as a bell curve has.
        #[expect(
            clippy::cast_precision_loss,
            reason = "sample count is <= 20_000, exact in f64"
        )]
        let within = values.iter().filter(|v| (**v - 50.0).abs() < 8.0).count() as f64;
        assert!((within / count - 0.6827).abs() < 0.02, "{}", within / count);
        assert!(values.iter().all(|v| v.is_finite()));
        assert_eq!(draw(21), values);
        assert_ne!(draw(22), values);
    }

    #[test]
    fn the_generator_serves_rand_with_its_own_stream() {
        use rand::Rng as _;
        let mut ours = Rng::new(13);
        let mut theirs = Rng::new(13);
        assert_eq!(rand::Rng::next_u64(&mut theirs), ours.next_u64());
        let expected = ours.next_u64().to_le_bytes();
        let mut bytes = [0_u8; 5];
        theirs.fill_bytes(&mut bytes);
        assert_eq!(bytes, expected[..5]);
    }

    #[test]
    fn index_of_an_empty_range_is_zero() {
        let mut rng = Rng::new(9);
        assert_eq!(rng.index(0), 0);
        assert_eq!(rng.index(1), 0);
    }
}
