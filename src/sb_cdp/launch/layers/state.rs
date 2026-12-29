//! Layer data structures, merging, proxy validation, and pre-assembly view checks.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Map, Value};

use super::super::types::{BrowserSource, ProfileMode, Proxy, Redacted, WorkerOverrides};
use crate::base::kind::Browser;
use crate::base::options::{
    DeviceMetrics, ExtensionArchive, LaunchSwitch, ProxyAddress, ProxyBypassList, ProxyPreset,
    VirtualDisplay, WebRtcPolicy,
};
use crate::error::SeleniumBaseError;
use crate::sb_cdp::Rule;
use crate::sb_cdp::types::ColorScheme;

/// How a proxy string is validated before creating a [`Proxy`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::sb_cdp::launch) enum ProxyValidation {
    /// Validate with [`ProxyAddress`] (the check Python SeleniumBase performs).
    Checked,
    /// Accept the Pure CDP proxy specification directly via [`Proxy::parse`].
    Unchecked,
}

/// Reads a proxy string: the pure CDP engine's own lenient reading, or, for a
/// proxy that came from a `BrowserConfig`, the check Python makes.
pub(in crate::sb_cdp::launch) fn parse_proxy(
    text: &str,
    validation: ProxyValidation,
) -> Result<Proxy, SeleniumBaseError> {
    match validation {
        ProxyValidation::Checked => Ok(Proxy::from(text.parse::<ProxyAddress>()?)),
        ProxyValidation::Unchecked => Proxy::parse(text),
    }
}

/// A proxy as the caller wrote it, and whether it is read as Python reads one (when it came from
/// a `BrowserConfig`) or as the pure CDP engine does.
#[derive(Debug, Clone)]
pub(in crate::sb_cdp::launch) struct ProxySpec {
    pub(in crate::sb_cdp::launch) text: Redacted,
    pub(in crate::sb_cdp::launch) checked: bool,
}

/// The settings of one layer. Each is unset until something sets it, so that layers can be
/// merged (`Layer::over`).
#[derive(Debug, Clone, Default)]
pub(in crate::sb_cdp::launch) struct Layer {
    pub(in crate::sb_cdp::launch) url: Option<String>,
    pub(in crate::sb_cdp::launch) cdp_url: Option<Redacted>,
    pub(in crate::sb_cdp::launch) cdp_target: Option<String>,
    pub(in crate::sb_cdp::launch) headless: Option<bool>,
    pub(in crate::sb_cdp::launch) browser: Option<Browser>,
    pub(in crate::sb_cdp::launch) use_chromium: Option<bool>,
    pub(in crate::sb_cdp::launch) executable_path: Option<PathBuf>,
    pub(in crate::sb_cdp::launch) ad_block: Option<bool>,
    pub(in crate::sb_cdp::launch) proxy: Option<ProxySpec>,
    pub(in crate::sb_cdp::launch) user_data_dir: Option<PathBuf>,
    pub(in crate::sb_cdp::launch) user_agent: Option<String>,
    pub(in crate::sb_cdp::launch) lang: Option<String>,
    pub(in crate::sb_cdp::launch) timezone: Option<String>,
    pub(in crate::sb_cdp::launch) geolocation: Option<(f64, f64, Option<f64>)>,
    pub(in crate::sb_cdp::launch) platform: Option<String>,
    pub(in crate::sb_cdp::launch) window_size: Option<(u32, u32)>,
    pub(in crate::sb_cdp::launch) window_position: Option<(i32, i32)>,
    pub(in crate::sb_cdp::launch) webrtc: Option<WebRtcPolicy>,
    pub(in crate::sb_cdp::launch) shield_webrtc: Option<bool>,
    pub(in crate::sb_cdp::launch) mobile: Option<bool>,
    pub(in crate::sb_cdp::launch) device_metrics: Option<DeviceMetrics>,
    pub(in crate::sb_cdp::launch) proxy_bypass_list: Option<ProxyBypassList>,
    pub(in crate::sb_cdp::launch) proxy_pac_url: Option<Redacted>,
    pub(in crate::sb_cdp::launch) proxy_preset: Option<ProxyPreset>,
    pub(in crate::sb_cdp::launch) ca_cert: Option<PathBuf>,
    pub(in crate::sb_cdp::launch) trusted_ca_spkis: Vec<String>,
    pub(in crate::sb_cdp::launch) accept_insecure_certs: Option<bool>,
    pub(in crate::sb_cdp::launch) virtual_display: Option<VirtualDisplay>,
    pub(in crate::sb_cdp::launch) startup_timeout: Option<Duration>,
    pub(in crate::sb_cdp::launch) debugging_port: Option<u16>,
    #[cfg(feature = "plugins")]
    pub(in crate::sb_cdp::launch) plugins: Option<seleniumbase_rs_plugin::PluginSet>,
    pub(in crate::sb_cdp::launch) extra_args: Vec<String>,
    pub(in crate::sb_cdp::launch) extensions: Vec<PathBuf>,
    pub(in crate::sb_cdp::launch) extension_archives: Vec<ExtensionArchive>,
    pub(in crate::sb_cdp::launch) prefs: Map<String, Value>,
    /// The switches this layer turns on or off, which a lower layer cannot undo.
    pub(in crate::sb_cdp::launch) switches: BTreeMap<LaunchSwitch, bool>,
    pub(in crate::sb_cdp::launch) disable_features: Vec<String>,
    pub(in crate::sb_cdp::launch) enable_features: Vec<String>,
    pub(in crate::sb_cdp::launch) host_resolver_rules: Vec<String>,
    pub(in crate::sb_cdp::launch) worker_init_scripts: Vec<String>,
    pub(in crate::sb_cdp::launch) worker_overrides: Option<WorkerOverrides>,
    pub(in crate::sb_cdp::launch) intercept_rules: Vec<Rule>,
    pub(in crate::sb_cdp::launch) fallback_intercept_rules: Vec<Rule>,
    pub(in crate::sb_cdp::launch) intercept_new_tabs: Option<bool>,
    pub(in crate::sb_cdp::launch) init_scripts: Vec<String>,
    pub(in crate::sb_cdp::launch) color_scheme: Option<ColorScheme>,
    /// Plugins named rather than built, added to the set by `resolve`.
    #[cfg(feature = "plugins")]
    pub(in crate::sb_cdp::launch) selection: crate::base::plugins::PluginSelection,
}

/// `lower`, then `upper`, as one list.
fn joined<T>(mut lower: Vec<T>, upper: Vec<T>) -> Vec<T> {
    lower.extend(upper);
    lower
}

impl Layer {
    /// This layer over `lower`: each setting is this layer's when it has one, else `lower`'s.
    /// The lists of both are kept, `lower`'s first.
    pub(super) fn over(self, lower: Self) -> Self {
        let mut prefs = lower.prefs;
        prefs.extend(self.prefs);
        let mut switches = lower.switches;
        switches.extend(self.switches);
        #[cfg(feature = "plugins")]
        let mut selection = lower.selection;
        #[cfg(feature = "plugins")]
        selection.extend(&self.selection);
        Self {
            url: self.url.or(lower.url),
            cdp_url: self.cdp_url.or(lower.cdp_url),
            cdp_target: self.cdp_target.or(lower.cdp_target),
            headless: self.headless.or(lower.headless),
            browser: self.browser.or(lower.browser),
            use_chromium: self.use_chromium.or(lower.use_chromium),
            executable_path: self.executable_path.or(lower.executable_path),
            ad_block: self.ad_block.or(lower.ad_block),
            proxy: self.proxy.or(lower.proxy),
            user_data_dir: self.user_data_dir.or(lower.user_data_dir),
            user_agent: self.user_agent.or(lower.user_agent),
            lang: self.lang.or(lower.lang),
            timezone: self.timezone.or(lower.timezone),
            geolocation: self.geolocation.or(lower.geolocation),
            platform: self.platform.or(lower.platform),
            window_size: self.window_size.or(lower.window_size),
            window_position: self.window_position.or(lower.window_position),
            webrtc: self.webrtc.or(lower.webrtc),
            shield_webrtc: self.shield_webrtc.or(lower.shield_webrtc),
            mobile: self.mobile.or(lower.mobile),
            device_metrics: self.device_metrics.or(lower.device_metrics),
            proxy_bypass_list: self.proxy_bypass_list.or(lower.proxy_bypass_list),
            proxy_pac_url: self.proxy_pac_url.or(lower.proxy_pac_url),
            proxy_preset: self.proxy_preset.or(lower.proxy_preset),
            ca_cert: self.ca_cert.or(lower.ca_cert),
            trusted_ca_spkis: joined(lower.trusted_ca_spkis, self.trusted_ca_spkis),
            accept_insecure_certs: self.accept_insecure_certs.or(lower.accept_insecure_certs),
            virtual_display: self.virtual_display.or(lower.virtual_display),
            startup_timeout: self.startup_timeout.or(lower.startup_timeout),
            debugging_port: self.debugging_port.or(lower.debugging_port),
            #[cfg(feature = "plugins")]
            plugins: self.plugins.or(lower.plugins),
            extra_args: joined(lower.extra_args, self.extra_args),
            extensions: joined(lower.extensions, self.extensions),
            extension_archives: joined(lower.extension_archives, self.extension_archives),
            prefs,
            switches,
            disable_features: joined(lower.disable_features, self.disable_features),
            enable_features: joined(lower.enable_features, self.enable_features),
            host_resolver_rules: joined(lower.host_resolver_rules, self.host_resolver_rules),
            worker_init_scripts: joined(lower.worker_init_scripts, self.worker_init_scripts),
            worker_overrides: self.worker_overrides.or(lower.worker_overrides),
            intercept_rules: joined(self.intercept_rules, lower.intercept_rules),
            fallback_intercept_rules: joined(
                self.fallback_intercept_rules,
                lower.fallback_intercept_rules,
            ),
            intercept_new_tabs: self.intercept_new_tabs.or(lower.intercept_new_tabs),
            init_scripts: joined(lower.init_scripts, self.init_scripts),
            color_scheme: self.color_scheme.or(lower.color_scheme),
            #[cfg(feature = "plugins")]
            selection,
        }
    }

    /// Turns `switch` on in this layer.
    pub(in crate::sb_cdp::launch) fn enable_switch(&mut self, switch: LaunchSwitch) {
        self.set_switch_state(switch, SwitchState::On);
    }

    pub(in crate::sb_cdp::launch) fn set_switch_state(
        &mut self,
        switch: LaunchSwitch,
        state: SwitchState,
    ) {
        match switch {
            LaunchSwitch::Incognito
            | LaunchSwitch::Guest
            | LaunchSwitch::NoSandbox
            | LaunchSwitch::NoTestType
            | LaunchSwitch::EnablePopupBlocking
            | LaunchSwitch::BlockImages
            | LaunchSwitch::DisableJavaScript
            | LaunchSwitch::DisableCookies
            | LaunchSwitch::DoNotTrack
            | LaunchSwitch::ExternalPdf
            | LaunchSwitch::DisableCsp
            | LaunchSwitch::DarkMode
            | LaunchSwitch::Devtools
            | LaunchSwitch::DisableWebSecurity
            | LaunchSwitch::Swiftshader
            | LaunchSwitch::Maximize
            | LaunchSwitch::DisableGpu
            | LaunchSwitch::EscEnd => {
                self.switches
                    .insert(switch, matches!(state, SwitchState::On));
            }
            LaunchSwitch::Enable3dApis => {}
            other => {
                tracing::debug!("{other:?} is not used by the pure CDP engine");
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::sb_cdp::launch) enum SwitchState {
    Off,
    On,
}

/// The browser one layer asks for: a binary, Chromium, or (when asked not to) Chrome. The two
/// settings go together, so a layer that names a browser replaces the one a lower layer names.
fn browser_of(layer: &Layer) -> Option<BrowserSource> {
    if let Some(path) = &layer.executable_path {
        return Some(BrowserSource::Path(path.clone()));
    }
    if let Some(kind) = layer.browser {
        return Some(BrowserSource::from_kind(kind));
    }
    match layer.use_chromium {
        Some(true) => Some(BrowserSource::Chromium),
        Some(false) => Some(BrowserSource::Chrome),
        None => None,
    }
}

/// The layers of a launch: what the builder was given, and what its `browser_config` read.
/// A fingerprint is one of the settings of either.
#[derive(Debug, Clone, Default)]
pub(in crate::sb_cdp::launch) struct Layers {
    pub(in crate::sb_cdp::launch) set: Layer,
    pub(in crate::sb_cdp::launch) config: Layer,
}

/// What the layers say once they are merged, and what follows from it.
pub(super) struct View {
    /// The builder's and the config's layers merged: what was asked for by name.
    pub(super) merged: Layer,
    /// The builder's and the config's layers merged: what was asked for by name.
    pub(super) asked: Layer,
    /// Whether the phone is asked for by name (`mobile`, a screen of the builder, a config's
    /// `mobile`), and not switched off.
    pub(super) mobile: bool,
    /// The screen of the phone, unless it is switched off.
    pub(super) metrics: Option<DeviceMetrics>,
    pub(super) source: BrowserSource,
}

impl View {
    pub(super) fn of(layers: &Layers) -> Self {
        let asked = layers.set.clone().over(layers.config.clone());
        let merged = asked.clone();
        // `mobile(false)` of the builder turns the phone off whatever else asks for one.
        let switched_off = asked.mobile == Some(false);
        let metrics = if switched_off {
            None
        } else {
            asked.device_metrics
        };
        let mobile =
            !switched_off && (asked.mobile == Some(true) || layers.set.device_metrics.is_some());
        let source = browser_of(&layers.set)
            .or_else(|| browser_of(&layers.config))
            .unwrap_or(BrowserSource::Chrome);
        Self {
            merged,
            asked,
            mobile,
            metrics,
            source,
        }
    }

    /// Whether the phone is on, with a screen of its own or the default one.
    fn phone(&self) -> bool {
        self.mobile || self.metrics.is_some()
    }

    /// Whether the switch is on in the merged layers.
    fn switch_on(&self, switch: LaunchSwitch) -> Option<bool> {
        self.merged.switches.get(&switch).copied()
    }

    /// Refuses what a browser that is only attached to cannot be given.
    ///
    /// The browser is the app's. A proxy would need a launch flag (and a login would turn on
    /// request interception in every tab with nothing to answer it, hanging the app's own
    /// requests). A user agent or locale given as a launch flag would be dropped without a
    /// word, so it is only taken when a phone applies the user agent to the tabs that are prepared.
    pub(super) fn check_attachable(&self) -> Result<(), SeleniumBaseError> {
        if self.merged.proxy.is_some() || self.merged.proxy_pac_url.is_some() {
            return Err(SeleniumBaseError::invalid_config(
                "a proxy cannot be set on an attached browser: it belongs to the app, whose \
                 network settings are not changed (this covers a PAC file); \
                 set the proxy where the app starts its browser",
            ));
        }
        let unapplied_agent = self.asked.user_agent.is_some() && !self.phone();
        if unapplied_agent || self.asked.lang.is_some() {
            return Err(SeleniumBaseError::invalid_config(
                "a user agent or locale cannot be set on an attached browser: they are \
                 launch flags, which cannot reach a running app",
            ));
        }
        Ok(())
    }

    /// Refuses the combinations of the profile mode and of the browser that mean nothing.
    pub(super) fn check_modes(&self, set: &Layer) -> Result<(), SeleniumBaseError> {
        if self.switch_on(LaunchSwitch::Incognito) == Some(true)
            && self.switch_on(LaunchSwitch::Guest) == Some(true)
        {
            return Err(SeleniumBaseError::invalid_config(
                "incognito and guest mode cannot be combined",
            ));
        }
        if set.use_chromium == Some(true) && set.executable_path.is_some() {
            return Err(SeleniumBaseError::invalid_config(
                "use_chromium and an explicit executable path are mutually exclusive",
            ));
        }
        if set.browser.is_some() && set.executable_path.is_some() {
            return Err(SeleniumBaseError::invalid_config(
                "browser and an explicit executable path are mutually exclusive",
            ));
        }
        if let Some(kind) = set.browser
            && !kind.is_chromium_based()
        {
            return Err(SeleniumBaseError::invalid_config(format!(
                "the pure CDP engine drives Chromium browsers only; {kind} is not supported"
            )));
        }
        if let (Some(kind), Some(true)) = (set.browser, set.use_chromium)
            && kind != Browser::Chromium
        {
            return Err(SeleniumBaseError::invalid_config(format!(
                "use_chromium(true) conflicts with browser({kind})"
            )));
        }
        Ok(())
    }

    /// The plugin set with the plugins named (`plugins_named`, `plugin_selection`) added after
    /// the ones given.
    #[cfg(feature = "plugins")]
    pub(super) fn plugins(&self) -> Result<seleniumbase_rs_plugin::PluginSet, SeleniumBaseError> {
        let given = self.merged.plugins.clone().unwrap_or_default();
        if self.merged.selection.is_empty() {
            return Ok(given);
        }
        crate::base::plugin_host_runtime::add_selection(
            given,
            &crate::base::plugin_host_runtime::builtin_registry(),
            &self.merged.selection,
        )
    }
}

/// Whether `SB_NO_SANDBOX` disables Chromium's sandbox when no switch overrides it.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum EnvSandboxDefault {
    Inherit,
    Disable,
}

/// What the switches say: the profile mode, whether the sandbox is off (unset, `SB_NO_SANDBOX`
/// decides), and the other switches that are on. The three that have fields of their own are
/// not in the set.
pub(super) fn profile_of(
    switches: BTreeMap<LaunchSwitch, bool>,
    env_sandbox: EnvSandboxDefault,
) -> (ProfileMode, bool, BTreeSet<LaunchSwitch>) {
    let switch_value = |switch: LaunchSwitch| switches.get(&switch).copied();
    let mode = if switch_value(LaunchSwitch::Incognito) == Some(true) {
        ProfileMode::Incognito
    } else if switch_value(LaunchSwitch::Guest) == Some(true) {
        ProfileMode::Guest
    } else {
        ProfileMode::Standard
    };
    let no_sandbox =
        switch_value(LaunchSwitch::NoSandbox).unwrap_or(env_sandbox == EnvSandboxDefault::Disable);
    let rest = switches
        .into_iter()
        .filter(|(switch, on)| {
            *on && !matches!(
                switch,
                LaunchSwitch::Incognito | LaunchSwitch::Guest | LaunchSwitch::NoSandbox
            )
        })
        .map(|(switch, _)| switch)
        .collect();
    (mode, no_sandbox, rest)
}
