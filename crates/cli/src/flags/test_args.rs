//! The command line of `sbrs test`.
//!
//! `sbrs test` runs the project's tests through `cargo test` (or `cargo nextest`)
//! and hands every option to them as an `SB_*` variable, which the library reads
//! with [`Settings`]. The options are the rows of the library's option table
//! (`seleniumbase_rs::config::test_options`): this module builds one flag per
//! row from the table itself with a macro, so a row added there is a flag here
//! with no other change. The test selection/run flags (`-k`, `-m`, `-n`, `-s`,
//! `--list`) and the ones that choose what Cargo runs (`--test`, `--example`,
//! `--release`, `--features`) are written by hand in [`TestArgs`].
//!
//! A switch is `--flag`, which is true, or `--flag=false`; a flag the settings
//! file or the environment turned on can be turned off that way. Every flag is
//! spelled with `-` and also with `_` (`--no_sandbox`, see [`python_spellings`])
//! and under each of Python's aliases.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use seleniumbase_rs::browser::options::LaunchSwitch;
use seleniumbase_rs::cli::scripts::all_scripts;
use seleniumbase_rs::cli::scripts::run::{self, Runner, TestRun, TestTarget};
use seleniumbase_rs::cli::scripts::run_filter::{self, NameFilter};
use seleniumbase_rs::cli::scripts::run_logs;
use seleniumbase_rs::config::settings::Settings;
use seleniumbase_rs::config::test_options::find_option;
use seleniumbase_rs::config::test_settings::TestData;
use seleniumbase_rs::core::test_run::ReportSettings;

use seleniumbase_rs::SeleniumBaseError;

use crate::failure::ArgumentError;
use crate::test_session::{self, Session};

/// Builds `TestOptions`, one flag for each row of the option table, and
/// `TestOptions::env`, which turns the flags that were given into `SB_*`
/// pairs.
///
/// A macro cannot make up a field name, so each flag takes the next name of the
/// list at the first call (`f000`, `f001`, ...): the list must be as long as
/// the table has flags (a test checks it). `this`, `out` and `sh` are passed
/// along so that every step of the expansion names the same variables.
macro_rules! test_options {
    ($($row:tt),+ $(,)?) => {
        test_options!(@next [this out sh]
            [
                f000 f001 f002 f003 f004 f005 f006 f007 f008 f009 f010 f011
                f012 f013 f014 f015 f016 f017 f018 f019 f020 f021 f022 f023
                f024 f025 f026 f027 f028 f029 f030 f031 f032 f033 f034 f035
                f036 f037 f038 f039 f040 f041 f042 f043 f044 f045 f046 f047
                f048 f049 f050 f051 f052 f053 f054 f055 f056 f057 f058 f059
                f060 f061 f062 f063 f064 f065 f066 f067 f068 f069 f070 f071
                f072 f073 f074 f075 f076 f077 f078 f079 f080 f081 f082 f083
                f084 f085 f086 f087 f088 f089 f090 f091 f092 f093 f094 f095
                f096 f097 f098 f099 f100 f101 f102 f103 f104 f105 f106 f107
                f108 f109 f110 f111 f112 f113 f114 f115 f116 f117 f118 f119
                f120 f121 f122 f123 f124 f125 f126 f127 f128 f129 f130 f131
                f132 f133 f134 f135 f136 f137 f138 f139 f140 f141 f142 f143
                f144 f145 f146 f147 f148 f149 f150 f151 f152 f153 f154 f155
                f156 f157 f158 f159 f160 f161 f162 f163 f164 f165 f166 f167
                f168 f169 f170 f171 f172 f173 f174 f175 f176 f177 f178 f179
            ]
            [] [] $($row)+);
    };

    // No row is left: write the struct and the method.
    (@next [$this:ident $out:ident $sh:ident] $ids:tt [$($fields:tt)*] [$($pushes:tt)*]) => {
        /// The flags that come from the option table.
        #[derive(Debug, usage::Args)]
        #[usage(args_override_self = false)]
        pub(crate) struct TestOptions {
            $($fields)*
        }

        impl TestOptions {
            /// The `SB_*` variables of the flags that were given, in the order of the
            /// table. A switch gives `true` or `false`; a flag that stands for a
            /// value of a variable (`--firefox`) gives that value.
            ///
            /// # Errors
            ///
            /// Returns a message when two such flags choose different values of one
            /// variable (`--firefox --chrome`).
            pub(crate) fn env(&self) -> Result<Vec<(&'static str, String)>, String> {
                let $this = self;
                let mut $out: Vec<(&'static str, String)> = Vec::new();
                let mut $sh: Vec<(&'static str, &'static str, &'static str)> = Vec::new();
                $($pushes)*
                shorthand_conflict(&$sh)?;
                Ok($out)
            }
        }
    };

    // The group a row belongs to, by the path of its field.
    (@next $names:tt $ids:tt $fields:tt $pushes:tt (test.data.$leaf:ident, $($row:tt)*) $($more:tt)*) => {
        test_options!(@alias "Test data" $names $ids $fields $pushes ($($row)*) $($more)*);
    };
    (@next $names:tt $ids:tt $fields:tt $pushes:tt (test.$leaf:ident, $($row:tt)*) $($more:tt)*) => {
        test_options!(@alias "Test run, debugging and reports" $names $ids $fields $pushes ($($row)*) $($more)*);
    };
    (@next $names:tt $ids:tt $fields:tt $pushes:tt (report.$leaf:ident, $($row:tt)*) $($more:tt)*) => {
        test_options!(@alias "Test run, debugging and reports" $names $ids $fields $pushes ($($row)*) $($more)*);
    };
    (@next $names:tt $ids:tt $fields:tt $pushes:tt (run.record_sleep, $($row:tt)*) $($more:tt)*) => {
        test_options!(@alias "Test run, debugging and reports" $names $ids $fields $pushes ($($row)*) $($more)*);
    };

    // The recorder switches are switches of the browser, but options of the test run.
    (@next $names:tt $ids:tt $fields:tt $pushes:tt (browser.switches, "rec", $($row:tt)*) $($more:tt)*) => {
        test_options!(@alias "Test run, debugging and reports" $names $ids $fields $pushes ("rec", $($row)*) $($more)*);
    };
    (@next $names:tt $ids:tt $fields:tt $pushes:tt (browser.switches, "rec-gherkin", $($row:tt)*) $($more:tt)*) => {
        test_options!(@alias "Test run, debugging and reports" $names $ids $fields $pushes ("rec-gherkin", $($row)*) $($more)*);
    };
    (@next $names:tt $ids:tt $fields:tt $pushes:tt (browser.switches, "rec-print", $($row:tt)*) $($more:tt)*) => {
        test_options!(@alias "Test run, debugging and reports" $names $ids $fields $pushes ("rec-print", $($row)*) $($more)*);
    };
    (@next $names:tt $ids:tt $fields:tt $pushes:tt (browser.switches, "rec-script", $($row:tt)*) $($more:tt)*) => {
        test_options!(@alias "Test run, debugging and reports" $names $ids $fields $pushes ("rec-script", $($row)*) $($more)*);
    };


    (@next $names:tt $ids:tt $fields:tt $pushes:tt ($($path:ident).+, $($row:tt)*) $($more:tt)*) => {
        test_options!(@alias "Browser and page options" $names $ids $fields $pushes ($($row)*) $($more)*);
    };

    // The aliases of a row become `aliases = [..],`, or nothing when it has none: the derive
    // refuses an empty list.
    (@alias $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [], $($row:tt)*) $($more:tt)*) => {
        test_options!(@kind $h $names $ids $fields $pushes ($long, [], $($row)*) $($more)*);
    };
    (@alias $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($a:tt)+], $($row:tt)*) $($more:tt)*) => {
        test_options!(@kind $h $names $ids $fields $pushes
            ($long, [aliases = [$($a)+],], $($row)*) $($more)*);
    };

    // Rows that are no flag of `sbrs test`: `--all-scripts` is written by hand, a variable
    // with no flag and a keyword of `SB(...)` have none.
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ("all-scripts", $($row:tt)*) $($more:tt)*) => {
        test_options!(@next $names $ids $fields $pushes $($more)*);
    };
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [env($t:ident)], $help:tt) $($more:tt)*) => {
        test_options!(@next $names $ids $fields $pushes $($more)*);
    };
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [na($why:tt)], $help:tt) $($more:tt)*) => {
        test_options!(@next $names $ids $fields $pushes $($more)*);
    };

    // A switch: `--flag`, `--flag=true` or `--flag=false`.
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [switch], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* default_missing = "true", require_equals,
                choices("true", "false"), help = $help, help_heading = $h)]]
            [switch $env] $($more)*);
    };
    // A switch that is one entry of `browser.switches`: the same flag as any other switch.
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [switch_in($v:ident, $k:literal)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* default_missing = "true", require_equals,
                choices("true", "false"), help = $help, help_heading = $h)]]
            [switch $env] $($more)*);
    };

    // A switch that stands for a value of a variable: `--firefox` is `SB_BROWSER=firefox`.
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [sets($v:tt)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* default_missing = "true", require_equals,
                choices("true", "false"), help = $help, help_heading = $h)]]
            [sets $env $v $long] $($more)*);
    };
    // Options that are accepted and ignored: hidden from help and completion.
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [noop($why:tt)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* hide, default_missing = "true", require_equals,
                choices("true", "false"), help = $help, help_heading = $h)]]
            [none] $($more)*);
    };
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [cli($why:tt)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* hide, default_missing = "true", require_equals,
                choices("true", "false"), help = $help, help_heading = $h)]]
            [none] $($more)*);
    };

    // Options with a value, by what the value is.
    // The two that take folders, for the shell's completion.
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ("user-data-dir", [$($al:tt)*], $sb:tt, $env:tt, [value(Path)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = "user-data-dir", $($al)* value_name = "DIR",
                value_hint = usage::ValueHint::DirPath, help = $help, help_heading = $h)]]
            [value $env] $($more)*);
    };
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ("extension-dir", [$($al:tt)*], $sb:tt, $env:tt, [value(Path)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = "extension-dir", $($al)* value_name = "DIR",
                value_hint = usage::ValueHint::DirPath, help = $help, help_heading = $h)]]
            [value $env] $($more)*);
    };

    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [value(Path)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* value_name = "PATH",
                value_hint = usage::ValueHint::AnyPath, help = $help, help_heading = $h)]]
            [value $env] $($more)*);
    };
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [value(Url)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* value_name = "URL",
                value_hint = usage::ValueHint::Url, help = $help, help_heading = $h)]]
            [value $env] $($more)*);
    };
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [value(Runner)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* value_name = "RUNNER",
                choices("cargo", "nextest"), help = $help, help_heading = $h)]]
            [value $env] $($more)*);
    };
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [value(Mode)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* value_name = "MODE",
                choices("webdriver", "cdp", "uc"), help = $help, help_heading = $h)]]
            [value $env] $($more)*);
    };
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [value(Strategy)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* value_name = "STRATEGY",
                choices("normal", "eager", "none"), help = $help, help_heading = $h)]]
            [value $env] $($more)*);
    };
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [value(Preset)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* value_name = "PRESET",
                choices("burp", "zap", "mitmproxy", "charles", "proxyman"), help = $help, help_heading = $h)]]
            [value $env] $($more)*);
    };
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [value(Browser)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* value_name = "BROWSER",
                choices("chrome", "chromium", "edge", "firefox", "brave", "comet", "opera",
                    "safari", "ie", "cft", "chs"),
                choices_strict = false, help = $help, help_heading = $h)]]
            [value $env] $($more)*);
    };
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [value(Seconds)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* value_name = "SECONDS",
                value_hint = usage::ValueHint::Other, help = $help, help_heading = $h)]]
            [value $env] $($more)*);
    };
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [value(Count)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* value_name = "COUNT",
                value_hint = usage::ValueHint::Other, help = $help, help_heading = $h)]]
            [value $env] $($more)*);
    };
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [value($t:ident)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* value_name = "VALUE",
                value_hint = usage::ValueHint::Other, help = $help, help_heading = $h)]]
            [value $env] $($more)*);
    };
    // `--env` takes one of Python's environments; the value is checked when the run is planned.
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [custom(Env, $f:path)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* value_name = "ENV",
                choices("qa", "rc", "staging", "develop", "production", "performance",
                    "replica", "fedramp", "offline", "online", "master", "remote", "legacy",
                    "local", "alpha", "beta", "demo", "gdpr", "main", "test", "gov", "new",
                    "old", "uat"),
                choices_strict = false, help = $help, help_heading = $h)]]
            [value $env] $($more)*);
    };
    (@kind $h:tt $names:tt $ids:tt $fields:tt $pushes:tt ($long:tt, [$($al:tt)*], $sb:tt, $env:tt, [custom($t:ident, $f:path)], $help:tt) $($more:tt)*) => {
        test_options!(@emit $names $ids $fields $pushes
            [#[usage(long = $long, $($al)* value_name = "VALUE",
                value_hint = usage::ValueHint::Other, help = $help, help_heading = $h)]]
            [value $env] $($more)*);
    };

    // Takes the next field name and writes the field and the code that reads it.
    (@emit [$this:ident $out:ident $sh:ident] [$id:ident $($ids:ident)*] [$($f:tt)*] [$($p:tt)*]
        [$($attr:tt)*] [switch $env:tt] $($more:tt)*) => {
        test_options!(@next [$this $out $sh] [$($ids)*]
            [$($f)* $($attr)* $id: Option<bool>,]
            [$($p)* if let Some(on) = $this.$id { $out.push(($env, on.to_string())); }]
            $($more)*);
    };
    (@emit [$this:ident $out:ident $sh:ident] [$id:ident $($ids:ident)*] [$($f:tt)*] [$($p:tt)*]
        [$($attr:tt)*] [sets $env:tt $v:tt $long:tt] $($more:tt)*) => {
        test_options!(@next [$this $out $sh] [$($ids)*]
            [$($f)* $($attr)* $id: Option<bool>,]
            [$($p)* if $this.$id == Some(true) {
                $out.push(($env, ($v).to_owned()));
                $sh.push(($env, $v, $long));
            }]
            $($more)*);
    };
    (@emit [$this:ident $out:ident $sh:ident] [$id:ident $($ids:ident)*] [$($f:tt)*] [$($p:tt)*]
        [$($attr:tt)*] [value $env:tt] $($more:tt)*) => {
        test_options!(@next [$this $out $sh] [$($ids)*]
            [$($f)* $($attr)* $id: Option<String>,]
            [$($p)* if let Some(text) = &$this.$id { $out.push(($env, text.clone())); }]
            $($more)*);
    };
    (@emit [$this:ident $out:ident $sh:ident] [$id:ident $($ids:ident)*] [$($f:tt)*] [$($p:tt)*]
        [$($attr:tt)*] [none] $($more:tt)*) => {
        test_options!(@next [$this $out $sh] [$($ids)*]
            [$($f)* $($attr)* $id: Option<bool>,]
            [$($p)*]
            $($more)*);
    };
}

seleniumbase_rs::sb_test_options!(test_options);

/// Refuses two flags that choose different values of one variable.
pub(crate) fn shorthand_conflict(
    sets: &[(&'static str, &'static str, &'static str)],
) -> Result<(), String> {
    for (at, (env, value, flag)) in sets.iter().enumerate() {
        if let Some((_, _, other)) = sets[..at]
            .iter()
            .find(|(other_env, other_value, _)| other_env == env && other_value != value)
        {
            return Err(format!(
                "--{other} and --{flag} both choose {env}: give only one of them"
            ));
        }
    }
    Ok(())
}

/// The arguments of `sbrs test`.
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct TestArgs {
    /// Run only the tests whose name contains this text.
    #[usage(value_hint = usage::ValueHint::Other, conflicts("--example"))]
    pub(crate) filter: Option<String>,
    /// Run one integration test file from tests/.
    #[usage(long, value_name = "NAME", value_hint = usage::ValueHint::Other, conflicts("--example"))]
    pub(crate) test: Option<String>,
    /// Run one example from examples/ instead of the tests.
    #[usage(long, value_name = "NAME", value_hint = usage::ValueHint::Other)]
    pub(crate) example: Option<String>,
    /// Build with the release profile.
    #[usage(long, bool_value)]
    pub(crate) release: bool,
    /// Cargo features to enable, separated by commas.
    #[usage(long, delimiter = ',', value_hint = usage::ValueHint::Other)]
    pub(crate) features: Vec<String>,
    /// Select tests by name, as pytest's -k: `login or signup`, `not slow`, `(a or b) and not c`.
    #[usage(short = 'k', value_name = "EXPR", value_hint = usage::ValueHint::Other)]
    pub(crate) keyword: Option<String>,
    /// Select tests by marker, as pytest's -m. A marker is a module name: `-m smoke` runs
    /// the tests in `mod smoke`.
    #[usage(short = 'm', value_name = "EXPR", value_hint = usage::ValueHint::Other)]
    pub(crate) marker: Option<String>,
    /// How many tests run at once, as pytest-xdist's -n: a number or `auto` (SB_THREADS).
    #[usage(short = 'n', long = "threads", value_name = "N|auto", value_hint = usage::ValueHint::Other)]
    pub(crate) threads: Option<String>,
    /// Show what the tests print as they run (pytest's -s).
    #[usage(short = 's', long = "no-capture", aliases = ["nocapture"], bool_value)]
    pub(crate) no_capture: bool,
    /// List the tests that would run and how many (`collected N items`) without running them.
    #[usage(long = "list", bool_value)]
    pub(crate) list: bool,
    /// Watch source and test files for changes and re-run affected tests.
    #[usage(long = "watch", bool_value, conflicts("--list"))]
    pub(crate) watch: bool,
    /// After the tests, run every example of the packages with `cargo run --example`.
    #[usage(long = "all-scripts", bool_value)]
    pub(crate) all_scripts: bool,
    /// Open the HTML report or the dashboard in a browser window when the tests end, and wait
    /// until the window is closed.
    #[usage(long = "show-report", bool_value)]
    pub(crate) show_report: bool,
    #[usage(flatten)]
    pub(crate) options: TestOptions,
    /// Arguments for the test harness, after `--` (for example --exact).
    #[usage(double_dash = "required", value_hint = usage::ValueHint::Other)]
    pub(crate) harness_args: Vec<String>,
}

/// Rewrites the `_` spellings of Python's flags (`--no_sandbox`, `--demo_sleep=2`) to the
/// `-` spelling the command line declares. Only a word that spells a row of the option table
/// is changed, and nothing after a `--`.
pub(crate) fn python_spellings(words: Vec<OsString>) -> Vec<OsString> {
    let mut after_dashes = false;
    words
        .into_iter()
        .map(|word| {
            if after_dashes {
                return word;
            }
            let Some(text) = word.to_str() else {
                return word;
            };
            if text == "--" {
                after_dashes = true;
                return word;
            }
            if !text.starts_with("--") || !text.contains('_') {
                return word;
            }
            let (name, value) = match text.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (text, None),
            };
            if !name.contains('_') || find_option(name).is_none() {
                return word;
            }
            let mut fixed = name.replace('_', "-");
            if let Some(value) = value {
                fixed.push('=');
                fixed.push_str(value);
            }
            OsString::from(fixed)
        })
        .collect()
}

/// Resolves `path` to its canonical form when it exists, returning `None` if not found.
fn canonicalize_if_present(path: &Path) -> std::io::Result<Option<PathBuf>> {
    match std::fs::canonicalize(path) {
        Ok(canonical) => Ok(Some(canonical)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn reset_folders_blocking(
    dirs: &[PathBuf],
    run_root: Option<&Path>,
    archive_logs: bool,
    archive_downloads: bool,
) -> std::io::Result<()> {
    let stamp = run_logs::unix_stamp();
    let run_root = match run_root {
        Some(root) => canonicalize_if_present(root)?,
        None => None,
    };
    for dir in dirs {
        // The logs of the folder a run was opened in are the run's to clear or archive.
        let is_run_root = match run_root.as_deref() {
            Some(root) => canonicalize_if_present(dir)?.is_some_and(|dir| dir == root),
            None => false,
        };
        if !is_run_root
            && let run_logs::Reset::Archived(to) =
                run_logs::reset_logs(dir, run_logs::OldFiles::archive_if(archive_logs), stamp)?
        {
            eprintln!("Archived the logs of {} in {}", dir.display(), to.display());
        }
        if let run_logs::Reset::Archived(to) = run_logs::reset_downloads(
            dir,
            run_logs::OldFiles::archive_if(archive_downloads),
            stamp,
        )? {
            eprintln!(
                "Archived the downloads of {} in {}",
                dir.display(),
                to.display()
            );
        }
    }
    Ok(())
}

fn argument_error(message: impl Into<String>) -> ArgumentError {
    ArgumentError::new("test", message)
}

fn argument_error_from(source: impl std::error::Error + Send + Sync + 'static) -> ArgumentError {
    ArgumentError::with_source("test", source)
}

/// The text of a configuration error without its kind.
fn plain(error: SeleniumBaseError) -> String {
    match error.into_kind() {
        seleniumbase_rs::ErrorKind::InvalidConfig(message) => message,
        other => other.to_string(),
    }
}

/// What a planned `sbrs test` does besides running the tests.
#[derive(Debug)]
pub(crate) struct Plan {
    /// The Cargo command of the tests.
    pub(crate) run: TestRun,
    pub(crate) runner: Runner,
    /// List the tests and exit (`--list`).
    pub(crate) list: bool,
    /// An example is run, so the folders to reset are the working directory's.
    pub(crate) example: bool,
    pub(crate) archive_logs: bool,
    pub(crate) archive_downloads: bool,
    /// Run every example after the tests.
    pub(crate) all_scripts: Option<AllScripts>,
    /// The run of the tests, which `sbrs test` opens before Cargo and finishes after it. None
    /// for a listing and for an example, which are no test run.
    pub(crate) report: Option<ReportPlan>,
}

/// The run of a `sbrs test`, as planned.
#[derive(Debug)]
pub(crate) struct ReportPlan {
    /// What the run writes and keeps.
    pub(crate) settings: ReportSettings,
    /// The id the processes of the tests find the run by (`SB_RUN_ID`).
    pub(crate) run_id: String,
    /// Open the report in a browser window when the run ends.
    pub(crate) show_report: bool,
}

/// The variables of the options that decide what a run writes and keeps.
const REPORT_VARIABLES: [&str; 11] = [
    "SB_DASHBOARD",
    "SB_DASH_TITLE",
    "SB_HTML",
    "SB_JUNIT_XML",
    "SB_ALLURE_DIR",
    "SB_ARCHIVE_LOGS",
    "SB_LIST_FAIL_PAGE",
    "SB_SAVE_SCREENSHOT",
    "SB_NO_SCREENSHOT",
    "SB_WITH_DB_REPORTING",
    "SB_DATABASE_ENV",
];

/// Variables holding paths made absolute because Cargo runs inside each package's directory.
const ABSOLUTE_PATH_VARS: &[&str] = &["SB_HTML", "SB_JUNIT_XML", "SB_ALLURE_DIR"];

/// Browser recorder switches that force single-threaded test execution.
const RECORDER_SWITCHES: &[(&str, LaunchSwitch)] = &[
    ("SB_RECORDER", LaunchSwitch::RecorderMode),
    ("SB_REC_PRINT", LaunchSwitch::RecPrint),
    ("SB_REC_GHERKIN", LaunchSwitch::RecGherkin),
    ("SB_REC_SCRIPT", LaunchSwitch::RecScript),
];

/// Read-only view over the parsed `SB_*` flag pairs.
#[derive(Clone, Copy)]
struct OptionFlags<'a>(&'a [(&'static str, String)]);

impl<'a> OptionFlags<'a> {
    fn get(self, name: &str) -> Option<&'a str> {
        self.0
            .iter()
            .rev()
            .find(|(var, _)| *var == name)
            .map(|(_, value)| value.as_str())
    }

    fn is_on(self, name: &str, fallback: bool) -> bool {
        self.get(name).map_or(fallback, |value| value == "true")
    }
}

/// How `--all-scripts` runs the examples.
#[derive(Debug)]
pub(crate) struct AllScripts {
    pub(crate) release: bool,
    pub(crate) features: Vec<String>,
    pub(crate) env: Vec<(String, String)>,
    pub(crate) timeout: Duration,
}

impl TestArgs {
    /// The value of `--settings-file` (or `--settings`), if it was given.
    pub(crate) fn settings_file(&self) -> Option<String> {
        self.options.env().ok().and_then(|pairs| {
            pairs
                .into_iter()
                .rev()
                .find(|(name, _)| *name == "SB_SETTINGS_FILE")
                .map(|(_, value)| value)
        })
    }

    /// Works out what to run. `forwarded` is the environment the options before the command
    /// ask for; `config` is the settings file named by `-c` or `--settings-file`.
    ///
    /// # Errors
    ///
    /// An [`ArgumentError`] for a value or a combination of options the run cannot use.
    pub(crate) fn plan(
        &self,
        settings: &Settings,
        forwarded: Vec<(String, String)>,
        config: Option<&str>,
    ) -> Result<Plan, ArgumentError> {
        let pairs = self.options.env().map_err(argument_error)?;
        let flags = OptionFlags(&pairs);
        let exported = export_env_pairs(&pairs)?;
        let runner = resolve_runner(flags, settings)?;
        let debug = active_debug_flag(flags, settings, runner)?;
        let threads = parse_threads(self.threads.as_deref(), settings.test.threads)?;
        let (target, name_filter) = self.resolve_target_and_filter(runner)?;
        let example = matches!(target, TestTarget::Example(_));

        let mut run = self.base_test_run(target, runner, name_filter, debug.is_some());
        run = apply_run_threads(run, debug.is_some(), is_recording(flags, settings), threads);
        run = append_run_env(
            run,
            &forwarded,
            &exported,
            self.threads.as_deref(),
            config.or(flags.get("SB_SETTINGS_FILE")),
        );

        let report = if self.list || example {
            None
        } else {
            let (updated_run, report) = self.attach_report_env(run, settings, &exported)?;
            run = updated_run;
            Some(report)
        };

        let all_scripts = self.plan_all_scripts(flags, settings, &forwarded, &exported);
        Ok(Plan {
            run,
            runner,
            list: self.list,
            example,
            archive_logs: flags.is_on("SB_ARCHIVE_LOGS", settings.report.archive_logs),
            archive_downloads: flags
                .is_on("SB_ARCHIVE_DOWNLOADS", settings.report.archive_downloads),
            all_scripts,
            report,
        })
    }

    fn resolve_target_and_filter(
        &self,
        runner: Runner,
    ) -> Result<(TestTarget, NameFilter), ArgumentError> {
        if self.filter.is_some() && self.keyword.is_some() {
            return Err(argument_error("give either FILTER or -k, not both"));
        }
        let name_filter =
            run_filter::translate(self.keyword.as_deref(), self.marker.as_deref(), runner)
                .map_err(argument_error_from)?;

        let target = match (&self.test, &self.example) {
            (_, Some(name)) => TestTarget::Example(name.clone()),
            (Some(name), None) => TestTarget::Test(name.clone()),
            (None, None) => TestTarget::All,
        };
        if matches!(target, TestTarget::Example(_)) && self.list {
            return Err(argument_error(
                "--list lists tests, and an example has none",
            ));
        }
        if self.all_scripts && !matches!(target, TestTarget::All) {
            return Err(argument_error(
                "--all-scripts runs after all the tests: it cannot be combined with --test or --example",
            ));
        }
        Ok((target, name_filter))
    }

    fn base_test_run(
        &self,
        target: TestTarget,
        runner: Runner,
        name_filter: NameFilter,
        debug: bool,
    ) -> TestRun {
        let mut run = TestRun::new()
            .target(target)
            .release(self.release)
            .features(self.features.clone())
            .runner(runner)
            .list(self.list)
            .nocapture(self.no_capture || debug)
            .name_filter(name_filter)
            .harness_args(self.harness_args.clone());
        if let Some(filter) = &self.filter {
            run = run.filter(filter);
        }
        run
    }

    fn attach_report_env(
        &self,
        run: TestRun,
        settings: &Settings,
        exported: &[(String, String)],
    ) -> Result<(TestRun, ReportPlan), ArgumentError> {
        let report = self.report_plan(settings, exported)?;
        let root = std::path::absolute(".").map_err(argument_error_from)?;
        let run = run
            .env(test_session::RUN_ID_VARIABLE, &report.run_id)
            .env(test_session::ROOT_VARIABLE, root.display().to_string());
        Ok((run, report))
    }

    fn plan_all_scripts(
        &self,
        flags: OptionFlags<'_>,
        settings: &Settings,
        forwarded: &[(String, String)],
        exported: &[(String, String)],
    ) -> Option<AllScripts> {
        let time_limit = flags
            .get("SB_TIME_LIMIT")
            .and_then(|text| text.trim().parse::<f64>().ok())
            .or(settings.test.time_limit)
            .filter(|seconds| seconds.is_finite() && *seconds > 0.0);
        self.all_scripts.then(|| {
            let mut env = forwarded.to_vec();
            env.extend(exported.iter().cloned());
            AllScripts {
                release: self.release,
                features: self.features.clone(),
                env,
                timeout: time_limit.map_or(all_scripts::DEFAULT_TIMEOUT, Duration::from_secs_f64),
            }
        })
    }

    /// The run of the tests: what the reports flags and the settings ask it to write.
    fn report_plan(
        &self,
        settings: &Settings,
        exported: &[(String, String)],
    ) -> Result<ReportPlan, ArgumentError> {
        let given: Vec<(&str, String)> = exported
            .iter()
            .filter(|(name, _)| REPORT_VARIABLES.contains(&name.as_str()))
            .map(|(name, value)| (name.as_str(), value.clone()))
            .collect();
        let mut with_flags = settings.clone();
        with_flags
            .apply_options(&given)
            .map_err(|e| argument_error(plain(e)))?;
        // A flag beats the variable of the same name, which beats the settings file.
        let report = ReportSettings::from_settings_with(&with_flags, |name| {
            given
                .iter()
                .rev()
                .find(|(var, _)| *var == name)
                .map(|(_, value)| value.clone())
                .or_else(|| std::env::var(name).ok())
        });
        if report.with_db_reporting && !cfg!(feature = "turso") {
            return Err(argument_error(
                "--with-db-reporting needs sbrs built with the turso feature: \
                 cargo install --path crates/cli --features turso",
            ));
        }
        if self.show_report && report.html.is_none() && !report.dashboard {
            return Err(argument_error("--show-report needs --html or --dashboard"));
        }
        Ok(ReportPlan {
            settings: report,
            run_id: test_session::new_run_id(),
            show_report: self.show_report,
        })
    }
}

fn export_env_pairs(
    pairs: &[(&'static str, String)],
) -> Result<Vec<(String, String)>, ArgumentError> {
    let mut exported = Vec::new();
    for (name, value) in pairs {
        let value = match *name {
            "SB_ENV" => TestData::parse_env(value).map_err(|e| argument_error(plain(e)))?,
            "SB_VARIABLES" => {
                TestData::parse_variables(value).map_err(|e| argument_error(plain(e)))?;
                value.clone()
            }
            "SB_SETTINGS_FILE" => continue,
            // The tests run in their package's folder, so a relative path would move.
            var if ABSOLUTE_PATH_VARS.contains(&var) => absolute_text(value),
            _ => value.clone(),
        };
        exported.push(((*name).to_owned(), value));
    }
    Ok(exported)
}

fn resolve_runner(flags: OptionFlags<'_>, settings: &Settings) -> Result<Runner, ArgumentError> {
    match flags
        .get("SB_TEST_RUNNER")
        .or(settings.test.runner.as_deref())
    {
        Some(text) => text.parse::<Runner>().map_err(argument_error_from),
        None => Ok(Runner::Cargo),
    }
}

fn active_debug_flag(
    flags: OptionFlags<'_>,
    settings: &Settings,
    runner: Runner,
) -> Result<Option<&'static str>, ArgumentError> {
    let debug = [
        ("SB_SBDB", "--sbdb", settings.test.debug_on_fail),
        (
            "SB_DEBUG_ON_START",
            "--debug-on-start",
            settings.test.debug_on_start,
        ),
        (
            "SB_DEBUG_ON_EXIT",
            "--debug-on-exit",
            settings.test.debug_on_exit,
        ),
    ]
    .into_iter()
    .find(|(var, _, fallback)| flags.is_on(var, *fallback))
    .map(|(_, name, _)| name);
    if let (Some(name), Runner::Nextest) = (debug, runner) {
        return Err(argument_error(format!(
            "{name} needs the cargo runner: nextest gives tests no standard input"
        )));
    }
    Ok(debug)
}

fn parse_threads(
    raw: Option<&str>,
    fallback: Option<usize>,
) -> Result<Option<usize>, ArgumentError> {
    match raw {
        Some("auto") => Ok(None),
        Some(text) => text
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
            .map(Some)
            .ok_or_else(|| {
                argument_error(format!(
                    "-n takes a number of threads or `auto`, not '{text}'"
                ))
            }),
        None => Ok(fallback),
    }
}

fn is_recording(flags: OptionFlags<'_>, settings: &Settings) -> bool {
    RECORDER_SWITCHES
        .iter()
        .any(|(var, switch)| flags.is_on(var, settings.browser.has(*switch)))
}

fn apply_run_threads(
    run: TestRun,
    debug: bool,
    recording: bool,
    threads: Option<usize>,
) -> TestRun {
    // A prompt needs the terminal to itself: one test at a time, and its output shown.
    if debug {
        return run.threads(1);
    }
    if recording {
        // The Recorder's breakpoint asks a person, so the tests take turns.
        if let Some(warning) = crate::recorder_flags::multi_process_warning(threads) {
            eprint!("{warning}");
        }
        return run.threads(1);
    }
    match threads {
        Some(count) => run.threads(count),
        None => run,
    }
}

fn append_run_env(
    mut run: TestRun,
    forwarded: &[(String, String)],
    exported: &[(String, String)],
    threads: Option<&str>,
    settings_file: Option<&str>,
) -> TestRun {
    for (name, value) in forwarded {
        run = run.env(name, value);
    }
    for (name, value) in exported {
        run = run.env(name, value);
    }
    if let Some(count) = threads.filter(|text| *text != "auto") {
        run = run.env("SB_THREADS", count.trim());
    }
    if let Some(file) = settings_file {
        // The tests run in their package's folder, so a relative path would move.
        run = run.env("SB_SETTINGS_FILE", absolute_text(file));
    }
    run
}

/// `text` as an absolute path, or as it is when the working directory cannot be read.
fn absolute_text(text: &str) -> String {
    std::path::absolute(text).map_or_else(|_| text.to_owned(), |path| path.display().to_string())
}

impl Plan {
    /// Does what the plan says and returns the exit status for `sbrs`.
    ///
    /// # Errors
    ///
    /// Returns the error of the folder reset or of starting `cargo`.
    pub(crate) async fn execute(&self) -> Result<i32, Box<dyn std::error::Error>> {
        let cwd = std::env::current_dir()?;
        let dirs = if self.example {
            vec![cwd.clone()]
        } else {
            run_logs::package_dirs(&cwd)
        };
        if self.list {
            return self.list_tests();
        }
        // The run clears or archives the `latest_logs` of the working directory itself.
        let session = self
            .report
            .as_ref()
            .map(|report| {
                Session::start(cwd.clone(), report.run_id.clone(), report.settings.clone())
            })
            .transpose()?;
        self.reset_folders(&dirs, session.as_ref().map(|_| cwd.as_path()))
            .await?;
        if let Some(banner) = session.as_ref().and_then(Session::banner) {
            println!("{banner}");
        }
        let status = self.run.status();
        let mut code = status
            .as_ref()
            .map_or(1, |status| status.code().unwrap_or(1));
        if status.is_ok()
            && let Some(all) = &self.all_scripts
        {
            let failed = Self::run_examples(all, &dirs)?;
            if failed && code == 0 {
                code = 1;
            }
        }
        if let Some(session) = session {
            let closing = session.finish().await;
            closing.print();
            if code == 0 && closing.report_missing {
                code = 1;
            }
            let show = self
                .report
                .as_ref()
                .is_some_and(|report| report.show_report);
            if let (true, Some(page)) = (show, &closing.page)
                && let Err(error) = test_session::show_report(page).await
            {
                eprintln!("warning: --show-report: {error}");
            }
        }
        status?;
        Ok(code)
    }

    /// Empties `latest_logs/` and `downloaded_files/` of each package, or moves them to
    /// the archives, as Python does at the start of a run.
    async fn reset_folders(
        &self,
        dirs: &[PathBuf],
        run_root: Option<&Path>,
    ) -> std::io::Result<()> {
        let dirs = dirs.to_vec();
        let run_root = run_root.map(Path::to_path_buf);
        let archive_logs = self.archive_logs;
        let archive_downloads = self.archive_downloads;
        tokio::task::spawn_blocking(move || {
            reset_folders_blocking(&dirs, run_root.as_deref(), archive_logs, archive_downloads)
        })
        .await
        .map_err(std::io::Error::other)?
    }

    /// Runs the examples and prints a line for each; whether any failed.
    fn run_examples(
        all: &AllScripts,
        dirs: &[PathBuf],
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let examples = all_scripts::find_examples(dirs, &all.features)?;
        let mut failed = false;
        for example in &examples {
            let command =
                all_scripts::example_command(example, all.release, &all.features, &all.env);
            let ended = all_scripts::run_with_limit(command, all.timeout);
            println!("{}", all_scripts::report_line(&example.name, &ended));
            failed |= !ended.is_ok();
        }
        println!("{} examples run", examples.len());
        Ok(failed)
    }

    /// `--list`: the names of the tests, then `collected N items`. Nothing runs.
    fn list_tests(&self) -> Result<i32, Box<dyn std::error::Error>> {
        let mut command = self.run.command();
        command.stdout(Stdio::piped()).stderr(Stdio::inherit());
        let output = command.output()?;
        if !output.status.success() {
            return Ok(output.status.code().unwrap_or(1));
        }
        let names = run::list_names(&String::from_utf8_lossy(&output.stdout), self.runner);
        for name in &names {
            println!("{name}");
        }
        println!("\ncollected {} items", names.len());
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use seleniumbase_rs::config::test_options::{OptionKind, TEST_OPTIONS};

    use super::*;
    use crate::{Cli, Commands};

    fn parse(words: &[&str]) -> TestArgs {
        let mut all = vec!["test"];
        all.extend_from_slice(words);
        let words: Vec<&std::ffi::OsStr> = all.iter().map(std::ffi::OsStr::new).collect();
        match Cli::parse_from(&words)
            .unwrap_or_else(|e| panic!("{all:?}: {e:?}"))
            .command
        {
            Commands::Test(args) => args,
            other => panic!("{all:?} parsed as {other:?}"),
        }
    }

    fn env(words: &[&str]) -> Vec<(&'static str, String)> {
        parse(words).options.env().expect("no conflict")
    }

    fn plan(words: &[&str]) -> Result<Plan, ArgumentError> {
        parse(words).plan(&Settings::default(), Vec::new(), None)
    }

    fn args_of(plan: &Plan) -> Vec<String> {
        plan.run
            .command()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    fn pair(name: &'static str, value: &str) -> (&'static str, String) {
        (name, value.to_owned())
    }

    #[test]
    fn a_switch_is_true_bare_and_false_when_told_so() {
        assert_eq!(env(&["--dark-mode"]), [pair("SB_DARK_MODE", "true")]);
        assert_eq!(env(&["--dark-mode=false"]), [pair("SB_DARK_MODE", "false")]);
        assert_eq!(env(&["--dark"]), [pair("SB_DARK_MODE", "true")]);
        assert!(env(&[]).is_empty());
    }

    #[test]
    fn a_value_option_gives_its_text() {
        assert_eq!(
            env(&["--demo-sleep", "2", "--data=abc", "--var1", "x"]),
            [
                pair("SB_DEMO_SLEEP", "2"),
                pair("SB_DATA", "abc"),
                pair("SB_VAR1", "x")
            ]
        );
    }

    #[test]
    fn a_shorthand_writes_the_value_of_its_variable() {
        assert_eq!(
            env(&["--firefox", "--headed", "--uc"]),
            [
                pair("SB_BROWSER", "firefox"),
                pair("SB_HEADLESS", "false"),
                pair("SB_MODE", "uc")
            ]
        );
        assert_eq!(env(&["--gui"]), [pair("SB_HEADLESS", "false")]);
        assert!(env(&["--firefox=false"]).is_empty());
    }

    #[test]
    fn two_shorthands_for_one_variable_are_refused() {
        let error = parse(&["--firefox", "--chrome"])
            .options
            .env()
            .expect_err("env should fail");
        assert_eq!(
            error,
            "--chrome and --firefox both choose SB_BROWSER: give only one of them"
        );
    }

    #[test]
    fn options_that_do_nothing_are_accepted() {
        assert!(env(&["--fast", "--with-selenium"]).is_empty());
    }

    #[test]
    fn the_report_flags_are_the_variables_of_their_rows() {
        assert_eq!(
            env(&["--html", "a.html", "--junitxml=b.xml", "--alluredir", "out"]),
            [
                pair("SB_HTML", "a.html"),
                pair("SB_JUNIT_XML", "b.xml"),
                pair("SB_ALLURE_DIR", "out")
            ]
        );
    }

    #[test]
    fn a_test_run_is_planned_with_its_reports_and_handed_to_cargo() {
        let plan = plan(&["--dashboard", "--html", "r.html", "--dash-title", "A_B"])
            .expect("build window plan");

        let report = plan.report.as_ref().expect("a test run has a run");
        assert!(report.settings.dashboard);
        assert_eq!(report.settings.title(), "A B");
        assert_eq!(
            report.settings.html,
            Some(std::path::absolute("r.html").expect("path::absolute should succeed")),
            "the tests run in their package's folder, so the path is made absolute"
        );
        assert!(report.run_id.starts_with("sbrs-"), "{}", report.run_id);
        let env_of = |name: &str| {
            plan.run
                .command()
                .get_envs()
                .find(|(key, _)| *key == name)
                .and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };
        assert_eq!(env_of("SB_RUN_ID"), Some(report.run_id.clone()));
        assert_eq!(
            env_of("SB_REPORT_ROOT").map(PathBuf::from),
            Some(std::env::current_dir().expect("read current directory"))
        );
    }

    #[test]
    fn a_listing_or_an_example_is_no_run() {
        assert!(
            plan(&["--list", "--dashboard"])
                .expect("build window plan")
                .report
                .is_none()
        );
        assert!(
            plan(&["--example", "demo", "--dashboard"])
                .expect("build window plan")
                .report
                .is_none()
        );
        assert!(
            plan(&["--dashboard"])
                .expect("build window plan")
                .report
                .is_some()
        );
    }

    #[test]
    fn show_report_needs_a_report_to_show() {
        let error = plan(&["--show-report"]).expect_err("plan should fail");
        assert!(
            format!("{error:?}").contains("--show-report needs --html or --dashboard"),
            "{error:?}"
        );
        assert!(plan(&["--show-report", "--dashboard"]).is_ok());
        assert!(plan(&["--show-report", "--html", "r.html"]).is_ok());
    }

    #[test]
    #[cfg(not(feature = "turso"))]
    fn db_reporting_needs_a_build_with_turso() {
        let error = plan(&["--with-db-reporting"]).expect_err("plan should fail");
        assert!(
            format!("{error:?}")
                .contains("--with-db-reporting needs sbrs built with the turso feature"),
            "{error:?}"
        );
    }

    #[test]
    fn every_row_of_the_table_is_a_flag_in_each_of_its_spellings() {
        let mut checked = 0;
        for row in TEST_OPTIONS.iter().filter(|row| row.kind.is_flag()) {
            if row.long == "all-scripts" {
                continue;
            }
            for spelling in row.flags() {
                let word = match row.kind {
                    OptionKind::Value(_) | OptionKind::Custom(_) => {
                        let value = match row.long {
                            "runner" => "cargo",
                            "mode" => "cdp",
                            "page-load-strategy" => "eager",
                            "browser" => "chrome",
                            "proxy-preset" => "burp",
                            _ => "x",
                        };
                        format!("--{spelling}={value}")
                    }
                    _ => format!("--{spelling}"),
                };
                let args = parse(&[word.as_str()]);
                let pairs = args.options.env().expect("one flag cannot conflict");
                match row.kind {
                    OptionKind::NoOp(_) | OptionKind::Cli(_) => assert!(pairs.is_empty()),
                    _ => assert_eq!(
                        pairs.first().map(|(name, _)| *name),
                        Some(row.env),
                        "{word}"
                    ),
                }
                checked += 1;
            }
        }
        assert!(checked > 150, "only {checked} spellings were checked");
    }

    #[test]
    fn the_list_of_field_names_is_long_enough_for_the_table() {
        // The macro stops with "no rules expected" when the list runs out; this fails first
        // when a row added to the table brings it near the end.
        let flags = TEST_OPTIONS
            .iter()
            .filter(|row| {
                !matches!(row.kind, OptionKind::Env(_) | OptionKind::NotAFlag(_))
                    && row.long != "all-scripts"
            })
            .count();
        assert!(
            flags + 10 <= 180,
            "{flags} flags: lengthen the list of names in test_options!"
        );
    }

    #[test]
    fn python_underscore_spellings_are_rewritten_before_the_parse() {
        let words = |list: &[&str]| -> Vec<OsString> { list.iter().map(OsString::from).collect() };
        assert_eq!(
            python_spellings(words(&[
                "--no_sandbox",
                "--demo_sleep=2",
                "--all_scripts",
                "--nosuch_flag",
                "--",
                "--no_sandbox"
            ])),
            words(&[
                "--no-sandbox",
                "--demo-sleep=2",
                "--all-scripts",
                "--nosuch_flag",
                "--",
                "--no_sandbox"
            ])
        );
        let args = parse(&["--no-sandbox"]);
        assert_eq!(
            args.options.env().expect("env should succeed"),
            [pair("SB_NO_SANDBOX", "true")]
        );
    }

    #[test]
    fn the_cargo_command_follows_the_options() {
        let plan = plan(&["login", "--release", "--features", "a,b", "-s", "-n", "3"])
            .expect("build window plan");
        assert_eq!(
            args_of(&plan),
            [
                "test",
                "--release",
                "--features",
                "a,b",
                "login",
                "--",
                "--test-threads",
                "3",
                "--nocapture"
            ]
        );
        let plan = self::plan(&["-n", "auto"]).expect("build window plan");
        assert_eq!(args_of(&plan), ["test"]);
    }

    #[test]
    fn k_and_m_become_filters_and_skips() {
        let built = plan(&["-k", "login or signup"]).expect("build window plan");
        assert_eq!(args_of(&built), ["test", "login", "signup"]);
        let built = plan(&["-k", "not admin"]).expect("build window plan");
        assert_eq!(args_of(&built), ["test", "--", "--skip", "admin"]);
        let built = plan(&["-m", "smoke"]).expect("build window plan");
        assert_eq!(args_of(&built), ["test", "smoke::"]);
        let built = plan(&["-k", "a and b", "--runner", "nextest"]).expect("build window plan");
        assert_eq!(
            args_of(&built),
            ["nextest", "run", "-E", "test(~a) and test(~b)"]
        );
        let error = plan(&["-k", "a and b"]).expect_err("plan should fail");
        assert!(
            error.to_string().contains("needs the nextest runner"),
            "{error}"
        );
        let error = plan(&["x", "-k", "y"]).expect_err("plan should fail");
        assert_eq!(error.to_string(), "give either FILTER or -k, not both");
    }

    #[test]
    fn collecting_lists_the_tests() {
        let built = plan(&["--list"]).expect("build window plan");
        assert!(built.list);
        assert_eq!(args_of(&built), ["test", "--", "--list"]);
        let error = plan(&["--list", "--example", "x"]).expect_err("plan should fail");
        assert!(error.to_string().contains("an example has none"), "{error}");
    }

    #[test]
    fn a_debug_mode_runs_one_test_at_a_time_with_its_output_shown() {
        for flag in [
            "--sbdb",
            "--debug-on-fail",
            "--debug",
            "--debug-on-start",
            "--debug-on-exit",
        ] {
            let built = plan(&[flag, "-n", "4"]).expect("build window plan");
            assert_eq!(
                args_of(&built),
                ["test", "--", "--test-threads", "1", "--nocapture"],
                "{flag}"
            );
        }
        let error = plan(&["--sbdb", "--runner", "nextest"]).expect_err("plan should fail");
        assert_eq!(
            error.to_string(),
            "--sbdb needs the cargo runner: nextest gives tests no standard input"
        );
        assert!(plan(&["--debug-on-start", "--runner=nextest"]).is_err());
    }

    #[test]
    fn the_recorder_runs_the_tests_one_at_a_time() {
        let one = ["test", "--", "--test-threads", "1"];
        for flag in ["--rec", "--rec-print", "--rec-gherkin", "--rec-script"] {
            assert_eq!(
                args_of(&plan(&[flag]).expect("build window plan")),
                one,
                "{flag}"
            );
        }
        assert_eq!(
            args_of(&plan(&["--rec", "-n", "4"]).expect("build window plan")),
            one
        );
        let mut settings = Settings::default();
        settings.browser.set(LaunchSwitch::RecorderMode, true);
        let built = parse(&[])
            .plan(&settings, Vec::new(), None)
            .expect("build window plan");
        assert_eq!(args_of(&built), one);
        assert_eq!(
            args_of(&plan(&["-n", "4"]).expect("build window plan")),
            ["test", "--", "--test-threads", "4"]
        );
    }

    #[test]
    fn a_debug_mode_of_the_settings_counts_too() {
        let mut settings = Settings::default();
        settings.test.debug_on_exit = true;
        let built = parse(&[])
            .plan(&settings, Vec::new(), None)
            .expect("build window plan");
        assert_eq!(
            args_of(&built),
            ["test", "--", "--test-threads", "1", "--nocapture"]
        );
        let built = parse(&["--debug-on-exit=false"])
            .plan(&settings, Vec::new(), None)
            .expect("build window plan");
        assert_eq!(args_of(&built), ["test"]);
        settings.test.runner = Some("nextest".into());
        assert!(parse(&[]).plan(&settings, Vec::new(), None).is_err());
    }

    #[test]
    fn a_bad_value_is_refused_before_cargo_runs() {
        let error = plan(&["--env", "nosuch"]).expect_err("plan should fail");
        let text = error.to_string();
        assert!(
            text.starts_with(
                "invalid value 'nosuch' for --env (SB_ENV): choose from qa, rc, staging"
            ),
            "{text}"
        );
        assert!(text.ends_with("old, uat"), "{text}");
        assert!(plan(&["--variables", "[1]"]).is_err());
        assert!(plan(&["--variables", "{'k': 1}"]).is_ok());
        assert!(plan(&["--runner", "cargo"]).is_ok());
        assert!(plan(&["-n", "0"]).is_err());
        assert!(plan(&["-n", "many"]).is_err());
        assert!(plan(&["--all-scripts", "--test", "x"]).is_err());
    }

    #[test]
    fn the_environment_has_the_forwarded_options_first_and_the_flags_after() {
        let built = parse(&["--env=QA", "-n", "2", "--variables={'k': 1}"])
            .plan(
                &Settings::default(),
                vec![("SB_HEADLESS".to_owned(), "true".to_owned())],
                Some("conf.toml"),
            )
            .expect("build window plan");
        let envs: Vec<(String, String)> = built
            .run
            .command()
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                )
            })
            .collect();
        let get = |name: &str| envs.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        assert_eq!(get("SB_HEADLESS").as_deref(), Some("true"));
        assert_eq!(get("SB_ENV").as_deref(), Some("qa"));
        assert_eq!(get("SB_THREADS").as_deref(), Some("2"));
        assert_eq!(get("SB_VARIABLES").as_deref(), Some("{'k': 1}"));
        let file = get("SB_SETTINGS_FILE").expect("exported");
        assert!(std::path::Path::new(&file).is_absolute() && file.ends_with("conf.toml"));
    }

    #[test]
    fn the_settings_file_flag_is_found() {
        assert_eq!(
            parse(&["--settings-file", "a.toml"])
                .settings_file()
                .as_deref(),
            Some("a.toml")
        );
        assert_eq!(
            parse(&["--settings=b.toml"]).settings_file().as_deref(),
            Some("b.toml")
        );
        assert_eq!(parse(&[]).settings_file(), None);
    }

    #[test]
    fn archiving_comes_from_the_flags_or_the_settings() {
        let built = plan(&["--archive-logs"]).expect("build window plan");
        assert!(built.archive_logs && !built.archive_downloads);
        let built = plan(&["--archive-downloads"]).unwrap_or_else(|_| unreachable!());
        assert!(built.archive_downloads);
        let mut settings = Settings::default();
        settings.report.archive_logs = true;
        let built = parse(&["--archive-logs=false"])
            .plan(&settings, Vec::new(), None)
            .expect("build window plan");
        assert!(!built.archive_logs);
    }
}
