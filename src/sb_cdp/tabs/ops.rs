//! Core protocol lifecycle operations over `BrowserCore`, `ContextCore`, and `TabCore`.

#[cfg(feature = "plugins")]
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[cfg(feature = "plugins")]
use futures_util::FutureExt as _;
#[cfg(feature = "plugins")]
use seleniumbase_rs_plugin::{
    BrowserFamily, BrowserHandle, BrowserId, Clock, ContextHandle, ContextId, ContextSettings,
    Engine, ExtensionWorker, LoadedExtension, NavOrigin, NavOutcome, Navigation, PageHandle,
    PageId, PluginError, Prompt, Result as PluginResult, Sink, TaskContext, async_trait,
};
use serde_json::{Map, Value, json};

use super::channel::{CHANNEL_SESSION, CHANNEL_TARGET};
use super::client::Client;
use super::context_options::{ContextOptions, ContextRoute};
#[cfg(any(test, feature = "test-util"))]
use super::core::MOCK_WS_URL;
use super::core::{
    BrowserCore, ContextCore, ContextTarget, DEFAULT_DOWNLOAD_DIR, GRACEFUL_CLOSE, HelperInjection,
    LOCAL_HOST, TabCore, TargetKind, devtools_authority,
};
use super::intercept::ensure_tab_intercept;
use super::intercept_types::InterceptScope;
use super::launch::{LaunchOptions, Proxy, WorkerOverrides, launch};
#[cfg(feature = "plugins")]
use super::plugin_hooks::{refused, service_workers};
#[cfg(feature = "webdriver")]
use super::proxy_auth::Credentials;
use super::sync::locked;
use super::types::{DEFAULT_TIMEOUT, plain_url};
#[cfg(feature = "plugins")]
use crate::base::plugin_guard as guard;
#[cfg(feature = "plugins")]
use crate::base::plugin_timer::TokioTimer;
use crate::base::urls::normalize_page_url;
use crate::error::{ErrorKind, SeleniumBaseError};

/// Drop guard clearing `preparing_pages` and notifying waiters on exit.
struct PrepareGuard<'a> {
    browser: &'a BrowserCore,
    target: &'a str,
}

impl Drop for PrepareGuard<'_> {
    fn drop(&mut self) {
        self.browser.finish_page_prepare(self.target);
    }
}

/// Scope on which a `Target.attachedToTarget` event arrived.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AttachScope {
    Browser,
    ChildSession,
}

/// Enables worker target auto-attach on a page session when worker hooks are registered.
async fn enable_page_worker_auto_attach(browser: &BrowserCore, session: &str) {
    if browser.inner().client.is_channel() || !browser.has_worker_hooks() {
        return;
    }
    let params = json!({
        "autoAttach": true,
        "waitForDebuggerOnStart": true,
        "flatten": true,
        "filter": [
            { "type": "worker", "exclude": false },
            { "type": "shared_worker", "exclude": false },
            { "type": "service_worker", "exclude": false },
            { "exclude": true },
        ],
    });
    if let Err(error) = browser
        .inner()
        .client
        .send("Target.setAutoAttach", params, Some(session))
        .await
    {
        tracing::debug!(
            session,
            %error,
            "page Target.setAutoAttach for workers failed",
        );
    }
}

async fn enable_worker_auto_attach_on_open_pages(browser: &BrowserCore) {
    let open_sessions: Vec<Arc<str>> = locked(&browser.inner().sessions)
        .values()
        .cloned()
        .collect();
    for session in open_sessions {
        enable_page_worker_auto_attach(browser, &session).await;
    }
}

/// Enables tab protocol domains, injects helpers, and installs plugin network/interception/hooks.
async fn prepare_session(
    browser: &BrowserCore,
    target: &str,
    session: &str,
    injection: HelperInjection,
    include_browser_intercept: bool,
) -> Result<(), SeleniumBaseError> {
    browser.prepare_base_session(session, injection).await?;
    enable_page_worker_auto_attach(browser, session).await;
    #[cfg(feature = "plugins")]
    let router_started =
        super::plugin_network::start_router(browser, target, session, include_browser_intercept)
            .await?;
    #[cfg(not(feature = "plugins"))]
    let router_started = false;
    if !router_started && browser.wants_tab_intercept(include_browser_intercept) {
        let tab = TabCore::new(
            browser.clone(),
            target.into(),
            session.into(),
            DEFAULT_TIMEOUT,
        );
        ensure_tab_intercept(
            browser,
            &tab,
            InterceptScope::from_bool(include_browser_intercept),
        )
        .await?;
    }
    #[cfg(feature = "plugins")]
    {
        let tab = TabCore::new(
            browser.clone(),
            target.into(),
            session.into(),
            DEFAULT_TIMEOUT,
        );
        let plugin_tab = PluginTab::new(tab);
        super::plugin_hooks::on_page_created(&browser.inner().options.plugins, &plugin_tab).await?;
    };
    Ok(())
}

/// Prepares a newly auto-attached `page` target before it resumes from `waitForDebuggerOnStart`.
pub(super) async fn prepare_auto_attached_page(
    browser: &BrowserCore,
    target: &str,
    session: &str,
    include_browser_intercept: bool,
    browser_context_id: Option<&str>,
) -> Result<(), SeleniumBaseError> {
    if browser.claim_page_prepare(target).await.is_some() {
        return Ok(());
    }
    let _guard = PrepareGuard { browser, target };
    if let Some(context_id) = browser_context_id {
        #[cfg(feature = "plugins")]
        locked(&browser.inner().tab_contexts).insert(target.to_owned(), context_id.to_owned());
        if let Some(credentials) = browser.context_route(context_id).and_then(|route| {
            route
                .proxy
                .credentials()
                .map(|(u, p)| (u.to_owned(), p.to_owned()))
        }) {
            browser.inner().auth.register(session, credentials);
            browser.ensure_proxy_auth();
        }
    }
    prepare_session(
        browser,
        target,
        session,
        HelperInjection::Eager,
        include_browser_intercept,
    )
    .await?;
    #[cfg(any(feature = "webdriver", test))]
    {
        let auth = browser.proxy_auth();
        if (auth.has_launch_credentials() || auth.handles_auth(session))
            && auth.claim_target(target)
            && let Err(error) = browser.enable_tab_proxy_login(session).await
        {
            tracing::warn!(
                target,
                session,
                %error,
                "a tab's proxy login could not be turned on: {error}",
            );
        }
    }
    browser.note_page(target);
    locked(&browser.inner().sessions).insert(target.to_owned(), session.into());
    Ok(())
}

/// Installs proxy authentication across existing and future targets.
#[cfg(any(feature = "webdriver", test))]
pub(in crate::sb_cdp) async fn answer_proxy_in_every_tab(
    browser: &BrowserCore,
) -> Result<(), SeleniumBaseError> {
    let inner = browser.inner();
    browser.ensure_proxy_auth();
    for info in browser.list_pages().await? {
        if inner.auth.claim_target(&info.id) {
            let attached = inner
                .client
                .send(
                    "Target.attachToTarget",
                    json!({ "targetId": info.id, "flatten": true }),
                    None,
                )
                .await?;
            let session = attached["sessionId"]
                .as_str()
                .ok_or_else(|| SeleniumBaseError::cdp_driver("attach returned no sessionId"))?;
            BrowserCore::enable_proxy_login(&inner.client, session).await?;
        }
    }
    ensure_target_auto_attach(browser).await
}

/// Turns on `Target.setAutoAttach` (idempotently) with `waitForDebuggerOnStart: true`
/// so new tabs get proxy auth and new workers (`worker` / `shared_worker` /
/// `service_worker`) get worker emulation overrides and init scripts before resuming.
pub(in crate::sb_cdp) async fn ensure_target_auto_attach(
    browser: &BrowserCore,
) -> Result<(), SeleniumBaseError> {
    let inner = browser.inner();
    if inner.auto_attach_started.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let mut events = inner.client.events();
    let weak = browser.downgrade();
    let task = tokio::spawn(async move {
        while let Some(event) = events.next().await {
            if event.method == "Target.attachedToTarget" {
                let Some(inner) = weak.upgrade() else {
                    break;
                };
                let scope = if event.session_id.is_none() {
                    AttachScope::Browser
                } else {
                    AttachScope::ChildSession
                };
                let core = BrowserCore::from_inner(inner);
                handle_attached_target(&core, &event.params, scope);
            }
        }
    });
    locked(&inner.tasks).push(task);
    if let Err(error) = inner
        .client
        .send(
            "Target.setAutoAttach",
            json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true }),
            None,
        )
        .await
    {
        inner.auto_attach_started.store(false, Ordering::SeqCst);
        return Err(error);
    }
    Ok(())
}

/// Adds a worker bootstrap script and ensures worker auto-attach is active.
pub(in crate::sb_cdp) async fn add_worker_init_script(
    browser: &BrowserCore,
    script: &str,
) -> Result<(), SeleniumBaseError> {
    {
        let mut scripts = locked(&browser.inner().worker_init_scripts);
        if !scripts.iter().any(|existing| existing == script) {
            scripts.push(script.to_owned());
        }
    }
    ensure_target_auto_attach(browser).await?;
    enable_worker_auto_attach_on_open_pages(browser).await;
    Ok(())
}

/// Sets worker emulation overrides and ensures worker auto-attach is active.
pub(in crate::sb_cdp) async fn set_worker_overrides(
    browser: &BrowserCore,
    overrides: WorkerOverrides,
) -> Result<(), SeleniumBaseError> {
    *locked(&browser.inner().worker_overrides) = Some(overrides);
    ensure_target_auto_attach(browser).await?;
    enable_worker_auto_attach_on_open_pages(browser).await;
    Ok(())
}

fn wants_auto_prepare_page(browser: &BrowserCore) -> bool {
    let inner = browser.inner();
    if inner.attached.load(Ordering::Relaxed) || inner.options.cdp_url.is_some() {
        return false;
    }
    #[cfg(feature = "plugins")]
    let has_plugins = !inner.options.plugins.is_empty();
    #[cfg(not(feature = "plugins"))]
    let has_plugins = false;
    has_plugins
        || browser.has_worker_hooks()
        || inner.intercept.has_rules_for_new_tab()
        || inner.options.has_base_session_overrides()
        || !locked(&inner.user_init_scripts).is_empty()
        || inner.shield_webrtc_runtime.load(Ordering::Relaxed)
        || locked(&inner.color_scheme).is_some()
}

async fn resume_waiting_target(client: &Client, session: &str) {
    if let Err(error) = client
        .send("Runtime.runIfWaitingForDebugger", json!({}), Some(session))
        .await
    {
        tracing::debug!(session, %error, "could not resume waiting debugger target");
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResumeMode {
    Resume,
    LeavePaused,
}

fn spawn_worker_attach(browser: &BrowserCore, session: &str, resume: ResumeMode) {
    let inner = browser.inner();
    let core = browser.clone();
    let session_owned = session.to_owned();
    let overrides = locked(&inner.worker_overrides).clone();
    let scripts = locked(&inner.worker_init_scripts).clone();
    tokio::spawn(async move {
        apply_worker_scope(
            &core.inner().client,
            &session_owned,
            overrides.as_ref(),
            &scripts,
        )
        .await;
        if resume == ResumeMode::Resume {
            resume_waiting_target(&core.inner().client, &session_owned).await;
        }
    });
}

fn handle_attached_target(browser: &BrowserCore, params: &Value, scope: AttachScope) {
    let inner = browser.inner();
    let Some(session) = params["sessionId"].as_str() else {
        return;
    };
    let info = &params["targetInfo"];
    let target_type = info["type"].as_str().unwrap_or("");
    let waiting = params["waitingForDebugger"].as_bool() == Some(true);

    if matches!(target_type, "worker" | "shared_worker" | "service_worker") {
        let resume = if waiting {
            ResumeMode::Resume
        } else {
            ResumeMode::LeavePaused
        };
        spawn_worker_attach(browser, session, resume);
        return;
    }

    if scope == AttachScope::ChildSession {
        // Non-worker child targets (such as HAR's cross-site iframe attaches)
        // are owned and resumed by the page-scoped feature that requested them.
        return;
    }

    if target_type == "page"
        && let Some(target_id) = info["targetId"].as_str()
    {
        let is_popup = info["openerId"].as_str().is_some();
        if wants_auto_prepare_page(browser) {
            let core = browser.clone();
            let target = target_id.to_owned();
            let session_owned = session.to_owned();
            let browser_context_id = info["browserContextId"].as_str().map(str::to_owned);
            let include_browser = !is_popup || inner.intercept.new_tabs();
            if is_popup && !include_browser {
                core.opt_out_intercept(&target);
            }
            tokio::spawn(async move {
                if let Err(error) = prepare_auto_attached_page(
                    &core,
                    &target,
                    &session_owned,
                    include_browser,
                    browser_context_id.as_deref(),
                )
                .await
                {
                    tracing::warn!(
                        target = %target,
                        session = %session_owned,
                        %error,
                        "could not prepare new tab before resuming",
                    );
                }
                if waiting {
                    resume_waiting_target(&core.inner().client, &session_owned).await;
                }
            });
            return;
        }
        if is_popup && !inner.intercept.new_tabs() {
            locked(&inner.opted_out_intercept).insert(target_id.to_owned());
        }
    }

    #[cfg(any(feature = "webdriver", test))]
    let enable_proxy = target_type == "page"
        && inner.auth.has_launch_credentials()
        && info["targetId"]
            .as_str()
            .is_some_and(|target| inner.auth.claim_target(target));
    #[cfg(not(any(feature = "webdriver", test)))]
    let enable_proxy = false;

    if enable_proxy || waiting {
        let client = Arc::clone(&inner.client);
        let session_owned = session.to_owned();
        tokio::spawn(async move {
            #[cfg(any(feature = "webdriver", test))]
            if enable_proxy
                && let Err(error) = BrowserCore::enable_proxy_login(&client, &session_owned).await
            {
                tracing::event!(
                    name: "cdp.browser.proxy_login.tab",
                    tracing::Level::WARN,
                    error = %error,
                    "a tab's proxy login could not be turned on: {error}",
                );
            }
            if waiting {
                resume_waiting_target(&client, &session_owned).await;
            }
        });
    }
}

async fn send_worker_step(client: &Client, session: &str, method: &str, params: Value) {
    let step = tokio::time::timeout(
        Duration::from_secs(5),
        client.send(method, params, Some(session)),
    )
    .await;
    match step {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => {
            tracing::debug!(session, method, %error, "worker scope step failed");
        }
        Err(elapsed) => {
            tracing::debug!(session, method, error = %elapsed, "worker scope step timed out");
        }
    }
}

async fn apply_worker_scope(
    client: &Client,
    session: &str,
    overrides: Option<&WorkerOverrides>,
    scripts: &[String],
) {
    if let Some(ov) = overrides {
        if ov.user_agent_value().is_some()
            || ov.accept_language_value().is_some()
            || ov.platform_value().is_some()
        {
            let mut params = Map::new();
            if let Some(ua) = ov.user_agent_value() {
                params.insert("userAgent".to_owned(), Value::String(ua.to_owned()));
            }
            if let Some(lang) = ov.accept_language_value() {
                params.insert("acceptLanguage".to_owned(), Value::String(lang.to_owned()));
            }
            if let Some(plat) = ov.platform_value() {
                params.insert("platform".to_owned(), Value::String(plat.to_owned()));
            }
            send_worker_step(
                client,
                session,
                "Emulation.setUserAgentOverride",
                Value::Object(params),
            )
            .await;
        }
        if let Some(cores) = ov.hardware_concurrency_value() {
            send_worker_step(
                client,
                session,
                "Emulation.setHardwareConcurrencyOverride",
                json!({ "hardwareConcurrency": cores }),
            )
            .await;
        }
        if let Some(locale) = ov.locale_value() {
            send_worker_step(
                client,
                session,
                "Emulation.setLocaleOverride",
                json!({ "locale": locale }),
            )
            .await;
        }
        if let Some(tz) = ov.timezone_id_value() {
            send_worker_step(
                client,
                session,
                "Emulation.setTimezoneOverride",
                json!({ "timezoneId": tz }),
            )
            .await;
        }
    }
    for script in scripts {
        send_worker_step(
            client,
            session,
            "Runtime.evaluate",
            json!({
                "expression": script,
                "allowUnsafeEvalBlockedByCSP": true,
            }),
        )
        .await;
    }
}

/// Returns the attached session id for `id`, preparing the session on first attach.
async fn session_for(
    browser: &BrowserCore,
    id: &str,
    injection: HelperInjection,
) -> Result<Arc<str>, SeleniumBaseError> {
    if let Some(session) = browser.claim_page_prepare(id).await {
        return Ok(session);
    }
    let _guard = PrepareGuard {
        browser,
        target: id,
    };
    let session: Arc<str> = if browser.inner().client.is_channel() {
        if id != CHANNEL_TARGET {
            return Err(SeleniumBaseError::cdp_driver(format!(
                "a browser over a DevTools channel has the one page {CHANNEL_TARGET:?}, not {id:?}"
            )));
        }
        CHANNEL_SESSION.into()
    } else {
        let response = browser
            .execute(
                "Target.attachToTarget",
                json!({ "targetId": id, "flatten": true }),
            )
            .await?;
        response["sessionId"]
            .as_str()
            .ok_or_else(|| SeleniumBaseError::cdp_driver("attach returned no sessionId"))?
            .into()
    };
    let include_browser = browser.includes_browser_intercept(id);
    prepare_session(browser, id, &session, injection, include_browser).await?;
    browser.note_page(id);
    locked(&browser.inner().sessions).insert(id.to_owned(), Arc::clone(&session));
    Ok(session)
}

/// Attaches to target `id` and returns its [`TabCore`].
pub(super) async fn attach_tab_core(
    browser: &BrowserCore,
    id: &str,
) -> Result<TabCore, SeleniumBaseError> {
    attach_tab_core_with(browser, id, HelperInjection::Eager).await
}

async fn attach_tab_core_with(
    browser: &BrowserCore,
    id: &str,
    injection: HelperInjection,
) -> Result<TabCore, SeleniumBaseError> {
    let session = session_for(browser, id, injection).await?;
    Ok(TabCore::new(
        browser.clone(),
        id.into(),
        session,
        DEFAULT_TIMEOUT,
    ))
}

/// Returns the first tab core, opening a blank one if none exists.
pub(super) async fn default_tab_core(browser: &BrowserCore) -> Result<TabCore, SeleniumBaseError> {
    if let Some(id) = locked(&browser.inner().initial_target_id).take()
        && let Some(session) = locked(&browser.inner().sessions).get(&id).cloned()
    {
        return Ok(TabCore::new(
            browser.clone(),
            id.into(),
            session,
            DEFAULT_TIMEOUT,
        ));
    }
    match browser.list_pages().await?.into_iter().next() {
        Some(info) => {
            let injection = if !browser.inner().attached.load(Ordering::Relaxed)
                && (info.url.is_empty() || info.url == "about:blank")
            {
                HelperInjection::Deferred
            } else {
                HelperInjection::Eager
            };
            attach_tab_core_with(browser, &info.id, injection).await
        }
        None => open_tab_core(browser, None, TargetKind::Tab, None).await,
    }
}

/// Returns the most recently opened tab core.
pub(super) async fn newest_tab_core(browser: &BrowserCore) -> Result<TabCore, SeleniumBaseError> {
    let infos = browser.list_pages().await?;
    let newest = infos
        .last()
        .ok_or_else(SeleniumBaseError::session_not_started)?;
    attach_tab_core(browser, &newest.id).await
}

/// Picks one open tab by target id or URL substring and attaches to it.
pub(super) async fn select_tab_core(
    browser: &BrowserCore,
    selector: &str,
) -> Result<TabCore, SeleniumBaseError> {
    if selector.is_empty() {
        return Err(SeleniumBaseError::invalid_config(
            "a tab selector (a target id or part of a URL) cannot be empty",
        ));
    }
    let tabs = browser.list_pages().await?;
    let chosen = tabs
        .iter()
        .find(|tab| tab.id == selector)
        .or_else(|| tabs.iter().find(|tab| tab.url.contains(selector)))
        .ok_or_else(|| {
            SeleniumBaseError::cdp_driver(format!(
                "no open tab has the target id or URL text {selector:?}"
            ))
        })?;
    attach_tab_core(browser, &chosen.id).await
}

/// Creates a new tab or window on `browser` and navigates it to `url` if given.
pub(super) async fn open_tab_core(
    browser: &BrowserCore,
    url: Option<&str>,
    kind: TargetKind,
    context: Option<ContextTarget<'_>>,
) -> Result<TabCore, SeleniumBaseError> {
    if browser.inner().client.is_channel() {
        return Err(SeleniumBaseError::cdp_driver(
            "a browser over a DevTools channel drives the one page the channel reaches; \
             it cannot open tabs or windows",
        ));
    }
    let mut params =
        json!({ "url": "about:blank", "newWindow": matches!(kind, TargetKind::Window) });
    if let Some(context) = &context {
        params["browserContextId"] = json!(context.id);
    }
    let response = browser.execute("Target.createTarget", params).await?;
    let id = response["targetId"]
        .as_str()
        .ok_or_else(|| SeleniumBaseError::cdp_driver("Target.createTarget returned no targetId"))?;
    browser.note_page(id);
    #[cfg(feature = "plugins")]
    if let Some(context) = &context {
        locked(&browser.inner().tab_contexts).insert(id.to_owned(), context.id.to_owned());
    }

    let session = match session_for(browser, id, HelperInjection::Deferred).await {
        Ok(session) => session,
        Err(error) => {
            if matches!(error.kind(), ErrorKind::Plugin { .. }) {
                browser.forget_page(id);
                browser.close_rejected_target(id).await;
            }
            return Err(error);
        }
    };
    if let Some(credentials) = context.and_then(|context| context.credentials) {
        browser.inner().auth.register(&session, credentials.clone());
        browser.enable_tab_proxy_login(&session).await?;
        browser.ensure_proxy_auth();
    }
    let tab = TabCore::new(browser.clone(), id.into(), session, DEFAULT_TIMEOUT);
    if let Some(url) = url
        && let Err(error) = goto_tab(&tab, url).await
    {
        if matches!(error.kind(), ErrorKind::Plugin { .. }) {
            browser.close_rejected_target(id).await;
            browser.forget_page(id);
        }
        return Err(error);
    }
    Ok(tab)
}

async fn create_context_core(
    browser: &BrowserCore,
    options: ContextOptions,
) -> Result<ContextCore, SeleniumBaseError> {
    let mut params = json!({});
    let bypass = options.bypass_hosts();
    if let Some(proxy) = options.proxy_config() {
        params["proxyServer"] = json!(proxy.server());
        if !bypass.is_empty() {
            params["proxyBypassList"] = json!(bypass.join(";"));
        }
    }
    let response = browser
        .execute("Target.createBrowserContext", params)
        .await?;
    let id = response["browserContextId"].as_str().ok_or_else(|| {
        SeleniumBaseError::cdp_driver("Target.createBrowserContext returned no browserContextId")
    })?;
    if let Some(proxy) = options.proxy_config() {
        locked(&browser.inner().context_routes).insert(
            id.to_owned(),
            ContextRoute {
                proxy: proxy.clone(),
                bypass: bypass.to_vec(),
            },
        );
    }
    Ok(ContextCore::new(
        browser.clone(),
        id.into(),
        options
            .proxy_config()
            .and_then(Proxy::credentials)
            .map(|(user, pass)| (user.to_owned(), pass.to_owned())),
    ))
}

pub(super) async fn new_context_core(
    browser: &BrowserCore,
    options: ContextOptions,
) -> Result<ContextCore, SeleniumBaseError> {
    #[cfg(feature = "plugins")]
    let options =
        super::plugin_hooks::before_context(&browser.inner().options.plugins, options).await?;
    let context = create_context_core(browser, options).await?;
    #[cfg(feature = "plugins")]
    {
        let link = ContextLink::new(context.clone());
        if let Err(error) =
            super::plugin_hooks::on_context_created(&browser.inner().options.plugins, &link).await
        {
            if let Err(failure) = dispose_context(&context).await {
                tracing::event!(
                    name: "cdp.plugin.context.dispose_failed",
                    tracing::Level::WARN,
                    error = %failure,
                    "a context a plugin stopped could not be disposed of: {{error}}",
                );
            }
            return Err(error);
        }
    }
    Ok(context)
}

pub(super) async fn open_context_page(
    context: &ContextCore,
    url: Option<&str>,
) -> Result<TabCore, SeleniumBaseError> {
    let kind = if context.has_pages() {
        TargetKind::Tab
    } else {
        TargetKind::Window
    };
    let tab = open_tab_core(
        &context.data().browser,
        url,
        kind,
        Some(ContextTarget {
            id: &context.data().id,
            credentials: context.data().credentials.as_ref(),
        }),
    )
    .await?;
    context.record_page(&tab.data().id);
    Ok(tab)
}

pub(super) async fn dispose_context(context: &ContextCore) -> Result<(), SeleniumBaseError> {
    let outcome = context.dispose_base().await;
    #[cfg(feature = "plugins")]
    if outcome.is_ok() && !context.data().gone.swap(true, Ordering::SeqCst) {
        super::plugin_hooks::on_context_closed(
            &context.data().browser.inner().options.plugins,
            &context.data().id,
        )
        .await;
    }
    outcome
}

pub(super) async fn goto_tab(tab: &TabCore, url: &str) -> Result<(), SeleniumBaseError> {
    tab.traced(
        "goto",
        String::new,
        || Some(plain_url(url)),
        goto_tab_untraced(tab, url),
    )
    .await
}

async fn goto_tab_untraced(tab: &TabCore, url: &str) -> Result<(), SeleniumBaseError> {
    let url = normalize_page_url(url)?;
    #[cfg(feature = "plugins")]
    if !tab.data().browser.inner().options.plugins.is_empty() {
        return navigate_tab(tab, url, NavOrigin::Program).await;
    }
    tab.load(url).await
}

/// Whether the tab, at `current`, is already on `wanted`.
pub(super) fn is_same_page(current: &str, wanted: &str) -> bool {
    crate::base::urls::is_same_page_url(current, wanted)
}

#[cfg(feature = "plugins")]
fn forward_protocol_events(browser: &BrowserCore) {
    let names = browser.inner().options.plugins.protocol_events();
    if names.is_empty() {
        return;
    }
    let mut events = browser.inner().client.events();
    let inner = browser.downgrade();
    let task = tokio::spawn(async move {
        while let Some(event) = events.next().await {
            if !names.contains(&event.method) {
                continue;
            }
            let Some(inner) = inner.upgrade() else {
                break;
            };
            let core = BrowserCore::from_inner(inner);
            super::plugin_hooks::deliver_event(
                &core.inner().options.plugins,
                &BrowserLink { browser: &core },
                event,
            )
            .await;
        }
    });
    locked(&browser.inner().tasks).push(task);
}

pub(super) async fn launch_core(options: LaunchOptions) -> Result<BrowserCore, SeleniumBaseError> {
    if let Some(address) = options.cdp_url().map(str::to_owned) {
        return attach_endpoint_core(&address, options).await;
    }
    #[cfg(feature = "plugins")]
    let options = super::plugin_hooks::before_launch(options).await?;
    let launched = launch_retrying_core(&options).await;
    #[cfg(feature = "plugins")]
    settle_plugins_core(&launched, &options.plugins).await;
    launched
}

async fn launch_retrying_core(options: &LaunchOptions) -> Result<BrowserCore, SeleniumBaseError> {
    let mut attempt = 0_u8;
    loop {
        attempt += 1;
        match launch_once_core(options).await {
            Ok(core) => return Ok(core),
            Err(error) if attempt < 2 && !matches!(error.kind(), ErrorKind::Plugin { .. }) => {
                tracing::event!(
                    name: "cdp.browser.launch.retry",
                    tracing::Level::WARN,
                    attempt,
                    error = %error,
                    "launch attempt {{attempt}} failed, retrying: {{error}}",
                );
            }
            Err(error) => return Err(error),
        }
    }
}

async fn launch_once_core(options: &LaunchOptions) -> Result<BrowserCore, SeleniumBaseError> {
    let mut launched = launch(options).await?;
    let client = Arc::new(Client::connect(&launched.ws_url).await?);
    let core = BrowserCore::from_parts(
        client,
        launched.child.take(),
        launched.profile,
        Some(launched.guard),
        (LOCAL_HOST.to_owned(), launched.port),
        launched.ws_url,
        options.clone(),
    );
    *locked(&core.inner().display) = launched.display;
    *locked(&core.inner().binary_path) = Some(launched.binary);

    start_core(&core, &launched.unpacked_extensions).await?;
    Ok(core)
}

#[cfg(feature = "plugins")]
async fn settle_plugins_core(
    launched: &Result<BrowserCore, SeleniumBaseError>,
    plugins: &seleniumbase_rs_plugin::PluginSet,
) {
    match launched {
        Ok(core) => core.inner().plugins_open.store(true, Ordering::SeqCst),
        Err(_) => super::plugin_hooks::on_close(plugins).await,
    }
}

async fn start_core(
    core: &BrowserCore,
    unpacked_extensions: &[std::path::PathBuf],
) -> Result<(), SeleniumBaseError> {
    if core.inner().auth.has_launch_credentials() {
        core.ensure_proxy_auth();
    }
    if core.inner().options.accept_insecure_certs {
        core.execute(
            "Security.setIgnoreCertificateErrors",
            json!({ "ignore": true }),
        )
        .await?;
    }
    if core.wants_browser_auto_attach() {
        ensure_target_auto_attach(core).await?;
    }
    let extension_dirs: Vec<std::path::PathBuf> = core
        .inner()
        .options
        .extensions
        .iter()
        .chain(unpacked_extensions.iter())
        .cloned()
        .collect();
    for dir in &extension_dirs {
        let loaded = core
            .execute(
                "Extensions.loadUnpacked",
                json!({ "path": dir.to_string_lossy() }),
            )
            .await
            .map_err(|error| {
                SeleniumBaseError::new(
                    ErrorKind::InvalidConfig(format!(
                        "the extension in {} could not be loaded: {error:#}",
                        dir.display()
                    )),
                    error,
                )
            })?;
        if let Some(id) = loaded["id"].as_str() {
            locked(&core.inner().extension_ids).push(id.to_owned());
            #[cfg(feature = "plugins")]
            locked(&core.inner().loaded_extensions).push((id.to_owned(), dir.clone()));
        }
    }
    #[cfg(feature = "plugins")]
    super::plugin_hooks::on_browser(
        &core.inner().options.plugins,
        &BrowserLink { browser: core },
    )
    .await?;
    #[cfg(feature = "plugins")]
    forward_protocol_events(core);
    let (tab_result, ()) = tokio::join!(
        default_tab_core(core),
        core.use_default_download_dir(Path::new(DEFAULT_DOWNLOAD_DIR)),
    );
    let tab = tab_result?;
    *locked(&core.inner().initial_target_id) = Some(tab.data().id.to_string());
    if let Some(url) = &core.inner().options.url {
        goto_tab(&tab, url).await?;
    }
    Ok(())
}

pub(super) async fn attach_core(
    host: &str,
    port: u16,
    options: LaunchOptions,
) -> Result<BrowserCore, SeleniumBaseError> {
    attach_endpoint_core(
        &format!("http://{}", devtools_authority(host, port)),
        options,
    )
    .await
}

async fn attach_endpoint_core(
    address: &str,
    options: LaunchOptions,
) -> Result<BrowserCore, SeleniumBaseError> {
    let (endpoint, version) = super::endpoint::resolve(address, options.startup_timeout).await?;
    let http = url::Url::parse(endpoint.http_url())
        .map_err(|_error| SeleniumBaseError::cdp_driver("invalid resolved DevTools address"))?;
    let host = http
        .host_str()
        .ok_or_else(|| SeleniumBaseError::cdp_driver("missing DevTools host"))?;
    let port = http
        .port_or_known_default()
        .ok_or_else(|| SeleniumBaseError::cdp_driver("missing DevTools port"))?;
    let ws_url = endpoint.websocket_url().to_owned();
    let client =
        Arc::new(Client::connect(&ws_url).await.map_err(|_error| {
            SeleniumBaseError::cdp_driver("cannot connect to debugger WebSocket")
        })?);
    #[cfg(feature = "plugins")]
    let version = if version.get("User-Agent").is_none() {
        let actual = client.send("Browser.getVersion", json!({}), None).await?;
        json!({ "User-Agent": actual["userAgent"] })
    } else {
        version
    };
    #[cfg(not(feature = "plugins"))]
    let _ = version;
    #[cfg(feature = "plugins")]
    let options = {
        let mut options = options;
        options.plugins = super::plugin_hooks::for_attach(&options.plugins, &version)?;
        options
    };
    let core = BrowserCore::from_parts(
        client,
        None,
        None,
        None,
        (host.to_owned(), port),
        ws_url,
        options,
    );
    core.inner().attached.store(true, Ordering::SeqCst);
    #[cfg(feature = "plugins")]
    super::plugin_hooks::on_browser(
        &core.inner().options.plugins,
        &BrowserLink { browser: &core },
    )
    .await?;
    #[cfg(feature = "plugins")]
    core.inner().plugins_open.store(true, Ordering::SeqCst);
    #[cfg(feature = "plugins")]
    forward_protocol_events(&core);

    Ok(core)
}

#[cfg(feature = "webdriver")]
pub(super) async fn connect_answering_proxy_core(
    host: &str,
    port: u16,
    credentials: Credentials,
) -> Result<BrowserCore, SeleniumBaseError> {
    let mut core = attach_core(host, port, LaunchOptions::default()).await?;
    core.set_proxy_credentials(credentials)?;
    answer_proxy_in_every_tab(&core).await?;
    Ok(core)
}

#[cfg(test)]
pub(super) async fn answering_proxy_core(
    mut core: BrowserCore,
    credentials: super::proxy_auth::Credentials,
) -> Result<BrowserCore, SeleniumBaseError> {
    core.set_proxy_credentials(credentials)?;
    answer_proxy_in_every_tab(&core).await?;
    Ok(core)
}

#[cfg(any(test, feature = "test-util"))]
pub(super) async fn launch_mocked_core(
    options: LaunchOptions,
    mock: &super::mock::MockCtrl,
) -> Result<BrowserCore, SeleniumBaseError> {
    #[cfg(feature = "plugins")]
    let options = super::plugin_hooks::before_launch(options).await?;
    #[cfg(feature = "plugins")]
    let plugins = options.plugins.clone();
    let core = BrowserCore::from_parts(
        Arc::new(Client::mocked(mock.clone())),
        None,
        None,
        None,
        (LOCAL_HOST.to_owned(), 0),
        MOCK_WS_URL.to_owned(),
        options,
    );
    let launched = start_core(&core, &[]).await.map(|()| core);
    #[cfg(feature = "plugins")]
    settle_plugins_core(&launched, &plugins).await;
    launched
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::sb_cdp) enum CloseMode {
    /// Closes launched browsers (`Browser.close` + process wait/kill) and detaches attached ones.
    Default,
    /// Detaches from the browser without sending `Browser.close` or terminating any child process.
    Detach,
    /// Always sends `Browser.close` before disconnecting, even for externally attached browsers.
    ForceClose,
}

pub(super) async fn close_core(core: &BrowserCore) -> Result<(), SeleniumBaseError> {
    close_core_with_mode(core, CloseMode::Default).await
}

pub(in crate::sb_cdp) async fn close_core_with_mode(
    core: &BrowserCore,
    mode: CloseMode,
) -> Result<(), SeleniumBaseError> {
    #[cfg(feature = "plugins")]
    if core.inner().plugins_open.swap(false, Ordering::SeqCst) {
        super::plugin_hooks::before_close(
            &core.inner().options.plugins,
            &BrowserLink { browser: core },
        )
        .await;
        super::plugin_hooks::on_close(&core.inner().options.plugins).await;
    }
    let tasks: Vec<_> = locked(&core.inner().tasks).drain(..).collect();
    for task in tasks {
        task.abort();
    }
    if core.inner().attached.load(Ordering::SeqCst) || mode == CloseMode::Detach {
        core.release_attached().await;
    }
    core.close_all_page_clients().await;

    let child_opt = core.inner().process.lock().await.take();
    let should_close_browser = match mode {
        CloseMode::Detach => false,
        CloseMode::Default => child_opt.is_some(),
        CloseMode::ForceClose => true,
    };
    if should_close_browser
        && tokio::time::timeout(GRACEFUL_CLOSE, core.execute("Browser.close", json!({})))
            .await
            .is_err()
    {
        tracing::debug!("graceful Browser.close timed out");
    }
    if mode == CloseMode::Detach {
        if let Some(mut guard) = locked(&core.inner().guard).take() {
            guard.disarm();
        }
        if let Some(profile) = locked(&core.inner().profile).take() {
            let kept = profile.keep();
            tracing::debug!(
                path = %kept.display(),
                "preserved temporary browser profile directory on detach"
            );
        }
        // `launch` omits `kill_on_drop(true)`, so dropping the handle leaves the process running.
        drop(child_opt);
    } else if let Some(mut child) = child_opt
        && tokio::time::timeout(GRACEFUL_CLOSE, child.wait())
            .await
            .is_err()
        && let Err(error) = child.kill().await
    {
        tracing::debug!(%error, "CDP browser kill failed during close");
    }
    core.inner().client.close().await;
    Ok(())
}

#[cfg(feature = "plugins")]
pub(super) async fn run_task_core(
    core: &BrowserCore,
    name: &str,
    input: &Value,
    sink: &dyn Sink,
    prompt: &dyn Prompt,
) -> Result<Value, SeleniumBaseError> {
    let plugins = &core.inner().options.plugins;
    let named = |error: PluginError| SeleniumBaseError::plugin(name, error.to_string());
    let task = plugins.task(name).map_err(named)?;
    let clock = plugins
        .clock()
        .or_else(|| crate::base::plugin_timer::timed(plugins.clone()).clock())
        .ok_or_else(|| SeleniumBaseError::plugin(name, "the plugin set has no clock"))?;
    let link = BrowserLink { browser: core };
    let guarded = plugins.guarded_browser(name, &link).map_err(named)?;
    let cx = TaskContext::new(&guarded, input, sink, plugins, &clock, prompt);
    #[expect(
        clippy::disallowed_methods,
        reason = "a plugin task panic becomes a plugin error instead of unwinding across the browser session"
    )]
    match AssertUnwindSafe(task.run(&cx)).catch_unwind().await {
        Ok(result) => result.map_err(named),
        Err(payload) => Err(SeleniumBaseError::plugin(
            name,
            format!(
                "its task panicked: {}",
                crate::common::panic_message(payload.as_ref())
            ),
        )),
    }
}

/// Runs a navigation through plugins on `tab`.
#[cfg(feature = "plugins")]
pub(super) async fn navigate_tab(
    tab: &TabCore,
    url: String,
    origin: NavOrigin,
) -> Result<(), SeleniumBaseError> {
    let plugins = &tab.data().browser.inner().options.plugins;
    let plugin_tab = PluginTab::new(tab.clone());
    let navigation = plugins
        .before_navigate(&plugin_tab, &Navigation::new(url, origin))
        .await?;
    let result = tab.load(navigation.url.clone()).await;
    let outcome = outcome_of(tab, navigation.url, &result).await;
    for error in plugins.after_navigate(&plugin_tab, &outcome).await {
        tracing::event!(
            name: "cdp.plugin.after_navigate.failed",
            tracing::Level::WARN,
            error = %error,
            "a plugin failed after a navigation: {{error}}",
        );
    }
    result
}

/// How a navigation to `url` ended, as the plugins are told.
#[cfg(feature = "plugins")]
async fn outcome_of(
    tab: &TabCore,
    url: String,
    result: &Result<(), SeleniumBaseError>,
) -> NavOutcome {
    match result {
        Err(error) => NavOutcome::new(url).failed(
            error
                .navigation_reason()
                .map_or_else(|| error.to_string(), str::to_owned),
        ),
        Ok(()) => match document_status(tab).await {
            Some(status) => NavOutcome::new(url).status(status),
            None => NavOutcome::new(url),
        },
    }
}

/// The HTTP status of the document the tab loaded (`responseStatus` of navigation timing).
#[cfg(feature = "plugins")]
async fn document_status(tab: &TabCore) -> Option<u16> {
    let answer = match tab
        .execute(
            "Runtime.evaluate",
            json!({
                "expression": "(performance.getEntriesByType('navigation')[0] || {}).responseStatus || 0",
                "returnByValue": true,
            }),
        )
        .await
    {
        Ok(answer) => answer,
        Err(error) => {
            tracing::debug!(%error, "document_status could not evaluate navigation responseStatus");
            return None;
        }
    };
    let status = u16::try_from(answer["result"]["value"].as_u64()?).ok()?;
    (status > 0).then_some(status)
}

#[cfg(feature = "plugins")]
/// The browser, as plugins see it.
#[derive(Debug)]
struct BrowserLink<'a> {
    browser: &'a BrowserCore,
}

#[cfg(feature = "plugins")]
#[async_trait]
impl BrowserHandle for BrowserLink<'_> {
    fn engine(&self) -> Engine {
        Engine::Cdp
    }

    fn family(&self) -> BrowserFamily {
        BrowserFamily::Chromium
    }

    fn id(&self) -> BrowserId {
        BrowserId::new(format!(
            "cdp:{}:{}",
            self.browser.debugging_host(),
            self.browser.debugging_port()
        ))
    }

    fn extensions(&self) -> Vec<LoadedExtension> {
        self.browser
            .loaded_extensions()
            .into_iter()
            .map(|(id, path)| LoadedExtension::new(id, path))
            .collect()
    }

    async fn extension_workers(&self) -> PluginResult<Vec<ExtensionWorker>> {
        let ids: Vec<String> = self
            .browser
            .loaded_extensions()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let targets = self
            .browser
            .execute("Target.getTargets", json!({}))
            .await
            .map_err(|error| refused(&error))?;
        Ok(service_workers(&ids, &targets))
    }

    fn clock(&self) -> Option<Clock> {
        Some(Clock::new(Arc::new(TokioTimer)))
    }

    async fn new_context<'a>(
        &'a self,
        settings: ContextSettings,
    ) -> PluginResult<Box<dyn ContextHandle + 'a>> {
        let options = ContextOptions::from_settings(settings).map_err(|error| refused(&error))?;
        let context = new_context_core(self.browser, options)
            .await
            .map_err(|error| refused(&error))?;
        Ok(Box::new(ContextLink::new(context)))
    }

    async fn new_page<'a>(&'a self, url: Option<&str>) -> PluginResult<Box<dyn PageHandle + 'a>> {
        let tab = open_tab_core(self.browser, url, TargetKind::Tab, None)
            .await
            .map_err(|error| refused(&error))?;
        Ok(Box::new(PluginTab::new(tab)))
    }

    async fn send(&self, method: &str, params: Value) -> PluginResult<Value> {
        guard::refuse_interception(method)?;
        self.browser
            .execute(method, params)
            .await
            .map_err(|error| refused(&error))
    }
}

/// A browser context, as plugins see it.
#[cfg(feature = "plugins")]
#[derive(Debug)]
struct ContextLink {
    context: ContextCore,
    id: ContextId,
}

#[cfg(feature = "plugins")]
impl ContextLink {
    fn new(context: ContextCore) -> Self {
        let id = ContextId::new(&*context.data().id);
        Self { context, id }
    }
}

#[cfg(feature = "plugins")]
#[async_trait]
impl ContextHandle for ContextLink {
    fn id(&self) -> &ContextId {
        &self.id
    }

    async fn new_page<'a>(&'a self, url: Option<&str>) -> PluginResult<Box<dyn PageHandle + 'a>> {
        let tab = open_context_page(&self.context, url)
            .await
            .map_err(|error| refused(&error))?;
        Ok(Box::new(PluginTab::new(tab)))
    }

    async fn dispose(&self) -> PluginResult<()> {
        dispose_context(&self.context)
            .await
            .map_err(|error| refused(&error))
    }
}

/// Internal plugin-facing tab wrapper over [`TabCore`].
#[cfg(feature = "plugins")]
#[derive(Debug)]
pub(super) struct PluginTab {
    tab: TabCore,
}

#[cfg(feature = "plugins")]
impl PluginTab {
    pub(super) fn new(tab: TabCore) -> Self {
        Self { tab }
    }

    fn tab_link(&self) -> super::plugin_hooks::TabLink<'_> {
        let inner = self.tab.data().browser.inner();
        super::plugin_hooks::TabLink::new(
            &inner.client,
            &self.tab.data().session,
            &inner.plugin_blocked,
        )
    }
}

#[cfg(feature = "plugins")]
#[async_trait]
impl PageHandle for PluginTab {
    fn engine(&self) -> Engine {
        Engine::Cdp
    }

    async fn send(&self, method: &str, params: Value) -> PluginResult<Value> {
        self.tab_link().send(method, params).await
    }

    async fn add_init_script(&self, source: &str) -> PluginResult<()> {
        self.tab_link().add_init_script(source).await
    }

    async fn evaluate(&self, expression: &str) -> PluginResult<Value> {
        PageHandle::evaluate(&self.tab_link(), expression).await
    }

    fn id(&self) -> PageId {
        PageId::new(&*self.tab.data().id)
    }

    fn context(&self) -> Option<ContextId> {
        self.tab
            .data()
            .browser
            .tab_context(&self.tab.data().id)
            .map(ContextId::new)
    }

    async fn url(&self) -> PluginResult<String> {
        self.tab.url().await.map_err(|error| refused(&error))
    }

    async fn navigate(&self, url: &str) -> PluginResult<()> {
        goto_tab(&self.tab, url)
            .await
            .map_err(|error| refused(&error))
    }

    async fn block_urls(&self, patterns: &[String]) -> PluginResult<()> {
        self.tab_link().block_urls(patterns).await
    }

    async fn close(&self) -> PluginResult<()> {
        self.tab.close().await.map_err(|error| refused(&error))
    }
}
