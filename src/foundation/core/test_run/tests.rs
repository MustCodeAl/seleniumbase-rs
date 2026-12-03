use super::types::{DEFAULT_TITLE, ReportSettings, RunKey, now_string, parse_time, seconds_since};
#[test]
fn the_run_key_takes_the_first_source_that_has_a_value() {
    assert_eq!(
        RunKey::from_sources(Some("sbrs-1"), Some("n"), Some(7)).as_str(),
        Some("sbrs-1")
    );
    assert_eq!(
        RunKey::from_sources(None, Some("abc"), Some(7)).as_str(),
        Some("nextest-abc")
    );
    assert_eq!(
        RunKey::from_sources(None, None, Some(4242)).as_str(),
        Some("cargo-ppid-4242")
    );
    assert_eq!(RunKey::from_sources(None, None, None), RunKey::recent());
}

#[test]
fn a_blank_source_counts_as_missing() {
    assert_eq!(
        RunKey::from_sources(Some("  "), Some(""), Some(9)).as_str(),
        Some("cargo-ppid-9")
    );
}

#[test]
fn the_title_reads_underscores_as_spaces_and_has_a_default() {
    let settings = ReportSettings {
        dash_title: Some("Nightly_checkout_run".to_owned()),
        ..ReportSettings::default()
    };
    assert_eq!(settings.title(), "Nightly checkout run");
    assert_eq!(ReportSettings::default().title(), DEFAULT_TITLE);
    let blank = ReportSettings {
        dash_title: Some("  ".to_owned()),
        ..ReportSettings::default()
    };
    assert_eq!(blank.title(), DEFAULT_TITLE);
}

#[test]
fn the_time_a_run_writes_has_milliseconds_and_the_offset() {
    let stamp = now_string();
    let shape =
        regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}[+-]\d{2}:\d{2}$").unwrap();
    assert!(shape.is_match(&stamp), "{stamp}");
    // It reads back as the same moment, to the millisecond.
    let read = parse_time(&stamp);
    assert_eq!(read.strftime("%Y-%m-%dT%H:%M:%S%.3f%:z").to_string(), stamp);
}

#[test]
fn a_time_with_an_offset_is_read_as_that_moment() {
    let seen = parse_time("2020-01-01T00:00:00.000+02:00");
    assert_eq!(seen.timestamp().as_second(), 1_577_829_600, "22:00 UTC");
    assert!(seconds_since("2020-01-01T00:00:00.000+00:00") > 100_000_000);
}

#[test]
fn a_time_that_cannot_be_read_counts_as_now() {
    assert!(seconds_since("not a time").abs() < 5);
    assert!(seconds_since(&now_string()).abs() < 5);
}
