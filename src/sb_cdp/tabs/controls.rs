//! Browser-wide interception, init scripts, emulation, and policy controls.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex as StdMutex};

use serde_json::json;

use super::core::{BrowserCore, TabCore};
use super::intercept::ensure_tab_intercept;
use super::intercept_types::{InterceptScope, Rule, Seen};
use super::policy::BrowserPolicy;
use super::sync::locked;
use super::tab_ops::ensure_target_auto_attach;
use super::types::{ColorScheme, DEFAULT_TIMEOUT, RELAY_ONLY_SHIM};
use crate::error::SeleniumBaseError;

pub(in crate::sb_cdp) type InterceptInstall = (Arc<StdMutex<Vec<Seen>>>, u64);

/// Registers a browser-wide document init script, installing it on all open
/// tabs and replaying it on every future tab/popup before page scripts run.
pub(in crate::sb_cdp) async fn add_init_script(
    browser: &BrowserCore,
    source: &str,
) -> Result<u64, SeleniumBaseError> {
    let inner = browser.inner();
    let id = inner.next_init_script_id.fetch_add(1, Ordering::AcqRel);
    locked(&inner.user_init_scripts).push((id, source.to_owned()));
    if !inner.attached.load(Ordering::Relaxed) && inner.options.cdp_url.is_none() {
        ensure_target_auto_attach(browser).await?;
    }
    let sessions: Vec<Arc<str>> = locked(&inner.sessions).values().cloned().collect();
    for session in sessions {
        let reply = inner
            .client
            .send(
                "Page.addScriptToEvaluateOnNewDocument",
                json!({ "source": source }),
                Some(&session),
            )
            .await?;
        if let Some(identifier) = reply["identifier"].as_str().filter(|id| !id.is_empty()) {
            locked(&inner.init_script_handles)
                .entry(id)
                .or_default()
                .push((session.to_string(), identifier.to_owned()));
        }
    }
    Ok(id)
}

/// Removes a browser-wide document init script from future tabs and all open tabs.
pub(in crate::sb_cdp) async fn remove_init_script(
    browser: &BrowserCore,
    id: u64,
) -> Result<(), SeleniumBaseError> {
    let inner = browser.inner();
    locked(&inner.user_init_scripts).retain(|(entry_id, _)| *entry_id != id);
    let handles = locked(&inner.init_script_handles)
        .remove(&id)
        .unwrap_or_default();
    for (session, identifier) in handles {
        if let Err(error) = inner
            .client
            .send(
                "Page.removeScriptToEvaluateOnNewDocument",
                json!({ "identifier": identifier }),
                Some(&session),
            )
            .await
        {
            tracing::debug!(session, %error, "could not remove browser init script from tab");
        }
    }
    Ok(())
}

/// Applies `prefers-color-scheme` across all open tabs and future tabs/popups.
pub(in crate::sb_cdp) async fn set_color_scheme(
    browser: &BrowserCore,
    scheme: ColorScheme,
) -> Result<(), SeleniumBaseError> {
    let inner = browser.inner();
    *locked(&inner.color_scheme) = Some(scheme);
    if !inner.attached.load(Ordering::Relaxed) && inner.options.cdp_url.is_none() {
        ensure_target_auto_attach(browser).await?;
    }
    let params = json!({
        "features": [{ "name": "prefers-color-scheme", "value": scheme.media_value() }]
    });
    let sessions: Vec<Arc<str>> = locked(&inner.sessions).values().cloned().collect();
    for session in sessions {
        inner
            .client
            .send("Emulation.setEmulatedMedia", params.clone(), Some(&session))
            .await?;
    }
    Ok(())
}

/// Turns on WebRTC relay-only shielding across all open tabs and future tabs/popups.
pub(in crate::sb_cdp) async fn shield_webrtc(
    browser: &BrowserCore,
) -> Result<(), SeleniumBaseError> {
    let inner = browser.inner();
    inner.shield_webrtc_runtime.store(true, Ordering::Relaxed);
    if !inner.attached.load(Ordering::Relaxed) && inner.options.cdp_url.is_none() {
        ensure_target_auto_attach(browser).await?;
    }
    let sessions: Vec<Arc<str>> = locked(&inner.sessions).values().cloned().collect();
    for session in sessions {
        inner
            .client
            .send_ordered(
                vec![
                    (
                        "Page.addScriptToEvaluateOnNewDocument",
                        json!({ "source": RELAY_ONLY_SHIM }),
                    ),
                    ("Runtime.evaluate", json!({ "expression": RELAY_ONLY_SHIM })),
                ],
                Some(&session),
            )
            .await?;
    }
    Ok(())
}

/// Exports the current browser-wide policy (launch + active runtime rules,
/// init scripts, `color_scheme`, `shield_webrtc`, `ad_block`, `intercept_new_tabs`).
pub(in crate::sb_cdp) fn export_policy(browser: &BrowserCore) -> BrowserPolicy {
    let inner = browser.inner();
    let (intercept_rules, fallback_intercept_rules, intercept_new_tabs) =
        inner.intercept.snapshot();
    let init_scripts = locked(&inner.user_init_scripts)
        .iter()
        .map(|(_, source)| source.clone())
        .collect();
    BrowserPolicy {
        intercept_rules,
        fallback_intercept_rules,
        intercept_new_tabs,
        init_scripts,
        color_scheme: *locked(&inner.color_scheme),
        shield_webrtc: inner.options.shield_webrtc
            || inner.shield_webrtc_runtime.load(Ordering::Relaxed),
        ad_block: inner.options.ad_block,
    }
}

/// Applies a [`BrowserPolicy`] to the running browser, returning the
/// installed runtime interception log and generation if `intercept_rules` is non-empty.
pub(in crate::sb_cdp) async fn apply_policy(
    browser: &BrowserCore,
    policy: &BrowserPolicy,
) -> Result<Option<InterceptInstall>, SeleniumBaseError> {
    set_intercept_new_tabs(browser, policy.intercept_new_tabs).await?;
    browser
        .inner()
        .intercept
        .replace_fallback(policy.fallback_intercept_rules.clone());
    for script in &policy.init_scripts {
        add_init_script(browser, script).await?;
    }
    if let Some(scheme) = policy.color_scheme {
        set_color_scheme(browser, scheme).await?;
    }
    if policy.shield_webrtc {
        shield_webrtc(browser).await?;
    }
    if !policy.intercept_rules.is_empty() {
        return Ok(Some(
            install_browser_intercept(browser, policy.intercept_rules.clone()).await?,
        ));
    }
    if !policy.fallback_intercept_rules.is_empty() {
        activate_browser_intercept_on_tabs(browser).await?;
    }
    Ok(None)
}

/// Whether `intercept_new_tabs` is currently enabled on this browser.
pub(in crate::sb_cdp) fn intercept_new_tabs(browser: &BrowserCore) -> bool {
    browser.inner().intercept.new_tabs()
}

/// Enables or disables browser-wide interception on newly opened popup tabs.
pub(in crate::sb_cdp) async fn set_intercept_new_tabs(
    browser: &BrowserCore,
    enabled: bool,
) -> Result<(), SeleniumBaseError> {
    if browser.inner().intercept.configure_new_tabs(enabled) {
        ensure_target_auto_attach(browser).await?;
    }
    Ok(())
}

/// Installs runtime browser-wide request interception rules across current and future tabs.
pub(in crate::sb_cdp) async fn install_browser_intercept(
    browser: &BrowserCore,
    rules: Vec<Rule>,
) -> Result<InterceptInstall, SeleniumBaseError> {
    let inner = browser.inner();
    let (log, generation) = inner.intercept.set_browser(rules);
    if inner.intercept.new_tabs()
        && !inner.attached.load(Ordering::Relaxed)
        && inner.options.cdp_url.is_none()
    {
        ensure_target_auto_attach(browser).await?;
    }
    activate_browser_intercept_on_tabs(browser).await?;
    Ok((log, generation))
}

async fn activate_browser_intercept_on_tabs(
    browser: &BrowserCore,
) -> Result<(), SeleniumBaseError> {
    let sessions: Vec<(String, Arc<str>)> = locked(&browser.inner().sessions)
        .iter()
        .map(|(id, session)| (id.clone(), Arc::clone(session)))
        .collect();
    for (id, session) in sessions {
        if !browser.includes_browser_intercept(&id) {
            continue;
        }
        #[cfg(feature = "plugins")]
        if let Some(router) = browser.plugin_router(&session) {
            router.apply_box().await?;
            continue;
        }
        let tab = TabCore::new(browser.clone(), id.into(), session, DEFAULT_TIMEOUT);
        ensure_tab_intercept(browser, &tab, InterceptScope::WithBrowserRules).await?;
    }
    Ok(())
}
