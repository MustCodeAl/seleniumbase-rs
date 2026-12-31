use crate::error::ErrorKind;
use std::io::Cursor;
use std::sync::Mutex;

use super::commands::*;
use super::render::{Failure, SourceSpot};
use super::*;
use crate::error::SeleniumBaseError;
use async_trait::async_trait;
use std::path::Path;

/// A page whose answers are fixed and whose calls are recorded.
struct FakePage {
    url: Result<String, String>,
    screenshot: Result<Vec<u8>, String>,
    calls: Mutex<Vec<String>>,
}

impl FakePage {
    fn new() -> Self {
        Self {
            url: Ok("https://example.com/login".to_owned()),
            screenshot: Ok(b"\x89PNG-bytes".to_vec()),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("acquire mutex lock").clone()
    }

    fn note(&self, call: &str) {
        self.calls
            .lock()
            .expect("acquire mutex lock")
            .push(call.to_owned());
    }
}

fn browser_error(text: &str) -> SeleniumBaseError {
    SeleniumBaseError::test_lifecycle(text)
}

#[async_trait]
impl PromptPage for FakePage {
    async fn url(&self) -> Result<String, SeleniumBaseError> {
        self.url.clone().map_err(|text| browser_error(&text))
    }

    async fn title(&self) -> Result<String, SeleniumBaseError> {
        Ok("Login".to_owned())
    }

    async fn screenshot_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        self.note("screenshot");
        self.screenshot.clone().map_err(|text| browser_error(&text))
    }

    async fn page_source(&self) -> Result<String, SeleniumBaseError> {
        self.note("source");
        Ok("<html><body>hi</body></html>".to_owned())
    }

    async fn evaluate(&self, expression: &str) -> Result<Value, SeleniumBaseError> {
        self.note(&format!("evaluate {expression}"));
        match expression {
            "1 + 1" => Ok(serde_json::json!(2)),
            "document.title" => Ok(serde_json::json!("Login")),
            "obj" => Ok(serde_json::from_str(r#"{"a":1,"b":[1,2]}"#).expect("valid JSON fixture")),

            other => Err(browser_error(&format!("ReferenceError: {other}"))),
        }
    }
}

/// A prompt that reads `script` and keeps its files in `logs`.
fn prompt(script: &str, logs: &Path) -> DebugPrompt<ReaderInput<Cursor<Vec<u8>>>, Vec<u8>> {
    DebugPrompt::from_reader(Cursor::new(script.as_bytes().to_vec()), Vec::new()).logs_dir(logs)
}

fn written(prompt: &DebugPrompt<ReaderInput<Cursor<Vec<u8>>>, Vec<u8>>) -> String {
    String::from_utf8_lossy(prompt.output()).into_owned()
}

async fn run(
    script: &str,
    kind: PromptKind,
    page: &FakePage,
    logs: &Path,
) -> (PromptOutcome, String) {
    let mut prompt = prompt(script, logs);
    let outcome = prompt
        .pause(
            kind,
            "login.valid_login",
            "Paused at login page setup.",
            page,
        )
        .await
        .expect("pause should succeed");
    (outcome, written(&prompt))
}

#[tokio::test]
async fn the_banner_names_the_kind_the_test_and_the_page() {
    let logs = tempfile::tempdir().expect("create temp directory");

    let (outcome, text) = run("c\n", PromptKind::Breakpoint, &FakePage::new(), logs.path()).await;

    assert_eq!(outcome, PromptOutcome::Continue);
    assert!(
        text.contains("[BREAKPOINT]: Paused at login page setup."),
        "{text}"
    );
    assert!(
        text.contains("test:  login.valid_login   page: https://example.com/login  \"Login\""),
        "{text}"
    );
    assert!(
        text.contains("Perform your manual actions in the browser now."),
        "{text}"
    );
    assert!(text.contains(COMMANDS), "{text}");
    assert!(
        text.ends_with("Type 'c' and press [ENTER] to continue execution: "),
        "{text}"
    );
}

#[tokio::test]
async fn every_kind_has_its_own_label_and_only_breakpoints_invite_manual_actions() {
    let logs = tempfile::tempdir().expect("create temp directory");
    let cases = [
        (PromptKind::Breakpoint, "[BREAKPOINT]", true),
        (
            PromptKind::RecorderBreakpoint,
            "[RECORDER BREAKPOINT]",
            true,
        ),
        (PromptKind::Trace, "[TRACE]", false),
        (PromptKind::PostMortem, "[POST MORTEM]", false),
        (PromptKind::FinalTrace, "[FINAL TRACE]", false),
    ];

    for (kind, label, invites) in cases {
        let page = FakePage::new();
        let (_, text) = run("c\n", kind, &page, logs.path()).await;

        assert!(text.contains(label), "{kind:?}: {text}");
        assert_eq!(
            text.contains("Perform your manual actions"),
            invites,
            "{kind:?}: {text}"
        );
    }
}

#[tokio::test]
async fn a_banner_without_a_message_has_no_colon() {
    let logs = tempfile::tempdir().expect("create temp directory");
    let mut prompt = prompt("c\n", logs.path());

    prompt
        .pause(PromptKind::Trace, "t", "", &FakePage::new())
        .await
        .expect("pause should succeed");

    let text = written(&prompt);
    assert!(text.starts_with("\n[TRACE]\n"), "{text}");
}

#[tokio::test]
async fn c_and_continue_in_any_case_continue() {
    let logs = tempfile::tempdir().expect("create temp directory");

    for script in ["c\n", "continue\n", "C\n", "  Continue  \r\n"] {
        let (outcome, _) = run(
            script,
            PromptKind::Breakpoint,
            &FakePage::new(),
            logs.path(),
        )
        .await;

        assert_eq!(outcome, PromptOutcome::Continue, "{script:?}");
    }
}

#[tokio::test]
async fn q_and_quit_stop_the_test() {
    let logs = tempfile::tempdir().expect("create temp directory");

    for script in ["q\n", "quit\n", "u\nq\nc\n"] {
        let (outcome, _) = run(
            script,
            PromptKind::Breakpoint,
            &FakePage::new(),
            logs.path(),
        )
        .await;

        assert_eq!(outcome, PromptOutcome::Quit, "{script:?}");
    }
}

#[tokio::test]
async fn the_end_of_the_input_continues_instead_of_hanging() {
    let logs = tempfile::tempdir().expect("create temp directory");

    let (outcome, text) = run("", PromptKind::PostMortem, &FakePage::new(), logs.path()).await;

    assert_eq!(outcome, PromptOutcome::Continue);
    assert!(text.contains("input closed: continuing"), "{text}");
}

#[tokio::test]
async fn s_saves_numbered_screenshots_in_the_test_folder() {
    let logs = tempfile::tempdir().expect("create temp directory");
    let page = FakePage::new();

    let (outcome, text) = run("s\ns\nc\n", PromptKind::Breakpoint, &page, logs.path()).await;

    assert_eq!(outcome, PromptOutcome::Continue);
    let folder = logs.path().join("login.valid_login");
    assert_eq!(
        std::fs::read(folder.join("breakpoint_1.png")).expect("read file bytes"),
        b"\x89PNG-bytes"
    );
    assert!(folder.join("breakpoint_2.png").exists());
    assert!(
        text.contains("breakpoint_1.png"),
        "the path is printed: {text}"
    );
    assert!(text.contains("breakpoint_2.png"), "{text}");
}

#[tokio::test]
async fn src_saves_the_page_source() {
    let logs = tempfile::tempdir().expect("create temp directory");

    let (_, text) = run(
        "src\nc\n",
        PromptKind::Breakpoint,
        &FakePage::new(),
        logs.path(),
    )
    .await;

    let file = logs
        .path()
        .join("login.valid_login")
        .join("page_source_1.html");
    assert_eq!(
        std::fs::read_to_string(&file).expect("read file to string"),
        "<html><body>hi</body></html>"
    );
    assert!(text.contains("page_source_1.html"), "{text}");
}

#[tokio::test]
async fn a_saved_file_is_never_replaced() {
    let logs = tempfile::tempdir().expect("create temp directory");
    let folder = logs.path().join("login.valid_login");
    std::fs::create_dir_all(&folder).expect("create directory");
    std::fs::write(folder.join("breakpoint_1.png"), b"earlier").expect("write test file");

    run(
        "s\nc\n",
        PromptKind::Breakpoint,
        &FakePage::new(),
        logs.path(),
    )
    .await;

    assert_eq!(
        std::fs::read(folder.join("breakpoint_1.png")).expect("read file bytes"),
        b"earlier"
    );
    assert!(folder.join("breakpoint_2.png").exists());
}

#[tokio::test]
async fn u_shows_the_address_and_the_title() {
    let logs = tempfile::tempdir().expect("create temp directory");

    let (_, text) = run(
        "u\nc\n",
        PromptKind::Breakpoint,
        &FakePage::new(),
        logs.path(),
    )
    .await;

    // Once in the banner, once for the command.
    assert_eq!(
        text.matches("page: https://example.com/login  \"Login\"")
            .count(),
        2,
        "{text}"
    );
}

#[tokio::test]
async fn js_prints_the_value_as_json_and_survives_an_error() {
    let logs = tempfile::tempdir().expect("create temp directory");
    let page = FakePage::new();

    let (outcome, text) = run(
        "js 1 + 1;\njs document.title\njs nope\nc\n",
        PromptKind::Breakpoint,
        &page,
        logs.path(),
    )
    .await;

    assert_eq!(
        outcome,
        PromptOutcome::Continue,
        "an error does not end the pause"
    );
    assert_eq!(
        page.calls(),
        ["evaluate 1 + 1", "evaluate document.title", "evaluate nope"]
    );
    assert!(text.contains("execution: 2\n"), "{text}");
    assert!(text.contains("(sbdb) \"Login\"\n"), "{text}");
    assert!(
        text.contains("error: ") && text.contains("ReferenceError: nope"),
        "{text}"
    );
}

#[tokio::test]
async fn js_without_an_expression_says_how_to_use_it() {
    let logs = tempfile::tempdir().expect("create temp directory");
    let page = FakePage::new();

    let (_, text) = run("js\nc\n", PromptKind::Breakpoint, &page, logs.path()).await;

    assert!(text.contains("usage: js <expression>"), "{text}");
    assert!(page.calls().is_empty());
}

#[tokio::test]
async fn h_lists_the_commands_and_an_unknown_one_is_refused() {
    let logs = tempfile::tempdir().expect("create temp directory");

    let (outcome, text) = run(
        "h\nfrobnicate\n\nc\n",
        PromptKind::Breakpoint,
        &FakePage::new(),
        logs.path(),
    )
    .await;

    assert_eq!(outcome, PromptOutcome::Continue);
    assert!(
        text.contains("save the viewport as breakpoint_<n>.png"),
        "{text}"
    );
    assert!(text.contains("unknown command 'frobnicate'"), "{text}");
}

#[tokio::test]
async fn a_page_that_cannot_be_asked_does_not_stop_the_pause() {
    let logs = tempfile::tempdir().expect("create temp directory");
    let mut page = FakePage::new();
    page.url = Err("no such window".to_owned());
    page.screenshot = Err("no such window".to_owned());

    let (outcome, text) = run("s\nc\n", PromptKind::Breakpoint, &page, logs.path()).await;

    assert_eq!(outcome, PromptOutcome::Continue);
    assert!(text.contains("page: (unavailable: "), "{text}");
    assert!(text.contains("could not take a screenshot: "), "{text}");
    assert!(
        !logs.path().join("login.valid_login").exists(),
        "nothing was written"
    );
}

#[tokio::test]
async fn continuing_from_a_recorder_breakpoint_saves_a_screenshot() {
    let logs = tempfile::tempdir().expect("create temp directory");
    let page = FakePage::new();

    run("c\n", PromptKind::RecorderBreakpoint, &page, logs.path()).await;

    assert_eq!(page.calls(), ["screenshot"]);
    assert!(
        logs.path()
            .join("login.valid_login")
            .join("breakpoint_1.png")
            .exists()
    );
}

#[tokio::test]
async fn quitting_or_another_kind_saves_nothing() {
    let logs = tempfile::tempdir().expect("create temp directory");
    let page = FakePage::new();

    run("q\n", PromptKind::RecorderBreakpoint, &page, logs.path()).await;
    run("c\n", PromptKind::Breakpoint, &page, logs.path()).await;

    assert!(page.calls().is_empty(), "{:?}", page.calls());
}

#[tokio::test]
async fn a_test_id_cannot_name_a_folder_outside_the_logs() {
    let logs = tempfile::tempdir().expect("create temp directory");
    let page = FakePage::new();
    let mut prompt = prompt("s\nc\n", logs.path());

    prompt
        .pause(PromptKind::Breakpoint, "../../etc/passwd", "m", &page)
        .await
        .expect("pause should succeed");

    let entries: Vec<_> = std::fs::read_dir(logs.path())
        .expect("read directory")
        .collect();
    assert_eq!(entries.len(), 1, "one folder inside the logs");
    let name = entries[0]
        .as_ref()
        .expect("expected Some value")
        .file_name();
    assert_eq!(
        name.to_str().expect("convert to UTF-8 string"),
        "_.._etc_passwd"
    );
}

#[test]
fn folder_names_keep_dots_but_not_a_leading_one() {
    assert_eq!(folder_name("login.valid_login"), "login.valid_login");
    assert_eq!(folder_name("a::b c"), "a__b_c");
    assert_eq!(folder_name(".."), "test");
    assert_eq!(folder_name(""), "test");
    assert_eq!(folder_name(&"x".repeat(500)).len(), MAX_FOLDER_LEN);
}

#[test]
fn breakpoints_are_on_unless_the_variable_says_off() {
    assert!(enabled_by(None));
    assert!(enabled_by(Some("1")));
    assert!(enabled_by(Some("")));
    for off in ["0", "false", "FALSE", "no", "off", " 0 "] {
        assert!(!enabled_by(Some(off)), "{off:?}");
    }
}

#[test]
fn a_pipe_is_not_a_terminal() {
    // Under `cargo test` and nextest standard input is not a person.
    if !io::stdin().is_terminal() {
        assert!(DebugPrompt::from_terminal().is_none());
        assert!(breakpoint_prompt().is_none());
    } else {
        assert!(DebugPrompt::from_terminal().is_some());
        assert_eq!(breakpoint_prompt().is_some(), breakpoints_enabled());
    }
}

#[test]
fn a_line_loses_only_its_line_end() {
    assert_eq!(trim_line_end("c\n"), "c");
    assert_eq!(trim_line_end("c\r\n"), "c");
    assert_eq!(trim_line_end("  c "), "  c ");
}

#[test]
fn commands_are_recognised() {
    assert_eq!(parse("c"), Command::Continue);
    assert_eq!(parse("QUIT"), Command::Quit);
    assert_eq!(parse("src"), Command::Source);
    assert_eq!(parse("source"), Command::Source);
    assert_eq!(parse("s"), Command::Screenshot);
    assert_eq!(parse("u"), Command::Url);
    assert_eq!(parse("js  1 + 1 "), Command::Js("1 + 1"));
    assert_eq!(parse("js"), Command::JsUsage);
    assert_eq!(parse("?"), Command::Help);
    assert_eq!(parse("   "), Command::Empty);
    assert_eq!(parse("go now"), Command::Unknown("go"));
    // Short debugger command aliases.
    assert_eq!(parse("r"), Command::Retry);
    assert_eq!(parse("retry"), Command::Retry);
    assert_eq!(parse("l"), Command::List);
    assert_eq!(parse("ll"), Command::LongList);
    assert_eq!(parse("w"), Command::Where);
    assert_eq!(parse("where"), Command::Where);
    assert_eq!(parse("dt"), Command::Devtools);
    assert_eq!(parse("p 1 + 1"), Command::Print("1 + 1"));
    assert_eq!(parse("pp obj"), Command::Js("obj"));
    assert_eq!(parse("p"), Command::JsUsage);
    assert_eq!(parse("pp"), Command::JsUsage);
    assert_eq!(parse("find #go"), Command::Find("#go"));
    assert_eq!(parse("f .a .b"), Command::Find(".a .b"));
    assert_eq!(parse("find"), Command::FindUsage);
    assert_eq!(parse("t"), Command::Text(""));
    assert_eq!(parse("text h1"), Command::Text("h1"));
    assert_eq!(parse("html #x"), Command::Html("#x"));
    let script = find_script("a[href=\"x\"]");
    assert!(script.ends_with("(\"a[href=\\\"x\\\"]\")"), "{script}");
}

// ---- the frame, the source listing and the short commands ----

/// A page with fixed answers, for the commands that only read.
struct StubPage {
    url: String,
    title: String,
    devtools: Option<String>,
}

impl StubPage {
    fn new(url: &str, title: &str) -> Self {
        Self {
            url: url.to_owned(),
            title: title.to_owned(),
            devtools: None,
        }
    }
}

#[async_trait]
impl PromptPage for StubPage {
    async fn url(&self) -> Result<String, SeleniumBaseError> {
        Ok(self.url.clone())
    }

    async fn title(&self) -> Result<String, SeleniumBaseError> {
        Ok(self.title.clone())
    }

    async fn screenshot_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        Ok(Vec::new())
    }

    async fn page_source(&self) -> Result<String, SeleniumBaseError> {
        Ok(String::new())
    }

    async fn evaluate(&self, _expression: &str) -> Result<Value, SeleniumBaseError> {
        Ok(Value::Null)
    }

    async fn devtools_url(&self) -> Result<Option<String>, SeleniumBaseError> {
        Ok(self.devtools.clone())
    }
}

/// The test of the docs' example, nine lines.
const TEST_SOURCE: [&str; 9] = [
    "async fn login(sb: Sb) -> Result<()> {",
    "    sb.run(async |sb| {",
    "        sb.open(\"https://example.com/login\").await?;",
    "        sb.type_text(\"#user\", \"demo\").await?;",
    "        sb.click(\"#go\").await?;",
    "        Ok(())",
    "    })",
    "    .await",
    "}",
];

/// Writes `lines` to a file in `dir` and returns a scene pointing at its
/// line `line`, with the file's path.
fn scene_in(dir: &Path, lines: &[String], line: u32) -> (Scene, String) {
    let file = dir.join("login.rs");
    std::fs::write(&file, lines.join("\n")).expect("write test file");
    let path = file.to_str().expect("convert to UTF-8 string").to_owned();
    (Scene::at(SourceSpot::new(path.clone(), line, 1)), path)
}

fn numbered(count: usize) -> Vec<String> {
    (1..=count)
        .map(|n| format!("let step_{n} = {n};"))
        .collect()
}

fn the_test() -> Vec<String> {
    TEST_SOURCE.iter().map(|line| (*line).to_owned()).collect()
}

/// Runs `script` against `page` with `scene`, with colour on or off.
async fn run_in(
    script: &str,
    kind: PromptKind,
    page: &dyn PromptPage,
    scene: &Scene,
    color: bool,
) -> (PromptOutcome, String) {
    let logs = tempfile::tempdir().expect("create temp directory");
    let mut prompt = prompt(script, logs.path()).color(color);
    let outcome = prompt
        .pause_in(
            kind,
            "login.valid_login",
            "Paused at login page setup.",
            page,
            scene,
        )
        .await
        .expect("pause in should succeed");
    (outcome, written(&prompt))
}

#[tokio::test]
async fn the_plain_banner_of_a_breakpoint_lists_the_code_around_the_call() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (scene, path) = scene_in(dir.path(), &numbered(10), 8);

    let (_, text) = run_in(
        "c\n",
        PromptKind::Breakpoint,
        &FakePage::new(),
        &scene,
        false,
    )
    .await;

    let expected = [
        "".to_owned(),
        "[BREAKPOINT]: Paused at login page setup.".to_owned(),
        "  test:  login.valid_login   page: https://example.com/login  \"Login\"".to_owned(),
        format!("> {path}(8)"),
        "   ...".to_owned(),
        "   3     let step_3 = 3;".to_owned(),
        "   4     let step_4 = 4;".to_owned(),
        "   5     let step_5 = 5;".to_owned(),
        "   6     let step_6 = 6;".to_owned(),
        "   7     let step_7 = 7;".to_owned(),
        "   8  -> let step_8 = 8;".to_owned(),
        "   9     let step_9 = 9;".to_owned(),
        "  10     let step_10 = 10;".to_owned(),
        "".to_owned(),
        "Perform your manual actions in the browser now.".to_owned(),
        COMMANDS.to_owned(),
        "Type 'c' and press [ENTER] to continue execution: ".to_owned(),
    ]
    .join("\n");
    assert_eq!(text, expected);
}

#[tokio::test]
async fn the_coloured_banner_paints_the_label_the_test_the_page_and_the_commands() {
    let (outcome, text) = run_in(
        "c\n",
        PromptKind::Breakpoint,
        &FakePage::new(),
        &Scene::default(),
        true,
    )
    .await;

    assert_eq!(outcome, PromptOutcome::Continue);
    let expected = [
        "".to_owned(),
        // The label in bold cyan.
        "\x1b[36;1m[BREAKPOINT]\x1b[0m: Paused at login page setup.".to_owned(),
        "  \x1b[2mtest:\x1b[0m  \x1b[35;1mlogin.valid_login\x1b[0m   page: \x1b[36mhttps://example.com/login\x1b[0m  \x1b[2m\"Login\"\x1b[0m".to_owned(),
        "Perform your manual actions in the browser now.".to_owned(),
        format!("\x1b[2m{COMMANDS}\x1b[0m"),
        "Type 'c' and press [ENTER] to continue execution: ".to_owned(),
    ]
    .join("\n");
    assert_eq!(text, expected);
}

#[tokio::test]
async fn a_post_mortem_names_the_error_the_step_and_marks_the_failing_line() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (scene, path) = scene_in(dir.path(), &the_test(), 2);
    let err = SeleniumBaseError::from(ErrorKind::ElementNotFound {
        selector: "#go".to_owned(),
        strategy: "css".to_owned(),
    });
    let hint = err.hint().expect("hint should succeed");
    let scene = scene
        .into_builder()
        .failure(Failure::from_error(&err))
        .build();

    let (_, text) = run_in(
        "c\n",
        PromptKind::PostMortem,
        &FakePage::new(),
        &scene,
        false,
    )
    .await;

    let expected = [
        "".to_owned(),
        "[POST MORTEM]: Paused at login page setup.".to_owned(),
        "  test:  login.valid_login   page: https://example.com/login  \"Login\"".to_owned(),
        format!("> {path}(2) test body"),
        "   2         sb.run(async |sb| {".to_owned(),
        "   3             sb.open(\"https://example.com/login\").await?;".to_owned(),
        "   4             sb.type_text(\"#user\", \"demo\").await?;".to_owned(),
        "   5  >>         sb.click(\"#go\").await?;".to_owned(),
        "   6             Ok(())".to_owned(),
        "   7         })".to_owned(),
        "".to_owned(),
        "  error: element not found: #go (strategy: css)".to_owned(),
        "  step:  element not found   selector #go".to_owned(),
        "  next:  [TERMINAL]".to_owned(),
        format!("  hint:  {hint}"),
        POST_MORTEM_COMMANDS.to_owned(),
        "Type 'c' and press [ENTER] to continue execution: ".to_owned(),
    ]
    .join("\n");
    assert_eq!(text, expected);
}

#[tokio::test]
async fn the_coloured_post_mortem_highlights_the_error_the_selector_and_the_address() {
    let scene = Scene::builder()
        .failure(Failure::from_error(&SeleniumBaseError::from(
            ErrorKind::Navigation {
                url: "https://example.com/gone".to_owned(),
                reason: "net::ERR_NAME_NOT_RESOLVED".to_owned(),
            },
        )))
        .build();

    let (_, text) = run_in(
        "c\n",
        PromptKind::PostMortem,
        &FakePage::new(),
        &scene,
        true,
    )
    .await;

    assert!(
        text.contains("\x1b[31;1m[POST MORTEM]\x1b[0m: "),
        "bold red: {text:?}"
    );
    assert!(
        text.contains("\x1b[31;1mnavigation to 'https://example.com/gone' failed: net::ERR_NAME_NOT_RESOLVED\x1b[0m"),
        "the error is bold red: {text:?}"
    );
    assert!(
        text.contains("url \x1b[36mhttps://example.com/gone\x1b[0m"),
        "the address is cyan: {text:?}"
    );
    assert!(
        text.contains("\x1b[33;1m[RETRY]\x1b[0m"),
        "retry badge in bold yellow: {text:?}"
    );
    assert!(
        text.contains("\x1b[33;1mhint:\x1b[0m"),
        "hint label in bold yellow: {text:?}"
    );
}

#[tokio::test]
async fn l_lists_the_code_again_and_ll_lists_more_of_it() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (scene, path) = scene_in(dir.path(), &numbered(100), 50);

    let (_, text) = run_in(
        "l\nll\nc\n",
        PromptKind::Breakpoint,
        &FakePage::new(),
        &scene,
        false,
    )
    .await;

    assert_eq!(
        text.matches(&format!("> {path}(50)\n")).count(),
        3,
        "the banner, l and ll each show the code: {text}"
    );
    assert_eq!(
        text.matches("  45     let step_45 = 45;\n").count(),
        3,
        "five lines before the call, three times"
    );
    assert_eq!(
        text.matches("  25     let step_25 = 25;\n").count(),
        1,
        "only ll reaches that far"
    );
    assert!(text.contains("  50  -> let step_50 = 50;\n"), "{text}");
}

#[tokio::test]
async fn l_without_a_known_place_says_so_and_goes_on() {
    let (outcome, text) = run_in(
        "l\nw\nc\n",
        PromptKind::Breakpoint,
        &FakePage::new(),
        &Scene::default(),
        false,
    )
    .await;

    assert_eq!(outcome, PromptOutcome::Continue);
    assert_eq!(
        text.matches("the source position of this pause is not known")
            .count(),
        2,
        "l and w: {text}"
    );
}

#[tokio::test]
async fn w_shows_where_the_pause_is_and_on_which_page() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let (scene, path) = scene_in(dir.path(), &numbered(10), 8);

    let (_, text) = run_in(
        "w\nc\n",
        PromptKind::Breakpoint,
        &FakePage::new(),
        &scene,
        false,
    )
    .await;

    let after_banner = text
        .split("continue execution: ")
        .nth(1)
        .expect("expected nth iterator element");
    assert_eq!(
        after_banner,
        format!(
            "> {path}(8)\n  test:  login.valid_login   page: https://example.com/login  \"Login\"\n(sbdb) "
        )
    );
}

#[tokio::test]
async fn p_prints_one_line_and_pp_and_js_print_it_indented() {
    let (_, text) = run_in(
        "p obj\npp obj\njs obj\nc\n",
        PromptKind::Breakpoint,
        &FakePage::new(),
        &Scene::default(),
        false,
    )
    .await;

    assert_eq!(
        text.matches("{\"a\":1,\"b\":[1,2]}\n").count(),
        1,
        "p is compact: {text}"
    );
    assert_eq!(
        text.matches("{\n  \"a\": 1,\n  \"b\": [\n    1,\n    2\n  ]\n}\n")
            .count(),
        2,
        "pp and js are pretty: {text}"
    );
}

#[tokio::test]
async fn r_retries_after_a_failure_and_only_then() {
    let (outcome, _) = run_in(
        "r\n",
        PromptKind::PostMortem,
        &FakePage::new(),
        &Scene::default(),
        false,
    )
    .await;
    assert_eq!(outcome, PromptOutcome::Retry);

    let (outcome, text) = run_in(
        "retry\nc\n",
        PromptKind::Breakpoint,
        &FakePage::new(),
        &Scene::default(),
        false,
    )
    .await;
    assert_eq!(outcome, PromptOutcome::Continue);
    assert!(
        text.contains("retry is only possible after a failed test (--sbdb)"),
        "{text}"
    );
}

#[tokio::test]
async fn dt_prints_the_devtools_address_or_says_there_is_none() {
    let mut page = StubPage::new("https://example.com/", "Example");
    let (_, none) = run_in(
        "dt\nc\n",
        PromptKind::Breakpoint,
        &page,
        &Scene::default(),
        false,
    )
    .await;
    assert!(
        none.contains("DevTools is not reachable from this browser"),
        "{none}"
    );

    page.devtools = Some(
        "http://127.0.0.1:9222/devtools/inspector.html?ws=127.0.0.1:9222/devtools/page/AB"
            .to_owned(),
    );
    let (_, some) = run_in(
        "devtools\nc\n",
        PromptKind::Breakpoint,
        &page,
        &Scene::default(),
        false,
    )
    .await;
    assert!(
        some.contains("DevTools: http://127.0.0.1:9222/devtools/inspector.html?ws=127.0.0.1:9222/devtools/page/AB\n"),
        "{some}"
    );
}

#[tokio::test]
async fn the_prompt_after_a_command_is_the_sb_prompt() {
    let (_, text) = run_in(
        "u\nc\n",
        PromptKind::Breakpoint,
        &FakePage::new(),
        &Scene::default(),
        false,
    )
    .await;
    assert!(text.ends_with("\n(sbdb) "), "{text:?}");

    let (_, coloured) = run_in(
        "u\nc\n",
        PromptKind::Breakpoint,
        &FakePage::new(),
        &Scene::default(),
        true,
    )
    .await;
    assert!(
        coloured.ends_with("\n\x1b[1m(sbdb) \x1b[0m"),
        "{coloured:?}"
    );
}

#[tokio::test]
async fn plain_output_never_holds_an_escape_even_for_hostile_text() {
    let page = StubPage::new("https://x.test/\x1b[2J", "T\x1b]0;pwned\x07");
    let scene = Scene::at(SourceSpot::new("gone.rs", 1, 1))
        .into_builder()
        .failure(Failure::from_error(&SeleniumBaseError::assertion_failed(
            "a\x1b[31mb".to_owned(),
        )))
        .build();

    let (_, text) = run_in("u\nw\nl\nc\n", PromptKind::PostMortem, &page, &scene, false).await;

    assert!(!text.contains('\x1b') && !text.contains('\x07'), "{text:?}");
}

#[tokio::test]
async fn coloured_output_holds_only_the_prompts_own_escapes() {
    let page = StubPage::new("https://x.test/\x1b[2J", "T\x1b]0;pwned\x07");
    let scene = Scene::at(SourceSpot::new("gone.rs", 1, 1))
        .into_builder()
        .failure(Failure::from_error(&SeleniumBaseError::assertion_failed(
            "a\x1b[31mb".to_owned(),
        )))
        .build();

    let (_, text) = run_in("u\nc\n", PromptKind::PostMortem, &page, &scene, true).await;

    assert!(!text.contains("\x1b[2J"), "{text:?}");
    assert!(!text.contains("\x1b]0;"), "{text:?}");
    assert!(!text.contains('\x07'), "{text:?}");
    assert!(text.contains("\u{fffd}"), "replaced, not dropped: {text:?}");
}

#[tokio::test]
async fn a_prompt_made_with_new_is_plain_until_colour_is_asked_for() {
    let logs = tempfile::tempdir().expect("create temp directory");
    let scene = Scene::default();
    let mut plain = prompt("c\n", logs.path());
    plain
        .pause_in(PromptKind::Trace, "t", "m", &FakePage::new(), &scene)
        .await
        .expect("pause in should succeed");
    let mut painted = prompt("c\n", logs.path()).color(true);
    painted
        .pause_in(PromptKind::Trace, "t", "m", &FakePage::new(), &scene)
        .await
        .expect("pause in should succeed");

    assert!(!written(&plain).contains('\x1b'));
    assert!(written(&painted).contains('\x1b'));
}

/// Two prompts started together both finish, one turn after the other:
/// the turn is released when a pause ends, so neither waits for ever.
#[tokio::test]
async fn prompts_take_turns() {
    let logs = tempfile::tempdir().expect("create temp directory");
    let first_page = FakePage::new();
    let second_page = FakePage::new();
    let mut first = prompt("c\n", logs.path());
    let mut second = prompt("c\n", logs.path());

    let (a, b) = tokio::join!(
        first.pause(PromptKind::Breakpoint, "one", "first", &first_page),
        second.pause(PromptKind::Breakpoint, "two", "second", &second_page),
    );

    assert_eq!(a.expect("a should succeed"), PromptOutcome::Continue);
    assert_eq!(b.expect("b should succeed"), PromptOutcome::Continue);
}

/// A page whose `evaluate` handler is scripted per test.
struct EvalPage<F> {
    handler: F,
}

#[async_trait]
impl<F> PromptPage for EvalPage<F>
where
    F: Fn(&str) -> Result<Value, SeleniumBaseError> + Sync,
{
    async fn url(&self) -> Result<String, SeleniumBaseError> {
        Ok("https://example.com/app".to_owned())
    }

    async fn title(&self) -> Result<String, SeleniumBaseError> {
        Ok("App".to_owned())
    }

    async fn screenshot_png(&self) -> Result<Vec<u8>, SeleniumBaseError> {
        Ok(Vec::new())
    }

    async fn page_source(&self) -> Result<String, SeleniumBaseError> {
        Ok(String::new())
    }

    async fn evaluate(&self, expression: &str) -> Result<Value, SeleniumBaseError> {
        (self.handler)(expression)
    }
}

#[test]
fn cookies_and_storage_commands_parse_aliases() {
    assert_eq!(parse("cookies"), Command::Cookies);
    assert_eq!(parse("ck"), Command::Cookies);
    assert_eq!(parse("COOKIES"), Command::Cookies);
    assert_eq!(parse("storage"), Command::Storage);
    assert_eq!(parse("ls"), Command::Storage);
    assert_eq!(parse("STORAGE"), Command::Storage);
}

#[tokio::test]
async fn find_command_renders_unicode_table_and_handles_empty_and_errors() {
    let page = EvalPage {
        handler: |expr: &str| {
            if expr.contains("\".btn\"") {
                Ok(serde_json::json!({
                    "selector": ".btn",
                    "count": 12,
                    "firstBox": [10.0, 20.0, 120.0, 36.0],
                    "inViewport": true,
                    "items": [
                        {
                            "index": 1,
                            "tag": "button",
                            "id": "submit",
                            "className": "btn primary",
                            "visible": true,
                            "enabled": true,
                            "text": "Sign in"
                        },
                        {
                            "index": 2,
                            "tag": "a",
                            "id": "",
                            "className": "btn secondary",
                            "visible": false,
                            "enabled": true,
                            "text": "Cancel"
                        }
                    ]
                }))
            } else if expr.contains("\".missing\"") {
                Ok(serde_json::json!({
                    "selector": ".missing",
                    "count": 0,
                    "items": []
                }))
            } else {
                Ok(serde_json::json!({
                    "error": "SyntaxError: invalid selector"
                }))
            }
        },
    };

    let (_, text) = run_in(
        "find .btn\nf .missing\nfind [\nc\n",
        PromptKind::Breakpoint,
        &page,
        &Scene::default(),
        false,
    )
    .await;

    assert!(
        text.contains(
            "find .btn (12 matches, showing first 2)  first box: (10, 20) 120x36 [in viewport]"
        ),
        "{text}"
    );
    assert!(
        text.contains('┌') && text.contains('│') && text.contains('└'),
        "{text}"
    );
    assert!(
        text.contains("button") && text.contains("submit") && text.contains("Sign in"),
        "{text}"
    );
    assert!(text.contains("no elements matched .missing"), "{text}");
    assert!(
        text.contains("selector error: SyntaxError: invalid selector"),
        "{text}"
    );
}

#[tokio::test]
async fn cookies_command_renders_table_and_honest_empty_state() {
    let filled = EvalPage {
        handler: |_: &str| {
            Ok(serde_json::json!([
                { "name": "session_hint", "value": "v1" },
                { "name": "theme", "value": "dark" }
            ]))
        },
    };
    let (_, text) = run_in(
        "cookies\nc\n",
        PromptKind::Breakpoint,
        &filled,
        &Scene::default(),
        false,
    )
    .await;
    assert!(
        text.contains("Cookies (2 visible to JS; HttpOnly cookies omitted)"),
        "{text}"
    );
    assert!(
        text.contains("┌") && text.contains("session_hint") && text.contains("dark"),
        "{text}"
    );

    let empty = EvalPage {
        handler: |_: &str| Ok(serde_json::json!([])),
    };
    let (_, empty_text) = run_in(
        "ck\nc\n",
        PromptKind::Breakpoint,
        &empty,
        &Scene::default(),
        false,
    )
    .await;
    assert!(
        empty_text.contains(
            "No cookies visible to JavaScript (HttpOnly cookies are hidden from document.cookie)."
        ),
        "{empty_text}"
    );
}

#[tokio::test]
async fn storage_command_renders_table_and_empty_state() {
    let filled = EvalPage {
        handler: |_: &str| {
            Ok(serde_json::json!([
                { "area": "local", "key": "token", "value": "abc" },
                { "area": "session", "key": "step", "value": "2" }
            ]))
        },
    };
    let (_, text) = run_in(
        "storage\nc\n",
        PromptKind::Breakpoint,
        &filled,
        &Scene::default(),
        false,
    )
    .await;
    assert!(text.contains("Web Storage (2 entries)"), "{text}");
    assert!(
        text.contains("Area") && text.contains("local") && text.contains("session"),
        "{text}"
    );

    let empty = EvalPage {
        handler: |_: &str| Ok(serde_json::json!([])),
    };
    let (_, empty_text) = run_in(
        "ls\nc\n",
        PromptKind::Breakpoint,
        &empty,
        &Scene::default(),
        false,
    )
    .await;
    assert!(
        empty_text.contains("No entries in localStorage or sessionStorage."),
        "{empty_text}"
    );
}

#[tokio::test]
async fn js_print_and_html_commands_apply_syntax_highlighting_when_colored() {
    let page = EvalPage {
        handler: |expr: &str| {
            if expr == "obj" {
                Ok(serde_json::json!({ "ok": true, "n": 42, "msg": "hi\x1b[2J" }))
            } else {
                Ok(serde_json::json!("<div id=\"app\">ok\x1b[31m</div>"))
            }
        },
    };

    let (_, colored) = run_in(
        "js obj\np obj\nhtml #app\nc\n",
        PromptKind::Breakpoint,
        &page,
        &Scene::default(),
        true,
    )
    .await;
    assert!(
        colored.contains("\x1b[35m\"ok\"\x1b[0m"),
        "JSON key magenta (JS-object-derived): {colored:?}"
    );
    assert!(
        colored.contains("\x1b[33;1mtrue\x1b[0m"),
        "JSON bool bold yellow: {colored:?}"
    );
    assert!(
        colored.contains("\x1b[36m42\x1b[0m"),
        "JSON number cyan: {colored:?}"
    );
    assert!(
        colored.contains("\x1b[33mdiv\x1b[0m"),
        "HTML tag un-bolded yellow: {colored:?}"
    );
    assert!(
        colored.contains("\x1b[36mid\x1b[0m"),
        "HTML attr name cyan: {colored:?}"
    );
    assert!(
        colored.contains("\x1b[32m\"app\"\x1b[0m"),
        "HTML attr value green: {colored:?}"
    );
    assert!(
        !colored.contains("\x1b[2J"),
        "hostile JSON escape stripped: {colored:?}"
    );
    assert!(
        !colored.contains("ok\x1b[31m"),
        "hostile HTML escape stripped: {colored:?}"
    );

    let (_, plain) = run_in(
        "html #app\nc\n",
        PromptKind::Breakpoint,
        &page,
        &Scene::default(),
        false,
    )
    .await;
    assert!(
        !plain.contains('\x1b'),
        "plain output has no escapes: {plain:?}"
    );
    assert!(plain.contains("<div id=\"app\">ok"), "{plain}");
}

#[test]
fn failure_lines_renders_every_remediation_badge_and_hint() {
    let cases = [
        (
            SeleniumBaseError::wait_timeout("visible #save", None),
            "[RETRY]",
            "\x1b[33;1m[RETRY]\x1b[0m",
        ),
        (
            SeleniumBaseError::session_not_started(),
            "[RESTART SESSION]",
            "\x1b[31;1m[RESTART SESSION]\x1b[0m",
        ),
        (
            SeleniumBaseError::captcha("Turnstile", 1, "still present"),
            "[SOLVE CHALLENGE]",
            "\x1b[35;1m[SOLVE CHALLENGE]\x1b[0m",
        ),
        (
            SeleniumBaseError::invalid_selector("["),
            "[FIX INPUT]",
            "\x1b[36;1m[FIX INPUT]\x1b[0m",
        ),
        (
            SeleniumBaseError::assertion_failed("mismatch"),
            "[TERMINAL]",
            "\x1b[31;1m[TERMINAL]\x1b[0m",
        ),
    ];

    for (error, plain_badge, colored_badge) in cases {
        let failure = Failure::from_error(&error);
        let plain = failure_lines(&failure, ColorMode::Plain);
        assert!(
            plain.contains(&format!("  next:  {plain_badge}\n")),
            "{plain}"
        );
        assert!(plain.contains("  hint:  "), "{plain}");
        assert!(!plain.contains('\x1b'), "{plain:?}");

        let colored = failure_lines(&failure, ColorMode::Colored);
        assert!(colored.contains(colored_badge), "{colored:?}");
        assert!(colored.contains("\x1b[33;1mhint:\x1b[0m"), "{colored:?}");
    }
}

#[cfg(feature = "tui")]
#[test]
fn tui_command_and_scene_lines_parse_cleanly() {
    assert_eq!(parse("tui"), Command::Tui);
    let parsed = parse_scene_lines(
        "   1     async fn login(sb: Sb) -> Result<()> {\n   9  sb.open(url).await?;\n  10 -> sb.click(\"#go\").await?;\n  11 >> sb.assert_text(\"ok\", \"#msg\").await?;",
    );
    assert_eq!(parsed.len(), 4);
    assert!(
        !parsed[0].2,
        "return arrow in fn signature is not an active marker"
    );
    assert!(!parsed[1].2);
    assert!(parsed[2].2);
    assert_eq!(parsed[2].0, 10);
    assert!(parsed[3].2, "post-mortem >> marker is active");
    assert_eq!(parsed[3].0, 11);
}
