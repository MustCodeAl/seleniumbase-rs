use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::config_check::{config_report, confine};
use super::error_explain::{
    ALL_CATEGORIES, CATEGORIES, EXIT_MEANING, TOOL_KINDS, classify, docs_headings, docs_section,
    explain, json_error, placeholder, plain, rebuild,
};
use crate::config::plugins::PluginSelection;
use crate::mcp::Settings as ServerSettings;
use crate::mcp::tool::{Output, ToolError};

async fn call(tool: &str, arguments: Value) -> Result<Output, ToolError> {
    crate::mcp::dev::host(ServerSettings::new("out"))
        .call(
            tool,
            arguments
                .as_object()
                .cloned()
                .expect("expected cloned option value"),
        )
        .await
}

#[test]
fn every_category_of_the_library_is_in_both_tables_and_writes_the_prefix_listed() {
    let mut seen = Vec::new();
    for (category, prefix) in CATEGORIES {
        let error = rebuild(category, placeholder(category))
            .unwrap_or_else(|| panic!("{category} cannot be rebuilt"));
        assert_eq!(error.category(), category);
        assert!(
            error.to_string().starts_with(prefix),
            "{category}: {error:?} does not start with {prefix:?}"
        );
        seen.push(category);
    }
    let mut listed: Vec<&str> = ALL_CATEGORIES[..32].to_vec();
    listed.sort_unstable();
    seen.sort_unstable();
    assert_eq!(listed, seen);
    let kinds: Vec<&str> = TOOL_KINDS.iter().map(|(kind, _, _)| *kind).collect();
    assert_eq!(kinds, ALL_CATEGORIES[32..]);
    assert!(rebuild("not_a_category", "x").is_none());
}

#[test]
fn every_exit_code_of_every_category_has_a_meaning() {
    for (category, _) in CATEGORIES {
        let code = rebuild(category, placeholder(category))
            .expect("rebuild should succeed")
            .exit_code();
        assert!(
            EXIT_MEANING.iter().any(|(known, _)| *known == code),
            "{category}: {code}"
        );
    }
}

#[test]
fn a_message_is_told_from_its_text_even_inside_a_failure_report() {
    for (message, category) in [
        (
            "element not found: #buy (strategy: css selector)",
            "element_not_found",
        ),
        (
            "click_element failed: wait timeout: visible #go (after 5000ms)",
            "wait_timeout",
        ),
        (
            "error: invalid configuration: SB_THREADS: invalid digit",
            "invalid_config",
        ),
        (
            "navigation to 'https://x.test' failed: dns error",
            "navigation",
        ),
        ("webdriver command failed: session not created", "webdriver"),
        (
            "no browser session is running; call start_browser first",
            "no_browser",
        ),
        (
            "invalid argument 'selector': this argument is required",
            "invalid_argument",
        ),
        ("something else entirely", ""),
    ] {
        let found = classify(message).map_or("", |(category, _)| category);
        assert_eq!(found, category, "{message}");
    }
}

#[test]
fn the_hint_names_what_the_message_names() {
    let answer = explain(
        Some("element not found: lnk=Home (strategy: css selector)"),
        None,
    );

    assert_eq!(answer["recognized"], true);
    assert_eq!(answer["category"], "element_not_found");
    assert_eq!(answer["specific"], true);
    let hint = answer["hint"]
        .as_str()
        .expect("JSON value should be a string");
    assert!(hint.contains("`lnk=Home`"), "{hint}");
    assert!(
        hint.contains("link="),
        "a mistyped prefix is pointed out: {hint}"
    );
    assert_eq!(answer["exit_code"], 3);
    assert!(
        answer["exit_meaning"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("element")
    );
    assert_eq!(answer["transient"], false);
    let docs = answer["docs"]
        .as_array()
        .expect("JSON value should be an array");
    assert_eq!(
        docs[0]["heading"],
        "An element is not found or a wait times out"
    );
    assert!(
        docs[0]["text"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("Check the selector")
    );
    assert!(
        !docs[0]["text"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("<Step")
    );
}

#[test]
fn a_category_alone_gives_the_general_advice_and_says_so() {
    let answer = explain(None, Some("browser_launch"));

    assert_eq!(answer["category"], "browser_launch");
    assert_eq!(answer["from"], "category");
    assert_eq!(answer["specific"], false);
    assert_eq!(answer["exit_code"], 4);
    assert!(
        answer["note"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("general advice")
    );
    assert!(
        answer["hint"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("sbrs doctor")
    );
}

#[test]
fn transient_errors_are_marked_and_each_message_shape_is_rebuilt() {
    let network = explain(
        Some("network request to 'https://x.test/a' failed (503): Service Unavailable"),
        None,
    );
    assert_eq!(network["transient"], true);
    assert_eq!(network["exit_code"], 5);
    let hint = network["hint"]
        .as_str()
        .expect("JSON value should be a string");
    assert!(
        hint.contains("https://x.test/a") && hint.contains("Retry"),
        "{network}"
    );
    assert_eq!(
        network["docs"],
        json!([]),
        "no section of the page is about it"
    );

    let io = explain(
        Some("I/O error: No such file or directory (os error 2)"),
        None,
    );
    assert_eq!(io["exit_code"], 6);

    let json_error = explain(Some("JSON error: expected value at line 3 column 7"), None);
    assert!(
        json_error["hint"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("line 3, column 7"),
        "{json_error}"
    );

    let driver = explain(
        Some("webdriver command failed: session not created: only supports Chrome 150"),
        None,
    );
    assert!(
        driver["hint"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("sbrs install"),
        "{driver}"
    );
}

#[test]
fn a_driver_failure_is_advised_by_the_words_the_driver_used() {
    for (message, advice) in [
        (
            "webdriver command failed: no such element: unable to locate",
            "iframe",
        ),
        (
            "webdriver command failed: stale element reference: not attached",
            "Find it again",
        ),
        (
            "webdriver command failed: element click intercepted",
            "covers the target",
        ),
        (
            "webdriver command failed: invalid session id",
            "driver is still running",
        ),
        (
            "webdriver command failed: operation timed out",
            "did not answer in time",
        ),
        (
            "webdriver command failed: something odd",
            "failed the command",
        ),
    ] {
        let answer = explain(Some(message), None);
        assert_eq!(answer["category"], "webdriver", "{message}");
        let hint = answer["hint"]
            .as_str()
            .expect("JSON value should be a string");
        assert!(hint.contains(advice), "{message}: {hint}");
    }
}

#[test]
fn the_servers_own_errors_are_explained_as_the_servers() {
    let answer = explain(
        Some("no browser session is running; call start_browser first"),
        None,
    );

    assert_eq!(answer["category"], "no_browser");
    assert_eq!(answer["origin"], "the MCP server, not the library");
    assert!(
        answer["hint"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("start_browser")
    );
}

#[test]
fn text_that_is_no_error_of_ours_is_not_guessed_at() {
    let answer = explain(Some("segmentation fault in libfoo"), None);

    assert_eq!(answer["recognized"], false);
    assert!(
        answer["known_categories"]
            .as_array()
            .expect("JSON value should be an array")
            .len()
            > 30
    );
    assert!(answer.get("category").is_none());
}

#[test]
fn a_given_category_wins_over_the_text_it_is_given_with() {
    let answer = explain(Some("wait timeout: slow page"), Some("wait_timeout"));
    assert_eq!(answer["category"], "wait_timeout");
    assert_eq!(answer["specific"], true);

    // The text is of another category: the caller's choice stands.
    let answer = explain(
        Some("element not found: #x (strategy: css selector)"),
        Some("stealth"),
    );
    assert_eq!(answer["category"], "stealth");
}

#[test]
fn json_errors_are_rebuilt_at_the_place_the_message_names() {
    for (line, column) in [(1, 1), (3, 7), (12, 40)] {
        let error = json_error(&format!("expected value at line {line} column {column}"));
        assert_eq!((error.line(), error.column()), (line, column));
    }
}

#[test]
fn the_page_components_are_removed_from_the_docs() {
    let text = plain(
        "Intro.\n\n<Steps>\n\n<Step title=\"Do it\">\n\nBody `x`.\n\n</Step>\n\n</Steps>\n\n```\n<Not a tag>\n```\n",
    );
    assert_eq!(
        text,
        "Intro.\n\n- Do it\n\nBody `x`.\n\n```\n<Not a tag>\n```"
    );
}

#[test]
fn every_heading_the_tool_cites_exists_on_the_page() {
    for (category, _) in CATEGORIES {
        for heading in docs_headings(category) {
            assert!(docs_section(heading).is_some(), "{category}: {heading}");
        }
    }
    for (kind, _, _) in TOOL_KINDS {
        for heading in docs_headings(kind) {
            assert!(docs_section(heading).is_some(), "{kind}: {heading}");
        }
    }
    assert!(docs_section("Reading an error").is_some());
}

#[tokio::test]
async fn the_tool_wants_a_message_or_a_category_and_checks_the_category() {
    let nothing = call("explain_error", json!({}))
        .await
        .expect_err("call task should fail");
    assert!(
        matches!(nothing, ToolError::InvalidArgument { .. }),
        "{nothing}"
    );
    let typo = call("explain_error", json!({ "category": "elemnt_not_found" }))
        .await
        .expect_err("call task should fail");
    assert!(
        typo.to_string()
            .contains("did you mean \"element_not_found\""),
        "{typo}"
    );

    let answer = call(
        "explain_error",
        json!({ "message": "stale element reference: #row" }),
    )
    .await
    .expect("invoke call");
    assert_eq!(
        answer.as_json().expect("as json should succeed")["category"],
        "stale_element"
    );

    let answer = call(
        "explain_error",
        json!({ "message": "click_element failed: strict mode violation: li matched 3 elements" }),
    )
    .await
    .expect("invoke call");
    let report = answer.as_json().expect("as json should succeed");
    assert_eq!(report["category"], "strict_mode_violation");
    assert!(
        report["hint"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("`li` matched 3 elements"),
        "the selector and the count come from the text: {report}"
    );
    assert_eq!(report["exit_code"], 3, "{report}");

    let answer = call(
        "explain_error",
        json!({ "category": "strict_mode_violation" }),
    )
    .await
    .expect("invoke call");
    assert_eq!(
        answer.as_json().expect("as json should succeed")["category"],
        "strict_mode_violation"
    );
}

/// `check_config` names each setting by its path in `Settings`, with the variables that
/// write it (open question 13 of `docs/design/settings_v2.md`).
#[test]
fn every_setting_is_listed_by_its_path_with_the_variables_that_write_it() {
    let file = write_settings("");

    let report = config_report(
        Some(file.path()),
        &vars(&[("SB_USER_AGENT", "agent/1"), ("SB_SERVER", "grid.test")]),
        &PluginSelection::new(),
    );

    let settings = &report["settings"];
    assert_eq!(
        settings["browser.user_agent"],
        json!({ "value": "agent/1", "variable": "SB_USER_AGENT" })
    );
    assert_eq!(settings["browser.proxy.server"]["variable"], "SB_PROXY");
    assert_eq!(
        settings["session.webdriver_url"]["variable"],
        "SB_WEBDRIVER_URL"
    );
    assert_eq!(
        settings["browser.switches.esc-end"]["variable"],
        "SB_ESC_END"
    );
    assert_eq!(settings["test.threads"]["variable"], "SB_THREADS");
    // A setting that several variables write names them all, in the order of the table.
    assert_eq!(
        settings["browser.window_size"]["variable"],
        "SB_WINDOW_WIDTH, SB_WINDOW_HEIGHT, SB_WINDOW_SIZE"
    );
    // Every entry is a path of the option table, with the variables the table gives it.
    let table = crate::config::test_options::TEST_OPTIONS;
    for (path, entry) in settings
        .as_object()
        .expect("JSON value should be an object")
        .iter()
        .filter(|(path, _)| path.as_str() != "would_launch")
    {
        let variable = entry["variable"]
            .as_str()
            .expect("JSON value should be a string");
        assert!(!variable.is_empty(), "{path} has no variable");
        for name in variable.split(", ") {
            assert!(
                table
                    .iter()
                    .any(|row| row.env == name && row.field == path.as_str()),
                "{path}: {name}"
            );
        }
    }
    // The flat names of the old listing are gone.
    assert!(settings.get("browser").is_none() && settings.get("headless").is_none());
}

fn vars(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    move |name| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    }
}

fn write_settings(contents: &str) -> tempfile::NamedTempFile {
    use std::io::Write as _;
    let mut file = tempfile::NamedTempFile::with_suffix(".toml")
        .expect("NamedTempFile::with_suffix should succeed");
    file.write_all(contents.as_bytes())
        .expect("write bytes to stream");
    file
}

#[test]
fn good_settings_are_summarised_and_start_nothing() {
    let file = write_settings(
        "browser = \"edge\"\nheadless = true\nproxy = \"user:pw@proxy.test:8080\"\n\
         window_width = 1280\nwindow_height = 720\n",
    );

    let report = config_report(
        Some(file.path()),
        &vars(&[("SB_TIMEOUT", "7"), ("SB_LOG_LEVEL", "debug")]),
        &PluginSelection::new(),
    );

    assert_eq!(report["ok"], true, "{report}");
    assert_eq!(report["starts_nothing"], true);
    assert_eq!(report["problems"], json!([]));
    assert_eq!(report["settings"]["browser.kind"]["value"], "edge");
    assert_eq!(report["settings"]["would_launch"]["browser"], "edge");
    assert_eq!(
        report["settings"]["browser.window_size"]["value"],
        "1280x720"
    );
    assert_eq!(report["settings"]["run.default_timeout"]["value"], 7);
    assert_eq!(report["runtime"]["log_level"], "debug");
    assert_eq!(report["plugins"]["check"], "ok");
    // The proxy password is not repeated.
    assert_eq!(
        report["settings"]["browser.proxy.server"]["value"],
        "[redacted]@proxy.test:8080"
    );
    assert!(!report.to_string().contains("pw@"), "{report}");
}

#[test]
fn every_problem_is_reported_with_where_it_came_from_and_the_good_values_are_kept() {
    let file = write_settings("locale = \"de-DE\"\nwindow_width = 800\n");

    let report = config_report(
        Some(file.path()),
        &vars(&[
            ("SB_HEADLESS", "maybe"),
            ("SB_THREADS", "many"),
            ("SB_SHUTDOWN_TIMEOUT_SECS", "soon"),
            ("SB_MOBILE", "on"),
        ]),
        &PluginSelection::new(),
    );

    assert_eq!(report["ok"], false);
    let sources: Vec<&str> = report["problems"]
        .as_array()
        .expect("JSON value should be an array")
        .iter()
        .map(|p| p["source"].as_str().expect("JSON value should be a string"))
        .collect();
    assert_eq!(sources, ["SB_HEADLESS", "SB_THREADS", "validation"]);
    assert!(
        report["problems"][0]["message"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("maybe")
    );
    assert!(
        report["problems"][2]["message"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("window_width")
    );
    assert!(report["problems"][0]["hint"].is_string());
    // A runtime variable that does not parse is a warning: it is ignored.
    let warnings = report["warnings"]
        .as_array()
        .expect("JSON value should be an array");
    assert_eq!(warnings.len(), 1);
    assert!(
        warnings[0]["message"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("SB_SHUTDOWN_TIMEOUT_SECS")
    );
    assert_eq!(report["settings"]["browser.mobile"]["value"], true);
    assert_eq!(report["settings"]["browser.lang"]["value"], "de-DE");
    assert_eq!(report["runtime"]["shutdown_timeout_seconds"], 30);
}

#[test]
fn a_file_that_does_not_parse_is_reported_without_quoting_its_lines() {
    let file = write_settings("headless = \"hunter2-secret\"\n");

    let report = config_report(Some(file.path()), &vars(&[]), &PluginSelection::new());

    assert_eq!(report["ok"], false);
    let message = report["problems"][0]["message"]
        .as_str()
        .expect("JSON value should be a string");
    assert!(
        message.contains("failed to parse TOML settings"),
        "{message}"
    );
    assert!(
        !message.contains("headless = "),
        "the source line is quoted: {message}"
    );
    assert!(!message.contains('|'), "{message}");
    assert!(
        !message.contains("hunter2"),
        "the refused value is repeated: {message}"
    );
    assert_eq!(
        report["problems"][0]["source"],
        file.path().display().to_string()
    );
}

#[test]
fn an_unknown_plugin_is_reported_with_the_plugin_check() {
    let file = write_settings("[plugins]\nenable = [\"no-such-plugin\"]\n");

    let report = config_report(Some(file.path()), &vars(&[]), &PluginSelection::new());

    assert_eq!(report["ok"], false);
    assert_eq!(report["plugins"]["enabled"], json!(["no-such-plugin"]));
    let check = report["plugins"]["check"]
        .as_str()
        .expect("JSON value should be a string");
    assert!(
        check.contains("no-such-plugin") || check.contains("plugins-builtin"),
        "{check}"
    );
    // It is said once, under plugins, not again under problems.
    assert_eq!(report["problems"], json!([]));
}

#[test]
fn the_operators_plugins_are_shown() {
    let file = write_settings("");
    let chosen = PluginSelection::new().enable("shield");

    let report = config_report(Some(file.path()), &vars(&[]), &chosen);

    assert_eq!(
        report["plugins"]["chosen_by_the_server_operator"],
        json!(["shield"])
    );
}

#[test]
fn the_settings_path_stays_inside_the_folder() {
    for path in ["/etc/passwd", "../x.toml", "a/../../x.toml", "C:\\x.toml"] {
        if path.starts_with("C:") && cfg!(not(windows)) {
            continue;
        }
        assert!(
            matches!(confine(path), Err(ToolError::Refused(_))),
            "{path} should be refused"
        );
    }
    assert_eq!(
        confine("sbase_config.toml").expect("confine should succeed"),
        PathBuf::from("sbase_config.toml")
    );
    assert!(confine("./conf/x.json").is_ok());
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_folder_is_refused() {
    let link = Path::new(env!("CARGO_MANIFEST_DIR")).join("target-test-settings-link.toml");
    if let Err(error) = std::fs::remove_file(&link)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        panic!(
            "failed to remove stale test symlink {}: {error}",
            link.display()
        );
    }
    std::os::unix::fs::symlink("/etc/hosts", &link).expect("fs::symlink should succeed");
    let name = link
        .file_name()
        .expect("path should have file name")
        .to_str()
        .expect("convert to UTF-8 string")
        .to_owned();
    let previous = std::env::current_dir().expect("read current directory");
    std::env::set_current_dir(env!("CARGO_MANIFEST_DIR"))
        .expect("env::set_current_dir should succeed");

    let outcome = confine(&name);

    std::env::set_current_dir(previous).expect("env::set_current_dir should succeed");
    std::fs::remove_file(&link).expect("remove file");
    assert!(matches!(outcome, Err(ToolError::Refused(_))), "{outcome:?}");
}

#[tokio::test]
async fn the_tool_refuses_a_path_outside_the_folder_before_reading_anything() {
    let error = call("check_config", json!({ "path": "/etc/hosts" }))
        .await
        .expect_err("call task should fail");
    assert!(matches!(error, ToolError::Refused(_)), "{error}");
}

#[tokio::test]
async fn a_settings_file_that_is_not_there_is_a_problem_not_a_tool_error() {
    let answer = call(
        "check_config",
        json!({ "path": "no-such-settings-file.toml" }),
    )
    .await
    .expect("invoke call");

    let report = answer.as_json().expect("as json should succeed");
    assert_eq!(report["ok"], false);
    assert_eq!(report["settings_file"], "no-such-settings-file.toml");
    assert!(
        report["problems"][0]["message"]
            .as_str()
            .expect("JSON value should be a string")
            .contains("failed to read")
    );
}
