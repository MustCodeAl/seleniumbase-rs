//! Reusable, serializable browser policy shared across engines and restarts.
//!
//! [`BrowserPolicy`] captures browser-wide rules (`intercept_rules`,
//! `fallback_intercept_rules`, `intercept_new_tabs`), document init scripts
//! (including per-site and per-origin scripts), `color_scheme`, `shield_webrtc`,
//! and `ad_block` as plain JSON-serializable data so you can save a policy,
//! restart or switch engines (Pure CDP Chrome/Chromium/Edge, driverless Firefox
//! `BiDi`, or WebDriver `BiDi` `BaseCase`), and re-apply it.
//!
//! Runtime live handles, open tabs, and paused in-flight requests are not part
//! of a policy snapshot; pair `BrowserPolicy` with `user_data_dir` or
//! [`SessionStore`](super::SessionStore) to restore cookies/storage too.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::intercept::Rule;
use super::intercept_types::{wrap_origin_init_script, wrap_site_init_script};
use super::types::ColorScheme;
use crate::error::SeleniumBaseError;

const fn default_true() -> bool {
    true
}

/// Serializable, reusable browser policy across tabs, popups, sites, restarts,
/// and supported engines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct BrowserPolicy {
    /// Browser-wide request interception rules applied ahead of fallback rules.
    pub intercept_rules: Vec<Rule>,
    /// Fallback browser-wide request interception rules (e.g. stealth Client Hints stripping).
    pub fallback_intercept_rules: Vec<Rule>,
    /// Whether browser-wide interception rules automatically apply to newly
    /// opened / `target="_blank"` popup tabs before navigation resumes.
    #[serde(default = "default_true")]
    pub intercept_new_tabs: bool,
    /// Document init scripts evaluated before page scripts on every prepared tab/popup.
    pub init_scripts: Vec<String>,
    /// Optional `prefers-color-scheme` emulation applied across prepared tabs/popups.
    pub color_scheme: Option<ColorScheme>,
    /// Whether WebRTC relay-only shielding is enabled across prepared tabs/popups.
    pub shield_webrtc: bool,
    /// Whether built-in ad/tracker host blocking is enabled (CDP engine).
    pub ad_block: bool,
}

impl Default for BrowserPolicy {
    fn default() -> Self {
        Self {
            intercept_rules: Vec::new(),
            fallback_intercept_rules: Vec::new(),
            intercept_new_tabs: true,
            init_scripts: Vec::new(),
            color_scheme: None,
            shield_webrtc: false,
            ad_block: false,
        }
    }
}

impl BrowserPolicy {
    /// Creates an empty policy with `intercept_new_tabs` enabled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a browser-wide request interception rule.
    #[must_use]
    pub fn intercept_rule(mut self, rule: Rule) -> Self {
        self.intercept_rules.push(rule);
        self
    }

    /// Appends a fallback browser-wide request interception rule.
    #[must_use]
    pub fn fallback_intercept_rule(mut self, rule: Rule) -> Self {
        self.fallback_intercept_rules.push(rule);
        self
    }

    /// Controls whether newly opened / `target="_blank"` popup tabs inherit
    /// browser-wide interception rules before navigation resumes.
    #[must_use]
    pub const fn intercept_new_tabs(mut self, enabled: bool) -> Self {
        self.intercept_new_tabs = enabled;
        self
    }

    /// Appends a browser-wide document init script.
    #[must_use]
    pub fn init_script(mut self, script: impl Into<String>) -> Self {
        self.init_scripts.push(script.into());
        self
    }

    /// Appends a document init script guarded to `host` and its subdomains.
    #[must_use]
    pub fn init_script_for_site(
        mut self,
        host: impl Into<String>,
        script: impl Into<String>,
    ) -> Self {
        self.init_scripts
            .push(wrap_site_init_script(&host.into(), &script.into()));
        self
    }

    /// Appends a document init script guarded to `origin` (scheme, host, port).
    #[must_use]
    pub fn init_script_for_origin(
        mut self,
        origin: impl Into<String>,
        script: impl Into<String>,
    ) -> Self {
        self.init_scripts
            .push(wrap_origin_init_script(&origin.into(), &script.into()));
        self
    }

    /// Sets `prefers-color-scheme` emulation across prepared tabs and popups.
    #[must_use]
    pub const fn color_scheme(mut self, scheme: ColorScheme) -> Self {
        self.color_scheme = Some(scheme);
        self
    }

    /// Enables or disables WebRTC relay-only shielding across prepared tabs and popups.
    #[must_use]
    pub const fn shield_webrtc(mut self, enabled: bool) -> Self {
        self.shield_webrtc = enabled;
        self
    }

    /// Enables or disables built-in ad blocking (Pure CDP engine).
    #[must_use]
    pub const fn ad_block(mut self, enabled: bool) -> Self {
        self.ad_block = enabled;
        self
    }

    /// Serializes this policy as pretty JSON.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Json`](crate::ErrorKind::Json) if serialization fails.
    pub fn to_json(&self) -> Result<String, SeleniumBaseError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Parses a policy from JSON produced by [`to_json`](Self::to_json).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Json`](crate::ErrorKind::Json) if `json` is invalid.
    pub fn from_json(json: &str) -> Result<Self, SeleniumBaseError> {
        Ok(serde_json::from_str(json)?)
    }

    /// Writes this policy to `path` as JSON.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Json`](crate::ErrorKind::Json) or
    /// [`ErrorKind::Io`](crate::ErrorKind::Io) on failure.
    pub async fn save(&self, path: impl AsRef<Path>) -> Result<(), SeleniumBaseError> {
        let json = self.to_json()?;
        tokio::fs::write(path.as_ref(), json).await?;
        Ok(())
    }

    /// Reads and parses a policy JSON file from `path`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::Io`](crate::ErrorKind::Io) or
    /// [`ErrorKind::Json`](crate::ErrorKind::Json) on failure.
    pub async fn load(path: impl AsRef<Path>) -> Result<Self, SeleniumBaseError> {
        let raw = tokio::fs::read_to_string(path.as_ref()).await?;
        Self::from_json(&raw)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::sb_cdp::{Browser, LaunchOptions};

    #[test]
    fn browser_policy_round_trips_json_and_configures_launch_options() {
        let policy = BrowserPolicy::new()
            .intercept_rule(Rule::modify().site("example.com").set_header("X-Site", "1"))
            .intercept_rule(Rule::block().origin("https://tracker.test"))
            .fallback_intercept_rule(Rule::modify().remove_header_prefix("sec-ch-"))
            .intercept_new_tabs(false)
            .init_script("window.__all = true;")
            .init_script_for_site("example.com", "window.__site = true;")
            .init_script_for_origin("https://example.com", "window.__origin = true;")
            .color_scheme(ColorScheme::Dark)
            .shield_webrtc(true)
            .ad_block(true);

        let encoded = policy.to_json().expect("convert to JSON");
        let decoded = BrowserPolicy::from_json(&encoded).expect("parse from JSON");
        assert_eq!(decoded, policy);

        let options = LaunchOptions::builder()
            .policy(&decoded)
            .build()
            .expect("build instance");
        assert_eq!(options.intercept_rules().len(), 2);
        assert_eq!(options.fallback_intercept_rules().len(), 1);
        assert!(!options.intercept_new_tabs());
        assert_eq!(options.init_scripts().len(), 3);
        assert_eq!(options.color_scheme(), Some(ColorScheme::Dark));
    }

    #[tokio::test]
    async fn browser_export_and_apply_policy_round_trips_runtime_state() {
        let (browser, mock) = Browser::new_mocked();
        mock.reply(
            "Target.getTargets",
            json!({
                "targetInfos": [{ "targetId": "T1", "type": "page", "url": "about:blank", "title": "" }]
            }),
        );
        mock.reply("Target.attachToTarget", json!({ "sessionId": "S1" }));
        mock.reply(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "identifier": "id-1" }),
        );
        mock.reply("Runtime.evaluate", Value::Object(serde_json::Map::new()));
        let page = browser
            .default_page()
            .await
            .expect("default page should succeed");
        assert_eq!(page.id(), "T1");

        let policy = BrowserPolicy::new()
            .intercept_rule(Rule::modify().remove_header_prefix("sec-ch-"))
            .fallback_intercept_rule(Rule::modify().remove_header("dpr"))
            .init_script_for_site("example.com", "window.__p = 1;")
            .color_scheme(ColorScheme::Dark)
            .shield_webrtc(true);

        let handle = browser
            .apply_policy(&policy)
            .await
            .expect("apply policy should succeed");
        assert!(handle.is_some());
        let exported = browser.export_policy();
        assert_eq!(exported.intercept_rules.len(), 1);
        assert_eq!(exported.fallback_intercept_rules.len(), 1);
        assert_eq!(exported.init_scripts.len(), 1);
        assert_eq!(exported.color_scheme, Some(ColorScheme::Dark));
        assert!(exported.shield_webrtc);
        assert!(exported.intercept_new_tabs);
        assert_ne!(mock.calls_to("Emulation.setEmulatedMedia").len(), 0);
        assert_ne!(mock.calls_to("Fetch.enable").len(), 0);
    }

    #[test]
    fn color_scheme_preload_script_handles_all_variants() {
        let dark = ColorScheme::Dark
            .preload_script()
            .expect("dark emits preload script");
        assert!(dark.contains("const want = 'dark';"));
        assert!(dark.contains(r"prefers-color-scheme\s*:\s*(light|dark)"));

        let light = ColorScheme::Light
            .preload_script()
            .expect("light emits preload script");
        assert!(light.contains("const want = 'light';"));

        assert_eq!(ColorScheme::NoPreference.preload_script(), None);
    }
}
