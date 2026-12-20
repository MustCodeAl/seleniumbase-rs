//! Compile-time pins: the public handles are `Send + Sync`, so they cross
//! `tokio::spawn` and thread boundaries (C-SEND-SYNC, M-TYPES-SEND), and the
//! two main types print through `Debug` (C-DEBUG).

use std::fmt::Debug;

fn assert_send_sync<T: Send + Sync>() {}

fn assert_debug<T: Debug>() {}

const _: fn() = || {
    assert_send_sync::<seleniumbase_rs::BaseCase>();
    assert_send_sync::<seleniumbase_rs::BrowserSession>();
    assert_send_sync::<seleniumbase_rs::BrowserKind>();
    assert_send_sync::<seleniumbase_rs::Proxy>();
    assert_send_sync::<seleniumbase_rs::CdpNode>();
    assert_send_sync::<seleniumbase_rs::sb_cdp::Browser>();
    assert_send_sync::<seleniumbase_rs::sb_cdp::Page>();
    assert_send_sync::<seleniumbase_rs::sb_cdp::Locator>();
    assert_send_sync::<seleniumbase_rs::utils::selectors::Selector>();
    assert_send_sync::<seleniumbase_rs::utils::selectors::SelectorRef<'static>>();
    assert_send_sync::<seleniumbase_rs::sb_cdp::BrowserPool>();
    assert_send_sync::<seleniumbase_rs::sb_cdp::Lease>();
    assert_send_sync::<seleniumbase_rs::sb_cdp::Cookies>();
    assert_send_sync::<seleniumbase_rs::api::run_settings::RunSettings>();
    assert_debug::<seleniumbase_rs::BaseCase>();
    assert_debug::<seleniumbase_rs::BrowserSession>();
    assert_debug::<seleniumbase_rs::Proxy>();
    assert_debug::<seleniumbase_rs::CdpNode>();
};

#[cfg(feature = "webdriver")]
const _: fn() = || {
    assert_send_sync::<seleniumbase_rs::WebDriverBidiPolicyHandle>();
    assert_debug::<seleniumbase_rs::WebDriverBidiPolicyHandle>();
};

#[test]
fn the_public_handles_are_send_and_sync() {
    let config = seleniumbase_rs::BrowserConfig::default();
    let selector = seleniumbase_rs::utils::selectors::Selector::css("#submit");
    let (sent_config, sent_selector) = std::thread::spawn(move || (config, selector))
        .join()
        .expect("worker thread returns Send types");
    assert_eq!(sent_selector.as_str(), "#submit");
    assert_eq!(
        sent_config.browser.kind,
        seleniumbase_rs::Browser::default()
    );
}

#[cfg(feature = "testing")]
const _: fn() = || {
    assert_send_sync::<seleniumbase_rs::testing::Sb>();
    assert_send_sync::<seleniumbase_rs::testing::SbCdp>();
};

#[cfg(feature = "testing")]
#[test]
fn the_fixtures_are_send_and_sync() {
    let settings = seleniumbase_rs::Settings::default();
    let sb = seleniumbase_rs::testing::Sb::new(settings.clone());
    let cdp = seleniumbase_rs::testing::SbCdp::new(settings);
    let (sb_debug, cdp_debug) = std::thread::spawn(move || (format!("{sb:?}"), format!("{cdp:?}")))
        .join()
        .expect("worker thread inspects fixtures");
    assert!(sb_debug.starts_with("Sb {"), "{sb_debug}");
    assert!(cdp_debug.starts_with("SbCdp {"), "{cdp_debug}");
}

#[test]
fn the_main_types_have_debug() {
    let err = seleniumbase_rs::SeleniumBaseError::cdp_driver("disconnected");
    let config = seleniumbase_rs::BrowserConfig::default();
    assert!(format!("{err:?}").contains("disconnected"));
    assert!(format!("{config:?}").contains("BrowserConfig"));
}

#[test]
fn the_choice_enums_are_map_keys() {
    let mut seen = std::collections::HashSet::new();
    seen.insert(seleniumbase_rs::Browser::default());
    seen.insert(seleniumbase_rs::Browser::default());
    assert_eq!(seen.len(), 1);
    let mut modes = std::collections::HashSet::new();
    modes.insert(seleniumbase_rs::DriverMode::default());
    assert_eq!(modes.len(), 1);
}
