//! Reading a [`BrowserConfig`] into pure CDP launch options.
//!
//! Python's `sb_cdp.Chrome(**kwargs)` takes the same options as the WebDriver
//! engine; `LaunchOptionsBuilder::browser_config` gives a pure CDP test the
//! settings a `BaseCase` test gets from the settings file and `SB_*`.

use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;

use serde_json::{Map, Value, json};

use super::super::Rule;
use super::layers::{Layer, ProxySpec};
use super::types::Redacted;
use crate::base::config::BrowserConfig;
use crate::base::kind::Browser;
use crate::base::options::{
    BrowserSettings, ChromiumSettings, LaunchSwitch, LocaleCode, ProxySettings, SessionSettings,
    TlsSettings,
};

/// The settings of `config` that the pure CDP engine cannot use, by name.
pub(super) fn unused_settings(config: &BrowserConfig) -> Vec<&'static str> {
    // Destructured without `..`: a field added to the session settings does not compile until
    // it is listed here as used or unused by the pure CDP engine.
    let SessionSettings {
        mode: _,
        webdriver_url: _,
        grid: _,
        remote_webdriver_timeout_seconds: _,
        driver_version,
        page_load_strategy,
        capabilities,
        extension_archives: _,
        firefox,
        cdp_events,
        reuse: _,
        reuse_class: _,
        crumbs: _,
        auto_start_driver: _,
        bidi,
    } = &config.session;
    let mut unused = Vec::new();
    let mut note = |used_by_webdriver: bool, name: &'static str| {
        if used_by_webdriver {
            unused.push(name);
        }
    };
    note(*bidi, "bidi");
    note(page_load_strategy.is_some(), "page_load_strategy");
    note(!capabilities.is_empty(), "capabilities");
    note(driver_version.is_some(), "driver_version");
    note(!firefox.is_empty(), "firefox");
    note(!cdp_events.is_off(), "cdp_events");
    note(
        !config.cdp_discovery && !config.is_default_webdriver_url(),
        "webdriver_url",
    );
    for switch in config.browser.switches_on() {
        let name = match switch {
            LaunchSwitch::EnableSync => "enable_sync",
            LaunchSwitch::AutomationExtension => "use_auto_ext",
            LaunchSwitch::RecorderExtension => "recorder_ext",
            LaunchSwitch::ProxyForDriverDownload => "proxy_driver",
            LaunchSwitch::RecSbCdp => "rec_sb_cdp",
            LaunchSwitch::Headless1 => "headless1",
            _ => continue,
        };
        unused.push(name);
    }
    unused
}

/// The remote debugging port to ask for: the one named, or, when it was only
/// the default and something listens there, none (the browser picks a free
/// port).
fn debugging_port(browser: &BrowserSettings) -> Option<u16> {
    let port = browser.debugging_port?;
    if browser.debugging_any_port && TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_err() {
        tracing::debug!(
            port,
            "the default remote debugging port is in use; a free one is used"
        );
        return None;
    }
    Some(port)
}

impl Layer {
    /// Everything of `config` that the pure CDP engine can use, as Python's
    /// `sb_cdp.Chrome(**kwargs)` reads the same options, for the config layer of
    /// `LaunchOptionsBuilder::browser_config`.
    ///
    /// A setting the config only turns on (`mobile`, `ad_block`, a switch) is set when it is on
    /// and left unset when it is off, so that it cannot undo what a layer above it asks for.
    pub(super) fn from_config(config: BrowserConfig) -> Self {
        let unused = unused_settings(&config);
        if !unused.is_empty() {
            tracing::debug!("not used by the pure CDP engine: {}", unused.join(", "));
        }
        if !config.browser.kind.is_chromium_based() {
            tracing::warn!(
                "the pure CDP engine drives Chromium browsers only; {} is not used",
                config.browser.kind.as_str()
            );
        }
        #[cfg(feature = "plugins")]
        let plugins = Some(config.plugins().clone());
        let cdp_url = config
            .cdp_url
            .or_else(|| config.cdp_discovery.then(|| config.session.webdriver_url()))
            .map(Redacted);
        Self {
            cdp_url,
            cdp_target: config.cdp_target,
            #[cfg(feature = "plugins")]
            plugins,
            extension_archives: config.session.extension_archives,
            ..Self::of_browser(config.browser)
        }
    }

    /// The part of a `BrowserConfig` both engines start: the [`BrowserSettings`] they share.
    ///
    /// `BrowserSettings` is destructured without `..`, so a field added to it does not compile
    /// until the pure CDP engine reads it here or names it unused.
    fn of_browser(browser: BrowserSettings) -> Self {
        let port = debugging_port(&browser);
        let switches: Vec<LaunchSwitch> = browser.switches_on().collect();
        let BrowserSettings {
            kind,
            executable_path,
            headless,
            url,
            user_agent,
            lang,
            timezone,
            geolocation,
            platform,
            mobile,
            device_metrics,
            window_size,
            window_position,
            proxy:
                ProxySettings {
                    server: proxy_server,
                    pac_url,
                    bypass_list,
                    preset: proxy_preset,
                },
            tls:
                TlsSettings {
                    ca_cert,
                    trusted_ca_spkis,
                    accept_insecure_certs,
                },
            user_data_dir,
            extensions,
            ad_block,
            ad_block_list,
            switches: _,
            chromium:
                ChromiumSettings {
                    args,
                    disable_features,
                    host_resolver_rules,
                },
            virtual_display,
            debugging_port: _,
            debugging_any_port: _,
        } = browser;

        // A binary path and a browser kind are one choice of browser; the path comes first.
        let (executable_path, browser_kind) = browser_source_of(kind, executable_path);
        let locale = lang.as_deref().map(LocaleCode::normalise);
        let prefs = locale_prefs(locale.as_deref());
        let (ad_block, intercept_rules) = match (ad_block, ad_block_list) {
            (true, Some(list)) => (
                None,
                list.hosts().map(|host| Rule::block().site(host)).collect(),
            ),
            (true, None) => (Some(true), Vec::new()),
            (false, _) => (None, Vec::new()),
        };
        let mut layer = Self {
            headless: Some(headless),
            browser: browser_kind,
            use_chromium: None,
            executable_path,
            ad_block,
            intercept_rules,
            user_agent,
            lang: locale,
            timezone,
            geolocation,
            platform,
            proxy: proxy_server.map(|text| ProxySpec {
                text: Redacted(text),
                checked: true,
            }),
            proxy_pac_url: pac_url.map(Redacted),
            proxy_bypass_list: (!bypass_list.is_empty()).then_some(bypass_list),
            proxy_preset,
            ca_cert,
            trusted_ca_spkis,
            accept_insecure_certs: accept_insecure_certs.then_some(true),
            user_data_dir,
            url,
            window_size: window_size.map(|size| (size.width, size.height)),
            window_position: window_position.map(|position| (position.x, position.y)),
            mobile: mobile.then_some(true),
            device_metrics,
            virtual_display,
            debugging_port: port,
            extensions,
            extra_args: normalised_extra_args(args),
            prefs,
            disable_features,
            host_resolver_rules: host_resolver_rules.into_iter().collect(),
            ..Self::default()
        };
        for switch in switches {
            layer.enable_switch(switch);
        }
        layer
    }
}

fn browser_source_of(
    kind: Browser,
    executable_path: Option<PathBuf>,
) -> (Option<PathBuf>, Option<Browser>) {
    match executable_path {
        Some(path) => (Some(path), None),
        None if kind.is_chromium_based() => (None, Some(kind)),
        None => (None, None),
    }
}

fn locale_prefs(locale: Option<&str>) -> Map<String, Value> {
    let mut prefs = Map::new();
    if let Some(code) = locale {
        prefs.insert("intl.accept_languages".to_owned(), json!(code));
    }
    prefs
}

fn normalised_extra_args(args: Vec<String>) -> Vec<String> {
    args.into_iter()
        .map(|arg| {
            if arg.starts_with('-') {
                arg
            } else {
                format!("--{arg}")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::base::config::BrowserConfig;
    use crate::base::options::{
        CapabilityOverrides, CdpEventCapture, LaunchSwitch, PageLoadStrategy, ProxyAddress,
    };
    use crate::sb_cdp::launch::bridge::unused_settings;
    use crate::sb_cdp::launch::layers::{ProxyValidation, parse_proxy};
    use crate::sb_cdp::launch::options::LaunchOptionsBuilder;
    use crate::sb_cdp::launch::types::Proxy;

    #[test]
    fn a_plain_config_leaves_nothing_unused() {
        assert_eq!(
            unused_settings(&BrowserConfig::default()),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn what_only_the_webdriver_engine_uses_is_listed() {
        let mut config = BrowserConfig::default();
        config.session.page_load_strategy = Some(PageLoadStrategy::Eager);
        config.session.driver_version = Some("126".parse().expect("parse value"));
        config.session.cdp_events = CdpEventCapture::Always;
        config.session.capabilities = CapabilityOverrides::from_text(r#"{"name":"t"}"#)
            .expect("CapabilityOverrides::from_text should succeed");
        config.browser.set(LaunchSwitch::EscEnd, true);
        config.browser.set(LaunchSwitch::BlockImages, true);
        assert_eq!(
            unused_settings(&config),
            [
                "page_load_strategy",
                "capabilities",
                "driver_version",
                "cdp_events",
            ]
        );
    }

    #[test]
    fn esc_end_switch_is_wired_into_pure_cdp_init_scripts() {
        let mut config = BrowserConfig::default();
        config.browser.set(LaunchSwitch::EscEnd, true);
        assert!(
            unused_settings(&config).is_empty(),
            "esc_end must not be listed as unused"
        );
        let options = LaunchOptionsBuilder::default()
            .browser_config(&config)
            .build()
            .expect("launch options build");
        assert!(
            options
                .init_scripts()
                .iter()
                .any(|script| script.contains("__sbEscEndHooked")),
            "LaunchOptions must inject shift_esc init script when EscEnd is enabled"
        );
    }

    #[test]
    fn a_login_stays_in_the_proxy_the_browser_is_given_without_it() {
        let address: ProxyAddress = "socks5h://10.0.0.1:1080"
            .parse()
            .expect("valid socks5h address");
        let socks_proxy = Proxy::from(&address);
        assert_eq!(socks_proxy.server(), "socks5://10.0.0.1:1080");
        let address: ProxyAddress = "https://alice:s3:cret@proxy.example:8443"
            .parse()
            .expect("valid https proxy address");
        let proxy = Proxy::from(&address);
        assert_eq!(proxy.server(), "https://proxy.example:8443");
        assert_eq!(proxy.credentials(), Some(("alice", "s3:cret")));
    }

    #[test]
    fn a_proxy_from_a_config_is_checked_and_an_explicit_one_is_not() {
        assert!(parse_proxy("ftp://proxy.example:21", ProxyValidation::Checked).is_err());
        assert!(parse_proxy("host:notaport", ProxyValidation::Checked).is_err());
        assert!(parse_proxy("ftp://proxy.example:21", ProxyValidation::Unchecked).is_ok());
    }

    #[test]
    fn a_bad_proxy_in_a_config_fails_the_build_without_echoing_the_password() {
        let config = BrowserConfig::builder()
            .proxy("user:hunter2@host:notaport")
            .build()
            .expect("a valid config");
        let error = LaunchOptionsBuilder::default()
            .browser_config(&config)
            .build()
            .expect_err("build should fail");
        assert!(!error.to_string().contains("hunter2"), "{error}");
        assert!(!format!("{error:?}").contains("hunter2"), "{error:?}");
    }

    #[test]
    fn ad_block_list_is_bridged_into_block_rules_without_marking_it_unused() {
        let list = crate::base::ad_block_list::AdBlockList::from_hosts([
            "ads.example.com",
            "tracker.example.net",
        ])
        .expect("valid host list");
        let config = BrowserConfig::builder()
            .ad_block_list(list)
            .build()
            .expect("valid config");

        assert!(
            unused_settings(&config).is_empty(),
            "ad_block_list should not be listed as unused"
        );

        let options = LaunchOptionsBuilder::default()
            .browser_config(&config)
            .build()
            .expect("launch options build");
        assert!(
            !options.ad_block,
            "custom ad_block_list replaces the built-in ad_block list"
        );
        assert_eq!(
            options.intercept_rules(),
            [
                super::Rule::block().site("ads.example.com"),
                super::Rule::block().site("tracker.example.net"),
            ]
        );
    }

    #[test]
    fn ad_block_list_does_not_block_when_ad_block_is_off() {
        let mut config = BrowserConfig::default();
        config.browser.ad_block_list = Some(
            crate::base::ad_block_list::AdBlockList::from_hosts(["ads.example.com"])
                .expect("valid host"),
        );

        let options = LaunchOptionsBuilder::default()
            .browser_config(&config)
            .build()
            .expect("launch options build");
        assert!(!options.ad_block);
        assert_eq!(options.intercept_rules(), []);
    }
}
