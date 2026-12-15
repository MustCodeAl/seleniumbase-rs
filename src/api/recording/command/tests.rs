use super::model::{CommandError, RecordedCommand};
use super::parts::{ALIASES, CALLABLE_NAMES};

/// Every name the table knows makes a typed command and keeps its name,
/// whatever the arguments: the list of names, `parse` and `name` agree.
#[test]
fn every_known_name_makes_a_command_of_that_name() {
    let names = CALLABLE_NAMES.iter().copied().chain([
        "captcha",
        "drag_and_drop_with_offset",
        "download_file",
        "save_as_pdf_to_logs",
        "save_screenshot_to_folder",
    ]);
    for name in names {
        // Arguments that every shape accepts: a pair, a size, a number.
        for (target, value) in [
            (Some("1,2"), Some("a=b")),
            (Some("#a"), Some("3, 4")),
            (Some("#a"), Some("2")),
            (Some("#a"), Some("text")),
            (None, None),
        ] {
            let command = RecordedCommand::from_parts(name, target, value);
            assert!(
                !matches!(command, RecordedCommand::Unknown { .. }),
                "{name} is a known name"
            );
            assert_eq!(command.name(), name, "{command:?}");
        }
    }
}

#[test]
fn every_known_command_round_trips_through_parts() {
    let names = CALLABLE_NAMES.iter().copied().chain([
        "captcha",
        "drag_and_drop_with_offset",
        "download_file",
        "save_as_pdf_to_logs",
        "save_screenshot_to_folder",
    ]);
    for name in names {
        let valid = [
            (Some("1,2"), Some("a=b")),
            (Some("#a"), Some("3, 4")),
            (Some("#a"), Some("2")),
            (Some("#a"), Some("text")),
            (None, None),
        ]
        .into_iter()
        .find_map(|(target, value)| {
            let cmd = RecordedCommand::from_parts(name, target, value);
            (!matches!(
                cmd,
                RecordedCommand::Unknown { .. } | RecordedCommand::Malformed { .. }
            ))
            .then_some(cmd)
        })
        .unwrap_or_else(|| panic!("{name}: no sample arguments produced a valid command"));
        let (target, value) = valid.parts();
        let round_tripped =
            RecordedCommand::from_parts(valid.name(), target.as_deref(), value.as_deref());
        assert_eq!(round_tripped, valid, "{name}");
    }
}

#[test]
fn a_name_that_is_not_known_is_kept_as_it_was_recorded() {
    let command = RecordedCommand::from_parts("levitate", Some("#a"), Some("up"));
    assert_eq!(
        command,
        RecordedCommand::Unknown {
            name: "levitate".to_owned(),
            target: Some("#a".to_owned()),
            value: Some("up".to_owned()),
        }
    );
    assert_eq!(command.name(), "levitate");
    assert_eq!(
        command.parts(),
        (Some("#a".to_owned()), Some("up".to_owned()))
    );
}

#[test]
fn the_older_names_make_the_command_of_the_new_one() {
    for (alias, canonical) in ALIASES {
        let old = RecordedCommand::from_parts(alias, Some("#a"), Some("x"));
        let new = RecordedCommand::from_parts(canonical, Some("#a"), Some("x"));
        assert_eq!(old, new, "{alias}");
        assert_eq!(old.name(), *canonical);
    }
}

#[test]
fn a_known_name_with_a_missing_or_unreadable_argument_is_malformed_and_says_why() {
    for (name, target, value, reason) in [
        ("click", None, None, "click has no target"),
        ("type", None, Some("x"), "type_text has no target"),
        ("type_text", Some("#a"), None, "type_text has no value"),
        (
            "assert_attribute",
            Some("#a"),
            None,
            "assert_attribute has no value",
        ),
        (
            "set_attribute",
            Some("#a"),
            Some("no equals sign"),
            "set_attribute: value \"no equals sign\" is not name=content",
        ),
        (
            "set_window_size",
            Some("wide"),
            None,
            "set_window_size: target \"wide\" is not width,height",
        ),
        (
            "set_window_size",
            Some("wide,tall"),
            None,
            "set_window_size: width \"wide\" is not a whole number in range",
        ),
        (
            "click_with_offset",
            Some("#a"),
            Some("1"),
            "click_with_offset: value \"1\" is not x, y",
        ),
        (
            "click_with_offset",
            Some("#a"),
            Some("1.5, 2"),
            "click_with_offset: x offset \"1.5\" is not a whole number in range",
        ),
        (
            "select_option_by_index",
            Some("#a"),
            Some("two"),
            "select_option_by_index: index \"two\" is not a whole number in range",
        ),
        (
            "sleep",
            None,
            Some("soon"),
            "sleep: \"soon\" is not a number of seconds",
        ),
        (
            "sleep",
            None,
            Some("-1"),
            "sleep: \"-1\" is not a number of seconds",
        ),
    ] {
        let command = RecordedCommand::from_parts(name, target, value);
        let RecordedCommand::Malformed {
            error, name: kept, ..
        } = &command
        else {
            panic!("{name}: expected a malformed command, got {command:?}");
        };
        assert_eq!(error.to_string(), reason, "{name}");
        assert_eq!(kept, name, "the recorded name is kept");
    }
}

#[test]
fn the_wire_form_of_a_command_reads_back_as_the_same_command() {
    let samples = [
        RecordedCommand::from_parts("open", Some("https://a.test/"), None),
        RecordedCommand::from_parts("type_text", Some("#q"), Some("a b\n")),
        RecordedCommand::from_parts("assert_text", Some("h1"), Some("Hi")),
        RecordedCommand::from_parts("assert_attribute", Some("#a"), Some("href=/x")),
        RecordedCommand::from_parts("assert_attribute", Some("#a"), Some("hidden")),
        RecordedCommand::from_parts("set_attribute", Some("#a"), Some("title=a=b")),
        RecordedCommand::from_parts("set_window_size", Some("1280,720"), None),
        RecordedCommand::from_parts("click_with_offset", Some("#c"), Some("3, -7")),
        RecordedCommand::from_parts("click_with_offset", Some("#c"), Some("3, 7, center")),
        RecordedCommand::from_parts("select_option_by_index", Some("#s"), Some("2")),
        RecordedCommand::from_parts("sleep", None, Some("1.5")),
        RecordedCommand::from_parts("open_new_tab", None, None),
        RecordedCommand::from_parts("open_new_tab", Some("https://a.test/"), None),
        RecordedCommand::from_parts("hover_and_click", Some(".menu"), Some(".item")),
        RecordedCommand::from_parts("download_file", Some("https://a.test/f"), Some("dir")),
        // What an action does not run is kept all the same: a saved recording loads back whole.
        RecordedCommand::from_parts("drag_and_drop_with_offset", Some("#a"), Some("10, 20")),
        RecordedCommand::from_parts("save_screenshot", Some("shot.png"), Some("folder")),
        RecordedCommand::from_parts("save_screenshot_to_folder", Some("shot.png"), None),
        RecordedCommand::from_parts("captcha", Some("recaptcha"), None),
        RecordedCommand::from_parts("levitate", Some("#a"), None),
        RecordedCommand::from_parts("click", None, None),
        RecordedCommand::from_parts("sleep", None, Some("soon")),
    ];
    for command in samples {
        let (target, value) = command.parts();
        let back = RecordedCommand::from_parts(command.name(), target.as_deref(), value.as_deref());
        assert_eq!(back, command);
    }
}

#[test]
fn a_command_is_described_by_its_name_target_and_value() {
    let command = RecordedCommand::from_parts("type_text", Some("#q"), Some("rust"));
    assert_eq!(command.to_string(), "type_text #q \"rust\"");
    assert_eq!(
        RecordedCommand::from_parts("go_back", None, None).to_string(),
        "go_back"
    );
}
