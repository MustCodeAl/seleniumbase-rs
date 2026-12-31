//! How a session ends and starts over: `reconnect`, `quit`, giving a reused
//! browser back, and the cleanup when a session is dropped.

use std::time::Duration;

use crate::base::config::BrowserConfig;
use crate::base::devtools::CdpClient;
use crate::base::virtual_display::XvfbProcess;
use crate::browser::proxy_auth;
use crate::error::SeleniumBaseError;

use super::browser_session::BrowserSession;
use super::emulation::{ad_block_commands, launch_emulation_commands, mobile_commands};
use super::launch::{connect_debugger, connect_driver};

impl BrowserSession {
    /// [`reconnect`](Self::reconnect) for a direct CDP attachment: the old
    /// attachment is let go, its sessions detached with the app left running,
    /// and the endpoint of `config` is attached to again. The browser is the
    /// app's and there is no driver, so nothing is ever launched.
    ///
    /// A reconnect that fails leaves the session without a page, as a
    /// WebDriver reconnect that fails leaves it without a driver.
    pub(super) async fn reconnect_cdp(
        &mut self,
        config: &BrowserConfig,
    ) -> Result<(), SeleniumBaseError> {
        if config.cdp_url.is_none() && !config.cdp_discovery {
            return Err(SeleniumBaseError::invalid_config(
                "a direct CDP attachment reconnects to the endpoint of its configuration: \
                     set cdp_url or cdp_discovery",
            ));
        }
        // The old window is let go first, so the plugins hear it close before
        // the new attachment starts and no window is prepared twice.
        if let Some(page) = self.external_page.take() {
            page.close_browser().await?;
        }
        let fresh = Self::connect_cdp(config).await?;
        self.external_page.set(fresh.external_page.take());
        self.leave_frames();

        Ok(())
    }

    /// [`reconnect`](Self::reconnect) without running plugin hooks.
    pub(super) async fn reconnect_plain(
        &mut self,
        config: &BrowserConfig,
    ) -> Result<(), SeleniumBaseError> {
        // Worked out before anything is torn down, so a bad list leaves the
        // session as it was.
        let ad_block = ad_block_commands(config)?;
        proxy_auth::login_for(config)?;
        if let Some(sidecar) = self.proxy_login.take() {
            sidecar.close().await;
        }
        // In undetected (UC) mode on a Chromium session that reported a
        // DevTools `debuggerAddress`, detach WebDriver without closing Chrome
        // and re-attach a fresh WebDriver session to the same running browser
        // so the current page, cookies, and form state survive `reconnect()`.
        let uc_reattach = if config.is_uc_enabled() && config.browser.kind.is_chromium_based() {
            self.driver.as_ref().and_then(|driver| {
                let caps = serde_json::to_value(driver.handle().capabilities())
                    .unwrap_or(serde_json::Value::Null);
                let addr = proxy_auth::debugger_address(&caps)?;
                let server_url = driver.handle().server_url().to_string();
                Some((server_url, addr))
            })
        } else {
            None
        };

        if let Some((driver_url, debugger_addr)) = uc_reattach {
            // Re-attaching creates a fresh WebDriver session id; discard any
            // reuse lease so Drop never returns a leaked session id to the pool.
            if let Some(lease) = self.reuse.take() {
                lease.discard();
            }
            if let Some(driver) = self.driver.take() {
                if self.attached_debugger {
                    // Already attached via debuggerAddress: deleting the
                    // session detaches chromedriver without closing Chrome.
                    if let Err(error) = driver.quit().await {
                        tracing::debug!(%error, "failed to detach debugger session before UC reattach");
                    }
                } else {
                    // Initial session launched by chromedriver: leaking avoids
                    // sending DELETE /session which would terminate Chrome.
                    let _ = driver.leak();
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            let driver = connect_debugger(config, &driver_url, &debugger_addr).await?;
            self.driver = Some(driver);
            self.attached_debugger = true;
        } else {
            let was_attached = self.attached_debugger;
            self.attached_debugger = false;
            // Discard any reuse lease BEFORE quitting so a failed quit() on a
            // crashed browser never returns a dead session to the reuse pool.
            if let Some(lease) = self.reuse.take() {
                lease.discard();
            }
            if let Some(driver) = self.driver.take() {
                if was_attached
                    && let Err(error) = CdpClient::new(&driver)
                        .execute("Browser.close", serde_json::json!({}))
                        .await
                {
                    tracing::debug!(%error, "failed to close attached CDP browser before reconnecting");
                }
                if let Err(error) = driver.quit().await {
                    tracing::debug!(%error, "failed to quit previous WebDriver session before reconnecting");
                }
            }
            if let Some(mut previous) = self.driver_process.take() {
                previous.kill();
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            let display = self.virtual_display.as_ref().map(XvfbProcess::display);
            let (driver, process) = connect_driver(config, display).await?;
            self.driver = Some(driver);
            self.driver_process = process;
        }
        self.invalidate_direct_ws();
        self.direct_ws_supported.store(
            config.browser.kind.is_chromium_based() && self.driver.is_some(),
            std::sync::atomic::Ordering::Relaxed,
        );
        self.cdp = if config.is_cdp_enabled() {
            self.driver.as_ref().map(CdpClient::new)
        } else {
            None
        };
        self.ad_block = ad_block;
        self.mobile = mobile_commands(config);
        self.emulation = launch_emulation_commands(config);
        self.begin_proxy_login(config).await?;
        self.initialize_mode(config).await?;
        Ok(())
    }
}

/// `set_network_throttle` against the mock WebDriver in `webdriver_support` (no
/// browser): which DevTools commands a session sends, in which modes, and what
/// it answers when it cannot send them.
#[cfg(test)]
mod network_throttle_tests {
    use crate::error::ErrorKind;
    use std::time::Duration;

    use serde_json::{Value, json};

    use super::*;
    use crate::base::config::DriverMode;
    use crate::base::options::NetworkThrottle;
    use crate::common::webdriver_mock::{MockWebDriver, Reply};
    use crate::sb_cdp::Browser;

    fn slow() -> NetworkThrottle {
        NetworkThrottle {
            offline: false,
            latency: Duration::from_millis(400),
            download: Some(200_000),
            upload: Some(94_000),
        }
    }

    fn slow_params() -> Value {
        json!({
            "offline": false,
            "latency": 400,
            "downloadThroughput": 200_000,
            "uploadThroughput": 94_000,
        })
    }

    fn driver_of(browser_name: &str) -> MockWebDriver {
        MockWebDriver::start(json!({ "browserName": browser_name }), |_| {
            Reply::Value(json!({}))
        })
    }

    fn config_for(driver: &MockWebDriver) -> BrowserConfig {
        let mut config = BrowserConfig::builder()
            .webdriver_url(driver.url())
            .build()
            .expect("a valid config");
        config.session.auto_start_driver = false;
        config
    }

    fn devtools_commands(driver: &MockWebDriver) -> Vec<Value> {
        driver
            .requests("/goog/cdp/execute")
            .into_iter()
            .map(|request| request.body)
            .collect()
    }

    #[tokio::test]
    async fn plain_webdriver_mode_throttles_through_the_drivers_devtools_channel() {
        let driver = driver_of("chrome");
        let config = config_for(&driver)
            .into_builder()
            .mode(DriverMode::WebDriver)
            .build()
            .expect("a valid config");
        let mut session = BrowserSession::connect(config).await.expect("connects");

        session
            .set_network_throttle(&slow())
            .await
            .expect("the commands are sent without CDP mode");

        assert_eq!(
            devtools_commands(&driver),
            [
                json!({ "cmd": "Network.enable", "params": {} }),
                json!({ "cmd": "Network.emulateNetworkConditions", "params": slow_params() }),
            ]
        );
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn the_cdp_mode_sends_the_same_command() {
        let driver = driver_of("chrome");
        let config = config_for(&driver)
            .into_builder()
            .mode(DriverMode::Cdp)
            .build()
            .expect("a valid config");
        let mut session = BrowserSession::connect(config).await.expect("connects");

        session
            .set_network_throttle(&slow())
            .await
            .expect("the commands are sent");

        let emulated: Vec<_> = devtools_commands(&driver)
            .into_iter()
            .filter(|command| command["cmd"] == "Network.emulateNetworkConditions")
            .collect();
        assert_eq!(
            emulated,
            [json!({ "cmd": "Network.emulateNetworkConditions", "params": slow_params() })]
        );
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn every_chromium_driver_is_sent_the_commands() {
        for browser_name in ["chrome", "msedge", "chromium"] {
            let driver = driver_of(browser_name);
            let mut session = BrowserSession::connect(config_for(&driver))
                .await
                .expect("connects");

            session
                .set_network_throttle(&NetworkThrottle::default())
                .await
                .unwrap_or_else(|error| panic!("{browser_name}: {error:?}"));

            assert_eq!(devtools_commands(&driver).len(), 2, "{browser_name}");
            session.quit().await.expect("quits");
        }
    }

    #[tokio::test]
    async fn a_command_the_browser_refuses_is_a_cdp_driver_error() {
        let driver = MockWebDriver::start(json!({ "browserName": "chrome" }), |request| {
            if request.path == "/goog/cdp/execute"
                && request.body["cmd"] == "Network.emulateNetworkConditions"
            {
                Reply::Error(500, "unknown error")
            } else {
                Reply::Value(json!({}))
            }
        });
        let mut session = BrowserSession::connect(config_for(&driver))
            .await
            .expect("connects");

        let error = session
            .set_network_throttle(&slow())
            .await
            .expect_err("the browser refuses");

        assert!(matches!(error.kind(), ErrorKind::CdpDriver(_)), "{error:?}");
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn a_browser_without_a_devtools_channel_is_refused_by_name_and_sent_nothing() {
        for browser_name in ["firefox", "Safari", "internet explorer"] {
            let driver = driver_of(browser_name);
            let mut session = BrowserSession::connect(config_for(&driver))
                .await
                .expect("connects");

            let error = session
                .set_network_throttle(&slow())
                .await
                .expect_err("no DevTools channel");

            assert!(
                matches!(error.kind(), ErrorKind::Unsupported(reason) if reason.contains(browser_name)),
                "{browser_name}: {error:?}"
            );
            assert!(devtools_commands(&driver).is_empty(), "{browser_name}");
            session.quit().await.expect("quits");
        }
    }

    #[tokio::test]
    async fn a_direct_attachment_throttles_its_own_tab() {
        let (browser, mock) = Browser::new_mocked();
        let page = browser.default_page().await.expect("a page on the mock");
        let session = BrowserSession::disconnected();
        session.external_page.set(Some(page));

        session
            .set_network_throttle(&slow())
            .await
            .expect("the tab takes it");

        let sent: Vec<_> = mock
            .calls()
            .into_iter()
            .filter(|call| call.method.starts_with("Network."))
            .map(|call| (call.method, call.params))
            .collect();
        assert_eq!(
            sent,
            [
                ("Network.enable".to_owned(), json!({})),
                ("Network.emulateNetworkConditions".to_owned(), slow_params()),
            ]
        );
    }

    #[tokio::test]
    async fn a_session_that_is_not_connected_is_not_started() {
        let session = BrowserSession::disconnected();

        let error = session
            .set_network_throttle(&slow())
            .await
            .expect_err("no session");

        assert!(
            matches!(error.kind(), ErrorKind::SessionNotStarted),
            "{error:?}"
        );
    }
}

#[cfg(test)]
mod ad_block_tests {
    use crate::error::ErrorKind;
    use serde_json::{Value, json};

    use super::test_support::{config_for, devtools_commands};
    use super::*;
    use crate::base::ad_block_list::{AdBlockList, MAX_URL_PATTERNS};
    use crate::base::config::Browser;
    use crate::common::webdriver_mock::{MockWebDriver, Reply};

    const CHROMIUM: [Browser; 9] = [
        Browser::Chrome,
        Browser::Chromium,
        Browser::Edge,
        Browser::Brave,
        Browser::Comet,
        Browser::Opera,
        Browser::Vivaldi,
        Browser::ChromeForTesting,
        Browser::ChromeHeadlessShell,
    ];

    fn own_list() -> AdBlockList {
        AdBlockList::from_hosts(["tracker.example.net", "ads.example.com"])
            .expect("AdBlockList::from_hosts should succeed")
    }

    fn own_patterns() -> Value {
        json!([
            "*://ads.example.com/*",
            "*://*.ads.example.com/*",
            "*://tracker.example.net/*",
            "*://*.tracker.example.net/*",
        ])
    }

    fn driver() -> MockWebDriver {
        MockWebDriver::start(json!({}), |_| Reply::Value(json!({})))
    }

    #[test]
    fn nothing_is_sent_while_ad_blocking_is_off() {
        assert!(
            ad_block_commands(&BrowserConfig::default())
                .expect("ad block commands should succeed")
                .is_empty()
        );

        let mut config = BrowserConfig::builder()
            .ad_block_list(own_list())
            .build()
            .expect("a valid config");
        config.browser.ad_block = false;
        assert!(
            ad_block_commands(&config)
                .expect("ad block commands should succeed")
                .is_empty()
        );
    }

    #[test]
    fn the_builtin_list_goes_to_the_browser_after_network_enable() {
        let commands = ad_block_commands(
            &BrowserConfig::builder()
                .ad_block(true)
                .build()
                .expect("a valid config"),
        )
        .expect("ad block commands should succeed");

        let patterns = AdBlockList::builtin()
            .bounded_url_patterns()
            .expect("bounded url patterns should succeed");
        assert_eq!(
            commands,
            [
                ("Network.enable", json!({})),
                ("Network.setBlockedURLs", json!({ "urls": patterns })),
            ]
        );
        let urls = commands[1].1["urls"]
            .as_array()
            .expect("JSON value should be an array");
        assert!(urls.contains(&json!("*://doubleclick.net/*")));
        assert!(urls.contains(&json!("*://*.doubleclick.net/*")));
    }

    #[test]
    fn a_list_of_the_callers_own_is_sent_in_place_of_the_builtin_one() {
        let config = BrowserConfig::builder()
            .ad_block_list(own_list())
            .build()
            .expect("a valid config");
        let commands = ad_block_commands(&config).expect("ad block commands should succeed");

        assert_eq!(
            commands,
            [
                ("Network.enable", json!({})),
                ("Network.setBlockedURLs", json!({ "urls": own_patterns() })),
            ]
        );
    }

    #[test]
    fn an_empty_list_of_the_callers_own_sends_nothing() {
        let config = BrowserConfig::builder()
            .ad_block_list(AdBlockList::new())
            .build()
            .expect("a valid config");
        assert!(
            ad_block_commands(&config)
                .expect("ad block commands should succeed")
                .is_empty()
        );
    }

    #[test]
    fn every_chromium_browser_is_sent_the_block_and_the_others_nothing() {
        for browser in CHROMIUM {
            let config = BrowserConfig::builder()
                .browser(browser)
                .ad_block(true)
                .build()
                .expect("a valid config");
            assert_eq!(
                ad_block_commands(&config)
                    .expect("ad block commands should succeed")
                    .len(),
                2,
                "{browser}"
            );
        }
        for browser in [Browser::Firefox, Browser::Safari, Browser::InternetExplorer] {
            let config = BrowserConfig::builder()
                .browser(browser)
                .ad_block(true)
                .build()
                .expect("a valid config");
            assert!(
                ad_block_commands(&config)
                    .expect("ad block commands should succeed")
                    .is_empty(),
                "{browser}"
            );
        }
    }

    #[test]
    fn a_list_too_long_for_the_browser_is_refused() {
        let hosts: Vec<String> = (0..=MAX_URL_PATTERNS / 2)
            .map(|i| format!("host{i}.com"))
            .collect();
        let config = BrowserConfig::builder()
            .ad_block_list(
                AdBlockList::from_hosts(hosts).expect("AdBlockList::from_hosts should succeed"),
            )
            .build()
            .expect("a valid config");
        assert!(matches!(
            ad_block_commands(&config).map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::InvalidConfig(_))
        ));
    }

    #[tokio::test]
    async fn a_chromium_session_sends_the_two_commands_once_it_is_connected() {
        let driver = driver();
        let config = config_for(&driver)
            .into_builder()
            .ad_block_list(own_list())
            .build()
            .expect("a valid config");

        let mut session = BrowserSession::connect(config).await.expect("connects");

        assert_eq!(
            devtools_commands(&driver),
            [
                json!({ "cmd": "Network.enable", "params": {} }),
                json!({ "cmd": "Network.setBlockedURLs", "params": { "urls": own_patterns() } }),
            ]
        );
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn a_session_that_does_not_block_ads_sends_no_devtools_command() {
        let driver = driver();

        let mut session = BrowserSession::connect(config_for(&driver))
            .await
            .expect("connects");

        assert!(devtools_commands(&driver).is_empty());
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn a_browser_without_a_devtools_channel_is_sent_nothing() {
        let driver = driver();
        let config = config_for(&driver)
            .into_builder()
            .browser(Browser::Firefox)
            .ad_block(true)
            .build()
            .expect("a valid config");

        let mut session = BrowserSession::connect(config).await.expect("connects");

        assert!(devtools_commands(&driver).is_empty());
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn the_builtin_list_is_sent_when_no_list_of_ones_own_is_set() {
        let driver = driver();
        let config = config_for(&driver)
            .into_builder()
            .ad_block(true)
            .build()
            .expect("a valid config");

        let mut session = BrowserSession::connect(config).await.expect("connects");

        let sent = devtools_commands(&driver);
        let patterns = AdBlockList::builtin()
            .bounded_url_patterns()
            .expect("bounded url patterns should succeed");
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert_eq!(sent[1]["params"], json!({ "urls": patterns }));
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn a_reconnected_session_blocks_again() {
        let driver = driver();
        let config = config_for(&driver)
            .into_builder()
            .ad_block_list(own_list())
            .build()
            .expect("a valid config");
        let mut session = BrowserSession::connect(config.clone())
            .await
            .expect("connects");

        session.reconnect(&config).await.expect("reconnects");

        assert_eq!(devtools_commands(&driver).len(), 4);
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn a_window_reached_some_other_way_can_be_blocked_with_apply_ad_block() {
        let driver = driver();
        let config = config_for(&driver)
            .into_builder()
            .ad_block_list(own_list())
            .build()
            .expect("a valid config");
        let mut session = BrowserSession::connect(config).await.expect("connects");

        session.apply_ad_block().await.expect("blocks again");

        assert_eq!(devtools_commands(&driver).len(), 4);
        session.quit().await.expect("quits");
    }

    fn window_driver() -> MockWebDriver {
        MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/window/new") => Reply::Value(json!({ "handle": "w2", "type": "tab" })),
                ("POST", "/window") => Reply::Value(Value::Null),
                _ => Reply::Value(json!({})),
            }
        })
    }

    #[tokio::test]
    async fn each_window_the_session_switches_to_is_blocked_too() {
        let driver = window_driver();
        let config = config_for(&driver)
            .into_builder()
            .ad_block_list(own_list())
            .build()
            .expect("a valid config");
        let mut session = BrowserSession::connect(config).await.expect("connects");
        assert_eq!(devtools_commands(&driver).len(), 2, "the first window");

        session.switch_to_new_window().await.expect("a new window");
        assert_eq!(devtools_commands(&driver).len(), 4, "the new window");

        session.switch_to_window("w2").await.expect("a switch");
        let sent = devtools_commands(&driver);
        assert_eq!(sent.len(), 6, "the window switched to");
        assert_eq!(sent[4], sent[0]);
        assert_eq!(sent[5], sent[1]);
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn switching_windows_sends_nothing_when_no_ads_are_blocked() {
        let driver = window_driver();
        let mut session = BrowserSession::connect(config_for(&driver))
            .await
            .expect("connects");

        session.switch_to_new_window().await.expect("a new window");
        session.switch_to_window("w2").await.expect("a switch");

        assert!(devtools_commands(&driver).is_empty());
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn a_browser_that_refuses_the_block_fails_the_connection() {
        let driver = MockWebDriver::start(json!({}), |request| {
            if request.path == "/goog/cdp/execute" {
                Reply::Error(500, "unknown error")
            } else {
                Reply::Value(json!({}))
            }
        });
        let config = config_for(&driver)
            .into_builder()
            .ad_block(true)
            .build()
            .expect("a valid config");

        let connected = BrowserSession::connect(config).await;

        assert!(
            matches!(
                connected.as_ref().map_err(SeleniumBaseError::kind),
                Err(ErrorKind::CdpDriver(_))
            ),
            "a block that is not in place must not look like one that is"
        );
    }

    #[tokio::test]
    async fn a_list_too_long_is_refused_before_a_browser_is_asked_for() {
        let driver = driver();
        let hosts: Vec<String> = (0..=MAX_URL_PATTERNS / 2)
            .map(|i| format!("host{i}.com"))
            .collect();
        let config = config_for(&driver)
            .into_builder()
            .ad_block_list(
                AdBlockList::from_hosts(hosts).expect("AdBlockList::from_hosts should succeed"),
            )
            .build()
            .expect("a valid config");

        let connected = BrowserSession::connect(config).await;

        assert!(matches!(
            connected.as_ref().map_err(SeleniumBaseError::kind),
            Err(ErrorKind::InvalidConfig(_))
        ));
        assert!(
            driver.requests("/session").is_empty(),
            "no session was opened for a configuration that cannot work"
        );
    }
}

#[cfg(test)]
mod test_support {
    use serde_json::Value;

    use super::BrowserConfig;
    use crate::common::webdriver_mock::MockWebDriver;

    pub(super) fn config_for(driver: &MockWebDriver) -> BrowserConfig {
        let mut config = BrowserConfig::builder()
            .webdriver_url(driver.url())
            .build()
            .expect("a valid config");
        config.session.auto_start_driver = false;
        config
    }

    pub(super) fn devtools_commands(driver: &MockWebDriver) -> Vec<Value> {
        driver
            .requests("/goog/cdp/execute")
            .into_iter()
            .map(|request| request.body)
            .collect()
    }
}

#[cfg(test)]
mod mobile_tests {
    use serde_json::{Value, json};

    use super::test_support::{config_for, devtools_commands};
    use super::*;
    use crate::base::config::{Browser, DriverMode};
    use crate::base::options::{
        DeviceMetrics, default_mobile_user_agent, mobile_user_agent_for_major,
    };
    use crate::common::webdriver_mock::{MockWebDriver, Reply};

    fn driver() -> MockWebDriver {
        MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/window/new") => Reply::Value(json!({ "handle": "w2", "type": "tab" })),
                ("POST", "/window") => Reply::Value(Value::Null),
                _ => Reply::Value(json!({})),
            }
        })
    }

    fn names(commands: &[Value]) -> Vec<&str> {
        commands
            .iter()
            .map(|command| {
                command["cmd"]
                    .as_str()
                    .expect("JSON value should be a string")
            })
            .collect()
    }

    #[test]
    fn only_the_undetected_mode_sends_the_phone_over_devtools() {
        let mobile = BrowserConfig::builder()
            .mobile(true)
            .build()
            .expect("a valid config");
        assert!(mobile_commands(&mobile).is_empty());
        assert!(
            mobile_commands(
                &BrowserConfig::builder()
                    .mode(DriverMode::Uc)
                    .build()
                    .expect("a valid config")
            )
            .is_empty()
        );

        let uc = mobile
            .clone()
            .into_builder()
            .mode(DriverMode::Uc)
            .build()
            .expect("a valid config");
        let commands = mobile_commands(&uc);
        assert_eq!(
            commands.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
            [
                "Emulation.setDeviceMetricsOverride",
                "Emulation.setTouchEmulationEnabled",
                "Emulation.setUserAgentOverride"
            ]
        );
        assert_eq!(
            commands[0].1,
            json!({ "width": 390, "height": 715, "deviceScaleFactor": 3.0, "mobile": true })
        );
        assert_eq!(commands[2].1["userAgent"], default_mobile_user_agent());

        // UC mobile DevTools override dynamically tracks the installed binary major.
        let dir = tempfile::tempdir().expect("create temp directory");
        let contents = dir.path().join("Google Chrome.app/Contents");
        std::fs::create_dir_all(contents.join("MacOS")).expect("create directory");
        std::fs::write(
            contents.join("Info.plist"),
            "<dict><key>CFBundleShortVersionString</key><string>165.0.9100.1</string></dict>",
        )
        .expect("write test file");
        let bin = contents.join("MacOS/Google Chrome");
        std::fs::write(&bin, b"").expect("write test file");
        let dynamic_uc = uc
            .clone()
            .into_builder()
            .browser_binary_path(&bin)
            .build()
            .expect("a valid config");
        let dynamic_commands = mobile_commands(&dynamic_uc);
        assert_eq!(
            dynamic_commands[2].1["userAgent"],
            mobile_user_agent_for_major(165)
        );

        let own = uc
            .into_builder()
            .device_metrics(DeviceMetrics::new(360, 640, 2.0))
            .user_agent("MyAgent/1.0")
            .build()
            .expect("a valid config");
        let commands = mobile_commands(&own);
        assert_eq!(commands[0].1["width"], 360);
        assert_eq!(commands[2].1["userAgent"], "MyAgent/1.0");
    }

    #[test]
    fn a_browser_that_is_not_chromium_is_sent_no_phone() {
        let firefox = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .mobile(true)
            .build()
            .expect("a valid config");
        assert!(mobile_commands(&firefox).is_empty());
    }

    #[tokio::test]
    async fn an_undetected_mobile_session_is_made_a_phone_and_each_new_window_too() {
        let driver = driver();
        let config = config_for(&driver)
            .into_builder()
            .mode(DriverMode::Uc)
            .mobile(true)
            .build()
            .expect("a valid config");
        let mut session = match BrowserSession::connect(config).await {
            Ok(session) => session,
            Err(error) => panic!("connects: {error}"),
        };
        let first = devtools_commands(&driver);
        let phone: Vec<&str> = names(&first)
            .into_iter()
            .filter(|name| name.starts_with("Emulation."))
            .collect();
        assert_eq!(
            phone,
            [
                "Emulation.setDeviceMetricsOverride",
                "Emulation.setTouchEmulationEnabled",
                "Emulation.setUserAgentOverride"
            ],
            "{first:?}"
        );

        let before = first.len();
        session.switch_to_new_window().await.expect("a new window");
        let after = devtools_commands(&driver);
        assert_eq!(after.len(), before + 3, "{after:?}");
        assert_eq!(names(&after)[before], "Emulation.setDeviceMetricsOverride");

        session.switch_to_window("w2").await.expect("a switch");
        assert_eq!(devtools_commands(&driver).len(), before + 6);
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn a_session_that_is_not_mobile_sends_no_emulation_command() {
        let driver = driver();
        let config = config_for(&driver)
            .into_builder()
            .mode(DriverMode::Uc)
            .build()
            .expect("a valid config");
        let mut session = BrowserSession::connect(config).await.expect("connects");
        let sent = devtools_commands(&driver);
        assert!(
            names(&sent)
                .iter()
                .all(|name| !name.starts_with("Emulation.setDeviceMetrics")),
            "{sent:?}"
        );
        session.quit().await.expect("quits");
    }

    #[test]
    fn launch_emulation_commands_follow_pythons_order() {
        let config = BrowserConfig::builder()
            .timezone("America/Chicago")
            .geolocation(41.8781, -87.6298, Some(25.0))
            .platform("Win32")
            .user_agent("CustomAgent/2.0")
            .locale("en-US")
            .build()
            .expect("a valid config");
        let commands = launch_emulation_commands(&config);
        assert_eq!(
            commands.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
            [
                "Emulation.setTimezoneOverride",
                "Emulation.setGeolocationOverride",
                "Emulation.setUserAgentOverride",
            ]
        );
        assert_eq!(commands[0].1, json!({ "timezoneId": "America/Chicago" }));
        assert_eq!(
            commands[1].1,
            json!({ "latitude": 41.8781, "longitude": -87.6298, "accuracy": 25.0 })
        );
        assert_eq!(
            commands[2].1,
            json!({
                "userAgent": "CustomAgent/2.0",
                "platform": "Win32",
                "acceptLanguage": "en-US",
            })
        );
    }

    #[test]
    fn launch_emulation_commands_empty_for_non_chromium() {
        let firefox = BrowserConfig::builder()
            .browser(Browser::Firefox)
            .timezone("America/Chicago")
            .geolocation(41.8781, -87.6298, None)
            .platform("Win32")
            .build()
            .expect("a valid config");
        assert!(launch_emulation_commands(&firefox).is_empty());
    }
}

#[cfg(test)]
mod elements_tests {
    use crate::error::ErrorKind;
    use serde_json::{Value, json};

    use super::*;
    use crate::base::config::BrowserConfig;
    use crate::base::selectors::{Selector, SelectorRef};
    use crate::common::webdriver_mock::{MockWebDriver, Reply, Seen, element};

    fn page() -> MockWebDriver {
        MockWebDriver::start(json!({}), |request: &Seen| {
            let asked = request.body["value"].as_str().unwrap_or_default();
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") if asked == "#a" || asked == "[id=\"a b\"]" => {
                    Reply::Value(element("e1"))
                }
                ("POST", "/elements") if asked == ".row" => {
                    Reply::Value(json!([element("r1"), element("r2")]))
                }
                ("POST", "/element") => Reply::Error(404, "no such element"),
                ("POST", "/elements") => Reply::Value(json!([])),
                ("GET", "/element/e1/name") => Reply::Value(json!("input")),
                ("GET", "/element/e1/text") => Reply::Value(json!("")),
                ("GET", "/element/e1/property/value") => Reply::Value(json!("typed")),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    async fn session(driver: &MockWebDriver) -> BrowserSession {
        let mut config = BrowserConfig::builder()
            .webdriver_url(driver.url())
            .build()
            .expect("a valid config");
        config.session.auto_start_driver = false;
        BrowserSession::connect(config).await.expect("connects")
    }

    #[tokio::test]
    async fn find_hands_back_an_element_named_by_its_selector() {
        let driver = page();
        let session = session(&driver).await;

        let found = session
            .find("#a")
            .await
            .expect("matching item should exist");

        assert_eq!(found.to_string(), "#a");
        assert_eq!(
            found
                .as_webdriver_element()
                .expect("as webdriver element should succeed")
                .element_id()
                .to_string(),
            "e1"
        );
        let rows = session
            .find_all(".row")
            .await
            .expect("find all should succeed");
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|row| row.to_string() == ".row"));
        assert!(
            session
                .find_all("#nothing")
                .await
                .expect("find all should succeed")
                .is_empty()
        );
        assert!(session.find("#nothing").await.is_err());
    }

    #[tokio::test]
    async fn the_kind_of_a_string_is_read_once_by_the_rules_of_every_method() {
        let driver = page();
        let session = session(&driver).await;

        session.find("//div").await.expect_err("find should fail");
        session
            .find("link=Home")
            .await
            .expect_err("find should fail");
        session
            .find(Selector::css("//not-xpath"))
            .await
            .expect_err("find should fail");

        let kinds: Vec<_> = driver
            .requests("/element")
            .into_iter()
            .map(|request| {
                request.body["using"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        assert_eq!(kinds, ["xpath", "link text", "css selector"]);
    }

    #[tokio::test]
    async fn an_id_selector_reaches_the_driver_as_a_working_css_lookup() {
        let driver = page();
        let session = session(&driver).await;

        let found = session
            .find(SelectorRef::Id("a b"))
            .await
            .expect("matching item should exist");

        assert_eq!(found.to_string(), "id=a b");
        let asked = driver.requests("/element");
        assert_eq!(asked[0].body["using"], "css selector");
        assert_eq!(asked[0].body["value"], "[id=\"a b\"]");
    }

    #[tokio::test]
    async fn a_selector_that_can_never_match_is_refused_before_the_driver_is_asked() {
        let driver = page();
        let mut session = session(&driver).await;

        for selector in ["", "   ", "host ::shadow", "link="] {
            let error = session.find(selector).await.expect_err("find should fail");
            assert!(
                matches!(error.kind(), ErrorKind::InvalidSelector(_)),
                "{selector:?}: {error:?}"
            );
            session
                .click(selector)
                .await
                .expect_err("click should fail");
            session
                .is_displayed(selector)
                .await
                .expect_err("is displayed should fail");
            session
                .wait_for_element(selector, std::time::Duration::from_secs(30))
                .await
                .expect_err("wait for element should fail");
        }
        assert!(driver.requests("/element").is_empty());
        assert!(driver.requests("/elements").is_empty());
    }

    #[tokio::test]
    async fn the_text_of_the_session_is_the_text_python_compares() {
        let driver = page();
        let session = session(&driver).await;

        assert_eq!(
            session.text("#a").await.expect("read HTTP response text"),
            "typed"
        );
        assert_eq!(
            session
                .find("#a")
                .await
                .expect("matching item should exist")
                .text()
                .await
                .expect("read HTTP response text"),
            "typed"
        );
    }
}

#[cfg(test)]
mod wait_tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::base::config::BrowserConfig;
    use crate::common::webdriver_mock::{MockWebDriver, Reply, element};

    fn driver_without_elements() -> MockWebDriver {
        MockWebDriver::start(json!({}), |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/element") => Reply::Error(404, "no such element"),
                ("POST", "/elements") => Reply::Value(json!([element("e1")])),
                _ => Reply::Value(Value::Null),
            }
        })
    }

    async fn session(driver: &MockWebDriver) -> BrowserSession {
        let mut config = BrowserConfig::builder()
            .webdriver_url(driver.url())
            .build()
            .expect("a valid config");
        config.session.auto_start_driver = false;
        BrowserSession::connect(config).await.expect("connects")
    }

    fn message_of_the_timeout<T: std::fmt::Debug>(result: Result<T, SeleniumBaseError>) -> String {
        match result.map_err(SeleniumBaseError::into_kind) {
            Err(crate::error::ErrorKind::WaitTimeout(message)) => message,
            other => panic!("expected a WaitTimeout, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn waiting_for_an_element_that_never_comes_is_a_wait_timeout_naming_it() {
        let driver = driver_without_elements();
        let session = session(&driver).await;

        let message = message_of_the_timeout(
            session
                .wait_for_element("#a", std::time::Duration::ZERO)
                .await,
        );

        assert!(
            message.contains("timed out waiting for element #a"),
            "{message}"
        );
    }

    #[tokio::test]
    async fn waiting_for_visibility_and_clickability_end_in_wait_timeouts_too() {
        let driver = driver_without_elements();
        let session = session(&driver).await;

        let visible = message_of_the_timeout(
            session
                .wait_for_element_visible("#v", std::time::Duration::ZERO)
                .await,
        );
        let clickable = message_of_the_timeout(
            session
                .wait_for_element_clickable("#c", std::time::Duration::ZERO)
                .await,
        );

        assert!(visible.contains("element #v to be visible"), "{visible}");
        assert!(
            clickable.contains("element #c to be clickable"),
            "{clickable}"
        );
    }

    #[tokio::test]
    async fn waiting_for_an_element_to_go_away_ends_in_a_wait_timeout_naming_it() {
        let driver = driver_without_elements();
        let session = session(&driver).await;

        let message = message_of_the_timeout(
            session
                .wait_for_element_absent("#gone", std::time::Duration::ZERO)
                .await,
        );

        assert!(message.contains("element #gone to be absent"), "{message}");
    }

    #[tokio::test]
    async fn waiting_for_text_ends_in_a_wait_timeout_naming_the_text_and_the_element() {
        let driver = driver_without_elements();
        let session = session(&driver).await;

        let message = message_of_the_timeout(
            session
                .wait_for_text("#t", "Welcome", std::time::Duration::ZERO)
                .await,
        );

        assert!(message.contains("text 'Welcome'"), "{message}");
        assert!(message.contains("element #t"), "{message}");
    }

    #[tokio::test]
    async fn the_message_of_a_wait_timeout_says_how_long_the_wait_was() {
        let driver = driver_without_elements();
        let session = session(&driver).await;

        let error = session
            .wait_for_element("#a", std::time::Duration::ZERO)
            .await
            .expect_err("the element never comes");

        let text = error.to_string();
        assert!(text.starts_with("wait timeout: "), "{text}");
        assert!(text.ends_with("(after 0ms)"), "{text}");
    }
}

/// `BrowserSession::quit` against the mock WebDriver in `webdriver_support` (no
/// browser): what it sends, and what it does when it is called again or when
/// there is no driver left to close.
#[cfg(test)]
mod quit_tests {
    use crate::error::ErrorKind;
    use serde_json::json;

    use super::*;
    use crate::common::webdriver_mock::{MockWebDriver, Reply};

    /// A WebDriver that answers every command.
    fn driver() -> MockWebDriver {
        MockWebDriver::start(json!({}), |_| Reply::Value(json!({})))
    }

    /// A session on `driver` that starts no driver of its own.
    async fn session_on(driver: &MockWebDriver) -> BrowserSession {
        let mut config = BrowserConfig::builder()
            .webdriver_url(driver.url())
            .build()
            .expect("a valid config");
        config.session.auto_start_driver = false;
        BrowserSession::connect(config)
            .await
            .expect("the mock WebDriver accepts a session")
    }

    /// How many times the session was deleted: the mock records
    /// `DELETE /session/mock` with the empty path.
    fn deletes(driver: &MockWebDriver) -> usize {
        driver
            .requests("")
            .iter()
            .filter(|request| request.method == "DELETE")
            .count()
    }

    #[tokio::test]
    async fn quit_deletes_the_webdriver_session_and_leaves_none() {
        let mock = driver();
        let mut session = session_on(&mock).await;
        assert_eq!(session.session_id().as_deref(), Some("mock"));
        assert_eq!(deletes(&mock), 0);

        session.quit().await.expect("the session ends");

        assert_eq!(deletes(&mock), 1);
        assert_eq!(session.session_id(), None);
        assert!(matches!(
            session.webdriver().map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::SessionNotStarted)
        ));
    }

    #[tokio::test]
    async fn quitting_twice_deletes_the_session_once() {
        let mock = driver();
        let mut session = session_on(&mock).await;

        session.quit().await.expect("the session ends");
        session
            .quit()
            .await
            .expect("a second quit has nothing left to close");

        assert_eq!(deletes(&mock), 1);
    }

    #[tokio::test]
    async fn a_session_with_no_driver_quits_without_error_every_time() {
        let mut session = BrowserSession::disconnected();

        session.quit().await.expect("nothing to close");
        session.quit().await.expect("still nothing to close");

        assert_eq!(session.session_id(), None);
    }

    #[tokio::test]
    async fn uc_reconnect_reattaches_to_existing_debugger_address_without_killing_browser() {
        let mock = MockWebDriver::start(
            json!({
                "browserName": "chrome",
                "goog:chromeOptions": { "debuggerAddress": "localhost:54321" }
            }),
            |_| Reply::Value(json!({})),
        );
        let mut config = BrowserConfig::builder()
            .webdriver_url(mock.url())
            .mode(crate::base::config::DriverMode::Uc)
            .build()
            .expect("a valid config");
        config.session.auto_start_driver = false;

        let mut session = BrowserSession::connect(config.clone())
            .await
            .expect("connects");

        // First UC reconnect must NOT delete the initial session (which would
        // kill Chrome), and must request a new session attached to the same
        // debuggerAddress.
        session.reconnect(&config).await.expect("reconnects");
        assert_eq!(deletes(&mock), 0);

        let sessions = mock.requests("/session");
        assert_eq!(sessions.len(), 2);
        assert_eq!(
            sessions[1].body["capabilities"]["alwaysMatch"]["goog:chromeOptions"]["debuggerAddress"],
            "localhost:54321"
        );

        // Second UC reconnect may safely delete the attached session (which
        // only detaches chromedriver without closing Chrome) and re-attach.
        session
            .reconnect(&config)
            .await
            .expect("second reconnect succeeds");
        assert_eq!(deletes(&mock), 1);
        assert_eq!(mock.requests("/session").len(), 3);

        // Quitting after UC re-attach closes Chrome via CDP Browser.close
        // before deleting the attached WebDriver session.
        session.quit().await.expect("quits cleanly");
        assert_eq!(deletes(&mock), 2);
        assert!(
            mock.requests("/goog/cdp/execute")
                .iter()
                .any(|req| req.body["cmd"] == "Browser.close"),
            "expected CDP Browser.close before detaching attached UC session"
        );
    }

    #[tokio::test]
    async fn uc_reconnect_on_edge_uses_ms_edge_options_debugger_address() {
        let mock = MockWebDriver::start(
            json!({
                "browserName": "msedge",
                "ms:edgeOptions": { "debuggerAddress": "localhost:54322" }
            }),
            |_| Reply::Value(json!({})),
        );
        let mut config = BrowserConfig::builder()
            .browser(crate::base::config::Browser::Edge)
            .webdriver_url(mock.url())
            .mode(crate::base::config::DriverMode::Uc)
            .build()
            .expect("valid edge config");
        config.session.auto_start_driver = false;

        let mut session = BrowserSession::connect(config.clone())
            .await
            .expect("connects");
        session.reconnect(&config).await.expect("reconnects edge");
        assert_eq!(deletes(&mock), 0);
        let sessions = mock.requests("/session");
        assert_eq!(sessions.len(), 2);
        assert_eq!(
            sessions[1].body["capabilities"]["alwaysMatch"]["ms:edgeOptions"]["debuggerAddress"],
            "localhost:54322"
        );
        session.quit().await.expect("quits");
    }

    #[tokio::test]
    async fn reconnect_cdp_refuses_config_without_cdp_url_or_discovery() {
        let (browser, _mock) = crate::sb_cdp::Browser::new_mocked();
        let page = browser.default_page().await.expect("mock page");
        let mut session = BrowserSession::attach_page(page);
        let config = BrowserConfig::default();

        let err = session
            .reconnect(&config)
            .await
            .expect_err("requires cdp_url or cdp_discovery");
        assert!(matches!(err.kind(), ErrorKind::InvalidConfig(_)), "{err:?}");
    }
}
