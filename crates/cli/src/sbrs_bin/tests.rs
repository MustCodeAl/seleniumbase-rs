use super::*;

#[cfg(test)]
mod devtools_cli_tests {
    use super::*;
    use crate::devtools::devtools_browser;

    fn try_parse(argv: &[&str]) -> Result<Cli, String> {
        try_parse_checked(argv)
    }

    fn parse(argv: &[&str]) -> Cli {
        try_parse(argv).expect("the arguments parse")
    }

    #[test]
    fn devtools_takes_its_own_options_with_port_9222_by_default() {
        let cli = parse(&["sbrs", "devtools"]);
        assert!(!cli.headless && cli.user_data_dir.is_none() && cli.proxy.is_none());
        assert!(cli.start_page.is_none());
        let Commands::Devtools {
            port,
            browser_path,
            json,
        } = cli.command
        else {
            panic!("not the devtools command");
        };
        assert_eq!(port, 9222);
        assert!(!json);
        assert!(browser_path.is_none());

        // The browser options and the page are the global ones, wherever they are written.
        let cli = parse(&[
            "sbrs",
            "devtools",
            "--headless",
            "--port",
            "0",
            "--user-data-dir",
            "/tmp/devtools",
            "--proxy",
            "host:8080",
            "--browser-path",
            "/opt/edge",
            "--url",
            "example.com",
            "--json",
        ]);
        assert!(cli.headless);
        assert_eq!(cli.user_data_dir.as_deref(), Some("/tmp/devtools"));
        assert_eq!(cli.proxy.as_deref(), Some("host:8080"));
        assert_eq!(cli.start_page.as_deref(), Some("example.com"));
        let Commands::Devtools {
            port,
            browser_path,
            json,
        } = cli.command
        else {
            panic!("not the devtools command");
        };
        assert!(json);
        assert_eq!(port, 0);
        assert_eq!(browser_path.as_deref(), Some("/opt/edge"));
    }

    #[test]
    fn the_global_switches_before_the_command_still_apply() {
        let cli = parse(&[
            "sbrs",
            "--headless",
            "--browser",
            "chromium",
            "--proxy",
            "global:1",
            "devtools",
        ]);
        assert!(cli.headless);
        assert_eq!(cli.browser, Some(BrowserArg::Chromium));
        assert_eq!(cli.proxy.as_deref(), Some("global:1"));
        assert!(matches!(cli.command, Commands::Devtools { .. }));
    }

    #[test]
    fn a_port_out_of_range_is_refused() {
        assert!(try_parse(&["sbrs", "devtools", "--port", "70000"]).is_err());
    }

    #[test]
    fn devtools_launches_chromium_and_firefox_browsers() {
        let (path, use_chromium, name) = devtools_browser(None, None).expect("Chrome");
        assert!(path.is_none() && !use_chromium);
        assert_eq!(name, "Google Chrome");
        let (_, use_chromium, _) =
            devtools_browser(Some(Browser::Chromium), None).expect("Chromium");
        assert!(use_chromium);
        let (path, _, _) = devtools_browser(Some(Browser::Firefox), Some("/opt/edge"))
            .expect("an explicit binary wins");
        assert_eq!(path, Some(PathBuf::from("/opt/edge")));
        for other in [Browser::Safari, Browser::InternetExplorer] {
            let error = devtools_browser(Some(other), None).expect_err("unsupported");
            assert!(
                error
                    .to_string()
                    .contains("Safari and IE are not supported"),
                "{error}"
            );
        }
    }

    #[test]
    fn a_proxy_without_a_list_is_used_as_given() {
        assert_eq!(
            resolve_proxy(Some("host:1"), None).expect("no list"),
            Some("host:1".to_owned())
        );
        assert_eq!(resolve_proxy(None, None).expect("no proxy"), None);
    }
}

#[cfg(test)]
mod recorder_cli_tests {
    use super::*;

    fn parse(argv: &[&str]) -> Cli {
        try_parse_checked(argv).expect("the arguments parse")
    }

    #[test]
    fn mkrec_takes_a_file_and_starts_a_browser() {
        let cli = parse(&["sbrs", "mkrec", "new_test.rs"]);
        assert!(cli.command.launches_browser());
        // The page is the global --url, so mkrec does not refuse it.
        assert!(!cli.command.opens_own_url());
        match cli.command {
            Commands::Mkrec {
                file,
                overwrite,
                gherkin,
            } => {
                assert_eq!(file, "new_test.rs");
                assert!(!overwrite && !gherkin);
            }
            other => panic!("not mkrec: {other:?}"),
        }
        assert!(try_parse_checked(&["sbrs", "mkrec"]).is_err());
    }

    #[test]
    fn codegen_and_record_are_mkrec() {
        for name in ["mkrec", "codegen", "record"] {
            let cli = parse(&["sbrs", name, "t.rs", "--overwrite", "--gherkin"]);
            assert!(
                matches!(
                    cli.command,
                    Commands::Mkrec {
                        overwrite: true,
                        gherkin: true,
                        ..
                    }
                ),
                "{name}"
            );
        }
    }

    #[test]
    fn mkrec_uses_the_global_page_and_recorder_flags() {
        let cli = parse(&[
            "sbrs",
            "mkrec",
            "t.rs",
            "--url",
            "example.test",
            "--ee",
            "--rec-script",
            "--rec-gherkin",
            "--edge",
            "--uc",
        ]);
        assert_eq!(cli.start_page.as_deref(), Some("example.test"));
        assert!(cli.esc_end && cli.recorder.rec_script && cli.recorder.rec_gherkin && cli.uc);
        assert!(!cli.recorder.rec && !cli.recorder.rec_print && !cli.recorder.rec_sleep);
    }

    #[test]
    fn the_recorder_flags_go_before_any_command() {
        let cli = parse(&["sbrs", "--rec", "--rec-print", "--rec-sleep", "test"]);
        assert!(cli.recorder.rec && cli.recorder.rec_print && cli.recorder.rec_sleep);
        for spelling in ["--recorder", "--record", "--codegen"] {
            assert!(
                parse(&["sbrs", spelling, "test"]).recorder.rec,
                "{spelling}"
            );
        }
        assert!(
            parse(&["sbrs", "--rec-gherkin", "test"])
                .recorder
                .rec_gherkin
        );
        assert!(
            parse(&["sbrs", "--record-sleep", "test"])
                .recorder
                .rec_sleep
        );
    }

    #[test]
    fn export_recording_and_the_live_record_form_are_gone() {
        assert!(try_parse_checked(&["sbrs", "export-recording", "a.json"]).is_err());
        // `record` is the mkrec alias, so its argument is a file name now.
        assert!(matches!(
            parse(&["sbrs", "record", "https://x.test/"]).command,
            Commands::Mkrec { .. }
        ));
        assert!(try_parse_checked(&["sbrs", "mkrec", "t.rs", "--duration", "5"]).is_err());
    }

    #[test]
    fn the_recorder_is_a_terminal_app_that_starts_no_browser() {
        let cli = parse(&["sbrs", "recorder"]);

        assert!(matches!(cli.command, Commands::Recorder));
        assert!(!cli.command.launches_browser());
        assert!(!cli.command.opens_own_url() && !cli.command.needs_page());
        assert!(try_parse_checked(&["sbrs", "recorder", "extra"]).is_err());
    }

    #[test]
    fn the_recorder_takes_the_options_that_fill_in_its_form() {
        let after = parse(&[
            "sbrs",
            "recorder",
            "--url",
            "example.test",
            "--browser",
            "brave",
            "--uc",
            "--ee",
            "--rec-gherkin",
        ]);
        assert_eq!(after.start_page.as_deref(), Some("example.test"));
        assert!(matches!(after.browser, Some(BrowserArg::Brave)));
        assert!(after.uc && after.esc_end && after.recorder.rec_gherkin);

        let before = parse(&["sbrs", "--cdp", "--rec-sb-cdp", "recorder"]);
        assert!(before.cdp && before.rec_sb_cdp);
    }

    #[test]
    fn the_command_lines_the_recorder_app_starts_are_accepted() {
        // The list of every flag the app can add to `mkrec` is pinned by the
        // tests of `recorder_tui`; here the parser takes it.
        let record = parse(&[
            "sbrs",
            "mkrec",
            "new_recording.rs",
            "--url=https://seleniumbase.io/demo_page",
            "--headed",
            "--browser=brave",
            "--uc",
            "--ee",
            "--rec-script",
            "--overwrite",
            "--gherkin",
        ]);
        assert!(matches!(
            record.command,
            Commands::Mkrec {
                overwrite: true,
                gherkin: true,
                ..
            }
        ));
        assert_eq!(
            record.start_page.as_deref(),
            Some("https://seleniumbase.io/demo_page")
        );
        assert!(record.headed && record.uc && record.esc_end && record.recorder.rec_script);
        assert!(matches!(record.browser, Some(BrowserArg::Brave)));

        let cdp = parse(&[
            "sbrs",
            "mkrec",
            "x.rs",
            "--url=https://example.test",
            "--headed",
            "--browser=chrome",
            "--rec-sb-cdp",
        ]);
        assert!(cdp.rec_sb_cdp && !cdp.uc);

        let replay = parse(&[
            "sbrs",
            "replay",
            "recordings/x_rec.json",
            "--headed",
            "--browser=chrome",
            "--uc",
            "--demo",
        ]);
        assert!(matches!(replay.command, Commands::Replay { .. }));
        assert!(replay.headed && replay.uc);
    }
}

#[cfg(test)]
mod plugin_cli_tests {
    use super::*;

    fn try_parse(argv: &[&str]) -> Result<Cli, String> {
        try_parse_checked(argv)
    }

    fn parse(argv: &[&str]) -> Cli {
        try_parse(argv).expect("the arguments parse")
    }

    #[test]
    fn the_plugin_options_repeat_and_come_before_the_command() {
        let cli = parse(&[
            "sbrs",
            "--plugin",
            "shield",
            "--plugin-opt",
            r#"shield.level="strict""#,
            "--plugin",
            "block-resources",
            "--plugin-opt",
            r#"block-resources.preset="media""#,
            "open",
            "https://example.test/",
        ]);

        assert_eq!(cli.plugin_flags.plugin, ["shield", "block-resources"]);
        assert_eq!(
            cli.plugin_opt,
            [
                r#"shield.level="strict""#,
                r#"block-resources.preset="media""#
            ]
        );
        assert!(matches!(cli.command, Commands::Open { .. }));
        assert!(parse(&["sbrs", "open", "x"]).plugin_flags.plugin.is_empty());
        assert!(parse(&["sbrs", "open", "x"]).start_page.is_none());
        assert!(parse(&["sbrs", "open", "x"]).plugin_opt.is_empty());
    }

    /// Python's `--start-page`, under each of its names, is the page a command acts on;
    /// like the other global options it goes before the command, or after it.
    #[test]
    fn the_start_page_goes_before_the_command_under_any_of_its_names() {
        for flag in ["--start-page", "--url", "--start_page"] {
            let cli = parse(&["sbrs", flag, "https://example.test/", "title"]);
            assert_eq!(
                cli.start_page.as_deref(),
                Some("https://example.test/"),
                "{flag}"
            );
        }
        // The option is global, so after the command is just as good.
        let cli = parse(&["sbrs", "title", "--url", "https://example.test/"]);
        assert_eq!(cli.start_page.as_deref(), Some("https://example.test/"));
    }

    #[test]
    fn a_plugin_option_after_the_command_is_global_like_the_other_options() {
        let cli = try_parse(&["sbrs", "open", "x", "--plugin", "shield"]).expect("accepted");
        assert_eq!(cli.plugin_flags.plugin, ["shield"]);
        let cli = try_parse(&["sbrs", "open", "x", "--plugin-opt", "a.b=1"]).expect("accepted");
        assert_eq!(cli.plugin_opt, ["a.b=1"]);
        assert!(
            try_parse(&["sbrs", "--plugin"]).is_err(),
            "a name is required"
        );
    }

    #[test]
    fn the_plugin_commands_are_list_and_info_with_a_name() {
        let list = parse(&["sbrs", "plugin", "list"]);
        assert!(matches!(
            list.command,
            Commands::Plugin(PluginArgs {
                command: PluginCommand::List
            })
        ));

        let info = parse(&["sbrs", "--plugin", "shield", "plugin", "info", "shield"]);
        assert_eq!(info.plugin_flags.plugin, ["shield"]);
        let Commands::Plugin(PluginArgs {
            command: PluginCommand::Info(info),
        }) = info.command
        else {
            panic!("not plugin info");
        };
        assert_eq!(info.name, "shield");
    }

    #[test]
    fn the_plugin_command_supports_lifecycle_subcommands() {
        let install = parse(&["sbrs", "plugin", "install", "./local-plug", "--force"]);
        let Commands::Plugin(PluginArgs {
            command: PluginCommand::Install(args),
        }) = install.command
        else {
            panic!("not plugin install");
        };
        assert_eq!(args.source, "./local-plug");
        assert!(args.force);

        for sub in [
            &["sbrs", "plugin", "ls"][..],
            &["sbrs", "plugin", "search", "owasp"],
            &["sbrs", "plugin", "upgrade"],
            &["sbrs", "plugin", "enable", "shield"],
            &["sbrs", "plugin", "disable", "shield"],
            &["sbrs", "plugin", "uninstall", "demo"],
            &["sbrs", "plugin", "directory"],
            &["sbrs", "plugin", "verify"],
            &["sbrs", "plugin", "verify", "shield", "--json"],
            &["sbrs", "plugin", "sync"],
            &["sbrs", "plugin", "sync", "--prune", "--json"],
            &["sbrs", "plugin", "audit"],
            &["sbrs", "plugin", "audit", "--all", "--json"],
            &["sbrs", "--no-plugins", "open", "https://example.test/"],
            &["sbrs", "--plugins-dir", "/tmp/plugins", "plugin", "list"],
        ] {
            assert!(try_parse(sub).is_ok(), "{sub:?} failed");
        }

        let no_plugins = parse(&["sbrs", "--no-plugins", "plugin", "list"]);
        assert!(no_plugins.plugin_flags.no_plugins);

        let custom_dir = parse(&[
            "sbrs",
            "--plugins-dir",
            "/tmp/my-plugins",
            "plugin",
            "directory",
        ]);
        assert_eq!(
            custom_dir.plugin_flags.plugins_dir.as_deref(),
            Some(Path::new("/tmp/my-plugins"))
        );
    }

    #[test]
    fn the_plugin_commands_need_their_subcommand_and_their_name() {
        for argv in [
            &["sbrs", "plugin"][..],
            &["sbrs", "plugin", "info"],
            // `plugin remove shield` parses: the catch-all takes it and the plugin catalog refuses it
            // (`cli_plugins.rs`: a_name_that_is_no_task_is_an_unknown_command_of_plugin).
            &["sbrs", "plugin", "list", "extra"],
        ] {
            assert!(try_parse(argv).is_err(), "{argv:?} was accepted");
        }
    }

    #[test]
    fn plugin_run_takes_a_name_an_input_and_an_output() {
        let cli = parse(&[
            "sbrs",
            "plugin",
            "run",
            "crawler",
            "--input",
            "-",
            "--out",
            "found.jsonl",
            "--plugin",
            "shield",
        ]);
        // The plugin options are global, so they stay valid after the subcommand.
        assert_eq!(cli.plugin_flags.plugin, ["shield"]);
        let Commands::Plugin(PluginArgs {
            command: PluginCommand::Run(run),
        }) = cli.command
        else {
            panic!("not plugin run");
        };
        assert_eq!(run.name, "crawler");
        assert_eq!(run.input.as_deref(), Some("-"));
        assert_eq!(run.out, Some(PathBuf::from("found.jsonl")));

        let bare = parse(&["sbrs", "plugin", "run", "batcher"]);
        let Commands::Plugin(PluginArgs {
            command: PluginCommand::Run(run),
        }) = bare.command
        else {
            panic!("not plugin run");
        };
        assert_eq!((run.input, run.out), (None, None));

        for argv in [
            &["sbrs", "plugin", "run"][..],
            &["sbrs", "plugin", "run", "a", "b"],
        ] {
            assert!(try_parse(argv).is_err(), "{argv:?} was accepted");
        }
    }

    #[test]
    fn trace_show_takes_a_folder_and_print() {
        let Commands::Trace(TraceArgs {
            command: TraceCommand::Show(show),
        }) = parse(&["sbrs", "trace", "show", "traces/run", "--print"]).command
        else {
            panic!("not `trace show`");
        };
        assert_eq!(show.folder, PathBuf::from("traces/run"));
        assert!(show.print);
        assert!(
            !parse(&["sbrs", "trace", "show", "traces/run"])
                .command
                .launches_browser()
        );
        for argv in [&["sbrs", "trace"][..], &["sbrs", "trace", "show"]] {
            assert!(try_parse(argv).is_err(), "{argv:?} was accepted");
        }
    }

    #[test]
    fn only_the_commands_that_start_a_browser_check_and_get_the_plugins() {
        let launches = |argv: &[&str]| parse(argv).command.launches_browser();

        assert!(launches(&["sbrs", "open", "x"]));
        assert!(launches(&["sbrs", "title"]));
        assert!(launches(&["sbrs", "mkrec", "x.rs"]));
        assert!(launches(&["sbrs", "run-scenario", "--file", "s.json"]));
        for argv in [
            &["sbrs", "doctor"][..],
            &["sbrs", "version"],
            &["sbrs", "devtools"],
            &["sbrs", "test"],
            &["sbrs", "plugin", "list"],
            &["sbrs", "completions", "bash"],
            &["sbrs", "install", "chromedriver"],
            &["sbrs", "mkfile", "tests/a.rs"],
            &["sbrs", "trace", "show", "traces/run"],
        ] {
            assert!(!launches(argv), "{argv:?} starts no BaseCase browser");
        }
    }
}

#[cfg(test)]
mod strict_cli_tests {
    use super::*;

    fn refused(argv: &[&str]) -> String {
        try_parse_checked(argv).expect_err(&format!("{argv:?} was accepted"))
    }

    /// What the parser alone, with no [`strict::check`] before it, makes of `argv` (the
    /// program name first): whether it takes the command line, and whether it answers it as
    /// a request for help.
    fn parser_alone(argv: &[&str]) -> (bool, bool) {
        let argv: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsStr::new).collect();
        match Cli::parse_from_argv(&argv) {
            Ok(_) => (true, false),
            Err(error) => (false, failure::is_request(&error)),
        }
    }

    /// Why `strict` exists: usage 7.2 still takes every command line the three rules of
    /// `strict` refuse. A scalar flag given twice keeps the last value (`args_override_self =
    /// false` is a setting of one command, and no attribute puts it on an inline variant of
    /// `Commands`), `--headless=false` is accepted by a `bool_value` switch where clap
    /// refused it, and `help nosuch` is answered with the page of the last command it
    /// names. When one of these assertions fails after an upgrade, usage has taken over the
    /// rule: delete that rule from `strict.rs`; the tests around this one then hold usage
    /// to it.
    #[test]
    fn usage_still_takes_what_the_rules_of_strict_refuse() {
        for argv in [
            &["sbrs", "text", "--css", "a", "--css", "b"][..],
            &[
                "sbrs",
                "wait-for-text",
                "--css",
                "a",
                "--text",
                "t",
                "--text",
                "u",
            ],
            &["sbrs", "--headless", "title", "--headless"],
            &["sbrs", "--headless=false", "open", "x"],
            &["sbrs", "--headless=true", "open", "x"],
            &["sbrs", "mkdir", "d", "--force=true"],
        ] {
            assert_eq!(
                parser_alone(argv),
                (true, false),
                "{argv:?}: usage now refuses it itself"
            );
        }
        for argv in [
            &["sbrs", "help", "nosuch"][..],
            &["sbrs", "help", "plugin", "nosuch"],
        ] {
            assert_eq!(
                parser_alone(argv),
                (false, true),
                "{argv:?}: usage now refuses it itself"
            );
        }
    }

    /// The result of [`strict::check`] alone, for the command line without the program name.
    fn checked(words: &[&str]) -> Result<(), String> {
        let words: Vec<&std::ffi::OsStr> = words.iter().map(std::ffi::OsStr::new).collect();
        strict::check(Cli::spec(), Cli::command(), &words)
            .map_err(|error| Cli::render_failure(&words, &error))
    }

    #[test]
    fn a_value_written_after_a_switch_is_refused_whatever_it_is() {
        for argv in [
            &["sbrs", "--headless=false", "open", "x"][..],
            &["sbrs", "--headless=true", "open", "x"],
            &["sbrs", "--headed=true", "open", "x"],
            &["sbrs", "--headless=", "open", "x"],
            &["sbrs", "--headless=0", "open", "x"],
            &["sbrs", "--cdp=yes", "open", "x"],
            &["sbrs", "--uc=1", "version"],
            &["sbrs", "devtools", "--json=true"],
            &["sbrs", "mkdir", "d", "--force=false"],
        ] {
            let error = refused(argv);
            assert!(error.contains("takes no value"), "{argv:?}: {error}");
        }
        // A global switch after the command is no flag of the command: refused either way.
        refused(&["sbrs", "open", "x", "--headless=true"]);
    }

    #[test]
    fn a_switch_without_a_value_is_on() {
        let cli = try_parse_checked(&["sbrs", "--headless", "--uc", "open", "x"]).expect("parses");
        assert!(cli.headless && cli.uc);
    }

    #[test]
    fn a_scalar_flag_given_twice_to_a_subcommand_is_refused() {
        for argv in [
            &["sbrs", "text", "--css", "a", "--css", "b"][..],
            &[
                "sbrs",
                "wait-for-text",
                "--css",
                "a",
                "--text",
                "t",
                "--text",
                "u",
            ],
            &["sbrs", "mkfile", "f.rs", "--url", "a", "--url", "b"],
            &["sbrs", "mkdir", "d", "--force", "--force"],
            &["sbrs", "mkdir", "d", "-b", "--basic"],
            &["sbrs", "import-python", "f.py", "-o", "a", "--output", "b"],
            &["sbrs", "devtools", "--port", "1", "--port", "2"],
            &[
                "sbrs",
                "download-file",
                "u",
                "--timeout",
                "1",
                "--timeout",
                "2",
            ],
        ] {
            let error = refused(argv);
            assert!(error.contains("multiple times"), "{argv:?}: {error}");
        }
    }

    /// The check is for the commands whose own declaration lets the last value win, which
    /// is every inline variant of `Commands`. Whatever flags they have now or get later,
    /// each one that is not a collection or a counter is refused when it is given twice.
    #[test]
    fn every_scalar_flag_of_every_command_is_refused_when_given_twice() {
        use usage::spec::CommandMeta;

        fn walk(
            meta: &CommandMeta<'_>,
            path: &mut Vec<String>,
            refused: &mut usize,
            failures: &mut Vec<String>,
        ) {
            // The root and the `Args` structs refuse a repeat themselves.
            if !path.is_empty() && meta.args_override_self() {
                for flag_meta in meta.flags() {
                    let flag = flag_meta.flag();
                    if flag_meta.builtin()
                        || flag.action() != usage::ArgAction::Set
                        || flag_meta.repeatable()
                        || flag_meta.count()
                    {
                        continue;
                    }
                    let spelling = match (flag.longs().first(), flag.shorts().first()) {
                        (Some(long), _) => format!("--{long}"),
                        (None, Some(short)) => format!("-{}", char::from(*short)),
                        (None, None) => continue,
                    };
                    let mut words: Vec<&str> = path.iter().map(String::as_str).collect();
                    for _ in 0..2 {
                        words.push(&spelling);
                        if flag.takes_value() {
                            words.push("1");
                        }
                    }
                    match checked(&words) {
                        Err(error) if error.contains("multiple times") => *refused += 1,
                        other => failures.push(format!("{words:?}: {other:?}")),
                    }
                }
            }
            for sub in meta.subcommands() {
                path.push(sub.cmd().name.to_owned());
                walk(sub, path, refused, failures);
                path.pop();
            }
        }

        let (mut refused, mut failures) = (0, Vec::new());
        walk(
            Cli::spec().root,
            &mut Vec::new(),
            &mut refused,
            &mut failures,
        );
        assert!(refused > 40, "the walk found only {refused} flags");
        assert!(failures.is_empty(), "accepted twice: {failures:#?}");
    }

    #[test]
    fn a_flag_that_may_be_repeated_may_be_given_twice() {
        for argv in [
            &["sbrs", "deferred", "--assert", "a", "--assert", "b"][..],
            &["sbrs", "test", "--features", "a", "--features", "b"],
            &["sbrs", "--plugin", "a", "--plugin", "b", "open", "x"],
        ] {
            if let Err(error) = try_parse_checked(argv) {
                panic!("{argv:?}: {error}");
            }
        }
    }

    #[test]
    fn a_global_flag_given_before_and_after_the_command_is_a_repeat() {
        for argv in [
            &["sbrs", "--headless", "title", "--headless"][..],
            &["sbrs", "--proxy", "a:1", "title", "--proxy", "b:2"],
            &["sbrs", "--proxy", "a:1", "devtools", "--proxy", "b:2"],
            &["sbrs", "--url", "a", "title", "--start-page", "b"],
            &["sbrs", "--mobile", "title", "--mobile"],
            &["sbrs", "--save-screenshot", "title", "--save-screenshot"],
            &["sbrs", "title", "--headless", "--headless"],
        ] {
            let error = refused(argv);
            assert!(error.contains("multiple times"), "{argv:?}: {error}");
        }
    }

    #[test]
    fn a_global_flag_may_come_before_or_after_the_command() {
        let before = try_parse_checked(&["sbrs", "--proxy", "a:1", "devtools"]).expect("parses");
        assert_eq!(before.proxy.as_deref(), Some("a:1"));
        let after = try_parse_checked(&["sbrs", "devtools", "--proxy", "b:2"]).expect("parses");
        assert_eq!(after.proxy.as_deref(), Some("b:2"));
        // A flag that may be repeated is no repeat when it is written on both sides.
        for argv in [
            &["sbrs", "--plugin", "a", "open", "x", "--plugin", "b"][..],
            &["sbrs", "--headless", "open", "x", "--uc", "--plugin", "a"],
        ] {
            if let Err(error) = try_parse_checked(argv) {
                panic!("{argv:?}: {error}");
            }
        }
    }

    #[test]
    fn help_with_a_path_that_names_no_command_is_refused() {
        for words in [
            &["help", "nosuch"][..],
            &["help", "plugin", "nosuch"],
            &["help", "nosuch", "plugin"],
            &["help", "plugin", "info", "extra"],
            &["help", "nosuch", "--help"],
            // `mkdir` has no subcommands, so no `help` of its own.
            &["help", "mkdir", "help"],
            &["--headless", "help", "nosuch"],
        ] {
            let error = checked(words).expect_err(&format!("{words:?} was accepted"));
            assert!(
                error.contains("unrecognized subcommand"),
                "{words:?}: {error}"
            );
        }
    }

    #[test]
    fn help_with_a_path_of_commands_is_left_to_the_parser() {
        for words in [
            &["help"][..],
            &["help", "mkdir"],
            &["help", "new"],
            &["help", "plugin"],
            &["help", "plugin", "info"],
            &["--headless", "help", "plugin"],
            // The page of a command, asked for as the page of the page.
            &["help", "--help"],
            &["help", "help"],
            &["help", "plugin", "help"],
            &["help", "mkdir", "--help"],
            &["help", "plugin", "info", "-h"],
        ] {
            assert_eq!(checked(words), Ok(()), "{words:?}");
        }
    }

    #[test]
    fn a_value_written_after_help_or_the_version_is_refused() {
        for words in [
            &["--help=false"][..],
            &["--help="],
            &["mkdir", "--help=1"],
            &["--version=1"],
            &["--headless", "--version=true"],
        ] {
            let error = checked(words).expect_err(&format!("{words:?} was accepted"));
            assert!(error.contains("takes no value"), "{words:?}: {error}");
        }
        // The first request answers: nothing after it is read.
        for words in [&["-h", "--help=1"][..], &["--help", "--version=1"]] {
            assert_eq!(checked(words), Ok(()), "{words:?}");
        }
    }

    #[test]
    fn a_request_for_help_or_the_version_ends_the_check() {
        for words in [
            &["mkdir", "--help", "--force", "--force"][..],
            &["mkdir", "--help", "--force=2"],
            &["--version", "--headless=true"],
            &["mkdir", "-h", "--force=1"],
        ] {
            assert_eq!(checked(words), Ok(()), "{words:?}");
        }
    }

    #[test]
    fn what_the_check_does_not_cover_is_left_to_the_parser() {
        for words in [
            &[][..],
            &["nosuch"],
            &["--nosuch"],
            &["open"],
            &["__complete_word__", "--shell", "bash"],
        ] {
            assert_eq!(checked(words), Ok(()), "{words:?}");
        }
    }
}

#[cfg(test)]
mod usage_spec_tests {
    use super::*;

    /// The check in `strict` holds every command to the rule of the root.
    #[test]
    fn the_root_refuses_a_flag_given_twice() {
        assert!(!Cli::spec().root.args_override_self());
    }

    /// The check in `strict` can see a value written after a switch only when the switch is
    /// declared `bool_value`: without it the parser drops the value before anything can look
    /// at it.
    #[test]
    fn every_switch_is_declared_bool_value() {
        /// A member of an `ArgGroup` (the language and syntax flags of `mkfile`) cannot be
        /// declared `bool_value` in usage 7.2, so it is not held to the rule.
        fn group_member(flag: usage::FlagRef<'_>) -> bool {
            flag.longs().any(|long| {
                args::language::LONGS.contains(&long)
                    || args::generators::SYNTAX_LONGS.contains(&long)
            })
        }

        fn walk(command: &usage::Command<'_>, path: &str, undeclared: &mut Vec<String>) -> usize {
            let mut switches = 0;
            for flag in command.flags() {
                if flag.takes_value()
                    || flag.action() != usage::ArgAction::Set
                    || group_member(flag)
                {
                    continue;
                }
                switches += 1;
                if !flag.bool_value() {
                    undeclared.push(format!(
                        "{path} --{}",
                        flag.longs().first().unwrap_or(flag.name())
                    ));
                }
            }
            for sub in command.subcommands {
                switches += walk(sub, &format!("{path} {}", sub.name), undeclared);
            }
            switches
        }
        let mut undeclared = Vec::new();
        let switches = walk(Cli::command(), "sbrs", &mut undeclared);
        assert!(switches > 10, "the walk found only {switches} switches");
        assert!(
            undeclared.is_empty(),
            "declare as `bool_value`: {undeclared:?}"
        );
    }

    /// The spec states some defaults as literals, because a constant cannot be written
    /// into it; they have to be the constants the code uses.
    #[test]
    fn the_defaults_written_as_literals_are_the_constants_the_code_uses() {
        assert_eq!(DEFAULT_DEVTOOLS_PORT, 9222);
        assert_eq!(prompt::DEFAULT_FORMAT, "{browser} {major} {driver}");
    }

    /// The Fig spec is written from the same tables as the parser: the commands, their
    /// aliases, the flags with their short and long spellings, and the words a flag takes.
    #[test]
    fn the_fig_spec_lists_the_commands_flags_and_aliases_of_the_command_line() {
        let fig = fig::spec(Cli::spec());
        assert!(
            fig.starts_with("const completionSpec: Fig.Spec = {\n"),
            "{fig}"
        );
        assert!(fig.ends_with("export default completionSpec;\n"), "{fig}");
        for expected in [
            r#"name: ["install", "get"],"#,
            r#"name: ["mkfile", "new"],"#,
            r#"name: ["-a", "--agent"],"#,
            r#"name: ["--reuse-session", "--reuse_session", "--rs"],"#,
            r#"name: "--webdriver","#,
            r#"suggestions: ["chrome", "chromium", "edge","#,
            r#"isRequired: true,"#,
            r#"template: "filepaths","#,
            r#"template: "folders","#,
            r#"isPersistent: true,"#,
            r#"name: ["-c", "--config"],"#,
            r#"requiresSeparator: true,"#,
        ] {
            assert!(fig.contains(expected), "{expected} in:\n{fig}");
        }
    }

    /// Every browser word the command line accepts reaches `SB_BROWSER` as it is spelled.
    #[test]
    fn a_browser_is_named_by_the_word_that_chooses_it() {
        use usage::spec::ValueEnum as _;
        for word in BrowserArg::CHOICES {
            let browser = BrowserArg::from_choice(word).expect("a listed word names a browser");
            assert_eq!(browser.name(), *word);
        }
        assert_eq!(BrowserArg::CHOICES.len(), 12);
    }

    /// The repository file `relative` against what the declarations generate. With
    /// `SB_UPDATE_COMPLETIONS` set the file is written instead of compared.
    #[cfg(not(feature = "turso"))]
    fn assert_generated(relative: &str, generated: &str) {
        // The files live at the repository root, two folders above this crate.
        let path = format!("{}/../../{relative}", env!("CARGO_MANIFEST_DIR"));
        if std::env::var_os("SB_UPDATE_COMPLETIONS").is_some() {
            std::fs::write(&path, generated).expect("write the generated file");
        } else {
            let committed = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(
                committed == generated,
                "{relative} is stale: run SB_UPDATE_COMPLETIONS=1 cargo test -p seleniumbase-rs-cli --bin sbrs usage_spec"
            );
        }
    }

    // The generated files describe the default build: `sbrs report` exists only with the
    // `turso` feature, so the three tests below skip a build that has it.

    /// `completions/sbrs.usage.kdl` is generated from the declarations. After
    /// changing the CLI, write it again (and the two files below) with
    /// `SB_UPDATE_COMPLETIONS=1 cargo test -p seleniumbase-rs-cli --bin sbrs usage_spec`.
    #[cfg(not(feature = "turso"))]
    #[test]
    fn the_committed_usage_spec_matches_the_cli() {
        // `sbrs completions usage` prints this file, which the binary embeds.
        let generated = Cli::to_kdl();
        assert_generated("completions/sbrs.usage.kdl", &generated);
        assert_generated("crates/cli/assets/sbrs.usage.kdl", &generated);
    }

    /// `docs/completions/fig-sbrs.ts` is `sbrs completions fig`, a Fig spec prepared for
    /// the withfig/autocomplete repository (its README explains how to submit it).
    #[cfg(not(feature = "turso"))]
    #[test]
    fn the_committed_fig_spec_matches_the_cli() {
        assert_generated("docs/completions/fig-sbrs.ts", &fig::spec(Cli::spec()));
    }

    /// `docs/ecosystem/cli/reference.mdx` is the usage spec rendered as a page of the Docs7
    /// site (`reference.rs`), so the reference lists what the parser accepts.
    #[cfg(not(feature = "turso"))]
    #[test]
    fn the_committed_cli_reference_matches_the_cli() {
        let spec: usage_lib::Spec = Cli::to_kdl().parse().expect("the usage spec parses");
        assert_generated(
            "docs/ecosystem/cli/reference.mdx",
            &reference::render(&spec),
        );
    }

    /// `man/man1/sbrs.1` is the usage spec rendered as a man page (`man.rs`), the page that
    /// `sbrs completions man` prints. `SB_UPDATE_COMPLETIONS=1` writes it again, like the files above.
    #[cfg(not(feature = "turso"))]
    #[test]
    fn the_committed_man_page_matches_the_cli() {
        let spec: usage_lib::Spec = Cli::to_kdl().parse().expect("the usage spec parses");
        let rendered = man::render(&spec);
        man::assert_current("man/man1/sbrs.1", &rendered);
        man::assert_current("crates/cli/assets/sbrs.1", &rendered);
    }
}

#[cfg(test)]
mod page_cli_tests {
    use super::*;

    fn parse(argv: &[&str]) -> Cli {
        try_parse_checked(argv).expect("the arguments parse")
    }

    fn refused(argv: &[&str]) -> String {
        try_parse_checked(argv).expect_err(&format!("{argv:?} was accepted"))
    }

    fn command(argv: &[&str]) -> Commands {
        parse(argv).command
    }

    /// `sbrs patch-chrome` keeps the copy in the folder of `--cache-dir`, else of
    /// `SB_PATCH_CACHE_DIR`, else of the user's cache. (The command itself needs a real
    /// Chrome binary, which a test cannot give it.)
    #[test]
    fn patch_chrome_takes_its_folder_from_the_flag_then_the_variable() {
        let flag = Some("from-the-flag".to_owned());
        let variable = Some("from-the-variable".to_owned());

        assert_eq!(
            patch_cache_dir(flag.clone(), variable.clone()),
            PathBuf::from("from-the-flag")
        );
        assert_eq!(
            patch_cache_dir(None, variable),
            PathBuf::from("from-the-variable")
        );
        assert_eq!(
            patch_cache_dir(None, None),
            dirs::cache_dir().unwrap_or_default()
        );
    }

    /// `--fix` is a switch. A value written after it is refused, like `--headless=false`.
    #[test]
    fn doctor_fix_is_a_switch() {
        match command(&["sbrs", "doctor", "--fix"]) {
            Commands::Doctor(args) => assert!(args.fix),
            _ => panic!("expected doctor"),
        }
        let error = refused(&["sbrs", "doctor", "--fix=false"]);
        assert!(error.contains("takes no value"), "{error}");
        match command(&["sbrs", "doctor"]) {
            Commands::Doctor(args) => {
                assert!(!args.fix);
                assert!(!args.warn_only);
            }
            _ => panic!("expected doctor"),
        }
    }

    /// Python's `--start-page`, under each of its names, is the page a command acts on; it
    /// goes before the command or after it, like the other global options.
    #[test]
    fn the_start_page_goes_before_or_after_the_command_under_any_of_its_names() {
        for flag in ["--start-page", "--url", "--start_page"] {
            let page = "https://example.test/";
            let before = parse(&["sbrs", flag, page, "title"]);
            assert_eq!(before.start_page.as_deref(), Some(page), "{flag} before");
            let after = parse(&["sbrs", "title", flag, page]);
            assert_eq!(after.start_page.as_deref(), Some(page), "{flag} after");
            let joined = format!("{flag}={page}");
            let equals = parse(&["sbrs", "text", "--css", "h1", &joined]);
            assert_eq!(equals.start_page.as_deref(), Some(page), "{joined}");
        }
        assert!(parse(&["sbrs", "title"]).start_page.is_none());
    }

    #[test]
    fn the_save_screenshot_switch_has_both_spellings_and_goes_anywhere() {
        for words in [
            &["sbrs", "--save-screenshot", "title"][..],
            &["sbrs", "--save_screenshot", "title"],
            &["sbrs", "title", "--save-screenshot"],
        ] {
            assert!(parse(words).save_screenshot, "{words:?}");
        }
        assert!(!parse(&["sbrs", "title"]).save_screenshot);
    }

    #[test]
    fn a_global_option_may_follow_the_command() {
        let cli = parse(&[
            "sbrs",
            "title",
            "--headless",
            "--browser",
            "chromium",
            "--proxy",
            "p:1",
        ]);
        assert!(cli.headless);
        assert_eq!(cli.browser, Some(BrowserArg::Chromium));
        assert_eq!(cli.proxy.as_deref(), Some("p:1"));
        let cli = parse(&["sbrs", "open", "x", "--plugin", "shield", "--plugin", "b"]);
        assert_eq!(cli.plugin_flags.plugin, ["shield", "b"]);
    }

    /// Every option of the root is a browser or session option for the command that
    /// follows it, so every one is accepted after the command too.
    #[test]
    fn every_root_option_is_global() {
        let spec: usage_lib::Spec = Cli::to_kdl().parse().expect("the usage spec parses");
        let mut checked = 0;
        for flag in &spec.cmd.flags {
            if flag
                .long
                .iter()
                .any(|long| long == "help" || long == "version")
            {
                continue;
            }
            assert!(flag.global, "--{} is not global", flag.long.join("/"));
            checked += 1;
        }
        assert!(checked > 20, "only {checked} root options found");
    }

    #[test]
    fn the_page_commands_that_a_fresh_browser_makes_useless_are_gone() {
        for name in [
            "go-back",
            "go-forward",
            "refresh",
            "switch-to-window",
            "switch-to-frame",
            "switch-to-default-content",
            "switch-to-parent-frame",
            "switch-to-newest-window",
            "switch-to-default-window",
            "open-new-window",
            "open-new-tab",
            "close-window",
            "set-window-position",
            "get-active-element-css",
            "throttle3g",
        ] {
            let error = refused(&["sbrs", name]);
            assert!(error.contains("unrecognized subcommand"), "{name}: {error}");
        }
        // `replay` runs a recording in a browser, so it takes a page of its own to act on.
        assert!(!parse(&["sbrs", "replay", "a.json"]).command.opens_no_page());
    }

    #[test]
    fn the_commands_that_act_on_a_page_need_one() {
        for argv in [
            &["sbrs", "text", "--css", "h1"][..],
            &["sbrs", "title"],
            &["sbrs", "screenshot"],
            &["sbrs", "save-source"],
            &["sbrs", "hover", "--css", "a"],
            &["sbrs", "accept-alert"],
            &["sbrs", "clear-cookies"],
            &["sbrs", "assert-title", "--text", "x"],
            &["sbrs", "uc-click", "--css", "a"],
        ] {
            assert!(command(argv).needs_page(), "{argv:?}");
        }
        for argv in [
            &["sbrs", "cdp", "--cmd", "Browser.getVersion"][..],
            &["sbrs", "open", "x"],
            &["sbrs", "smoke", "x"],
            &["sbrs", "version"],
            &["sbrs", "mkdir", "d"],
            &["sbrs", "run-scenario", "--file", "s.json"],
            &["sbrs", "test"],
        ] {
            assert!(!command(argv).needs_page(), "{argv:?}");
        }
    }

    #[test]
    fn only_the_commands_that_change_the_page_say_where_they_ended() {
        for argv in [
            &["sbrs", "click-partial-link-text", "--text", "a"][..],
            &["sbrs", "hover", "--css", "a"],
            &["sbrs", "human-click", "--css", "a"],
            &["sbrs", "add-text", "--css", "a", "--text", "b"],
        ] {
            assert!(command(argv).acts_on_page(), "{argv:?}");
        }
        for argv in [
            &["sbrs", "text", "--css", "h1"][..],
            &["sbrs", "screenshot"],
            &["sbrs", "assert-title", "--text", "x"],
            &["sbrs", "open", "x"],
        ] {
            assert!(!command(argv).acts_on_page(), "{argv:?}");
        }
    }

    #[test]
    fn a_command_is_named_as_it_is_typed() {
        for (argv, name) in [
            (&["sbrs", "text", "--css", "h1"][..], "text"),
            (&["sbrs", "uc-click", "--css", "a"], "uc-click"),
            (
                &["sbrs", "cdp-click-element", "--css", "a"],
                "cdp-click-element",
            ),
            (
                &["sbrs", "wait-for-ready-state-complete"],
                "wait-for-ready-state-complete",
            ),
            (&["sbrs", "cache-clear"], "cache-clear"),
        ] {
            assert_eq!(command_name(&command(argv)), name);
        }
    }

    #[test]
    fn a_page_command_without_a_page_is_refused_before_a_browser_starts() {
        let text_cmd = command(&["sbrs", "text", "--css", "h1"]);
        let error = check_page_arguments(&text_cmd, false, None, None).expect_err("no page");
        let message = error.to_string();
        assert!(message.contains("text acts on a page"), "{message}");
        assert!(
            message.contains("every sbrs command starts a fresh browser"),
            "{message}"
        );
        assert!(
            message.contains("sbrs --url https://example.com text"),
            "{message}"
        );

        // A start page from the command line, the environment or the settings file is a page.
        check_page_arguments(&text_cmd, true, Some("https://example.test/"), None)
            .expect("the flag");
        check_page_arguments(&text_cmd, false, Some("https://example.test/"), None)
            .expect("the environment or the file");
        // `cdp` needs none, and neither does a command that has a URL of its own.
        let cdp = command(&["sbrs", "cdp", "--cmd", "Browser.getVersion"]);
        check_page_arguments(&cdp, false, None, None).expect("cdp");
        let open = command(&["sbrs", "open", "https://example.test/"]);
        check_page_arguments(&open, false, None, None).expect("open");
    }

    #[test]
    fn a_command_that_changes_the_profile_needs_a_profile_to_keep() {
        for argv in [
            &["sbrs", "clear-cookies"][..],
            &["sbrs", "cache-clear"],
            &["sbrs", "clear-local-storage"],
            &["sbrs", "load-cookies", "--file", "c.json"],
            &[
                "sbrs",
                "set-local-storage-item",
                "--key",
                "k",
                "--value",
                "v",
            ],
            &["sbrs", "remove-local-storage-item", "--key", "k"],
        ] {
            let profile = command(argv);
            let page = Some("https://example.test/");
            let error = check_page_arguments(&profile, true, page, None).expect_err("no profile");
            let message = error.to_string();
            assert!(
                message.contains("changes the profile"),
                "{argv:?}: {message}"
            );
            assert!(
                message.contains("add --user-data-dir DIR"),
                "{argv:?}: {message}"
            );
            check_page_arguments(&profile, true, page, Some("/tmp/profile"))
                .unwrap_or_else(|error| panic!("{argv:?}: {error}"));
        }
    }

    #[test]
    fn a_command_with_a_url_of_its_own_refuses_a_start_page_from_the_command_line() {
        for argv in [
            &["sbrs", "open", "https://example.test/"][..],
            &["sbrs", "smoke", "https://example.test/"],
            &["sbrs", "download-file", "https://example.test/f"],
        ] {
            let own = command(argv);
            let error = check_page_arguments(&own, true, Some("https://other.test/"), None)
                .expect_err("two pages");
            let message = error.to_string();
            assert!(message.contains("opens its own URL"), "{argv:?}: {message}");
            assert!(
                message.contains("leave out --start-page"),
                "{argv:?}: {message}"
            );
            // A page from the environment or the settings file is only a default.
            check_page_arguments(&own, false, Some("https://other.test/"), None)
                .unwrap_or_else(|error| panic!("{argv:?}: {error}"));
            assert!(own.opens_own_url(), "{argv:?}");
        }
    }

    #[test]
    fn select_option_requires_exactly_one_of_text_or_value_before_browser_launch() {
        let page = Some("https://example.test/");

        let neither = command(&["sbrs", "select-option", "--css", "select"]);
        let err = check_page_arguments(&neither, true, page, None).expect_err("neither flag");
        assert!(err.to_string().contains("--text or --value"), "{err}");

        let both = command(&[
            "sbrs",
            "select-option",
            "--css",
            "select",
            "--text",
            "One",
            "--value",
            "1",
        ]);
        let err = check_page_arguments(&both, true, page, None).expect_err("both flags");
        assert!(err.to_string().contains("not both"), "{err}");

        let by_text = command(&["sbrs", "select-option", "--css", "select", "--text", "One"]);
        check_page_arguments(&by_text, true, page, None).expect("text only");

        let by_value = command(&["sbrs", "select-option", "--css", "select", "--value", "1"]);
        check_page_arguments(&by_value, true, page, None).expect("value only");
    }

    #[test]
    fn a_start_page_gets_a_scheme() {
        assert_eq!(
            start_page_url("https://example.test/a").expect("start page url should succeed"),
            "https://example.test/a"
        );
        assert_eq!(
            start_page_url("example.test").expect("start page url should succeed"),
            "https://example.test"
        );
        assert_eq!(
            start_page_url("about:blank").expect("start page url should succeed"),
            "about:blank"
        );
        assert_eq!(
            start_page_url("file:///tmp/a.html").expect("start page url should succeed"),
            "file:///tmp/a.html"
        );
        let here = std::env::current_dir().expect("read current directory");
        let local =
            start_page_url(&here.display().to_string()).expect("start page url should succeed");
        assert!(local.starts_with("file://"), "{local}");
    }

    #[test]
    fn firefox_with_fingerprint_enables_bidi_and_vivaldi_uses_cdp() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let config_path = dir.path().join("settings.toml");
        std::fs::write(&config_path, "").expect("write test file");
        let fingerprint_path = dir.path().join("fingerprint.json");
        std::fs::write(&fingerprint_path, "{}").expect("write test file");

        let firefox_args = parse(&[
            "sbrs",
            "--config",
            config_path.to_str().expect("convert to UTF-8 string"),
            "--browser",
            "firefox",
            "--fingerprint",
            fingerprint_path.to_str().expect("convert to UTF-8 string"),
            "open",
            "https://example.test/",
        ]);
        let firefox = prepare_browser_run(&firefox_args).expect("prepares Firefox fingerprint run");
        assert_eq!(firefox.config.browser.kind, Browser::Firefox);
        assert_eq!(firefox.config.session.mode, Some(DriverMode::WebDriver));
        assert!(
            firefox.config.session.bidi,
            "Firefox --fingerprint must automatically enable WebDriver BiDi"
        );

        let vivaldi_args = parse(&[
            "sbrs",
            "--config",
            config_path.to_str().expect("convert to UTF-8 string"),
            "--browser",
            "vivaldi",
            "--fingerprint",
            fingerprint_path.to_str().expect("convert to UTF-8 string"),
            "open",
            "https://example.test/",
        ]);
        let vivaldi = prepare_browser_run(&vivaldi_args).expect("prepares Vivaldi fingerprint run");
        assert_eq!(vivaldi.config.browser.kind, Browser::Vivaldi);
        assert_eq!(vivaldi.config.session.mode, Some(DriverMode::Cdp));
    }

    #[test]
    fn drivers_subcommands_parse_and_do_not_launch_browsers() {
        for argv in [
            &["sbrs", "drivers", "list"][..],
            &["sbrs", "drivers", "ls", "--json", "--installed-only"],
            &[
                "sbrs",
                "--browser",
                "firefox",
                "drivers",
                "sync",
                "--dry-run",
            ],
            &["sbrs", "drivers", "clean", "--keep", "2", "--dry-run"],
            &["sbrs", "drivers", "clean", "--all"],
        ] {
            let cli = parse(argv);
            assert!(
                !cli.command.launches_browser(),
                "{argv:?} must not launch a browser"
            );
            assert!(
                !cli.command.needs_page(),
                "{argv:?} must not require a start page"
            );
        }
        assert!(try_parse_checked(&["sbrs", "drivers"]).is_err());
    }

    #[test]
    fn doctor_palette_respects_color_toggle() {
        let plain = DoctorPalette::with_color(false);
        assert_eq!(plain.heading("Browser binary"), "Browser binary");
        assert_eq!(plain.env_key("SB_BROWSER"), "SB_BROWSER");
        assert_eq!(plain.ok("Found"), "Found");
        assert!(!plain.err("Not found").contains('\x1b'));

        let colored = DoctorPalette::with_color(true);
        assert!(colored.heading("Browser binary").contains('\x1b'));
        assert!(colored.env_key("SB_BROWSER").contains('\x1b'));
        assert!(colored.ok("Found").contains('\x1b'));
        assert!(colored.err("Not found").contains('\x1b'));
        assert!(colored.hint("Hint").contains('\x1b'));
    }

    #[test]
    fn completions_install_flag_parses_and_resolves_standard_paths() {
        let cli = parse(&["sbrs", "completions", "zsh", "--install"]);
        assert!(matches!(
            cli.command,
            Commands::Completions {
                shell: CompletionFormat::Zsh,
                install: true
            }
        ));

        let home = Path::new("/tmp/fake-home");
        let cfg = Path::new("/tmp/fake-cfg");
        let data = Path::new("/tmp/fake-data");
        let brew = Path::new("/tmp/fake-brew/site-functions");

        assert_eq!(
            CompletionFormat::Zsh
                .install_path_in(home, Some(cfg), Some(data), Some(brew))
                .expect("install path in should succeed"),
            brew.join("_sbrs")
        );
        assert_eq!(
            CompletionFormat::Zsh
                .install_path_in(home, Some(cfg), Some(data), None)
                .expect("install path in should succeed"),
            data.join("zsh").join("site-functions").join("_sbrs")
        );
        assert_eq!(
            CompletionFormat::Bash
                .install_path_in(home, Some(cfg), Some(data), None)
                .expect("install path in should succeed"),
            data.join("bash-completion")
                .join("completions")
                .join("sbrs")
        );
        assert_eq!(
            CompletionFormat::Fish
                .install_path_in(home, Some(cfg), Some(data), None)
                .expect("install path in should succeed"),
            cfg.join("fish").join("completions").join("sbrs.fish")
        );
        assert_eq!(
            CompletionFormat::Warp
                .install_path_in(home, Some(cfg), Some(data), None)
                .expect("install path in should succeed"),
            home.join(".fig")
                .join("autocomplete")
                .join("src")
                .join("sbrs.ts")
        );
        assert_eq!(
            CompletionFormat::WarpWorkflows
                .install_path_in(home, Some(cfg), Some(data), None)
                .expect("install path in should succeed"),
            home.join(".warp").join("workflows").join("sbrs.yaml")
        );
        assert_eq!(
            CompletionFormat::Inshellisense
                .install_path_in(home, Some(cfg), Some(data), None)
                .expect("install path in should succeed"),
            home.join(".inshellisense").join("specs").join("sbrs.ts")
        );
        assert_eq!(
            CompletionFormat::InshellisenseJson
                .install_path_in(home, Some(cfg), Some(data), None)
                .expect("install path in should succeed"),
            home.join(".inshellisense").join("specs").join("sbrs.json")
        );
        assert_eq!(
            CompletionFormat::Man
                .install_path_in(home, Some(cfg), Some(data), None)
                .expect("install path in should succeed"),
            data.join("man").join("man1").join("sbrs.1")
        );
        assert!(
            CompletionFormat::McpSchema
                .install_path_in(home, Some(cfg), Some(data), None)
                .is_err()
        );
        assert!(
            CompletionFormat::McpRmcp
                .install_path_in(home, Some(cfg), Some(data), None)
                .is_err()
        );
        assert!(
            CompletionFormat::McpRustSdk
                .install_path_in(home, Some(cfg), Some(data), None)
                .is_err()
        );
    }
}

#[cfg(test)]
mod session_cli_tests {
    use super::*;
    use crate::args::session::{SessionArgs, SessionCommand};

    fn parse(argv: &[&str]) -> Cli {
        try_parse_checked(argv).expect("session arguments parse")
    }

    #[test]
    fn session_open_parses_url_name_port_json_and_global_headless() {
        let cli = parse(&[
            "sbrs",
            "session",
            "open",
            "https://example.com",
            "--name",
            "work",
            "--headless",
            "--port",
            "9223",
            "--json",
        ]);
        assert!(cli.headless);
        assert!(!cli.command.launches_browser());
        assert!(!cli.command.needs_page());
        let Commands::Session(SessionArgs {
            command: SessionCommand::Open(open),
        }) = cli.command
        else {
            panic!("expected session open");
        };
        assert_eq!(open.url, "https://example.com");
        assert_eq!(open.name.as_deref(), Some("work"));
        assert_eq!(open.port, Some(9223));
        assert!(open.json);

        let minimal = parse(&["sbrs", "--headless", "session", "open", "example.com"]);
        assert!(minimal.headless);
        let Commands::Session(SessionArgs {
            command: SessionCommand::Open(open),
        }) = minimal.command
        else {
            panic!("expected minimal session open");
        };
        assert_eq!(open.url, "example.com");
        assert_eq!(open.name, None);
        assert_eq!(open.port, None);
        assert!(!open.json);
    }

    #[test]
    fn session_list_snapshot_click_fill_eval_and_close_parse_all_flags() {
        let Commands::Session(SessionArgs {
            command: SessionCommand::List(list),
        }) = parse(&["sbrs", "session", "list", "--json", "--prune"]).command
        else {
            panic!("expected session list");
        };
        assert!(list.json && list.prune);

        let Commands::Session(SessionArgs {
            command: SessionCommand::Snapshot(snap),
        }) = parse(&[
            "sbrs", "session", "snapshot", "--name", "work", "--find", "Sign in", "--full",
            "--json",
        ])
        .command
        else {
            panic!("expected session snapshot");
        };
        assert_eq!(snap.name.as_deref(), Some("work"));
        assert_eq!(snap.find.as_deref(), Some("Sign in"));
        assert!(snap.full && snap.json);

        let Commands::Session(SessionArgs {
            command: SessionCommand::Click(click),
        }) = parse(&["sbrs", "session", "click", "e1", "--name", "work"]).command
        else {
            panic!("expected session click");
        };
        assert_eq!(click.selector, "e1");
        assert_eq!(click.name.as_deref(), Some("work"));

        let Commands::Session(SessionArgs {
            command: SessionCommand::Fill(fill),
        }) = parse(&[
            "sbrs",
            "session",
            "fill",
            "#email",
            "alice@example.com",
            "--name",
            "work",
        ])
        .command
        else {
            panic!("expected session fill");
        };
        assert_eq!(fill.selector, "#email");
        assert_eq!(fill.value, "alice@example.com");
        assert_eq!(fill.name.as_deref(), Some("work"));

        let Commands::Session(SessionArgs {
            command: SessionCommand::Eval(eval),
        }) = parse(&[
            "sbrs",
            "session",
            "eval",
            "document.title",
            "--name",
            "work",
            "--json",
        ])
        .command
        else {
            panic!("expected session eval");
        };
        assert_eq!(eval.expr, "document.title");
        assert_eq!(eval.name.as_deref(), Some("work"));
        assert!(eval.json);

        let Commands::Session(SessionArgs {
            command: SessionCommand::Close(close),
        }) = parse(&["sbrs", "session", "close", "--all", "--detach"]).command
        else {
            panic!("expected session close");
        };
        assert_eq!(close.name, None);
        assert!(close.all && close.detach);
    }

    #[test]
    fn session_rejects_invalid_invocations_and_conflicting_flags() {
        for argv in [
            &["sbrs", "session"][..],
            &["sbrs", "session", "open"],
            &[
                "sbrs",
                "session",
                "open",
                "https://example.com",
                "--port",
                "70000",
            ],
            &["sbrs", "session", "click"],
            &["sbrs", "session", "fill", "#email"],
            &["sbrs", "session", "eval"],
            &["sbrs", "session", "close", "--name", "work", "--all"],
            &["sbrs", "session", "list", "--json=true"],
            &["sbrs", "session", "snapshot", "--full=false"],
            &["sbrs", "session", "snapshot", "--name", "a", "--name", "b"],
        ] {
            assert!(
                try_parse_checked(argv).is_err(),
                "{argv:?} should have been rejected"
            );
        }
    }
}
