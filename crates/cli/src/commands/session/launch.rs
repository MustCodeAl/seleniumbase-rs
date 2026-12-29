//! Detached Chromium launch, DevTools health probing, and graceful close for `sbrs session`.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use seleniumbase_rs::cli::devtools::ensure_port_is_free;
use seleniumbase_rs::sb_cdp::endpoint::{probe_list, probe_version};
use seleniumbase_rs::sb_cdp::{Browser as CdpBrowser, LaunchOptions};
use seleniumbase_rs::undetected::patcher::find_system_chrome;
use seleniumbase_rs::{Browser, SeleniumBaseError};
use serde_json::json;
use tokio::time::Instant;

use super::model::format_http_endpoint;
use super::registry::{SessionEntry, session_profiles_dir};
use crate::devtools::devtools_browser;

/// Loopback host used for local session DevTools endpoints.
pub(crate) const LOOPBACK_HOST: &str = "127.0.0.1";
const STARTUP_TIMEOUT: Duration = Duration::from_secs(15);
const STARTUP_POLL_INTERVAL: Duration = Duration::from_millis(100);
pub(crate) const PROBE_TIMEOUT: Duration = Duration::from_millis(750);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

/// Browser launch parameters forwarded from `sbrs` global flags and `session open`.
#[derive(Debug, Clone, Default)]
pub(crate) struct SessionLaunchConfig {
    pub(crate) browser: Option<Browser>,
    pub(crate) headless: Option<bool>,
    pub(crate) port: Option<u16>,
    pub(crate) user_data_dir: Option<PathBuf>,
    pub(crate) proxy: Option<String>,
    pub(crate) user_agent: Option<String>,
    pub(crate) locale: Option<String>,
    pub(crate) ad_block: bool,
    pub(crate) extension_dir: Option<PathBuf>,
}

/// Reachability status of a registered DevTools HTTP endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EndpointProbe {
    /// Endpoint responded to `/json/version` with a browser WebSocket URL.
    Live {
        ws_url: String,
        browser: Option<String>,
        active_url: Option<String>,
    },
    /// Endpoint could not be reached or returned an invalid DevTools response.
    Dead { reason: String },
}

/// Result of launching a detached browser or attaching to an existing DevTools port.
#[derive(Debug, Clone)]
pub(crate) struct LaunchedSession {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) ws_url: String,
    pub(crate) pid: Option<u32>,
    pub(crate) profile_dir: Option<String>,
    pub(crate) managed: bool,
}

/// Result of closing or detaching one registered session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseOutcome {
    /// Browser was closed via CDP `Browser.close`.
    Closed,
    /// Session was removed from the registry while leaving the browser running.
    Detached,
    /// Endpoint was already unreachable when close ran; entry was still removed.
    AlreadyDead,
    /// Connected to the browser, but `Browser.close` failed or timed out; the profile directory
    /// was preserved so an active browser is not corrupted.
    CloseFailed,
}

/// Probes `http://<host>:<port>/json/version` (and `/json/list` for the current page URL)
/// using the shared DevTools endpoint prober in `seleniumbase_rs::sb_cdp::endpoint`.
pub(crate) async fn probe_endpoint(host: &str, port: u16, timeout: Duration) -> EndpointProbe {
    let base_url = format_http_endpoint(host, port);
    let version = match probe_version(&base_url, timeout).await {
        Ok(json) => json,
        Err(error) => {
            return EndpointProbe::Dead {
                reason: error.to_string(),
            };
        }
    };
    let Some(ws_url) = version["webSocketDebuggerUrl"].as_str() else {
        return EndpointProbe::Dead {
            reason: "missing webSocketDebuggerUrl".to_owned(),
        };
    };
    let browser = version["Browser"].as_str().map(str::to_owned);
    let active_url = probe_active_page_url(&base_url, timeout).await;
    EndpointProbe::Live {
        ws_url: ws_url.to_owned(),
        browser,
        active_url,
    }
}

/// Launches a detached Chromium browser for `name`, or attaches to `cfg.port` when a DevTools
/// endpoint already listens there.
pub(crate) async fn open_or_attach(
    name: &str,
    registry_path: &Path,
    cfg: &SessionLaunchConfig,
) -> Result<LaunchedSession, Box<dyn std::error::Error>> {
    if let Some(port) = cfg.port
        && port > 0
    {
        if let EndpointProbe::Live { ws_url, .. } =
            probe_endpoint(LOOPBACK_HOST, port, PROBE_TIMEOUT).await
        {
            return Ok(LaunchedSession {
                host: LOOPBACK_HOST.to_owned(),
                port,
                ws_url,
                pid: None,
                profile_dir: None,
                managed: false,
            });
        }
        ensure_port_is_free(port)?;
    }

    let (binary, use_chromium) = resolve_chromium_binary(cfg.browser)?;
    let (profile_dir, managed_profile) = prepare_profile_dir(name, registry_path, cfg).await?;
    let requested_port = cfg.port.unwrap_or(0);
    let chrome_args = build_launch_args(cfg, use_chromium, requested_port, &profile_dir)?;

    let mut child = spawn_detached_browser(binary, chrome_args).await?;
    match wait_for_devtools(&mut child, &profile_dir, requested_port).await {
        Ok((port, ws_url)) => {
            let pid = child.id();
            drop(child);
            Ok(LaunchedSession {
                host: LOOPBACK_HOST.to_owned(),
                port,
                ws_url,
                pid: Some(pid),
                profile_dir: managed_profile.map(|p| p.display().to_string()),
                managed: true,
            })
        }
        Err(error) => {
            terminate_child(child).await;
            if let Some(dir) = managed_profile {
                remove_profile_dir_best_effort(&dir).await;
            }
            Err(error)
        }
    }
}

/// Removes the managed profile directory for a dead or closed session entry, if present.
pub(crate) async fn cleanup_managed_profile(entry: &SessionEntry) {
    if entry.managed
        && let Some(dir) = &entry.profile_dir
    {
        remove_profile_dir_best_effort(Path::new(dir)).await;
    }
}

/// Closes a browser over CDP `Browser.close`, or detaches without closing when `detach` is true.
pub(crate) async fn close_browser_endpoint(entry: &SessionEntry, detach: bool) -> CloseOutcome {
    if detach {
        return CloseOutcome::Detached;
    }
    let outcome =
        match tokio::time::timeout(CLOSE_TIMEOUT, CdpBrowser::connect(&entry.host, entry.port))
            .await
        {
            Ok(Ok(browser)) => {
                let closed = send_browser_close(&browser).await;
                detach_cdp_handle(&browser).await;
                if closed {
                    CloseOutcome::Closed
                } else {
                    CloseOutcome::CloseFailed
                }
            }
            Ok(Err(_)) | Err(_) => CloseOutcome::AlreadyDead,
        };
    if matches!(outcome, CloseOutcome::Closed | CloseOutcome::AlreadyDead) {
        // Give Chromium a brief moment to release its profile lock after `Browser.close`.
        if outcome == CloseOutcome::Closed {
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        cleanup_managed_profile(entry).await;
    }
    outcome
}

/// Best-effort cleanup of a newly created managed session when initial navigation fails.
pub(crate) async fn abort_launched_session(launched: &LaunchedSession) {
    if !launched.managed {
        return;
    }
    let should_remove_profile = match tokio::time::timeout(
        CLOSE_TIMEOUT,
        CdpBrowser::connect(&launched.host, launched.port),
    )
    .await
    {
        Ok(Ok(browser)) => {
            let closed = send_browser_close(&browser).await;
            detach_cdp_handle(&browser).await;
            if closed {
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
            closed
        }
        Ok(Err(_)) | Err(_) => true,
    };
    if should_remove_profile && let Some(dir) = &launched.profile_dir {
        remove_profile_dir_best_effort(Path::new(dir)).await;
    }
}

/// Detaches a connected CDP handle cleanly while leaving the remote browser running.
pub(crate) async fn detach_cdp_handle(browser: &CdpBrowser) {
    if let Err(error) = browser.close().await {
        tracing::debug!(%error, "could not cleanly detach CDP browser handle");
    }
}

async fn send_browser_close(browser: &CdpBrowser) -> bool {
    match tokio::time::timeout(CLOSE_TIMEOUT, browser.execute("Browser.close", json!({}))).await {
        Ok(Ok(_)) => true,
        Ok(Err(error)) => {
            tracing::debug!(%error, "Browser.close returned an error while shutting down session");
            false
        }
        Err(_) => {
            tracing::debug!("timed out waiting for Browser.close acknowledgement");
            false
        }
    }
}

async fn probe_active_page_url(base_url: &str, timeout: Duration) -> Option<String> {
    let list = match probe_list(base_url, timeout).await {
        Ok(list) => list,
        Err(error) => {
            tracing::debug!(%base_url, %error, "DevTools /json/list probe failed");
            return None;
        }
    };
    list.iter()
        .find(|item| item["type"].as_str() == Some("page"))
        .and_then(|item| item["url"].as_str())
        .map(str::to_owned)
}

fn resolve_chromium_binary(
    browser: Option<Browser>,
) -> Result<(PathBuf, bool), Box<dyn std::error::Error>> {
    if browser == Some(Browser::Firefox) {
        return Err(
            "sbrs session requires a Chromium browser with Chrome DevTools Protocol; Firefox is not supported"
                .into(),
        );
    }
    let (explicit, use_chromium, name) = devtools_browser(browser, None)?;
    if let Some(path) = explicit {
        return Ok((path, use_chromium));
    }
    if let Some(env_bin) = seleniumbase_rs::config::env_vars::text("SB_CHROME_BIN") {
        return Ok((PathBuf::from(env_bin), use_chromium));
    }
    let located = if use_chromium {
        seleniumbase_rs::browser::binaries::locate(Browser::Chromium)
    } else {
        find_system_chrome().or_else(|| seleniumbase_rs::browser::binaries::locate(Browser::Chrome))
    };
    let path = located.ok_or_else(|| {
        format!("{name} was not found on this machine; install Chrome or set SB_CHROME_BIN")
    })?;
    Ok((path, use_chromium))
}

async fn prepare_profile_dir(
    name: &str,
    registry_path: &Path,
    cfg: &SessionLaunchConfig,
) -> Result<(PathBuf, Option<PathBuf>), Box<dyn std::error::Error>> {
    if let Some(dir) = &cfg.user_data_dir {
        tokio::fs::create_dir_all(dir).await?;
        return Ok((dir.clone(), None));
    }
    let millis = jiff::Timestamp::now().as_millisecond().max(0);
    let dir = session_profiles_dir(registry_path).join(format!("{name}-{millis}"));
    tokio::fs::create_dir_all(&dir).await?;
    Ok((dir.clone(), Some(dir)))
}

fn build_launch_args(
    cfg: &SessionLaunchConfig,
    use_chromium: bool,
    debugging_port: u16,
    profile_dir: &Path,
) -> Result<Vec<String>, SeleniumBaseError> {
    let mut builder = LaunchOptions::builder()
        .debugging_port(debugging_port)
        .use_chromium(use_chromium)
        .ad_block(cfg.ad_block);
    if let Some(headless) = cfg.headless {
        builder = builder.headless(headless);
    }
    if let Some(proxy) = &cfg.proxy {
        let parsed: seleniumbase_rs::browser::options::ProxyAddress = proxy.parse()?;
        if parsed.credentials().is_some() {
            return Err(SeleniumBaseError::invalid_config(
                "sbrs session open does not support authenticated proxies on detached Chrome; use an unauthenticated local forwarding proxy",
            ));
        }
        builder = builder.proxy(proxy);
    }
    if let Some(ua) = &cfg.user_agent {
        builder = builder.user_agent(ua);
    }
    if let Some(locale) = &cfg.locale {
        builder = builder.lang(locale);
    }
    if let Some(ext) = &cfg.extension_dir {
        builder = builder.extension(ext);
    }
    let options = builder.build()?;
    Ok(options.browser_args(profile_dir))
}

async fn spawn_detached_browser(
    binary: PathBuf,
    chrome_args: Vec<String>,
) -> Result<Child, Box<dyn std::error::Error>> {
    tokio::task::spawn_blocking(move || {
        let mut cmd = Command::new(&binary);
        cmd.args(&chrome_args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            cmd.process_group(0);
        }
        cmd.spawn().map_err(|error| {
            SeleniumBaseError::browser_launch(
                binary.display().to_string(),
                "failed to spawn detached browser process",
            )
            .with_source(error)
        })
    })
    .await
    .map_err(|error| {
        SeleniumBaseError::invalid_config("browser spawn task failed").with_source(error)
    })?
    .map_err(Into::into)
}

async fn wait_for_devtools(
    child: &mut Child,
    profile_dir: &Path,
    requested_port: u16,
) -> Result<(u16, String), Box<dyn std::error::Error>> {
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    let active_port_file = profile_dir.join("DevToolsActivePort");
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait()? {
            return Err(format!("browser exited before DevTools became ready ({status})").into());
        }
        let discovered_port = if requested_port > 0 {
            Some(requested_port)
        } else {
            read_devtools_active_port(&active_port_file).await
        };
        if let Some(port) = discovered_port
            && let EndpointProbe::Live { ws_url, .. } =
                probe_endpoint(LOOPBACK_HOST, port, PROBE_TIMEOUT).await
        {
            return Ok((port, ws_url));
        }
        tokio::time::sleep(STARTUP_POLL_INTERVAL).await;
    }
    let secs = STARTUP_TIMEOUT.as_secs();
    Err(format!("timed out after {secs}s waiting for browser DevTools endpoint").into())
}

async fn read_devtools_active_port(path: &Path) -> Option<u16> {
    let content = match tokio::fs::read_to_string(path).await {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::debug!(path = %path.display(), %error, "read DevToolsActivePort");
            return None;
        }
    };
    let port: u16 = content.lines().next()?.trim().parse().ok()?;
    (port > 0).then_some(port)
}

async fn terminate_child(mut child: Child) {
    let _ = tokio::task::spawn_blocking(move || {
        let _ = child.kill();
        let _ = child.wait();
    })
    .await;
}

async fn remove_profile_dir_best_effort(dir: &Path) {
    if let Err(error) = tokio::fs::remove_dir_all(dir).await
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(path = %dir.display(), %error, "remove session profile dir");
    }
}
