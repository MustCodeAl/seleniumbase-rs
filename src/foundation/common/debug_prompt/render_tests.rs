use super::*;
use crate::error::ErrorKind;
use crate::error::SeleniumBaseError;

/// A small test, the way a person writes one. Line numbers matter: the
/// tests below point at them.
const SAMPLE: [&str; 15] = [
    "use seleniumbase_rs::testing::Sb;",
    "",
    "#[rstest]",
    "#[tokio::test]",
    "async fn login(sb: Sb) -> Result<()> {",
    "    sb.run(async |sb| {",
    "        sb.open(\"https://example.com/login\").await?;",
    "        // fill the form",
    "        sb.type_text(\"#user\", \"demo\").await?;",
    "        sb.click(\"#go\").await?;",
    "        sb.breakpoint(\"look\").await?;",
    "        Ok(())",
    "    })",
    "    .await",
    "}",
];

fn sample() -> Source {
    Source::from_lines(
        "tests/login.rs",
        SAMPLE.iter().map(|line| (*line).to_owned()).collect(),
    )
}

fn element_gone() -> Failure {
    Failure::from_error(&SeleniumBaseError::from(ErrorKind::ElementNotFound {
        selector: "#go".to_owned(),
        strategy: "css".to_owned(),
    }))
}

// ---- where the pause happened ----

#[test]
fn a_spot_is_the_line_of_the_call_that_asked_for_it() {
    let (spot, expected) = (SourceSpot::caller(), line!());

    assert_eq!(spot.line(), expected);
    assert!(spot.file().ends_with("render_tests.rs"), "{}", spot.file());
    assert!(spot.column() > 0);
}

#[test]
fn a_failure_names_the_selector_or_the_url_the_error_carries() {
    let gone = element_gone();
    assert_eq!(gone.label(), "element not found");
    assert_eq!(gone.selector(), Some("#go"));
    assert_eq!(gone.url(), None);
    assert_eq!(
        gone.message(),
        "element not found: #go (strategy: css)",
        "the message is the error as it is shown"
    );

    let navigation = Failure::from_error(&SeleniumBaseError::from(ErrorKind::Navigation {
        url: "https://example.com/gone".to_owned(),
        reason: "net::ERR_NAME_NOT_RESOLVED".to_owned(),
    }));
    assert_eq!(navigation.label(), "navigation");
    assert_eq!(navigation.selector(), None);
    assert_eq!(navigation.url(), Some("https://example.com/gone"));

    let other = Failure::from_error(&SeleniumBaseError::assertion_failed("no".to_owned()));
    assert_eq!((other.selector(), other.url()), (None, None));
}

#[test]
fn the_name_of_an_element_found_from_another_is_not_a_selector_of_the_failure() {
    // `#cart >> .row` and `element at (1, 2)` are what an element is called, not
    // text a test line holds: they are no needle for the source, and no selector.
    for name in ["#cart >> .row", "element at (1, 2)"] {
        let stale = Failure::from_error(&SeleniumBaseError::from(ErrorKind::StaleElement {
            selector: name.to_owned(),
        }));
        assert_eq!(stale.selector(), None, "{name}");
        assert_eq!(stale.message(), format!("stale element reference: {name}"));
    }
}

// ---- reading the source ----

#[test]
fn a_source_is_found_under_the_first_root_that_has_the_file() {
    let first = tempfile::tempdir().expect("create temp directory");
    let second = tempfile::tempdir().expect("create temp directory");
    std::fs::create_dir_all(second.path().join("tests")).expect("create directory");
    std::fs::write(
        second.path().join("tests/login.rs"),
        "fn a() {}\n\tlet b;\n",
    )
    .expect("write test file");

    let roots = [first.path().to_path_buf(), second.path().to_path_buf()];
    let source = Source::find_in("tests/login.rs", &roots).expect("found in the second root");

    assert_eq!(source.line(1), Some("fn a() {}"));
    assert_eq!(source.line(2), Some("    let b;"), "a tab is four spaces");
    assert_eq!(source.line(3), None);
    assert_eq!(source.len(), 2);
    assert!(Source::find_in("tests/other.rs", &roots).is_none());
}

#[test]
fn an_absolute_path_needs_no_root() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let file = dir.path().join("x.rs");
    std::fs::write(&file, "fn x() {}\n").expect("write test file");

    let source = Source::find_in(file.to_str().expect("convert to UTF-8 string"), &[])
        .expect("read as given");

    assert_eq!(source.line(1), Some("fn x() {}"));
}

// ---- brace matching ----

#[test]
fn the_body_of_a_run_ends_at_its_matching_brace() {
    // Line 6 opens the closure, line 13 closes it (`})`).
    assert_eq!(sample().body_end(6), Some(13));
}

#[test]
fn braces_in_strings_comments_and_chars_do_not_count() {
    let source = Source::from_lines(
        "x.rs",
        [
            "sb.run(async |sb| {",
            "    let a = \"}\"; // }",
            "    /* } */ let b = '}';",
            "    let c = r#\"}\"#;",
            "    if true { }",
            "})",
        ]
        .iter()
        .map(|line| (*line).to_owned())
        .collect(),
    );

    assert_eq!(source.body_end(1), Some(6));
}

#[test]
fn a_body_that_never_closes_has_no_end() {
    let source = Source::from_lines("x.rs", vec!["sb.run(async |sb| {".to_owned()]);

    assert_eq!(source.body_end(1), None);
    assert_eq!(sample().body_end(99), None);
}

// ---- which lines to show ----

#[test]
fn a_breakpoint_shows_a_window_around_its_line_and_marks_it() {
    let view = view_for(&sample(), PromptKind::Breakpoint, 11, None, false);

    assert_eq!((view.first, view.last), (6, 15));
    assert_eq!(
        view.marks,
        [Mark {
            line: 11,
            kind: MarkKind::Current
        }]
    );
    assert!(view.cut_before, "lines 1 to 5 are not shown");
    assert!(!view.cut_after, "the file ends at line 15");
}

#[test]
fn a_window_stays_inside_the_file() {
    let view = view_for(&sample(), PromptKind::Breakpoint, 2, None, false);

    assert_eq!((view.first, view.last), (1, 7));
    assert!(!view.cut_before);
    assert!(view.cut_after);
}

#[test]
fn the_long_list_is_wider() {
    let source = Source::from_lines(
        "long.rs",
        (1..=200).map(|n| format!("let _{n} = {n};")).collect(),
    );

    let short = view_for(&source, PromptKind::Breakpoint, 100, None, false);
    let long = view_for(&source, PromptKind::Breakpoint, 100, None, true);

    assert_eq!((short.first, short.last), (95, 105));
    assert_eq!((long.first, long.last), (70, 130));
}

#[test]
fn a_trace_shows_the_body_from_the_run_line_to_its_end() {
    let view = view_for(&sample(), PromptKind::Trace, 6, None, false);

    assert_eq!((view.first, view.last), (6, 13));
    assert_eq!(
        view.marks,
        [Mark {
            line: 6,
            kind: MarkKind::Current
        }]
    );
    assert!(!view.cut_before && !view.cut_after);
}

#[test]
fn a_post_mortem_marks_the_lines_that_name_the_failing_selector() {
    let gone = element_gone();

    let view = view_for(&sample(), PromptKind::PostMortem, 6, Some(&gone), false);

    assert_eq!(
        view.marks,
        [Mark {
            line: 10,
            kind: MarkKind::Failing
        }],
        "only line 10 mentions \"#go\""
    );
}

#[test]
fn a_post_mortem_with_nothing_to_match_marks_the_run_line() {
    let other = Failure::from_error(&SeleniumBaseError::assertion_failed("no".to_owned()));

    let view = view_for(&sample(), PromptKind::PostMortem, 6, Some(&other), false);

    assert_eq!(
        view.marks,
        [Mark {
            line: 6,
            kind: MarkKind::Current
        }]
    );
}

#[test]
fn a_body_longer_than_the_limit_is_cut_around_the_failing_line() {
    let mut lines = vec!["sb.run(async |sb| {".to_owned()];
    lines.extend((2..=79).map(|n| format!("    sb.click(\"#b{n}\").await?;")));
    lines.push("    sb.click(\"#go\").await?;".to_owned());
    lines.extend((81..=99).map(|n| format!("    sb.click(\"#c{n}\").await?;")));
    lines.push("})".to_owned());
    let source = Source::from_lines("big.rs", lines);

    let view = view_for(
        &source,
        PromptKind::PostMortem,
        1,
        Some(&element_gone()),
        false,
    );

    assert_eq!(view.last - view.first + 1, 30, "{view:?}");
    assert!(view.first <= 80 && 80 <= view.last, "{view:?}");
    assert!(view.cut_before && view.cut_after);
}

// ---- the listing ----

#[test]
fn a_plain_listing_numbers_the_lines_and_points_at_the_current_one() {
    let source = sample();
    let view = view_for(&source, PromptKind::Breakpoint, 11, None, false);
    let view = View {
        first: 9,
        last: 12,
        cut_before: true,
        cut_after: true,
        ..view
    };

    let text = render_listing(&source, &view, PromptKind::Breakpoint, false);

    let expected = [
        "   ...",
        "   9             sb.type_text(\"#user\", \"demo\").await?;",
        "  10             sb.click(\"#go\").await?;",
        "  11  ->         sb.breakpoint(\"look\").await?;",
        "  12             Ok(())",
        "   ...",
        "",
    ]
    .join("\n");
    assert_eq!(text, expected);
}

#[test]
fn the_failing_line_gets_its_own_marker() {
    let source = sample();
    let view = View {
        first: 9,
        last: 10,
        marks: vec![Mark {
            line: 10,
            kind: MarkKind::Failing,
        }],
        cut_before: false,
        cut_after: false,
    };

    let text = render_listing(&source, &view, PromptKind::PostMortem, false);

    assert_eq!(
        text,
        [
            "   9             sb.type_text(\"#user\", \"demo\").await?;",
            "  10  >>         sb.click(\"#go\").await?;",
            "",
        ]
        .join("\n")
    );
}

#[test]
fn a_coloured_listing_paints_the_numbers_the_tokens_and_the_marked_line() {
    let source = Source::from_lines(
        "x.rs",
        vec!["let x = \"hi\"; // note".to_owned(), "go();".to_owned()],
    );
    let view = View {
        first: 1,
        last: 2,
        marks: vec![Mark {
            line: 2,
            kind: MarkKind::Current,
        }],
        cut_before: false,
        cut_after: false,
    };

    let text = render_listing(&source, &view, PromptKind::Breakpoint, true);

    let expected = [
        // Number in cyan, keyword, string and comment in their colours.
        "\x1b[36m   1\x1b[0m     \x1b[94mlet\x1b[0m x = \x1b[32m\"hi\"\x1b[0m; \x1b[90m// note\x1b[0m",
        // The marked line in bold cyan.
        "\x1b[36m   2\x1b[0m  \x1b[36;1m-> go();\x1b[0m",
        "",
    ]
    .join("\n");
    assert_eq!(text, expected);
}

#[test]
fn a_post_mortem_bar_is_red() {
    let source = Source::from_lines("x.rs", vec!["boom();".to_owned()]);
    let view = View {
        first: 1,
        last: 1,
        marks: vec![Mark {
            line: 1,
            kind: MarkKind::Current,
        }],
        cut_before: false,
        cut_after: false,
    };

    let text = render_listing(&source, &view, PromptKind::PostMortem, true);

    assert!(text.contains("\x1b[31;1m-> boom();\x1b[0m"), "{text:?}");
}

#[test]
fn what_comes_from_the_file_cannot_move_the_cursor() {
    let source = Source::from_lines("x.rs", vec!["let s = \"\x1b[2J\"; \u{7}".to_owned()]);
    let view = View {
        first: 1,
        last: 1,
        marks: vec![],
        cut_before: false,
        cut_after: false,
    };

    let text = render_listing(&source, &view, PromptKind::Breakpoint, false);

    assert!(
        !text.contains('\x1b') && !text.contains('\u{7}'),
        "{text:?}"
    );
}

// ---- the colours of the code ----

#[test]
fn without_colour_the_line_is_as_written() {
    let line = "let x = \"hi\"; // note";

    assert_eq!(highlight_rust(line, false), line);
}

#[test]
fn rust_tokens_get_their_colours() {
    assert_eq!(
        highlight_rust("let x = \"hi\"; // note", true),
        "\x1b[94mlet\x1b[0m x = \x1b[32m\"hi\"\x1b[0m; \x1b[90m// note\x1b[0m"
    );
    assert_eq!(
        highlight_rust("assert_eq!(1, 2);", true),
        "\x1b[36massert_eq!\x1b[0m(\x1b[35m1\x1b[0m, \x1b[35m2\x1b[0m);"
    );
    assert_eq!(
        highlight_rust("sb.click(\"#go\").await?;", true),
        "sb.click(\x1b[32m\"#go\"\x1b[0m).\x1b[94mawait\x1b[0m?;"
    );
}

#[test]
fn a_word_that_only_starts_like_a_keyword_or_number_is_plain() {
    assert_eq!(
        highlight_rust("awaiting x1 letter", true),
        "awaiting x1 letter"
    );
    assert_eq!(
        highlight_rust("a != b", true),
        "a != b",
        "!= is not a macro"
    );
    assert_eq!(
        highlight_rust("fn f<'a>(x: &'a str)", true),
        "\x1b[94mfn\x1b[0m f<'a>(x: &'a str)"
    );
}

// ---- the block the banner holds ----

fn on_disk(lines: &[&str]) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().expect("create temp directory");
    let file = dir.path().join("login.rs");
    std::fs::write(&file, lines.join("\n")).expect("write test file");
    let path = file.to_str().expect("convert to UTF-8 string").to_owned();
    (dir, path)
}

#[test]
fn the_block_starts_with_the_file_and_line_then_lists_the_code() {
    let (_dir, path) = on_disk(&SAMPLE);
    let scene = Scene::at(SourceSpot::new(path.clone(), 11, 9));

    let text = code_block(PromptKind::Breakpoint, &scene, false, false);

    assert!(text.starts_with(&format!("> {path}(11)\n")), "{text}");
    assert!(
        text.contains("  11  ->         sb.breakpoint(\"look\").await?;\n"),
        "{text}"
    );
    assert!(
        text.ends_with("\n\n"),
        "a blank line closes the block: {text:?}"
    );
}

#[test]
fn the_header_is_coloured_when_colour_is_on() {
    let (_dir, path) = on_disk(&SAMPLE);
    let scene = Scene::at(SourceSpot::new(path.clone(), 11, 9));

    let text = code_block(PromptKind::Breakpoint, &scene, false, true);

    assert!(
        text.starts_with(&format!("> \x1b[35m{path}\x1b[0m(\x1b[36m11\x1b[0m)\n")),
        "{text:?}"
    );
}

#[test]
fn a_trace_names_the_body_in_the_header() {
    let (_dir, path) = on_disk(&SAMPLE);
    let scene = Scene::at(SourceSpot::new(path.clone(), 6, 5));

    let text = code_block(PromptKind::Trace, &scene, false, false);

    assert!(
        text.starts_with(&format!("> {path}(6) test body\n")),
        "{text}"
    );
}

#[test]
fn a_missing_file_says_so_and_still_names_the_spot() {
    let scene = Scene::at(SourceSpot::new("nowhere/gone.rs", 3, 1));

    let text = code_block(PromptKind::Breakpoint, &scene, false, false);

    assert_eq!(
        text,
        "> nowhere/gone.rs(3)\n  (the source file is not here)\n\n"
    );
}

#[test]
fn a_scene_without_a_spot_has_no_block() {
    assert_eq!(
        code_block(PromptKind::Breakpoint, &Scene::default(), false, true),
        ""
    );
}

#[test]
fn failure_captures_hint_and_remediation_for_all_strategies() {
    let retry = Failure::from_error(&SeleniumBaseError::wait_timeout("visible #save", None));
    assert_eq!(retry.remediation(), Some(ErrorRemediation::Retry));
    assert!(retry.hint().is_some_and(|h| !h.is_empty()));

    let restart = Failure::from_error(&SeleniumBaseError::session_not_started());
    assert_eq!(
        restart.remediation(),
        Some(ErrorRemediation::RestartSession)
    );
    assert!(restart.hint().is_some_and(|h| h.contains("BaseCase::new")));

    let challenge =
        Failure::from_error(&SeleniumBaseError::captcha("Turnstile", 2, "still visible"));
    assert_eq!(
        challenge.remediation(),
        Some(ErrorRemediation::SolveChallenge)
    );

    let fix = Failure::from_error(&SeleniumBaseError::invalid_selector("[broken"));
    assert_eq!(fix.remediation(), Some(ErrorRemediation::FixInput));

    let terminal = element_gone();
    assert_eq!(terminal.remediation(), Some(ErrorRemediation::Terminal));
    assert!(terminal.hint().is_some_and(|h| h.contains("#go")));
}

#[test]
fn render_table_draws_aligned_unicode_box_borders() {
    let rows = vec![
        vec!["sid".to_owned(), "abc123".to_owned()],
        vec!["theme".to_owned(), "dark".to_owned()],
    ];
    let table = render_table(&["Name", "Value"], &rows, &[20, 20], "none", false);
    let expected = [
        "┌───────┬────────┐",
        "│ Name  │ Value  │",
        "├───────┼────────┤",
        "│ sid   │ abc123 │",
        "│ theme │ dark   │",
        "└───────┴────────┘",
    ]
    .join("\n");
    assert_eq!(table, expected);

    let colored = render_table(&["Name", "Value"], &rows, &[20, 20], "none", true);
    assert!(colored.contains("\x1b[33;1mName \x1b[0m"), "{colored:?}");
    assert!(
        colored.contains("\x1b[2m┌───────┬────────┐\x1b[0m"),
        "{colored:?}"
    );
}

#[test]
fn render_table_shows_empty_state_when_no_rows() {
    let plain = render_table(
        &["Name", "Value"],
        &[],
        &[20, 20],
        "No cookies found.",
        false,
    );
    assert_eq!(plain, "  No cookies found.");
    assert!(!plain.contains('┌'));

    let colored = render_table(
        &["Name", "Value"],
        &[],
        &[20, 20],
        "No cookies found.",
        true,
    );
    assert_eq!(colored, "\x1b[2m  No cookies found.\x1b[0m");
}

#[test]
fn render_table_clamps_long_cells_with_ellipsis_and_sanitizes_control_chars() {
    let rows = vec![vec![
        "very_long_column_value".to_owned(),
        "line1\nline2\x1b[31m\x07".to_owned(),
    ]];
    let table = render_table(&["Key", "Val"], &rows, &[10, 14], "empty", false);
    assert!(table.contains("very_lo..."), "{table}");
    assert!(
        !table.contains('\x1b') && !table.contains('\x07'),
        "{table:?}"
    );
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(
        lines.len(),
        5,
        "embedded newline must not split rows: {table}"
    );
    let first_width = lines[0].chars().count();
    for line in &lines {
        assert_eq!(
            line.chars().count(),
            first_width,
            "every table line must have identical width: {table}"
        );
    }
}

#[test]
fn highlight_json_paints_tokens_and_preserves_plain_text() {
    let raw = r#"{"ok": true, "n": -3.5e2, "msg": "hi", "nil": null, "off": false}"#;
    assert_eq!(highlight_json(raw, false), raw);

    let painted = highlight_json(raw, true);
    assert!(
        painted.contains("\x1b[35m\"ok\"\x1b[0m"),
        "key magenta (JS-object-derived): {painted:?}"
    );
    assert!(
        painted.contains("\x1b[32m\"hi\"\x1b[0m"),
        "string green: {painted:?}"
    );
    assert!(
        painted.contains("\x1b[36m-3.5e2\x1b[0m"),
        "number cyan: {painted:?}"
    );
    assert!(
        painted.contains("\x1b[33;1mtrue\x1b[0m"),
        "bool bold yellow: {painted:?}"
    );
    assert!(
        painted.contains("\x1b[33;1mfalse\x1b[0m"),
        "bool bold yellow: {painted:?}"
    );
    assert!(
        painted.contains("\x1b[33;3mnull\x1b[0m"),
        "null italic yellow: {painted:?}"
    );
    assert!(
        painted.contains("\x1b[2m{\x1b[0m"),
        "punct dim: {painted:?}"
    );
}

#[test]
fn highlight_json_blocks_terminal_escape_injection() {
    let hostile = "{\"k\": \"val\x1b[2J\x07\"}";
    let plain = highlight_json(hostile, false);
    assert!(
        !plain.contains('\x1b') && !plain.contains('\x07'),
        "{plain:?}"
    );

    let colored = highlight_json(hostile, true);
    assert!(
        !colored.contains("\x1b[2J") && !colored.contains('\x07'),
        "{colored:?}"
    );
    assert!(colored.contains('\u{fffd}'), "{colored:?}");
}

#[test]
fn highlight_html_paints_tags_attributes_and_comments() {
    let raw = "<!-- note --><div id=\"app\" class='hero' disabled>a < 2</div>";
    assert_eq!(highlight_html(raw, false), raw);

    let painted = highlight_html(raw, true);
    assert!(
        painted.contains("\x1b[2;3m<!-- note -->\x1b[0m"),
        "comment dim italic: {painted:?}"
    );
    assert!(
        painted.contains("\x1b[33mdiv\x1b[0m"),
        "un-bolded yellow tag name: {painted:?}"
    );
    assert!(
        painted.contains("\x1b[36mid\x1b[0m"),
        "attr name cyan: {painted:?}"
    );
    assert!(
        painted.contains("\x1b[32m\"app\"\x1b[0m"),
        "double-quoted value green: {painted:?}"
    );
    assert!(
        painted.contains("\x1b[32m'hero'\x1b[0m"),
        "single-quoted value green: {painted:?}"
    );
    assert!(
        painted.contains("\x1b[36mdisabled\x1b[0m"),
        "boolean attr cyan: {painted:?}"
    );
    assert!(
        painted.contains("a < 2\x1b[2m</\x1b[0m\x1b[33mdiv\x1b[0m\x1b[2m>\x1b[0m"),
        "plain comparison untouched and closing tag colored: {painted:?}"
    );
}

#[test]
fn highlight_html_sanitizes_hostile_escapes_and_handles_truncation() {
    let hostile = "<p title=\"x\x1b]0;owned\x07\">ok</p>";
    let colored = highlight_html(hostile, true);
    assert!(
        !colored.contains("\x1b]0;") && !colored.contains('\x07'),
        "{colored:?}"
    );
    assert!(colored.contains('\u{fffd}'), "{colored:?}");

    // Truncated comment and unclosed tag should terminate cleanly without panicking.
    let truncated = "<!-- unclosed";
    assert!(highlight_html(truncated, true).contains("<!-- unclosed"));
    let unclosed_tag = "<div id=\"cut";
    let unclosed_painted = highlight_html(unclosed_tag, true);
    assert!(
        unclosed_painted.contains("\x1b[2m<\x1b[0m\x1b[33mdiv\x1b[0m"),
        "{unclosed_painted:?}"
    );
    assert_eq!(highlight_html(unclosed_tag, false), unclosed_tag);
}

#[cfg(feature = "tui")]
#[test]
fn rust_line_spans_tags_keywords_strings_and_comments() {
    let spans = rust_line_spans("let x = \"hi\"; // note");
    assert!(spans.contains(&(RustSpanKind::Keyword, "let")));
    assert!(spans.contains(&(RustSpanKind::Str, "\"hi\"")));
    assert!(spans.contains(&(RustSpanKind::Comment, "// note")));
}
