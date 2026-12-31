//! Turning plugin names and options into a [`PluginSet`](seleniumbase_rs_plugin::PluginSet) (feature `plugins`).
//!
//! A program that wants a built-in plugin without writing code lists it by
//! name, in the `[plugins]` table of the settings file or in `SB_PLUGINS`
//! (see [`PluginSelection`](crate::config::plugins::PluginSelection)), and the launch builders resolve the names here
//! through a [`Registry`](seleniumbase_rs_plugin::Registry):
//!
//! * `builtin_registry` holds the official plugins whose cargo feature is on
//!   (`plugin-shield`, `plugin-block-resources`, `plugin-crx`, `plugin-fetcher`, `plugin-extractor`, `plugin-batcher`, `plugin-crawler`, `plugin-browser`, `plugin-imap`, `plugin-tor`, or
//!   `plugins-builtin` for all of them). A build with none has an empty
//!   registry, and every name is then unknown.
//! * `build` and `build_with` return a *strict* [`PluginSet`](seleniumbase_rs_plugin::PluginSet): it refuses a
//!   plugin that declares no metadata, and grants each plugin what it declares
//!   except Critical capabilities, as the command line will.
//! * A plugin from another crate joins by name through
//!   `Registry::with(Descriptor::of::<P>())` and `build_with`, or goes into a
//!   set directly with `PluginSet::with`.
//!
//! Two more jobs belong to the host: `run_task` runs the task of a plugin on a browser it
//! launches (`sbrs plugin run NAME`), and `test_start` / `test_end` are the entry the test
//! lifecycle calls so that plugins hear when a test starts and ends and may fail it.
//!
//! An unknown name, options for a plugin that is not enabled, options the
//! plugin does not accept, and a name enabled twice are all plugin errors
//! ([`Plugin`](crate::ErrorKind::Plugin)) before any browser starts. Nothing is
//! silently ignored.
//!
//! # Examples
//!
//! ```
//! use seleniumbase_rs::config::plugins::PluginSelection;
//! use seleniumbase_rs::plugin_host;
//!
//! // With no plugin feature on, the registry is empty and a name is unknown;
//! // the error says which names would have been accepted.
//! let selection = PluginSelection::new().enable("no-such-plugin");
//! let error = plugin_host::build(&selection).unwrap_err();
//! assert!(error.to_string().contains("no-such-plugin"));
//! ```

use seleniumbase_rs_plugin::{PluginError, PluginSet, PluginSpec, Registry};

use crate::base::plugins::PluginSelection;
use crate::error::SeleniumBaseError;

use crate::base::plugin_timer::timed;

/// The cargo features that add a built-in plugin, for messages.
const BUILTIN_FEATURES: &str = "plugin-shield, plugin-block-resources, plugin-crx, \
                                plugin-fetcher, plugin-extractor, plugin-batcher, plugin-crawler, \
                                plugin-browser, plugin-json-capture, plugin-proxy-health, \
                                plugin-renderer, plugin-response-cache, plugin-imap, plugin-tor \
                                (plugins-builtin turns them all on)";

/// The built-in plugins this build contains, by name.
///
/// The names are those whose cargo feature is on; the registry is empty when
/// none is.
#[must_use]
pub fn builtin_registry() -> Registry {
    let registry = {
        #[cfg(any(
            feature = "plugin-shield",
            feature = "plugin-fetcher",
            feature = "plugin-extractor",
            feature = "plugin-batcher",
            feature = "plugin-crawler",
            feature = "plugin-browser",
            feature = "plugin-json-capture",
            feature = "plugin-proxy-health",
            feature = "plugin-renderer",
            feature = "plugin-response-cache",
            feature = "plugin-crx"
        ))]
        {
            seleniumbase_rs_plugins_builtin::registry()
        }
        #[cfg(not(any(
            feature = "plugin-shield",
            feature = "plugin-fetcher",
            feature = "plugin-extractor",
            feature = "plugin-batcher",
            feature = "plugin-crawler",
            feature = "plugin-browser",
            feature = "plugin-json-capture",
            feature = "plugin-proxy-health",
            feature = "plugin-renderer",
            feature = "plugin-response-cache",
            feature = "plugin-crx"
        )))]
        {
            Registry::new()
        }
    };
    #[cfg(feature = "plugin-shield")]
    let registry = registry.with(seleniumbase_rs_plugin::Descriptor::of::<
        seleniumbase_rs_plugins_builtin::shield::Tor,
    >());
    #[cfg(feature = "plugin-block-resources")]
    let registry = registry.with(seleniumbase_rs_plugin::Descriptor::of::<
        seleniumbase_rs_plugin_block_resources::BlockResources,
    >());
    #[cfg(feature = "plugin-imap")]
    let registry = registry.with(seleniumbase_rs_plugin::Descriptor::of::<
        seleniumbase_rs_plugin_imap::Imap,
    >());
    registry
}

/// The plugins `selection` names, built from the built-in registry, as a
/// strict set.
///
/// # Errors
///
/// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) for an unknown name, options of a plugin that
/// is not enabled, options the plugin refuses, or a name enabled twice.
pub fn build(selection: &PluginSelection) -> Result<PluginSet, SeleniumBaseError> {
    build_with(&builtin_registry(), selection)
}

/// [`build`] with a registry of your own, such as the built-in one plus the
/// plugins of other crates.
///
/// # Errors
///
/// As [`build`].
pub fn build_with(
    registry: &Registry,
    selection: &PluginSelection,
) -> Result<PluginSet, SeleniumBaseError> {
    add_selection(PluginSet::strict(), registry, selection).map(timed)
}

/// Adds the plugins `selection` names to `set`, after those it holds.
///
/// A set that is empty becomes the registry's strict set, so a program that
/// uses names only gets the strict checks; a set that already holds plugins
/// keeps its own strictness.
///
/// # Errors
///
/// As [`build`].
pub(crate) fn add_selection(
    set: PluginSet,
    registry: &Registry,
    selection: &PluginSelection,
) -> Result<PluginSet, SeleniumBaseError> {
    let specs = specs_of(selection)?;
    if specs.is_empty() {
        return Ok(set);
    }
    for spec in &specs {
        if registry.get(&spec.name).is_none() {
            return Err(unknown(&spec.name, registry));
        }
    }
    // A set that holds nothing yet becomes strict; one with plugins keeps its own mode.
    // Settings an empty `set` carried (grants, say) are replaced along with it, so a caller
    // that wants them gives a set that already holds a plugin, or adds them to the result.
    let mut set = if set.is_empty() {
        PluginSet::strict()
    } else {
        set
    };
    for spec in &specs {
        let plugin = registry
            .build(spec)
            .map_err(|error| named(&spec.name, error))?;
        set = set
            .with_shared(plugin)
            .map_err(|error| named(&spec.name, error))?;
    }
    Ok(set)
}

/// The specs for `selection`: its names, in order, each with its options.
fn specs_of(selection: &PluginSelection) -> Result<Vec<PluginSpec>, SeleniumBaseError> {
    if let Some(stray) = selection
        .option_names()
        .find(|name| !selection.enabled().iter().any(|enabled| enabled == name))
    {
        return Err(SeleniumBaseError::plugin(
            stray,
            format!(
                "options were given for `{stray}`, which is not in `enable` ([plugins.{stray}]); \
                 add it to `enable`, or remove the options (a misspelled `enable` looks like \
                 this too)"
            ),
        ));
    }
    Ok(selection
        .enabled()
        .iter()
        .map(|name| {
            let spec = PluginSpec::new(name.clone());
            match selection.options_of(name) {
                Some(options) => spec.options(options.clone()),
                None => spec,
            }
        })
        .collect())
}

/// The error for a name `registry` does not know: the names it does, and how
/// the others get in.
fn unknown(name: &str, registry: &Registry) -> SeleniumBaseError {
    let known = registry.names();
    let known = if known.is_empty() {
        "none: this build has no built-in plugin".to_owned()
    } else {
        known.join(", ")
    };
    SeleniumBaseError::plugin(
        name,
        format!(
            "no plugin named `{name}` is available (known: {known}). The built-in plugins are \
             cargo features of seleniumbase-rs: {BUILTIN_FEATURES}. A plugin from another crate \
             is added with PluginSet::with, or by name through \
             Registry::with(Descriptor::of::<P>()) and plugin_host::build_with"
        ),
    )
}

/// `error` for the plugin called `name`, as the error of this crate.
fn named(name: &str, error: PluginError) -> SeleniumBaseError {
    match error {
        PluginError::Config(message) => {
            SeleniumBaseError::plugin(name, format!("its options were refused: {message}"))
        }
        other => SeleniumBaseError::plugin(name, other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use crate::error::ErrorKind;
    use std::sync::Arc;

    use seleniumbase_rs_plugin::{
        Capability, Category, Configurable, Descriptor, Metadata, Plugin, async_trait,
    };
    use serde_json::{Value, json};

    use super::*;

    /// A plugin that is built from `{"mode": "..."}` and refuses anything else.
    struct Dummy {
        mode: String,
    }

    #[async_trait]
    impl Plugin for Dummy {
        fn name(&self) -> &str {
            Self::NAME
        }

        fn metadata(&self) -> Metadata {
            Self::describe()
        }
    }

    impl Configurable for Dummy {
        const NAME: &'static str = "dummy";

        fn describe() -> Metadata {
            Metadata::new(Category::Core).capability(Capability::LaunchArgs)
        }

        fn configure(options: &Value) -> seleniumbase_rs_plugin::Result<Self> {
            let mode = match options {
                Value::Null => "default".to_owned(),
                Value::Object(map) if map.keys().all(|key| key == "mode") => map
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("default")
                    .to_owned(),
                other => {
                    return Err(PluginError::Config(format!("dummy: unexpected {other}")));
                }
            };
            Ok(Self { mode })
        }
    }

    /// A plugin that declares no metadata, which a strict set refuses.
    struct Legacy;

    #[async_trait]
    impl Plugin for Legacy {
        fn name(&self) -> &str {
            "legacy"
        }
    }

    fn registry() -> Registry {
        Registry::new().with(Descriptor::of::<Dummy>())
    }

    fn error_text(result: Result<PluginSet, SeleniumBaseError>) -> String {
        result.expect_err("an error").to_string()
    }

    #[test]
    fn names_become_a_strict_set_in_the_order_given() {
        let registry = Registry::new()
            .with(Descriptor::of::<Dummy>())
            .with(Descriptor::of::<Second>());
        let selection = PluginSelection::new().enable("second").enable("dummy");

        let set = build_with(&registry, &selection).expect("build with should succeed");

        assert_eq!(set.names(), ["second", "dummy"]);
        let with_legacy = set.with(Legacy).expect("register plugin in PluginSet");
        let context = seleniumbase_rs_plugin::LaunchContext {
            engine: seleniumbase_rs_plugin::Engine::Cdp,
            family: seleniumbase_rs_plugin::BrowserFamily::Chromium,
            headless: true,
            connecting: false,
        };
        assert!(
            with_legacy.check(&context).is_err(),
            "the set built from names is strict"
        );
    }

    /// A second declared plugin, for the order.
    struct Second;

    #[async_trait]
    impl Plugin for Second {
        fn name(&self) -> &str {
            Self::NAME
        }

        fn metadata(&self) -> Metadata {
            Self::describe()
        }
    }

    impl Configurable for Second {
        const NAME: &'static str = "second";

        fn describe() -> Metadata {
            Metadata::new(Category::Core)
        }

        fn configure(_options: &Value) -> seleniumbase_rs_plugin::Result<Self> {
            Ok(Self)
        }
    }

    #[test]
    fn nothing_selected_gives_the_set_back_untouched() {
        let set =
            build_with(&registry(), &PluginSelection::new()).expect("build with should succeed");
        assert!(set.is_empty());

        let existing = PluginSet::new()
            .with(Legacy)
            .expect("register plugin in PluginSet");
        let same = add_selection(existing, &registry(), &PluginSelection::new())
            .expect("add selection should succeed");
        assert_eq!(same.names(), ["legacy"]);
    }

    #[test]
    fn an_unknown_name_is_an_error_that_names_the_known_ones_and_the_way_in() {
        let selection = PluginSelection::new().enable("sheild");

        let text = error_text(build_with(&registry(), &selection));

        assert!(text.contains("`sheild`"), "{text}");
        assert!(text.contains("known: dummy"), "{text}");
        assert!(text.contains("plugin-shield"), "{text}");
        assert!(text.contains("plugins-builtin"), "{text}");
        for feature in [
            "plugin-block-resources",
            "plugin-crx",
            "plugin-fetcher",
            "plugin-extractor",
            "plugin-batcher",
            "plugin-crawler",
            "plugin-browser",
            "plugin-imap",
            "plugin-tor",
        ] {
            assert!(text.contains(feature), "{feature} in {text}");
        }
        let error = build_with(&registry(), &selection).expect_err("build with should fail");
        assert!(
            matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "sheild"),
            "{error:?}"
        );
    }

    #[test]
    fn with_no_plugin_in_the_registry_the_error_says_so() {
        let text = error_text(build_with(
            &Registry::new(),
            &PluginSelection::new().enable("shield"),
        ));
        assert!(
            text.contains("none: this build has no built-in plugin"),
            "{text}"
        );
    }

    #[test]
    fn options_reach_the_plugin_and_a_wrong_option_is_an_error_naming_it() {
        let ok = PluginSelection::new()
            .enable("dummy")
            .options("dummy", json!({ "mode": "strict" }));
        assert_eq!(
            build_with(&registry(), &ok)
                .expect("build with should succeed")
                .names(),
            ["dummy"]
        );

        let typo = PluginSelection::new()
            .enable("dummy")
            .options("dummy", json!({ "mdoe": "strict" }));
        let error = build_with(&registry(), &typo).expect_err("build with should fail");
        assert!(
            matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "dummy"),
            "{error:?}"
        );
        assert!(error.to_string().contains("mdoe"), "{error}");
    }

    #[test]
    fn options_for_a_plugin_that_is_not_enabled_are_an_error() {
        let selection = PluginSelection::new()
            .enable("dummy")
            .options("enabled", json!(["dummy"]));

        let error = build_with(&registry(), &selection).expect_err("build with should fail");

        assert!(
            matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "enabled"),
            "{error:?}"
        );
        assert!(error.to_string().contains("not in `enable`"), "{error}");
    }

    #[test]
    fn an_sb_plugins_list_that_replaces_the_names_still_builds() {
        // The file enables and configures dummy; SB_PLUGINS names something else or nothing.
        let from_file = || {
            PluginSelection::new()
                .enable("dummy")
                .options("dummy", json!({ "mode": "strict" }))
        };

        let mut off = from_file();
        off.set_enabled_from_list("");
        assert!(
            build_with(&registry(), &off)
                .expect("build with should succeed")
                .is_empty()
        );

        let mut other = from_file();
        other.set_enabled_from_list("second");
        let registry = Registry::new()
            .with(Descriptor::of::<Dummy>())
            .with(Descriptor::of::<Second>());
        assert_eq!(
            build_with(&registry, &other)
                .expect("build with should succeed")
                .names(),
            ["second"]
        );
    }

    #[test]
    fn a_name_enabled_twice_is_an_error() {
        let selection = PluginSelection::new().enable("dummy").enable("dummy");

        let error = build_with(&registry(), &selection).expect_err("build with should fail");

        assert!(
            matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "dummy"),
            "{error:?}"
        );
        assert!(error.to_string().contains("already in the set"), "{error}");
    }

    #[test]
    fn names_are_added_after_the_plugins_a_set_already_has() {
        let existing = PluginSet::new()
            .with(Legacy)
            .expect("register plugin in PluginSet");
        let selection = PluginSelection::new().enable("dummy");

        let set =
            add_selection(existing, &registry(), &selection).expect("add selection should succeed");

        assert_eq!(set.names(), ["legacy", "dummy"]);
        let again =
            add_selection(set, &registry(), &selection).expect_err("add selection should fail");
        assert!(again.to_string().contains("already in the set"), "{again}");
    }

    #[test]
    fn the_dummy_keeps_the_mode_it_was_given() {
        let plugin = Dummy::configure(&json!({ "mode": "strict" })).expect("configure plugin");
        assert_eq!(plugin.mode, "strict");
        assert_eq!(
            Dummy::configure(&Value::Null)
                .expect("configure plugin")
                .mode,
            "default"
        );
        let shared: Arc<dyn Plugin> = Arc::new(plugin);
        assert_eq!(shared.name(), "dummy");
    }

    #[cfg(feature = "plugin-shield")]
    #[test]
    fn the_builtin_registry_builds_shield_with_its_options() {
        assert!(builtin_registry().names().contains(&"shield"));

        let selection = PluginSelection::new()
            .enable("shield")
            .options("shield", json!({ "level": "strict" }));
        assert_eq!(
            build(&selection).expect("build instance").names(),
            ["shield"]
        );

        let bad = PluginSelection::new()
            .enable("shield")
            .options("shield", json!({ "level": "nope" }));
        let error = build(&bad).expect_err("build should fail");
        assert!(error.to_string().contains("shield"), "{error}");
    }

    #[cfg(feature = "plugin-browser")]
    #[test]
    fn the_builtin_registry_builds_browser_with_its_options() {
        assert!(builtin_registry().names().contains(&"browser"));
        let built = |options: serde_json::Value| {
            build(
                &PluginSelection::new()
                    .enable("browser")
                    .options("browser", options),
            )
        };

        assert_eq!(
            built(json!({ "session": "login" }))
                .expect("built should succeed")
                .names(),
            ["browser"]
        );
        // Saving a session needs Unix file permissions.
        if cfg!(unix) {
            assert_eq!(
                built(json!({
                    "session": "login",
                    "save_on_close": true,
                    "interactive": true,
                    "pause_message": "Sign in, then press Enter.",
                }))
                .expect("built should succeed")
                .names(),
                ["browser"]
            );
        }

        // Extension options absorbed from `crx` in v0.17.0 are accepted on `browser`.
        assert_eq!(
            built(json!({ "extension_dir": [] }))
                .expect("built should succeed")
                .names(),
            ["browser"]
        );

        // An option the plugin does not have is refused, not ignored, and so is
        // one without the option it needs.
        for bad in [
            json!({ "no_such_option": true }),
            json!({ "save_on_close": true }),
        ] {
            let error = built(bad).expect_err("built should fail");
            assert!(
                matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "browser"),
                "{error:?}"
            );
        }
    }

    #[cfg(feature = "plugin-imap")]
    #[test]
    fn the_builtin_registry_builds_imap_and_says_what_is_wrong_with_its_options() {
        crate::base::test_variable::with_password_set(
            module_path!(),
            "the_builtin_registry_builds_imap_and_says_what_is_wrong_with_its_options",
            || {
                assert!(builtin_registry().names().contains(&"imap"));
                let wrong = |options: Value| {
                    build(
                        &PluginSelection::new()
                            .enable("imap")
                            .options("imap", options),
                    )
                    .expect_err("build should fail")
                };

                // `host` has no default: the plugin's own message, under the plugin's name.
                let error =
                    build(&PluginSelection::new().enable("imap")).expect_err("build should fail");
                assert!(
                    matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "imap"),
                    "{error:?}"
                );
                assert!(
                    error.to_string().contains("imap: `host` is required"),
                    "{error}"
                );

                // The variable `password_env` names must be set when the plugin is built, and the
                // message names it (never a value).
                let error = wrong(json!({
                    "host": "imap.example.com",
                    "user": "me@example.com",
                    "password_env": "IMAP_TEST_UNSET_VARIABLE",
                }));
                let text = error.to_string();
                assert!(text.contains("IMAP_TEST_UNSET_VARIABLE"), "{text}");
                assert!(text.contains("password_env"), "{text}");

                // A name that does not start with IMAP_, MAIL_ or SB_ is refused whatever it holds, so a
                // settings file cannot point the plugin at a variable that holds another secret; the
                // variable is not read.
                let text = wrong(json!({
                    "host": "imap.example.com",
                    "user": "me@example.com",
                    "password_env": "GITHUB_TOKEN",
                }))
                .to_string();
                assert!(text.contains("starting with IMAP_, MAIL_ or SB_"), "{text}");

                // The password is not an option.
                let error = wrong(json!({ "host": "imap.example.com", "password": "hunter2" }));
                assert!(
                    error.to_string().contains("unknown option `password`"),
                    "{error}"
                );

                // With a variable that is set (the child process of the test has one) the plugin builds;
                // nothing connects until a wait starts.
                let good = PluginSelection::new().enable("imap").options(
                    "imap",
                    json!({
                        "host": "imap.example.com",
                        "user": "me@example.com",
                        "password_env": crate::base::test_variable::NAME,
                    }),
                );
                assert_eq!(build(&good).expect("build instance").names(), ["imap"]);
            },
        );
    }

    #[cfg(feature = "plugin-tor")]
    #[test]
    fn the_builtin_registry_builds_tor_and_refuses_an_address_that_is_not_loopback() {
        assert!(builtin_registry().names().contains(&"tor"));

        // Every option has a default, so the plugin builds with none; nothing connects until a
        // browser launches.
        let bare = build(&PluginSelection::new().enable("tor")).expect("build instance");
        assert_eq!(bare.names(), ["tor"]);

        let wrong = |options: Value| {
            build(&PluginSelection::new().enable("tor").options("tor", options))
                .expect_err("build should fail")
        };

        let error = wrong(json!({ "socks": "10.0.0.5:9050" }));
        assert!(
            matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "tor"),
            "{error:?}"
        );
        let text = error.to_string();
        assert!(
            text.contains("`socks` must be a loopback address"),
            "{text}"
        );
        assert!(text.contains("10.0.0.5:9050"), "{text}");

        // A control port needs its authentication, and a password is never an option.
        let text = wrong(json!({ "control": "127.0.0.1:9051" })).to_string();
        assert!(text.contains("control_auth"), "{text}");
        let text = wrong(json!({ "password": "hunter2" })).to_string();
        assert!(text.contains("unknown option `password`"), "{text}");
    }

    #[cfg(feature = "plugin-tor")]
    #[test]
    fn tor_is_for_a_chromium_browser_the_program_starts() {
        use seleniumbase_rs_plugin::{BrowserFamily, Engine, HostInfo, LaunchContext};

        let set = build(&PluginSelection::new().enable("tor")).expect("build instance");
        let launch = |family, connecting| LaunchContext {
            engine: Engine::Cdp,
            family,
            headless: true,
            connecting,
        };

        set.check(&launch(BrowserFamily::Chromium, false))
            .expect("plugin compatibility check should succeed");
        // Firefox cannot be routed this way, and a browser that is already running has its
        // proxy set: both are refused before anything starts.
        for (family, connecting) in [
            (BrowserFamily::Firefox, false),
            (BrowserFamily::Chromium, true),
        ] {
            let error = SeleniumBaseError::from(
                set.check(&launch(family, connecting))
                    .expect_err("check should fail"),
            );
            assert!(
                matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "tor"),
                "{family:?} connecting={connecting}: {error:?}"
            );
        }

        // The CDP engine gives the plugin what it needs; the WebDriver engine offers no browser
        // contexts, which the circuits of each context rest on, and is refused for that.
        let webdriver = HostInfo::webdriver(BrowserFamily::Chromium);
        let context = launch(BrowserFamily::Chromium, false);
        set.check_with(&context, &HostInfo::cdp())
            .expect("plugin compatibility check should succeed");
        let error = set
            .check_with(&context, &webdriver)
            .expect_err("check with should fail");
        assert!(
            matches!(&error, PluginError::Unsupported { capability, .. } if capability == "contexts"),
            "{error:?}"
        );
    }

    #[cfg(all(feature = "plugin-crx", feature = "plugin-browser"))]
    #[test]
    fn crx_and_browser_build_and_pass_launch_check_together() {
        let context = seleniumbase_rs_plugin::LaunchContext {
            engine: seleniumbase_rs_plugin::Engine::Cdp,
            family: seleniumbase_rs_plugin::BrowserFamily::Chromium,
            headless: true,
            connecting: false,
        };
        // Since `seleniumbase-rs-plugins` v0.17.0, extension loading (`crx`) is built into
        // `browser` and passes launch checks cleanly with empty extension lists.
        let selection = PluginSelection::new()
            .enable("browser")
            .options("browser", json!({ "crx": { "files": [] } }));
        let set = build(&selection).expect("build instance");
        assert_eq!(set.names(), ["browser"]);
        set.check(&context)
            .expect("plugin compatibility check should succeed");
    }

    #[cfg(all(
        feature = "plugin-shield",
        feature = "plugin-block-resources",
        feature = "plugin-fetcher",
        feature = "plugin-extractor",
        feature = "plugin-batcher",
        feature = "plugin-crawler",
        feature = "plugin-browser",
        feature = "plugin-json-capture",
        feature = "plugin-proxy-health",
        feature = "plugin-response-cache",
        feature = "plugin-imap",
        feature = "plugin-tor",
        feature = "plugin-crx"
    ))]
    #[test]
    fn plugins_builtin_knows_the_twelve_official_plugins() {
        let mut names = builtin_registry().names();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "batcher",
                "block-resources",
                "browser",
                "crawler",
                "extractor",
                "fetcher",
                "imap",
                "json-capture",
                "proxy-health",
                "response-cache",
                "shield",
                "tor"
            ]
        );
    }

    #[cfg(not(any(
        feature = "plugin-shield",
        feature = "plugin-block-resources",
        feature = "plugin-fetcher",
        feature = "plugin-extractor",
        feature = "plugin-batcher",
        feature = "plugin-crawler",
        feature = "plugin-browser",
        feature = "plugin-json-capture",
        feature = "plugin-proxy-health",
        feature = "plugin-response-cache",
        feature = "plugin-imap",
        feature = "plugin-tor",
        feature = "plugin-crx"
    )))]
    #[test]
    fn without_a_builtin_feature_the_registry_is_empty() {
        assert!(builtin_registry().names().is_empty());
    }
}
