//! The settings a launch is asked for, kept in layers, and the one rule that turns them into
//! the options a launch reads.
//!
//! `LaunchOptionsBuilder` writes the settings of the caller into
//! one [`Layer`]. `LaunchOptionsBuilder::browser_config` fills a second
//! with what a [`BrowserConfig`](crate::BrowserConfig) says, and a fingerprint implies a third.
//! The layers are merged when the options are built, by one rule that does not depend on the
//! order of the calls:
//!
//! > A value set on the builder wins; else the value of the `BrowserConfig`; else the
//! > fingerprint's; else the default.
//!
//! The lists of values (arguments, extensions, preferences, features) are added together, the
//! config's first and the builder's after it, so the builder's arguments come last and Chrome
//! keeps them. A switch the builder turns on or off is decided by the builder.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value};

use super::super::Rule;
use super::super::types::ColorScheme;
use super::types::{
    BrowserSource, DEFAULT_STARTUP_TIMEOUT, ProfileMode, Proxy, Redacted, WorkerOverrides,
};
use crate::base::kind::Browser;
use crate::base::options::{
    DeviceMetrics, ExtensionArchive, LaunchSwitch, MobileEmulation, PacUrl, ProxyAddress,
    ProxyBypassList, ProxyPreset, TlsSettings, VirtualDisplay, WebRtcPolicy, chrome_preferences,
    emulated_phone_for, mobile_user_agent_for_browser,
};
use crate::error::SeleniumBaseError;

/// A proxy address as Chrome reads it, with the login in front when there is
/// one (the form [`Proxy::parse`] takes): a `socks5h` proxy is written
/// `socks5`.
pub(super) fn proxy_spec(address: &ProxyAddress) -> String {
    let server = address.chrome_server();
    match address.credentials() {
        None => server,
        Some((user, password)) => match server.split_once("://") {
            Some((scheme, rest)) => format!("{scheme}://{user}:{password}@{rest}"),
            None => format!("{user}:{password}@{server}"),
        },
    }
}

/// How a proxy string is validated before creating a [`Proxy`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ProxyValidation {
    /// Validate with [`ProxyAddress`] (the check Python SeleniumBase performs).
    Checked,
    /// Accept the Pure CDP proxy specification directly via [`Proxy::parse`].
    Unchecked,
}

/// Reads a proxy string: the pure CDP engine's own lenient reading, or, for a
/// proxy that came from a `BrowserConfig`, the check Python makes.
pub(super) fn parse_proxy(
    text: &str,
    validation: ProxyValidation,
) -> Result<Proxy, SeleniumBaseError> {
    match validation {
        ProxyValidation::Checked => Proxy::parse(&proxy_spec(&text.parse::<ProxyAddress>()?)),
        ProxyValidation::Unchecked => Proxy::parse(text),
    }
}

/// A proxy as the caller wrote it, and whether it is read as Python reads one (when it came from
/// a `BrowserConfig`) or as the pure CDP engine does.
#[derive(Debug, Clone)]
pub(super) struct ProxySpec {
    pub(super) text: Redacted,
    pub(super) checked: bool,
}

/// The settings of one layer. Each is unset until something sets it, so that layers can be
/// merged (`Layer::over`).
#[derive(Debug, Clone, Default)]
pub(super) struct Layer {
    pub(super) url: Option<String>,
    pub(super) cdp_url: Option<Redacted>,
    pub(super) cdp_target: Option<String>,
    pub(super) headless: Option<bool>,
    pub(super) browser: Option<Browser>,
    pub(super) use_chromium: Option<bool>,
    pub(super) executable_path: Option<PathBuf>,
    pub(super) ad_block: Option<bool>,
    pub(super) proxy: Option<ProxySpec>,
    pub(super) user_data_dir: Option<PathBuf>,
    pub(super) user_agent: Option<String>,
    pub(super) lang: Option<String>,
    pub(super) timezone: Option<String>,
    pub(super) geolocation: Option<(f64, f64, Option<f64>)>,
    pub(super) platform: Option<String>,
    pub(super) window_size: Option<(u32, u32)>,
    pub(super) window_position: Option<(i32, i32)>,
    pub(super) webrtc: Option<WebRtcPolicy>,
    pub(super) shield_webrtc: Option<bool>,
    pub(super) mobile: Option<bool>,
    pub(super) device_metrics: Option<DeviceMetrics>,
    pub(super) proxy_bypass_list: Option<ProxyBypassList>,
    pub(super) proxy_pac_url: Option<Redacted>,
    pub(super) proxy_preset: Option<ProxyPreset>,
    pub(super) ca_cert: Option<PathBuf>,
    pub(super) trusted_ca_spkis: Vec<String>,
    pub(super) accept_insecure_certs: Option<bool>,
    pub(super) virtual_display: Option<VirtualDisplay>,
    pub(super) startup_timeout: Option<Duration>,
    pub(super) debugging_port: Option<u16>,
    #[cfg(feature = "plugins")]
    pub(super) plugins: Option<seleniumbase_rs_plugin::PluginSet>,
    pub(super) extra_args: Vec<String>,
    pub(super) extensions: Vec<PathBuf>,
    pub(super) extension_archives: Vec<ExtensionArchive>,
    pub(super) prefs: Map<String, Value>,
    /// The switches this layer turns on or off, which a lower layer cannot undo.
    pub(super) switches: BTreeMap<LaunchSwitch, bool>,
    pub(super) disable_features: Vec<String>,
    pub(super) enable_features: Vec<String>,
    pub(super) host_resolver_rules: Vec<String>,
    pub(super) worker_init_scripts: Vec<String>,
    pub(super) worker_overrides: Option<WorkerOverrides>,
    pub(super) intercept_rules: Vec<Rule>,
    pub(super) fallback_intercept_rules: Vec<Rule>,
    pub(super) intercept_new_tabs: Option<bool>,
    pub(super) init_scripts: Vec<String>,
    pub(super) color_scheme: Option<ColorScheme>,
    /// Plugins named rather than built, added to the set by `resolve`.
    #[cfg(feature = "plugins")]
    pub(super) selection: crate::base::plugins::PluginSelection,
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
    pub(super) fn enable_switch(&mut self, switch: LaunchSwitch) {
        self.set_switch_state(switch, SwitchState::On);
    }

    pub(super) fn set_switch_state(&mut self, switch: LaunchSwitch, state: SwitchState) {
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
pub(super) enum SwitchState {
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
pub(super) struct Layers {
    pub(super) set: Layer,
    pub(super) config: Layer,
}

/// What the layers say once they are merged, and what follows from it.
struct View {
    /// The builder's and the config's layers merged: what was asked for by name.
    merged: Layer,
    /// The builder's and the config's layers merged: what was asked for by name.
    asked: Layer,
    /// Whether the phone is asked for by name (`mobile`, a screen of the builder, a config's
    /// `mobile`), and not switched off.
    mobile: bool,
    /// The screen of the phone, unless it is switched off.
    metrics: Option<DeviceMetrics>,
    source: BrowserSource,
}

impl View {
    fn of(layers: &Layers) -> Self {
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
    fn check_attachable(&self) -> Result<(), SeleniumBaseError> {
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
    fn check_modes(&self, set: &Layer) -> Result<(), SeleniumBaseError> {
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
    fn plugins(&self) -> Result<seleniumbase_rs_plugin::PluginSet, SeleniumBaseError> {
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
enum EnvSandboxDefault {
    Inherit,
    Disable,
}

/// What the switches say: the profile mode, whether the sandbox is off (unset, `SB_NO_SANDBOX`
/// decides), and the other switches that are on. The three that have fields of their own are
/// not in the set.
fn profile_of(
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

/// Unwrapped resolved fields produced by merging launch layers, before wrapping in `LaunchOptions`.
#[expect(
    clippy::struct_excessive_bools,
    reason = "internal resolved launch fields mirroring LaunchOptions flags"
)]
pub(super) struct AssembledOptions {
    pub(super) url: Option<String>,
    pub(super) cdp_url: Option<Redacted>,
    pub(super) cdp_target: Option<String>,
    pub(super) headless: Option<bool>,
    pub(super) source: BrowserSource,
    pub(super) mode: ProfileMode,
    pub(super) ad_block: bool,
    pub(super) proxy: Option<Proxy>,
    pub(super) user_data_dir: Option<PathBuf>,
    pub(super) user_agent: Option<String>,
    pub(super) lang: Option<String>,
    pub(super) timezone: Option<String>,
    pub(super) geolocation: Option<(f64, f64, Option<f64>)>,
    pub(super) platform: Option<String>,
    pub(super) window_size: Option<(u32, u32)>,
    pub(super) window_position: Option<(i32, i32)>,
    pub(super) no_sandbox: bool,
    pub(super) webrtc: Option<WebRtcPolicy>,
    pub(super) shield_webrtc: bool,
    pub(super) extra_args: Vec<String>,
    pub(super) extensions: Vec<PathBuf>,
    pub(super) extension_archives: Vec<ExtensionArchive>,
    pub(super) prefs: Map<String, Value>,
    pub(super) host_resolver_rules: Vec<String>,
    pub(super) worker_init_scripts: Vec<String>,
    pub(super) worker_overrides: Option<WorkerOverrides>,
    pub(super) intercept_rules: Vec<Rule>,
    pub(super) fallback_intercept_rules: Vec<Rule>,
    pub(super) intercept_new_tabs: bool,
    pub(super) init_scripts: Vec<String>,
    pub(super) color_scheme: Option<ColorScheme>,
    pub(super) disable_features: Vec<String>,
    pub(super) enable_features: Vec<String>,
    pub(super) disable_quic: bool,
    pub(super) switches: BTreeSet<LaunchSwitch>,
    pub(super) device: Option<(DeviceMetrics, Option<String>)>,
    pub(super) proxy_bypass_list: ProxyBypassList,
    pub(super) proxy_pac_url: Option<PacUrl>,
    pub(super) trusted_ca_spkis: Vec<String>,
    pub(super) accept_insecure_certs: bool,
    pub(super) virtual_display: Option<VirtualDisplay>,
    #[cfg(feature = "plugins")]
    pub(super) plugins: seleniumbase_rs_plugin::PluginSet,
    pub(super) startup_timeout: Duration,
    pub(super) debugging_port: u16,
    pub(super) given: Arc<Layers>,
}

/// What reading the layers turns into text that can fail to parse, and the plugins.
#[derive(Default)]
struct Parsed {
    proxy: Option<Proxy>,
    pac: Option<PacUrl>,
    trusted_ca_spkis: Vec<String>,
    /// Whether `SB_NO_SANDBOX` turns the sandbox off: only a true value does, and only when no
    /// layer decided the sandbox.
    sandbox_off_by_variable: bool,
    #[cfg(feature = "plugins")]
    plugins: Option<seleniumbase_rs_plugin::PluginSet>,
}

impl Layers {
    /// Checks the combination and merges the layers into the options a launch reads.
    pub(super) fn resolve_assembled(self) -> Result<AssembledOptions, SeleniumBaseError> {
        let view = View::of(&self);
        if view.merged.cdp_url.is_some() {
            view.check_attachable()?;
        }
        let pac = view
            .merged
            .proxy_pac_url
            .as_ref()
            .map(|text| text.0.parse::<PacUrl>())
            .transpose()?;
        view.check_modes(&self.set)?;
        let proxy = match &view.merged.proxy {
            Some(spec) => {
                let validation = if spec.checked {
                    ProxyValidation::Checked
                } else {
                    ProxyValidation::Unchecked
                };
                Some(parse_proxy(&spec.text.0, validation)?)
            }
            None => view
                .merged
                .proxy_preset
                .map(|preset| parse_proxy(preset.default_server(), ProxyValidation::Checked))
                .transpose()?,
        };
        let tls = TlsSettings {
            ca_cert: view.merged.ca_cert.clone(),
            trusted_ca_spkis: view.merged.trusted_ca_spkis.clone(),
            accept_insecure_certs: view.merged.accept_insecure_certs.unwrap_or(false),
        };
        let trusted_ca_spkis = tls.resolve_spki_pins()?;
        // The variable decides only when no layer says anything about the sandbox; a value
        // that is no boolean is an error, never a sandbox turned off by accident.
        let sandbox_off_by_variable = if view.merged.switches.contains_key(&LaunchSwitch::NoSandbox)
        {
            false
        } else {
            crate::base::env_read::switch("SB_NO_SANDBOX")?.unwrap_or(false)
        };

        let parsed = Parsed {
            proxy,
            pac,
            trusted_ca_spkis,
            sandbox_off_by_variable,
            #[cfg(feature = "plugins")]
            plugins: Some(view.plugins()?),
        };
        Ok(self.assemble(view, parsed))
    }

    /// The options of layers nothing has been set on: no combination to check.
    pub(super) fn assemble_default_assembled() -> AssembledOptions {
        let layers = Self::default();
        let view = View::of(&layers);
        let sandbox_off_by_variable = match crate::base::env_read::switch("SB_NO_SANDBOX") {
            Ok(flag) => flag.unwrap_or(false),
            Err(error) => {
                tracing::warn!(%error, "ignoring invalid SB_NO_SANDBOX environment variable");
                false
            }
        };
        layers.assemble(
            view,
            Parsed {
                sandbox_off_by_variable,
                ..Parsed::default()
            },
        )
    }

    /// Resolves the emulated phone device and mobile user agent for a mobile preset.
    fn resolve_mobile_device(
        emulation: MobileEmulation,
        metrics: Option<DeviceMetrics>,
        user_agent: Option<String>,
        source: &BrowserSource,
    ) -> (Option<String>, Option<(DeviceMetrics, Option<String>)>) {
        let (target_browser, explicit_binary) = match source {
            BrowserSource::Path(path) => (Browser::Chrome, Some(path.as_path())),
            BrowserSource::Chromium => (Browser::Chromium, None),
            BrowserSource::Kind(kind) => (*kind, None),
            BrowserSource::Chrome => (Browser::Chrome, None),
        };
        let device = emulated_phone_for(
            emulation,
            metrics,
            user_agent.as_deref(),
            target_browser,
            explicit_binary,
        );
        let user_agent = user_agent.or_else(|| {
            (emulation == MobileEmulation::Enabled).then(|| {
                device
                    .as_ref()
                    .and_then(|(_, agent)| agent.clone())
                    .unwrap_or_else(|| {
                        mobile_user_agent_for_browser(target_browser, explicit_binary)
                    })
            })
        });
        (user_agent, device)
    }

    /// Merges the layers into options, without checking the combination.
    fn assemble(self, view: View, parsed: Parsed) -> AssembledOptions {
        let View {
            merged,
            mobile,
            metrics,
            source,
            ..
        } = view;
        let emulation = if mobile {
            MobileEmulation::Enabled
        } else {
            MobileEmulation::Disabled
        };
        let (user_agent, device) =
            Self::resolve_mobile_device(emulation, metrics, merged.user_agent, &source);
        // The three that have fields of their own are not in the set.
        let env_sandbox = if parsed.sandbox_off_by_variable {
            EnvSandboxDefault::Disable
        } else {
            EnvSandboxDefault::Inherit
        };
        let (mode, no_sandbox, switches) = profile_of(merged.switches, env_sandbox);
        let mut enable_features = merged.enable_features;
        let merged_prefs = merge_launch_prefs(&switches, merged.prefs, &mut enable_features);
        let proxy_bypass_list = resolve_proxy_bypass(merged.proxy_bypass_list, merged.proxy_preset);

        let mut init_scripts = merged.init_scripts;
        if switches.contains(&LaunchSwitch::EscEnd) {
            const SHIFT_ESC_INIT_JS: &str = include_str!("../../foundation/js_code/shift_esc.js");
            if !init_scripts.iter().any(|s| s == SHIFT_ESC_INIT_JS) {
                init_scripts.push(SHIFT_ESC_INIT_JS.to_owned());
            }
        }

        AssembledOptions {
            url: merged.url,
            cdp_url: merged.cdp_url,
            cdp_target: merged.cdp_target,
            headless: merged
                .headless
                .or_else(|| merged.virtual_display.map(|_| false)),
            source,
            mode,
            ad_block: merged.ad_block.unwrap_or(false),
            proxy: parsed.proxy,
            user_data_dir: merged.user_data_dir,
            user_agent,
            lang: merged.lang,
            timezone: merged.timezone,
            geolocation: merged.geolocation,
            platform: merged.platform,
            window_size: merged.window_size,
            window_position: merged.window_position,
            no_sandbox,
            webrtc: merged.webrtc,
            shield_webrtc: merged.shield_webrtc.unwrap_or(false),
            extra_args: merged.extra_args,
            extensions: merged.extensions,
            extension_archives: merged.extension_archives,
            prefs: merged_prefs,
            host_resolver_rules: merged.host_resolver_rules,
            worker_init_scripts: merged.worker_init_scripts,
            worker_overrides: merged.worker_overrides,
            intercept_rules: merged.intercept_rules,
            fallback_intercept_rules: merged.fallback_intercept_rules,
            intercept_new_tabs: merged.intercept_new_tabs.unwrap_or(true),
            init_scripts,
            color_scheme: merged.color_scheme,
            disable_features: merged.disable_features,
            enable_features,
            disable_quic: false,
            switches,
            device,
            proxy_bypass_list,
            proxy_pac_url: parsed.pac,
            trusted_ca_spkis: parsed.trusted_ca_spkis,
            accept_insecure_certs: merged.accept_insecure_certs.unwrap_or(false),
            virtual_display: merged.virtual_display,
            #[cfg(feature = "plugins")]
            plugins: parsed.plugins.unwrap_or_default(),
            startup_timeout: merged.startup_timeout.unwrap_or(DEFAULT_STARTUP_TIMEOUT),
            debugging_port: merged.debugging_port.unwrap_or(0),
            given: Arc::new(self),
        }
    }
}

fn resolve_proxy_bypass(
    proxy_bypass_list: Option<ProxyBypassList>,
    proxy_preset: Option<ProxyPreset>,
) -> ProxyBypassList {
    match proxy_bypass_list {
        Some(list) if !list.is_empty() => list,
        _ => proxy_preset.map_or_default(ProxyPreset::proxy_bypass_list),
    }
}

fn merge_launch_prefs(
    switches: &BTreeSet<LaunchSwitch>,
    prefs: Map<String, Value>,
    enable_features: &mut Vec<String>,
) -> Map<String, Value> {
    // What the caller sets wins over what a switch implies.
    let mut merged_prefs = chrome_preferences(switches);
    merged_prefs.extend(prefs);
    if switches.contains(&LaunchSwitch::DarkMode)
        && !enable_features
            .iter()
            .any(|feature| feature == "WebContentsForceDark")
    {
        enable_features.push("WebContentsForceDark".to_owned());
    }
    merged_prefs
}
