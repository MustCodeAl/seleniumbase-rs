//! Browser-wide interception, init scripts, emulation, and policy controls on [`BrowserCore`].

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex as StdMutex};

use serde_json::json;

use super::{
    BrowserCore, DEFAULT_TIMEOUT, InterceptScope, InterceptState, RELAY_ONLY_SHIM, TabCore,
    TabIntercept, locked,
};
use crate::error::SeleniumBaseError;
use crate::sb_cdp::intercept_types::{Rule, Seen};
use crate::sb_cdp::policy::BrowserPolicy;
use crate::sb_cdp::types::ColorScheme;

type InterceptInstall = (Arc<StdMutex<Vec<Seen>>>, u64);

impl BrowserCore {
    /// Shared browser-wide interception state.
    pub(in crate::sb_cdp) fn intercept_state(&self) -> &Arc<InterceptState> {
        &self.inner.intercept
    }

    /// Whether `id` should inherit browser-wide interception rules.
    pub(in crate::sb_cdp) fn includes_browser_intercept(&self, id: &str) -> bool {
        !locked(&self.inner.opted_out_intercept).contains(id)
    }

    /// Marks popup `id` as opted out of browser-wide interception.
    pub(in crate::sb_cdp) fn opt_out_intercept(&self, id: &str) {
        locked(&self.inner.opted_out_intercept).insert(id.to_owned());
    }

    /// Whether newly attached/opened tabs need `TabIntercept` started right away.
    pub(in crate::sb_cdp) fn wants_tab_intercept(&self, include_browser: bool) -> bool {
        include_browser && self.inner.intercept.has_any_browser_wide()
    }

    /// Whether `start_core` should enable `Target.setAutoAttach` at launch.
    pub(in crate::sb_cdp) fn wants_browser_auto_attach(&self) -> bool {
        let wanted = !self.inner.options.worker_init_scripts.is_empty()
            || self.inner.options.worker_overrides.is_some()
            || self.inner.intercept.has_rules_for_new_tab()
            || self.inner.options.has_base_session_overrides()
            || !locked(&self.inner.user_init_scripts).is_empty()
            || self.inner.shield_webrtc_runtime.load(Ordering::Relaxed)
            || locked(&self.inner.color_scheme).is_some();
        wanted || self.plugins_want_auto_attach()
    }

    #[cfg(feature = "plugins")]
    fn plugins_want_auto_attach(&self) -> bool {
        !self.inner.options.plugins.is_empty()
    }

    #[cfg(not(feature = "plugins"))]
    #[expect(clippy::unused_self, reason = "keeps the call site free of cfg")]
    const fn plugins_want_auto_attach(&self) -> bool {
        false
    }

    /// Registers a browser-wide document init script, installing it on all open
    /// tabs and replaying it on every future tab/popup before page scripts run.
    pub(crate) async fn add_init_script(&self, source: &str) -> Result<u64, SeleniumBaseError> {
        let id = self
            .inner
            .next_init_script_id
            .fetch_add(1, Ordering::AcqRel);
        locked(&self.inner.user_init_scripts).push((id, source.to_owned()));
        if !self.inner.attached.load(Ordering::Relaxed) && self.inner.options.cdp_url.is_none() {
            self.ensure_target_auto_attach().await?;
        }
        let sessions: Vec<Arc<str>> = locked(&self.inner.sessions).values().cloned().collect();
        for session in sessions {
            let reply = self
                .inner
                .client
                .send(
                    "Page.addScriptToEvaluateOnNewDocument",
                    json!({ "source": source }),
                    Some(&session),
                )
                .await?;
            if let Some(identifier) = reply["identifier"].as_str().filter(|id| !id.is_empty()) {
                locked(&self.inner.init_script_handles)
                    .entry(id)
                    .or_default()
                    .push((session.to_string(), identifier.to_owned()));
            }
        }
        Ok(id)
    }

    /// Removes a browser-wide document init script from future tabs and all open tabs.
    pub(crate) async fn remove_init_script(&self, id: u64) -> Result<(), SeleniumBaseError> {
        locked(&self.inner.user_init_scripts).retain(|(entry_id, _)| *entry_id != id);
        let handles = locked(&self.inner.init_script_handles)
            .remove(&id)
            .unwrap_or_default();
        for (session, identifier) in handles {
            if let Err(error) = self
                .inner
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
    pub(crate) async fn set_color_scheme(
        &self,
        scheme: ColorScheme,
    ) -> Result<(), SeleniumBaseError> {
        *locked(&self.inner.color_scheme) = Some(scheme);
        if !self.inner.attached.load(Ordering::Relaxed) && self.inner.options.cdp_url.is_none() {
            self.ensure_target_auto_attach().await?;
        }
        let params = json!({
            "features": [{ "name": "prefers-color-scheme", "value": scheme.media_value() }]
        });
        let sessions: Vec<Arc<str>> = locked(&self.inner.sessions).values().cloned().collect();
        for session in sessions {
            self.inner
                .client
                .send("Emulation.setEmulatedMedia", params.clone(), Some(&session))
                .await?;
        }
        Ok(())
    }

    /// Turns on WebRTC relay-only shielding across all open tabs and future tabs/popups.
    pub(crate) async fn shield_webrtc(&self) -> Result<(), SeleniumBaseError> {
        self.inner
            .shield_webrtc_runtime
            .store(true, Ordering::Relaxed);
        if !self.inner.attached.load(Ordering::Relaxed) && self.inner.options.cdp_url.is_none() {
            self.ensure_target_auto_attach().await?;
        }
        let sessions: Vec<Arc<str>> = locked(&self.inner.sessions).values().cloned().collect();
        for session in sessions {
            self.inner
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
    pub(crate) fn export_policy(&self) -> BrowserPolicy {
        let (intercept_rules, fallback_intercept_rules, intercept_new_tabs) =
            self.inner.intercept.snapshot();
        let init_scripts = locked(&self.inner.user_init_scripts)
            .iter()
            .map(|(_, source)| source.clone())
            .collect();
        BrowserPolicy {
            intercept_rules,
            fallback_intercept_rules,
            intercept_new_tabs,
            init_scripts,
            color_scheme: *locked(&self.inner.color_scheme),
            shield_webrtc: self.inner.options.shield_webrtc
                || self.inner.shield_webrtc_runtime.load(Ordering::Relaxed),
            ad_block: self.inner.options.ad_block,
        }
    }

    /// Applies a [`BrowserPolicy`] to the running browser, returning the
    /// installed runtime interception log and generation if `intercept_rules` is non-empty.
    pub(crate) async fn apply_policy(
        &self,
        policy: &BrowserPolicy,
    ) -> Result<Option<InterceptInstall>, SeleniumBaseError> {
        self.set_intercept_new_tabs(policy.intercept_new_tabs)
            .await?;
        self.inner
            .intercept
            .replace_fallback(policy.fallback_intercept_rules.clone());
        for script in &policy.init_scripts {
            self.add_init_script(script).await?;
        }
        if let Some(scheme) = policy.color_scheme {
            self.set_color_scheme(scheme).await?;
        }
        if policy.shield_webrtc {
            self.shield_webrtc().await?;
        }
        if !policy.intercept_rules.is_empty() {
            return Ok(Some(
                self.install_browser_intercept(policy.intercept_rules.clone())
                    .await?,
            ));
        }
        if !policy.fallback_intercept_rules.is_empty() {
            self.activate_browser_intercept_on_tabs().await?;
        }
        Ok(None)
    }

    /// Whether `intercept_new_tabs` is currently enabled on this browser.
    pub(crate) fn intercept_new_tabs(&self) -> bool {
        self.inner.intercept.new_tabs()
    }

    /// Enables or disables browser-wide interception on newly opened popup tabs.
    pub(crate) async fn set_intercept_new_tabs(
        &self,
        enabled: bool,
    ) -> Result<(), SeleniumBaseError> {
        if self.inner.intercept.configure_new_tabs(enabled) {
            self.ensure_target_auto_attach().await?;
        }
        Ok(())
    }

    /// Installs runtime browser-wide request interception rules across current and future tabs.
    pub(crate) async fn install_browser_intercept(
        &self,
        rules: Vec<Rule>,
    ) -> Result<InterceptInstall, SeleniumBaseError> {
        let (log, generation) = self.inner.intercept.set_browser(rules);
        if self.inner.intercept.new_tabs()
            && !self.inner.attached.load(Ordering::Relaxed)
            && self.inner.options.cdp_url.is_none()
        {
            self.ensure_target_auto_attach().await?;
        }
        self.activate_browser_intercept_on_tabs().await?;
        Ok((log, generation))
    }

    async fn activate_browser_intercept_on_tabs(&self) -> Result<(), SeleniumBaseError> {
        let sessions: Vec<(String, Arc<str>)> = locked(&self.inner.sessions)
            .iter()
            .map(|(id, session)| (id.clone(), Arc::clone(session)))
            .collect();
        for (id, session) in sessions {
            if !self.includes_browser_intercept(&id) {
                continue;
            }
            #[cfg(feature = "plugins")]
            if let Some(router) = self.plugin_router(&session) {
                router.apply_box().await?;
                continue;
            }
            let tab = TabCore::new(self.clone(), id.into(), session, DEFAULT_TIMEOUT);
            self.ensure_tab_intercept(&tab, InterceptScope::WithBrowserRules)
                .await?;
        }
        Ok(())
    }

    /// Clears a runtime browser-wide interception matching `generation` and tears down idle hubs.
    pub(crate) async fn clear_browser_intercept(
        &self,
        generation: u64,
    ) -> Result<(), SeleniumBaseError> {
        if !self.inner.intercept.clear_browser(generation) {
            return Ok(());
        }
        let sessions: Vec<(String, Arc<str>)> = locked(&self.inner.sessions)
            .iter()
            .map(|(id, session)| (id.clone(), Arc::clone(session)))
            .collect();
        let still_browser_wide = self.inner.intercept.has_any_browser_wide();
        for (id, session) in sessions {
            #[cfg(feature = "plugins")]
            if let Some(router) = self.plugin_router(&session) {
                router.apply_box().await?;
                continue;
            }
            let stale = {
                let mut intercepts = locked(&self.inner.tab_intercepts);
                match intercepts.get(&*session) {
                    Some(hub)
                        if !hub.has_tab_rules()
                            && (!hub.include_browser() || !still_browser_wide) =>
                    {
                        intercepts.remove(&*session)
                    }
                    _ => None,
                }
            };
            if let Some(hub) = stale {
                hub.shutdown();
                let tab = TabCore::new(self.clone(), id.into(), session, DEFAULT_TIMEOUT);
                tab.end_interception().await?;
            }
        }
        Ok(())
    }

    /// Returns the existing `TabIntercept` for `tab`'s session or starts one.
    pub(in crate::sb_cdp) async fn ensure_tab_intercept(
        &self,
        tab: &TabCore,
        scope: InterceptScope,
    ) -> Result<Arc<TabIntercept>, SeleniumBaseError> {
        if let Some(existing) = locked(&self.inner.tab_intercepts)
            .get(&*tab.data().session)
            .cloned()
        {
            return Ok(existing);
        }
        let hub = TabIntercept::start(tab.clone(), scope).await?;
        locked(&self.inner.tab_intercepts).insert(tab.data().session.to_string(), Arc::clone(&hub));
        Ok(hub)
    }

    /// Detaches per-tab rules of `generation`, shutting down the hub if nothing else needs it.
    pub(in crate::sb_cdp) async fn detach_tab_intercept(
        &self,
        tab: &TabCore,
        hub: &Arc<TabIntercept>,
        generation: u64,
    ) -> Result<(), SeleniumBaseError> {
        if !hub.detach_tab(generation) {
            return Ok(());
        }
        if hub.include_browser() && self.inner.intercept.has_any_browser_wide() {
            return Ok(());
        }
        let removed = {
            let mut intercepts = locked(&self.inner.tab_intercepts);
            if intercepts
                .get(&*tab.data().session)
                .is_some_and(|current| Arc::ptr_eq(current, hub))
            {
                intercepts.remove(&*tab.data().session)
            } else {
                None
            }
        };
        if let Some(hub) = removed {
            hub.shutdown();
            tab.end_interception().await?;
        }
        Ok(())
    }

    /// Claims preparation ownership for `target`, waiting if another task is preparing it.
    pub(in crate::sb_cdp) async fn claim_page_prepare(&self, target: &str) -> Option<Arc<str>> {
        loop {
            let notified = self.inner.page_prepare_notify.notified();
            {
                if let Some(session) = locked(&self.inner.sessions).get(target).cloned() {
                    return Some(session);
                }
                let mut preparing = locked(&self.inner.preparing_pages);
                if preparing.insert(target.to_owned()) {
                    return None;
                }
            }
            notified.await;
        }
    }

    /// Releases preparation ownership for `target` and wakes any waiting callers.
    pub(in crate::sb_cdp) fn finish_page_prepare(&self, target: &str) {
        locked(&self.inner.preparing_pages).remove(target);
        self.inner.page_prepare_notify.notify_waiters();
    }
}
