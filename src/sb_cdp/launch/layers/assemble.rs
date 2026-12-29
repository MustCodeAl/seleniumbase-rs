//! Resolving and assembling merged launch layers into [`AssembledOptions`].

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value};

use super::super::types::{
    BrowserSource, DEFAULT_STARTUP_TIMEOUT, ProfileMode, Proxy, Redacted, WorkerOverrides,
};
use super::state::{EnvSandboxDefault, Layers, ProxyValidation, View, parse_proxy, profile_of};
use crate::base::kind::Browser;
use crate::base::options::{
    DeviceMetrics, ExtensionArchive, LaunchSwitch, MobileEmulation, PacUrl, ProxyBypassList,
    ProxyPreset, TlsSettings, VirtualDisplay, WebRtcPolicy, chrome_preferences, emulated_phone_for,
    mobile_user_agent_for_browser,
};
use crate::error::SeleniumBaseError;
use crate::sb_cdp::Rule;
use crate::sb_cdp::types::ColorScheme;

/// Packed boolean launch flags carried from layer resolution into `LaunchOptions`.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::sb_cdp::launch) struct AssembledFlags {
    bits: u8,
}

impl AssembledFlags {
    const AD_BLOCK: u8 = 1 << 0;
    const NO_SANDBOX: u8 = 1 << 1;
    const SHIELD_WEBRTC: u8 = 1 << 2;
    const INTERCEPT_NEW_TABS: u8 = 1 << 3;
    const DISABLE_QUIC: u8 = 1 << 4;
    const ACCEPT_INSECURE_CERTS: u8 = 1 << 5;

    const fn enable(&mut self, bit: u8) {
        self.bits |= bit;
    }

    const fn has(self, bit: u8) -> bool {
        self.bits & bit != 0
    }

    #[must_use]
    pub(in crate::sb_cdp::launch) const fn ad_block(self) -> bool {
        self.has(Self::AD_BLOCK)
    }

    #[must_use]
    pub(in crate::sb_cdp::launch) const fn no_sandbox(self) -> bool {
        self.has(Self::NO_SANDBOX)
    }

    #[must_use]
    pub(in crate::sb_cdp::launch) const fn shield_webrtc(self) -> bool {
        self.has(Self::SHIELD_WEBRTC)
    }

    #[must_use]
    pub(in crate::sb_cdp::launch) const fn intercept_new_tabs(self) -> bool {
        self.has(Self::INTERCEPT_NEW_TABS)
    }

    #[must_use]
    pub(in crate::sb_cdp::launch) const fn disable_quic(self) -> bool {
        self.has(Self::DISABLE_QUIC)
    }

    #[must_use]
    pub(in crate::sb_cdp::launch) const fn accept_insecure_certs(self) -> bool {
        self.has(Self::ACCEPT_INSECURE_CERTS)
    }
}

/// Unwrapped resolved fields produced by merging launch layers, before wrapping in `LaunchOptions`.
pub(in crate::sb_cdp::launch) struct AssembledOptions {
    pub(in crate::sb_cdp::launch) url: Option<String>,
    pub(in crate::sb_cdp::launch) cdp_url: Option<Redacted>,
    pub(in crate::sb_cdp::launch) cdp_target: Option<String>,
    pub(in crate::sb_cdp::launch) headless: Option<bool>,
    pub(in crate::sb_cdp::launch) source: BrowserSource,
    pub(in crate::sb_cdp::launch) mode: ProfileMode,
    pub(in crate::sb_cdp::launch) flags: AssembledFlags,
    pub(in crate::sb_cdp::launch) proxy: Option<Proxy>,
    pub(in crate::sb_cdp::launch) user_data_dir: Option<PathBuf>,
    pub(in crate::sb_cdp::launch) user_agent: Option<String>,
    pub(in crate::sb_cdp::launch) lang: Option<String>,
    pub(in crate::sb_cdp::launch) timezone: Option<String>,
    pub(in crate::sb_cdp::launch) geolocation: Option<(f64, f64, Option<f64>)>,
    pub(in crate::sb_cdp::launch) platform: Option<String>,
    pub(in crate::sb_cdp::launch) window_size: Option<(u32, u32)>,
    pub(in crate::sb_cdp::launch) window_position: Option<(i32, i32)>,
    pub(in crate::sb_cdp::launch) webrtc: Option<WebRtcPolicy>,
    pub(in crate::sb_cdp::launch) extra_args: Vec<String>,
    pub(in crate::sb_cdp::launch) extensions: Vec<PathBuf>,
    pub(in crate::sb_cdp::launch) extension_archives: Vec<ExtensionArchive>,
    pub(in crate::sb_cdp::launch) prefs: Map<String, Value>,
    pub(in crate::sb_cdp::launch) host_resolver_rules: Vec<String>,
    pub(in crate::sb_cdp::launch) worker_init_scripts: Vec<String>,
    pub(in crate::sb_cdp::launch) worker_overrides: Option<WorkerOverrides>,
    pub(in crate::sb_cdp::launch) intercept_rules: Vec<Rule>,
    pub(in crate::sb_cdp::launch) fallback_intercept_rules: Vec<Rule>,
    pub(in crate::sb_cdp::launch) init_scripts: Vec<String>,
    pub(in crate::sb_cdp::launch) color_scheme: Option<ColorScheme>,
    pub(in crate::sb_cdp::launch) disable_features: Vec<String>,
    pub(in crate::sb_cdp::launch) enable_features: Vec<String>,
    pub(in crate::sb_cdp::launch) switches: BTreeSet<LaunchSwitch>,
    pub(in crate::sb_cdp::launch) device: Option<(DeviceMetrics, Option<String>)>,
    pub(in crate::sb_cdp::launch) proxy_bypass_list: ProxyBypassList,
    pub(in crate::sb_cdp::launch) proxy_pac_url: Option<PacUrl>,
    pub(in crate::sb_cdp::launch) trusted_ca_spkis: Vec<String>,
    pub(in crate::sb_cdp::launch) virtual_display: Option<VirtualDisplay>,
    #[cfg(feature = "plugins")]
    pub(in crate::sb_cdp::launch) plugins: seleniumbase_rs_plugin::PluginSet,
    pub(in crate::sb_cdp::launch) startup_timeout: Duration,
    pub(in crate::sb_cdp::launch) debugging_port: u16,
    pub(in crate::sb_cdp::launch) given: Arc<Layers>,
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

impl AssembledOptions {
    /// Checks the combination and merges `layers` into the options a launch reads.
    pub(in crate::sb_cdp::launch) fn resolve(layers: Layers) -> Result<Self, SeleniumBaseError> {
        let view = View::of(&layers);
        if view.merged.cdp_url.is_some() {
            view.check_attachable()?;
        }
        let pac = view
            .merged
            .proxy_pac_url
            .as_ref()
            .map(|text| text.0.parse::<PacUrl>())
            .transpose()?;
        view.check_modes(&layers.set)?;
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
        Ok(Self::from_parts(layers, view, parsed))
    }

    /// The options of layers nothing has been set on: no combination to check.
    pub(in crate::sb_cdp::launch) fn default_assembled() -> Self {
        let layers = Layers::default();
        let view = View::of(&layers);
        let sandbox_off_by_variable = match crate::base::env_read::switch("SB_NO_SANDBOX") {
            Ok(flag) => flag.unwrap_or(false),
            Err(error) => {
                tracing::warn!(%error, "ignoring invalid SB_NO_SANDBOX environment variable");
                false
            }
        };
        Self::from_parts(
            layers,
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
    fn from_parts(layers: Layers, view: View, parsed: Parsed) -> Self {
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
            const SHIFT_ESC_INIT_JS: &str =
                include_str!("../../../foundation/js_code/shift_esc.js");
            if !init_scripts.iter().any(|s| s == SHIFT_ESC_INIT_JS) {
                init_scripts.push(SHIFT_ESC_INIT_JS.to_owned());
            }
        }

        let mut flags = AssembledFlags::default();
        if merged.ad_block.unwrap_or(false) {
            flags.enable(AssembledFlags::AD_BLOCK);
        }
        if no_sandbox {
            flags.enable(AssembledFlags::NO_SANDBOX);
        }
        if merged.shield_webrtc.unwrap_or(false) {
            flags.enable(AssembledFlags::SHIELD_WEBRTC);
        }
        if merged.intercept_new_tabs.unwrap_or(true) {
            flags.enable(AssembledFlags::INTERCEPT_NEW_TABS);
        }
        if merged.accept_insecure_certs.unwrap_or(false) {
            flags.enable(AssembledFlags::ACCEPT_INSECURE_CERTS);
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
            flags,
            proxy: parsed.proxy,
            user_data_dir: merged.user_data_dir,
            user_agent,
            lang: merged.lang,
            timezone: merged.timezone,
            geolocation: merged.geolocation,
            platform: merged.platform,
            window_size: merged.window_size,
            window_position: merged.window_position,
            webrtc: merged.webrtc,
            extra_args: merged.extra_args,
            extensions: merged.extensions,
            extension_archives: merged.extension_archives,
            prefs: merged_prefs,
            host_resolver_rules: merged.host_resolver_rules,
            worker_init_scripts: merged.worker_init_scripts,
            worker_overrides: merged.worker_overrides,
            intercept_rules: merged.intercept_rules,
            fallback_intercept_rules: merged.fallback_intercept_rules,
            init_scripts,
            color_scheme: merged.color_scheme,
            disable_features: merged.disable_features,
            enable_features,
            switches,
            device,
            proxy_bypass_list,
            proxy_pac_url: parsed.pac,
            trusted_ca_spkis: parsed.trusted_ca_spkis,
            virtual_display: merged.virtual_display,
            #[cfg(feature = "plugins")]
            plugins: parsed.plugins.unwrap_or_default(),
            startup_timeout: merged.startup_timeout.unwrap_or(DEFAULT_STARTUP_TIMEOUT),
            debugging_port: merged.debugging_port.unwrap_or(0),
            given: Arc::new(layers),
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
