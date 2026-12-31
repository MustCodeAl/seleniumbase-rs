use std::path::{Path, PathBuf};

use super::command::{ALIASES, CALLABLE_NAMES, RecordedCommand};
use super::model::{ActionRecorder, RecorderSession, recorder_injection};
use super::rust_code::rust_call;
use super::types::{
    ReplayReport, ReplayStep, SECRET_VARIABLE, UnsupportedAction, keep_secrets_in, revealed,
    rust_identifier,
};
use crate::DriverMode;
use crate::error::ErrorKind;
use crate::js_code::recorder_js::RECORDER_JS;

#[test]
fn the_page_script_records_the_top_frame_of_a_document_once() {
    // The browser's new-document hook runs the script in every frame, and
    // the tab watcher may run it again in a page that is still loading;
    // both guards come before the script defines or records anything.
    let top_frame = RECORDER_JS
        .find("if (window.self !== window.top) return;")
        .expect("the script leaves a frame at once");
    let once = RECORDER_JS
        .find("if (document.__sbRecorderRan === true) return;")
        .expect("the script runs once for each document");
    let first_definition = RECORDER_JS
        .find("function sbBestSelector")
        .expect("the script defines its selectors");
    assert!(top_frame < once && once < first_definition);
    // A CAPTCHA frame is one `captcha` action, not a step or a tab.
    assert!(RECORDER_JS.contains("['captcha', provider, window.location.origin, d_now]"));
    // The wrapper for the new-document hook carries the same script.
    assert!(recorder_injection().contains(RECORDER_JS));
}

#[test]

fn a_captcha_is_a_comment_in_every_form_of_the_output() {
    let mut recorder = ActionRecorder::default();
    recorder.record(RecordedCommand::from_parts(
        "goto",
        Some("https://a.test/"),
        None,
    ));
    recorder.record(RecordedCommand::from_parts(
        "captcha",
        Some("recaptcha"),
        None,
    ));
    recorder.record(RecordedCommand::from_parts("click", Some("#after"), None));
    let note = "skipped: captcha (recaptcha): solve it by hand or use";

    let script = recorder.to_rust_script();
    assert!(
        script.contains(&format!("// {note} sb.solve_captcha()")),
        "{script}"
    );
    assert!(script.contains("sb.click(\"#after\")"), "{script}");
    syn::parse_file(&script).expect("a comment leaves a valid program");

    let test = recorder.to_rstest_test("test_x", DriverMode::WebDriver);
    assert!(
        test.contains(&format!("// {note} sb.solve_captcha()")),
        "{test}"
    );

    let cdp = recorder.to_cdp_script();
    assert!(
        cdp.contains(&format!("// {note} page.solve_captcha()")),
        "{cdp}"
    );
    syn::parse_file(&cdp).expect("a comment leaves a valid program");

    let feature = recorder.to_gherkin_scenario("F", "S", DriverMode::WebDriver);
    assert!(
        feature.contains(&format!("# {note} sb.solve_captcha()")),
        "{feature}"
    );
}

const SAMPLE_COMMANDS: &[(&str, Option<&str>, Option<&str>)] = &[
    ("open", Some("https://example.com"), None),
    ("click", Some("#login"), None),
    ("type_text", Some("#username"), Some("user")),
    ("add_text", Some("#username"), Some("@example.com")),
    ("clear", Some("#search"), None),
    ("submit", Some("#form"), None),
    ("hover", Some("#menu"), None),
    (
        "select_option_by_text",
        Some("#country"),
        Some("United States"),
    ),
    ("select_option_by_value", Some("#country"), Some("us")),
    ("switch_to_frame", Some("#frame"), None),
    ("switch_to_default_content", None, None),
    ("drag_and_drop", Some("#source"), Some("#target")),
    ("cdp_click_element", Some("#shadow-btn"), None),
    ("wait_for_element_visible", Some("#result"), None),
    ("wait_for_element_absent", Some("#spinner"), None),
    ("assert_text", Some("#msg"), Some("Welcome")),
    ("assert_text_visible", Some("#msg"), Some("Welcome")),
    ("assert_text_not_visible", Some("#error"), Some("Failed")),
    ("assert_attribute", Some("#logo"), Some("src=/logo.png")),
    ("assert_title", Some("Example"), None),
    ("assert_link_text", Some("Home"), None),
    ("maximize_window", None, None),
    ("switch_to_window", Some("handle-123"), None),
    ("switch_to_new_window", None, None),
    ("go_back", None, None),
    ("go_forward", None, None),
    ("refresh", None, None),
    ("delete_all_cookies", None, None),
    ("double_click", Some("#item"), None),
    ("context_click", Some("#item"), None),
    ("scroll_to", Some("#footer"), None),
    ("scroll_to_bottom", None, None),
    ("scroll_to_top", None, None),
    ("check_if_unchecked", Some("#agree"), None),
    ("uncheck_if_checked", Some("#spam"), None),
    ("send_keys", Some("#search"), Some("hello")),
    ("js_click", Some("#btn"), None),
    ("js_type", Some("#hidden"), Some("value")),
    ("set_attribute", Some("#x"), Some("data-id=42")),
    ("choose_file", Some("#upload"), Some("/tmp/file.txt")),
    ("click_partial_link_text", Some("Terms"), None),
    ("wait_for_and_accept_alert", None, None),
    ("wait_for_and_dismiss_alert", None, None),
    ("click_link_text", Some("Logout"), None),
    ("set_window_size", Some("1280,720"), None),
    ("add_cookie", Some("session"), Some("abc")),
    ("delete_cookie", Some("session"), None),
    ("open_new_tab", None, None),
    ("click_visible_elements", Some(".btn"), None),
    ("find_element", Some("#x"), None),
    ("find_elements", Some(".x"), None),
    ("slow_click", Some("#y"), None),
    ("human_type", Some("#z"), Some("abc")),
    ("human_click", Some("#z"), None),
    ("update_text", Some("#w"), Some("new")),
    ("click_xpath", Some("//button"), None),
    ("js_click_all", Some(".check"), None),
    ("jquery_click", Some(".jq"), None),
];

fn sample_recorder() -> ActionRecorder {
    let mut recorder = ActionRecorder::default();
    for &(action, first, second) in SAMPLE_COMMANDS {
        recorder.record(RecordedCommand::from_parts(action, first, second));
    }
    recorder
}

#[test]
fn a_cdp_click_is_generated_and_the_deprecated_name_is_written_as_cdp_click() {
    for recorded in ["cdp_click", "cdp_click_element"] {
        let mut recorder = ActionRecorder::default();
        recorder.record(RecordedCommand::from_parts(recorded, Some("#go"), None));
        let script = recorder.to_rust_script();
        assert!(
            script.contains(r##"sb.cdp_click("#go").await?;"##),
            "{recorded}: {script}"
        );
        assert!(!script.contains("cdp_click_element"), "{recorded}");
        assert!(!script.contains("// skipped"), "{recorded}: {script}");
    }
}

#[test]
fn generated_rust_script_is_syntactically_valid() {
    let source = sample_recorder().to_rust_script();
    syn::parse_file(&source).expect("generated main script should parse as Rust");
}

#[test]
fn generated_rust_test_is_syntactically_valid() {
    let recorder = sample_recorder();
    let source = recorder.to_rust_test("login_flow_test");
    assert!(source.contains("#[tokio::test]"));
    assert!(source.contains("async fn login_flow_test()"));
    syn::parse_file(&source).expect("generated test should parse as Rust");
}

#[test]
fn save_recording_as_test_creates_file() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let path = sample_recorder()
        .save_recording_as_test(dir.path(), "sample_test")
        .expect("save recording as test should succeed");
    assert!(path.exists());
    let content = std::fs::read_to_string(&path).expect("read file to string");
    assert!(content.contains("async fn sample_test()"));
}

#[test]
fn rust_identifier_sanitizes_names() {
    assert_eq!(rust_identifier("my test"), "my_test");
    assert_eq!(rust_identifier("123-test"), "_123_test");
    assert_eq!(rust_identifier(""), "recorded_test");
    assert_eq!(rust_identifier("_"), "recorded_test");
}

#[test]
fn rust_identifier_only_uses_characters_a_rust_name_may_have() {
    // `char::is_alphanumeric` accepts all of these; a Rust name does not.
    assert_eq!(rust_identifier("test\u{b2}"), "test_");
    assert_eq!(rust_identifier("na\u{ef}ve"), "na_ve");
    assert_eq!(rust_identifier("\u{4e2d}\u{6587}"), "__");
}

#[test]
fn rust_identifier_does_not_produce_a_keyword() {
    for keyword in [
        "fn", "match", "async", "type", "gen", "Self", "self", "crate",
    ] {
        let ident = rust_identifier(keyword);
        assert_eq!(ident, format!("{keyword}_"));
        syn::parse_str::<syn::Ident>(&ident)
            .unwrap_or_else(|e| panic!("{ident} is not a valid name: {e}"));
    }
    // And a test named after a keyword still generates a function that parses.
    let source = ActionRecorder::default().to_rust_test("fn");
    syn::parse_file(&source).expect("a test named after a keyword parses");
}

fn sample_session() -> RecorderSession {
    let mut session = RecorderSession::new();
    session.push(RecordedCommand::from_parts(
        "goto",
        Some("https://example.com"),
        None,
    ));
    session.push(RecordedCommand::from_parts("click", Some("#submit"), None));
    session.push(RecordedCommand::from_parts(
        "type",
        Some("#name"),
        Some("Ada \"A\" Lovelace"),
    ));
    session.push(RecordedCommand::from_parts(
        "assert_text",
        Some("#msg"),
        Some("Welcome"),
    ));
    session
}

#[test]
fn recorder_session_tracks_actions() {
    let session = sample_session();
    assert_eq!(session.len(), 4);
    assert!(!session.is_empty());
    assert_eq!(session.actions()[0].command.name(), "goto");
    assert_eq!(RecorderSession::new().len(), 0);
    assert!(RecorderSession::new().is_empty());
}

#[test]
fn recorder_session_json_round_trips() {
    let session = sample_session();
    let json = session.to_json().expect("convert to JSON");
    let parsed =
        RecorderSession::parse_json(&json).expect("RecorderSession::parse_json should succeed");
    assert_eq!(parsed.len(), 4);
    assert_eq!(
        parsed[2].command.value().as_deref(),
        Some("Ada \"A\" Lovelace")
    );
}

#[test]
fn recorder_session_parses_wrapped_json() {
    let raw = r#"{"actions":[{"name":"goto","target":"https://example.com"}]}"#;
    let parsed =
        RecorderSession::parse_json(raw).expect("RecorderSession::parse_json should succeed");
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].command.name(), "goto");
    assert_eq!(parsed[0].timestamp_ms, 0);
}

#[test]
fn a_recording_saved_before_commands_were_typed_loads_and_saves_the_same_json() {
    // The four keys that every earlier version wrote for each action, with `null` for what
    // an action does not use: known names, a name nobody knows and a known name without
    // its target.
    let saved = r##"[
        {"name":"goto","target":"https://a.test/","value":null,"timestamp_ms":1000},
        {"name":"type_text","target":"#q","value":"rust \"lang\"\n","timestamp_ms":1001},
        {"name":"set_window_size","target":"1280,720","value":null,"timestamp_ms":1002},
        {"name":"levitate","target":"#a","value":"up","timestamp_ms":1003},
        {"name":"click","target":null,"value":null,"timestamp_ms":1004},
        {"name":"sleep","target":null,"value":"soon","timestamp_ms":1005}
    ]"##;
    let actions =
        RecorderSession::parse_json(saved).expect("RecorderSession::parse_json should succeed");
    assert_eq!(actions.len(), 6);
    assert!(matches!(actions[0].command, RecordedCommand::Goto { .. }));
    assert!(matches!(
        actions[2].command,
        RecordedCommand::SetWindowSize {
            width: 1280,
            height: 720
        }
    ));
    assert!(matches!(
        actions[3].command,
        RecordedCommand::Unknown { .. }
    ));
    assert!(matches!(
        actions[4].command,
        RecordedCommand::Malformed { .. }
    ));
    assert!(matches!(
        actions[5].command,
        RecordedCommand::Malformed { .. }
    ));

    let again = RecorderSession::from_actions(actions.clone())
        .to_json()
        .expect("convert to JSON");
    let wanted: serde_json::Value = serde_json::from_str(saved).expect("parse JSON string");
    let written: serde_json::Value = serde_json::from_str(&again).expect("parse JSON string");
    assert_eq!(written, wanted, "saving gives back what was loaded");
    // The same list read from YAML is the same list.
    let from_yaml =
        RecorderSession::parse_yaml(&RecorderSession::from_actions(actions.clone()).to_yaml())
            .expect("RecorderSession::parse_yaml should succeed");
    assert_eq!(
        from_yaml
            .iter()
            .map(|action| &action.command)
            .collect::<Vec<_>>(),
        actions
            .iter()
            .map(|action| &action.command)
            .collect::<Vec<_>>()
    );
}

#[test]

fn recorder_session_rejects_invalid_json() {
    assert!(RecorderSession::parse_json("not json").is_err());
}

#[test]
fn recorder_session_emits_yaml() {
    let yaml = sample_session().to_yaml();
    assert!(yaml.contains("- name: \"goto\""));
    assert!(yaml.contains("  target: \"#submit\""));
    assert!(yaml.contains("timestamp_ms:"));
    assert_eq!(RecorderSession::new().to_yaml(), "[]\n");
}

#[test]
fn recorder_session_saves_json_and_yaml() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let session = sample_session();

    let json_path = session
        .save(&dir.path().join("nested").join("actions.json"))
        .expect("save state or data");
    assert!(json_path.exists());
    assert_eq!(
        RecorderSession::load_json(&json_path)
            .expect("RecorderSession::load_json should succeed")
            .len(),
        4
    );

    let yaml_path = session
        .save(&dir.path().join("actions.yaml"))
        .expect("save state or data");
    let yaml = std::fs::read_to_string(&yaml_path).expect("read file to string");
    assert!(yaml.starts_with("- name: \"goto\""));
}

#[test]
fn recorder_session_converts_to_action_recorder() {
    let recorder = sample_session().to_action_recorder();
    let script = recorder.to_rust_script();
    // `goto` and `type` are what `RecorderSession` records; the generated
    // program must navigate and type, not silently drop them.
    assert!(
        script.contains("sb.goto(\"https://example.com\").await?;"),
        "{script}"
    );
    assert!(script.contains("sb.click(\"#submit\")"));
    assert!(
        script.contains("sb.type_text(\"#name\", \"Ada \\\"A\\\" Lovelace\").await?;"),
        "{script}"
    );
    assert!(script.contains("sb.assert_text(\"Welcome\", \"#msg\")"));
    assert!(!script.contains("skipped"), "{script}");
    syn::parse_file(&script).expect("generated script should parse");
}

#[test]
fn recorder_session_from_actions_preserves_order() {
    let actions = sample_session().into_actions();
    let session = RecorderSession::from_actions(actions);
    assert_eq!(session.actions()[3].command.name(), "assert_text");
}

#[test]
fn replay_report_counts_results() {
    let report = ReplayReport {
        steps: vec![
            ReplayStep {
                name: "click".to_owned(),
                description: "click #a".to_owned(),
                error: None,
            },
            ReplayStep {
                name: "assert_text".to_owned(),
                description: "assert_text".to_owned(),
                error: Some("boom".to_owned()),
            },
        ],
        skipped: 1,
        skipped_names: vec!["levitate".to_owned()],
    };
    assert_eq!(report.passed(), 1);
    assert_eq!(report.failed(), 1);
    assert!(!report.is_success());
    assert!(ReplayReport::default().is_success());
}

// ---- code generation ---------------------------------------------------

/// What `BaseCase` accepts: each method's name and its parameter types
/// (`self` left out), read from the source of every `impl BaseCase`.
fn basecase_methods() -> std::collections::HashMap<String, Vec<String>> {
    fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read directory") {
            let path = entry.expect("entry should succeed").path();
            if path.is_dir() {
                rust_files(&path, found);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                found.push(path);
            }
        }
    }
    /// `impl Into<X>` as `impl Into<X>` when `X` is a frame or a window
    /// (they take a text or an integer), and as `impl Into` otherwise:
    /// `x: impl Into<f64>` takes any number literal.
    fn impl_name(implementation: &syn::TypeImplTrait) -> String {
        let argument = implementation.bounds.iter().find_map(|bound| {
            let syn::TypeParamBound::Trait(bound) = bound else {
                return None;
            };
            let segment = bound.path.segments.last()?;
            let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
                return None;
            };
            match arguments.args.first()? {
                syn::GenericArgument::Type(ty) => Some(type_name(ty)),
                _ => None,
            }
        });
        match argument.as_deref() {
            // A file name takes a string literal or a path.
            Some("Path") => "impl AsRef<Path>".to_owned(),
            Some(name @ ("FrameRef" | "WindowRef" | "Selector")) => {
                format!("impl Into<{name}>")
            }
            _ => "impl Into".to_owned(),
        }
    }

    fn type_name(ty: &syn::Type) -> String {
        match ty {
            syn::Type::Reference(reference) => format!("&{}", type_name(&reference.elem)),
            syn::Type::Path(path) => path
                .path
                .segments
                .last()
                .map(|segment| segment.ident.to_string())
                .unwrap_or_default(),
            // `x: impl Into<f64>` takes any number literal.
            syn::Type::ImplTrait(implementation) => impl_name(implementation),

            _ => "other".to_owned(),
        }
    }

    let mut files = Vec::new();
    rust_files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/api"),
        &mut files,
    );
    let mut methods = std::collections::HashMap::new();
    for file in files {
        let source = std::fs::read_to_string(&file).expect("read file to string");
        // A file that is only part of an item (none today) is skipped.
        let Ok(syntax) = syn::parse_file(&source) else {
            continue;
        };
        for item in syntax.items {
            let syn::Item::Impl(implementation) = item else {
                continue;
            };
            let is_base_case = implementation.trait_.is_none()
                && matches!(&*implementation.self_ty,
                    syn::Type::Path(path) if path.path.is_ident("BaseCase"));
            if !is_base_case {
                continue;
            }
            for member in implementation.items {
                let syn::ImplItem::Fn(function) = member else {
                    continue;
                };
                let parameters = function
                    .sig
                    .inputs
                    .iter()
                    .filter_map(|argument| match argument {
                        syn::FnArg::Typed(typed) => Some(type_name(&typed.ty)),
                        syn::FnArg::Receiver(_) => None,
                    })
                    .collect();
                methods.insert(function.sig.ident.to_string(), parameters);
            }
        }
    }
    methods
}

/// The `target` and `value` that make `shape` generate a call.
fn sample_for(name: &str) -> (Option<&'static str>, Option<&'static str>) {
    // The first arguments that the action reads and that make a call.
    [
        (None, None),
        (Some("#t"), None),
        (Some("#t"), Some("v")),
        (Some("#t"), Some("name=content")),
        (Some("#t"), Some("2")),
        (Some("#t"), Some("5, -7")),
        (Some("800,600"), None),
        (None, Some("1.5")),
    ]
    .into_iter()
    .find(|(target, value)| call(name, *target, *value).is_ok())
    .unwrap_or_else(|| panic!("no sample arguments make {name} a call"))
}

/// The method and the arguments of the `sb.method(args).await?;` on a line.
fn parse_call(line: &str) -> (String, Vec<syn::Expr>) {
    let code = line
        .trim()
        .trim_start_matches("let _ = ")
        .trim_end_matches(';');
    let expr: syn::Expr = syn::parse_str(code).unwrap_or_else(|e| panic!("{line}: {e}"));
    // Only a method that cannot fail (`sleep`) is awaited without a `?`.
    let awaited = match expr {
        syn::Expr::Try(attempt) => *attempt.expr,
        other => other,
    };
    let syn::Expr::Await(awaited) = awaited else {
        panic!("{line} does not `.await`");
    };
    let syn::Expr::MethodCall(call) = *awaited.base else {
        panic!("{line} is not a method call");
    };
    assert!(
        matches!(&*call.receiver, syn::Expr::Path(path) if path.path.is_ident("sb")),
        "{line} is not called on `sb`"
    );
    (call.method.to_string(), call.args.into_iter().collect())
}

fn literal_kind(expr: &syn::Expr) -> &'static str {
    match expr {
        syn::Expr::Lit(literal) => match &literal.lit {
            syn::Lit::Str(_) => "string",
            syn::Lit::Int(_) => "integer",
            syn::Lit::Float(_) => "float",
            syn::Lit::Bool(_) => "bool",
            _ => "other",
        },
        // A negative number is a unary minus on a literal.
        syn::Expr::Unary(unary) => literal_kind(&unary.expr),
        syn::Expr::Call(call) if is_duration_expr(&call.func) => "Duration",
        syn::Expr::Path(path) if is_duration_zero_path(&path.path) => "Duration",
        _ => "other",
    }
}

fn is_duration_expr(expr: &syn::Expr) -> bool {
    let syn::Expr::Path(path) = expr else {
        return false;
    };
    let segments: Vec<_> = path
        .path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect();
    matches!(
        segments.as_slice(),
        [.., owner, ctor]
            if owner == "Duration"
                && matches!(
                    ctor.as_str(),
                    "from_secs" | "from_millis" | "from_micros" | "from_nanos" | "from_secs_f64"
                )
    )
}

fn is_duration_zero_path(path: &syn::Path) -> bool {
    let segments: Vec<_> = path.segments.iter().map(|s| s.ident.to_string()).collect();
    matches!(segments.as_slice(), [.., owner, item] if owner == "Duration" && item == "ZERO")
}

fn calls_in(script: &str) -> Vec<&str> {
    script
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("sb.") || line.starts_with("let _ = sb."))
        .filter(|line| !line.starts_with("sb.quit"))
        .collect()
}

#[test]
fn every_generated_call_is_a_basecase_method_taking_those_arguments() {
    let methods = basecase_methods();
    assert!(
        methods.len() > 100,
        "read only {} BaseCase methods; is the oracle broken?",
        methods.len()
    );

    let mut recorder = ActionRecorder::default();
    for name in CALLABLE_NAMES {
        let (target, value) = sample_for(name);
        recorder.record(RecordedCommand::from_parts(name, target, value));
    }
    recorder.record(RecordedCommand::from_parts(
        "open_new_tab",
        Some("https://example.com"),
        None,
    ));
    let script = recorder.to_rust_script();
    assert!(!script.contains("skipped"), "{script}");

    let calls = calls_in(&script);
    assert_eq!(calls.len(), CALLABLE_NAMES.len() + 1, "one call per action");

    let mut problems = Vec::new();
    for line in calls {
        let (method, arguments) = parse_call(line);
        let Some(parameters) = methods.get(&method) else {
            problems.push(format!("{line}: BaseCase has no method `{method}`"));
            continue;
        };
        if parameters.len() != arguments.len() {
            problems.push(format!(
                "{line}: `{method}` takes {} argument(s) {parameters:?}, the call passes {}",
                parameters.len(),
                arguments.len()
            ));
            continue;
        }
        for (parameter, argument) in parameters.iter().zip(&arguments) {
            let kind = literal_kind(argument);
            let fits = match parameter.as_str() {
                "&str" => kind == "string",
                "u8" | "u16" | "u32" | "u64" | "usize" | "i8" | "i16" | "i32" | "i64" | "isize" => {
                    kind == "integer"
                }
                "f64" => kind == "float",
                "impl Into" => kind == "integer" || kind == "float",
                "impl Into<FrameRef>" | "impl Into<WindowRef>" => {
                    kind == "string" || kind == "integer"
                }

                "impl Into<Selector>" | "impl AsRef<Path>" => kind == "string",

                "&Cookie" => matches!(argument, syn::Expr::Reference(_)),

                "Duration" => kind == "Duration",
                "bool" => kind == "bool",
                _ => false,
            };
            if !fits {
                problems.push(format!(
                    "{line}: `{method}` wants a {parameter}, the call passes a {kind}"
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn call(name: &str, target: Option<&str>, value: Option<&str>) -> Result<String, String> {
    rust_call(&RecordedCommand::from_parts(name, target, value))
}

#[test]
fn the_list_of_names_has_no_duplicates_and_its_aliases_point_into_it() {
    for (index, name) in CALLABLE_NAMES.iter().enumerate() {
        assert!(
            CALLABLE_NAMES[index + 1..]
                .iter()
                .all(|other| other != name),
            "{name} is listed twice"
        );
    }
    for (alias, canonical) in ALIASES {
        assert!(
            CALLABLE_NAMES.contains(canonical),
            "{alias} points at {canonical}, which is not generated"
        );
        assert!(
            !CALLABLE_NAMES.contains(alias),
            "{alias} is both an alias and an action"
        );
    }
    // The actions that have no call are not in the list.
    for name in [
        "captcha",
        "drag_and_drop_with_offset",
        "download_file",
        "save_as_pdf_to_logs",
        "save_screenshot_to_folder",
    ] {
        assert!(!CALLABLE_NAMES.contains(&name));
        assert!(call(name, Some("#a"), Some("b")).is_err(), "{name}");
    }
}

#[test]
fn what_a_recorder_session_records_is_what_the_generator_turns_into_code() {
    // `goto` is a call of its own, as Python's recorder writes it;
    // `navigate` is another name for `open`.
    assert_eq!(
        call("goto", Some("https://example.com"), None).expect("invoke call"),
        "sb.goto(\"https://example.com\").await?;"
    );
    assert_eq!(
        call("navigate", Some("https://example.com"), None).expect("invoke call"),
        "sb.open(\"https://example.com\").await?;"
    );
    assert_eq!(
        call("type", Some("#q"), Some("rust")).expect("invoke call"),
        "sb.type_text(\"#q\", \"rust\").await?;"
    );
    assert_eq!(
        call("select_option_by_value", Some("#c"), Some("us")).expect("invoke call"),
        "sb.select_option_by_value(\"#c\", \"us\").await?;"
    );
}

#[test]
fn the_actions_basecase_records_are_generated_with_the_arguments_it_recorded() {
    assert_eq!(
        call("open_new_tab", Some("https://example.com/x"), None).expect("invoke call"),
        "sb.open_new_tab_url(\"https://example.com/x\").await?;"
    );
    assert_eq!(
        call("open_new_tab", None, None).expect("invoke call"),
        "sb.open_new_tab().await?;"
    );
    assert_eq!(
        call("click_with_offset", Some("#a"), Some("10, -4")).expect("invoke call"),
        "sb.click_with_offset(\"#a\", 10, -4).await?;"
    );
    assert_eq!(
        call(
            "double_click_with_offset",
            Some("#a"),
            Some("10, -4, center")
        )
        .expect("invoke call"),
        "sb.double_click_with_offset(\"#a\", 10, -4).center(true).await?;"
    );
    assert_eq!(
        call("select_option_by_index", Some("#s"), Some("2")).expect("invoke call"),
        "sb.select_option_by_index(\"#s\", 2).await?;"
    );
    assert_eq!(
        call("click_partial_link", Some("Terms"), None).expect("invoke call"),
        "sb.click_partial_link(\"Terms\").await?;"
    );
}

#[test]
fn text_assertions_pass_their_arguments_in_the_order_the_methods_take_them() {
    // The text comes first and the selector second, as in Python.
    assert_eq!(
        call("assert_text", Some("#m"), Some("Hi")).expect("invoke call"),
        "sb.assert_text(\"Hi\", \"#m\").await?;"
    );
    assert_eq!(
        call("assert_exact_text", Some("#m"), Some("Hi")).expect("invoke call"),
        "sb.assert_exact_text(\"Hi\", \"#m\").await?;"
    );
    assert_eq!(
        call("assert_text_visible", Some("#m"), Some("Hi")).expect("invoke call"),
        "sb.assert_text_visible(\"Hi\", \"#m\").await?;"
    );
}

#[test]
fn an_action_that_cannot_be_generated_becomes_a_comment_that_says_why() {
    let mut recorder = ActionRecorder::default();
    recorder.record(RecordedCommand::from_parts("levitate", Some("#a"), None));
    recorder.record(RecordedCommand::from_parts("click", None, None));
    recorder.record(RecordedCommand::from_parts("type_text", Some("#a"), None));
    recorder.record(RecordedCommand::from_parts(
        "drag_and_drop_with_offset",
        Some("#a"),
        Some("#b"),
    ));
    recorder.record(RecordedCommand::from_parts(
        "set_window_size",
        Some("wide,tall"),
        None,
    ));
    recorder.record(RecordedCommand::from_parts(
        "assert_attribute",
        Some("#a"),
        Some("no equals sign"),
    ));
    recorder.record(RecordedCommand::from_parts("click", Some("#fine"), None));

    let script = recorder.to_rust_script();
    for expected in [
        "// skipped: unknown action \"levitate\"",
        "// skipped: click has no target",
        "// skipped: type_text has no value",
        "// skipped: drag_and_drop_with_offset: the recording keeps the selector",
        "// skipped: set_window_size: width \"wide\" is not a whole number",
        "// skipped: assert_attribute: value \"no equals sign\" is not name=content",
        "sb.click(\"#fine\").await?;",
    ] {
        assert!(
            script.contains(expected),
            "missing {expected:?} in\n{script}"
        );
    }
    syn::parse_file(&script).expect("skipped actions leave a valid program");
}

#[test]
fn a_mistyped_action_names_the_closest_known_one() {
    let mut recorder = ActionRecorder::default();
    let reason = recorder
        .try_record(RecordedCommand::from_parts("clik", Some("#a"), None))
        .expect_err("try record should fail");
    assert_eq!(
        reason.reason(),
        "unknown action \"clik\"; did you mean \"click\"?"
    );
    assert!(recorder.actions.is_empty(), "a refused action is not kept");

    let reason = recorder
        .try_record(RecordedCommand::from_parts("levitate", Some("#a"), None))
        .expect_err("try record should fail");
    assert_eq!(
        reason.reason(),
        "unknown action \"levitate\"",
        "nothing is near enough to guess"
    );
}

#[test]
fn try_record_keeps_only_what_the_generator_can_use() {
    let mut recorder = ActionRecorder::default();
    recorder
        .try_record(RecordedCommand::from_parts("click", Some("#ok"), None))
        .expect("try record should succeed");
    assert_eq!(
        recorder
            .try_record(RecordedCommand::from_parts("click", None, None))
            .expect_err("try record should fail"),
        UnsupportedAction {
            reason: "click has no target".to_owned()
        }
    );
    assert!(
        recorder
            .try_record(RecordedCommand::from_parts("type_text", Some("#a"), None))
            .is_err()
    );

    assert_eq!(recorder.actions.len(), 1);
    let script = recorder.to_rust_script();
    assert!(script.contains("sb.click(\"#ok\")"), "{script}");
    assert!(!script.contains("skipped"), "{script}");
}

#[test]
fn nothing_recorded_can_add_code_to_the_generated_program() {
    let mut recorder = ActionRecorder::default();
    // A name with a newline would end a `//` comment and start a statement.
    recorder.record(RecordedCommand::from_parts(
        "levitate\nstd::process::exit(1);",
        None,
        None,
    ));
    recorder.record(RecordedCommand::from_parts(
        "set_window_size",
        Some("1;std::process::exit(1),2"),
        None,
    ));
    recorder.record(RecordedCommand::from_parts(
        "click",
        Some("\"); std::process::exit(1); (\""),
        None,
    ));
    recorder.record(RecordedCommand::from_parts(
        "select_option_by_index",
        Some("#a"),
        Some("1); std::process::exit(1"),
    ));
    recorder.record(RecordedCommand::from_parts(
        "click_with_offset",
        Some("#a"),
        Some("1, 2); evil("),
    ));

    let script = recorder.to_rust_script();
    assert!(
        !script
            .lines()
            .any(|line| line.trim_start().starts_with("std::process")),
        "{script}"
    );
    // `let sb`, the one click, `quit` and `Ok(())`; nothing else.
    let file = syn::parse_file(&script).expect("syn::parse_file should succeed");
    let syn::Item::Fn(main) = &file.items[1] else {
        panic!("expected main in {script}");
    };
    assert_eq!(main.block.stmts.len(), 4, "{script}");
}

#[test]
fn awkward_text_arrives_in_the_generated_program_exactly_as_recorded() {
    let awkward = [
        "say \"hi\"",
        "back\\slash",
        "line\nbreak",
        "braces {} {{x}}",
        "tab\tand unicode \u{fc}\u{2713}\u{1f600}",
        "'single'",
        "",
    ];
    for text in awkward {
        let line = call("type_text", Some("#f"), Some(text)).expect("invoke call");
        let (method, arguments) = parse_call(&line);
        assert_eq!(method, "type_text");
        let syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(value),
            ..
        }) = &arguments[1]
        else {
            panic!("{line}: second argument is not a string");
        };
        assert_eq!(value.value(), text, "{line}");
    }
}

#[test]
fn a_recording_cannot_be_saved_outside_the_folder_it_was_given() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let inside = dir.path().join("tests");
    for name in ["../escape", "a/b", "..", ".", "", "a\\b", "x\0y"] {
        let error = ActionRecorder::default()
            .save_recording_as_test(&inside, name)
            .expect_err("save recording as test should fail");
        assert!(
            matches!(error.kind(), ErrorKind::InvalidConfig(_)),
            "{name:?}: {error:?}"
        );
    }
    assert!(!dir.path().join("escape.rs").exists());
    assert!(
        !inside.exists()
            || std::fs::read_dir(&inside)
                .expect("read directory")
                .next()
                .is_none(),
        "nothing was written"
    );

    // A name with dots and dashes is fine; the function gets a clean name.
    let saved = ActionRecorder::default()
        .save_recording_as_test(&inside, "my-login.flow")
        .expect("save recording as test should succeed");
    assert_eq!(saved, inside.join("my-login.flow.rs"));
    assert!(
        std::fs::read_to_string(saved)
            .expect("read file to string")
            .contains("async fn my_login_flow()")
    );
}

// ---- loading what was saved ---------------------------------------------

#[test]
fn a_yaml_recording_reads_back_exactly() {
    let mut session = RecorderSession::new();
    session.push(RecordedCommand::from_parts(
        "goto",
        Some("https://example.com/?q=a: b"),
        None,
    ));
    session.push(RecordedCommand::from_parts(
        "type",
        Some("#name"),
        Some("Ada \"A\" Lovelace\nline two \\ \u{2713} #hash: colon"),
    ));
    session.push(RecordedCommand::from_parts("click", None, None));

    let back = RecorderSession::parse_yaml(&session.to_yaml())
        .expect("RecorderSession::parse_yaml should succeed");
    assert_eq!(back.len(), 3);
    for (written, read) in session.actions().iter().zip(&back) {
        assert_eq!(written.command, read.command);
        assert_eq!(written.command.parts(), read.command.parts());
        assert_eq!(written.command.name(), read.command.name());
        assert_eq!(written.timestamp_ms, read.timestamp_ms);
    }
    assert!(
        RecorderSession::parse_yaml("[]\n")
            .expect("RecorderSession::parse_yaml should succeed")
            .is_empty()
    );
    assert!(
        RecorderSession::parse_yaml("")
            .expect("RecorderSession::parse_yaml should succeed")
            .is_empty()
    );
}

#[test]
fn load_reads_a_saved_file_whatever_its_format() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let session = sample_session();
    for file in ["actions.json", "actions.yaml", "actions.YML", "actions"] {
        let path = session
            .save(&dir.path().join(file))
            .expect("save state or data");
        for loaded in [
            RecorderSession::load(&path).expect("load state or data"),
            RecorderSession::load_json(&path).expect("RecorderSession::load_json should succeed"),
        ] {
            assert_eq!(loaded.len(), 4, "{file}");
            assert_eq!(
                loaded[2].command.value().as_deref(),
                Some("Ada \"A\" Lovelace")
            );
        }
    }
}

#[test]
fn a_yaml_recording_with_a_mistake_names_the_line() {
    for (raw, line) in [
        ("- name: \"a\"\n  target: unquoted\n", 2),
        ("  name: \"a\"\n", 1),
        ("- name: \"a\"\n  colour: \"red\"\n", 2),
        ("- name: \"a\"\n  timestamp_ms: soon\n", 2),
        ("garbage\n", 1),
    ] {
        let error = RecorderSession::parse_yaml(raw)
            .expect_err("RecorderSession::parse_yaml should fail")
            .to_string();
        assert!(error.contains(&format!("line {line}")), "{raw:?}: {error}");
    }
    let nameless = RecorderSession::parse_yaml("- target: \"x\"\n")
        .expect_err("RecorderSession::parse_yaml should fail");
    assert!(nameless.to_string().contains("no name"), "{nameless}");
}

#[test]
fn goto_if_not_url_is_generated_for_every_output() {
    let mut recorder = ActionRecorder::default();
    recorder.record(RecordedCommand::from_parts(
        "goto",
        Some("http://x.test/a"),
        None,
    ));
    recorder.record(RecordedCommand::from_parts("click", Some("#next"), None));
    recorder.record(RecordedCommand::from_parts(
        "goto_if_not_url",
        Some("http://x.test/b"),
        None,
    ));
    let script = recorder.to_rust_script();
    assert!(
        script.contains("sb.goto_if_not_url(\"http://x.test/b\").await?;"),
        "{script}"
    );
    assert!(!script.contains("skipped"), "{script}");
    let cdp = recorder.to_cdp_script();
    assert!(cdp.contains("page.goto(\"http://x.test/b\")"), "{cdp}");
    assert!(!cdp.contains("skipped"), "{cdp}");
    let feature = recorder.to_gherkin("Two pages");
    assert!(
        feature.contains("And Open \"http://x.test/b\""),
        "{feature}"
    );
}

// ---- passwords and Rust output -------------------------------------------

#[test]
fn a_password_placeholder_is_generated_as_the_environment_variable() {
    let mut recorder = ActionRecorder::default();
    recorder.record(RecordedCommand::from_parts(
        "type",
        Some("#pw"),
        Some("{{SB_RECORDED_SECRET}}"),
    ));
    recorder.record(RecordedCommand::from_parts(
        "type",
        Some("#pw2"),
        Some("{{SB_RECORDED_SECRET}}\n"),
    ));
    let script = recorder.to_rust_script();
    assert!(
        script.contains("sb.type_text(\"#pw\", &std::env::var(\"SB_RECORDED_SECRET\")?).await?;"),
        "{script}"
    );
    assert!(
        script.contains(
            "sb.type_text(\"#pw2\", &format!(\"{}{}\", std::env::var(\"SB_RECORDED_SECRET\")?, \"\\n\")).await?;"
        ),
        "{script}"
    );
    assert!(!script.contains("skipped"), "{script}");
    syn::parse_file(&script).expect("generated script should parse");

    // The other outputs cannot read the variable, and say so.
    let cdp = recorder.to_cdp_script();
    assert!(!cdp.contains("{{SB"), "{cdp}");
    assert!(
        cdp.contains(r#"// skipped: "type_text": the text is a password"#),
        "{cdp}"
    );
    let feature = recorder.to_gherkin("Login");
    assert!(!feature.contains("{{SB"), "{feature}");
    assert!(
        feature.contains("# skipped: type_text: the text is a password"),
        "{feature}"
    );
}

#[test]
fn a_recorded_password_is_read_from_the_environment_when_replayed() {
    assert_eq!(revealed("ada").expect("revealed should succeed"), "ada");
    // Not set here: the replay says what to set.
    if std::env::var(SECRET_VARIABLE).is_err() {
        let error = revealed("{{SB_RECORDED_SECRET}}")
            .expect_err("revealed should fail")
            .to_string();
        assert!(error.contains("SB_RECORDED_SECRET"), "{error}");
    }
}

#[test]
fn the_variable_that_keeps_typed_passwords_is_read_by_the_rule_of_every_variable() {
    let given = |text: &'static str| keep_secrets_in(move |_| Some(text.to_owned()));
    assert!(given("true"));
    assert!(given("TRUE"));
    assert!(given("1"));
    // The one rule of every source: the value is trimmed, and a blank one is unset.
    assert!(given(" true "));
    assert!(given("1\t"));
    assert!(!given("  "));
    assert!(!given(""));
    assert!(!given("false"));
    assert!(!given("yes"));
    assert!(!keep_secrets_in(|_| None));
}

#[test]
fn a_recording_saved_with_the_rs_extension_is_a_rust_test() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("tests").join("search_flow.rs");
    let saved = sample_session().save(&path).expect("saved");
    let test = std::fs::read_to_string(saved).expect("read file to string");
    assert!(
        test.contains("#[tokio::test]\nasync fn search_flow()"),
        "{test}"
    );
    assert!(test.contains("sb.click(\"#submit\").await?;"), "{test}");
    syn::parse_file(&test).expect("the test should parse");
}

// ---- Gherkin -------------------------------------------------------------

fn gherkin_recorder() -> ActionRecorder {
    let mut recorder = ActionRecorder::default();
    recorder.record(RecordedCommand::from_parts(
        "open",
        Some("https://example.com"),
        None,
    ));
    recorder.record(RecordedCommand::from_parts(
        "type_text",
        Some("#name"),
        Some("Ada"),
    ));
    recorder.record(RecordedCommand::from_parts("click", Some("#go"), None));
    recorder.record(RecordedCommand::from_parts("go_back", None, None));
    recorder.record(RecordedCommand::from_parts("hover", Some("#menu"), None));
    recorder.record(RecordedCommand::from_parts(
        "type_text",
        Some("#q"),
        Some("say \"hi\" and 'bye'"),
    ));
    recorder
}

#[test]
fn a_recording_becomes_a_gherkin_scenario_and_says_what_it_skipped() {
    let feature = gherkin_recorder().to_gherkin("Sign up");
    assert_eq!(
        feature,
        "Feature: Sign up\n\n  Scenario: Sign up\n\
         \x20   Given Open \"https://example.com\"\n\
         \x20   And Type \"Ada\" into \"#name\"\n\
         \x20   And Click \"#go\"\n\
         \x20   And Go back\n\
         \x20   # skipped: hover: no Gherkin step for this action\n\
         \x20   # skipped: type_text: the text \"say \\\"hi\\\" and 'bye'\" has both kinds of quote or a line break\n"
    );
}

#[test]
fn an_argument_with_a_double_quote_is_written_in_single_quotes_as_python_does() {
    let mut recorder = ActionRecorder::default();
    recorder.record(RecordedCommand::from_parts(
        "open",
        Some("https://example.com/?q=\"x\""),
        None,
    ));
    recorder.record(RecordedCommand::from_parts(
        "click",
        Some("a[title=\"Go\"]"),
        None,
    ));
    recorder.record(RecordedCommand::from_parts(
        "type_text",
        Some("#q"),
        Some("say \"hi\""),
    ));

    let feature = recorder.to_gherkin("Quotes");

    assert_eq!(
        feature,
        "Feature: Quotes\n\n  Scenario: Quotes\n\
             \x20   Given Open 'https://example.com/?q=\"x\"'\n\
             \x20   And Click 'a[title=\"Go\"]'\n\
             \x20   And Type 'say \"hi\"' into \"#q\"\n"
    );
}

#[test]
fn nothing_recorded_can_add_lines_to_the_generated_feature() {
    let mut recorder = ActionRecorder::default();
    recorder.record(RecordedCommand::from_parts(
        "open",
        Some("https://example.com"),
        None,
    ));
    // A name with a line break would end a `# skipped:` comment and start
    // a Scenario or a step of the attacker's choosing.
    recorder.record(RecordedCommand::from_parts(
        "x\nScenario: injected\n    Given I open \"https://evil.test\"",
        None,
        None,
    ));
    recorder.record(RecordedCommand::from_parts(
        "y\r    Then I click \"#evil\"",
        None,
        None,
    ));
    recorder.record(RecordedCommand::from_parts(
        "z\u{2028}Scenario: split",
        None,
        None,
    ));
    recorder.record(RecordedCommand::from_parts(
        "w\u{85}Scenario: split",
        None,
        None,
    ));
    recorder.record(RecordedCommand::from_parts("click", Some("#ok"), None));

    let feature = recorder.to_gherkin("Sign up");
    assert!(
        !feature.contains(['\r', '\u{85}', '\u{2028}', '\u{2029}']),
        "{feature:?}"
    );
    let steps: Vec<&str> = feature
        .lines()
        .map(str::trim)
        .filter(|l| ["Given ", "And "].iter().any(|k| l.starts_with(k)))
        .collect();
    assert_eq!(
        steps,
        ["Given Open \"https://example.com\"", "And Click \"#ok\""],
        "{feature}"
    );
    let skipped = feature
        .lines()
        .filter(|line| line.trim_start().starts_with("# skipped:"))
        .count();
    assert_eq!(skipped, 4, "{feature}");
}

#[test]
fn an_empty_text_is_skipped_because_the_type_step_cannot_match_it() {
    let mut recorder = ActionRecorder::default();
    recorder.record(RecordedCommand::from_parts(
        "open",
        Some("https://example.com"),
        None,
    ));
    recorder.record(RecordedCommand::from_parts(
        "type_text",
        Some("#q"),
        Some(""),
    ));
    recorder.record(RecordedCommand::from_parts("click", Some("#go"), None));

    let feature = recorder.to_gherkin("Search");
    let steps: Vec<&str> = feature
        .lines()
        .map(str::trim)
        .filter(|l| ["Given ", "And "].iter().any(|k| l.starts_with(k)))
        .collect();
    assert_eq!(steps.len(), 2, "{feature}");
    assert!(
        feature.contains("    # skipped: type_text: the text is empty"),
        "{feature}"
    );
}

#[test]
fn a_feature_is_saved_beside_the_name_and_a_path_is_refused() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = gherkin_recorder()
        .save_recording_as_feature(dir.path(), "signup")
        .expect("saved");
    assert_eq!(path, dir.path().join("signup.feature"));
    assert!(
        std::fs::read_to_string(&path)
            .expect("read file to string")
            .starts_with("Feature: signup")
    );
    assert!(
        gherkin_recorder()
            .save_recording_as_feature(dir.path(), "../signup")
            .is_err()
    );
}

#[test]
fn gherkin_quotes_selectors_containing_both_single_and_double_quotes() {
    let mut recorder = ActionRecorder::default();
    recorder.record(RecordedCommand::from_parts(
        "click",
        Some(r#"button[title="it's ok"]"#),
        None,
    ));
    let feature =
        recorder.to_gherkin_scenario("quotes", "both quote kinds", crate::DriverMode::WebDriver);
    assert!(
        feature.contains(r#"Click "button[title=\"it's ok\"]""#),
        "expected JSON-escaped double-quoted selector (SeleniumBase 4.60.5): {feature}"
    );
}

#[test]
fn a_recorded_sleep_is_generated_without_a_question_mark() {
    let mut recorder = ActionRecorder::default();
    recorder.record(RecordedCommand::from_parts("sleep", None, Some("2")));
    recorder.record(RecordedCommand::from_parts("sleep", None, Some("0.5")));
    let script = recorder.to_rust_script();
    assert!(
        script.contains("    sb.sleep(std::time::Duration::from_secs(2)).await;\n"),
        "{script}"
    );
    assert!(
        script.contains("    sb.sleep(std::time::Duration::from_millis(500)).await;\n"),
        "{script}"
    );
    assert!(
        recorder
            .try_record(RecordedCommand::from_parts("sleep", None, Some("soon")))
            .is_err()
    );
    assert!(
        recorder
            .try_record(RecordedCommand::from_parts("sleep", None, Some("-1")))
            .is_err()
    );
    assert!(
        recorder
            .try_record(RecordedCommand::from_parts("sleep", None, None))
            .is_err()
    );
}

mod cdp_tests {
    use crate::api::recording::cdp::*;
    use crate::api::recording::command::{ALIASES, CALLABLE_NAMES, RecordedCommand};
    use crate::api::recording::model::ActionRecorder;
    use crate::api::recording::rust_code::rust_call;
    use crate::api::recording::types::{RecordedAction, SECRET_PLACEHOLDER};

    fn action(name: &str, target: Option<&str>, value: Option<&str>) -> RecordedAction {
        RecordedAction::new(RecordedCommand::from_parts(name, target, value))
    }

    /// The lines `cdp_call` writes for an action, or its reason for skipping it.
    fn lines(name: &str, target: Option<&str>, value: Option<&str>) -> Result<Vec<String>, String> {
        cdp_call(&action(name, target, value)).map(|call| call.lines)
    }

    fn imports(name: &str, target: Option<&str>, value: Option<&str>) -> Vec<&'static str> {
        cdp_call(&action(name, target, value))
            .expect("the action has a pure CDP call")
            .imports
    }

    #[test]
    fn a_skipped_actions_name_is_quoted_so_it_cannot_end_the_comment() {
        // A recorded name is page data: the reason that quotes it must not let
        // a newline in it start a statement of the generated program.
        let hostile = "x\nlet injected = 1;";
        let secret = format!("{}0", SECRET_PLACEHOLDER);

        let text = program(&[action(hostile, None, Some(&secret))], "async fn t()");

        assert!(
            !text
                .lines()
                .any(|line| line.trim_start().starts_with("let injected")),
            "{text}"
        );
        assert!(
            text.contains(r#"// skipped: "x\nlet injected = 1;": the text is a password"#),
            "{text}"
        );
    }

    type ExpectedCdpCase = (
        &'static str,
        Option<&'static str>,
        Option<&'static str>,
        Vec<&'static str>,
    );

    /// Each supported action, the arguments that make it generate, and what it
    /// becomes. A raw string with `##` holds the `"#` of a CSS id.
    #[rustfmt::skip]
    fn expected() -> Vec<ExpectedCdpCase> {
            vec![
                ("open", Some("https://example.com/a?b=1"), None, vec![r##"page.goto("https://example.com/a?b=1").await?;"##]),
                ("goto", Some("https://example.com/a?b=1"), None, vec![r##"page.goto("https://example.com/a?b=1").await?;"##]),

                ("press_keys", Some("#q"), Some("rust"), vec![r##"page.locator("#q").send_keys("rust").await?;"##]),
                ("wait_for_element", Some("#late"), None, vec![r##"page.locator("#late").wait_for(State::Visible).await?;"##]),
                ("assert_element", Some("#m"), None, vec![r##"page.locator("#m").expect().to_be_visible().await?;"##]),
                ("assert_element_present", Some("#m"), None, vec![r##"page.locator("#m").expect().to_exist().await?;"##]),
                ("assert_element_not_visible", Some("#m"), None, vec![r##"page.locator("#m").expect().not().to_be_visible().await?;"##]),
                ("assert_exact_text_not_visible", Some("#m"), Some("Hi"), vec![r##"page.locator("#m").expect().not().to_have_text("Hi").await?;"##]),
                ("assert_url", Some("https://example.com/"), None, vec![r##"page.expect().to_have_url("https://example.com/").await?;"##]),
                ("assert_url_contains", Some("example"), None, vec![r##"page.expect().to_contain_url("example").await?;"##]),
                ("click", Some("#go"), None, vec![r##"page.locator("#go").click().await?;"##]),
                ("cdp_click", Some("#shadow"), None, vec![r##"page.locator("#shadow").click().await?;"##]),
                ("slow_click", Some("#go"), None, vec![r##"page.locator("#go").click().await?;"##]),
                ("hover", Some("#menu"), None, vec![r##"page.locator("#menu").hover().await?;"##]),
                ("double_click", Some("#row"), None, vec![r##"page.locator("#row").double_click().await?;"##]),
                ("context_click", Some("#row"), None, vec![r##"page.locator("#row").right_click().await?;"##]),
                ("clear", Some("#q"), None, vec![r##"page.locator("#q").clear().await?;"##]),
                ("submit", Some("form"), None, vec![r#"page.locator("form").submit().await?;"#]),
                ("scroll_into_view", Some("#end"), None, vec![r##"page.locator("#end").scroll_into_view().await?;"##]),
                ("scroll_to", Some("#end"), None, vec![r##"page.locator("#end").scroll_into_view().await?;"##]),
                ("slow_scroll_to", Some("#end"), None, vec![r##"page.locator("#end").scroll_into_view().await?;"##]),
                ("smooth_scroll_to", Some("#end"), None, vec![r##"page.locator("#end").scroll_into_view().await?;"##]),
                ("check_if_unchecked", Some("#agree"), None, vec![r##"page.locator("#agree").check().await?;"##]),
                ("uncheck_if_checked", Some("#spam"), None, vec![r##"page.locator("#spam").uncheck().await?;"##]),
                ("type_text", Some("#q"), Some("rust"), vec![r##"page.locator("#q").type_text("rust").await?;"##]),
                ("update_text", Some("#q"), Some("rust"), vec![r##"page.locator("#q").type_text("rust").await?;"##]),
                ("add_text", Some("#q"), Some(" more"), vec![r##"page.locator("#q").send_keys(" more").await?;"##]),
                ("send_keys", Some("#q"), Some("abc"), vec![r##"page.locator("#q").send_keys("abc").await?;"##]),
                ("click_link_text", Some("Log out"), None, vec![r#"page.locator("link=Log out").click().await?;"#]),
                ("click_link", Some("Log out"), None, vec![r#"page.locator("link=Log out").click().await?;"#]),
                ("click_partial_link_text", Some("Log"), None, vec![r#"page.locator("p_link=Log").click().await?;"#]),
                ("click_partial_link", Some("Log"), None, vec![r#"page.locator("p_link=Log").click().await?;"#]),
                ("select_option_by_text", Some("#c"), Some("Canada"), vec![r##"page.locator("#c").select_option(SelectBy::Text("Canada")).await?;"##]),
                ("select_option_by_value", Some("#c"), Some("ca"), vec![r##"page.locator("#c").select_option(SelectBy::Value("ca")).await?;"##]),
                ("select_option_by_index", Some("#c"), Some("2"), vec![r##"page.locator("#c").select_option(SelectBy::Index(2)).await?;"##]),
                ("drag_and_drop", Some("#a"), Some("#b"), vec![r##"page.locator("#a").drag_to(&page.locator("#b")).await?;"##]),
                ("wait_for_element_visible", Some("#x"), None, vec![r##"page.locator("#x").wait_for(State::Visible).await?;"##]),
                ("wait_for_element_present", Some("#x"), None, vec![r##"page.locator("#x").wait_for(State::Present).await?;"##]),
                ("wait_for_element_not_visible", Some("#x"), None, vec![r##"page.locator("#x").wait_for(State::Hidden).await?;"##]),
                ("wait_for_element_absent", Some("#x"), None, vec![r##"page.locator("#x").wait_for(State::Absent).await?;"##]),
                ("wait_for_ready_state_complete", None, None, vec!["page.wait_for_load().await?;"]),
                ("assert_text", Some("#m"), Some("Welcome"), vec![r##"page.locator("#m").expect().to_contain_text("Welcome").await?;"##]),
                ("assert_text_visible", Some("#m"), Some("Welcome"), vec![r##"page.locator("#m").expect().to_contain_text("Welcome").await?;"##]),
                ("assert_text_not_visible", Some("#m"), Some("Failed"), vec![r##"page.locator("#m").expect().not().to_contain_text("Failed").await?;"##]),
                ("assert_exact_text", Some("#m"), Some("Welcome"), vec![r##"page.locator("#m").expect().to_have_text("Welcome").await?;"##]),
                ("assert_attribute", Some("a"), Some("href=/home"), vec![r#"page.locator("a").expect().to_have_attribute("href", "/home").await?;"#]),
                ("assert_title", Some("Home"), None, vec![r#"page.expect().to_have_title("Home").await?;"#]),
                ("assert_title_contains", Some("Ho"), None, vec![r#"page.expect().to_contain_title("Ho").await?;"#]),
                ("go_back", None, None, vec!["page.back().await?;"]),
                ("go_forward", None, None, vec!["page.forward().await?;"]),
                ("refresh", None, None, vec!["page.reload().await?;"]),
                ("maximize_window", None, None, vec!["page.window().maximize().await?;"]),
                ("scroll_to_bottom", None, None, vec!["page.scroll(Scroll::Bottom).await?;"]),
                ("scroll_to_top", None, None, vec!["page.scroll(Scroll::Top).await?;"]),
                ("delete_all_cookies", None, None, vec!["page.cookies().clear().await?;"]),
                ("set_local_storage_item", Some("theme"), Some("dark"), vec![r#"page.local_storage().set("theme", "dark").await?;"#]),
                ("remove_local_storage_item", Some("theme"), None, vec![r#"page.local_storage().remove("theme").await?;"#]),
                ("clear_local_storage", None, None, vec!["page.local_storage().clear().await?;"]),
                ("click_with_offset", Some("#c"), Some("5, -7"), vec![r##"page.locator("#c").click_with_offset(5.0, -7.0, OffsetFrom::TopLeft).await?;"##]),
                ("sleep", None, Some("1.5"), vec!["tokio::time::sleep(std::time::Duration::from_secs_f64(1.5)).await;"]),
            ]
        }

    #[test]
    fn each_supported_action_becomes_the_pure_cdp_lines_that_do_the_same() {
        for (name, target, value, want) in expected() {
            assert_eq!(
                lines(name, target, value).expect("lines should succeed"),
                want,
                "{name}"
            );
        }
    }

    #[test]
    fn the_names_python_and_older_recordings_use_are_understood() {
        assert_eq!(
            lines("goto", Some("https://example.com"), None).expect("lines should succeed"),
            [r#"page.goto("https://example.com").await?;"#]
        );
        assert_eq!(
            lines("navigate", Some("https://example.com"), None).expect("lines should succeed"),
            [r#"page.goto("https://example.com").await?;"#]
        );
        assert_eq!(
            lines("type", Some("#q"), Some("rust")).expect("lines should succeed"),
            [r##"page.locator("#q").type_text("rust").await?;"##]
        );
    }

    #[test]
    fn a_recorded_add_text_keeps_what_the_field_holds() {
        // `Locator::type_text` empties the field first, as Python's `type` does,
        // so an appending action written with it would erase the text it should
        // add to. `send_keys` is the call that appends.
        for name in ["add_text", "send_keys"] {
            let written = lines(name, Some("#note"), Some(" more")).expect("lines should succeed");
            assert_eq!(
                written,
                [r##"page.locator("#note").send_keys(" more").await?;"##],
                "{name}"
            );
            for statement in &written {
                assert!(
                    !statement.contains("type_text") && !statement.contains("clear"),
                    "{name} would empty the field: {statement}"
                );
            }
        }
        // The actions that replace the text write the call that empties the
        // field itself, once.
        for name in ["type_text", "update_text", "type"] {
            let written = lines(name, Some("#note"), Some("new")).expect("lines should succeed");
            assert_eq!(written.len(), 1, "{name}: {written:?}");
            assert!(
                written[0].contains(".type_text(\"new\")"),
                "{name}: {written:?}"
            );
        }
    }

    #[test]
    fn a_click_with_offset_counts_from_the_top_left_corner_unless_it_says_centre() {
        assert_eq!(
            lines("click_with_offset", Some("#c"), Some("5, -7")).expect("lines should succeed"),
            [r##"page.locator("#c").click_with_offset(5.0, -7.0, OffsetFrom::TopLeft).await?;"##]
        );
        assert_eq!(
            lines("click_with_offset", Some("#c"), Some("5, -7, center"))
                .expect("lines should succeed"),
            [r##"page.locator("#c").click_with_offset(5.0, -7.0, OffsetFrom::Center).await?;"##]
        );
        assert_eq!(
            lines("click_with_offset", Some("#c"), Some("5, -7, middle"))
                .expect_err("lines should fail"),
            r#"click_with_offset: value "5, -7, middle" is not x, y"#
        );
    }

    #[test]
    fn every_supported_action_is_listed_and_is_one_the_webdriver_generator_knows() {
        let listed: Vec<&str> = expected().iter().map(|(name, ..)| *name).collect();
        // The table marks the actions that have a pure CDP call.
        let supported: Vec<&str> = CALLABLE_NAMES
            .iter()
            .copied()
            .filter(|name| {
                // The first arguments that make the action a WebDriver call
                // decide whether it also has a pure CDP call.
                [
                    (None, None),
                    (Some("#a"), None),
                    (Some("#a"), Some("v")),
                    (Some("#a"), Some("name=content")),
                    (Some("#a"), Some("2")),
                    (Some("#a"), Some("5, -7")),
                    (Some("800,600"), None),
                    (None, Some("1.5")),
                ]
                .into_iter()
                .find(|(target, value)| {
                    rust_call(&RecordedCommand::from_parts(name, *target, *value)).is_ok()
                })
                .is_some_and(|(target, value)| cdp_call(&action(name, target, value)).is_ok())
            })
            .collect();
        for name in &listed {
            assert!(
                supported.contains(name),
                "{name} is not marked Cdp in the table"
            );
        }
        for name in &supported {
            assert!(
                // `goto_if_not_url` is written as `page.goto`, as `goto` is; the golden program does not hold it.
                listed.contains(name) || *name == "goto_if_not_url",
                "{name} has no expected lines in this test"
            );
        }
        for (alias, canonical) in ALIASES {
            assert!(
                supported.contains(canonical),
                "the alias {alias} points at {canonical}, which has no pure CDP call"
            );
        }
    }

    #[test]
    fn what_needs_an_import_says_so_and_nothing_else_does() {
        assert_eq!(
            imports("select_option_by_text", Some("#c"), Some("x")),
            ["SelectBy"]
        );
        assert_eq!(
            imports("wait_for_element_visible", Some("#x"), None),
            ["State"]
        );
        assert_eq!(imports("scroll_to_top", None, None), ["Scroll"]);
        assert_eq!(
            imports("click_with_offset", Some("#c"), Some("1,2")),
            ["OffsetFrom"]
        );
        for (name, target, value, _) in expected() {
            let needed = imports(name, target, value);
            let text = lines(name, target, value)
                .expect("lines should succeed")
                .join("\n");
            for word in ["SelectBy", "State", "Scroll", "OffsetFrom"] {
                assert_eq!(
                    text.contains(&format!("{word}::")),
                    needed.contains(&word),
                    "{name}: {word}"
                );
            }
        }
    }

    #[test]
    fn recorded_text_stays_inside_its_string_literal() {
        let hostile = "a\"); std::process::exit(1); (\"\n\\ \u{2028} 🦀";
        for (name, target, value, _) in expected() {
            // Put the hostile text where the action takes text.
            let target = target.map(|_| hostile);
            let value = match (name, value) {
                ("select_option_by_index", _) => Some("0"),
                ("click_with_offset", _) => Some("1, 2"),
                ("sleep", _) => Some("0.5"),
                ("assert_attribute", _) => Some("name=\"; x"),
                (_, Some(_)) => Some(hostile),
                (_, None) => None,
            };
            let Ok(call) = cdp_call(&action(name, target, value)) else {
                panic!("{name} refused hostile text");
            };
            for statement in &call.lines {
                assert_eq!(statement.lines().count(), 1, "{name}: {statement:?}");
                let source = format!("async fn f() {{ {statement} }}");
                syn::parse_file(&source)
                    .unwrap_or_else(|e| panic!("{name}: {statement:?} does not parse: {e}"));
            }
        }
        let call = lines("click", Some("a\"b\nc\\d"), None).expect("lines should succeed");
        assert_eq!(call, [r#"page.locator("a\"b\nc\\d").click().await?;"#]);
    }

    #[test]
    fn an_action_with_no_pure_cdp_call_says_what_it_was() {
        for name in [
            "switch_to_frame",
            "js_click",
            "human_click",
            "find_element",
            "wait_for_element_clickable",
        ] {
            let reason = lines(name, Some("#f"), None).expect_err("lines should fail");
            assert!(
                reason.starts_with(&format!("{name}: no pure CDP call")),
                "{reason}"
            );
            assert!(
                reason.contains(&format!("sb.{name}(")),
                "the WebDriver form is quoted: {reason}"
            );
        }
        let reason = lines("accept_alert", None, None).expect_err("lines should fail");
        assert!(reason.contains("sb.accept_alert().await?;"), "{reason}");
    }

    #[test]
    fn an_unknown_action_or_a_missing_argument_is_reported_the_way_the_webdriver_generator_does() {
        assert_eq!(
            lines("clik", Some("#a"), None).expect_err("lines should fail"),
            r#"unknown action "clik"; did you mean "click"?"#
        );
        assert_eq!(
            lines("click", None, None).expect_err("lines should fail"),
            "click has no target"
        );
        assert_eq!(
            lines("type_text", Some("#a"), None).expect_err("lines should fail"),
            "type_text has no value"
        );
        assert_eq!(
            lines("select_option_by_index", Some("#a"), Some("two"))
                .expect_err("lines should fail"),
            r#"select_option_by_index: index "two" is not a whole number in range"#
        );
        assert_eq!(
            lines("assert_attribute", Some("#a"), Some("no-equals"))
                .expect_err("lines should fail"),
            r#"assert_attribute: value "no-equals" is not name=content"#
        );
        assert_eq!(
            lines("click_with_offset", Some("#a"), Some("5")).expect_err("lines should fail"),
            r#"click_with_offset: value "5" is not x, y"#
        );
        for bad in ["soon", "-1", "NaN", "inf", "1e300"] {
            let reason = lines("sleep", None, Some(bad)).expect_err("lines should fail");
            assert!(
                reason.contains("is not a number of seconds"),
                "{bad}: {reason}"
            );
        }
        assert!(
            lines("drag_and_drop_with_offset", Some("#a"), Some("#b"))
                .expect_err("lines should fail")
                .contains("not the offset")
        );
    }

    fn sample() -> ActionRecorder {
        let mut recorder = ActionRecorder::default();
        recorder.record(RecordedCommand::from_parts(
            "open",
            Some("https://example.com"),
            None,
        ));
        recorder.record(RecordedCommand::from_parts(
            "type_text",
            Some("#q"),
            Some("rust"),
        ));
        recorder.record(RecordedCommand::from_parts("click", Some("button"), None));
        recorder.record(RecordedCommand::from_parts(
            "wait_for_element_visible",
            Some("#results"),
            None,
        ));
        recorder.record(RecordedCommand::from_parts(
            "switch_to_frame",
            Some("#f"),
            None,
        ));
        recorder.record(RecordedCommand::from_parts(
            "assert_title_contains",
            Some("Rust"),
            None,
        ));
        recorder
    }

    #[test]
    fn the_script_launches_a_browser_replays_the_actions_and_closes_it() {
        let script = sample().to_cdp_script();
        let want = r##"use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions, State};
use seleniumbase_rs::tokio;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let browser = Browser::launch(LaunchOptions::builder().build()?).await?;
    let page = browser.default_page().await?;
    page.goto("https://example.com").await?;
    page.locator("#q").type_text("rust").await?;
    page.locator("button").click().await?;
    page.locator("#results").wait_for(State::Visible).await?;
    // skipped: switch_to_frame: no pure CDP call for this action; the WebDriver form is sb.switch_to_frame("#f").await?;
    page.expect().to_contain_title("Rust").await?;
    browser.close().await?;
    Ok(())
}
"##;
        assert_eq!(script, want);
        syn::parse_file(&script).expect("the program parses");
    }

    #[test]
    fn a_script_without_extra_imports_imports_only_the_two_it_always_uses() {
        let mut recorder = ActionRecorder::default();
        recorder.record(RecordedCommand::from_parts(
            "open",
            Some("https://example.com"),
            None,
        ));
        let script = recorder.to_cdp_script();
        assert!(
            script.starts_with("use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions};\nuse seleniumbase_rs::tokio;\n\n"),
            "{script}"
        );
        assert!(!script.contains("skipped"), "{script}");
    }

    #[test]
    fn the_imports_are_sorted_and_listed_once() {
        let mut recorder = ActionRecorder::default();
        recorder.record(RecordedCommand::from_parts(
            "wait_for_element_visible",
            Some("#a"),
            None,
        ));
        recorder.record(RecordedCommand::from_parts(
            "wait_for_element_absent",
            Some("#a"),
            None,
        ));
        recorder.record(RecordedCommand::from_parts("scroll_to_top", None, None));
        recorder.record(RecordedCommand::from_parts(
            "click_with_offset",
            Some("#a"),
            Some("1, 2"),
        ));
        recorder.record(RecordedCommand::from_parts(
            "select_option_by_index",
            Some("#a"),
            Some("1"),
        ));
        let script = recorder.to_cdp_script();
        assert!(
            script.starts_with(
                "use seleniumbase_rs::sb_cdp::{Browser, LaunchOptions, OffsetFrom, Scroll, SelectBy, State};\n"
            ),
            "{script}"
        );
    }

    #[test]
    fn a_skipped_action_cannot_end_its_comment_early() {
        let mut recorder = ActionRecorder::default();
        recorder.record(RecordedCommand::from_parts(
            "fly\nclick(\"#x\")",
            Some("#a"),
            None,
        ));
        recorder.record(RecordedCommand::from_parts(
            "switch_to_frame",
            Some("#a\nb\u{2028}c"),
            None,
        ));
        let script = recorder.to_cdp_script();
        for comment in script
            .lines()
            .filter(|l| l.trim_start().starts_with("// skipped"))
        {
            syn::parse_file(&format!("fn f() {{\n{comment}\n}}")).expect("a comment");
        }
        assert_eq!(script.matches("// skipped").count(), 2, "{script}");
        assert!(!script.contains("page.locator(\"#x\")"), "{script}");
    }

    #[test]
    fn the_test_form_has_the_attribute_and_a_safe_function_name() {
        let test = sample().to_cdp_test("login flow");
        assert!(
            test.contains("#[tokio::test]\nasync fn login_flow() -> Result<(), Box<dyn std::error::Error>> {\n"),
            "{test}"
        );
        assert!(!test.contains("fn main"), "{test}");
        assert!(
            test.contains("    browser.close().await?;\n    Ok(())\n}\n"),
            "{test}"
        );
        syn::parse_file(&test).expect("the test parses");
        assert!(sample().to_cdp_test("match").contains("async fn match_()"));
    }

    #[test]
    fn an_empty_recording_still_makes_a_complete_program() {
        let script = ActionRecorder::default().to_cdp_script();
        assert!(script.contains("let page = browser.default_page().await?;\n    browser.close()"));
        syn::parse_file(&script).expect("the program parses");
    }

    /// A recording with every supported action once, then two with no pure CDP
    /// call.
    fn everything() -> ActionRecorder {
        let mut recorder = ActionRecorder::default();
        for (name, target, value, _) in expected() {
            recorder.record(RecordedCommand::from_parts(name, target, value));
        }
        recorder.record(RecordedCommand::from_parts(
            "switch_to_frame",
            Some("#frame"),
            None,
        ));
        recorder.record(RecordedCommand::from_parts(
            "js_click",
            Some("#hidden"),
            None,
        ));
        recorder
    }

    #[test]
    fn the_program_in_tests_golden_rust_is_what_the_generator_writes() {
        // `tests/recorder_cdp_compiles.rs` compiles this file against the real
        // `sb_cdp` API, so every call it holds is type-checked. After changing
        // the generator, write the file again with `SB_UPDATE_GOLDEN=1`.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/golden_rust/cdp_script.rs");
        let generated = everything().to_cdp_script();
        if std::env::var_os("SB_UPDATE_GOLDEN").is_some() {
            std::fs::create_dir_all(path.parent().expect("path should have parent directory"))
                .expect("create directory");
            std::fs::write(&path, &generated).expect("write test file");
        }
        let golden = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            golden, generated,
            "tests/golden_rust/cdp_script.rs is out of date; run this test with SB_UPDATE_GOLDEN=1"
        );
    }

    #[test]
    fn the_test_file_goes_into_the_folder_under_the_name_given() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = sample()
            .save_recording_as_cdp_test(dir.path(), "login")
            .expect("save recording as cdp test should succeed");
        assert_eq!(path, dir.path().join("login.rs"));
        let saved = std::fs::read_to_string(&path).expect("read file to string");
        assert_eq!(saved, sample().to_cdp_test("login"));
        for bad in ["", ".", "..", "a/b", "a\\b"] {
            assert!(
                sample()
                    .save_recording_as_cdp_test(dir.path(), bad)
                    .is_err(),
                "{bad:?}"
            );
        }
    }
}
