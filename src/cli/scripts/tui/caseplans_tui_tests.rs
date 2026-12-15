use super::*;
use crate::common::tui_kit::{render, render_cursor};

fn tests(list: &[(&str, bool)]) -> Vec<(String, bool)> {
    list.iter()
        .map(|(id, plan)| ((*id).to_owned(), *plan))
        .collect()
}

fn app(list: &[(&str, bool)]) -> CasePlans {
    CasePlans::new(tests(list), "tests")
}

fn sample() -> CasePlans {
    app(&[
        ("tests/about.rs::page", true),
        ("tests/login.rs::valid", false),
        ("tests/login.rs::invalid", false),
        ("examples/demo.rs", true),
    ])
}

#[test]
fn a_filter_given_at_the_start_narrows_the_list_without_opening_the_filter_box() {
    let app = sample().with_filter("LOGIN");

    let ids: Vec<&str> = app
        .visible()
        .into_iter()
        .map(|at| app.entries[at].id.as_str())
        .collect();
    assert_eq!(ids, ["tests/login.rs::valid", "tests/login.rs::invalid"]);
    assert!(!app.filtering, "the box is closed, as after Enter");
    assert_eq!(app.cursor, 0);
}

#[test]
fn a_filter_that_matches_nothing_leaves_an_empty_list_and_a_cursor_in_range() {
    let app = sample().with_filter("zzz");

    assert!(app.visible().is_empty());
    assert_eq!(app.cursor, 0);
    assert_eq!(app.entries.len(), 4, "the tests are all still known");
}

fn press(app: &mut CasePlans, input: Input) -> Vec<Effect> {
    app.update(Msg::Key(input))
}

fn type_text(app: &mut CasePlans, text: &str) {
    for ch in text.chars() {
        press(app, Input::Char(ch));
    }
}

fn status(app: &CasePlans) -> (Level, &str) {
    let status = app.status.as_ref().expect("a status message");
    (status.level, status.text.as_str())
}

fn marked(app: &CasePlans) -> Vec<&str> {
    app.entries
        .iter()
        .filter(|e| e.marked)
        .map(|e| e.id.as_str())
        .collect()
}

fn open_editor(app: &mut CasePlans, id: &str, text: &str) {
    app.update(Msg::Opened {
        id: id.to_owned(),
        text: text.to_owned(),
    });
}

fn editor(app: &CasePlans) -> &Editor {
    match &app.screen {
        Screen::Editor(editor) => editor,
        Screen::List => panic!("the list is showing, not the editor"),
    }
}

#[test]
fn the_cursor_wraps_round_the_list_in_both_directions() {
    let mut app = sample();

    press(&mut app, Input::Up);
    assert_eq!(app.cursor, 3, "up from the top goes to the bottom");
    press(&mut app, Input::Down);
    assert_eq!(app.cursor, 0);
    press(&mut app, Input::Char('j'));
    press(&mut app, Input::Char('j'));
    press(&mut app, Input::Char('k'));
    assert_eq!(app.cursor, 1);
}

#[test]
fn page_keys_jump_a_page_and_stop_at_the_ends() {
    let tests: Vec<(String, bool)> = (0..30).map(|n| (format!("t{n:02}"), false)).collect();
    let mut app = CasePlans::new(tests, "tests");
    app.resize(80, 14);

    press(&mut app, Input::PageDown);
    assert_eq!(app.cursor, 5, "a page is the six visible rows less one");
    for _ in 0..10 {
        press(&mut app, Input::PageDown);
    }
    assert_eq!(app.cursor, 29);
    press(&mut app, Input::Home);
    assert_eq!(app.cursor, 0);
    press(&mut app, Input::End);
    assert_eq!(app.cursor, 29);
    assert_eq!(app.top, 24, "the window shows the last six rows");
}

#[test]
fn space_marks_and_unmarks_the_row_under_the_cursor() {
    let mut app = sample();

    press(&mut app, Input::Down);
    press(&mut app, Input::Char(' '));
    assert_eq!(marked(&app), ["tests/login.rs::valid"]);
    press(&mut app, Input::Char(' '));
    assert!(marked(&app).is_empty());
}

#[test]
fn a_marks_everything_shown_and_n_clears_the_marks() {
    let mut app = sample();

    press(&mut app, Input::Char('/'));
    type_text(&mut app, "login");
    press(&mut app, Input::Enter);
    press(&mut app, Input::Char('a'));
    assert_eq!(
        marked(&app),
        ["tests/login.rs::valid", "tests/login.rs::invalid"],
        "only what the filter shows"
    );

    press(&mut app, Input::Char('n'));
    assert!(marked(&app).is_empty());
}

#[test]
fn the_filter_narrows_the_list_and_keeps_the_cursor_in_range() {
    let mut app = sample();
    app.cursor = 3;

    press(&mut app, Input::Char('/'));
    assert!(app.filtering);
    type_text(&mut app, "LOGIN");
    assert_eq!(app.visible(), [1, 2], "the match ignores case");
    assert_eq!(app.cursor, 1, "the cursor cannot point past the shown rows");

    press(&mut app, Input::Backspace);
    assert_eq!(app.filter, "LOGI");
    press(&mut app, Input::Enter);
    assert!(!app.filtering);
    assert_eq!(app.filter, "LOGI", "Enter keeps the filter");

    press(&mut app, Input::Char('/'));
    press(&mut app, Input::Esc);
    assert!(!app.filtering);
    assert!(app.filter.is_empty(), "Esc clears it");
    assert_eq!(app.visible().len(), 4);
}

#[test]
fn keys_typed_in_the_filter_are_text_not_commands() {
    let mut app = sample();

    press(&mut app, Input::Char('/'));
    type_text(&mut app, "qcs ");

    assert_eq!(app.filter, "qcs ");
    assert!(!app.finished());
}

#[test]
fn q_and_ctrl_c_quit_from_the_list_and_ctrl_c_quits_from_the_filter() {
    let mut app = sample();
    press(&mut app, Input::Char('q'));
    assert!(app.finished());

    let mut app = sample();
    press(&mut app, Input::Ctrl('c'));
    assert!(app.finished());

    let mut app = sample();
    press(&mut app, Input::Char('/'));
    press(&mut app, Input::Ctrl('c'));
    assert!(app.finished());
    assert!(app.filter.is_empty(), "no c typed into the filter");
}

#[test]
fn c_creates_plans_for_the_marked_tests_that_have_none() {
    let mut app = sample();
    for _ in 0..4 {
        press(&mut app, Input::Char(' '));
        press(&mut app, Input::Down);
    }

    let effects = press(&mut app, Input::Char('c'));

    assert_eq!(
        effects,
        [Effect::Create(vec![
            "tests/login.rs::valid".to_owned(),
            "tests/login.rs::invalid".to_owned()
        ])],
        "the two that already have a plan are left out"
    );
}

#[test]
fn with_nothing_marked_c_creates_the_plan_of_the_row_under_the_cursor() {
    let mut app = sample();
    press(&mut app, Input::Down);

    let effects = press(&mut app, Input::Char('c'));

    assert_eq!(
        effects,
        [Effect::Create(vec!["tests/login.rs::valid".to_owned()])]
    );
}

#[test]
fn c_on_tests_that_all_have_plans_says_so_and_creates_nothing() {
    let mut app = sample();
    press(&mut app, Input::Char(' '));

    let effects = press(&mut app, Input::Char('c'));

    assert!(effects.is_empty());
    let (level, text) = status(&app);
    assert_eq!(level, Level::Warning);
    assert!(text.contains("already have Case Plans"), "{text}");
}

#[test]
fn created_plans_show_as_having_one_and_are_counted() {
    let mut app = sample();

    app.update(Msg::Created {
        ids: vec!["tests/login.rs::valid".to_owned()],
        kept: 0,
    });

    assert!(app.entries[1].plan);
    assert!(!app.entries[2].plan);
    assert_eq!(
        status(&app),
        (Level::Info, "1 new boilerplate Case Plan was generated")
    );

    app.update(Msg::Created {
        ids: vec!["a".to_owned(), "b".to_owned()],
        kept: 1,
    });
    assert_eq!(
        status(&app),
        (Level::Info, "2 new boilerplate Case Plans were generated")
    );
}

#[test]
fn enter_opens_the_plan_of_the_row_and_a_missing_plan_says_how_to_make_one() {
    let mut app = sample();
    assert_eq!(
        press(&mut app, Input::Enter),
        [Effect::Open("tests/about.rs::page".to_owned())]
    );

    press(&mut app, Input::Down);
    let effects = press(&mut app, Input::Enter);

    assert!(effects.is_empty());
    let (level, text) = status(&app);
    assert_eq!(level, Level::Warning);
    assert!(
        text.contains("no Case Plan yet") && text.contains("press c"),
        "{text}"
    );
}

#[test]
fn an_opened_plan_is_shown_in_the_editor_with_the_cursor_at_its_start() {
    let mut app = sample();

    open_editor(
        &mut app,
        "tests/about.rs::page",
        "title\r\n---\r\n| a |\r\n",
    );

    let editor = editor(&app);
    assert_eq!(editor.id, "tests/about.rs::page");
    assert_eq!(
        editor.text.to_text(),
        "title\n---\n| a |\n",
        "line ends are LF"
    );
    assert_eq!((editor.text.row(), editor.text.col()), (0, 0));
    assert!(!editor.dirty);
}

#[test]
fn typing_edits_the_text_and_marks_it_modified() {
    let mut app = sample();
    open_editor(&mut app, "tests/about.rs::page", "ab\ncd\n");

    press(&mut app, Input::Char('X'));
    press(&mut app, Input::Enter);
    press(&mut app, Input::Down);
    press(&mut app, Input::End);
    press(&mut app, Input::Char('!'));

    let editor = editor(&app);
    assert_eq!(editor.text.to_text(), "X\nab\ncd!\n");
    assert!(editor.dirty);
}

#[test]
fn moving_in_the_editor_does_not_make_it_modified() {
    let mut app = sample();
    open_editor(&mut app, "tests/about.rs::page", "ab\ncd\n");

    for input in [
        Input::Down,
        Input::Right,
        Input::Home,
        Input::End,
        Input::Up,
    ] {
        press(&mut app, input);
    }

    assert!(!editor(&app).dirty);
}

#[test]
fn ctrl_s_saves_the_text_with_a_closing_newline() {
    let mut app = sample();
    open_editor(&mut app, "tests/about.rs::page", "ab");
    press(&mut app, Input::Char('X'));

    let effects = press(&mut app, Input::Ctrl('s'));

    assert_eq!(
        effects,
        [Effect::Save {
            id: "tests/about.rs::page".to_owned(),
            text: "Xab\n".to_owned()
        }]
    );
}

#[test]
fn a_saved_plan_is_no_longer_modified_and_the_row_has_a_plan() {
    let mut app = sample();
    open_editor(&mut app, "tests/login.rs::valid", "ab\n");
    press(&mut app, Input::Char('X'));
    press(&mut app, Input::Ctrl('s'));

    app.update(Msg::Saved {
        id: "tests/login.rs::valid".to_owned(),
        path: "tests/case_plans/login.valid.md".to_owned(),
    });

    assert!(!editor(&app).dirty);
    assert!(app.entries[1].plan);
    assert_eq!(
        status(&app),
        (Level::Info, "Saved tests/case_plans/login.valid.md")
    );
}

#[test]
fn a_failed_save_keeps_the_text_and_says_why() {
    let mut app = sample();
    open_editor(&mut app, "tests/about.rs::page", "ab\n");
    press(&mut app, Input::Char('X'));
    press(&mut app, Input::Ctrl('s'));

    app.update(Msg::Failed("permission denied".to_owned()));

    assert!(editor(&app).dirty);
    assert_eq!(status(&app), (Level::Error, "permission denied"));
}

#[test]
fn esc_goes_back_to_the_list_when_nothing_changed() {
    let mut app = sample();
    open_editor(&mut app, "tests/about.rs::page", "ab\n");

    press(&mut app, Input::Esc);

    assert_eq!(app.screen, Screen::List);
    assert!(!app.finished());
}

#[test]
fn esc_with_unsaved_changes_asks_and_s_saves_then_goes_back() {
    let mut app = sample();
    open_editor(&mut app, "tests/about.rs::page", "ab\n");
    press(&mut app, Input::Char('X'));

    let asked = press(&mut app, Input::Esc);
    assert!(asked.is_empty());
    assert_eq!(editor(&app).asking, Some(AfterSave::Close));

    let effects = press(&mut app, Input::Char('s'));
    assert_eq!(effects.len(), 1, "{effects:?}");
    assert!(matches!(effects[0], Effect::Save { .. }));
    assert!(
        matches!(app.screen, Screen::Editor(_)),
        "still open until saved"
    );

    app.update(Msg::Saved {
        id: "tests/about.rs::page".to_owned(),
        path: "p".to_owned(),
    });
    assert_eq!(app.screen, Screen::List);
}

#[test]
fn d_discards_the_changes_and_esc_keeps_editing() {
    let mut app = sample();
    open_editor(&mut app, "tests/about.rs::page", "ab\n");
    press(&mut app, Input::Char('X'));
    press(&mut app, Input::Esc);
    press(&mut app, Input::Esc);
    assert_eq!(
        editor(&app).asking,
        None,
        "Esc on the question keeps editing"
    );
    assert_eq!(editor(&app).text.to_text(), "Xab\n");

    press(&mut app, Input::Esc);
    press(&mut app, Input::Char('d'));

    assert_eq!(app.screen, Screen::List);
    assert!(!app.finished());
}

#[test]
fn ctrl_c_in_the_editor_quits_at_once_when_nothing_changed() {
    let mut app = sample();
    open_editor(&mut app, "tests/about.rs::page", "ab\n");

    press(&mut app, Input::Ctrl('c'));

    assert!(app.finished());
}

#[test]
fn ctrl_c_with_unsaved_changes_asks_before_quitting() {
    let mut app = sample();
    open_editor(&mut app, "tests/about.rs::page", "ab\n");
    press(&mut app, Input::Char('X'));

    press(&mut app, Input::Ctrl('c'));
    assert!(!app.finished());
    assert_eq!(editor(&app).asking, Some(AfterSave::Quit));

    press(&mut app, Input::Char('d'));
    assert!(app.finished());
}

#[test]
fn saving_before_quitting_quits_once_the_save_is_done() {
    let mut app = sample();
    open_editor(&mut app, "tests/about.rs::page", "ab\n");
    press(&mut app, Input::Char('X'));
    press(&mut app, Input::Ctrl('c'));

    let effects = press(&mut app, Input::Char('s'));
    assert_eq!(effects.len(), 1);
    assert!(!app.finished(), "not before the file is written");
    app.update(Msg::Saved {
        id: "tests/about.rs::page".to_owned(),
        path: "p".to_owned(),
    });

    assert!(app.finished());
}

#[test]
fn a_save_that_fails_while_quitting_keeps_the_editor_open() {
    let mut app = sample();
    open_editor(&mut app, "tests/about.rs::page", "ab\n");
    press(&mut app, Input::Char('X'));
    press(&mut app, Input::Ctrl('c'));
    press(&mut app, Input::Char('s'));

    app.update(Msg::Failed("disk full".to_owned()));

    assert!(!app.finished());
    assert!(matches!(app.screen, Screen::Editor(_)));
    assert_eq!(editor(&app).saving, None);
}

#[test]
fn s_asks_for_the_summary_when_some_test_has_a_plan() {
    let mut app = sample();

    assert_eq!(press(&mut app, Input::Char('s')), [Effect::Summarize]);
}

#[test]
fn s_with_no_plan_anywhere_warns_without_asking() {
    let mut app = app(&[("tests/a.rs::x", false)]);

    let effects = press(&mut app, Input::Char('s'));

    assert!(effects.is_empty());
    assert_eq!(
        status(&app),
        (
            Level::Warning,
            "No existing Case Plans found! Create some boilerplates first!"
        )
    );
}

#[test]
fn the_written_summary_is_reported_with_its_counts() {
    let mut app = sample();

    app.update(Msg::SummaryWritten {
        path: "case_summary.md".to_owned(),
        customized: 2,
        boilerplate: 1,
        unfinished: 0,
    });

    assert_eq!(
        status(&app),
        (
            Level::Info,
            "Summary written to case_summary.md: 2 customized, 1 boilerplate, 0 unfinished"
        )
    );
}

#[test]
fn r_lists_the_tests_again_and_keeps_the_marks() {
    let mut app = sample();
    press(&mut app, Input::Down);
    press(&mut app, Input::Char(' '));
    assert_eq!(press(&mut app, Input::Char('r')), [Effect::Rescan]);

    app.update(Msg::Scanned(tests(&[
        ("tests/login.rs::valid", true),
        ("tests/new.rs::fresh", false),
    ])));

    assert_eq!(app.entries.len(), 2);
    assert_eq!(marked(&app), ["tests/login.rs::valid"]);
    assert!(app.entries[0].plan, "the plan that appeared is shown");
    assert_eq!(app.cursor, 1.min(app.entries.len() - 1));
}

#[test]
fn a_failure_is_shown_as_an_error() {
    let mut app = sample();

    app.update(Msg::Failed("cannot read tests".to_owned()));

    assert_eq!(status(&app), (Level::Error, "cannot read tests"));
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("tests")).unwrap();
    std::fs::write(
        dir.path().join("tests/login.rs"),
        "#[test]\nfn valid() {}\n#[test]\nfn invalid() {}\n",
    )
    .unwrap();
    dir
}

fn performing(base: &Path, effect: Effect) -> Msg {
    perform(base, Path::new("."), effect).expect("every effect has a result")
}

#[test]
fn the_app_lists_what_the_scan_finds_with_the_plans_that_exist() {
    let dir = project();
    case_plans::write_plan(dir.path(), "tests/login.rs::valid", "x\n").unwrap();

    let found = scan(dir.path(), Path::new(".")).unwrap();

    assert_eq!(
        found,
        tests(&[
            ("tests/login.rs::valid", true),
            ("tests/login.rs::invalid", false)
        ])
    );
}

#[test]
fn creating_writes_the_plans_and_says_which_were_new() {
    let dir = project();
    case_plans::write_plan(dir.path(), "tests/login.rs::valid", "mine\n").unwrap();

    let msg = performing(
        dir.path(),
        Effect::Create(vec![
            "tests/login.rs::valid".to_owned(),
            "tests/login.rs::invalid".to_owned(),
        ]),
    );

    assert_eq!(
        msg,
        Msg::Created {
            ids: vec!["tests/login.rs::invalid".to_owned()],
            kept: 1
        }
    );
    assert_eq!(
        case_plans::read_plan(dir.path(), "tests/login.rs::valid").unwrap(),
        "mine\n"
    );
    assert!(case_plans::has_plan(dir.path(), "tests/login.rs::invalid"));
}

#[test]
fn opening_reads_the_plan_and_a_plan_that_is_gone_is_a_failure() {
    let dir = project();
    case_plans::write_plan(dir.path(), "tests/login.rs::valid", "steps\n").unwrap();

    assert_eq!(
        performing(dir.path(), Effect::Open("tests/login.rs::valid".to_owned())),
        Msg::Opened {
            id: "tests/login.rs::valid".to_owned(),
            text: "steps\n".to_owned()
        }
    );
    let Msg::Failed(text) = performing(
        dir.path(),
        Effect::Open("tests/login.rs::invalid".to_owned()),
    ) else {
        panic!("a missing plan cannot be opened");
    };
    assert!(text.contains("tests/login.rs::invalid"), "{text}");
}

#[test]
fn saving_writes_the_text_and_reports_the_path_below_the_project() {
    let dir = project();

    let msg = performing(
        dir.path(),
        Effect::Save {
            id: "tests/login.rs::valid".to_owned(),
            text: "new text\n".to_owned(),
        },
    );

    assert_eq!(
        msg,
        Msg::Saved {
            id: "tests/login.rs::valid".to_owned(),
            path: "tests/case_plans/login.valid.md".to_owned()
        }
    );
    assert_eq!(
        case_plans::read_plan(dir.path(), "tests/login.rs::valid").unwrap(),
        "new text\n"
    );
}

#[test]
fn the_summary_is_written_for_the_listed_tests_with_a_plan() {
    let dir = project();
    assert_eq!(performing(dir.path(), Effect::Summarize), Msg::NoPlans);
    case_plans::create_boilerplates(dir.path(), &["tests/login.rs::valid".to_owned()]).unwrap();

    let msg = performing(dir.path(), Effect::Summarize);

    assert_eq!(
        msg,
        Msg::SummaryWritten {
            path: "case_summary.md".to_owned(),
            customized: 0,
            boilerplate: 1,
            unfinished: 0
        }
    );
    assert!(dir.path().join("case_summary.md").is_file());
}

#[test]
fn a_rescan_lists_a_test_that_was_added_since() {
    let dir = project();
    std::fs::write(dir.path().join("tests/cart.rs"), "#[test]\nfn empty() {}\n").unwrap();

    let Msg::Scanned(found) = performing(dir.path(), Effect::Rescan) else {
        panic!("a rescan lists the tests");
    };

    assert_eq!(found[0].0, "tests/cart.rs::empty");
    assert_eq!(found.len(), 3);
}

#[test]
fn e_opens_like_enter() {
    let mut app = sample();

    assert_eq!(
        press(&mut app, Input::Char('e')),
        [Effect::Open("tests/about.rs::page".to_owned())]
    );
}

const W: usize = 80;

/// A bordered block `W` wide, with `title` in its top edge and `rows`
/// inside.
fn framed(title: &str, rows: &[&str]) -> Vec<String> {
    let mut block = vec![format!(
        "┌{title}{}┐",
        "─".repeat(W - 2 - title.chars().count())
    )];
    block.extend(rows.iter().map(|row| format!("│{row:<0$}│", W - 2)));
    block.push(format!("└{}┘", "─".repeat(W - 2)));
    block
}

/// `text` centered in the inside of a block `W` wide; when the space left
/// over is odd, ratatui gives the extra column to the left.
fn centered_in_frame(text: &str) -> String {
    format!(
        "{}{text}",
        " ".repeat((W - 2 - text.chars().count()).div_ceil(2))
    )
}

fn header() -> Vec<String> {
    framed(
        "Case Plans",
        &[&centered_in_frame("SeleniumBase Case Plans Generator")],
    )
}

const LIST_HINTS: &str =
    "q quit  ↑↓ move  Space mark  c create  Enter open  s summary  / filter  r rescan";

#[test]
fn the_list_screen_shows_marks_plans_and_the_cursor() {
    let mut app = sample();
    app.resize(80, 14);
    press(&mut app, Input::Down);
    press(&mut app, Input::Char(' '));

    let mut expected = header();
    expected.extend(framed(
        "Tests: 4 found, 1 marked",
        &[
            "  [ ] [plan] tests/about.rs::page",
            "> [x] [    ] tests/login.rs::valid",
            "  [ ] [    ] tests/login.rs::invalid",
            "  [ ] [plan] examples/demo.rs",
            "",
            "",
        ],
    ));
    expected.extend([String::new(), String::new(), LIST_HINTS.to_owned()]);
    assert_eq!(render(&app, 80, 14), expected.join("\n"));
}

#[test]
fn a_long_list_shows_the_window_the_cursor_is_in() {
    let tests: Vec<(String, bool)> = (0..30).map(|n| (format!("t{n:02}"), false)).collect();
    let mut app = CasePlans::new(tests, "tests");
    app.resize(80, 14);
    press(&mut app, Input::End);

    let mut expected = header();
    expected.extend(framed(
        "Tests: 30 found, 0 marked",
        &[
            "  [ ] [    ] t24",
            "  [ ] [    ] t25",
            "  [ ] [    ] t26",
            "  [ ] [    ] t27",
            "  [ ] [    ] t28",
            "> [ ] [    ] t29",
        ],
    ));
    expected.extend([String::new(), String::new(), LIST_HINTS.to_owned()]);
    assert_eq!(render(&app, 80, 14), expected.join("\n"));
}

#[test]
fn a_filter_in_force_and_a_status_message_have_their_own_rows() {
    let mut app = sample();
    app.resize(80, 14);
    press(&mut app, Input::Char('/'));
    type_text(&mut app, "login");
    press(&mut app, Input::Enter);
    app.update(Msg::Created {
        ids: vec!["tests/login.rs::valid".to_owned()],
        kept: 0,
    });

    let mut expected = header();
    expected.extend(framed(
        "Tests: 2 of 4 shown, 0 marked",
        &[
            "> [ ] [plan] tests/login.rs::valid",
            "  [ ] [    ] tests/login.rs::invalid",
            "",
            "",
            "",
            "",
        ],
    ));
    expected.extend([
        "filter: login".to_owned(),
        "1 new boilerplate Case Plan was generated".to_owned(),
        LIST_HINTS.to_owned(),
    ]);
    assert_eq!(render(&app, 80, 14), expected.join("\n"));
}

#[test]
fn while_filtering_the_row_shows_what_is_typed_and_the_hints_change() {
    let mut app = sample();
    app.resize(80, 14);
    press(&mut app, Input::Char('/'));
    type_text(&mut app, "log");

    let mut expected = header();
    expected.extend(framed(
        "Tests: 2 of 4 shown, 0 marked",
        &[
            "> [ ] [    ] tests/login.rs::valid",
            "  [ ] [    ] tests/login.rs::invalid",
            "",
            "",
            "",
            "",
        ],
    ));
    expected.extend([
        "/log".to_owned(),
        String::new(),
        "Enter keep  Esc clear  Backspace delete".to_owned(),
    ]);
    assert_eq!(render(&app, 80, 14), expected.join("\n"));
}

#[test]
fn a_filter_that_matches_nothing_says_so() {
    let mut app = sample();
    app.resize(80, 14);
    press(&mut app, Input::Char('/'));
    type_text(&mut app, "zzz");

    let screen = render(&app, 80, 14);

    assert!(
        screen.contains(&centered_in_frame("No tests match the filter.")),
        "{screen}"
    );
}

#[test]
fn with_no_tests_the_screen_says_where_it_looked_and_how_to_point_it_elsewhere() {
    let mut app = app(&[]);
    app.resize(80, 14);

    let mut expected = header();
    expected.extend(framed(
        "Tests: 0 found, 0 marked",
        &[
            &centered_in_frame("No tests found."),
            "",
            &centered_in_frame("Looked in: tests"),
            &centered_in_frame("Test files are the *.rs files of tests/ and examples/,"),
            &centered_in_frame("or of the folder given: sbrs caseplans <folder>"),
            "",
        ],
    ));
    expected.extend([String::new(), String::new(), "q quit  r rescan".to_owned()]);
    assert_eq!(render(&app, 80, 14), expected.join("\n"));
}

#[test]
fn an_error_and_a_warning_read_the_same_in_text_and_differ_in_colour_only() {
    let mut app = sample();
    app.resize(80, 14);
    app.update(Msg::Failed("cannot write".to_owned()));
    let error = render(&app, 80, 14);
    app.update(Msg::NoPlans);
    let warning = render(&app, 80, 14);

    assert_eq!(error.lines().nth(12), Some("cannot write"), "{error}");
    assert_eq!(
        warning.lines().nth(12),
        Some("No existing Case Plans found! Create some boilerplates first!"),
        "{warning}"
    );
}

#[test]
fn the_editor_shows_the_plan_with_a_marker_when_modified() {
    let mut app = sample();
    app.resize(80, 14);
    open_editor(
        &mut app,
        "tests/about.rs::page",
        "``about.rs::page``\n---\n| a |\n",
    );
    press(&mut app, Input::Char('X'));

    let mut expected = header();
    expected.extend(framed(
        "tests/about.rs::page *",
        &["X``about.rs::page``", "---", "| a |", "", "", "", ""],
    ));
    expected.extend([
        String::new(),
        "Ctrl-S save  Esc back  Ctrl-C quit  ↑↓←→ Home End move".to_owned(),
    ]);
    assert_eq!(render(&app, 80, 14), expected.join("\n"));
}

#[test]
fn the_cursor_is_drawn_in_the_text_of_the_editor() {
    let mut app = sample();
    app.resize(80, 14);
    open_editor(&mut app, "tests/about.rs::page", "ab\ncd\n");

    // Inside the left border and below the header and the top border.
    assert_eq!(render_cursor(&app, 80, 14), Some((1, 4)));
    press(&mut app, Input::Down);
    press(&mut app, Input::Right);
    assert_eq!(render_cursor(&app, 80, 14), Some((2, 5)));
}

#[test]
fn the_list_has_no_cursor_of_its_own_unless_filtering() {
    let mut app = sample();
    app.resize(80, 14);
    assert_eq!(render_cursor(&app, 80, 14), None);

    press(&mut app, Input::Char('/'));
    type_text(&mut app, "ab");
    // After the typed text, on the filter row below the list.
    assert_eq!(render_cursor(&app, 80, 14), Some((3, 11)));
}

#[test]
fn a_tall_plan_scrolls_to_keep_the_cursor_in_view() {
    let mut app = sample();
    app.resize(80, 14);
    let text: String = (0..20).map(|n| format!("line {n:02}\n")).collect();
    open_editor(&mut app, "tests/about.rs::page", &text);

    for _ in 0..10 {
        press(&mut app, Input::Down);
    }

    let editor = editor(&app);
    assert_eq!(editor.text.row(), 10);
    assert_eq!(editor.top, 4, "seven rows are shown, ending at the cursor");
    let screen = render(&app, 80, 14);
    assert!(
        screen.contains("line 04") && screen.contains("line 10"),
        "{screen}"
    );
    assert!(
        !screen.contains("line 03") && !screen.contains("line 11"),
        "{screen}"
    );
}

#[test]
fn the_unsaved_changes_question_is_drawn_over_the_editor() {
    let mut app = sample();
    app.resize(80, 14);
    open_editor(&mut app, "tests/about.rs::page", "ab\n");
    press(&mut app, Input::Char('X'));
    press(&mut app, Input::Esc);

    let screen = render(&app, 80, 14);

    for wanted in [
        "Unsaved changes",
        "s save and close",
        "d discard",
        "Esc keep editing",
    ] {
        assert!(screen.contains(wanted), "{wanted}: {screen}");
    }
}
