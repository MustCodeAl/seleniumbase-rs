//! The plugin hooks of ADR 004 for the Pure CDP engine (feature `plugins`).
//!
//! `Browser` calls these at fixed points: [`before_launch`]
//! before the process starts, [`on_browser`] once it answers (launched or
//! attached), [`on_page_created`] for every tab it attaches to, and
//! [`on_close`] when it closes. Plugins see the browser and its tabs through
//! `BrowserLink` and [`TabLink`], which send protocol commands over the
//! browser's own connection, so a plugin never names a type of this crate.
//! A `Page` is a [`PageHandle`] too, so a program can hand one of its tabs
//! to code written against the plugin API.
//!
//! Since plugin API 0.1.3 the engine also calls [`navigate`] around
//! `Page::goto` (`before_navigate`, `after_navigate`), [`before_context`],
//! [`on_context_created`] and [`on_context_closed`] around a context's life,
//! [`before_close`] ahead of `on_close`, and [`deliver_event`] for the protocol
//! events a plugin named. The handles open tabs and contexts for plugins
//! (`BrowserLink`, `ContextLink`), and what they open goes through the same
//! hooks. The network hooks run in the router of `plugin_network`, a plugin's task runs through
//! [`run_task`], and the test hooks are called by the test lifecycle (`plugin_host::test_end`).

use std::collections::HashMap;
use std::sync::Mutex as StdMutex;

use seleniumbase_rs_plugin::{
    BrowserFamily, BrowserHandle, ContextHandle, ContextId, Engine, ExtensionWorker, HostInfo,
    LaunchContext, LaunchSettings, PageHandle, PluginError, PluginSet, ProtocolEvent,
    Result as PluginResult, async_trait,
};

use serde_json::{Value, json};

use super::client::{CdpEvent, Client};
use super::context_options::ContextOptions;
use super::launch::LaunchOptions;
use super::sync::locked;
use crate::base::plugin_guard as guard;
#[cfg(any(doc, test))]
use crate::error::ErrorKind;
use crate::error::SeleniumBaseError;

/// What this engine supports for the plugins it hosts: everything.
pub(super) const HOST: HostInfo = HostInfo::cdp();

/// Whether a browser is being launched directly or attached via CDP.
#[derive(Clone, Copy)]
pub(super) enum ConnectionMode {
    /// Started by this library with explicit launch flags.
    Launch,
    /// Attached to an already running browser endpoint.
    Attach,
}

/// What the set checks its plugins against: always a Chromium browser on this
/// engine.
pub(super) fn launch_context(headless: bool, mode: ConnectionMode) -> LaunchContext {
    LaunchContext {
        engine: Engine::Cdp,
        family: BrowserFamily::Chromium,
        headless,
        connecting: matches!(mode, ConnectionMode::Attach),
    }
}

/// The context for a browser attached with `connect`, from its
/// `/json/version` answer: one that calls itself `HeadlessChrome` runs
/// without a window.
pub(super) fn connect_context(version: &Value) -> LaunchContext {
    let headless = version["User-Agent"]
        .as_str()
        .is_some_and(|agent| agent.contains("HeadlessChrome"));
    launch_context(headless, ConnectionMode::Attach)
}

/// The plugins of a browser attached with `connect`: fresh instances of the
/// per-launch ones, checked against the browser's `/json/version` answer.
///
/// # Errors
///
/// [`ErrorKind::Plugin`] when a plugin refuses the browser.
pub(super) fn for_attach(
    plugins: &PluginSet,
    version: &Value,
) -> Result<PluginSet, SeleniumBaseError> {
    let plugins = crate::base::plugin_timer::timed(plugins.for_launch());
    plugins.check_with(&connect_context(version), &HOST)?;
    Ok(plugins)
}

pub(super) fn settings_of(options: &LaunchOptions) -> LaunchSettings {
    options.to_launch_settings()
}

/// Puts the settings the plugins returned back into `options`.
///
/// # Errors
///
/// [`ErrorKind::InvalidConfig`] when a plugin set a proxy that cannot
/// be parsed, or a WebRTC policy this version cannot apply.
pub(super) fn apply_settings(
    options: &mut LaunchOptions,
    settings: LaunchSettings,
) -> Result<(), SeleniumBaseError> {
    options.apply_launch_settings(settings)
}

/// Checks the plugins of `options` and lets them change its start-up settings.
///
/// The set is checked again afterwards, because one plugin may change what
/// another was checked against, such as headless mode.
///
/// The options come back with the set of *this* launch: each plugin that
/// offers [`per_launch`](seleniumbase_rs_plugin::Plugin::per_launch) is
/// replaced by a fresh instance, so browsers launched from one set (a pool)
/// do not share a plugin's state, and the hooks that follow reach the same
/// instances.
///
/// # Errors
///
/// [`ErrorKind::Plugin`] when a plugin is refused or its hook fails,
/// and what [`apply_settings`] returns.
pub(super) async fn before_launch(
    mut options: LaunchOptions,
) -> Result<LaunchOptions, SeleniumBaseError> {
    if options.plugins.is_empty() {
        return Ok(options);
    }
    options.plugins = crate::base::plugin_timer::timed(options.plugins.for_launch());
    let plugins = options.plugins.clone();
    plugins.check_with(
        &launch_context(options.is_headless(), ConnectionMode::Launch),
        &HOST,
    )?;
    let mut settings = settings_of(&options);
    plugins.before_launch(&mut settings).await?;
    apply_settings(&mut options, settings)?;
    plugins.check_with(
        &launch_context(options.is_headless(), ConnectionMode::Launch),
        &HOST,
    )?;
    Ok(options)
}

/// Tells the plugins the browser runs.
///
/// # Errors
///
/// [`ErrorKind::Plugin`] for the first hook that fails.
pub(super) async fn on_browser(
    plugins: &PluginSet,
    browser: &dyn BrowserHandle,
) -> Result<(), SeleniumBaseError> {
    if plugins.is_empty() {
        return Ok(());
    }
    Ok(plugins.on_browser(browser).await?)
}

/// Adds the plugins' packages to the tab `page` and calls their
/// `on_page_created`.
///
/// # Errors
///
/// [`ErrorKind::Plugin`] for the first package or hook that fails.
pub(super) async fn on_page_created(
    plugins: &PluginSet,
    page: &dyn PageHandle,
) -> Result<(), SeleniumBaseError> {
    if plugins.is_empty() {
        return Ok(());
    }
    Ok(plugins.on_page_created(page).await?)
}

/// Tells the plugins the browser closes, and logs the hooks that fail: a
/// browser closes whatever its plugins say.
pub(super) async fn on_close(plugins: &PluginSet) {
    for error in plugins.on_close().await {
        tracing::event!(
            name: "cdp.plugin.close.failed",
            tracing::Level::WARN,
            error = %error,
            "a plugin failed while the browser closed: {{error}}",
        );
    }
}

/// Tells the plugins the browser is about to close, while it still answers
/// commands, and logs the hooks that fail: a browser closes whatever its
/// plugins say.
pub(super) async fn before_close(plugins: &PluginSet, browser: &dyn BrowserHandle) {
    if plugins.is_empty() {
        return;
    }
    for error in plugins.before_close(browser).await {
        tracing::event!(
            name: "cdp.plugin.before_close.failed",
            tracing::Level::WARN,
            error = %error,
            "a plugin failed before the browser closed: {{error}}",
        );
    }
}

/// Gives a protocol event to the plugins that named it, and logs the hooks
/// that fail.
pub(super) async fn deliver_event(
    plugins: &PluginSet,
    browser: &dyn BrowserHandle,
    event: CdpEvent,
) {
    let event = ProtocolEvent::new(event.method, event.params);
    for error in plugins.on_protocol_event(browser, &event).await {
        tracing::event!(
            name: "cdp.plugin.protocol_event.failed",
            tracing::Level::WARN,
            protocol_event = %event.method,
            error = %error,
            "a plugin failed on the protocol event {{protocol_event}}: {{error}}",
        );
    }
}

/// Lets the plugins change the options of a context about to be made.
///
/// # Errors
///
/// [`ErrorKind::Plugin`] for the first hook that fails or rule that
/// is broken (no context is made then), and
/// [`ErrorKind::InvalidConfig`] when a plugin set a proxy that cannot
/// be parsed.
pub(super) async fn before_context(
    plugins: &PluginSet,
    options: ContextOptions,
) -> Result<ContextOptions, SeleniumBaseError> {
    if plugins.is_empty() {
        return Ok(options);
    }
    let mut settings = options.settings();
    plugins.before_context(&mut settings).await?;
    options.with_settings(settings)
}

/// Tells the plugins a context exists.
///
/// # Errors
///
/// [`ErrorKind::Plugin`] for the first hook that fails.
pub(super) async fn on_context_created(
    plugins: &PluginSet,
    context: &dyn ContextHandle,
) -> Result<(), SeleniumBaseError> {
    if plugins.is_empty() {
        return Ok(());
    }
    Ok(plugins.on_context_created(context).await?)
}

/// Tells the plugins the context `id` is gone, and logs the hooks that fail.
pub(super) async fn on_context_closed(plugins: &PluginSet, id: &str) {
    if plugins.is_empty() {
        return;
    }
    for error in plugins.on_context_closed(&ContextId::new(id)).await {
        tracing::event!(
            name: "cdp.plugin.context.closed_failed",
            tracing::Level::WARN,
            error = %error,
            "a plugin failed when a context closed: {{error}}",
        );
    }
}

/// A protocol failure, as a plugin's hook sees it.
pub(super) fn refused(error: &SeleniumBaseError) -> PluginError {
    PluginError::other(error.to_string())
}

/// The service workers in a `Target.getTargets` answer that belong to the
/// extensions `ids`: the targets of type `service_worker` whose address is
/// under `chrome-extension://<id>/`, in the order Chrome lists them.
pub(super) fn service_workers(ids: &[String], targets: &Value) -> Vec<ExtensionWorker> {
    let Some(infos) = targets["targetInfos"].as_array() else {
        return Vec::new();
    };
    infos
        .iter()
        .filter(|info| info["type"] == "service_worker")
        .filter_map(|info| {
            let url = info["url"].as_str()?;
            let rest = url.strip_prefix("chrome-extension://")?;
            let id = ids.iter().find(|id| {
                rest.strip_prefix(id.as_str())
                    .is_some_and(|path| path.starts_with('/'))
            })?;
            Some(ExtensionWorker::new(id.clone(), url))
        })
        .collect()
}

/// The blocklist of each tab session: the union of every pattern the library
/// and its plugins asked it to block.
///
/// `Network.setBlockedURLs` replaces a tab's list, so plugins that each send
/// theirs, or one that follows the library's ad-block list, would undo each
/// other. Every raw send goes through [`TabLink`], which adds its patterns
/// here and sends the union.
#[derive(Debug, Default)]
pub(super) struct BlockedUrls(StdMutex<HashMap<String, Vec<String>>>);

impl BlockedUrls {
    /// Starts the list of `session` with patterns the library blocked itself.
    pub(super) fn seed(&self, session: &str, urls: &[&str]) {
        let mut lists = locked(&self.0);
        let list = lists.entry(session.to_owned()).or_default();
        for url in urls {
            if !list.iter().any(|seen| seen == url) {
                list.push((*url).to_owned());
            }
        }
    }

    /// Forgets the list of a tab that went away.
    pub(super) fn forget(&self, session: &str) {
        locked(&self.0).remove(session);
    }

    /// Adds the patterns of a `Network.setBlockedURLs` command to the list of
    /// `session` and returns the command to send.
    fn merge(&self, session: &str, params: &Value) -> PluginResult<Value> {
        let mut lists = locked(&self.0);
        let list = lists.entry(session.to_owned()).or_default();
        guard::merge_blocked_urls(list, params)
    }
}

/// One tab, as plugins see it: commands on the protocol session attached to
/// it.
#[derive(Debug)]
pub(super) struct TabLink<'a> {
    client: &'a Client,
    session: &'a str,
    blocked: &'a BlockedUrls,
}

impl<'a> TabLink<'a> {
    pub(super) fn new(client: &'a Client, session: &'a str, blocked: &'a BlockedUrls) -> Self {
        Self {
            client,
            session,
            blocked,
        }
    }
}

impl TabLink<'_> {
    /// Sends `method` to the tab. The `Fetch` domain is refused, and a
    /// blocklist is merged with the tab's others first (see [`BlockedUrls`]).
    async fn command(&self, method: &str, params: Value) -> PluginResult<Value> {
        guard::refuse_interception(method)?;
        let params = if method == guard::SET_BLOCKED_URLS {
            self.blocked.merge(self.session, &params)?
        } else {
            params
        };
        self.client
            .send(method, params, Some(self.session))
            .await
            .map_err(|error| refused(&error))
    }

    /// Blocks the requests that match `patterns`, in addition to what the
    /// library and the other plugins block in this tab: the tab's list is the
    /// union of them all (see [`BlockedUrls`]).
    pub(super) async fn block_urls(&self, patterns: &[String]) -> PluginResult<()> {
        // The list only takes effect while the Network domain is on.
        self.command("Network.enable", json!({})).await?;
        self.command(guard::SET_BLOCKED_URLS, json!({ "urls": patterns }))
            .await?;
        Ok(())
    }

    /// Runs `Runtime.evaluate` with `params` and returns the value, or the
    /// exception the script threw as an error.
    async fn run(&self, params: Value) -> PluginResult<Value> {
        let response = self.command("Runtime.evaluate", params).await?;
        if let Some(details) = response.get("exceptionDetails") {
            let description = details["exception"]["description"]
                .as_str()
                .or_else(|| details["text"].as_str())
                .unwrap_or("script error");
            return Err(PluginError::other(format!(
                "the script threw: {description}"
            )));
        }
        Ok(response["result"]["value"].clone())
    }
}

#[async_trait]
impl PageHandle for TabLink<'_> {
    fn engine(&self) -> Engine {
        Engine::Cdp
    }

    async fn send(&self, method: &str, params: Value) -> PluginResult<Value> {
        self.command(method, params).await
    }

    async fn add_init_script(&self, source: &str) -> PluginResult<()> {
        self.command(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": source }),
        )
        .await?;
        // The document already loaded gets it too, as the page helpers do.
        self.run(json!({ "expression": source })).await?;
        Ok(())
    }

    async fn evaluate(&self, expression: &str) -> PluginResult<Value> {
        self.run(json!({
            "expression": expression,
            "returnByValue": true,
            "awaitPromise": true,
        }))
        .await
    }
}

#[cfg(test)]
mod tests {
    use seleniumbase_rs_plugin::{Plugin, ProfileView, Requirements, async_trait};

    use crate::sb_cdp::plugin_hooks::*;

    fn options(builder: crate::sb_cdp::launch::LaunchOptionsBuilder) -> LaunchOptions {
        builder.build().expect("build instance")
    }

    #[test]
    fn the_settings_plugins_see_come_from_the_options() {
        let options = options(
            LaunchOptions::builder()
                .headless(true)
                .arg("--mute-audio")
                .extension("/opt/extensions/a")
                .preference("intl.accept_languages", "de-DE")
                .proxy("alice:s3cret@proxy.example.com:8080"),
        );

        let settings = settings_of(&options);

        assert_eq!(settings.args, ["--mute-audio"]);
        assert_eq!(
            settings.extensions,
            [std::path::PathBuf::from("/opt/extensions/a")]
        );
        assert_eq!(settings.prefs["intl.accept_languages"], "de-DE");
        assert_eq!(
            settings.proxy.as_deref(),
            Some("proxy.example.com:8080"),
            "the password is not shown to plugins"
        );
        assert!(settings.headless);
    }

    #[test]
    fn settings_left_alone_change_nothing() {
        let original = options(
            LaunchOptions::builder()
                .arg("--mute-audio")
                .proxy("alice:s3cret@proxy.example.com:8080"),
        );
        let mut options = original.clone();

        apply_settings(&mut options, settings_of(&original))
            .expect("apply settings should succeed");

        assert_eq!(options.extra_args, original.extra_args);
        assert_eq!(
            options.proxy, original.proxy,
            "the password stays when the plugins keep the proxy"
        );
        assert_eq!(options.headless, None, "an unset choice stays unset");
    }

    #[test]
    fn settings_a_plugin_changed_reach_the_options() {
        let mut options = options(
            LaunchOptions::builder()
                .headless(true)
                .proxy("alice:s3cret@proxy.example.com:8080"),
        );
        let mut settings = settings_of(&options);
        settings.args.push("--lang=de".to_owned());
        settings
            .extensions
            .push(std::path::PathBuf::from("/opt/extensions/b"));
        settings
            .prefs
            .insert("webkit.webprefs.default_font_size".to_owned(), json!(22));
        settings.proxy = Some("socks5://bob:pw@10.0.0.1:1080".to_owned());
        settings.headless = false;

        apply_settings(&mut options, settings).expect("apply settings should succeed");

        assert_eq!(options.extra_args, ["--lang=de"]);
        assert_eq!(
            options.extensions,
            [std::path::PathBuf::from("/opt/extensions/b")]
        );
        assert_eq!(options.prefs["webkit.webprefs.default_font_size"], 22);
        let proxy = options.proxy.as_ref().expect("expected Some value");
        assert_eq!(proxy.server(), "socks5://10.0.0.1:1080");
        assert_eq!(proxy.credentials(), Some(("bob", "pw")));
        assert!(!options.is_headless());
    }

    #[test]
    fn a_plugin_can_remove_the_proxy_but_not_set_a_broken_one() {
        let mut options = options(LaunchOptions::builder().proxy("proxy.example.com:8080"));
        let mut settings = settings_of(&options);
        settings.proxy = None;
        apply_settings(&mut options, settings).expect("apply settings should succeed");
        assert!(options.proxy.is_none());

        let mut settings = settings_of(&options);
        settings.proxy = Some("user:pass@".to_owned());
        let error = apply_settings(&mut options, settings).expect_err("apply settings should fail");
        assert!(
            matches!(error.kind(), ErrorKind::InvalidConfig(_)),
            "{error:?}"
        );
    }

    #[test]
    fn a_pac_file_and_a_bypass_list_reach_the_plugins_as_switches_and_chrome_once() {
        // They route traffic as a proxy does, so a plugin that must own the proxy sees them.
        let original = options(
            LaunchOptions::builder()
                .arg("--mute-audio")
                .proxy_pac_url("user:s3cret@http://pac.example/proxy.pac")
                .proxy_bypass_list("localhost;*.internal".parse().expect("parse value")),
        );

        let settings = settings_of(&original);

        assert_eq!(
            settings.args,
            [
                "--mute-audio",
                "--proxy-bypass-list=localhost;*.internal",
                "--proxy-pac-url=http://pac.example/proxy.pac",
            ],
            "the login is not shown"
        );
        let mut kept = original.clone();
        apply_settings(&mut kept, settings).expect("apply settings should succeed");
        assert_eq!(
            kept.extra_args,
            ["--mute-audio"],
            "the options give them once"
        );
        assert_eq!(kept.proxy_pac_url, original.proxy_pac_url);
        assert_eq!(kept.proxy_bypass_list, original.proxy_bypass_list);

        let mut settings = settings_of(&original);
        settings.args.retain(|arg| !arg.starts_with("--proxy-"));
        let mut removed = original.clone();
        apply_settings(&mut removed, settings).expect("apply settings should succeed");
        assert!(removed.proxy_pac_url.is_none(), "a plugin removed it");
        assert!(removed.proxy_bypass_list.is_empty(), "a plugin removed it");
    }

    #[cfg(feature = "plugin-tor")]
    #[tokio::test]
    async fn tor_refuses_a_launch_with_a_pac_file_or_a_bypass_list() {
        use crate::base::plugins::PluginSelection;

        let tor = || {
            crate::base::plugin_host_runtime::build(&PluginSelection::new().enable("tor"))
                .expect("build instance")
        };
        for builder in [
            LaunchOptions::builder().proxy_pac_url("http://pac.example/proxy.pac"),
            LaunchOptions::builder().proxy_bypass_list("*.onion".parse().expect("parse value")),
        ] {
            let error = before_launch(options(builder.plugins(tor())))
                .await
                .expect_err("before launch should fail");

            assert!(
                matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "tor"),
                "{error:?}"
            );
            assert!(error.to_string().contains("--proxy-"), "{error}");
        }
    }

    struct LaunchOnly;

    #[async_trait]
    impl Plugin for LaunchOnly {
        fn name(&self) -> &'static str {
            "launch-only"
        }

        fn requirements(&self) -> Requirements {
            Requirements::LAUNCH_ONLY | Requirements::HEADFUL
        }
    }

    #[test]
    fn an_attached_browser_is_checked_as_attached_and_by_its_user_agent() {
        let headless = connect_context(&json!({
            "User-Agent": "Mozilla/5.0 (Macintosh) AppleWebKit/537.36 HeadlessChrome/155.0 Safari/537.36",
        }));
        assert!(headless.connecting && headless.headless);
        assert_eq!(headless.engine, Engine::Cdp);
        assert_eq!(headless.family, BrowserFamily::Chromium);
        let headed = connect_context(&json!({ "User-Agent": "Mozilla/5.0 Chrome/155.0" }));
        assert!(headed.connecting && !headed.headless);
        assert!(!connect_context(&json!({})).headless);

        let set = PluginSet::new()
            .with(LaunchOnly)
            .expect("register plugin in PluginSet");
        let error = SeleniumBaseError::from(set.check(&headed).expect_err("check should fail"));
        assert!(error.to_string().contains("attaches"), "{error}");
        assert!(
            set.check(&launch_context(false, ConnectionMode::Launch))
                .is_ok()
        );
    }

    struct Headless;

    #[async_trait]
    impl Plugin for Headless {
        fn name(&self) -> &'static str {
            "headless"
        }

        async fn before_launch(&self, launch: &mut LaunchSettings) -> PluginResult<()> {
            launch.headless = true;
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_plugin_cannot_make_a_launch_break_another_plugins_requirement() {
        let plugins = PluginSet::new()
            .with(Headless)
            .expect("register plugin in PluginSet")
            .with(LaunchOnly)
            .expect("register plugin in PluginSet");
        let options = options(LaunchOptions::builder().headless(false).plugins(plugins));

        let error = before_launch(options)
            .await
            .expect_err("before launch should fail");

        assert!(
            matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "launch-only"),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn without_plugins_the_options_are_kept_as_they_are() {
        let original = options(LaunchOptions::builder().arg("--mute-audio"));

        let options = before_launch(original.clone())
            .await
            .expect("before_launch hook should succeed");

        assert_eq!(options.extra_args, original.extra_args);
        assert_eq!(options.headless, None);
    }

    /// The command-line switches that start with `prefix`.
    fn switches<'a>(args: &'a [String], prefix: &str) -> Vec<&'a str> {
        args.iter()
            .map(String::as_str)
            .filter(|arg| arg.starts_with(prefix))
            .collect()
    }

    fn args_of(options: &LaunchOptions) -> Vec<String> {
        options.browser_args(std::path::Path::new("/tmp/profile"))
    }

    #[test]
    fn plugin_settings_become_one_switch_each() {
        let mut options = options(LaunchOptions::builder());
        let mut settings = settings_of(&options);
        settings.host_resolver_rules = vec![
            "MAP a.example ^NOTFOUND".to_owned(),
            "MAP b.example ^NOTFOUND".to_owned(),
        ];
        settings.disable_features = vec!["OptimizationHints".to_owned(), "Translate".to_owned()];
        settings.enable_features = vec!["Foo".to_owned(), "Bar".to_owned(), "Foo".to_owned()];
        settings.disable_quic = true;

        apply_settings(&mut options, settings).expect("apply settings should succeed");
        let args = args_of(&options);

        assert_eq!(
            switches(&args, "--host-resolver-rules"),
            ["--host-resolver-rules=MAP a.example ^NOTFOUND,MAP b.example ^NOTFOUND"]
        );
        let disabled = switches(&args, "--disable-features");
        assert_eq!(disabled.len(), 1, "{disabled:?}");
        let disabled_items: Vec<_> = disabled[0]
            .strip_prefix("--disable-features=")
            .expect("expected prefix should match")
            .split(',')
            .collect();
        assert_eq!(
            disabled_items.iter().filter(|&&f| f == "Translate").count(),
            1,
            "{disabled_items:?}"
        );
        assert_eq!(
            disabled_items
                .iter()
                .filter(|&&f| f == "OptimizationHints")
                .count(),
            1,
            "{disabled_items:?}"
        );
        let enabled = switches(&args, "--enable-features");
        assert_eq!(enabled.len(), 1, "{enabled:?}");
        let enabled_items: Vec<_> = enabled[0]
            .strip_prefix("--enable-features=")
            .expect("expected prefix should match")
            .split(',')
            .collect();
        assert!(enabled_items.contains(&"Foo"), "{enabled_items:?}");
        assert!(enabled_items.contains(&"Bar"), "{enabled_items:?}");
        assert_eq!(switches(&args, "--disable-quic"), ["--disable-quic"]);
    }

    #[test]
    fn a_switch_in_extra_args_joins_the_merged_one_instead_of_replacing_it() {
        let mut options = options(
            LaunchOptions::builder()
                .arg("--disable-features=UserFeature,Translate")
                .arg("--enable-features=UserOn")
                .arg("--host-resolver-rules=MAP user.example ^NOTFOUND")
                .arg("--force-webrtc-ip-handling-policy=default")
                .arg("--mute-audio"),
        );
        let mut settings = settings_of(&options);
        settings.host_resolver_rules = vec!["MAP a.example ^NOTFOUND".to_owned()];
        settings.disable_features = vec!["OptimizationHints".to_owned()];
        settings.enable_features = vec!["Foo".to_owned()];
        settings.webrtc_policy = Some(seleniumbase_rs_plugin::WebRtcPolicy::DisableNonProxiedUdp);

        apply_settings(&mut options, settings).expect("apply settings should succeed");
        let args = args_of(&options);

        let disabled = switches(&args, "--disable-features");
        assert_eq!(disabled.len(), 1, "{disabled:?}");
        let disabled_items: Vec<_> = disabled[0]
            .strip_prefix("--disable-features=")
            .expect("expected prefix should match")
            .split(',')
            .collect();
        assert!(
            disabled_items.contains(&"Translate")
                && disabled_items.contains(&"OptimizationHints")
                && disabled_items.contains(&"UserFeature"),
            "{disabled_items:?}"
        );
        assert_eq!(
            disabled_items.iter().filter(|&&f| f == "Translate").count(),
            1,
            "{disabled_items:?}"
        );
        let enabled = switches(&args, "--enable-features");
        assert_eq!(enabled.len(), 1, "{enabled:?}");
        let enabled_items: Vec<_> = enabled[0]
            .strip_prefix("--enable-features=")
            .expect("expected prefix should match")
            .split(',')
            .collect();
        assert!(
            enabled_items.contains(&"Foo") && enabled_items.contains(&"UserOn"),
            "{enabled_items:?}"
        );
        assert_eq!(
            switches(&args, "--host-resolver-rules"),
            ["--host-resolver-rules=MAP a.example ^NOTFOUND,MAP user.example ^NOTFOUND"]
        );
        assert_eq!(
            switches(&args, "--force-webrtc-ip-handling-policy"),
            ["--force-webrtc-ip-handling-policy=disable_non_proxied_udp"],
            "the policy the options hold wins over a stray argument"
        );
        assert!(args.contains(&"--mute-audio".to_owned()), "{args:?}");
    }

    #[test]
    fn a_launch_no_plugin_touched_keeps_its_switches() {
        let args = args_of(&options(LaunchOptions::builder()));

        let disabled = switches(&args, "--disable-features");
        assert_eq!(disabled.len(), 1, "{disabled:?}");
        assert!(
            disabled[0]
                .strip_prefix("--disable-features=")
                .is_some_and(|list| list.split(',').any(|f| f == "Translate")),
            "{disabled:?}"
        );
        let enabled = switches(&args, "--enable-features");
        assert_eq!(enabled.len(), 1, "{enabled:?}");
        for absent in [
            "--host-resolver-rules",
            "--disable-quic",
            "--force-webrtc-ip-handling-policy",
        ] {
            assert!(switches(&args, absent).is_empty(), "{absent}: {args:?}");
        }
    }

    #[test]
    fn a_webrtc_policy_a_plugin_sets_reaches_its_chrome_flag() {
        use seleniumbase_rs_plugin::WebRtcPolicy as Api;

        let flag = |policy: Api| {
            let mut options = options(LaunchOptions::builder());
            let mut settings = settings_of(&options);
            settings.webrtc_policy = Some(policy);
            apply_settings(&mut options, settings).expect("apply settings should succeed");
            switches(&args_of(&options), "--force-webrtc-ip-handling-policy")
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };

        assert_eq!(
            flag(Api::DisableNonProxiedUdp),
            ["--force-webrtc-ip-handling-policy=disable_non_proxied_udp"]
        );
        assert_eq!(
            flag(Api::DefaultPublicInterfaceOnly),
            ["--force-webrtc-ip-handling-policy=default_public_interface_only"]
        );
        assert_eq!(
            flag(Api::DefaultPublicAndPrivateInterfaces),
            ["--force-webrtc-ip-handling-policy=default_public_and_private_interfaces"]
        );
        assert!(
            flag(Api::Default).is_empty(),
            "Chrome's own default is no switch"
        );
    }

    #[test]
    fn the_policy_the_options_already_have_is_shown_to_plugins_and_kept() {
        let mut options = options(
            LaunchOptions::builder()
                .webrtc_policy(crate::base::options::WebRtcPolicy::PublicInterfaceOnly),
        );

        let settings = settings_of(&options);
        assert_eq!(
            settings.webrtc_policy,
            Some(seleniumbase_rs_plugin::WebRtcPolicy::DefaultPublicInterfaceOnly)
        );
        apply_settings(&mut options, settings).expect("apply settings should succeed");

        assert_eq!(
            options.webrtc,
            Some(crate::base::options::WebRtcPolicy::PublicInterfaceOnly)
        );
    }

    #[test]
    fn the_profile_plugins_see_is_persistent_when_the_options_name_a_folder() {
        let kept = options(LaunchOptions::builder().user_data_dir("/var/profile"));
        assert_eq!(
            settings_of(&kept).profile(),
            &ProfileView::Persistent(std::path::PathBuf::from("/var/profile"))
        );
        let fresh = options(LaunchOptions::builder());
        assert_eq!(settings_of(&fresh).profile(), &ProfileView::Ephemeral);
    }

    #[cfg(feature = "plugin-shield")]
    mod with_shield {
        use crate::builtin_plugins::shield::{Level, Shield, ShieldConfig};
        use crate::sb_cdp::plugin_hooks::tests::{args_of, options, switches};
        use crate::sb_cdp::plugin_hooks::*;

        fn shielded(config: ShieldConfig) -> PluginSet {
            PluginSet::strict()
                .with(Shield::new(config).expect("construct instance"))
                .expect("register plugin in PluginSet")
        }

        #[tokio::test]
        async fn strict_shield_reaches_the_command_line_as_single_switches() {
            let plugins = shielded(ShieldConfig::new().level(Level::Strict));
            let launched = before_launch(options(
                LaunchOptions::builder().headless(true).plugins(plugins),
            ))
            .await
            .expect("before_launch hook should succeed");

            let args = args_of(&launched);

            let rules = switches(&args, "--host-resolver-rules");
            assert_eq!(rules.len(), 1, "{rules:?}");
            assert!(
                rules[0].contains("MAP update.googleapis.com ^NOTFOUND,MAP clientservices"),
                "{rules:?}"
            );
            let disabled = switches(&args, "--disable-features");
            assert_eq!(disabled.len(), 1, "{disabled:?}");
            let disabled_items: Vec<_> = disabled[0]
                .strip_prefix("--disable-features=")
                .expect("expected prefix should match")
                .split(',')
                .collect();
            for feat in ["Translate", "OptimizationHints", "MediaRouter"] {
                assert_eq!(
                    disabled_items.iter().filter(|&&f| f == feat).count(),
                    1,
                    "{feat}: {disabled_items:?}"
                );
            }
            assert_eq!(
                switches(&args, "--force-webrtc-ip-handling-policy"),
                ["--force-webrtc-ip-handling-policy=disable_non_proxied_udp"]
            );
            assert!(args.contains(&"--disable-background-networking".to_owned()));
            assert_eq!(launched.prefs["net.network_prediction_options"], 2);
        }

        #[tokio::test]
        async fn shield_refuses_a_persistent_profile_because_the_options_show_it() {
            let kept = options(
                LaunchOptions::builder()
                    .headless(true)
                    .user_data_dir("/var/profile")
                    .plugins(shielded(ShieldConfig::new())),
            );

            let error = before_launch(kept)
                .await
                .expect_err("before launch should fail");

            assert!(
                matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "shield"),
                "{error:?}"
            );
            assert!(error.to_string().contains("persistent profile"), "{error}");

            let allowed = options(
                LaunchOptions::builder()
                    .headless(true)
                    .user_data_dir("/var/profile")
                    .plugins(shielded(ShieldConfig::new().ephemeral_profile(false))),
            );
            before_launch(allowed)
                .await
                .expect("before_launch hook should succeed");
        }
    }
}
