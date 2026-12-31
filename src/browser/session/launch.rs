//! Everything done before a WebDriver session exists: refusing what cannot
//! work, settling the headless variants and the debugging port, finding the
//! browser program, starting the driver and the virtual screen, and opening the
//! WebDriver session itself.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use bytes::Bytes;
use thirtyfour::error::{WebDriverError, WebDriverResult};
use thirtyfour::prelude::WebDriver;
use thirtyfour::session::http::{Body, HttpClient};
use tracing::info;

use crate::base::binaries::{self, Platform};
use crate::base::config::{Browser, BrowserConfig, server_url_for_joins};
use crate::base::options::{BrowserSettings, DriverVersion, LaunchSwitch, ReleaseChannel};
use crate::base::virtual_display::{self, BrowserWindow, XvfbProcess};
use crate::browser::binary_async;
use crate::browser::chrome_for_testing::{
    install_chrome_for_testing, install_chrome_headless_shell,
};
use crate::browser::chromium_snapshots::install_chromium;
use crate::browser::launcher::{DriverProcess, launch_driver_for};
use crate::error::SeleniumBaseError;

use super::capabilities::{debugger_attach_capabilities, session_capabilities};
use super::loopback_http::LoopbackPool;

pub(super) fn validate_mode_support(config: &BrowserConfig) -> Result<(), SeleniumBaseError> {
    if config.is_cdp_enabled() && !config.browser.kind.is_chromium_based() {
        return Err(SeleniumBaseError::invalid_config(format!(
            "CDP/UC mode requires a Chromium-based browser, not {}",
            config.browser.kind
        )));
    }
    if config.is_uc_enabled()
        && (config.browser.kind == Browser::ChromeHeadlessShell || headless1_uses_shell(config))
    {
        return Err(SeleniumBaseError::invalid_config(
            "chrome-headless-shell cannot run the undetected (UC) mode".to_owned(),
        ));
    }
    Ok(())
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum ClientTarget {
    Loopback,
    Remote,
}

impl ClientTarget {
    fn from_pool(pool: Option<&LoopbackPool>) -> Self {
        if pool.is_some() {
            Self::Loopback
        } else {
            Self::Remote
        }
    }
}

fn build_webdriver_http_client(
    target: ClientTarget,
    timeout: Duration,
) -> Result<reqwest::Client, SeleniumBaseError> {
    let mut builder = reqwest::Client::builder()
        .timeout(timeout)
        .tcp_nodelay(true)
        .pool_max_idle_per_host(8);
    if target == ClientTarget::Loopback {
        builder = builder.no_proxy().http1_only();
    }
    builder.build().map_err(|error| {
        SeleniumBaseError::unsupported("cannot build WebDriver HTTP client").with_source(error)
    })
}

type WebDriverClientCacheKey = (tokio::runtime::Id, ClientTarget, Duration);

fn cached_webdriver_http_client(
    target: ClientTarget,
    timeout: Duration,
) -> Result<reqwest::Client, SeleniumBaseError> {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return build_webdriver_http_client(target, timeout);
    };
    static CACHE: OnceLock<Mutex<HashMap<WebDriverClientCacheKey, reqwest::Client>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (handle.id(), target, timeout);
    if let Ok(guard) = cache.lock()
        && let Some(client) = guard.get(&key)
    {
        return Ok(client.clone());
    }
    let client = build_webdriver_http_client(target, timeout)?;
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 16 {
            guard.clear();
        }
        guard.insert(key, client.clone());
    }
    Ok(client)
}

/// Low-overhead [`HttpClient`] for WebDriver sessions.
///
/// Uses a persistent pooled HTTP/1.1 keep-alive `TcpStream` client
/// (`LoopbackPool`) with `TCP_NODELAY` for loopback HTTP WebDriver servers, and
/// falls back to a cached `reqwest::Client` (per `(tokio::runtime::Id, ClientTarget,
/// timeout)`) for remote endpoints or non-matching URIs.
#[derive(Clone)]
struct FastWebDriverHttpClient {
    http: reqwest::Client,
    timeout: Duration,
    loopback_pool: Option<LoopbackPool>,
}

impl FastWebDriverHttpClient {
    fn for_url(url: &str, timeout: Duration) -> Result<Self, SeleniumBaseError> {
        let loopback_pool = LoopbackPool::parse(url);
        let http =
            cached_webdriver_http_client(ClientTarget::from_pool(loopback_pool.as_ref()), timeout)?;
        Ok(Self {
            http,
            timeout,
            loopback_pool,
        })
    }
}

#[async_trait::async_trait]
impl HttpClient for FastWebDriverHttpClient {
    async fn send(
        &self,
        request: http::Request<Body<'_>>,
    ) -> WebDriverResult<http::Response<Bytes>> {
        if let Some(pool) = &self.loopback_pool
            && pool.matches_uri(request.uri())
        {
            let (parts, body) = request.into_parts();
            let target = parts
                .uri
                .path_and_query()
                .map_or("/", http::uri::PathAndQuery::as_str);
            return pool
                .send(&parts.method, target, &parts.headers, &body, self.timeout)
                .await;
        }
        let (parts, body) = request.into_parts();
        let mut req = self
            .http
            .request(parts.method, parts.uri.to_string())
            .headers(parts.headers);
        req = match body {
            Body::Empty => req.body(reqwest::Body::default()),
            Body::Json(json) => req.body(serde_json::to_vec(json)?),
        };
        let resp = req.send().await?;
        let status = resp.status();
        let mut response = http::Response::builder().status(status);
        if let Some(headers) = response.headers_mut() {
            *headers = resp.headers().clone();
        }
        let body = resp.bytes().await?;
        response.body(body).map_err(|error| {
            WebDriverError::from(std::io::Error::new(std::io::ErrorKind::InvalidData, error))
        })
    }

    async fn new(&self) -> Arc<dyn HttpClient> {
        let loopback_pool = self.loopback_pool.as_ref().map(LoopbackPool::clone_fresh);
        let http = cached_webdriver_http_client(
            ClientTarget::from_pool(loopback_pool.as_ref()),
            self.timeout,
        )
        .unwrap_or_else(|error| {
            tracing::warn!(
                %error,
                "failed to build fallback WebDriver HTTP client; using default"
            );
            reqwest::Client::default()
        });
        Arc::new(Self {
            http,
            timeout: self.timeout,
            loopback_pool,
        })
    }
}

/// Opens a WebDriver session, honoring
/// [`BrowserConfig::remote_webdriver_timeout_seconds`] when it is set.
async fn connect_with_caps(
    config: &BrowserConfig,
    url: &str,
    caps: impl Into<thirtyfour::Capabilities>,
) -> Result<WebDriver, SeleniumBaseError> {
    crate::install_tls_provider();
    let url = server_url_for_joins(url);
    let url = url.as_str();
    let timeout = config
        .session
        .remote_webdriver_timeout_seconds
        .map_or(Duration::from_secs(120), Duration::from_secs);
    let client = FastWebDriverHttpClient::for_url(url, timeout)?;
    Ok(WebDriver::builder(url, caps)
        .request_timeout(timeout)
        .client(client)
        .connect()
        .await?)
}

async fn try_connect(config: &BrowserConfig, url: &str) -> Result<WebDriver, SeleniumBaseError> {
    crate::base::downloads::create_folder_for(config.browser.kind).await;
    let caps = session_capabilities(config)?;
    connect_with_caps(config, url, caps).await
}

/// Attaches a fresh WebDriver session to an already-running Chromium browser at
/// `debugger_address` (`host:port`) via the existing WebDriver server at `url`.
pub(super) async fn connect_debugger(
    config: &BrowserConfig,
    url: &str,
    debugger_address: &str,
) -> Result<WebDriver, SeleniumBaseError> {
    let caps = debugger_attach_capabilities(config.browser.kind, debugger_address)?;
    connect_with_caps(config, url, caps).await
}

/// Moves and resizes the window of a running session, for the browsers that
/// cannot be given the geometry as a launch argument.
pub(super) async fn apply_window_rect(
    driver: &WebDriver,
    launch: &BrowserSettings,
) -> Result<(), SeleniumBaseError> {
    if launch.window_size.is_none() && launch.window_position.is_none() {
        return Ok(());
    }
    let current = driver.get_window_rect().await?;
    let (x, y) = launch
        .window_position
        .map_or((current.x, current.y), |p| (i64::from(p.x), i64::from(p.y)));
    let (width, height) = launch.window_size.map_or(
        (
            u32::try_from(current.width).unwrap_or(1),
            u32::try_from(current.height).unwrap_or(1),
        ),
        |s| (s.width, s.height),
    );
    driver.set_window_rect(x, y, width, height).await?;
    Ok(())
}

/// Whether `headless1` turns this configuration's Chrome into
/// `chrome-headless-shell`: only Chrome with no program of its own named has a
/// shell to stand for it.
fn headless1_uses_shell(config: &BrowserConfig) -> bool {
    config.browser.has(LaunchSwitch::Headless1)
        && config.browser.kind == Browser::Chrome
        && config.browser.executable_path.is_none()
}

/// Settles the headless variants of `config` before a browser is asked for.
///
/// `chrome-headless-shell` always runs headless, so a headed request is
/// overridden. `headless1` makes the session headless and, for Chrome, runs
/// `chrome-headless-shell` (downloaded when missing, as `--chs` does); another
/// Chromium browser has no such program and runs in its new headless mode, and
/// Firefox simply runs headless. (`headless2` is plain headless.)
fn apply_headless_variants(config: &mut BrowserConfig) {
    if config.browser.kind == Browser::ChromeHeadlessShell && !config.browser.headless {
        tracing::info!(
            "chrome-headless-shell only runs headless; the headed request is overridden"
        );
        config.browser.headless = true;
    }
    if !config.browser.has(LaunchSwitch::Headless1) {
        return;
    }
    config.browser.headless = true;
    if headless1_uses_shell(config) {
        config.browser.kind = Browser::ChromeHeadlessShell;
    } else if config.browser.kind.is_chromium_based()
        && config.browser.kind != Browser::ChromeHeadlessShell
    {
        tracing::info!(
            "headless1 needs chrome-headless-shell, which only replaces Chrome with no program of \
             its own named; {} runs in its new headless mode",
            config.browser.kind
        );
    }
}

/// Starts the virtual screen the settings ask for, if this session can use one.
///
/// Python SeleniumBase's `--xvfb` does the same on Linux and nothing elsewhere. A
/// session that connects to a driver somebody else started cannot have its
/// browser moved to another screen, so it gets none either.
pub(super) async fn start_virtual_display(
    config: &BrowserConfig,
) -> Result<Option<XvfbProcess>, SeleniumBaseError> {
    let Some(screen) = config.browser.virtual_display else {
        return Ok(None);
    };
    if !virtual_display::wanted(
        Some(screen),
        BrowserWindow::from_headless(config.browser.headless),
        Platform::current(),
    ) {
        tracing::info!(
            "a virtual display was asked for, but this session is headless or not on Linux; none is started"
        );
        return Ok(None);
    }
    if !config.session.auto_start_driver || !config.is_default_webdriver_url() {
        tracing::warn!(
            "a virtual display only works with a driver this crate starts; none is started"
        );
        return Ok(None);
    }
    tokio::task::spawn_blocking(move || XvfbProcess::start(screen))
        .await
        .map_err(|error| {
            SeleniumBaseError::new(
                crate::error::ErrorKind::BrowserLaunch {
                    binary: "Xvfb".to_owned(),
                    reason: "virtual display task failed".to_owned(),
                },
                error,
            )
        })?
        .map(Some)
}

/// Settles the port of Chrome's remote debugger before the browser starts.
///
/// A browser this crate starts on this machine gets the port that was asked
/// for when it is free. When it is busy, the default port (`remote_debug`)
/// gives way to a free one, and a named port (`remote_debug_port`) is an
/// error. A browser on a WebDriver server of its own cannot be checked from
/// here. Returns the port the session will have, or `None` for a browser with no
/// remote debugger.
pub(super) fn resolve_remote_debug(
    config: &mut BrowserConfig,
) -> Result<Option<u16>, SeleniumBaseError> {
    let Some(port) = config.browser.debugging_port else {
        return Ok(None);
    };
    if !config.browser.kind.is_chromium_based() {
        return Ok(None);
    }
    if !config.session.auto_start_driver || !config.is_default_webdriver_url() {
        return Ok(Some(port));
    }
    let fallback = if config.browser.debugging_any_port {
        crate::browser::launcher::DebugPortFallback::AllowEphemeral
    } else {
        crate::browser::launcher::DebugPortFallback::ExactOnly
    };
    let port = crate::browser::launcher::choose_debug_port(
        port,
        fallback,
        crate::browser::launcher::port_is_free,
        crate::browser::launcher::find_free_port,
    )?;
    config.browser.debugging_port = Some(port);
    info!("Chrome's remote debugger listens on localhost:{port}; open chrome://inspect");
    Ok(Some(port))
}

/// Fast TCP reachability probe for a local WebDriver URL so `connect_driver`
/// skips building capabilities and an HTTP client when no driver is already
/// listening on the default port.
async fn default_driver_listening(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let Some(port) = parsed.port_or_known_default() else {
        return false;
    };
    if host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" {
        let addr = std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, port));
        return tokio::time::timeout(
            Duration::from_millis(20),
            tokio::net::TcpStream::connect(addr),
        )
        .await
        .is_ok_and(|res| res.is_ok());
    }
    tokio::time::timeout(
        Duration::from_millis(50),
        tokio::net::TcpStream::connect((host, port)),
    )
    .await
    .is_ok_and(|res| res.is_ok())
}

pub(super) async fn connect_driver(
    config: &BrowserConfig,
    display: Option<&str>,
) -> Result<(WebDriver, Option<DriverProcess>), SeleniumBaseError> {
    let mut config = config.clone();
    apply_headless_variants(&mut config);
    resolve_browser_binary(&mut config).await?;

    let mut process: Option<DriverProcess> = None;
    let mut url = config.session.webdriver_url();

    if config.session.auto_start_driver && config.is_default_webdriver_url() {
        if default_driver_listening(&url).await
            && let Ok(driver) = try_connect(&config, &url).await
        {
            return Ok((driver, None));
        }
        let launched = launch_driver_for(&config, display).await?;
        url = launched.url.clone();
        process = Some(launched);
    }

    let driver = try_connect(&config, &url).await?;
    Ok((driver, process))
}

/// Finds the program of a browser that is not Google Chrome and sets it as
/// the browser binary, unless the caller named one.
///
/// # Errors
///
/// Returns an error that says where it looked when Brave, Comet, Opera, or
/// Vivaldi cannot be found, or the download error when Chrome for Testing or
/// `chrome-headless-shell`, which are fetched when missing, cannot be.
async fn resolve_browser_binary(config: &mut BrowserConfig) -> Result<(), SeleniumBaseError> {
    let needs_program = matches!(
        config.browser.kind,
        Browser::Brave
            | Browser::Comet
            | Browser::Opera
            | Browser::Vivaldi
            | Browser::Chromium
            | Browser::ChromeForTesting
            | Browser::ChromeHeadlessShell
    );
    // A chromedriver drives only the Chrome of its own major version, and Chromium
    // (whether discovered or passed explicitly) is not the system Google Chrome:
    // default driver_version to MatchBrowser so the driver follows the Chromium binary.
    if config.browser.kind == Browser::Chromium && config.session.driver_version.is_none() {
        config.session.driver_version = Some(DriverVersion::MatchBrowser);
    }
    if !needs_program || config.browser.executable_path.is_some() {
        return Ok(());
    }
    let proxy = config
        .browser
        .has(LaunchSwitch::ProxyForDriverDownload)
        .then_some(config.browser.proxy.server.as_deref())
        .flatten();
    let found = match binary_async::locate_async(config.browser.kind).await {
        Some(found) => found,
        // Chrome for Testing, chrome-headless-shell and Chromium are downloads, so a missing
        // one is fetched: the stable build of the first two, the newest snapshot of Chromium.
        None => match config.browser.kind {
            Browser::ChromeForTesting => {
                let stable = DriverVersion::Channel(ReleaseChannel::Stable);
                install_chrome_for_testing(&stable, proxy).await?
            }
            Browser::ChromeHeadlessShell => {
                let stable = DriverVersion::Channel(ReleaseChannel::Stable);
                install_chrome_headless_shell(&stable, proxy).await?
            }
            Browser::Chromium => install_chromium(None, proxy).await?,
            _ => {
                return Err(SeleniumBaseError::invalid_config(missing_browser_message(
                    config.browser.kind,
                )));
            }
        },
    };
    config.browser.executable_path = Some(found);
    Ok(())
}

/// What to tell the user when a browser's program cannot be found.
fn missing_browser_message(browser: Browser) -> String {
    match browser {
        Browser::ChromeForTesting | Browser::ChromeHeadlessShell => format!(
            "{browser} is not installed: nothing was found under {}/{}. Download it \
             there, or name its program with BrowserConfigBuilder::browser_binary_path.",
            binaries::DOWNLOADS_DIR,
            if browser == Browser::ChromeForTesting {
                binaries::CHROME_FOR_TESTING_DIR
            } else {
                binaries::CHROME_HEADLESS_SHELL_DIR
            },
        ),
        _ => format!(
            "{browser} was not found in its usual install locations or on the PATH. \
             Install it, or name its program with BrowserConfigBuilder::browser_binary_path."
        ),
    }
}

#[cfg(test)]
mod server_url_tests {
    use super::server_url_for_joins;

    fn session_url(server: &str) -> String {
        let base = url::Url::parse(&server_url_for_joins(server)).expect("a valid URL");
        base.join("session").expect("a relative path").to_string()
    }

    #[test]
    fn a_path_prefix_survives_the_command_paths() {
        assert_eq!(
            session_url("http://hub:4444/wd/hub"),
            "http://hub:4444/wd/hub/session"
        );
        assert_eq!(
            session_url("http://127.0.0.1:4545/e2etoken"),
            "http://127.0.0.1:4545/e2etoken/session"
        );
    }

    #[test]
    fn urls_that_already_work_are_unchanged() {
        assert_eq!(
            session_url("http://localhost:4444"),
            "http://localhost:4444/session"
        );
        assert_eq!(
            session_url("http://hub:4444/wd/hub/"),
            "http://hub:4444/wd/hub/session"
        );
        assert_eq!(
            server_url_for_joins("http://hub:4444/wd/hub/"),
            "http://hub:4444/wd/hub/"
        );
    }
}

#[cfg(test)]
mod headless_variant_tests {
    use super::*;
    use crate::base::config::DriverMode;

    fn settled(config: BrowserConfig) -> BrowserConfig {
        let mut config = config;
        apply_headless_variants(&mut config);
        config
    }

    #[test]
    fn headless1_runs_chrome_as_chrome_headless_shell() {
        let mut config = BrowserConfig::builder()
            .headless(false)
            .headless1(true)
            .build()
            .expect("a valid config");
        config.browser.executable_path = None;
        let settled = settled(config);
        assert_eq!(settled.browser.kind, Browser::ChromeHeadlessShell);
        assert!(settled.browser.headless);
    }

    #[test]
    fn headless1_leaves_a_chrome_with_its_own_program_and_other_browsers_alone() {
        let own = BrowserConfig::builder()
            .headless1(true)
            .browser_binary_path("/opt/chrome/chrome")
            .build()
            .expect("a valid config");
        assert_eq!(settled(own).browser.kind, Browser::Chrome);

        for browser in [Browser::Edge, Browser::Brave, Browser::Firefox] {
            let config = BrowserConfig::builder()
                .browser(browser)
                .headless(false)
                .headless1(true)
                .build()
                .expect("a valid config");
            let config = settled(config);
            assert_eq!(config.browser.kind, browser);
            assert!(config.browser.headless, "{browser}");
        }
    }

    #[test]
    fn headless2_and_a_plain_session_change_nothing() {
        let config = BrowserConfig::builder()
            .headless(false)
            .headless2(true)
            .build()
            .expect("a valid config");
        let after = settled(config.clone());
        assert_eq!(after, config);
        assert!(after.browser.headless);
    }

    #[test]
    fn the_headless_shell_is_made_headless() {
        let shell = BrowserConfig::builder()
            .browser(Browser::ChromeHeadlessShell)
            .headless(false)
            .build()
            .expect("a valid config");
        assert!(settled(shell).browser.headless);
    }

    #[test]
    fn headless1_cannot_run_the_undetected_mode_just_as_the_shell_cannot() {
        let mut config = BrowserConfig::builder()
            .mode(DriverMode::Uc)
            .headless1(true)
            .build()
            .expect("a valid config");
        config.browser.executable_path = None;
        let error = validate_mode_support(&config).expect_err("refused");
        assert!(
            error
                .to_string()
                .contains("chrome-headless-shell cannot run"),
            "{error}"
        );
        let with_program = config
            .into_builder()
            .browser_binary_path("/opt/chrome/chrome")
            .build()
            .expect("a valid config");
        assert!(validate_mode_support(&with_program).is_ok());
    }
}

#[cfg(test)]
mod remote_debug_tests {
    use super::*;
    use crate::browser::session::BrowserSession;

    #[test]
    fn the_remote_debugger_port_is_settled_before_the_browser_starts() {
        let mut off = BrowserConfig::default();
        assert_eq!(
            resolve_remote_debug(&mut off).expect("resolve remote debug should succeed"),
            None
        );

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind test TCP listener");
        let busy = listener
            .local_addr()
            .expect("read local socket address")
            .port();

        // A port that was named and is in use is an error.
        let named = BrowserConfig::builder()
            .remote_debug_port(busy)
            .build()
            .expect("a valid config");
        let error = resolve_remote_debug(&mut named.clone())
            .expect_err("resolve remote debug should fail")
            .to_string();
        assert!(
            error.contains(&format!("port {busy} is already in use")),
            "{error}"
        );

        // The default port gives way to a free one.
        let mut moving = BrowserConfig::default();
        moving.browser.debugging_port = Some(busy);
        moving.browser.debugging_any_port = true;
        let chosen = resolve_remote_debug(&mut moving)
            .expect("resolve remote debug should succeed")
            .expect("inner value should be present");
        assert_ne!(chosen, busy);
        assert_eq!(moving.browser.debugging_port, Some(chosen));

        // A browser on a server of its own is not checked from here, and
        // Firefox has no such debugger.
        let mut elsewhere = named
            .clone()
            .into_builder()
            .webdriver_url("http://hub.test:4444/wd/hub")
            .build()
            .expect("a valid config");
        assert_eq!(
            resolve_remote_debug(&mut elsewhere).expect("resolve remote debug should succeed"),
            Some(busy)
        );
        let mut firefox = named
            .into_builder()
            .browser(Browser::Firefox)
            .build()
            .expect("a valid config");
        assert_eq!(
            resolve_remote_debug(&mut firefox).expect("resolve remote debug should succeed"),
            None
        );
        drop(listener);
    }

    #[test]
    fn the_remote_debugger_address_is_localhost_and_its_port() {
        let mut session = BrowserSession::disconnected();
        assert_eq!(session.remote_debug_address(), None);
        session.remote_debug = Some(9222);
        assert_eq!(
            session.remote_debug_address().as_deref(),
            Some("localhost:9222")
        );
    }

    #[tokio::test]
    async fn chromium_with_explicit_binary_path_still_defaults_driver_version_to_match_browser() {
        let mut config = BrowserConfig::builder()
            .browser(Browser::Chromium)
            .browser_binary_path("/opt/custom/chromium")
            .build()
            .expect("a valid config");
        assert_eq!(config.session.driver_version, None);

        resolve_browser_binary(&mut config)
            .await
            .expect("explicit binary skips auto-discovery");

        assert_eq!(
            config.session.driver_version,
            Some(DriverVersion::MatchBrowser),
            "explicit Chromium binary must default driver_version to MatchBrowser"
        );
        assert_eq!(
            config.browser.executable_path.as_deref(),
            Some(std::path::Path::new("/opt/custom/chromium"))
        );

        // An explicit driver_version must not be overwritten.
        let mut pinned = BrowserConfig::builder()
            .browser(Browser::Chromium)
            .browser_binary_path("/opt/custom/chromium")
            .driver_version(DriverVersion::Milestone(134))
            .build()
            .expect("a valid config");
        resolve_browser_binary(&mut pinned)
            .await
            .expect("explicit binary skips auto-discovery");
        assert_eq!(
            pinned.session.driver_version,
            Some(DriverVersion::Milestone(134))
        );
    }
}
