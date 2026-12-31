use super::*;
use crate::common::tui_kit::{render, render_cursor};

fn app() -> RecorderApp {
    let mut app = RecorderApp::new(RecorderForm::default(), PathBuf::from("."));
    app.resize(80, 24);
    app
}

fn press(app: &mut RecorderApp, input: Input) -> Vec<Effect> {
    app.update(Msg::Key(input))
}

fn type_text(app: &mut RecorderApp, text: &str) {
    for c in text.chars() {
        press(app, Input::Char(c));
    }
}

/// The form with a URL, as the person would have typed it.
fn form_with(url: &str) -> RecorderForm {
    RecorderForm {
        url: typed(url),
        ..RecorderForm::default()
    }
}

fn job(effect: Effect) -> Job {
    match effect {
        Effect::Record { job, .. } | Effect::Run { job } | Effect::Replay { job } => job,
    }
}

fn args(effect: Effect) -> Vec<String> {
    job(effect).args
}

fn status(app: &RecorderApp) -> (Level, &str) {
    let status = app.status.as_ref().expect("a status message");
    (status.level, status.text.as_str())
}

/// An empty project folder.
fn project() -> tempfile::TempDir {
    tempfile::tempdir().expect("a temp dir")
}

fn write(dir: &Path, path: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
    std::fs::write(path, "// test\n").expect("a file");
}

// ------------------------------------------------------------------
// The command lines
// ------------------------------------------------------------------

#[test]
fn the_form_starts_as_pythons_app_does() {
    let form = RecorderForm::default();

    assert_eq!(form.file.to_text(), "new_recording.rs");
    assert_eq!(form.url.to_text(), "");
    assert!(form.overwrite, "Python ticks Overwrite to begin with");
    assert_eq!(form.browser, BrowserChoice::Chrome);
    assert_eq!((form.uc, form.esc_end, form.demo), (false, false, false));
    assert_eq!(form.format, OutputFormat::Test);
}

#[test]
fn record_is_sbrs_mkrec_with_the_file_the_page_and_the_browser() {
    let dir = project();

    let effect = form_with("seleniumbase.io/demo_page")
        .record(dir.path())
        .expect("a good form");

    assert_eq!(
        args(effect),
        [
            "mkrec",
            "new_recording.rs",
            "--url=https://seleniumbase.io/demo_page",
            "--headed",
            "--browser=chrome",
            "--overwrite",
        ]
    );
}

#[test]
fn each_option_adds_its_own_flag() {
    let dir = project();
    let record = |change: &dyn Fn(&mut RecorderForm)| {
        let mut form = form_with("example.com");
        form.overwrite = false;
        change(&mut form);
        args(form.record(dir.path()).expect("a good form"))
    };
    let extra = |all: Vec<String>| all[5..].to_vec();

    assert!(extra(record(&|_| {})).is_empty(), "nothing else by default");
    assert_eq!(extra(record(&|f| f.overwrite = true)), ["--overwrite"]);
    assert_eq!(extra(record(&|f| f.uc = true)), ["--uc"]);
    assert_eq!(extra(record(&|f| f.esc_end = true)), ["--ee"]);
    assert_eq!(
        extra(record(&|f| f.format = OutputFormat::Script)),
        ["--rec-script"]
    );
    assert_eq!(
        extra(record(&|f| f.format = OutputFormat::Cdp)),
        ["--rec-sb-cdp"]
    );
    assert_eq!(
        extra(record(&|f| f.format = OutputFormat::Gherkin)),
        ["--gherkin"]
    );
    assert_eq!(
        extra(record(&|f| {
            f.uc = true;
            f.esc_end = true;
            f.overwrite = true;
            f.format = OutputFormat::Gherkin;
        })),
        ["--uc", "--ee", "--overwrite", "--gherkin"]
    );
    for browser in BrowserChoice::ALL {
        let all = record(&|f| f.browser = browser);
        assert_eq!(all[4], format!("--browser={}", browser.name()));
    }
}

#[test]
fn the_url_is_one_argument_and_shows_quoted_in_the_command_line() {
    let dir = project();
    let url = "https://example.com/a b?x=1&y='2'";

    let effect = form_with(url).record(dir.path()).expect("a good form");
    let job = job(effect);

    assert_eq!(job.args[2], format!("--url={url}"), "one word, as it is");
    assert!(
        job.line()
            .contains(r"'--url=https://example.com/a b?x=1&y='\''2'\'''"),
        "{}",
        job.line()
    );
    assert_eq!(quote("plain-word_1.rs"), "plain-word_1.rs");
    assert_eq!(quote(""), "''");
    assert_eq!(quote("a b"), "'a b'");
    assert_eq!(quote("it's"), r"'it'\''s'");
}

#[test]
fn a_page_that_is_not_one_is_refused_with_pythons_words() {
    let dir = project();

    for url in ["", "   ", "/tmp/page.html", "ftp://example.com"] {
        assert_eq!(
            form_with(url)
                .record(dir.path())
                .expect_err("record should fail"),
            INVALID_URL,
            "{url:?}"
        );
    }
    assert!(form_with("about:blank").record(dir.path()).is_ok());
}

#[test]
fn a_file_name_mkrec_would_refuse_is_refused_first() {
    let dir = project();
    for (name, message) in [
        ("new_test.py", "File name must end with \".rs\"!"),
        ("../x.rs", "File must be created in the current directory!"),
        ("-x.rs", "File name cannot start with \"-\"!"),
    ] {
        let mut form = form_with("example.com");
        form.file = typed(name);

        assert_eq!(
            form.record(dir.path()).expect_err("record should fail"),
            format!("Invalid filename: {message}"),
            "{name}"
        );
    }
    let mut form = form_with("example.com");
    form.file = typed("  tests/login.rs  ");
    assert_eq!(
        args(form.record(dir.path()).expect("record entry"))[1],
        "tests/login.rs"
    );
}

#[test]
fn an_existing_file_needs_overwrite() {
    let dir = project();
    write(dir.path(), "new_recording.rs");
    let mut form = form_with("example.com");

    assert!(form.record(dir.path()).is_ok(), "overwrite is ticked");
    form.overwrite = false;
    let message = form.record(dir.path()).expect_err("record should fail");
    assert!(message.contains("already exists"), "{message}");
    assert!(message.contains("Overwrite"), "{message}");
}

#[test]
fn edge_has_no_stealth_mode() {
    let dir = project();
    let mut form = form_with("example.com");
    form.browser = BrowserChoice::Edge;
    form.uc = true;

    assert_eq!(
        form.record(dir.path()).expect_err("record should fail"),
        EDGE_WITH_UC
    );
    form.uc = false;
    assert!(form.record(dir.path()).is_ok());

    let started = Start {
        browser: Some("edge".to_owned()),
        uc: true,
        ..Start::default()
    };
    assert!(!started.form().uc, "as in Python, Edge switches it off");
}

#[test]
fn run_starts_the_test_cargo_knows_by_its_file() {
    let dir = project();
    write(dir.path(), "tests/login.rs");
    write(dir.path(), "examples/tour.rs");
    write(dir.path(), "tests/deep/more.rs");
    write(dir.path(), "new_recording.rs");
    let run = |file: &str, change: &dyn Fn(&mut RecorderForm)| {
        let mut form = RecorderForm {
            file: typed(file),
            ..RecorderForm::default()
        };
        change(&mut form);
        form.run(dir.path())
    };

    let test = job(run("tests/login.rs", &|_| {}).expect("run operation"));
    assert_eq!(test.args, ["test", "--test", "login"]);
    assert_eq!(test.program, Program::Cargo);
    assert_eq!(test.env, [("SB_BROWSER", "chrome")]);
    assert_eq!(test.line(), "SB_BROWSER=chrome cargo test --test login");

    let example = job(run("examples/tour.rs", &|_| {}).expect("run operation"));
    assert_eq!(example.args, ["run", "--example", "tour"]);

    let all = job(run("./tests/login.rs", &|f| {
        f.uc = true;
        f.demo = true;
        f.browser = BrowserChoice::Brave;
    })
    .expect("run operation"));
    assert_eq!(
        all.env,
        [
            ("SB_BROWSER", "brave"),
            ("SB_MODE", "uc"),
            ("SB_DEMO", "true")
        ]
    );

    for file in ["tests/deep/more.rs", "new_recording.rs"] {
        let message = run(file, &|_| {}).expect_err("run should fail");
        assert!(message.contains("tests/ or in examples/"), "{message}");
    }
    let message = run("tests/missing.rs", &|_| {}).expect_err("run should fail");
    assert!(message.contains("does not exist yet"), "{message}");
}

#[test]
fn replay_starts_the_recording_named_after_the_file() {
    let dir = project();
    let mut form = RecorderForm {
        file: typed("tests/login.rs"),
        ..RecorderForm::default()
    };

    let message = form.replay(dir.path()).expect_err("replay should fail");
    assert!(message.contains("recordings/login_rec.json"), "{message}");
    assert!(message.contains("record first"), "{message}");

    write(dir.path(), "recordings/login_rec.json");
    let plain = form.replay(dir.path()).expect("replay entry");
    assert_eq!(
        job(plain.clone()).line(),
        "sbrs replay recordings/login_rec.json --headed --browser=chrome"
    );
    assert_eq!(job(plain).program, Program::ThisProgram);

    form.uc = true;
    form.demo = true;
    assert_eq!(
        args(form.replay(dir.path()).expect("replay entry")),
        [
            "replay",
            "recordings/login_rec.json",
            "--headed",
            "--browser=chrome",
            "--uc",
            "--demo"
        ]
    );
}

#[test]
fn the_command_line_options_fill_in_the_form() {
    let form = Start {
        url: Some("seleniumbase.io".to_owned()),
        browser: Some("brave".to_owned()),
        uc: true,
        esc_end: true,
        behave: true,
        ..Start::default()
    }
    .form();

    assert_eq!(form.url.to_text(), "seleniumbase.io");
    assert_eq!(form.browser, BrowserChoice::Brave);
    assert!(form.uc && form.esc_end);
    assert_eq!(form.format, OutputFormat::Gherkin);
    assert_eq!(form.url.col(), 15, "the cursor is after the text");

    let python_order = |behave, sb_mgr, sb_cdp| {
        Start {
            behave,
            sb_mgr,
            sb_cdp,
            ..Start::default()
        }
        .form()
        .format
    };
    assert_eq!(python_order(true, false, false), OutputFormat::Gherkin);
    assert_eq!(python_order(true, true, true), OutputFormat::Script);
    assert_eq!(python_order(true, false, true), OutputFormat::Cdp);
    assert_eq!(python_order(false, false, false), OutputFormat::Test);
    assert_eq!(Start::default().form(), RecorderForm::default());
    let unknown = Start {
        browser: Some("firefox".to_owned()),
        ..Start::default()
    };
    assert_eq!(unknown.form().browser, BrowserChoice::Chrome);
}

// ------------------------------------------------------------------
// The keys
// ------------------------------------------------------------------

#[test]
fn typing_goes_into_the_box_with_the_focus() {
    let mut app = app();

    for _ in 0..3 {
        press(&mut app, Input::Backspace);
    }
    type_text(&mut app, "q.rs");
    assert_eq!(app.form.file.to_text(), "new_recordingq.rs");
}

#[test]
fn tab_and_the_arrows_go_round_the_rows() {
    let mut app = app();
    assert_eq!(app.focus, Field::File);

    press(&mut app, Input::Tab);
    assert_eq!(app.focus, Field::Url);
    press(&mut app, Input::Down);
    assert_eq!(app.focus, Field::Overwrite);
    press(&mut app, Input::Up);
    press(&mut app, Input::Up);
    press(&mut app, Input::Up);
    assert_eq!(app.focus, Field::Buttons, "up from the first row wraps");
    press(&mut app, Input::Tab);
    assert_eq!(app.focus, Field::File, "and so does Tab from the last");
}

#[test]
fn letters_are_text_in_a_box_so_q_does_not_quit() {
    let mut app = app();

    type_text(&mut app, "qQ");

    assert!(!app.finished());
    assert!(app.form.file.to_text().ends_with("qQ"));
}

#[test]
fn escape_and_ctrl_c_quit_from_every_row() {
    for quit in [Input::Esc, Input::Ctrl('c')] {
        for field in Field::ALL {
            let mut app = app();
            app.focus = field;

            assert!(press(&mut app, quit).is_empty());

            assert!(app.finished(), "{quit:?} on {field:?}");
        }
    }
}

#[test]
fn space_ticks_boxes_and_the_arrows_choose_from_a_menu() {
    let mut app = app();

    app.focus = Field::Overwrite;
    press(&mut app, Input::Char(' '));
    assert!(!app.form.overwrite);
    press(&mut app, Input::Enter);
    assert!(app.form.overwrite);

    app.focus = Field::Uc;
    press(&mut app, Input::Char(' '));
    app.focus = Field::EscEnd;
    press(&mut app, Input::Char(' '));
    app.focus = Field::Demo;
    press(&mut app, Input::Char(' '));
    assert!(app.form.uc && app.form.esc_end && app.form.demo);

    app.focus = Field::Browser;
    press(&mut app, Input::Right);
    assert_eq!(app.form.browser, BrowserChoice::Chromium);
    press(&mut app, Input::Left);
    press(&mut app, Input::Left);
    assert_eq!(
        app.form.browser,
        BrowserChoice::Comet,
        "the menu goes round"
    );
    press(&mut app, Input::Char(' '));
    assert_eq!(app.form.browser, BrowserChoice::Chrome);

    app.focus = Field::Format;
    press(&mut app, Input::Right);
    assert_eq!(app.form.format, OutputFormat::Script);
    press(&mut app, Input::Left);
    press(&mut app, Input::Left);
    assert_eq!(app.form.format, OutputFormat::Gherkin);
}

#[test]
fn enter_in_the_file_box_moves_on_and_in_the_url_box_records() {
    let mut app = app();

    assert!(press(&mut app, Input::Enter).is_empty());
    assert_eq!(app.focus, Field::Url);

    let none = press(&mut app, Input::Enter);
    assert!(none.is_empty(), "no URL yet");
    assert_eq!(status(&app), (Level::Error, INVALID_URL));

    type_text(&mut app, "example.com");
    let effects = press(&mut app, Input::Enter);
    assert_eq!(effects.len(), 1);
    assert!(matches!(effects[0], Effect::Record { .. }));
}

#[test]
fn the_control_keys_start_the_actions_from_any_row() {
    let dir = project();
    write(dir.path(), "tests/login.rs");
    write(dir.path(), "recordings/login_rec.json");
    let mut form = form_with("example.com");
    form.file = typed("tests/login.rs");
    let mut app = RecorderApp::new(form, dir.path().to_path_buf());
    app.focus = Field::Demo;

    let record = press(&mut app, Input::Ctrl('r'));
    assert!(matches!(record[..], [Effect::Record { .. }]));
    assert_eq!(status(&app).0, Level::Info);
    assert!(
        status(&app)
            .1
            .starts_with("Recording with: sbrs mkrec tests/login.rs")
    );
    let run = press(&mut app, Input::Ctrl('t'));
    assert!(matches!(run[..], [Effect::Run { .. }]));
    assert_eq!(
        status(&app).1,
        "Running: SB_BROWSER=chrome cargo test --test login"
    );
    let replay = press(&mut app, Input::Ctrl('p'));
    assert!(matches!(replay[..], [Effect::Replay { .. }]));
    assert!(
        status(&app)
            .1
            .starts_with("Replaying with: sbrs replay recordings/login_rec.json")
    );
}

#[test]
fn a_wrong_form_starts_nothing_and_says_why() {
    let mut app = app();

    let effects = press(&mut app, Input::Ctrl('r'));

    assert!(effects.is_empty());
    assert_eq!(status(&app), (Level::Error, INVALID_URL));
    assert!(press(&mut app, Input::Ctrl('t')).is_empty());
    assert!(
        status(&app).1.contains("does not exist yet"),
        "{:?}",
        status(&app)
    );
}

#[test]
fn the_buttons_are_chosen_with_the_arrows_and_pressed_with_enter() {
    let dir = project();
    write(dir.path(), "tests/login.rs");
    let mut form = form_with("example.com");
    form.file = typed("tests/login.rs");
    let mut app = RecorderApp::new(form, dir.path().to_path_buf());
    app.focus = Field::Buttons;

    press(&mut app, Input::Right);
    let effects = press(&mut app, Input::Enter);
    assert!(
        matches!(effects[..], [Effect::Run { .. }]),
        "Run is next to Record"
    );
    press(&mut app, Input::Left);
    press(&mut app, Input::Left);
    let effects = press(&mut app, Input::Char(' '));
    assert!(matches!(effects[..], [Effect::Replay { .. }]) || effects.is_empty());
    assert_eq!(app.button, Action::Replay, "the choice goes round");
}

// ------------------------------------------------------------------
// What the actions report
// ------------------------------------------------------------------

fn finished(action: Action, ok: bool, lines: &[&str]) -> Msg {
    Msg::Finished(Finished {
        action,
        ok,
        summary: format!("{} done", action.label()),
        lines: lines.iter().map(|line| (*line).to_owned()).collect(),
    })
}

#[test]
fn a_finished_action_replaces_the_output_and_sets_the_status() {
    let mut app = app();

    app.update(finished(Action::Run, false, &["one", "two"]));

    assert_eq!(app.output.title, "Output: Run");
    assert_eq!(app.output.lines, ["one", "two"]);
    assert_eq!(status(&app), (Level::Error, "Run done"));
    app.update(finished(Action::Replay, true, &[]));
    assert_eq!(status(&app), (Level::Info, "Replay done"));
}

#[test]
fn the_output_shows_its_end_and_pages_back_and_forward() {
    let mut app = app();
    let lines: Vec<String> = (1..=20).map(|n| format!("line {n}")).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    app.update(finished(Action::Run, true, &refs));
    let rows = app.output_rows();
    assert_eq!(rows, 6, "an 80x24 screen leaves six rows");

    assert_eq!(
        app.output
            .visible(rows)
            .last()
            .expect("slice should be non-empty"),
        "line 20"
    );
    assert_eq!(app.output.visible(rows).len(), 6);
    press(&mut app, Input::PageUp);
    assert_eq!(
        app.output
            .visible(rows)
            .last()
            .expect("slice should be non-empty"),
        "line 15"
    );
    press(&mut app, Input::PageUp);
    press(&mut app, Input::PageUp);
    press(&mut app, Input::PageUp);
    assert_eq!(
        app.output
            .visible(rows)
            .first()
            .expect("slice should be non-empty"),
        "line 1",
        "stops at the start"
    );
    press(&mut app, Input::PageDown);
    assert_eq!(
        app.output
            .visible(rows)
            .first()
            .expect("slice should be non-empty"),
        "line 6"
    );
    for _ in 0..5 {
        press(&mut app, Input::PageDown);
    }
    assert_eq!(app.output.back, 0);
    assert_eq!(
        Output::help().visible(100).len(),
        HELP.len(),
        "short output is all shown"
    );
}

#[test]
fn captured_output_is_plain_text() {
    assert_eq!(strip_ansi("\u{1b}[1;32mok\u{1b}[0m done\u{7}"), "ok done");
    assert_eq!(strip_ansi("a\tb"), "a    b");
    assert_eq!(
        plain_lines(b"one\r\ntwo \r50%\r100%\nlast"),
        ["one", "100%", "last"],
        "a redrawn line keeps its last drawing"
    );
    assert_eq!(plain_lines(b"caf\xc3\xa9 \xff"), ["caf\u{e9} \u{fffd}"]);
}

#[test]
fn the_status_names_the_result_line_or_how_the_process_ended() {
    let lines: Vec<String> = ["running 1 test", "test result: ok. 1 passed; 0 failed", ""]
        .map(String::from)
        .to_vec();

    assert_eq!(
        summarize(
            Action::Run,
            CommandOutcome::Passed,
            "exit status: 0",
            &lines
        ),
        "Run passed: test result: ok. 1 passed; 0 failed"
    );
    assert_eq!(
        summarize(
            Action::Run,
            CommandOutcome::Failed,
            "exit status: 101",
            &["error[E0432]".to_owned()]
        ),
        "Run failed: exit status: 101"
    );
    assert_eq!(
        summarize(
            Action::Replay,
            CommandOutcome::Failed,
            "exit status: 1",
            &[
                "FAIL  click".to_owned(),
                "Replayed 2 step(s): 1 passed, 1 failed, 0 skipped".to_owned()
            ]
        ),
        "Replay failed: Replayed 2 step(s): 1 passed, 1 failed, 0 skipped"
    );
}

#[test]
fn the_report_lists_the_files_that_exist_and_shows_the_test() {
    let dir = project();
    assert_eq!(
        recording_report(
            dir.path(),
            "tests/login.rs",
            "login",
            BehaveFeature::Excluded
        ),
        ["Nothing was recorded."]
    );
    write(dir.path(), "tests/login.rs");
    write(dir.path(), "recordings/login_rec.rs");
    write(dir.path(), "recordings/login_rec.json");
    write(dir.path(), "recordings/features/login_rec.feature");

    let plain = recording_report(
        dir.path(),
        "tests/login.rs",
        "login",
        BehaveFeature::Excluded,
    );
    assert_eq!(
        plain,
        [
            "Files:",
            "  tests/login.rs",
            "  recordings/login_rec.rs",
            "  recordings/login_rec.json",
            "",
            "tests/login.rs:",
            "   1  // test",
        ]
    );
    let behave = recording_report(
        dir.path(),
        "tests/login.rs",
        "login",
        BehaveFeature::Included,
    );
    assert!(behave.contains(&"  recordings/features/login_rec.feature".to_owned()));
}

// ------------------------------------------------------------------
// The screen
// ------------------------------------------------------------------

#[test]
fn the_screen_shows_every_row_of_the_form_and_the_help() {
    let screen = render(&app(), 80, 24);

    for text in [
        "SeleniumBase Recorder",
        "> File name:      new_recording.rs",
        "  Start URL:      e.g. seleniumbase.io/demo_page",
        "[x] Overwrite the file if it exists",
        "Browser:        < Google Chrome >",
        "[ ] Stealth Mode / UC + CDP Mode",
        "Output format:  < Test (rstest / BaseCase) >",
        "[ ] End with SHIFT+ESC in the browser (--ee)",
        "[ ] Demo Mode for Run and Replay",
        "[ Record ]  [ Run ]  [ Replay ]",
        "Record gives this terminal to `sbrs mkrec`. Use the browser, then type c",
        "Esc quit  Tab next",
        "^P replay  PgUp/PgDn",
    ] {
        assert!(screen.contains(text), "{text}\n{screen}");
    }
    assert_eq!(screen.lines().count(), 24);
}

#[test]
fn the_cursor_is_in_the_box_with_the_focus_and_hidden_elsewhere() {
    let mut app = app();

    // Inside the form's border (1), after the marker and the label.
    assert_eq!(
        render_cursor(&app, 80, 24),
        Some((u16::try_from(1 + 2 + 16 + 16).expect("convert value"), 4))
    );
    press(&mut app, Input::Tab);
    type_text(&mut app, "abc");
    assert_eq!(render_cursor(&app, 80, 24), Some((1 + 2 + 16 + 3, 5)));
    press(&mut app, Input::Tab);
    assert_eq!(render_cursor(&app, 80, 24), None);
}

#[test]
fn a_long_text_scrolls_so_the_cursor_stays_in_the_box() {
    assert_eq!(window("abcdef", 6, 4), ("def".to_owned(), 3));
    assert_eq!(window("abcdef", 2, 4), ("abcd".to_owned(), 2));
    assert_eq!(window("", 0, 0), (String::new(), 0));
}

#[test]
fn the_status_and_the_output_are_drawn() {
    let mut app = app();
    press(&mut app, Input::Ctrl('r'));
    app.update(finished(Action::Run, false, &["test x ... FAILED"]));

    let screen = render(&app, 80, 24);

    assert!(screen.contains("Run done"), "{screen}");
    assert!(screen.contains("Output: Run"), "{screen}");
    assert!(screen.contains("test x ... FAILED"), "{screen}");
    assert!(!screen.contains("Record gives this terminal"), "{screen}");
}

#[test]
fn the_form_rows_match_the_height_the_layout_gives_them() {
    assert_eq!(Field::ALL.len(), usize::from(FORM_ROWS));
    // The help fits an 80 column screen, inside the border of the output.
    for line in HELP {
        assert!(line.chars().count() <= 78, "too long: {line}");
    }
    // So does the hint row, whichever row has the focus.
    for field in Field::ALL {
        let mut app = app();
        app.focus = field;
        let screen = render(&app, 80, 24);
        let hints = screen.lines().last().expect("a last row");
        assert!(
            hints.starts_with("Esc quit  Tab next"),
            "{field:?}: {hints}"
        );
        assert!(hints.contains("^R record"), "{field:?}: {hints}");
        assert!(hints.contains("^P replay"), "{field:?}: {hints}");
    }
    // A tiny screen must not panic.
    let _ = render(&app(), 20, 8);
    let _ = render(&app(), 1, 1);
}
