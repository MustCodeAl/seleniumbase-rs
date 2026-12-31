//! The plugin surface of the real `sbrs` binary: `--plugin`, `--plugin-opt`, the
//! `[plugins]` table of the settings file, `SB_PLUGINS`, and `sbrs plugin
//! list|info`.
//!
//! Nothing here starts a browser. The WebDriver engine runs against a fake
//! WebDriver server on a loopback port (the tests read the capabilities it was
//! asked for and the DevTools commands sent through it), and the pure CDP
//! engine (`sbrs devtools`) against a script that records its arguments and
//! exits, so what the tests see is what `sbrs` asked a browser to do. A
//! plugin's effect on a real Chrome is tested in the library
//! (`tests/webdriver_plugins_chrome.rs`, `tests/sb_cdp_plugins.rs`).
//! Run with `cargo test -p seleniumbase-rs-cli`.

#![cfg(feature = "plugins-builtin")]

#[cfg(unix)]
use super::fake_chrome;
use super::fake_webdriver;
use super::sbrs;

use std::path::Path;
use std::process::Output;

use fake_webdriver::FakeWebDriver;
use sbrs::{run, stderr, stdout};

/// The words of a line, for checks that do not depend on how wide a column is.
fn words(line: &str) -> Vec<&str> {
    line.split_whitespace().collect()
}

/// The line of a plugin table that starts with `name`, as its words.
fn row<'a>(table: &'a str, name: &str) -> Vec<&'a str> {
    table
        .lines()
        .map(words)
        .find(|cols| cols.first() == Some(&name))
        .unwrap_or_else(|| panic!("no row for {name} in:\n{table}"))
}

/// A switch shield adds to every browser it launches.
const SHIELD_SWITCH: &str = "--disable-background-networking";

const OPEN: [&str; 2] = ["open", "https://example.test/"];

/// What `sbrs` did against a fake WebDriver server.
struct Run {
    driver: FakeWebDriver,
    output: Output,
}

impl Run {
    fn stderr(&self) -> String {
        stderr(&self.output)
    }

    /// The command-line arguments of the Chrome the session asked for.
    fn chrome_args(&self) -> Vec<String> {
        self.driver.chrome_args().expect("a chrome session")
    }

    fn has_switch(&self, switch: &str) -> bool {
        self.chrome_args().iter().any(|arg| arg == switch)
    }

    fn has_switch_starting(&self, start: &str) -> bool {
        self.chrome_args().iter().any(|arg| arg.starts_with(start))
    }

    /// The URL patterns of every `Network.setBlockedURLs` sent to the browser.
    fn blocked_urls(&self) -> Vec<String> {
        self.driver
            .requests()
            .iter()
            .filter(|request| request.path == "/goog/cdp/execute")
            .filter(|request| request.body["cmd"] == "Network.setBlockedURLs")
            .flat_map(|request| {
                request.body["params"]["urls"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
            })
            .filter_map(|url| url.as_str().map(str::to_owned))
            .collect()
    }
}

/// Runs `sbrs <flags> --webdriver <fake> <command...>` in `dir` with `env` set.
fn against_a_fake_server_in(
    dir: &Path,
    env: &[(&str, &str)],
    flags: &[&str],
    command: &[&str],
) -> Run {
    let driver = FakeWebDriver::start();
    let mut args = vec!["--webdriver", driver.url()];
    args.extend(flags);
    args.extend(command);
    let output = run(dir, env, &args);
    Run { driver, output }
}

/// The same in a folder with a settings file that holds `settings`, when given.
fn against_a_fake_server(
    settings: Option<&str>,
    env: &[(&str, &str)],
    flags: &[&str],
    command: &[&str],
) -> Run {
    let dir = tempfile::tempdir().expect("temp dir");
    if let Some(text) = settings {
        std::fs::write(dir.path().join("sbase_config.toml"), text).expect("write the settings");
    }
    against_a_fake_server_in(dir.path(), env, flags, command)
}

fn in_a_new_folder(env: &[(&str, &str)], args: &[&str]) -> Output {
    let dir = tempfile::tempdir().expect("temp dir");
    run(dir.path(), env, args)
}

// ---------------------------------------------------------------------------
// sbrs plugin list / info
// ---------------------------------------------------------------------------

#[test]
fn plugin_list_shows_every_builtin_plugin_and_none_is_on_by_default() {
    let output = in_a_new_folder(&[], &["plugin", "list"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert_eq!(
        words(text.lines().next().expect("a header")),
        ["NAME", "CATEGORY", "ENABLED", "SUMMARY"]
    );
    for (name, category) in [
        ("shield", "privacy"),
        ("block-resources", "core"),
        ("fetcher", "core"),
        ("extractor", "core"),
        ("batcher", "environment"),
        ("crawler", "testing"),
        ("browser", "environment"),
        ("imap", "testing"),
        ("tor", "privacy"),
    ] {
        let columns = row(&text, name);
        assert_eq!(columns[1], category, "{name}");
        assert_eq!(columns[2], "no", "{name} is off");
        assert!(columns.len() > 3, "{name} has a summary: {columns:?}");
    }
    for name in ["json-capture", "proxy-health", "response-cache"] {
        let columns = row(&text, name);
        assert_eq!(columns[2], "no", "{name} is off");
        assert!(columns.len() > 3, "{name} has a summary: {columns:?}");
    }
    assert!(text.contains("--plugin NAME"), "{text}");
}

#[test]
fn plugin_list_marks_what_the_file_the_variable_and_the_flags_turn_on() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("sbase_config.toml"),
        "[plugins]\nenable = [\"browser\"]\n",
    )
    .expect("write test file");
    let enabled = |output: &Output| -> Vec<String> {
        let text = stdout(output);
        ["shield", "block-resources", "browser"]
            .into_iter()
            .filter(|name| row(&text, name)[2] == "yes")
            .map(str::to_owned)
            .collect()
    };

    let file = run(dir.path(), &[], &["plugin", "list"]);
    assert!(file.status.success(), "{}", stderr(&file));
    assert_eq!(enabled(&file), ["browser"], "the file alone");

    let variable = run(dir.path(), &[("SB_PLUGINS", "shield")], &["plugin", "list"]);
    assert_eq!(
        enabled(&variable),
        ["shield"],
        "SB_PLUGINS replaces the names the file enables"
    );

    let flag = run(
        dir.path(),
        &[("SB_PLUGINS", "shield")],
        &["--plugin", "block-resources", "plugin", "list"],
    );
    assert!(flag.status.success(), "{}", stderr(&flag));
    assert_eq!(
        enabled(&flag),
        ["shield", "block-resources"],
        "--plugin adds to the variable"
    );

    let off = run(dir.path(), &[("SB_PLUGINS", "")], &["plugin", "list"]);
    assert!(
        enabled(&off).is_empty(),
        "an empty SB_PLUGINS turns all off"
    );
}

#[test]
fn plugin_list_does_not_read_the_settings_that_are_not_plugins() {
    // A bad value of another variable stops a browser command, not this.
    let output = in_a_new_folder(&[("SB_HEADLESS", "maybe")], &["plugin", "list"]);
    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn plugin_info_shows_what_a_plugin_declares() {
    let output = in_a_new_folder(&[], &["plugin", "info", "shield"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(
        text.starts_with("shield "),
        "name and version first: {text}"
    );
    for expected in [
        "category      privacy",
        "enabled       no",
        "needs         -",
        "launch.args",
        "enforced",
        "--plugin-opt 'shield.KEY=VALUE'",
        "[plugins.shield]",
    ] {
        assert!(text.contains(expected), "{expected:?} in:\n{text}");
    }
}

#[test]
fn plugin_info_shows_what_the_task_plugins_declare() {
    for (name, category, needs, capabilities) in [
        (
            "fetcher",
            "core",
            "needs         a Chromium-based browser",
            &["page.evaluate", "net.intercept", "net.observe", "task"][..],
        ),
        (
            "extractor",
            "core",
            "needs         -",
            &["page.evaluate", "page.navigate", "task"][..],
        ),
        (
            "batcher",
            "environment",
            "needs         a Chromium-based browser",
            &["contexts", "page.evaluate", "page.navigate", "task"][..],
        ),
        (
            "crawler",
            "testing",
            "needs         a Chromium-based browser",
            &[
                "net.observe",
                "page.evaluate",
                "page.navigate",
                "task",
                "test.hooks",
            ][..],
        ),
    ] {
        let category = format!("category      {category}");
        let options = format!("[plugins.{name}]");
        let output = in_a_new_folder(&[], &["plugin", "info", name]);

        assert!(output.status.success(), "{name}: {}", stderr(&output));
        let text = stdout(&output);
        assert!(text.starts_with(&format!("{name} ")), "{text}");
        for expected in [
            category.as_str(),
            "enabled       no",
            needs,
            options.as_str(),
        ]
        .into_iter()
        .chain(capabilities.iter().copied())
        {
            assert!(text.contains(expected), "{name}: {expected:?} in:\n{text}");
        }
    }
}

#[test]
fn plugin_info_shows_what_the_imap_plugin_declares() {
    let output = in_a_new_folder(&[], &["plugin", "info", "imap"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.starts_with("imap "), "name and version first: {text}");
    for expected in [
        "category      testing",
        "enabled       no",
        "Waits for an email over IMAP",
        // It dials the host the operator names, and runs as a task.
        "host.net:any",
        "task",
        "--plugin-opt 'imap.KEY=VALUE'",
        "[plugins.imap]",
    ] {
        assert!(text.contains(expected), "{expected:?} in:\n{text}");
    }
}

#[test]
fn the_imap_plugin_without_a_host_stops_the_run_before_a_browser_starts() {
    let run = against_a_fake_server(None, &[], &["--plugin", "imap"], &OPEN);

    assert_eq!(run.output.status.code(), Some(2), "{}", run.stderr());
    assert!(
        run.stderr().contains("imap: `host` is required"),
        "{}",
        run.stderr()
    );
    assert!(run.driver.chrome_args().is_none(), "no browser was started");
}

#[test]
fn the_imap_plugin_names_a_password_variable_that_is_not_set() {
    // The password is read from the variable `password_env` names, and the run stops, naming
    // the variable and never a value, when it is not set.
    let run = against_a_fake_server(
        None,
        &[],
        &[
            "--plugin",
            "imap",
            "--plugin-opt",
            r#"imap.host="imap.example.test""#,
            "--plugin-opt",
            r#"imap.user="me@example.test""#,
            "--plugin-opt",
            r#"imap.password_env="IMAP_CLI_TEST_UNSET""#,
        ],
        &OPEN,
    );

    assert_eq!(run.output.status.code(), Some(2), "{}", run.stderr());
    let message = run.stderr();
    assert!(message.contains("IMAP_CLI_TEST_UNSET"), "{message}");
    assert!(message.contains("password_env"), "{message}");
    assert!(run.driver.chrome_args().is_none(), "no browser was started");
}

#[test]
fn the_imap_plugin_refuses_a_password_variable_that_is_not_an_imap_mail_or_sb_name() {
    // The password goes to `host`, so a settings file must not be able to name a variable that
    // holds another secret. The variable is set here, and the refusal comes before it is read.
    let run = against_a_fake_server(
        None,
        &[("GITHUB_TOKEN", "not-a-real-token")],
        &[
            "--plugin",
            "imap",
            "--plugin-opt",
            r#"imap.host="imap.example.test""#,
            "--plugin-opt",
            r#"imap.user="me@example.test""#,
            "--plugin-opt",
            r#"imap.password_env="GITHUB_TOKEN""#,
        ],
        &OPEN,
    );

    assert_eq!(run.output.status.code(), Some(2), "{}", run.stderr());
    let message = run.stderr();
    assert!(
        message.contains("starting with IMAP_, MAIL_ or SB_"),
        "{message}"
    );
    assert!(
        !message.contains("not-a-real-token"),
        "the value is never printed: {message}"
    );
    assert!(run.driver.chrome_args().is_none(), "no browser was started");
}

#[test]
fn the_webdriver_engine_refuses_the_imap_plugin_because_it_cannot_host_a_task() {
    // Options and variable are fine (`IMAP_CLI_PASSWORD` is set for the run); the engine is
    // what refuses, before it starts a browser and before anything connects.
    let run = against_a_fake_server(
        None,
        &[("IMAP_CLI_PASSWORD", "not-a-real-password")],
        &[
            "--plugin",
            "imap",
            "--plugin-opt",
            r#"imap.host="imap.example.test""#,
            "--plugin-opt",
            r#"imap.user="me@example.test""#,
            "--plugin-opt",
            r#"imap.password_env="IMAP_CLI_PASSWORD""#,
        ],
        &OPEN,
    );

    assert!(!run.output.status.success(), "{}", run.stderr());
    assert!(run.stderr().contains("imap"), "{}", run.stderr());
    assert!(run.stderr().contains("WebDriver"), "{}", run.stderr());
    assert!(
        !run.stderr().contains("not-a-real-password"),
        "the password is never printed: {}",
        run.stderr()
    );
    assert!(run.driver.chrome_args().is_none(), "no browser was started");
}

#[test]
fn plugin_info_shows_what_the_tor_plugin_declares() {
    let output = in_a_new_folder(&[], &["plugin", "info", "tor"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.starts_with("tor "), "name and version first: {text}");
    for expected in [
        "category      privacy",
        "enabled       no",
        "Routes the browser through a local Tor daemon",
        // It sets the proxy and the network settings of the launch, makes contexts, and dials
        // only the loopback addresses of the Tor daemon the operator runs.
        "launch.proxy",
        "launch.network",
        "launch.prefs",
        "contexts",
        "host.net:loopback",
        "--plugin-opt 'tor.KEY=VALUE'",
        "[plugins.tor]",
    ] {
        assert!(text.contains(expected), "{expected:?} in:\n{text}");
    }
}

#[test]
fn the_tor_plugin_refuses_a_socks_address_that_is_not_loopback_before_a_browser_starts() {
    // Nothing is routed to a Tor daemon on another machine: the option is refused at once, and
    // nothing connects anywhere.
    let run = against_a_fake_server(
        None,
        &[],
        &[
            "--plugin",
            "tor",
            "--plugin-opt",
            r#"tor.socks="10.0.0.5:9050""#,
        ],
        &OPEN,
    );

    assert_eq!(run.output.status.code(), Some(2), "{}", run.stderr());
    let message = run.stderr();
    assert!(
        message.contains("tor: `socks` must be a loopback address"),
        "{message}"
    );
    assert!(message.contains("10.0.0.5:9050"), "{message}");
    assert!(run.driver.chrome_args().is_none(), "no browser was started");
}

#[test]
fn a_webdriver_server_sbrs_attaches_to_is_refused_by_the_tor_plugin_before_tor_is_looked_for() {
    // `--webdriver URL` attaches to a WebDriver server that is already running, whose proxy the
    // program cannot set. The check refuses it before any hook runs: nothing looks for Tor.
    let run = against_a_fake_server(None, &[], &["--plugin", "tor"], &OPEN);

    assert!(!run.output.status.success(), "{}", run.stderr());
    assert!(run.stderr().contains("tor"), "{}", run.stderr());
    assert!(run.stderr().contains("attaches to"), "{}", run.stderr());
    assert!(run.driver.chrome_args().is_none(), "no browser was started");
}

#[test]
fn plugin_info_shows_the_options_in_effect_and_whether_the_plugin_is_on() {
    let output = in_a_new_folder(
        &[],
        &[
            "--plugin",
            "shield",
            "--plugin-opt",
            r#"shield.level="strict""#,
            "plugin",
            "info",
            "shield",
        ],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("enabled       yes"), "{text}");
    assert!(text.contains(r#"level = "strict""#), "{text}");
}

#[test]
fn plugin_info_of_an_unknown_name_exits_2_and_lists_the_known_ones() {
    let output = in_a_new_folder(&[], &["plugin", "info", "sheild"]);

    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
    let message = stderr(&output);
    assert!(message.contains("`sheild`"), "{message}");
    assert!(message.contains("known: shield, fetcher"), "{message}");
}

#[test]
fn plugin_needs_a_subcommand_and_info_needs_a_name() {
    for args in [
        &["plugin"][..],
        &["plugin", "info"],
        &["plugin", "nonsense"],
    ] {
        let output = in_a_new_folder(&[], args);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?}: {}",
            stderr(&output)
        );
    }
}

#[test]
fn help_states_the_precedence_of_the_plugin_options() {
    let output = in_a_new_folder(&[], &["--help"]);

    assert!(output.status.success(), "{}", stderr(&output));
    // The help may wrap lines; compare the words.
    let help = words(&stdout(&output)).join(" ");
    assert!(help.contains("--plugin"), "{help}");
    assert!(help.contains("--plugin-opt"), "{help}");
    assert!(
        help.contains("the command line, then SB_PLUGINS"),
        "the precedence is in the help: {help}"
    );
    assert!(help.contains("then the settings file"), "{help}");
}

// ---------------------------------------------------------------------------
// The WebDriver engine: every command that starts a browser with BaseCase
// ---------------------------------------------------------------------------

#[test]
fn a_plugin_flag_runs_the_plugin_in_the_browser_the_command_starts() {
    let with = against_a_fake_server(None, &[], &["--plugin", "shield"], &OPEN);
    assert!(with.output.status.success(), "{}", with.stderr());
    assert!(
        stdout(&with.output).contains("Title: Fake page"),
        "the command still ran: {}",
        stdout(&with.output)
    );
    assert!(with.has_switch(SHIELD_SWITCH), "{:?}", with.chrome_args());

    let without = against_a_fake_server(None, &[], &[], &OPEN);
    assert!(without.output.status.success(), "{}", without.stderr());
    assert!(
        !without.has_switch(SHIELD_SWITCH),
        "no plugin, no shield switch: {:?}",
        without.chrome_args()
    );
}

#[test]
fn the_webdriver_engine_refuses_the_extractor_because_it_cannot_host_a_task() {
    let run = against_a_fake_server(None, &[], &["--plugin", "extractor"], &OPEN);

    assert!(!run.output.status.success(), "{}", run.stderr());
    assert!(run.stderr().contains("extractor"), "{}", run.stderr());
    assert!(run.stderr().contains("WebDriver"), "{}", run.stderr());
    assert!(run.driver.chrome_args().is_none(), "no browser was started");
}

#[test]
fn the_webdriver_engine_refuses_the_batcher_and_the_crawler_because_they_cannot_host_a_task() {
    for name in ["batcher", "crawler"] {
        let run = against_a_fake_server(None, &[], &["--plugin", name], &OPEN);

        assert!(!run.output.status.success(), "{name}: {}", run.stderr());
        assert!(run.stderr().contains(name), "{name}: {}", run.stderr());
        assert!(
            run.stderr().contains("WebDriver"),
            "{name}: {}",
            run.stderr()
        );
        assert!(
            run.driver.chrome_args().is_none(),
            "{name}: no browser was started"
        );
    }
}

#[test]
fn the_webdriver_engine_refuses_the_fetcher_because_it_cannot_host_a_task_or_intercept_requests() {
    let run = against_a_fake_server(None, &[], &["--plugin", "fetcher"], &OPEN);

    assert!(!run.output.status.success(), "{}", run.stderr());
    assert!(run.stderr().contains("fetcher"), "{}", run.stderr());
    assert!(run.stderr().contains("WebDriver"), "{}", run.stderr());
}

#[test]
fn browser_plugin_accepts_consolidated_crx_options() {
    let dir = tempfile::tempdir().expect("temp dir");
    let run = run(
        dir.path(),
        &[],
        &[
            "--plugin",
            "browser",
            "--plugin-opt",
            "browser.crx_zip=[]",
            "plugin",
            "list",
        ],
    );

    assert!(run.status.success(), "{}", stderr(&run));
    let text = stdout(&run);
    assert_eq!(row(&text, "browser")[2], "yes");
}

#[test]
fn a_misspelt_option_of_a_task_plugin_stops_the_run_before_a_browser_starts() {
    for (option, name) in [
        (r#"fetcher.captur=["*/api/*"]"#, "fetcher"),
        ("extractor.min_repeat=3", "extractor"),
        ("batcher.concurency=3", "batcher"),
        ("crawler.max_dept=2", "crawler"),
    ] {
        let run = against_a_fake_server(
            None,
            &[],
            &["--plugin", name, "--plugin-opt", option],
            &OPEN,
        );

        assert_eq!(
            run.output.status.code(),
            Some(2),
            "{name}: {}",
            run.stderr()
        );
        assert!(run.stderr().contains(name), "{name}: {}", run.stderr());
        assert!(
            run.driver.chrome_args().is_none(),
            "{name}: no browser session was started"
        );
    }
}

#[test]
fn other_commands_that_start_a_browser_get_the_plugins_too() {
    // A page command acts on the start page, which may be named after the command too.
    for command in [
        &["title", "--url", "https://example.test/"][..],
        &["smoke", "https://example.test/", "--title-contains", "Fake"],
        &["--url", "https://example.test/", "url"],
    ] {
        let run = against_a_fake_server(None, &[], &["--plugin", "shield"], command);
        assert!(run.output.status.success(), "{command:?}: {}", run.stderr());
        assert!(run.has_switch(SHIELD_SWITCH), "{command:?}");
    }
}

#[test]
fn the_plugins_table_of_the_settings_file_turns_a_plugin_on() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("trusted.toml"),
        "[plugins]\nenable = [\"shield\"]\n",
    )
    .expect("write test file");

    let run = against_a_fake_server_in(dir.path(), &[], &["--config", "trusted.toml"], &OPEN);

    assert!(run.output.status.success(), "{}", run.stderr());
    assert!(run.has_switch(SHIELD_SWITCH), "{:?}", run.chrome_args());
}

#[test]
fn a_config_flag_names_the_file_whose_plugins_table_counts() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("elsewhere.toml"),
        "[plugins]\nenable = [\"shield\"]\n",
    )
    .expect("write test file");

    let run = against_a_fake_server_in(dir.path(), &[], &["--config", "elsewhere.toml"], &OPEN);

    assert!(run.output.status.success(), "{}", run.stderr());
    assert!(run.has_switch(SHIELD_SWITCH));
}

#[test]
fn sb_plugins_turns_a_plugin_on_and_replaces_the_names_of_the_file() {
    let from_variable = against_a_fake_server(None, &[("SB_PLUGINS", "shield")], &[], &OPEN);
    assert!(
        from_variable.output.status.success(),
        "{}",
        from_variable.stderr()
    );
    assert!(from_variable.has_switch(SHIELD_SWITCH));

    let file = "[plugins]\nenable = [\"shield\"]\n";
    let off = against_a_fake_server(Some(file), &[("SB_PLUGINS", "")], &[], &OPEN);
    assert!(off.output.status.success(), "{}", off.stderr());
    assert!(
        !off.has_switch(SHIELD_SWITCH),
        "SB_PLUGINS= beats the file: {:?}",
        off.chrome_args()
    );

    // The variable names other plugins than the file: the file's are not run.
    let file = "[plugins]\nenable = [\"block-resources\"]\n";
    let swapped = against_a_fake_server(Some(file), &[("SB_PLUGINS", "shield")], &[], &OPEN);
    assert!(swapped.output.status.success(), "{}", swapped.stderr());
    assert!(swapped.has_switch(SHIELD_SWITCH));
    assert!(
        swapped.blocked_urls().is_empty(),
        "block-resources was replaced: {:?}",
        swapped.blocked_urls()
    );
}

#[test]
fn a_plugin_flag_adds_to_the_variable_and_the_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("trusted.toml"),
        "[plugins]\nenable = [\"shield\"]\n",
    )
    .expect("write test file");

    let run = against_a_fake_server_in(
        dir.path(),
        &[("SB_LOG_LEVEL", "info")],
        &["--config", "trusted.toml", "--plugin", "shield"],
        &OPEN,
    );

    assert!(run.output.status.success(), "{}", run.stderr());
    assert!(run.has_switch(SHIELD_SWITCH), "shield was added");

    let on_the_variable = against_a_fake_server(
        None,
        &[("SB_PLUGINS", "shield"), ("SB_LOG_LEVEL", "info")],
        &["--plugin", "shield"],
        &OPEN,
    );
    assert!(
        on_the_variable.output.status.success(),
        "{}",
        on_the_variable.stderr()
    );
    assert!(on_the_variable.has_switch(SHIELD_SWITCH));
}

#[test]
fn a_plugin_option_flag_beats_the_file_key_by_key() {
    let file = "[plugins]\nenable = [\"shield\"]\n\n[plugins.shield]\nlevel = \"basic\"\n\
                extra_block_hosts = [\"tracker.example\"]\n";
    let strict_rule = "--host-resolver-rules=";

    let from_file = against_a_fake_server(Some(file), &[], &["--plugin", "shield"], &OPEN);
    assert!(from_file.output.status.success(), "{}", from_file.stderr());
    assert!(
        !from_file.has_switch_starting(strict_rule),
        "the file asks for the basic level: {:?}",
        from_file.chrome_args()
    );

    let flagged = against_a_fake_server(
        Some(file),
        &[],
        &[
            "--plugin",
            "shield",
            "--plugin-opt",
            r#"shield.level="strict""#,
        ],
        &OPEN,
    );
    assert!(flagged.output.status.success(), "{}", flagged.stderr());
    assert!(
        flagged.has_switch_starting(strict_rule),
        "the flag raised the level: {:?}",
        flagged.chrome_args()
    );
    assert!(
        flagged
            .blocked_urls()
            .iter()
            .any(|url| url.contains("tracker.example")),
        "the other option of the file stayed: {:?}",
        flagged.blocked_urls()
    );
}

#[test]
fn a_plugin_option_flag_works_for_a_plugin_the_variable_turned_on() {
    let run = against_a_fake_server(
        None,
        &[("SB_PLUGINS", "shield")],
        &["--plugin-opt", r#"shield.level="strict""#],
        &OPEN,
    );

    assert!(run.output.status.success(), "{}", run.stderr());
    assert!(run.has_switch_starting("--host-resolver-rules="));
}

/// A mistake is reported with status 2, before any browser is asked for.
fn assert_refused_before_a_browser(run: &Run, wanted: &[&str]) {
    assert_eq!(run.output.status.code(), Some(2), "{}", run.stderr());
    let message = run.stderr();
    for text in wanted {
        assert!(message.contains(text), "{text:?} in:\n{message}");
    }
    assert!(
        run.driver.requests().is_empty(),
        "no session was requested: {:?}",
        run.driver.requests()
    );
}

#[test]
fn an_unknown_plugin_is_refused_with_the_known_names_and_no_browser_starts() {
    let run = against_a_fake_server(None, &[], &["--plugin", "sheild"], &OPEN);
    assert_refused_before_a_browser(&run, &["`sheild`", "known: shield, fetcher"]);

    let from_variable = against_a_fake_server(None, &[("SB_PLUGINS", "shield,sheild")], &[], &OPEN);
    assert_refused_before_a_browser(&from_variable, &["`sheild`"]);

    let file = "[plugins]\nenable = [\"nope\"]\n";
    let from_file = against_a_fake_server(Some(file), &[], &[], &OPEN);
    assert_refused_before_a_browser(&from_file, &["`nope`"]);
}

#[test]
fn an_option_of_a_plugin_nothing_turns_on_is_refused() {
    let run = against_a_fake_server(
        None,
        &[],
        &["--plugin-opt", r#"shield.level="strict""#],
        &OPEN,
    );

    assert_refused_before_a_browser(&run, &["`shield`", "--plugin shield", "SB_PLUGINS"]);
}

#[test]
fn an_option_the_plugin_does_not_know_is_refused() {
    let run = against_a_fake_server(
        None,
        &[],
        &[
            "--plugin",
            "shield",
            "--plugin-opt",
            r#"shield.lvel="strict""#,
        ],
        &OPEN,
    );

    assert_refused_before_a_browser(&run, &["shield", "lvel"]);
}

#[test]
fn a_value_without_toml_quotes_is_refused_with_the_quoted_spelling() {
    let run = against_a_fake_server(
        None,
        &[],
        &["--plugin", "shield", "--plugin-opt", "shield.level=strict"],
        &OPEN,
    );

    assert_refused_before_a_browser(
        &run,
        &[
            "not a TOML value",
            r#"--plugin-opt 'shield.level="strict"'"#,
        ],
    );
}

#[test]
fn malformed_plugin_flags_are_refused() {
    for flags in [
        &["--plugin", ""][..],
        &["--plugin", "shield,crx"],
        &["--plugin", "shield", "--plugin-opt", "shield.level"],
        &["--plugin", "shield", "--plugin-opt", "level=1"],
    ] {
        let run = against_a_fake_server(None, &[], flags, &OPEN);
        assert_refused_before_a_browser(&run, &["--plugin"]);
    }
}

#[test]
fn a_command_that_starts_no_browser_does_not_check_the_plugins() {
    let output = in_a_new_folder(&[], &["--plugin", "sheild", "version"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).starts_with("sbrs "), "{}", stdout(&output));
}

#[test]
fn a_command_that_starts_no_browser_ignores_the_plugin_options_even_when_they_are_wrong() {
    for flags in [
        &["--plugin-opt", r#"shield.level="strict""#][..],
        &["--plugin-opt", "nonsense"],
        &["--plugin", "a b"],
        &["--plugin", ""],
        &["--plugin", "shield,crx"],
    ] {
        let mut args = flags.to_vec();
        args.push("version");
        let output = in_a_new_folder(&[], &args);
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        assert!(stdout(&output).starts_with("sbrs "), "{args:?}");
    }
}

#[test]
fn a_flag_that_turns_a_plugin_back_on_keeps_the_options_of_the_file() {
    let file = "[plugins]\nenable = [\"shield\"]\n\n[plugins.shield]\nlevel = \"strict\"\n";
    let variable = [("SB_PLUGINS", "")];

    // The variable clears shield, so shield is off.
    let without = against_a_fake_server(Some(file), &variable, &[], &OPEN);
    assert!(without.output.status.success(), "{}", without.stderr());
    assert!(
        !without.has_switch(SHIELD_SWITCH),
        "{:?}",
        without.chrome_args()
    );

    // `--plugin shield` brings it back at the level the file chose.
    let back = against_a_fake_server(Some(file), &variable, &["--plugin", "shield"], &OPEN);
    assert!(back.output.status.success(), "{}", back.stderr());
    assert!(back.has_switch(SHIELD_SWITCH), "{:?}", back.chrome_args());
    assert!(
        back.has_switch_starting("--host-resolver-rules="),
        "the strict level of the file: {:?}",
        back.chrome_args()
    );
}

#[test]
fn each_active_plugin_is_logged_with_the_place_that_turned_it_on() {
    let info = [("SB_LOG_LEVEL", "info")];
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("trusted.toml"),
        "[plugins]\nenable = [\"shield\"]\n",
    )
    .expect("write test file");

    let from_file =
        against_a_fake_server_in(dir.path(), &info, &["--config", "trusted.toml"], &OPEN);
    assert!(from_file.output.status.success(), "{}", from_file.stderr());
    let log = from_file.stderr();
    for wanted in [
        "plugin enabled",
        "shield",
        "the settings file named by --config",
    ] {
        assert!(log.contains(wanted), "{wanted:?} in:\n{log}");
    }

    let from_flag = against_a_fake_server(None, &info, &["--plugin", "shield"], &OPEN);
    let log = from_flag.stderr();
    assert!(log.contains("shield"), "{log}");
    assert!(log.contains("--plugin"), "{log}");

    let from_variable = against_a_fake_server(
        None,
        &[("SB_LOG_LEVEL", "info"), ("SB_PLUGINS", "shield")],
        &[],
        &OPEN,
    );
    assert!(
        from_variable.stderr().contains("SB_PLUGINS"),
        "{}",
        from_variable.stderr()
    );

    let none = against_a_fake_server(None, &info, &[], &OPEN);
    assert!(
        !none.stderr().contains("plugin enabled"),
        "no plugin, no line: {}",
        none.stderr()
    );
}

#[test]
fn the_plugin_commands_read_only_the_plugin_table_of_the_file() {
    // `headless` is not a boolean: a browser command stops on it, `plugin list` does not.
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("sbase_config.toml"),
        "headless = \"maybe\"\n[plugins]\nenable = [\"shield\"]\n",
    )
    .expect("write test file");

    let output = run(dir.path(), &[], &["plugin", "list"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(row(&stdout(&output), "shield")[2], "yes");
}

// ---------------------------------------------------------------------------
// sbrs test passes the names on to the tests
// ---------------------------------------------------------------------------

/// A `cargo` that records the `SB_PLUGINS` it was started with.
#[cfg(unix)]
struct FakeCargo {
    dir: tempfile::TempDir,
}

#[cfg(unix)]
impl FakeCargo {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("temp dir");
        let script = dir.path().join("cargo");
        std::fs::write(
            &script,
            "#!/bin/sh\nif [ -n \"${SB_PLUGINS+set}\" ]; then printf 'SB_PLUGINS=%s' \"$SB_PLUGINS\"; \
             else printf 'unset'; fi > \"$(dirname \"$0\")/seen.txt\"\n",
        )
        .expect("write the script");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("set file permissions");
        let _ = std::process::Command::new(&script).status();
        if let Err(error) = std::fs::remove_file(dir.path().join("seen.txt"))
            && error.kind() != std::io::ErrorKind::NotFound
        {
            panic!("failed to reset seen.txt after script warm-up: {error}");
        }
        Self { dir }
    }

    /// The PATH that finds this `cargo` first.
    fn path(&self) -> String {
        let old = std::env::var("PATH").unwrap_or_default();
        format!("{}:{old}", self.dir.path().display())
    }

    /// What the last `cargo` saw of `SB_PLUGINS`, or `None` if none ran.
    fn seen(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.path().join("seen.txt")).ok()
    }
}

#[cfg(unix)]
#[test]
fn test_passes_the_plugin_names_on_as_sb_plugins() {
    let cargo = FakeCargo::new();
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("sbase_config.toml"),
        "[plugins]\nenable = [\"crx\"]\n",
    )
    .expect("write test file");
    let path = cargo.path();

    let output = run(
        dir.path(),
        &[("PATH", path.as_str())],
        &["--plugin", "shield", "test"],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        cargo.seen().as_deref(),
        Some("SB_PLUGINS=crx,shield"),
        "the names the file enables and the flag adds"
    );

    // The variable replaces the file's names, and the flag adds to them.
    let output = run(
        dir.path(),
        &[("PATH", path.as_str()), ("SB_PLUGINS", "block-resources")],
        &["--plugin", "shield", "test"],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        cargo.seen().as_deref(),
        Some("SB_PLUGINS=block-resources,shield")
    );
}

#[cfg(unix)]
#[test]
fn test_does_not_set_sb_plugins_when_no_plugin_flag_was_given() {
    let cargo = FakeCargo::new();
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("sbase_config.toml"),
        "[plugins]\nenable = [\"crx\"]\n",
    )
    .expect("write test file");

    let path = cargo.path();
    let output = run(dir.path(), &[("PATH", path.as_str())], &["test"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        cargo.seen().as_deref(),
        Some("unset"),
        "the tests read the file themselves"
    );
}

#[cfg(unix)]
#[test]
fn test_refuses_plugin_options_it_cannot_pass_on() {
    let cargo = FakeCargo::new();
    let dir = tempfile::tempdir().expect("temp dir");
    let path = cargo.path();

    let output = run(
        dir.path(),
        &[("PATH", path.as_str())],
        &[
            "--plugin",
            "shield",
            "--plugin-opt",
            r#"shield.level="strict""#,
            "test",
        ],
    );

    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("[plugins.NAME]"),
        "{}",
        stderr(&output)
    );
    assert_eq!(cargo.seen(), None, "the tests were not started");
}

// ---------------------------------------------------------------------------
// The pure CDP engine: sbrs devtools
// ---------------------------------------------------------------------------

/// The arguments of `sbrs <flags> devtools` against a fake browser.
#[cfg(unix)]
fn devtools(
    chrome: &fake_chrome::FakeChrome,
    settings: Option<&str>,
    env: &[(&str, &str)],
    flags: &[&str],
) -> Output {
    let dir = tempfile::tempdir().expect("temp dir");
    if let Some(text) = settings {
        std::fs::write(dir.path().join("sbase_config.toml"), text).expect("write test file");
    }
    let browser = chrome.path().to_string_lossy().into_owned();
    let mut args = flags.to_vec();
    args.extend([
        "devtools",
        "--browser-path",
        browser.as_str(),
        "--port",
        "0",
        "--headless",
    ]);
    run(dir.path(), env, &args)
}

#[cfg(unix)]
#[test]
fn devtools_gives_the_plugins_to_the_browser_it_launches() {
    let with = fake_chrome::FakeChrome::new();
    let output = devtools(&with, None, &[], &["--plugin", "shield"]);
    let args = with.args().unwrap_or_else(|| {
        panic!("the browser was started: {}", stderr(&output));
    });
    assert!(args.iter().any(|arg| arg == SHIELD_SWITCH), "{args:?}");

    let without = fake_chrome::FakeChrome::new();
    let output = devtools(&without, None, &[], &[]);
    let args = without.args().unwrap_or_else(|| {
        panic!("the browser was started: {}", stderr(&output));
    });
    assert!(!args.iter().any(|arg| arg == SHIELD_SWITCH), "{args:?}");
}

#[cfg(unix)]
#[test]
fn devtools_gives_the_task_plugins_to_the_browser_it_launches() {
    // The pure CDP engine provides every capability, `net.intercept` included, which the
    // WebDriver engine refuses; the set is accepted and the browser starts.
    let chrome = fake_chrome::FakeChrome::new();

    let output = devtools(
        &chrome,
        None,
        &[],
        &[
            "--plugin",
            "fetcher",
            "--plugin",
            "extractor",
            "--plugin",
            "batcher",
            "--plugin",
            "crawler",
        ],
    );

    assert!(
        chrome.args().is_some(),
        "the browser was started: {}",
        stderr(&output)
    );
}

#[cfg(unix)]
#[test]
fn devtools_reads_the_plugins_table_and_sb_plugins_and_the_option_flags() {
    let file = "[plugins]\nenable = [\"shield\"]\n";

    let from_file = fake_chrome::FakeChrome::new();
    devtools(
        &from_file,
        Some(file),
        &[],
        &["--config", "sbase_config.toml"],
    );
    assert!(
        from_file
            .args()
            .expect("started")
            .iter()
            .any(|arg| arg == SHIELD_SWITCH)
    );

    let off = fake_chrome::FakeChrome::new();
    let off_out = devtools(
        &off,
        Some(file),
        &[("SB_PLUGINS", ""), ("SB_LOG_LEVEL", "info")],
        &["--config", "sbase_config.toml"],
    );
    assert!(off.args().is_some(), "{}", stderr(&off_out));
    assert!(
        !stderr(&off_out).contains("plugin enabled"),
        "{}",
        stderr(&off_out)
    );

    let strict = fake_chrome::FakeChrome::new();
    devtools(
        &strict,
        None,
        &[("SB_PLUGINS", "shield")],
        &["--plugin-opt", r#"shield.level="strict""#],
    );
    assert!(
        strict
            .args()
            .expect("started")
            .iter()
            .any(|arg| arg.starts_with("--host-resolver-rules="))
    );
}

#[cfg(unix)]
#[test]
fn devtools_reads_only_the_plugin_table_of_a_file_that_is_wrong_for_a_browser() {
    // `headless` is not a boolean; `devtools` takes its headless flag from the command line.
    let file = "headless = \"maybe\"\n[plugins]\nenable = [\"shield\"]\n";
    let chrome = fake_chrome::FakeChrome::new();

    let output = devtools(&chrome, Some(file), &[], &["--config", "sbase_config.toml"]);

    assert!(
        chrome
            .args()
            .unwrap_or_else(|| panic!("the browser was started: {}", stderr(&output)))
            .iter()
            .any(|arg| arg == SHIELD_SWITCH)
    );
}

#[cfg(unix)]
#[test]
fn devtools_refuses_an_unknown_plugin_before_it_launches_a_browser() {
    let chrome = fake_chrome::FakeChrome::new();

    let output = devtools(&chrome, None, &[], &["--plugin", "sheild"]);

    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(stderr(&output).contains("`sheild`"), "{}", stderr(&output));
    assert_eq!(chrome.args(), None, "no browser was started");
}

#[cfg(unix)]
#[test]
fn devtools_does_not_read_the_settings_that_are_not_plugins() {
    let chrome = fake_chrome::FakeChrome::new();

    // The bad variable would stop a BaseCase command; devtools never read it.
    devtools(
        &chrome,
        None,
        &[("SB_HEADLESS", "maybe")],
        &["--plugin", "shield"],
    );

    assert!(chrome.args().is_some(), "the browser was started");
}

// ---------------------------------------------------------------------------
// sbrs plugin run
// ---------------------------------------------------------------------------

#[test]
fn plugin_run_with_an_unknown_name_is_a_usage_error_that_points_to_the_plugins_with_a_task() {
    let output = in_a_new_folder(&[], &["plugin", "run", "no-such-plugin"]);

    let text = stderr(&output);
    assert_eq!(output.status.code(), Some(2), "{text}");
    assert!(text.contains("no plugin named `no-such-plugin`"), "{text}");
    assert!(text.contains("task"), "{text}");
    assert!(text.contains("sbrs plugin list"), "{text}");
    assert!(stdout(&output).is_empty(), "no result was written");
}

#[test]
fn plugin_run_refuses_a_plugin_without_a_task_before_any_browser_starts() {
    // Shield reacts to a browser; it has no task. The test needs no Chrome: the refusal comes
    // before the launch.
    let output = in_a_new_folder(&[], &["plugin", "run", "shield"]);

    let text = stderr(&output);
    assert_eq!(output.status.code(), Some(2), "{text}");
    assert!(text.contains("plugin `shield` offers no task"), "{text}");
    assert!(stdout(&output).is_empty(), "no result was written");
}

#[test]
fn plugin_run_offers_the_tasks_of_the_task_plugins() {
    // Each tells the user which plugins have a task; this also shows that the registry builds
    // them from their default options, which the listing needs.
    for refused in ["no-such-plugin", "shield"] {
        let output = in_a_new_folder(&[], &["plugin", "run", refused]);

        let text = stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{refused}: {text}");
        assert!(
            text.contains("plugins with a task: fetcher, extractor, batcher, crawler"),
            "{refused}: {text}"
        );
    }
}

#[test]
fn plugin_run_needs_the_name_of_a_plugin() {
    let output = in_a_new_folder(&[], &["plugin", "run"]);

    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
}

#[test]
fn plugin_run_is_listed_in_the_help_of_the_plugin_command() {
    let output = in_a_new_folder(&[], &["plugin", "--help"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(
        text.lines()
            .any(|line| line.trim_start().starts_with("run")),
        "{text}"
    );
}

#[test]
fn plugin_run_help_describes_the_input_the_output_and_the_exit_status() {
    let output = in_a_new_folder(&[], &["plugin", "run", "--help"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    for expected in ["--input", "--out", "JSON", "130"] {
        assert!(text.contains(expected), "{expected:?} in:\n{text}");
    }
}

// ---------------------------------------------------------------------------
// sbrs plugin NAME: the tasks of the catalog (plugin_catalog.rs)
// ---------------------------------------------------------------------------

/// The plugins of the default build that offer a task.
const TASK_PLUGINS: [&str; 4] = ["fetcher", "extractor", "batcher", "crawler"];

#[test]
fn the_help_of_the_plugin_command_lists_the_plugins_with_a_task() {
    let output = in_a_new_folder(&[], &["plugin", "--help"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    let listed = |name: &str| text.lines().any(|line| line.trim_start().starts_with(name));
    for name in TASK_PLUGINS {
        assert!(listed(name), "{name} in:\n{text}");
    }
    // The commands the declarations hold stay, and a plugin with no task is no command.
    for name in ["list", "info", "run"] {
        assert!(listed(name), "{name} in:\n{text}");
    }
    assert!(!listed("shield"), "{text}");
}

#[test]
fn a_plugin_task_has_a_page_of_its_own() {
    let output = in_a_new_folder(&[], &["plugin", "crawler", "--help"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    for expected in ["crawler", "--input", "--out", "sbrs plugin run crawler"] {
        assert!(text.contains(expected), "{expected:?} in:\n{text}");
    }
}

#[test]
fn a_plugin_task_is_refused_for_an_option_it_does_not_have() {
    let output = in_a_new_folder(&[], &["plugin", "crawler", "--nosuch"]);

    let text = stderr(&output);
    assert_eq!(output.status.code(), Some(2), "{text}");
    assert!(text.contains("--nosuch"), "{text}");
    assert!(stdout(&output).is_empty(), "no result was written");
}

#[test]
fn a_name_that_is_no_task_is_an_unknown_command_of_plugin() {
    // `shield` is a plugin, but has no task: it is no command of the catalog.
    for name in ["shield", "no-such-plugin"] {
        let output = in_a_new_folder(&[], &["plugin", name]);

        let text = stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{name}: {text}");
        assert!(text.contains("Usage: sbrs plugin"), "{name}: {text}");
        assert!(
            text.contains(&format!("unrecognized subcommand '{name}'")),
            "{name}: {text}"
        );
        assert!(stdout(&output).is_empty(), "no result was written");
    }
}

#[test]
fn a_plugin_task_is_plugin_run_of_that_plugin() {
    // Neither starts a browser: the input file is read, and found missing, before the launch.
    // The same words the same way, with `run` or without it.
    let with_run = in_a_new_folder(
        &[],
        &["plugin", "run", "crawler", "--input", "no-such-input.json"],
    );
    let without = in_a_new_folder(&[], &["plugin", "crawler", "--input", "no-such-input.json"]);

    let (said_with, said_without) = (stderr(&with_run), stderr(&without));
    assert_ne!(with_run.status.code(), Some(0), "{said_with}");
    assert_eq!(
        without.status.code(),
        with_run.status.code(),
        "{said_without}"
    );
    for text in [&said_with, &said_without] {
        assert!(text.contains("no-such-input.json"), "{text}");
    }
}

#[test]
fn the_global_options_of_a_plugin_task_go_before_plugin() {
    // The task has its own options only; a global option written before `plugin` is read as it
    // is for `plugin run` (here a settings file that does not exist is refused when it is read).
    let output = in_a_new_folder(
        &[],
        &["--config", "no-such-settings.toml", "plugin", "crawler"],
    );

    let text = stderr(&output);
    assert_ne!(output.status.code(), Some(0), "{text}");
    assert!(text.contains("failed to read settings"), "{text}");
}

#[test]
fn plugin_lifecycle_installs_upgrades_disables_enables_searches_and_uninstalls_local_plugin() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = tempfile::tempdir().expect("store dir");
    let local_src = dir.path().join("my-local-plugin");
    std::fs::create_dir_all(local_src.join("src")).expect("create directory");
    std::fs::write(
        local_src.join("Cargo.toml"),
        "[package]\nname = \"my-local-plugin\"\nversion = \"0.1.0\"\ndescription = \"Local test plugin\"\n",
    )
    .expect("write test file");
    std::fs::write(
        local_src.join("src/lib.rs"),
        "pub fn ready() -> bool { true }\n",
    )
    .expect("write test file");

    let store_env = store.path().to_str().expect("convert to UTF-8 string");
    let env = [("SB_PLUGINS_DIR", store_env)];

    let dir_out = run(dir.path(), &env, &["plugin", "directory"]);
    assert!(dir_out.status.success(), "{}", stderr(&dir_out));
    assert!(stdout(&dir_out).contains(store_env));

    let inst_out = run(
        dir.path(),
        &env,
        &[
            "plugin",
            "install",
            local_src.to_str().expect("convert to UTF-8 string"),
        ],
    );
    assert!(inst_out.status.success(), "{}", stderr(&inst_out));
    assert!(stdout(&inst_out).contains("my-local-plugin"));

    let ls_out = run(dir.path(), &env, &["plugin", "ls"]);
    assert!(ls_out.status.success(), "{}", stderr(&ls_out));
    assert!(stdout(&ls_out).contains("Installed plugins"));
    assert!(stdout(&ls_out).contains("my-local-plugin"));

    let search_out = run(dir.path(), &env, &["plugin", "search", "my-local"]);
    assert!(search_out.status.success(), "{}", stderr(&search_out));
    assert!(stdout(&search_out).contains("my-local-plugin"));

    let dis_out = run(dir.path(), &env, &["plugin", "disable", "my-local-plugin"]);
    assert!(dis_out.status.success(), "{}", stderr(&dis_out));

    let en_out = run(dir.path(), &env, &["plugin", "enable", "my-local-plugin"]);
    assert!(en_out.status.success(), "{}", stderr(&en_out));

    let up_out = run(dir.path(), &env, &["plugin", "upgrade", "my-local-plugin"]);
    assert!(up_out.status.success(), "{}", stderr(&up_out));

    let rm_out = run(
        dir.path(),
        &env,
        &["plugin", "uninstall", "my-local-plugin"],
    );
    assert!(rm_out.status.success(), "{}", stderr(&rm_out));
    assert!(stdout(&rm_out).contains("Removed plugin `my-local-plugin`"));
}

#[test]
fn plugin_global_flags_verify_sync_and_audit_work_offline() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = tempfile::tempdir().expect("store dir");
    let local_src = dir.path().join("demo-verify");
    std::fs::create_dir_all(local_src.join("src")).expect("create directory");
    std::fs::write(
        local_src.join("Cargo.toml"),
        "[package]\nname = \"demo-verify\"\nversion = \"0.1.0\"\ndescription = \"Verify test plugin\"\n",
    )
    .expect("write test file");
    std::fs::write(
        local_src.join("src/lib.rs"),
        "pub fn ok() -> bool { true }\n",
    )
    .expect("write test file");
    std::fs::write(
        dir.path().join("sbase_config.toml"),
        "[plugins]\nenable = [\"block-resources\"]\n",
    )
    .expect("write test file");

    let store_path = store.path().to_str().expect("convert to UTF-8 string");

    // `--plugins-dir` overrides `SB_PLUGINS_DIR` and works with install/verify/sync/audit.
    let dir_out = run(
        dir.path(),
        &[],
        &["--plugins-dir", store_path, "plugin", "directory"],
    );
    assert!(dir_out.status.success(), "{}", stderr(&dir_out));
    assert!(stdout(&dir_out).contains(store_path));

    let inst_out = run(
        dir.path(),
        &[],
        &[
            "--plugins-dir",
            store_path,
            "plugin",
            "install",
            local_src.to_str().expect("convert to UTF-8 string"),
        ],
    );
    assert!(inst_out.status.success(), "{}", stderr(&inst_out));

    let verify_ok = run(
        dir.path(),
        &[],
        &["--plugins-dir", store_path, "plugin", "verify", "--json"],
    );
    assert!(
        verify_ok.status.success(),
        "stdout: {}\nstderr: {}",
        stdout(&verify_ok),
        stderr(&verify_ok)
    );
    let parsed_verify: serde_json::Value =
        serde_json::from_str(&stdout(&verify_ok)).expect("valid piped JSON from verify --json");
    assert_eq!(parsed_verify["ok"], true);
    assert_eq!(parsed_verify["plugins"][0]["name"], "demo-verify");

    // Break installed copy and verify `plugin verify` fails until `plugin sync` restores it.
    std::fs::remove_dir_all(store.path().join("installed").join("demo-verify"))
        .expect("remove directory");
    let verify_fail = run(
        dir.path(),
        &[],
        &["--plugins-dir", store_path, "plugin", "verify"],
    );
    assert!(!verify_fail.status.success());

    let sync_out = run(
        dir.path(),
        &[],
        &["--plugins-dir", store_path, "plugin", "sync", "--json"],
    );
    assert!(sync_out.status.success(), "{}", stderr(&sync_out));
    let parsed_sync: serde_json::Value =
        serde_json::from_str(&stdout(&sync_out)).expect("valid piped JSON from sync --json");
    assert_eq!(parsed_sync["entries"][0]["action"], "reinstalled");

    let verify_restored = run(
        dir.path(),
        &[],
        &["--plugins-dir", store_path, "plugin", "verify"],
    );
    assert!(
        verify_restored.status.success(),
        "{}",
        stderr(&verify_restored)
    );

    // `plugin audit --json` reports capabilities and trust cleanly.
    let audit_out = run(
        dir.path(),
        &[],
        &[
            "--plugins-dir",
            store_path,
            "plugin",
            "audit",
            "--all",
            "--json",
        ],
    );
    assert!(audit_out.status.success(), "{}", stderr(&audit_out));
    let parsed_audit: serde_json::Value =
        serde_json::from_str(&stdout(&audit_out)).expect("valid piped JSON from audit --json");
    assert!(parsed_audit["builtin"].is_array());
    assert_eq!(parsed_audit["installed"][0]["name"], "demo-verify");

    // `--no-plugins` disables config-file and env plugins, and refuses combining with `--plugin`.
    let no_plug_list = run(
        dir.path(),
        &[("SB_PLUGINS", "shield")],
        &["--no-plugins", "plugin", "list"],
    );
    assert!(no_plug_list.status.success(), "{}", stderr(&no_plug_list));
    let list_text = stdout(&no_plug_list);
    let shield_line = list_text
        .lines()
        .find(|line| line.starts_with("shield"))
        .expect("shield row");
    assert!(shield_line.contains(" no "), "{shield_line}");
    let block_line = list_text
        .lines()
        .find(|line| line.starts_with("block-resources"))
        .expect("block-resources row");
    assert!(block_line.contains(" no "), "{block_line}");

    let conflict = run(
        dir.path(),
        &[],
        &["--no-plugins", "--plugin", "shield", "plugin", "list"],
    );
    assert_eq!(conflict.status.code(), Some(2), "{}", stderr(&conflict));
    assert!(stderr(&conflict).contains("--no-plugins"));
}
