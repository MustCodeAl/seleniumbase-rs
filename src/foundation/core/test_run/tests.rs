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
    let shape = regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}[+-]\d{2}:\d{2}$")
        .expect("compile regex");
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

#[test]
fn db_path_resolves_explicit_db_then_database_env_then_default() {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    let mut settings = ReportSettings::default();
    assert_eq!(settings.db_path(), PathBuf::from("reports/results.db"));

    settings.databases = BTreeMap::from([
        ("staging".to_owned(), PathBuf::from("reports/staging.db")),
        ("prod".to_owned(), PathBuf::from("reports/prod.db")),
    ]);
    settings.database_env = Some("staging".to_owned());
    assert_eq!(settings.db_path(), PathBuf::from("reports/staging.db"));

    settings.db = Some(PathBuf::from("custom/override.db"));
    assert_eq!(settings.db_path(), PathBuf::from("custom/override.db"));
}

#[cfg(feature = "turso")]
#[tokio::test]
async fn result_store_plugin_attaches_from_report_settings() {
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::time::Duration;

    use crate::error::SeleniumBaseError;
    use crate::plugins::observer::Plugins;
    use crate::storage::ResultStore;

    let dir = tempfile::tempdir().expect("create temp directory");
    let off = ReportSettings::default();
    assert!(
        off.result_store_plugin_in(dir.path())
            .await
            .expect("result store plugin in should succeed")
            .is_none()
    );

    let settings = ReportSettings {
        with_db_reporting: true,
        dash_title: Some("Nightly_Suite".to_owned()),
        database_env: Some("staging".to_owned()),
        databases: BTreeMap::from([("staging".to_owned(), PathBuf::from("db/staging.db"))]),
        ..ReportSettings::default()
    };
    let mut plugins = settings
        .attach_result_store(dir.path(), Plugins::new())
        .await
        .expect("attach result store should succeed");
    assert_eq!(plugins.len(), 1);

    plugins
        .finished("checkout::passes", Duration::from_millis(15), &Ok(()))
        .await;
    plugins
        .finished(
            "checkout::fails",
            Duration::from_millis(25),
            &Err(SeleniumBaseError::assertion_failed("mismatch".to_owned())),
        )
        .await;

    let db_file = dir.path().join("db/staging.db");
    assert!(db_file.is_file());
    let store = ResultStore::open(&db_file)
        .await
        .expect("open file or resource");
    let runs = store.runs(5).await.expect("runs should succeed");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].label, "Nightly Suite");
    assert_eq!(runs[0].environment, "staging");
    assert_eq!((runs[0].passed, runs[0].failed), (1, 1));
    let results = store
        .results(runs[0].id)
        .await
        .expect("results should succeed");
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].name, "checkout::passes");
    assert_eq!(results[1].name, "checkout::fails");
}
