//! Pure-CPU micro-benchmarks for `seleniumbase-rs` core hot paths, run with `divan`.
//!
//! ```text
//! cargo bench --bench cpu
//! ```
//!
//! No browser, WebDriver server, or network access is required. Covers selector
//! classification and XPath/Shadow DOM rewriting, humanizer mouse trajectories and
//! keystroke timing plans, page URL validation/normalization, and terminal/error
//! text sanitization.

use std::hint::black_box;

use divan::Bencher;

fn main() {
    divan::main();
}

/// Selector classification, validation, `:contains()` rewriting, and `::shadow` splitting.
mod selectors {
    use std::str::FromStr as _;

    use seleniumbase_rs::Selector;
    use seleniumbase_rs::utils::shadow::{is_shadow_selector, shadow_chain};

    use super::{Bencher, black_box};

    #[divan::bench]
    fn classify_css(bencher: Bencher) {
        bencher.bench_local(|| Selector::from(black_box("form#login-form > input[name='email']")));
    }

    #[divan::bench]
    fn classify_xpath(bencher: Bencher) {
        bencher.bench_local(|| {
            Selector::from(black_box(
                "//table[@id='orders']//tr[td[contains(normalize-space(.), 'Paid')]]/td[3]",
            ))
        });
    }

    #[divan::bench]
    fn classify_link_text(bencher: Bencher) {
        bencher.bench_local(|| Selector::from(black_box("link=Documentation & API Reference")));
    }

    #[divan::bench]
    fn classify_and_rewrite_contains(bencher: Bencher) {
        bencher.bench_local(|| {
            let selector = Selector::from(black_box("button.primary:contains(\"Sign in\")"));
            selector.lookup_form().into_owned()
        });
    }

    #[divan::bench]
    fn classify_and_split_shadow(bencher: Bencher) {
        bencher.bench_local(|| {
            let raw = black_box("my-app ::shadow settings-panel ::shadow button.save");
            let selector = Selector::from_str(raw).expect("valid shadow selector");
            let crosses = is_shadow_selector(selector.as_str());
            let chain = shadow_chain(selector.as_str()).expect("valid shadow chain");
            (crosses, chain)
        });
    }
}

/// Humanizer pointer trajectories (minimum-jerk Bezier + tremor + overshoot) and keystroke plans.
mod humanizer {
    use seleniumbase_rs::sb_cdp::Point;
    use seleniumbase_rs::sb_cdp::human::{Behavior, Humanizer};

    use super::{Bencher, black_box};

    #[divan::bench]
    fn mouse_trajectory_short(bencher: Bencher) {
        let behavior = Behavior::builder()
            .seed(42)
            .overshoot(0.0)
            .build()
            .expect("valid behavior");
        let mut humanizer = Humanizer::new(behavior);
        let from = Point::new(120.0, 140.0);
        let to = Point::new(260.0, 210.0);
        bencher
            .bench_local(|| humanizer.mouse_path(black_box(from), black_box(to), black_box(48.0)));
    }

    #[divan::bench]
    fn mouse_trajectory_long_with_overshoot(bencher: Bencher) {
        let behavior = Behavior::builder()
            .seed(1337)
            .overshoot(1.0)
            .build()
            .expect("valid behavior");
        let mut humanizer = Humanizer::new(behavior);
        let from = Point::new(40.0, 60.0);
        let to = Point::new(1180.0, 720.0);
        bencher
            .bench_local(|| humanizer.mouse_path(black_box(from), black_box(to), black_box(24.0)));
    }

    #[divan::bench]
    fn keystroke_timing_plan(bencher: Bencher) {
        let behavior = Behavior::builder()
            .typing_wpm(65.0)
            .typo_rate(0.08)
            .seed(2026)
            .build()
            .expect("valid behavior");
        let mut humanizer = Humanizer::new(behavior);
        let sample = "Hello, world! Benchmarking realistic typing rhythm and typo recovery.";
        bencher.bench_local(|| humanizer.typing_plan(black_box(sample)));
    }
}

/// Page URL detection, validation, scheme normalization, and equivalence checks.
mod urls {
    use seleniumbase_rs::utils::urls::{
        is_same_page_url, looks_like_a_page_url, normalize_page_url,
    };

    use super::{Bencher, black_box};

    #[divan::bench]
    fn normalize_full_https_url(bencher: Bencher) {
        bencher.bench_local(|| {
            normalize_page_url(black_box(
                "https://seleniumbase.io/demo_page?utm_source=bench#top",
            ))
        });
    }

    #[divan::bench]
    fn normalize_bare_host(bencher: Bencher) {
        bencher.bench_local(|| normalize_page_url(black_box("seleniumbase.io/simple/login")));
    }

    #[divan::bench]
    fn reject_invalid_url_inputs(bencher: Bencher) {
        let inputs = [
            "/tmp/local/index.html",
            "javascript:alert(1)",
            "ftp://files.example.com/archive.tar.gz",
            "   ",
        ];
        bencher.bench_local(|| {
            let mut rejected = 0_usize;
            for raw in black_box(&inputs) {
                if !looks_like_a_page_url(raw) && normalize_page_url(raw).is_err() {
                    rejected += 1;
                }
            }
            rejected
        });
    }

    #[divan::bench]
    fn compare_same_page_urls(bencher: Bencher) {
        bencher.bench_local(|| {
            is_same_page_url(
                black_box("HTTPS://Example.com/shop/cart/?a=1"),
                black_box("https://example.com/shop/cart?a=1"),
            )
        });
    }
}

/// Control-character sanitization, ANSI escape stripping, and structured error formatting.
mod sanitize {
    use seleniumbase_rs::SeleniumBaseError;
    use seleniumbase_rs::common::color::{Style, sanitize, strip_ansi};

    use super::{Bencher, black_box};

    const CLEAN_DIAGNOSTIC: &str =
        "element not found: button[data-testid='checkout-submit'] after waiting 10.0s on page";
    const HOSTILE_PAYLOAD: &str =
        "Server error: \x1b]52;c;SGVsbG8=\x07\x1b[31;1mInjected Title\x1b[0m\r\x00\x08\n\tline two";

    #[divan::bench]
    fn sanitize_clean_text(bencher: Bencher) {
        bencher.bench_local(|| sanitize(black_box(CLEAN_DIAGNOSTIC)));
    }

    #[divan::bench]
    fn sanitize_control_sequences(bencher: Bencher) {
        bencher.bench_local(|| sanitize(black_box(HOSTILE_PAYLOAD)));
    }

    #[divan::bench]
    fn strip_ansi_styled_diagnostic(bencher: Bencher) {
        let styled = format!(
            "{} in {}",
            Style::invalid_expr().paint("div[unclosed", true),
            Style::keyword().paint("assert_element", true),
        );
        bencher.bench_local(|| strip_ansi(black_box(&styled)));
    }

    #[divan::bench]
    fn error_format_pretty_sanitized(bencher: Bencher) {
        let err = SeleniumBaseError::element_not_found("div.card\x1b[31m#spoof\x07");
        bencher.bench_local(|| black_box(&err).format_pretty(false));
    }
}
