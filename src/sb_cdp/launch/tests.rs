use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::base::config::{Browser as BrowserKind, BrowserConfig};
use crate::base::options::{
    DeviceMetrics, LaunchSwitch, VirtualDisplay, default_mobile_user_agent,
    mobile_user_agent_for_major,
};
use crate::sb_cdp::launch::options::LaunchOptions;
use crate::sb_cdp::launch::options::LaunchOptionsBuilder;
use crate::sb_cdp::launch::types::{BrowserSource, DEFAULT_STARTUP_TIMEOUT, ProfileMode, Proxy};

fn built(builder: LaunchOptionsBuilder) -> LaunchOptions {
    builder.build().expect("build instance")
}

fn chromium_config() -> BrowserConfig {
    BrowserConfig::builder()
        .browser(BrowserKind::Chromium)
        .build()
        .expect("a valid config")
}

#[test]
fn a_browser_the_builder_names_replaces_the_one_the_config_names() {
    let config = chromium_config();
    let path_config = BrowserConfig::builder()
        .browser_binary_path("/opt/config/chrome")
        .build()
        .expect("a valid config");
    assert!(matches!(
        built(LaunchOptions::builder()).source,
        BrowserSource::Chrome
    ));
    assert!(matches!(
        built(LaunchOptions::builder().browser_config(&config)).source,
        BrowserSource::Chromium
    ));
    // A path of the builder beats Chromium of the config, before or after it.
    for builder in [
        LaunchOptions::builder()
            .executable_path("/opt/builder/chrome")
            .browser_config(&config),
        LaunchOptions::builder()
            .browser_config(&config)
            .executable_path("/opt/builder/chrome"),
    ] {
        assert!(matches!(
            built(builder).source,
            BrowserSource::Path(path) if path == Path::new("/opt/builder/chrome")
        ));
    }
    // Chromium of the builder beats the path of the config, and so does Chrome.
    for chromium in [true, false] {
        let expected = |source: &BrowserSource| {
            matches!(source, BrowserSource::Chromium) == chromium
                && matches!(source, BrowserSource::Chrome) != chromium
        };
        for builder in [
            LaunchOptions::builder()
                .use_chromium(chromium)
                .browser_config(&path_config),
            LaunchOptions::builder()
                .browser_config(&path_config)
                .use_chromium(chromium),
        ] {
            assert!(expected(&built(builder).source));
        }
    }
    // Chrome of the builder keeps Chrome over the config's Chromium.
    assert!(matches!(
        built(
            LaunchOptions::builder()
                .browser_config(&config)
                .use_chromium(false)
        )
        .source,
        BrowserSource::Chrome
    ));
}

#[test]
fn chromium_and_a_path_are_refused_together_only_when_the_builder_gives_both() {
    assert!(
        LaunchOptions::builder()
            .use_chromium(true)
            .executable_path("/opt/chrome")
            .build()
            .is_err()
    );
    // Chromium of the config and the builder's path are two layers, not a conflict.
    assert!(
        LaunchOptions::builder()
            .executable_path("/opt/chrome")
            .browser_config(&chromium_config())
            .build()
            .is_ok()
    );
}

#[test]
fn a_switch_is_decided_by_the_builder_when_it_says_anything() {
    let mut config = BrowserConfig::default();
    config.browser.set(LaunchSwitch::Incognito, true);
    config.browser.set(LaunchSwitch::BlockImages, true);
    config.browser.set(LaunchSwitch::NoSandbox, true);
    let from_config = built(LaunchOptions::builder().browser_config(&config));
    assert!(matches!(from_config.mode, ProfileMode::Incognito));
    assert!(from_config.no_sandbox);
    assert!(from_config.switches.contains(&LaunchSwitch::BlockImages));

    for builder in [
        LaunchOptions::builder()
            .incognito(false)
            .no_sandbox(false)
            .switch(LaunchSwitch::BlockImages, false)
            .browser_config(&config),
        LaunchOptions::builder()
            .browser_config(&config)
            .incognito(false)
            .no_sandbox(false)
            .switch(LaunchSwitch::BlockImages, false),
    ] {
        let options = built(builder);
        assert!(matches!(options.mode, ProfileMode::Standard));
        assert!(!options.no_sandbox);
        assert!(options.switches.is_empty());
        assert!(options.prefs.is_empty());
    }
}

#[test]
fn incognito_and_guest_are_refused_whichever_layer_gives_them() {
    let mut config = BrowserConfig::default();
    config.browser.set(LaunchSwitch::Incognito, true);
    assert!(
        LaunchOptions::builder()
            .guest(true)
            .browser_config(&config)
            .build()
            .is_err()
    );
    assert!(
        LaunchOptions::builder()
            .browser_config(&config)
            .guest(true)
            .build()
            .is_err()
    );
    // Unless the builder turns the config's mode off.
    let options = built(
        LaunchOptions::builder()
            .guest(true)
            .incognito(false)
            .browser_config(&config),
    );
    assert!(matches!(options.mode, ProfileMode::Guest));
}

#[test]
fn the_phone_is_on_for_a_screen_or_mobile_and_off_for_mobile_false() {
    let screen = DeviceMetrics::new(360, 640, 2.0);
    let config = BrowserConfig::builder()
        .mobile(true)
        .build()
        .expect("a valid config");

    // A screen of the builder turns the phone on, with the phone's agent.
    let expected_default_ua = default_mobile_user_agent();
    let phone = built(LaunchOptions::builder().device_metrics(screen));
    assert_eq!(
        phone.device,
        Some((screen, Some(expected_default_ua.clone())))
    );
    assert_eq!(
        phone.user_agent.as_deref(),
        Some(expected_default_ua.as_str())
    );

    // An explicit executable path adapts the default mobile UA to that browser's major.
    let dir = tempfile::tempdir().expect("create temp directory");
    let contents = dir.path().join("Google Chrome.app/Contents");
    std::fs::create_dir_all(contents.join("MacOS")).expect("create directory");
    std::fs::write(
        contents.join("Info.plist"),
        "<dict><key>CFBundleShortVersionString</key><string>165.0.9100.8</string></dict>",
    )
    .expect("write test file");
    let bin = contents.join("MacOS/Google Chrome");
    std::fs::write(&bin, b"").expect("write test file");
    let dynamic = built(LaunchOptions::builder().mobile(true).executable_path(&bin));
    let expected_165 = mobile_user_agent_for_major(165);
    assert_eq!(dynamic.user_agent.as_deref(), Some(expected_165.as_str()));
    assert_eq!(
        dynamic.device,
        Some((DeviceMetrics::default(), Some(expected_165)))
    );

    // A config's `mobile` makes the default phone, with the screen of the builder if any.
    let default_phone = built(LaunchOptions::builder().browser_config(&config));
    assert!(default_phone.device.is_some());
    let own_screen = built(
        LaunchOptions::builder()
            .browser_config(&config)
            .device_metrics(screen),
    );
    assert_eq!(own_screen.device.map(|(metrics, _)| metrics), Some(screen));

    // `mobile(false)` is final, before or after everything else.
    for builder in [
        LaunchOptions::builder()
            .mobile(false)
            .device_metrics(screen)
            .browser_config(&config),
        LaunchOptions::builder()
            .browser_config(&config)
            .device_metrics(screen)
            .mobile(false),
    ] {
        let options = built(builder);
        assert!(options.device.is_none());
        assert_eq!(options.user_agent, None);
    }
}

#[cfg(feature = "plugins")]
#[test]
fn the_plugins_of_the_builder_replace_the_configs_and_named_ones_come_after() {
    use seleniumbase_rs_plugin::{Plugin, PluginSet, async_trait};

    struct Mine;
    struct Theirs;

    #[async_trait]
    impl Plugin for Mine {
        fn name(&self) -> &'static str {
            "mine"
        }
    }

    #[async_trait]
    impl Plugin for Theirs {
        fn name(&self) -> &'static str {
            "theirs"
        }
    }

    let config = BrowserConfig::builder()
        .plugins(
            PluginSet::new()
                .with(Theirs)
                .expect("register plugin in PluginSet"),
        )
        .build()
        .expect("a valid config");
    let mine = || {
        PluginSet::new()
            .with(Mine)
            .expect("register plugin in PluginSet")
    };
    assert_eq!(
        built(LaunchOptions::builder().browser_config(&config))
            .plugins
            .names(),
        ["theirs"]
    );
    for builder in [
        LaunchOptions::builder()
            .plugins(mine())
            .browser_config(&config),
        LaunchOptions::builder()
            .browser_config(&config)
            .plugins(mine()),
    ] {
        assert_eq!(built(builder).plugins.names(), ["mine"]);
    }
}

#[test]
fn the_single_settings_of_the_builder_win_over_the_configs_in_either_order() {
    let config = BrowserConfig::builder()
        .ad_block(true)
        .start_page("https://config.example/")
        .user_data_dir("/config/profile")
        .build()
        .expect("a valid config");
    let from_config = built(LaunchOptions::builder().browser_config(&config));
    assert!(from_config.ad_block);
    assert_eq!(from_config.url(), Some("https://config.example/"));
    assert_eq!(
        from_config.user_data_dir.as_deref(),
        Some(Path::new("/config/profile"))
    );

    let own = |builder: LaunchOptionsBuilder| {
        builder
            .ad_block(false)
            .url("https://own.example/")
            .user_data_dir("/own/profile")
    };
    for builder in [
        own(LaunchOptions::builder()).browser_config(&config),
        own(LaunchOptions::builder().browser_config(&config)),
    ] {
        let options = built(builder);
        assert!(!options.ad_block);
        assert_eq!(options.url(), Some("https://own.example/"));
        assert_eq!(
            options.user_data_dir.as_deref(),
            Some(Path::new("/own/profile"))
        );
    }
}

#[test]
fn an_unset_headless_follows_the_virtual_display_and_a_set_one_does_not() {
    let display = VirtualDisplay::default();
    let config = BrowserConfig::builder()
        .headless(true)
        .build()
        .expect("a valid config");
    assert_eq!(
        built(LaunchOptions::builder().virtual_display(display)).headless,
        Some(false)
    );
    // The config always says headless or headed, so the display only matters without one.
    for builder in [
        LaunchOptions::builder()
            .virtual_display(display)
            .browser_config(&config),
        LaunchOptions::builder()
            .browser_config(&config)
            .virtual_display(display),
    ] {
        assert_eq!(built(builder).headless, Some(true));
    }
    assert_eq!(
        built(
            LaunchOptions::builder()
                .headless(true)
                .virtual_display(display)
        )
        .headless,
        Some(true)
    );
}

#[test]
fn a_proxy_is_checked_as_python_checks_it_only_where_the_config_gave_it() {
    let bad = BrowserConfig::builder()
        .proxy("ftp://proxy.example:21")
        .build()
        .expect("a valid config");
    assert!(
        LaunchOptions::builder()
            .browser_config(&bad)
            .build()
            .is_err()
    );
    // The builder's proxy replaces the config's, and is read as the engine reads one.
    for builder in [
        LaunchOptions::builder()
            .proxy("ftp://own.example:21")
            .browser_config(&bad),
        LaunchOptions::builder()
            .browser_config(&bad)
            .proxy("ftp://own.example:21"),
    ] {
        let options = built(builder);
        assert_eq!(
            options.proxy.as_ref().map(Proxy::server),
            Some("ftp://own.example:21")
        );
    }
}

#[test]
fn the_port_and_the_timeout_of_the_builder_win_over_the_config() {
    let mut config = BrowserConfig::default();
    config.browser.debugging_port = Some(9333);
    config.browser.debugging_any_port = false;
    assert_eq!(
        built(LaunchOptions::builder().browser_config(&config)).debugging_port,
        9333
    );
    for builder in [
        LaunchOptions::builder()
            .debugging_port(9444)
            .browser_config(&config),
        LaunchOptions::builder()
            .browser_config(&config)
            .debugging_port(9444),
    ] {
        assert_eq!(built(builder).debugging_port, 9444);
    }
    assert_eq!(
        built(LaunchOptions::builder()).startup_timeout,
        DEFAULT_STARTUP_TIMEOUT
    );
    assert_eq!(
        built(LaunchOptions::builder().startup_timeout(Duration::from_secs(3))).startup_timeout,
        Duration::from_secs(3)
    );
}

#[test]
fn the_lists_of_both_layers_are_kept_the_configs_first() {
    let mut config = BrowserConfig::builder()
        .locale("fr_FR")
        .extension_dir("/ext/one, /ext/two")
        .build()
        .expect("a valid config");
    config.browser.chromium.disable_features = vec!["FromConfig".to_owned()];
    let options = built(
        LaunchOptions::builder()
            .disable_features(["FromBuilder"])
            .extension("/ext/three")
            .browser_config(&config)
            .preference("intl.accept_languages", "xx"),
    );
    assert_eq!(options.disable_features, ["FromConfig", "FromBuilder"]);
    assert_eq!(
        options.extensions,
        ["/ext/one", "/ext/two", "/ext/three"].map(PathBuf::from)
    );
    // The preference the config's locale implies yields to the one the builder sets.
    assert_eq!(options.prefs["intl.accept_languages"], "xx");
    assert_eq!(options.lang.as_deref(), Some("fr-FR"));
}

#[test]
fn default_options_are_the_ones_nothing_was_set_for() {
    let profile = Path::new("/tmp/profile");
    assert_eq!(
        LaunchOptions::default().browser_args(profile),
        built(LaunchOptions::builder()).browser_args(profile)
    );
}

#[test]
fn builder_launch_settings_timezone_geolocation_platform() {
    let options = built(
        LaunchOptions::builder()
            .timezone("America/New_York")
            .geolocation(40.7128, -74.0060, Some(50.0))
            .platform("Win32"),
    );
    assert_eq!(options.timezone(), Some("America/New_York"));
    assert_eq!(options.geolocation(), Some((40.7128, -74.0060, Some(50.0))));
    assert_eq!(options.platform(), Some("Win32"));
}

#[test]
fn browser_config_bridges_timezone_geolocation_platform_to_launch_options() {
    let config = BrowserConfig::builder()
        .timezone("Europe/London")
        .geolocation(51.5074, -0.1278, None)
        .platform("MacIntel")
        .build()
        .expect("a valid config");
    assert_eq!(config.timezone(), Some("Europe/London"));
    assert_eq!(config.geolocation(), Some((51.5074, -0.1278, None)));
    assert_eq!(config.platform(), Some("MacIntel"));

    let options = built(LaunchOptions::builder().browser_config(&config));
    assert_eq!(options.timezone(), Some("Europe/London"));
    assert_eq!(options.geolocation(), Some((51.5074, -0.1278, None)));
    assert_eq!(options.platform(), Some("MacIntel"));

    // Builder setting wins over config
    let override_options = built(
        LaunchOptions::builder()
            .browser_config(&config)
            .timezone("Asia/Tokyo")
            .platform("Linux x86_64"),
    );
    assert_eq!(override_options.timezone(), Some("Asia/Tokyo"));
    assert_eq!(
        override_options.geolocation(),
        Some((51.5074, -0.1278, None))
    );
    assert_eq!(override_options.platform(), Some("Linux x86_64"));
}
#[test]
fn multi_browser_kind_maps_to_browser_source_and_rejects_conflicts() {
    for kind in [
        BrowserKind::Edge,
        BrowserKind::Brave,
        BrowserKind::Opera,
        BrowserKind::Vivaldi,
        BrowserKind::Comet,
        BrowserKind::ChromeForTesting,
        BrowserKind::ChromeHeadlessShell,
    ] {
        let from_builder = built(LaunchOptions::builder().browser(kind));
        assert_eq!(from_builder.source, BrowserSource::Kind(kind), "{kind}");
        let config = BrowserConfig::builder()
            .browser(kind)
            .build()
            .expect("valid config");
        let from_config = built(LaunchOptions::builder().browser_config(&config));
        assert_eq!(from_config.source, BrowserSource::Kind(kind), "{kind}");
    }
    assert!(
        LaunchOptions::builder()
            .browser(BrowserKind::Firefox)
            .build()
            .is_err()
    );
    assert!(
        LaunchOptions::builder()
            .browser(BrowserKind::Edge)
            .executable_path("/opt/edge")
            .build()
            .is_err()
    );
    assert!(
        LaunchOptions::builder()
            .browser(BrowserKind::Edge)
            .use_chromium(true)
            .build()
            .is_err()
    );
    assert!(
        LaunchOptions::builder()
            .browser(BrowserKind::Chromium)
            .use_chromium(true)
            .build()
            .is_ok()
    );
}

#[test]
fn crx_and_zip_extension_archives_unpack_if_missing_and_enable_debugging() {
    use crate::base::extensions::SBASE_EXT_BYTES;
    use crate::base::options::ExtensionArchive;

    let tmp = tempfile::tempdir().expect("tempdir");
    let zip_path = tmp.path().join("sbase.zip");
    std::fs::write(&zip_path, SBASE_EXT_BYTES).expect("write zip");

    let crx_path = tmp.path().join("sbase.crx");
    let mut crx = Vec::new();
    crx.extend_from_slice(b"Cr24");
    crx.extend_from_slice(&3u32.to_le_bytes());
    crx.extend_from_slice(&4u32.to_le_bytes());
    crx.extend_from_slice(b"hdr!");
    crx.extend_from_slice(SBASE_EXT_BYTES);
    std::fs::write(&crx_path, &crx).expect("write crx3");

    let zip_archive = ExtensionArchive::try_new(&zip_path).expect("valid zip archive");
    let crx_archive = ExtensionArchive::try_new(&crx_path).expect("valid crx archive");
    let options = built(
        LaunchOptions::builder()
            .extension_archive(zip_archive.clone())
            .extension_archive(crx_archive.clone()),
    );
    let args = options.browser_args(tmp.path());
    assert!(
        args.iter()
            .any(|arg| arg == "--enable-unsafe-extension-debugging"),
        "{args:?}"
    );

    let unpacked = super::unpack_extension_archives(&[zip_archive, crx_archive], tmp.path())
        .expect("unpacks zip and crx3");
    assert_eq!(unpacked.len(), 2);
    for dir in &unpacked {
        assert!(dir.join("manifest.json").is_file(), "{}", dir.display());
    }
    // Re-running with manifest.json already present skips re-extracting.
    let marker = unpacked[0].join("keep.txt");
    std::fs::write(&marker, "cached").expect("write marker");
    let again = super::unpack_extension_archives(
        &[ExtensionArchive::try_new(&zip_path).expect("valid zip archive")],
        tmp.path(),
    )
    .expect("reuses extracted dir");
    assert_eq!(again[0], unpacked[0]);
    assert!(marker.is_file());

    // Updating the archive contents in a reused user_data_dir re-extracts cleanly.
    let mut updated_zip = SBASE_EXT_BYTES.to_vec();
    updated_zip.extend_from_slice(b"trailing-comment");
    std::fs::write(&zip_path, &updated_zip).expect("write updated zip");
    let refreshed = super::unpack_extension_archives(
        &[ExtensionArchive::try_new(&zip_path).expect("valid updated zip")],
        tmp.path(),
    )
    .expect("re-extracts updated archive");
    assert_eq!(refreshed[0], unpacked[0]);
    assert!(refreshed[0].join("manifest.json").is_file());
    assert!(
        !marker.exists(),
        "stale file from prior extraction should be removed when archive changes"
    );

    assert!(super::crx_zip_payload(b"Cr24\x09\x00\x00\x00").is_err());
}

#[test]
fn proxy_preset_and_tls_spki_flags_reach_cdp_browser_args_without_disabling_cors() {
    const PIN: &str = "t2sJQ4rqUevn3Ir3aKFKIpIOa0RlORxdTyFlaUSVykU=";
    let options = built(
        LaunchOptions::builder()
            .proxy_preset(crate::base::options::ProxyPreset::Proxyman)
            .trusted_ca_spki(PIN)
            .allow_insecure_certs(),
    );
    assert!(options.accept_insecure_certs);
    let args = options.browser_args(Path::new("/tmp/profile"));
    assert!(
        args.contains(&"--proxy-server=127.0.0.1:9090".to_owned()),
        "{args:?}"
    );
    assert!(
        args.contains(&"--proxy-bypass-list=<-loopback>".to_owned()),
        "{args:?}"
    );
    assert!(
        args.contains(&format!("--ignore-certificate-errors-spki-list={PIN}")),
        "{args:?}"
    );
    assert!(
        args.contains(&"--ignore-certificate-errors".to_owned()),
        "{args:?}"
    );
    assert!(
        !args.contains(&"--disable-web-security".to_owned()),
        "{args:?}"
    );
}

#[test]
fn browser_config_bridges_proxy_preset_and_tls_to_launch_options() {
    const PIN: &str = "t2sJQ4rqUevn3Ir3aKFKIpIOa0RlORxdTyFlaUSVykU=";
    let config = BrowserConfig::builder()
        .proxy_preset(crate::base::options::ProxyPreset::Zap)
        .trusted_ca_spki(PIN)
        .allow_insecure_certs()
        .build()
        .expect("valid config");
    let options = built(LaunchOptions::builder().browser_config(&config));
    let args = options.browser_args(Path::new("/tmp/profile"));
    assert!(
        args.contains(&"--proxy-server=127.0.0.1:8080".to_owned()),
        "{args:?}"
    );
    assert!(
        args.contains(&"--proxy-bypass-list=<-loopback>".to_owned()),
        "{args:?}"
    );
    assert!(
        args.contains(&format!("--ignore-certificate-errors-spki-list={PIN}")),
        "{args:?}"
    );
    assert!(
        args.contains(&"--ignore-certificate-errors".to_owned()),
        "{args:?}"
    );
    assert!(
        !args.contains(&"--disable-web-security".to_owned()),
        "{args:?}"
    );
}
