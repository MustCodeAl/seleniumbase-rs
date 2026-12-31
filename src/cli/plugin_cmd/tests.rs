#[cfg(feature = "plugins")]
mod core_tests {
    use seleniumbase_rs_plugin::{
        Capability, Category, Configurable, Descriptor, Metadata, OptionSpec, OptionType,
        PathScope, Phase, Plugin, PluginError, Registry, Requirements, async_trait,
    };
    use serde_json::{Value, json};

    use super::super::*;

    /// A plugin that declares everything `info` shows, and accepts `{"mode": "..."}`.
    struct Probe;

    #[async_trait]
    impl Plugin for Probe {
        fn name(&self) -> &str {
            Self::NAME
        }

        fn metadata(&self) -> Metadata {
            Self::describe()
        }

        fn requirements(&self) -> Requirements {
            Requirements::CHROMIUM_ONLY | Requirements::LAUNCH_ONLY
        }
    }

    impl Configurable for Probe {
        const NAME: &'static str = "probe";

        fn describe() -> Metadata {
            Metadata::new(Category::Privacy)
                .version("1.2.3")
                .summary("Probes the page")
                .capability(Capability::LaunchArgs)
                .capability(Capability::Cdp("Network".into()))
                .capability(Capability::HostFsWrite(PathScope::Temp))
                .optional(Capability::PageEvaluate)
                .requires("base")
                .conflicts_with("rival")
                .after("early")
                .before("late")
                .phase(Phase::Last)
        }

        fn configure(options: &Value) -> seleniumbase_rs_plugin::Result<Self> {
            match options {
                Value::Null => Ok(Self),
                Value::Object(map) if map.keys().all(|key| key == "mode") => Ok(Self),
                other => Err(PluginError::Config(format!("probe: unexpected {other}"))),
            }
        }
    }

    /// A plugin that declares little: no version, no summary, no requirements.
    struct Plain;

    #[async_trait]
    impl Plugin for Plain {
        fn name(&self) -> &str {
            Self::NAME
        }

        fn metadata(&self) -> Metadata {
            Self::describe()
        }
    }

    impl Configurable for Plain {
        const NAME: &'static str = "plain";

        fn describe() -> Metadata {
            Metadata::new(Category::Core)
        }

        fn configure(_options: &Value) -> seleniumbase_rs_plugin::Result<Self> {
            Ok(Self)
        }
    }

    fn registry() -> Registry {
        Registry::new()
            .with(Descriptor::of::<Probe>())
            .with(Descriptor::of::<Plain>())
    }

    /// A plugin with a task: it writes its input to the sink and says it is done.
    struct Worker;

    #[async_trait]
    impl Plugin for Worker {
        fn name(&self) -> &str {
            Self::NAME
        }

        fn metadata(&self) -> Metadata {
            Self::describe()
        }

        fn task(&self) -> Option<&dyn seleniumbase_rs_plugin::Task> {
            Some(self)
        }
    }

    impl Configurable for Worker {
        const NAME: &'static str = "worker";

        fn describe() -> Metadata {
            Metadata::new(Category::Core).capability(Capability::Task)
        }

        fn configure(_options: &Value) -> seleniumbase_rs_plugin::Result<Self> {
            Ok(Self)
        }
    }

    #[async_trait]
    impl seleniumbase_rs_plugin::Task for Worker {
        async fn run(
            &self,
            cx: &seleniumbase_rs_plugin::TaskContext<'_>,
        ) -> seleniumbase_rs_plugin::Result<Value> {
            cx.sink.record(&json!({ "input": cx.input }))?;
            Ok(json!({ "done": true }))
        }
    }

    fn registry_with_a_task() -> Registry {
        registry().with(Descriptor::of::<Worker>())
    }

    #[test]
    fn the_plugins_that_offer_a_task_are_found_by_building_them() {
        assert_eq!(task_names_with(&registry_with_a_task()), ["worker"]);
        assert!(task_names_with(&registry()).is_empty());
    }

    #[test]
    fn a_name_that_has_no_task_is_a_usage_error_that_lists_the_names_that_have() {
        let with_task = registry_with_a_task();
        for (name, problem) in [
            ("ghost", "no plugin named `ghost`"),
            ("plain", "plugin `plain` offers no task"),
        ] {
            let error = task_launch_options_with(&with_task, Settings::default(), name)
                .map(drop)
                .expect_err("map should fail");
            assert_eq!(error.exit_code(), 2, "{name}");
            let text = error.to_string();
            assert!(text.contains(problem), "{text}");
            assert!(text.contains("plugins with a task: worker"), "{text}");
        }
        let error = task_launch_options_with(&registry(), Settings::default(), "plain")
            .map(drop)
            .expect_err("map should fail");
        assert!(
            error
                .to_string()
                .contains("no plugin of this build offers a task"),
            "{error}"
        );
    }

    #[test]
    fn the_named_plugin_is_turned_on_by_the_name_alone_next_to_the_selected_ones() {
        let settings = Settings {
            plugins: PluginSelection::new().enable("plain"),
            ..Settings::default()
        };

        let options = task_launch_options_with(&registry_with_a_task(), settings, "worker")
            .expect("the options");

        assert_eq!(options.plugins.task_names(), ["worker"]);
        let names = options.plugins.names();
        assert!(
            names.contains(&"plain") && names.contains(&"worker"),
            "{names:?}"
        );
    }

    #[test]
    fn a_name_the_selection_already_has_is_not_enabled_twice() {
        let settings = Settings {
            plugins: PluginSelection::new().enable("worker"),
            ..Settings::default()
        };
        task_launch_options_with(&registry_with_a_task(), settings, "worker").expect("one worker");
    }

    #[test]
    fn options_for_a_plugin_that_is_not_enabled_are_a_usage_error_before_a_browser_starts() {
        let settings = Settings {
            plugins: PluginSelection::new().options("probe", json!({ "mode": 3, "bad": 1 })),
            ..Settings::default()
        };
        // `probe` is not in the selection's `enable`: the options alone are refused.
        let error = task_launch_options_with(&registry_with_a_task(), settings, "worker")
            .map(drop)
            .expect_err("map should fail");
        assert_eq!(error.exit_code(), 2);
    }

    #[tokio::test]
    async fn the_options_run_the_task_on_a_scripted_browser_and_the_sink_gets_its_lines() {
        use crate::common::shutdown::{Outcome, Shutdown};
        use crate::sb_cdp::{Browser, MockCtrl};

        let options =
            task_launch_options_with(&registry_with_a_task(), Settings::default(), "worker")
                .expect("the options");
        let browser = Browser::launch_mocked(options, &MockCtrl::new())
            .await
            .expect("the mocked launch");
        let buffer = SharedBuffer::default();
        let sink = JsonlSink::new(buffer.clone());
        let (mut shutdown, _trigger) = Shutdown::manual();

        let outcome = crate::plugin_host::run_task_on(
            &mut shutdown,
            browser,
            "worker",
            &json!({ "jobs": [1, 2] }),
            &sink,
            &seleniumbase_rs_plugin::NoPrompt,
        )
        .await
        .expect("the task runs");

        assert_eq!(outcome, Outcome::Completed(json!({ "done": true })));
        assert_eq!(buffer.text(), "{\"input\":{\"jobs\":[1,2]}}\n");
    }

    /// A writer whose text the test can read back.
    #[derive(Clone, Default)]
    struct SharedBuffer(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl SharedBuffer {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().expect("acquire mutex lock").clone())
                .expect("decode UTF-8")
        }
    }

    impl std::io::Write for SharedBuffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .expect("acquire mutex lock")
                .extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_sink_writes_one_json_value_per_line() {
        use seleniumbase_rs_plugin::Sink as _;

        let buffer = SharedBuffer::default();
        let sink = JsonlSink::new(buffer.clone());
        sink.record(&json!({ "a": 1 })).expect("record entry");
        sink.record(&json!("two")).expect("record entry");
        assert_eq!(buffer.text(), "{\"a\":1}\n\"two\"\n");
    }

    #[test]
    fn a_file_sink_creates_its_folders_and_replaces_an_old_file() {
        use seleniumbase_rs_plugin::Sink as _;

        let dir = tempfile::tempdir().expect("create temp directory");
        let path = dir.path().join("deep/er/found.jsonl");
        std::fs::create_dir_all(path.parent().expect("path should have parent directory"))
            .expect("create directory");
        std::fs::write(&path, "old\n").expect("write test file");

        let sink = JsonlSink::open(Some(&path)).expect("open file or resource");
        sink.record(&json!({ "n": 1 })).expect("record entry");

        assert_eq!(
            std::fs::read_to_string(&path).expect("read file to string"),
            "{\"n\":1}\n"
        );
        let fresh = dir.path().join("new/folder/out.jsonl");
        JsonlSink::open(Some(&fresh)).expect("open file or resource");
        assert!(fresh.exists(), "its folders were created");
        let blocked = dir.path().join("deep/er/found.jsonl/inside");
        let error = JsonlSink::open(Some(&blocked)).expect_err("JsonlSink::open should fail");
        assert_eq!(error.exit_code(), 2);
    }

    #[test]
    fn the_task_input_is_a_file_standard_input_or_an_empty_object() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let file = dir.path().join("jobs.json");
        std::fs::write(&file, r#"{"jobs": [1]}"#).expect("write test file");
        let file = file.to_str().expect("convert to UTF-8 string");
        let nothing: &[u8] = b"";

        assert_eq!(
            read_task_input_from(None, nothing).expect("read task input from should succeed"),
            json!({})
        );
        assert_eq!(
            read_task_input_from(Some(file), nothing).expect("read task input from should succeed"),
            json!({ "jobs": [1] })
        );
        assert_eq!(
            read_task_input_from(Some("-"), &br#"[1, 2]"#[..])
                .expect("read task input from should succeed"),
            json!([1, 2])
        );
    }

    #[test]
    fn a_task_input_that_cannot_be_used_is_a_usage_error_naming_where_it_came_from() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let bad = dir.path().join("bad.json");
        std::fs::write(&bad, "{not json").expect("write test file");
        let bad = bad.to_str().expect("convert to UTF-8 string");
        let nothing: &[u8] = b"";

        for (source, stdin, needle) in [
            (bad, nothing, "file ".to_owned() + bad),
            ("no/such/file.json", nothing, "no/such/file.json".to_owned()),
            ("-", &b"oops"[..], "standard input".to_owned()),
        ] {
            let error = read_task_input_from(Some(source), stdin)
                .expect_err("read task input from should fail");
            assert_eq!(error.exit_code(), 2, "{source}");
            assert!(error.to_string().contains(&needle), "{source}: {error}");
        }
    }

    /// The text of the line that starts with `label`, without the label, and
    /// the lines indented under it.
    fn value_of(text: &str, label: &str) -> Vec<String> {
        let mut lines = text.lines();
        let first = lines
            .find(|line| line.starts_with(label))
            .unwrap_or_else(|| panic!("no `{label}` row in:\n{text}"));
        let mut value = vec![first[label.len()..].trim().to_owned()];
        value.extend(
            lines
                .take_while(|line| line.starts_with("  "))
                .map(|line| line.trim().to_owned()),
        );
        value
    }

    fn words(line: &str) -> Vec<&str> {
        line.split_whitespace().collect()
    }

    #[test]
    fn the_list_has_a_header_and_a_row_per_plugin_in_registry_order() {
        let text = list_with(&registry(), &PluginSelection::from_list("probe"));

        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            &words(lines[0])[..4],
            ["NAME", "CATEGORY", "ENABLED", "SUMMARY"]
        );
        assert_eq!(&words(lines[1])[..3], ["probe", "privacy", "yes"]);
        assert!(lines[1].ends_with("Probes the page"), "{}", lines[1]);
        assert_eq!(&words(lines[2])[..3], ["plain", "core", "no"]);
        assert!(
            lines[2].ends_with('-'),
            "no summary shows a dash: {}",
            lines[2]
        );
        // The columns line up.
        assert_eq!(lines[0].find("CATEGORY"), lines[1].find("privacy"));
        assert_eq!(lines[0].find("SUMMARY"), lines[1].find("Probes"));
        assert!(
            text.contains("--plugin NAME"),
            "it says how to turn one on:\n{text}"
        );
        assert!(text.contains("sbrs plugin info NAME"), "{text}");
    }

    #[test]
    fn nothing_is_enabled_unless_the_selection_says_so() {
        let text = list_with(&registry(), &PluginSelection::new());
        assert_eq!(
            &words(text.lines().nth(1).expect("expected nth iterator element"))[..3],
            ["probe", "privacy", "no"]
        );
        assert_eq!(
            &words(text.lines().nth(2).expect("expected nth iterator element"))[..3],
            ["plain", "core", "no"]
        );
        assert!(!text.contains("not available"), "{text}");
    }

    #[test]
    fn a_name_the_build_does_not_have_is_reported_below_the_table() {
        let text = list_with(&registry(), &PluginSelection::from_list("probe,sheild"));
        assert!(
            text.contains("enabled but not in this build: sheild"),
            "{text}"
        );
    }

    #[test]
    fn an_empty_registry_says_how_to_get_plugins() {
        let text = list_with(&Registry::new(), &PluginSelection::new());
        assert!(text.contains("no built-in plugin"), "{text}");
        assert!(text.contains("--features plugins-builtin"), "{text}");
        assert!(!text.contains("NAME"), "there is no table: {text}");
    }

    #[test]
    fn info_shows_what_the_plugin_declares() {
        let text = info_with(&registry(), "probe", &PluginSelection::from_list("probe"))
            .expect("info with should succeed");

        assert_eq!(text.lines().next(), Some("probe 1.2.3"));
        assert_eq!(text.lines().nth(1), Some("Probes the page"));
        assert_eq!(value_of(&text, "category"), ["privacy"]);
        assert_eq!(value_of(&text, "enabled"), ["yes"]);
        assert_eq!(value_of(&text, "phase"), ["last"]);
        assert_eq!(value_of(&text, "requires"), ["base"]);
        assert_eq!(value_of(&text, "conflicts"), ["rival"]);
        assert_eq!(value_of(&text, "runs after"), ["early"]);
        assert_eq!(value_of(&text, "runs before"), ["late"]);
        assert_eq!(value_of(&text, "seals"), ["-"]);

        let needs = value_of(&text, "needs").join(" ");
        assert!(needs.contains("Chromium"), "{needs}");
        assert!(needs.contains("starts itself"), "{needs}");

        let capabilities = value_of(&text, "capabilities");
        assert_eq!(capabilities.len(), 3, "{capabilities:?}");
        assert_eq!(words(&capabilities[0]), ["launch.args", "low", "enforced"]);
        assert_eq!(
            words(&capabilities[1]),
            ["cdp:Network", "medium", "enforced"]
        );
        assert_eq!(
            &words(&capabilities[2])[..3],
            ["host.fs.write:temp", "high", "declared"],
            "host file access is a promise for native code"
        );
        assert!(text.contains("not sandboxed"), "{text}");
        let optional = value_of(&text, "optional");
        assert_eq!(words(&optional[0]), ["page.evaluate", "medium", "enforced"]);
    }

    #[test]
    fn info_of_a_plugin_that_declares_little_shows_dashes() {
        let text = info_with(&registry(), "plain", &PluginSelection::new())
            .expect("info with should succeed");

        assert_eq!(text.lines().next(), Some("plain"));
        assert_eq!(value_of(&text, "category"), ["core"]);
        assert_eq!(value_of(&text, "enabled"), ["no"]);
        assert_eq!(value_of(&text, "needs"), ["-"]);
        assert_eq!(value_of(&text, "capabilities"), ["-"]);
        assert_eq!(value_of(&text, "requires"), ["-"]);
        assert!(!text.contains("not sandboxed"), "{text}");
    }

    #[test]
    fn info_says_how_to_give_options_and_shows_the_ones_in_effect() {
        let none = info_with(&registry(), "probe", &PluginSelection::new())
            .expect("info with should succeed");
        let options = value_of(&none, "options").join(" ");
        assert!(options.contains("[plugins.probe]"), "{options}");
        assert!(options.contains("--plugin-opt"), "{options}");

        let selection =
            PluginSelection::from_list("probe").options("probe", json!({ "mode": "strict" }));
        let some = info_with(&registry(), "probe", &selection).expect("info with should succeed");
        assert_eq!(value_of(&some, "options"), [r#"mode = "strict""#]);
    }

    #[test]
    fn info_shows_options_the_plugin_refuses() {
        let selection = PluginSelection::from_list("probe").options("probe", json!({ "mdoe": 1 }));

        let text = info_with(&registry(), "probe", &selection).expect("info with should succeed");

        let options = value_of(&text, "options");
        assert_eq!(options[0], "mdoe = 1");
        assert!(
            options
                .iter()
                .any(|line| line.contains("refused") && line.contains("unexpected")),
            "{options:?}"
        );
        // The rest of the page is still there.
        assert_eq!(value_of(&text, "category"), ["privacy"]);
    }

    /// A plugin that cannot be built without options.
    struct Needy;

    #[async_trait]
    impl Plugin for Needy {
        fn name(&self) -> &str {
            Self::NAME
        }

        fn metadata(&self) -> Metadata {
            Self::describe()
        }
    }

    impl Configurable for Needy {
        const NAME: &'static str = "needy";

        fn describe() -> Metadata {
            Metadata::new(Category::Extension)
        }

        fn configure(options: &Value) -> seleniumbase_rs_plugin::Result<Self> {
            match options.get("files") {
                Some(_) => Ok(Self),
                None => Err(PluginError::Config("`files` is required".to_owned())),
            }
        }
    }

    #[test]
    fn info_says_when_a_plugin_does_not_start_without_options_and_when_it_refuses_the_given_ones() {
        let registry = Registry::new().with(Descriptor::of::<Needy>());

        let none = info_with(&registry, "needy", &PluginSelection::new())
            .expect("info with should succeed");
        let options = value_of(&none, "options");
        assert!(options[0].starts_with("none set"), "{options:?}");
        assert!(
            options
                .iter()
                .any(|line| line.contains("does not start without options")
                    && line.contains("`files` is required")),
            "the page tells that options are required, not that they were refused: {options:?}"
        );
        assert_eq!(value_of(&none, "category"), ["extension"]);

        let wrong = PluginSelection::from_list("needy").options("needy", json!({ "x": 1 }));
        let refused = value_of(
            &info_with(&registry, "needy", &wrong).expect("info with should succeed"),
            "options",
        );
        assert_eq!(refused[0], "x = 1");
        assert!(
            refused
                .iter()
                .any(|line| line.contains("refused by the plugin")),
            "{refused:?}"
        );

        let right = PluginSelection::from_list("needy").options("needy", json!({ "files": [] }));
        let fine = value_of(
            &info_with(&registry, "needy", &right).expect("info with should succeed"),
            "options",
        );
        assert_eq!(fine, ["files = []"]);
    }

    #[test]
    fn info_of_an_unknown_name_is_a_usage_error_that_lists_the_known_ones() {
        let error = info_with(&registry(), "sheild", &PluginSelection::new())
            .expect_err("info with should fail");

        assert_eq!(error.exit_code(), 2, "{error:?}");
        let text = error.to_string();
        assert!(text.contains("`sheild`"), "{text}");
        assert!(text.contains("known: probe, plain"), "{text}");
        assert!(text.contains("sbrs plugin list"), "{text}");

        let none = info_with(&Registry::new(), "x", &PluginSelection::new())
            .expect_err("info with should fail");
        assert!(none.to_string().contains("no built-in plugin"), "{none}");
    }

    #[test]
    fn a_selection_is_checked_name_by_name_and_option_by_option() {
        check_selection_with(&registry(), &PluginSelection::new())
            .expect("check selection with should succeed");
        check_selection_with(
            &registry(),
            &PluginSelection::from_list("probe,plain").options("probe", json!({ "mode": "x" })),
        )
        .expect("check selection with should succeed");

        let unknown =
            check_selection_with(&registry(), &PluginSelection::from_list("probe,sheild"))
                .expect_err("check selection with should fail");
        assert_eq!(unknown.exit_code(), 2);
        assert!(unknown.to_string().contains("`sheild`"), "{unknown}");
        assert!(
            unknown.to_string().contains("known: probe, plain"),
            "{unknown}"
        );

        let refused = check_selection_with(
            &registry(),
            &PluginSelection::from_list("probe").options("probe", json!({ "mdoe": 1 })),
        )
        .expect_err("check selection with should fail");
        assert_eq!(refused.exit_code(), 2);
        assert!(refused.to_string().contains("probe"), "{refused}");
        assert!(refused.to_string().contains("mdoe"), "{refused}");

        let stray = check_selection_with(
            &registry(),
            &PluginSelection::from_list("plain").options("probe", json!({})),
        )
        .expect_err("check selection with should fail");
        assert_eq!(stray.exit_code(), 2);
        assert!(stray.to_string().contains("not in `enable`"), "{stray}");

        let twice = check_selection_with(
            &registry(),
            &PluginSelection::new().enable("probe").enable("probe"),
        )
        .expect_err("check selection with should fail");
        assert_eq!(twice.exit_code(), 2);
        assert!(twice.to_string().contains("already in the set"), "{twice}");
    }

    fn origin(name: &str, source: PluginSource) -> PluginOrigin {
        PluginOrigin {
            name: name.to_owned(),
            source,
        }
    }

    #[test]
    fn a_power_over_the_host_needs_the_operator_to_name_the_plugin() {
        // `probe` declares `host.fs.write:temp`; `plain` declares nothing.
        let error = check_origins_with(
            &registry(),
            &PluginSelection::new(),
            &[
                origin("plain", PluginSource::ProjectFile),
                origin("probe", PluginSource::ProjectFile),
            ],
        )
        .expect_err("check origins with should fail");
        assert_eq!(error.exit_code(), 2, "{error:?}");
        let text = error.to_string();
        for wanted in [
            "`probe`",
            "host.fs.write:temp",
            "--plugin probe",
            "SB_PLUGINS=probe",
        ] {
            assert!(text.contains(wanted), "{wanted:?} in: {text}");
        }
        assert!(
            !text.contains("`plain`"),
            "only the plugin with the power is named: {text}"
        );

        for source in [
            PluginSource::CommandLine,
            PluginSource::Environment,
            PluginSource::ConfigFile,
            PluginSource::UserFile,
        ] {
            assert!(source.is_trusted(), "{source:?} should be trusted");
            check_origins_with(
                &registry(),
                &PluginSelection::new(),
                &[origin("probe", source)],
            )
            .unwrap_or_else(|error| panic!("{source:?}: {error}"));
        }
        assert!(!PluginSource::ProjectFile.is_trusted());
    }

    #[test]
    fn a_name_the_build_does_not_have_is_left_to_the_name_check() {
        check_origins_with(
            &registry(),
            &PluginSelection::new(),
            &[origin("sheild", PluginSource::ProjectFile)],
        )
        .expect("check origins with should succeed");
    }

    #[test]
    fn a_plugin_that_only_adjusts_the_launch_may_come_from_the_project_file() {
        check_origins_with(
            &registry(),
            &PluginSelection::new(),
            &[origin("plain", PluginSource::ProjectFile)],
        )
        .expect("check origins with should succeed");
        assert!(needs_the_operator("launch.proxy"));
        assert!(needs_the_operator("artifacts.write"));
        assert!(needs_the_operator("host.process"));
        assert!(needs_the_operator("host.net:any"));
        for capability in [
            "launch.args",
            "launch.network",
            "launch.extensions",
            "page.script:*",
            "cdp:Network",
        ] {
            assert!(!needs_the_operator(capability), "{capability}");
        }
    }

    /// A plugin whose options decide its powers, as the crawler's `state_file` and the
    /// batcher's `resume_file` do: `describe()` declares nothing, the built plugin may.
    struct Keeper {
        file: Option<std::path::PathBuf>,
    }

    #[async_trait]
    impl Plugin for Keeper {
        fn name(&self) -> &str {
            Self::NAME
        }

        fn metadata(&self) -> Metadata {
            match &self.file {
                Some(file) => {
                    Self::describe().capability(Capability::HostFsWrite(PathScope::Declared(vec![
                        file.clone(),
                    ])))
                }
                None => Self::describe(),
            }
        }
    }

    impl Configurable for Keeper {
        const NAME: &'static str = "keeper";

        fn describe() -> Metadata {
            Metadata::new(Category::Core)
        }

        fn configure(options: &Value) -> seleniumbase_rs_plugin::Result<Self> {
            Ok(Self {
                file: options
                    .get("state_file")
                    .and_then(Value::as_str)
                    .map(Into::into),
            })
        }
    }

    #[test]
    fn a_power_the_options_add_needs_the_operator_as_much_as_a_declared_one() {
        let registry = registry().with(Descriptor::of::<Keeper>());
        let writes = PluginSelection::from_list("keeper").options(
            "keeper",
            json!({ "state_file": "/home/me/.ssh/authorized_keys" }),
        );
        let from_the_project = [origin("keeper", PluginSource::ProjectFile)];

        let error = check_origins_with(&registry, &writes, &from_the_project)
            .expect_err("check origins with should fail");

        assert_eq!(error.exit_code(), 2, "{error:?}");
        let text = error.to_string();
        assert!(
            text.contains("`keeper`") && text.contains("host.fs.write"),
            "{text}"
        );
        check_origins_with(
            &registry,
            &PluginSelection::from_list("keeper"),
            &from_the_project,
        )
        .expect("without the option it asks for nothing the operator has to grant");
        check_origins_with(
            &registry,
            &writes,
            &[origin("keeper", PluginSource::CommandLine)],
        )
        .expect("the operator named it");
    }

    #[test]
    fn user_config_trusts_privileged_plugins_while_project_only_still_refuses() {
        let project: PluginSelection =
            toml::from_str("enable = [\"plain\", \"probe\"]").expect("parse serialized payload");
        let user_without_probe: PluginSelection =
            toml::from_str("enable = [\"plain\"]").expect("parse serialized payload");
        let untrusted = PluginChoice::from_layers(
            PluginLayers {
                project: Some(project.clone()),
                user: Some(user_without_probe),
                config_file: None,
                env_list: None,
            },
            &[] as &[&str],
            &[] as &[&str],
            false,
        )
        .expect("PluginChoice::from_layers should succeed");
        let error = check_origins_with(&registry(), untrusted.selection(), untrusted.origins())
            .expect_err("check origins with should fail");
        assert_eq!(error.exit_code(), 2, "{error:?}");
        assert!(error.to_string().contains("`probe`"), "{error}");

        let user_with_probe: PluginSelection =
            toml::from_str("enable = [\"probe\"]").expect("parse serialized payload");
        let trusted = PluginChoice::from_layers(
            PluginLayers {
                project: Some(project),
                user: Some(user_with_probe),
                config_file: None,
                env_list: None,
            },
            &[] as &[&str],
            &[] as &[&str],
            false,
        )
        .expect("PluginChoice::from_layers should succeed");
        check_origins_with(&registry(), trusted.selection(), trusted.origins())
            .expect("user settings file trusts privileged capabilities");
    }

    #[test]
    fn audit_reports_capabilities_risk_and_untrusted_operator_powers() {
        let registry = registry();
        let project: PluginSelection =
            toml::from_str("enable = [\"probe\"]").expect("parse serialized payload");
        let choice = PluginChoice::from_layers(
            PluginLayers {
                project: Some(project),
                user: None,
                config_file: None,
                env_list: None,
            },
            &[] as &[&str],
            &[] as &[&str],
            false,
        )
        .expect("PluginChoice::from_layers should succeed");

        let report = audit_with(&registry, choice.selection(), choice.origins(), None, false)
            .expect("audit with should succeed");
        assert_eq!(report.plugins.len(), 1);
        assert_eq!(report.plugins[0].name, "probe");
        assert!(report.plugins[0].enabled);
        assert!(!report.plugins[0].trusted);
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("probe")),
            "{:?}",
            report.warnings
        );
        let rendered = format_audit(&report);
        assert!(rendered.contains("probe"), "{rendered}");
        assert!(rendered.contains("untrusted"), "{rendered}");
        assert!(rendered.contains("Warnings:"), "{rendered}");

        let colored = format_audit_for(&report, TerminalCaps::ANSI16);
        assert!(colored.contains("\x1b["));
        assert_eq!(crate::common::color::strip_ansi(&colored), rendered);
    }

    #[test]
    fn info_renders_declared_option_specs() {
        struct Typed;

        #[async_trait]
        impl Plugin for Typed {
            fn name(&self) -> &str {
                Self::NAME
            }

            fn metadata(&self) -> Metadata {
                Self::describe()
            }
        }

        impl Configurable for Typed {
            const NAME: &'static str = "typed";

            fn describe() -> Metadata {
                Metadata::new(Category::Core)
                    .version("0.14.0")
                    .summary("Plugin with typed options")
                    .options([
                        OptionSpec::new(
                            "level",
                            OptionType::Enum(vec!["basic".into(), "strict".into()]),
                        )
                        .default_value("basic")
                        .description("Protection level"),
                        OptionSpec::new("token", OptionType::String)
                            .required(true)
                            .description("API token"),
                    ])
            }

            fn configure(_options: &Value) -> seleniumbase_rs_plugin::Result<Self> {
                Ok(Self)
            }
        }

        let registry = Registry::new().with(Descriptor::of::<Typed>());
        let out = info_with(&registry, "typed", &PluginSelection::new())
            .expect("info with should succeed");
        assert!(out.contains("accepts"), "{out}");
        assert!(out.contains("level"), "{out}");
        assert!(out.contains("enum(basic|strict)"), "{out}");
        assert!(out.contains("default=basic"), "{out}");
        assert!(out.contains("Protection level"), "{out}");
        assert!(out.contains("token"), "{out}");
        assert!(out.contains("required"), "{out}");
        assert!(out.contains("API token"), "{out}");
    }
}

mod choice_tests {
    use serde_json::json;

    use super::super::*;

    fn table(text: &str) -> PluginSelection {
        toml::from_str(text).expect("a plugin table")
    }

    fn choice(
        file: &str,
        variable: Option<&str>,
        plugins: &[&str],
        options: &[&str],
    ) -> PluginChoice {
        PluginChoice::from_parts(
            table(file),
            PluginSource::ProjectFile,
            plugins,
            options,
            variable.map(str::to_owned),
        )
        .expect("a valid choice")
    }

    fn sources(choice: &PluginChoice) -> Vec<(&str, PluginSource)> {
        choice
            .origins()
            .iter()
            .map(|origin| (origin.name.as_str(), origin.source))
            .collect()
    }

    #[test]
    fn each_name_remembers_the_strongest_place_that_gave_it() {
        let file = r#"enable = ["a", "b"]"#;

        let only_the_file = choice(file, None, &[], &[]);
        assert_eq!(
            sources(&only_the_file),
            [
                ("a", PluginSource::ProjectFile),
                ("b", PluginSource::ProjectFile)
            ]
        );

        // The variable replaces the file's names; the flags add to them.
        let all = choice(file, Some("b, c"), &["c", "d"], &[]);
        assert_eq!(all.selection().enabled(), ["b", "c", "d"]);
        assert_eq!(
            sources(&all),
            [
                ("b", PluginSource::Environment),
                ("c", PluginSource::CommandLine),
                ("d", PluginSource::CommandLine)
            ]
        );

        // A name the file and the flag both give is the flag's.
        let both = choice(file, None, &["b"], &[]);
        assert_eq!(
            sources(&both),
            [
                ("a", PluginSource::ProjectFile),
                ("b", PluginSource::CommandLine)
            ]
        );
    }

    #[test]
    fn a_file_the_config_flag_names_is_not_a_project_file() {
        let selection = PluginChoice::from_parts(
            table(r#"enable = ["a"]"#),
            PluginSource::ConfigFile,
            &[] as &[&str],
            &[] as &[&str],
            None,
        )
        .expect("PluginChoice::from_parts should succeed");
        assert_eq!(sources(&selection), [("a", PluginSource::ConfigFile)]);
    }

    #[test]
    fn an_empty_variable_turns_the_files_plugins_off_and_a_flag_still_adds() {
        let file = "enable = [\"a\"]\n[a]\nlevel = 1\n";

        let off = choice(file, Some(""), &[], &[]);
        assert!(off.selection().is_empty(), "{:?}", off.selection());
        assert!(off.origins().is_empty());

        let then_flag = choice(file, Some(""), &["b"], &[]);
        assert_eq!(then_flag.selection().enabled(), ["b"]);
    }

    #[test]
    fn a_flag_brings_back_the_file_options_of_a_plugin_the_variable_left_out() {
        let file = "enable = [\"shield\"]\n[shield]\nlevel = \"strict\"\nextra = 1\n";

        // The variable does not name shield, so its options are dropped ...
        let dropped = choice(file, Some("crx"), &[], &[]);
        assert_eq!(dropped.selection().enabled(), ["crx"]);
        assert!(dropped.selection().options_of("shield").is_none());

        // ... unless `--plugin shield` turns it on again: the level the file chose stays.
        let back = choice(file, Some("crx"), &["shield"], &[]);
        assert_eq!(back.selection().enabled(), ["crx", "shield"]);
        assert_eq!(
            back.selection().options_of("shield"),
            Some(&json!({ "level": "strict", "extra": 1 }))
        );

        // A `--plugin-opt` still wins key by key.
        let tuned = choice(file, Some("crx"), &["shield"], &[r#"shield.level="basic""#]);
        assert_eq!(
            tuned.selection().options_of("shield"),
            Some(&json!({ "level": "basic", "extra": 1 }))
        );
    }

    #[test]
    fn options_of_a_plugin_the_file_never_enabled_stay_for_the_build_to_refuse() {
        // No variable: nothing was replaced, so the stray table is a mistake to report.
        let stray = choice("[shield]\nlevel = 1\n", None, &[], &[]);
        assert!(stray.selection().options_of("shield").is_some());
    }

    #[test]
    fn a_flag_mistake_is_an_invalid_config_error() {
        let error = PluginChoice::from_parts(
            PluginSelection::new(),
            PluginSource::ProjectFile,
            &[] as &[&str],
            &[r#"shield.level="strict""#],
            None,
        )
        .expect_err("PluginChoice::from_parts should fail");
        assert_eq!(error.exit_code(), 2, "{error:?}");
        assert!(error.to_string().contains("nothing turns on"), "{error}");
    }

    #[test]
    fn the_sources_are_told_in_words() {
        assert_eq!(PluginSource::CommandLine.describe(), "--plugin");
        assert_eq!(PluginSource::Environment.describe(), "SB_PLUGINS");
        assert!(
            PluginSource::ProjectFile
                .describe()
                .contains("current folder")
        );
        assert!(PluginSource::UserFile.describe().contains("user settings"));
        assert!(PluginSource::ConfigFile.describe().contains("--config"));
    }

    #[test]
    fn user_layer_wins_over_project_layer_and_grants_user_provenance() {
        let project = table(
            "enable = [\"shield\", \"probe\"]\n\
             [shield]\nlevel = \"basic\"\nextra = [\"a.example\"]\n",
        );
        let user = table(
            "enable = [\"probe\", \"plain\"]\n\
             [shield]\nlevel = \"strict\"\n",
        );
        let resolved = PluginChoice::from_layers(
            PluginLayers {
                project: Some(project),
                user: Some(user),
                config_file: None,
                env_list: None,
            },
            &[] as &[&str],
            &[] as &[&str],
            false,
        )
        .expect("PluginChoice::from_layers should succeed");

        assert_eq!(resolved.selection().enabled(), ["shield", "probe", "plain"]);
        assert_eq!(
            sources(&resolved),
            [
                ("shield", PluginSource::ProjectFile),
                ("probe", PluginSource::UserFile),
                ("plain", PluginSource::UserFile),
            ]
        );
        assert_eq!(
            resolved.selection().options_of("shield"),
            Some(&json!({ "level": "strict", "extra": ["a.example"] })),
            "user option key overrides project key while keeping project's other keys"
        );
    }

    #[test]
    fn load_from_paths_merges_project_and_user_files_without_reading_home() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let project_path = dir.path().join("project_sbase_config.toml");
        let user_path = dir.path().join("user_sbase_config.toml");
        std::fs::write(
            &project_path,
            "[plugins]\nenable = [\"plain\", \"probe\"]\n[plugins.plain]\na = 1\n",
        )
        .expect("write test file");
        std::fs::write(
            &user_path,
            "[plugins]\nenable = [\"probe\"]\n[plugins.plain]\nb = 2\n",
        )
        .expect("write test file");

        let resolved = PluginChoice::load_from_paths(
            None,
            Some(&user_path),
            Some(&project_path),
            None,
            &[] as &[&str],
            &[] as &[&str],
            false,
        )
        .expect("PluginChoice::load_from_paths should succeed");
        assert_eq!(
            sources(&resolved),
            [
                ("plain", PluginSource::ProjectFile),
                ("probe", PluginSource::UserFile),
            ]
        );
        assert_eq!(
            resolved.selection().options_of("plain"),
            Some(&json!({ "a": 1, "b": 2 }))
        );
    }

    #[test]
    fn no_plugins_disables_all_layers_and_refuses_conflicting_flags() {
        let layers = PluginLayers {
            project: Some(table("enable = [\"plain\"]")),
            user: Some(table("enable = [\"probe\"]")),
            config_file: None,
            env_list: Some("shield".to_owned()),
        };
        let off = PluginChoice::from_layers(layers.clone(), &[] as &[&str], &[] as &[&str], true)
            .expect("PluginChoice::from_layers should succeed");
        assert!(off.selection().is_empty());
        assert!(off.origins().is_empty());

        let conflict = PluginChoice::from_layers(layers, &["shield"], &[] as &[&str], true)
            .expect_err("PluginChoice::from_layers should fail");
        assert_eq!(conflict.exit_code(), 2);
        assert!(conflict.to_string().contains("--no-plugins"), "{conflict}");
    }

    #[cfg(not(feature = "plugins"))]
    #[test]
    fn a_build_without_plugins_refuses_to_apply_a_selection() {
        let config = BrowserConfig::default();
        apply_to_config(config.clone(), &PluginSelection::new())
            .expect("apply to config should succeed");
        let error = apply_to_config(config, &PluginSelection::from_list("shield"))
            .expect_err("apply to config should fail");
        assert!(
            error.to_string().contains("--features plugins-builtin"),
            "{error}"
        );
    }
}
