//! The plugin hooks of ADR 004 for the WebDriver engine (feature `plugins`).
//!
//! [`BrowserSession::connect`](crate::BrowserSession::connect) calls these
//! when its configuration carries plugins: [`before_launch`] checks the set
//! and lets the plugins change the start-up settings, which go back into the
//! [`BrowserConfig`] before the driver is asked for a browser. Once the
//! session runs, [`SessionPlugins`] calls `on_browser`, gives each window the
//! packages and `on_page_created`, and calls `on_close` when it ends.
//!
//! Plugins see the browser and its windows through [`DriverBrowser`] and
//! [`DriverPage`]. On a Chromium browser they send protocol commands through
//! chromedriver's DevTools channel (`goog/cdp/execute`), which reaches the
//! window the session is on. Firefox and Safari have no such channel: `send`
//! is refused; when WebDriver BiDi is active on Firefox, `add_init_script`
//! installs a `script.addPreloadScript` preload function for all subsequent
//! navigations, while Safari and non-BiDi Firefox fall back to re-running the
//! script after each navigation of the session.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use seleniumbase_rs_plugin::{
    BrowserFamily, BrowserHandle, Engine, HostInfo, HostKind, LaunchContext, LaunchSettings,
    PageHandle, PluginError, PluginSet, ProfileView, Result as PluginResult, WebRtcPolicy,
    async_trait,
};
use serde_json::{Map, Value, json};
use thirtyfour::WebDriver;

use crate::base::config::{Browser, BrowserConfig};
use crate::base::devtools::CdpClient;
use crate::base::options::without_credentials;
use crate::base::options::{FirefoxOptions, FirefoxPreference};
use crate::common::poison::locked;
use crate::error::SeleniumBaseError;
use crate::plugin_host::{convert, guard};

/// The plugin API's family of `browser`.
///
/// # Errors
///
/// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) for Internet Explorer, which is none of the
/// families plugins are written for.
pub(crate) fn family_of(browser: Browser) -> Result<BrowserFamily, SeleniumBaseError> {
    match browser {
        Browser::Chrome
        | Browser::Chromium
        | Browser::Edge
        | Browser::Brave
        | Browser::Comet
        | Browser::Opera
        | Browser::Vivaldi
        | Browser::ChromeForTesting
        | Browser::ChromeHeadlessShell => Ok(BrowserFamily::Chromium),
        Browser::Firefox => Ok(BrowserFamily::Firefox),
        Browser::Safari => Ok(BrowserFamily::Safari),
        Browser::Remote => Err(SeleniumBaseError::plugin(
            "",
            "browser plugins need to know the browser, and --browser=remote leaves that to the \
             WebDriver server",
        )),

        Browser::InternetExplorer => Err(SeleniumBaseError::plugin(
            "",
            "browser plugins do not run with Internet Explorer, which is neither a Chromium \
             browser nor Firefox nor Safari",
        )),
    }
}

/// Whether the browser of `config` runs without a window. Safari always has
/// one, whatever the setting says.
fn headless_of(config: &BrowserConfig, family: BrowserFamily) -> bool {
    config.browser.headless && family != BrowserFamily::Safari
}

/// What the set checks its plugins against for `config`.
///
/// A session on a WebDriver server other than the local default counts as
/// attaching (`connecting`): this program does not start that browser itself.
pub(crate) fn launch_context(config: &BrowserConfig, family: BrowserFamily) -> LaunchContext {
    LaunchContext {
        engine: Engine::WebDriver,
        family,
        headless: headless_of(config, family),
        connecting: !config.is_default_webdriver_url(),
    }
}

/// The `browserName` the Tauri automation plugin
/// (tauri-plugin-sbrs-automation) answers a new session with.
const TAURI_BROWSER_NAME: &str = "tauri";

/// The family and the host the plugins run in, for a server whose session
/// answered with these `capabilities`.
///
/// Before a session exists only the configuration is known, and it names a
/// browser. A WebDriver server inside a Tauri app answers `browserName: tauri`
/// whatever the configuration says, and its window is an embedded webview, not
/// a Chromium browser, which supports far less.
pub(crate) fn host_for_server(
    family: BrowserFamily,
    capabilities: &Value,
) -> (BrowserFamily, HostInfo) {
    let embedded = capabilities
        .get("browserName")
        .and_then(Value::as_str)
        .is_some_and(|name| name.eq_ignore_ascii_case(TAURI_BROWSER_NAME));
    let bidi_active = capabilities
        .get("webSocketUrl")
        .and_then(Value::as_str)
        .is_some_and(|url| !url.is_empty());
    if embedded {
        (BrowserFamily::Embedded, HostInfo::embedded())
    } else if family == BrowserFamily::Firefox && bidi_active {
        (family, HostInfo::webdriver_firefox_bidi())
    } else {
        (family, HostInfo::webdriver(family))
    }
}

/// Checks `set` again once the session answered, against what the server says
/// it is.
///
/// # Errors
///
/// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) when the server is an embedded webview and a
/// plugin needs what a webview cannot give, or must start its own browser.
pub(crate) fn check_server(
    set: &PluginSet,
    family: BrowserFamily,
    capabilities: &Value,
) -> Result<(), SeleniumBaseError> {
    let (server_family, host) = host_for_server(family, capabilities);
    // A set with a plugin that declares nothing is not refused here, for the
    // reason `webdriver_host` gives: it has always run, and a call it makes that
    // a webview cannot take fails then.
    if host.kind() == HostKind::Embedded && !has_legacy(set) {
        // The window exists, and the app was started by someone else.
        let context = LaunchContext {
            engine: Engine::WebDriver,
            family: server_family,
            headless: false,
            connecting: true,
        };
        set.check_with(&context, &host)?;
    }
    Ok(())
}

/// Whether `set` holds a plugin that declares no metadata. Such a plugin is
/// treated as holding the legacy capabilities, `raw:cdp` among them.
fn has_legacy(set: &PluginSet) -> bool {
    set.audit().iter().any(|row| row.category.is_none())
}

/// The host the plugins of `set` are checked against for a WebDriver browser of
/// `family` (and optional Firefox WebDriver BiDi).
///
/// Firefox and Safari have no DevTools channel through WebDriver, so their host
/// refuses a plugin that needs `raw:cdp` or a `cdp:` domain; when Firefox runs
/// with WebDriver BiDi enabled (`bidi = true`), [`HostInfo::webdriver_firefox_bidi`]
/// permits declared `bidi:*` capabilities while still refusing `cdp:*` and `raw:cdp`.
/// A plugin that declares nothing is treated as needing `raw:cdp`, yet such plugins
/// have always run on those browsers (only their `send` is refused, when they call
/// it, as the guide says). On Firefox BiDi, the host stays
/// [`HostInfo::webdriver_firefox_bidi`] so mixed sets combining legacy and declared
/// `bidi:*` plugins are not misclassified as Chromium, while `check_webdriver_host`
/// exempts only the implicit legacy `raw:cdp` capability. On classic Firefox and
/// Safari, a set containing a legacy plugin is checked against Chromium's WebDriver
/// host, and a set of declared plugins only is checked against the browser's own host.
fn webdriver_host(set: &PluginSet, family: BrowserFamily, bidi: bool) -> HostInfo {
    if family == BrowserFamily::Firefox && bidi {
        HostInfo::webdriver_firefox_bidi()
    } else if family != BrowserFamily::Chromium && has_legacy(set) {
        HostInfo::webdriver(BrowserFamily::Chromium)
    } else {
        HostInfo::webdriver(family)
    }
}

/// The URL patterns of the `Network.setBlockedURLs` commands in `commands`,
/// each once: what the library blocks in every window itself (its ad-block
/// list), which a plugin's own blocklist must add to rather than replace.
pub(crate) fn blocked_urls_of(commands: &[(&'static str, Value)]) -> Vec<String> {
    blocked_patterns(commands)
}

/// The URL patterns of the `Network.setBlockedURLs` commands in `commands`,
/// each once.
pub(crate) fn blocked_patterns<M: AsRef<str>>(commands: &[(M, Value)]) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for (_, params) in commands
        .iter()
        .filter(|(method, _)| method.as_ref() == "Network.setBlockedURLs")
    {
        let listed = params.get("urls").and_then(Value::as_array);
        for url in listed.into_iter().flatten().filter_map(Value::as_str) {
            if !urls.iter().any(|seen| seen == url) {
                urls.push(url.to_owned());
            }
        }
    }
    urls
}

/// The capability that holds the options of a Chromium browser: Edge has its
/// own, the others are driven as Chrome is.
fn options_key(browser: Browser) -> &'static str {
    if browser == Browser::Edge {
        "ms:edgeOptions"
    } else {
        "goog:chromeOptions"
    }
}

/// The preferences a Chromium configuration names in its capabilities
/// (`goog:chromeOptions.prefs`, or `ms:edgeOptions.prefs` for Edge).
fn chromium_prefs(config: &BrowserConfig) -> Map<String, Value> {
    config
        .session
        .capabilities
        .get(options_key(config.browser.kind))
        .and_then(|options| options.get("prefs"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// The folders of `extension_dir`, which Chrome takes comma-separated.
fn extension_dirs(config: &BrowserConfig) -> Vec<PathBuf> {
    config.browser.extensions.clone()
}

/// The start-up settings plugins may change, taken from `config`.
///
/// A Chromium browser shows its extra arguments, the preferences of its
/// capabilities, its extension folders and its proxy, the last as its server
/// only: a password in the configuration is not shown to plugins, and it stays
/// when they leave the proxy as it is. Firefox shows its own arguments and
/// preferences. Safari takes none of these at launch. The profile is
/// read-only to plugins: persistent when the configuration names a folder for
/// it, and a throwaway one otherwise.
pub(crate) fn settings_of(config: &BrowserConfig, family: BrowserFamily) -> LaunchSettings {
    let mut settings = LaunchSettings::default();
    settings.set_family(family);
    settings.set_profile(match config.browser.user_data_dir.as_deref() {
        Some(folder) => ProfileView::Persistent(PathBuf::from(folder)),
        None => ProfileView::Ephemeral,
    });
    match family {
        BrowserFamily::Chromium => {
            settings.args.clone_from(&config.browser.chromium.args);
            settings.prefs = chromium_prefs(config);
            settings.extensions = extension_dirs(config);
            settings.proxy = config
                .browser
                .proxy
                .server
                .as_deref()
                .map(without_credentials);
            settings
                .trusted_ca_spkis
                .clone_from(&config.browser.tls.trusted_ca_spkis);
        }
        BrowserFamily::Firefox => {
            settings.args = config.session.firefox.args().to_vec();
            settings.prefs = config.session.firefox.preferences_over(Map::new());
            settings.proxy = config
                .browser
                .proxy
                .server
                .as_deref()
                .map(without_credentials);
            settings
                .trusted_ca_spkis
                .clone_from(&config.browser.tls.trusted_ca_spkis);
        }
        _ => {}
    }
    settings.headless = headless_of(config, family);
    settings
}

/// The refusal of a change the browser cannot take at launch.
fn cannot(browser: &str, what: &str) -> SeleniumBaseError {
    SeleniumBaseError::plugin(
        "",
        format!("a plugin's before_launch asked for what {browser} cannot do here: {what}"),
    )
}

/// Puts the settings the plugins returned back into `config`.
///
/// # Errors
///
/// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) for a change the browser cannot take, and
/// [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for a value it cannot be given.
pub(crate) fn apply_settings(
    config: &mut BrowserConfig,
    family: BrowserFamily,
    settings: LaunchSettings,
) -> Result<(), SeleniumBaseError> {
    let before = settings_of(config, family);
    let LaunchSettings {
        args,
        prefs,
        extensions,
        proxy,
        trusted_ca_spkis,
        headless,
        host_resolver_rules,
        webrtc_policy,
        disable_features,
        enable_features,
        disable_quic,
        ..
    } = settings;
    let chromium_switches = !host_resolver_rules.is_empty()
        || webrtc_policy.is_some()
        || !disable_features.is_empty()
        || !enable_features.is_empty()
        || disable_quic;
    match family {
        BrowserFamily::Chromium => {
            config.browser.chromium.args = args;
            add_chromium_switches(
                &mut config.browser.chromium.args,
                &ChromiumSwitches {
                    host_resolver_rules: &host_resolver_rules,
                    webrtc_policy,
                    disable_features: &disable_features,
                    enable_features: &enable_features,
                    disable_quic,
                },
            )?;
            if prefs != before.prefs {
                let prefs = (!prefs.is_empty()).then_some(Value::Object(prefs));
                config.session.capabilities.set_field(
                    options_key(config.browser.kind),
                    "prefs",
                    prefs,
                );
            }
            if extensions != before.extensions {
                config.browser.extensions = extension_list(&extensions)?;
            }
            if proxy != before.proxy {
                config.browser.proxy.server = proxy;
            }
            if trusted_ca_spkis != before.trusted_ca_spkis {
                config.browser.tls.trusted_ca_spkis = trusted_ca_spkis;
            }
        }
        BrowserFamily::Firefox => {
            if chromium_switches {
                return Err(cannot("Firefox", CHROMIUM_SWITCHES));
            }
            if extensions != before.extensions {
                return Err(cannot(
                    "Firefox",
                    "load extension folders at launch; install add-ons with \
                     BaseCase::install_addon once the session runs",
                ));
            }
            if proxy != before.proxy {
                if let Some(ref server) = proxy {
                    let parsed: crate::base::options::ProxyAddress = server.parse()?;
                    if parsed.credentials().is_some() {
                        return Err(cannot(
                            "Firefox",
                            "take a proxy login at launch; Firefox preferences take no credentials",
                        ));
                    }
                }
                config.browser.proxy.server = proxy;
            }
            if trusted_ca_spkis != before.trusted_ca_spkis {
                return Err(cannot(
                    "Firefox",
                    "pin trusted CA SPKI hashes at launch; configure Firefox enterprise roots or accept_insecure_certs instead",
                ));
            }
            if args != before.args || prefs != before.prefs {
                config.session.firefox = firefox_options(&args, prefs)?;
            }
        }
        _ => {
            if chromium_switches {
                return Err(cannot("Safari", CHROMIUM_SWITCHES));
            }
            if args != before.args
                || prefs != before.prefs
                || extensions != before.extensions
                || proxy != before.proxy
                || trusted_ca_spkis != before.trusted_ca_spkis
            {
                return Err(cannot(
                    "Safari",
                    "take arguments, preferences, extensions, trusted CA SPKIs or a proxy at launch",
                ));
            }
        }
    }
    if headless != before.headless {
        if family == BrowserFamily::Safari {
            return Err(cannot("Safari", "run headless"));
        }
        config.browser.headless = headless;
    }
    Ok(())
}

/// What a plugin asked for that only a Chromium browser takes.
const CHROMIUM_SWITCHES: &str = "take host resolver rules, a WebRTC policy, browser features or QUIC settings at launch, \
     which are Chromium switches";

/// The plugin settings that are Chromium command-line switches.
struct ChromiumSwitches<'a> {
    host_resolver_rules: &'a [String],
    webrtc_policy: Option<WebRtcPolicy>,
    disable_features: &'a [String],
    enable_features: &'a [String],
    disable_quic: bool,
}

/// The value of the switch called `name` in `arg`, however it is spelled
/// (`--name=v`, `-name=v` or `name=v`).
fn switch_value<'a>(arg: &'a str, name: &str) -> Option<&'a str> {
    arg.trim_start_matches('-')
        .strip_prefix(name)?
        .strip_prefix('=')
}

/// Adds `values` to the comma-separated switch `--name=...` of `args`: to the
/// one that is there, so Chrome, which reads only the last of a switch, sees
/// one list, or as a new argument.
fn add_list_switch(args: &mut Vec<String>, name: &str, values: &[String]) {
    let values: Vec<&str> = values
        .iter()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .collect();
    if values.is_empty() {
        return;
    }
    let position = args
        .iter()
        .position(|arg| switch_value(arg, name).is_some());
    let mut items: Vec<String> = position
        .and_then(|at| switch_value(&args[at], name))
        .unwrap_or_default()
        .split(',')
        .map(|item| item.trim().to_owned())
        .filter(|item| !item.is_empty())
        .collect();
    for value in values {
        if !items.iter().any(|item| item == value) {
            items.push(value.to_owned());
        }
    }
    let switch = format!("--{name}={}", items.join(","));
    match position {
        Some(at) => args[at] = switch,
        None => args.push(switch),
    }
}

/// Puts `flag` (`--name=value`) into `args`, in the place of an argument of
/// the same name.
fn replace_switch(args: &mut Vec<String>, flag: &str) {
    let name = flag
        .trim_start_matches('-')
        .split('=')
        .next()
        .unwrap_or(flag);
    match args
        .iter()
        .position(|arg| switch_value(arg, name).is_some())
    {
        Some(at) => args[at] = flag.to_owned(),
        None => args.push(flag.to_owned()),
    }
}

/// Puts the Chromium switches the plugin settings stand for into `args`: one
/// `--host-resolver-rules`, one `--disable-features`, one `--enable-features`
/// and one WebRTC policy flag, joined with the ones already there.
///
/// # Errors
///
/// [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for a WebRTC policy this version
/// cannot apply.
fn add_chromium_switches(
    args: &mut Vec<String>,
    switches: &ChromiumSwitches<'_>,
) -> Result<(), SeleniumBaseError> {
    add_list_switch(args, "host-resolver-rules", switches.host_resolver_rules);
    add_list_switch(args, "disable-features", switches.disable_features);
    add_list_switch(args, "enable-features", switches.enable_features);
    if let Some(flag) = switches
        .webrtc_policy
        .map(convert::webrtc_switch)
        .transpose()?
        .flatten()
    {
        replace_switch(args, flag);
    }
    if switches.disable_quic
        && !args
            .iter()
            .any(|arg| arg.trim_start_matches('-') == "disable-quic")
    {
        args.push("--disable-quic".to_owned());
    }
    Ok(())
}

/// `extensions` as Chrome's comma-separated `--load-extension` list.
///
/// # Errors
///
/// [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for a folder whose path is not UTF-8,
/// or holds a comma, which would split it in two.
fn extension_list(extensions: &[PathBuf]) -> Result<Vec<PathBuf>, SeleniumBaseError> {
    for path in extensions {
        // Chrome takes the folders comma-separated in `--load-extension`.
        path.to_str()
            .filter(|dir| !dir.is_empty() && !dir.contains(','))
            .ok_or_else(|| {
                SeleniumBaseError::invalid_config(format!(
                    "Chrome cannot be given the extension folder {} a plugin added: its path \
                     must be UTF-8 and must not hold a comma",
                    path.display()
                ))
            })?;
    }
    Ok(extensions.to_vec())
}

/// Firefox options with `args` and `prefs`.
///
/// # Errors
///
/// [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for an argument Firefox would split,
/// and for a preference that is not true or false, a whole number or text.
fn firefox_options(
    args: &[String],
    prefs: Map<String, Value>,
) -> Result<FirefoxOptions, SeleniumBaseError> {
    let mut firefox = FirefoxOptions::default();
    for arg in args {
        firefox.add_arg(arg).map_err(|error| {
            SeleniumBaseError::invalid_config(format!(
                "a plugin's Firefox argument {arg:?} cannot be used: {error:#}"
            ))
            .with_source(error)
        })?;
    }
    for (name, value) in prefs {
        let value = match value {
            Value::Bool(flag) => Some(FirefoxPreference::Bool(flag)),
            Value::Number(number) => number.as_i64().map(FirefoxPreference::Int),
            Value::String(text) => Some(FirefoxPreference::Text(text)),
            _ => None,
        }
        .ok_or_else(|| {
            SeleniumBaseError::invalid_config(format!(
                "the Firefox preference {name} a plugin set is neither true or false, a whole \
                 number, nor text, which is all Firefox takes"
            ))
        })?;
        firefox.set_preference(name, value);
    }
    Ok(firefox)
}

/// Whether the refused `capability` on `plugin` is the implicit `raw:cdp`
/// capability of an undeclared legacy plugin.
fn is_legacy_raw_cdp(plugins: &PluginSet, plugin: &str, capability: &str) -> bool {
    let raw_cdp =
        seleniumbase_rs_plugin::Capability::Raw(seleniumbase_rs_plugin::RawKind::Cdp).to_string();
    capability == raw_cdp
        && plugins
            .audit()
            .iter()
            .any(|row| row.plugin == plugin && row.category.is_none())
}

fn check_webdriver_host(
    plugins: &PluginSet,
    context: &LaunchContext,
    host: &HostInfo,
) -> Result<(), SeleniumBaseError> {
    match plugins.check_with(context, host) {
        Ok(()) => Ok(()),
        Err(seleniumbase_rs_plugin::PluginError::Unsupported {
            ref plugin,
            ref capability,
            ..
        }) if host.kind() == HostKind::WebDriverFirefoxBidi
            && is_legacy_raw_cdp(plugins, plugin, capability) =>
        {
            plugins.check(context)?;
            for row in plugins.audit() {
                if row.category.is_none()
                    && matches!(row.capability, seleniumbase_rs_plugin::Capability::Raw(_))
                {
                    continue;
                }
                if !host.supports(&row.capability) {
                    return Err(seleniumbase_rs_plugin::PluginError::Unsupported {
                        plugin: row.plugin,
                        capability: row.capability.to_string(),
                        host: host.name(),
                    }
                    .into());
                }
            }
            Ok(())
        }
        Err(seleniumbase_rs_plugin::PluginError::Unsupported { capability, .. })
            if capability == seleniumbase_rs_plugin::Capability::TestHooks.to_string() =>
        {
            plugins.check(context)?;
            for row in plugins.audit() {
                if row.capability == seleniumbase_rs_plugin::Capability::Task
                    || (matches!(
                        host.kind(),
                        HostKind::WebDriverOther | HostKind::WebDriverFirefoxBidi
                    ) && matches!(row.capability, seleniumbase_rs_plugin::Capability::Raw(_)))
                {
                    return Err(seleniumbase_rs_plugin::PluginError::Unsupported {
                        plugin: row.plugin,
                        capability: row.capability.to_string(),
                        host: host.name(),
                    }
                    .into());
                }
            }
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

fn normalize_firefox_bidi(config: &mut BrowserConfig) -> Result<(), SeleniumBaseError> {
    if config.browser.kind != Browser::Firefox {
        return Ok(());
    }
    if config.browser.ad_block || crate::browser::proxy_auth::login_for(config)?.is_some() {
        config.session.bidi = true;
    }
    Ok(())
}

/// Checks the plugins of `config` and lets them change its start-up
/// settings; the set is checked again afterwards.
///
/// Compatible with `reuse_session`: sessions sharing identical post-launch
/// settings and plugin set fingerprints reuse safely via [`crate::browser::reuse::ReuseKey`],
/// while differing plugin configs remain isolated.
///
/// # Errors
///
/// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) when a plugin is refused or a hook fails,
/// and what [`apply_settings`] returns.
pub(crate) async fn before_launch(
    mut config: BrowserConfig,
) -> Result<BrowserConfig, SeleniumBaseError> {
    if config.plugins().is_empty() {
        return Ok(config);
    }
    let family = family_of(config.browser.kind)?;
    normalize_firefox_bidi(&mut config)?;
    // A fresh instance of each per-launch plugin, kept in the configuration so
    // the hooks that follow reach the same instances.
    config.plugins = config.plugins().for_launch().into();
    let plugins = config.plugins().clone();
    let host = webdriver_host(&plugins, family, config.session.bidi);
    check_webdriver_host(&plugins, &launch_context(&config, family), &host)?;
    let mut settings = settings_of(&config, family);
    plugins.before_launch(&mut settings).await?;
    apply_settings(&mut config, family, settings)?;
    normalize_firefox_bidi(&mut config)?;
    let post_host = webdriver_host(&plugins, family, config.session.bidi);
    check_webdriver_host(&plugins, &launch_context(&config, family), &post_host)?;
    Ok(config)
}

/// Tells the plugins of `set` the browser closes, and logs the hooks that
/// fail: a session ends whatever its plugins say.
pub(crate) async fn close(set: &PluginSet) {
    for error in set.on_close().await {
        tracing::event!(
            name: "webdriver.plugin.close.failed",
            tracing::Level::WARN,
            error = %error,
            "a plugin failed while the browser closed",
        );
    }
}

/// The plugins of a running session, and the scripts they added for every
/// document, which non-BiDi Firefox and Safari run again after each navigation.
#[derive(Debug)]
pub(crate) struct SessionPlugins {
    set: PluginSet,
    family: BrowserFamily,
    bidi: bool,
    scripts: Mutex<Vec<String>>,
    preload_scripts: Mutex<Vec<String>>,
    /// The URL patterns the library blocks in every window itself (its ad-block
    /// list, and the trackers of a fingerprint). A plugin's raw
    /// `Network.setBlockedURLs` adds to them.
    blocked: Vec<String>,
    /// What each window ended up blocking, by window handle, when its plugins
    /// added to `blocked`. Switching back to a window sends this, not only the
    /// library's list, which would replace it.
    windows: Mutex<HashMap<String, Vec<String>>>,
}

impl SessionPlugins {
    pub(crate) fn new(set: PluginSet, family: BrowserFamily) -> Self {
        Self {
            set,
            family,
            bidi: false,
            scripts: Mutex::new(Vec::new()),
            preload_scripts: Mutex::new(Vec::new()),
            blocked: Vec::new(),
            windows: Mutex::new(HashMap::new()),
        }
    }

    /// Records whether WebDriver BiDi is enabled for this session.
    #[must_use]
    pub(crate) fn with_bidi(mut self, bidi: bool) -> Self {
        self.bidi = bidi;
        self
    }

    /// Tells the plugins' blocklists to add to `urls`, the patterns the
    /// library blocks in each window.
    #[must_use]
    pub(crate) fn with_blocked(mut self, urls: Vec<String>) -> Self {
        self.blocked = urls;
        self
    }

    #[cfg(feature = "testing")]
    pub(crate) fn test_parts<'a>(
        &'a self,
        driver: Option<&'a WebDriver>,
    ) -> (
        &'a PluginSet,
        Option<Box<dyn PageHandle + Send + Sync + 'a>>,
    ) {
        let page = driver.map(|d| self.page_handle(d));
        (&self.set, page)
    }

    #[cfg(feature = "testing")]
    pub(crate) fn page_handle<'a>(
        &'a self,
        driver: &'a WebDriver,
    ) -> Box<dyn PageHandle + Send + Sync + 'a> {
        Box::new(DriverPage {
            driver,
            family: self.family,
            bidi: self.bidi,
            scripts: Mutex::new(Vec::new()),
            preloaded: Mutex::new(Vec::new()),
            blocked: Mutex::new(self.blocked.clone()),
        })
    }

    /// Calls `on_browser`, then prepares the window the session is on.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) for the first hook that fails.
    pub(crate) async fn start(&self, driver: &WebDriver) -> Result<(), SeleniumBaseError> {
        let browser = DriverBrowser {
            driver,
            family: self.family,
        };
        self.set.on_browser(&browser).await?;
        self.prepare_window(driver).await
    }

    /// Adds the packages to the window the session is on and calls
    /// `on_page_created` for it.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) for the first package or hook that fails.
    pub(crate) async fn prepare_window(&self, driver: &WebDriver) -> Result<(), SeleniumBaseError> {
        let already_preloaded = locked(&self.preload_scripts).clone();
        let page = DriverPage {
            driver,
            family: self.family,
            bidi: self.bidi,
            scripts: Mutex::new(Vec::new()),
            preloaded: Mutex::new(already_preloaded),
            blocked: Mutex::new(self.blocked.clone()),
        };
        let prepared = self.set.on_page_created(&page).await;
        let union = std::mem::take(&mut *locked(&page.blocked));
        if union != self.blocked
            && let Some(handle) = window_handle(driver).await
        {
            locked(&self.windows).insert(handle, union);
        }
        let added = std::mem::take(&mut *locked(&page.scripts));
        let mut scripts = locked(&self.scripts);
        for script in added {
            // Another window gets the same scripts; each runs once per document.
            if !scripts.contains(&script) {
                scripts.push(script);
            }
        }
        let added_preloads = std::mem::take(&mut *locked(&page.preloaded));
        let mut preload_scripts = locked(&self.preload_scripts);
        for script in added_preloads {
            if !preload_scripts.contains(&script) {
                preload_scripts.push(script);
            }
        }
        Ok(prepared?)
    }

    /// The blocklist the plugins left on the window the session is on, when
    /// they added to the library's.
    pub(crate) async fn window_blocklist(&self, driver: &WebDriver) -> Option<Vec<String>> {
        let handle = window_handle(driver).await?;

        locked(&self.windows).get(&handle).cloned()
    }

    /// Runs again, in the document the session just opened, the scripts the
    /// plugins added on a browser without the DevTools channel.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Plugin`](crate::ErrorKind::Plugin) when one of them throws.
    pub(crate) async fn after_navigation(
        &self,
        driver: &WebDriver,
    ) -> Result<(), SeleniumBaseError> {
        // Copied, so the lock is not held while the driver works.
        let scripts = locked(&self.scripts).clone();
        for script in &scripts {
            run_script(driver, script).await.map_err(|error| {
                SeleniumBaseError::plugin(
                    "",
                    format!(
                        "a script a plugin added for every document failed after the \
                         navigation: {error:#}"
                    ),
                )
                .with_source(error)
            })?;
        }
        Ok(())
    }

    /// Calls `on_close`; see [`close`].
    pub(crate) async fn close(&self) {
        close(&self.set).await;
    }
}

/// The handle of the window the session is on, if the server says.
async fn window_handle(driver: &WebDriver) -> Option<String> {
    driver.window().await.ok().map(|handle| handle.to_string())
}

/// The browser of a WebDriver session, as plugins see it.
#[derive(Debug)]
struct DriverBrowser<'a> {
    driver: &'a WebDriver,
    family: BrowserFamily,
}

#[async_trait]
impl BrowserHandle for DriverBrowser<'_> {
    fn engine(&self) -> Engine {
        Engine::WebDriver
    }

    fn family(&self) -> BrowserFamily {
        self.family
    }

    async fn send(&self, method: &str, params: Value) -> PluginResult<Value> {
        guard::refuse_interception(method)?;
        if is_bidi_method(method) && self.family == BrowserFamily::Firefox {
            return send_bidi(self.driver, method, params).await;
        }
        devtools(self.driver, self.family)?
            .execute(method, params)
            .await
            .map_err(|error| refused(&error))
    }
}

/// The window a WebDriver session is on, as plugins see it. On BiDi Firefox it
/// installs `script.addPreloadScript`; on Safari and non-BiDi Firefox it keeps
/// the scripts added for every document to run again after each navigation.
#[derive(Debug)]
struct DriverPage<'a> {
    driver: &'a WebDriver,
    family: BrowserFamily,
    bidi: bool,
    scripts: Mutex<Vec<String>>,
    preloaded: Mutex<Vec<String>>,
    /// The window's blocklist: the library's own patterns and every one a
    /// plugin sent, since `Network.setBlockedURLs` replaces the list.
    blocked: Mutex<Vec<String>>,
}

impl DriverPage<'_> {
    fn is_bidi_active(&self) -> bool {
        self.bidi
            || self
                .driver
                .handle()
                .capabilities()
                .get("webSocketUrl")
                .and_then(Value::as_str)
                .is_some()
    }
}

#[async_trait]
impl PageHandle for DriverPage<'_> {
    fn engine(&self) -> Engine {
        Engine::WebDriver
    }

    fn family(&self) -> BrowserFamily {
        self.family
    }

    async fn send(&self, method: &str, params: Value) -> PluginResult<Value> {
        guard::refuse_interception(method)?;
        if is_bidi_method(method) && self.family == BrowserFamily::Firefox {
            return send_bidi(self.driver, method, params).await;
        }
        let params = if method == guard::SET_BLOCKED_URLS {
            // The lock is not held while the driver works.
            guard::merge_blocked_urls(&mut locked(&self.blocked), &params)?
        } else {
            params
        };
        devtools(self.driver, self.family)?
            .execute(method, params)
            .await
            .map_err(|error| refused(&error))
    }

    /// On Chromium, `Page.addScriptToEvaluateOnNewDocument` and
    /// `Runtime.evaluate` now, as on the pure CDP engine. On BiDi-enabled
    /// Firefox, `script.addPreloadScript` plus immediate evaluation on the
    /// active document. On non-BiDi Firefox and Safari, a WebDriver script now
    /// and again after each navigation of the session; it runs as a function
    /// body, so its top-level declarations stay local (assign to `window` to
    /// share a value).
    async fn add_init_script(&self, source: &str) -> PluginResult<()> {
        if self.family == BrowserFamily::Chromium {
            let cdp = devtools(self.driver, self.family)?;
            cdp.execute(
                "Page.addScriptToEvaluateOnNewDocument",
                json!({ "source": source }),
            )
            .await
            .map_err(|error| refused(&error))?;
            // The document already loaded gets it too.
            let response = cdp
                .execute("Runtime.evaluate", json!({ "expression": source }))
                .await
                .map_err(|error| refused(&error))?;
            return match response.get("exceptionDetails") {
                Some(details) => Err(thrown(details)),
                None => Ok(()),
            };
        }
        if self.family == BrowserFamily::Firefox && self.is_bidi_active() {
            let already_registered = locked(&self.preloaded)
                .iter()
                .any(|existing| existing == source);
            if !already_registered {
                let bidi = self.driver.bidi().await.map_err(|error| {
                    PluginError::other(format!(
                        "Firefox BiDi connection failed while adding init script: {error:#}"
                    ))
                })?;
                bidi.script()
                    .add_preload_script(preload_function_declaration(source))
                    .await
                    .map_err(|error| {
                        PluginError::other(format!(
                            "Firefox BiDi script.addPreloadScript failed: {error:#}"
                        ))
                    })?;
                locked(&self.preloaded).push(source.to_owned());
            }
            // Apply to the already-loaded document in this window too, matching Chromium.
            run_script(self.driver, source)
                .await
                .map_err(|error| script_threw(&error))?;
            return Ok(());
        }
        run_script(self.driver, source)
            .await
            .map_err(|error| script_threw(&error))?;
        locked(&self.scripts).push(source.to_owned());
        Ok(())
    }

    /// A WebDriver script that returns `expression`, in the frame the session
    /// is on; a promise is waited for.
    async fn evaluate(&self, expression: &str) -> PluginResult<Value> {
        let expression = expression.trim().trim_end_matches(';');
        run_script(self.driver, &format!("return (\n{expression}\n);"))
            .await
            .map_err(|error| script_threw(&error))
    }
}

/// Whether `method` names a WebDriver BiDi module command (lowercase domain prefix).
fn is_bidi_method(method: &str) -> bool {
    let Some((domain, _)) = method.split_once('.') else {
        return false;
    };
    matches!(
        domain,
        "session"
            | "browser"
            | "browsingContext"
            | "emulation"
            | "network"
            | "script"
            | "storage"
            | "permissions"
            | "input"
            | "webExtension"
    )
}

/// Sends a raw WebDriver BiDi command over `driver`'s BiDi WebSocket.
async fn send_bidi(driver: &WebDriver, method: &str, params: Value) -> PluginResult<Value> {
    let bidi = driver.bidi().await.map_err(|error| {
        PluginError::other(format!(
            "Firefox BiDi connection failed while sending `{method}`: {error:#}"
        ))
    })?;
    bidi.send_raw(method, params)
        .await
        .map_err(|error| PluginError::other(format!("Firefox BiDi `{method}` failed: {error:#}")))
}

/// The DevTools channel of a Chromium session.
///
/// # Errors
///
/// For Firefox and Safari, which have none through WebDriver.
fn devtools(driver: &WebDriver, family: BrowserFamily) -> PluginResult<CdpClient> {
    if family == BrowserFamily::Chromium {
        return Ok(CdpClient::new(driver));
    }
    let name = match family {
        BrowserFamily::Firefox => "Firefox",
        BrowserFamily::Safari => "Safari",
        _ => "this browser",
    };
    Err(PluginError::other(format!(
        "{name} has no Chrome DevTools Protocol channel through WebDriver, so a plugin cannot \
         send it protocol commands"
    )))
}

/// Wraps an init script body as a JavaScript function expression for BiDi `script.addPreloadScript`.
fn preload_function_declaration(source: &str) -> String {
    format!("function() {{\n{source}\n}}")
}

/// Evaluates `script` in the active window and extracts the raw JSON payload from the WebDriver result.
async fn run_script(driver: &WebDriver, script: &str) -> Result<Value, SeleniumBaseError> {
    let value = driver.execute(script, Vec::new()).await?;
    Ok(value.json().clone())
}

/// A protocol failure, as a plugin's hook sees it.
fn refused(error: &SeleniumBaseError) -> PluginError {
    PluginError::other(format!("{error:#}"))
}

/// A WebDriver script failure, as a plugin's hook sees it.
fn script_threw(error: &SeleniumBaseError) -> PluginError {
    PluginError::other(format!("the script threw: {error:#}"))
}

/// The exception a `Runtime.evaluate` reported, as a plugin's hook sees it.
fn thrown(details: &Value) -> PluginError {
    let description = details["exception"]["description"]
        .as_str()
        .or_else(|| details["text"].as_str())
        .unwrap_or("script error");
    PluginError::other(format!("the script threw: {description}"))
}

#[cfg(test)]
mod conversion_tests;
